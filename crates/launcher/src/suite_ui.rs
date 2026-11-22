//! INST-3: the launcher's Updates page, the update banner and the "Server Manager" / "World Studio" buttons. The logic is in `suite_ctl.rs` (check,
//! install rule, update) and `self_update.rs` (the launcher replacing itself); this file is the state machine around the background threads and
//! the egui code.
//!
//! Flow: a check on start and every 30 minutes (and "Check now") asks the host for the signed manifest. "Version X available" shows what's new
//! (the manifest notes) and an Update button. Update waits while another app of this install runs (it names them and installs by itself as soon
//! as they are closed), then downloads the changed files with a progress bar and Cancel (resumable), installs them, writes the install record and,
//! when the launcher itself changed, starts the helper (`self_update`) and closes so the new launcher takes over.

use crate::game::Settings;
use crate::suite_ctl::{self, Available, Check, Outcome};
use crate::{elevated_update, self_update, theme};
use eframe::egui;
use mc_update::suite_update::Progress;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

enum State {
    Idle,
    UpToDate { version: String, restore: Option<Box<Available>> },
    Available(Available),
    /// The host serves a build OLDER than the installed one: not an update; "Install the older version" is the user's explicit request.
    Older(Available),
    /// Update was pressed but these apps of the install still run; it installs when they are closed.
    Waiting(Available, Vec<&'static str>),
    Updating(Available),
    /// The helper was started: the launcher is closing.
    Restarting,
    Done(String),
    Failed(String),
}

enum Msg {
    Checked(Result<Check, String>),
    Updated(Box<Available>, Result<Outcome, String>),
    /// The update ran in the elevated step (a Program Files install).
    ElevatedUpdated(Box<Available>, Result<elevated_update::Elevated, String>),
}

enum Act {
    None,
    Check,
    Update,
    Downgrade,
    Restore,
    Cancel,
    StopWaiting,
    SourceChanged,
}

pub struct SuiteUi {
    install: PathBuf,
    /// The launcher's own file as a manifest path.
    own: Option<String>,
    key: Option<[u8; 32]>,
    /// Why updates are off, if they are.
    off: Option<String>,
    state: State,
    rx: Option<Receiver<Msg>>,
    /// A check (not an update) is the running job.
    checking: bool,
    last_check: Option<Instant>,
    last_wait_poll: Instant,
    cancel: Arc<AtomicBool>,
    /// The running update is the elevated step (no progress, no Cancel: it runs in another process).
    elevated_job: bool,
    progress: Arc<Mutex<Option<Progress>>>,
    /// A message under the status (a failed automatic check while an update is on offer, a cancelled download).
    note: Option<String>,
    /// The installed version, from the install record.
    installed: Option<String>,
    app_error: Option<String>,
    /// The source the last check asked (a changed text box checks again when it loses focus).
    source_checked: String,
    /// The window was closed while an update installed: the close was refused and happens when the update is done.
    close_pending: bool,
    /// `self_update::mark_started` ran (the first frame of this launcher).
    started_marked: bool,
}

impl SuiteUi {
    pub fn new() -> Self {
        let install = mc_update::job::install_dir();
        let key = mc_update::embedded_pubkey();
        let off = if key.is_none() {
            Some("This build has no update key, so it cannot take updates.".to_string())
        } else if !suite_ctl::is_suite_install(&install) {
            Some("This launcher runs from a source checkout, not an installed copy. It is not updated.".to_string())
        } else {
            None
        };
        let installed = mc_update::suite::read_installed(&install, key.as_ref()).map(|r| r.manifest.version);
        Self {
            own: suite_ctl::own_manifest_path(&install),
            install,
            key,
            off,
            state: State::Idle,
            rx: None,
            checking: false,
            last_check: None,
            last_wait_poll: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            elevated_job: false,
            progress: Arc::new(Mutex::new(None)),
            note: None,
            installed,
            app_error: None,
            source_checked: String::new(),
            close_pending: false,
            started_marked: false,
        }
    }

    /// An update is being installed: Play and the like wait.
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Updating(_) | State::Restarting)
    }

    /// The launcher's window must not close now: an update is installing (a launcher killed mid-swap leaves a half-replaced install). The close is
    /// refused (true) and carried out by [`tick`](Self::tick) when the update is over. A launcher that is closing for its own replacement
    /// (`Restarting`) is not blocked.
    pub fn on_close_request(&mut self) -> bool {
        let busy = matches!(self.state, State::Updating(_));
        if busy {
            self.close_pending = true;
        }
        busy
    }

    /// An update is on offer (the banner and the tab hint).
    pub fn available_version(&self) -> Option<&str> {
        match &self.state {
            State::Available(a) | State::Waiting(a, _) => Some(a.version.as_str()),
            _ => None,
        }
    }

    fn refresh_installed(&mut self) {
        self.installed = mc_update::suite::read_installed(&self.install, self.key.as_ref()).map(|r| r.manifest.version);
    }

    fn start_check(&mut self, ctx: &egui::Context, source: &str, full: bool) {
        if self.off.is_some() || self.rx.is_some() || matches!(self.state, State::Updating(_) | State::Waiting(..) | State::Restarting) {
            return;
        }
        self.last_check = Some(Instant::now());
        self.source_checked = source.to_string();
        let base = match suite_ctl::base_url(source) {
            Ok(b) => b,
            Err(e) => {
                self.state = State::Failed(e);
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        let (install, key, ctx) = (self.install.clone(), self.key, ctx.clone());
        let spawned = std::thread::Builder::new().name("suite-check".into()).spawn(move || {
            let _ = tx.send(Msg::Checked(suite_ctl::check(&install, &base, key.as_ref(), full)));
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.rx = Some(rx);
            self.checking = true;
        }
    }

    fn begin_update(&mut self, ctx: &egui::Context, source: &str) {
        let State::Available(a) = std::mem::replace(&mut self.state, State::Idle) else { return };
        let running = suite_ctl::running_apps(&self.install, &suite_ctl::exe_in_use);
        if running.is_empty() {
            self.start_install(ctx, a, source);
        } else {
            self.last_wait_poll = Instant::now();
            self.state = State::Waiting(a, running);
        }
    }

    fn start_install(&mut self, ctx: &egui::Context, a: Available, source: &str) {
        let base = match suite_ctl::base_url(source) {
            Ok(b) => b,
            Err(e) => {
                self.state = State::Failed(e);
                return;
            }
        };
        self.cancel.store(false, Ordering::Relaxed);
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.note = None;
        let (tx, rx) = mpsc::channel();
        // an install this user cannot write to (Program Files): only then the update step runs elevated (one UAC prompt per update)
        self.elevated_job = elevated_update::needs_admin(&self.install);
        if self.elevated_job {
            let (install, ctx2, a2, base2) = (self.install.clone(), ctx.clone(), a.clone(), base.clone());
            let spawned = std::thread::Builder::new().name("suite-update-elevated".into()).spawn(move || {
                let r = match std::env::current_exe() {
                    Ok(exe) => elevated_update::run_elevated_update_with(&elevated_update::WinElevator, &exe, &install, &base2, &elevated_update::Approved::of(&a2)),
                    Err(e) => Err(e.to_string()),
                };
                let _ = tx.send(Msg::ElevatedUpdated(Box::new(a2), r));
                ctx2.request_repaint();
            });
            if spawned.is_ok() {
                self.rx = Some(rx);
                self.checking = false;
                self.state = State::Updating(a);
            } else {
                self.elevated_job = false;
                self.state = State::Failed("could not start the update".into());
            }
            return;
        }
        let (install, key, own, cancel, progress, ctx2, a2) = (self.install.clone(), self.key, self.own.clone(), self.cancel.clone(), self.progress.clone(), ctx.clone(), a.clone());
        let spawned = std::thread::Builder::new().name("suite-update".into()).spawn(move || {
            let mut last = Instant::now();
            let r = suite_ctl::run_update(&install, &suite_ctl::exe_in_use, &base, &a2, key.as_ref(), own.as_deref(), &cancel, &mut |p| {
                *progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(p.clone());
                if last.elapsed() > Duration::from_millis(100) {
                    last = Instant::now();
                    ctx2.request_repaint();
                }
            });
            let _ = tx.send(Msg::Updated(Box::new(a2), r));
            ctx2.request_repaint();
        });
        if spawned.is_ok() {
            self.rx = Some(rx);
            self.checking = false;
            self.state = State::Updating(a);
        } else {
            self.state = State::Failed("could not start the update".into());
        }
    }

    /// Handles a finished job. True when the launcher must close (the helper took over).
    fn on_msg(&mut self, m: Msg) -> bool {
        match m {
            Msg::Checked(r) => {
                self.checking = false;
                self.refresh_installed();
                match r {
                    Ok(Check::UpToDate { version, restore }) => {
                        self.note = None;
                        self.state = State::UpToDate { version, restore };
                    }
                    Ok(Check::Available(a)) => {
                        self.note = None;
                        self.state = State::Available(*a);
                    }
                    Ok(Check::Older(a)) => {
                        self.note = None;
                        self.state = State::Older(*a);
                    }
                    // (a failed automatic check does not hide an update that is on offer)
                    Err(e) if matches!(self.state, State::Available(_)) => self.note = Some(format!("The last check failed: {e}")),
                    Err(e) => self.state = State::Failed(e),
                }
                false
            }
            Msg::ElevatedUpdated(a, r) => {
                self.elevated_job = false;
                self.refresh_installed();
                self.last_check = Some(Instant::now());
                match r {
                    // (the elevated helper waits for this launcher to close and then starts the new one)
                    Ok(e) if e.launcher_staged => {
                        self.state = State::Restarting;
                        true
                    }
                    Ok(_) => {
                        self.state = State::Done(format!("Updated to version {}.", a.version));
                        false
                    }
                    Err(e) => {
                        self.state = State::Failed(e);
                        false
                    }
                }
            }
            Msg::Updated(a, r) => {
                *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.refresh_installed();
                self.last_check = Some(Instant::now());
                match r {
                    Ok(out) => self.finish(*a, out),
                    Err(_) if self.cancel.load(Ordering::Relaxed) => {
                        self.note = Some("Cancelled. What was downloaded is kept; the next try continues from there.".into());
                        self.state = State::Available(*a);
                        false
                    }
                    Err(e) => {
                        self.state = State::Failed(e);
                        false
                    }
                }
            }
        }
    }

    fn finish(&mut self, a: Available, out: Outcome) -> bool {
        if !out.launcher_staged {
            let mut text = format!("Updated to version {} ({} file(s) installed).", a.version, out.report.installed);
            if let Some(why) = &out.report.record_error {
                text.push_str(&format!(" The install record could not be written ({why}); free some disk space and press Check now to finish."));
            }
            self.state = State::Done(text);
            return false;
        }
        let sha = self.own.as_deref().and_then(|o| a.verified.manifest.files.iter().find(|f| f.path.eq_ignore_ascii_case(o))).map(|f| (f.path.clone(), f.sha256.clone()));
        match sha.map(|(rel, sha)| self_update::start_helper(&self.install, &rel, &sha, false)) {
            Some(Ok(())) => {
                self.state = State::Restarting;
                true
            }
            other => {
                let why = match other {
                    Some(Err(e)) => e,
                    _ => "the launcher's file is not in the update".into(),
                };
                self.state = State::Failed(format!("Version {} is installed, but the launcher could not replace itself ({why}). Press Check now, then Update, to finish.", a.version));
                false
            }
        }
    }

    /// Once per frame: picks up finished jobs, retries the wait for closed apps, and runs the check on start and every 30 minutes (`auto`).
    /// True when the launcher must close now.
    pub fn tick(&mut self, ctx: &egui::Context, source: &str, auto: bool) -> bool {
        let mut quit = false;
        if !self.started_marked {
            // (the first frame: this launcher is up; a self-update helper waiting for that keeps the new launcher)
            self.started_marked = true;
            if self.off.is_none() {
                self_update::mark_started(&self.install);
            }
        }
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(m) => {
                    self.rx = None;
                    quit = self.on_msg(m);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.checking = false;
                    self.state = State::Failed("the update job stopped unexpectedly".into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.close_pending && !matches!(self.state, State::Updating(_)) {
            // (the update is over: the close the user asked for during it)
            self.close_pending = false;
            quit = true;
        }
        if matches!(self.state, State::Waiting(..)) {
            if self.last_wait_poll.elapsed() >= Duration::from_secs(1) {
                self.last_wait_poll = Instant::now();
                if let State::Waiting(a, _) = std::mem::replace(&mut self.state, State::Idle) {
                    let running = suite_ctl::running_apps(&self.install, &suite_ctl::exe_in_use);
                    if running.is_empty() {
                        self.start_install(ctx, a, source);
                    } else {
                        self.state = State::Waiting(a, running);
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        } else if auto && self.off.is_none() && self.rx.is_none() && !self.is_busy() {
            match self.last_check {
                Some(t) if t.elapsed() < suite_ctl::CHECK_EVERY => ctx.request_repaint_after(suite_ctl::CHECK_EVERY - t.elapsed()),
                _ => self.start_check(ctx, source, false),
            }
        }
        quit
    }

    /// The two buttons that start the other programs of the suite (Play page). Disabled with a tooltip when the file is not next to the launcher.
    pub fn apps_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (label, stem, tip) in [
                (
                    "Server Manager",
                    suite_ctl::SERVER_MANAGER,
                    "Opens the Server Manager (host and manage servers, publish builds). It runs as its own program; closing the launcher does not close it.",
                ),
                ("World Studio", suite_ctl::WORLD_STUDIO, "Opens World Studio (world generation and the modding tools). It runs as its own program."),
            ] {
                let exists = suite_ctl::app_path(&self.install, stem).is_file();
                // (an app started during an update would run over half-replaced files)
                let busy = self.is_busy();
                let r = ui
                    .add_enabled(exists && !busy, egui::Button::new(label).min_size(egui::vec2(130.0, 24.0)))
                    .on_hover_text(tip)
                    .on_disabled_hover_text(if busy {
                        "The suite is updating. It can be started when the update is done.".to_string()
                    } else {
                        format!("{} is not next to the launcher, so it cannot be started from here.", suite_ctl::exe_file(stem))
                    });
                if r.clicked() {
                    self.app_error = suite_ctl::start_app(&self.install, stem).err();
                }
            }
        });
        if let Some(e) = &self.app_error {
            ui.colored_label(theme::err(ui), e);
        }
    }

    /// One line on the Play page when an update is on offer. True when its button was pressed (open the Updates page).
    pub fn banner(&self, ui: &mut egui::Ui) -> bool {
        if self.close_pending {
            ui.colored_label(theme::warn(ui), "Updating - the launcher closes when it is done.");
        }
        let Some(v) = self.available_version() else { return false };
        let mut open = false;
        ui.horizontal(|ui| {
            ui.colored_label(theme::ok(ui), format!("Version {v} is available."));
            open = ui.small_button("See what's new").clicked();
        });
        open
    }

    /// The Updates page.
    pub fn show(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: theme::Palette, settings: &mut Settings) {
        let mut act = Act::None;
        theme::section(ui, p, "Updates");
        ui.horizontal(|ui| {
            ui.label("Installed:");
            ui.strong(match &self.installed {
                Some(v) => format!("version {v}"),
                None => format!("{} (no install record yet)", crate::version::label()),
            });
        });
        ui.add_space(4.0);
        egui::Grid::new("update_source").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Update source");
            ui.horizontal(|ui| {
                let r = ui
                    .add(egui::TextEdit::singleline(&mut settings.update_source).desired_width(280.0).hint_text(suite_ctl::DEFAULT_SOURCE))
                    .on_hover_text("host:port of the Server Manager's build host. Use localhost:25580 on the PC that publishes the builds.");
                if r.lost_focus() && settings.update_source != self.source_checked {
                    act = Act::SourceChanged;
                }
                if ui.small_button("Default").on_hover_text(format!("Back to {}", suite_ctl::DEFAULT_SOURCE)).clicked() {
                    settings.update_source = suite_ctl::DEFAULT_SOURCE.to_string();
                    act = Act::SourceChanged;
                }
            });
            ui.end_row();
        });
        ui.add_space(8.0);
        if let Some(off) = &self.off {
            ui.colored_label(theme::warn(ui), off);
            return;
        }
        let mut can_check = self.rx.is_none();
        match &self.state {
            State::Idle => {
                ui.weak(if self.checking { "Checking..." } else { "Not checked yet." });
            }
            State::UpToDate { version, restore } => {
                ui.colored_label(theme::ok(ui), format!("You have the newest version ({version})."));
                if let Some(r) = restore {
                    ui.add_space(4.0);
                    ui.weak(format!("{} program file(s) come from a server update, not from this suite.", r.changed));
                    if ui.button("Restore the suite's version").on_hover_text("Puts the suite's own copies of those files back (the version this launcher's update source serves).").clicked() {
                        act = Act::Restore;
                    }
                }
            }
            State::Available(a) => {
                describe(ui, a);
                ui.add_space(6.0);
                if theme::big_button(ui, "Update", 160.0, true, true).clicked() {
                    act = Act::Update;
                }
            }
            State::Older(a) => {
                ui.colored_label(theme::warn(ui), egui::RichText::new(format!("The host offers version {}, which is OLDER than the installed one.", a.version)).strong());
                ui.weak("This is not an update; nothing was changed. It may be an old build served by mistake. Install it only if you want to go back.");
                ui.add_space(6.0);
                if theme::big_button(ui, "Install the older version", 220.0, false, true).clicked() {
                    act = Act::Downgrade;
                }
            }
            State::Waiting(a, running) => {
                describe(ui, a);
                ui.add_space(6.0);
                if let Some(why) = suite_ctl::blocked_by(running) {
                    ui.colored_label(theme::warn(ui), why);
                }
                ui.weak("The update installs by itself as soon as they are closed.");
                if theme::big_button(ui, "Cancel", 160.0, false, true).clicked() {
                    act = Act::StopWaiting;
                }
            }
            State::Updating(a) => {
                ui.strong(format!("Updating to version {}...", a.version));
                if self.elevated_job {
                    ui.add(egui::ProgressBar::new(0.0).text("Waiting for administrator permission, then installing...").animate(true).desired_width(ui.available_width().min(520.0)));
                    ui.weak("This install is in a folder that needs administrator rights, so Windows asks once per update.");
                    can_check = false;
                } else {
                let prog = self.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let (frac, text) = match &prog {
                    Some(pr) if pr.phase == mc_update::suite_update::Phase::Downloading && pr.bytes_total > 0 => {
                        (pr.bytes_done as f32 / pr.bytes_total as f32, format!("{} of {} - {}", suite_ctl::size_text(pr.bytes_done), suite_ctl::size_text(pr.bytes_total), pr.file))
                    }
                    Some(pr) if pr.phase != mc_update::suite_update::Phase::Downloading => (1.0, "Installing...".to_string()),
                    _ => (0.0, "Starting...".to_string()),
                };
                ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).text(text).desired_width(ui.available_width().min(520.0)));
                let installing = prog.as_ref().is_some_and(|pr| pr.phase != mc_update::suite_update::Phase::Downloading);
                if ui.add_enabled(!installing, egui::Button::new("Cancel")).on_hover_text("Stops the download. It continues from here next time.").clicked() {
                    act = Act::Cancel;
                }
                can_check = false;
                }
            }
            State::Restarting => {
                ui.strong("Restarting the launcher...");
                can_check = false;
            }
            State::Done(m) => {
                ui.colored_label(theme::ok(ui), m);
            }
            State::Failed(e) => {
                ui.colored_label(theme::err(ui), e);
            }
        }
        if let Some(n) = &self.note {
            ui.weak(n);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(can_check, egui::Button::new("Check now")).on_hover_text("Asks the host and compares every file of this install with its build.").clicked() {
                act = Act::Check;
            }
            if self.checking {
                ui.weak("Checking...");
            } else if let Some(t) = self.last_check {
                ui.weak(format!("Last checked {} min ago; the launcher checks every 30 minutes while it is open.", t.elapsed().as_secs() / 60));
            }
        });
        let source = settings.update_source.clone();
        match act {
            Act::None => {}
            Act::Check => self.start_check(ctx, &source, true),
            Act::SourceChanged => {
                // (a different host: whatever was on offer from the old one is stale)
                if !matches!(self.state, State::Updating(_) | State::Waiting(..) | State::Restarting) {
                    self.state = State::Idle;
                    self.note = None;
                    self.start_check(ctx, &source, true);
                }
            }
            Act::Update => self.begin_update(ctx, &source),
            Act::Downgrade => {
                // (the user's explicit request: the older build goes through the normal update steps, marked as a downgrade)
                if let State::Older(a) = std::mem::replace(&mut self.state, State::Idle) {
                    self.state = State::Available(a);
                    self.begin_update(ctx, &source);
                }
            }
            Act::Restore => {
                // (the same suite, installed over the files a server update replaced: the engine compares the files themselves)
                if let State::UpToDate { restore: Some(a), .. } = std::mem::replace(&mut self.state, State::Idle) {
                    self.state = State::Available(*a);
                    self.begin_update(ctx, &source);
                }
            }
            Act::Cancel => self.cancel.store(true, Ordering::Relaxed),
            Act::StopWaiting => {
                if let State::Waiting(a, _) = std::mem::replace(&mut self.state, State::Idle) {
                    self.state = State::Available(a);
                }
            }
        }
    }
}

fn describe(ui: &mut egui::Ui, a: &Available) {
    ui.colored_label(theme::ok(ui), egui::RichText::new(format!("Version {} available", a.version)).strong());
    let mut line = format!("Build {}: {} file(s) to download ({})", a.commit, a.changed, suite_ctl::size_text(a.download_bytes));
    if a.removed > 0 {
        line.push_str(&format!(", {} removed", a.removed));
    }
    ui.weak(line);
    if !a.notes.trim().is_empty() {
        ui.add_space(4.0);
        ui.label("What's new:");
        egui::ScrollArea::vertical().id_salt("suite_notes").max_height(160.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.label(a.notes.trim());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::suite::testing::{manifest_for, signed};

    fn available() -> Available {
        let v = signed(&[9; 32], &manifest_for("0.7.2", &[("a", b"1")]));
        Available { version: "0.7.2".into(), commit: "abcd".into(), notes: String::new(), changed: 1, removed: 0, download_bytes: 1, verified: v, downgrade: false }
    }

    fn ui() -> SuiteUi {
        let mut u = SuiteUi::new();
        // (never touches the folder of the test binary)
        u.off = Some("test".into());
        u
    }

    #[test]
    fn the_window_cannot_be_closed_while_an_update_installs_and_closes_when_it_is_done() {
        let ctx = egui::Context::default();
        let mut u = ui();
        assert!(!u.on_close_request(), "idle: closes at once");
        u.state = State::Available(available());
        assert!(!u.on_close_request(), "an update on offer is no reason to stay");
        u.state = State::Updating(available());
        assert!(u.on_close_request(), "mid-update: the close is refused");
        assert!(u.is_busy());
        assert!(!u.tick(&ctx, "localhost:1", false), "still installing: stays open");
        u.state = State::Done("Updated".into());
        assert!(u.tick(&ctx, "localhost:1", false), "done: the close the user asked for happens now");
        assert!(!u.tick(&ctx, "localhost:1", false), "only once");
    }

    #[test]
    fn a_launcher_closing_for_its_own_replacement_is_not_held_back() {
        let mut u = ui();
        u.state = State::Restarting;
        assert!(!u.on_close_request(), "the helper waits for this launcher to exit");
    }
}
