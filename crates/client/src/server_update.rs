//! SRV-UPDATE, the client's half (design: `docs/extensions/server-updates.md`; the signed bundle, the download and the swap are `mc-update`).
//!
//! Joining a server first asks it, with the ordinary server-list ping, whether it announces an update this build needs (its `compat` above
//! [`mc_update::COMPAT`]). The player is never kept out (user 2026-11-16): the join goes on at once, and once in the world a chat line says
//! "This server runs 0.7.x - update from the launcher." With "Always update automatically" (`update_auto`) the signed bundle is also downloaded in
//! the background, checked and staged in `<game dir>/update-staging/`; the launcher installs it the next time it starts. A failed download is one
//! more chat line; it never closes the game.
//!
//! Nothing happens when `update_from_servers` is off, when this build has no update key (a dev build refuses every update), or when the server
//! announces nothing: the connect is vanilla's, call for call.

use crate::server_ping;
use mc_update::announce::Announce;
use mc_update::swap::Relaunch;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long the update probe waits for the server's answer before the connect goes on without it.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);

/// Whether joining a server probes it for an update: the setting is on and this build has an update key.
pub fn enabled() -> bool {
    crate::settings_store::update_from_servers() && mc_update::embedded_pubkey().is_some()
}

/// The announcement in a server-list answer (the sanitized kick text), if it is a 1.6 answer that has one.
pub fn announce_from_text(text: &str) -> Option<Announce> {
    mc_update::probe::announce_from_text(text)
}

/// Asks the server at `address` ("host:port") whether it offers an update this build needs.
pub fn probe(address: &str) -> Option<Announce> {
    let text = server_ping::fetch(address, PROBE_TIMEOUT).ok()?;
    announce_from_text(&text).filter(|a| a.needed_by(mc_update::COMPAT))
}

/// "host:port" for a parsed address (an IPv6 host gets its brackets back).
pub fn join_address(host: &str, port: i32) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

// (the download, the checks, the staging and the pointer for the launcher are shared with the launcher: `mc_update::job`)
pub use mc_update::job::{install_dir, run_job, Job};

/// What a join that found a newer server does besides joining.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Only the chat line (the launcher does the rest).
    Note,
    /// The chat line, and the update downloads in the background (`update_auto` is on and the install folder can be written).
    Background,
}

pub fn plan(update_auto: bool, install_writable: bool) -> Plan {
    if update_auto && install_writable {
        Plan::Background
    } else {
        Plan::Note
    }
}

/// The chat line after joining a server that runs a newer version.
pub fn join_note(a: &Announce, background: bool) -> String {
    if background {
        format!("This server runs {} - the update downloads in the background and installs at the next start.", a.version)
    } else {
        format!("This server runs {} - update from the launcher.", a.version)
    }
}

/// The chat line when the background download is staged.
pub fn ready_note(a: &Announce) -> String {
    format!("The update to {} is ready. It installs the next time the game starts.", a.version)
}

/// The chat line when the background download failed (the game goes on).
pub fn failed_note(why: &str) -> String {
    format!("The update could not be downloaded ({why}). Update from the launcher.")
}

/// Chat lines waiting for the world (the main loop moves them into the chat once the player is in it).
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A background download is running (a second join does not start another).
static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub fn push_note(line: String) {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).push(line);
}

/// The chat lines waiting (and forgets them).
pub fn take_notes() -> Vec<String> {
    std::mem::take(&mut *NOTES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The command line the new client is started with: this one's, in this folder (no `--connect`: the launcher installs at its next start).
fn current_relaunch() -> Relaunch {
    Relaunch { args: std::env::args().skip(1).collect(), cwd: std::env::current_dir().ok().map(|p| p.display().to_string()), connect: None }
}

/// The player is in the world of a server that announced `a`: the chat line, and with `update_auto` the background download.
pub fn on_joined(game_dir: &Path, address: &str, a: &Announce) {
    let install = install_dir();
    let plan = plan(crate::settings_store::update_auto(), mc_update::job::install_writable(&install));
    push_note(join_note(a, plan == Plan::Background));
    if plan == Plan::Background {
        let job = Job {
            address: address.to_string(),
            announce: a.clone(),
            game_dir: game_dir.to_path_buf(),
            install_dir: install,
            pubkey: mc_update::embedded_pubkey(),
            own_compat: mc_update::COMPAT,
            relaunch: current_relaunch(),
        };
        let _ = spawn_background(job, Arc::new(push_note));
    }
}

/// The background download: downloads, checks and stages the update (the launcher installs it at its next start), then says so through `say`.
/// One at a time; a failure is a line, never a panic or an exit.
pub fn spawn_background(job: Job, say: Arc<dyn Fn(String) + Send + Sync>) -> Option<std::thread::JoinHandle<()>> {
    if BACKGROUND.swap(true, Ordering::SeqCst) {
        return None;
    }
    std::thread::Builder::new()
        .name("update-download".into())
        .spawn(move || {
            let cancel = AtomicBool::new(false);
            match run_job(&job, &cancel, &mut |_, _, _| {}) {
                Ok(_) => say(ready_note(&job.announce)),
                Err(e) => {
                    eprintln!("[update] background download failed: {e}");
                    say(failed_note(&e.to_string()));
                }
            }
            BACKGROUND.store(false, Ordering::SeqCst);
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::bundle::testing::good_bundle;
    use mc_update::bundle::STAGING_DIR;
    use mc_update::ed25519;
    use mc_update::job::Phase;
    use mc_update::UpdateError;
    use mc_update::{proto, swap};
    use mc_update::server::UpdateServer;
    use mc_update::sha::sha256;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Instant;

    const SEED: [u8; 32] = [51; 32];

    #[test]
    fn the_announcement_is_read_from_the_kick_text() {
        let a = Announce { compat: mc_update::COMPAT + 1, version: "0.9.0".into(), size: 5 << 20, sha256: sha256(b"x") };
        let text = format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20{}", a.ping_suffix());
        assert_eq!(announce_from_text(&text), Some(a.clone()));
        let vanilla = "\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20";
        assert_eq!(announce_from_text(vanilla), None, "a vanilla answer has none");
        assert_eq!(announce_from_text("motd\u{a7}2\u{a7}20"), None, "the legacy answer has none");
        // the server list reads it too
        let mut f = server_ping::Fields::default();
        server_ping::apply_reply(&text, &mut f).unwrap();
        assert_eq!(f.update, Some(a.clone()));
        assert_eq!((f.motd.as_str(), f.version.as_str(), f.protocol), ("motd", "1.6.4", 78), "the six vanilla fields are read as before");
        let mut g = server_ping::Fields::default();
        server_ping::apply_reply(vanilla, &mut g).unwrap();
        assert_eq!(g.update, None);
        // only a server above this build's compat prompts
        assert!(a.needed_by(mc_update::COMPAT));
        assert!(!Announce { compat: mc_update::COMPAT, ..a }.needed_by(mc_update::COMPAT), "the same compat joins normally");
    }

    #[test]
    fn addresses_get_their_brackets_back() {
        assert_eq!(join_address("example.com", 25565), "example.com:25565");
        assert_eq!(join_address("::1", 25565), "[::1]:25565");
    }

    #[test]
    fn a_newer_server_never_gates_the_join_it_gets_a_chat_line() {
        let a = Announce { compat: 9, version: "0.9.0".into(), size: (80 << 20) + 1, sha256: [0; 32] };
        assert_eq!(join_note(&a, false), "This server runs 0.9.0 - update from the launcher.");
        assert!(join_note(&a, true).contains("downloads in the background and installs at the next start"));
        assert_eq!(plan(false, true), Plan::Note, "off (the default): the line only");
        assert_eq!(plan(true, true), Plan::Background, "on: the download runs in the background");
        assert_eq!(plan(true, false), Plan::Note, "an install folder the player cannot write: no download, the launcher does it");
        push_note("x".into());
        assert!(take_notes().contains(&"x".to_string()));
        assert!(take_notes().is_empty(), "taken once");
    }

    #[test]
    fn the_background_update_stages_for_the_next_start_and_tells_the_chat() {
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("server").join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let pk = ed25519::public_key(&SEED);
        good_bundle(&updates.join("u.mcu"), &SEED, "0.9.0", 5);
        let server = UpdateServer::new(updates, 5, Some(pk)).with_rate(0);
        let announce = server.announce().expect("the bundle is served");
        let addr = game_port(server);
        let game = d.path().join("game");
        let install = d.path().join("install");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("mc-client.exe"), b"old client").unwrap();
        let job = Job { address: addr, announce: announce.clone(), game_dir: game.clone(), install_dir: install.clone(), pubkey: Some(pk), own_compat: 1, relaunch: Relaunch::default() };
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        let h = spawn_background(job.clone(), Arc::new(move |l| sink.lock().unwrap().push(l))).expect("started");
        // (a second one while the first runs would be refused; it may have finished already, so only the first is asserted)
        h.join().unwrap();
        assert_eq!(*lines.lock().unwrap(), vec![ready_note(&announce)]);
        // staged and pointed at: the launcher installs it at its next start; the running game's files are untouched
        assert_eq!(swap::pending_at(&install), Some(game.join(STAGING_DIR)));
        assert_eq!(std::fs::read(install.join("mc-client.exe")).unwrap(), b"old client");
        // a failure is a line and the game goes on
        let bad = Job { install_dir: d.path().join("not-there"), ..job };
        let lines2 = Arc::new(Mutex::new(Vec::new()));
        let sink2 = lines2.clone();
        spawn_background(bad, Arc::new(move |l| sink2.lock().unwrap().push(l))).expect("started").join().unwrap();
        let got = lines2.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("The update could not be downloaded (") && got[0].ends_with("Update from the launcher."), "{got:?}");
    }

    /// A game port that answers download requests from an `UpdateServer`.
    fn game_port(s: Arc<UpdateServer>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            while let Ok((mut st, peer)) = l.accept() {
                let mut req = vec![0u8; proto::REQUEST_LEN];
                if st.read_exact(&mut req).is_ok() {
                    s.serve(st, &req, peer.ip(), Instant::now());
                }
            }
        });
        addr
    }

    #[test]
    fn the_whole_flow_downloads_checks_stages_and_installs_with_the_new_client_command_line() {
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("server").join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        // a server of compat 5 with an update of compat 5; this client is compat 1
        let pk = ed25519::public_key(&SEED);
        good_bundle(&updates.join("u.mcu"), &SEED, "0.9.0", 5);
        let server = UpdateServer::new(updates, 5, Some(pk)).with_rate(0);
        let announce = server.announce().expect("the bundle is served");
        assert!(announce.needed_by(1));
        let addr = game_port(server);

        let game = d.path().join("game");
        let install = d.path().join("install");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("mc-client.exe"), b"old client").unwrap();
        std::fs::write(install.join("mc-launcher.exe"), b"old launcher").unwrap();
        let job = Job {
            address: addr.clone(),
            announce: announce.clone(),
            game_dir: game.clone(),
            install_dir: install.clone(),
            pubkey: Some(pk),
            own_compat: 1,
            relaunch: Relaunch { args: vec!["--username".into(), "Bob".into()], cwd: None, connect: Some(addr.clone()) },
        };
        let mut phases = Vec::new();
        let staging = run_job(&job, &AtomicBool::new(false), &mut |p, _, _| {
            if phases.last() != Some(&p) {
                phases.push(p);
            }
        })
        .unwrap();
        assert_eq!(phases, vec![Phase::Downloading, Phase::Checking]);
        assert_eq!(staging, game.join(STAGING_DIR));
        assert_eq!(swap::pending_at(&install), Some(staging.clone()), "the launcher finds it on its next start");
        assert!(!game.join("update-download").exists(), "the download is cleaned up");
        // the install (what the launcher's --apply-update does)
        let (m, relaunch) = swap::apply_staged(&install, &staging, Some(&pk)).unwrap();
        assert_eq!((m.version.as_str(), m.compat), ("0.9.0", 5));
        assert_eq!(std::fs::read(install.join("mc-client.exe")).unwrap(), b"MZ new client binary");
        assert_eq!(relaunch.unwrap().client_args(), vec!["--username".to_string(), "Bob".into(), "--connect".into(), addr]);
    }

    #[test]
    fn a_bundle_signed_by_another_key_is_downloaded_but_never_staged() {
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        // the (hostile) server has a bundle signed with its own key and tells the client to trust it
        let evil = [66u8; 32];
        good_bundle(&updates.join("u.mcu"), &evil, "6.6.6", 9);
        let server = UpdateServer::new(updates, 9, Some(ed25519::public_key(&evil))).with_rate(0);
        let announce = server.announce().unwrap();
        let addr = game_port(server);
        std::fs::create_dir_all(d.path().join("install")).unwrap();
        let job = Job {
            address: addr,
            announce,
            game_dir: d.path().join("game"),
            install_dir: d.path().join("install"),
            pubkey: Some(ed25519::public_key(&SEED)),
            own_compat: 1,
            relaunch: Relaunch::default(),
        };
        let r = run_job(&job, &AtomicBool::new(false), &mut |_, _, _| {});
        assert!(matches!(r, Err(UpdateError::BadSignature)), "{r:?}");
        assert!(!d.path().join("game").join(STAGING_DIR).exists(), "nothing was staged");
        assert!(swap::pending_at(&d.path().join("install")).is_none());
    }

    #[test]
    fn a_dev_build_without_a_key_never_stages() {
        // (the connect does not even probe without a key, `enabled()`; and the staging step refuses on its own)
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        good_bundle(&updates.join("u.mcu"), &SEED, "0.9.0", 5);
        let server = UpdateServer::new(updates, 5, Some(ed25519::public_key(&SEED))).with_rate(0);
        let announce = server.announce().unwrap();
        let addr = game_port(server);
        std::fs::create_dir_all(d.path().join("install")).unwrap();
        let job = Job { address: addr, announce, game_dir: d.path().join("game"), install_dir: d.path().join("install"), pubkey: None, own_compat: 1, relaunch: Relaunch::default() };
        let r = run_job(&job, &AtomicBool::new(false), &mut |_, _, _| {});
        assert!(matches!(r, Err(UpdateError::NoPublicKey)), "{r:?}");
    }
}
