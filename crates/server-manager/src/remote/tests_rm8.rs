//! RM-8 headless tests of the Manager over the real agent (in-process, 127.0.0.1, a temp root): the Content tab's pull / push of a world's `content/`
//! folder with `mc-content`'s own operations, and a folder zip that is cut in the middle by a lost connection and resumes from its part.

use super::link::{HostLink, Timing};
use super::{PairRequest, Remote};
use crate::files_ops::{self, Entry, FileOps, FsError, PreparedZip, RemoteFiles, TextFile, Trailer, XCtx};
use crate::ui_content_remote::{pull, push, scan};
use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state;
use mc_content::{world, ContentPack, Meta};
use mc_remote::{Options, RelPath};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

/// One daemon at a time (the other remote tests do the same: forks of scripts that were just written).
static SERIAL: Mutex<()> = Mutex::new(());

fn fast_opts() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

fn fast_timing() -> Timing {
    Timing { backoff: vec![Duration::from_millis(50), Duration::from_millis(100)], push_every: Duration::from_millis(50), pull_every: Duration::from_secs(3600), list_every: Duration::from_millis(100), request_timeout: Duration::from_secs(20) }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!("timed out waiting for {what}");
}

struct Env {
    t: tempfile::TempDir,
    _g: std::sync::MutexGuard<'static, ()>,
    d: Daemon,
    remote: Remote,
    link: Arc<HostLink>,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.remote.shutdown();
    }
}

fn env() -> Env {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let t = tempfile::tempdir().unwrap();
    let mut o = DaemonOptions::new(t.path().join("agent"));
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = mc_agent::supervisor::Timing::fast();
    o.remote = fast_opts();
    o.policy_poll = Duration::ZERO;
    o.schedule = false;
    o.boot = false;
    let d = Daemon::start(o).unwrap();
    d.supervisor().create("s1").unwrap();
    let data = t.path().join("manager");
    std::fs::create_dir_all(&data).unwrap();
    let mut remote = Remote::load_with(&data, Arc::new(|| {}), fast_opts(), fast_timing());
    let code = state::write_new_code(d.paths()).unwrap();
    remote.begin_pair(PairRequest { address: "127.0.0.1".into(), port: d.addr.port(), code, name: "vps1".into() }).unwrap();
    let mut done = None;
    wait_for("the pairing", || {
        done = remote.poll().pair;
        done.is_some()
    });
    done.unwrap().expect("pairing works");
    let link = remote.hosts[0].clone();
    wait_for("connected", || link.connected());
    Env { t, _g: g, d, remote, link }
}

fn ops_of(link: &Arc<HostLink>, root: &'static str) -> RemoteFiles {
    let l = link.clone();
    RemoteFiles::new("s1", root, move || l.connection())
}

fn meta(name: &str) -> Meta {
    Meta { name: name.into(), author: "tester".into(), description: "a pack".into(), version: "1.0".into(), ..Meta::default() }
}

fn pack_bytes(name: &str, entities: &[&str]) -> Vec<u8> {
    let mut extra = BTreeMap::new();
    for e in entities {
        extra.insert(format!("entities/{e}.json"), format!("{{\"base\":\"zombie\",\"scale\":1.{}}}", e.len()).into_bytes());
    }
    ContentPack::build(&meta(name), "test", None, extra).unwrap().to_bytes().unwrap()
}

/// The Content tab's whole life on a real host: read, add two packs, reorder, switch off, remove one: each change is pushed and the host's folder is
/// byte for byte the cache's; a fresh PC reading it sees the same packs in the same order; a change by somebody else is a conflict.
#[test]
fn the_content_tab_works_on_a_hosts_content_folder() {
    let e = env();
    let host_world = e.d.paths().server_dir("s1").join("world");
    std::fs::create_dir_all(&host_world).unwrap();
    let cache = e.t.path().join("manager/cache/world");
    let ops = ops_of(&e.link, "server");
    let cx = XCtx::new(0);

    let mut snap = pull(&ops, "world", &cache, &cx).unwrap();
    assert!(snap.files.is_empty() && world::open(&cache).unwrap().is_none(), "a world without content has none");
    let step = |snap: &mut crate::ui_content_remote::Snapshot| {
        *snap = push(&ops, "world", &cache, snap, &XCtx::new(0)).unwrap();
        assert_eq!(scan(&host_world.join("content")).unwrap(), *snap, "the host's folder is the cache's, byte for byte");
    };
    world::add_pack(&cache, &pack_bytes("Deep Mobs", &["cave_zombie"])).unwrap();
    step(&mut snap);
    assert!(host_world.join("content/lock.json").is_file() && std::fs::read_dir(host_world.join("content/packs")).unwrap().count() == 1);
    world::add_pack(&cache, &pack_bytes("Villages Plus", &["big_pig"])).unwrap();
    step(&mut snap);
    let files: Vec<String> = world::open(&cache).unwrap().unwrap().packs.iter().map(|p| p.file.clone()).collect();
    assert_eq!(files.len(), 2);
    world::move_pack(&cache, &files[1], -1).unwrap();
    step(&mut snap);
    // (moving renumbers the files: read the order again)
    let files: Vec<String> = world::open(&cache).unwrap().unwrap().packs.iter().map(|p| p.file.clone()).collect();
    world::set_enabled(&cache, &files[0], false).unwrap();
    step(&mut snap);
    world::remove_pack(&cache, &files[1]).unwrap();
    step(&mut snap);
    assert!(!host_world.join("content/packs").join(&files[1]).exists(), "a removed pack is deleted on the host");

    // another PC reads it: the same packs, in the same order, with the same switches
    let fresh = e.t.path().join("manager/cache2/world");
    pull(&ops, "world", &fresh, &cx).unwrap();
    let mine: Vec<(String, bool)> = world::open(&cache).unwrap().unwrap().packs.iter().map(|p| (p.file.clone(), p.enabled)).collect();
    let theirs: Vec<(String, bool)> = world::open(&fresh).unwrap().unwrap().packs.iter().map(|p| (p.file.clone(), p.enabled)).collect();
    assert_eq!(mine, theirs);
    assert_eq!(mine.len(), 1);
    assert!(!mine[0].1, "the pack that was switched off is off");

    // the World Studio (or another PC) changes the host's folder: the next push is refused and writes nothing
    std::fs::write(host_world.join("content/packs/99-other.mcsp"), pack_bytes("Other", &["x"])).unwrap();
    world::set_enabled(&cache, &mine[0].0, true).unwrap();
    let err = push(&ops, "world", &cache, &snap, &XCtx::new(0)).unwrap_err();
    assert!(err.is("conflict"), "{err:?}");
    assert!(!std::fs::read_to_string(host_world.join("content/lock.json")).unwrap().contains("\"enabled\":true"), "the host's lock was not overwritten");
}

/// A world's folder zip is built on the host once; a connection lost 200 kB into the download resumes from the part (the second read starts at its
/// length), and the zip that arrives is whole.
#[test]
fn a_folder_zip_resumes_after_a_lost_connection_over_the_real_agent() {
    struct Cutting {
        inner: RemoteFiles,
        link: Arc<HostLink>,
        cut_done: AtomicBool,
        offsets: Mutex<Vec<u64>>,
        wrote: AtomicU64,
    }
    struct CutSink {
        inner: Box<dyn Write + Send>,
        link: Arc<HostLink>,
        left: usize,
    }
    impl Write for CutSink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let n = b.len().min(self.left.max(1));
            self.inner.write_all(&b[..n])?;
            self.left = self.left.saturating_sub(n);
            if self.left == 0 {
                // the connection drops after this much arrived
                self.inner.flush()?;
                if let Some(c) = self.link.connection() {
                    c.close();
                }
            }
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }
    impl FileOps for Cutting {
        fn available(&self) -> bool {
            self.inner.available()
        }
        fn zip_prepare(&self, p: &[RelPath], cx: &XCtx) -> Result<Option<PreparedZip>, FsError> {
            self.inner.zip_prepare(p, cx)
        }
        fn zip_read(&self, id: &str, offset: u64, sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError> {
            self.offsets.lock().unwrap().push(offset);
            let sink: Box<dyn Write + Send> = if self.cut_done.swap(true, Ordering::SeqCst) { sink } else { Box::new(CutSink { inner: sink, link: self.link.clone(), left: 200_000 }) };
            let r = self.inner.zip_read(id, offset, sink, cx);
            self.wrote.fetch_add(1, Ordering::Relaxed);
            r
        }
        fn zip_drop(&self, id: &str) {
            self.inner.zip_drop(id)
        }
        fn list(&self, p: &RelPath) -> Result<Vec<Entry>, FsError> {
            self.inner.list(p)
        }
        fn download(&self, p: &RelPath, o: u64, s: Box<dyn Write + Send>, c: &XCtx) -> Result<Trailer, FsError> {
            self.inner.download(p, o, s, c)
        }
        fn upload(&self, p: &RelPath, s: Box<dyn Read + Send>, z: u64, m: Option<u64>, c: &XCtx) -> Result<(), FsError> {
            self.inner.upload(p, s, z, m, c)
        }
        fn zip(&self, p: &[RelPath], s: Box<dyn Write + Send>, c: &XCtx) -> Result<u64, FsError> {
            self.inner.zip(p, s, c)
        }
        fn text_get(&self, p: &RelPath) -> Result<TextFile, FsError> {
            self.inner.text_get(p)
        }
        fn text_put(&self, p: &RelPath, t: &str, i: Option<&str>) -> Result<String, FsError> {
            self.inner.text_put(p, t, i)
        }
        fn mkdir(&self, p: &RelPath) -> Result<(), FsError> {
            self.inner.mkdir(p)
        }
        fn rename(&self, a: &RelPath, b: &RelPath) -> Result<(), FsError> {
            self.inner.rename(a, b)
        }
        fn copy(&self, a: &RelPath, b: &RelPath) -> Result<(), FsError> {
            self.inner.copy(a, b)
        }
        fn delete(&self, p: &[RelPath]) -> Result<(), FsError> {
            self.inner.delete(p)
        }
        fn tail(&self, p: &RelPath, s: u64, m: u64) -> Result<Vec<u8>, FsError> {
            self.inner.tail(p, s, m)
        }
    }

    files_ops::RETRY_PAUSE_MS.store(20, Ordering::Relaxed);
    let e = env();
    let world = e.d.paths().server_dir("s1").join("world");
    std::fs::create_dir_all(world.join("region")).unwrap();
    std::fs::write(world.join("level.dat"), b"level").unwrap();
    // noise: it does not compress, so the zip is about as big as the data
    let mut x = 88172645463325252u64;
    let noise: Vec<u8> = (0..3_000_000).map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 24) as u8
    }).collect();
    std::fs::write(world.join("region/r.0.0.mca"), &noise).unwrap();

    let ops = Cutting { inner: ops_of(&e.link, "server"), link: e.link.clone(), cut_done: AtomicBool::new(false), offsets: Mutex::new(Vec::new()), wrote: AtomicU64::new(0) };
    let dest = e.t.path().join("world.zip");
    let cx = XCtx::new(0);
    let entries = files_ops::download_zip(&ops, &[RelPath::parse("world").unwrap()], &dest, &cx).unwrap();
    assert!(entries >= 3, "{entries}");
    let offs = ops.offsets.lock().unwrap().clone();
    assert_eq!(offs.len(), 2, "one read was cut, one resumed: {offs:?}");
    assert_eq!(offs[0], 0);
    assert!(offs[1] >= 200_000, "the second read continues at the part's length: {offs:?}");
    let mut z = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
    let mut got = Vec::new();
    z.by_name("world/region/r.0.0.mca").unwrap().read_to_end(&mut got).unwrap();
    assert!(got == noise, "the file in the zip is byte for byte the world's");
    assert!(!dest.with_extension("zip.part").exists());
    // the host dropped the zip after the download
    let zips = e.d.paths().state().join("zips");
    wait_for("the zip dropped on the host", || std::fs::read_dir(&zips).map(|r| r.flatten().count() == 0).unwrap_or(true));
}
