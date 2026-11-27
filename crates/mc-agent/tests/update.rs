//! RM-7 tests: `update.*` of the agent over a real daemon on 127.0.0.1 in a temp root. The server program is the `mc_serve` of the pushed bundle
//! (a shell script that logs its build tag into `ran.txt` of the server folder), so a swap, a rollback and a failed start are all real.
#![cfg(unix)]

use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state::{self, Paths};
use mc_agent::supervisor::Timing;
use mc_agent::update;
use mc_remote::{Conn, Error, Keypair, Options};
use mc_update::bundle::{self, testing, PLATFORM_LINUX};
use mc_update::{ed25519, sha};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);
const SEED: [u8; 32] = [7; 32];
const OTHER_SEED: [u8; 32] = [8; 32];

/// (a script that was just written and is executed at once can hit "text file busy" while another test thread forks: one test at a time)
static SERIAL: Mutex<()> = Mutex::new(());

fn fast() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

struct Env {
    t: tempfile::TempDir,
    d: Daemon,
    c: Conn,
    _g: std::sync::MutexGuard<'static, ()>,
}

fn start_with(key: Option<[u8; 32]>) -> Env {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let t = tempfile::tempdir().unwrap();
    let mut o = DaemonOptions::new(t.path().join("agent"));
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = Timing::fast();
    o.remote = fast();
    o.policy_poll = Duration::ZERO;
    o.schedule = false;
    o.update_key = key;
    o.update_stop_wait = Duration::from_secs(15);
    o.update_start_wait = Duration::from_secs(15);
    let d = Daemon::start(o).unwrap();
    let code = state::write_new_code(d.paths()).unwrap();
    let k = Keypair::generate().unwrap();
    let (c, _) = Conn::pair_with(d.addr, &code, &k, &fast()).unwrap();
    req(&c, "pair.finish", json!({"pc_name": "Desk PC"})).unwrap();
    drop(c);
    let c = Conn::connect_with(d.addr, &k, &d.public_key, &fast()).unwrap();
    req(&c, "server.create", json!({"name": "s1"})).unwrap();
    Env { t, d, c, _g: g }
}

fn start() -> Env {
    start_with(Some(ed25519::public_key(&SEED)))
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

fn status(c: &Conn) -> String {
    req(c, "server.status", json!({"server": "s1"})).unwrap()["status"].as_str().unwrap().to_string()
}

fn good_serve(tag: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho {tag} >> ran.txt\necho \"Done. Listening on 0.0.0.0:25565\"\nwhile IFS= read -r line; do\n  case \"$line\" in stop) echo Stopping; exit 0;; esac\ndone\n").into_bytes()
}

fn bad_serve(tag: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho {tag} >> ran.txt\nexit 1\n").into_bytes()
}

struct B {
    path: PathBuf,
    sha: String,
    size: u64,
}

/// A Linux bundle (`mc_serve` + `mc-agent` stand-ins) signed with `seed`.
fn bundle_file(dir: &Path, seed: &[u8; 32], version: &str, serve: &[u8], agent: &[u8]) -> B {
    let files: [(&str, &[u8]); 2] = [("mc_serve", serve), ("mc-agent", agent)];
    let mut m = testing::manifest_for(version, 2, &files);
    m.platform = PLATFORM_LINUX.into();
    let path = dir.join(format!("server-linux-{version}.mcl"));
    testing::write_bundle(&path, seed, &m, &files);
    let bytes = std::fs::read(&path).unwrap();
    B { sha: sha::hex(&sha::sha256(&bytes)), size: bytes.len() as u64, path }
}

fn push(c: &Conn, b: &B, kind: &str) -> Result<Value, Error> {
    let f = std::fs::File::open(&b.path).unwrap();
    c.upload("update.upload", json!({"size": b.size, "sha256": b.sha, "kind": kind}), f, b.size).wait()
}

fn apply(c: &Conn, b: &B, extra: Value) -> Result<Value, Error> {
    let mut args = json!({"sha256": b.sha, "when": "now"});
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    req(c, "update.apply", args)
}

fn ran(env: &Env) -> Vec<String> {
    // (a server that crashes is tried again by the supervisor within the same moment: consecutive repeats count once)
    let mut v: Vec<String> = std::fs::read_to_string(env.d.paths().server_dir("s1").join("ran.txt")).unwrap_or_default().lines().map(String::from).collect();
    v.dedup();
    v
}

fn current(env: &Env) -> String {
    update::current_build(env.d.paths()).unwrap_or_default()
}

fn stage_dir(env: &Env) -> PathBuf {
    let p = env.t.path().join("stage");
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn a_signed_bundle_applies_swaps_the_build_and_replaces_the_agent() {
    let env = start();
    let st = stage_dir(&env);
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    let up = push(&env.c, &v1, "server").unwrap();
    assert_eq!(up["version"], "0.7.1");
    // the first install: no server runs, so nothing is verified; the agent file is new
    let r = apply(&env.c, &v1, json!({})).unwrap();
    assert_eq!(r["rolled_back"], false);
    assert_eq!(r["agent_restart"], true);
    assert_eq!(current(&env), "0.7.1-abcd1234");
    assert!(env.d.paths().builds().join("0.7.1-abcd1234/mc_serve").is_file());
    assert_eq!(std::fs::read(env.d.paths().agent_exe()).unwrap(), agent("ONE"));
    assert!(!env.d.paths().incoming().join(format!("{}.mcl", v1.sha)).exists(), "the bundle is removed once applied");
    wait_for("the restart request", || env.d.ctx.restart.load(Ordering::SeqCst));
    env.d.ctx.restart.store(false, Ordering::SeqCst);

    req(&env.c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || status(&env.c) == "running");
    assert_eq!(ran(&env), ["v1"]);

    // an update while the server runs: stop, swap, start, checked
    let v2 = bundle_file(&st, &SEED, "0.7.2", &good_serve("v2"), &agent("TWO"));
    push(&env.c, &v2, "server").unwrap();
    let r = apply(&env.c, &v2, json!({})).unwrap();
    assert_eq!(r["rolled_back"], false, "{r}");
    assert_eq!(r["verified"], true);
    assert_eq!(r["agent_restart"], true);
    assert_eq!(r["previous"], "0.7.1-abcd1234");
    assert_eq!(r["servers"], json!(["s1"]));
    assert_eq!(current(&env), "0.7.2-abcd1234");
    assert_eq!(status(&env.c), "running");
    assert_eq!(ran(&env), ["v1", "v2"]);
    assert_eq!(std::fs::read(env.d.paths().agent_exe()).unwrap(), agent("TWO"));
    assert_eq!(std::fs::read(env.d.paths().bin().join("mc-agent.prev")).unwrap(), agent("ONE"));
    wait_for("the restart request", || env.d.ctx.restart.load(Ordering::SeqCst));
    assert!(env.d.paths().state().join("update-trial.json").is_file(), "a replaced agent is on trial");

    // the same bundle again changes nothing
    push(&env.c, &v2, "server").unwrap();
    let r = apply(&env.c, &v2, json!({})).unwrap();
    assert_eq!(r["unchanged"], true);

    let s = req(&env.c, "update.status", json!({})).unwrap();
    assert_eq!(s["current"], "0.7.2-abcd1234");
    assert_eq!(s["previous"], "0.7.1-abcd1234");
    assert_eq!(s["can_update"], true);
    assert_eq!(s["builds"].as_array().unwrap().len(), 2);
}

#[test]
fn a_wrongly_signed_or_damaged_bundle_is_refused() {
    let env = start();
    let st = stage_dir(&env);

    // signed with another key
    let b = bundle_file(&st, &OTHER_SEED, "0.7.1", &good_serve("x"), b"A");
    assert_eq!(code_of(push(&env.c, &b, "server")), "bad_bundle");
    assert!(std::fs::read_dir(env.d.paths().incoming()).unwrap().next().is_none(), "nothing stays in incoming/");
    assert_eq!(code_of(apply(&env.c, &b, json!({}))), "not_found");

    // a Windows bundle (right key) is not a server bundle
    let w = st.join("client.mcu");
    testing::good_bundle(&w, &SEED, "0.7.1", 5);
    let bytes = std::fs::read(&w).unwrap();
    let wb = B { sha: sha::hex(&sha::sha256(&bytes)), size: bytes.len() as u64, path: w };
    assert_eq!(code_of(push(&env.c, &wb, "server")), "bad_bundle");
    // ... and a Linux bundle is not a client update
    let lb = bundle_file(&st, &SEED, "0.7.1", &good_serve("x"), b"A");
    assert_eq!(code_of(push(&env.c, &lb, "client_mcu")), "bad_bundle");

    // a manifest changed after it was signed
    let files: [(&str, &[u8]); 2] = [("mc_serve", b"S"), ("mc-agent", b"A")];
    let mut m = testing::manifest_for("0.7.1", 2, &files);
    m.platform = PLATFORM_LINUX.into();
    let signed = serde_json::to_vec_pretty(&m).unwrap();
    let sig = ed25519::sign(&SEED, &signed);
    m.version = "9.9.9".into();
    let tampered = st.join("tampered.mcl");
    testing::write_bundle_raw(&tampered, &serde_json::to_vec_pretty(&m).unwrap(), &sig, &files);
    let bytes = std::fs::read(&tampered).unwrap();
    let tb = B { sha: sha::hex(&sha::sha256(&bytes)), size: bytes.len() as u64, path: tampered };
    assert_eq!(code_of(push(&env.c, &tb, "server")), "bad_bundle");

    // an upload whose checksum is not the announced one
    let good = bundle_file(&st, &SEED, "0.7.1", &good_serve("x"), b"A");
    let lie = B { sha: "00".repeat(32), size: good.size, path: good.path.clone() };
    assert_eq!(code_of(push(&env.c, &lie, "server")), "io");
    assert!(std::fs::read_dir(env.d.paths().incoming()).unwrap().next().is_none());
    assert_eq!(current(&env), "", "nothing was installed");
}

#[test]
fn an_agent_without_an_update_key_refuses_every_update() {
    let env = start_with(None);
    let st = stage_dir(&env);
    let b = bundle_file(&st, &SEED, "0.7.1", &good_serve("x"), b"A");
    assert_eq!(code_of(push(&env.c, &b, "server")), "bad_bundle");
    assert_eq!(req(&env.c, "update.status", json!({})).unwrap()["can_update"], false);
}

#[test]
fn a_server_that_fails_to_start_rolls_everything_back() {
    let env = start();
    let st = stage_dir(&env);
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    push(&env.c, &v1, "server").unwrap();
    apply(&env.c, &v1, json!({})).unwrap();
    let v2 = bundle_file(&st, &SEED, "0.7.2", &good_serve("v2"), &agent("TWO"));
    push(&env.c, &v2, "server").unwrap();
    req(&env.c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running", || status(&env.c) == "running");
    apply(&env.c, &v2, json!({})).unwrap();
    assert_eq!(ran(&env), ["v1", "v2"]);

    let v3 = bundle_file(&st, &SEED, "0.7.3", &bad_serve("v3"), &agent("THREE"));
    push(&env.c, &v3, "server").unwrap();
    let r = apply(&env.c, &v3, json!({})).unwrap();
    assert_eq!(r["rolled_back"], true, "{r}");
    assert!(r["reason"].as_str().unwrap().contains("did not start"));
    assert_eq!(r["agent_restart"], false);
    assert_eq!(current(&env), "0.7.2-abcd1234", "the old build is current again");
    assert_eq!(std::fs::read(env.d.paths().agent_exe()).unwrap(), agent("TWO"), "the old agent file is back");
    wait_for("the old server running again", || status(&env.c) == "running");
    assert_eq!(ran(&env), ["v1", "v2", "v3", "v2"]);
    assert!(!env.d.paths().builds().join("0.7.3-abcd1234").exists(), "the failed build is removed");

    // a manual rollback goes to the build before
    let r = req(&env.c, "update.rollback", json!({})).unwrap();
    assert_eq!(r["rolled_back"], false, "{r}");
    assert_eq!(current(&env), "0.7.1-abcd1234");
    wait_for("running on v1", || status(&env.c) == "running" && ran(&env).last().map(String::as_str) == Some("v1"));
}

#[test]
fn an_older_bundle_needs_allow_older_and_next_start_waits_for_the_next_start() {
    let env = start();
    let st = stage_dir(&env);
    let v2 = bundle_file(&st, &SEED, "0.7.2", &good_serve("v2"), &agent("TWO"));
    push(&env.c, &v2, "server").unwrap();
    apply(&env.c, &v2, json!({})).unwrap();

    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("TWO"));
    push(&env.c, &v1, "server").unwrap();
    assert_eq!(code_of(apply(&env.c, &v1, json!({}))), "conflict");
    assert_eq!(current(&env), "0.7.2-abcd1234");

    // next start: recorded, then used by the next start of a server
    let v3 = bundle_file(&st, &SEED, "0.7.3", &good_serve("v3"), &agent("TWO"));
    push(&env.c, &v3, "server").unwrap();
    let r = apply(&env.c, &v3, json!({"when": "next_start"})).unwrap();
    assert_eq!(r["when"], "next_start");
    assert_eq!(current(&env), "0.7.2-abcd1234", "not swapped yet");
    let s = req(&env.c, "update.status", json!({})).unwrap();
    assert_eq!(s["pending_next_start"], "0.7.3-abcd1234");
    req(&env.c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running on v3", || status(&env.c) == "running");
    assert_eq!(ran(&env), ["v3"]);
    assert_eq!(current(&env), "0.7.3-abcd1234");
    assert!(!env.d.paths().state().join("update-next.json").exists());

    // allow_older downgrades (stops and restarts the running server)
    let r = apply(&env.c, &v1, json!({"allow_older": true})).unwrap();
    assert_eq!(r["rolled_back"], false, "{r}");
    assert_eq!(current(&env), "0.7.1-abcd1234");
    wait_for("running on v1", || status(&env.c) == "running");
    assert_eq!(ran(&env), ["v3", "v1"]);
}

#[test]
fn a_client_update_goes_into_the_updates_folder_of_the_build() {
    let env = start();
    let st = stage_dir(&env);
    assert_eq!(code_of(req(&env.c, "update.apply", json!({"sha256": "ab".repeat(32)}))), "not_found");
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    push(&env.c, &v1, "server").unwrap();
    apply(&env.c, &v1, json!({})).unwrap();

    let p = st.join("client-0.7.1.mcu");
    testing::good_bundle(&p, &SEED, "0.7.1", 5);
    let bytes = std::fs::read(&p).unwrap();
    let mcu = B { sha: sha::hex(&sha::sha256(&bytes)), size: bytes.len() as u64, path: p };
    let up = push(&env.c, &mcu, "client_mcu").unwrap();
    assert_eq!(up["kind"], "mcu");
    let r = apply(&env.c, &mcu, json!({})).unwrap();
    assert_eq!(r["file"], "client-0.7.1.mcu");
    let dest = env.d.paths().builds().join("0.7.1-abcd1234/updates/client-0.7.1.mcu");
    assert_eq!(std::fs::read(dest).unwrap(), bytes);
    // the server's own scan accepts it
    bundle::open_verified(&env.d.paths().builds().join("0.7.1-abcd1234/updates/client-0.7.1.mcu"), Some(&ed25519::public_key(&SEED))).unwrap();
}

#[test]
fn an_interrupted_upload_resumes_from_the_part_the_agent_has() {
    let env = start();
    let st = stage_dir(&env);
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    let bytes = std::fs::read(&v1.path).unwrap();
    let part = env.d.paths().incoming().join(format!("{}.mcl.mcpart", v1.sha));
    std::fs::write(&part, &bytes[..bytes.len() / 2]).unwrap();
    let up = push(&env.c, &v1, "server").unwrap();
    assert_eq!(up["version"], "0.7.1");
    assert_eq!(std::fs::read(env.d.paths().incoming().join(format!("{}.mcl", v1.sha))).unwrap(), bytes);
    assert!(!part.exists());
}

#[test]
fn a_new_agent_that_keeps_dying_gives_way_to_the_old_one() {
    let t = tempfile::tempdir().unwrap();
    let paths = Paths::new(t.path());
    paths.ensure_dirs().unwrap();
    std::fs::create_dir_all(paths.builds().join("0.7.1-abcd1234")).unwrap();
    std::fs::create_dir_all(paths.builds().join("0.7.2-abcd1234")).unwrap();
    std::os::unix::fs::symlink("0.7.2-abcd1234", paths.current()).unwrap();
    std::fs::write(paths.agent_exe(), b"NEW").unwrap();
    std::fs::write(paths.bin().join("mc-agent.prev"), b"OLD").unwrap();
    assert!(!update::trial_on_start(&paths), "no update, no trial");
    std::fs::write(paths.state().join("update-trial.json"), r#"{"from_build":"0.7.1-abcd1234","to_build":"0.7.2-abcd1234","attempts":0}"#).unwrap();
    for _ in 0..update::TRIAL_MAX_STARTS {
        assert!(!update::trial_on_start(&paths));
    }
    assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), b"NEW");
    assert!(update::trial_on_start(&paths), "the fourth start in a row: back to the old agent");
    assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), b"OLD");
    assert_eq!(update::current_build(&paths).unwrap(), "0.7.1-abcd1234");
    assert!(!paths.state().join("update-trial.json").exists());

    // a new agent that stayed up clears its trial
    std::fs::write(paths.state().join("update-trial.json"), r#"{"from_build":"x","to_build":"y","attempts":1}"#).unwrap();
    update::trial_ok(&paths);
    assert!(!update::trial_on_start(&paths));
}

/// A runnable stand-in for an agent build: answers `--version` like the real one.
fn agent(tag: &str) -> Vec<u8> {
    format!("#!/bin/sh\n# {tag}\necho \"mc-agent 9.9.9\"\n").into_bytes()
}

#[test]
fn a_bundle_whose_agent_cannot_run_is_refused_and_nothing_changes() {
    let env = start();
    let st = stage_dir(&env);
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    push(&env.c, &v1, "server").unwrap();
    apply(&env.c, &v1, json!({})).unwrap();
    let paths = env.d.paths();
    let agent_before = std::fs::read(paths.agent_exe()).unwrap();
    let trial_before = std::fs::read(paths.state().join("update-trial.json")).ok();
    let broken: [(&str, Vec<u8>); 4] = [
        ("0.7.2", b"#!/bin/sh\nexit 1\n".to_vec()),
        ("0.7.3", Vec::new()),
        ("0.7.4", b"#!/bin/sh\necho hello\n".to_vec()),
        ("0.7.5", b"#!/nonexistent/interpreter\n".to_vec()),
    ];
    for (i, (version, bytes)) in broken.iter().enumerate() {
        let b = bundle_file(&st, &SEED, version, &good_serve("bad"), bytes);
        push(&env.c, &b, "server").unwrap();
        // both ways: `now` and `next_start` refuse before anything is recorded
        let when = if i % 2 == 0 { "now" } else { "next_start" };
        let e = apply(&env.c, &b, json!({"when": when}));
        assert_eq!(code_of(e), "bad_bundle", "{version}");
        assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), agent_before, "bin/mc-agent is byte-identical ({version})");
        assert_eq!(current(&env), "0.7.1-abcd1234", "current is unchanged ({version})");
        assert!(!paths.builds().join(format!("{version}-abcd1234")).exists(), "the refused build is removed ({version})");
        assert!(!paths.state().join("update-next.json").exists(), "nothing is recorded for the next start ({version})");
        assert_eq!(std::fs::read(paths.state().join("update-trial.json")).ok(), trial_before);
        assert!(!paths.bin().join("mc-agent.new").exists());
    }
    // a good agent still goes through after the refusals
    let v2 = bundle_file(&st, &SEED, "0.7.6", &good_serve("v2"), &agent("TWO"));
    push(&env.c, &v2, "server").unwrap();
    let r = apply(&env.c, &v2, json!({})).unwrap();
    assert_eq!(r["agent_restart"], true, "{r}");
    assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), agent("TWO"));
}

#[test]
fn next_start_installs_the_agent_on_trial_and_the_running_agent_cannot_clear_it() {
    let env = start();
    let st = stage_dir(&env);
    let paths = env.d.paths();
    let v1 = bundle_file(&st, &SEED, "0.7.1", &good_serve("v1"), &agent("ONE"));
    push(&env.c, &v1, "server").unwrap();
    apply(&env.c, &v1, json!({})).unwrap();
    // the first update's trial is over (as if the agent had run 30 s)
    update::trial_ok(paths);
    assert!(!paths.state().join("update-trial.json").exists());

    let v2 = bundle_file(&st, &SEED, "0.7.2", &good_serve("v2"), &agent("TWO"));
    push(&env.c, &v2, "server").unwrap();
    apply(&env.c, &v2, json!({"when": "next_start"})).unwrap();
    assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), agent("ONE"), "not replaced before the server starts");
    req(&env.c, "server.start", json!({"server": "s1"})).unwrap();
    wait_for("running on v2", || status(&env.c) == "running");
    assert_eq!(std::fs::read(paths.agent_exe()).unwrap(), agent("TWO"));
    assert_eq!(std::fs::read(paths.bin().join("mc-agent.prev")).unwrap(), agent("ONE"));
    let trial: Value = serde_json::from_slice(&std::fs::read(paths.state().join("update-trial.json")).expect("the next-start path writes its trial record")).unwrap();
    assert_eq!(trial["from_build"], "0.7.1-abcd1234");
    assert_eq!(trial["to_build"], "0.7.2-abcd1234");
    // the agent that is still running keeps the old program in memory: its 30-second check must not end the new file's trial
    update::trial_ok(paths);
    assert!(paths.state().join("update-trial.json").is_file());
    // the first start of the new file arms and counts it; surviving 30 s ends it
    assert!(!update::trial_on_start(paths));
    update::trial_ok(paths);
    assert!(!paths.state().join("update-trial.json").exists());
    assert!(!paths.bin().join("mc-agent.prev").exists());
}
