//! The server's side of SRV-UPDATE: the `updates/` folder next to `server.properties`, the newest signed bundle in it, the announcement for the
//! server-list answer and the download of a bundle on the game port ([`crate::proto`]).
//!
//! The server reads **only** `<server dir>/updates/*.mcu` and, with [`UpdateServer::with_install_dir`], the `updates/` folder of its own install
//! (next to the exe: the signed bundle the packager put in the zip, so installing a new build is all a host does). Both read-only; the request
//! names a bundle by its sha256, never by a path. A bundle is served only if its manifest verifies against the build's public key and its compat
//! is at least the server's own; downloads are limited per IP and overall ([`Limiter`]) and in speed, and completed ones are counted per version
//! in `<server dir>/updates/downloads.json` ([`DOWNLOADS_FILE`]) for the Server Manager.

use crate::announce::Announce;
use crate::bundle::{self, file_sha256};
use crate::proto::{self, Request, Status};
use crate::MAX_BUNDLE_BYTES;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Write;
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub const FOLDER: &str = "updates";
/// The per-version count of completed downloads, in the server's `updates/` folder.
pub const DOWNLOADS_FILE: &str = "downloads.json";
/// How long the folder's answer is reused before it is looked at again.
pub const RESCAN: Duration = Duration::from_secs(30);
/// The speed of one download, bytes per second (a 100 MB bundle takes about 12 s).
pub const DEFAULT_RATE: u64 = 8 << 20;
pub const MAX_ACTIVE: u32 = 8;
pub const MAX_ACTIVE_PER_IP: u32 = 2;
/// The most request threads alive at once; a request past it is answered `Busy` on the spot, with no thread.
pub const MAX_THREADS: usize = 16;
/// Download requests one address may make in [`WINDOW`].
pub const MAX_REQUESTS_PER_WINDOW: usize = 30;
pub const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
struct IpState {
    active: u32,
    recent: VecDeque<Instant>,
}

#[derive(Default)]
struct LimState {
    active: u32,
    per_ip: HashMap<IpAddr, IpState>,
}

/// The limits on downloads: [`MAX_ACTIVE`] at a time, [`MAX_ACTIVE_PER_IP`] per address, [`MAX_REQUESTS_PER_WINDOW`] requests per address per
/// [`WINDOW`] (a client that resumes a few times is fine; a loop is not).
#[derive(Default)]
pub struct Limiter {
    state: Mutex<LimState>,
}

/// A download slot; dropping it frees the slot.
pub struct Permit {
    limiter: Arc<Limiter>,
    ip: IpAddr,
}

impl Limiter {
    pub fn acquire(self: &Arc<Self>, ip: IpAddr, now: Instant) -> Option<Permit> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.active >= MAX_ACTIVE {
            return None;
        }
        // (forget the addresses that have nothing running and no request in the window)
        s.per_ip.retain(|_, st| st.active > 0 || st.recent.back().is_some_and(|t| now.duration_since(*t) < WINDOW));
        let st = s.per_ip.entry(ip).or_default();
        while st.recent.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
            st.recent.pop_front();
        }
        if st.active >= MAX_ACTIVE_PER_IP || st.recent.len() >= MAX_REQUESTS_PER_WINDOW {
            return None;
        }
        st.active += 1;
        st.recent.push_back(now);
        s.active += 1;
        Some(Permit { limiter: self.clone(), ip })
    }

    pub fn active(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).active
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut s = self.limiter.state.lock().unwrap_or_else(|e| e.into_inner());
        s.active = s.active.saturating_sub(1);
        if let Some(st) = s.per_ip.get_mut(&self.ip) {
            st.active = st.active.saturating_sub(1);
        }
    }
}

#[derive(Clone, Debug)]
struct Candidate {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
    announce: Announce,
    bundle_compat: u32,
    version: (u32, u32, u32),
    /// The version string as the manifest has it (cleaned).
    version_text: String,
    /// Found in the install's own `updates/` folder (else in the server's).
    from_install: bool,
}

/// What a server offers right now (for the Server Manager's card and the log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub compat: u32,
    pub size: u64,
    /// From the install's own `updates/` folder (the bundle that came in the zip), not one a host added to the server folder.
    pub from_install: bool,
    pub file_name: String,
}

#[derive(Default)]
struct Index {
    scanned: Option<Instant>,
    found: Vec<Candidate>,
}

/// The completed downloads per version of the server whose `updates/` folder is `updates_dir` (empty when there is no file).
pub fn read_downloads(updates_dir: &Path) -> BTreeMap<String, u64> {
    std::fs::read_to_string(updates_dir.join(DOWNLOADS_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// "0.7.3" to (0, 7, 3); unreadable parts count as 0.
pub fn version_tuple(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub struct UpdateServer {
    dir: PathBuf,
    /// The install's own `updates/` folder (next to the exe), if any.
    install_dir: Option<PathBuf>,
    pubkey: Option<[u8; 32]>,
    own_compat: u32,
    rate: u64,
    limiter: Arc<Limiter>,
    index: Mutex<Index>,
    stats_lock: Mutex<()>,
    /// The request threads alive now (a request is answered on its own thread: [`MAX_THREADS`] bound the churn a flood of requests makes before
    /// the limiter, which runs inside the thread, has seen them).
    threads: std::sync::atomic::AtomicUsize,
}

impl UpdateServer {
    /// A server for the folder `dir` (it need not exist), announcing `own_compat`. `pubkey` None serves nothing (a dev build cannot check a bundle).
    pub fn new(dir: PathBuf, own_compat: u32, pubkey: Option<[u8; 32]>) -> Arc<Self> {
        Arc::new(Self { dir, install_dir: None, pubkey, own_compat, rate: DEFAULT_RATE, limiter: Arc::new(Limiter::default()), index: Mutex::new(Index::default()), stats_lock: Mutex::new(()), threads: std::sync::atomic::AtomicUsize::new(0) })
    }

    /// The same, also reading the `updates/` folder of the install this server runs from. Ignored when it is the server's own folder.
    pub fn with_install_dir(self: Arc<Self>, install_dir: PathBuf) -> Arc<Self> {
        let s = Arc::try_unwrap(self).ok().expect("not shared yet");
        let same = same_dir(&s.dir, &install_dir);
        Arc::new(Self { install_dir: if same { None } else { Some(install_dir) }, ..s })
    }

    /// The same with another download speed (0: unlimited).
    pub fn with_rate(self: Arc<Self>, rate: u64) -> Arc<Self> {
        let s = Arc::try_unwrap(self).ok().expect("not shared yet");
        Arc::new(Self { rate, ..s })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn install_dir(&self) -> Option<&Path> {
        self.install_dir.as_deref()
    }

    /// Looks at the folders now: every `*.mcu` of at most [`MAX_BUNDLE_BYTES`] whose manifest verifies and whose compat is at least the server's.
    /// Returns the notes to log. A file already seen (same name, size and time) keeps its earlier result.
    pub fn refresh(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::mem::take(&mut idx.found);
        let mut found = Vec::new();
        let mut dirs = vec![(&self.dir, false)];
        if let Some(i) = &self.install_dir {
            dirs.push((i, true));
        }
        for (dir, from_install) in dirs {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "mcu")).collect();
            paths.sort();
            for path in paths {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                if !meta.is_file() {
                    continue;
                }
                let (len, modified) = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                if let Some(c) = old.iter().find(|c| c.path == path && c.len == len && c.modified == modified) {
                    found.push(c.clone());
                    continue;
                }
                match self.examine(&path, len, modified, from_install) {
                    Ok(c) => found.push(c),
                    Err(why) => notes.push(format!("{}: not served: {why}", path.display())),
                }
            }
        }
        idx.found = found;
        idx.scanned = Some(Instant::now());
        notes
    }

    fn examine(&self, path: &Path, len: u64, modified: SystemTime, from_install: bool) -> Result<Candidate, String> {
        if len == 0 || len > MAX_BUNDLE_BYTES {
            return Err(format!("{len} bytes (the limit is {MAX_BUNDLE_BYTES})"));
        }
        let v = bundle::open_verified(path, self.pubkey.as_ref()).map_err(|e| e.to_string())?;
        if v.manifest.compat < self.own_compat {
            return Err(format!("its compat {} is below this server's {}", v.manifest.compat, self.own_compat));
        }
        let sha = file_sha256(path).map_err(|e| e.to_string())?;
        Ok(Candidate {
            path: path.to_path_buf(),
            len,
            modified,
            announce: Announce { compat: self.own_compat, version: crate::announce::clean_version(&v.manifest.version), size: len, sha256: sha },
            bundle_compat: v.manifest.compat,
            version: version_tuple(&v.manifest.version),
            version_text: crate::announce::clean_version(&v.manifest.version),
            from_install,
        })
    }

    /// The newest by (compat, version); on a tie a bundle a host put in the server folder (the override) beats the install's own, then the newer file.
    fn best(found: &[Candidate]) -> Option<&Candidate> {
        found.iter().max_by_key(|c| (c.bundle_compat, c.version, !c.from_install, c.modified))
    }

    fn fresh(&self) {
        let stale = {
            let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
            idx.scanned.is_none_or(|t| t.elapsed() >= RESCAN)
        };
        if stale {
            for n in self.refresh() {
                eprintln!("[update] {n}");
            }
        }
    }

    /// What the server offers now (the folders are looked at again after [`RESCAN`]).
    pub fn offer(&self) -> Option<Offer> {
        self.fresh();
        let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        Self::best(&idx.found).map(|c| Offer {
            version: c.version_text.clone(),
            compat: c.bundle_compat,
            size: c.len,
            from_install: c.from_install,
            file_name: c.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        })
    }

    /// Adds one completed download of `version` to the count on disk and returns the new total of that version.
    pub fn record_download(&self, version: &str) -> u64 {
        let _g = self.stats_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = read_downloads(&self.dir);
        let n = m.entry(version.to_string()).or_insert(0);
        *n += 1;
        let total = *n;
        let _ = std::fs::create_dir_all(&self.dir);
        let tmp = self.dir.join(format!("{DOWNLOADS_FILE}.tmp"));
        if let Ok(text) = serde_json::to_string_pretty(&m) {
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join(DOWNLOADS_FILE));
            }
        }
        total
    }

    /// The announcement of the newest served bundle, if there is one (the folder is looked at again after [`RESCAN`]).
    pub fn announce(&self) -> Option<Announce> {
        self.fresh();
        let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        Self::best(&idx.found).map(|c| c.announce.clone())
    }

    /// The file of the served bundle with this hash.
    pub fn find(&self, sha: &[u8; 32]) -> Option<(PathBuf, u64)> {
        self.find_full(sha).map(|(p, l, _)| (p, l))
    }

    fn find_full(&self, sha: &[u8; 32]) -> Option<(PathBuf, u64, String)> {
        let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.found.iter().find(|c| &c.announce.sha256 == sha).map(|c| (c.path.clone(), c.len, c.version_text.clone()))
    }

    /// Answers one download request on `stream` (blocking; the caller runs it on its own thread). `request` holds the [`proto::REQUEST_LEN`]
    /// bytes the client sent.
    pub fn serve(&self, mut stream: TcpStream, request: &[u8], peer: IpAddr, now: Instant) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_nodelay(true);
        let req = match Request::parse(request) {
            Ok(r) => r,
            Err(s) => {
                let _ = proto::respond(&mut stream, s, 0);
                return;
            }
        };
        let Some(_permit) = self.limiter.acquire(peer, now) else {
            let _ = proto::respond(&mut stream, Status::Busy, 0);
            return;
        };
        let Some((path, total, version)) = self.find_full(&req.sha256) else {
            let _ = proto::respond(&mut stream, Status::NotFound, 0);
            return;
        };
        if req.offset > total {
            let _ = proto::respond(&mut stream, Status::BadRange, total);
            return;
        }
        if proto::respond(&mut stream, Status::Ok, total).is_err() {
            return;
        }
        if req.offset == 0 {
            eprintln!("[update] {peer} is downloading {} ({total} bytes)", path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
        }
        match proto::stream_file(&mut stream, &path, req.offset, total, self.rate, &|| false) {
            Ok(_) => {
                let _ = stream.flush();
                // (a clean close: the client reads to the end of what it asked for)
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let n = self.record_download(&version);
                eprintln!("[update] {peer} has downloaded {version} ({n} completed download{} of this version)", if n == 1 { "" } else { "s" });
            }
            Err(e) => eprintln!("[update] {peer}: download ended: {e}"),
        }
    }

    /// Hands a connection that sent a download request to its own thread.
    pub fn spawn(self: &Arc<Self>, stream: TcpStream, request: Vec<u8>, peer: IpAddr) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.threads.fetch_add(1, SeqCst) >= MAX_THREADS {
            self.threads.fetch_sub(1, SeqCst);
            let mut stream = stream;
            let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
            let _ = proto::respond(&mut stream, Status::Busy, 0);
            return;
        }
        let me = self.clone();
        let spawned = std::thread::Builder::new().name("update-serve".into()).spawn(move || {
            me.serve(stream, &request, peer, Instant::now());
            me.threads.fetch_sub(1, SeqCst);
        });
        if spawned.is_err() {
            self.threads.fetch_sub(1, SeqCst);
        }
    }

    /// The request threads alive now.
    pub fn threads(&self) -> usize {
        self.threads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::testing::good_bundle;
    use crate::ed25519;
    use crate::sha::{hex, unhex32};
    use std::io::Read;
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::atomic::AtomicBool;

    const SEED: [u8; 32] = [21; 32];

    fn server(dir: &Path, own_compat: u32, seed: &[u8; 32]) -> Arc<UpdateServer> {
        UpdateServer::new(dir.join(FOLDER), own_compat, Some(ed25519::public_key(seed))).with_rate(0)
    }

    #[test]
    fn the_newest_signed_bundle_is_announced() {
        let d = tempfile::tempdir().unwrap();
        let u = d.path().join(FOLDER);
        std::fs::create_dir_all(&u).unwrap();
        let s = server(d.path(), 2, &SEED);
        assert_eq!(s.announce(), None, "an empty folder announces nothing (the ping stays vanilla)");
        good_bundle(&u.join("a.mcu"), &SEED, "0.6.9", 2);
        good_bundle(&u.join("b.mcu"), &SEED, "0.7.1", 2);
        good_bundle(&u.join("old.mcu"), &SEED, "0.5.0", 1);
        std::fs::write(u.join("notes.txt"), b"not a bundle").unwrap();
        std::fs::write(u.join("junk.mcu"), b"not a zip").unwrap();
        good_bundle(&u.join("forged.mcu"), &[99; 32], "9.9.9", 5);
        let notes = s.refresh();
        assert_eq!(notes.len(), 3, "old (compat below the server's), junk and forged are not served: {notes:?}");
        let a = s.announce().unwrap();
        assert_eq!((a.version.as_str(), a.compat), ("0.7.1", 2));
        assert_eq!(a.size, std::fs::metadata(u.join("b.mcu")).unwrap().len());
        assert_eq!(a.sha256, file_sha256(&u.join("b.mcu")).unwrap());
        assert!(s.find(&a.sha256).is_some());
        assert!(s.find(&[0; 32]).is_none());
    }

    #[test]
    fn a_build_without_a_key_serves_nothing() {
        let d = tempfile::tempdir().unwrap();
        let u = d.path().join(FOLDER);
        std::fs::create_dir_all(&u).unwrap();
        good_bundle(&u.join("a.mcu"), &SEED, "0.7.1", 2);
        let s = UpdateServer::new(u, 2, None);
        assert_eq!(s.announce(), None);
    }

    #[test]
    fn the_limiter_caps_per_ip_overall_and_per_minute() {
        let l = Arc::new(Limiter::default());
        let t0 = Instant::now();
        let a: IpAddr = Ipv4Addr::new(10, 0, 0, 1).into();
        let b: IpAddr = Ipv4Addr::new(10, 0, 0, 2).into();
        let p1 = l.acquire(a, t0).unwrap();
        let p2 = l.acquire(a, t0).unwrap();
        assert!(l.acquire(a, t0).is_none(), "{MAX_ACTIVE_PER_IP} at a time per address");
        assert!(l.acquire(b, t0).is_some(), "another address is not affected");
        drop(p1);
        assert!(l.acquire(a, t0).is_some(), "a freed slot is reusable");
        drop(p2);
        // the request rate: a loop of quick resumes from one address stops after the window's allowance
        let c: IpAddr = Ipv4Addr::new(10, 0, 0, 3).into();
        for _ in 0..MAX_REQUESTS_PER_WINDOW {
            drop(l.acquire(c, t0).unwrap());
        }
        assert!(l.acquire(c, t0).is_none());
        assert!(l.acquire(c, t0 + WINDOW + Duration::from_secs(1)).is_some(), "a minute later it may ask again");
        // the overall cap
        let l = Arc::new(Limiter::default());
        let held: Vec<_> = (0..MAX_ACTIVE).map(|i| l.acquire(Ipv4Addr::new(10, 1, 0, i as u8).into(), t0).unwrap()).collect();
        assert!(l.acquire(Ipv4Addr::new(10, 2, 0, 0).into(), t0).is_none());
        assert_eq!(l.active(), MAX_ACTIVE);
        drop(held);
        assert_eq!(l.active(), 0);
    }

    #[test]
    fn a_flood_of_requests_gets_busy_without_a_thread_each() {
        let d = tempfile::tempdir().unwrap();
        let s = server(d.path(), 2, &SEED);
        // the threads are all taken: the next request is answered on the spot and no thread is made
        s.threads.store(MAX_THREADS, std::sync::atomic::Ordering::SeqCst);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (server_side, peer) = l.accept().unwrap();
        s.spawn(server_side, vec![0; proto::REQUEST_LEN], peer.ip());
        assert_eq!(s.threads(), MAX_THREADS, "a refused request leaves the count as it was");
        let mut h = [0u8; 9];
        client.read_exact(&mut h).unwrap();
        assert_eq!(h[0], Status::Busy as u8);
        // below the cap a thread is made, and it counts itself out when the request is done
        s.threads.store(0, std::sync::atomic::Ordering::SeqCst);
        let mut client = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (server_side, peer) = l.accept().unwrap();
        s.spawn(server_side, vec![0; proto::REQUEST_LEN], peer.ip());
        let mut h = [0u8; 9];
        client.read_exact(&mut h).unwrap();
        for _ in 0..200 {
            if s.threads() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.threads(), 0);
    }

    /// A local game port: accepts one connection, reads the request like the listener does and hands it to `serve`.
    fn game_port(s: Arc<UpdateServer>) -> (String, std::thread::JoinHandle<()>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let h = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut st, peer) = l.accept().unwrap();
                let mut req = vec![0u8; proto::REQUEST_LEN];
                st.read_exact(&mut req).unwrap();
                s.serve(st, &req, peer.ip(), Instant::now());
            }
        });
        (addr, h)
    }

    #[test]
    fn a_client_downloads_the_announced_bundle_from_the_server() {
        let d = tempfile::tempdir().unwrap();
        let u = d.path().join(FOLDER);
        std::fs::create_dir_all(&u).unwrap();
        good_bundle(&u.join("b.mcu"), &SEED, "0.7.1", 2);
        let s = server(d.path(), 2, &SEED);
        let a = s.announce().unwrap();
        let (addr, _h) = game_port(s);
        let part = d.path().join("dl.part");
        proto::download(&addr, &a.sha256, a.size, &part, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), std::fs::read(u.join("b.mcu")).unwrap());
        // the downloaded file stages with the owner's key
        let st = d.path().join(bundle::STAGING_DIR);
        let m = bundle::stage(&part, &st, Some(&ed25519::public_key(&SEED)), 1, 2, &mut |_, _| {}).unwrap();
        assert_eq!(m.version, "0.7.1");
        // a hash the server does not have is "changed"; an offset past the end is refused
        let r = proto::download(&addr, &[3; 32], a.size, &d.path().join("x.part"), &AtomicBool::new(false), &mut |_, _| {});
        assert!(matches!(r, Err(crate::UpdateError::Changed)), "{r:?}");
    }

    #[test]
    fn the_served_file_is_chosen_by_hash_never_by_path() {
        // the request has no path field at all; a hash that names no served bundle gets "not found", whatever else is in the folder
        let d = tempfile::tempdir().unwrap();
        let u = d.path().join(FOLDER);
        std::fs::create_dir_all(&u).unwrap();
        good_bundle(&u.join("b.mcu"), &SEED, "0.7.1", 2);
        std::fs::write(d.path().join("server.properties"), b"secret=1").unwrap();
        let s = server(d.path(), 2, &SEED);
        s.announce();
        assert!(s.find(&file_sha256(&d.path().join("server.properties")).unwrap()).is_none());
        assert_eq!(unhex32(&hex(&[5; 32])), Some([5; 32]));
    }

    #[test]
    fn the_bundle_in_the_install_folder_is_served_with_no_copying() {
        let d = tempfile::tempdir().unwrap();
        let install = d.path().join("install").join(FOLDER);
        std::fs::create_dir_all(&install).unwrap();
        good_bundle(&install.join("client-0.6.23.mcu"), &SEED, "0.6.23", 2);
        good_bundle(&install.join("client-0.6.20.mcu"), &SEED, "0.6.20", 2);
        let s = server(&d.path().join("srv"), 2, &SEED).with_install_dir(install.clone());
        let o = s.offer().expect("the install's bundle is offered");
        assert_eq!((o.version.as_str(), o.from_install, o.compat), ("0.6.23", true, 2));
        assert_eq!(s.announce().unwrap().version, "0.6.23");
        assert!(!d.path().join("srv").join(FOLDER).exists(), "the server folder is not created or written by reading");
        // a forged bundle in the install folder is not served
        good_bundle(&install.join("client-9.9.9.mcu"), &[1; 32], "9.9.9", 9);
        s.refresh();
        assert_eq!(s.offer().unwrap().version, "0.6.23");
    }

    #[test]
    fn a_bundle_added_to_the_server_folder_overrides_on_a_tie_and_the_newer_install_bundle_wins_otherwise() {
        let d = tempfile::tempdir().unwrap();
        let install = d.path().join("install").join(FOLDER);
        let own = d.path().join("srv").join(FOLDER);
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        good_bundle(&install.join("client-0.6.23.mcu"), &SEED, "0.6.23", 2);
        good_bundle(&own.join("added.mcu"), &SEED, "0.6.23", 2);
        let s = server(&d.path().join("srv"), 2, &SEED).with_install_dir(install.clone());
        assert!(!s.offer().unwrap().from_install, "same version: the host's override");
        // an old bundle left in the server folder does not hold back a newer install
        good_bundle(&own.join("added.mcu"), &SEED, "0.6.10", 2);
        std::fs::remove_file(install.join("client-0.6.23.mcu")).unwrap();
        good_bundle(&install.join("client-0.6.25.mcu"), &SEED, "0.6.25", 2);
        s.refresh();
        let o = s.offer().unwrap();
        assert_eq!((o.version.as_str(), o.from_install), ("0.6.25", true));
        // the install folder being the server folder itself is not read twice
        let same = server(&d.path().join("srv"), 2, &SEED).with_install_dir(own.clone());
        assert!(same.install_dir().is_none());
    }

    #[test]
    fn completed_downloads_are_counted_per_version_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let s = server(d.path(), 2, &SEED);
        let up = d.path().join(FOLDER);
        assert!(read_downloads(&up).is_empty(), "no file, no downloads");
        assert_eq!(s.record_download("0.6.23"), 1);
        assert_eq!(s.record_download("0.6.23"), 2);
        assert_eq!(s.record_download("0.6.24"), 1);
        let m = read_downloads(&up);
        assert_eq!((m["0.6.23"], m["0.6.24"]), (2, 1));
        std::fs::write(up.join(DOWNLOADS_FILE), b"garbage").unwrap();
        assert!(read_downloads(&up).is_empty(), "a damaged file reads as empty");
        assert_eq!(s.record_download("0.6.23"), 1);
    }

    #[test]
    fn a_finished_download_is_counted_and_a_cancelled_one_is_not() {
        let d = tempfile::tempdir().unwrap();
        let u = d.path().join(FOLDER);
        std::fs::create_dir_all(&u).unwrap();
        good_bundle(&u.join("b.mcu"), &SEED, "0.7.1", 2);
        let s = server(d.path(), 2, &SEED);
        let a = s.announce().unwrap();
        let (addr, _h) = game_port(s);
        proto::download(&addr, &a.sha256, a.size, &d.path().join("dl.part"), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        // (the server counts right after it closes its end)
        let mut n = 0;
        for _ in 0..100 {
            n = read_downloads(&u).get("0.7.1").copied().unwrap_or(0);
            if n > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(n, 1);
    }
}
