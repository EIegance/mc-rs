//! RM-7: `update.*` (plan section 5, "Updates"): a signed Linux bundle (`.mcl`) pushed from the Manager is stored under `state/incoming/`, checked
//! against the agent's embedded update key, extracted to `builds/<version>-<commit8>/` and made `builds/current`. `when: now` stops the running
//! servers gracefully, swaps, starts them again and **rolls back** (the old `current`, the old agent file) when a server does not come up; when
//! the bundle carries a different `mc-agent`, the agent file is replaced and the agent exits (code 75: systemd restarts it) once the new server
//! build runs. `when: next_start` only records the build: it becomes `current` right before the next server start ([`activate_pending`]).
//! A signed client update (`.mcu`) goes into the `updates/` folder of the build (the server offers it to old clients).
//!
//! Safety: nothing is trusted but the signature of the manifest ([`mc_update::bundle`]), the file hashes it names and the agent's own key; an
//! agent build without a key refuses every update.

use crate::cli::{chmod, point_current, prune_builds};
use crate::fs_api::{answer, check_space, map_io, slot, str_arg, u64_arg, Inbox};
use crate::ops::{Ctx, Table};
use crate::state::{hex, Paths};
use crate::supervisor::{Status, SupErr};
use mc_remote::{Inbound, Request};
use mc_update::bundle::{self, PLATFORM_LINUX};
use mc_update::{UpdateError, MAX_BUNDLE_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The agent exits with this code after an update that replaced its own file: the unit's `Restart=always` starts the new one.
pub const EXIT_RESTART: i32 = 75;
/// Builds kept in `builds/`.
pub const KEEP_BUILDS: usize = 3;
/// A new agent that dies this many times before it has run [`TRIAL_OK_AFTER`] is replaced by the old one again.
pub const TRIAL_MAX_STARTS: u32 = 3;
pub const TRIAL_OK_AFTER: Duration = Duration::from_secs(30);

const PENDING: &str = "update-next.json";
const TRIAL: &str = "update-trial.json";
const PART: &str = ".mcpart";

pub fn register(t: &mut Table) {
    t.cap("update");
    t.op("update.upload", upload);
    t.op("update.apply", apply);
    t.op("update.status", status);
    t.op("update.rollback", rollback);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Server,
    ClientMcu,
}

impl Kind {
    fn parse(s: &str) -> Result<Kind, SupErr> {
        match s {
            "server" => Ok(Kind::Server),
            "client_mcu" => Ok(Kind::ClientMcu),
            _ => Err(SupErr::new("bad_args", "'kind' is 'server' or 'client_mcu'")),
        }
    }
    fn ext(self) -> &'static str {
        match self {
            Kind::Server => "mcl",
            Kind::ClientMcu => "mcu",
        }
    }
}

fn bad_bundle(e: UpdateError) -> SupErr {
    match e {
        UpdateError::NoPublicKey => SupErr::new("bad_bundle", "this agent build has no update key, so it cannot take updates"),
        UpdateError::BadSignature => SupErr::new("bad_bundle", "the bundle is not signed by the owner's key"),
        e => SupErr::new("bad_bundle", e.to_string()),
    }
}

fn io(e: std::io::Error) -> SupErr {
    map_io(&e)
}

fn jerr(e: impl std::fmt::Display) -> SupErr {
    SupErr::new("io", e.to_string())
}

// ---- builds ----

pub fn current_build(paths: &Paths) -> Option<String> {
    std::fs::read_link(paths.current()).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
}

/// `0.7.3-abcd1234` -> `0.7.3`.
pub fn build_version(name: &str) -> &str {
    name.rsplit_once('-').map(|(v, _)| v).unwrap_or(name)
}

/// The build folders, newest first (by the time they were unpacked).
pub fn list_builds(paths: &Paths) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(paths.builds())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| {
                    let n = e.file_name().into_string().ok()?;
                    (!n.ends_with(".part") && n != "current").then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), n))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    v.into_iter().map(|(_, n)| n).collect()
}

/// sha256 of an agent file without the bundle appended to a one-file installer (the identity of the program itself).
fn file_identity(path: &Path) -> Option<String> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut end = len;
    if len >= bundle::AGENT_TRAILER {
        let mut trailer = [0u8; 16];
        f.seek(SeekFrom::Start(len - bundle::AGENT_TRAILER)).ok()?;
        f.read_exact(&mut trailer).ok()?;
        if let Some((start, _)) = bundle::appended_range(len, &trailer) {
            end = start;
        }
    }
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut left = end;
    while left > 0 {
        let want = buf.len().min(left as usize);
        let n = f.read(&mut buf[..want]).ok()?;
        if n == 0 {
            return None;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    Some(hex(&h.finalize()))
}

/// Whether `new` is a different program from the installed `bin/mc-agent`.
fn agent_differs(paths: &Paths, new: &Path) -> bool {
    match (file_identity(&paths.agent_exe()), file_identity(new)) {
        (Some(a), Some(b)) => a != b,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// `bin/mc-agent` := `new` (the old file is kept as `bin/mc-agent.prev`), both by rename: a running agent keeps its old inode.
/// Files and the `bin/` folder are fsynced (a power cut must not leave a 0-byte `mc-agent`, RM-FIX-B M6).
fn install_agent(paths: &Paths, new: &Path) -> std::io::Result<()> {
    let bin = paths.bin();
    std::fs::create_dir_all(&bin)?;
    let tmp = bin.join("mc-agent.new");
    std::fs::copy(new, &tmp)?;
    chmod(&tmp, 0o755);
    bundle::sync_file(&tmp)?;
    let exe = paths.agent_exe();
    let prev = bin.join("mc-agent.prev");
    if exe.is_file() {
        let _ = std::fs::remove_file(&prev);
        std::fs::copy(&exe, &prev)?;
        chmod(&prev, 0o755);
        bundle::sync_file(&prev)?;
    }
    std::fs::rename(&tmp, &exe)?;
    bundle::sync_dir(&bin);
    Ok(())
}

/// How long the new agent may take to answer `--version`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// RM-FIX-B H2: the new agent file must run before it replaces the old one (a binary that cannot start, e.g. a glibc newer than the host's or a
/// torn file, would otherwise be restarted by systemd for ever with the rollback code inside the file that cannot run). Runs `<new> --version`
/// with a cleared environment: exit 0 and a first line starting with `mc-agent `.
fn probe_agent(new: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut child = None;
    let mut last = String::new();
    // a file that was written a moment ago can report "text file busy" (ETXTBSY) while another thread forks
    for _ in 0..20 {
        match Command::new(new).arg("--version").env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(c) => {
                child = Some(c);
                break;
            }
            Err(e) if e.raw_os_error() == Some(26) => {
                last = e.to_string();
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("it cannot be started: {e}")),
        }
    }
    let Some(mut child) = child else { return Err(format!("it cannot be started: {last}")) };
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(4096).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it did not answer `--version` in 10 s".into());
            }
            Err(e) => return Err(format!("it cannot be waited for: {e}")),
        }
    };
    let text = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("`--version` failed ({status})"));
    }
    if !String::from_utf8_lossy(&text).starts_with("mc-agent ") {
        return Err("`--version` does not answer like an mc-agent".into());
    }
    Ok(())
}

/// [`probe_agent`] for a bundle's agent file, only when it would replace the installed one.
fn check_new_agent(paths: &Paths, new: &Path) -> Result<(), SupErr> {
    if !new.is_file() || !agent_differs(paths, new) {
        return Ok(());
    }
    probe_agent(new).map_err(|e| SupErr::new("bad_bundle", format!("the bundle's mc-agent does not run on this host ({e}): nothing was changed")))
}

/// The old agent file back (after a failed update).
fn restore_agent(paths: &Paths) -> bool {
    let prev = paths.bin().join("mc-agent.prev");
    prev.is_file() && std::fs::rename(&prev, paths.agent_exe()).is_ok()
}

// ---- upload ----

fn clean_incoming(dir: &Path) {
    let week = Duration::from_secs(7 * 86_400);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > week);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn verify_file(path: &Path, kind: Kind, key: Option<&[u8; 32]>) -> Result<bundle::Manifest, SupErr> {
    let v = match kind {
        Kind::Server => bundle::open_verified_for(path, key, PLATFORM_LINUX),
        Kind::ClientMcu => bundle::open_verified(path, key),
    }
    .map_err(bad_bundle)?;
    if kind == Kind::Server && !v.manifest.files.iter().any(|f| f.name == "mc_serve") {
        return Err(SupErr::new("bad_bundle", "a server bundle must contain mc_serve"));
    }
    Ok(v.manifest)
}

fn upload(ctx: &Ctx, req: Request) {
    let r = upload_impl(ctx, &req);
    answer(req, r);
}

/// `update.upload {size, sha256, kind}`: like `fs.write` into `state/incoming/<sha256>.mcl|mcu` (resumable); the finished file is checked at once.
fn upload_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let _slot = slot(&req.conn)?;
    let size = u64_arg(&req.args, "size")?;
    let expect = str_arg(&req.args, "sha256")?.to_ascii_lowercase();
    if expect.len() != 64 || !expect.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SupErr::new("bad_args", "'sha256' is 64 hex digits"));
    }
    let kind = Kind::parse(str_arg(&req.args, "kind")?)?;
    if size == 0 || size > MAX_BUNDLE_BYTES {
        return Err(SupErr::new("too_large", format!("a bundle is at most {} MiB", MAX_BUNDLE_BYTES >> 20)));
    }
    let dir = ctx.paths.incoming();
    std::fs::create_dir_all(&dir).map_err(io)?;
    clean_incoming(&dir);
    let dest = dir.join(format!("{expect}.{}", kind.ext()));
    let part = dir.join(format!("{expect}.{}{PART}", kind.ext()));
    if dest.is_file() {
        // a finished earlier upload: it is checked again (nothing more to send)
        let _ = std::fs::rename(&dest, &part);
    }
    let have = std::fs::metadata(&part).ok().filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0);
    let resume = if have <= size { have } else { 0 };
    check_space(&dir, size - resume)?;
    let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part).map_err(io)?;
    f.set_len(resume).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 60_000];
    let mut done = 0u64;
    while done < resume {
        let want = buf.len().min((resume - done) as usize);
        f.read_exact(&mut buf[..want]).map_err(io)?;
        hasher.update(&buf[..want]);
        done += want as u64;
    }
    req.stream.res_more(json!({"resume_from": resume})).map_err(jerr)?;
    let mut inbox = Inbox::new(&req.stream);
    let r = (|| -> Result<Value, SupErr> {
        let mut got = resume;
        loop {
            match inbox.next()? {
                Inbound::Data(d) => {
                    got += d.len() as u64;
                    if got > size {
                        let _ = std::fs::remove_file(&part);
                        return Err(SupErr::new("io", "more data than announced"));
                    }
                    hasher.update(&d);
                    f.write_all(&d).map_err(io)?;
                }
                Inbound::End(_) => break,
                _ => {}
            }
        }
        let sha = hex(&hasher.finalize());
        if got != size || sha != expect {
            let _ = std::fs::remove_file(&part);
            return Err(SupErr::new("io", "the upload does not match its size / checksum"));
        }
        f.sync_all().map_err(io)?;
        std::fs::rename(&part, &dest).map_err(io)?;
        match verify_file(&dest, kind, ctx.update_key.as_ref()) {
            Ok(m) => Ok(json!({"size": size, "sha256": sha, "kind": kind.ext(), "version": m.version, "commit": m.commit, "compat": m.compat})),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                Err(e)
            }
        }
    })();
    r.map_err(|e| inbox.fail(e))
}

// ---- apply ----

#[derive(Serialize, Deserialize, Default)]
struct Pending {
    build: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    pub from_build: String,
    pub to_build: String,
    pub attempts: u32,
    /// false: written by `activate_pending` for an agent file that no process runs yet; the old agent that is still up must not clear it
    /// ([`trial_ok`]); the first start of the new file arms it ([`trial_on_start`]).
    #[serde(default = "armed_default")]
    pub armed: bool,
}

fn armed_default() -> bool {
    true
}

fn read_json<T: for<'de> Deserialize<'de>>(p: &Path) -> Option<T> {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok())
}

fn write_json<T: Serialize>(p: &Path, v: &T) -> Result<(), SupErr> {
    let text = serde_json::to_string_pretty(v).map_err(jerr)?;
    mc_remote::write_private_file(p, text.as_bytes()).map_err(io)?;
    if let Some(d) = p.parent() {
        bundle::sync_dir(d);
    }
    Ok(())
}

fn find_incoming(paths: &Paths, sha: &str) -> Option<(PathBuf, Kind)> {
    [Kind::Server, Kind::ClientMcu].into_iter().map(|k| (paths.incoming().join(format!("{sha}.{}", k.ext())), k)).find(|(p, _)| p.is_file())
}

/// Unpacks a verified server bundle into `builds/<version>-<commit8>/` (files made executable). Returns the build's name.
fn extract_build(paths: &Paths, file: &Path, m: &bundle::Manifest) -> Result<String, SupErr> {
    let commit: String = m.commit.chars().take(8).collect();
    let name = format!("{}-{commit}", m.version);
    if name.contains(['/', '\\']) || name.starts_with('.') {
        return Err(SupErr::new("bad_bundle", "the bundle's version is not a usable folder name"));
    }
    let tmp = paths.builds().join(format!("{name}.part"));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(file).map_err(io)?).map_err(jerr)?;
    check_space(&paths.builds(), m.files.iter().map(|f| f.size).sum())?;
    bundle::extract_files(&mut zip, m, &tmp, &mut |_, _| {}).map_err(bad_bundle)?;
    for f in &m.files {
        chmod(&tmp.join(&f.name), 0o755);
    }
    let dir = paths.builds().join(&name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir).map_err(io)?;
    bundle::sync_dir(&dir);
    bundle::sync_dir(&paths.builds());
    Ok(name)
}

/// A verified client update into `builds/<build>/updates/client-<version>.mcu`.
fn install_client_mcu(paths: &Paths, build: &str, file: &Path, m: &bundle::Manifest) -> Result<String, SupErr> {
    if build.contains(['/', '\\']) || build.starts_with('.') || !paths.builds().join(build).is_dir() {
        return Err(SupErr::new("not_found", format!("no build '{build}'")));
    }
    let dir = paths.builds().join(build).join("updates");
    std::fs::create_dir_all(&dir).map_err(io)?;
    let name = format!("client-{}.mcu", m.version);
    let tmp = dir.join(format!("{name}.part"));
    std::fs::copy(file, &tmp).map_err(io)?;
    bundle::sync_file(&tmp).map_err(io)?;
    std::fs::rename(&tmp, dir.join(&name)).map_err(io)?;
    bundle::sync_dir(&dir);
    Ok(name)
}

fn is_alive(s: Status) -> bool {
    matches!(s, Status::Starting | Status::Running | Status::Stopping | Status::Backoff)
}

fn status_of(ctx: &Ctx, name: &str) -> Status {
    ctx.sup.server(name).map(|s| s.status()).unwrap_or(Status::Stopped)
}

fn wait_for(deadline: Instant, mut done: impl FnMut() -> bool) -> bool {
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Swapped {
    rolled_back: bool,
    reason: Option<String>,
    /// The servers that were running (and were started again).
    servers: Vec<String>,
    /// Every one of them reached "running" (false: no server was running, or one was still starting when the wait ended).
    verified: bool,
    agent_replaced: bool,
}

/// Points `builds/current` at `target` with the servers stopped around it; `agent` = the bundle's agent file, installed when it differs. When a
/// server does not come up, everything goes back.
fn switch_build(ctx: &Ctx, target: &str, agent: Option<&Path>) -> Result<Swapped, SupErr> {
    let paths = &ctx.paths;
    let prev = current_build(paths);
    let alive: Vec<String> = ctx.sup.names().into_iter().filter(|n| is_alive(status_of(ctx, n))).collect();
    for n in &alive {
        let _ = ctx.sup.stop_keep_desired(n);
    }
    let stopped = wait_for(Instant::now() + ctx.update_stop_wait, || alive.iter().all(|n| status_of(ctx, n) == Status::Stopped));
    if !stopped {
        for n in &alive {
            let _ = ctx.sup.start(n);
        }
        return Err(SupErr::new("busy", "a server did not stop in time: nothing was changed"));
    }
    point_current(paths, target).map_err(io)?;
    let agent_replaced = match agent {
        Some(a) if agent_differs(paths, a) => {
            if let Err(e) = install_agent(paths, a) {
                if let Some(p) = &prev {
                    let _ = point_current(paths, p);
                }
                for n in &alive {
                    let _ = ctx.sup.start(n);
                }
                return Err(SupErr::new("io", format!("could not replace the agent file: {e}")));
            }
            true
        }
        _ => false,
    };
    for n in &alive {
        let _ = ctx.sup.start(n);
    }
    // every server must reach "running"; a crash (backoff / crashed) before that is a failed start
    let deadline = Instant::now() + ctx.update_start_wait;
    let mut failure: Option<String> = None;
    let mut verified = !alive.is_empty();
    for n in &alive {
        let mut last = Status::Stopped;
        let ok = wait_for(deadline, || {
            last = status_of(ctx, n);
            matches!(last, Status::Running | Status::Crashed | Status::Backoff)
        });
        match last {
            Status::Running => {}
            Status::Crashed | Status::Backoff => failure = Some(format!("the server '{n}' did not start with the new build")),
            Status::Starting if !ok => verified = false,
            _ => failure = Some(format!("the server '{n}' did not start with the new build")),
        }
        if failure.is_some() {
            break;
        }
    }
    let Some(reason) = failure else {
        return Ok(Swapped { rolled_back: false, reason: None, servers: alive, verified, agent_replaced });
    };
    // roll back: the old build, the old agent file, the servers again
    for n in &alive {
        let _ = ctx.sup.stop_keep_desired(n);
    }
    let _ = wait_for(Instant::now() + ctx.update_stop_wait, || alive.iter().all(|n| status_of(ctx, n) == Status::Stopped));
    if let Some(p) = &prev {
        let _ = point_current(paths, p);
    }
    if agent_replaced {
        restore_agent(paths);
    }
    for n in &alive {
        let _ = ctx.sup.start(n);
    }
    Ok(Swapped { rolled_back: true, reason: Some(reason), servers: alive, verified: false, agent_replaced: false })
}

/// After the answer: the agent leaves with [`EXIT_RESTART`] (the daemon's `run` loop watches the flag).
fn schedule_restart(ctx: &Ctx) {
    let flag = ctx.restart.clone();
    let _ = std::thread::Builder::new().name("mc-agent-restart".into()).spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
}

fn apply(ctx: &Ctx, req: Request) {
    let r = match ctx.update_lock.try_lock() {
        Ok(_g) => apply_impl(ctx, &req),
        Err(_) => Err(SupErr::new("busy", "another update is running")),
    };
    let restart = matches!(&r, Ok(v) if v["agent_restart"] == true);
    answer(req, r);
    if restart {
        schedule_restart(ctx);
    }
}

fn apply_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let sha = str_arg(&req.args, "sha256")?.to_ascii_lowercase();
    let now = match req.args.get("when").and_then(Value::as_str).unwrap_or("now") {
        "now" => true,
        "next_start" => false,
        _ => return Err(SupErr::new("bad_args", "'when' is 'now' or 'next_start'")),
    };
    let allow_older = req.args.get("allow_older").and_then(Value::as_bool).unwrap_or(false);
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SupErr::new("bad_args", "'sha256' is 64 hex digits"));
    }
    let paths = &ctx.paths;
    let (file, kind) = find_incoming(paths, &sha).ok_or_else(|| SupErr::new("not_found", "that bundle was not uploaded (or it is too old): upload it again"))?;
    // the bytes on disk are the ones that were checked
    let on_disk = bundle::file_sha256(&file).map_err(io)?;
    if hex(&on_disk) != sha {
        let _ = std::fs::remove_file(&file);
        return Err(SupErr::new("bad_bundle", "the stored bundle does not match its checksum: upload it again"));
    }
    let manifest = verify_file(&file, kind, ctx.update_key.as_ref())?;
    let cur = current_build(paths);

    if kind == Kind::ClientMcu {
        // into the updates/ folder of the build named, else of the pending build, else of the current one
        let build = req.args.get("build").and_then(Value::as_str).map(String::from).or_else(|| read_json::<Pending>(&paths.state().join(PENDING)).map(|p| p.build)).or(cur).ok_or_else(|| SupErr::new("not_found", "no server build is installed: push a server bundle first"))?;
        let name = install_client_mcu(paths, &build, &file, &manifest)?;
        let _ = std::fs::remove_file(&file);
        return Ok(json!({"kind": "client_mcu", "version": manifest.version, "build": build, "file": name}));
    }

    // a server bundle
    let name = format!("{}-{}", manifest.version, manifest.commit.chars().take(8).collect::<String>());
    if cur.as_deref() == Some(name.as_str()) {
        let _ = std::fs::remove_file(&file);
        return Ok(json!({"kind": "server", "version": manifest.version, "build": name, "previous": cur, "unchanged": true, "rolled_back": false, "agent_restart": false}));
    }
    if let Some(c) = &cur {
        if !allow_older && mc_update::server::version_tuple(&manifest.version) < mc_update::server::version_tuple(build_version(c)) {
            return Err(SupErr::new("conflict", format!("{} is older than the installed {}: tick \"Allow an older build\" in the Host tab (allow_older) to downgrade", manifest.version, build_version(c))));
        }
    }
    // a client update sent along is checked before anything is unpacked
    let client = match req.args.get("with_client").and_then(Value::as_str) {
        Some(csha) => {
            let (cfile, ck) = find_incoming(paths, &csha.to_ascii_lowercase()).filter(|(_, k)| *k == Kind::ClientMcu).ok_or_else(|| SupErr::new("not_found", "the client update was not uploaded"))?;
            let cm = verify_file(&cfile, ck, ctx.update_key.as_ref())?;
            Some((cfile, cm))
        }
        None => None,
    };
    let name = extract_build(paths, &file, &manifest)?;
    // H2: a new agent that cannot run is refused before anything is changed (the extracted build goes again; the bundle stays for a retry)
    if let Err(e) = check_new_agent(paths, &paths.builds().join(&name).join("mc-agent")) {
        let _ = std::fs::remove_dir_all(paths.builds().join(&name));
        return Err(e);
    }
    let _ = std::fs::remove_file(&file);
    if let Some((cfile, cm)) = &client {
        install_client_mcu(paths, &name, cfile, cm)?;
        let _ = std::fs::remove_file(cfile);
    }
    if !now {
        write_json(&paths.state().join(PENDING), &Pending { build: name.clone() })?;
        return Ok(json!({"kind": "server", "version": manifest.version, "build": name, "previous": cur, "when": "next_start", "rolled_back": false, "agent_restart": false}));
    }
    let _ = std::fs::remove_file(paths.state().join(PENDING));
    let agent = paths.builds().join(&name).join("mc-agent");
    let s = switch_build(ctx, &name, agent.is_file().then_some(agent.as_path()))?;
    if s.rolled_back {
        // the failed build must not become the "previous" build of a later rollback
        let _ = std::fs::remove_dir_all(paths.builds().join(&name));
        return Ok(json!({"kind": "server", "version": manifest.version, "build": name, "previous": cur, "when": "now", "rolled_back": true, "reason": s.reason, "agent_restart": false, "servers": s.servers}));
    }
    if s.agent_replaced {
        let _ = write_json(&paths.state().join(TRIAL), &Trial { from_build: cur.clone().unwrap_or_default(), to_build: name.clone(), attempts: 0, armed: true });
    }
    prune_builds(paths, KEEP_BUILDS);
    Ok(json!({"kind": "server", "version": manifest.version, "build": name, "previous": cur, "when": "now", "rolled_back": false, "verified": s.verified, "agent_restart": s.agent_replaced, "servers": s.servers}))
}

/// Right before a server starts: a build recorded by `when: next_start` becomes `current`. The agent file of that build is put in place too (it
/// runs from the next agent start on). Returns the line for the server's console.
pub fn activate_pending(paths: &Paths) -> Option<String> {
    let file = paths.state().join(PENDING);
    let p: Pending = read_json(&file)?;
    let _ = std::fs::remove_file(&file);
    let dir = paths.builds().join(&p.build);
    if !dir.join("mc_serve").is_file() {
        return None;
    }
    let from = current_build(paths).unwrap_or_default();
    point_current(paths, &p.build).ok()?;
    let agent = dir.join("mc-agent");
    let mut note = format!("Using the server build {} from this start on.", p.build);
    if agent.is_file() && agent_differs(paths, &agent) {
        // the agent file is replaced only when it runs (H2); it is on trial from its first start, like after `update.apply now`. The running agent
        // keeps the old program in memory, so the record is not armed for it. An agent file that is already on trial is not replaced again.
        let trial = paths.state().join(TRIAL);
        if trial.is_file() {
            note.push_str(" (A new agent program is already waiting for its first start: this one's is not installed.)");
        } else if probe_agent(&agent).is_err() {
            note.push_str(" (This build's agent program does not run on this host: it is not installed.)");
        } else if install_agent(paths, &agent).is_ok() {
            let _ = write_json(&trial, &Trial { from_build: from, to_build: p.build.clone(), attempts: 0, armed: false });
        }
    }
    prune_builds(paths, KEEP_BUILDS);
    Some(note)
}

fn status(ctx: &Ctx, req: Request) {
    let paths = &ctx.paths;
    let cur = current_build(paths);
    let builds = list_builds(paths);
    let list: Vec<Value> = builds.iter().map(|b| json!({"name": b, "version": build_version(b), "current": Some(b) == cur.as_ref()})).collect();
    let previous = builds.iter().find(|b| Some(*b) != cur.as_ref()).cloned();
    let pending = read_json::<Pending>(&paths.state().join(PENDING)).map(|p| p.build);
    let v = json!({
        "current": cur,
        "version": cur.as_deref().map(build_version),
        "previous": previous,
        "builds": list,
        "pending_next_start": pending,
        "can_update": ctx.update_key.is_some(),
        "agent_version": env!("CARGO_PKG_VERSION"),
    });
    answer(req, Ok(v));
}

fn rollback(ctx: &Ctx, req: Request) {
    let r = match ctx.update_lock.try_lock() {
        Ok(_g) => rollback_impl(ctx),
        Err(_) => Err(SupErr::new("busy", "another update is running")),
    };
    let restart = matches!(&r, Ok(v) if v["agent_restart"] == true);
    answer(req, r);
    if restart {
        schedule_restart(ctx);
    }
}

fn rollback_impl(ctx: &Ctx) -> Result<Value, SupErr> {
    let paths = &ctx.paths;
    let cur = current_build(paths);
    let target = list_builds(paths).into_iter().find(|b| Some(b) != cur.as_ref() && paths.builds().join(b).join("mc_serve").is_file()).ok_or_else(|| SupErr::new("not_found", "there is no earlier build to go back to"))?;
    let _ = std::fs::remove_file(paths.state().join(PENDING));
    let agent = paths.builds().join(&target).join("mc-agent");
    check_new_agent(paths, &agent)?;
    let s = switch_build(ctx, &target, agent.is_file().then_some(agent.as_path()))?;
    if s.rolled_back {
        return Ok(json!({"build": target, "version": build_version(&target), "previous": cur, "rolled_back": true, "reason": s.reason, "agent_restart": false}));
    }
    if s.agent_replaced {
        let _ = write_json(&paths.state().join(TRIAL), &Trial { from_build: cur.clone().unwrap_or_default(), to_build: target.clone(), attempts: 0, armed: true });
    }
    Ok(json!({"build": target, "version": build_version(&target), "previous": cur, "rolled_back": false, "verified": s.verified, "agent_restart": s.agent_replaced}))
}

// ---- a new agent that does not stay up ----

/// At the start of `mc-agent run`: counts this start of an agent that an update just installed. A new agent that dies [`TRIAL_MAX_STARTS`] times
/// before [`trial_ok`] is called gives way to the old one (file and build); `true` = it did, exit with [`EXIT_RESTART`] to start the old agent.
pub fn trial_on_start(paths: &Paths) -> bool {
    let file = paths.state().join(TRIAL);
    let Some(mut t) = read_json::<Trial>(&file) else { return false };
    t.armed = true;
    t.attempts += 1;
    if t.attempts <= TRIAL_MAX_STARTS {
        let _ = write_json(&file, &t);
        return false;
    }
    let _ = std::fs::remove_file(&file);
    let restored = restore_agent(paths);
    if !t.from_build.is_empty() && paths.builds().join(&t.from_build).is_dir() {
        let _ = point_current(paths, &t.from_build);
    }
    eprintln!("mc-agent: the updated agent ({}) failed to stay up; going back to {}", t.to_build, t.from_build);
    restored
}

/// The new agent has run long enough: the update stands.
pub fn trial_ok(paths: &Paths) {
    // a trial that no process has started yet (`activate_pending`) is not this agent's to clear
    if read_json::<Trial>(&paths.state().join(TRIAL)).is_some_and(|t| !t.armed) {
        return;
    }
    let _ = std::fs::remove_file(paths.state().join(TRIAL));
    let _ = std::fs::remove_file(paths.bin().join("mc-agent.prev"));
}
