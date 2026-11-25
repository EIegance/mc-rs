//! INST-2: the "Builds" page: publish a suite build, the published versions, and the HTTP host that serves them (`build_host`).

use crate::build_host::{Host, DEFAULT_PORT};
use crate::builds::{self, Entry, Store};
use crate::client_update::{self, BundleClear};
use crate::firewall::{self, Firewall};
use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const OK: Color32 = Color32::from_rgb(110, 200, 110);
const WARN: Color32 = Color32::from_rgb(230, 180, 60);
const ERR: Color32 = Color32::LIGHT_RED;
pub const SETTINGS_FILE: &str = "builds-settings.json";

/// The manager's own settings of the builds host (`builds-settings.json` in the data folder, else next to the program).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct BuildsSettings {
    /// Port of the HTTP host (all interfaces).
    pub port: u16,
    /// Start the host when the manager starts.
    pub start_with_manager: bool,
    /// Where "Publish" looks for the newest `suite-*` folder (empty: `dist/` next to or above the manager).
    pub source_dir: String,
}

impl Default for BuildsSettings {
    fn default() -> Self {
        Self { port: DEFAULT_PORT, start_with_manager: false, source_dir: String::new() }
    }
}

impl BuildsSettings {
    pub fn load(app_dir: &Path) -> Self {
        let mut s: Self = std::fs::read_to_string(app_dir.join(SETTINGS_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if s.port == 0 {
            s.port = DEFAULT_PORT;
        }
        s
    }

    pub fn save(&self, app_dir: &Path) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::create_dir_all(app_dir);
            let _ = std::fs::write(app_dir.join(SETTINGS_FILE), t);
        }
    }
}

pub struct BuildsState {
    /// The program's folder (where the default build source is looked for).
    app_dir: PathBuf,
    /// Where the host keeps its files (`published/`, the settings, the firewall answer): `<install>\data` for a folder the setup made, else `app_dir`.
    data_dir: PathBuf,
    pub settings: BuildsSettings,
    store: Store,
    pubkey: Option<[u8; 32]>,
    host: Option<Host>,
    host_error: Option<String>,
    versions: Vec<Entry>,
    /// The chosen source (a suite folder), else the default one.
    picked: Option<PathBuf>,
    port_text: String,
    task: Option<(String, Receiver<Result<String, String>>)>,
    progress: std::sync::Arc<std::sync::atomic::AtomicU64>,
    progress_total: std::sync::Arc<std::sync::atomic::AtomicU64>,
    message: Option<(bool, String)>,
    /// "Clear old updates": the plan waiting for the user's confirmation (nothing is deleted before it).
    clear: Option<ClearPlan>,
    /// The Windows Firewall rule of this program (the host listens on all interfaces).
    pub firewall: Firewall,
}

/// "Clear old updates": what would be deleted from the published versions and from the install's `updates/` folder (signed `.mcu` bundles).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClearPlan {
    pub store: builds::StoreClear,
    pub bundles: BundleClear,
}

impl ClearPlan {
    fn is_empty(&self) -> bool {
        self.store.is_empty() && self.bundles.is_empty()
    }

    fn bytes(&self) -> u64 {
        self.store.bytes() + self.bundles.bytes()
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// The plan for both places: the live one of each and the one before it are kept.
fn plan_clear(state: &BuildsState) -> ClearPlan {
    ClearPlan { store: state.store.plan_clear_old(), bundles: client_update::plan_clear_bundles(&state.app_dir.join(mc_update::server::FOLDER), state.pubkey.as_ref()) }
}

fn apply_clear(state: &BuildsState, plan: &ClearPlan) -> Result<u64, String> {
    let a = state.store.clear_old(&plan.store)?;
    let b = client_update::clear_bundles(&state.app_dir.join(mc_update::server::FOLDER), &plan.bundles, state.pubkey.as_ref())?;
    Ok(a + b)
}

impl BuildsState {
    pub fn new(app_dir: &Path) -> Self {
        // (INST polish) not next to the exe: Program Files is not writable for the user; an older store moves over on the first start
        let data_dir = builds::data_dir(app_dir);
        builds::migrate_to_data(app_dir, &data_dir);
        let settings = BuildsSettings::load(&data_dir);
        let exe = std::env::current_exe().ok();
        let mut firewall = Firewall::with_state_file(exe, data_dir.join("firewall-builds.json"));
        firewall.begin_check();
        let store = Store::new(&data_dir);
        let mut s = Self {
            app_dir: app_dir.to_path_buf(),
            data_dir,
            port_text: settings.port.to_string(),
            versions: store.list(),
            store,
            settings,
            pubkey: mc_update::embedded_pubkey(),
            host: None,
            host_error: None,
            picked: None,
            task: None,
            progress: Default::default(),
            progress_total: Default::default(),
            message: None,
            clear: None,
            firewall,
        };
        if s.settings.start_with_manager {
            s.start_host();
        }
        s
    }

    pub fn serving(&self) -> bool {
        self.host.is_some()
    }

    /// One line for the status bar of the window.
    pub fn status_short(&self) -> Option<String> {
        let h = self.host.as_ref()?;
        Some(format!("Builds host on port {}", h.port()))
    }

    pub fn start_host(&mut self) {
        if self.host.is_some() {
            return;
        }
        match Host::start(self.store.clone(), self.settings.port) {
            Ok(h) => {
                self.host = Some(h);
                self.host_error = None;
                // (the firewall dialog opens when the rule is missing: never changed silently)
                self.firewall.on_server_start(true);
            }
            Err(e) => self.host_error = Some(format!("Could not listen on port {}: {e}", self.settings.port)),
        }
    }

    pub fn stop_host(&mut self) {
        if let Some(mut h) = self.host.take() {
            h.stop();
        }
    }

    fn source(&self) -> Option<PathBuf> {
        self.picked.clone().or_else(|| builds::default_source(&self.settings.source_dir, &self.app_dir))
    }

    fn publish(&mut self, ctx: &egui::Context, src: PathBuf) {
        if self.task.is_some() {
            return;
        }
        let resolved = match builds::resolve_source(&src) {
            Ok(r) => r,
            Err(e) => {
                self.message = Some((false, e));
                return;
            }
        };
        let (store, key) = (self.store.clone(), self.pubkey);
        let (tx, rx) = channel();
        let (done, total) = (self.progress.clone(), self.progress_total.clone());
        done.store(0, Ordering::Relaxed);
        total.store(0, Ordering::Relaxed);
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let r = store
                .publish(&resolved, key.as_ref(), &mut |d, t| {
                    done.store(d, Ordering::Relaxed);
                    total.store(t, Ordering::Relaxed);
                })
                .map(|p| {
                    let mut t = format!("Published {} ({} files, {} new blobs, {} MB copied).", p.name, p.files, p.new_blobs, p.new_bytes >> 20);
                    if !p.pruned.is_empty() {
                        t.push_str(&format!(" Removed: {}.", p.pruned.join(", ")));
                    }
                    if let crate::builds::SetupState::Refused(why) = &p.setup {
                        t.push_str(&format!(" The web setup was NOT published ({why}); /setup.exe is not served until a build whose signed manifest names it is published."));
                    }
                    t
                });
            let _ = tx.send(r);
            ctx2.request_repaint();
        });
        self.task = Some((format!("Publishing {}", src.display()), rx));
    }

    /// Per frame: background results, firewall answers. True when the page wants a repaint soon.
    pub fn poll(&mut self) -> bool {
        let mut busy = self.firewall.poll() || self.firewall.busy;
        if let Some((_, rx)) = &self.task {
            if let Ok(r) = rx.try_recv() {
                self.task = None;
                self.message = Some(match r {
                    Ok(t) => (true, t),
                    Err(e) => (false, e),
                });
                self.versions = self.store.list();
            } else {
                busy = true;
            }
        }
        busy || self.host.is_some()
    }

    pub fn shutdown(&mut self) {
        self.stop_host();
    }

    fn set_port(&mut self) {
        match self.port_text.trim().parse::<u16>() {
            Ok(p) if p >= 1024 => {
                if p != self.settings.port {
                    self.settings.port = p;
                    self.settings.save(&self.data_dir);
                    if self.host.is_some() {
                        self.stop_host();
                        self.start_host();
                    }
                }
            }
            _ => {
                self.message = Some((false, "The port must be a number from 1024 to 65535.".into()));
                self.port_text = self.settings.port.to_string();
            }
        }
    }
}

fn ago(d: Duration) -> String {
    match d.as_secs() {
        s if s < 60 => format!("{s} s ago"),
        s if s < 3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

/// The status line: "Serving 0.7.1-abcd1234 on port 25580 - 12 requests, last client 192.168.1.5 (3 min ago)".
pub fn status_line(state: &BuildsState) -> (Color32, String) {
    if let Some(e) = &state.host_error {
        return (ERR, e.clone());
    }
    let Some(h) = &state.host else { return (Color32::GRAY, "The host is stopped. Nobody can download a build.".into()) };
    let ver = state.store.current_name();
    let last = h.stats.last_client.lock().unwrap().as_ref().map(|(ip, t)| format!("last client {ip} ({})", ago(t.elapsed()))).unwrap_or_else(|| "no client yet".into());
    let n = h.stats.requests.load(Ordering::Relaxed);
    match ver {
        Some(v) => (OK, format!("Serving {v} on port {} - {n} requests, {last}", h.port())),
        None => (WARN, format!("Running on port {} but nothing is published yet - {n} requests, {last}", h.port())),
    }
}

pub fn page(ui: &mut egui::Ui, state: &mut BuildsState, ctx: &egui::Context) {
    ui.add_space(4.0);
    ui.heading("Builds");
    ui.weak("Publish a build of the whole game (launcher, game, server, tools, assets). The launcher on any PC downloads only the files that changed from this host.");
    ui.separator();

    // ---- the host
    let (color, text) = status_line(state);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(color, text);
    });
    ui.horizontal(|ui| {
        let running = state.serving();
        if ui.button(if running { "Stop hosting" } else { "Start hosting" }).clicked() {
            if running {
                state.stop_host();
            } else {
                state.start_host();
            }
        }
        ui.label("Port:");
        let r = ui.add(egui::TextEdit::singleline(&mut state.port_text).desired_width(60.0));
        if r.lost_focus() {
            state.set_port();
        }
        let mut sw = state.settings.start_with_manager;
        if ui.checkbox(&mut sw, "Start with the manager").on_hover_text("Starts the host whenever this program starts, independent of any game server.").changed() {
            state.settings.start_with_manager = sw;
            state.settings.save(&state.data_dir);
        }
    });
    ui.weak(format!("Address for the other PC: minecraft.boak.website:{} (this PC: localhost:{}). Anyone with the address can download the builds.", state.settings.port, state.settings.port));
    firewall_line(ui, &mut state.firewall);
    ui.add_space(6.0);
    ui.separator();

    // ---- publish
    ui.strong("Publish");
    let source = state.source();
    ui.horizontal_wrapped(|ui| {
        match &source {
            Some(p) => ui.monospace(p.display().to_string()),
            None => ui.colored_label(WARN, "No suite folder found (dist/suite-... is written by package_personal.py)."),
        };
    });
    ui.horizontal(|ui| {
        let idle = state.task.is_none();
        if ui.add_enabled(idle && source.is_some(), egui::Button::new("Publish this build")).on_hover_text("Checks the signature with the key built into this program, copies the files this host does not have yet, and makes it the current version.").clicked() {
            if let Some(s) = source.clone() {
                state.publish(ctx, s);
            }
        }
        if ui.add_enabled(idle, egui::Button::new("Choose folder...")).on_hover_text("A suite folder (dist/suite-<version>-<commit>) or the dist folder.").clicked() {
            if let Some(d) = rfd::FileDialog::new().set_title("Pick the suite folder (suite-<version>-<commit>) or dist").pick_folder() {
                state.picked = Some(d);
            }
        }
        if ui.add_enabled(idle, egui::Button::new("Choose zip...")).on_hover_text("The package_personal zip; its signed suite folder is next to it.").clicked() {
            if let Some(f) = rfd::FileDialog::new().set_title("Pick the package_personal zip").add_filter("zip", &["zip"]).pick_file() {
                state.picked = Some(f);
            }
        }
        if state.picked.is_some() && ui.add_enabled(idle, egui::Button::new("Newest in dist")).clicked() {
            state.picked = None;
        }
    });
    if let Some((label, _)) = &state.task {
        let (d, t) = (state.progress.load(Ordering::Relaxed), state.progress_total.load(Ordering::Relaxed));
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(label);
            if t > 0 {
                ui.add(egui::ProgressBar::new(d as f32 / t as f32).desired_width(200.0).text(format!("{} / {} MB", d >> 20, t >> 20)));
            }
        });
    }
    if let Some((ok, m)) = &state.message {
        ui.colored_label(if *ok { OK } else { ERR }, m);
    }
    if state.pubkey.is_none() {
        ui.colored_label(ERR, "This build has no update key (crates/mc-update/update_pubkey.txt is empty): nothing can be published.");
    }
    ui.add_space(6.0);
    ui.separator();

    // ---- the published versions
    ui.strong(format!("Published versions (the last {} are kept)", builds::KEEP));
    let idle = state.task.is_none();
    ui.horizontal(|ui| {
        if ui.add_enabled(idle && state.clear.is_none(), egui::Button::new("Clear old updates...")).on_hover_text("Keeps the current (live) version and the one built before it and deletes the other published versions and the files no kept version uses. Also deletes older signed client updates (.mcu) in the install's updates folder. Asks first.").clicked() {
            let plan = plan_clear(state);
            if plan.is_empty() {
                state.message = Some((true, "Nothing to clear: no published version besides the current and the previous one, and no older client update in the updates folder.".into()));
            } else {
                state.clear = Some(plan);
            }
        }
    });
    let mut make_current = None;
    if state.versions.is_empty() {
        ui.weak("Nothing published yet.");
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for e in &state.versions {
            ui.horizontal_wrapped(|ui| {
                if e.current {
                    ui.colored_label(OK, "current");
                } else if ui.add_enabled(idle, egui::Button::new("Make current").small()).on_hover_text("Serve this version instead (a rollback). Not while a publish runs.").clicked() {
                    make_current = Some(e.name.clone());
                }
                ui.label(format!("{}  commit {}  {}  {} files, {} MB", e.version, e.commit, e.created, e.files, e.bytes >> 20));
            });
            if !e.notes.trim().is_empty() {
                ui.weak(e.notes.trim());
            }
        }
    });
    if let Some(n) = make_current {
        state.message = Some(match state.store.set_current(&n) {
            Ok(()) => (true, format!("Now serving {n}.")),
            Err(e) => (false, e),
        });
        state.versions = state.store.list();
    }
    clear_dialog(ctx, state);
}

/// The "Clear old updates" confirmation: what is deleted and the space freed. Nothing is deleted before "Delete".
fn clear_dialog(ctx: &egui::Context, state: &mut BuildsState) {
    let Some(plan) = state.clear.clone() else {
        return;
    };
    let (mut go, mut cancel) = (false, false);
    egui::Window::new("Clear old updates").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_max_width(480.0);
        if !plan.store.kept.is_empty() {
            ui.label(format!("Published: keep {} (current){}.", plan.store.kept, if plan.store.previous.is_empty() { String::new() } else { format!(" and {} (the one before)", plan.store.previous) }));
        }
        if !plan.bundles.kept.is_empty() {
            ui.label(format!("Client updates: keep {} (on offer) and {} (the one before).", plan.bundles.kept, plan.bundles.previous));
        }
        ui.add_space(4.0);
        ui.strong("Delete:");
        egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
            for (n, b) in &plan.store.versions {
                ui.monospace(format!("published version {n}  ({})", mb(*b)));
            }
            if !plan.store.blobs.is_empty() {
                let b: u64 = plan.store.blobs.iter().map(|(_, b)| b).sum();
                ui.monospace(format!("{} content files no kept version uses  ({})", plan.store.blobs.len(), mb(b)));
            }
            for (n, b) in &plan.bundles.files {
                ui.monospace(format!("client update {n}  ({})", mb(*b)));
            }
        });
        ui.add_space(4.0);
        ui.label(format!("Frees {}.", mb(plan.bytes())));
        ui.weak("Deleted files cannot be restored. Nothing else is touched: other folders, the game's files and each server's own updates folder stay.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(state.task.is_none(), egui::Button::new("Delete")).on_hover_text("Not while a publish runs.").clicked() {
                go = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    if go {
        state.clear = None;
        let kept: Vec<&str> = [plan.store.kept.as_str(), plan.store.previous.as_str(), plan.bundles.kept.as_str(), plan.bundles.previous.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        state.message = Some(match apply_clear(state, &plan) {
            Ok(freed) => (true, format!("Cleared old updates: kept {}. Freed {}.", kept.join(", "), mb(freed))),
            Err(e) => (false, e),
        });
        state.versions = state.store.list();
    } else if cancel {
        state.clear = None;
    }
}

fn firewall_line(ui: &mut egui::Ui, fw: &mut Firewall) {
    use firewall::{Status, Verdict};
    if fw.status == Status::Unsupported {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.weak("Firewall:");
        match fw.status.clone() {
            Status::Unsupported => {}
            Status::Checking => {
                ui.spinner();
            }
            Status::Failed(e) => {
                ui.colored_label(WARN, format!("could not be checked ({e})"));
            }
            Status::Known(Verdict::Allowed) => {
                ui.colored_label(OK, "allowed");
            }
            Status::Known(v) => {
                ui.colored_label(WARN, if v == Verdict::Blocked { "blocked by a rule - the other PC cannot download" } else { "not allowed - the other PC cannot download" });
                if ui.add_enabled(!fw.busy, egui::Button::new("Allow...").small()).on_hover_text("Adds a Windows Firewall rule for this program (asks for administrator rights).").clicked() {
                    fw.dialog = true;
                }
            }
        }
        if let Some((ok, m)) = &fw.message {
            ui.colored_label(if *ok { OK } else { ERR }, m);
        }
    });
}

/// The firewall question for the host: our own dialog, then the UAC prompt (the user approves; nothing changes silently).
pub fn firewall_dialog(ctx: &egui::Context, fw: &mut Firewall) {
    if !fw.dialog {
        return;
    }
    let blocked = fw.reason == Some(firewall::Reason::Blocked) || fw.status == firewall::Status::Known(firewall::Verdict::Blocked);
    let exe = fw.exe_text().unwrap_or_default();
    let (mut allow, mut later) = (false, false);
    egui::Window::new("Windows Firewall - builds host").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_max_width(460.0);
        ui.label("Allow the Server Manager through Windows Firewall so the other PC can download builds?");
        ui.add_space(4.0);
        if blocked {
            ui.colored_label(WARN, "A Windows Firewall rule currently blocks this program. Allow replaces it with an allow rule.");
        }
        ui.weak(exe);
        ui.add_space(4.0);
        ui.weak("Windows asks for administrator rights once. Only this program is allowed, on private and public networks.");
        if let Some((false, m)) = &fw.message {
            ui.colored_label(ERR, m);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!fw.busy, egui::Button::new("Allow (needs admin)")).clicked() {
                allow = true;
            }
            if ui.add_enabled(!fw.busy, egui::Button::new("Not now")).clicked() {
                later = true;
            }
            if fw.busy {
                ui.spinner();
            }
        });
    });
    if allow {
        fw.allow();
    } else if later {
        fw.decline();
    }
}
