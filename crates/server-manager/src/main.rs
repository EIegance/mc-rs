//! mc-server-manager: a small Windows program to run and look after servers of the 1.6.4 remake (`mc_serve`).
//!
//! Server profiles live in the program's own folder (`servers/<name>/`, each a full 1.6.4-style server folder). Per profile: start /
//! stop / restart with a live console and a command line, the `server.properties` editor, players (online, operators, white list,
//! bans), worlds (backup to a zip, restore, delete), files, and the built-in extensions. An existing 1.6.4 server folder is imported
//! with "Import server folder". See docs/HOSTING.md, "Server manager".

#![windows_subsystem = "windows"]

mod art_audio;
mod art_data;
mod build_host;
mod builds;
mod client_update;
mod console;
mod ext_groups;
mod ext_pages;
mod firewall;
mod launch;
#[cfg(test)]
mod live_tests;
mod layout;
mod lists;
mod log_view;
mod profiles;
mod prop_tree;
mod props;
mod ui_art;
mod ui_builds;
mod ui_content;
mod ui_ext;
mod ui_misc;
mod ui_props;
mod view;
mod worlds;

use console::{Console, Level, ServerProcess};
use eframe::egui::{self, Color32, RichText};
use layout::Layout;
use profiles::ImportReport;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use ui_misc::{Action, Confirm};
use view::ProfileView;

const OK: Color32 = Color32::from_rgb(110, 200, 110);
const WARN: Color32 = Color32::from_rgb(230, 180, 60);
const ERR: Color32 = Color32::LIGHT_RED;

fn main() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Minecraft 1.6.4 Remake - Server Manager")
        .with_inner_size([1040.0, 680.0])
        .with_min_inner_size([640.0, 400.0]);
    // (screenshots: MC_MANAGER_SIZE=1040x1400 makes a taller window)
    let viewport = match std::env::var("MC_MANAGER_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]))) {
        Some(size) => viewport.with_inner_size(size),
        None => viewport,
    };
    #[cfg(mcrs_window_icon)]
    let viewport = viewport.with_icon(egui::IconData { rgba: WINDOW_ICON_RGBA.to_vec(), width: 256, height: 256 });
    // (a test window: MC_NO_FOCUS=1, as bgproc.py sets it, opens the window without taking the focus)
    let viewport = if std::env::var_os("MC_NO_FOCUS").is_some() { viewport.with_active(false) } else { viewport };
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("mc-server-manager", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

/// The window icon: the build's own art when the build had the icon directory (build-support/icon.rs), 256x256 RGBA8.
#[cfg(mcrs_window_icon)]
const WINDOW_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window-icon.rgba"));

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Console,
    Properties,
    Players,
    Worlds,
    Content,
    Files,
    Extensions,
}

impl Tab {
    const ALL: [(Tab, &'static str); 7] = [
        (Tab::Console, "Console"),
        (Tab::Properties, "Properties"),
        (Tab::Players, "Players"),
        (Tab::Worlds, "Worlds"),
        (Tab::Content, "Content"),
        (Tab::Files, "Files"),
        (Tab::Extensions, "Extensions"),
    ];
}

/// The result of a background job.
enum Outcome {
    Import(Result<ImportReport, String>),
    Done { select: Option<String>, result: Result<String, String> },
}

struct Task {
    label: String,
    /// The profile whose world folder the task works on (restore, upgrade, backup, copy): its server must not start meanwhile.
    profile: Option<String>,
    rx: Receiver<Outcome>,
}

/// New server / import dialog state.
#[derive(Default)]
struct NewServer {
    open: bool,
    name: String,
}

struct App {
    layout: Layout,
    profiles: Vec<String>,
    selected: Option<String>,
    view: Option<ProfileView>,
    tab: Tab,
    procs: HashMap<String, ServerProcess>,
    /// The consoles of servers that have stopped (their last output stays readable).
    finished: HashMap<String, Arc<Mutex<Console>>>,
    /// Profiles to start again when their stop completes.
    restart: Vec<String>,
    ports: HashMap<String, u16>,
    tasks: Vec<Task>,
    message: Option<(bool, String)>,
    report: Option<ImportReport>,
    confirm: Option<Confirm>,
    new_server: NewServer,
    input: String,
    history: Vec<String>,
    history_pos: Option<usize>,
    closing: bool,
    /// Windows Firewall rule of mc_serve.exe: status line, "Allow..." dialog.
    firewall: firewall::Firewall,
    /// INST-2: the Builds page (published suite builds and the HTTP host that serves them); `show_builds` swaps it for the server pages.
    builds: ui_builds::BuildsState,
    show_builds: bool,
    /// LOG-TIMES: the console's time column (hidden by default), remembered in `console-view.json`.
    log_view: log_view::LogView,
    /// MC_MANAGER_SHOT=file.png: save a screenshot of the window after a moment and close (for checking the layout).
    shot: Option<(PathBuf, u32)>,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let layout = Layout::discover();
        let _ = std::fs::create_dir_all(&layout.servers_dir);
        let profiles = profiles::list(&layout.servers_dir);
        let mut firewall = firewall::Firewall::new(layout.mc_serve.clone(), &layout.app_dir);
        firewall.begin_check();
        let builds = ui_builds::BuildsState::new(&layout.app_dir);
        let log_view = log_view::LogView::load(&layout.app_dir);
        let mut app = Self {
            firewall,
            builds,
            log_view,
            show_builds: std::env::var("MC_MANAGER_TAB").is_ok_and(|t| t.eq_ignore_ascii_case("builds")),
            layout,
            profiles,
            selected: None,
            view: None,
            tab: Tab::Console,
            procs: HashMap::new(),
            finished: HashMap::new(),
            restart: Vec::new(),
            ports: HashMap::new(),
            tasks: Vec::new(),
            message: None,
            report: None,
            confirm: None,
            new_server: NewServer::default(),
            input: String::new(),
            history: Vec::new(),
            history_pos: None,
            closing: false,
            shot: std::env::var_os("MC_MANAGER_SHOT").map(|p| (PathBuf::from(p), 0)),
        };
        if let Some(first) = app.profiles.first().cloned() {
            app.select(&first);
        }
        // (for screenshots and live checks: MC_MANAGER_TAB=Properties opens that tab, MC_MANAGER_AUTOSTART=1 starts the first server)
        if let Ok(t) = std::env::var("MC_MANAGER_TAB") {
            if let Some((tab, _)) = Tab::ALL.iter().find(|(_, l)| l.eq_ignore_ascii_case(&t)) {
                app.tab = *tab;
            }
        }
        // MC_MANAGER_EXT=enchanting-rework.properties opens that Extensions page; MC_MANAGER_HOVER=<key> shows that key's tooltip (screenshots)
        if let (Ok(f), Some(v)) = (std::env::var("MC_MANAGER_EXT"), app.view.as_mut()) {
            v.ext_selected = f;
        }
        // MC_MANAGER_UPLOADS=1 (or a player name): the Players tab opens on its Uploads page (screenshots)
        if let (Ok(who), Some(v)) = (std::env::var("MC_MANAGER_UPLOADS"), app.view.as_mut()) {
            v.uploads_page = true;
            if who != "1" {
                v.art.select(&who);
            }
        }
        if std::env::var_os("MC_MANAGER_AUTOSTART").is_some() {
            if let Some(n) = app.selected.clone() {
                app.start(ctx, &n);
            }
        }
        app
    }

    fn note(&mut self, ok: bool, text: impl Into<String>) {
        self.message = Some((ok, text.into()));
    }

    fn select(&mut self, name: &str) {
        self.selected = Some(name.to_string());
        self.view = Some(ProfileView::load(&self.layout, name));
        self.history_pos = None;
    }

    fn refresh_profiles(&mut self) {
        self.profiles = profiles::list(&self.layout.servers_dir);
        if self.selected.as_ref().is_some_and(|s| !self.profiles.contains(s)) {
            self.selected = None;
            self.view = None;
        }
        if self.selected.is_none() {
            if let Some(first) = self.profiles.first().cloned() {
                self.select(&first);
            }
        }
    }

    fn is_running(&mut self, name: &str) -> bool {
        self.procs.get_mut(name).is_some_and(|p| p.is_running())
    }

    fn console_of(&self, name: &str) -> Option<Arc<Mutex<Console>>> {
        self.procs.get(name).map(|p| Arc::clone(&p.console)).or_else(|| self.finished.get(name).cloned())
    }

    /// True while a task works on the world folders of the profile `name` (a server started meanwhile would open a half-written world).
    fn world_busy(&self, name: &str) -> bool {
        world_task_running(self.tasks.iter().map(|t| t.profile.as_deref()), name)
    }

    fn start(&mut self, ctx: &egui::Context, name: &str) {
        if self.procs.contains_key(name) || self.closing {
            return;
        }
        if self.world_busy(name) {
            self.note(false, "Wait for the running world task (restore, upgrade, backup or copy) to finish, then start the server.");
            return;
        }
        let dir = self.layout.profile_dir(name);
        if !dir.is_dir() {
            self.note(false, format!("The profile folder {} is gone.", dir.display()));
            return;
        }
        let port = view::port_of(&dir);
        if let Some((other, _)) = self.ports.iter().find(|(o, p)| **p == port && self.procs.contains_key(*o)) {
            self.note(false, format!("Port {port} is used by the running server '{other}': change server-port on the Properties tab."));
            return;
        }
        let settings = match &self.view {
            Some(v) if v.name == name => v.settings.clone(),
            _ => profiles::ProfileSettings::load(&dir),
        };
        // the firewall dialog (first start, or after an update changed mc_serve.exe) when other computers are meant to join
        self.firewall.on_server_start(firewall::listens_beyond_loopback(&settings.host));
        let ctx2 = ctx.clone();
        let result = launch::server_command(&self.layout, &dir, &settings).and_then(|cmd| ServerProcess::spawn(cmd, move || ctx2.request_repaint()));
        match result {
            Ok(p) => {
                p.console.lock().unwrap().push(&format!("--- starting {name} (mc_serve, port {port}, listening on {}) ---", if settings.host.is_empty() { "127.0.0.1" } else { &settings.host }), Some(Level::System));
                self.finished.remove(name);
                self.ports.insert(name.to_string(), port);
                self.procs.insert(name.to_string(), p);
                self.note(true, format!("Started {name}."));
            }
            Err(e) => self.note(false, e),
        }
    }

    fn stop(&mut self, name: &str) {
        if let Some(p) = self.procs.get_mut(name) {
            p.request_stop();
        }
    }

    /// Notices processes that ended, applies stop timeouts and pending restarts.
    fn poll_processes(&mut self, ctx: &egui::Context) {
        let names: Vec<String> = self.procs.keys().cloned().collect();
        let mut ended = Vec::new();
        for n in names {
            let p = self.procs.get_mut(&n).unwrap();
            p.check_stop_timeout();
            if !p.is_running() {
                ended.push(n);
            }
        }
        for n in ended {
            if let Some(mut p) = self.procs.remove(&n) {
                let code = p.exit_text().unwrap_or_default();
                let clean = p.stopping_since.is_some();
                p.console.lock().unwrap().push(&format!("--- server stopped ({code}) ---"), Some(Level::System));
                self.finished.insert(n.clone(), Arc::clone(&p.console));
                self.ports.remove(&n);
                if clean {
                    self.note(true, format!("{n} stopped."));
                } else {
                    self.note(false, format!("{n} ended by itself ({code}): see the console."));
                }
            }
            if let Some(pos) = self.restart.iter().position(|r| *r == n) {
                self.restart.remove(pos);
                // (the window is being closed: a pending restart must not bring the server back)
                if !self.closing {
                    self.start(ctx, &n);
                }
            }
        }
        if self.closing && self.procs.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn poll_tasks(&mut self) {
        let mut done = Vec::new();
        self.tasks.retain(|t| match t.rx.try_recv() {
            Ok(o) => {
                done.push(o);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for o in done {
            match o {
                Outcome::Import(Ok(report)) => {
                    self.refresh_profiles();
                    self.select(&report.profile.clone());
                    self.note(true, format!("Imported as '{}'.", report.profile));
                    self.report = Some(report);
                }
                Outcome::Import(Err(e)) => self.note(false, format!("Import failed: {e}")),
                Outcome::Done { select, result } => {
                    self.refresh_profiles();
                    if let Some(s) = select {
                        self.select(&s);
                    }
                    if let Some(v) = self.view.as_mut() {
                        v.reload_worlds();
                        v.reload_files();
                    }
                    match result {
                        Ok(m) => self.note(true, m),
                        Err(e) => self.note(false, e),
                    }
                }
            }
        }
    }

    fn spawn_task(&mut self, ctx: &egui::Context, label: impl Into<String>, f: impl FnOnce() -> Outcome + Send + 'static) {
        self.spawn_task_for(ctx, None, label, f);
    }

    /// [`Self::spawn_task`] for work on the world folders of the profile `profile`: its Start button waits for the task.
    fn spawn_task_for(&mut self, ctx: &egui::Context, profile: Option<String>, label: impl Into<String>, f: impl FnOnce() -> Outcome + Send + 'static) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
        self.tasks.push(Task { label: label.into(), profile, rx });
    }

    fn import_server_dialog(&mut self, ctx: &egui::Context) {
        let Some(dir) = rfd::FileDialog::new().set_title("Pick a 1.6.4 server folder (the one with server.properties)").pick_folder() else { return };
        let servers = self.layout.servers_dir.clone();
        self.spawn_task(ctx, format!("Importing {}", dir.display()), move || Outcome::Import(profiles::import_server(&servers, &dir, None)));
    }

    fn import_world_dialog(&mut self, ctx: &egui::Context) {
        let Some(dir) = rfd::FileDialog::new().set_title("Pick a world folder (the one with level.dat)").pick_folder() else { return };
        let servers = self.layout.servers_dir.clone();
        self.spawn_task(ctx, format!("Importing {}", dir.display()), move || Outcome::Import(profiles::import_world(&servers, &dir, None)));
    }

    fn do_action(&mut self, ctx: &egui::Context, action: Action) {
        let Some(name) = self.selected.clone() else { return };
        match action {
            Action::Send(cmd) => {
                if let Some(p) = self.procs.get(&name) {
                    p.send(&cmd);
                } else {
                    self.note(false, "The server is not running.");
                }
            }
            Action::Ask(c) => self.confirm = Some(c),
            Action::OpenProperties => self.tab = Tab::Properties,
            Action::OpenWorldStudio => match launch::studio_command(&self.layout, &self.layout.profile_dir(&name)) {
                Ok(mut cmd) => {
                    if let Err(e) = cmd.spawn() {
                        self.note(false, format!("Could not start World Studio: {e}"));
                    }
                }
                Err(e) => self.note(false, e),
            },
            Action::ArtScan(world) => {
                if self.procs.contains_key(&name) {
                    self.note(false, "The server is running: send it art scan instead.");
                    return;
                }
                match launch::art_scan_command(&self.layout, &self.layout.profile_dir(&name), &world) {
                    Err(e) => self.note(false, e),
                    Ok(mut cmd) => self.spawn_task(ctx, format!("Scanning {world}"), move || {
                        let result = match cmd.output() {
                            Err(e) => Err(format!("Could not run mc_serve: {e}")),
                            Ok(o) if o.status.success() => {
                                let out = String::from_utf8_lossy(&o.stdout);
                                Ok(out.lines().rev().find(|l| l.contains("[art] scan done")).map_or("Scan done.".to_string(), |l| l.replace("[art] ", "")))
                            }
                            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("The scan failed.").to_string()),
                        };
                        Outcome::Done { select: None, result }
                    }),
                }
            }
            Action::Explorer(path) => {
                let _ = std::fs::create_dir_all(&path);
                if let Err(e) = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(&path).spawn() {
                    self.note(false, format!("Could not open {}: {e}", path.display()));
                }
            }
            Action::DuplicateWorld(world) => {
                let dir = self.layout.profile_dir(&name);
                let new_name = profiles::unique_name(&dir, &format!("{world} copy"));
                self.spawn_task_for(ctx, Some(name.clone()), format!("Copying {world}"), move || Outcome::Done {
                    select: None,
                    result: worlds::duplicate(&dir, &world, &new_name).map(|_| format!("Copied to '{new_name}'.")),
                });
            }
            Action::BackupWorld(world) => {
                let (dir, backups) = (self.layout.profile_dir(&name), self.layout.backups_dir.join(&name));
                let sender = self.procs.get(&name).map(|p| (p.sender(), Arc::clone(&p.console)));
                self.spawn_task_for(ctx, Some(name.clone()), format!("Backing up {world}"), move || {
                    // a running server writes its world: save everything, stop saving, copy, switch saving on again
                    if let Some((s, console)) = &sender {
                        let before = console.lock().unwrap().saves_done;
                        s.send("save-off");
                        s.send("save-all");
                        // the server prints a line when the save has written the world (a big world takes longer than any fixed pause)
                        console::wait_saved(console, before, std::time::Duration::from_secs(120));
                    }
                    let r = worlds::backup(&dir, &world, &backups, &worlds::now_stamp());
                    if let Some((s, _)) = &sender {
                        s.send("save-on");
                    }
                    Outcome::Done { select: None, result: r.map(|p| format!("Backup written: {}", p.display())) }
                });
            }
        }
    }

    fn do_confirmed(&mut self, ctx: &egui::Context, c: Confirm) {
        let Some(name) = self.selected.clone() else { return };
        let dir = self.layout.profile_dir(&name);
        match c {
            Confirm::DeleteProfile(n) => {
                if self.procs.contains_key(&n) {
                    self.note(false, "Stop the server first.");
                    return;
                }
                let r = profiles::delete(&self.layout.servers_dir, &n);
                self.finished.remove(&n);
                self.refresh_profiles();
                match r {
                    Ok(()) => self.note(true, format!("Deleted '{n}' (its backups stay in {}).", self.layout.backups_dir.join(&n).display())),
                    Err(e) => self.note(false, e),
                }
            }
            Confirm::DeleteWorld(w) => {
                // (the confirm window stays open while the header's Start can be pressed: check again here)
                if self.procs.contains_key(&name) || self.world_busy(&name) {
                    self.note(false, "Stop the server first (and wait for any world task to finish).");
                    return;
                }
                let r = worlds::delete(&dir, &w);
                if let Some(v) = self.view.as_mut() {
                    v.reload_worlds();
                    v.reload_files();
                }
                match r {
                    Ok(()) => self.note(true, format!("Deleted the world folder '{w}'.")),
                    Err(e) => self.note(false, e),
                }
            }
            Confirm::DeleteBackup(p) => {
                let r = std::fs::remove_file(&p);
                if let Some(v) = self.view.as_mut() {
                    v.reload_worlds();
                }
                match r {
                    Ok(()) => self.note(true, "Backup deleted."),
                    Err(e) => self.note(false, format!("{}: {e}", p.display())),
                }
            }
            Confirm::UpgradeWorld(w) => {
                if self.procs.contains_key(&name) || self.world_busy(&name) {
                    self.note(false, "Stop the server first.");
                    return;
                }
                let preset = self.view.as_ref().and_then(|v| v.props.get("worldgen-preset").map(String::from)).unwrap_or_default();
                match launch::upgrade_command(&self.layout, &dir, &w, &preset) {
                    Err(e) => self.note(false, e),
                    Ok(mut cmd) => {
                        // the backup lands next to the world folder (`<world>-before-deep-<time>.zip`)
                        self.spawn_task_for(ctx, Some(name.clone()), format!("Upgrading {w}"), move || {
                            let result = match cmd.output() {
                                Err(e) => Err(format!("Could not run mc_serve: {e}")),
                                Ok(o) if o.status.success() => {
                                    let out = String::from_utf8_lossy(&o.stdout);
                                    Ok(out.lines().rev().find(|l| l.starts_with("Upgraded")).unwrap_or("Upgraded.").to_string())
                                }
                                Ok(o) => Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("The upgrade failed.").to_string()),
                            };
                            Outcome::Done { select: None, result }
                        });
                    }
                }
            }
            Confirm::Restore(p) => {
                if self.procs.contains_key(&name) || self.world_busy(&name) {
                    self.note(false, "Stop the server first (and wait for any world task to finish).");
                    return;
                }
                let stamp = worlds::now_stamp();
                self.spawn_task_for(ctx, Some(name.clone()), "Restoring", move || Outcome::Done {
                    select: None,
                    result: worlds::restore(&dir, &p, &stamp).map(|w| format!("Restored the world '{w}'.")),
                });
            }
        }
    }

    fn confirm_text(&self, c: &Confirm) -> String {
        match c {
            Confirm::DeleteProfile(n) => format!("Delete the server profile '{n}' with its world, settings and logs? Backups in the backups folder stay. This cannot be undone."),
            Confirm::DeleteWorld(w) => format!("Delete the world folder '{w}' for good? Make a backup first if you may want it back."),
            Confirm::DeleteBackup(p) => format!("Delete the backup {}?", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            Confirm::UpgradeWorld(w) => format!("Upgrade the world '{w}' to the deep & tall range (y -128 to 512)? This cannot be undone: the world gets a deeper floor and a taller sky, and the extra rows exist only in this game, not in the original. A backup of the whole world folder is made first (a .zip next to it); keep it if you may want the old world back. Existing chunks keep their blocks."),
            Confirm::Restore(p) => format!("Restore {}? A world folder with the same name is kept as <name>.before-restore-<time>.", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
        }
    }

    // ---------------------------------------------------------------------------------------------- panels

    fn profile_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(4.0);
        ui.heading("Servers");
        ui.separator();
        let mut pick = None;
        let names = self.profiles.clone();
        for n in &names {
            let (dot, color) = match self.procs.get_mut(n) {
                Some(p) if p.stopping_since.is_some() => ("stopping", WARN),
                Some(p) if p.console.lock().unwrap().ready => ("running", OK),
                Some(_) => ("starting", WARN),
                None => ("", Color32::GRAY),
            };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, color);
                if ui.selectable_label(self.selected.as_deref() == Some(n.as_str()), n).on_hover_text(dot).clicked() {
                    pick = Some(n.clone());
                }
            });
        }
        if let Some(n) = pick {
            self.select(&n);
            self.show_builds = false;
        }
        if names.is_empty() {
            ui.weak("No servers yet.");
        }
        ui.separator();
        if ui.button("New server...").clicked() {
            self.new_server = NewServer { open: true, name: String::new() };
        }
        if ui.button("Import server folder...").on_hover_text("Copies a whole 1.6.4 server folder (properties, lists, world with DIM-1 / DIM1) into a new profile.").clicked() {
            self.import_server_dialog(ctx);
        }
        if ui.button("Import world folder...").on_hover_text("Makes a new profile around a world folder (a save with level.dat).").clicked() {
            self.import_world_dialog(ctx);
        }
        ui.separator();
        if ui.selectable_label(self.show_builds, "Builds...").on_hover_text("Publish a build of the whole game and host it for the launcher on any PC.").clicked() {
            self.show_builds = !self.show_builds;
        }
        ui.separator();
        ui.weak(format!("Folder: {}", self.layout.app_dir.display()));
        match &self.layout.mc_serve {
            Some(p) => ui.weak(format!("Server program: {}", p.display())),
            None => ui.colored_label(ERR, "mc_serve was not found next to the manager."),
        };
    }

    fn header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, name: &str) {
        let (running, ready, stopping) = match self.procs.get_mut(name) {
            Some(p) => (p.is_running(), p.console.lock().unwrap().ready, p.stopping_since.is_some()),
            None => (false, false, false),
        };
        ui.horizontal(|ui| {
            ui.heading(name);
            let (text, color) = if stopping {
                ("stopping...", WARN)
            } else if running && ready {
                ("running", OK)
            } else if running {
                ("starting...", WARN)
            } else {
                ("stopped", Color32::GRAY)
            };
            ui.label(RichText::new(text).color(color));
            ui.separator();
            if ui.add_enabled(!running && !self.world_busy(name), egui::Button::new("Start")).on_disabled_hover_text("A world task (restore, upgrade, backup or copy) is running.").clicked() {
                self.start(ctx, name);
            }
            if ui.add_enabled(running && !stopping, egui::Button::new("Stop")).on_hover_text("Sends stop: the server saves, then exits.").clicked() {
                self.stop(name);
            }
            if ui.add_enabled(running && !stopping, egui::Button::new("Restart")).clicked() {
                self.restart.push(name.to_string());
                self.stop(name);
            }
            if ui.add_enabled(running, egui::Button::new("Kill")).on_hover_text("Ends the process at once, without saving.").clicked() {
                if let Some(p) = self.procs.get_mut(name) {
                    p.kill();
                }
            }
            ui.separator();
            if ui.button("Delete server...").clicked() {
                self.confirm = Some(Confirm::DeleteProfile(name.to_string()));
            }
        });
        if let Some(v) = &self.view {
            if v.props_dirty() {
                ui.colored_label(WARN, "server.properties has unsaved changes (the server reads the saved file at its start).");
            }
            let n = v.ext_dirty();
            if n > 0 {
                ui.colored_label(WARN, format!("{n} extension file(s) have unsaved changes (Extensions tab)."));
            }
        }
    }

    /// "Firewall: allowed / not allowed - Allow..." (Windows only).
    fn firewall_line(&mut self, ui: &mut egui::Ui, name: &str) {
        use firewall::{Status, Verdict};
        if self.firewall.status == Status::Unsupported {
            return;
        }
        let host = self.view.as_ref().filter(|v| v.name == name).map(|v| v.settings.host.clone()).unwrap_or_else(|| profiles::ProfileSettings::load(&self.layout.profile_dir(name)).host);
        egui::Panel::top("firewall-line").show(ui, |ui| {
            ui.horizontal(|ui| {
                let allow_button = |ui: &mut egui::Ui, fw: &mut firewall::Firewall| {
                    if ui.add_enabled(!fw.busy, egui::Button::new("Allow...").small()).on_hover_text("Adds a Windows Firewall rule for mc_serve.exe (asks for administrator rights).").clicked() {
                        fw.dialog = true;
                    }
                };
                ui.weak("Firewall:");
                match self.firewall.status.clone() {
                    Status::Unsupported => {}
                    Status::Checking => {
                        ui.spinner();
                        ui.weak("checking ...");
                    }
                    Status::Failed(e) => {
                        ui.colored_label(WARN, "could not be checked");
                        ui.weak(e);
                    }
                    Status::Known(Verdict::Allowed) => {
                        ui.colored_label(OK, "allowed");
                    }
                    Status::Known(v) if !firewall::listens_beyond_loopback(&host) => {
                        ui.weak(format!("{} (this server listens on this computer only)", if v == Verdict::Blocked { "blocked" } else { "not allowed" }));
                    }
                    Status::Known(v) => {
                        ui.colored_label(WARN, if v == Verdict::Blocked { "blocked by a rule - other players cannot join" } else { "not allowed - other players cannot join" });
                        allow_button(ui, &mut self.firewall);
                    }
                }
                if self.firewall.busy {
                    ui.spinner();
                }
                if let Some((ok, m)) = &self.firewall.message {
                    ui.colored_label(if *ok { OK } else { ERR }, m);
                }
            });
            ui.add_space(2.0);
        });
    }

    /// The firewall question: our own dialog, then the UAC prompt of the elevated netsh call.
    fn firewall_dialog(&mut self, ctx: &egui::Context) {
        if !self.firewall.dialog {
            return;
        }
        let blocked = self.firewall.reason == Some(firewall::Reason::Blocked) || self.firewall.status == firewall::Status::Known(firewall::Verdict::Blocked);
        let exe = self.firewall.exe_text().unwrap_or_default();
        let (mut allow, mut later) = (false, false);
        egui::Window::new("Windows Firewall").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label("Allow the MC-RS server through Windows Firewall so other players can join?");
            ui.add_space(4.0);
            if blocked {
                ui.colored_label(WARN, "A Windows Firewall rule currently blocks this program. Allow replaces it with an allow rule.");
            }
            ui.weak(exe);
            ui.add_space(4.0);
            ui.weak("Windows asks for administrator rights once. Only this program is allowed, on private and public networks.");
            if let Some((false, m)) = &self.firewall.message {
                ui.colored_label(ERR, m);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.firewall.busy, egui::Button::new("Allow (needs admin)")).clicked() {
                    allow = true;
                }
                if ui.add_enabled(!self.firewall.busy, egui::Button::new("Not now")).clicked() {
                    later = true;
                }
                if self.firewall.busy {
                    ui.spinner();
                }
            });
        });
        if allow {
            self.firewall.allow();
        } else if later {
            self.firewall.decline();
        }
    }

    fn console_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let console = self.console_of(name);
        let running = self.procs.contains_key(name);
        let mut send: Option<String> = None;
        // SRV-UPDATE: what this server offers to clients that are too old for it, and its switch
        if let Some(v) = self.view.as_mut() {
            egui::Panel::top("client-update-card").show(ui, |ui| {
                ui_misc::client_update_card(ui, v);
                ui.add_space(2.0);
            });
        }
        self.firewall_line(ui, name);
        egui::Panel::bottom("console-input").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.input)
                        .hint_text(if running { "Command: say hello, op Name, save-all, list, stop ..." } else { "Start the server to type commands" })
                        .desired_width(ui.available_width() - 70.0)
                        .interactive(running),
                );
                if r.has_focus() {
                    let (up, down) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
                    if up && !self.history.is_empty() {
                        let pos = self.history_pos.map_or(self.history.len() - 1, |p| p.saturating_sub(1));
                        self.history_pos = Some(pos);
                        self.input = self.history[pos].clone();
                    } else if down {
                        match self.history_pos {
                            Some(p) if p + 1 < self.history.len() => {
                                self.history_pos = Some(p + 1);
                                self.input = self.history[p + 1].clone();
                            }
                            _ => {
                                self.history_pos = None;
                                self.input.clear();
                            }
                        }
                    }
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(running, egui::Button::new("Send")).clicked() || enter) && running && !self.input.trim().is_empty() {
                    send = Some(self.input.trim().to_string());
                    self.input.clear();
                    self.history_pos = None;
                    r.request_focus();
                }
            });
            ui.horizontal(|ui| {
                ui.weak("Quick:");
                for cmd in ["save-all", "list", "whitelist list", "time set day", "weather clear"] {
                    if ui.add_enabled(running, egui::Button::new(cmd).small()).clicked() {
                        send = Some(cmd.to_string());
                    }
                }
                ui.separator();
                if log_view::clock_button(ui, self.log_view.show_times) {
                    self.log_view.toggle();
                    self.log_view.save(&self.layout.app_dir);
                }
                if let Some(c) = &console {
                    if ui.small_button("Copy all").clicked() {
                        let text = log_view::copy_text(c.lock().unwrap().lines.iter());
                        ui.ctx().copy_text(text);
                    }
                    if ui.small_button("Clear").clicked() {
                        c.lock().unwrap().lines.clear();
                    }
                }
            });
        });
        if let Some(cmd) = send {
            if let Some(p) = self.procs.get(name) {
                p.send(&cmd);
            }
            if self.history.last() != Some(&cmd) {
                self.history.push(cmd);
                if self.history.len() > 200 {
                    self.history.remove(0);
                }
            }
        }
        egui::CentralPanel::default().show(ui, |ui| {
            let Some(console) = console else {
                ui.weak("The server is not running. Press Start; its output appears here (stdout and stderr), and the line below sends commands to it.");
                return;
            };
            let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
            let n = console.lock().unwrap().lines.len();
            egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, row_h, n, |ui, range| {
                let lines: Vec<console::Line> = {
                    let c = console.lock().unwrap();
                    c.lines.iter().skip(range.start).take(range.end - range.start).cloned().collect()
                };
                for l in lines {
                    let color = match l.level {
                        Level::Info => ui.visuals().text_color(),
                        Level::Warn => WARN,
                        Level::Error => ERR,
                        Level::Echo => Color32::from_rgb(120, 200, 230),
                        Level::System => Color32::GRAY,
                    };
                    log_view::row(ui, &self.log_view, &l, color);
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let now = ctx.input(|i| i.time);

        // closing the window stops the servers first (they save), then the window closes
        if ctx.input(|i| i.viewport().close_requested()) && !self.procs.is_empty() && !self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
            self.restart.clear();
            let names: Vec<String> = self.procs.keys().cloned().collect();
            for n in names {
                self.stop(&n);
            }
        }
        self.poll_processes(ctx);
        self.poll_tasks();
        if self.firewall.poll() || self.firewall.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        if self.builds.poll() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.screenshot(ctx);

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.closing {
                    ui.spinner();
                    ui.colored_label(WARN, "Stopping the servers (they save their worlds); the window closes when they are done.");
                } else if let Some(t) = self.tasks.first() {
                    ui.spinner();
                    ui.label(&t.label);
                } else if let Some((ok, m)) = &self.message {
                    ui.colored_label(if *ok { OK } else { ERR }, m);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let running = self.procs.len();
                    if let Some(b) = self.builds.status_short() {
                        ui.weak(b);
                        ui.separator();
                    }
                    ui.label(if running == 0 { "No server running".to_string() } else { format!("{running} server(s) running") });
                });
            });
        });
        egui::Panel::left("profiles").default_size(210.0).show(ui, |ui| self.profile_list(ui, ctx));

        egui::CentralPanel::default().show(ui, |ui| {
            if self.show_builds {
                ui_builds::page(ui, &mut self.builds, ctx);
                return;
            }
            let Some(name) = self.selected.clone() else {
                ui.add_space(20.0);
                ui.heading("No server yet");
                ui.label("Make one with \"New server...\", or copy an existing 1.6.4 server folder in with \"Import server folder...\".");
                ui.label("Servers are kept in the \"servers\" folder next to this program, each a full 1.6.4 server folder.");
                return;
            };
            if let Some(v) = self.view.as_mut() {
                v.poll_props(now);
            }
            self.header(ui, ctx, &name);
            ui.horizontal(|ui| {
                for (t, label) in Tab::ALL {
                    ui.selectable_value(&mut self.tab, t, label);
                }
            });
            ui.separator();
            let running = self.is_running(&name);
            let online = if running {
                self.console_of(&name).map(|c| {
                    let c = c.lock().unwrap();
                    (c.roster.players.iter().cloned().collect::<Vec<_>>(), c.roster.max)
                })
            } else {
                None
            };
            let console = if running { self.console_of(&name) } else { None };
            let busy = !self.tasks.is_empty();
            let mut actions = Vec::new();
            match self.tab {
                Tab::Console => self.console_tab(ui, &name),
                Tab::Properties => {
                    if let Some(v) = self.view.as_mut() {
                        ui_props::properties_tab(ui, v, running);
                        v.persist_settings();
                    }
                }
                Tab::Extensions => {
                    if let Some(v) = self.view.as_mut() {
                        actions = ui_props::extensions_tab(ui, v, running);
                        v.persist_settings();
                    }
                }
                Tab::Players => {
                    if let Some(v) = self.view.as_mut() {
                        actions = ui_misc::players_tab(ui, v, online, console, now);
                    }
                }
                Tab::Worlds => {
                    if let Some(v) = self.view.as_mut() {
                        actions = ui_misc::worlds_tab(ui, v, running, busy);
                    }
                }
                Tab::Content => {
                    if let Some(v) = self.view.as_mut() {
                        ui_content::content_tab(ui, v, &self.layout.app_dir, running);
                    }
                }
                Tab::Files => {
                    if let Some(v) = self.view.as_mut() {
                        actions = ui_misc::files_tab(ui, v);
                    }
                }
            }
            for a in actions {
                self.do_action(ctx, a);
            }
        });

        self.dialogs(ctx);
        self.firewall_dialog(ctx);
        ui_builds::firewall_dialog(ctx, &mut self.builds.firewall);
        if !self.procs.is_empty() || !self.tasks.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.builds.shutdown();
        if let Some(v) = self.view.as_mut() {
            v.persist_settings();
        }
        // anything still running is stopped cleanly (it saves), then killed if it hangs
        for p in self.procs.values_mut() {
            p.stop_blocking(std::time::Duration::from_secs(60));
        }
    }
}

impl App {
    /// The screenshot hook (MC_MANAGER_SHOT): asks for a frame after MC_MANAGER_SHOT_DELAY seconds (default 2), writes the PNG, closes the window.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = self.shot.as_mut() else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let delay: f64 = std::env::var("MC_MANAGER_SHOT_DELAY").ok().and_then(|d| d.parse().ok()).unwrap_or(2.0);
        if ctx.input(|i| i.time) > delay && *frames == 0 {
            *frames = 1;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let image = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = image {
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Ok(f) = std::fs::File::create(&*path) {
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width() as u32, img.height() as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                if let Ok(mut w) = enc.write_header() {
                    let _ = w.write_image_data(&rgba);
                }
            }
            self.shot = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        // New server
        if self.new_server.open {
            let mut open = true;
            let mut create = false;
            egui::Window::new("New server").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
                ui.label("Name of the server (a folder name):");
                let r = ui.text_edit_singleline(&mut self.new_server.name);
                let valid = profiles::valid_name(self.new_server.name.trim());
                if let Err(e) = &valid {
                    if !self.new_server.name.is_empty() {
                        ui.colored_label(WARN, e);
                    }
                }
                if ui.add_enabled(valid.is_ok(), egui::Button::new("Create")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid.is_ok()) {
                    create = true;
                }
            });
            if create {
                let name = self.new_server.name.trim().to_string();
                match profiles::create_empty(&self.layout.servers_dir, &name) {
                    Ok(_) => {
                        self.refresh_profiles();
                        self.select(&name);
                        self.note(true, format!("Created '{name}'. Edit its properties, then press Start."));
                        self.new_server.open = false;
                    }
                    Err(e) => self.note(false, e),
                }
            }
            if !open {
                self.new_server.open = false;
            }
        }
        // the import report
        if let Some(report) = self.report.clone() {
            let mut open = true;
            egui::Window::new(format!("Imported '{}'", report.profile)).collapsible(false).default_width(560.0).open(&mut open).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    ui.strong(format!("Copied ({})", report.copied.len()));
                    for c in &report.copied {
                        ui.label(format!("  {c}"));
                    }
                    ui.add_space(6.0);
                    ui.strong(format!("Skipped ({})", report.skipped.len()));
                    if report.skipped.is_empty() {
                        ui.weak("  nothing");
                    }
                    for s in &report.skipped {
                        ui.label(format!("  {s}"));
                    }
                    if !report.warnings.is_empty() {
                        ui.add_space(6.0);
                        ui.strong("Notes");
                        for w in &report.warnings {
                            ui.colored_label(WARN, format!("  {w}"));
                        }
                    }
                });
                ui.add_space(6.0);
                if ui.button("Close").clicked() {
                    self.report = None;
                }
            });
            if !open {
                self.report = None;
            }
        }
        // confirmations
        if self.confirm.is_some() {
            let text = self.confirm_text(self.confirm.as_ref().unwrap());
            let mut answer = None;
            egui::Window::new("Are you sure?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(text);
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
            match answer {
                Some(true) => {
                    if let Some(c) = self.confirm.take() {
                        self.do_confirmed(ctx, c);
                    }
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
    }
}

/// True when one of the running tasks (`profiles` is each task's profile, `None` for a task of no profile) works on the world folders of `name`.
fn world_task_running<'a>(mut profiles: impl Iterator<Item = Option<&'a str>>, name: &str) -> bool {
    profiles.any(|p| p == Some(name))
}

#[cfg(test)]
mod world_task_tests {
    use super::world_task_running;

    #[test]
    fn start_waits_only_for_a_task_of_its_own_profile() {
        assert!(!world_task_running(std::iter::empty(), "a"));
        assert!(!world_task_running([None, Some("b")].into_iter(), "a"));
        assert!(world_task_running([Some("b"), Some("a")].into_iter(), "a"));
    }
}
