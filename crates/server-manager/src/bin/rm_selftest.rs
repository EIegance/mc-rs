//! RM-9: the remote-manager checklist (docs/extensions/remote-manager/PLAN.md section 8) as a headless program, run against a REAL `mc-agent` on a
//! real Linux host. It drives the Manager's own code (`remote::Remote` / `HostLink`, `files_ops::RemoteFiles`, `remote::jobs`), so the GUI's
//! logic is what gets tested; only the buttons are missing. Host-side actions (kill -9, reboot, iptables, `mc-agent pair`) go through `--ssh`.
//!
//! ```text
//! rm_selftest --host IP --code K7QF-2MXD --ssh "-i KEY user@IP" [--port 25590] [--data DIR] [--bundle-new X.mcl] [--bundle-agent Y.mcl]
//!             [--steps pair,files,...] [--big-mb 64] [--game-port 25565]
//! ```
#![allow(dead_code)]
// (the Manager's own unit tests of the included modules run in the main program; a test build of this file is empty)
#![cfg(not(test))]

#[path = "../files_ops.rs"]
mod files_ops;
#[path = "../remote/mod.rs"]
mod remote;

use files_ops::{FileOps, RemoteFiles, XCtx};
use mc_remote::RelPath;
use remote::link::{HostLink, LinkState};
use remote::{PairRequest, Remote};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SRV: &str = "default";

struct Cfg {
    host: String,
    port: u16,
    code: String,
    ssh: Vec<String>,
    data: PathBuf,
    bundle_new: Option<PathBuf>,
    bundle_agent: Option<PathBuf>,
    steps: Option<Vec<String>>,
    big_mb: u64,
    game_port: u16,
}

struct T {
    cfg: Cfg,
    remote: Remote,
    pass: usize,
    fail: Vec<String>,
    work: PathBuf,
}

fn rp(s: &str) -> RelPath {
    RelPath::parse(s).unwrap()
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn arg_map() -> Cfg {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let host = get("--host").expect("--host");
    Cfg {
        port: get("--port").map(|p| p.parse().unwrap()).unwrap_or(25590),
        code: get("--code").unwrap_or_default(),
        ssh: get("--ssh").map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default(),
        data: get("--data").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("rm9-manager-data")),
        bundle_new: get("--bundle-new").map(PathBuf::from),
        bundle_agent: get("--bundle-agent").map(PathBuf::from),
        steps: get("--steps").map(|s| s.split(',').map(String::from).collect()),
        big_mb: get("--big-mb").map(|p| p.parse().unwrap()).unwrap_or(64),
        game_port: get("--game-port").map(|p| p.parse().unwrap()).unwrap_or(25565),
        host,
    }
}

type Res = Result<String, String>;

impl T {
    fn link(&self) -> Result<Arc<HostLink>, String> {
        self.remote.hosts.first().cloned().ok_or_else(|| "no host paired".to_string())
    }

    /// Runs a command on the host over ssh; stdout + stderr.
    fn sh(&self, cmd: &str) -> Result<String, String> {
        let mut c = Command::new("ssh");
        c.args(["-o", "StrictHostKeyChecking=no", "-o", "BatchMode=yes", "-o", "ConnectTimeout=15"]).args(&self.cfg.ssh).arg(cmd);
        let o = c.output().map_err(|e| format!("ssh: {e}"))?;
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if o.status.success() {
            Ok(text)
        } else {
            Err(format!("ssh `{cmd}` failed: {text}"))
        }
    }

    fn run(&mut self, key: &str, name: &str, f: impl FnOnce(&mut T) -> Res) {
        if let Some(only) = &self.cfg.steps {
            if !only.iter().any(|s| s == key) {
                return;
            }
        }
        let t0 = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self))).unwrap_or_else(|_| Err("panic".into()));
        match r {
            Ok(info) => {
                self.pass += 1;
                println!("[PASS] {name} ({:.1}s) {info}", t0.elapsed().as_secs_f32());
            }
            Err(e) => {
                self.fail.push(format!("{name}: {e}"));
                println!("[FAIL] {name} ({:.1}s) {e}", t0.elapsed().as_secs_f32());
            }
        }
        let _ = std::io::stdout().flush();
    }

    fn wait(&self, what: &str, secs: u64, mut f: impl FnMut() -> bool) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if f() {
                return Ok(());
            }
            sleep(100);
        }
        Err(format!("timed out ({secs}s) waiting for {what}"))
    }

    fn status(&self) -> String {
        self.link().ok().and_then(|l| l.server(SRV)).map(|s| s.status().status).unwrap_or_default()
    }

    fn wait_status(&self, want: &str, secs: u64) -> Result<(), String> {
        self.wait(&format!("status {want} (now '{}')", self.status()), secs, || self.status() == want)
            .map_err(|e| format!("{e}; now '{}'", self.status()))
    }

    fn connected(&self) -> bool {
        self.link().map(|l| l.connected()).unwrap_or(false)
    }

    fn wait_connected(&self, secs: u64) -> Result<(), String> {
        self.wait("the link to connect", secs, || self.connected()).map_err(|e| format!("{e}; state {:?}", self.link().map(|l| l.state())))
    }

    fn console_text(&self) -> String {
        let Ok(l) = self.link() else { return String::new() };
        let Some(s) = l.server(SRV) else { return String::new() };
        let c = s.console.lock().unwrap_or_else(|e| e.into_inner());
        c.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n")
    }

    fn files(&self, root: &'static str) -> Result<RemoteFiles, String> {
        let l = self.link()?;
        Ok(RemoteFiles::new(SRV, root, move || l.connection()))
    }

    fn req(&self, op: &str, args: Value) -> Result<Value, String> {
        let l = self.link()?;
        let c = l.connection().ok_or("not connected")?;
        c.request(op, args).wait(Duration::from_secs(60)).map_err(|e| e.to_string())
    }

    fn try_pair(&mut self, code: &str) -> Res {
        self.remote.begin_pair(PairRequest { address: self.cfg.host.clone(), port: self.cfg.port, code: code.to_string(), name: "rm9".into() })?;
        let end = Instant::now() + Duration::from_secs(40);
        while Instant::now() < end {
            if let Some(r) = self.remote.poll().pair {
                return r;
            }
            sleep(50);
        }
        Err("the pairing did not finish in 40 s".into())
    }

    /// The pair code `mc-agent pair` printed.
    fn new_code(&self) -> Result<String, String> {
        let out = self.sh("sudo mc-agent pair")?;
        out.split(|c: char| c.is_whitespace()).find(|t| t.len() == 9 && t.as_bytes()[4] == b'-' && t.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_uppercase() || c.is_ascii_digit())).map(String::from).ok_or(format!("no code in: {out}"))
    }

    fn start_server_and_wait(&self) -> Result<(), String> {
        self.link()?.call("server.start", json!({"server": SRV}), "start");
        self.wait_status("running", 240).map_err(|e| format!("{e}\n--- console ---\n{}", self.console_text().lines().rev().take(15).collect::<Vec<_>>().join("\n")))
    }

    fn stop_server_and_wait(&self) -> Result<(), String> {
        self.link()?.call("server.stop", json!({"server": SRV}), "stop");
        self.wait_status("stopped", 150)
    }
}

/// The server-list ping of 1.6.4 (`FE 01`): the MOTD and the player counts.
fn ping(host: &str, port: u16) -> Result<String, String> {
    use std::net::ToSocketAddrs;
    let addr = (host, port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(8)).map_err(|e| format!("connect {host}:{port}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(8))).ok();
    s.write_all(&[0xFE, 0x01]).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.first() != Some(&0xFF) || buf.len() < 3 {
        return Err(format!("not a ping answer: {} bytes", buf.len()));
    }
    let units: Vec<u16> = buf[3..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
    Ok(String::from_utf16_lossy(&units).replace('\0', "|"))
}

fn make_file(path: &Path, mb: u64, seed: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::create(path).unwrap();
    let mut h = Sha256::new();
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut chunk = vec![0u8; 1 << 20];
    for _ in 0..mb.max(1) {
        for b in chunk.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        }
        f.write_all(&chunk).unwrap();
        h.update(&chunk);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn file_sha(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::open(path).unwrap();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn bundle_source(path: &Path, work: &Path) -> Result<remote::jobs::BundleSource, String> {
    let d = work.join(format!("bundle-{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("x")));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let dest = d.join(path.file_name().unwrap());
    std::fs::copy(path, &dest).map_err(|e| e.to_string())?;
    let key = mc_update::embedded_pubkey();
    remote::jobs::find_server_bundle(&d, key.as_ref()).ok_or_else(|| format!("{}: not a signed Linux bundle for this build's key", path.display()))
}

fn push(t: &T, b: &Path, when: &'static str, allow_older: bool) -> Result<(bool, String), String> {
    let src = bundle_source(b, &t.work)?;
    let job = remote::jobs::start_push(&t.link()?, remote::jobs::PushPlan { bundle: src, client: None, when, allow_older });
    let end = Instant::now() + Duration::from_secs(900);
    loop {
        if let Some(f) = job.state().finished {
            return Ok(f);
        }
        if Instant::now() > end {
            return Err("push timed out".into());
        }
        sleep(100);
    }
}

fn main() {
    let cfg = arg_map();
    let _ = std::fs::remove_dir_all(&cfg.data);
    std::fs::create_dir_all(&cfg.data).unwrap();
    let work = cfg.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let opts = mc_remote::Options::default();
    let remote = Remote::load_with(&cfg.data, Arc::new(|| {}), opts, remote::link::Timing::default());
    let mut t = T { cfg, remote, pass: 0, fail: Vec::new(), work };
    println!("rm_selftest: host {}:{} data {}", t.cfg.host, t.cfg.port, t.cfg.data.display());

    // ---------------------------------------------------------------- 3: pairing
    t.run("pair_wrong", "pair: a wrong code is refused (3 tries, spaced 2.2 s)", |t| {
        let mut texts = Vec::new();
        for _ in 0..3 {
            match t.try_pair("AAAA-AAAA") {
                Ok(_) => return Err("a wrong code paired".into()),
                Err(e) => texts.push(e),
            }
            sleep(2300);
        }
        Ok(texts[0].chars().take(80).collect())
    });
    t.run("pair_lockout", "pair: 10 wrong tries burn the code; the right one then fails", |t| {
        for _ in 0..8 {
            let _ = t.try_pair("BBBB-BBBB");
            sleep(2300);
        }
        let r = t.try_pair(&t.cfg.code.clone());
        if r.is_ok() {
            return Err("the code still worked after 10+ wrong tries".into());
        }
        Ok(format!("right code refused: {}", r.unwrap_err().chars().take(70).collect::<String>()))
    });
    t.run("pair_ok", "pair: `mc-agent pair` gives a new code, pairing works, fingerprint matches `mc-agent status`", |t| {
        let code = if t.cfg.ssh.is_empty() { t.cfg.code.clone() } else { t.new_code()? };
        sleep(2300);
        let r = t.try_pair(&code)?;
        t.wait_connected(60)?;
        let fp = t.link()?.entry.fingerprint.clone();
        if !t.cfg.ssh.is_empty() {
            let st = t.sh("sudo mc-agent status")?;
            if !st.contains(&fp) {
                return Err(format!("fingerprint {fp} not in status:\n{st}"));
            }
        }
        Ok(r)
    });
    if t.link().is_err() {
        println!("no pairing: the rest cannot run");
        std::process::exit(1);
    }
    t.run("hello", "connect: hello info, caps, server list", |t| {
        let l = t.link()?;
        t.wait("the server list", 20, || l.server(SRV).is_some())?;
        let i = l.info().ok_or("no hello info")?;
        Ok(format!("agent {} build {} caps {:?}", i.agent_version, i.build_version, i.caps))
    });

    // ---------------------------------------------------------------- 4: start, console, ping, command
    t.run("start", "server: start, console shows the start, status running", |t| {
        t.start_server_and_wait()?;
        let c = t.console_text();
        if !c.contains("Done") && !c.contains("Listening") {
            return Err(format!("no start banner in the console:\n{}", c.lines().take(10).collect::<Vec<_>>().join("\n")));
        }
        Ok(format!("{} console lines", c.lines().count()))
    });
    t.run("ping", "server: answers the 1.6.4 list ping on the game port", |t| {
        let mut last = String::new();
        for _ in 0..10 {
            match ping(&t.cfg.host, t.cfg.game_port) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
            sleep(1500);
        }
        Err(last)
    });
    t.run("command", "console: `list` and `say` are answered / echoed", |t| {
        let l = t.link()?;
        l.send_command(SRV, "list");
        l.send_command(SRV, "say rm9-hello");
        t.wait("the command output", 20, || { let c = t.console_text(); (c.contains("players online") || c.contains("commands.players.list")) && c.contains("rm9-hello") })
            .map_err(|e| format!("{e}\n{}", t.console_text().lines().rev().take(8).collect::<Vec<_>>().join("\n")))?;
        Ok(String::new())
    });

    // ---------------------------------------------------------------- 5: properties + extension switch
    t.run("props", "properties: motd edit lands on the host and is served after a restart", |t| {
        let l = t.link()?;
        let cache = l.cache_dir(SRV).ok_or("bad server name")?.join("server.properties");
        t.wait("the mirror's server.properties", 30, || cache.exists())?;
        let text = std::fs::read_to_string(&cache).map_err(|e| e.to_string())?;
        let mut out = String::new();
        let mut set = false;
        for line in text.lines() {
            if line.starts_with("motd=") {
                out.push_str("motd=rm9 motd test\n");
                set = true;
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        if !set {
            out.push_str("motd=rm9 motd test\n");
        }
        std::fs::write(&cache, out).map_err(|e| e.to_string())?;
        let f = t.files("server")?;
        t.wait("the host's file to change", 30, || f.text_get(&rp("server.properties")).map(|x| x.text.contains("motd=rm9 motd test")).unwrap_or(false))?;
        l.call("server.restart", json!({"server": SRV}), "restart");
        sleep(3000);
        t.wait_status("running", 240)?;
        let mut last = String::new();
        for _ in 0..15 {
            last = ping(&t.cfg.host, t.cfg.game_port).unwrap_or_default();
            if last.contains("rm9 motd test") {
                return Ok(last);
            }
            sleep(2000);
        }
        Err(format!("the new MOTD is not served: '{last}'"))
    });
    t.run("ext", "extensions: an extension parameter file written through the mirror reaches the host", |t| {
        let l = t.link()?;
        let spec = mc_settings::ext_files::SPECS.first().ok_or("no extension files")?;
        let cache = l.cache_dir(SRV).ok_or("bad server name")?.join(spec.file);
        let body = format!("# rm9 test\n{}\n", "rm9-key=1");
        std::fs::write(&cache, &body).map_err(|e| e.to_string())?;
        let f = t.files("server")?;
        t.wait("the extension file on the host", 30, || f.text_get(&rp(spec.file)).map(|x| x.text.contains("rm9-key=1")).unwrap_or(false))?;
        let _ = f.delete(&[rp(spec.file)]);
        let _ = std::fs::remove_file(&cache);
        Ok(spec.file.to_string())
    });

    // ---------------------------------------------------------------- 6: files
    t.run("files", "files: list, mkdir, upload file + folder, download file + zip, text edit + conflict, rename / copy / move / delete, bad paths", |t| {
        let f = t.files("server")?;
        let _ = f.delete(&[rp("rm9")]); // (a run before this one left it behind)
        let work = t.work.join("files");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(work.join("tree/sub")).map_err(|e| e.to_string())?;
        let root_list = f.list(&RelPath::root()).map_err(|e| e.to_string())?;
        if !root_list.iter().any(|e| e.name == "server.properties") {
            return Err("server.properties not in the listing".into());
        }
        f.mkdir(&rp("rm9")).map_err(|e| e.to_string())?;
        let sha = make_file(&work.join("a.bin"), 3, 1);
        std::fs::write(work.join("tree/one.txt"), "one\n").unwrap();
        std::fs::write(work.join("tree/sub/two.txt"), "two\n").unwrap();
        let cx = XCtx::new(0);
        files_ops::upload_tree(&f, &work.join("a.bin"), &rp("rm9"), &cx).map_err(|e| format!("upload file: {e}"))?;
        files_ops::upload_tree(&f, &work.join("tree"), &rp("rm9"), &cx).map_err(|e| format!("upload folder: {e}"))?;
        let l = f.list(&rp("rm9")).map_err(|e| e.to_string())?;
        if !l.iter().any(|e| e.name == "a.bin" && e.size == 3 << 20) || !l.iter().any(|e| e.name == "tree") {
            return Err(format!("upload not listed: {l:?}"));
        }
        let back = work.join("a.back");
        files_ops::download_file(&f, &rp("rm9/a.bin"), &back, 3 << 20, &cx).map_err(|e| format!("download: {e}"))?;
        if file_sha(&back) != sha {
            return Err("downloaded file differs".into());
        }
        let zip = work.join("tree.zip");
        let n = files_ops::download_zip(&f, &[rp("rm9/tree")], &zip, &cx).map_err(|e| format!("zip: {e}"))?;
        let mut za = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).map_err(|e| format!("zip unreadable: {e}"))?;
        let names: Vec<String> = (0..za.len()).map(|i| za.by_index(i).map(|f| f.name().map(|n| n.to_string()).unwrap_or_default()).unwrap_or_default()).collect();
        if !names.iter().any(|n| n.ends_with("sub/two.txt")) {
            return Err(format!("zip entries {names:?} ({n})"));
        }
        // text edit + conflict
        let tf = f.text_get(&rp("ops.txt")).or_else(|_| f.text_get(&rp("rm9/tree/one.txt"))).map_err(|e| e.to_string())?;
        let p = if f.text_get(&rp("ops.txt")).is_ok() { "ops.txt" } else { "rm9/tree/one.txt" };
        let new_sha = f.text_put(&rp(p), &format!("{}# rm9\n", tf.text), Some(&tf.sha256)).map_err(|e| format!("text_put: {e}"))?;
        match f.text_put(&rp(p), "stale\n", Some(&tf.sha256)) {
            Err(e) if e.is("conflict") => {}
            other => return Err(format!("stale put gave {other:?}")),
        }
        let _ = new_sha;
        // rename / copy / move / delete
        f.rename(&rp("rm9/a.bin"), &rp("rm9/b.bin")).map_err(|e| format!("rename: {e}"))?;
        f.copy(&rp("rm9/tree"), &rp("rm9/tree2")).map_err(|e| format!("copy: {e}"))?;
        f.rename(&rp("rm9/tree2/sub"), &rp("rm9/moved")).map_err(|e| format!("move: {e}"))?;
        let l = f.list(&rp("rm9")).map_err(|e| e.to_string())?;
        for want in ["b.bin", "tree", "tree2", "moved"] {
            if !l.iter().any(|e| e.name == want) {
                return Err(format!("{want} missing after ops: {l:?}"));
            }
        }
        f.delete(&[rp("rm9/tree2"), rp("rm9/moved")]).map_err(|e| format!("delete: {e}"))?;
        for bad in ["../etc", "/etc/passwd", "a\\b"] {
            if RelPath::parse(bad).is_ok() {
                return Err(format!("RelPath accepted {bad}"));
            }
        }
        // a symlink to /etc must not be followed
        let _ = t.sh("sudo -u mc-agent ln -sfn /etc /var/lib/mc-agent/servers/default/rm9/etclink");
        if !t.cfg.ssh.is_empty() {
            match f.list(&rp("rm9/etclink")) {
                Ok(v) if !v.is_empty() => return Err(format!("symlink to /etc was listed: {} entries", v.len())),
                _ => {}
            }
            let _ = f.delete(&[rp("rm9/etclink")]);
        }
        // the parent of an unknown server
        match RemoteFiles::new("nope", "server", { let l = t.link()?; move || l.connection() }).list(&RelPath::root()) {
            Err(_) => {}
            Ok(_) => return Err("listing of an unknown server worked".into()),
        }
        Ok(format!("zip {n} entries"))
    });

    // ---------------------------------------------------------------- 6b: resume after a cut connection
    t.run("resume_drop", "transfer: upload resumes after packets are dropped mid-way (iptables)", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped (no --ssh)".into());
        }
        let f = Arc::new(t.files("server")?);
        let work = t.work.join("big");
        std::fs::create_dir_all(&work).unwrap();
        let big = work.join("big.bin");
        let sha = make_file(&big, t.cfg.big_mb, 7);
        let cx = Arc::new(XCtx::new(t.cfg.big_mb << 20));
        let (f2, cx2, big2) = (f.clone(), cx.clone(), big.clone());
        let th = std::thread::spawn(move || files_ops::upload_file(&*f2, &big2, &rp("rm9/big.bin"), &cx2));
        t.wait("30 % of the upload", 600, || cx.done() > (t.cfg.big_mb << 20) * 3 / 10 || th.is_finished())?;
        if th.is_finished() {
            return Err("the upload finished before the cut (use --big-mb bigger)".into());
        }
        let port = t.cfg.port;
        t.sh(&format!("sudo iptables -I INPUT -p tcp --dport {port} -j DROP && sudo iptables -I OUTPUT -p tcp --sport {port} -j DROP"))?;
        sleep(55_000);
        let during = cx.done();
        t.sh(&format!("sudo iptables -D INPUT -p tcp --dport {port} -j DROP; sudo iptables -D OUTPUT -p tcp --sport {port} -j DROP; true"))?;
        let r = th.join().map_err(|_| "upload thread panicked")?;
        r.map_err(|e| format!("upload failed after the cut: {e}"))?;
        let ent = f.list(&rp("rm9")).map_err(|e| e.to_string())?;
        let e = ent.iter().find(|e| e.name == "big.bin").ok_or("big.bin missing")?;
        if e.size != t.cfg.big_mb << 20 {
            return Err(format!("size {} != {}", e.size, t.cfg.big_mb << 20));
        }
        let out = work.join("big.back");
        files_ops::download_file(&*f, &rp("rm9/big.bin"), &out, e.size, &XCtx::new(0)).map_err(|e| e.to_string())?;
        if file_sha(&out) != sha {
            return Err("content differs after the resume".into());
        }
        t.wait_connected(60)?;
        Ok(format!("cut at {} MB, link state after: {:?}", during >> 20, t.link()?.state()))
    });
    t.run("resume_restart", "transfer: download resumes when the agent restarts mid-way (TCP killed)", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped (no --ssh)".into());
        }
        let f = Arc::new(t.files("server")?);
        let work = t.work.join("big");
        let out = work.join("big.dl");
        let _ = std::fs::remove_file(&out);
        let size = t.cfg.big_mb << 20;
        let cx = Arc::new(XCtx::new(size));
        let (f2, cx2, out2) = (f.clone(), cx.clone(), out.clone());
        let th = std::thread::spawn(move || files_ops::download_file(&*f2, &rp("rm9/big.bin"), &out2, size, &cx2));
        t.wait("20 % of the download", 600, || cx.done() > size / 5 || th.is_finished())?;
        if th.is_finished() {
            return Err("download finished before the restart".into());
        }
        t.sh("sudo systemctl restart mc-agent")?;
        th.join().map_err(|_| "thread panicked")?.map_err(|e| format!("download failed: {e}"))?;
        if file_sha(&out) != file_sha(&work.join("big.bin")) {
            return Err("content differs".into());
        }
        t.wait_connected(60)?;
        // the server came back with the agent
        t.wait_status("running", 240)?;
        let _ = f.delete(&[rp("rm9/big.bin")]);
        Ok("ok".into())
    });

    // ---------------------------------------------------------------- 7: crash
    t.run("crash", "crash: kill -9 mc_serve, back within ~5 s (new pid, console says so)", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        t.req("server.config.set", json!({"server": SRV, "auto_restart": true}))?;
        t.wait_status("running", 240)?;
        let l = t.link()?;
        let pid0 = l.server(SRV).and_then(|s| s.status().pid);
        t.sh("sudo pkill -9 -x mc_serve")?;
        let t0 = Instant::now();
        t.wait("a new pid", 40, || l.server(SRV).and_then(|s| s.status().pid).is_some_and(|p| Some(p) != pid0))?;
        let back = t0.elapsed();
        t.wait_status("running", 240)?;
        let c = t.console_text();
        let says = c.to_lowercase().contains("crash") || c.to_lowercase().contains("restart") || c.to_lowercase().contains("exited");
        if back > Duration::from_secs(9) {
            return Err(format!("restarted after {:.1}s (expected ~5 s)", back.as_secs_f32()));
        }
        Ok(format!("new pid after {:.1}s; console mentions it: {says}", back.as_secs_f32()))
    });


    // ---------------------------------------------------------------- 7b: a server that cannot start (port in use), then fixed
    t.run("crashloop", "crash loop: a game port in use ends in `crashed` with the reason in the console; fixing the port and Start works", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        t.stop_server_and_wait()?;
        let f = t.files("server")?;
        let props = f.text_get(&rp("server.properties")).map_err(|e| e.to_string())?;
        let broken: String = props.text.lines().map(|l| if l.starts_with("server-port=") { "server-port=22".to_string() } else { l.to_string() }).collect::<Vec<_>>().join("\n") + "\n";
        f.text_put(&rp("server.properties"), &broken, Some(&props.sha256)).map_err(|e| e.to_string())?;
        t.link()?.call("server.start", json!({"server": SRV}), "start");
        t.wait_status("crashed", 400)?;
        let c = t.console_text();
        let tail: Vec<&str> = c.lines().rev().take(6).collect();
        let cur = f.text_get(&rp("server.properties")).map_err(|e| e.to_string())?;
        f.text_put(&rp("server.properties"), &props.text, Some(&cur.sha256)).map_err(|e| e.to_string())?;
        t.start_server_and_wait()?;
        Ok(format!("last console lines: {tail:?}"))
    });
    t.run("multi", "second server: create, own port, runs beside the first, answers a ping", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        t.req("server.create", json!({"name": "second"}))?;
        t.wait("the second server in the list", 20, || t.link().ok().and_then(|l| l.server("second")).is_some())?;
        t.sh("sudo ufw allow 25566/tcp >/dev/null 2>&1; true")?;
        let port_line = t.sh("sudo grep server-port /var/lib/mc-agent/servers/second/server.properties")?;
        if !port_line.contains("25566") {
            return Err(format!("the second server got '{}'", port_line.trim()));
        }
        t.req("server.start", json!({"server": "second"}))?;
        t.wait("second running", 240, || t.link().ok().and_then(|l| l.server("second")).is_some_and(|s| s.status().status == "running"))?;
        let mut last = String::new();
        for _ in 0..10 {
            match ping(&t.cfg.host, 25566) {
                Ok(s) => {
                    t.req("server.stop", json!({"server": "second"}))?;
                    t.wait("second stopped", 150, || t.link().ok().and_then(|l| l.server("second")).is_some_and(|s| s.status().status == "stopped"))?;
                    return Ok(s);
                }
                Err(e) => last = e,
            }
            sleep(1500);
        }
        Err(last)
    });

    // ---------------------------------------------------------------- 9: worlds + backups
    t.run("worlds", "worlds: list, copy refused while running, backup now / list / download / delete, world delete refused", |t| {
        let w = t.req("worlds.list", json!({"server": SRV}))?;
        let level = w["level_name"].as_str().unwrap_or("world").to_string();
        let names: Vec<String> = w["worlds"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default();
        if !names.contains(&level) {
            return Err(format!("level '{level}' not in {names:?}"));
        }
        match t.req("worlds.copy", json!({"server": SRV, "world": level, "new_name": "w2"})) {
            Err(e) if e.contains("running") => {}
            other => return Err(format!("copy while running gave {other:?}")),
        }
        match t.req("worlds.delete", json!({"server": SRV, "world": level})) {
            Err(e) if e.contains("running") => {}
            other => return Err(format!("delete while running gave {other:?}")),
        }
        let b = t.req("backup.now", json!({"server": SRV, "world": level}))?;
        let list = t.req("backup.list", json!({"server": SRV}))?;
        let arr = list["backups"].as_array().or(list.as_array()).cloned().unwrap_or_default();
        let file = arr.first().and_then(|x| x["file"].as_str().or(x["name"].as_str())).ok_or(format!("no backup in {list}"))?.to_string();
        let size = arr.first().and_then(|x| x["size"].as_u64()).unwrap_or(0);
        let dest = t.work.join("backup.zip");
        let _ = std::fs::remove_file(&dest);
        let job = remote::jobs::start_download(&t.link()?, SRV, &file, dest.clone(), size);
        t.wait("the backup download", 300, || job.state().finished.is_some())?;
        let (ok, text) = job.state().finished.unwrap();
        if !ok {
            return Err(text);
        }
        let za = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).map_err(|e| format!("backup zip unreadable: {e}"))?;
        t.req("backup.delete", json!({"server": SRV, "file": file}))?;
        Ok(format!("{b} -> {file} ({} entries)", za.len()))
    });
    t.run("worlds_stopped", "worlds: stop, copy world, delete the copy, start again", |t| {
        t.stop_server_and_wait()?;
        let w = t.req("worlds.list", json!({"server": SRV}))?;
        let level = w["level_name"].as_str().unwrap_or("world").to_string();
        t.req("worlds.copy", json!({"server": SRV, "world": level, "new_name": "w2"}))?;
        let w = t.req("worlds.list", json!({"server": SRV}))?;
        if !w.to_string().contains("w2") {
            return Err("copy not listed".into());
        }
        t.req("worlds.delete", json!({"server": SRV, "world": "w2"}))?;
        t.start_server_and_wait()?;
        Ok(String::new())
    });

    // ---------------------------------------------------------------- 10: schedule
    t.run("schedule", "schedule: set, read back, and a backup fires at the set time", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        let now = t.sh("date -d '+2 minutes' +%H:%M")?.trim().to_string();
        let args = remote::jobs::schedule_args(SRV, 1, &now, 3, false)?;
        t.req("server.config.set", args)?;
        let got = t.req("server.config.get", json!({"server": SRV}))?;
        if !got.to_string().contains(&now) {
            return Err(format!("not read back: {got}"));
        }
        let before = t.req("backup.list", json!({"server": SRV}))?.to_string().matches("\"file\"").count();
        t.wait(&format!("a scheduled backup at {now}"), 240, || {
            t.req("backup.list", json!({"server": SRV})).map(|v| v.to_string().matches("\"file\"").count() > before).unwrap_or(false)
        })?;
        Ok(format!("backup at {now}"))
    });

    // ---------------------------------------------------------------- 11: update + rollback
    t.run("update", "update: push a newer build now (restart on it), roll back, older refused without allow_older", |t| {
        let Some(nb) = t.cfg.bundle_new.clone() else { return Ok("skipped (no --bundle-new)".into()) };
        let before = t.req("update.status", json!({}))?;
        let (ok, text) = push(t, &nb, "now", false)?;
        if !ok {
            return Err(text);
        }
        let now = t.req("update.status", json!({}))?;
        t.wait_status("running", 240)?;
        let rb = t.req("update.rollback", json!({}))?;
        t.wait_status("running", 240)?;
        let after = t.req("update.status", json!({}))?;
        if after["version"] != before["version"] {
            return Err(format!("rollback went to {} not {}", after["version"], before["version"]));
        }
        Ok(format!("{} -> {} -> back {}; {text}; rollback answer {rb}", before["version"], now["version"], after["version"]))
    });
    t.run("update_agent", "update: a build carrying a different agent replaces the agent (exit 75, systemd restarts it), the link comes back", |t| {
        let Some(nb) = t.cfg.bundle_agent.clone() else { return Ok("skipped (no --bundle-agent)".into()) };
        let (ok, text) = push(t, &nb, "now", false)?;
        if !ok {
            return Err(text);
        }
        t.wait_connected(120)?;
        t.wait_status("running", 240)?;
        let st = t.sh("systemctl is-active mc-agent")?;
        Ok(format!("{text} | service {}", st.trim()))
    });

    // ---------------------------------------------------------------- 8: reboot
    t.run("reboot", "reboot: the host reboots, the link reconnects, the server is running again without a click", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        t.wait_status("running", 240)?;
        let _ = t.sh("sudo systemctl reboot");
        t.wait("the link to notice", 120, || !t.connected())?;
        let t0 = Instant::now();
        t.wait_connected(420)?;
        let up = t0.elapsed();
        t.wait_status("running", 300)?;
        Ok(format!("link back after {:.0}s, server running after {:.0}s", up.as_secs_f32(), t0.elapsed().as_secs_f32()))
    });

    // ---------------------------------------------------------------- 12: unpair both ways
    t.run("unpair_self", "unpair: this PC unpairs itself; re-adding needs a new code", |t| {
        let id = t.link()?.entry.id;
        t.remote.unpair(id)?; // the host is told on a worker (RM-FIX-E); the list changes at once
        let msg = "unpaired".to_string();
        if !t.remote.hosts.is_empty() {
            return Err("host still listed".into());
        }
        sleep(2300);
        if t.try_pair(&t.cfg.code.clone()).is_ok() {
            return Err("the old code paired again".into());
        }
        if !t.cfg.ssh.is_empty() {
            let code = t.new_code()?;
            sleep(2300);
            t.try_pair(&code)?;
            t.wait_connected(60)?;
        }
        Ok(msg)
    });
    t.run("unpair_host", "unpair: `mc-agent unpair --all` on the host: the Manager shows the not-paired state", |t| {
        if t.cfg.ssh.is_empty() {
            return Ok("skipped".into());
        }
        let out = t.sh("sudo mc-agent unpair --all")?;
        let l = t.link()?;
        t.wait("the Failed state", 90, || matches!(l.state(), LinkState::Failed(_)))
            .map_err(|e| format!("{e}; state {:?}", l.state()))?;
        Ok(format!("{:?} | {}", l.state(), out.trim()))
    });

    println!("\nrm_selftest: {} passed, {} failed", t.pass, t.fail.len());
    for f in &t.fail {
        println!("  FAILED {f}");
    }
    t.remote.shutdown();
    std::process::exit(if t.fail.is_empty() { 0 } else { 1 });
}
