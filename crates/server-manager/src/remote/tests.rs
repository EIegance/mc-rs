//! RM-5 headless tests: the real agent (`mc-agent`, in-process, 127.0.0.1, a temp root) with a shell script as the server program, and this
//! module's Manager side: pair, connect, start, console lines, commands, the config mirror (an edit lands on the agent, the host's change comes
//! back, the conflict path), reconnect after a dropped connection, unpair.
//!
//! The agent's `fs.text_get` / `fs.text_put` come with RM-3: a thin front handler adds them for this test (the plan's op shapes) in front of the
//! agent's own dispatcher, on a second listener with the agent's key and pairing state; everything else is the real agent.

use super::link::{HostLink, LinkState, Timing};
use super::{pair_host, PairRequest, Remote};
use crate::host::{Proc, RemoteProc};
use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::ops::{self, Dispatcher};
use mc_agent::state;
use mc_host::console::Level;
use mc_remote::{sha256_hex, Acceptor, ConnHandle, Handler, Inbound, Keypair, Options, Request};
use serde_json::json;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(25);

/// (a script that was just written and is executed at once can hit "text file busy" while another test thread forks: one daemon at a time)
static SERIAL: Mutex<()> = Mutex::new(());

fn fast_opts() -> Options {
    Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() }
}

fn fast_timing(pull: Duration) -> Timing {
    Timing { backoff: vec![Duration::from_millis(50), Duration::from_millis(100)], push_every: Duration::from_millis(50), pull_every: pull, list_every: Duration::from_millis(100), request_timeout: Duration::from_secs(10) }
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

const FAKE_SERVE: &str = r#"#!/bin/sh
echo "Starting minecraft server version 1.6.4 (fake)"
echo "Done. Listening on 0.0.0.0:25565"
while IFS= read -r line; do
  case "$line" in
    stop) echo "Stopping the server"; exit 0;;
    save-all) echo "[save-all] the world is written";;
    list) echo "There are 0/20 players online:";;
    "") ;;
    *) echo "Unknown command: $line";;
  esac
done
"#;

/// The test stand-in for RM-3's two ops, in front of the real dispatcher.
struct Front {
    inner: Dispatcher,
}

impl Handler for Front {
    fn handle(&self, req: Request) {
        match req.op.as_str() {
            "fs.text_get" => self.text_get(req),
            "fs.text_put" => self.text_put(req),
            _ => self.inner.handle(req),
        }
    }

    fn connected(&self, conn: &ConnHandle) {
        self.inner.connected(conn);
    }

    fn disconnected(&self, conn: &ConnHandle) {
        self.inner.disconnected(conn);
    }
}

impl Front {
    fn file(&self, req: &Request) -> PathBuf {
        let server = req.args["server"].as_str().unwrap_or("");
        let path = req.args["path"].as_str().unwrap_or("");
        assert!(!path.contains(".."), "the Manager only names files of the folder");
        self.inner.ctx.paths.server_dir(server).join(path)
    }

    fn text_get(&self, req: Request) {
        match std::fs::read(self.file(&req)) {
            Err(_) => {
                let _ = req.err("not_found", "no such file");
            }
            Ok(bytes) => {
                let _ = req.stream.data(&bytes);
                let _ = req.stream.end(&json!({"sha256": sha256_hex(&bytes), "size": bytes.len()}));
            }
        }
    }

    fn text_put(&self, req: Request) {
        let file = self.file(&req);
        let if_sha = req.args["if_sha256"].as_str().map(String::from);
        if req.stream.res_more(json!({"resume_from": 0})).is_err() {
            return;
        }
        let mut got = Vec::new();
        loop {
            match req.stream.recv() {
                Ok(Inbound::Data(d)) => got.extend_from_slice(&d),
                Ok(Inbound::End(t)) => {
                    let cur = std::fs::read(&file).ok().map(|b| sha256_hex(&b));
                    if if_sha.is_some() && cur != if_sha {
                        let _ = req.stream.res_err("conflict", "the file changed");
                    } else if t["sha256"].as_str() != Some(sha256_hex(&got).as_str()) {
                        let _ = req.stream.res_err("io", "hash mismatch");
                    } else {
                        let _ = std::fs::write(&file, &got);
                        let _ = req.stream.res_ok(json!({"sha256": sha256_hex(&got)}));
                    }
                    return;
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }
}

struct Env {
    _t: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    d: Daemon,
    front: SocketAddr,
    stop: Arc<AtomicBool>,
    data: PathBuf,
    remote: Option<Remote>,
}

impl Drop for Env {
    fn drop(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.shutdown();
        }
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn env() -> Env {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("fake_serve.sh");
    std::fs::write(&script, FAKE_SERVE).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut o = DaemonOptions::new(t.path().join("agent"));
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = mc_agent::supervisor::Timing::fast();
    o.remote = fast_opts();
    o.policy_poll = Duration::ZERO;
    o.serve_override = Some(script);
    let d = Daemon::start(o).unwrap();
    let key = Keypair::load_or_create(&d.paths().key()).unwrap();
    let handler = Arc::new(Front { inner: Dispatcher::new(d.ctx.clone(), ops::table()) });
    let acceptor = Acceptor::new(key, d.ctx.policy.clone(), fast_opts());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let front = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    std::thread::spawn(move || {
        let _ = acceptor.serve(&listener, handler, &s2);
    });
    let data = t.path().join("manager");
    std::fs::create_dir_all(&data).unwrap();
    Env { _t: t, _guard: guard, d, front, stop, data, remote: None }
}

impl Env {
    /// The Manager side: `Remote` with test timings, paired with the agent through its own dialog path, and the host's link.
    fn pair(&mut self, pull: Duration) -> Arc<HostLink> {
        let mut remote = Remote::load_with(&self.data, Arc::new(|| {}), fast_opts(), fast_timing(pull));
        let code = state::write_new_code(self.d.paths()).unwrap();
        remote.begin_pair(PairRequest { address: "127.0.0.1".into(), port: self.front.port(), code, name: "vps1".into() }).unwrap();
        let mut done = None;
        wait_for("the pairing", || {
            done = remote.poll().pair;
            done.is_some()
        });
        let text = done.unwrap().expect("pairing works");
        assert!(text.contains("vps1") && text.contains(&self.d.fingerprint), "{text}");
        let link = remote.hosts[0].clone();
        self.remote = Some(remote);
        wait_for("connected", || link.connected());
        link
    }

    fn server_dir(&self, name: &str) -> PathBuf {
        self.d.paths().server_dir(name)
    }
}

/// A server folder on the agent (the agent's own `create`: properties with the port, `manager.json`, its config), with extra files.
fn make_server(env: &Env, name: &str, files: &[(&str, &str)]) {
    env.d.supervisor().create(name).unwrap();
    for (f, text) in files {
        std::fs::write(env.server_dir(name).join(f), text).unwrap();
    }
}

fn console_has(link: &HostLink, server: &str, text: &str) -> usize {
    let s = link.server(server).unwrap();
    let c = s.console.lock().unwrap();
    c.lines.iter().filter(|l| l.text.contains(text)).count()
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

#[test]
fn pair_start_console_command_and_stop() {
    let mut env = env();
    make_server(&env, "default", &[]);
    let link = env.pair(Duration::from_secs(3600));
    assert_eq!(link.info().unwrap().fingerprint, env.d.fingerprint);
    assert_eq!(link.entry.fingerprint, env.d.fingerprint);
    wait_for("the server in the list", || link.server("default").is_some());

    // the Manager's handle on the server, as the header and the Console tab use it
    let srv = link.server("default").unwrap();
    let mut proc = Proc::Remote(RemoteProc::new(link.clone(), srv.clone()));
    assert!(!proc.is_running() && !proc.is_local());

    link.call("server.start", json!({"server": "default"}), "start");
    wait_for("running", || srv.status().status == "running");
    assert!(proc.is_running());
    wait_for("the banner in the Console", || console_has(&link, "default", "Done. Listening on") == 1);
    assert!(srv.console.lock().unwrap().ready);

    assert!(proc.send("list"));
    wait_for("the answer", || console_has(&link, "default", "There are 0/20 players online:") == 1);
    {
        let c = srv.console.lock().unwrap();
        let echo = c.lines.iter().find(|l| l.text == "> list").expect("the agent echoes the command");
        assert_eq!(echo.level, Level::Echo);
        let banner = c.lines.iter().find(|l| l.text.contains("Starting minecraft server")).unwrap();
        assert!(banner.time.stamp.year >= 2026, "the host's stamp is kept: {:?}", banner.time);
    }
    proc.request_stop();
    assert!(proc.stopping());
    wait_for("stopped", || srv.status().status == "stopped");
    assert!(!proc.is_running());
    assert_eq!(console_has(&link, "default", "Stopping the server"), 1);
}

#[test]
fn an_edit_of_server_properties_lands_on_the_agent_and_the_hosts_change_comes_back() {
    let mut env = env();
    // the files exist before the Manager looks: its first pull makes them the base
    make_server(&env, "s", &[("server.properties", "motd=hello\n")]);
    let link = env.pair(Duration::from_millis(200));
    let dir = link.cache_dir("s").unwrap();
    assert_eq!(read(&dir.join("server.properties")), "motd=hello\n");
    assert!(dir.join("manager.json").is_file(), "the agent's manager.json came across");

    // the page's Save writes the cache file; the mirror pushes it
    mc_settings::file::write_atomic_bytes(&dir.join("server.properties"), b"motd=changed\n").unwrap();
    wait_for("the edit on the agent", || read(&env.server_dir("s").join("server.properties")) == "motd=changed\n");
    wait_for("nothing pending", || link.pending_edits("s") == 0);

    // the host changes the file (the server rewrote it): an untouched cache follows
    std::fs::write(env.server_dir("s").join("server.properties"), "motd=host\n").unwrap();
    wait_for("the host's change", || read(&dir.join("server.properties")) == "motd=host\n");

    // a file that appears on the host (an extension's parameter file) is mirrored too
    std::fs::write(env.server_dir("s").join("mob-difficulty.properties"), "a=1\n").unwrap();
    wait_for("the new file", || read(&dir.join("mob-difficulty.properties")) == "a=1\n");
}

#[test]
fn a_file_that_changed_on_the_host_wins_over_a_stale_edit() {
    let mut env = env();
    make_server(&env, "s", &[("ops.txt", "alice\n")]);
    // (the host's copy is read at the first pull only: the conflict is the push's, not a pull's)
    let link = env.pair(Duration::from_secs(3600));
    let dir = link.cache_dir("s").unwrap();
    assert_eq!(read(&dir.join("ops.txt")), "alice\n");

    std::fs::write(env.server_dir("s").join("ops.txt"), "alice\nbob\n").unwrap();
    mc_settings::file::write_atomic_bytes(&dir.join("ops.txt"), b"carol\n").unwrap();
    wait_for("the host's copy replaces the stale edit", || read(&dir.join("ops.txt")) == "alice\nbob\n");
    assert_eq!(read(&env.server_dir("s").join("ops.txt")), "alice\nbob\n", "the edit did not overwrite the host");
    // (the message is handed over at the end of the same link step: wait for it)
    let mut notes = Vec::new();
    wait_for("the message", || {
        notes.extend(link.take_notes());
        !notes.is_empty()
    });
    assert!(notes.iter().any(|(ok, t)| !ok && t.contains("changed on the server") && t.contains("ops.txt")), "{notes:?}");
    assert_eq!(link.pending_edits("s"), 0);
}

#[test]
fn a_dropped_connection_reconnects_and_the_console_resumes_without_a_gap() {
    let mut env = env();
    make_server(&env, "s", &[]);
    let link = env.pair(Duration::from_secs(3600));
    wait_for("the server in the list", || link.server("s").is_some());
    link.call("server.start", json!({"server": "s"}), "start");
    let srv = link.server("s").unwrap();
    wait_for("running", || srv.status().status == "running");
    let p = Proc::Remote(RemoteProc::new(link.clone(), srv.clone()));
    p.send("list");
    wait_for("the first answer", || console_has(&link, "s", "There are 0/20") == 1);

    // the agent's side drops every connection
    let mut seen_reconnecting = false;
    for c in env.d.ctx.conns.lock().unwrap().iter() {
        c.close();
    }
    wait_for("reconnecting and then connected again", || {
        seen_reconnecting |= matches!(link.state(), LinkState::Reconnecting { .. });
        seen_reconnecting && link.connected()
    });
    // the controls come back and no line is doubled or lost
    wait_for("the console stream again", || {
        p.send("list");
        console_has(&link, "s", "There are 0/20") >= 2
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(console_has(&link, "s", "Done. Listening on"), 1, "the banner was not replayed");
    let answers = console_has(&link, "s", "There are 0/20");
    assert_eq!(answers, console_has(&link, "s", "> list"), "every command has its answer once");
    assert!(srv.status().status == "running");
}

#[test]
fn unpair_forgets_the_host_on_both_sides_and_an_unpaired_pc_shows_failed() {
    let mut env = env();
    let link = env.pair(Duration::from_secs(3600));
    let id = link.entry.id;
    {
        let remote = env.remote.as_mut().unwrap();
        assert_eq!(remote.store.load_hosts().len(), 1);
        remote.unpair(id).unwrap();
        // gone from the list at once; the worker's answer comes through poll
        assert!(remote.hosts.is_empty());
        assert!(remote.store.load_hosts().is_empty());
        let mut text = String::new();
        wait_for("the unpair note", || {
            if let Some((_, t)) = remote.poll().notes.into_iter().find(|(_, t)| t.contains("vps1")) {
                text = t;
            }
            !text.is_empty()
        });
        assert!(text.starts_with("Unpaired from vps1"), "{text}");
        assert!(!remote.store.host_dir(id).exists(), "the mirror folder is deleted");
    }
    wait_for("the agent forgot this PC", || env.d.ctx.policy.paired.list().is_empty());

    // paired again; then the agent drops the key while the session is open: the link ends as Failed (not paired), tried again every 30 s
    let link = env.pair(Duration::from_secs(3600));
    env.d.ctx.policy.paired.remove_all().unwrap();
    wait_for("failed", || matches!(link.state(), LinkState::Failed(_)));
    let LinkState::Failed(why) = link.state() else { unreachable!() };
    assert!(why.contains("paired"), "{why}");
}

#[test]
fn server_names_from_the_agent_are_never_local_paths() {
    let mut env = env();
    let link = env.pair(Duration::from_secs(3600));
    for bad in ["..\\x", "C:\\x", "../x", "..", "a/b", "", "/etc"] {
        assert!(link.cache_dir(bad).is_none(), "{bad:?}");
    }
    assert!(link.cache_dir("ok").unwrap().starts_with(env.data.join("remote")));
    // a fake agent's server.list: only "s" (a real, already pumped server) is taken; the bad names get no entry, no mirror, one note each
    let list = json!([{"name": "..\\x", "status": "running"}, {"name": "C:\\x"}, {"name": "../x"}, {"name": "s"}, {"name": "..\\x"}]);
    let conn = link.conn().expect("connected");
    let mut pumped: std::collections::HashSet<String> = ["s".to_string()].into();
    let mut mirrors = std::collections::BTreeMap::new();
    link.sync_servers(&conn, &list, 0, &mut pumped, &mut mirrors);
    assert_eq!(mirrors.keys().collect::<Vec<_>>(), ["s"]);
    assert!(link.server("..\\x").is_none() && link.server("C:\\x").is_none() && link.server("../x").is_none());
    assert!(link.server("s").is_some());
    let refused: Vec<_> = link.take_notes().into_iter().filter(|(ok, t)| !ok && t.contains("not a plain name")).collect();
    assert_eq!(refused.len(), 3, "{refused:?}");
    assert!(!env.data.join("x").exists() && !env.data.join("remote").join("x").exists());
}

#[test]
fn a_wrong_code_and_a_bad_form_are_refused_with_a_reason() {
    let env = env();
    let key = Keypair::generate().unwrap();
    let req = |code: &str| PairRequest { address: "127.0.0.1".into(), port: env.front.port(), code: code.into(), name: String::new() };
    assert!(pair_host(1, &req("zzz"), &key, "PC", &fast_opts()).unwrap_err().contains("8 letters"));
    // no code active at the agent: the handshake is refused
    let e = pair_host(1, &req("K7QF-2MXD"), &key, "PC", &fast_opts()).unwrap_err();
    assert!(e.contains("refused"), "{e}");
    let shown = state::write_new_code(env.d.paths()).unwrap();
    let wrong = if shown.starts_with('0') { "1111-1111" } else { "0000-0000" };
    assert!(pair_host(1, &req(wrong), &key, "PC", &fast_opts()).unwrap_err().contains("refused"));
    let ok = pair_host(1, &req(&shown), &key, "PC", &fast_opts()).unwrap();
    assert_eq!(ok.name, "127.0.0.1", "the name defaults to the address");
    assert_eq!(ok.fingerprint, env.d.fingerprint);
}

/// RM-9: the "Copy the game's English console text" box of the dialog: the pairing is followed by `agent.put_lang_jar`, and the agent then has the
/// jar the supervisor starts `mc_serve` with. A bad file is reported on the status line and does not fail the pairing.
#[test]
fn pairing_copies_the_game_jar_to_the_host() {
    let mut env = env();
    let mut jar = b"PK\x03\x04".to_vec();
    jar.extend((0..5000u32).map(|i| (i % 251) as u8));
    let jar_path = env.data.join("client.jar");
    std::fs::write(&jar_path, &jar).unwrap();
    let mut remote = Remote::load_with(&env.data, Arc::new(|| {}), fast_opts(), fast_timing(Duration::from_secs(3600)));
    remote.set_lang_jar(Some(jar_path));
    let code = state::write_new_code(env.d.paths()).unwrap();
    remote.begin_pair(PairRequest { address: "127.0.0.1".into(), port: env.front.port(), code, name: "vps1".into() }).unwrap();
    let mut done = None;
    wait_for("the pairing", || {
        done = remote.poll().pair;
        done.is_some()
    });
    let text = done.unwrap().expect("pairing works");
    assert!(text.contains("English console text was copied"), "{text}");
    assert_eq!(std::fs::read(env.d.paths().lang_jar()).unwrap(), jar);
    remote.shutdown();

    // a file that is not a jar: refused by the host, said in the text, the host is paired all the same
    let bad = env.data.join("not-a-jar.jar");
    std::fs::write(&bad, b"hello").unwrap();
    let mut remote2 = Remote::load_with(&env.data.join("second"), Arc::new(|| {}), fast_opts(), fast_timing(Duration::from_secs(3600)));
    remote2.set_lang_jar(Some(bad));
    let code = state::write_new_code(env.d.paths()).unwrap();
    remote2.begin_pair(PairRequest { address: "127.0.0.1".into(), port: env.front.port(), code, name: "vps2".into() }).unwrap();
    let mut done = None;
    wait_for("the second pairing", || {
        done = remote2.poll().pair;
        done.is_some()
    });
    let text = done.unwrap().expect("pairing works");
    assert!(text.contains("could not be copied") && text.contains("Paired with vps2"), "{text}");
    assert_eq!(std::fs::read(env.d.paths().lang_jar()).unwrap(), jar, "the earlier jar is untouched");
    remote2.shutdown();
    env.remote = None;
}

/// RM-9: "Pair again..." on a host that forgot this PC: the new pairing replaces the entry (one row per host address), and the link is the new one.
#[test]
fn pairing_again_replaces_the_host_entry() {
    let mut env = env();
    make_server(&env, "default", &[]);
    let first = env.pair(Duration::from_secs(3600));
    let first_id = first.entry.id;
    let code = state::write_new_code(env.d.paths()).unwrap();
    let port = env.front.port();
    let data = env.data.clone();
    let remote = env.remote.as_mut().unwrap();
    remote.begin_pair(PairRequest { address: "127.0.0.1".into(), port, code, name: "vps1 again".into() }).unwrap();
    let mut done = None;
    wait_for("the second pairing", || {
        done = remote.poll().pair;
        done.is_some()
    });
    done.unwrap().expect("pairing again works");
    assert_eq!(remote.hosts.len(), 1, "one row per host");
    assert_eq!(remote.hosts[0].entry.name, "vps1 again");
    assert_ne!(remote.hosts[0].entry.id, first_id);
    let saved = super::store::Store::new(&data).load_hosts();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "vps1 again");
    let link = remote.hosts[0].clone();
    wait_for("the new link connects", || link.connected());
}
