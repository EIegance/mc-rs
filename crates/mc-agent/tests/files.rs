//! RM-3 tests: the file API, worlds and backups of the agent, over a real daemon on 127.0.0.1 in a temp root (`fake_serve` as the server).
#![cfg(unix)]

use mc_agent::backup::{self, Outcome};
use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state::{self, Paths};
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

// ---- files ----

#[test]
fn upload_resume_download_and_zip_round_trip() {
    let e = start();
    let c = &e.c;
    req(c, "fs.mkdir", s1("data/sub")).unwrap();
    let data = blob(3_000_000, 1);

    // a plain upload, then the download comes back identical with the sha256 of the whole file
    let r = upload(c, with(s1("data/a.bin"), "size", json!(data.len())), &data).unwrap();
    assert_eq!(r["sha256"], sha(&data).as_str());
    assert_eq!(std::fs::read(e.server_dir("s1").join("data/a.bin")).unwrap(), data);
    let (got, end) = download(c, "fs.read", with(s1("data/a.bin"), "offset", json!(0))).unwrap();
    assert_eq!(got, data);
    assert_eq!(end["sha256"], sha(&data).as_str());
    assert_eq!(end["size"], data.len());
    // a download from an offset: the tail, and the hash of the whole file
    let (tail, end) = download(c, "fs.read", with(s1("data/a.bin"), "offset", json!(2_999_000))).unwrap();
    assert_eq!(tail, data[2_999_000..]);
    assert_eq!(end["sha256"], sha(&data).as_str());
    assert_eq!(code_of(download(c, "fs.read", with(s1("data/a.bin"), "offset", json!(4_000_000)))), "bad_args");

    // resume: a part with the first 1 MB is there; the agent reports it and only the rest is sent
    let part = e.server_dir("s1").join("data/b.bin.mcpart");
    let part2 = e.server_dir("s1").join("data/b2.bin.mcpart");
    std::fs::write(&part, &data[..1_000_000]).unwrap();
    let mut t = c.upload("fs.write", with(s1("data/b.bin"), "size", json!(data.len())), Cursor::new(data.clone()), data.len() as u64);
    let r = loop {
        if let Some(r) = t.poll() {
            break r;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(r.unwrap()["sha256"], sha(&data).as_str());
    assert!(!part.exists());
    assert_eq!(std::fs::read(e.server_dir("s1").join("data/b.bin")).unwrap(), data);

    // a part that does not belong to the file (wrong prefix): the checksum catches it and the part is dropped
    std::fs::write(&part2, blob(500, 99)).unwrap();
    assert_eq!(code_of(upload(c, with(s1("data/b2.bin"), "size", json!(data.len())), &data)), "io");
    assert!(!part2.exists() && !e.server_dir("s1").join("data/b2.bin").exists());

    // listings hide the parts; a part left behind by a cancelled upload is only a resume point
    std::fs::write(&part, b"zz").unwrap();
    let list = req(c, "fs.list", s1("data")).unwrap();
    assert_eq!(names(&list), ["sub", "a.bin", "b.bin"]);

    // a folder as a zip: entries, content; a link inside is left out
    std::os::unix::fs::symlink("a.bin", e.server_dir("s1").join("data/link")).unwrap();
    let (zipped, end) = download(c, "fs.zip", json!({"server": "s1", "root": "server", "paths": ["data"]})).unwrap();
    assert_eq!(end["entries"], 4); // data/, data/sub/, a.bin, b.bin
    let mut z = zip::ZipArchive::new(Cursor::new(zipped)).unwrap();
    let entries = sorted_names(&z);
    assert_eq!(entries, ["data/", "data/a.bin", "data/b.bin", "data/sub/"]);
    let mut body = Vec::new();
    z.by_name("data/a.bin").unwrap().read_to_end(&mut body).unwrap();
    assert_eq!(body, data);
    // the whole root: no folder name around the content
    let (zipped, _) = download(c, "fs.zip", json!({"server": "s1", "root": "server", "paths": [""]})).unwrap();
    let z = zip::ZipArchive::new(Cursor::new(zipped)).unwrap();
    assert!(sorted_names(&z).contains(&"data/a.bin".to_string()), "{:?}", sorted_names(&z));
    assert_eq!(code_of(download(c, "fs.zip", json!({"server": "s1", "root": "server", "paths": ["nope"]}))), "not_found");
    let _ = e.root();
}

#[test]
fn the_confinement_refuses_dotdot_absolute_and_links_out() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    std::fs::write(sd.join("ok.txt"), b"fine").unwrap();
    std::os::unix::fs::symlink("/etc", sd.join("etc")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", sd.join("passwd")).unwrap();
    std::os::unix::fs::symlink("ok.txt", sd.join("inside")).unwrap();

    for bad in ["../x", "a/../../x", "/etc/passwd", "a\\b", "a//b", "./a", "x\u{0}y"] {
        assert_eq!(code_of(req(c, "fs.list", s1(bad))), "bad_path", "{bad:?}");
        assert_eq!(code_of(req(c, "fs.delete", json!({"server": "s1", "root": "server", "paths": [bad]}))), "bad_path", "{bad:?}");
        assert_eq!(code_of(req(c, "fs.mkdir", s1(bad))), "bad_path", "{bad:?}");
    }
    assert_eq!(code_of(req(c, "fs.list", json!({"server": "s1", "root": "world", "path": ""}))), "bad_path");
    assert_eq!(code_of(req(c, "fs.list", json!({"server": "../s1", "root": "server", "path": ""}))), "bad_path");
    assert_eq!(code_of(req(c, "fs.list", json!({"server": "zz", "root": "server", "path": ""}))), "not_found");

    // a link to /etc: listed as a link, never followed
    let list = req(c, "fs.list", s1("")).unwrap();
    let kinds: Vec<(String, String)> = list["entries"].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().into(), e["kind"].as_str().unwrap().into())).collect();
    assert!(kinds.contains(&("etc".into(), "link".into())) && kinds.contains(&("ok.txt".into(), "file".into())), "{kinds:?}");
    assert_eq!(code_of(req(c, "fs.list", s1("etc"))), "bad_path");
    assert_eq!(code_of(download(c, "fs.read", with(s1("etc/hostname"), "offset", json!(0)))), "bad_path");
    assert_eq!(code_of(download(c, "fs.read", with(s1("passwd"), "offset", json!(0)))), "bad_path");
    assert_eq!(code_of(download(c, "fs.text_get", s1("passwd"))), "bad_path");
    assert_eq!(code_of(upload(c, with(s1("etc/evil"), "size", json!(3)), b"abc")), "bad_path");
    assert_eq!(code_of(req(c, "fs.mkdir", s1("etc/newdir"))), "bad_path");
    assert_eq!(code_of(req(c, "fs.copy", json!({"server": "s1", "root": "server", "from": "etc/hostname", "to": "h"}))), "bad_path");
    assert_eq!(code_of(download(c, "fs.zip", json!({"server": "s1", "root": "server", "paths": ["etc/hostname"]}))), "bad_path");
    assert!(!Path::new("/etc/evil").exists() && !Path::new("/etc/newdir").exists());
    // a link that stays inside the root works
    assert_eq!(download(c, "fs.read", with(s1("inside"), "offset", json!(0))).unwrap().0, b"fine");

    // copy keeps a link a link (one that stays inside); a link that points out cannot be copied (the API never makes one); delete removes
    // the link, never what it points to
    req(c, "fs.copy", json!({"server": "s1", "root": "server", "from": "inside", "to": "inside2"})).unwrap();
    assert!(std::fs::symlink_metadata(sd.join("inside2")).unwrap().file_type().is_symlink());
    assert_eq!(code_of(req(c, "fs.copy", json!({"server": "s1", "root": "server", "from": "etc", "to": "etc2"}))), "bad_path");
    assert!(std::fs::symlink_metadata(sd.join("etc2")).is_err(), "no half copy");
    std::os::unix::fs::symlink("/etc", sd.join("etc2")).unwrap();
    req(c, "fs.delete", json!({"server": "s1", "root": "server", "paths": ["etc", "etc2", "passwd"]})).unwrap();
    assert!(!sd.join("etc").exists() && Path::new("/etc/passwd").exists());
    // the root itself cannot be deleted or renamed
    assert_eq!(code_of(req(c, "fs.delete", json!({"server": "s1", "root": "server", "paths": [""]}))), "bad_path");
    assert_eq!(code_of(req(c, "fs.rename", json!({"server": "s1", "root": "server", "from": "", "to": "x"}))), "bad_path");
}

#[test]
fn text_get_put_with_a_conflict_check() {
    let e = start();
    let c = &e.c;
    let put = |path: &str, text: &[u8], if_sha: Option<&str>| {
        let mut a = s1(path);
        if let Some(s) = if_sha {
            a["if_sha256"] = json!(s);
        }
        c.upload("fs.text_put", a, Cursor::new(text.to_vec()), text.len() as u64).wait()
    };
    // a new file (no version asked), then read it back
    let v1 = put("server.properties", b"motd=one\n", None).unwrap();
    assert_eq!(v1["sha256"], sha(b"motd=one\n").as_str());
    let (text, end) = download(c, "fs.text_get", s1("server.properties")).unwrap();
    assert_eq!(text, b"motd=one\n");
    assert_eq!(end["sha256"], v1["sha256"]);
    // an edit based on the loaded version goes through; the second one from the same old version conflicts
    let v2 = put("server.properties", b"motd=two\n", Some(v1["sha256"].as_str().unwrap())).unwrap();
    assert_eq!(code_of(put("server.properties", b"motd=three\n", Some(v1["sha256"].as_str().unwrap()))), "conflict");
    assert_eq!(std::fs::read(e.server_dir("s1").join("server.properties")).unwrap(), b"motd=two\n");
    put("server.properties", b"motd=three\n", Some(v2["sha256"].as_str().unwrap())).unwrap();
    // a version for a file that does not exist is a conflict too (it was deleted meanwhile)
    assert_eq!(code_of(put("gone.txt", b"x", Some(&sha(b"x")))), "conflict");
    assert!(!e.server_dir("s1").join("gone.txt").exists());
    // limits and kinds
    assert_eq!(code_of(put("bin.txt", &[0xff, 0xfe, 0x00], None)), "binary");
    assert_eq!(code_of(put("big.txt", &vec![b'a'; 2 * 1024 * 1024 + 1], None)), "too_large");
    std::fs::write(e.server_dir("s1").join("blob.dat"), [1u8, 0, 2]).unwrap();
    assert_eq!(code_of(download(c, "fs.text_get", s1("blob.dat"))), "binary");
    std::fs::write(e.server_dir("s1").join("big.dat"), vec![b'a'; 2 * 1024 * 1024 + 1]).unwrap();
    assert_eq!(code_of(download(c, "fs.text_get", s1("big.dat"))), "too_large");
    assert_eq!(code_of(download(c, "fs.text_get", s1("missing.txt"))), "not_found");
    // no part file is left
    assert!(!e.server_dir("s1").join("server.properties.mcpart").exists());
}

#[test]
fn list_order_paging_and_hidden_parts() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    for i in 0..450 {
        std::fs::write(sd.join(format!("f{i:03}.txt")), b"x").unwrap();
    }
    std::fs::create_dir(sd.join("Zdir")).unwrap();
    std::fs::create_dir(sd.join("adir")).unwrap();
    std::fs::write(sd.join("x.bin.mcpart"), b"p").unwrap();
    let base = std::fs::read_dir(&sd).unwrap().count() - 453; // what `server.create` made (the hidden part file counts here)
    let want = 452 + base;
    let p0 = req(c, "fs.list", s1("")).unwrap();
    assert_eq!(p0["total"], want);
    assert_eq!(p0["has_more"], true); // (`more` is the protocol's own field: a RES with it is a header)
    // folders first, then by name (case-insensitive)
    let kinds: Vec<&str> = p0["entries"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect();
    let first_file = kinds.iter().position(|k| *k == "file").unwrap();
    assert!(kinds[..first_file].iter().all(|k| *k == "dir") && kinds[first_file..].iter().all(|k| *k == "file"), "{kinds:?}");
    let n0 = names(&p0);
    let pos = |n: &str| n0.iter().position(|x| x == n).unwrap();
    assert!(pos("adir") < pos("Zdir") && pos("Zdir") < first_file && pos("f000.txt") < pos("f001.txt"), "{n0:?}");
    let p1 = req(c, "fs.list", with(s1(""), "page", json!(1))).unwrap();
    let p2 = req(c, "fs.list", with(s1(""), "page", json!(2))).unwrap();
    assert_eq!((p1["has_more"].clone(), p2["has_more"].clone()), (json!(true), json!(false)));
    assert_eq!(names(&p0).len() + names(&p1).len() + names(&p2).len(), want);
    assert!(!names(&p2).iter().any(|n| n.ends_with(".mcpart")));
    assert_eq!(names(&req(c, "fs.list", with(s1(""), "page", json!(9))).unwrap()).len(), 0);
    assert_eq!(code_of(req(c, "fs.list", s1("nope"))), "not_found");
    assert_eq!(code_of(req(c, "fs.list", s1("f000.txt"))), "bad_path");
}

#[test]
fn mkdir_rename_copy_delete() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    let op = |name: &str, a: Value| req(c, name, with(with(a, "server", json!("s1")), "root", json!("server")));
    op("fs.mkdir", json!({"path": "a/b/c"})).unwrap();
    op("fs.mkdir", json!({"path": "a/b/c"})).unwrap(); // already there: fine
    std::fs::write(sd.join("a/b/f.txt"), blob(200_000, 3)).unwrap();
    std::fs::write(sd.join("a/top.txt"), b"top").unwrap();
    assert_eq!(code_of(op("fs.mkdir", json!({"path": "a/top.txt"}))), "exists");
    // copy a folder (with progress), refuse into itself / onto something
    let s = c.open("fs.copy", json!({"server": "s1", "root": "server", "from": "a", "to": "a2"})).unwrap();
    let mut last = None;
    let done = loop {
        match s.recv_timeout(WAIT).unwrap() {
            Some(Inbound::Event(v)) => last = Some(v),
            Some(Inbound::Res { value, more: false }) => break value,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(done["ok"], true);
    assert_eq!(done["bytes"], 200_003);
    let _ = last; // progress events are rate limited: a quick copy may send none
    assert_eq!(std::fs::read(sd.join("a2/b/f.txt")).unwrap(), std::fs::read(sd.join("a/b/f.txt")).unwrap());
    assert!(sd.join("a2/b/c").is_dir());
    assert_eq!(code_of(op("fs.copy", json!({"from": "a", "to": "a2"}))), "exists");
    assert_eq!(code_of(op("fs.copy", json!({"from": "a", "to": "a/b/in"}))), "bad_args");
    assert_eq!(code_of(op("fs.copy", json!({"from": "nope", "to": "z"}))), "not_found");
    // rename / move
    op("fs.rename", json!({"from": "a2", "to": "moved"})).unwrap();
    assert!(!sd.join("a2").exists() && sd.join("moved/top.txt").exists());
    assert_eq!(code_of(op("fs.rename", json!({"from": "moved", "to": "a"}))), "exists");
    assert_eq!(code_of(op("fs.rename", json!({"from": "moved", "to": "moved/x"}))), "bad_args");
    assert_eq!(code_of(op("fs.rename", json!({"from": "nope", "to": "z"}))), "not_found");
    op("fs.rename", json!({"from": "moved/top.txt", "to": "a/moved-top.txt"})).unwrap();
    // delete several, recursive; one missing path refuses the whole request and deletes nothing
    assert_eq!(code_of(op("fs.delete", json!({"paths": ["moved", "ghost"]}))), "not_found");
    assert!(sd.join("moved").exists());
    let r = op("fs.delete", json!({"paths": ["moved", "a/moved-top.txt"]})).unwrap();
    assert!(r["deleted"].as_u64().unwrap() >= 4, "{r}");
    assert!(!sd.join("moved").exists() && !sd.join("a/moved-top.txt").exists() && sd.join("a/b/f.txt").exists());
    assert_eq!(code_of(op("fs.delete", json!({"paths": []}))), "bad_args");
}

#[test]
fn the_fifth_transfer_at_once_is_busy_and_a_giant_write_has_no_space() {
    let e = start();
    let c = &e.c;
    let mut held = Vec::new();
    for i in 0..4 {
        let s = c.open("fs.write", with(s1(&format!("t{i}.bin")), "size", json!(10))).unwrap();
        match s.recv_timeout(WAIT).unwrap() {
            Some(Inbound::Res { more: true, .. }) => {}
            other => panic!("{other:?}"),
        }
        held.push(s);
    }
    assert_eq!(code_of(download(c, "fs.read", with(s1("t0.bin"), "offset", json!(0)))), "busy");
    for s in held {
        s.cancel();
    }
    wait_for("the slots to free", || upload(c, with(s1("ok.bin"), "size", json!(3)), b"abc").is_ok());
    assert_eq!(code_of(upload(c, with(s1("huge.bin"), "size", json!(1u64 << 60)), b"")), "no_space");
}

#[test]
fn fs_watch_reports_changes_of_named_files() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    std::fs::write(sd.join("server.properties"), b"a=1\n").unwrap();
    let s = c.open("fs.watch", json!({"server": "s1", "names": ["server.properties", "ops.txt"]})).unwrap();
    match s.recv_timeout(WAIT).unwrap() {
        Some(Inbound::Res { value, more: true }) => {
            assert_eq!(value["files"]["server.properties"], sha(b"a=1\n").as_str());
            assert!(value["files"]["ops.txt"].is_null());
        }
        other => panic!("{other:?}"),
    }
    std::fs::write(sd.join("server.properties"), b"a=22\n").unwrap();
    let ev = event_until(&s, "the change", |v| v["name"] == "server.properties");
    assert_eq!(ev["sha256"], sha(b"a=22\n").as_str());
    std::fs::write(sd.join("ops.txt"), b"Alice\n").unwrap();
    let ev = event_until(&s, "the new file", |v| v["name"] == "ops.txt");
    assert_eq!(ev["sha256"], sha(b"Alice\n").as_str());
    std::fs::remove_file(sd.join("ops.txt")).unwrap();
    let ev = event_until(&s, "the removal", |v| v["name"] == "ops.txt");
    assert!(ev["sha256"].is_null());
    s.cancel();
    assert_eq!(code_of(req(c, "fs.watch", json!({"server": "s1", "names": ["../x"]}))), "bad_path");
}

// ---- worlds ----

#[test]
fn worlds_list_copy_delete_and_the_running_and_busy_refusals() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    std::fs::create_dir(sd.join("not-a-world")).unwrap();
    let l = req(c, "worlds.list", json!({"server": "s1"})).unwrap();
    assert_eq!(l["level_name"], "world");
    assert_eq!(l["worlds"].as_array().unwrap().len(), 1);
    assert_eq!(l["worlds"][0]["name"], "world");
    assert!(l["worlds"][0]["size"].as_u64().unwrap() >= 5000);

    req(c, "worlds.copy", json!({"server": "s1", "world": "world", "new_name": "copy"})).unwrap();
    assert!(sd.join("copy/level.dat").exists() && !sd.join("copy/session.lock").exists());
    assert_eq!(code_of(req(c, "worlds.copy", json!({"server": "s1", "world": "world", "new_name": "copy"}))), "exists");
    assert_eq!(code_of(req(c, "worlds.copy", json!({"server": "s1", "world": "nope", "new_name": "x"}))), "not_found");
    assert_eq!(code_of(req(c, "worlds.copy", json!({"server": "s1", "world": "world", "new_name": "../x"}))), "bad_path");
    assert_eq!(code_of(req(c, "worlds.delete", json!({"server": "s1", "world": "not-a-world"}))), "not_found");
    assert_eq!(code_of(req(c, "worlds.delete", json!({"server": "s1", "world": "../s1"}))), "bad_path");

    // a backup or another world task of the server holds the lock: busy
    let guard = backup::try_task_lock(&e.d.ctx.paths, "s1").unwrap();
    assert_eq!(code_of(req(c, "worlds.delete", json!({"server": "s1", "world": "copy"}))), "busy");
    assert_eq!(code_of(req(c, "worlds.copy", json!({"server": "s1", "world": "world", "new_name": "c2"}))), "busy");
    assert_eq!(code_of(req(c, "backup.now", json!({"server": "s1"}))), "busy");
    drop(guard);

    // while the server runs both are refused
    req(c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || req(c, "server.status", json!({"server": "s1"})).unwrap()["status"] == "running");
    assert_eq!(code_of(req(c, "worlds.delete", json!({"server": "s1", "world": "copy"}))), "running");
    assert_eq!(code_of(req(c, "worlds.copy", json!({"server": "s1", "world": "world", "new_name": "c2"}))), "running");
    req(c, "server.stop", json!({"server": "s1"})).unwrap();
    wait_for("stopped", || req(c, "server.status", json!({"server": "s1"})).unwrap()["status"] == "stopped");
    req(c, "worlds.delete", json!({"server": "s1", "world": "copy"})).unwrap();
    assert!(!sd.join("copy").exists());
}

#[test]
fn put_lang_jar_checks_size_checksum_and_zip_header() {
    let e = start();
    let c = &e.c;
    let jar = {
        let mut v = b"PK\x03\x04".to_vec();
        v.extend(blob(100_000, 5));
        v
    };
    let put = |data: &[u8], sha_hex: &str| c.upload("agent.put_lang_jar", json!({"size": data.len(), "sha256": sha_hex}), Cursor::new(data.to_vec()), data.len() as u64).wait();
    assert_eq!(code_of(put(&jar, &sha(b"other"))), "io");
    assert!(!e.d.paths().lang_jar().exists());
    assert_eq!(code_of(put(b"not a jar at all", &sha(b"not a jar at all"))), "bad_args");
    put(&jar, &sha(&jar)).unwrap();
    assert_eq!(std::fs::read(e.d.paths().lang_jar()).unwrap(), jar);
    assert_eq!(code_of(c.upload("agent.put_lang_jar", json!({"size": 1u64 << 40, "sha256": "00"}), Cursor::new(Vec::new()), 0).wait()), "too_large");
}

// ---- backups ----

#[test]
fn a_backup_of_a_running_server_saves_in_order_and_retention_keeps_n() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    std::fs::write(sd.join("server.properties"), b"level-name=world\nserver-port=25565\n").unwrap();
    req(c, "server.config.set", json!({"server": "s1", "backup": {"keep": 2}})).unwrap();

    // stopped: a plain copy, no console traffic
    let r = req(c, "backup.now", json!({"server": "s1"})).unwrap();
    assert_eq!(r["save"], "none");
    assert_eq!(r["world"], "world");
    let file = r["file"].as_str().unwrap().to_string();
    assert!(file.starts_with("world-") && file.ends_with(".zip"), "{file}");
    {
        let f = std::fs::File::open(e.d.paths().backups().join("s1").join(&file)).unwrap();
        let z = zip::ZipArchive::new(f).unwrap();
        let n = sorted_names(&z);
        assert_eq!(n, ["world/level.dat", "world/region/", "world/region/r.0.0.mca"]); // session.lock left out
    }

    // running: save-off, save-all, (written), then the copy, then save-on
    req(c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || req(c, "server.status", json!({"server": "s1"})).unwrap()["status"] == "running");
    let sub = c.open("console.subscribe", json!({"server": "s1"})).unwrap();
    assert!(matches!(sub.recv_timeout(WAIT).unwrap(), Some(Inbound::Res { more: true, .. })));
    let r = req(c, "backup.now", json!({"server": "s1", "world": "world"})).unwrap();
    assert_eq!(r["save"], "confirmed");
    let mut seen = Vec::new();
    for (what, text) in [("save-off", "Turned off world auto-saving"), ("save-all", "[save-all] the world is written"), ("save-on", "Turned on world auto-saving")] {
        let ev = event_until(&sub, what, |v| v["t"] == "line" && v["text"].as_str().is_some_and(|t| t.contains(text)));
        seen.push((what, ev["seq"].as_u64().unwrap()));
    }
    let seq = |w: &str| seen.iter().find(|s| s.0 == w).unwrap().1;
    assert!(seq("save-off") < seq("save-all") && seq("save-all") < seq("save-on"), "{seen:?}");
    // retention: keep 2 of 3 (the oldest goes)
    let r3 = req(c, "backup.now", json!({"server": "s1"})).unwrap();
    assert_eq!(r3["deleted"], json!([file]));
    let list = req(c, "backup.list", json!({"server": "s1"})).unwrap();
    let files: Vec<&str> = list["backups"].as_array().unwrap().iter().map(|b| b["file"].as_str().unwrap()).collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(!files.contains(&file.as_str()) && files[0] > files[1], "newest first: {files:?}");
    assert_eq!(list["backups"][0]["world"], "world");
    assert!(list["backups"][0]["size"].as_u64().unwrap() > 0);
    // the backups are downloadable through the file API (root `backups`)
    let name = files[0];
    let (zipped, end) = download(c, "fs.read", json!({"server": "s1", "root": "backups", "path": name, "offset": 0})).unwrap();
    assert_eq!(end["sha256"], sha(&zipped).as_str());
    assert!(zip::ZipArchive::new(Cursor::new(zipped)).is_ok());

    // delete: a plain name only
    assert_eq!(code_of(req(c, "backup.delete", json!({"server": "s1", "file": "../../etc/passwd"}))), "bad_path");
    assert_eq!(code_of(req(c, "backup.delete", json!({"server": "s1", "file": "notabackup.zip"}))), "bad_path");
    assert_eq!(code_of(req(c, "backup.delete", json!({"server": "s1", "file": "world-20200101-000000.zip"}))), "not_found");
    req(c, "backup.delete", json!({"server": "s1", "file": name})).unwrap();
    assert_eq!(req(c, "backup.list", json!({"server": "s1"})).unwrap()["backups"].as_array().unwrap().len(), 1);
    // a world that is not there
    assert_eq!(code_of(req(c, "backup.now", json!({"server": "s1", "world": "nothere"}))), "not_found");
    assert_eq!(code_of(req(c, "backup.now", json!({"server": "s1", "world": "../x"}))), "bad_path");
    assert_eq!(code_of(req(c, "backup.now", json!({"server": "zz"}))), "not_found");
    sub.cancel();
}

#[test]
fn retention_only_touches_the_backups_of_its_own_world() {
    let t = tempfile::tempdir().unwrap();
    for f in ["a-20260101-000001.zip", "a-20260101-000002.zip", "a-20260101-000003.zip", "a-b-20260101-000000.zip", "b-20260101-000001.zip", "note.zip", "a-20260101-000001.zip.part"] {
        std::fs::write(t.path().join(f), b"x").unwrap();
    }
    let gone = backup::apply_retention(t.path(), "a", 2);
    assert_eq!(gone, ["a-20260101-000001.zip"]);
    assert!(t.path().join("a-b-20260101-000000.zip").exists() && t.path().join("b-20260101-000001.zip").exists() && t.path().join("note.zip").exists());
    assert_eq!(backup::apply_retention(t.path(), "a", 0).len(), 1); // keep 0 means keep 1: never delete the last backup
    assert_eq!(backup::world_of_backup("my world-20260101-000000.zip"), Some("my world"));
    assert_eq!(backup::world_of_backup("a-b-20260101-000000.zip"), Some("a-b"));
    assert_eq!(backup::world_of_backup("20260101-000000.zip"), None);
}

#[test]
fn slots_follow_the_clock_at_and_every_hours() {
    let day = 1_893_456_000u64; // 2030-01-01 00:00 UTC
    // daily at 04:00 UTC
    assert_eq!(backup::latest_slot(day + 5 * 3600, 0, "04:00", 24), day + 4 * 3600);
    assert_eq!(backup::latest_slot(day + 3 * 3600, 0, "04:00", 24), day - 20 * 3600);
    assert_eq!(backup::latest_slot(day + 4 * 3600, 0, "04:00", 24), day + 4 * 3600);
    // local time two hours east of UTC: 04:00 local is 02:00 UTC
    assert_eq!(backup::latest_slot(day + 3 * 3600, 7200, "04:00", 24), day + 2 * 3600);
    // every 6 hours from 04:00: 04, 10, 16, 22
    assert_eq!(backup::latest_slot(day + 17 * 3600, 0, "04:00", 6), day + 16 * 3600);
    assert_eq!(backup::latest_slot(day + 23 * 3600, 0, "04:00", 6), day + 22 * 3600);
}

#[test]
fn the_schedule_skips_when_nobody_played() {
    let e = start();
    let c = &e.c;
    let sd = e.server_dir("s1");
    make_world(&sd, "world");
    let ctx = &e.d.ctx;
    let day = 1_893_456_000u64; // 2030-01-01 00:00 UTC; the slot is 04:00 UTC
    let at = |d: u64, h: u64| day + d * 86_400 + h * 3600;
    let count = || req(c, "backup.list", json!({"server": "s1"})).unwrap()["backups"].as_array().unwrap().len();

    // first sight (01.01. 05:00): nothing is made, the first one comes with the next slot
    assert!(backup::tick(ctx, at(0, 5), 0).is_empty());
    assert!(backup::tick(ctx, at(0, 6), 0).is_empty());
    assert_eq!(count(), 0);
    // 02.01. 05:00: the slot of 04:00 passed; a new server counts as played: a backup
    let out = backup::tick(ctx, at(1, 5), 0);
    assert!(matches!(out.as_slice(), [(n, Outcome::Backed(_))] if n == "s1"), "{out:?}");
    assert_eq!(count(), 1);
    // 03.01.: nobody joined: skipped (and nothing happens again within the same slot)
    let out = backup::tick(ctx, at(2, 5), 0);
    assert_eq!(out, [("s1".to_string(), Outcome::Skipped("nobody played since the last backup"))]);
    assert!(backup::tick(ctx, at(2, 6), 0).is_empty());
    assert_eq!(count(), 1);
    // 04.01. nobody again; then somebody joins (fake_serve prints the join line) and the next slot backs up
    assert_eq!(backup::tick(ctx, at(3, 5), 0).len(), 1);
    assert_eq!(count(), 1);
    req(c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || req(c, "server.status", json!({"server": "s1"})).unwrap()["status"] == "running");
    req(c, "server.command", json!({"server": "s1", "line": "join Alice"})).unwrap();
    let srv = e.d.supervisor().server("s1").unwrap();
    wait_for("the join", || srv.joins() > 0);
    // (the time is checked off the clock of the run: the join is seen by this tick even though the slot passes in the same call)
    let out = backup::tick(ctx, at(4, 5), 0);
    assert!(matches!(out.as_slice(), [(_, Outcome::Backed(_))]), "{out:?}");
    assert_eq!(count(), 2);
    // played is cleared by the backup (nobody is online): the next slot is skipped again
    req(c, "server.stop", json!({"server": "s1"})).unwrap();
    wait_for("stopped", || req(c, "server.status", json!({"server": "s1"})).unwrap()["status"] == "stopped");
    assert!(matches!(backup::tick(ctx, at(5, 5), 0).as_slice(), [(_, Outcome::Skipped(_))]));
    assert_eq!(count(), 2);
    // with only_if_played off every slot makes a backup
    req(c, "server.config.set", json!({"server": "s1", "backup": {"only_if_played": false, "keep": 5}})).unwrap();
    assert!(matches!(backup::tick(ctx, at(6, 5), 0).as_slice(), [(_, Outcome::Backed(_))]));
    assert_eq!(count(), 3);
    // a server without a world is skipped, not failed
    std::fs::remove_dir_all(sd.join("world")).unwrap();
    assert!(matches!(backup::tick(ctx, at(7, 5), 0).as_slice(), [(_, Outcome::Skipped("no world yet"))]));
    // a held task lock (a world task is running): the slot is kept for the next tick
    make_world(&sd, "world");
    let guard = backup::try_task_lock(&ctx.paths, "s1").unwrap();
    assert!(matches!(backup::tick(ctx, at(8, 5), 0).as_slice(), [(_, Outcome::Busy)]));
    drop(guard);
    assert!(matches!(backup::tick(ctx, at(8, 5), 0).as_slice(), [(_, Outcome::Backed(_))]));
}
