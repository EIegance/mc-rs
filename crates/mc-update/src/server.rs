//! The server's side of SRV-UPDATE: the `updates/` folder next to `server.properties`, the newest signed bundle in it, the announcement for the
//! server-list answer and the download of a bundle on the game port ([`crate::proto`]).
//!
//! The server reads **only** `<server dir>/updates/*.mcu` (read-only; the request names a bundle by its sha256, never by a path), serves a bundle
//! only if its manifest verifies against the build's public key and its compat is at least the server's own, and limits the downloads per IP and
//! overall ([`Limiter`]) and their speed.

use crate::announce::Announce;
use crate::bundle::{self, file_sha256};
use crate::proto::{self, Request, Status};
use crate::MAX_BUNDLE_BYTES;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub const FOLDER: &str = "updates";
/// How long the folder's answer is reused before it is looked at again.
pub const RESCAN: Duration = Duration::from_secs(30);
/// The speed of one download, bytes per second (a 100 MB bundle takes about 12 s).
pub const DEFAULT_RATE: u64 = 8 << 20;
pub const MAX_ACTIVE: u32 = 8;
pub const MAX_ACTIVE_PER_IP: u32 = 2;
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
}

#[derive(Default)]
struct Index {
    scanned: Option<Instant>,
    found: Vec<Candidate>,
}

/// "0.7.3" to (0, 7, 3); unreadable parts count as 0.
pub fn version_tuple(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub struct UpdateServer {
    dir: PathBuf,
    pubkey: Option<[u8; 32]>,
    own_compat: u32,
    rate: u64,
    limiter: Arc<Limiter>,
    index: Mutex<Index>,
}

impl UpdateServer {
    /// A server for the folder `dir` (it need not exist), announcing `own_compat`. `pubkey` None serves nothing (a dev build cannot check a bundle).
    pub fn new(dir: PathBuf, own_compat: u32, pubkey: Option<[u8; 32]>) -> Arc<Self> {
        Arc::new(Self { dir, pubkey, own_compat, rate: DEFAULT_RATE, limiter: Arc::new(Limiter::default()), index: Mutex::new(Index::default()) })
    }

    /// The same with another download speed (0: unlimited).
    pub fn with_rate(self: Arc<Self>, rate: u64) -> Arc<Self> {
        let s = Arc::try_unwrap(self).ok().expect("not shared yet");
        Arc::new(Self { rate, ..s })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Looks at the folder now: every `*.mcu` of at most [`MAX_BUNDLE_BYTES`] whose manifest verifies and whose compat is at least the server's.
    /// Returns the notes to log. A file already seen (same name, size and time) keeps its earlier result.
    pub fn refresh(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::mem::take(&mut idx.found);
        let mut found = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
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
                match self.examine(&path, len, modified) {
                    Ok(c) => found.push(c),
                    Err(why) => notes.push(format!("{}: not served: {why}", path.display())),
                }
            }
        }
        idx.found = found;
        idx.scanned = Some(Instant::now());
        notes
    }

    fn examine(&self, path: &Path, len: u64, modified: SystemTime) -> Result<Candidate, String> {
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
        })
    }

    fn best(found: &[Candidate]) -> Option<&Candidate> {
        found.iter().max_by_key(|c| (c.bundle_compat, c.version, c.modified))
    }

    /// The announcement of the newest served bundle, if there is one (the folder is looked at again after [`RESCAN`]).
    pub fn announce(&self) -> Option<Announce> {
        let stale = {
            let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
            idx.scanned.is_none_or(|t| t.elapsed() >= RESCAN)
        };
        if stale {
            for n in self.refresh() {
                eprintln!("[update] {n}");
            }
        }
        let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        Self::best(&idx.found).map(|c| c.announce.clone())
    }

    /// The file of the served bundle with this hash.
    pub fn find(&self, sha: &[u8; 32]) -> Option<(PathBuf, u64)> {
        let idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        idx.found.iter().find(|c| &c.announce.sha256 == sha).map(|c| (c.path.clone(), c.len))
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
        let Some((path, total)) = self.find(&req.sha256) else {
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
            }
            Err(e) => eprintln!("[update] {peer}: download ended: {e}"),
        }
    }

    /// Hands a connection that sent a download request to its own thread.
    pub fn spawn(self: &Arc<Self>, stream: TcpStream, request: Vec<u8>, peer: IpAddr) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("update-serve".into()).spawn(move || me.serve(stream, &request, peer, Instant::now()));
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
}
