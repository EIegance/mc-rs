//! SRV-UPDATE-2 in the launcher: before the Rust client starts, the server the player joined last is asked (the server-list ping, 2.5 s at most)
//! whether it needs a newer version of the game than this install. If so the launcher asks "Update and play" (or, with "Always update
//! automatically" on, just does it with a progress bar and Cancel), downloads and stages the update exactly as the game does
//! (`mc_update::job`, the owner's signature checked), and hands over to the updater (`mc-launcher --apply-update`), which swaps the files and
//! starts the new client with the command line the Play button would have used. Same rules as in the game: `update_from_servers` on and a build with
//! an update key; the server joined last is the game's `last-server.txt`.

use eframe::egui;
use mc_update::announce::Announce;
use mc_update::job::{self, Job, Phase};
use mc_update::swap::Relaunch;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Wakes the window when a thread has something to show.
pub type Repaint = Arc<dyn Fn() + Send + Sync>;

/// The server to ask before the game starts: the one joined last, when the player allows updates from servers and this build can take one.
pub fn address_to_check(game_dir: &Path, update_from_servers: bool, keyed: bool) -> Option<String> {
    if !update_from_servers || !keyed {
        return None;
    }
    job::last_server(game_dir)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to update (or no answer): start the game.
    Launch,
    /// Ask the player.
    Ask(Announce),
    /// "Always update automatically": download at once.
    Download(Announce),
}

/// What to do with the server's answer.
pub fn decide(answer: Option<Announce>, own_compat: u32, auto: bool) -> Verdict {
    match answer.filter(|a| a.needed_by(own_compat)) {
        None => Verdict::Launch,
        Some(a) if auto => Verdict::Download(a),
        Some(a) => Verdict::Ask(a),
    }
}

/// How the updater starts the new client: the command the Play button built, in the game folder, not joining anything (the player pressed Play,
/// not Join).
pub fn relaunch_for(cmd: &Command, game_dir: &Path) -> Relaunch {
    Relaunch { args: cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect(), cwd: Some(game_dir.display().to_string()), connect: None }
}

struct Progress {
    phase: Phase,
    have: u64,
    total: u64,
}

/// The download on its own thread.
pub struct Download {
    shared: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    staging: Arc<Mutex<Option<PathBuf>>>,
}

impl Download {
    pub fn start(job: Job, repaint: Repaint) -> Self {
        let shared = Arc::new(Mutex::new(Progress { phase: Phase::Downloading, have: 0, total: job.announce.size }));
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
                let mut last = std::time::Instant::now();
                match job::run_job(&job, &cancel, &mut |ph, h, t| {
                    set(ph, h, t);
                    if last.elapsed() > std::time::Duration::from_millis(100) {
                        last = std::time::Instant::now();
                        repaint();
                    }
                }) {
                    Ok(dir) => {
                        *staging.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
                        set(Phase::Ready, 0, 0);
                    }
                    Err(mc_update::UpdateError::Cancelled) => {}
                    Err(e) => set(Phase::Failed(e.to_string()), 0, 0),
                }
                repaint();
            });
        }
        Self { shared, cancel, staging }
    }

    pub fn status(&self) -> (Phase, u64, u64) {
        let p = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        (p.phase.clone(), p.have, p.total)
    }

    pub fn staging(&self) -> Option<PathBuf> {
        self.staging.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub enum Step {
    /// Waiting for the server's answer.
    Probing(Receiver<Option<Announce>>),
    /// "Update and play?" `always` is the switch as the player has it now.
    Ask { announce: Announce, always: bool },
    Downloading(Download),
    Failed(String),
}

/// What the launcher does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Out {
    Wait,
    /// Start the game now, as if Play had been pressed with nothing to update.
    Launch,
    /// The updater took over: close the launcher.
    Quit,
}

/// Builds the download for an announcement (the game folder, the command line to start again with).
pub type MakeJob<'a> = &'a dyn Fn(&Announce) -> Result<Job, String>;

pub struct PreLaunch {
    pub address: String,
    pub step: Step,
    repaint: Repaint,
}

impl PreLaunch {
    /// Starts asking `address` (on a thread; the answer is picked up by [`PreLaunch::pump`]).
    pub fn start(address: String, repaint: Repaint) -> Self {
        let (tx, rx) = mpsc::channel();
        let (a, r) = (address.clone(), repaint.clone());
        let _ = std::thread::Builder::new().name("update-probe".into()).spawn(move || {
            let _ = tx.send(mc_update::probe::probe(&a, mc_update::COMPAT, mc_update::probe::TIMEOUT));
            r();
        });
        Self { address, step: Step::Probing(rx), repaint }
    }

    /// Moves on when there is something new: the server's answer, a finished download.
    pub fn pump(&mut self, auto: bool, make_job: MakeJob) -> Out {
        match &mut self.step {
            Step::Probing(rx) => match rx.try_recv() {
                Ok(answer) => match decide(answer, mc_update::COMPAT, auto) {
                    Verdict::Launch => Out::Launch,
                    Verdict::Ask(announce) => {
                        self.step = Step::Ask { announce, always: false };
                        Out::Wait
                    }
                    Verdict::Download(announce) => {
                        self.begin_download(&announce, make_job);
                        Out::Wait
                    }
                },
                Err(TryRecvError::Empty) => Out::Wait,
                Err(TryRecvError::Disconnected) => Out::Launch,
            },
            Step::Downloading(d) => {
                let (phase, _, _) = d.status();
                match (phase, d.staging()) {
                    (Phase::Ready, Some(staging)) => match job::launch_updater(&job::install_dir(), &staging, None) {
                        Ok(()) => Out::Quit,
                        Err(msg) => {
                            self.step = Step::Failed(msg);
                            Out::Wait
                        }
                    },
                    (Phase::Failed(why), _) => {
                        self.step = Step::Failed(why);
                        Out::Wait
                    }
                    _ => Out::Wait,
                }
            }
            Step::Ask { .. } | Step::Failed(_) => Out::Wait,
        }
    }

    fn begin_download(&mut self, announce: &Announce, make_job: MakeJob) {
        self.step = match make_job(announce) {
            Ok(job) => Step::Downloading(Download::start(job, self.repaint.clone())),
            Err(msg) => Step::Failed(msg),
        };
    }

    /// The panel on the Play page. `on_always` is told when the player chooses "Update and play" with the switch on (the caller saves the setting).
    pub fn show(&mut self, ui: &mut egui::Ui, make_job: MakeJob, on_always: &mut dyn FnMut()) -> Out {
        let mut out = Out::Wait;
        let mut start: Option<Announce> = None;
        match &mut self.step {
            Step::Probing(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Checking {} for a game update...", self.address));
                    if ui.button("Skip").clicked() {
                        out = Out::Launch;
                    }
                });
            }
            Step::Ask { announce, always } => {
                ui.label(format!(
                    "{} needs a newer version of the game (v{}, {} MB).",
                    self.address,
                    announce.version,
                    announce.size.div_ceil(1 << 20).max(1)
                ));
                ui.horizontal(|ui| {
                    if ui.button("Update and play").clicked() {
                        if *always {
                            on_always();
                        }
                        start = Some(announce.clone());
                    }
                    if ui.button("Play without updating").clicked() {
                        out = Out::Launch;
                    }
                    ui.checkbox(always, "Always update automatically");
                });
            }
            Step::Downloading(d) => {
                let (phase, have, total) = d.status();
                match phase {
                    Phase::Downloading => {
                        let frac = if total > 0 { have as f32 / total as f32 } else { 0.0 };
                        ui.label(format!("Downloading the update from {}...", self.address));
                        ui.add(egui::ProgressBar::new(frac).text(format!("{:.1} / {:.1} MB", have as f64 / 1048576.0, total as f64 / 1048576.0)));
                    }
                    Phase::Checking => {
                        ui.label("Checking the update...");
                    }
                    _ => {
                        ui.label("Installing the update...");
                    }
                }
                if ui.button("Cancel").clicked() {
                    d.cancel();
                    out = Out::Launch;
                }
            }
            Step::Failed(why) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("The update failed: {why}"));
                if ui.button("Play anyway").clicked() {
                    out = Out::Launch;
                }
            }
        }
        if let Some(a) = start {
            self.begin_download(&a, make_job);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::bundle::testing::good_bundle;
    use mc_update::ed25519;
    use mc_update::server::UpdateServer;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    const SEED: [u8; 32] = [91; 32];

    fn announce(compat: u32) -> Announce {
        Announce { compat, version: "0.6.23".into(), size: 5 << 20, sha256: [3; 32] }
    }

    #[test]
    fn only_the_last_server_of_a_player_who_allows_updates_is_asked() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(address_to_check(d.path(), true, true), None, "never joined a server: the game just starts");
        job::remember_server(d.path(), "play.example.com:25565");
        assert_eq!(address_to_check(d.path(), true, true).as_deref(), Some("play.example.com:25565"));
        assert_eq!(address_to_check(d.path(), false, true), None, "Update From Servers off");
        assert_eq!(address_to_check(d.path(), true, false), None, "a build without an update key cannot take one");
    }

    #[test]
    fn the_answer_decides_launch_ask_or_download() {
        assert_eq!(decide(None, 1, false), Verdict::Launch, "no answer: no delay, no prompt");
        assert_eq!(decide(Some(announce(1)), 1, false), Verdict::Launch, "same compat");
        assert_eq!(decide(Some(announce(1)), 2, true), Verdict::Launch, "a newer game than the server");
        assert_eq!(decide(Some(announce(2)), 1, false), Verdict::Ask(announce(2)));
        assert_eq!(decide(Some(announce(2)), 1, true), Verdict::Download(announce(2)), "Always update automatically skips the prompt");
    }

    #[test]
    fn the_new_client_starts_the_way_play_would_have_started_it() {
        let mut cmd = Command::new("mc-client.exe");
        cmd.args(["--jar", "client.jar", "--username", "Bob", "--user"]);
        let r = relaunch_for(&cmd, Path::new("run/client-rust"));
        assert_eq!(r.client_args(), vec!["--jar", "client.jar", "--username", "Bob", "--user"], "no --connect: Play is not Join");
        assert_eq!(r.cwd.as_deref(), Some("run/client-rust"));
    }

    /// A game port that answers download requests from an `UpdateServer`.
    fn game_port(s: Arc<UpdateServer>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            while let Ok((mut st, peer)) = l.accept() {
                let mut req = vec![0u8; mc_update::proto::REQUEST_LEN];
                if st.read_exact(&mut req).is_ok() {
                    s.serve(st, &req, peer.ip(), Instant::now());
                }
            }
        });
        addr
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..400 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("timed out");
    }

    #[test]
    fn the_download_runs_to_a_staged_update_with_the_owners_signature() {
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        good_bundle(&updates.join("u.mcu"), &SEED, "0.9.0", 5);
        let pk = ed25519::public_key(&SEED);
        let server = UpdateServer::new(updates, 5, Some(pk)).with_rate(0);
        let a = server.announce().unwrap();
        let addr = game_port(server);
        std::fs::create_dir_all(d.path().join("install")).unwrap();
        let make = |an: &Announce| -> Result<Job, String> {
            Ok(Job {
                address: addr.clone(),
                announce: an.clone(),
                game_dir: d.path().join("game"),
                install_dir: d.path().join("install"),
                pubkey: Some(pk),
                own_compat: 1,
                relaunch: relaunch_for(Command::new("mc-client.exe").arg("--user"), &d.path().join("game")),
            })
        };
        let mut p = PreLaunch { address: addr.clone(), step: Step::Ask { announce: a.clone(), always: false }, repaint: Arc::new(|| {}) };
        assert_eq!(p.pump(false, &make), Out::Wait, "asking waits for the player");
        p.begin_download(&a, &make);
        wait_for(|| matches!(&p.step, Step::Downloading(dl) if dl.status().0 == Phase::Ready));
        let Step::Downloading(dl) = &p.step else { panic!() };
        let staging = dl.staging().expect("staged");
        assert_eq!(mc_update::swap::pending_at(&d.path().join("install")), Some(staging.clone()));
        assert_eq!(mc_update::swap::read_relaunch(&staging).unwrap().connect, None);
    }

    #[test]
    fn a_bundle_signed_by_another_key_fails_the_download_and_the_player_can_still_play() {
        let d = tempfile::tempdir().unwrap();
        let updates = d.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let evil = [92u8; 32];
        good_bundle(&updates.join("u.mcu"), &evil, "6.6.6", 9);
        let server = UpdateServer::new(updates, 9, Some(ed25519::public_key(&evil))).with_rate(0);
        let a = server.announce().unwrap();
        let addr = game_port(server);
        let make = |an: &Announce| -> Result<Job, String> {
            Ok(Job {
                address: addr.clone(),
                announce: an.clone(),
                game_dir: d.path().join("game"),
                install_dir: d.path().join("install"),
                pubkey: Some(ed25519::public_key(&SEED)),
                own_compat: 1,
                relaunch: Relaunch::default(),
            })
        };
        let mut p = PreLaunch { address: addr.clone(), step: Step::Ask { announce: a.clone(), always: false }, repaint: Arc::new(|| {}) };
        p.begin_download(&a, &make);
        wait_for(|| p.pump(false, &make) == Out::Wait && matches!(p.step, Step::Failed(_)));
        assert!(!d.path().join("game").join(mc_update::bundle::STAGING_DIR).exists(), "nothing was staged");
    }

    #[test]
    fn a_server_that_does_not_answer_launches_the_game() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        let make = |_: &Announce| -> Result<Job, String> { Err("unused".into()) };
        let mut p = PreLaunch::start(addr, Arc::new(|| {}));
        let mut out = Out::Wait;
        wait_for(|| {
            out = p.pump(false, &make);
            out != Out::Wait
        });
        assert_eq!(out, Out::Launch);
    }
}
