//! RM-2 tests: a real daemon on 127.0.0.1 in a temp root, `fake_serve` as the server program, `mc-remote`'s client as the Manager.
#![cfg(unix)]

use mc_agent::cli::run_cli;
use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state::{self, Paths, ServerConfig};
use mc_agent::supervisor::Timing;
use mc_remote::{Conn, Error, Inbound, Keypair, Options};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

fn fast() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

fn opts(root: &Path) -> DaemonOptions {
    let mut o = DaemonOptions::new(root);
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = Timing::fast();
    o.remote = fast();
    o.policy_poll = Duration::ZERO;
    o.serve_override = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake_serve")));
    o
}

struct Env {
    _t: tempfile::TempDir,
    d: Daemon,
}

fn start() -> Env {
    let t = tempfile::tempdir().unwrap();
    let d = Daemon::start(opts(t.path())).unwrap();
    Env { _t: t, d }
}

/// Pairs a new PC (code from the file, like `mc-agent pair`) and opens a session.
fn pair(d: &Daemon, name: &str) -> (Keypair, Conn) {
    let shown = state::write_new_code(d.paths()).unwrap();
    pair_with_code(d, name, &shown)
}

fn pair_with_code(d: &Daemon, name: &str, code: &str) -> (Keypair, Conn) {
    let key = Keypair::generate().unwrap();
    let (c, agent_pub) = Conn::pair_with(d.addr, code, &key, &fast()).unwrap();
    assert_eq!(&agent_pub, &d.public_key);
    let r = req(&c, "pair.finish", json!({"pc_name": name})).unwrap();
    assert_eq!(r["fingerprint"], d.fingerprint.as_str());
    drop(c);
    let c = Conn::connect_with(d.addr, &key, &d.public_key, &fast()).unwrap();
    (key, c)
}

fn req(c: &Conn, op: &str, args: Value) -> Result<Value, Error> {
    c.request(op, args).wait(WAIT)
}

fn code_of(e: Result<Value, Error>) -> String {
    match e {
        Err(Error::Remote { code, .. }) => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn status(c: &Conn, server: &str) -> String {
    req(c, "server.status", json!({"server": server})).unwrap()["status"].as_str().unwrap().to_string()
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

fn wait_status(c: &Conn, server: &str, want: &str) {
    let mut last = String::new();
    wait_for(&format!("status {want}"), || {
        last = status(c, server);
        last == want
    });
}

/// Reads stream events until `pred` accepts one (panics after the wait).
fn event_until(s: &mut mc_remote::Stream, what: &str, mut pred: impl FnMut(&Value) -> bool) -> Value {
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

fn line_has(v: &Value, text: &str) -> bool {
    v["t"] == "line" && v["text"].as_str().is_some_and(|t| t.contains(text))
}

#[test]
fn pair_start_console_lines_command_and_stop() {
    let env = start();
    let (_key, c) = pair(&env.d, "Desk PC");

    let hello = req(&c, "hello", json!({"pc_name": "Desk PC"})).unwrap();
    assert_eq!(hello["protocol"], 1);
    assert_eq!(hello["fingerprint"], env.d.fingerprint.as_str());
    assert!(hello["caps"].as_array().unwrap().iter().any(|c| c == "console"));
    assert_eq!(hello["servers"], json!([]));
    assert_eq!(hello["build_version"], "none");

    req(&c, "server.create", json!({"name": "default"})).unwrap();
    assert_eq!(code_of(req(&c, "server.create", json!({"name": "default"}))), "exists");
    assert_eq!(code_of(req(&c, "server.create", json!({"name": "../x"}))), "bad_path");
    assert_eq!(req(&c, "server.list", json!({})).unwrap()["servers"], json!([{"name": "default", "status": "stopped"}]));
    assert_eq!(code_of(req(&c, "server.command", json!({"server": "default", "line": "list"}))), "not_running");
    assert_eq!(code_of(req(&c, "server.status", json!({"server": "nope"}))), "not_found");

    // subscribe before the start: the lines arrive live
    let mut sub = c.open("console.subscribe", json!({"server": "default"})).unwrap();
    match sub.recv_timeout(WAIT).unwrap() {
        Some(Inbound::Res { value, more: true }) => assert_eq!(value["status"]["status"], "stopped"),
        other => panic!("header: {other:?}"),
    }
    req(&c, "server.start", json!({"server": "default"})).unwrap();
    let done = event_until(&mut sub, "the banner", |v| line_has(v, "Done. Listening on"));
    assert!(done["seq"].as_u64().is_some() && done["stamp"].as_str().is_some_and(|s| s.len() == 19), "{done}");
    event_until(&mut sub, "status running", |v| v["t"] == "status" && v["status"] == "running");
    wait_status(&c, "default", "running");
    let st = req(&c, "server.status", json!({"server": "default"})).unwrap();
    assert!(st["pid"].as_u64().is_some() && st["port"] == 25565 && st["players"] == 0, "{st}");
    assert_eq!(req(&c, "server.start", json!({"server": "default"})).map(|_| ()).ok(), Some(()), "starting a running server is accepted");

    req(&c, "server.command", json!({"server": "default", "line": "save-all"})).unwrap();
    event_until(&mut sub, "the echo", |v| v["t"] == "line" && v["level"] == "echo" && line_has(v, "> save-all"));
    event_until(&mut sub, "the save", |v| line_has(v, "[save-all] the world is written"));

    // a second subscriber with since_seq 0 gets the history, in order and numbered
    let mut late = c.open("console.subscribe", json!({"server": "default", "since_seq": 0})).unwrap();
    let Some(Inbound::Res { value, .. }) = late.recv_timeout(WAIT).unwrap() else { panic!("no header") };
    assert_eq!(value["first_seq"], 0);
    assert_eq!(value["missed"], 0);
    let first = event_until(&mut late, "the first line", |v| v["t"] == "line");
    assert_eq!(first["seq"], 0);
    assert!(line_has(&first, "Starting the server"), "{first}");

    req(&c, "server.stop", json!({"server": "default"})).unwrap();
    event_until(&mut sub, "status stopped", |v| v["t"] == "status" && v["status"] == "stopped");
    assert_eq!(status(&c, "default"), "stopped");
    assert!(!ServerConfig::load(env.d.paths(), "default").desired_running, "stop clears desired_running");
    drop(late);

    // the stream-0 status events reached the connection too
    let mut seen = Vec::new();
    wait_for("the status events on stream 0", || {
        seen.extend(c.events().try_iter().filter(|e| e["t"] == "status").map(|e| e["status"].as_str().unwrap().to_string()));
        ["starting", "running", "stopping", "stopped"].iter().all(|w| seen.iter().any(|s| s == w))
    });
}

#[test]
fn a_crash_backs_off_and_restarts_by_itself() {
    let env = start();
    let (_k, c) = pair(&env.d, "PC");
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "running");
    let pid1 = req(&c, "server.status", json!({"server": "s"})).unwrap()["pid"].as_u64().unwrap();
    let _ = c.events().try_iter().count();

    req(&c, "server.command", json!({"server": "s", "line": "crash"})).unwrap();
    wait_for("a new pid after the crash", || {
        let v = req(&c, "server.status", json!({"server": "s"})).unwrap();
        v["status"] == "running" && v["pid"].as_u64().is_some_and(|p| p != pid1)
    });
    let mut seen: Vec<String> = Vec::new();
    wait_for("backoff, then running, on stream 0", || {
        seen.extend(c.events().try_iter().filter(|e| e["t"] == "status").map(|e| e["status"].as_str().unwrap().to_string()));
        seen.iter().position(|s| s == "backoff").is_some_and(|b| seen[b..].iter().any(|s| s == "running"))
    });

    // the console says so
    let mut sub = c.open("console.subscribe", json!({"server": "s", "since_seq": 0})).unwrap();
    event_until(&mut sub, "the crash line", |v| line_has(v, "crashed") && line_has(v, "Restarting in"));

    // a stop that was asked for is not a crash: no restart
    req(&c, "server.stop", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "stopped");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(status(&c, "s"), "stopped");
}

#[test]
fn five_crashes_in_the_window_make_it_crashed_until_start() {
    let env = start();
    let (_k, c) = pair(&env.d, "PC");
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    let marker = env.d.paths().server_dir("s").join("crash-on-start");
    std::fs::write(&marker, "").unwrap();
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "crashed");
    let mut seen: Vec<String> = Vec::new();
    wait_for("the crashed event on stream 0", || {
        seen.extend(c.events().try_iter().filter(|e| e["t"] == "status").map(|e| e["status"].as_str().unwrap().to_string()));
        seen.last().is_some_and(|s| s == "crashed")
    });
    let backoffs = seen.iter().filter(|s| *s == "backoff").count();
    assert_eq!(backoffs, 4, "5 crashes = 4 restarts, the 5th gives up");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(status(&c, "s"), "crashed", "no more tries");
    let mut sub = c.open("console.subscribe", json!({"server": "s", "since_seq": 0})).unwrap();
    event_until(&mut sub, "the give-up line", |v| line_has(v, "not restarting"));
    assert_eq!(code_of(req(&c, "server.command", json!({"server": "s", "line": "list"}))), "not_running");

    // Start forgets the history
    std::fs::remove_file(&marker).unwrap();
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "running");
    req(&c, "server.stop", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "stopped");
}

#[test]
fn auto_restart_off_leaves_a_crash_crashed() {
    let env = start();
    let (_k, c) = pair(&env.d, "PC");
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    let cfg = req(&c, "server.config.set", json!({"server": "s", "auto_restart": false, "backup": {"keep": 3, "at": "05:30"}})).unwrap();
    assert_eq!(cfg["auto_restart"], false);
    assert_eq!(cfg["backup"], json!({"every_hours": 24, "at": "05:30", "keep": 3, "only_if_played": true}));
    assert_eq!(req(&c, "server.config.get", json!({"server": "s"})).unwrap(), cfg, "persisted");
    assert_eq!(code_of(req(&c, "server.config.set", json!({"server": "s", "backup": {"at": "25:00"}}))), "bad_args");
    assert_eq!(code_of(req(&c, "server.config.set", json!({"server": "s", "auto_restart": "yes"}))), "bad_args");
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "running");
    req(&c, "server.command", json!({"server": "s", "line": "crash"})).unwrap();
    wait_status(&c, "s", "crashed");
}

#[test]
fn restart_and_kill() {
    let env = start();
    let (_k, c) = pair(&env.d, "PC");
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    assert_eq!(code_of(req(&c, "server.kill", json!({"server": "s"}))), "not_running");
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "running");
    let pid1 = req(&c, "server.status", json!({"server": "s"})).unwrap()["pid"].as_u64().unwrap();
    req(&c, "server.restart", json!({"server": "s"})).unwrap();
    wait_for("a restarted server", || {
        let v = req(&c, "server.status", json!({"server": "s"})).unwrap();
        v["status"] == "running" && v["pid"].as_u64().is_some_and(|p| p != pid1)
    });
    assert!(ServerConfig::load(env.d.paths(), "s").desired_running, "restart keeps desired_running");
    req(&c, "server.kill", json!({"server": "s"})).unwrap();
    wait_status(&c, "s", "stopped");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(status(&c, "s"), "stopped", "a kill is not a crash");
    assert!(!ServerConfig::load(env.d.paths(), "s").desired_running);
}

#[test]
fn a_stop_is_killed_only_after_the_silence_timeout() {
    let t = tempfile::tempdir().unwrap();
    let mut o = opts(t.path());
    o.timing.stop_timeout = Duration::from_millis(700);
    let d = Daemon::start(o).unwrap();
    let (_k, c) = pair(&d, "PC");
    for (name, args) in [("slow", "--stop-delay-ms 1800"), ("hung", "--hang-on-stop")] {
        req(&c, "server.create", json!({"name": name})).unwrap();
        mc_host::profiles::ProfileSettings { extra_args: args.into(), ..Default::default() }.save(&d.paths().server_dir(name)).unwrap();
        req(&c, "server.start", json!({"server": name})).unwrap();
        wait_status(&c, name, "running");
        req(&c, "server.stop", json!({"server": name})).unwrap();
        wait_status(&c, name, "stopped");
    }
    let lines = |name: &str| -> Vec<String> {
        let sub = c.open("console.subscribe", json!({"server": name, "since_seq": 0})).unwrap();
        let mut v = Vec::new();
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            if let Some(Inbound::Event(e)) = sub.recv_timeout(Duration::from_millis(50)).unwrap() {
                v.push(e["text"].as_str().unwrap_or_default().to_string());
            }
        }
        v
    };
    let slow = lines("slow");
    assert!(slow.iter().any(|l| l.contains("Saving chunks")) && !slow.iter().any(|l| l.contains("printed nothing")), "a stop that keeps printing is never killed: {slow:?}");
    assert!(slow.iter().any(|l| l.contains("The server stopped (exit status: 0)")), "{slow:?}");
    let hung = lines("hung");
    assert!(hung.iter().any(|l| l.contains("printed nothing for 0.7 s while stopping: killing it")), "{hung:?}");
}

#[test]
fn boot_starts_the_servers_that_should_run() {
    let t = tempfile::tempdir().unwrap();
    let paths = Paths::new(t.path());
    paths.ensure_dirs().unwrap();
    for (name, boot, desired) in [("a", true, true), ("b", true, false), ("c", false, true)] {
        mc_host::profiles::create_empty(&paths.servers(), name).unwrap();
        ServerConfig { start_at_boot: boot, desired_running: desired, ..ServerConfig::default() }.save(&paths, name).unwrap();
    }
    let d = Daemon::start(opts(t.path())).unwrap();
    let sup = d.supervisor();
    wait_for("server a to start by itself", || sup.server("a").unwrap().status().as_str() == "running");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sup.server("b").unwrap().status().as_str(), "stopped");
    assert_eq!(sup.server("c").unwrap().status().as_str(), "stopped");
    let pid = sup.server("a").unwrap().info().pid.unwrap();

    // SIGTERM's path: every server is stopped gracefully, desired_running stays for the next boot
    d.shutdown();
    assert!(!Path::new(&format!("/proc/{pid}")).exists(), "the server process is gone");
    assert!(ServerConfig::load(&paths, "a").desired_running);
}

#[test]
fn pairing_rules_and_unpairing() {
    let env = start();
    let key = Keypair::generate().unwrap();
    // no code active: refused before any crypto
    assert!(matches!(Conn::pair_with(env.d.addr, "AAAA-AAAA", &key, &fast()), Err(Error::Rejected)));
    let shown = state::write_new_code(env.d.paths()).unwrap();
    let wrong = if shown.starts_with('K') { "ZZZZ-ZZZZ" } else { "KKKK-KKKK" };
    assert!(matches!(Conn::pair_with(env.d.addr, wrong, &key, &fast()), Err(Error::Rejected)), "a wrong code");
    // a pairing connection serves nothing but pair.finish
    let (c, _) = Conn::pair_with(env.d.addr, &shown, &key, &fast()).unwrap();
    assert_eq!(code_of(req(&c, "server.list", json!({}))), "denied");
    req(&c, "pair.finish", json!({"pc_name": "Desk"})).unwrap();
    assert!(!env.d.paths().pair_code().exists(), "the code is single use");
    assert!(matches!(Conn::pair_with(env.d.addr, &shown, &Keypair::generate().unwrap(), &fast()), Err(Error::Rejected)), "a used code");
    drop(c);

    let c = Conn::connect_with(env.d.addr, &key, &env.d.public_key, &fast()).unwrap();
    assert_eq!(code_of(req(&c, "pair.finish", json!({"pc_name": "again"}))), "denied", "a session cannot pair");
    let (k2, c2) = pair(&env.d, "Laptop");
    let list = req(&c, "pair.list", json!({})).unwrap();
    let pcs = list["pcs"].as_array().unwrap();
    assert_eq!(pcs.len(), 2);
    assert!(pcs.iter().any(|p| p["name"] == "Desk" && p["you"] == true));
    assert!(pcs.iter().any(|p| p["name"] == "Laptop" && p["you"] == false));
    assert_eq!(code_of(req(&c, "pair.remove", json!({"name": "nobody"}))), "not_found");

    // the first PC removes the second by name; the second's live session is closed and it cannot come back
    req(&c, "pair.remove", json!({"name": "Laptop"})).unwrap();
    wait_for("the removed PC's session to close", || c2.is_closed());
    assert!(matches!(Conn::connect_with(env.d.addr, &k2, &env.d.public_key, &fast()), Err(Error::Rejected)));
    // "self" unpairs the caller
    req(&c, "pair.remove", json!({"name": "self"})).unwrap();
    wait_for("the own session to close", || c.is_closed());
    assert!(matches!(Conn::connect_with(env.d.addr, &key, &env.d.public_key, &fast()), Err(Error::Rejected)));
    // an unknown key and an unknown op
    assert!(matches!(Conn::connect_with(env.d.addr, &Keypair::generate().unwrap(), &env.d.public_key, &fast()), Err(Error::Rejected)));
    let (_k3, c3) = pair(&env.d, "Third");
    assert_eq!(code_of(req(&c3, "fs.no_such_op", json!({}))), "unsupported");
    assert_eq!(code_of(req(&c3, "server.start", json!({}))), "bad_args");
}

fn out_of(args: &[&str]) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut out = Vec::new();
    let code = run_cli(&args, &mut out, &mut std::io::empty());
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn install_dry_path_writes_the_unit_and_state_and_the_code_pairs() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("agent");
    let r = root.to_str().unwrap();
    let (code, text) = out_of(&["install", "--root", r, "--no-systemd", "--port", "25999", "--server-port", "25570", "--name", "vps1"]);
    assert_eq!(code, 0, "{text}");
    let paths = Paths::new(&root);

    let unit = std::fs::read_to_string(root.join("mc-agent.service")).unwrap();
    for want in [
        &format!("ExecStart={r}/bin/mc-agent run --root {r}") as &str,
        "User=mc-agent",
        "Restart=always",
        "KillMode=mixed",
        "TimeoutStopSec=300",
        "LimitNOFILE=65536",
        "NoNewPrivileges=yes",
        "ProtectSystem=strict",
        "ProtectHome=yes",
        "PrivateTmp=yes",
        "PrivateDevices=yes",
        "ProtectKernelTunables=yes",
        "ProtectKernelModules=yes",
        "ProtectKernelLogs=yes",
        "ProtectControlGroups=yes",
        "ProtectClock=yes",
        "ProtectHostname=yes",
        "RestrictSUIDSGID=yes",
        "RestrictNamespaces=yes",
        "RestrictRealtime=yes",
        "LockPersonality=yes",
        "CapabilityBoundingSet=\n",
        "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX",
        "SystemCallArchitectures=native",
        "UMask=0027",
        &format!("ReadWritePaths={r}"),
        "WantedBy=multi-user.target",
    ] {
        assert!(unit.contains(want), "{want}\n{unit}");
    }
    assert!(mc_agent::cli::unit_text(Path::new(state::DEFAULT_ROOT)).contains("ExecStart=/var/lib/mc-agent/bin/mc-agent run\n"));

    let cfg = state::AgentConfig::load(&paths);
    assert_eq!((cfg.port, cfg.name.as_str(), cfg.bind.as_str()), (25999, "vps1", "0.0.0.0"));
    let key_bytes = std::fs::read(paths.key()).unwrap();
    assert_eq!(key_bytes.len(), 64);
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(paths.key()).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(paths.pair_code()).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let key = Keypair::from_bytes(&key_bytes).unwrap();
    assert!(text.contains(&mc_remote::fingerprint(key.public())), "{text}");
    assert!(paths.agent_exe().is_file());
    let props = std::fs::read_to_string(paths.server_dir("default").join("server.properties")).unwrap();
    assert!(props.contains("server-port=25570"), "{props}");
    assert!(paths.server_cfg("default").is_file() && !ServerConfig::load(&paths, "default").desired_running);
    let line = text.lines().find(|l| l.contains("Pair code:")).unwrap();
    let shown = line.split_whitespace().nth(2).unwrap().to_string();
    assert_eq!(shown.len(), 9, "{line}");
    assert_eq!(state::read_code(&paths).unwrap().code, mc_remote::normalise_code(&shown).unwrap());

    // the printed code pairs with a daemon on this folder (end to end)
    {
        let d = Daemon::start(opts(&root)).unwrap();
        assert_eq!(d.public_key, *key.public(), "the daemon keeps the key install made");
        let (_k, c) = pair_with_code(&d, "Desk", &shown);
        assert_eq!(req(&c, "hello", json!({})).unwrap()["servers"][0]["name"], "default");
        assert_eq!(req(&c, "server.status", json!({"server": "default"})).unwrap()["port"], 25570);
        d.shutdown();
    }
    assert_eq!(state::PairedStore::new(&paths).list().len(), 1);
    assert!(!paths.pair_code().exists());

    // a rerun repairs and keeps keys, pairs and servers
    std::fs::write(paths.server_dir("default").join("marker.txt"), "mine").unwrap();
    let (code, text2) = out_of(&["install", "--root", r, "--no-systemd"]);
    assert_eq!(code, 0, "{text2}");
    assert_eq!(std::fs::read(paths.key()).unwrap(), key_bytes);
    assert_eq!(state::PairedStore::new(&paths).list().len(), 1);
    assert!(paths.server_dir("default").join("marker.txt").is_file());
    assert_eq!(state::AgentConfig::load(&paths).port, 25999, "the port stays when no flag is given");
    assert!(text2.contains("Pair code:"));

    // pair makes a new code; status shows it; unpair removes the PC
    let (code, p) = out_of(&["pair", "--root", r]);
    assert_eq!(code, 0);
    assert!(p.contains("Pair code:"));
    let (code, s) = out_of(&["status", "--root", r, "--no-systemd"]);
    assert_eq!(code, 0, "{s}");
    for want in ["vps1", &mc_remote::fingerprint(key.public()), "paired PC:    Desk", "default (stopped)", "pair code:"] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    assert_eq!(out_of(&["unpair", "Nobody", "--root", r]).0, 1);
    assert_eq!(out_of(&["unpair", "Desk", "--root", r]).0, 0);
    assert!(state::PairedStore::new(&paths).list().is_empty());
    assert_eq!(out_of(&["unpair", "--all", "--root", r]).0, 0);

    // uninstall keeps the data; --purge needs the host name
    let (code, _) = out_of(&["uninstall", "--root", r, "--no-systemd"]);
    assert_eq!(code, 0);
    assert!(!root.join("mc-agent.service").exists() && !paths.bin().exists() && paths.key().is_file());
    let args: Vec<String> = ["uninstall", "--purge", "--root", r, "--no-systemd"].iter().map(|s| s.to_string()).collect();
    let mut out = Vec::new();
    assert_eq!(run_cli(&args, &mut out, &mut "wrong name\n".as_bytes()), 1);
    assert!(paths.key().is_file(), "a wrong host name deletes nothing");
    let host = format!("{}\n", state::host_name());
    assert_eq!(run_cli(&args, &mut out, &mut host.as_bytes()), 0);
    assert!(!root.exists());
}

#[test]
fn pair_and_status_need_an_installed_agent_and_purge_refuses_a_foreign_folder() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path().to_str().unwrap();
    assert_eq!(out_of(&["pair", "--root", r]).0, 1);
    assert_eq!(out_of(&["status", "--root", r, "--no-systemd"]).0, 1);
    std::fs::write(t.path().join("precious.txt"), "x").unwrap();
    let args: Vec<String> = ["uninstall", "--purge", "--root", r, "--no-systemd"].iter().map(|s| s.to_string()).collect();
    let host = format!("{}\n", state::host_name());
    assert_eq!(run_cli(&args, &mut Vec::new(), &mut host.as_bytes()), 1);
    assert!(t.path().join("precious.txt").is_file());
    assert_eq!(out_of(&["bogus"]).0, 1);
    assert_eq!(out_of(&["install", "--port", "x"]).0, 2);
    assert_eq!(out_of(&[]).0, 2);
}

#[test]
fn the_unit_quotes_a_root_with_spaces_and_odd_characters() {
    let u = mc_agent::cli::unit_text(Path::new("/srv/my mc/a\"b$c%d"));
    assert!(u.contains("ExecStart=\"/srv/my mc/a\\\"b$$c%%d/bin/mc-agent\" run --root \"/srv/my mc/a\\\"b$$c%%d\"\n"), "{u}");
    assert!(u.contains("WorkingDirectory=\"/srv/my mc/a\\\"b$c%%d\"\n") && u.contains("ReadWritePaths=\"/srv/my mc/a\\\"b$c%%d\"\n"), "{u}");
    assert!(mc_agent::cli::unit_text(Path::new("/srv/mc")).contains("ReadWritePaths=/srv/mc\n"));
}

#[test]
fn install_puts_an_admin_copy_on_the_path_and_uninstall_removes_it() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("agent");
    let r = root.to_str().unwrap();
    let (code, text) = out_of(&["install", "--root", r, "--no-systemd"]);
    assert_eq!(code, 0, "{text}");
    let admin = root.join("usr-local-bin").join("mc-agent");
    assert!(admin.is_file() && !std::fs::symlink_metadata(&admin).unwrap().file_type().is_symlink(), "a copy, never a link into the service's bin/");
    assert_eq!(std::fs::metadata(&admin).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(mc_agent::cli::admin_copy_path(&mc_agent::cli::Opts { no_systemd: true, ..Default::default() }, &Paths::new(&root)), admin);
    assert_eq!(mc_agent::cli::ADMIN_BIN, "/usr/local/bin/mc-agent");
    assert!(text.contains("admin command"), "{text}");
    // a rerun replaces it
    assert_eq!(out_of(&["install", "--root", r, "--no-systemd"]).0, 0);
    assert!(admin.is_file() && !root.join("usr-local-bin").join("mc-agent.new").exists());
    assert_eq!(out_of(&["uninstall", "--root", r, "--no-systemd"]).0, 0);
    assert!(!admin.exists(), "uninstall removes the admin copy");
}

#[test]
fn install_flags_set_remote_access_and_the_default_is_the_local_network() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("agent");
    let r = root.to_str().unwrap();
    let paths = Paths::new(&root);
    let (code, text) = out_of(&["install", "--root", r, "--no-systemd"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(state::AgentConfig::load(&paths).remote_access, "lan");
    assert!(text.contains("local network only"), "{text}");
    assert_eq!(out_of(&["install", "--root", r, "--no-systemd", "--allow-internet"]).0, 0);
    assert!(state::AgentConfig::load(&paths).remote_any());
    assert_eq!(out_of(&["install", "--root", r, "--no-systemd"]).0, 0);
    assert!(state::AgentConfig::load(&paths).remote_any(), "a rerun without a flag keeps the choice");
    assert!(out_of(&["status", "--root", r, "--no-systemd"]).1.contains("any address"));
    assert_eq!(out_of(&["install", "--root", r, "--no-systemd", "--lan-only"]).0, 0);
    assert!(!state::AgentConfig::load(&paths).remote_any());
    assert!(out_of(&["status", "--root", r, "--no-systemd"]).1.contains("local network only"));
}

#[test]
fn ufw_rules_per_mode() {
    use mc_agent::cli::{ufw_commands, FwCmd};
    let line = |c: &FwCmd| c.args.join(" ");
    let lan = ufw_commands(25590, false, &[25565], &[25565, 30000]);
    let lines: Vec<String> = lan.iter().map(line).collect();
    assert_eq!(lines[0], "delete allow 25590/tcp");
    assert!(lan[0].best_effort, "deleting an absent rule may fail");
    for net in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "127.0.0.0/8", "100.64.0.0/10", "fc00::/7", "fe80::/10"] {
        let want = format!("allow from {net} to any port 25590 proto tcp");
        assert!(lines.contains(&want), "{want}\n{lines:#?}");
    }
    assert!(!lines.contains(&"allow 25590/tcp".to_string()), "the agent port is not open to everyone in lan mode");
    for want in ["allow 25565/tcp", "allow 25565/udp", "allow 30000/udp"] {
        assert!(lines.contains(&want.to_string()), "{want}");
    }
    assert!(lan.iter().filter(|c| line(c).starts_with("allow")).all(|c| !c.best_effort));

    let any = ufw_commands(25590, true, &[25565], &[25565]);
    let lines: Vec<String> = any.iter().map(line).collect();
    assert!(lines.contains(&"allow 25590/tcp".to_string()) && lines.contains(&"allow 25565/tcp".to_string()) && lines.contains(&"allow 25565/udp".to_string()));
    assert!(lines.contains(&"delete allow from 10.0.0.0/8 to any port 25590 proto tcp".to_string()), "the lan rules go when the internet is allowed");
    assert!(!lines.iter().any(|l| l.starts_with("allow from")));
}

#[test]
fn firewalld_rules_per_mode() {
    use mc_agent::cli::firewalld_commands;
    let lines = |any| firewalld_commands(25590, any, &[25565], &[25565]).iter().map(|c| c.args.join(" ")).collect::<Vec<_>>();
    let lan = lines(false);
    assert_eq!(lan[0], "--permanent --remove-port=25590/tcp");
    for src in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "127.0.0.0/8", "100.64.0.0/10"] {
        let want = format!("--permanent --add-rich-rule=rule family=\"ipv4\" source address=\"{src}\" port port=\"25590\" protocol=\"tcp\" accept");
        assert!(lan.contains(&want), "{want}\n{lan:#?}");
    }
    for src in ["fc00::/7", "fe80::/10"] {
        assert!(lan.iter().any(|l| l.contains("family=\"ipv6\"") && l.contains(&format!("address=\"{src}\""))), "{src}");
    }
    assert!(!lan.contains(&"--permanent --add-port=25590/tcp".to_string()), "not open to everyone in lan mode");
    for want in ["--permanent --add-port=25565/tcp", "--permanent --add-port=25565/udp"] {
        assert!(lan.contains(&want.to_string()), "{want}");
    }
    let any = lines(true);
    assert!(any.contains(&"--permanent --add-port=25590/tcp".to_string()) && any.contains(&"--permanent --add-port=25565/udp".to_string()));
    assert!(any.iter().any(|l| l.starts_with("--permanent --remove-rich-rule=")) && !any.iter().any(|l| l.contains("--add-rich-rule")));
}

struct FakeRoot {
    dropped: std::sync::Mutex<Vec<(u32, u32)>>,
    code_file: PathBuf,
    code_existed_at_drop: std::sync::atomic::AtomicBool,
}

impl state::Privileges for FakeRoot {
    fn uid(&self) -> u32 {
        0
    }
    fn service_user(&self) -> Option<(u32, u32)> {
        Some((4242, 4243))
    }
    fn drop_to(&self, uid: u32, gid: u32) -> Result<(), String> {
        self.code_existed_at_drop.store(self.code_file.exists(), std::sync::atomic::Ordering::SeqCst);
        self.dropped.lock().unwrap().push((uid, gid));
        Ok(())
    }
}

#[test]
fn pair_unpair_and_status_as_root_drop_to_the_service_user_first() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("agent");
    let r = root.to_str().unwrap();
    assert_eq!(out_of(&["install", "--root", r, "--no-systemd"]).0, 0);
    let paths = Paths::new(&root);
    let _ = std::fs::remove_file(paths.pair_code());
    for args in [vec!["pair", "--root", r], vec!["status", "--root", r, "--no-systemd"], vec!["unpair", "--all", "--root", r]] {
        let fake = FakeRoot { dropped: Default::default(), code_file: paths.pair_code(), code_existed_at_drop: Default::default() };
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut out = Vec::new();
        assert_eq!(mc_agent::cli::run_cli_with(&args, &mut out, &mut std::io::empty(), &fake), 0, "{}", String::from_utf8_lossy(&out));
        assert_eq!(*fake.dropped.lock().unwrap(), vec![(4242, 4243)], "{args:?}: one drop to the service user");
        assert!(!fake.code_existed_at_drop.load(std::sync::atomic::Ordering::SeqCst) || args[0] != "pair", "the drop comes before pair writes anything");
        let _ = std::fs::remove_file(paths.pair_code());
    }
    // a failing drop stops the command: root never goes on
    struct Broken;
    impl state::Privileges for Broken {
        fn uid(&self) -> u32 {
            0
        }
        fn service_user(&self) -> Option<(u32, u32)> {
            Some((1, 1))
        }
        fn drop_to(&self, _: u32, _: u32) -> Result<(), String> {
            Err("nope".into())
        }
    }
    let args: Vec<String> = ["pair", "--root", r].iter().map(|s| s.to_string()).collect();
    assert_eq!(mc_agent::cli::run_cli_with(&args, &mut Vec::new(), &mut std::io::empty(), &Broken), 1);
    assert!(!paths.pair_code().exists(), "no code was written by a root that could not drop");
}

#[test]
fn the_access_switch_is_live_saved_and_cannot_lock_the_caller_out() {
    let env = start();
    let (_k, c) = pair(&env.d, "Desk");
    assert_eq!(req(&c, "agent.access.get", json!({})).unwrap()["mode"], "lan");
    assert_eq!(code_of(req(&c, "agent.access.set", json!({"mode": "everyone"}))), "bad_args");
    assert_eq!(code_of(req(&c, "agent.access.set", json!({}))), "bad_args");
    assert_eq!(req(&c, "agent.access.set", json!({"mode": "any"})).unwrap()["mode"], "any");
    assert!(state::AgentConfig::load(env.d.paths()).remote_any(), "saved to config.json");
    assert!(env.d.ctx.policy.remote_any(), "and live");
    assert_eq!(req(&c, "agent.access.get", json!({})).unwrap()["mode"], "any");
    // the test client is on 127.0.0.1 (private): switching back is allowed
    assert_eq!(req(&c, "agent.access.set", json!({"mode": "lan"})).unwrap()["mode"], "lan");
    assert!(!state::AgentConfig::load(env.d.paths()).remote_any() && !env.d.ctx.policy.remote_any());
}

#[test]
fn a_daemon_on_a_config_with_remote_access_any_starts_open_and_the_default_starts_closed() {
    let t = tempfile::tempdir().unwrap();
    {
        let d = Daemon::start(opts(t.path())).unwrap();
        assert!(!d.ctx.policy.remote_any());
        d.shutdown();
    }
    let mut cfg = state::AgentConfig::load(&Paths::new(t.path()));
    cfg.remote_access = "any".into();
    cfg.save(&Paths::new(t.path())).unwrap();
    let d = Daemon::start(opts(t.path())).unwrap();
    assert!(d.ctx.policy.remote_any());
    d.shutdown();
}

#[test]
fn the_unit_falls_back_to_a_rollback_unit_that_needs_nothing_from_the_new_program() {
    let u = mc_agent::cli::unit_text(Path::new(state::DEFAULT_ROOT));
    assert!(u.contains("OnFailure=mc-agent-rollback.service\n"), "{u}");
    assert!(u.find("OnFailure=").unwrap() < u.find("[Service]").unwrap(), "OnFailure belongs to [Unit]");
    assert!(!u.contains("StartLimit"), "no tighter start limit than systemd's default: a transient boot problem must not leave the host down");
    let r = mc_agent::cli::rollback_unit_text(Path::new(state::DEFAULT_ROOT));
    for want in [
        "Type=oneshot\n",
        "User=mc-agent\n",
        "ExecStart=/bin/sh -c '",
        "state/update-trial.json",
        "bin/mc-agent.prev",
        "mv -f bin/mc-agent.prev bin/mc-agent",
        "rm -f state/update-trial.json",
        "' sh /var/lib/mc-agent\n",
        "ExecStartPost=+/usr/bin/systemctl reset-failed mc-agent.service\n",
        "ExecStartPost=+/usr/bin/systemctl --no-block restart mc-agent.service\n",
        "NoNewPrivileges=yes\n",
        "ProtectSystem=strict\n",
        "ReadWritePaths=/var/lib/mc-agent\n",
    ] {
        assert!(r.contains(want), "{want}\n{r}");
    }
    assert!(!r.contains("mc-agent run") && !r.contains("bin/mc-agent \""), "it never runs the agent program");
    // the root goes in as an argument: a path with spaces needs no quoting inside the script
    assert!(mc_agent::cli::rollback_unit_text(Path::new("/srv/my mc")).contains("' sh \"/srv/my mc\"\n"));
    // install writes both units and uninstall removes both
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("agent");
    let rs = root.to_str().unwrap();
    assert_eq!(out_of(&["install", "--root", rs, "--no-systemd"]).0, 0);
    assert!(std::fs::read_to_string(root.join("mc-agent.service")).unwrap().contains("OnFailure=mc-agent-rollback.service"));
    assert!(std::fs::read_to_string(root.join("mc-agent-rollback.service")).unwrap().contains("Type=oneshot"));
    assert_eq!(out_of(&["uninstall", "--root", rs, "--no-systemd"]).0, 0);
    assert!(!root.join("mc-agent.service").exists() && !root.join("mc-agent-rollback.service").exists());
}

#[test]
fn the_rollback_script_swaps_the_old_program_back_only_for_a_trial_and_never_twice() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("my agent");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("state")).unwrap();
    let unit = mc_agent::cli::rollback_unit_text(&root);
    // the ExecStart line as systemd would hand it to the shell: /bin/sh -c '<script>' sh <root>
    let line = unit.lines().find(|l| l.starts_with("ExecStart=")).unwrap();
    let script = &line[line.find('\'').unwrap() + 1..line.rfind("' sh ").unwrap()];
    let script = script.replace("$$", "$");
    let run = || std::process::Command::new("/bin/sh").arg("-c").arg(&script).arg("sh").arg(&root).output().unwrap();
    let bin = root.join("bin");
    let put = |name: &str, text: &str| {
        std::fs::write(bin.join(name), text).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // no trial: nothing happens, exit 1
    put("mc-agent", "new");
    put("mc-agent.prev", "old");
    assert!(!run().status.success());
    assert_eq!(std::fs::read_to_string(bin.join("mc-agent")).unwrap(), "new");
    // a trial that is not armed (the next-start update still waits): nothing happens
    std::fs::write(root.join("state/update-trial.json"), r#"{"from_build":"a","to_build":"b","attempts":0,"armed":false}"#).unwrap();
    assert!(!run().status.success());
    assert_eq!(std::fs::read_to_string(bin.join("mc-agent")).unwrap(), "new");
    // an armed trial with the old program kept: rolled back, trial cleared, program keeps its mode
    std::fs::write(root.join("state/update-trial.json"), r#"{"from_build":"a","to_build":"b","attempts":3,"armed":true}"#).unwrap();
    let out = run();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(bin.join("mc-agent")).unwrap(), "old");
    assert!(!bin.join("mc-agent.prev").exists() && !root.join("state/update-trial.json").exists());
    assert_eq!(std::fs::metadata(bin.join("mc-agent")).unwrap().permissions().mode() & 0o777, 0o755);
    // a second failure has nothing left to roll back: exit 1 (so the unit restarts nothing), the program is untouched
    assert!(!run().status.success());
    assert_eq!(std::fs::read_to_string(bin.join("mc-agent")).unwrap(), "old");
    // a trial file without the kept program (the first start after an install): nothing
    std::fs::write(root.join("state/update-trial.json"), r#"{"attempts":1}"#).unwrap();
    assert!(!run().status.success());
}
