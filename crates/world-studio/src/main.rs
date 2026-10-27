//! mc-world-studio: the app to look at and change the world generation config (world generation project, phase B).
//!
//! B1 (this slice): open a world folder or a config pack, start from a preset, edit every `GenConfig` value on generated
//! pages (value, vanilla value, range, reset, tooltip, problems), undo / redo, save a pack, show the config hash. Preview: the 2D
//! seed map (B2) and the 3D view (B3). Live mode (B5): connect to a running server's admin socket, publish / activate versions.

#![windows_subsystem = "windows"]

mod atlas3d;
mod camera;
mod gen3d;
mod gl3d;
mod live;
mod look;
mod map;
mod mesh;
mod map_ui;
mod model;
mod open;
mod schema;
mod ui_pages;
mod view3d;
mod voxel;

// The launcher's look, shared as one file (a binary crate cannot be a dependency).
#[path = "../../launcher/src/theme.rs"]
#[allow(dead_code)]
mod theme;

use std::path::PathBuf;
use std::time::SystemTime;

use eframe::egui::{self, Color32, RichText};
use mc_worldgen_config::{preset, BaseKind, GenConfig, WorldgenConfig, PRESETS};
use serde_json::Value;

use model::{gen_value, Editor};
use open::WorldSummary;
use schema::Page;
use ui_pages::{Cx, Op};

const VERSION: &str = env!("MC_VERSION");

fn main() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title(format!("World Studio - {VERSION}"))
        .with_inner_size([1280.0, 780.0])
        .with_min_inner_size([960.0, 560.0]);
    #[cfg(mcrs_window_icon)]
    let viewport = viewport.with_icon(egui::IconData { rgba: WINDOW_ICON_RGBA.to_vec(), width: 256, height: 256 });
    // (a test window: MC_NO_FOCUS=1, as bgproc.py sets it, opens the window without taking the focus)
    let viewport = if std::env::var_os("MC_NO_FOCUS").is_some() { viewport.with_active(false) } else { viewport };
    let options = eframe::NativeOptions { viewport, persist_window: std::env::var_os("MC_STUDIO_SHOT").is_none(), depth_buffer: 24, ..Default::default() };
    eframe::run_native("mc-world-studio", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

/// The window icon: the build's own art when the build had the icon directory (build-support/icon.rs), 256x256 RGBA8.
#[cfg(mcrs_window_icon)]
const WINDOW_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window-icon.rgba"));

/// Where the document came from.
enum Source {
    /// A preset, not saved yet.
    Untitled(String),
    Pack(PathBuf),
    World(Box<WorldSummary>),
    /// A running server's world gen (live mode): the active version's config when the connection came up.
    Live(Box<LiveSource>),
}

/// What the window shows of the server it is connected to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveSource {
    name: String,
    seed: i64,
    folder: PathBuf,
}

/// What waits for an answer to "discard the unsaved changes?".
#[derive(Clone, Debug, PartialEq)]
enum Action {
    NewPreset(String),
    OpenPack,
    OpenWorld,
    /// Pick a server folder and connect to its admin socket.
    PickServer,
    /// A stored version of the connected server (number, config) into the editor.
    LoadVersion(u32, Box<WorldgenConfig>),
    Close,
}

struct App {
    editor: Editor,
    source: Source,
    page: Page,
    /// The vanilla document of the open config's base (what the "vanilla" column shows).
    vanilla: (BaseKind, Value),
    tex: theme::Textures,
    dark: bool,
    applied_dark: Option<bool>,
    /// (ok, text) of the last thing that happened.
    message: Option<(bool, String)>,
    confirm: Option<Action>,
    allow_close: bool,
    last_title: String,
    /// MC_STUDIO_SHOT=file.png: save a screenshot of the window after a moment and close (for checking the layout).
    shot: Option<(PathBuf, u32)>,
    /// The 2D seed map of the preview pane (WG-B2).
    map: map_ui::MapView,
    /// The 3D view of the preview pane (WG-B3) and which of the two is showing.
    view3d: view3d::View3d,
    tab: PreviewTab,
    /// The connection to a running server (WG-B5), if any.
    live: Option<live::Live>,
    /// MC_STUDIO_SET edits that wait for the connection (the first document replaces whatever was there).
    deferred_sets: Option<String>,
    /// MC_STUDIO_LIVE=publish|activate: once connected, publish the document (and activate it).
    live_hook: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PreviewTab {
    Map,
    View3d,
}

fn vanilla_for(base: BaseKind) -> (BaseKind, Value) {
    (base, gen_value(&GenConfig::vanilla(base)))
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let cfg = WorldgenConfig::vanilla();
        if std::env::var_os("MC_STUDIO_SHOT").is_some() {
            // a screenshot never starts from the scroll positions the last window closed with
            ctx.memory_mut(|m| m.data.clear());
        }
        let mut app = Self {
            vanilla: vanilla_for(cfg.base),
            editor: Editor::new(cfg),
            source: Source::Untitled("vanilla".into()),
            page: Page::Biomes,
            tex: theme::Textures::new(ctx),
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            tab: PreviewTab::Map,
            live: None,
            deferred_sets: None,
            live_hook: None,
        };
        app.map.start_from_env();
        app.view3d.start_from_env();
        if std::env::var("MC_STUDIO_TAB").is_ok_and(|t| t.eq_ignore_ascii_case("3d")) {
            app.tab = PreviewTab::View3d;
        }
        app.start_from_env(ctx);
        app
    }

    /// For screenshots and live checks: MC_STUDIO_PRESET=<id>, MC_STUDIO_WORLD=<folder>, MC_STUDIO_PACK=<file>,
    /// MC_STUDIO_SET="path=json;path=json" (edits), MC_STUDIO_PAGE=<page title>, MC_STUDIO_SHOT=<png>, MC_STUDIO_LIGHT=1.
    fn start_from_env(&mut self, ctx: &egui::Context) {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(id) = var("MC_STUDIO_PRESET") {
            self.new_from_preset(&id);
        }
        if let Some(w) = var("MC_STUDIO_WORLD") {
            self.load_world(PathBuf::from(w));
        }
        if let Some(p) = var("MC_STUDIO_PACK") {
            self.load_pack(PathBuf::from(p));
        }
        // live mode: `--server <folder or admin.json>` (the Server Manager's button) or MC_STUDIO_SERVER
        let args: Vec<String> = std::env::args().collect();
        let server_arg = args.iter().position(|a| a == "--server").and_then(|i| args.get(i + 1).cloned()).or_else(|| var("MC_STUDIO_SERVER"));
        if let Some(server) = server_arg {
            self.connect_server(ctx, PathBuf::from(server));
        }
        if let Some(sets) = var("MC_STUDIO_SET") {
            if self.live.is_some() {
                self.deferred_sets = Some(sets);
            } else {
                self.apply_env_sets(&sets);
            }
        }
        self.live_hook = var("MC_STUDIO_LIVE").map(|v| v.eq_ignore_ascii_case("activate"));
        if let Some(name) = var("MC_STUDIO_PAGE") {
            if let Some(p) = Page::ALL.into_iter().find(|p| p.title().eq_ignore_ascii_case(&name)) {
                self.page = p;
            }
        }
        if var("MC_STUDIO_LIGHT").is_some() {
            self.dark = false;
        }
        if let Some(p) = var("MC_STUDIO_SHOT") {
            self.shot = Some((PathBuf::from(p), 0));
        }
    }

    /// MC_STUDIO_SET="path=json;path=json".
    fn apply_env_sets(&mut self, sets: &str) {
        for item in sets.split(';') {
            if let Some((path, json)) = item.split_once('=') {
                match serde_json::from_str::<Value>(json) {
                    Ok(v) => {
                        if let Err(e) = self.editor.set(path.trim(), v, 0.0) {
                            self.message = Some((false, e));
                        }
                    }
                    Err(e) => self.message = Some((false, format!("MC_STUDIO_SET {path}: {e}"))),
                }
            }
        }
    }

    /// Live mode: start connecting to the server whose admin.json is at / inside `path`. The document is replaced when the connection is up.
    fn connect_server(&mut self, ctx: &egui::Context, path: PathBuf) {
        match live::Live::connect(&path, ctx.clone()) {
            Ok(l) => {
                self.message = Some((true, format!("Connecting to the server in {} ...", path.display())));
                self.live = Some(l);
            }
            Err(e) => self.message = Some((false, e)),
        }
    }

    /// The connection's news, once a frame.
    fn poll_live(&mut self, ctx: &egui::Context) {
        let Some(live) = self.live.as_mut() else { return };
        let folder = live.folder.clone();
        for out in live.poll() {
            match out {
                live::Out::Connected(info, cfg) => {
                    let name = info.level_name.clone();
                    self.replace(*cfg, Source::Live(Box::new(LiveSource { name: name.clone(), seed: info.seed, folder: folder.clone() })));
                    self.message = Some((true, format!("Connected to '{name}': the active version (#{}) is open.", info.active)));
                    if let Some(sets) = self.deferred_sets.take() {
                        self.apply_env_sets(&sets);
                    }
                    if let (Some(activate), Some(live)) = (self.live_hook.take(), self.live.as_mut()) {
                        let cfg = Box::new(self.editor.cfg().clone());
                        live.send(live::Cmd::Publish { cfg, activate });
                    }
                }
                live::Out::Fetched(n, cfg) => self.request(ctx, Action::LoadVersion(n, cfg)),
            }
        }
        // a document the server has stored as a version has nothing to lose: not "modified"
        if self.editor.dirty() && self.live.as_ref().is_some_and(|l| l.version_of(self.editor.hash()).is_some()) {
            self.editor.mark_saved();
        }
    }

    fn replace(&mut self, cfg: WorldgenConfig, source: Source) {
        if self.vanilla.0 != cfg.base {
            self.vanilla = vanilla_for(cfg.base);
        }
        self.editor = Editor::new(cfg);
        self.source = source;
    }

    fn new_from_preset(&mut self, id: &str) {
        match preset(id) {
            Some(cfg) => {
                self.replace(cfg, Source::Untitled(id.to_string()));
                self.message = Some((true, format!("New config from the preset '{id}'.")));
            }
            None => self.message = Some((false, format!("No preset '{id}'."))),
        }
    }

    fn load_pack(&mut self, path: PathBuf) {
        match model::load_pack(&path) {
            Ok(cfg) => {
                let problems = cfg.validate().len();
                self.message = Some((problems == 0, if problems == 0 { format!("Opened {}.", path.display()) } else { format!("Opened {} with {problems} problem(s) to fix.", path.display()) }));
                self.replace(cfg, Source::Pack(path));
            }
            Err(e) => self.message = Some((false, e)),
        }
    }

    fn load_world(&mut self, folder: PathBuf) {
        match open::open_world(&folder, SystemTime::now()) {
            Ok((summary, cfg)) => {
                let held = summary.lock.is_held();
                self.message = Some((!held, if held { "The game has this world open: read-only.".to_string() } else { format!("Opened the world '{}'.", summary.name) }));
                self.replace(cfg, Source::World(Box::new(summary)));
            }
            Err(e) => self.message = Some((false, e)),
        }
    }

    fn read_only(&self) -> bool {
        matches!(&self.source, Source::World(s) if s.lock.is_held())
    }

    fn request(&mut self, ctx: &egui::Context, action: Action) {
        if self.editor.dirty() {
            self.confirm = Some(action);
        } else {
            self.perform(ctx, action);
        }
    }

    fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::NewPreset(id) => self.new_from_preset(&id),
            Action::OpenPack => {
                if let Some(p) = rfd::FileDialog::new().set_title("Open a config pack").add_filter("Config pack (JSON)", &["json"]).pick_file() {
                    self.load_pack(p);
                }
            }
            Action::OpenWorld => {
                if let Some(p) = rfd::FileDialog::new().set_title("Open a world folder").pick_folder() {
                    self.load_world(p);
                }
            }
            Action::PickServer => {
                if let Some(p) = rfd::FileDialog::new().set_title("Pick the server folder (the one with server.properties)").pick_folder() {
                    self.connect_server(ctx, p);
                }
            }
            Action::LoadVersion(n, cfg) => {
                let source = match &self.source {
                    Source::Live(l) => Source::Live(l.clone()),
                    _ => Source::Untitled(format!("server version {n}")),
                };
                self.message = Some((true, format!("Opened version {n} of the server.")));
                self.replace(*cfg, source);
            }
            Action::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn save(&mut self) {
        match &self.source {
            Source::Pack(path) => {
                let path = path.clone();
                self.save_to(path);
            }
            _ => self.save_as(),
        }
    }

    fn save_as(&mut self) {
        let stem: String = self.editor.cfg().name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
        let dialog = rfd::FileDialog::new().set_title("Save the config pack").add_filter("Config pack (JSON)", &["json"]).set_file_name(format!("{stem}.json"));
        if let Some(path) = dialog.save_file() {
            self.save_to(path);
        }
    }

    fn save_to(&mut self, path: PathBuf) {
        match model::save_pack(&path, self.editor.cfg()) {
            Ok(()) => {
                self.editor.mark_saved();
                self.message = Some((true, format!("Saved {} (hash {}).", path.display(), self.editor.hash())));
                self.source = Source::Pack(path);
            }
            Err(e) => self.message = Some((false, format!("Not saved: {e}"))),
        }
    }

    fn source_text(&self) -> String {
        match &self.source {
            Source::Untitled(id) => format!("the preset '{id}' (not saved yet)"),
            Source::Pack(p) => p.display().to_string(),
            Source::World(w) => format!("world '{}' ({})", w.name, w.config_source),
            Source::Live(l) => format!("the server of '{}' ({})", l.name, l.folder.file_name().map_or_else(|| l.folder.display().to_string(), |n| n.to_string_lossy().into_owned())),
        }
    }

    fn apply(&mut self, ops: Vec<Op>, now: f64) {
        if self.read_only() {
            return;
        }
        for op in ops {
            let result = match op {
                Op::Set(path, v) => self.editor.set(&path, v, now).map(|_| ()),
                Op::Many(edits, key) => self.editor.set_many(&edits, &key, now).map(|_| ()),
            };
            if let Err(e) = result {
                self.message = Some((false, format!("Not changed: {e}")));
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let typing = ctx.egui_wants_keyboard_input();
        let (save, redo, redo_y, undo) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::S)),
                !typing && i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)),
                !typing && i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y)),
                !typing && i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z)),
            )
        });
        if save {
            self.save();
        }
        if (redo || redo_y) && !self.read_only() {
            self.editor.redo();
        } else if undo && !self.read_only() {
            self.editor.undo();
        }
    }

    /// The screenshot hook (MC_STUDIO_SHOT): a frame after a moment, written as a PNG, then the window closes.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let map_settled = (if self.tab == PreviewTab::View3d { self.view3d.settled() } else { self.map.settled() }) && self.live.as_ref().is_none_or(|l| l.settled());
        let Some((path, asked)) = self.shot.as_mut() else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let delay: f64 = std::env::var("MC_STUDIO_SHOT_DELAY").ok().and_then(|d| d.parse().ok()).unwrap_or(2.0);
        if ctx.input(|i| i.time) > delay && *asked == 0 && (map_settled || ctx.input(|i| i.time) > delay + 30.0) {
            *asked = 1;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None })
        });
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
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let now = ctx.input(|i| i.time);

        // closing with unsaved changes asks first
        if ctx.input(|i| i.viewport().close_requested()) && self.editor.dirty() && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Action::Close);
        }
        let title = format!("World Studio - {}{} - {}", self.editor.cfg().name, if self.editor.dirty() { " *" } else { "" }, VERSION);
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        self.shortcuts(ctx);
        self.poll_live(ctx);

        let p = theme::palette(self.dark);
        if self.applied_dark != Some(p.dark) {
            theme::apply(ctx, p);
            self.applied_dark = Some(p.dark);
        }

        egui::Panel::top("header").exact_size(52.0).frame(egui::Frame::NONE).show(ui, |ui| {
            theme::header(ui, &self.tex, p, &format!("World Studio - {VERSION}"));
        });
        egui::Panel::bottom("status").exact_size(24.0).frame(egui::Frame::NONE).show(ui, |ui| {
            theme::status_bar(ui, &self.tex, p);
            self.status_bar(ui);
        });

        let mut ops = Vec::new();
        let mut action = None;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            theme::backdrop(ui, &self.tex, p);
            let full = ui.max_rect();
            let panel = egui::Rect::from_min_max(egui::pos2(full.min.x + 12.0, full.min.y + 22.0), egui::pos2(full.max.x - 12.0, full.max.y - 10.0));
            ui.painter().extend(theme::panel_shapes(p, panel, None));
            let inner = panel.shrink(theme::MARGIN);

            let top = egui::Rect::from_min_size(inner.min, egui::vec2(inner.width(), 62.0));
            let mut tb = ui.new_child(egui::UiBuilder::new().max_rect(top));
            action = self.toolbar(&mut tb);

            let body = egui::Rect::from_min_max(egui::pos2(inner.min.x, top.max.y + 6.0), inner.max);
            let left_w = 188.0;
            let right_w = if self.map.wide() || self.tab == PreviewTab::View3d { (body.width() * 0.6).clamp(300.0, 900.0) } else { (body.width() * 0.32).clamp(240.0, 460.0) };
            let left = egui::Rect::from_min_size(body.min, egui::vec2(left_w, body.height()));
            let right = egui::Rect::from_min_max(egui::pos2(body.max.x - right_w, body.min.y), body.max);
            let mid = egui::Rect::from_min_max(egui::pos2(left.max.x + 14.0, body.min.y), egui::pos2(right.min.x - 14.0, body.max.y));

            let read_only = self.read_only();
            let cx = Cx { cur: self.editor.doc(), vanilla: &self.vanilla.1, issues: self.editor.issues(), read_only };

            let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left));
            if let Some(page) = Self::page_list(&mut lui, self.page, &cx) {
                self.page = page;
            }

            // live mode: the server panel on top of the pages
            let mut pages = mid;
            if let Some(live) = self.live.as_mut() {
                let h = (mid.height() * 0.45).clamp(180.0, 380.0);
                let panel_rect = egui::Rect::from_min_size(mid.min, egui::vec2(mid.width(), h));
                pages = egui::Rect::from_min_max(egui::pos2(mid.min.x, panel_rect.max.y + 10.0), mid.max);
                let mut lvui = ui.new_child(egui::UiBuilder::new().max_rect(panel_rect));
                let (cfg, hash, valid) = (self.editor.cfg(), self.editor.hash(), self.editor.issues().is_empty());
                egui::ScrollArea::vertical().id_salt("live-panel").auto_shrink([false, false]).show(&mut lvui, |ui| live.panel(ui, cfg, hash, valid));
                let rule = if p.dark { Color32::from_gray(90) } else { Color32::from_rgb(170, 165, 155) };
                ui.painter().line_segment([egui::pos2(mid.min.x, panel_rect.max.y + 5.0), egui::pos2(mid.max.x, panel_rect.max.y + 5.0)], egui::Stroke::new(1.0, rule));
            }
            let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(pages));
            if let Some(page) = Self::middle(&mut mui, self.page, &cx, &mut ops) {
                self.page = page;
            }

            let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right));
            Self::preview(&mut self.map, &mut self.view3d, &mut self.tab, &self.source, &self.editor, &mut rui, &cx);

            // thin rules between the columns
            let rule = if p.dark { Color32::from_gray(90) } else { Color32::from_rgb(170, 165, 155) };
            for x in [left.max.x + 7.0, right.min.x - 7.0] {
                ui.painter().line_segment([egui::pos2(x, body.min.y), egui::pos2(x, body.max.y)], egui::Stroke::new(1.0, rule));
            }
        });

        self.apply(ops, now);
        if let Some(a) = action {
            self.request(ctx, a);
        }
        self.dialogs(ctx);
        self.screenshot(ctx);
    }
}

impl App {
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            let grey = Color32::from_gray(190);
            let small = |t: String, c: Color32| RichText::new(t).small().color(c);
            let dirty = self.editor.dirty();
            ui.label(small(if dirty { "Unsaved changes".into() } else { "Saved".into() }, if dirty { Color32::from_rgb(230, 180, 60) } else { Color32::from_rgb(130, 210, 90) }));
            ui.label(small("|".into(), Color32::from_gray(110)));
            let hash = ui.add(egui::Label::new(small(format!("Config hash {}", self.editor.hash()), grey)).sense(egui::Sense::click()));
            if hash.on_hover_text("The content hash of this config (the version stamp). Click to copy.").clicked() {
                ui.ctx().copy_text(self.editor.hash().to_string());
            }
            ui.label(small("|".into(), Color32::from_gray(110)));
            let n = self.editor.issues().len();
            if n == 0 {
                ui.label(small("No problems".into(), Color32::from_rgb(130, 210, 90)));
            } else {
                ui.label(small(format!("{n} problem{}", if n == 1 { "" } else { "s" }), Color32::from_rgb(255, 130, 130)));
            }
            if let Some((ok, text)) = &self.message {
                ui.label(small("|".into(), Color32::from_gray(110)));
                ui.label(small(text.clone(), if *ok { grey } else { Color32::from_rgb(255, 130, 130) }));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                for (dark, label) in [(true, "Dark"), (false, "Light")] {
                    let on = self.dark == dark;
                    let text = RichText::new(label).small().color(if on { Color32::WHITE } else { Color32::from_gray(150) });
                    let text = if on { text.underline() } else { text };
                    if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.dark = dark;
                    }
                }
                ui.label(small("Look:".into(), Color32::from_gray(150)));
            });
        });
    }

    /// File actions, undo / redo, and the document line (name, base, hash). Returns an action that needs the "discard?" check.
    fn toolbar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let now = ui.input(|i| i.time);
        ui.horizontal(|ui| {
            if ui.button("Open world ...").on_hover_text("Open a world folder: its worldgen config, or the vanilla config of its generator type").clicked() {
                action = Some(Action::OpenWorld);
            }
            if ui.button("Open pack ...").on_hover_text("Open a config pack (JSON)").clicked() {
                action = Some(Action::OpenPack);
            }
            if self.live.is_some() {
                if ui.button("Disconnect").on_hover_text("Close the connection to the server; the document stays open").clicked() {
                    self.live = None;
                    self.message = Some((true, "Disconnected.".to_string()));
                }
            } else if ui.button("Connect to server ...").on_hover_text("Connect to a running server with the worldgen extension on (its folder holds worldgen/admin.json): publish and activate configs live").clicked() {
                action = Some(Action::PickServer);
            }
            egui::ComboBox::from_id_salt("preset").selected_text("New from preset").width(150.0).show_ui(ui, |ui| {
                for info in PRESETS {
                    if ui.selectable_label(false, info.title).on_hover_text(info.description).clicked() {
                        action = Some(Action::NewPreset(info.id.to_string()));
                    }
                }
            });
            ui.separator();
            if ui.add_enabled(self.editor.can_undo() && !self.read_only(), egui::Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                self.editor.undo();
            }
            if ui.add_enabled(self.editor.can_redo() && !self.read_only(), egui::Button::new("Redo")).on_hover_text("Ctrl+Y or Ctrl+Shift+Z").clicked() {
                self.editor.redo();
            }
            ui.separator();
            let valid = self.editor.issues().is_empty();
            let save = ui.add_enabled(valid && (self.editor.dirty() || !matches!(self.source, Source::Pack(_))), egui::Button::new("Save pack"));
            let save = if valid { save.on_hover_text("Write the canonical config JSON (Ctrl+S)") } else { save.on_disabled_hover_text("Fix the problems first: a pack with problems would not load") };
            if save.clicked() {
                self.save();
            }
            if ui.add_enabled(valid, egui::Button::new("Save as ...")).clicked() {
                self.save_as();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Name");
            let mut name = self.editor.cfg().name.clone();
            if ui.add(egui::TextEdit::singleline(&mut name).desired_width(200.0)).changed() {
                self.editor.set_name(&name, now);
            }
            ui.label(RichText::new(format!("base {}", self.editor.cfg().base.name())).weak());
            ui.label(RichText::new(if self.editor.dirty() { "  * modified" } else { "" }).color(ui.visuals().warn_fg_color));
            ui.label(RichText::new(format!("  from {}", self.source_text())).weak());
        });
        if let Source::World(w) = &mut self.source {
            ui.horizontal(|ui| {
                ui.weak(format!("Seed {}   generator {}", w.seed, w.generator));
                if let open::Lock::Held(why) = &w.lock {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Read-only: {why}."));
                    if ui.small_button("Check again").clicked() {
                        w.lock = open::lock_state(&w.folder, SystemTime::now());
                    }
                }
                for n in &w.notes {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
            });
        }
        action
    }

    /// The page list. Returns the page picked.
    fn page_list(ui: &mut egui::Ui, current: Page, cx: &Cx) -> Option<Page> {
        let mut picked = None;
        let accent = theme::palette(ui.visuals().dark_mode).heading;
        theme::heading(ui, "Pages");
        for page in Page::ALL {
            let (changed, problems) = ui_pages::page_stats(page, cx);
            let mut text = RichText::new(page.title());
            // (the selected row keeps the selection's own text colour: green on green does not read)
            if page != current {
                if problems > 0 {
                    text = text.color(ui.visuals().error_fg_color);
                } else if changed > 0 {
                    text = text.color(accent);
                }
            }
            ui.horizontal(|ui| {
                if ui.selectable_label(page == current, text).clicked() {
                    picked = Some(page);
                }
                let mut parts = Vec::new();
                if changed > 0 {
                    parts.push(format!("{changed} changed"));
                }
                if problems > 0 {
                    parts.push(format!("{problems} problem{}", if problems == 1 { "" } else { "s" }));
                }
                let badge = parts.join(", ");
                if !badge.is_empty() {
                    ui.weak(RichText::new(badge).small());
                }
            });
        }
        picked
    }

    /// The problem list and the current page. Returns a page to jump to.
    fn middle(ui: &mut egui::Ui, page: Page, cx: &Cx, ops: &mut Vec<Op>) -> Option<Page> {
        let mut jump = None;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            if !cx.issues.is_empty() {
                let title = RichText::new(format!("{} problem{} to fix", cx.issues.len(), if cx.issues.len() == 1 { "" } else { "s" })).strong().color(ui.visuals().error_fg_color);
                egui::CollapsingHeader::new(title).id_salt("problems").default_open(true).show(ui, |ui| {
                    for issue in cx.issues.iter().take(40) {
                        ui.horizontal(|ui| {
                            ui.colored_label(ui.visuals().error_fg_color, issue.to_string());
                            if let Some(target) = ui_pages::page_of_issue(&issue.path) {
                                if target != page && ui.small_button(format!("Go to {}", target.title())).clicked() {
                                    jump = Some(target);
                                }
                            }
                        });
                    }
                    if cx.issues.len() > 40 {
                        ui.weak(format!("... and {} more", cx.issues.len() - 40));
                    }
                });
            }
            ui_pages::show_page(ui, page, cx, ops);
        });
        jump
    }

    /// The preview pane: the 2D seed map (WG-B2) or the 3D view (WG-B3), and a summary of the changes.
    fn preview(map: &mut map_ui::MapView, v3: &mut view3d::View3d, tab: &mut PreviewTab, source: &Source, editor: &Editor, ui: &mut egui::Ui, cx: &Cx) {
        // the heading and the tabs stay put; the tab's content scrolls under them
        theme::heading(ui, "Preview");
        ui.horizontal(|ui| {
            ui.selectable_value(tab, PreviewTab::Map, "Seed map");
            ui.selectable_value(tab, PreviewTab::View3d, "3D view").on_hover_text("The real terrain and decoration of the seed around the spot picked on the map");
            if *tab == PreviewTab::Map && map.picked().is_some() && ui.small_button("Show the picked spot in 3D").clicked() {
                *tab = PreviewTab::View3d;
            }
        });
        egui::ScrollArea::vertical().id_salt("preview").auto_shrink([false, false]).show(ui, |ui| {
            let world_seed = match source {
                Source::World(w) => Some(w.seed),
                Source::Live(l) => Some(l.seed),
                _ => None,
            };
            map.area_chunks = if *tab == PreviewTab::Map && map.picked().is_some() { v3.region_chunks() } else { 0 };
            // both tabs keep following the document, so switching is instant
            let input = map_ui::MapInput { gen: &editor.cfg().gen, hash: editor.hash(), valid: editor.issues().is_empty(), world_seed };
            match *tab {
                PreviewTab::Map => map.show(ui, &input),
                PreviewTab::View3d => {
                    map.follow(&input, ui.ctx());
                    v3.show(
                        ui,
                        &view3d::Input { gen: input.gen, hash: input.hash, valid: input.valid, seed: map.seed(), pick: map.picked(), map_centre: map.centre_block() },
                    );
                }
            }
            ui.add_space(8.0);
            Self::change_summary(source, ui, cx);
        });
    }

    fn change_summary(source: &Source, ui: &mut egui::Ui, cx: &Cx) {
        let dark = ui.visuals().dark_mode;
        let mut total = 0;
        let mut lines = Vec::new();
        for page in Page::ALL {
            let (changed, _) = ui_pages::page_stats(page, cx);
            if changed > 0 {
                total += changed;
                lines.push(format!("{}: {changed}", page.title()));
            }
        }
        theme::section(ui, theme::palette(dark), "Changes");
        if total == 0 {
            ui.label("Nothing differs from vanilla.");
        } else {
            ui.label(format!("{total} value{} differ from vanilla", if total == 1 { "" } else { "s" }));
            for l in lines {
                ui.weak(l);
            }
        }
        if let Source::World(w) = source {
            ui.add_space(6.0);
            ui.label(format!("World '{}'", w.name));
            ui.weak(format!("seed {}   {}", w.seed, w.generator));
        }
        if let Source::Live(l) = source {
            ui.add_space(6.0);
            ui.label(format!("Server world '{}'", l.name));
            ui.weak(format!("seed {}", l.seed));
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm.clone() else { return };
        let mut done = None;
        egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("'{}' has changes that are not saved. Discard them?", self.editor.cfg().name));
            ui.horizontal(|ui| {
                if ui.button("Discard").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        match done {
            Some(true) => {
                self.confirm = None;
                self.perform(ctx, action);
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_app_state_follows_the_document() {
        let mut app = App {
            vanilla: vanilla_for(BaseKind::VanillaDefault),
            editor: Editor::new(WorldgenConfig::vanilla()),
            source: Source::Untitled("vanilla".into()),
            page: Page::Biomes,
            tex: theme::Textures::new(&egui::Context::default()),
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            tab: PreviewTab::Map,
            live: None,
            deferred_sets: None,
            live_hook: None,
        };
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
        assert!(app.editor.dirty());
        // a preset swaps the document and the vanilla column's base
        app.new_from_preset("vanilla-large-biomes");
        assert_eq!(app.vanilla.0, BaseKind::VanillaLargeBiomes);
        assert!(!app.editor.dirty());
        assert_eq!(app.vanilla.1["layers"]["zoom_count"], json!(6));
        // an edit that does not fit its type leaves the document alone and says so
        let hash = app.editor.hash().to_string();
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!("x"))], 1.0);
        assert_eq!(app.editor.hash(), hash);
        assert!(matches!(&app.message, Some((false, m)) if m.contains("Not changed")));
        app.new_from_preset("no-such-preset");
        assert!(matches!(&app.message, Some((false, _))));
    }

    #[test]
    fn a_world_the_game_holds_is_read_only() {
        let mut app = App {
            vanilla: vanilla_for(BaseKind::VanillaDefault),
            editor: Editor::new(WorldgenConfig::vanilla()),
            source: Source::World(Box::new(WorldSummary {
                folder: PathBuf::from("w"),
                name: "w".into(),
                seed: 1,
                generator: "default".into(),
                lock: open::Lock::Held("test".into()),
                config_source: "vanilla draft".into(),
                notes: Vec::new(),
            })),
            page: Page::Biomes,
            tex: theme::Textures::new(&egui::Context::default()),
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            tab: PreviewTab::Map,
            live: None,
            deferred_sets: None,
            live_hook: None,
        };
        assert!(app.read_only());
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
        assert!(!app.editor.dirty(), "no edit reaches a world the game holds");
    }

    #[test]
    fn a_live_connection_opens_the_active_version_and_a_stored_document_is_clean() {
        let tmp = tempfile::tempdir().unwrap();
        let _server = live::tests::fake_server(tmp.path(), true);
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(66))], 0.0);
        app.connect_server(&ctx, tmp.path().to_path_buf());
        let start = std::time::Instant::now();
        while !matches!(app.source, Source::Live(_)) {
            assert!(start.elapsed() < std::time::Duration::from_secs(10), "no connection: {:?}", app.message);
            app.poll_live(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // the active version replaced the document
        assert_eq!(app.editor.cfg().gen.terrain.sea_level, 63);
        assert!(!app.editor.dirty());
        assert!(app.source_text().contains("fake"));
        assert!(!app.read_only(), "a live document can be edited");
        // an edit makes it dirty; once the server holds it as a version it is clean again
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 1.0);
        assert!(app.editor.dirty());
        let cfg = Box::new(app.editor.cfg().clone());
        app.live.as_mut().unwrap().send(live::Cmd::Publish { cfg, activate: false });
        let start = std::time::Instant::now();
        while app.editor.dirty() {
            assert!(start.elapsed() < std::time::Duration::from_secs(10), "never clean");
            app.poll_live(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(app.editor.cfg().gen.terrain.sea_level, 70);
        // Disconnect keeps the document
        app.live = None;
        assert_eq!(app.editor.cfg().gen.terrain.sea_level, 70);
    }

    #[test]
    fn a_dirty_document_asks_before_it_is_replaced() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
        app.request(&ctx, Action::NewPreset("wild-caves".into()));
        assert_eq!(app.confirm, Some(Action::NewPreset("wild-caves".into())));
        assert_eq!(app.editor.cfg().gen.terrain.sea_level, 70, "not replaced yet");
        // clean documents are replaced at once
        app.editor.mark_saved();
        app.confirm = None;
        app.request(&ctx, Action::NewPreset("wild-caves".into()));
        assert!(app.confirm.is_none());
        assert_eq!(app.editor.cfg().gen.carvers.caves.rarity, 3);
    }
}
