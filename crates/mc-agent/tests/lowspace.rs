//! RM-FIX-D M2: a backup checks the free space first. Its own test binary: it sets the process-wide free-space floor.
#![cfg(unix)]

use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::fs_api::MIN_FREE_BYTES;
use mc_agent::state;
use mc_agent::supervisor::Timing;
use mc_remote::{Conn, Error, Keypair, Options};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

fn fast() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

fn req(c: &Conn, op: &str, args: Value) -> Result<Value, Error> {
    c.request(op, args).wait(WAIT)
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

#[test]
fn a_backup_without_room_is_refused_before_save_off() {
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
    req(&c, "pair.finish", json!({"pc_name": "PC"})).unwrap();
    drop(c);
    let c = Conn::connect_with(d.addr, &key, &d.public_key, &fast()).unwrap();
    req(&c, "server.create", json!({"name": "s"})).unwrap();
    let w = d.paths().server_dir("s").join("world");
    std::fs::create_dir_all(w.join("region")).unwrap();
    std::fs::write(w.join("level.dat"), b"level").unwrap();
    std::fs::write(w.join("region/r.0.0.mca"), vec![7u8; 4000]).unwrap();
    req(&c, "server.start", json!({"server": "s"})).unwrap();
    wait_for("running", || req(&c, "server.status", json!({"server": "s"})).unwrap()["status"] == "running");

    // the floor above any free space: no room
    MIN_FREE_BYTES.store(u64::MAX, Ordering::Relaxed);
    let r = req(&c, "backup.now", json!({"server": "s"}));
    MIN_FREE_BYTES.store(1 << 30, Ordering::Relaxed);
    match r {
        Err(Error::Remote { code, .. }) => assert_eq!(code, "no_space"),
        other => panic!("expected no_space, got {other:?}"),
    }
    let backups = d.paths().backups().join("s");
    assert!(std::fs::read_dir(&backups).map(|r| r.count()).unwrap_or(0) == 0, "no zip");
    let lines: Vec<String> = d.supervisor().server("s").unwrap().ring.read(None, 1000).lines.iter().map(|l| l.text.clone()).collect();
    assert!(lines.iter().any(|l| l.contains("not enough free space for a backup of 'world'")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("auto-saving") || l.contains("backup of 'world' started")), "no save-off was sent: {lines:?}");

    // with room again it works (and the server is still saving normally)
    let r = req(&c, "backup.now", json!({"server": "s"})).unwrap();
    assert!(r["file"].as_str().unwrap().ends_with(".zip"));
    req(&c, "server.stop", json!({"server": "s"})).unwrap();
}
