//! RM-8 tests: backup.restore and the resumable zips of the agent, over a real daemon on 127.0.0.1 in a temp root (`fake_serve` as the server).
#![cfg(unix)]
#![allow(dead_code)]

use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state;
use mc_agent::supervisor::Timing;
use mc_remote::{Conn, Error, Inbound, Keypair, Options, Stream};
use serde_json::{json, Value};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);

fn fast() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

struct Env {
    t: tempfile::TempDir,
    d: Daemon,
    c: Conn,
}

impl Env {
    fn root(&self) -> &Path {
        self.t.path()
    }
    fn server_dir(&self, name: &str) -> PathBuf {
        self.d.paths().server_dir(name)
    }
}

/// A daemon with the schedule off (tests call `backup::tick` with their own clock), a paired PC and a server `s1`.
fn start() -> Env {
    let t = tempfile::tempdir().unwrap();
    let mut o = DaemonOptions::new(t.path());
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = Timing::fast();
    o.remote = fast();
    o.policy_poll = Duration::ZERO;
    o.serve_override = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake_serve")));
    o.schedule = false;
    let d = Daemon::start(o).unwrap();
    let code = state::write_new_code(d.paths()).unwrap();
    let key = Keypair::generate().unwrap();
    let (c, _) = Conn::pair_with(d.addr, &code, &key, &fast()).unwrap();
    req(&c, "pair.finish", json!({"pc_name": "Desk PC"})).unwrap();
    drop(c);
    let c = Conn::connect_with(d.addr, &key, &d.public_key, &fast()).unwrap();
    req(&c, "server.create", json!({"name": "s1"})).unwrap();
    Env { t, d, c }
}

fn req(c: &Conn, op: &str, args: Value) -> Result<Value, Error> {
    c.request(op, args).wait(WAIT)
}

fn code_of<T: std::fmt::Debug>(e: Result<T, Error>) -> String {
    match e {
        Err(Error::Remote { code, .. }) => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn s1(path: &str) -> Value {
    json!({"server": "s1", "root": "server", "path": path})
}

fn with(mut v: Value, k: &str, x: Value) -> Value {
    v[k] = x;
    v
}

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buf {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

fn blob(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn sha(b: &[u8]) -> String {
    mc_remote::sha256_hex(b)
}

fn upload(c: &Conn, args: Value, data: &[u8]) -> Result<Value, Error> {
    c.upload("fs.write", args, Cursor::new(data.to_vec()), data.len() as u64).wait()
}

fn download(c: &Conn, op: &str, args: Value) -> Result<(Vec<u8>, Value), Error> {
    let buf = Buf::default();
    let end = c.download(op, args, buf.clone()).wait()?;
    Ok((buf.bytes(), end))
}

fn sorted_names<R: Read + std::io::Seek>(z: &zip::ZipArchive<R>) -> Vec<String> {
    let mut v: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    v.sort();
    v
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

fn event_until(s: &Stream, what: &str, mut pred: impl FnMut(&Value) -> bool) -> Value {
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        if let Some(Inbound::Event(v)) = s.recv_timeout(Duration::from_millis(100)).unwrap() {
            if pred(&v) {
                return v;
            }
        }
    }
    panic!("timed out waiting for {what}");
}

fn make_world(dir: &Path, name: &str) {
    let w = dir.join(name);
    std::fs::create_dir_all(w.join("region")).unwrap();
    std::fs::write(w.join("level.dat"), b"level").unwrap();
    std::fs::write(w.join("region/r.0.0.mca"), blob(5000, 7)).unwrap();
    std::fs::write(w.join("session.lock"), b"x").unwrap();
}

fn names(list: &Value) -> Vec<String> {
    list["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect()
}

// ---- RM-8: restore and resumable zips ----

fn zip_of(world: &str, with_level: bool) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        if with_level {
            z.start_file(format!("{world}/level.dat"), o).unwrap();
            z.write_all(b"level").unwrap();
        }
        z.start_file(format!("{world}/other.txt"), o).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn status(c: &Conn) -> String {
    req(c, "server.status", json!({"server": "s1"})).unwrap()["status"].as_str().unwrap().to_string()
}

#[test]
fn restore_puts_a_backup_back_and_keeps_the_old_world() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    std::fs::write(sd.join("server.properties"), b"level-name=world\n").unwrap();
    let b = req(c, "backup.now", json!({"server": "s1"})).unwrap();
    let file = b["file"].as_str().unwrap().to_string();
    // the world changes after the backup
    std::fs::write(sd.join("world/level.dat"), b"changed").unwrap();
    std::fs::write(sd.join("world/new.txt"), b"later").unwrap();

    let r = req(c, "backup.restore", json!({"server": "s1", "file": file})).unwrap();
    assert_eq!(r["world"], "world");
    assert_eq!(std::fs::read(sd.join("world/level.dat")).unwrap(), b"level");
    assert!(!sd.join("world/new.txt").exists());
    let kept = r["kept"].as_str().unwrap();
    assert!(kept.starts_with("world.before-restore-"), "{kept}");
    assert_eq!(std::fs::read(sd.join(kept).join("level.dat")).unwrap(), b"changed");
    assert_eq!(std::fs::read(sd.join(kept).join("new.txt")).unwrap(), b"later");
    // no temp folder is left behind
    assert!(!std::fs::read_dir(&sd).unwrap().flatten().any(|d| d.file_name().to_string_lossy().starts_with(".mgr-tmp")));
    // the old world is a world folder of its own on the Worlds list
    let l = req(c, "worlds.list", json!({"server": "s1"})).unwrap();
    assert!(l["worlds"].as_array().unwrap().iter().any(|w| w["name"] == kept));

    // refusals: names, a missing backup, a zip that is no world, a busy server
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": "../world-20200101-000000.zip"}))), "bad_path");
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": "nope.zip"}))), "bad_path");
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": "world-20200101-000000.zip"}))), "not_found");
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "zzz", "file": file}))), "not_found");
    let bad = e.d.paths().backups().join("s1").join("junk-20200101-000000.zip");
    std::fs::write(&bad, zip_of("junk", false)).unwrap();
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": "junk-20200101-000000.zip"}))), "bad_args");
    assert!(!sd.join("junk").exists(), "a refused restore changes nothing");
    std::fs::write(&bad, b"not a zip at all").unwrap();
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": "junk-20200101-000000.zip"}))), "bad_args");
    let guard = mc_agent::backup::try_task_lock(&e.d.ctx.paths, "s1").unwrap();
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": file}))), "busy");
    drop(guard);
}

#[test]
fn restore_of_a_running_server_needs_stop_first_and_can_start_it_again() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    let file = req(c, "backup.now", json!({"server": "s1", "world": "world"})).unwrap()["file"].as_str().unwrap().to_string();
    std::fs::write(sd.join("world/level.dat"), b"changed").unwrap();
    req(c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || status(c) == "running");
    assert_eq!(code_of(req(c, "backup.restore", json!({"server": "s1", "file": file}))), "running");
    assert_eq!(std::fs::read(sd.join("world/level.dat")).unwrap(), b"changed", "nothing happened");
    let r = req(c, "backup.restore", json!({"server": "s1", "file": file, "stop_first": true, "start_after": true})).unwrap();
    assert_eq!(r["was_running"], true);
    assert_eq!(std::fs::read(sd.join("world/level.dat")).unwrap(), b"level");
    wait_for("running again", || status(c) == "running");
    // stopped + stop_first is a plain restore; the server stays stopped without start_after
    req(c, "server.stop", json!({"server": "s1"})).unwrap();
    wait_for("stopped", || status(c) == "stopped");
    let r = req(c, "backup.restore", json!({"server": "s1", "file": file, "stop_first": true})).unwrap();
    assert_eq!(r["was_running"], false);
    assert_eq!(status(c), "stopped");
}

#[test]
fn a_zip_is_built_once_and_downloaded_in_pieces() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    std::fs::write(sd.join("world/big.bin"), blob(400_000, 3)).unwrap();
    let built = req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["world"]})).unwrap();
    let id = built["id"].as_str().unwrap().to_string();
    let size = built["size"].as_u64().unwrap();
    assert_eq!(id.len(), 32);
    assert!(size > 0 && built["entries"].as_u64().unwrap() >= 4, "{built}");
    let args = |off: u64| json!({"id": id, "offset": off});
    let (all, end) = download(c, "fs.zip_read", args(0)).unwrap();
    assert_eq!(all.len() as u64, size);
    assert_eq!(end["sha256"], sha(&all));
    // the second half from an offset (the download resumed) joins the first part
    let cut = (size / 3) as usize;
    let (rest, end2) = download(c, "fs.zip_read", args(cut as u64)).unwrap();
    assert_eq!([&all[..cut], &rest[..]].concat(), all);
    assert_eq!(end2["sha256"], sha(&all), "the checksum is of the whole zip");
    let z = zip::ZipArchive::new(Cursor::new(all)).unwrap();
    let n = sorted_names(&z);
    assert!(n.contains(&"world/big.bin".to_string()) && n.contains(&"world/level.dat".to_string()), "{n:?}");
    assert_eq!(code_of(download(c, "fs.zip_read", args(size + 1))), "bad_args");
    // a nonsense id never reaches the file system
    assert_eq!(code_of(download(c, "fs.zip_read", json!({"id": "../../etc/passwd"}))), "bad_args");
    assert_eq!(code_of(download(c, "fs.zip_read", json!({"id": "0".repeat(32)}))), "not_found");
    assert_eq!(code_of(req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["nope"]}))), "not_found");
    assert_eq!(code_of(req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": []}))), "bad_args");
    assert_eq!(code_of(req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["../x"]}))), "bad_path");
    // drop deletes it (and is fine twice)
    req(c, "fs.zip_drop", json!({"id": id})).unwrap();
    req(c, "fs.zip_drop", json!({"id": id})).unwrap();
    assert_eq!(code_of(download(c, "fs.zip_read", args(0))), "not_found");
    // no part is left in the zips folder
    let left: Vec<String> = std::fs::read_dir(e.d.paths().state().join("zips")).unwrap().flatten().map(|d| d.file_name().to_string_lossy().to_string()).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn old_zips_and_parts_are_cleaned_by_the_next_build() {
    let e = start();
    let c = &e.c;
    make_world(&e.server_dir("s1"), "world");
    let zdir = e.d.paths().state().join("zips");
    std::fs::create_dir_all(&zdir).unwrap();
    let old = zdir.join(format!("{}.zip", "a".repeat(32)));
    let old_part = zdir.join(format!("{}.zip.mcpart", "b".repeat(32)));
    let fresh = zdir.join(format!("{}.zip", "c".repeat(32)));
    for p in [&old, &old_part, &fresh] {
        std::fs::write(p, b"x").unwrap();
    }
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 3600);
    for p in [&old, &old_part] {
        std::fs::File::options().write(true).open(p).unwrap().set_modified(long_ago).unwrap();
    }
    let built = req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["world"]})).unwrap();
    assert!(!old.exists() && !old_part.exists(), "the old ones are gone");
    assert!(fresh.exists(), "a recent one stays");
    req(c, "fs.zip_drop", json!({"id": built["id"]})).unwrap();
}

#[test]
fn a_cancelled_zip_build_leaves_nothing_behind() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    // many files so the build is still running when the client cancels it
    for i in 0..300 {
        std::fs::write(sd.join(format!("world/f{i}.bin")), blob(60_000, i + 1)).unwrap();
    }
    let s = c.open("fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["world"]})).unwrap();
    s.cancel();
    let zdir = e.d.paths().state().join("zips");
    std::thread::sleep(Duration::from_millis(300));
    wait_for("no part left", || std::fs::read_dir(&zdir).map(|r| !r.flatten().any(|d| d.file_name().to_string_lossy().ends_with(".mcpart"))).unwrap_or(true));
    // and the agent still builds
    let built = req(c, "fs.zip_build", json!({"server": "s1", "root": "server", "paths": ["world/level.dat"]})).unwrap();
    req(c, "fs.zip_drop", json!({"id": built["id"]})).unwrap();
}

// ---- the path class of a restore: nothing outside the server folder, no links, no bombs ----

fn evil_zip(entries: &[(&str, Option<u32>, Vec<u8>)]) -> Vec<u8> {
    // (the zip writer may tidy a name like `../x`: entries are written under a placeholder of the same length and the real name is patched into the
    // local header and the central directory)
    let mut buf = Cursor::new(Vec::new());
    let mut patches: Vec<(String, String)> = Vec::new();
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        for (i, (name, mode, data)) in entries.iter().enumerate() {
            let o = zip::write::SimpleFileOptions::default();
            let _ = mode;
            let ph: String = std::iter::repeat_n((b'Q' + i as u8) as char, name.len()).collect();
            patches.push((ph.clone(), name.to_string()));
            z.start_file(ph, o).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    let mut bytes = buf.into_inner();
    for (ph, real) in patches {
        let (p, r) = (ph.as_bytes(), real.as_bytes());
        let mut n = 0;
        let mut at = 0;
        while at + p.len() <= bytes.len() {
            if &bytes[at..at + p.len()] == p {
                bytes[at..at + p.len()].copy_from_slice(r);
                n += 1;
                at += p.len();
            } else {
                at += 1;
            }
        }
        assert!(n >= 2, "the name {real} was patched in the header and the directory");
    }
    // the file type of an entry (the zip writer keeps only the permission bits): `unix mode << 16` in the central directory's external attributes
    for (name, mode, _) in entries {
        let Some(mode) = mode else { continue };
        let mut found = false;
        for at in 0..bytes.len().saturating_sub(46 + name.len()) {
            if &bytes[at..at + 4] == b"PK\x01\x02" && &bytes[at + 46..at + 46 + name.len()] == name.as_bytes() {
                bytes[at + 5] = 3; // made on Unix
                bytes[at + 38..at + 42].copy_from_slice(&(mode << 16).to_le_bytes());
                found = true;
            }
        }
        assert!(found, "central entry of {name}");
    }
    bytes
}

/// Restores `bytes` as the backup `evil-20200101-000000.zip` of `s1`; returns the refusal code and checks nothing was written anywhere.
fn restore_refused(e: &Env, label: &str, bytes: &[u8]) -> String {
    let c = &e.c;
    let sd = e.server_dir("s1");
    let outside = sd.parent().unwrap();
    let before: Vec<String> = std::fs::read_dir(&sd).unwrap().flatten().map(|d| d.file_name().to_string_lossy().to_string()).collect();
    std::fs::create_dir_all(e.d.paths().backups().join("s1")).unwrap();
    std::fs::write(e.d.paths().backups().join("s1").join("evil-20200101-000000.zip"), bytes).unwrap();
    let r = req(c, "backup.restore", json!({"server": "s1", "file": "evil-20200101-000000.zip", "stop_first": true}));
    assert!(r.is_err(), "{label}: the restore went through: {r:?}");
    let code = code_of(r);
    let after: Vec<String> = std::fs::read_dir(&sd).unwrap().flatten().map(|d| d.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(before, after, "the server folder is untouched");
    assert!(!outside.join("x").exists() && !outside.join("pwned").exists() && !sd.join("x").exists());
    code
}

#[test]
fn a_restore_refuses_zip_slip_links_devices_and_oversized_entries() {
    let e = start();
    make_world(&e.server_dir("s1"), "world");
    // zip slip: `..` anywhere, an absolute path, a backslash
    for name in ["../x", "evil/../../x", "/tmp/pwned", "evil\\..\\x"] {
        let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), (name, None, b"p".to_vec())]);
        assert_eq!(restore_refused(&e, name, &z), "bad_args", "{name}");
    }
    // a symlink entry (mode 120777) and a device entry (mode 20666)
    let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), ("evil/link", Some(0o120777), b"/etc".to_vec())]);
    assert_eq!(restore_refused(&e, "symlink", &z), "bad_args");
    let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), ("evil/dev", Some(0o020666), Vec::new())]);
    assert_eq!(restore_refused(&e, "device", &z), "bad_args");
    // one entry over the per-entry cap, and the sum over the total cap (the caps are lowered for this test: the other tests' worlds are tiny)
    use std::sync::atomic::Ordering::Relaxed;
    let (old_e, old_t) = (mc_agent::restore::MAX_ENTRY_BYTES.load(Relaxed), mc_agent::restore::MAX_TOTAL_BYTES.load(Relaxed));
    mc_agent::restore::MAX_ENTRY_BYTES.store(50_000, Relaxed);
    let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), ("evil/big.bin", None, vec![7u8; 60_000])]);
    let c1 = restore_refused(&e, "entry cap", &z);
    mc_agent::restore::MAX_ENTRY_BYTES.store(old_e, Relaxed);
    mc_agent::restore::MAX_TOTAL_BYTES.store(100_000, Relaxed);
    let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), ("evil/a.bin", None, vec![7u8; 40_000]), ("evil/b.bin", None, vec![8u8; 40_000]), ("evil/c.bin", None, vec![9u8; 40_000])]);
    let c2 = restore_refused(&e, "total cap", &z);
    mc_agent::restore::MAX_TOTAL_BYTES.store(old_t, Relaxed);
    assert_eq!((c1.as_str(), c2.as_str()), ("bad_args", "bad_args"));
    // a zip bomb: 64 MiB of zeros packs to about 64 KB
    let z = evil_zip(&[("evil/level.dat", None, b"l".to_vec()), ("evil/zeros.bin", None, vec![0u8; 64 << 20])]);
    assert_eq!(restore_refused(&e, "bomb", &z), "bad_args");
    // and a normal backup still restores afterwards
    let ok = req(&e.c, "backup.now", json!({"server": "s1", "world": "world"})).unwrap();
    req(&e.c, "backup.restore", json!({"server": "s1", "file": ok["file"]})).unwrap();
}
