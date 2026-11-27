//! RM-7 headless tests of the Manager's remote jobs: the real agent (in-process, 127.0.0.1, a temp root) and this module's `jobs`: the schedule
//! edit lands on the agent, the signed Linux bundle found in an install folder is pushed and applied (with the client update), a wrongly signed one
//! is not offered, a backup downloads and resumes from a part.

use super::jobs::{self, Job, PushPlan};
use super::link::{HostLink, Timing};
use super::{PairRequest, Remote};
use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::state::{self, ServerConfig};
use mc_remote::Options;
use mc_update::bundle::{testing, PLATFORM_LINUX};
use mc_update::{ed25519, sha};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A stand-in agent file that runs: the agent probes a new `mc-agent` with `--version` before it replaces its own file (RM-FIX-B).
const AGENT_STUB: &[u8] = b"#!/bin/sh\necho \"mc-agent 9.9.9\"\n";
const WAIT: Duration = Duration::from_secs(30);
const SEED: [u8; 32] = [21; 32];
const OTHER: [u8; 32] = [22; 32];

/// One daemon at a time (a freshly written script that is executed at once can hit "text file busy" while another test thread forks).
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
    o.update_key = Some(ed25519::public_key(&SEED));
    o.update_stop_wait = Duration::from_secs(15);
    o.update_start_wait = Duration::from_secs(15);
    let d = Daemon::start(o).unwrap();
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

fn finished(j: &Job) -> (bool, String) {
    let mut out = None;
    wait_for("the job", || {
        out = j.state().finished;
        out.is_some()
    });
    out.unwrap()
}

fn bundle(path: &Path, seed: &[u8; 32], version: &str) -> Vec<u8> {
    let serve: &[u8] = b"#!/bin/sh\necho \"Done. Listening on 0.0.0.0:25565\"\nwhile IFS= read -r line; do\n  case \"$line\" in stop) exit 0;; esac\ndone\n";
    let files: [(&str, &[u8]); 2] = [("mc_serve", serve), ("mc-agent", AGENT_STUB)];
    let mut m = testing::manifest_for(version, 2, &files);
    m.platform = PLATFORM_LINUX.into();
    testing::write_bundle(path, seed, &m, &files);
    std::fs::read(path).unwrap()
}

fn install_folder(root: &Path, seed: &[u8; 32], version: &str) -> PathBuf {
    let app = root.join("install");
    std::fs::create_dir_all(app.join("linux")).unwrap();
    std::fs::create_dir_all(app.join("updates")).unwrap();
    let mcl = root.join("bundle.mcl");
    bundle(&mcl, seed, version);
    testing::write_agent_file(&app.join("linux").join("mc-agent"), b"AGENTELF-WITH-BUNDLE", &mcl);
    testing::good_bundle(&app.join("updates").join(format!("client-{version}.mcu")), seed, version, 5);
    app
}

#[test]
fn the_schedule_edit_lands_on_the_agent_and_a_bad_form_is_refused_here() {
    let env = env();
    env.d.supervisor().create("s1").unwrap();
    let args = jobs::schedule_args("s1", 12, "5:30", 3, false).unwrap();
    assert_eq!(args["backup"]["at"], "05:30");
    let conn = env.link.connection().unwrap();
    conn.request("server.config.set", args).wait(WAIT).unwrap();
    let c = ServerConfig::load(env.d.paths(), "s1");
    assert_eq!((c.backup.every_hours, c.backup.at.as_str(), c.backup.keep, c.backup.only_if_played), (12, "05:30", 3, false));
    // the supervision switches
    conn.request("server.config.set", json!({"server": "s1", "auto_restart": false, "start_at_boot": false})).wait(WAIT).unwrap();
    let c = ServerConfig::load(env.d.paths(), "s1");
    assert!(!c.auto_restart && !c.start_at_boot);
    // the form checks what the agent would refuse
    assert!(jobs::schedule_args("s1", 0, "04:00", 7, true).is_err());
    assert!(jobs::schedule_args("s1", 24, "25:00", 7, true).is_err());
    assert!(jobs::schedule_args("s1", 24, "four", 7, true).is_err());
    assert!(jobs::schedule_args("s1", 24, "04:00", 0, true).is_err());
}

#[test]
fn the_signed_bundle_of_the_install_folder_is_pushed_with_the_client_update() {
    let env = env();
    let app = install_folder(env.t.path(), &SEED, "0.7.5");
    let key = ed25519::public_key(&SEED);
    let found = jobs::find_server_bundle(&app, Some(&key)).expect("the one-file installer carries a bundle");
    assert_eq!(found.version, "0.7.5");
    assert!(found.offset > 0 && found.label.contains("linux/mc-agent"));
    // another key's bundle is not offered
    let wrong = ed25519::public_key(&OTHER);
    assert_eq!(jobs::find_server_bundle(&app, Some(&wrong)), None);
    // a newer .mcl next to the Manager wins
    std::fs::create_dir_all(app.join("dist")).unwrap();
    bundle(&app.join("dist").join("server-linux-0.7.9.mcl"), &SEED, "0.7.9");
    assert_eq!(jobs::find_server_bundle(&app, Some(&key)).unwrap().version, "0.7.9");
    std::fs::remove_file(app.join("dist").join("server-linux-0.7.9.mcl")).unwrap();
    let (client, cv) = jobs::find_client_update(&app).unwrap();
    assert_eq!(cv, "0.7.5");

    let j = jobs::start_push(&env.link, PushPlan { bundle: found, client: Some(client), when: "now", allow_older: false });
    let (ok, text) = finished(&j);
    assert!(ok, "{text}");
    assert!(text.contains("Updated") && text.contains("0.7.5"), "{text}");
    let cur = mc_agent::update::current_build(env.d.paths()).unwrap();
    assert_eq!(cur, "0.7.5-abcd1234");
    assert!(env.d.paths().builds().join(&cur).join("updates/client-0.7.5.mcu").is_file(), "the client update went along");
    assert_eq!(std::fs::read(env.d.paths().agent_exe()).unwrap(), AGENT_STUB, "the agent file of the bundle");

    // the host's answer is the host's: the same build again changes nothing
    let found = jobs::find_server_bundle(&app, Some(&key)).unwrap();
    let j = jobs::start_push(&env.link, PushPlan { bundle: found, client: None, when: "now", allow_older: false });
    let (ok, text) = finished(&j);
    assert!(ok && text.contains("already"), "{text}");
}

#[test]
fn a_bundle_the_host_refuses_is_reported_and_nothing_is_installed() {
    let env = env();
    // signed with a key the agent does not trust; the Manager has no key of its own here (a dev build only reads the manifest)
    let app = install_folder(env.t.path(), &OTHER, "0.7.5");
    let found = jobs::find_server_bundle(&app, None).expect("found without a key");
    let j = jobs::start_push(&env.link, PushPlan { bundle: found, client: None, when: "now", allow_older: false });
    let (ok, text) = finished(&j);
    assert!(!ok && text.contains("refused") && text.contains("bad_bundle"), "{text}");
    assert_eq!(mc_agent::update::current_build(env.d.paths()), None);
}

#[test]
fn a_backup_downloads_resumes_from_a_part_and_is_checked() {
    let env = env();
    env.d.supervisor().create("s1").unwrap();
    let world = env.d.paths().server_dir("s1").join("world");
    std::fs::create_dir_all(&world).unwrap();
    std::fs::write(world.join("level.dat"), vec![7u8; 20_000]).unwrap();
    std::fs::write(world.join("blob.bin"), (0..200_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect::<Vec<u8>>()).unwrap();
    let conn = env.link.connection().unwrap();
    let r: Value = conn.request("backup.now", json!({"server": "s1", "world": "world"})).wait(WAIT).unwrap();
    let file = r["file"].as_str().unwrap().to_string();
    let original = std::fs::read(env.d.paths().backups().join("s1").join(&file)).unwrap();
    let dest = env.t.path().join("out").join("saved.zip");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();

    // a damaged part: the checksum catches it, the part is removed
    let part = PathBuf::from(format!("{}.part", dest.display()));
    std::fs::write(&part, vec![0u8; original.len() / 2]).unwrap();
    let j = jobs::start_download(&env.link, "s1", &file, dest.clone(), original.len() as u64);
    let (ok, text) = finished(&j);
    assert!(!ok && text.contains("damaged"), "{text}");
    assert!(!part.exists() && !dest.exists());

    // a good part: the download continues from it
    std::fs::write(&part, &original[..original.len() / 2]).unwrap();
    let j = jobs::start_download(&env.link, "s1", &file, dest.clone(), original.len() as u64);
    let (ok, text) = finished(&j);
    assert!(ok, "{text}");
    assert_eq!(std::fs::read(&dest).unwrap(), original);
    assert!(!part.exists());

    // from nothing
    let dest2 = env.t.path().join("out").join("second.zip");
    let j = jobs::start_download(&env.link, "s1", &file, dest2.clone(), original.len() as u64);
    assert!(finished(&j).0);
    assert_eq!(sha::hex(&sha::sha256(&std::fs::read(&dest2).unwrap())), sha::hex(&sha::sha256(&original)));

    // delete it on the host
    conn.request("backup.delete", json!({"server": "s1", "file": file})).wait(WAIT).unwrap();
    let list: Value = conn.request("backup.list", json!({"server": "s1"})).wait(WAIT).unwrap();
    assert_eq!(list["backups"].as_array().unwrap().len(), 0);
}

#[test]
fn describe_apply_reads_the_hosts_answer() {
    let (ok, t) = jobs::describe_apply(&json!({"rolled_back": true, "reason": "the server 's1' did not start with the new build"}), Some("0.7.1"), "0.7.2");
    assert!(!ok && t.contains("Rolled back") && t.contains("0.7.1"), "{t}");
    let (ok, t) = jobs::describe_apply(&json!({"rolled_back": false, "when": "next_start"}), None, "0.7.2");
    assert!(ok && t.contains("next server start"), "{t}");
    let (ok, t) = jobs::describe_apply(&json!({"rolled_back": false, "when": "now", "verified": true, "servers": ["s1"], "agent_restart": true}), Some("0.7.1"), "0.7.2");
    assert!(ok && t.contains("0.7.1 -> 0.7.2") && t.contains("restarts"), "{t}");
}
