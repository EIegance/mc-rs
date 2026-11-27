//! RM-7: the background jobs of the remote pages (plan sections 4 and 5), without any UI: finding the signed Linux bundle to push, the push itself
//! (upload, `update.apply`), a resumable backup download, the schedule edit, and [`Fetch`], the polled request the pages keep per question.

use super::link::HostLink;
use mc_remote::{Error, Pending, Transfer};
use mc_update::bundle::{self, PLATFORM_LINUX};
use mc_update::sha::{hex, Sha256};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------------------------------------------ a polled request

/// One question the page keeps asking the host (`update.status`, `worlds.list`, ...): at most one request in flight, the last answer kept (a page
/// shows it while the host is unreachable), asked again every `every`.
#[derive(Default)]
pub struct Fetch {
    pending: Option<Pending>,
    pub value: Option<Value>,
    pub error: Option<String>,
    at: Option<Instant>,
}

impl Fetch {
    pub fn poll(&mut self, link: &HostLink, op: &str, args: Value, every: Duration) {
        if let Some(p) = &mut self.pending {
            if let Some(r) = p.try_get() {
                self.pending = None;
                match r {
                    Ok(v) => {
                        self.value = Some(v);
                        self.error = None;
                    }
                    Err(Error::Remote { msg, .. }) => self.error = Some(msg),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            return;
        }
        if self.at.is_none_or(|t| t.elapsed() >= every) {
            self.at = Some(Instant::now());
            if let Some(c) = link.connection() {
                self.pending = Some(c.request(op, args));
            }
        }
    }

    /// Ask again at the next poll (after a button changed something).
    pub fn invalidate(&mut self) {
        self.at = None;
    }

    pub fn get(&self, key: &str) -> &Value {
        self.value.as_ref().map(|v| &v[key]).unwrap_or(&Value::Null)
    }
}

/// Buttons in flight: what they do (for the status line) and the host's answer, polled by the page.
#[derive(Default)]
pub struct Tasks(Vec<(String, Pending)>);

impl Tasks {
    pub fn start(&mut self, link: &HostLink, what: &str, op: &str, args: Value) {
        match link.connection() {
            Some(c) => self.0.push((what.to_string(), c.request(op, args))),
            None => link.note(false, format!("Cannot {what}: {} is not connected.", link.entry.name)),
        }
    }

    /// The answers that came in: a refusal goes to the status line, the good ones are returned (what, answer).
    pub fn poll(&mut self, link: &HostLink) -> Vec<(String, Value)> {
        let mut done = Vec::new();
        for (what, mut p) in std::mem::take(&mut self.0) {
            match p.try_get() {
                None => self.0.push((what, p)),
                Some(Ok(v)) => done.push((what, v)),
                Some(Err(e)) => link.note(false, format!("Could not {what}: {}", remote_text(&e))),
            }
        }
        done
    }

    pub fn busy_with(&self, prefix: &str) -> bool {
        self.0.iter().any(|(w, _)| w.starts_with(prefix))
    }

    pub fn labels(&self) -> String {
        self.0.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(", ")
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// ------------------------------------------------------------------------------------------------ the bundle to push

/// A signed Linux bundle (`.mcl`) on this PC: a file of its own, or the one appended to the one-file agent installer (`linux/mc-agent`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSource {
    pub path: PathBuf,
    pub offset: u64,
    pub len: u64,
    pub version: String,
    /// "linux/mc-agent of this install" / the file name.
    pub label: String,
}

/// The newest signed Linux bundle in the install folder (`linux/mc-agent`, `*.mcl` in the folder, `dist/`, `linux/`, `updates/`). With a `key` a bundle
/// whose signature does not check is not offered (the agent would refuse it); without one (a dev build) the manifest is only read.
pub fn find_server_bundle(app_dir: &Path, key: Option<&[u8; 32]>) -> Option<BundleSource> {
    let mut found: Vec<BundleSource> = Vec::new();
    let one_file = app_dir.join("linux").join("mc-agent");
    if let Some(s) = open_source(&one_file, true, key, "linux/mc-agent of this install") {
        found.push(s);
    }
    for dir in [app_dir.to_path_buf(), app_dir.join("dist"), app_dir.join("linux"), app_dir.join("updates")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("mcl") {
                let label = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if let Some(s) = open_source(&p, false, key, &label) {
                    found.push(s);
                }
            }
        }
    }
    found.into_iter().max_by_key(|s| mc_update::server::version_tuple(&s.version))
}

fn open_source(path: &Path, one_file: bool, key: Option<&[u8; 32]>, label: &str) -> Option<BundleSource> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let (offset, n) = if one_file {
        if len < bundle::AGENT_TRAILER {
            return None;
        }
        let mut trailer = [0u8; 16];
        f.seek(SeekFrom::End(-(bundle::AGENT_TRAILER as i64))).ok()?;
        f.read_exact(&mut trailer).ok()?;
        bundle::appended_range(len, &trailer)?
    } else {
        (0, len)
    };
    let version = manifest_version(&f, offset, n, key)?;
    Some(BundleSource { path: path.to_path_buf(), offset, len: n, version, label: label.to_string() })
}

fn manifest_version(f: &std::fs::File, offset: u64, len: u64, key: Option<&[u8; 32]>) -> Option<String> {
    let window = f.try_clone().ok()?;
    let mut zip = zip::ZipArchive::new(Window::new(window, offset, len)).ok()?;
    match key {
        Some(k) => Some(bundle::read_verified_for(&mut zip, Some(k), PLATFORM_LINUX).ok()?.manifest.version),
        None => {
            let mut text = Vec::new();
            zip.by_name(bundle::MANIFEST).ok()?.take(1 << 20).read_to_end(&mut text).ok()?;
            let m: bundle::Manifest = serde_json::from_slice(&text).ok()?;
            (m.platform == PLATFORM_LINUX).then_some(m.version)
        }
    }
}

/// A seekable read-only window over a part of a file (the `.mcl` inside the one-file installer).
struct Window {
    f: std::fs::File,
    start: u64,
    len: u64,
    pos: u64,
}

impl Window {
    fn new(f: std::fs::File, start: u64, len: u64) -> Self {
        Window { f, start, len, pos: 0 }
    }
}

impl Read for Window {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = (buf.len() as u64).min(self.len.saturating_sub(self.pos)) as usize;
        if want == 0 {
            return Ok(0);
        }
        self.f.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.f.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Window {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let t = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        let t = t.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before the start"))?;
        self.pos = t;
        Ok(t)
    }
}

/// The signed client update (`client-<version>.mcu`) of this install, the newest one in `updates/`.
pub fn find_client_update(app_dir: &Path) -> Option<(PathBuf, String)> {
    let rd = std::fs::read_dir(app_dir.join("updates")).ok()?;
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let v = name.strip_prefix("client-")?.strip_suffix(".mcu")?.to_string();
            Some((e.path(), v))
        })
        .max_by_key(|(_, v)| mc_update::server::version_tuple(v))
}

/// `Read` over `len` bytes of a file from `offset` (what `Conn::upload` sends).
struct Range {
    f: std::fs::File,
    left: u64,
}

impl Range {
    fn open(path: &Path, offset: u64, len: u64) -> std::io::Result<Range> {
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(offset))?;
        Ok(Range { f, left: len })
    }
}

impl Read for Range {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = (buf.len() as u64).min(self.left) as usize;
        if want == 0 {
            return Ok(0);
        }
        let n = self.f.read(&mut buf[..want])?;
        self.left -= n as u64;
        Ok(n)
    }
}

fn sha_of_range(path: &Path, offset: u64, len: u64) -> std::io::Result<String> {
    let mut r = Range::open(path, offset, len)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&h.finish()));
        }
        h.update(&buf[..n]);
    }
}

// ------------------------------------------------------------------------------------------------ a background job with progress

#[derive(Clone, Debug, Default)]
pub struct JobState {
    /// "Sending the build", "Applying", ...
    pub stage: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// The end: the text to show, and whether it is good news.
    pub finished: Option<(bool, String)>,
}

#[derive(Clone)]
pub struct Job {
    pub label: String,
    state: Arc<Mutex<JobState>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    fn new(label: &str) -> Job {
        Job { label: label.to_string(), state: Arc::new(Mutex::new(JobState::default())), cancel: Arc::new(AtomicBool::new(false)) }
    }

    pub fn state(&self) -> JobState {
        lock(&self.state).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn set(&self, f: impl FnOnce(&mut JobState)) {
        f(&mut lock(&self.state));
    }

    fn finish(&self, ok: bool, text: String) {
        self.set(|s| s.finished = Some((ok, text)));
    }

    /// Runs `t` to its end, mirroring its byte count into the state; `base` = bytes that were there before it (a resumed download).
    fn run_transfer(&self, mut t: Transfer, base: u64, repaint: &(dyn Fn() + Send + Sync)) -> Result<Value, Error> {
        loop {
            if self.cancel.load(Ordering::SeqCst) {
                t.cancel();
            }
            if let Some(r) = t.poll() {
                return r;
            }
            let b = t.bytes() + base;
            self.set(|s| s.done_bytes = b);
            repaint();
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

fn remote_text(e: &Error) -> String {
    match e {
        Error::Remote { code, msg } => format!("{msg} ({code})"),
        e => e.to_string(),
    }
}

// ---- the build push ----

#[derive(Clone, Debug)]
pub struct PushPlan {
    pub bundle: BundleSource,
    /// The signed client update to send along (it goes into the new build's `updates/`).
    pub client: Option<PathBuf>,
    /// "now" (stop, swap, start; rolled back when a server does not come up) or "next_start".
    pub when: &'static str,
    pub allow_older: bool,
}

/// Sends the bundle and applies it. The host's own checks decide: its answer is the result text.
pub fn start_push(link: &Arc<HostLink>, plan: PushPlan) -> Job {
    let job = Job::new("Push build");
    let (j, link) = (job.clone(), link.clone());
    let spawned = std::thread::Builder::new().name("remote-push".into()).spawn(move || {
        let repaint = || link.repaint();
        match push(&link, &plan, &j, &repaint) {
            Ok((ok, text)) => j.finish(ok, text),
            Err(text) => j.finish(false, text),
        }
        repaint();
    });
    if let Err(e) = spawned {
        job.finish(false, e.to_string());
    }
    job
}

fn push(link: &Arc<HostLink>, plan: &PushPlan, job: &Job, repaint: &(dyn Fn() + Send + Sync)) -> Result<(bool, String), String> {
    let conn = link.connection().ok_or_else(|| format!("{} is not connected.", link.entry.name))?;
    let b = &plan.bundle;
    job.set(|s| {
        s.stage = "Checking the files".into();
        s.total_bytes = b.len;
    });
    let sha = sha_of_range(&b.path, b.offset, b.len).map_err(|e| format!("{}: {e}", b.path.display()))?;
    let before = conn.request("update.status", json!({})).wait(Duration::from_secs(15)).ok().and_then(|v| v["version"].as_str().map(String::from));

    // the client update first (small): it is applied together with the build
    let mut with_client = None;
    if let Some(p) = &plan.client {
        let size = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?.len();
        let csha = sha_of_range(p, 0, size).map_err(|e| e.to_string())?;
        job.set(|s| s.stage = "Sending the client update".into());
        let src = Range::open(p, 0, size).map_err(|e| e.to_string())?;
        let t = conn.upload("update.upload", json!({"size": size, "sha256": csha, "kind": "client_mcu"}), src, size);
        job.run_transfer(t, 0, repaint).map_err(|e| format!("The host refused the client update: {}", remote_text(&e)))?;
        with_client = Some(csha);
    }

    job.set(|s| {
        s.stage = "Sending the build".into();
        s.done_bytes = 0;
        s.total_bytes = b.len;
    });
    let src = Range::open(&b.path, b.offset, b.len).map_err(|e| format!("{}: {e}", b.path.display()))?;
    let t = conn.upload("update.upload", json!({"size": b.len, "sha256": sha, "kind": "server"}), src, b.len);
    let up = job.run_transfer(t, 0, repaint).map_err(|e| match e {
        Error::Cancelled => "Cancelled. The part that arrived is kept: pushing again continues from there.".to_string(),
        e => format!("The host refused the build: {}", remote_text(&e)),
    })?;
    let version = up["version"].as_str().unwrap_or(&b.version).to_string();

    job.set(|s| s.stage = if plan.when == "now" { "Applying: the servers stop, the build is swapped, the servers start".into() } else { "Applying".into() });
    let mut args = json!({"sha256": sha, "when": plan.when, "allow_older": plan.allow_older});
    if let Some(c) = with_client {
        args["with_client"] = json!(c);
    }
    let r = conn.request("update.apply", args).wait(Duration::from_secs(15 * 60)).map_err(|e| format!("The update was not applied: {}", remote_text(&e)))?;
    Ok(describe_apply(&r, before.as_deref(), &version))
}

/// The line the Host tab shows after `update.apply`; the bool = good news.
pub fn describe_apply(r: &Value, before: Option<&str>, pushed: &str) -> (bool, String) {
    if r["rolled_back"] == true {
        let why = r["reason"].as_str().unwrap_or("a server did not start");
        return (false, format!("Rolled back: {why}. The host runs {} again.", before.unwrap_or("the earlier build")));
    }
    if r["unchanged"] == true {
        return (true, format!("The host runs {pushed} already."));
    }
    let from = before.map(|v| format!("{v} -> ")).unwrap_or_default();
    if r["when"] == "next_start" {
        return (true, format!("Build {from}{pushed} is ready: it is used from the next server start."));
    }
    let mut t = format!("Updated {from}{pushed}.");
    match r["servers"].as_array().filter(|a| !a.is_empty()) {
        Some(s) if r["verified"] == true => t.push_str(&format!(" {} server(s) restarted and running.", s.len())),
        Some(_) => t.push_str(" The servers are still starting."),
        None => {}
    }
    if r["agent_restart"] == true {
        t.push_str(" The agent restarts to run its new program; the link reconnects by itself.");
    }
    (true, t)
}

// ---- a backup download ----

/// Downloads `backups/<server>/<file>` into `dest` (`dest.part` while it runs: starting the download again continues from the part). The finished
/// file is checked against the host's sha256.
pub fn start_download(link: &Arc<HostLink>, server: &str, file: &str, dest: PathBuf, total: u64) -> Job {
    let job = Job::new(file);
    job.set(|s| {
        s.stage = "Downloading".into();
        s.total_bytes = total;
    });
    let (j, link, server, file) = (job.clone(), link.clone(), server.to_string(), file.to_string());
    let spawned = std::thread::Builder::new().name("remote-download".into()).spawn(move || {
        let repaint = || link.repaint();
        match download(&link, &server, &file, &dest, &j, &repaint) {
            Ok(()) => j.finish(true, format!("Saved {}", dest.display())),
            Err(text) => j.finish(false, text),
        }
        repaint();
    });
    if let Err(e) = spawned {
        job.finish(false, e.to_string());
    }
    job
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn download(link: &Arc<HostLink>, server: &str, file: &str, dest: &Path, job: &Job, repaint: &(dyn Fn() + Send + Sync)) -> Result<(), String> {
    let conn = link.connection().ok_or_else(|| format!("{} is not connected.", link.entry.name))?;
    let part = part_path(dest);
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let sink = std::fs::OpenOptions::new().create(true).append(true).open(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    job.set(|s| s.done_bytes = have);
    let t = conn.download("fs.read", json!({"server": server, "root": "backups", "path": file, "offset": have}), sink);
    let end = job.run_transfer(t, have, repaint).map_err(|e| match e {
        Error::Cancelled => "Cancelled. Downloading it again continues from the part that is saved.".to_string(),
        // an offset beyond the end (a shorter file of the same name): start over
        Error::Remote { code, .. } if code == "bad_args" => {
            let _ = std::fs::remove_file(&part);
            "The file on the host changed: try again.".to_string()
        }
        e => remote_text(&e),
    })?;
    let want = end["sha256"].as_str().unwrap_or("");
    let got = sha_of_range(&part, 0, std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0)).map_err(|e| e.to_string())?;
    if !want.is_empty() && !want.eq_ignore_ascii_case(&got) {
        let _ = std::fs::remove_file(&part);
        return Err("The download is damaged (checksum): try again.".into());
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&part, dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(())
}

// ------------------------------------------------------------------------------------------------ the schedule

/// `server.config.set` arguments for the backup schedule form; `Err` = what is wrong with it.
pub fn schedule_args(server: &str, every_hours: u32, at: &str, keep: u32, only_if_played: bool) -> Result<Value, String> {
    let at = at.trim();
    let ok_clock = at.split_once(':').is_some_and(|(h, m)| h.len() <= 2 && m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60));
    if !ok_clock {
        return Err("The time is hours and minutes like 04:00.".into());
    }
    if !(1..=24 * 30).contains(&every_hours) {
        return Err("Every: 1 to 720 hours.".into());
    }
    if !(1..=1000).contains(&keep) {
        return Err("Keep: 1 to 1000 backups.".into());
    }
    Ok(json!({"server": server, "backup": {"every_hours": every_hours, "at": format!("{:0>5}", at), "keep": keep, "only_if_played": only_if_played}}))
}
