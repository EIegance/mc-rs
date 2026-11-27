//! SOAK-NIGHT: the headless driver of the remote-agent soak (`tools/scripts/soak_night.py`, lane `agent`). Not part of the Linux package.
//!
//!   agent_soak --addr 127.0.0.1:25590 --key FILE [--code CODE] --minutes N [--server default] [--seed S] [--max-mb 24]
//!
//! First run: `--code` (from `mc-agent pair`) pairs this PC and writes the key to FILE (+ FILE.agent, the agent's public key); later runs
//! just connect. Then, for N minutes, a seeded schedule of the things the Manager does: file uploads / downloads with sha256 checks,
//! uploads cut in the middle (the connection dropped, then resumed from the `.mcpart`), mkdir / copy / rename / delete / zip, text edits with
//! the conflict check, backups (list, download, validate, delete), server start / stop / restart with console traffic, worlds copy / delete,
//! reconnects. Output (one line each, the script greps them):
//!   `[op] NAME ok|FAIL detail`, `[tick] t=SEC ops=N fail=N`, last: `[agent_soak] ops N, failures F, ... AGENT-SOAK OK|FAILED`.
//! A refusal the schedule provokes on purpose (`busy`, `running`, `conflict`, `exists`) is not a failure; a wrong hash, an error, a closed
//! connection that does not come back, or a timeout is.

use mc_remote::{Conn, Error, Inbound, Keypair, Options};
use serde_json::{json, Value};
use std::io::{Cursor, Write};
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(120);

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

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn blob(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 24) as u8).collect()
    }
}

fn opts() -> Options {
    Options { handshake_timeout: Duration::from_secs(10), ..Options::default() }
}

struct Soak {
    addr: std::net::SocketAddr,
    key: Keypair,
    agent_pub: [u8; 32],
    c: Conn,
    server: String,
    rng: Rng,
    ops: u64,
    fails: u64,
    counts: std::collections::BTreeMap<&'static str, (u64, u64)>,
    max_bytes: usize,
}

fn sha(b: &[u8]) -> String {
    mc_remote::sha256_hex(b)
}

fn tolerated(e: &Error) -> bool {
    matches!(e, Error::Remote { code, .. } if matches!(code.as_str(), "busy" | "running" | "not_running" | "exists" | "conflict" | "not_found"))
}

impl Soak {
    fn req(&self, op: &str, args: Value) -> Result<Value, Error> {
        self.c.request(op, args).wait(WAIT)
    }
    fn s(&self, root: &str, path: &str) -> Value {
        json!({"server": self.server, "root": root, "path": path})
    }
    fn done(&mut self, name: &'static str, r: Result<String, String>) {
        self.ops += 1;
        let e = self.counts.entry(name).or_default();
        match r {
            Ok(d) => {
                e.0 += 1;
                println!("[op] {name} ok {d}");
            }
            Err(m) => {
                e.1 += 1;
                self.fails += 1;
                println!("[op] {name} FAIL {m}");
            }
        }
    }
    fn reconnect(&mut self) -> Result<(), String> {
        for i in 0..5 {
            match Conn::connect_with(self.addr, &self.key, &self.agent_pub, &opts()) {
                Ok(c) => {
                    self.c = c;
                    return Ok(());
                }
                Err(e) => {
                    println!("[reconnect] attempt {i}: {e}");
                    std::thread::sleep(Duration::from_secs(2 + i));
                }
            }
        }
        Err("cannot reconnect".into())
    }
    fn download(&self, op: &str, args: Value) -> Result<(Vec<u8>, Value), Error> {
        let b = Buf::default();
        let end = self.c.download(op, args, b.clone()).wait()?;
        Ok((b.bytes(), end))
    }
    fn upload(&self, path: &str, data: &[u8]) -> Result<Value, Error> {
        let mut a = self.s("server", path);
        a["size"] = json!(data.len());
        self.c.upload("fs.write", a, Cursor::new(data.to_vec()), data.len() as u64).wait()
    }

    /// The sizes of the files: mostly small, sometimes several MB.
    fn size(&mut self) -> usize {
        let n = match self.rng.below(10) {
            0..=4 => 1 + self.rng.below(60_000),
            5..=7 => 200_000 + self.rng.below(2_000_000),
            _ => 3_000_000 + self.rng.below(self.max_bytes as u64),
        };
        (n as usize).min(self.max_bytes)
    }

    fn op_roundtrip(&mut self) -> Result<String, String> {
        let n = self.size();
        let data = self.rng.blob(n);
        let name = format!("soak/f{}.bin", self.rng.below(40));
        let r = self.upload(&name, &data).map_err(|e| format!("upload {name}: {e}"))?;
        if r["sha256"] != sha(&data).as_str() {
            return Err(format!("upload {name}: wrong sha {}", r["sha256"]));
        }
        let (got, end) = self.download("fs.read", {
            let mut a = self.s("server", &name);
            a["offset"] = json!(0);
            a
        })
        .map_err(|e| format!("download {name}: {e}"))?;
        if got != data || end["sha256"] != sha(&data).as_str() {
            return Err(format!("download {name}: content differs ({} of {} bytes)", got.len(), data.len()));
        }
        Ok(format!("{name} {n} bytes"))
    }

    /// An upload whose connection is cut after part of it: the `.mcpart` stays, the new connection resumes.
    fn op_cut_upload(&mut self) -> Result<String, String> {
        let n = (2_500_000 + self.rng.below(self.max_bytes as u64) as usize).min(self.max_bytes.max(2_500_000));
        let data = self.rng.blob(n);
        let name = format!("soak/cut{}.bin", self.rng.below(6));
        let mut a = self.s("server", &name);
        a["size"] = json!(data.len());
        let mut t = self.c.upload("fs.write", a, Cursor::new(data.clone()), data.len() as u64);
        let cut_at = (data.len() as u64 / 4).max(1) + self.rng.below(data.len() as u64 / 2);
        let t0 = Instant::now();
        while t.bytes() < cut_at && t.poll().is_none() && t0.elapsed() < WAIT {
            std::thread::sleep(Duration::from_millis(2));
        }
        // the cut: close the connection under the running transfer (or cancel it)
        if self.rng.below(2) == 0 {
            self.c.close();
        } else {
            t.cancel();
        }
        let _ = t.wait();
        self.reconnect()?;
        std::thread::sleep(Duration::from_millis(300));
        let r = self.upload(&name, &data).map_err(|e| format!("resume {name}: {e}"))?;
        if r["sha256"] != sha(&data).as_str() {
            return Err(format!("resume {name}: wrong sha"));
        }
        let (got, _) = self.download("fs.read", {
            let mut a = self.s("server", &name);
            a["offset"] = json!(0);
            a
        })
        .map_err(|e| format!("resume download: {e}"))?;
        if got != data {
            return Err(format!("resume {name}: stored file differs"));
        }
        Ok(format!("{name} cut at {cut_at} of {}", data.len()))
    }

    fn op_tree(&mut self) -> Result<String, String> {
        let d = format!("tree/d{}", self.rng.below(8));
        let b = |s: &Soak, from: &str, to: &str| json!({"server": s.server, "root": "server", "from": from, "to": to});
        self.req("fs.mkdir", self.s("server", &format!("{d}/sub"))).or_else(|e| if tolerated(&e) { Ok(Value::Null) } else { Err(e) }).map_err(|e| format!("mkdir: {e}"))?;
        let data = self.rng.blob(5000);
        self.upload(&format!("{d}/sub/a.bin"), &data).map_err(|e| format!("upload: {e}"))?;
        let copy = format!("{d}-copy");
        let _ = self.req("fs.delete", json!({"server": self.server, "root": "server", "paths": [copy]}));
        self.req("fs.copy", b(self, &d, &copy)).map_err(|e| format!("copy: {e}"))?;
        let moved = format!("{d}-moved");
        let _ = self.req("fs.delete", json!({"server": self.server, "root": "server", "paths": [moved]}));
        self.req("fs.rename", b(self, &copy, &moved)).map_err(|e| format!("rename: {e}"))?;
        let l = self.req("fs.list", self.s("server", &moved)).map_err(|e| format!("list: {e}"))?;
        if l["entries"].as_array().map_or(true, |e| e.is_empty()) {
            return Err("list of the moved folder is empty".into());
        }
        let (z, _) = self.download("fs.zip", json!({"server": self.server, "root": "server", "paths": [moved]})).map_err(|e| format!("zip: {e}"))?;
        zip::ZipArchive::new(Cursor::new(z)).map_err(|e| format!("zip invalid: {e}"))?;
        self.req("fs.delete", json!({"server": self.server, "root": "server", "paths": [moved]})).map_err(|e| format!("delete: {e}"))?;
        Ok(d)
    }

    fn op_text(&mut self) -> Result<String, String> {
        let path = "soak/notes.txt";
        let put = |s: &Soak, text: &str, if_sha: Option<&str>| {
            let mut a = s.s("server", path);
            if let Some(x) = if_sha {
                a["if_sha256"] = json!(x);
            }
            s.c.upload("fs.text_put", a, Cursor::new(text.as_bytes().to_vec()), text.len() as u64).wait()
        };
        let v1 = put(self, &format!("one {}\n", self.rng.0), None).map_err(|e| format!("text_put: {e}"))?;
        let v2 = put(self, "two\n", v1["sha256"].as_str()).map_err(|e| format!("text_put 2: {e}"))?;
        match put(self, "three\n", v1["sha256"].as_str()) {
            Err(Error::Remote { code, .. }) if code == "conflict" => {}
            other => return Err(format!("the stale edit was not refused: {other:?}")),
        }
        let (t, end) = self.download("fs.text_get", self.s("server", path)).map_err(|e| format!("text_get: {e}"))?;
        if t != b"two\n" || end["sha256"] != v2["sha256"] {
            return Err("text_get returned the wrong text".into());
        }
        Ok("conflict check ok".into())
    }

    fn status(&self) -> Result<String, String> {
        let r = self.req("server.status", json!({"server": self.server})).map_err(|e| format!("status: {e}"))?;
        Ok(r["status"].as_str().unwrap_or("?").to_string())
    }
    fn wait_status(&self, want: &str, secs: u64) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(secs);
        let mut last = String::new();
        while Instant::now() < end {
            last = self.status()?;
            if last == want {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err(format!("status {want} not reached in {secs} s (last {last})"))
    }

    fn op_backup(&mut self) -> Result<String, String> {
        let r = match self.req("backup.now", json!({"server": self.server})) {
            Err(e) if tolerated(&e) => return Ok(format!("skipped: {e}")),
            r => r.map_err(|e| format!("backup.now: {e}"))?,
        };
        let file = r["file"].as_str().ok_or("backup.now: no file")?.to_string();
        let (z, end) = self.download("fs.read", json!({"server": self.server, "root": "backups", "path": file, "offset": 0})).map_err(|e| format!("backup download: {e}"))?;
        if end["sha256"] != sha(&z).as_str() {
            return Err("backup download: hash differs".into());
        }
        zip::ZipArchive::new(Cursor::new(&z)).map_err(|e| format!("backup zip invalid: {e}"))?;
        let l = self.req("backup.list", json!({"server": self.server})).map_err(|e| format!("backup.list: {e}"))?;
        if !l["backups"].as_array().is_some_and(|b| b.iter().any(|x| x["file"] == file.as_str())) {
            return Err(format!("{file} missing from backup.list"));
        }
        // retention is the agent's (keep N); delete every other one ourselves to exercise the op
        if self.rng.below(2) == 0 {
            self.req("backup.delete", json!({"server": self.server, "file": file})).map_err(|e| format!("backup.delete: {e}"))?;
        }
        Ok(format!("{file} {} bytes", z.len()))
    }

    fn op_power(&mut self) -> Result<String, String> {
        let st = self.status()?;
        if st == "stopped" || st == "crashed" {
            self.req("server.start", json!({"server": self.server})).map_err(|e| format!("start: {e}"))?;
            self.wait_status("running", 240)?;
            let sub = self.c.open("console.subscribe", json!({"server": self.server})).map_err(|e| format!("subscribe: {e}"))?;
            let _ = self.req("server.command", json!({"server": self.server, "line": "list"}));
            let end = Instant::now() + Duration::from_secs(15);
            let mut lines = 0;
            while Instant::now() < end && lines < 3 {
                if let Ok(Some(Inbound::Event(v))) = sub.recv_timeout(Duration::from_millis(200)) {
                    if v["t"] == "line" {
                        lines += 1;
                    }
                }
            }
            Ok(format!("started, {lines} console lines"))
        } else if self.rng.below(2) == 0 {
            self.req("server.restart", json!({"server": self.server})).map_err(|e| format!("restart: {e}"))?;
            std::thread::sleep(Duration::from_secs(3));
            self.wait_status("running", 240)?;
            Ok("restarted".into())
        } else {
            self.req("server.stop", json!({"server": self.server})).map_err(|e| format!("stop: {e}"))?;
            self.wait_status("stopped", 240)?;
            Ok("stopped".into())
        }
    }

    fn op_worlds(&mut self) -> Result<String, String> {
        let l = self.req("worlds.list", json!({"server": self.server})).map_err(|e| format!("worlds.list: {e}"))?;
        let Some(w) = l["worlds"].as_array().and_then(|w| w.iter().find_map(|x| x["name"].as_str().map(String::from))) else { return Ok("no world yet".into()) };
        let copy = format!("soakcopy{}", self.rng.below(3));
        match self.req("worlds.copy", json!({"server": self.server, "world": w, "new_name": copy})) {
            Ok(_) => {}
            Err(e) if tolerated(&e) => return Ok(format!("copy refused: {e}")),
            Err(e) => return Err(format!("worlds.copy: {e}")),
        }
        match self.req("worlds.delete", json!({"server": self.server, "world": copy})) {
            Ok(_) => Ok(format!("copied and deleted {copy}")),
            Err(e) if tolerated(&e) => Ok(format!("delete refused: {e}")),
            Err(e) => Err(format!("worlds.delete: {e}")),
        }
    }

    fn op_reconnect(&mut self) -> Result<String, String> {
        self.c.close();
        self.reconnect()?;
        let h = self.req("hello", json!({"pc_name": "agent-soak"})).map_err(|e| format!("hello: {e}"))?;
        Ok(format!("agent {}", h["agent_version"]))
    }
}

fn arg(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let addr = arg(&a, "--addr").unwrap_or("127.0.0.1:25590".into()).to_socket_addrs().ok().and_then(|mut i| i.next()).expect("--addr HOST:PORT");
    let key_path = PathBuf::from(arg(&a, "--key").expect("--key FILE"));
    let minutes: f64 = arg(&a, "--minutes").and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let seed: u64 = arg(&a, "--seed").and_then(|s| s.parse().ok()).unwrap_or(7);
    let max_mb: usize = arg(&a, "--max-mb").and_then(|s| s.parse().ok()).unwrap_or(24);
    let server = arg(&a, "--server").unwrap_or("default".into());
    let agent_file = PathBuf::from(format!("{}.agent", key_path.display()));

    let (key, agent_pub) = if let Some(code) = arg(&a, "--code") {
        let key = Keypair::generate().expect("key");
        let (c, agent_pub) = Conn::pair_with(addr, &code, &key, &opts()).unwrap_or_else(|e| panic!("pairing failed: {e}"));
        c.request("pair.finish", json!({"pc_name": "agent-soak"})).wait(WAIT).unwrap_or_else(|e| panic!("pair.finish: {e}"));
        drop(c);
        std::fs::write(&key_path, key.to_bytes()).expect("write key");
        std::fs::write(&agent_file, agent_pub).expect("write agent key");
        (key, agent_pub)
    } else {
        let key = Keypair::from_bytes(&std::fs::read(&key_path).expect("key file (pair first with --code)")).expect("key");
        let b = std::fs::read(&agent_file).expect("agent key file");
        (key, <[u8; 32]>::try_from(&b[..]).expect("32 bytes"))
    };
    let c = Conn::connect_with(addr, &key, &agent_pub, &opts()).unwrap_or_else(|e| panic!("connect: {e}"));
    let mut s = Soak { addr, key, agent_pub, c, server, rng: Rng(seed | 1), ops: 0, fails: 0, counts: Default::default(), max_bytes: max_mb * 1_000_000 };
    let hello = s.req("hello", json!({"pc_name": "agent-soak"})).unwrap_or_else(|e| panic!("hello: {e}"));
    println!("[agent_soak] connected: agent {} build {} servers {}", hello["agent_version"], hello["build_version"], hello["servers"]);
    let _ = s.req("server.config.set", json!({"server": s.server, "backup": {"keep": 3}}));
    let _ = s.req("fs.mkdir", s.s("server", "soak"));
    let _ = s.req("fs.mkdir", s.s("server", "tree"));
    let t0 = Instant::now();
    let end = t0 + Duration::from_secs_f64(minutes * 60.0);
    let mut next_tick = t0 + Duration::from_secs(30);
    while Instant::now() < end {
        if s.c.is_closed() {
            let r = s.reconnect().map(|_| "connection closed by the agent".to_string());
            s.done("dropped", r);
        }
        let pick = s.rng.below(100);
        match pick {
            0..=29 => {
                let r = s.op_roundtrip();
                s.done("roundtrip", r)
            }
            30..=41 => {
                let r = s.op_cut_upload();
                s.done("cut_upload", r)
            }
            42..=57 => {
                let r = s.op_tree();
                s.done("tree", r)
            }
            58..=66 => {
                let r = s.op_text();
                s.done("text", r)
            }
            67..=76 => {
                let r = s.op_backup();
                s.done("backup", r)
            }
            77..=84 => {
                let r = s.op_power();
                s.done("power", r)
            }
            85..=90 => {
                let r = s.op_worlds();
                s.done("worlds", r)
            }
            91..=96 => {
                let r = s.op_reconnect();
                s.done("reconnect", r)
            }
            _ => {
                std::thread::sleep(Duration::from_secs(5 + s.rng.below(20)));
                let r = s.req("hello", json!({"pc_name": "agent-soak"})).map(|_| "idle".to_string()).map_err(|e| e.to_string());
                s.done("idle", r)
            }
        }
        if Instant::now() >= next_tick {
            next_tick += Duration::from_secs(30);
            println!("[tick] t={} ops={} fail={}", t0.elapsed().as_secs(), s.ops, s.fails);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // leave the server running or stopped as it is; the script stops the agent
    for (k, (ok, bad)) in &s.counts {
        println!("[count] {k} ok {ok} fail {bad}");
    }
    println!("[agent_soak] ops {}, failures {}, {:.1} min  AGENT-SOAK {}", s.ops, s.fails, t0.elapsed().as_secs_f64() / 60.0, if s.fails == 0 { "OK" } else { "FAILED" });
    std::process::exit(if s.fails == 0 { 0 } else { 1 });
}
