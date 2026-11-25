//! INST-1: the delta update of the whole suite. Given the install folder and a verified [`SuiteVerified`] manifest, [`plan`] says which files
//! differ (by size, then sha256), [`update`] downloads only those blobs from `<base>/files/<sha256>` (plain HTTP, resumable with `Range`), checks
//! each against the signed hash, stages them in `<install>/.staging/`, swaps them in with [`crate::swap::apply_files`] (all or nothing: any
//! failure puts the old files back) and deletes the files the new manifest no longer has. `data/` is never read, written or deleted.
//!
//! The host (INST-2, the Server Manager) serves `/manifest.json`, `/manifest.sig` and `/files/<sha256>`; [`fetch_manifest`] reads the first two.
//! A running executable cannot be overwritten on Windows but can be renamed, which is what the swap does; the launcher's own file is best left to
//! INST-3's self-update step: pass its path in `defer` and it stays staged (reported in [`Report::deferred`]).

use crate::sha::hex;
use crate::suite::{self, SuiteFile, SuiteManifest, SuiteVerified, DATA_DIR, STAGING_DIR};
use crate::{addr, bundle, swap, UpdateError};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const IO_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Tries per blob (each resumes where the last stopped).
const ATTEMPTS: u32 = 4;

/// The port of the build host (the Server Manager's) when an address has none.
pub const DEFAULT_PORT: u16 = 25580;

/// What an update would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// New or different files (to fetch and swap in).
    pub changed: Vec<SuiteFile>,
    /// Files already right.
    pub unchanged: usize,
    /// Files of the installed suite that the new manifest no longer has (deleted at the end).
    pub remove: Vec<String>,
}

impl Plan {
    /// The distinct blobs to download.
    pub fn blobs(&self) -> Vec<&SuiteFile> {
        let mut seen = BTreeSet::new();
        self.changed.iter().filter(|f| seen.insert(f.sha256.as_str())).collect()
    }

    pub fn download_bytes(&self) -> u64 {
        self.blobs().iter().map(|f| f.size).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.remove.is_empty()
    }
}

fn local_path(install: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(install.to_path_buf(), |p, c| p.join(c))
}

/// Whether the installed file at `rel` is the manifest's (size first, so only equal-sized files are hashed).
pub fn is_current(install: &Path, f: &SuiteFile) -> bool {
    let p = local_path(install, &f.path);
    match std::fs::metadata(&p) {
        Ok(md) if md.is_file() && md.len() == f.size => bundle::file_sha256(&p).map(|h| hex(&h) == f.sha256).unwrap_or(false),
        _ => false,
    }
}

/// What differs between `install` and the manifest. A file to remove is one the install RECORD (the suite as last installed, verified with
/// `pubkey`) lists and the manifest does not: without a record nothing is removed, so a file the user (or the uninstaller) put there is safe.
pub fn plan(install: &Path, manifest: &SuiteManifest, pubkey: Option<&[u8; 32]>) -> Plan {
    let mut p = Plan::default();
    for f in &manifest.files {
        if is_current(install, f) {
            p.unchanged += 1;
        } else {
            p.changed.push(f.clone());
        }
    }
    if let Some(old) = suite::read_installed(install, pubkey) {
        let keep: BTreeSet<String> = manifest.files.iter().map(|f| f.path.to_ascii_lowercase()).collect();
        p.remove = old.manifest.files.iter().filter(|f| !keep.contains(&f.path.to_ascii_lowercase())).map(|f| f.path.clone()).collect();
    }
    p
}

// ---- HTTP (plain, std only) ----

struct Base {
    hostport: String,
    prefix: String,
}

fn parse_base(base: &str) -> Result<Base, UpdateError> {
    let b = base.trim();
    if b.starts_with("https://") {
        return Err(UpdateError::Refused("the update host is plain http (https is not supported)".into()));
    }
    let b = b.strip_prefix("http://").unwrap_or(b);
    let (hp, prefix) = match b.find('/') {
        Some(i) => (&b[..i], b[i..].trim_end_matches('/')),
        None => (b, ""),
    };
    if hp.is_empty() {
        return Err(UpdateError::Server("no update address".into()));
    }
    // (a host without a port means the build host's port, the same as the launcher's `base_url` and the setup: installer audit 2026-11-22, finding 5)
    let has_port = if hp.starts_with('[') { hp.contains("]:") } else { hp.matches(':').count() == 1 };
    let hostport = if has_port { hp.to_string() } else { format!("{hp}:{DEFAULT_PORT}") };
    Ok(Base { hostport, prefix: prefix.to_string() })
}

struct Response {
    status: u16,
    content_length: Option<u64>,
    /// First byte of a 206's range.
    range_start: Option<u64>,
    body: BufReader<TcpStream>,
}

fn http_get(base: &Base, path: &str, from: Option<u64>) -> Result<Response, UpdateError> {
    let stream = addr::connect(&base.hostport, CONNECT_TIMEOUT).map_err(UpdateError::Unreachable)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut req = format!("GET {}{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: mc-rs-updater\r\nAccept-Encoding: identity\r\n", base.prefix, path, base.hostport);
    if let Some(f) = from {
        req.push_str(&format!("Range: bytes={f}-\r\n"));
    }
    req.push_str("\r\n");
    (&stream).write_all(req.as_bytes())?;
    let mut body = BufReader::with_capacity(1 << 16, stream);
    let mut line = String::new();
    body.by_ref().take(8192).read_line(&mut line)?;
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok()).ok_or_else(|| UpdateError::Server(format!("bad answer {:?}", line.trim())))?;
    let (mut content_length, mut range_start) = (None, None);
    for _ in 0..64 {
        line.clear();
        body.by_ref().take(8192).read_line(&mut line)?;
        let l = line.trim();
        if l.is_empty() {
            return Ok(Response { status, content_length, range_start, body });
        }
        if let Some((k, v)) = l.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "content-length" => content_length = v.parse().ok(),
                // "bytes 100-199/200"
                "content-range" => range_start = v.strip_prefix("bytes ").and_then(|r| r.split('-').next()).and_then(|s| s.parse().ok()),
                "transfer-encoding" if !v.eq_ignore_ascii_case("identity") => return Err(UpdateError::Server("the host answers chunked (not supported)".into())),
                _ => {}
            }
        }
    }
    Err(UpdateError::Server("too many headers".into()))
}

fn get_small(base: &Base, path: &str, max: u64) -> Result<Vec<u8>, UpdateError> {
    let mut r = http_get(base, path, None)?;
    if r.status != 200 {
        return Err(UpdateError::Server(format!("{path}: HTTP {}", r.status)));
    }
    if r.content_length.is_some_and(|n| n > max) {
        return Err(UpdateError::Server(format!("{path}: too large")));
    }
    let mut v = Vec::new();
    (&mut r.body).take(max + 1).read_to_end(&mut v)?;
    if v.len() as u64 > max || r.content_length.is_some_and(|n| n != v.len() as u64) {
        return Err(UpdateError::Server(format!("{path}: wrong length")));
    }
    Ok(v)
}

/// Fetches `<base>/manifest.json` and `<base>/manifest.sig` and verifies them with `pubkey`. A signature that does not match is fetched once more
/// (both files): a Publish between the two requests gives a manifest and a signature of different builds, which is no tampering (update audit
/// 2026-11-16, finding 13).
pub fn fetch_manifest(base: &str, pubkey: Option<&[u8; 32]>) -> Result<SuiteVerified, UpdateError> {
    if pubkey.is_none() {
        return Err(UpdateError::NoPublicKey);
    }
    let b = parse_base(base)?;
    let mut retried = false;
    loop {
        let m = get_small(&b, "/manifest.json", suite::MAX_MANIFEST_BYTES)?;
        let s = get_small(&b, "/manifest.sig", 64)?;
        match suite::verify(&m, &s, pubkey) {
            Err(UpdateError::BadSignature) if !retried => retried = true,
            r => return r,
        }
    }
}

// ---- the update lock and the free-space rule ----

/// The lock of a running update: `.staging/update.lock`, held open for the whole update. On Windows the file is opened with no sharing, so a second
/// launcher (or the elevated step) cannot open it while the first runs, and the OS frees it when the process dies (no stale lock); elsewhere it is a
/// `create_new` file that goes with the guard and counts as stale after [`STALE_LOCK`].
pub struct UpdateLock {
    file: Option<File>,
    path: PathBuf,
}

/// A lock file (non-Windows kind) older than this belongs to a dead process.
#[cfg(not(windows))]
const STALE_LOCK: Duration = Duration::from_secs(6 * 3600);
pub const LOCK_FILE: &str = "update.lock";

impl UpdateLock {
    /// Takes the lock of `install`'s update, or says another update of this folder is running.
    pub fn acquire(install: &Path) -> Result<UpdateLock, UpdateError> {
        let dir = install.join(STAGING_DIR);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(LOCK_FILE);
        let busy = || UpdateError::Refused("another update of this folder is already running (another launcher window?)".into());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // (share_mode 0: no other open of the file while this handle lives)
            match OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(&path) {
                Ok(f) => Ok(UpdateLock { file: Some(f), path }),
                Err(e) if swap::is_busy_error(&e) => Err(busy()),
                Err(e) => Err(e.into()),
            }
        }
        #[cfg(not(windows))]
        {
            if std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > STALE_LOCK) {
                let _ = std::fs::remove_file(&path);
            }
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(f) => Ok(UpdateLock { file: Some(f), path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(busy()),
                Err(e) => Err(e.into()),
            }
        }
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The free-space rule: `needed` bytes plus 10 % must fit in `free` (None = unknown: not checked).
pub fn check_space(needed: u64, free: Option<u64>, dir: &Path) -> Result<(), UpdateError> {
    let need = needed + needed / 10;
    match free {
        Some(f) if f < need => {
            let mb = |b: u64| b.div_ceil(1 << 20);
            let drive = dir.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).filter(|d| !d.is_empty()).unwrap_or_else(|| "the install drive".into());
            Err(UpdateError::Refused(format!("the update needs {} MB free on {drive} (only {} MB are free); free some space and try again", mb(need), mb(f))))
        }
        _ => Ok(()),
    }
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()).unwrap_or(0)
}

// ---- the update ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    Installing,
    Done,
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub phase: Phase,
    /// Bytes of the blobs to download that are in place so far, and all of them.
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// The file being fetched (its path in the suite).
    pub file: String,
}

/// What an update did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub installed: usize,
    pub unchanged: usize,
    pub removed: Vec<String>,
    /// Files that stay staged for INST-3's self-update step (the `defer` list); `.staging` is kept for them.
    pub deferred: Vec<String>,
    /// Old copies of replaced files that could not be deleted yet (the file was running); the next start cleans them.
    pub old_left: Vec<PathBuf>,
    /// Files to remove that could not be deleted.
    pub undeleted: Vec<String>,
    pub bytes_downloaded: u64,
    /// The files are installed but the install record could not be written (why); the launcher says so and writes it at its next start.
    pub record_error: Option<String>,
}

fn cancelled(c: &AtomicBool) -> Result<(), UpdateError> {
    if c.load(Ordering::Relaxed) {
        Err(UpdateError::Cancelled)
    } else {
        Ok(())
    }
}

/// Downloads one blob into `blob` (through `blob.part`, continued with `Range` when a partial file is there) and checks its hash.
fn fetch_blob(base: &Base, f: &SuiteFile, blob: &Path, cancel: &AtomicBool, on_bytes: &mut dyn FnMut(u64)) -> Result<(), UpdateError> {
    let part = blob.with_extension("part");
    let mut last: Option<UpdateError> = None;
    for _ in 0..ATTEMPTS {
        cancelled(cancel)?;
        let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if have > f.size {
            let _ = std::fs::remove_file(&part);
            have = 0;
        }
        if have < f.size {
            match download_into(base, f, &part, have, cancel, on_bytes) {
                Ok(()) => {}
                Err(UpdateError::Cancelled) => return Err(UpdateError::Cancelled),
                Err(e @ (UpdateError::Io(_) | UpdateError::Unreachable(_))) => {
                    last = Some(e);
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        // (complete: the signed hash decides; a damaged blob is deleted, never kept for the next try)
        let got = bundle::file_sha256(&part)?;
        if hex(&got) != f.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(UpdateError::Hash(format!("{} does not match its hash", f.path)));
        }
        std::fs::rename(&part, blob)?;
        return Ok(());
    }
    Err(last.unwrap_or_else(|| UpdateError::Server(format!("{}: could not be downloaded", f.path))))
}

fn download_into(base: &Base, f: &SuiteFile, part: &Path, have: u64, cancel: &AtomicBool, on_bytes: &mut dyn FnMut(u64)) -> Result<(), UpdateError> {
    let mut r = http_get(base, &format!("/files/{}", f.sha256), (have > 0).then_some(have))?;
    let (start, remaining) = match r.status {
        206 if r.range_start == Some(have) => (have, f.size - have),
        200 => (0, f.size),
        // (the host ignores or refuses the range: start over)
        206 | 416 => {
            let _ = std::fs::remove_file(part);
            return Err(UpdateError::Io("the host did not honour the range; starting over".into()));
        }
        404 => return Err(UpdateError::Server(format!("{}: the host no longer has it (its build changed?)", f.path))),
        s => return Err(UpdateError::Server(format!("{}: HTTP {s}", f.path))),
    };
    if r.content_length.is_some_and(|n| n != remaining) {
        return Err(UpdateError::Server(format!("{}: the host sends {:?} bytes, expected {remaining}", f.path, r.content_length)));
    }
    let mut out = if start == 0 { File::create(part)? } else { OpenOptions::new().append(true).open(part)? };
    if start == 0 && have > 0 {
        // (a full answer to a ranged request: what was counted for the partial file is counted again below)
        on_bytes(0);
    }
    let mut buf = vec![0u8; 1 << 16];
    let mut left = remaining;
    while left > 0 {
        cancelled(cancel)?;
        let want = buf.len().min(left as usize);
        let n = match r.body.read(&mut buf[..want]) {
            Ok(0) => return Err(UpdateError::Io(format!("{}: the connection closed early", f.path))),
            Ok(n) => n,
            Err(e) => return Err(e.into()),
        };
        out.write_all(&buf[..n])?;
        left -= n as u64;
        on_bytes(n as u64);
    }
    out.flush()?;
    Ok(())
}

/// Updates `install` to the verified manifest `v` fetched from `base` (`http://host:port[/prefix]`). `defer` are manifest paths to leave staged
/// (INST-3's launcher self-update). The install is either completely updated or as it was; the staged downloads of a failed run stay for the
/// resume. `pubkey` reads the install record (which files were ours).
pub fn update(
    install: &Path,
    base: &str,
    v: &SuiteVerified,
    pubkey: Option<&[u8; 32]>,
    defer: &[String],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<Report, UpdateError> {
    update_with(install, base, v, pubkey, defer, cancel, progress, &|_| false, &mut swap::place)
}

/// [`update`] with the install rule: `in_use` tells whether an executable file runs; right before the swap (after the download, which can take
/// minutes) none of the suite's programs may run, else nothing is installed.
#[allow(clippy::too_many_arguments)]
pub fn update_guarded(
    install: &Path,
    base: &str,
    v: &SuiteVerified,
    pubkey: Option<&[u8; 32]>,
    defer: &[String],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
    in_use: &dyn Fn(&Path) -> bool,
) -> Result<Report, UpdateError> {
    update_with(install, base, v, pubkey, defer, cancel, progress, in_use, &mut swap::place)
}

/// The programs of the suite besides the launcher: (name shown, file stem). A running one blocks an update of this install.
pub const APPS: [(&str, &str); 4] = [("the game (mc-client)", "mc-client"), ("the Server Manager", "mc-server-manager"), ("World Studio", "mc-world-studio"), ("the dedicated server (mc_serve)", "mc_serve")];

/// `stem` as the file in the install folder.
pub fn exe_file(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

/// The apps of `install` that are running now (the names to show).
pub fn running_apps(install: &Path, in_use: &dyn Fn(&Path) -> bool) -> Vec<&'static str> {
    APPS.iter().filter(|(_, stem)| in_use(&install.join(exe_file(stem)))).map(|(name, _)| *name).collect()
}

fn refuse_if_running(install: &Path, in_use: &dyn Fn(&Path) -> bool) -> Result<(), UpdateError> {
    let running = running_apps(install, in_use);
    if running.is_empty() {
        Ok(())
    } else {
        Err(UpdateError::Refused(blocked_text(&running)))
    }
}

/// The sentence for an install that cannot be touched while `running` run.
pub fn blocked_text(running: &[&str]) -> String {
    format!("Close {} to install the update.", running.join(", "))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_with(
    install: &Path,
    base: &str,
    v: &SuiteVerified,
    pubkey: Option<&[u8; 32]>,
    defer: &[String],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
    in_use: &dyn Fn(&Path) -> bool,
    place_file: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<Report, UpdateError> {
    let base = parse_base(base)?;
    // (one update per folder: a second launcher window cannot start another into the same .staging)
    let lock = UpdateLock::acquire(install)?;
    let r = run_locked(install, &base, v, pubkey, defer, cancel, progress, in_use, place_file);
    drop(lock);
    if let Ok(rep) = &r {
        // (after the lock is released: its open file would keep the folder from being deleted)
        let staging = install.join(STAGING_DIR);
        let _ = std::fs::remove_dir_all(if rep.deferred.is_empty() { staging } else { staging.join("blobs") });
    }
    r
}

/// Steps 2 and 3 of an update: lays the staged blobs out under their paths in `files_dir` (a blob used by one path is moved, by several is copied) and
/// swaps the files that are not deferred into the install (all or nothing). Returns (installed now, deferred).
#[allow(clippy::too_many_arguments)]
fn lay_out_and_swap(
    install: &Path,
    p: &Plan,
    blobs_dir: &Path,
    files_dir: &Path,
    defer: &[String],
    cancel: &AtomicBool,
    in_use: &dyn Fn(&Path) -> bool,
    place_file: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(Vec<SuiteFile>, Vec<SuiteFile>), UpdateError> {
    let _ = std::fs::remove_dir_all(files_dir);
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &p.changed {
        *uses.entry(f.sha256.as_str()).or_default() += 1;
    }
    for f in &p.changed {
        let dst = local_path(files_dir, &f.path);
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let blob = blobs_dir.join(&f.sha256);
        let n = uses.get_mut(f.sha256.as_str()).expect("counted");
        *n -= 1;
        if *n == 0 {
            std::fs::rename(&blob, &dst).or_else(|_| std::fs::copy(&blob, &dst).map(|_| ()))?;
        } else {
            std::fs::copy(&blob, &dst)?;
        }
    }
    // (checked again right before the swap: laying the files out took a moment too)
    cancelled(cancel)?;
    refuse_if_running(install, in_use)?;
    let defer_lc: BTreeSet<String> = defer.iter().map(|d| d.to_ascii_lowercase()).collect();
    let (now, later): (Vec<&SuiteFile>, Vec<&SuiteFile>) = p.changed.iter().partition(|f| !defer_lc.contains(&f.path.to_ascii_lowercase()));
    for f in &now {
        if let Some(dir) = local_path(install, &f.path).parent() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let names: Vec<String> = now.iter().map(|f| f.path.clone()).collect();
    swap::apply_files(install, files_dir, &names, place_file)?;
    Ok((now.into_iter().cloned().collect(), later.into_iter().cloned().collect()))
}

/// Moves laid-out files of `files_dir` back to `blobs_dir/<sha256>` where the blob is missing (the size must match; the hash is checked when the blob
/// is used). Used after a failed swap and for what an earlier run (a crash) left laid out, so the download is not repeated.
/// Deletes what is in `blobs_dir` and is neither a blob of `changed` nor its `.part` file.
fn drop_unneeded_blobs(blobs_dir: &Path, changed: &[SuiteFile]) {
    let wanted: BTreeSet<&str> = changed.iter().map(|f| f.sha256.as_str()).collect();
    let Ok(rd) = std::fs::read_dir(blobs_dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let stem = name.strip_suffix(".part").unwrap_or(&name);
        if !wanted.contains(stem) && e.metadata().is_ok_and(|m| m.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn restage(files_dir: &Path, blobs_dir: &Path, changed: &[SuiteFile]) {
    for f in changed {
        let blob = blobs_dir.join(&f.sha256);
        let laid = local_path(files_dir, &f.path);
        if blob.exists() || !std::fs::metadata(&laid).is_ok_and(|m| m.is_file() && m.len() == f.size) {
            continue;
        }
        let _ = std::fs::create_dir_all(blobs_dir);
        if std::fs::rename(&laid, &blob).is_err() {
            let _ = std::fs::copy(&laid, &blob).and_then(|_| std::fs::remove_file(&laid));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_locked(
    install: &Path,
    base: &Base,
    v: &SuiteVerified,
    pubkey: Option<&[u8; 32]>,
    defer: &[String],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
    in_use: &dyn Fn(&Path) -> bool,
    place_file: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<Report, UpdateError> {
    // (a swap of an earlier run that was killed is undone first, under the lock we hold: the files it had placed return to .staging/files)
    if !swap::recover_unlocked(install) {
        return Err(UpdateError::Io("an earlier interrupted update could not be undone yet; close the programs of the suite and try again".into()));
    }
    let p = plan(install, &v.manifest, pubkey);
    let staging = install.join(STAGING_DIR);
    let blobs_dir = staging.join("blobs");
    let files_dir = staging.join("files");
    let total = p.download_bytes();
    let mut report = Report { unchanged: p.unchanged, ..Report::default() };
    let mut done = 0u64;
    let mut cur = String::new();
    let emit = |phase: Phase, done: u64, file: &str, progress: &mut dyn FnMut(&Progress)| {
        progress(&Progress { phase, bytes_done: done, bytes_total: total, file: file.to_string() });
    };
    if !p.changed.is_empty() {
        std::fs::create_dir_all(&blobs_dir)?;
        // (files an earlier failed or killed run had laid out are blobs again, and the stale copy is deleted before it is counted)
        restage(&files_dir, &blobs_dir, &p.changed);
        let _ = std::fs::remove_dir_all(&files_dir);
        // (blobs and half downloads of an earlier plan that this one does not name are deleted: they would count as "already staged" below, and one
        // failed attempt per superseded build would pile up; suite publishing audit 2026-11-25 S3)
        drop_unneeded_blobs(&blobs_dir, &p.changed);
        // (what is already staged does not count again: a resumed download needs only the rest)
        let staged = dir_bytes(&blobs_dir);
        check_space(total.saturating_sub(staged), crate::sysutil::free_space(install), install)?;
    }
    // 1. every distinct blob, verified, in .staging/blobs/<sha256>
    for f in p.blobs() {
        cancelled(cancel)?;
        cur = f.path.clone();
        let blob = blobs_dir.join(&f.sha256);
        if blob.is_file() && std::fs::metadata(&blob).map(|m| m.len() == f.size).unwrap_or(false) && bundle::file_sha256(&blob).map(|h| hex(&h) == f.sha256).unwrap_or(false) {
            done += f.size;
            emit(Phase::Downloading, done, &cur, progress);
            continue;
        }
        let _ = std::fs::remove_file(&blob);
        let part_have = std::fs::metadata(blob.with_extension("part")).map(|m| m.len()).unwrap_or(0).min(f.size);
        done += part_have;
        emit(Phase::Downloading, done, &cur, progress);
        let before = done;
        let mut got = 0u64;
        fetch_blob(base, f, &blob, cancel, &mut |n| {
            if n == 0 {
                // restart from zero: take back what was counted for the partial file
                done = before - part_have;
                got = 0;
            } else {
                done += n;
                got += n;
            }
            emit(Phase::Downloading, done, &cur, progress);
        })?;
        done = before - part_have + f.size;
        report.bytes_downloaded += got;
        emit(Phase::Downloading, done, &cur, progress);
    }
    // The download took a while (minutes): no program of the suite may have started meanwhile (a running exe over half-replaced files, or a swap
    // that fails with "access denied"). Nothing is changed yet when this refuses, and the blobs stay staged for the next try.
    cancelled(cancel)?;
    refuse_if_running(install, in_use)?;
    // 2. + 3. lay the blobs out and swap them in. A failure from here on (a locked file, an app started meanwhile, a cancel) leaves the old install, and
    // the downloaded files go back into blobs/ so the next try downloads nothing again (installer audit 2026-11-22, finding 2).
    emit(Phase::Installing, total, &cur, progress);
    let (now, later) = match lay_out_and_swap(install, &p, &blobs_dir, &files_dir, defer, cancel, in_use, place_file) {
        Ok(x) => x,
        Err(e) => {
            restage(&files_dir, &blobs_dir, &p.changed);
            let _ = std::fs::remove_dir_all(&files_dir);
            return Err(e);
        }
    };
    report.installed = now.len();
    report.deferred = later.iter().map(|f| f.path.clone()).collect();
    for f in &now {
        let t = local_path(install, &f.path);
        let mut o = t.as_os_str().to_owned();
        o.push(".old");
        let o = PathBuf::from(o);
        if o.exists() {
            report.old_left.push(o);
        }
    }
    // 4. the files the new suite no longer has (best effort, never under data/)
    for rel in &p.remove {
        if !suite::valid_path(rel) || rel.split('/').next().is_some_and(|c| c.eq_ignore_ascii_case(DATA_DIR)) {
            continue;
        }
        let t = local_path(install, rel);
        match std::fs::remove_file(&t) {
            Ok(()) => {
                report.removed.push(rel.clone());
                // (and the folders it leaves empty, up to the install folder)
                let mut dir = t.parent().map(Path::to_path_buf);
                while let Some(d) = dir {
                    if d == install || std::fs::remove_dir(&d).is_err() {
                        break;
                    }
                    dir = d.parent().map(Path::to_path_buf);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => report.undeleted.push(rel.clone()),
        }
    }
    // The files are new now. A record that cannot be written (disk full right after the swap) is no failure of the update: it is reported, and the next
    // start writes it again ([`suite::write_installed`] is idempotent), installer audit 2026-11-22, finding 7.
    if let Err(e) = suite::write_installed(install, v) {
        report.record_error = Some(e.to_string());
    }
    emit(Phase::Done, total, "", progress);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ed25519;
    use crate::suite::testing::*;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    const SEED: [u8; 32] = [41; 32];

    fn key() -> [u8; 32] {
        ed25519::public_key(&SEED)
    }

    /// A tiny HTTP host on 127.0.0.1 serving a folder laid out like the Server Manager's (`manifest.json`, `manifest.sig`, `files/<sha>`).
    struct Host {
        base: String,
        /// The `Range` header (or "-") of every request for a blob, in order.
        log: Arc<Mutex<Vec<(String, String)>>>,
        stop: Arc<AtomicBool>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl Host {
        /// `corrupt`: blobs (by sha) for which the host sends wrong bytes of the right length.
        fn start(dir: PathBuf, corrupt: Vec<String>) -> Host {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.set_nonblocking(true).unwrap();
            let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
            let log = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (log2, stop2) = (log.clone(), stop.clone());
            let join = std::thread::spawn(move || {
                while !stop2.load(Ordering::Relaxed) {
                    let Ok((mut s, _)) = l.accept() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    s.set_nonblocking(false).unwrap();
                    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut first = String::new();
                    r.read_line(&mut first).unwrap();
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let mut range = None;
                    loop {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap();
                        if h.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            range = v.trim().trim_end_matches('-').parse::<u64>().ok();
                        }
                    }
                    log2.lock().unwrap().push((path.clone(), range.map(|r| r.to_string()).unwrap_or_else(|| "-".into())));
                    let file = dir.join(path.trim_start_matches('/'));
                    let Ok(mut data) = std::fs::read(&file) else {
                        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        continue;
                    };
                    if corrupt.iter().any(|c| path.ends_with(c.as_str())) {
                        data.iter_mut().for_each(|b| *b ^= 0x55);
                    }
                    let _ = match range {
                        Some(from) if (from as usize) <= data.len() => {
                            let part = &data[from as usize..];
                            let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n", part.len(), from, data.len().saturating_sub(1), data.len());
                            s.write_all(head.as_bytes()).and_then(|_| s.write_all(part))
                        }
                        _ => {
                            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
                            s.write_all(head.as_bytes()).and_then(|_| s.write_all(&data))
                        }
                    };
                }
            });
            Host { base, log, stop, join: Some(join) }
        }

        fn blob_requests(&self) -> Vec<(String, String)> {
            self.log.lock().unwrap().iter().filter(|(p, _)| p.starts_with("/files/")).cloned().collect()
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = local_path(root, rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    fn read(root: &Path, rel: &str) -> Option<Vec<u8>> {
        std::fs::read(local_path(root, rel)).ok()
    }

    fn run(install: &Path, host: &Host, v: &SuiteVerified, defer: &[String]) -> Result<Report, UpdateError> {
        update(install, &host.base, v, Some(&key()), defer, &AtomicBool::new(false), &mut |_| {})
    }

    const V1: [(&str, &[u8]); 4] = [("mc-client.exe", b"client v1"), ("mc-launcher.exe", b"launcher v1"), ("vendor-private/a.jar", b"jar-bytes"), ("old/gone.txt", b"gone soon")];
    const V2: [(&str, &[u8]); 4] = [("mc-client.exe", b"client v2 NEW"), ("mc-launcher.exe", b"launcher v1"), ("vendor-private/a.jar", b"jar-bytes"), ("docs/new.txt", b"brand new file")];

    fn install_v1(dir: &Path) -> PathBuf {
        let inst = dir.join("install");
        for (p, d) in V1 {
            put(&inst, p, d);
        }
        write_installed_record(&inst, &V1);
        put(&inst, "data/saves/world/level.dat", b"PRECIOUS");
        put(&inst, "data/options.txt", b"opts");
        inst
    }

    fn write_installed_record(inst: &Path, files: &[(&str, &[u8])]) {
        suite::write_installed(inst, &signed(&SEED, &manifest_for("1", files))).unwrap();
    }

    #[test]
    fn the_plan_skips_unchanged_fetches_changed_and_removes_dropped_files_but_never_data() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        let p = plan(&inst, &m, Some(&key()));
        let changed: Vec<&str> = p.changed.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(changed, ["mc-client.exe", "docs/new.txt"], "a changed and a new file");
        assert_eq!(p.unchanged, 2);
        assert_eq!(p.remove, ["old/gone.txt"]);
        assert_eq!(p.download_bytes(), (b"client v2 NEW".len() + b"brand new file".len()) as u64);
        // same size, different content is detected; an identical install is an empty plan
        put(&inst, "mc-launcher.exe", b"launcher XX");
        assert_eq!(plan(&inst, &m, Some(&key())).changed.len(), 3);
        let same = manifest_for("1", &V1);
        put(&inst, "mc-launcher.exe", b"launcher v1");
        assert!(plan(&inst, &same, Some(&key())).is_empty());
        // without a record nothing is removed (the user's own files in the folder are safe)
        std::fs::remove_file(inst.join(suite::INSTALLED_MANIFEST)).unwrap();
        assert!(plan(&inst, &m, Some(&key())).remove.is_empty());
    }

    #[test]
    fn a_full_update_over_http_fetches_only_what_changed_and_leaves_data_alone() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m2 = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m2, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let fetched = fetch_manifest(&host.base, Some(&key())).unwrap();
        assert_eq!(fetched.manifest, m2);
        let mut last = None;
        let mut phases = vec![];
        let r = update(&inst, &host.base, &fetched, Some(&key()), &[], &AtomicBool::new(false), &mut |p| {
            if phases.last() != Some(&p.phase) {
                phases.push(p.phase);
            }
            last = Some(p.clone());
        })
        .unwrap();
        assert_eq!((r.installed, r.unchanged, r.removed.clone()), (2, 2, vec!["old/gone.txt".to_string()]));
        assert_eq!(phases, [Phase::Downloading, Phase::Installing, Phase::Done]);
        let l = last.unwrap();
        assert_eq!(l.bytes_done, l.bytes_total);
        assert_eq!(l.bytes_total, 27);
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
        assert_eq!(read(&inst, "docs/new.txt").unwrap(), b"brand new file");
        assert_eq!(read(&inst, "mc-launcher.exe").unwrap(), b"launcher v1");
        assert!(read(&inst, "old/gone.txt").is_none());
        assert!(!inst.join("old").exists(), "the empty folder goes too");
        assert_eq!(read(&inst, "data/saves/world/level.dat").unwrap(), b"PRECIOUS");
        assert_eq!(read(&inst, "data/options.txt").unwrap(), b"opts");
        assert!(!inst.join(STAGING_DIR).exists(), "staging is cleaned");
        assert!(!inst.join("mc-client.exe.old").exists());
        // only the two changed blobs were requested
        let reqs = host.blob_requests();
        assert_eq!(reqs.len(), 2, "{reqs:?}");
        // the record now says v2: a second run is a no-op that fetches nothing
        assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "2");
        let again = run(&inst, &host, &fetched, &[]).unwrap();
        assert_eq!((again.installed, again.removed.len()), (0, 0));
        assert_eq!(host.blob_requests().len(), 2);
    }

    #[test]
    fn a_partial_download_is_resumed_with_a_range_request() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let files: [(&str, &[u8]); 2] = [("mc-launcher.exe", b"launcher v1"), ("big.bin", &big)];
        let m = manifest_for("2", &files);
        write_host_dir(&d.path().join("host"), &SEED, &m, &files);
        let host = Host::start(d.path().join("host"), vec![]);
        // an interrupted earlier run left the first 70000 bytes
        let blobs = inst.join(STAGING_DIR).join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        std::fs::write(blobs.join(&m.files[1].sha256).with_extension("part"), &big[..70_000]).unwrap();
        let mut counted = 0u64;
        let r = update(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |p| counted = p.bytes_done).unwrap();
        assert_eq!(read(&inst, "big.bin").unwrap(), big);
        assert_eq!(r.bytes_downloaded, 130_000, "only the rest came over");
        assert_eq!(counted, 200_000);
        let reqs = host.blob_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].1, "70000", "{reqs:?}");
    }

    #[test]
    fn a_complete_blob_in_staging_is_not_fetched_again() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let blobs = inst.join(STAGING_DIR).join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        std::fs::write(blobs.join(&m.files[0].sha256), b"client v2 NEW").unwrap();
        run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(host.blob_requests().len(), 1, "only docs/new.txt");
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
    }

    #[test]
    fn a_hash_mismatch_installs_nothing_and_leaves_the_old_suite_intact() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        // the host sends wrong bytes for the NEW file, after the client binary came over fine
        let bad = m.files[3].sha256.clone();
        let host = Host::start(d.path().join("host"), vec![bad.clone()]);
        let e = run(&inst, &host, &signed(&SEED, &m), &[]).unwrap_err();
        assert!(matches!(e, UpdateError::Hash(_)), "{e}");
        for (p, data) in V1 {
            assert_eq!(read(&inst, p).unwrap(), data, "{p} untouched");
        }
        assert!(read(&inst, "docs/new.txt").is_none());
        assert_eq!(read(&inst, "data/saves/world/level.dat").unwrap(), b"PRECIOUS");
        assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "1", "the record still says v1");
        assert!(!inst.join(STAGING_DIR).join("blobs").join(&bad).exists() && !inst.join(STAGING_DIR).join("blobs").join(format!("{bad}.part")).exists(), "the damaged blob is deleted");
        // the host is fixed: the next run finishes, re-fetching only the bad blob
        drop(host);
        let host = Host::start(d.path().join("host"), vec![]);
        run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(host.blob_requests().len(), 1, "the good blob staged by the failed run is reused");
        assert_eq!(read(&inst, "docs/new.txt").unwrap(), b"brand new file");
    }

    #[test]
    fn a_failure_while_swapping_puts_every_old_file_back() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let calls = AtomicUsize::new(0);
        let e = update_with(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &|_| false, &mut |src, dst| {
            if calls.fetch_add(1, Ordering::Relaxed) == 1 {
                return Err(std::io::Error::other("disk full"));
            }
            swap::place(src, dst)
        })
        .unwrap_err();
        assert!(matches!(e, UpdateError::Io(_)), "{e}");
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        for (p, data) in V1 {
            assert_eq!(read(&inst, p).unwrap(), data, "{p} is back");
        }
        assert!(read(&inst, "docs/new.txt").is_none());
        assert!(read(&inst, "old/gone.txt").is_some(), "nothing is deleted when the swap fails");
        assert_eq!(read(&inst, "data/options.txt").unwrap(), b"opts");
        assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "1");
    }

    /// An update whose swap fails at the second file (after the first was placed).
    fn failed_swap(inst: &Path, host: &Host, m: &SuiteManifest) -> UpdateError {
        let calls = AtomicUsize::new(0);
        update_with(inst, &host.base, &signed(&SEED, m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &|_| false, &mut |src, dst| {
            if calls.fetch_add(1, Ordering::Relaxed) == 1 {
                return Err(std::io::Error::other("access denied"));
            }
            swap::place(src, dst)
        })
        .unwrap_err()
    }

    #[test]
    fn a_swap_that_failed_after_the_layout_keeps_the_download_for_the_retry() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        assert!(matches!(failed_swap(&inst, &host, &m), UpdateError::Io(_)));
        let first = host.blob_requests().len();
        assert_eq!(first, 2, "both changed files were downloaded once");
        // the downloaded files are staged blobs again, not gone with the rolled-back files
        let blobs = inst.join(STAGING_DIR).join("blobs");
        assert_eq!(std::fs::read_dir(&blobs).unwrap().count(), 2, "both blobs are back in blobs/");
        assert!(!inst.join(STAGING_DIR).join("files").exists(), "no stale laid-out copy");
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v1");
        // the retry downloads nothing
        let r = run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(host.blob_requests().len(), first, "the retry fetched 0 blobs");
        assert_eq!(r.bytes_downloaded, 0);
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
        assert_eq!(read(&inst, "docs/new.txt").unwrap(), b"brand new file");
        assert!(!inst.join(STAGING_DIR).exists());
    }

    /// Suite publishing audit 2026-11-25 S3: blobs of an older failed attempt are not "already staged" for a newer build.
    #[test]
    fn staged_files_of_an_older_plan_are_deleted_before_the_space_check() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let blobs = inst.join(STAGING_DIR).join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let (stale, stale_part) = ("ab".repeat(32), "cd".repeat(32));
        std::fs::write(blobs.join(&stale), vec![7u8; 4096]).unwrap();
        std::fs::write(blobs.join(format!("{stale_part}.part")), vec![8u8; 2048]).unwrap();
        assert!(matches!(failed_swap(&inst, &host, &m), UpdateError::Io(_)));
        assert!(!blobs.join(&stale).exists() && !blobs.join(format!("{stale_part}.part")).exists(), "the old plan's files are gone");
        assert_eq!(std::fs::read_dir(&blobs).unwrap().count(), 2, "only the two blobs of this plan stay");
    }

    #[test]
    fn an_app_started_after_the_layout_keeps_the_download_too() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        // (the guard says "not running" for the first look, "running" for the one after the layout)
        let looks = AtomicUsize::new(0);
        let e = update_with(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &|p| p.ends_with(exe_file("mc-client")) && looks.fetch_add(1, Ordering::Relaxed) >= 1, &mut swap::place).unwrap_err();
        assert!(matches!(e, UpdateError::Refused(_)), "{e}");
        let blobs = inst.join(STAGING_DIR).join("blobs");
        assert_eq!(std::fs::read_dir(&blobs).unwrap().count(), 2);
        run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(host.blob_requests().len(), 2, "no second download");
    }

    #[test]
    fn a_killed_update_is_resumed_without_downloading_and_the_swap_is_undone_first() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        // the process dies while the second file is being placed (the first is new, the second is moved aside and missing)
        let calls = AtomicUsize::new(0);
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = update_with(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &|_| false, &mut |src, dst| {
                if calls.fetch_add(1, Ordering::Relaxed) == 1 {
                    panic!("power loss");
                }
                swap::place(src, dst)
            });
        }));
        assert!(died.is_err());
        assert_eq!(host.blob_requests().len(), 2);
        // (the files that were laid out stay in .staging/files; the journal says what the swap had done)
        assert!(inst.join(STAGING_DIR).join(swap::JOURNAL_FILE).is_file());
        run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(host.blob_requests().len(), 2, "the laid-out files are reused: 0 bytes downloaded");
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
        assert_eq!(read(&inst, "docs/new.txt").unwrap(), b"brand new file");
        assert!(read(&inst, "old/gone.txt").is_none());
        assert!(!inst.join(STAGING_DIR).exists());
    }

    #[test]
    fn a_record_that_cannot_be_written_after_the_swap_is_a_warning_not_a_failed_update() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        // a folder where the record's temp file goes: the write fails like a full disk would
        std::fs::create_dir_all(inst.join(format!("{}.tmp", suite::INSTALLED_MANIFEST))).unwrap();
        let r = run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert!(r.record_error.is_some());
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW", "the files are installed");
    }

    #[test]
    fn deferred_files_stay_staged_for_the_self_update_step() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let r = run(&inst, &host, &signed(&SEED, &m), &["mc-client.exe".to_string()]).unwrap();
        assert_eq!(r.deferred, ["mc-client.exe"]);
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v1", "not replaced yet");
        assert_eq!(read(&inst, "docs/new.txt").unwrap(), b"brand new file");
        assert_eq!(std::fs::read(inst.join(STAGING_DIR).join("files").join("mc-client.exe")).unwrap(), b"client v2 NEW");
    }

    #[test]
    fn a_fresh_install_into_an_empty_folder_and_odd_hosts() {
        let d = tempfile::tempdir().unwrap();
        let inst = d.path().join("fresh");
        std::fs::create_dir_all(&inst).unwrap();
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let r = run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!((r.installed, r.unchanged), (4, 0));
        assert_eq!(read(&inst, "vendor-private/a.jar").unwrap(), b"jar-bytes");
        // a host without the blob: a clear error, the install is unchanged
        let inst2 = d.path().join("second");
        std::fs::create_dir_all(&inst2).unwrap();
        std::fs::remove_dir_all(d.path().join("host/files")).unwrap();
        let e = run(&inst2, &host, &signed(&SEED, &m), &[]).unwrap_err();
        assert!(matches!(e, UpdateError::Server(_)), "{e}");
        assert!(std::fs::read_dir(&inst2).unwrap().all(|e| e.unwrap().file_name() == STAGING_DIR));
        // a dead address, https, a forged manifest on the wire
        let dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = dead.local_addr().unwrap().port();
        drop(dead);
        assert!(matches!(fetch_manifest(&format!("http://127.0.0.1:{port}"), Some(&key())), Err(UpdateError::Unreachable(_))));
        assert!(matches!(fetch_manifest("https://example.com", Some(&key())), Err(UpdateError::Refused(_))));
        std::fs::write(d.path().join("host/manifest.json"), b"{}").unwrap();
        assert!(matches!(fetch_manifest(&host.base, Some(&key())), Err(UpdateError::BadSignature)));
        assert!(matches!(fetch_manifest(&host.base, None), Err(UpdateError::NoPublicKey)));
    }

    #[test]
    fn cancel_stops_before_anything_is_installed() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let e = update(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(true), &mut |_| {}).unwrap_err();
        assert!(matches!(e, UpdateError::Cancelled));
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v1");
    }

    #[test]
    fn base_urls_parse() {
        let b = parse_base("minecraft.boak.website:25580").unwrap();
        assert_eq!((b.hostport.as_str(), b.prefix.as_str()), ("minecraft.boak.website:25580", ""));
        let b = parse_base("http://localhost/suite/").unwrap();
        assert_eq!((b.hostport.as_str(), b.prefix.as_str()), ("localhost:25580", "/suite"));
        assert_eq!(parse_base("example.org").unwrap().hostport, "example.org:25580", "no port: the host's default, as in the launcher");
        assert_eq!(parse_base("http://[::1]:25580").unwrap().hostport, "[::1]:25580");
        assert!(parse_base("").is_err());
    }

    #[test]
    fn an_app_started_during_the_download_blocks_the_swap_and_nothing_changes() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        // (the game is started by someone while the blobs come in)
        let started = AtomicBool::new(false);
        let e = update_with(
            &inst,
            &host.base,
            &signed(&SEED, &m),
            Some(&key()),
            &[],
            &AtomicBool::new(false),
            &mut |p| {
                if p.phase == Phase::Downloading {
                    started.store(true, Ordering::Relaxed);
                }
            },
            &|p| started.load(Ordering::Relaxed) && p.ends_with(exe_file("mc-client")),
            &mut swap::place,
        )
        .unwrap_err();
        assert!(matches!(&e, UpdateError::Refused(t) if t.contains("the game") && t.starts_with("Close ")), "{e}");
        for (p, data) in V1 {
            assert_eq!(read(&inst, p).unwrap(), data, "{p} is untouched");
        }
        assert!(read(&inst, "docs/new.txt").is_none());
        assert_eq!(suite::read_installed(&inst, Some(&key())).unwrap().manifest.version, "1", "no new record");
        assert!(!inst.join(STAGING_DIR).join(LOCK_FILE).exists(), "the lock is released");
        // the app is closed: the next try goes through (the staged blobs are not downloaded again)
        let r = update_guarded(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &|_| false).unwrap();
        assert_eq!(r.bytes_downloaded, 0, "the first run's blobs were kept");
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
    }

    #[test]
    fn a_second_update_of_the_same_folder_is_refused_while_the_first_holds_the_lock() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        write_host_dir(&d.path().join("host"), &SEED, &m, &V2);
        let host = Host::start(d.path().join("host"), vec![]);
        let first = UpdateLock::acquire(&inst).unwrap();
        assert!(matches!(UpdateLock::acquire(&inst), Err(UpdateError::Refused(t)) if t.contains("already running")));
        let e = run(&inst, &host, &signed(&SEED, &m), &[]).unwrap_err();
        assert!(matches!(&e, UpdateError::Refused(t) if t.contains("already running")), "{e}");
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v1", "the second update touched nothing");
        assert!(host.blob_requests().is_empty(), "and downloaded nothing");
        drop(first);
        run(&inst, &host, &signed(&SEED, &m), &[]).unwrap();
        assert_eq!(read(&inst, "mc-client.exe").unwrap(), b"client v2 NEW");
        assert!(!inst.join(STAGING_DIR).exists(), "the finished update leaves no lock or staging behind");
    }

    #[test]
    fn a_stale_lock_file_of_a_dead_process_does_not_block() {
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        // (windows: an unheld file is no lock; elsewhere only an old file counts as stale, so an old mtime is set)
        put(&inst, ".staging/update.lock", b"");
        #[cfg(not(windows))]
        {
            let f = std::fs::OpenOptions::new().write(true).open(inst.join(".staging/update.lock")).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(7 * 3600)).unwrap();
        }
        assert!(UpdateLock::acquire(&inst).is_ok());
    }

    #[test]
    fn the_free_space_rule_asks_for_the_download_plus_ten_percent() {
        let dir = Path::new("D:/games/mc");
        assert!(check_space(100 << 20, Some(111 << 20), dir).is_ok());
        let e = check_space(100 << 20, Some(109 << 20), dir).unwrap_err().to_string();
        assert!(e.contains("110 MB free on") && e.contains("109 MB are free"), "{e}");
        assert!(check_space(100 << 20, None, dir).is_ok(), "unknown free space is not a refusal");
        assert!(check_space(0, Some(0), dir).is_ok(), "nothing to download needs nothing");
    }

    #[test]
    fn a_manifest_and_signature_of_two_builds_is_fetched_once_more_before_it_is_tampering() {
        let (m1, m2) = (manifest_for("1", &V1), manifest_for("2", &V2));
        let (good, good_sig) = sign(&SEED, &m2);
        let (_, stale_sig) = sign(&SEED, &m1);
        for (stale_rounds, ok) in [(1usize, true), (2, false)] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap();
            let base = format!("http://{addr}");
            let good = good.clone();
            let server = std::thread::spawn(move || {
                let (mut sigs, mut manifests) = (0usize, 0usize);
                // (a publish landed between the two requests of the first round: the signature is the old build's)
                for _ in 0..4 {
                    let Ok((mut s, _)) = l.accept() else { break };
                    let mut first = String::new();
                    BufReader::new(s.try_clone().unwrap()).read_line(&mut first).unwrap();
                    if first.is_empty() {
                        break;
                    }
                    let body: Vec<u8> = if first.contains("manifest.json") {
                        manifests += 1;
                        good.clone()
                    } else {
                        sigs += 1;
                        if sigs <= stale_rounds { stale_sig.to_vec() } else { good_sig.to_vec() }
                    };
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                    let _ = s.write_all(&body);
                }
                manifests
            });
            let r = fetch_manifest(&base, Some(&key()));
            assert_eq!(r.is_ok(), ok, "{r:?}");
            if !ok {
                assert!(matches!(r, Err(UpdateError::BadSignature)));
            }
            // (an empty connection ends the accept loop of the shorter round)
            let _ = std::net::TcpStream::connect(addr);
            assert_eq!(server.join().unwrap(), 2, "exactly one retry");
        }
    }
}
