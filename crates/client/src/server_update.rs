//! SRV-UPDATE, the client's half (design: `docs/extensions/server-updates.md`; the signed bundle, the download and the swap are `mc-update`).
//!
//! Joining a server first asks it, with the ordinary server-list ping, whether it announces an update this build needs (its `compat` above
//! [`mc_update::COMPAT`]). If so a vanilla-styled screen asks "Download and install it now?"; on yes the bundle is downloaded from the game port
//! (resumable), its signature and every file's hash are checked, it is staged in `<game dir>/update-staging/`, the launcher is started with
//! `--apply-update <staging> --then-connect <server>` and the client exits; the launcher swaps the files (with rollback), starts the new
//! client with the same command line plus `--connect`, and the new client joins.
//!
//! Nothing happens when `update_from_servers` is off, when this build has no update key (a dev build refuses every update), or when the server
//! announces nothing: the connect is vanilla's, call for call.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::server_ping;
use crate::Ctx;
use mc_update::announce::Announce;
use mc_update::bundle::{self, STAGING_DIR};
use mc_update::sha::hex;
use mc_update::swap::{self, Relaunch};
use mc_update::{proto, UpdateError};
use std::path::{Path, PathBuf};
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
    let rest = text.strip_prefix('\u{a7}')?;
    let parts: Vec<String> = rest.split('\0').map(String::from).collect();
    if parts.first().map(String::as_str) != Some("1") {
        return None;
    }
    Announce::from_parts(parts.get(6..)?)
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

/// The folder the game's files are in (next to the launcher and the client executable).
pub fn install_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// What the download thread works on.
#[derive(Clone)]
pub struct Job {
    /// `host:port` of the game port.
    pub address: String,
    pub announce: Announce,
    pub game_dir: PathBuf,
    pub install_dir: PathBuf,
    pub pubkey: Option<[u8; 32]>,
    pub own_compat: u32,
    pub relaunch: Relaunch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    Checking,
    Ready,
    Failed(String),
}

/// Downloads, checks and stages the update; leaves it waiting for the launcher (`update-pending` in the install folder). Returns the staging folder.
pub fn run_job(job: &Job, cancel: &AtomicBool, progress: &mut dyn FnMut(Phase, u64, u64)) -> Result<PathBuf, UpdateError> {
    let dl_dir = job.game_dir.join("update-download");
    std::fs::create_dir_all(&dl_dir)?;
    let part = dl_dir.join(format!("{}.mcu.part", &hex(&job.announce.sha256)[..16]));
    proto::download(&job.address, &job.announce.sha256, job.announce.size, &part, cancel, &mut |h, t| progress(Phase::Downloading, h, t))?;
    progress(Phase::Checking, 0, 0);
    let staging = job.game_dir.join(STAGING_DIR);
    bundle::stage(&part, &staging, job.pubkey.as_ref(), job.own_compat, job.announce.compat, &mut |d, t| progress(Phase::Checking, d, t))?;
    let _ = std::fs::remove_dir_all(&dl_dir);
    swap::write_relaunch(&staging, &job.relaunch)?;
    swap::write_pending(&job.install_dir, &staging)?;
    Ok(staging)
}

/// Starts the launcher as the updater: it swaps the files and starts the new client joining `connect`.
pub fn launch_updater(install: &Path, staging: &Path, connect: &str) -> Result<(), String> {
    let launcher = install.join(if cfg!(windows) { "mc-launcher.exe" } else { "mc-launcher" });
    if !launcher.is_file() {
        return Err(format!("the update is ready, but {} was not found next to the game: start the launcher to install it", launcher.display()));
    }
    std::process::Command::new(&launcher)
        .arg("--apply-update")
        .arg(staging)
        .arg("--then-connect")
        .arg(connect)
        .current_dir(install)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start the launcher: {e}"))
}

/// The command line the new client is started with: this one's, in this folder.
fn current_relaunch(address: &str) -> Relaunch {
    Relaunch {
        args: std::env::args().skip(1).collect(),
        cwd: std::env::current_dir().ok().map(|p| p.display().to_string()),
        connect: Some(address.to_string()),
    }
}

/// "This server needs a newer version of the game": asks before anything is downloaded.
pub struct PromptScreen {
    base: Base,
    address: String,
    announce: Announce,
}

impl PromptScreen {
    pub fn new(address: String, announce: Announce) -> Self {
        Self { base: Base::default(), address, announce }
    }

    pub fn lines(announce: &Announce) -> (String, String) {
        (
            format!("This server needs a newer version of the game (v{}).", announce.version),
            format!("Download and install it now? ({} MB)", announce.size.div_ceil(1 << 20).max(1)),
        )
    }
}

impl Screen for PromptScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let _ = ctx;
        self.base.buttons.push(Button::sized(0, width / 2 - 155, height / 6 + 96, 150, 20, "Update and rejoin"));
        self.base.buttons.push(Button::sized(1, width / 2 - 155 + 160, height / 6 + 96, 150, 20, "Cancel"));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (a, b) = Self::lines(&self.announce);
        gui::draw_centered_string(ctx, &a, self.base.width / 2, 70, 16777215);
        gui::draw_centered_string(ctx, &b, self.base.width / 2, 90, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        match self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            Some(0) => Action::Replace(Box::new(DownloadScreen::new(ctx, self.address.clone(), self.announce.clone()))),
            Some(_) => Action::Back,
            None => Action::None,
        }
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Back
        } else {
            Action::None
        }
    }
}

struct Progress {
    phase: Phase,
    have: u64,
    total: u64,
}

/// The download with its progress bar; on success the updater is started and the client quits.
pub struct DownloadScreen {
    base: Base,
    address: String,
    shared: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    staging: Arc<Mutex<Option<PathBuf>>>,
    handed_off: bool,
}

impl DownloadScreen {
    pub fn new(ctx: &Ctx, address: String, announce: Announce) -> Self {
        let job = Job {
            address: address.clone(),
            announce: announce.clone(),
            game_dir: ctx.game_dir.clone(),
            install_dir: install_dir(),
            pubkey: mc_update::embedded_pubkey(),
            own_compat: mc_update::COMPAT,
            relaunch: current_relaunch(&address),
        };
        let shared = Arc::new(Mutex::new(Progress { phase: Phase::Downloading, have: 0, total: announce.size }));
        let cancel = Arc::new(AtomicBool::new(false));
        let staging = Arc::new(Mutex::new(None));
        {
            let (shared, cancel, staging) = (shared.clone(), cancel.clone(), staging.clone());
            let _ = std::thread::Builder::new().name("update-download".into()).spawn(move || {
                let set = |phase: Phase, have: u64, total: u64| {
                    let mut p = shared.lock().unwrap_or_else(|e| e.into_inner());
                    p.phase = phase;
                    p.have = have;
                    if total > 0 {
                        p.total = total;
                    }
                };
                match run_job(&job, &cancel, &mut |ph, h, t| set(ph, h, t)) {
                    Ok(dir) => {
                        *staging.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
                        set(Phase::Ready, 0, 0);
                    }
                    Err(UpdateError::Cancelled) => {}
                    Err(e) => {
                        eprintln!("[update] failed: {e}");
                        set(Phase::Failed(e.to_string()), 0, 0);
                    }
                }
            });
        }
        Self { base: Base::default(), address, shared, cancel, staging, handed_off: false }
    }

    fn status(&self) -> (Phase, u64, u64) {
        let p = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        (p.phase.clone(), p.have, p.total)
    }
}

impl Screen for DownloadScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let _ = ctx;
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 120 + 12, "Cancel"));
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        if self.handed_off {
            return;
        }
        if let (Phase::Ready, Some(staging)) = (self.status().0, self.staging.lock().unwrap_or_else(|e| e.into_inner()).clone()) {
            self.handed_off = true;
            match launch_updater(&install_dir(), &staging, &self.address) {
                Ok(()) => ctx.pending = Some(Action::Quit),
                Err(msg) => {
                    eprintln!("[update] {msg}");
                    self.shared.lock().unwrap_or_else(|e| e.into_inner()).phase = Phase::Failed(msg);
                }
            }
        }
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (w, h) = (self.base.width, self.base.height);
        let (phase, have, total) = self.status();
        let title = match &phase {
            Phase::Downloading => "Downloading the update...".to_string(),
            Phase::Checking => "Checking the update...".to_string(),
            Phase::Ready => "Installing the update...".to_string(),
            Phase::Failed(_) => "The update failed".to_string(),
        };
        gui::draw_centered_string(ctx, &title, w / 2, h / 2 - 50, 16777215);
        if let Phase::Failed(why) = &phase {
            for (i, l) in ctx.font.split(why, w - 50).into_iter().enumerate() {
                gui::draw_centered_string(ctx, &l, w / 2, h / 2 - 30 + 10 * i as i32, 16777215);
            }
        } else {
            let (bx, by, bw) = (w / 2 - 100, h / 2 - 20, 200);
            gui::fill(&mut ctx.tess, bx - 1, by - 1, bx + bw + 1, by + 11, 0xFF00_0000u32 as i32);
            gui::fill(&mut ctx.tess, bx, by, bx + bw, by + 10, 0xFF80_8080u32 as i32);
            let filled = if total > 0 && phase == Phase::Downloading { (have.min(total) * bw as u64 / total) as i32 } else if phase == Phase::Downloading { 0 } else { bw };
            gui::fill(&mut ctx.tess, bx, by, bx + filled, by + 10, 0xFF80_FF80u32 as i32);
            if phase == Phase::Downloading {
                let t = format!("{:.1} / {:.1} MB", have as f64 / 1048576.0, total as f64 / 1048576.0);
                gui::draw_centered_string(ctx, &t, w / 2, h / 2 - 5, 16777215);
            }
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&0) {
            self.cancel.store(true, Ordering::Relaxed);
            return Action::Back;
        }
        Action::None
    }

    fn removed(&mut self) {
        // (closed some other way: the download stops, its part file stays for the next try)
        if !self.handed_off {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::bundle::testing::good_bundle;
    use mc_update::ed25519;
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
    fn the_prompt_names_the_version_and_the_size() {
        let a = Announce { compat: 9, version: "0.9.0".into(), size: (80 << 20) + 1, sha256: [0; 32] };
        let (x, y) = PromptScreen::lines(&a);
        assert_eq!(x, "This server needs a newer version of the game (v0.9.0).");
        assert_eq!(y, "Download and install it now? (81 MB)");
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
        let job = Job { address: addr, announce, game_dir: d.path().join("game"), install_dir: d.path().join("install"), pubkey: None, own_compat: 1, relaunch: Relaunch::default() };
        let r = run_job(&job, &AtomicBool::new(false), &mut |_, _, _| {});
        assert!(matches!(r, Err(UpdateError::NoPublicKey)), "{r:?}");
    }
}
