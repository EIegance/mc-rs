//! mc-launcher: a small Windows launcher for the 1.6.4 remake.
//!
//! Pages: Play (offline profile, build selection - original / named / recompiled Java, Rust port - play, local
//! dedicated server with live logs), Profiles (offline profiles with a skin and a cape, texture packs), Worlds (import
//! worlds from folders or zips and player data, with a 1.6.4 compatibility report and what the Rust port can load;
//! open an import in the Rust port), Extensions (the Rust port's options that vanilla does not have), NBT viewer. The
//! look (`theme`) is drawn from generated textures. Later phases add instances, mods and the renderer choice
//! (docs/PROJECT_BRIEF.md Phase 7).

#![windows_subsystem = "windows"]

mod build_features;
mod ext_store;
mod extensions_tab;
mod elevated_update;
mod game;
mod import_prompt;
mod legacy;
mod packs;
mod prelaunch;
mod profile_stats;
mod profiles;
mod profiles_tab;
mod rustreport;
mod self_update;
mod shots;
mod single;
mod suite_ctl;
mod suite_ui;
mod tabs;
mod theme;
mod update_cli;
mod version;
mod worlds;

use eframe::egui;
use game::{Build, Layout, Running, Settings};
use profiles::ProfileStore;

fn main() -> eframe::Result {
    // SRV-UPDATE: `--apply-update` (the updater a client starts) and an update waiting from before; no window for either
    if let Some(code) = update_cli::startup() {
        std::process::exit(code);
    }
    shots::mark_start();
    let shots = std::env::var_os("MC_LAUNCHER_SHOTS").is_some();
    let viewport = egui::ViewportBuilder::default()
        .with_title(format!("Minecraft 1.6.4 Remake Launcher - {}", version::label()))
        .with_inner_size([860.0, 640.0])
        .with_min_inner_size([600.0, 420.0]);
    #[cfg(mcrs_window_icon)]
    let viewport = viewport.with_icon(egui::IconData { rgba: WINDOW_ICON_RGBA.to_vec(), width: 256, height: 256 });
    let options = eframe::NativeOptions { persist_window: !shots, viewport, ..Default::default() };
    // one launcher window per data folder (audit 2026-11-27 #7): a second start asks the first to come to the front and ends. Child modes never get
    // here (`update_cli::startup` ended them); test windows (screenshots, MC_LAUNCHER_MULTI) skip the lock.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = Layout::discover().ok().map(|l| l.run_dir());
    let lock = match &data_dir {
        Some(dir) if !shots && std::env::var_os("MC_LAUNCHER_MULTI").is_none() && single::needs_lock(&args) => single::acquire(dir),
        _ => single::Lock::Unavailable,
    };
    if let (single::Lock::Taken, Some(dir)) = (&lock, &data_dir) {
        single::request_focus(dir);
        return Ok(());
    }
    let focus_dir = if matches!(lock, single::Lock::Held(_)) { data_dir } else { None };
    let result = eframe::run_native("mc-launcher", options, Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, focus_dir)))));
    drop(lock);
    if let Err(e) = &result {
        // (a windows-subsystem exe has no stderr: without a graphics driver the user would see nothing; audit 2026-11-27 #3)
        let text = mc_update::sysutil::start_failure_text(mc_update::sysutil::GpuKind::OpenGl, &e.to_string());
        mc_update::sysutil::show_error_box("Minecraft 1.6.4 Remake Launcher", &text);
        std::process::exit(1);
    }
    result
}

/// The window icon: the build's own art when the build had the icon directory (build-support/icon.rs), 256x256 RGBA8.
#[cfg(mcrs_window_icon)]
const WINDOW_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window-icon.rgba"));

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Play,
    Profiles,
    Worlds,
    Extensions,
    Updates,
    Nbt,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Play, Tab::Profiles, Tab::Worlds, Tab::Extensions, Tab::Updates, Tab::Nbt];

    fn label(self) -> &'static str {
        match self {
            Tab::Play => "Play",
            Tab::Profiles => "Profiles",
            Tab::Worlds => "Worlds",
            Tab::Extensions => "Extensions",
            Tab::Updates => "Updates",
            Tab::Nbt => "NBT viewer",
        }
    }
}

struct App {
    tab: Tab,
    worlds: tabs::WorldsTab,
    nbt: tabs::NbtTab,
    profiles_tab: profiles_tab::ProfilesTab,
    layout: Result<Layout, String>,
    settings: Settings,
    /// The profiles (`run/profiles.json`).
    store: ProfileStore,
    /// The settings as last written, so only changes are saved.
    saved_settings: String,
    /// The game folder's `rust-extensions.txt`, the one file of the Rust client's options (SET-5); none without a project folder.
    ext: Option<ext_store::ExtStore>,
    ext_tab: extensions_tab::ExtensionsTab,
    /// What the Rust client of the build list was built with, once its executable is read (in the background).
    features: Option<std::sync::mpsc::Receiver<build_features::BuildFeatures>>,
    /// When the file was last looked at (seconds of the egui clock).
    ext_polled: f64,
    client: Option<Running>,
    server: Option<Running>,
    /// SRV-UPDATE-2: the check of the server joined last (and the update it leads to) between pressing Play and the game starting.
    prelaunch: Option<prelaunch::PreLaunch>,
    /// INST-3: suite updates, the self-update and the buttons for the Server Manager / World Studio.
    suite: suite_ui::SuiteUi,
    /// INST polish: the first-run offer to import an old portable install.
    import_prompt: import_prompt::ImportPrompt,
    show_server_log: bool,
    error: Option<String>,
    /// The data folder whose `launcher.focus` a second start writes (None: this window holds no lock), and when it was last looked at.
    focus_dir: Option<std::path::PathBuf>,
    focus_polled: f64,
    /// The screenshot mode (`MC_LAUNCHER_SHOTS`), when on.
    shots: Option<shots::Shots>,
    textures: theme::Textures,
    /// The look last applied to the egui style (dark or not).
    applied_dark: Option<bool>,
}

impl App {
    fn new(ctx: &egui::Context, focus_dir: Option<std::path::PathBuf>) -> Self {
        let layout = Layout::discover();
        let installed = mc_update::job::install_dir().join(mc_update::suite::INSTALL_INFO).is_file();
        let mut settings: Settings = layout.as_ref().ok().map(|l| Settings::load_from(&l.settings_file(), installed)).unwrap_or_default();
        let mut store = layout.as_ref().map(|l| ProfileStore::load(&l.run_dir())).unwrap_or_default();
        if let Ok(l) = &layout {
            // Profiles began as a username box: the existing name becomes the first profile.
            if store.profiles.is_empty() {
                let name = if profiles::validate_name(settings.username.trim()).is_ok() { settings.username.trim().to_string() } else { "Player".into() };
                let _ = store.create(&l.run_dir(), &name);
            }
            sync_profile(&mut settings, &store);
        }
        // (the terrain cache folders the game has not opened for a while: pruned at start, off the UI thread. No client of this launcher runs yet, and a
        // client of another instance has touched `used.txt` when it opened its cache, so its folder is never old: the prune cannot hit an open cache.)
        if let Ok(l) = &layout {
            let (dir, days) = (mc_core::lod_cache_admin::cache_root(&l.run_dir().join("client-rust")), settings.lod_cache_prune_days);
            std::thread::spawn(move || {
                mc_core::lod_cache_admin::prune_older_than(&dir, mc_core::lod_cache_admin::days(days), std::time::SystemTime::now());
                // (and the folders together stay under a total, whatever the age: the oldest go first)
                mc_core::lod_cache_admin::prune_to_total(&dir, mc_core::lod_cache_admin::TOTAL_CAP_BYTES);
            });
        }
        let saved_settings = serde_json::to_string(&settings).unwrap_or_default();
        // the options of the Rust client are the game folder's `rust-extensions.txt`: a launcher.json (or files) from before moves into it, once
        let (ext, migrated) = match &layout {
            Ok(l) => {
                let json = std::fs::read_to_string(l.settings_file()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
                let (mut ext, opened) = ext_store::ExtStore::open(&l.game_dir(Build::Rust, game::Side::Client), json.as_ref(), build_features::BuildFeatures::default());
                ext.migrate_once();
                (Some(ext), matches!(opened, ext_store::Opened::Migrated(_)))
            }
            Err(_) => (None, false),
        };
        let features = layout.as_ref().ok().map(|l| {
            let (tx, rx) = std::sync::mpsc::channel();
            let (root, ctx) = (l.root.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Layout { root }.rust_features());
                ctx.request_repaint();
            });
            rx
        });
        let app = Self {
            tab: Tab::Play,
            worlds: tabs::WorldsTab::default(),
            nbt: tabs::NbtTab::default(),
            profiles_tab: profiles_tab::ProfilesTab::default(),
            layout,
            settings,
            store,
            saved_settings,
            ext,
            ext_tab: extensions_tab::ExtensionsTab::default(),
            features,
            ext_polled: f64::NEG_INFINITY,
            client: None,
            server: None,
            prelaunch: None,
            suite: suite_ui::SuiteUi::new(),
            import_prompt: import_prompt::ImportPrompt::new(&mc_update::job::install_dir(), std::env::var_os("MC_LAUNCHER_SHOTS").is_none(), ctx, std::sync::Arc::new(import_prompt::RealMachine)),
            show_server_log: false,
            error: None,
            focus_dir,
            focus_polled: f64::NEG_INFINITY,
            shots: shots::Shots::from_env(),
            textures: theme::Textures::new(ctx),
            applied_dark: None,
        };
        if migrated {
            // (launcher.json loses its copy of the options now, so a later reset of the file cannot bring old values back)
            app.save_settings();
        }
        app
    }

    /// What the game saved in `rust-extensions.txt` shows in the Extensions tab (looked at most twice a second), and the build list's features arrive.
    fn read_back_extensions(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.features {
            if let Ok(f) = rx.try_recv() {
                if let Some(ext) = self.ext.as_mut() {
                    ext.set_build(f);
                }
                self.features = None;
            }
        }
        let now = ctx.input(|i| i.time);
        if now - self.ext_polled < 0.5 {
            return;
        }
        self.ext_polled = now;
        if let Some(ext) = self.ext.as_mut() {
            if ext.reload_if_changed() {
                ctx.request_repaint();
            }
        }
    }

    /// Writes the settings when they changed since the last write.
    fn persist(&mut self) {
        let json = serde_json::to_string(&self.settings).unwrap_or_default();
        if json != self.saved_settings {
            self.save_settings();
            self.saved_settings = json;
        }
    }

    fn save_settings(&self) {
        if let Ok(layout) = &self.layout {
            let _ = std::fs::create_dir_all(layout.run_dir());
            if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
                let _ = mc_settings::file::write_atomic_bytes(&layout.settings_file(), json.as_bytes());
            }
        }
    }

    /// Play: the Rust client first asks the server it joined last whether it needs an update (SRV-UPDATE-2); everything else starts the game.
    fn play(&mut self, ctx: &egui::Context) {
        if let (Ok(layout), Build::Rust) = (&self.layout, self.settings.build) {
            let allowed = self.ext.as_ref().is_none_or(|e| e.is_on("update_from_servers"));
            let game_dir = layout.game_dir(Build::Rust, game::Side::Client);
            if let Some(addr) = prelaunch::address_to_check(&game_dir, allowed, mc_update::embedded_pubkey().is_some()) {
                let c = ctx.clone();
                self.prelaunch = Some(prelaunch::PreLaunch::start(addr, std::sync::Arc::new(move || c.request_repaint())));
                self.error = None;
                return;
            }
        }
        self.launch_game(ctx);
    }

    /// The download for an announcement of the server `address`: into the Rust client's game folder, and the updater starts the new client with
    /// the command line Play would have used.
    fn make_update_job(&self, announce: &mc_update::announce::Announce, address: &str) -> Result<mc_update::job::Job, String> {
        let layout = self.layout.as_ref().map_err(|e| e.clone())?;
        let game_dir = layout.game_dir(Build::Rust, game::Side::Client);
        let cmd = layout.client_command(Build::Rust, &self.settings, None, None)?;
        Ok(mc_update::job::Job {
            address: address.to_string(),
            announce: announce.clone(),
            relaunch: prelaunch::relaunch_for(&cmd, &game_dir),
            game_dir,
            install_dir: mc_update::job::install_dir(),
            pubkey: mc_update::embedded_pubkey(),
            own_compat: mc_update::COMPAT,
        })
    }

    /// Picks up the server's answer and the download's progress (every frame while a check is running).
    fn pump_prelaunch(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.prelaunch.take() else { return };
        let auto = self.ext.as_ref().is_some_and(|e| e.is_on("update_auto"));
        let addr = p.address.clone();
        let out = p.pump(auto, &|a| self.make_update_job(a, &addr));
        self.after_prelaunch(ctx, p, out);
    }

    fn after_prelaunch(&mut self, ctx: &egui::Context, p: prelaunch::PreLaunch, out: prelaunch::Out) {
        match out {
            prelaunch::Out::Wait => self.prelaunch = Some(p),
            prelaunch::Out::Launch => self.launch_game(ctx),
            // (the updater swaps the files and starts the new client; this launcher is replaced too)
            prelaunch::Out::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn launch_game(&mut self, ctx: &egui::Context) {
        let Ok(layout) = &self.layout else { return };
        let server_up = self.server.as_mut().is_some_and(|s| s.is_running());
        let connect = (self.settings.join_local_server && server_up).then(|| format!("localhost:{}", self.settings.server_port));
        let ctx2 = ctx.clone();
        let result = layout
            .client_command(self.settings.build, &self.settings, connect.as_deref(), None)
            .and_then(|cmd| Running::spawn(format!("Client - {}", self.settings.build.label()), cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.client = Some(r);
                self.show_server_log = false;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Starts the Rust port on a save in its saves folder (`open` is `play:<folder>`).
    fn open_in_rust(&mut self, ctx: &egui::Context, open: &str) {
        // (a second client on the same save would have two integrated servers writing one world: torn regions or level.dat; installer audit 2026-11-25, S7)
        if let Some(msg) = game::refuse_second_client(&mut self.client) {
            self.error = Some(msg);
            return;
        }
        let Ok(layout) = &self.layout else { return };
        let ctx2 = ctx.clone();
        let title = format!("Client - Rust port ({})", open.trim_start_matches("play:"));
        let result = layout
            .client_command(Build::Rust, &self.settings, None, Some(open))
            .and_then(|cmd| Running::spawn(title, cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.client = Some(r);
                self.show_server_log = false;
                self.tab = Tab::Play;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn start_server(&mut self, ctx: &egui::Context) {
        let Ok(layout) = &self.layout else { return };
        let ctx2 = ctx.clone();
        let result = layout
            .server_command(self.settings.build, &self.settings)
            .and_then(|cmd| Running::spawn(format!("Server - {}", self.settings.build.label()), cmd, move || ctx2.request_repaint()));
        match result {
            Ok(r) => {
                self.server = Some(r);
                self.show_server_log = true;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

/// The username is the selected profile's name. Keeps a selection that still exists; otherwise the first profile.
fn sync_profile(settings: &mut Settings, store: &ProfileStore) {
    if store.find(&settings.profile).is_none() {
        if let Some(first) = store.profiles.first() {
            settings.profile = first.name.clone();
        }
    }
    if store.find(&settings.profile).is_some() {
        settings.username = settings.profile.clone();
    }
}

impl App {
    /// The Play page: profile, build, Play, the local server, launch options and the log.
    fn play_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: theme::Palette, client_running: bool, server_running: bool) {
        egui::Grid::new("play_form").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Profile");
            let names: Vec<String> = self.store.profiles.iter().map(|p| p.name.clone()).collect();
            let mut chosen = None;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("profile").width(180.0).selected_text(self.settings.profile.as_str()).show_ui(ui, |ui| {
                    for name in &names {
                        if ui.selectable_label(self.settings.profile == *name, name.as_str()).clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                });
                ui.weak("Skins, capes and new profiles: Profiles page");
            });
            if let Some(name) = chosen {
                self.settings.profile = name;
                sync_profile(&mut self.settings, &self.store);
            }
            ui.end_row();

            ui.label("Build");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("build").width(180.0).selected_text(self.settings.build.label()).show_ui(ui, |ui| {
                    for b in Build::ALL {
                        let r = ui.selectable_value(&mut self.settings.build, b, b.label());
                        if b == Build::Rust {
                            r.on_hover_text("The Rust port of the game client: single player and multiplayer, OpenGL or Vulkan renderer.");
                        }
                    }
                });
                ui.weak(if self.settings.build == Build::Rust {
                    "Shows the profile's skin and cape and the selected texture pack."
                } else {
                    "Shows the texture pack only; skins and capes need Mojang's skin server."
                });
            });
            ui.end_row();
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let can_play = !client_running && self.prelaunch.is_none() && !self.suite.is_busy() && !self.import_prompt.is_busy() && self.store.find(&self.settings.profile).is_some();
            if theme::big_button(ui, "Play", 200.0, true, can_play).clicked() {
                self.play(ctx);
            }
            ui.add_space(6.0);
            if theme::big_button(ui, if server_running { "Stop server" } else { "Start server" }, 170.0, false, true).clicked() {
                if server_running {
                    if let Some(s) = self.server.as_mut() {
                        s.send_command("stop");
                    }
                } else {
                    self.start_server(ctx);
                }
            }
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.join_local_server, "Join the local server when playing");
        });
        ui.add_space(4.0);
        self.suite.apps_row(ui);
        if self.suite.banner(ui) {
            self.tab = Tab::Updates;
        }
        if self.import_prompt.banner(ui) {
            // (settings, profiles and options are read at the start: the launcher starts again to use what was imported)
            if let Ok(exe) = std::env::current_exe() {
                if std::process::Command::new(exe).current_dir(mc_update::job::install_dir()).spawn().is_ok() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // SRV-UPDATE-2: the server joined last needs a newer game? (asked after Play; this panel is the whole question)
        if let Some(mut p) = self.prelaunch.take() {
            ui.add_space(6.0);
            let addr = p.address.clone();
            let mut always = false;
            let out = egui::Frame::group(ui.style()).show(ui, |ui| p.show(ui, &|a| self.make_update_job(a, &addr), &mut || always = true)).inner;
            if always {
                if let Some(ext) = self.ext.as_mut() {
                    ext.set("update_auto", Some("on"));
                }
            }
            self.after_prelaunch(ctx, p, out);
        }
        if let Some(e) = &self.error {
            ui.colored_label(theme::err(ui), e);
        }
        ui.add_space(6.0);
        theme::collapsing(ui, "Launch options", "play_launch_options", |ui| {
            egui::Grid::new("launch_options").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Java memory (MB)");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.settings.memory_mb).range(512..=8192).speed(64))
                        .on_hover_text("The Java builds' heap limit (-Xmx). The Rust client has no JVM heap, so this does not limit it.");
                    ui.weak("Heap limit of the Java builds (-Xmx). The Rust client ignores it.");
                });
                ui.end_row();
                ui.label("Local server port");
                ui.add(egui::DragValue::new(&mut self.settings.server_port).range(1024..=65535));
                ui.end_row();
            });
        });

        theme::section(ui, p, "Log");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.show_server_log, false, "Client");
            ui.selectable_value(&mut self.show_server_log, true, "Server");
        });
        let height = ui.available_height().max(60.0);
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).stroke(egui::Stroke::new(1.0, p.edge)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), height - 14.0));
            let proc = if self.show_server_log { self.server.as_ref() } else { self.client.as_ref() };
            match proc {
                None => {
                    ui.weak("No output yet.");
                }
                Some(p) => {
                    ui.strong(&p.title);
                    let lines = p.log.lock().unwrap().clone();
                    egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                        for line in &lines {
                            ui.monospace(line);
                        }
                    });
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let client_running = self.client.as_mut().is_some_and(|c| c.is_running());
        let server_running = self.server.as_mut().is_some_and(|s| s.is_running());
        self.read_back_extensions(ctx);
        // a second program asked for the front (one window per data folder), and a game that ended badly says so (audit 2026-11-27 #7, #8)
        if let Some(dir) = &self.focus_dir {
            let now = ctx.input(|i| i.time);
            if now - self.focus_polled > 0.5 {
                self.focus_polled = now;
                if single::take_focus_request(dir) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if let Some(msg) = self.client.as_mut().and_then(|c| c.exit_notice()) {
            self.error = Some(msg);
            self.tab = Tab::Play;
        }
        // (the panel itself is drawn on the Play page; the check goes on whichever page is open)
        self.pump_prelaunch(ctx);
        // INST-3: the update check on start and every 30 minutes; a finished self-update step closes this launcher for the new one
        self.import_prompt.tick();
        // (closing the window while an update installs would cut the file swap: refused, the launcher closes when the update is done)
        if ctx.input(|i| i.viewport().close_requested()) && self.suite.on_close_request() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.suite.tick(ctx, &self.settings.update_source, self.shots.is_none()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.tab == Tab::Extensions {
            // (a value changed in the game shows here within half a second)
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if let Some(s) = self.shots.as_mut() {
            const PAGES: [(&str, Tab, f32); 6] = [
                ("play", Tab::Play, 640.0),
                ("profiles", Tab::Profiles, 1300.0),
                ("worlds", Tab::Worlds, 900.0),
                ("extensions", Tab::Extensions, 1400.0),
                ("extensions-open", Tab::Extensions, 2700.0),
                ("nbt", Tab::Nbt, 640.0),
            ];
            let i = s.frame(ctx, &PAGES.map(|p| (p.0, p.2)));
            self.tab = PAGES[i].1;
            theme::EXPAND_ALL.store(PAGES[i].0 == "extensions-open", std::sync::atomic::Ordering::Relaxed);
            // (the second capture of the Extensions tab shows a page with sub-pages and greyed rows)
            self.ext_tab.select(if PAGES[i].0 == "extensions-open" { mc_settings::PageId::Performance } else { mc_settings::PageId::Video });
            ctx.all_styles_mut(|s| s.animation_time = 0.0);
        }
        let p = theme::palette(self.settings.launcher_dark);
        if self.applied_dark != Some(p.dark) {
            theme::apply(ctx, p);
            self.applied_dark = Some(p.dark);
        }

        egui::Panel::top("header").exact_size(52.0).frame(egui::Frame::NONE).show(ui, |ui| {
            theme::header(ui, &self.textures, p, &version::label());
        });
        egui::Panel::bottom("status").exact_size(24.0).frame(egui::Frame::NONE).show(ui, |ui| {
            theme::status_bar(ui, &self.textures, p);
            ui.horizontal_centered(|ui| {
                ui.add_space(12.0);
                let state = |on: bool| if on { egui::Color32::from_rgb(130, 210, 90) } else { egui::Color32::from_gray(190) };
                ui.label(egui::RichText::new(if client_running { "Client: running" } else { "Client: stopped" }).small().color(state(client_running)));
                ui.label(egui::RichText::new("|").small().color(egui::Color32::from_gray(110)));
                let server = if server_running { format!("Server: running on port {}", self.settings.server_port) } else { "Server: stopped".into() };
                ui.label(egui::RichText::new(server).small().color(state(server_running)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    for (dark, label) in [(true, "Dark"), (false, "Light")] {
                        let on = self.settings.launcher_dark == dark;
                        let text = egui::RichText::new(label).small().color(if on { egui::Color32::WHITE } else { egui::Color32::from_gray(150) });
                        let text = if on { text.underline() } else { text };
                        if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.settings.launcher_dark = dark;
                        }
                    }
                    ui.label(egui::RichText::new("Launcher look:").small().color(egui::Color32::from_gray(150)));
                });
            });
        });

        let mut action = None;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            theme::backdrop(ui, &self.textures, p);
            let full = ui.max_rect();
            let width = (full.width() - 24.0).min(840.0);
            let col = egui::Rect::from_min_max(egui::pos2(full.center().x - width / 2.0, full.min.y + 22.0), egui::pos2(full.center().x + width / 2.0, full.max.y - 12.0));
            // the panel goes under the tabs, so the selected tab can cover its top edge
            let slot = ui.painter().add(egui::Shape::Noop);
            let mut gap = None;
            let tabs_rect = egui::Rect::from_min_size(col.min, egui::vec2(col.width(), 28.0));
            let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(tabs_rect).layout(egui::Layout::left_to_right(egui::Align::Min)));
            tabs.spacing_mut().item_spacing.x = 4.0;
            for t in Tab::ALL {
                let selected = self.tab == t;
                let r = theme::tab(&mut tabs, p, t.label(), selected);
                if selected {
                    gap = Some((r.rect.min.x, r.rect.max.x));
                }
                if r.clicked() {
                    self.tab = t;
                }
            }
            let panel = egui::Rect::from_min_max(egui::pos2(col.min.x, tabs_rect.max.y), col.max);
            ui.painter().set(slot, egui::Shape::Vec(theme::panel_shapes(p, panel, gap)));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(panel.shrink(theme::MARGIN)));
            let ui = &mut ui;
            let layout = match &self.layout {
                Ok(l) => l,
                Err(e) => {
                    ui.colored_label(theme::err(ui), e);
                    return;
                }
            };
            if self.tab == Tab::Play {
                self.play_page(ui, ctx, p, client_running, server_running);
                return;
            }
            let run = layout.run_dir();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Profiles => {
                    self.profiles_tab.show(ui, &run, &mut self.store, &mut self.settings, client_running);
                    sync_profile(&mut self.settings, &self.store);
                }
                Tab::Worlds => {
                    action = self.worlds.show(ui, layout, self.settings.build, self.settings.username.trim());
                }
                Tab::Extensions => {
                    let dir = layout.game_dir(game::Build::Rust, game::Side::Client);
                    match self.ext.as_mut() {
                        Some(ext) => {
                            let assets = layout.root.join("vendor-private").join("backports");
                            self.ext_tab.show(ui, p, ext, self.settings.build, Some(dir.as_path()), Some(assets.as_path()))
                        }
                        None => {
                            ui.label("No project folder found.");
                        }
                    }
                }
                Tab::Updates => self.suite.show(ui, ctx, p, &mut self.settings),
                _ => self.nbt.show(ui),
            });
        });
        if let Some(tabs::WorldsAction::OpenInRust(folder)) = action {
            self.open_in_rust(ctx, &folder);
        }
        self.persist();

        // Poll process state while something is running.
        if client_running || server_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();
        // Stop the server cleanly so the world is saved: wait as long as it keeps working (a big world takes a while), then make sure it is gone.
        if let Some(s) = self.server.as_mut() {
            s.stop_and_wait();
            s.kill();
        }
    }
}
