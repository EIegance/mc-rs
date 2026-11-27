//! The setup wizard: Welcome (web: the address) -> Folder -> Installing -> Done (+ import). One program, two modes: with a package appended to the
//! exe it installs from that (offline), without one it downloads from the update host (web).

use crate::cli::{SetupArgs, DEFAULT_ADDR};
use crate::folders::{self, fmt_bytes, Location};
use crate::import_ui::ImportPanel;
use crate::install::{self, Options, Outcome, Source};
use crate::os::{Drive, Os, NAME};
use crate::payload::Payload;
use eframe::egui;
use mc_update::suite::{self, SuiteVerified};
use mc_update::suite_update::{self, Progress};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

pub type SharedOs = Arc<dyn Os + Send + Sync>;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Page {
    Welcome,
    Folder,
    Installing,
    Done,
    Failed,
}

const RED: egui::Color32 = egui::Color32::from_rgb(200, 60, 40);

pub struct SetupApp {
    os: SharedOs,
    exe: PathBuf,
    payload: Option<Payload>,
    pubkey: Option<[u8; 32]>,
    addr: String,
    page: Page,
    loading: Option<Receiver<Result<SuiteVerified, String>>>,
    loaded_addr: Option<String>,
    suite: Option<Arc<SuiteVerified>>,
    error: Option<String>,
    want_next: bool,
    drives: Vec<Drive>,
    drives_rx: Option<Receiver<Vec<Drive>>>,
    locations: Vec<Location>,
    /// Index into `locations`; `locations.len()` = the Browse... pick.
    selected: usize,
    custom: Option<PathBuf>,
    desktop: bool,
    auto_dir: Option<PathBuf>,
    prog: Arc<Mutex<(String, u64, u64)>>,
    cancel: Arc<AtomicBool>,
    worker: Option<Receiver<Result<Outcome, String>>>,
    dir: PathBuf,
    outcome: Option<Outcome>,
    run_after: bool,
    import: Option<ImportPanel>,
    /// The user agreed to install a version older than the installed one.
    older_ok: bool,
    /// The question shown on the folder page (an older version over a newer install); default answer No.
    older_question: Option<String>,
}

impl SetupApp {
    pub fn new(ctx: &egui::Context, os: SharedOs, args: SetupArgs) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let payload = Payload::find(&exe);
        let mut s = Self {
            os,
            exe,
            payload,
            pubkey: mc_update::embedded_pubkey(),
            addr: args.addr.unwrap_or_else(|| DEFAULT_ADDR.to_string()),
            page: Page::Welcome,
            loading: None,
            loaded_addr: None,
            suite: None,
            error: None,
            want_next: false,
            drives: Vec::new(),
            drives_rx: None,
            locations: Vec::new(),
            selected: 0,
            custom: None,
            desktop: args.desktop.unwrap_or(true),
            auto_dir: args.auto_dir,
            prog: Arc::new(Mutex::new((String::new(), 0, 1))),
            cancel: Arc::new(AtomicBool::new(false)),
            worker: None,
            dir: PathBuf::new(),
            outcome: None,
            run_after: true,
            import: None,
            older_ok: args.older_ok,
            older_question: None,
        };
        // (the drive list asks PowerShell: off the UI thread)
        let (tx, rx) = channel();
        let os = s.os.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(os.fixed_drives());
            c.request_repaint();
        });
        s.drives_rx = Some(rx);
        s.refresh_locations();
        if s.payload.is_some() || s.auto_dir.is_some() {
            s.start_load(ctx);
            s.want_next = s.auto_dir.is_some();
            if s.auto_dir.is_some() {
                s.page = Page::Installing;
            }
        }
        s
    }

    fn offline(&self) -> bool {
        self.payload.is_some()
    }

    fn refresh_locations(&mut self) {
        self.locations = folders::locations(self.os.as_ref(), &self.drives);
        if self.selected > self.locations.len() {
            self.selected = 0;
        }
    }

    fn start_load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let payload = self.payload.clone();
        let addr = self.addr.trim().to_string();
        let key = self.pubkey;
        let c = ctx.clone();
        self.loaded_addr = Some(addr.clone());
        self.error = None;
        std::thread::spawn(move || {
            let r = match payload {
                Some(p) => p.manifest_files().and_then(|(m, s)| suite::verify(&m, &s, key.as_ref()).map_err(|e| e.to_string())),
                None => suite_update::fetch_manifest(&addr, key.as_ref()).map_err(|e| e.to_string()),
            };
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.loading = Some(rx);
    }

    fn need(&self) -> u64 {
        self.suite.as_ref().map(|s| install::total_bytes(s)).unwrap_or(0)
    }

    fn chosen_dir(&self) -> Option<PathBuf> {
        if self.selected < self.locations.len() {
            Some(self.locations[self.selected].path.clone())
        } else {
            self.custom.clone()
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.drives_rx {
            if let Ok(d) = rx.try_recv() {
                self.drives = d;
                self.drives_rx = None;
                self.refresh_locations();
            }
        }
        if let Some(rx) = &self.loading {
            if let Ok(r) = rx.try_recv() {
                self.loading = None;
                match r {
                    Ok(v) => {
                        self.suite = Some(Arc::new(v));
                        if let Some(dir) = self.auto_dir.clone() {
                            self.begin_install(ctx, dir);
                        } else if self.want_next {
                            self.want_next = false;
                            self.page = Page::Folder;
                        }
                    }
                    Err(e) => {
                        self.want_next = false;
                        if self.auto_dir.is_some() {
                            self.fail(e);
                        } else {
                            self.error = Some(e);
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.worker {
            if let Ok(r) = rx.try_recv() {
                self.worker = None;
                match r {
                    Ok(o) => {
                        self.import = Some(ImportPanel::new(ctx, &self.drives, &self.dir));
                        self.outcome = Some(o);
                        self.page = Page::Done;
                    }
                    Err(e) => self.fail(e),
                }
            }
        }
    }

    fn fail(&mut self, e: String) {
        self.error = Some(e);
        self.page = Page::Failed;
    }

    /// Starts the install into `dir`: first asks for administrator rights when the folder needs them.
    fn begin_install(&mut self, ctx: &egui::Context, dir: PathBuf) {
        let Some(suite) = self.suite.clone() else { return };
        if self.auto_dir.is_none() {
            if let Err(e) = folders::check_folder(&dir, install::total_bytes(&suite), &self.drives) {
                self.error = Some(e);
                self.page = Page::Folder;
                return;
            }
            if !self.older_ok {
                if let Some(q) = install::older_question(&dir, &suite, self.pubkey.as_ref()) {
                    self.older_question = Some(q);
                    self.page = Page::Folder;
                    return;
                }
            }
            let mut args = vec!["--auto".to_string(), "--dir".into(), dir.to_string_lossy().into_owned(), "--desktop".into(), if self.desktop { "1" } else { "0" }.into()];
            if self.older_ok {
                args.push("--older-ok".into());
            }
            if !self.offline() {
                args.extend(["--addr".to_string(), self.addr.trim().to_string()]);
            }
            match install::ensure_elevated(self.os.as_ref(), &dir, &args) {
                Ok(true) => {
                    // the elevated copy carries on from here
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                Ok(false) => {}
                Err(e) => {
                    self.error = Some(e);
                    self.page = Page::Folder;
                    return;
                }
            }
        }
        self.error = None;
        self.page = Page::Installing;
        self.dir = dir.clone();
        self.cancel.store(false, Ordering::Relaxed);
        let (tx, rx) = channel();
        let (os, exe, key, cancel, prog, c) = (self.os.clone(), self.exe.clone(), self.pubkey, self.cancel.clone(), self.prog.clone(), ctx.clone());
        let source = match &self.payload {
            Some(p) => Source::Offline(p.clone()),
            None => Source::Web(self.addr.trim().to_string()),
        };
        let (desktop, allow_older) = (self.desktop, self.older_ok);
        std::thread::spawn(move || {
            let c2 = c.clone();
            let r = install::install(os.as_ref(), &Options { dir, desktop_shortcut: desktop, allow_older }, &suite, &source, &exe, key.as_ref(), &cancel, &mut |p: &Progress| {
                if let Ok(mut g) = prog.lock() {
                    *g = (p.file.clone(), p.bytes_done, p.bytes_total.max(1));
                }
                c2.request_repaint();
            });
            let _ = tx.send(r);
            c.request_repaint();
        });
        self.worker = Some(rx);
    }

    fn finish(&mut self, ctx: &egui::Context) {
        if self.run_after {
            let launcher = self.dir.join("mc-launcher.exe");
            // (an elevated setup hands the start to Explorer, so the game does not run as administrator)
            let started = start_launcher(self.os.as_ref(), &launcher, &self.dir);
            if let Err(e) = started {
                self.error = Some(e);
                return;
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        if self.page == Page::Installing || self.loading.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut next: Option<Page> = None;
        let mut install_now = false;
        let mut finish = false;
        let page = self.page;
        egui::Panel::bottom("buttons").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match page {
                    Page::Welcome => {
                        let offline = self.offline();
                        let ready = if offline { self.suite.is_some() } else { !self.addr.trim().is_empty() && self.loading.is_none() };
                        if ui.add_enabled(ready, egui::Button::new("Next >")).clicked() {
                            if self.suite.is_some() && (offline || self.loaded_addr.as_deref() == Some(self.addr.trim())) {
                                next = Some(Page::Folder);
                            } else {
                                self.want_next = true;
                                self.start_load(&ctx);
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Page::Folder => {
                        let dir = self.chosen_dir();
                        let ok = dir.as_ref().is_some_and(|d| folders::check_folder(d, self.need(), &self.drives).is_ok());
                        if ui.add_enabled(ok, egui::Button::new("Install")).clicked() {
                            install_now = true;
                        }
                        if ui.button("< Back").clicked() {
                            next = Some(Page::Welcome);
                        }
                        if ui.button("Cancel").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Page::Installing => {
                        if ui.button("Cancel").clicked() {
                            self.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    Page::Done => {
                        if ui.button("Finish").clicked() {
                            finish = true;
                        }
                    }
                    Page::Failed => {
                        if ui.button("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if self.auto_dir.is_none() && ui.button("< Back").clicked() {
                            next = Some(Page::Folder);
                        }
                    }
                });
            });
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match page {
                Page::Welcome => self.welcome(ui),
                Page::Folder => self.folder(ui),
                Page::Installing => self.installing(ui),
                Page::Done => self.done(ui),
                Page::Failed => {
                    ui.heading("The installation did not finish");
                    ui.colored_label(RED, self.error.clone().unwrap_or_default());
                    ui.label("Nothing was changed outside the install folder; you can run the setup again.");
                }
            });
        });
        if let Some(p) = next {
            self.error = None;
            self.page = p;
        }
        if install_now {
            if let Some(dir) = self.chosen_dir() {
                self.begin_install(&ctx, dir);
            }
        }
        if finish {
            self.finish(&ctx);
        }
    }
}

impl SetupApp {
    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.heading(format!("{NAME} Setup"));
        ui.add_space(6.0);
        if self.offline() {
            ui.label("This setup contains the whole game: the launcher, the game, the dedicated server, the Server Manager and World Studio, with the Minecraft files they need.");
            ui.add_space(6.0);
            match (&self.suite, &self.error) {
                (Some(s), _) => {
                    ui.label(format!("Version {} - {} in {} files.", s.manifest.version, fmt_bytes(install::total_bytes(s)), s.manifest.files.len()));
                    if !s.manifest.notes.trim().is_empty() {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("What's new").strong());
                        ui.label(s.manifest.notes.trim());
                    }
                }
                (None, Some(e)) => {
                    ui.colored_label(RED, format!("This setup file is damaged or not signed by the owner's key: {e}"));
                }
                (None, None) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking the package...");
                    });
                }
            }
        } else {
            ui.label("This setup downloads the whole game from the update host: the launcher, the game, the dedicated server, the Server Manager and World Studio.");
            ui.add_space(8.0);
            ui.label("Update host (address:port):");
            let r = ui.add(egui::TextEdit::singleline(&mut self.addr).desired_width(320.0).hint_text(DEFAULT_ADDR));
            if r.changed() {
                self.suite = None;
                self.error = None;
            }
            ui.add_space(6.0);
            if self.loading.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Contacting the host...");
                });
            }
            if let Some(e) = &self.error {
                ui.colored_label(RED, e);
            }
        }
        ui.add_space(10.0);
        ui.label("Next you choose where to install it. Your worlds and settings live in a data folder inside the install folder; updates never touch it.");
    }

    fn folder(&mut self, ui: &mut egui::Ui) {
        ui.heading("Where should it be installed?");
        if let Some(s) = &self.suite {
            ui.label(format!("Needs about {} (version {}).", fmt_bytes(install::total_bytes(s)), s.manifest.version));
        }
        ui.add_space(4.0);
        for (i, l) in self.locations.iter().enumerate() {
            let free = l.free.map(|f| format!("  [{} free]", fmt_bytes(f))).unwrap_or_default();
            ui.radio_value(&mut self.selected, i, format!("{}{}", l.label, free));
            ui.label(egui::RichText::new(format!("      {}", l.path.display())).weak());
        }
        let custom_idx = self.locations.len();
        if let Some(c) = self.custom.clone() {
            ui.radio_value(&mut self.selected, custom_idx, "Another folder");
            ui.label(egui::RichText::new(format!("      {}", c.display())).weak());
        }
        if self.drives_rx.is_some() {
            ui.label(egui::RichText::new("Looking for the other drives...").weak());
        }
        if ui.button("Browse...").clicked() {
            if let Some(p) = rfd::FileDialog::new().set_title("Pick the folder to install into").pick_folder() {
                self.custom = Some(folders::browse_target(&p));
                self.selected = custom_idx;
            }
        }
        ui.add_space(6.0);
        ui.checkbox(&mut self.desktop, "Put a shortcut on the desktop");
        ui.label(egui::RichText::new("The Start menu gets Minecraft 1.6.4 RS, Server Manager, World Studio and Uninstall.").weak());
        if let Some(dir) = self.chosen_dir() {
            if let Err(e) = folders::check_folder(&dir, self.need(), &self.drives) {
                ui.add_space(4.0);
                ui.colored_label(RED, e);
            } else if install::scope_for(self.os.as_ref(), &dir) == crate::os::Scope::Machine && !self.os.is_elevated() {
                ui.add_space(4.0);
                ui.label("Windows will ask for administrator rights when you press Install.");
            }
        }
        if let Some(q) = self.older_question.clone() {
            ui.add_space(6.0);
            ui.colored_label(RED, q);
            ui.horizontal(|ui| {
                if ui.button("No, keep the installed version").clicked() {
                    self.older_question = None;
                }
                if ui.button("Install it anyway").clicked() {
                    self.older_ok = true;
                    self.older_question = None;
                    if let Some(dir) = self.chosen_dir() {
                        let ctx = ui.ctx().clone();
                        self.begin_install(&ctx, dir);
                    }
                }
            });
        }
        if let Some(e) = &self.error {
            ui.colored_label(RED, e);
        }
    }

    fn installing(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.suite.is_none() { "Contacting the update host..." } else { "Installing..." });
        let (file, done, total) = self.prog.lock().map(|g| g.clone()).unwrap_or_default();
        if self.suite.is_some() {
            ui.add_space(8.0);
            ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).show_percentage());
            ui.label(format!("{} of {}", fmt_bytes(done), fmt_bytes(total)));
            ui.label(egui::RichText::new(file).weak());
        } else {
            ui.spinner();
        }
        ui.add_space(6.0);
        ui.label(format!("Into {}", self.dir.display()));
    }

    fn done(&mut self, ui: &mut egui::Ui) {
        ui.heading(format!("{NAME} is installed"));
        if let Some(o) = &self.outcome {
            ui.label(format!("Version {} in {} ({} files installed).", o.info.version, self.dir.display(), o.report.installed));
            for w in &o.warnings {
                ui.colored_label(RED, w);
            }
        }
        ui.add_space(4.0);
        ui.checkbox(&mut self.run_after, "Start Minecraft 1.6.4 RS now");
        if let Some(e) = &self.error {
            ui.colored_label(RED, e);
        }
        ui.add_space(8.0);
        ui.separator();
        if let Some(panel) = &mut self.import {
            panel.ui(ui);
        }
    }
}

/// Starts the launcher after setup. An elevated setup hands the start to Explorer (so the game does not run as administrator) by the absolute path of
/// the Windows folder's `explorer.exe`: a bare name would find an `explorer.exe` next to the setup in Downloads first and run it elevated (audit 2026-11-27, #2).
fn start_launcher(os: &dyn Os, launcher: &std::path::Path, dir: &std::path::Path) -> Result<(), String> {
    if os.is_elevated() {
        os.start(&mc_update::sysutil::windows_tool("explorer.exe"), &[launcher.to_string_lossy().into_owned()], dir)
    } else {
        os.start(launcher, &[], dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::FakeOs;

    #[test]
    fn an_elevated_finish_starts_explorer_by_its_absolute_path() {
        let t = tempfile::tempdir().unwrap();
        let mut os = FakeOs::new(t.path());
        os.elevated = true;
        let launcher = t.path().join("mc-launcher.exe");
        start_launcher(&os, &launcher, t.path()).unwrap();
        let log = os.logged();
        let explorer = mc_update::sysutil::windows_tool("explorer.exe");
        assert_eq!(log, vec![format!("start {} {}", explorer.display(), launcher.display())]);
        assert!(!log[0].starts_with("start explorer.exe"));
    }

    #[test]
    fn a_normal_finish_starts_the_launcher_itself() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let launcher = t.path().join("mc-launcher.exe");
        start_launcher(&os, &launcher, t.path()).unwrap();
        assert_eq!(os.logged(), vec![format!("start {} ", launcher.display())]);
    }
}
