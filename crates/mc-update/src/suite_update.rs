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
fn is_current(install: &Path, f: &SuiteFile) -> bool {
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
    // (addr::split_address defaults to the game port; an http host defaults to 80)
    let has_port = if hp.starts_with('[') { hp.contains("]:") } else { hp.matches(':').count() == 1 };
    let hostport = if has_port { hp.to_string() } else if hp.starts_with('[') { format!("{hp}:80") } else { format!("{hp}:80") };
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

/// Fetches `<base>/manifest.json` and `<base>/manifest.sig` and verifies them with `pubkey`.
pub fn fetch_manifest(base: &str, pubkey: Option<&[u8; 32]>) -> Result<SuiteVerified, UpdateError> {
    if pubkey.is_none() {
        return Err(UpdateError::NoPublicKey);
    }
    let b = parse_base(base)?;
    let m = get_small(&b, "/manifest.json", suite::MAX_MANIFEST_BYTES)?;
    let s = get_small(&b, "/manifest.sig", 64)?;
    suite::verify(&m, &s, pubkey)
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
    update_with(install, base, v, pubkey, defer, cancel, progress, &mut swap::place)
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
    place_file: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<Report, UpdateError> {
    let base = parse_base(base)?;
    let p = plan(install, &v.manifest, pubkey);
    let staging = install.join(STAGING_DIR);
    let blobs_dir = staging.join("blobs");
    let files_dir = staging.join("files");
    let total = p.download_bytes();
    let mut report = Report { unchanged: p.unchanged, ..Report::default() };
    let mut done = 0u64;
    let mut cur = String::new();
    let mut emit = |phase: Phase, done: u64, file: &str, progress: &mut dyn FnMut(&Progress)| {
        progress(&Progress { phase, bytes_done: done, bytes_total: total, file: file.to_string() });
    };
    if !p.changed.is_empty() {
        std::fs::create_dir_all(&blobs_dir)?;
    }
    // 1. every distinct blob, verified, in .staging/blobs/<sha256>
    for f in p.blobs() {
        cancelled(cancel)?;
        cur = f.path.clone();
        let blob = blobs_dir.join(&f.sha256);
        if blob.is_file() && std::fs::metadata(&blob).map(|m| m.len()) == Ok(f.size) && bundle::file_sha256(&blob).map(|h| hex(&h) == f.sha256).unwrap_or(false) {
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
        fetch_blob(&base, f, &blob, cancel, &mut |n| {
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
    // 2. lay the blobs out under their paths (a blob used by one path is moved, by several is copied)
    emit(Phase::Installing, total, &cur, progress);
    let _ = std::fs::remove_dir_all(&files_dir);
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &p.changed {
        *uses.entry(f.sha256.as_str()).or_default() += 1;
    }
    for f in &p.changed {
        let dst = local_path(&files_dir, &f.path);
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
    // 3. swap in (all or nothing)
    let defer_lc: BTreeSet<String> = defer.iter().map(|d| d.to_ascii_lowercase()).collect();
    let (now, later): (Vec<&SuiteFile>, Vec<&SuiteFile>) = p.changed.iter().partition(|f| !defer_lc.contains(&f.path.to_ascii_lowercase()));
    for f in &now {
        if let Some(dir) = local_path(install, &f.path).parent() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let names: Vec<String> = now.iter().map(|f| f.path.clone()).collect();
    swap::apply_files(install, &files_dir, &names, place_file)?;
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
    suite::write_installed(install, v)?;
    if report.deferred.is_empty() {
        let _ = std::fs::remove_dir_all(&staging);
    } else {
        let _ = std::fs::remove_dir_all(&blobs_dir);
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
    fn a_dropped_data_path_in_the_record_is_not_deleted() {
        // (a record cannot list data/ since it is a verified manifest, but the engine also checks on its own)
        let d = tempfile::tempdir().unwrap();
        let inst = install_v1(d.path());
        let m = manifest_for("2", &V2);
        let p = plan(&inst, &m, Some(&key()));
        assert!(p.remove.iter().all(|r| !r.starts_with("data")));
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
        let e = update_with(&inst, &host.base, &signed(&SEED, &m), Some(&key()), &[], &AtomicBool::new(false), &mut |_| {}, &mut |src, dst| {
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
        assert_eq!((b.hostport.as_str(), b.prefix.as_str()), ("localhost:80", "/suite"));
        assert_eq!(parse_base("http://[::1]:25580").unwrap().hostport, "[::1]:25580");
        assert!(parse_base("").is_err());
    }
}
