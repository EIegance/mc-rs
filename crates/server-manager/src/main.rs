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
mod ext_groups;
mod ext_pages;
mod files_ops;
mod firewall;
mod host;
#[cfg(test)]
mod live_tests;
mod log_view;
mod prop_tree;
mod remote;
mod single;
mod ui_art;
mod ui_builds;
mod ui_content;
mod ui_content_remote;
mod ui_ext;
mod ctl;
mod ui_files;
mod ui_host;
mod ui_misc;
mod ui_props;
mod ui_worlds_remote;
mod view;

// the non-UI server-folder logic lives in mc-host; these imports keep every `crate::console::...` path
use mc_host::{console, launch, layout, lists, profiles, props, worlds};
use console::{Console, Level, ServerProcess};
use host::Proc;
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

fn main() {
    if let Err(e) = run() {
        // (a windows-subsystem exe has no stderr: without a graphics driver the user would see nothing; audit 2026-11-27 #3)
        let text = mc_update::sysutil::start_failure_text(mc_update::sysutil::GpuKind::OpenGl, &e.to_string());
        mc_update::sysutil::show_error_box("Minecraft 1.6.4 Remake - Server Manager", &text);
        std::process::exit(1);
    }
}

fn run() -> eframe::Result {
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
    // one manager per data folder (a second window would show every server as stopped); test windows (screenshots, MC_MANAGER_MULTI) skip it
    let layout = Layout::discover();
    let data_dir = layout.servers_dir.parent().map(PathBuf::from).unwrap_or_else(|| layout.app_dir.clone());
    let lock = if std::env::var_os("MC_MANAGER_SHOT").is_some() || std::env::var_os("MC_MANAGER_MULTI").is_some() || ctl::dir().is_some() {
        single::Lock::Unavailable
    } else {
        single::acquire(&data_dir)
    };
    if matches!(lock, single::Lock::Taken) {
        single::request_focus(&data_dir);
        return Ok(());
    }
    eframe::run_native("mc-server-manager", options, Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, layout, lock, data_dir)))))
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
    procs: HashMap<String, Proc>,
    /// The consoles of servers that have stopped (their last output stays readable).
    finished: HashMap<String, Arc<Mutex<Console>>>,
    /// Profiles to start again when their stop completes.
    restart: Vec<String>,
    ports: HashMap<String, u16>,
    tasks: Vec<Task>,
    message: Option<(bool, String)>,
    report: Option<ImportReport>,
    /// A question waiting for the answer, with the profile it was asked for: the answer applies to that profile whatever is selected then.
    confirm: Option<(String, Confirm)>,
    /// A click on another server while the shown one has unsaved edits: the profile to switch to once the user has answered.
    switch_to: Option<String>,
    /// A stop that has been silent too long: the profile whose process the user is asked to keep waiting for or to kill.
    kill_ask: Option<String>,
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
    /// The single-instance lock (held until the program ends) and the folder a second program leaves its "come to the front" request in.
    _lock: single::Lock,
    data_dir: PathBuf,
    focus_polled: f64,
    /// RM-5: the remote Linux hosts (paired, linked, mirrored); `host_view` = the Host tab of that host replaces the server pages.
    remote: remote::Remote,
    host_view: Option<u32>,
    add_host: ui_host::AddHost,
    unpair_confirm: bool,
    /// RM-9: the test control channel (MC_MANAGER_CTL=<dir>), see ctl.rs.
    ctl: Option<ctl::Ctl>,
}

/// Why a button that works on this PC's server folder does nothing for a server on a Linux host (RM-8: no button says only "not available").
fn remote_action_text(a: &Action) -> &'static str {
    match a {
        Action::OpenWorldStudio => "World Studio connects to a server on this PC. For a server on a Linux host use its Console (/worldgen ...) and the Content tab.",
        Action::ArtScan(_) => "A server on a Linux host scans its art while it runs: start it and use Scan now (it sends art scan to the server).",
        Action::Explorer(_) => "Open in Explorer is for servers on this PC. Use the Files tab to browse, edit and download the host's files.",
        Action::DuplicateWorld(_) | Action::BackupWorld(_) => "Use the Worlds tab: the copy and the backup run on the host.",
        _ => "This works on servers on this PC. For a server on a Linux host use the Worlds and Files tabs.",
    }
}

impl App {
    fn new(ctx: &egui::Context, layout: Layout, lock: single::Lock, data_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&layout.servers_dir);
        // (half-done imports of an earlier run that was closed or crashed)
        profiles::sweep_tmp(&layout.servers_dir);
        let profiles = profiles::list(&layout.servers_dir);
        let mut firewall = firewall::Firewall::new(layout.mc_serve.clone(), &layout.app_dir);
        firewall.begin_check();
        let builds = ui_builds::BuildsState::new(&layout.app_dir);
        let log_view = log_view::LogView::load(&layout.app_dir);
        let remote = {
            let c = ctx.clone();
            remote::Remote::load(&data_dir, std::sync::Arc::new(move || c.request_repaint()))
        };
        let mut app = Self {
            remote,
            host_view: None,
            add_host: ui_host::AddHost::default(),
            unpair_confirm: false,
            ctl: ctl::Ctl::from_env(),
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
            switch_to: None,
            kill_ask: None,
            _lock: lock,
            data_dir,
            focus_polled: 0.0,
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
        // MC_MANAGER_ADDHOST=1 opens the "Add Linux host" dialog with example values (screenshots)
        if std::env::var_os("MC_MANAGER_ADDHOST").is_some() {
            app.add_host = ui_host::AddHost { open: true, address: "vps1.example.com".into(), code: "K7QF-2MXD".into(), name: "vps1".into(), ..Default::default() };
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
        self.host_view = None;
        let view = match host::remote_of(name) {
            Some((id, server)) => match self.remote.host(id).and_then(|link| Some((link, link.cache_dir(server)?))) {
                Some((link, dir)) => ProfileView::load_remote(&self.layout, name, dir, view::RemoteRef { link: link.clone(), server: server.to_string() }),
                None => return,
            },
            None => ProfileView::load(&self.layout, name),
        };
        self.selected = Some(name.to_string());
        self.view = Some(view);
        self.history_pos = None;
    }


    /// A click on a server in the list: when the shown server has unsaved edits (server.properties, extension pages) the user is asked first.
    fn request_select(&mut self, name: &str) {
        if self.selected.as_deref() == Some(name) {
            self.host_view = None;
            return;
        }
        if self.view.as_ref().is_some_and(|v| v.edits_pending()) {
            self.switch_to = Some(name.to_string());
        } else {
            self.select(name);
        }
    }

    fn refresh_profiles(&mut self) {
        self.profiles = profiles::list(&self.layout.servers_dir);
        if self.selected.as_ref().is_some_and(|s| host::remote_of(s).is_none() && !self.profiles.contains(s)) {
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
        self.procs.get(name).map(|p| p.console()).or_else(|| self.finished.get(name).cloned())
    }

    /// A server of this PC runs (the window closing has to stop it; a remote server keeps running on its host).
    fn has_local_procs(&self) -> bool {
        self.procs.values().any(|p| p.is_local())
    }

    /// The remote servers: a server the agent reports as running gets a `Proc::Remote` (so the header, the console and the players tab treat it like a
    /// local one), a stopped one is dropped with its console kept; a host that is gone takes its servers with it.
    fn sync_remote_procs(&mut self) {
        let mut alive: Vec<(String, host::RemoteProc)> = Vec::new();
        let mut known = std::collections::HashSet::new();
        for link in &self.remote.hosts {
            for srv in link.servers() {
                let key = host::ProfileKey::remote(link.entry.id, &srv.name).encode();
                known.insert(key.clone());
                if srv.status().alive() && !self.procs.contains_key(&key) {
                    alive.push((key, host::RemoteProc::new(link.clone(), srv)));
                }
            }
        }
        for (key, p) in alive {
            self.finished.remove(&key);
            self.procs.insert(key, Proc::Remote(p));
        }
        // (a host that was removed, or a server deleted there: nothing to show or wait for)
        self.procs.retain(|k, p| p.is_local() || known.contains(k));
        if let Some(sel) = self.selected.clone().filter(|s| host::remote_of(s).is_some()) {
            let gone = host::remote_of(&sel).is_some_and(|(id, name)| match self.remote.host(id) {
                None => true,
                Some(l) => l.connected() && l.server(name).is_none(),
            });
            if gone {
                self.selected = None;
                self.view = None;
                if let Some(first) = self.profiles.first().cloned() {
                    self.select(&first);
                }
            }
        }
    }

    /// True while a task works on the world folders of the profile `name` (a server started meanwhile would open a half-written world).
    fn world_busy(&self, name: &str) -> bool {
        world_task_running(self.tasks.iter().map(|t| t.profile.as_deref()), name)
    }

    fn start(&mut self, ctx: &egui::Context, name: &str) {
        if self.procs.contains_key(name) || self.closing {
            return;
        }
        if let Some((id, server)) = host::remote_of(name) {
            match self.remote.host(id) {
                Some(link) => {
                    link.call("server.start", serde_json::json!({"server": server}), "start the server");
                    self.note(true, format!("Asked {} to start {server}.", link.entry.name));
                }
                None => self.note(false, "That host is not in the list any more."),
            }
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
                self.procs.insert(name.to_string(), Proc::Local(p));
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
        self.sync_remote_procs();
        let names: Vec<String> = self.procs.keys().cloned().collect();
        let mut ended = Vec::new();
        for n in names {
            let p = self.procs.get_mut(&n).unwrap();
            // (a stop that went silent: the user decides, a kill in the middle of the save tears the world)
            if p.stop_overdue() && self.kill_ask.is_none() {
                self.kill_ask = Some(n.clone());
            }
            if !p.is_running() {
                ended.push(n);
            }
        }
        if self.kill_ask.as_ref().is_some_and(|k| !self.procs.contains_key(k)) {
            self.kill_ask = None;
        }
        for n in ended {
            if let Some(mut p) = self.procs.remove(&n) {
                let code = p.exit_text().unwrap_or_default();
                let clean = p.ended_on_request();
                // (a remote server's console already says so: the agent writes the line)
                if p.is_local() {
                    p.console().lock().unwrap().push(&format!("--- server stopped ({code}) ---"), Some(Level::System));
                }
                self.finished.insert(n.clone(), p.console());
                self.ports.remove(&n);
                let shown = host::display_name(&n);
                if clean {
                    self.note(true, format!("{shown} stopped."));
                } else {
                    self.note(false, format!("{shown} ended by itself ({code}): see the console."));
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
        // (closing waits for the servers' saves and for a running import / restore: the window closing under them leaves a half world)
        if self.closing && !self.has_local_procs() && self.tasks.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The messages of the remote hosts (a refused edit, a failed button, a finished pairing) go to the status line; a pairing that worked closes the dialog.
    fn poll_remote(&mut self) {
        let polled = self.remote.poll();
        match polled.pair {
            Some(Ok(text)) => {
                self.add_host = ui_host::AddHost::default();
                self.note(true, text);
            }
            Some(Err(e)) => {
                self.add_host.pending = false;
                self.add_host.error = Some(e.clone());
                self.note(false, e);
            }
            None => {}
        }
        for (ok, text) in polled.notes {
            self.note(ok, text);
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
                    if self.view.as_ref().is_some_and(|v| v.edits_pending()) {
                        // (the shown server has unsaved edits: the import does not take the view away from them)
                        self.note(true, format!("Imported as '{}': pick it in the list (the unsaved edits of the shown server are kept).", report.profile));
                    } else {
                        self.select(&report.profile.clone());
                        self.note(true, format!("Imported as '{}'.", report.profile));
                    }
                    self.report = Some(report);
                }
                Outcome::Import(Err(e)) => self.note(false, format!("Import failed: {e}")),
                Outcome::Done { select, result } => {
                    self.refresh_profiles();
                    if let Some(s) = select {
                        self.request_select(&s);
                    }
                    if let Some(v) = self.view.as_mut() {
                        v.reload_worlds();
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
        if self.closing && !matches!(action, Action::Send(_) | Action::Explorer(_)) {
            self.note(false, "The manager is closing: wait for it.");
            return;
        }
        // (the world, art and Studio actions work on the profile folder of this PC; a remote server's worlds come with the Files / Worlds slices)
        if host::remote_of(&name).is_some() && !matches!(action, Action::Send(_) | Action::Ask(_) | Action::OpenProperties) {
            self.note(false, remote_action_text(&action));
            return;
        }
        match action {
            Action::Send(cmd) => {
                if let Some(p) = self.procs.get(&name) {
                    p.send(&cmd);
                } else {
                    self.note(false, "The server is not running.");
                }
            }
            Action::Ask(c) => self.confirm = Some((name, c)),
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
                let sender = self.procs.get(&name).and_then(|p| p.sender());
                self.spawn_task_for(ctx, Some(name.clone()), format!("Copying {world}"), move || {
                    // (SAVE-FIX-D F11: like a backup, a copy of a running world saves everything first and stops saving while it copies)
                    let (r, saved) = console::with_save_off(sender.as_ref(), std::time::Duration::from_secs(120), |saved| (worlds::duplicate(&dir, &world, &new_name), saved));
                    Outcome::Done { select: None, result: copy_result(r.map(|()| new_name.clone()), saved) }
                });
            }
            Action::BackupWorld(world) => {
                let (dir, backups) = (self.layout.profile_dir(&name), self.layout.backups_dir.join(&name));
                let sender = self.procs.get(&name).and_then(|p| p.sender());
                self.spawn_task_for(ctx, Some(name.clone()), format!("Backing up {world}"), move || {
                    // a running server writes its world: save everything, stop saving, copy, switch saving on again (in every exit path)
                    let (r, saved) = console::with_save_off(sender.as_ref(), std::time::Duration::from_secs(120), |saved| (worlds::backup(&dir, &world, &backups, &worlds::now_stamp()), saved));
                    Outcome::Done { select: None, result: backup_result(r, saved) }
                });
            }
        }
    }

    /// The answer "Yes" to a question asked for `name` (the profile it was opened for, not the one selected now).
    fn do_confirmed(&mut self, ctx: &egui::Context, name: String, c: Confirm) {
        if self.closing {
            self.note(false, "The manager is closing: wait for it.");
            return;
        }
        if host::remote_of(&name).is_some() {
            self.note(false, "This is done on the Worlds tab for a server on a Linux host (restore, delete and copy run on the host).");
            return;
        }
        let dir = self.layout.profile_dir(&name);
        let shown = self.view.as_ref().is_some_and(|v| v.name == name);
        match c {
            Confirm::DeleteProfile(n) => {
                if self.procs.contains_key(&n) {
                    self.note(false, "Stop the server first.");
                    return;
                }
                if self.world_busy(&n) {
                    self.note(false, "A world task (restore, upgrade, backup or copy) is still running on this server: wait for it to finish.");
                    return;
                }
                self.finished.remove(&n);
                let servers = self.layout.servers_dir.clone();
                let backups = self.layout.backups_dir.join(&n);
                self.spawn_task_for(ctx, Some(n.clone()), format!("Deleting {n}"), move || Outcome::Done {
                    select: None,
                    result: profiles::delete(&servers, &n).map(|()| format!("Deleted '{n}' (its backups stay in {}).", backups.display())),
                });
            }
            Confirm::DeleteWorld(w) => {
                // (the confirm window stays open while the header's Start can be pressed: check again here)
                if self.procs.contains_key(&name) || self.world_busy(&name) {
                    self.note(false, "Stop the server first (and wait for any world task to finish).");
                    return;
                }
                self.spawn_task_for(ctx, Some(name.clone()), format!("Deleting the world {w}"), move || Outcome::Done {
                    select: None,
                    result: worlds::delete(&dir, &w).map(|()| format!("Deleted the world folder '{w}'.")),
                });
            }
            Confirm::DeleteBackup(p) => {
                let r = std::fs::remove_file(&p);
                if let Some(v) = self.view.as_mut().filter(|_| shown) {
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
                // (the preset of the profile the question was for: its own file when another profile is shown now)
                let preset = match self.view.as_ref().filter(|_| shown) {
                    Some(v) => v.props.get("worldgen-preset").map(String::from).unwrap_or_default(),
                    None => props::PropsFile::load(&dir.join("server.properties")).ok().and_then(|p| p.get("worldgen-preset").map(String::from)).unwrap_or_default(),
                };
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

    fn confirm_text(&self, profile: &str, c: &Confirm) -> String {
        match c {
            Confirm::DeleteProfile(n) => format!("Delete the server profile '{n}' with its world, settings and logs? Backups in the backups folder stay. This cannot be undone."),
            Confirm::DeleteWorld(w) => format!("Delete the world folder '{w}' of the server '{profile}' for good? Make a backup first if you may want it back."),
            Confirm::DeleteBackup(p) => format!("Delete the backup {}?", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            Confirm::UpgradeWorld(w) => format!("Upgrade the world '{w}' of the server '{profile}' to the deep & tall range (y -128 to 512)? This cannot be undone: the world gets a deeper floor and a taller sky, and the extra rows exist only in this game, not in the original. A backup of the whole world folder is made first (a .zip next to it); keep it if you may want the old world back. Existing chunks keep their blocks."),
            Confirm::Restore(p) => format!("Restore {} into the server '{profile}'? A world folder with the same name is kept as <name>.before-restore-<time>.", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
        }
    }

    // ---------------------------------------------------------------------------------------------- panels

    fn profile_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(4.0);
        ui.heading("Servers");
        ui.separator();
        let mut pick = None;
        let names = self.profiles.clone();
        // (with remote hosts the list is grouped: "This PC", then each host; without any, it looks as it always did)
        if !self.remote.hosts.is_empty() {
            ui.strong("This PC");
        }
        for n in &names {
            let (dot, color) = match self.procs.get_mut(n) {
                Some(p) if p.stopping() => ("stopping", WARN),
                Some(p) if p.console().lock().unwrap().ready => ("running", OK),
                Some(_) => ("starting", WARN),
                None => ("", Color32::GRAY),
            };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, color);
                if ui.selectable_label(self.selected.as_deref() == Some(n.as_str()) && self.host_view.is_none(), n).on_hover_text(dot).clicked() {
                    pick = Some(n.clone());
                }
            });
        }
        if names.is_empty() {
            ui.weak("No servers yet.");
        }
        let mut host_pick = None;
        for link in self.remote.hosts.clone() {
            ui.separator();
            let (state_text, _) = ui_host::state_text(&link);
            let dot = match link.state() {
                remote::link::LinkState::Connected => OK,
                remote::link::LinkState::Failed(_) => ERR,
                _ => WARN,
            };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, dot);
                let text = if link.entry.name == link.entry.address { link.entry.name.clone() } else { format!("{} - {}", link.entry.name, link.entry.address) };
                if ui.selectable_label(self.host_view == Some(link.entry.id), RichText::new(text).strong()).on_hover_text(state_text).clicked() {
                    host_pick = Some(link.entry.id);
                }
            });
            for srv in link.servers() {
                let key = host::ProfileKey::remote(link.entry.id, &srv.name).encode();
                let st = srv.status();
                let color = match st.status.as_str() {
                    "running" => OK,
                    "starting" | "stopping" | "backoff" => WARN,
                    "crashed" => ERR,
                    _ => Color32::GRAY,
                };
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    if ui.selectable_label(self.selected.as_deref() == Some(key.as_str()) && self.host_view.is_none(), &srv.name).on_hover_text(st.status.as_str()).clicked() {
                        pick = Some(key.clone());
                    }
                });
            }
            if link.servers().is_empty() && link.connected() {
                ui.weak("  No servers on this host.");
            }
        }
        if let Some(n) = pick {
            self.request_select(&n);
            self.show_builds = false;
        }
        if let Some(id) = host_pick {
            self.host_view = Some(id);
            self.show_builds = false;
        }
        ui.separator();
        if ui.button("New server...").on_hover_text("Makes a server on this PC. For a Linux host use the host's page (click its name in the list).").clicked() {
            self.new_server = NewServer { open: true, name: String::new() };
        }
        if ui.button("Import server folder...").on_hover_text("Copies a whole 1.6.4 server folder (properties, lists, world with DIM-1 / DIM1) into a new profile.").clicked() {
            self.import_server_dialog(ctx);
        }
        if ui.button("Import world folder...").on_hover_text("Makes a new profile around a world folder (a save with level.dat).").clicked() {
            self.import_world_dialog(ctx);
        }
        if ui.button("Add Linux host...").on_hover_text("Connects to a Linux machine that runs mc-agent: its servers appear here, with console, start / stop and settings.").clicked() {
            self.add_host.open = true;
            self.add_host.error = None;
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
        let (running, ready, stopping, paused) = match self.procs.get_mut(name) {
            Some(p) => {
                let console = p.console();
                let (ready, paused) = {
                    let c = console.lock().unwrap();
                    (c.ready, c.paused)
                };
                (p.is_running(), ready, p.stopping(), paused)
            }
            None => (false, false, false, false),
        };
        // a remote server: its host's link (the buttons wait for it) and the agent's status (a crash shows)
        let remote_link = host::remote_of(name).and_then(|(id, n)| self.remote.host(id).cloned().map(|l| (l, n.to_string())));
        let link_ok = remote_link.as_ref().is_none_or(|(l, _)| l.connected());
        let remote_status = remote_link.as_ref().and_then(|(l, n)| l.server(n)).map(|s| s.status());
        ui.horizontal(|ui| {
            ui.heading(host::display_name(name));
            if let Some((l, _)) = &remote_link {
                ui.weak(format!("on {}", l.entry.name));
            }
            let (text, color) = if let Some(st) = remote_status.as_ref().filter(|s| matches!(s.status.as_str(), "crashed" | "backoff")) {
                match st.restart_in {
                    Some(n) if st.status == "backoff" => (format!("crashed, restarting in {n} s"), ERR),
                    _ => ("crashed (see the console)".to_string(), ERR),
                }
            } else if !link_ok {
                ("host not connected".to_string(), WARN)
            } else if stopping {
                ("stopping...".to_string(), WARN)
            } else if running && ready && paused {
                // (`pause-when-empty-seconds`: the server is up and answers the server list, but does not tick while nobody is on)
                ("Paused (no players)".to_string(), OK)
            } else if running && ready {
                ("running".to_string(), OK)
            } else if running {
                ("starting...".to_string(), WARN)
            } else {
                ("stopped".to_string(), Color32::GRAY)
            };
            ui.label(RichText::new(text).color(color));
            ui.separator();
            if ui.add_enabled(!running && !self.world_busy(name) && link_ok, egui::Button::new("Start")).on_disabled_hover_text("A world task (restore, upgrade, backup or copy) is running, or the host is not connected.").clicked() {
                self.start(ctx, name);
            }
            if ui.add_enabled(running && !stopping && link_ok, egui::Button::new("Stop")).on_hover_text("Sends stop: the server saves, then exits.").clicked() {
                self.stop(name);
            }
            if ui.add_enabled(running && !stopping && link_ok, egui::Button::new("Restart")).clicked() {
                if let Some((l, n)) = &remote_link {
                    l.call("server.restart", serde_json::json!({"server": n}), "restart the server");
                } else {
                    self.restart.push(name.to_string());
                    self.stop(name);
                }
            }
            if ui.add_enabled(running && link_ok, egui::Button::new("Kill")).on_hover_text("Ends the process at once, without saving.").clicked() {
                if let Some(p) = self.procs.get_mut(name) {
                    p.kill();
                }
            }
            if remote_link.is_none() {
                ui.separator();
                if ui.button("Delete server...").clicked() {
                    self.confirm = Some((name.to_string(), Confirm::DeleteProfile(name.to_string())));
                }
            }
        });
        if let Some(r) = self.view.as_ref().and_then(|v| v.remote.as_ref()) {
            let (l, pending) = (&r.link, r.link.pending_edits(&r.server));
            if pending > 0 {
                let why = if l.connected() { "being saved" } else { "host offline" };
                ui.colored_label(WARN, format!("{pending} file(s) not saved on {} yet ({why}).", l.entry.name));
            } else if !l.connected() {
                ui.colored_label(WARN, format!("{} (the settings shown are the last ones read).", ui_host::state_text(l).0));
            }
        }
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
        if let Some(v) = self.view.as_mut().filter(|v| v.remote.is_none()) {
            egui::Panel::top("client-update-card").show(ui, |ui| {
                ui_misc::client_update_card(ui, v);
                ui.add_space(2.0);
            });
        }
        if host::remote_of(name).is_none() {
            self.firewall_line(ui, name);
        }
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
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(c) = self.ctl.as_mut() {
            c.inject(raw);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let now = ctx.input(|i| i.time);

        // closing the window stops the servers first (they save), then the window closes
        // (a running import / restore / copy is waited for too: the process ending under it leaves a half-copied world or profile)
        if ctx.input(|i| i.viewport().close_requested()) && (self.has_local_procs() || !self.tasks.is_empty()) && !self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
            self.restart.clear();
            // (the servers of a remote host keep running: only this PC's own are stopped)
            let names: Vec<String> = self.procs.iter().filter(|(_, p)| p.is_local()).map(|(k, _)| k.clone()).collect();
            for n in names {
                self.stop(&n);
            }
        }
        self.poll_tasks();
        self.poll_remote();
        self.poll_processes(ctx);
        // a second program asked for the front (single instance)
        if now - self.focus_polled > 0.5 {
            self.focus_polled = now;
            if single::take_focus_request(&self.data_dir) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        if let Some(v) = self.view.as_mut() {
            if v.poll_sizes() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if self.firewall.poll() || self.firewall.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        if self.builds.poll() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.screenshot(ctx);
        if let Some(c) = self.ctl.as_mut() {
            c.frame(ctx);
        }

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.closing {
                    ui.spinner();
                    if let (true, Some(t)) = (!self.has_local_procs(), self.tasks.first()) {
                        ui.colored_label(WARN, format!("{}: the window closes when it is done (closing now would leave a half-done world).", t.label));
                    } else {
                        ui.colored_label(WARN, "Stopping the servers (they save their worlds); the window closes when they are done.");
                    }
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
            if let Some(id) = self.host_view {
                match self.remote.host(id).cloned() {
                    Some(link) => match ui_host::host_page(ui, &link, &mut self.unpair_confirm) {
                        ui_host::HostAction::None => {}
                        ui_host::HostAction::ReconnectNow => link.reconnect_now(),
                        ui_host::HostAction::PairAgain => {
                            self.add_host = ui_host::AddHost { open: true, address: link.entry.address.clone(), port: link.entry.port.to_string(), name: link.entry.name.clone(), ..Default::default() };
                        }
                        ui_host::HostAction::Unpair => match self.remote.unpair(id) {
                            Ok(()) => self.host_view = None,
                            Err(e) => self.note(false, e),
                        },
                    },
                    None => self.host_view = None,
                }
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
            let world_busy = self.world_busy(&name);
            let mut actions = Vec::new();
            let remote_view = host::remote_of(&name).is_some();
            match self.tab {
                Tab::Worlds if remote_view => {
                    if let Some(link) = host::remote_of(&name).and_then(|(id, _)| self.remote.host(id).cloned()) {
                        ui_worlds_remote::page(ui, &link, &host::display_name(&name));
                    }
                }
                Tab::Content if remote_view => {
                    if let Some(v) = self.view.as_mut() {
                        ui_content_remote::page(ui, v, &self.layout.app_dir, running);
                    }
                }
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
                        ui_content::content_tab(ui, v, &self.layout.app_dir, running, world_busy);
                    }
                }
                Tab::Files => {
                    if let Some(v) = self.view.as_mut() {
                        actions = ui_files::files_tab(ui, v);
                    }
                }
            }
            for a in actions {
                self.do_action(ctx, a);
            }
        });

        self.dialogs(ctx);
        self.add_host.has_jar = self.layout.jar.is_some();
        if let Some(req) = ui_host::add_host_dialog(ctx, &mut self.add_host, self.remote.pairing()) {
            self.remote.set_lang_jar(self.layout.jar.clone().filter(|_| self.add_host.send_text));
            match self.remote.begin_pair(req) {
                Ok(()) => {
                    self.add_host.error = None;
                    self.add_host.pending = true;
                }
                Err(e) => self.add_host.error = Some(e),
            }
        }
        self.firewall_dialog(ctx);
        ui_builds::firewall_dialog(ctx, &mut self.builds.firewall);
        if !self.procs.is_empty() || !self.tasks.is_empty() || !self.remote.hosts.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        } else {
            // (the look for a second program's "come to the front" request)
            ctx.request_repaint_after(std::time::Duration::from_millis(700));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.builds.shutdown();
        if let Some(v) = self.view.as_mut() {
            v.persist_settings();
        }
        // anything still running is stopped cleanly (it saves), then killed if it hangs
        for p in self.procs.values_mut() {
            if let Proc::Local(p) = p {
                p.stop_blocking(std::time::Duration::from_secs(60));
            }
        }
        // (a remote host's servers keep running)
        self.remote.shutdown();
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
                        self.request_select(&name);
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
        // confirmations: modal (nothing behind it can be clicked while it is open), bound to the profile it was opened for
        if let Some((profile, c)) = self.confirm.clone() {
            let text = self.confirm_text(&profile, &c);
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Are you sure?");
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
            if modal.should_close() {
                answer = answer.or(Some(false));
            }
            match answer {
                Some(true) => {
                    self.confirm = None;
                    self.do_confirmed(ctx, profile, c);
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
        // unsaved edits and a click on another server
        if let Some(target) = self.switch_to.clone() {
            let shown = self.selected.clone().unwrap_or_default();
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::new("unsaved-edits")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("Unsaved changes");
                ui.label(format!("'{shown}' has unsaved changes (server.properties or an extension page). Switch to '{target}' anyway?"));
                ui.horizontal(|ui| {
                    if ui.button("Save and switch").clicked() {
                        answer = Some(Some(true));
                    }
                    if ui.button("Discard and switch").clicked() {
                        answer = Some(Some(false));
                    }
                    if ui.button("Stay").clicked() {
                        answer = Some(None);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(None));
            }
            if let Some(a) = answer {
                self.switch_to = None;
                if let Some(save) = a {
                    let saved = match (save, self.view.as_mut()) {
                        (true, Some(v)) => v.save_edits(),
                        _ => Ok(()),
                    };
                    match saved {
                        Ok(()) => self.select(&target),
                        Err(e) => self.note(false, format!("Not switched, {e}")),
                    }
                }
            }
        }
        // a stop that went silent
        if let Some(n) = self.kill_ask.clone() {
            let mut answer = None;
            egui::Modal::new(egui::Id::new("kill-ask")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.heading("The server is still stopping");
                ui.label(format!("'{n}' has printed nothing for {} seconds since it was told to stop. A big world on a slow disk can take longer to save; killing it in the middle of the save can damage the world.", console::STOP_TIMEOUT.as_secs()));
                ui.horizontal(|ui| {
                    if ui.button("Keep waiting").clicked() {
                        answer = Some(false);
                    }
                    if ui.button("Kill it").clicked() {
                        answer = Some(true);
                    }
                });
            });
            if let Some(kill) = answer {
                self.kill_ask = None;
                if let Some(p) = self.procs.get_mut(&n) {
                    if kill {
                        p.console().lock().unwrap().push("Killed at the user's request (the stop did not finish).", Some(Level::System));
                        p.kill();
                    } else {
                        p.keep_waiting();
                    }
                }
            }
        }
    }
}

/// The text of a finished backup task: written, and whether the server's save was confirmed (a copy of a world the server was still writing may
/// be inconsistent).
/// The result line of a copy made while the server was saving ([`console::with_save_off`]).
fn copy_result(r: Result<String, String>, saved: Option<console::SaveState>) -> Result<String, String> {
    let new_name = r?;
    match saved {
        Some(console::SaveState::Unconfirmed) => Err(format!("Copied to '{new_name}', but the server did not confirm that its save finished: the copy may be inconsistent (copy again when the server is quiet).")),
        _ => Ok(format!("Copied to '{new_name}'.")),
    }
}

fn backup_result(r: Result<PathBuf, String>, saved: Option<console::SaveState>) -> Result<String, String> {
    let p = r?;
    match saved {
        Some(console::SaveState::Unconfirmed) => Err(format!("Backup written to {}, but the server did not confirm that its save finished: this backup may be inconsistent (take another one when the server is quiet).", p.display())),
        _ => Ok(format!("Backup written: {}", p.display())),
    }
}

/// True when one of the running tasks (`profiles` is each task's profile, `None` for a task of no profile) works on the world folders of `name`.
fn world_task_running<'a>(mut profiles: impl Iterator<Item = Option<&'a str>>, name: &str) -> bool {
    profiles.any(|p| p == Some(name))
}

#[cfg(test)]
mod world_task_tests {
    use super::{backup_result, copy_result, world_task_running};
    use crate::console::SaveState;
    use std::path::PathBuf;

    /// SAVE-FIX-D F11: a copy made while the server's save was not confirmed says so.
    #[test]
    fn a_copy_of_a_running_world_reports_an_unconfirmed_save() {
        assert_eq!(copy_result(Ok("w copy".into()), None), Ok("Copied to 'w copy'.".to_string()));
        assert_eq!(copy_result(Ok("w copy".into()), Some(SaveState::Confirmed)), Ok("Copied to 'w copy'.".to_string()));
        assert!(copy_result(Ok("w copy".into()), Some(SaveState::Unconfirmed)).unwrap_err().contains("did not confirm"));
        assert_eq!(copy_result(Err("no space".into()), Some(SaveState::Confirmed)), Err("no space".to_string()));
    }

    #[test]
    fn a_backup_is_only_reported_written_when_the_save_was_confirmed() {
        let p = || Ok(PathBuf::from("b.zip"));
        assert!(backup_result(p(), None).is_ok(), "a stopped server");
        assert!(backup_result(p(), Some(SaveState::Confirmed)).is_ok());
        assert!(backup_result(p(), Some(SaveState::ServerGone)).is_ok());
        assert!(backup_result(p(), Some(SaveState::Unconfirmed)).unwrap_err().contains("inconsistent"));
        assert!(backup_result(Err("x".into()), Some(SaveState::Confirmed)).is_err());
    }

    #[test]
    fn start_waits_only_for_a_task_of_its_own_profile() {
        assert!(!world_task_running(std::iter::empty(), "a"));
        assert!(!world_task_running([None, Some("b")].into_iter(), "a"));
        assert!(world_task_running([Some("b"), Some("a")].into_iter(), "a"));
    }
}

#[cfg(test)]
mod manager_fix_tests {
    //! MANAGER-FIX-1122: the app's rules, on a manager over a temporary folder (no window, no server process).
    use super::*;

    fn write(p: &std::path::Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// Two profiles A and B, each with a world folder `world`; A is selected.
    fn app_over(root: &std::path::Path) -> (App, egui::Context) {
        for p in ["a", "b"] {
            write(&root.join("servers").join(p).join("world/level.dat"), p);
            write(&root.join("servers").join(p).join("server.properties"), "level-name=world\n");
        }
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Layout::at(root.to_path_buf()), single::Lock::Unavailable, root.to_path_buf());
        app.select("a");
        (app, ctx)
    }

    fn wait_tasks(app: &mut App) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !app.tasks.is_empty() {
            assert!(std::time::Instant::now() < end, "the task did not finish");
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_tasks();
        }
    }

    #[test]
    fn a_question_applies_to_the_profile_it_was_asked_for_not_the_selected_one() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app_over(t.path());
        // "Delete world" asked on B, then A is clicked in the list: A's world must stay
        app.select("b");
        app.do_action(&ctx, Action::Ask(Confirm::DeleteWorld("world".into())));
        let (profile, c) = app.confirm.clone().expect("the question is open");
        assert_eq!(profile, "b", "the question carries its profile");
        app.select("a");
        app.confirm = None;
        app.do_confirmed(&ctx, profile, c);
        wait_tasks(&mut app);
        assert!(!t.path().join("servers/b/world").exists(), "B's world is deleted");
        assert!(t.path().join("servers/a/world/level.dat").is_file(), "A's world is untouched");
    }

    #[test]
    fn restore_goes_into_the_profile_it_was_asked_for() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app_over(t.path());
        let zip = worlds::backup(&t.path().join("servers/a"), "world", &t.path().join("backups/a"), "20261122-100000").unwrap();
        write(&t.path().join("servers/b/world/level.dat"), "B-OLD");
        app.select("a");
        app.do_confirmed(&ctx, "b".to_string(), Confirm::Restore(zip));
        wait_tasks(&mut app);
        assert_eq!(std::fs::read_to_string(t.path().join("servers/b/world/level.dat")).unwrap(), "a", "B got the backup of A");
        assert_eq!(std::fs::read_to_string(t.path().join("servers/a/world/level.dat")).unwrap(), "a");
        assert!(std::fs::read_dir(t.path().join("servers/b")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("world.before-restore-")));
    }

    #[test]
    fn delete_server_is_refused_while_a_world_task_runs() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app_over(t.path());
        let (_tx, rx) = channel();
        app.tasks.push(Task { label: "Restoring".into(), profile: Some("b".into()), rx });
        app.do_confirmed(&ctx, "b".to_string(), Confirm::DeleteProfile("b".to_string()));
        assert!(t.path().join("servers/b/world/level.dat").is_file(), "the profile is still there");
        assert_eq!(app.tasks.len(), 1, "no delete task was started");
        assert!(app.message.as_ref().is_some_and(|(ok, _)| !ok));
        // when the task is gone the delete goes through (as a task)
        app.tasks.clear();
        app.do_confirmed(&ctx, "b".to_string(), Confirm::DeleteProfile("b".to_string()));
        wait_tasks(&mut app);
        assert!(!t.path().join("servers/b").exists());
        assert_eq!(app.profiles, ["a"]);
    }

    #[test]
    fn an_import_that_finishes_does_not_take_the_view_from_unsaved_edits() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, _ctx) = app_over(t.path());
        app.view.as_mut().unwrap().props.set("motd", "unsaved");
        assert!(app.view.as_ref().unwrap().edits_pending());
        write(&t.path().join("servers/c/server.properties"), "level-name=world\n");
        let (tx, rx) = channel();
        tx.send(Outcome::Import(Ok(ImportReport { profile: "c".into(), ..Default::default() }))).unwrap();
        app.tasks.push(Task { label: "Importing".into(), profile: None, rx });
        app.poll_tasks();
        assert_eq!(app.selected.as_deref(), Some("a"), "still on A");
        assert!(app.view.as_ref().unwrap().props_dirty(), "the edits are kept");
        assert!(app.profiles.contains(&"c".to_string()), "the new profile is listed");
        // a click on another server asks first, a clean view switches at once
        app.request_select("b");
        assert_eq!(app.switch_to.as_deref(), Some("b"));
        assert_eq!(app.selected.as_deref(), Some("a"));
        app.view.as_mut().unwrap().reload_props();
        app.switch_to = None;
        app.request_select("b");
        assert_eq!(app.selected.as_deref(), Some("b"));
    }

    #[test]
    fn saving_the_edits_writes_the_properties_atomically() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, _ctx) = app_over(t.path());
        let v = app.view.as_mut().unwrap();
        v.props.set("motd", "kept");
        v.save_edits().unwrap();
        assert!(!v.edits_pending());
        assert!(std::fs::read_to_string(t.path().join("servers/a/server.properties")).unwrap().contains("motd=kept"));
    }

    #[test]
    fn closing_waits_for_a_running_import_or_restore() {
        let t = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app_over(t.path());
        let (tx, rx) = channel();
        app.tasks.push(Task { label: "Restoring".into(), profile: Some("a".into()), rx });
        app.closing = true;
        // (no process, one task: the window does not close yet; the check is the same condition poll_processes sends Close under)
        assert!(!(app.procs.is_empty() && app.tasks.is_empty()));
        app.poll_processes(&ctx);
        tx.send(Outcome::Done { select: None, result: Ok("done".into()) }).unwrap();
        app.poll_tasks();
        assert!(app.procs.is_empty() && app.tasks.is_empty(), "now it may close");
    }
}
