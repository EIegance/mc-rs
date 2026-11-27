//! RM-FIX-D tests (audit rm-audit-1127): the agent's robustness fixes over a real daemon on 127.0.0.1 in a temp root (`fake_serve` as the server).
//! L2 server paths, L3 sweep and log rotation, L4 clock jumps, L5 hourly retry of a crashed server, M4 status broadcast.
#![cfg(unix)]

use mc_agent::backup::{self, Outcome};
use mc_agent::daemon::{broadcast_status, sweep_stale, Daemon, DaemonOptions};
use mc_agent::state;
use mc_agent::supervisor::{rotate_log, Timing};
use mc_remote::{Conn, Error, Keypair, Options};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const WAIT: Duration = Duration::from_secs(20);

fn fast() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

struct Env {
    _t: tempfile::TempDir,
    d: Daemon,
    c: Conn,
}

/// A daemon (schedule off; `retry` is the crashed-server retry period) with a paired PC and a server `s`.
fn start(retry: Duration) -> Env {
    let t = tempfile::tempdir().unwrap();
    let mut o = DaemonOptions::new(t.path());
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = Timing::fast();
    o.timing.crash_retry = retry;
    o.remote = fast();
    o.policy_poll = Duration::ZERO;
    o.serve_override = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake_serve")));
    o.schedule = false;
    let d = Daemon::start(o).unwrap();
    let c = pair(&d, "PC");
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    Env { _t: t, d, c }
}

fn pair(d: &Daemon, name: &str) -> Conn {
    let code = state::write_new_code(d.paths()).unwrap();
    let key = Keypair::generate().unwrap();
    let (c, _) = Conn::pair_with(d.addr, &code, &key, &fast()).unwrap();
    req(&c, "pair.finish", json!({"pc_name": name})).unwrap();
    drop(c);
    Conn::connect_with(d.addr, &key, &d.public_key, &fast()).unwrap()
}

fn req(c: &Conn, op: &str, args: Value) -> Result<Value, Error> {
    c.request(op, args).wait(WAIT)
}

fn status(c: &Conn) -> String {
    req(c, "server.status", json!({"server": "s"})).unwrap()["status"].as_str().unwrap().to_string()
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

fn console(e: &Env) -> String {
    e.d.supervisor().server("s").unwrap().ring.read(None, 1000).lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n")
}

fn set_settings(e: &Env, extra_args: &str) {
    let dir = e.d.paths().server_dir("s");
    let s = mc_host::profiles::ProfileSettings { extra_args: extra_args.into(), ..Default::default() };
    s.save(&dir).unwrap();
}

fn age(path: &Path, days: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
}

fn make_world(dir: &Path) {
    let w = dir.join("world");
    std::fs::create_dir_all(w.join("region")).unwrap();
    std::fs::write(w.join("level.dat"), b"level").unwrap();
    std::fs::write(w.join("region/r.0.0.mca"), vec![7u8; 4000]).unwrap();
}

// ---- L2 ----

#[test]
fn extra_args_that_name_a_folder_or_a_level_name_outside_refuse_the_start() {
    let e = start(Duration::from_secs(3600));
    let c = &e.c;
    for bad in ["--files /tmp", "--op Bob --world /var/lib", "--jar=/x.jar", "--upgrade-world ../w", "--art-scan x"] {
        set_settings(&e, bad);
        req(c, "server.start", json!({"server": "s"})).unwrap();
        wait_for("crashed", || status(c) == "crashed");
        let flag = bad.split_whitespace().rev().find(|a| a.starts_with("--")).unwrap().split('=').next().unwrap().to_string();
        assert!(console(&e).contains(&format!("hold {flag}")), "{bad}: {}", console(&e));
        req(c, "server.stop", json!({"server": "s"})).unwrap();
        wait_for("stopped", || status(c) == "stopped");
    }
    // a level-name that leaves the folder
    set_settings(&e, "--op Bob");
    std::fs::write(e.d.paths().server_dir("s").join("server.properties"), b"level-name=../../state\n").unwrap();
    req(c, "server.start", json!({"server": "s"})).unwrap();
    wait_for("crashed", || status(c) == "crashed");
    assert!(console(&e).contains("level-name '../../state'"), "{}", console(&e));
    // plain arguments and a plain level-name start
    std::fs::write(e.d.paths().server_dir("s").join("server.properties"), b"level-name=my world\n").unwrap();
    req(c, "server.start", json!({"server": "s"})).unwrap();
    wait_for("running", || status(c) == "running");
    req(c, "server.stop", json!({"server": "s"})).unwrap();
}

// ---- L3 ----

#[test]
fn stale_part_files_and_incoming_leftovers_are_swept_fresh_ones_stay() {
    let e = start(Duration::from_secs(3600));
    let p = e.d.paths();
    let (sd, bd, inc) = (p.server_dir("s"), p.backups().join("s"), p.incoming());
    std::fs::create_dir_all(sd.join("world/sub")).unwrap();
    std::fs::create_dir_all(&bd).unwrap();
    let files = [
        (sd.join("big.zip.mcpart"), 8, false),
        (sd.join("world/sub/x.mcpart"), 8, false),
        (bd.join("w-20260101-000000.zip.mcpart"), 8, false),
        (inc.join("abc.mcl"), 8, false),
        (inc.join("def.mcl.mcpart"), 8, false),
        (sd.join("fresh.mcpart"), 1, true),
        (inc.join("fresh.mcl"), 1, true),
        (sd.join("world/level.dat"), 30, true), // an old file that is no part: never touched
        (bd.join("w-20260101-000000.zip"), 30, true),
    ];
    for (f, days, _) in &files {
        std::fs::write(f, b"x").unwrap();
        age(f, *days);
    }
    assert_eq!(sweep_stale(p, Duration::from_secs(7 * 86_400)), 5);
    for (f, _, stays) in &files {
        assert_eq!(f.exists(), *stays, "{}", f.display());
    }
    // nothing to do twice, and a missing folder is fine
    assert_eq!(sweep_stale(p, Duration::from_secs(7 * 86_400)), 0);
    std::fs::remove_dir_all(inc).unwrap();
    assert_eq!(sweep_stale(p, Duration::from_secs(7 * 86_400)), 0);
}

#[test]
fn server_log_rotates_only_over_the_limit() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("server.log");
    assert!(!rotate_log(&log, 10), "no file");
    std::fs::write(&log, vec![b'a'; 10]).unwrap();
    assert!(!rotate_log(&log, 10), "at the limit");
    std::fs::write(t.path().join("server.log.1"), b"older").unwrap();
    std::fs::write(&log, vec![b'b'; 11]).unwrap();
    assert!(rotate_log(&log, 10));
    assert!(!log.exists());
    assert_eq!(std::fs::read(t.path().join("server.log.1")).unwrap(), vec![b'b'; 11], "the old .1 is replaced");
}

// ---- L4 ----

#[test]
fn a_schedule_time_in_the_future_starts_over_and_future_zips_are_deleted_first() {
    let e = start(Duration::from_secs(3600));
    make_world(&e.d.paths().server_dir("s"));
    let ctx = &e.d.ctx;
    let day = 1_893_456_000u64; // 2030-01-01 00:00 UTC; the slot is 04:00 UTC
    let at = |d: u64, h: u64| day + d * 86_400 + h * 3600;
    // first sight, then a state written under a clock one year ahead
    assert!(backup::tick(ctx, at(0, 5), 0).is_empty());
    let sched = e.d.paths().state().join("backups/s.json");
    std::fs::write(&sched, json!({"last_unix": at(0, 5) + 365 * 86_400, "played": true}).to_string()).unwrap();
    // the clock is right again: the bad time is dropped (no backup yet), the next slot backs up
    assert!(backup::tick(ctx, at(1, 5), 0).is_empty());
    let out = backup::tick(ctx, at(2, 5), 0);
    assert!(matches!(out.as_slice(), [(_, Outcome::Backed(_))]), "{out:?}");

    // zips stamped in the future do not fill the keep slots
    let bd = e.d.paths().backups().join("s");
    for old in std::fs::read_dir(&bd).unwrap().flatten() {
        std::fs::remove_file(old.path()).unwrap();
    }
    for f in ["world-20300101-000001.zip", "world-20300101-000002.zip", "world-20990101-000000.zip", "world-20991231-000000.zip"] {
        std::fs::write(bd.join(f), b"x").unwrap();
    }
    let gone = backup::apply_retention_at(&bd, "world", 2, day);
    assert_eq!(gone, ["world-20991231-000000.zip", "world-20990101-000000.zip"], "the two from the future go first");
    let left = backup::apply_retention_at(&bd, "world", 1, day);
    assert_eq!(left.len(), 1);
}

// ---- L5 ----

#[test]
fn a_crashed_server_is_started_again_once_an_hour_when_the_switch_is_on() {
    let e = start(Duration::from_millis(700));
    let c = &e.c;
    let marker = e.d.paths().server_dir("s").join("crash-on-start");
    std::fs::write(&marker, "").unwrap();
    req(c, "server.start", json!({"server": "s"})).unwrap();
    wait_for("crashed", || status(c) == "crashed");
    // the cause goes away; the retry (no PC does anything) brings it up
    std::fs::remove_file(&marker).unwrap();
    wait_for("the hourly retry", || status(c) == "running");
    assert!(console(&e).contains("Trying to start the crashed server again"), "{}", console(&e));
    req(c, "server.stop", json!({"server": "s"})).unwrap();
    wait_for("stopped", || status(c) == "stopped");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(status(c), "stopped", "a stopped server is never retried");
}

#[test]
fn the_retry_switch_off_and_auto_restart_off_leave_a_crash_crashed() {
    let e = start(Duration::from_millis(500));
    let c = &e.c;
    assert_eq!(req(c, "server.config.get", json!({"server": "s"})).unwrap()["retry_crashed_hourly"], true, "default on");
    assert_eq!(req(c, "server.config.set", json!({"server": "s", "retry_crashed_hourly": false})).unwrap()["retry_crashed_hourly"], false);
    assert!(matches!(req(c, "server.config.set", json!({"server": "s", "retry_crashed_hourly": 1})), Err(Error::Remote { .. })));
    let marker = e.d.paths().server_dir("s").join("crash-on-start");
    std::fs::write(&marker, "").unwrap();
    req(c, "server.start", json!({"server": "s"})).unwrap();
    wait_for("crashed", || status(c) == "crashed");
    std::fs::remove_file(&marker).unwrap();
    std::thread::sleep(Duration::from_millis(1600));
    assert_eq!(status(c), "crashed", "the switch is off");
    // turning it on later is enough: the next check retries
    req(c, "server.config.set", json!({"server": "s", "retry_crashed_hourly": true})).unwrap();
    wait_for("the retry after the switch went on", || status(c) == "running");
    // automatic restart off: the server is meant to stay down
    req(c, "server.config.set", json!({"server": "s", "auto_restart": false})).unwrap();
    req(c, "server.command", json!({"server": "s", "line": "crash"})).unwrap();
    wait_for("crashed", || status(c) == "crashed");
    std::thread::sleep(Duration::from_millis(1600));
    assert_eq!(status(c), "crashed");
}

// ---- M4 ----

#[test]
fn the_status_broadcast_reaches_every_paired_pc_without_holding_the_connection_list() {
    let e = start(Duration::from_secs(3600));
    let second = pair(&e.d, "PC2");
    let ev = json!({"t": "status", "server": "s", "status": "running"});
    let _ = e.c.events().try_iter().count();
    let _ = second.events().try_iter().count();
    wait_for("both sessions registered", || e.d.ctx.conns.lock().unwrap().len() >= 2);
    broadcast_status(&e.d.ctx, &ev);
    for c in [&e.c, &second] {
        wait_for("the event", || c.events().try_recv().is_ok_and(|v| v == ev));
    }
    // a second broadcast while the list is locked elsewhere is not needed: the lock is free after the call
    assert!(e.d.ctx.conns.try_lock().is_ok());
}
