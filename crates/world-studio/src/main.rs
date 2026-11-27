//! mc-world-studio: the app to look at and change the world generation config (world generation project, phase B).
//!
//! B1 (this slice): open a world folder or a config pack, start from a preset, edit every `GenConfig` value on generated
//! pages (value, vanilla value, range, reset, tooltip, problems), undo / redo, save a pack, show the config hash. Preview: the 2D
//! seed map (B2) and the 3D view (B3). Live mode (B5): connect to a running server's admin socket, publish / activate versions.

#![windows_subsystem = "windows"]

mod atlas3d;
mod builder;
mod camera;
mod caves2_ui;
mod caves_ui;
mod checks;
mod curve_ui;
mod flythrough;
mod framelog;
mod gizmo;
mod gradient;
mod gen3d;
mod farfeed;
mod farfield;
mod biome_preset;
mod biome_refs;
#[cfg(test)]
mod audit_b_tests;
mod regen_bench;
mod wheel;
mod blend_preview;
mod live;
mod look;
mod map;
mod mesh;
mod model3d;
mod map_ui;
mod model;
mod open;
mod ore_g1;
mod ore_stats;
mod pack_ui;
mod parts;
mod parts_ui;
mod profile;
mod region_pick;
mod schema;
mod shell;
mod survey;
mod entities_ui;
mod atmos_preview;
mod atmos_ui;
mod loot_ui;
mod sculpt;
mod stamps_ui;
mod strata_ui;
mod structures_ui;
mod decoration_ui;
mod tree_decor_ui;
mod block_preview;
mod tree_preview;
mod tree_shape_ui;
mod formations_ui;
mod features_ui;
mod feature_preview;
mod interior_ui;
mod knob_preview;
mod layers_panel;
mod rarity_ui;
mod shaping_ui;
mod side;
mod side_ui;
mod surface;
mod tweak;
mod ui_pages;
mod vertical;
mod view3d;
mod vk3d;
mod vkhost;
mod voxel;
#[cfg(test)]
mod exactness_fuzz;
mod content_ui;

mod dock;
mod draft;
mod inspector;
mod map_overlay;
mod problems;
mod start;
mod theme;
mod tools;
mod tour;

use std::path::PathBuf;
use std::time::SystemTime;

use egui::{self, Color32, RichText};
use mc_worldgen_config::{preset, BaseKind, GenConfig, WorldgenConfig, PRESETS};
use serde_json::Value;

use model::{gen_value, Editor};
use open::WorldSummary;
use schema::Page;
use shell::{Dest, Shell};
use ui_pages::{Cx, Op};

const VERSION: &str = env!("MC_VERSION");

/// The window's size: 1280 x 780, or MC_STUDIO_SIZE=<width>x<height> (screenshots of the 3D view want a bigger picture).
fn window_size() -> [f32; 2] {
    parse_size(std::env::var("MC_STUDIO_SIZE").ok().as_deref()).unwrap_or([1280.0, 780.0])
}

/// `1600x900` (also `1600 X 900` or `1600,900`) as a size; clamped to what the layout can hold.
fn parse_size(text: Option<&str>) -> Option<[f32; 2]> {
    let text = text?;
    let (w, h) = text.split_once(['x', 'X', ','])?;
    Some([w.trim().parse::<f32>().ok()?.clamp(960.0, 3840.0), h.trim().parse::<f32>().ok()?.clamp(560.0, 2160.0)])
}

fn main() {
    // (ST-REGEN: the regeneration bench runs headless and writes its numbers to a file; tools/scripts/studio_bench.py)
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--regen-bench") {
        regen_bench::run_cli(&args);
        return;
    }
    // (WG-PRESETS-C: where a preset's places are for a seed, headless; tools/scripts/presets3_shots.py)
    if args.iter().any(|a| a == "--survey") {
        survey::run_cli(&args);
        return;
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title(format!("World Studio - {VERSION}"))
        .with_inner_size(window_size())
        .with_min_inner_size([960.0, 560.0]);
    #[cfg(mcrs_window_icon)]
    let viewport = viewport.with_icon(egui::IconData { rgba: WINDOW_ICON_RGBA.to_vec(), width: 256, height: 256 });
    // (a test window: MC_NO_FOCUS=1, as bgproc.py sets it, opens the window without taking the focus)
    let viewport = if std::env::var_os("MC_NO_FOCUS").is_some() { viewport.with_active(false) } else { viewport };
    // (a screenshot and a run with MC_STUDIO_SIZE start from the defaults, not from what the last session left)
    let fresh = std::env::var_os("MC_STUDIO_SHOT").is_some() || std::env::var_os("MC_STUDIO_SIZE").is_some();
    let result = vkhost::run(viewport, fresh, move |ctx, storage| {
        let mut app = App::new(ctx);
        // (a screenshot starts from the defaults, not from what the last session left)
        if std::env::var_os("MC_STUDIO_SHOT").is_none() {
            app.restore_storage(storage);
        }
        Box::new(app)
    });
    if let Err(e) = result {
        eprintln!("mc-world-studio: {e}");
        // (a windows-subsystem exe has no stderr: without a Vulkan driver the user would see nothing; audit 2026-11-27 #3)
        let text = mc_update::sysutil::start_failure_text(mc_update::sysutil::GpuKind::Vulkan, &e.to_string());
        mc_update::sysutil::show_error_box("World Studio", &text);
        std::process::exit(1);
    }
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
    /// ST-SHELL: a file from the start screen's recent list.
    OpenRecent(start::Recent),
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
    dark: bool,
    applied_dark: Option<bool>,
    /// (ok, text) of the last thing that happened.
    message: Option<(bool, String)>,
    confirm: Option<Action>,
    allow_close: bool,
    last_title: String,
    /// S1: the recovery draft (written while something is modified, offered at the next start after a crash).
    draft: draft::DraftState,
    /// MC_STUDIO_FRAMELOG: the frame timings.
    framelog: Option<framelog::FrameLog>,
    /// MC_STUDIO_SHOT=file.png: save a screenshot of the window after a moment and close (for checking the layout).
    shot: Option<(PathBuf, u32)>,
    /// The 2D seed map of the preview pane (WG-B2).
    map: map_ui::MapView,
    /// The 3D view of the preview pane (WG-B3) and which of the two is showing.
    view3d: view3d::View3d,
    /// The side (X-Y) view of the preview pane (WG-E3).
    side: side_ui::SideView,
    /// The biome builder's test bed and isometric slice (WG-F3).
    builder: builder::BuilderView,
    /// The valid config of the frame as the height profiles of the shaping rows read it (hash, config); WG-F3.
    profile_gen: (String, std::sync::Arc<mc_worldgen_config::GenConfig>),
    /// The custom biomes (name, id) the opened world's registry already gave out (WG-E3: a new band biome skips them; audit B: re-read after every
    /// apply and publish, and a clash of a name or an id with the document is a problem on the biome's name).
    reg_names: Vec<(String, i32)>,
    tab: PreviewTab,
    /// WG-B4: opening a page switches the preview (tab, 3D view mode) to the one that shows the page's edits.
    follow_page: bool,
    /// The ore (index in the config's list) the ore view emphasises: the one last edited or picked.
    focus_ore: Option<usize>,
    /// WG-T1: the extra carver (deep?, index) whose handles the 3D caves view shows: the one picked with "Show handles in 3D" or last edited.
    gizmo_carver: Option<(bool, usize)>,
    /// The page of the last frame (a change of it is what the preview follows).
    last_page: Page,
    /// ST-LAYERS-UI: the document holds node graphs and the one-time migration prompt is still to be answered.
    layers_prompt: Option<layers_panel::Pending>,
    /// WG-B6: the fly-through in progress (a throw-away server and our game window), its last status, and "keep world".
    fly: Option<flythrough::Session>,
    fly_status: flythrough::Status,
    fly_keep: bool,
    /// The fly-through server's `view-distance` (the control of the Generate menu; saved in the studio's state): the client's render distance cannot pass it.
    fly_view_distance: i32,
    /// MC_STUDIO_FLY_SHOT=png: start a background fly-through at once (a test window that saves a picture), close when it is over.
    fly_shot: Option<PathBuf>,
    /// The connection to a running server (WG-B5), if any.
    live: Option<live::Live>,
    /// MC_STUDIO_SET edits that wait for the connection (the first document replaces whatever was there).
    deferred_sets: Option<String>,
    /// MC_STUDIO_LIVE=publish|activate: once connected, publish the document (and activate it).
    live_hook: Option<bool>,
    /// WG-UPG: the "Upgrade to deep & tall world" flow of an opened world (offline mode).
    upgrade: UpgradeUi,
    /// WG-QUICK: the opened world's config versions (read from its `worldgen/` folder) and the version "Activate previous" goes back to.
    wg: WorldWg,
    /// WG-F5: the export / import pack windows, and the author name typed last.
    pack: pack_ui::PackUi,
    pack_author: String,
    /// ST-3: the Pack page.
    pack_page: content_ui::PackPage,
    /// ST-4: the Structures page (schematics, their placement) and its preview tab.
    structs: structures_ui::StructuresPage,
    /// ST-5: the entity variants, their spawn rules and textures (the Entities, Spawns and Textures pages).
    ents: entities_ui::EntityContent,
    /// ST-6: the loot tables of the pack (the Loot page).
    loot: loot_ui::LootPage,
    /// ATM-5: the particles and atmosphere profiles of the pack (the Atmosphere page) and its preview tab.
    atmos: atmos_ui::AtmosPage,
    stamps: stamps_ui::StampsPage,
    /// Parts (`.mcpart`): the export / import windows and the last import.
    parts: parts_ui::PartsUi,
    /// MC_STUDIO_EXPORT_TO=<.mcwg>: once the map is drawn, export the open config (with the map as preview) there and close (a test of the export).
    export_to: Option<PathBuf>,
    /// ST-1: sidebar, search, dock size, history and help windows.
    shell: Shell,
    /// ST-ONBOARD: the Probe / Region / Ruler tools, the guided tour, and the advice of the Problems panel (per document hash).
    tools: tools::Tools,
    tour: tour::Tour,
    advice: (String, Vec<problems::Problem>),
}

/// The versions of an opened world folder (WG-QUICK).
#[derive(Default, Clone, Debug)]
struct WorldWg {
    /// (active number, [(number, hash)]); `None`: the world has no `worldgen/` folder yet.
    versions: Option<(u32, Vec<(u32, String)>)>,
    /// The version that was active before the last apply / activate.
    previous: Option<u32>,
}

impl WorldWg {
    fn read(folder: &std::path::Path) -> Self {
        Self { versions: mc_core::worldgen_upgrade::versions_of(folder), previous: None }
    }

    /// The version "Activate previous" goes to: the one active before the last change, else the newest below the active one.
    fn undo_target(&self) -> Option<u32> {
        let (active, all) = self.versions.as_ref()?;
        self.previous.filter(|p| p != active && all.iter().any(|(n, _)| n == p)).or_else(|| all.iter().map(|(n, _)| *n).filter(|n| n < active).max())
    }
}

/// What the backup-first dialog does to the opened world folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WorldOp {
    /// The one-way upgrade to the deep & tall range.
    Tall,
    /// WG-QUICK: custom world gen at the world's own height.
    Enable,
}

/// The upgrade of an opened world folder (`mc_core::worldgen_upgrade`): asked, then running on a worker thread (the result is the message).
#[derive(Default)]
/// S5: what the upgrade worker has sent, if anything; a worker that ended without an answer (it panicked) is an error.
fn upgrade_poll(rx: &std::sync::mpsc::Receiver<Result<String, String>>) -> Option<Result<String, String>> {
    match rx.try_recv() {
        Ok(r) => Some(r),
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("the upgrade stopped unexpectedly".to_string())),
    }
}

enum UpgradeUi {
    #[default]
    Idle,
    Asking(WorldOp),
    Working(std::sync::mpsc::Receiver<Result<String, String>>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PreviewTab {
    Map,
    View3d,
    /// The vertical cut coloured by biome (WG-E3).
    Side,
    /// The biome builder: the test bed and the isometric slice (WG-F3).
    Builder,
    /// ST-4: a village with the selected house forced in, or the selected structure, placed by the server's own code.
    Structures,
    /// ATM-5: the test bed with the biome atmosphere previewed live.
    Atmosphere,
}

/// The custom biomes (name, id) the source world's (or server's) `worldgen/biome_ids.json` has given out; none for a pack or a preset.
fn registry_names(source: &Source) -> Vec<(String, i32)> {
    registry_of(source).map(|r| r.entries().filter(|(_, id)| *id >= mc_worldgen_config::FIRST_CUSTOM_BIOME).map(|(n, id)| (n.to_string(), i32::from(id))).collect()).unwrap_or_default()
}

/// The biome registry (`worldgen/biome_ids.json`) of the source world or server; `None` for a pack, a preset or a world without the folder.
fn registry_of(source: &Source) -> Option<mc_worldgen_config::BiomeRegistry> {
    let dirs: Vec<PathBuf> = match source {
        Source::World(w) => vec![w.folder.join("worldgen")],
        Source::Live(l) => vec![l.folder.join("worldgen"), l.folder.join(&l.name).join("worldgen"), l.folder.join("world").join("worldgen")],
        _ => Vec::new(),
    };
    dirs.iter().find_map(|d| std::fs::read_to_string(d.join("biome_ids.json")).ok()).and_then(|t| mc_worldgen_config::BiomeRegistry::from_json(&t).ok())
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
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            draft: draft::DraftState::from_env(),
            framelog: framelog::FrameLog::from_env(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            side: side_ui::SideView::new(),
            builder: builder::BuilderView::new(),
            profile_gen: (String::new(), std::sync::Arc::new(mc_worldgen_config::GenConfig::default())),
            reg_names: Vec::new(),
            tab: PreviewTab::Map,
            follow_page: true,
            focus_ore: None,
            gizmo_carver: None,
            last_page: Page::Biomes,
            layers_prompt: None,
            fly: None,
            fly_status: flythrough::Status::Idle,
            fly_keep: false,
            fly_view_distance: flythrough::DEFAULT_VIEW_DISTANCE,
            fly_shot: None,
            live: None,
            deferred_sets: None,
            live_hook: None,
            upgrade: UpgradeUi::Idle,
            wg: WorldWg::default(),
            pack: pack_ui::PackUi::Idle,
            pack_author: String::new(),
            pack_page: content_ui::PackPage::default(),
            structs: structures_ui::StructuresPage::default(),
            ents: entities_ui::EntityContent::default(),
            loot: loot_ui::LootPage::default(),
            atmos: atmos_ui::AtmosPage::default(),
            stamps: stamps_ui::StampsPage::default(),
            parts: parts_ui::PartsUi::default(),
            export_to: None,
            shell: Shell::default(),
            tools: tools::Tools::default(),
            tour: tour::Tour::default(),
            advice: (String::new(), Vec::new()),
        };
        app.map.start_from_env();
        // (MC_STUDIO_WIDE asked for a wide map: the preview starts big)
        if app.map.wide() {
            app.shell.dock.layout.right = false;
        }
        app.view3d.start_from_env();
        app.side.start_from_env();
        app.builder.start_from_env();
        if std::env::var("MC_STUDIO_TAB").is_ok_and(|t| t.eq_ignore_ascii_case("builder")) {
            app.tab = PreviewTab::Builder;
        }
        if std::env::var("MC_STUDIO_TAB").is_ok_and(|t| t.eq_ignore_ascii_case("3d")) {
            app.tab = PreviewTab::View3d;
        }
        if std::env::var("MC_STUDIO_TAB").is_ok_and(|t| t.eq_ignore_ascii_case("side")) {
            app.tab = PreviewTab::Side;
        }
        app.start_from_env(ctx);
        // (the start screen opens when the studio is started by hand, not by a screenshot / test environment)
        app.shell.start_open = std::env::var_os("MC_STUDIO_START").is_some() || !std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("MC_STUDIO_") || k == "MC_NO_FOCUS");
        app.last_page = app.page;
        if let Some(png) = std::env::var_os("MC_STUDIO_FLY_SHOT").filter(|v| !v.is_empty()) {
            app.fly_shot = Some(PathBuf::from(png));
            app.start_fly();
        }
        app
    }

    /// The Fly through button: writes the draft into a throw-away world, starts the server and our game window on it.
    fn start_fly(&mut self) {
        if self.fly.is_some() || !self.editor.issues().is_empty() {
            return;
        }
        let mut tools = match flythrough::Tools::locate() {
            Ok(t) => t,
            Err(e) => {
                self.fly_status = flythrough::Status::Failed(e);
                return;
            }
        };
        tools.screenshot = self.fly_shot.clone();
        // the preview's seed and the picked spot of the map (else its centre)
        let (x, z) = self.map.picked().unwrap_or_else(|| self.map.centre_block());
        let draft = flythrough::Draft { cfg: self.editor.cfg(), seed: self.map.seed(), spawn: (x, z), deep: self.view3d.deep(), view_distance: flythrough::clamp_view_distance(self.fly_view_distance) };
        let spawner = Box::new(flythrough::RealSpawner { tools });
        match flythrough::Session::start(spawner, &std::env::temp_dir(), &draft, self.fly_keep, flythrough::Timing::default()) {
            Ok(s) => {
                self.fly_status = s.status();
                self.fly = Some(s);
            }
            Err(e) => self.fly_status = flythrough::Status::Failed(e),
        }
    }

    /// Follows the running fly-through: its status, and the end of it.
    fn poll_fly(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.fly else { return };
        self.fly_status = s.status();
        if self.fly_status.active() || !s.finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        self.fly = None;
        if self.fly_shot.is_some() {
            eprintln!("[studio] fly-through: {}", self.fly_status.text());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.allow_close = true;
        }
    }

    /// The ore list entry a path or a pointer names (`ores[3].count` -> 3).
    fn ore_index(path: &str) -> Option<usize> {
        path.strip_prefix("ores[")?.split_once(']')?.0.parse().ok()
    }

    /// The block id the ore view emphasises: the focused ore of the document, on the Ores page only.
    fn ore_focus_block(&self) -> Option<u8> {
        if self.page != Page::Ores {
            return None;
        }
        let i = self.focus_ore?;
        let id = model::get(self.editor.doc(), &format!("ores[{i}].block"))?.as_i64()?;
        u8::try_from(id).ok()
    }

    /// WG-F3: hands the shaping rows' height profiles the document of the frame (the last valid one while there are problems) and the preview seed.
    /// The folders the biome editor's "New from preset" looks in for the user's other packs: where the recent packs and the open one are.
    fn publish_pack_folders(&self, ctx: &egui::Context) {
        let current = if let Source::Pack(p) = &self.source { Some(p.clone()) } else { None };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for p in self.shell.recent.0.iter().filter(|r| r.kind == start::RecentKind::Pack).map(|r| &r.path).chain(current.iter()) {
            if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                if !dirs.iter().any(|x| x == d) {
                    dirs.push(d.to_path_buf());
                }
            }
        }
        biome_preset::publish_folders(ctx, biome_preset::PackFolders { dirs, current });
    }

    fn publish_profiles(&mut self, ctx: &egui::Context) {
        let valid = self.editor.issues().is_empty();
        if valid && self.profile_gen.0 != self.editor.hash() {
            self.profile_gen = (self.editor.hash().to_string(), std::sync::Arc::new(self.editor.cfg().gen.clone()));
        }
        let seed = self.builder.seed(self.map.seed());
        profile::publish(ctx, Some(profile::Published { gen: self.profile_gen.1.clone(), hash: self.profile_gen.0.clone(), seed, paused: !valid }));
    }

    /// A page was opened: with "follow the page" on, the preview switches to the view that shows its edits.
    fn follow_page_change(&mut self) {
        if self.page == self.last_page {
            return;
        }
        self.last_page = self.page;
        if !self.follow_page {
            return;
        }
        let w = self.page.wiring();
        match w.show {
            // (WG-F3) the Surface biomes page edits the biome the builder shows: opening it does not take the builder away
            tweak::Show::Map if self.tab == PreviewTab::Builder && self.page == Page::Surface => {}
            tweak::Show::Map => self.tab = PreviewTab::Map,
            tweak::Show::View3d => self.tab = PreviewTab::View3d,
            tweak::Show::Side => self.tab = PreviewTab::Side,
            tweak::Show::Keep => {}
        }
        self.view3d.set_mode(w.mode);
        if self.page == Page::Deep {
            // (the page is about what lies under the bedrock: the view reaches down there)
            self.view3d.set_deep(true);
        }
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
        // WG-F5 (screenshots): MC_STUDIO_IMPORT_PACK=<.mcwg> opens the import window on the pack; MC_STUDIO_EXPORT_PACK=1 opens the export one
        if let Some(p) = var("MC_STUDIO_IMPORT_PACK") {
            self.pack.start_import(ctx, std::path::Path::new(&p), registry_of(&self.source), self.editor.cfg());
        }
        self.export_to = var("MC_STUDIO_EXPORT_TO").map(PathBuf::from);
        if var("MC_STUDIO_EXPORT_PACK").is_some() {
            self.pack.start_export(self.editor.cfg(), &self.pack_author);
        }
        // live mode: `--server <folder or admin.json>` (the Server Manager's button) or MC_STUDIO_SERVER
        let args: Vec<String> = std::env::args().collect();
        let server_arg = args.iter().position(|a| a == "--server").and_then(|i| args.get(i + 1).cloned()).or_else(|| var("MC_STUDIO_SERVER"));
        if let Some(server) = server_arg {
            self.connect_server(ctx, PathBuf::from(server));
        }
        // (screenshots) MC_STUDIO_NEW_SURFACE=1: the "New surface biome" button pressed once (before MC_STUDIO_SET, whose paths can name it)
        if var("MC_STUDIO_NEW_SURFACE").is_some() {
            if let Some((op, _)) = surface::add_surface_biome(self.editor.doc(), &self.reg_names) {
                self.apply(vec![op], 0.0);
            }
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
            if let Some(p) = shell::page_by_name(&name) {
                self.page = p;
            } else if name.eq_ignore_ascii_case("atmosphere") {
                self.goto(Dest::Coming(shell::ATMOSPHERE_ENTRY));
                self.tab = PreviewTab::Atmosphere;
            }
        }
        // ATM-5 (screenshots): MC_STUDIO_ATMOS="preset=spore_forest;biome=Forest;time=18000;weather=rain;radius=3;bed=cam=fly,yaw=90" (see `AtmosPage::apply_spec`)
        if let Some(spec) = var("MC_STUDIO_ATMOS") {
            let info = atmos_ui::WorldInfo::of(self.editor.cfg());
            self.atmos.apply_spec(&spec, &info);
        }
        // ST-1 (screenshots): the search text, the changed-only filter, the help and history windows, the big preview
        if let Some(q) = var("MC_STUDIO_SEARCH") {
            self.shell.query = q;
        }
        self.shell.changed_only = var("MC_STUDIO_CHANGED_ONLY").is_some();
        self.shell.show_help = var("MC_STUDIO_HELP").is_some();
        if var("MC_STUDIO_HISTORY").is_some() {
            self.shell.open_bottom(dock::BottomTab::History);
        }
        if var("MC_STUDIO_BIG").is_some() {
            self.shell.dock.layout.right = false;
        }
        if let Some(name) = var("MC_STUDIO_WORKSPACE") {
            self.apply_workspace(&name);
        }
        if var("MC_STUDIO_PROBLEMS").is_some() {
            self.shell.open_bottom(dock::BottomTab::Problems);
        }
        self.shell.show_stats = var("MC_STUDIO_STATS").is_some();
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
                        } else if let Some(i) = Self::ore_index(path.trim()) {
                            self.focus_ore = Some(i);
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

    /// The fingerprints of the pack details and the four content pages now (the pack id counts as the one a build fixes, see `run_pack_action`).
    fn page_gens(&self) -> live::Gens {
        let id = if self.pack_page.id.trim().is_empty() { self.pack_page.effective_id() } else { self.pack_page.id.clone() };
        [self.pack_page.fingerprint_as(&id), self.ents.fingerprint(), self.loot.fingerprint(), self.atmos.fingerprint(), self.structs.fingerprint()]
    }

    /// What a publish / apply carried is in the world / on the server: the pages count as saved as they were when it was sent. Whatever was edited
    /// after stays modified (title `*`, the draft, the close question).
    fn mark_pages_saved_at(&mut self, g: live::Gens) {
        self.pack_page.mark_saved_at(g[0]);
        self.ents.mark_saved_at(g[1]);
        self.loot.mark_saved_at(g[2]);
        self.atmos.mark_saved_at(g[3]);
        self.structs.mark_saved_at(g[4]);
    }

    /// The pack details and the content pages are in a file (synchronous: nothing can change between the build and this).
    fn mark_pages_saved(&mut self) {
        self.pack_page.mark_saved();
        self.ents.mark_saved();
        self.loot.mark_saved();
        self.atmos.mark_saved();
        self.structs.mark_saved();
    }

    /// The connection's news, once a frame.
    fn poll_live(&mut self, ctx: &egui::Context) {
        let Some(live) = self.live.as_mut() else { return };
        let folder = live.folder.clone();
        let mut marked: Vec<live::Gens> = Vec::new();
        for out in live.poll() {
            match out {
                live::Out::Connected(info, cfg) => {
                    let name = info.level_name.clone();
                    let source = Source::Live(Box::new(LiveSource { name: name.clone(), seed: info.seed, folder: folder.clone() }));
                    // S8: edits made while "Connecting ..." ran are not replaced silently: the document stays and the person is asked
                    if self.editor.dirty() && self.live_hook.is_none() && self.deferred_sets.is_none() {
                        self.source = source;
                        self.reg_names = registry_names(&self.source);
                        self.confirm = Some(Action::LoadVersion(info.active, cfg));
                        self.message = Some((true, format!("Connected to '{name}'. Your edits were kept: open the server's active version (#{}) only if you want to drop them.", info.active)));
                        continue;
                    }
                    self.replace(*cfg, source);
                    self.message = Some((true, format!("Connected to '{name}': the active version (#{}) is open.", info.active)));
                    if let Some(sets) = self.deferred_sets.take() {
                        self.apply_env_sets(&sets);
                    }
                    if let (Some(activate), Some(live)) = (self.live_hook.take(), self.live.as_mut()) {
                        let cfg = Box::new(self.editor.cfg().clone());
                        if !live.send(live::Cmd::Publish { cfg, activate }) {
                            self.message = Some((false, "Not published: the connection to the server is gone.".into()));
                        }
                    }
                }
                live::Out::Fetched(n, cfg) => self.request(ctx, Action::LoadVersion(n, cfg)),
                // (a publish went through: the server's registry has the new biomes)
                live::Out::Done => self.reg_names = registry_names(&self.source),
                // what the Publish buttons sent is on the server now: the pages are saved (the title loses its `*`)
                live::Out::Published(g) => marked.push(g),
                live::Out::PublishFailed(why) => self.message = Some((false, format!("Not published: {why} The pages stay modified."))),
            }
        }
        for g in marked {
            self.mark_pages_saved_at(g);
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
        self.reg_names = registry_names(&source);
        self.source = source;
        self.layers_prompt = Some(layers_panel::pending(self.editor.doc())).filter(layers_panel::Pending::any);
        self.tools.reset();
    }

    /// The advice of the Problems panel for the document of the moment (worked out once per edit).
    fn refresh_advice(&mut self) {
        if self.advice.0 != self.editor.hash() {
            self.advice = (self.editor.hash().to_string(), problems::detect(self.editor.cfg(), self.editor.doc()));
        }
    }

    /// The tour asked for something on screen.
    fn tour_go(&mut self, target: tour::Target) {
        match target {
            tour::Target::StartScreen => self.shell.start_open = true,
            tour::Target::Page(p) => {
                self.shell.start_open = false;
                self.goto(Dest::Page(p));
            }
            tour::Target::Map => {
                self.shell.start_open = false;
                self.tab = PreviewTab::Map;
            }
            tour::Target::Problems => {
                self.shell.start_open = false;
                self.shell.open_bottom(dock::BottomTab::Problems);
            }
            tour::Target::Pack => {
                self.shell.start_open = false;
                self.goto(Dest::Coming(shell::PACK_ENTRY));
            }
        }
    }

    fn new_from_preset(&mut self, id: &str) {
        match preset(id) {
            Some(cfg) => {
                self.replace(cfg, Source::Untitled(id.to_string()));
                self.shell.start_open = false;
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
                self.shell.recent.push(start::RecentKind::Pack, &path);
                self.shell.start_open = false;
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
                self.wg = WorldWg::read(&folder);
                self.shell.recent.push(start::RecentKind::World, &folder);
                self.shell.start_open = false;
                self.replace(cfg, Source::World(Box::new(summary)));
            }
            Err(e) => self.message = Some((false, e)),
        }
    }

    /// WG-QUICK, "Apply to this world": the draft in the editor becomes a new immutable version of the closed world's config and the active one
    /// (the server's publish / activate path: the frontier of the existing chunks is taken, so chunks made later blend against them).
    fn apply_to_world(&mut self) {
        let Source::World(w) = &self.source else { return };
        if self.pack_page.busy() {
            self.message = Some((false, "Not applied: the pack is still being added to the world.".into()));
            return;
        }
        checks::invalidate();
        let folder = w.folder.clone();
        match mc_core::worldgen_upgrade::apply_config(&folder, self.editor.cfg(), false) {
            Ok(report) => {
                let previous = if report.unchanged { self.wg.previous } else { Some(report.previous) };
                self.editor.mark_saved();
                self.wg = WorldWg::read(&folder);
                self.wg.previous = previous;
                self.refresh_summary(&folder);
                // (the world's registry has the new biomes now: the next new biome skips their names and ids)
                self.reg_names = registry_names(&self.source);
                self.message = Some((true, report.summary()));
            }
            Err(e) => self.message = Some((false, format!("Not applied: {e}"))),
        }
    }

    /// ST-5: the biomes the Spawns page offers: the vanilla ones, then the config's custom ones (surface and band biomes).
    fn spawn_biomes(cfg: &mc_worldgen_config::WorldgenConfig) -> Vec<(i32, String)> {
        let mut v: Vec<(i32, String)> = mc_content::structures::StructureDef::vanilla_biomes().iter().map(|(id, n)| (*id, (*n).to_string())).collect();
        for b in &cfg.gen.band_biomes {
            v.push((b.id, if b.title.is_empty() { b.name.clone() } else { b.title.clone() }));
        }
        v
    }

    /// ST-5: the names of the config's biomes that have a `mobs` block.
    fn modified_biomes(cfg: &mc_worldgen_config::WorldgenConfig) -> Vec<String> {
        cfg.gen.band_biomes.iter().filter(|b| b.mobs.is_some()).map(|b| if b.title.is_empty() { b.name.clone() } else { b.title.clone() }).collect()
    }

    /// ST-3: one click on the Pack page.
    fn run_pack_action(&mut self, action: content_ui::PackAction) {
        use content_ui::PackAction as A;
        let world = match &self.source {
            Source::World(w) => Some(w.folder.clone()),
            _ => None,
        };
        let live_publish = matches!(action, A::Publish | A::PublishContent);
        let action_kind = if matches!(action, A::Apply) { ActionKind::Apply } else { ActionKind::Other };
        let (built, with_worldgen) = (matches!(action, A::Export | A::Apply | A::Publish | A::PublishContent), !matches!(action, A::PublishContent));
        let replace = self.replace_sections();
        let replace_keys: Vec<String> = replace.iter().map(|s| s.label().to_string()).collect();
        let pack_id = self.pack_page.effective_id();
        // (the pages as they are now: what the apply / publish below carries; later edits are not covered by it)
        let gens = self.page_gens();
        let build = |this: &Self, worldgen: bool| -> Result<mc_content::ContentPack, String> {
            let preview = this.map.snapshot_rgba().and_then(|(w, h, rgba)| pack_ui::encode_preview(w, h, &rgba, pack_ui::PREVIEW_SIDE));
            let mut structures = this.structs.pack_entries()?;
            structures.extend(this.ents.pack_entries()?);
            structures.extend(this.loot.pack_entries()?);
            structures.extend(this.atmos.pack_entries()?);
            content_ui::build_pack(&this.pack_page, this.editor.cfg(), preview, structures, worldgen)
        };
        let pick_pack = || rfd::FileDialog::new().set_title("Pick a content pack").add_filter("Content pack", &["mcsp", "mcwg"]).pick_file();
        let result: Result<String, String> = match action {
            A::Export => build(self, true).and_then(|pack| {
                let stem = mc_content::pack::slugify(&pack.manifest.name);
                match rfd::FileDialog::new().set_title("Export the pack").add_filter("Content pack", &[mc_content::EXTENSION]).set_file_name(format!("{stem}.{}", mc_content::EXTENSION)).save_file() {
                    Some(path) => mc_content::pack::write_file(&path, &pack).map(|()| format!("Exported {} ({}).", path.display(), pack.summary().describe())).map_err(|e| e.to_string()),
                    None => Ok("Export cancelled.".to_string()),
                }
            }),
            A::Apply => match (&world, build(self, true)) {
                (Some(w), Ok(pack)) => pack.to_bytes().map_err(|e| e.to_string()).map(|b| {
                    self.pack_page.start_apply(w.clone(), b, Some(replace.clone()), Some(gens));
                    "Applying the pack to the world ...".to_string()
                }),
                (_, Err(e)) => Err(e),
                (None, _) => Err("Open a world folder first.".into()),
            },
            A::AddFile => match (&world, pick_pack()) {
                (Some(w), Some(path)) => std::fs::read(&path).map_err(|e| e.to_string()).map(|b| {
                    self.pack_page.start_apply(w.clone(), b, None, None);
                    "Adding the pack to the world ...".to_string()
                }),
                (None, _) => Err("Open a world folder first.".into()),
                _ => Ok("Nothing picked.".into()),
            },
            A::Remove(file) => match &world {
                Some(w) => content_ui::ensure_closed(w).and_then(|()| mc_content::world::remove_pack(w, &file)).map(|_| format!("Removed {file}; a backup was made. The world keeps what it built.")),
                None => Err("Open a world folder first.".into()),
            },
            A::Move(file, delta) => match &world {
                Some(w) => content_ui::ensure_closed(w).and_then(|()| mc_content::world::move_pack(w, &file, delta)).map(|()| format!("Moved {file}.")),
                None => Err("Open a world folder first.".into()),
            },
            A::Toggle(file, on) => match &world {
                Some(w) => content_ui::ensure_closed(w).and_then(|()| mc_content::world::set_enabled(w, &file, on)).map(|()| format!("{file} is {}.", if on { "on" } else { "off" })),
                None => Err("Open a world folder first.".into()),
            },
            A::Restore => match &world {
                Some(w) => content_ui::ensure_closed(w).and_then(|()| mc_content::world::restore_latest(w)).map(|b| format!("Restored the backup {b}.")),
                None => Err("Open a world folder first.".into()),
            },
            A::Publish | A::PublishContent => build(self, with_worldgen).and_then(|pack| pack.to_bytes().map_err(|e| e.to_string())).and_then(|bytes| match self.live.as_mut() {
                Some(l) => {
                    // laid over the server's pack with this id: what this Studio does not define stays there
                    if l.send_marking(live::Cmd::PublishContent(bytes, Some(replace_keys)), gens) {
                        Ok("Publishing the pack to the server ...".to_string())
                    } else {
                        Err("Not connected to the server (the connection is lost).".into())
                    }
                }
                None => Err("Not connected to a server.".into()),
            }),
            A::PublishFile => match (self.live.as_mut(), pick_pack()) {
                (Some(l), Some(path)) => std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| {
                    if l.send(live::Cmd::PublishContent(b, None)) {
                        Ok("Publishing the pack to the server ...".to_string())
                    } else {
                        Err("Not connected to the server (the connection is lost).".to_string())
                    }
                }),
                (None, _) => Err("Not connected to a server.".into()),
                _ => Ok("Nothing picked.".into()),
            },
            A::RemoveLive(file) => match self.live.as_mut() {
                Some(l) => {
                    if l.send(live::Cmd::RemoveContent(file)) {
                        Ok("Removing the pack from the server ...".to_string())
                    } else {
                        Err("Not connected to the server (the connection is lost).".to_string())
                    }
                }
                None => Err("Not connected to a server.".into()),
            },
        };
        // what was built is now in a file / the world / on its way to the server: the pack keeps its id from here on, and the pages are saved
        // (an apply saves the pages when its worker thread answers: `poll_apply`)
        // (a live publish saves them when the server answers ok: `poll_live`; a failed one leaves them modified)
        // (the id is fixed when the build is sent, as `gens` assumed: an apply's answer saves the pages with it)
        if built && result.as_ref().is_ok_and(|t| t != "Export cancelled.") {
            if self.pack_page.id.trim().is_empty() {
                self.pack_page.id = pack_id;
            }
            if !live_publish && !matches!(action_kind, ActionKind::Apply) {
                self.mark_pages_saved();
            }
        }
        self.message = Some(match result {
            Ok(t) => (true, t),
            Err(e) => (false, e),
        });
        self.pack_page.refresh(world.as_deref());
        if let Some(w) = &world {
            self.wg = WorldWg::read(w);
            self.refresh_summary(w);
        }
    }

    /// The sections of the pack the pages own as a whole (they were loaded from the pack, so what they lack was removed on purpose); a page that
    /// was not loaded only adds to the pack.
    fn replace_sections(&self) -> Vec<mc_content::pack::Section> {
        use mc_content::pack::Section;
        let mut v = Vec::new();
        if self.ents.from_pack {
            v.extend([Section::Entities, Section::Textures, Section::Spawns]);
        }
        if self.loot.from_pack {
            v.push(Section::Loot);
        }
        if self.atmos.from_pack {
            v.extend(atmos_ui::AtmosPage::sections());
        }
        if self.structs.from_pack {
            v.push(Section::Structures);
        }
        v
    }

    /// What the person has made that no file, world or server holds yet (the world gen draft is the editor's; the pages' content and the pack
    /// details and a stamp being sculpted are not part of it). Empty: nothing would be lost by closing.
    fn unsaved_parts(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.editor.dirty() {
            v.push("the world gen");
        }
        if self.ents.dirty() {
            v.push("entities, spawns or textures");
        }
        if self.loot.dirty() {
            v.push("loot tables");
        }
        if self.atmos.dirty() {
            v.push("the atmosphere");
        }
        if self.structs.dirty() {
            v.push("structures");
        }
        if self.pack_page.dirty() {
            v.push("the pack details");
        }
        if self.stamps.sculpt_dirty() {
            v.push("a stamp being sculpted");
        }
        v
    }

    fn has_unsaved(&self) -> bool {
        !self.unsaved_parts().is_empty()
    }

    /// The answer of an apply / add to the world that ran on a worker thread: the status line, the world's lists, and the pages are saved.
    fn poll_apply(&mut self, ctx: &egui::Context) {
        if self.pack_page.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let Some((result, saves)) = self.pack_page.poll_task() else { return };
        checks::invalidate();
        // (the pages as they were when the apply was sent: what was edited while the worker ran stays modified)
        if let (Some(g), true) = (saves, result.is_ok()) {
            self.mark_pages_saved_at(g);
        }
        self.message = Some(match result {
            Ok(t) => (true, t),
            Err(e) => (false, e),
        });
        if let Source::World(w) = &self.source {
            let folder = w.folder.clone();
            self.pack_page.refresh(Some(&folder));
            self.wg = WorldWg::read(&folder);
            self.refresh_summary(&folder);
            self.reg_names = registry_names(&self.source);
        }
    }

    /// WG-QUICK, "Activate previous": the undo of the last apply.
    fn activate_previous(&mut self) {
        let Source::World(w) = &self.source else { return };
        if self.pack_page.busy() {
            return;
        }
        checks::invalidate();
        let folder = w.folder.clone();
        let Some(target) = self.wg.undo_target() else { return };
        match mc_core::worldgen_upgrade::activate_version(&folder, target, false) {
            Ok(report) => {
                // the document follows the active version (a draft with other edits stays what the user has: it asks first)
                self.wg = WorldWg::read(&folder);
                self.wg.previous = Some(report.previous);
                self.message = Some((true, format!("Version {} is active again (was {}). The editor still shows your draft; reopen the world to load version {}.", report.version, report.previous, report.version)));
                self.refresh_summary(&folder);
            }
            Err(e) => self.message = Some((false, format!("Not activated: {e}"))),
        }
    }

    /// Re-read what the studio shows of the world (the config source line, the lock) without touching the document.
    fn refresh_summary(&mut self, folder: &std::path::Path) {
        if let Ok((summary, _)) = open::open_world(folder, SystemTime::now()) {
            self.source = Source::World(Box::new(summary));
        }
    }

    fn read_only(&self) -> bool {
        matches!(&self.source, Source::World(s) if s.lock.is_held())
    }

    fn request(&mut self, ctx: &egui::Context, action: Action) {
        if self.has_unsaved() {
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
            Action::OpenRecent(r) => match r.kind {
                start::RecentKind::Pack => self.load_pack(r.path),
                start::RecentKind::World => self.load_world(r.path),
            },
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
                // (the person chose to discard: nothing to recover next time)
                if self.draft.active() {
                    self.draft.clear();
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Ctrl+S / "Save": a pack is written in place; a world is applied (a new active version, like "Apply to this world"); a server gets the
    /// config published. Nothing here opens a save dialog for a world or a server: "Save as ..." writes a JSON copy and leaves the source alone.
    fn save(&mut self) {
        match &self.source {
            Source::Pack(path) => {
                let path = path.clone();
                self.save_to(path);
            }
            Source::World(_) => {
                if self.can_apply() {
                    self.apply_to_world();
                } else if self.pack_page.busy() {
                    self.message = Some((false, "Not applied: the pack is still being added to the world.".into()));
                } else {
                    self.message = Some((false, "Not applied: fix the problems first; the world must be closed in the game and have custom world gen enabled.".into()));
                }
            }
            Source::Live(_) => self.publish_live(),
            Source::Untitled(_) => self.save_as(),
        }
    }

    /// Sends the draft to the connected server as a new version (not activated).
    fn publish_live(&mut self) {
        if !self.editor.issues().is_empty() || self.live.is_none() {
            self.message = Some((false, "Not published: connect to a server and fix the problems first.".into()));
            return;
        }
        let cfg = Box::new(self.editor.cfg().clone());
        if let Some(live) = self.live.as_mut() {
            if !live.send(live::Cmd::Publish { cfg, activate: false }) {
                self.message = Some((false, "Not published: the connection to the server is lost. Connect to the server again.".into()));
            }
        }
    }

    /// Whether the document's main save action (Ctrl+S) can run now.
    fn can_save(&self) -> bool {
        let valid = self.editor.issues().is_empty();
        match &self.source {
            Source::World(_) => self.can_apply(),
            Source::Live(_) => valid && self.live.as_ref().is_some_and(|l| l.status == live::Status::Connected),
            Source::Pack(_) => valid && self.editor.dirty(),
            Source::Untitled(_) => valid,
        }
    }

    /// The name of the main save action for the source.
    fn save_label(&self) -> &'static str {
        match &self.source {
            Source::World(_) => "Apply to this world",
            Source::Live(_) => "Publish",
            _ => "Save pack",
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
                self.shell.recent.push(start::RecentKind::Pack, &path);
                self.message = Some((true, format!("Saved {} (hash {}).", path.display(), self.editor.hash())));
                // a copy of a world's (or a server's) config is just a copy: the document stays attached to its world or server
                if !matches!(self.source, Source::World(_) | Source::Live(_)) {
                    self.editor.mark_saved();
                    self.source = Source::Pack(path);
                }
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
            let ore_count = |app: &Self| model::get(app.editor.doc(), "ores").and_then(Value::as_array).map_or(0, Vec::len);
            let result = match op {
                Op::Set(path, v) => {
                    let before = ore_count(self);
                    let r = self.editor.set(&path, v, now).map(|_| ());
                    if r.is_ok() {
                        if let Some(c) = gizmo_carver_of(&path) {
                            self.gizmo_carver = Some(c);
                        }
                        // an edit of an ore makes it the one the ore view emphasises; a new ore too, a removed one clears it
                        if let Some(i) = Self::ore_index(&path) {
                            self.focus_ore = Some(i);
                        } else if path == "ores" {
                            let after = ore_count(self);
                            self.focus_ore = if after > before { Some(after - 1) } else { self.focus_ore.filter(|i| *i < after) };
                        }
                    }
                    r
                }
                Op::Many(edits, key) => self.editor.set_many(&edits, &key, now).map(|_| ()),
                Op::Focus(path) => {
                    if let Some(page) = path.strip_prefix("goto:").and_then(|k| (k == "surface").then_some(Page::Surface)) {
                        self.goto(Dest::Page(page));
                    } else if let Some(page) = path.strip_prefix("goto:page=").and_then(shell::page_by_name) {
                        // (studio UX audit) the paused banner's and the biome editor's "Go to <page>"
                        self.goto(Dest::Page(page));
                    } else if let Some(k) = path.strip_prefix("goto:").filter(|k| *k == "caves" || k.starts_with("carvers.extra[")) {
                        // (Studio audit C) the biome editor's links to the Caves page and to one of its extra carvers (its handles show in 3D
                        // as after an edit of it, without switching the preview)
                        if let Some(c) = gizmo_carver_of(k) {
                            self.gizmo_carver = Some(c);
                        }
                        self.goto(Dest::Page(Page::Caves));
                    } else if let Some((deep, i)) = gizmo_carver_of(&path) {
                        // "Show handles in 3D" of a carver: the caves x-ray, with the deep layer if the carver is a deep one
                        self.gizmo_carver = Some((deep, i));
                        self.tab = PreviewTab::View3d;
                        self.view3d.set_mode(mesh::Mode::Caves);
                        if deep && !self.view3d.deep() {
                            self.view3d.set_deep(true);
                        }
                    } else if let Some(i) = Self::ore_index(&path) {
                        self.focus_ore = Some(i);
                        self.tab = PreviewTab::View3d;
                        self.view3d.set_mode(mesh::Mode::Ores);
                    }
                    Ok(())
                }
            };
            if let Err(e) = result {
                self.message = Some((false, format!("Not changed: {e}")));
            }
        }
    }

    /// Opens a sidebar entry: a page, or a placeholder. The search is over.
    fn goto(&mut self, dest: Dest) {
        self.shell.query.clear();
        match dest {
            Dest::Page(p) => {
                self.page = p;
                self.shell.coming = None;
                if matches!(self.tab, PreviewTab::Structures | PreviewTab::Atmosphere) && self.follow_page {
                    self.tab = PreviewTab::Map;
                }
            }
            Dest::Coming(i) => {
                self.shell.coming = Some(i);
                if i == shell::STRUCTURES_ENTRY && self.follow_page {
                    self.tab = PreviewTab::Structures;
                }
                if i == shell::ATMOSPHERE_ENTRY && self.follow_page {
                    self.tab = PreviewTab::Atmosphere;
                }
            }
        }
    }

    fn next_tab(&mut self) {
        self.tab = match self.tab {
            PreviewTab::Map => PreviewTab::View3d,
            PreviewTab::View3d => PreviewTab::Side,
            PreviewTab::Side => PreviewTab::Builder,
            PreviewTab::Builder => PreviewTab::Structures,
            PreviewTab::Structures => PreviewTab::Atmosphere,
            PreviewTab::Atmosphere => PreviewTab::Map,
        };
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let typing = ctx.egui_wants_keyboard_input();
        let cmd = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let (save_as, save, redo, redo_y, undo) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&cmd(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::S)),
                !typing && i.consume_shortcut(&cmd(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)),
                !typing && i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::Y)),
                !typing && i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::Z)),
            )
        });
        if save_as {
            if self.editor.issues().is_empty() {
                self.save_as();
            }
        } else if save {
            self.save();
        }
        // (the Atmosphere page has its own undo: Ctrl+Z there must not undo a world gen edit and regenerate the test bed)
        // (the other content pages have none: Ctrl+Z there must not undo a world gen edit made on another page)
        let target = undo_target(self.shell.query.trim().is_empty(), self.shell.coming);
        if (redo || redo_y || undo) && !self.read_only() {
            match (target, redo || redo_y) {
                (UndoTarget::Atmos, true) => {
                    self.atmos.redo();
                }
                (UndoTarget::Atmos, false) => {
                    self.atmos.undo();
                }
                (UndoTarget::Editor, true) => {
                    self.editor.redo();
                }
                (UndoTarget::Editor, false) => {
                    self.editor.undo();
                }
                (UndoTarget::Nothing, _) => self.message = Some((false, "No undo on this page: Undo and Redo are for the world gen pages.".into())),
            }
        }
        // ST-1: search, filter, windows, groups, dock
        // (the Ctrl+Alt+digit workspaces come before Ctrl+digit: a shortcut also matches when more modifiers are down)
        for (n, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4].into_iter().enumerate() {
            if ctx.input_mut(|i| i.consume_shortcut(&cmd(Modifiers::COMMAND | Modifiers::ALT, key))) {
                let name = dock::BUILTIN[n].name;
                self.apply_workspace(name);
            }
        }
        let (next_view, find, changed, history, export, big, help, esc, tab, new_doc) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::Tab)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::F)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::D)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::H)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::E)),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::P)),
                i.consume_key(Modifiers::NONE, Key::F1),
                i.consume_key(Modifiers::NONE, Key::Escape),
                !typing && i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_shortcut(&cmd(Modifiers::COMMAND, Key::N)),
            )
        });
        if new_doc {
            self.shell.start_open = true;
        }
        if next_view {
            self.next_tab();
        }
        // ST-ONBOARD: Probe (I), Place (P), Ruler (L); a second press goes back to Look
        if !typing && !self.shell.start_open {
            for tool in tools::Tool::ALL {
                if let Some(key) = tool.key() {
                    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                        self.tools.active = if self.tools.active == tool { tools::Tool::Look } else { tool };
                    }
                }
            }
        }
        // the tools strip's keys
        if !typing && !self.shell.start_open {
            for (key, tab) in [(Key::M, PreviewTab::Map), (Key::V, PreviewTab::View3d), (Key::X, PreviewTab::Side), (Key::B, PreviewTab::Builder), (Key::T, PreviewTab::Structures)] {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                    self.tab = tab;
                }
            }
        }
        if find {
            self.shell.focus_search = true;
        }
        if changed {
            self.shell.changed_only = !self.shell.changed_only;
        }
        if history {
            self.shell.open_bottom(dock::BottomTab::History);
        }
        if export {
            self.pack.start_export(self.editor.cfg(), &self.pack_author);
        }
        if big {
            self.shell.dock.layout.right = !self.shell.dock.layout.right;
        }
        if help {
            self.shell.show_help = !self.shell.show_help;
        }
        if esc {
            if self.shell.show_help {
                self.shell.show_help = false;
            } else if self.shell.start_open {
                self.shell.start_open = false;
            } else if !self.shell.query.is_empty() {
                self.shell.query.clear();
            } else if self.tools.active != tools::Tool::Look {
                self.tools.active = tools::Tool::Look;
            } else if self.tour.running() {
                self.tour.finish();
            }
        }
        if tab {
            self.shell.dock.hidden = !self.shell.dock.hidden;
        }
        for (n, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].into_iter().enumerate() {
            if ctx.input_mut(|i| i.consume_shortcut(&cmd(Modifiers::COMMAND, key))) {
                if let Some(first) = shell::GROUPS.get(n).and_then(|g| g.entries.first()) {
                    self.goto(*first);
                }
            }
        }
        // the 3D view's keys (only while it is showing and no box has the keyboard)
        if !typing && self.tab == PreviewTab::View3d {
            let (m1, m2, m3, cam, reset) = ctx.input_mut(|i| {
                let k = |i: &mut egui::InputState, key| i.consume_key(Modifiers::NONE, key);
                (k(i, Key::Num1), k(i, Key::Num2), k(i, Key::Num3), k(i, Key::C), k(i, Key::R))
            });
            if m1 {
                self.view3d.set_mode(mesh::Mode::Surface);
            } else if m2 {
                self.view3d.set_mode(mesh::Mode::Caves);
            } else if m3 {
                self.view3d.set_mode(mesh::Mode::Ores);
            }
            if cam {
                self.view3d.next_camera();
            }
            if reset {
                self.view3d.reset_camera();
            }
        }
    }

    /// The screenshot hook (MC_STUDIO_SHOT): a frame after a moment, written as a PNG, then the window closes.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let map_settled = (match self.tab {
            PreviewTab::View3d => self.view3d.settled(),
            PreviewTab::Side => self.side.settled(),
            PreviewTab::Map => self.map.settled(),
            PreviewTab::Builder => self.builder.settled(),
            PreviewTab::Structures => self.structs.bed.settled(),
            PreviewTab::Atmosphere => self.atmos.bed_mut().is_none_or(|b| b.settled()),
        }) && self.live.as_ref().is_none_or(|l| l.settled());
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

/// The key the UI state is stored under (the session file, `vkhost::Storage`).
const UI_STATE_KEY: &str = "studio-ui-state";

impl App {
    /// The look and layout choices that outlive the session: dark / light, the 3D look, the filters (the panels have their own key).
    fn ui_state(&self) -> String {
        let mut parts = vec![
            format!("dark={}", u8::from(self.dark)),
            format!("follow={}", u8::from(self.follow_page)),
            format!("stats={}", u8::from(self.shell.show_stats)),
            format!("changed_only={}", u8::from(self.shell.changed_only)),
        ];
        parts.push(format!("lookv={}", shell::LOOK_VERSION));
        parts.push(format!("look={}", shell::look_spec(&self.view3d.look)));
        parts.join(";")
    }

    /// Reads [`Self::ui_state`] back (unknown or broken parts are skipped).
    fn restore_ui(&mut self, text: &str) {
        let (mut look, mut look_version) = (None, 0u32);
        for part in text.split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let on = v == "1";
            match k {
                "dark" => self.dark = on,
                "follow" => self.follow_page = on,
                "stats" => self.shell.show_stats = on,
                "changed_only" => self.shell.changed_only = on,
                "look" => look = Some(v),
                "lookv" => look_version = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        if let Some(spec) = look {
            shell::restore_look(&mut self.view3d.look, spec, look_version);
        }
    }

    /// ST-SHELL: the panels (with the saved workspaces) and the recent files from the session storage.
    fn restore_storage(&mut self, storage: &vkhost::Storage) {
        if let Some(text) = storage.get_string(UI_STATE_KEY) {
            self.restore_ui(&text);
        }
        if let Some(text) = storage.get_string(DOCK_KEY) {
            self.shell.dock = dock::Dock::from_text(&text);
        }
        if let Some(text) = storage.get_string(RECENT_KEY) {
            self.shell.recent = start::RecentList::from_text(&text);
        }
        // the fly-through's view distance: the saved choice, else 16 or the client's saved render distance when that is larger
        self.fly_view_distance = match storage.get_string(FLY_VIEW_KEY).and_then(|t| t.trim().parse::<i32>().ok()) {
            Some(v) => flythrough::clamp_view_distance(v),
            None => flythrough::initial_view_distance(),
        };
        // ST-ONBOARD: a first start (nothing saved) opens the guided tour, but only when the studio was started by hand
        match storage.get_string(TOUR_KEY) {
            Some(text) => self.tour = tour::Tour::from_text(&text),
            None if self.shell.start_open => self.tour.begin(),
            None => {}
        }
    }

    /// Switches to a workspace (a built-in one also moves the viewport and the inspector to what it is about).
    fn apply_workspace(&mut self, name: &str) {
        if let Some(b) = self.shell.dock.apply(name) {
            self.tab = match b.view {
                "3d" => PreviewTab::View3d,
                "side" => PreviewTab::Side,
                "builder" => PreviewTab::Builder,
                _ => PreviewTab::Map,
            };
            if let Some(page) = b.page.and_then(shell::page_by_name) {
                self.goto(Dest::Page(page));
            }
        }
    }
}

const DOCK_KEY: &str = "studio-dock";
const RECENT_KEY: &str = "studio-recent";
const TOUR_KEY: &str = "studio-tour";
const FLY_VIEW_KEY: &str = "studio-fly-view-distance";

impl vkhost::StudioApp for App {
    fn emergency_save(&mut self) -> bool {
        self.emergency_save_draft()
    }

    fn save(&mut self, storage: &mut vkhost::Storage) {
        storage.set_string(UI_STATE_KEY, self.ui_state());
        storage.set_string(DOCK_KEY, self.shell.dock.to_text());
        storage.set_string(RECENT_KEY, self.shell.recent.to_text());
        storage.set_string(TOUR_KEY, self.tour.to_text());
        storage.set_string(FLY_VIEW_KEY, self.fly_view_distance.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(log) = self.framelog.as_mut() {
            log.begin(ui.ctx());
        }
        self.ui_body(ui);
        if let Some(log) = self.framelog.as_mut() {
            log.end();
        }
    }

    /// MC_STUDIO_HOVER=x,y: the pointer is put there once and rests (a screenshot with a tooltip showing).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        static SENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if SENT.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Some((x, y)) = std::env::var("MC_STUDIO_HOVER").ok().and_then(|v| v.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?)))) {
            raw_input.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
            SENT.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// The tools strip (ST-SHELL): the viewport each tool opens, its short label and its tip.
const TOOLS: [(PreviewTab, &str, &str); 6] = [
    (PreviewTab::Map, "Map", "Seed map (M)"),
    (PreviewTab::View3d, "3D", "3D view (V)"),
    (PreviewTab::Side, "Cut", "Side view: a vertical cut coloured by biome (X)"),
    (PreviewTab::Builder, "Biome", "Biome builder: test bed and isometric slice (B)"),
    (PreviewTab::Structures, "Struct", "Structures placed in the world (T)"),
    (PreviewTab::Atmosphere, "Atmos", "Atmosphere: particles and haze in a test bed (the Atmosphere page)"),
];

/// The strip on the left edge: one button per viewport, then the find and history shortcuts.
fn tool_strip(ui: &mut egui::Ui, p: theme::Palette, tab: &mut PreviewTab, shell: &mut Shell, tools: &mut tools::Tools) {
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
    for (t, label, tip) in TOOLS {
        if theme::tool_button(ui, p, label, *tab == t).on_hover_text(tip).clicked() {
            *tab = t;
        }
    }
    ui.add_space(6.0);
    ui.separator();
    // (ST-ONBOARD) what a click does in the map and the 3D view
    for t in tools::Tool::ALL {
        if theme::tool_button(ui, p, t.label(), tools.active == t).on_hover_text(t.tip()).clicked() {
            tools.active = t;
        }
    }
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(2.0);
    if theme::tool_button(ui, p, "Find", false).on_hover_text("Search every field (Ctrl+F)").clicked() {
        shell.focus_search = true;
    }
    if theme::tool_button(ui, p, "Hist", shell.dock.layout.bottom && shell.dock.layout.bottom_tab == dock::BottomTab::History).on_hover_text("Undo history (Ctrl+H)").clicked() {
        shell.open_bottom(dock::BottomTab::History);
    }
    if theme::tool_button(ui, p, "Hide", false).on_hover_text("Hide all panels (Tab)").clicked() {
        shell.dock.hidden = true;
    }
}

impl App {
    fn ui_body(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let now = ctx.input(|i| i.time);

        // closing with unsaved changes asks first
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.allow_close && self.has_unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm = Some(Action::Close);
            } else if self.draft.active() {
                // a clean close: nothing to recover next time
                self.draft.clear();
            }
        }
        // (the pages' content is hashed to know whether it changed: twice a second is enough for the title)
        let pages_dirty = {
            let id = egui::Id::new("studio-pages-dirty");
            let (at, last): (f64, bool) = ctx.data(|d| d.get_temp(id)).unwrap_or((-10.0, false));
            if now - at > 2.0 {
                let v = self.ents.dirty() || self.loot.dirty() || self.structs.dirty() || self.atmos.dirty();
                ctx.data_mut(|d| d.insert_temp(id, (now, v)));
                v
            } else {
                last
            }
        };
        let unsaved = self.editor.dirty() || pages_dirty || self.pack_page.dirty() || self.stamps.sculpt_dirty();
        self.draft_tick(now, unsaved);
        let title = format!("World Studio - {}{} - {}", self.editor.cfg().name, if unsaved { " *" } else { "" }, VERSION);
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        // the pack page's name and id follow the config / the world's pack even when the page is not shown (the Loot page publishes through it)
        {
            let world = match &self.source {
                Source::World(w) => Some(w.folder.clone()),
                _ => None,
            };
            self.pack_page.sync_name(&self.editor.cfg().name.clone());
            self.pack_page.ensure_rows(world.as_deref());
            let content = self.live.as_ref().filter(|l| l.status == live::Status::Connected).and_then(|l| l.content.as_ref());
            self.pack_page.adopt(content);
            let id = self.pack_page.effective_id();
            self.structs.set_pack_id(&id);
        }
        self.poll_apply(ctx);
        self.shortcuts(ctx);
        self.poll_live(ctx);
        self.poll_fly(ctx);
        self.follow_page_change();
        self.publish_profiles(ctx);
        self.shell.publish_flags(ctx);
        self.publish_pack_folders(ctx);
        self.refresh_advice();

        // (the tree's and the inspector's page counts are worked out once per edit, not once per frame)
        ui_pages::set_stats_stamp(Some(format!("{}|{:?}|{}|{}", self.editor.hash(), self.vanilla.0, self.editor.issues().len(), self.reg_names.iter().map(|(n, i)| format!("{n}={i}")).collect::<Vec<_>>().join(","))));

        let p = theme::palette(self.dark);
        if self.applied_dark != Some(p.dark) {
            theme::apply(ctx, p);
            self.applied_dark = Some(p.dark);
        }

        framelog::lap("pre");
        let mut action = None;
        egui::Panel::top("menu").exact_size(26.0).frame(theme::bar_frame(p)).show(ui, |ui| {
            action = self.menu_bar(ui);
        });
        egui::Panel::top("docbar").exact_size(32.0).frame(theme::bar_frame(p).fill(p.panel)).show(ui, |ui| {
            self.header(ui, p);
        });
        if matches!(self.source, Source::World(_)) && !self.shell.start_open {
            egui::Panel::top("worldbar").frame(theme::bar_frame(p).fill(p.panel)).show(ui, |ui| {
                self.world_strip(ui);
            });
        }
        egui::Panel::bottom("status").exact_size(24.0).frame(theme::bar_frame(p)).show(ui, |ui| {
            self.status_bar(ui, p);
        });
        framelog::lap("chrome");

        let mut ops = Vec::new();
        let mut pack_actions: Vec<content_ui::PackAction> = Vec::new();
        let mut start_action = None;
        if self.shell.start_open {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, p.bg);
                start_action = start::show(ui, p, &self.shell.recent, true, VERSION);
            });
        } else {
            self.docks(ui, p, now, &mut ops, &mut pack_actions);
        }

        framelog::lap("docks");
        self.apply(ops, now);
        framelog::lap("apply");
        for a in pack_actions {
            self.run_pack_action(a);
        }
        if let Some(a) = action {
            self.request(ctx, a);
        }
        match start_action {
            Some(start::StartAction::NewPreset(id)) => {
                self.tour.on_event(tour::Event::PresetPicked);
                self.request(ctx, Action::NewPreset(id));
            }
            Some(start::StartAction::OpenWorld) => self.request(ctx, Action::OpenWorld),
            Some(start::StartAction::OpenPack) => self.request(ctx, Action::OpenPack),
            Some(start::StartAction::Open(r)) => self.request(ctx, Action::OpenRecent(r)),
            Some(start::StartAction::ImportPack) => {
                self.shell.start_open = false;
                self.import_pack(ctx);
            }
            Some(start::StartAction::Continue) => self.shell.start_open = false,
            None => {}
        }
        self.dialogs(ctx);
        framelog::lap("dialogs");
        shell::help_window(ctx, &mut self.shell.show_help);
        self.workspace_dialog(ctx);
        if let Some(target) = self.tour.take_go() {
            self.tour_go(target);
        }
        self.tour.show(ctx, p);
        self.screenshot(ctx);
    }

    /// The docked panels around the viewport: tools strip, document tree (left), inspector (right), problems / history / server
    /// (bottom), and the viewport in the middle. Their widths are remembered in the layout.
    fn docks(&mut self, ui: &mut egui::Ui, p: theme::Palette, now: f64, ops: &mut Vec<Op>, pack_actions: &mut Vec<content_ui::PackAction>) {
        let layout = self.shell.dock.layout;
        let hidden = self.shell.dock.hidden;
        let epoch = self.shell.dock.epoch;
        let ore_focus = self.ore_focus_block();
        let read_only = self.read_only();
        // (the problems of the document, and the clashes of its biomes' names and ids with the world's registry)
        let reg_issues = biome_refs::registry_issues(self.editor.doc(), &self.reg_names);
        let reg_issues: Vec<mc_worldgen_config::Issue> = reg_issues.into_iter().chain(self.parts.problems.iter().map(|m| mc_worldgen_config::Issue { path: "part import".into(), message: m.clone() })).collect();
        let all_issues: std::borrow::Cow<[mc_worldgen_config::Issue]> = if reg_issues.is_empty() {
            std::borrow::Cow::Borrowed(self.editor.issues())
        } else {
            std::borrow::Cow::Owned(self.editor.issues().iter().cloned().chain(reg_issues).collect())
        };
        let cx = Cx { cur: self.editor.doc(), vanilla: &self.vanilla.1, issues: &all_issues, read_only, focus_ore: self.focus_ore, reg_names: &self.reg_names };
        let current = match self.shell.coming {
            Some(i) => Dest::Coming(i),
            None => Dest::Page(self.page),
        };
        let mut picked = None;
        let mut jump: Option<Page> = None;
        let mut history_go = None;
        let mut bottom_tab = layout.bottom_tab;
        let mut close_bottom = false;
        let (mut left_w, mut right_w, mut bottom_h) = (None, None, None);

        if !hidden {
            if layout.tools {
                egui::Panel::left(egui::Id::new(("tools", epoch))).exact_size(44.0).resizable(false).frame(theme::panel_frame(p).inner_margin(egui::Margin::symmetric(4, 6))).show(ui, |ui| {
                    tool_strip(ui, p, &mut self.tab, &mut self.shell, &mut self.tools);
                });
            }
            if layout.left {
                let r = egui::Panel::left(egui::Id::new(("tree", epoch))).resizable(true).default_size(layout.left_w).size_range(140.0..=600.0).frame(theme::panel_frame(p)).show(ui, |ui| {
                    if let Some(d) = self.shell.sidebar(ui, current, &cx) {
                        picked = Some(d);
                    }
                });
                left_w = Some(r.response.rect.width());
            }
            framelog::lap("tree");
            if layout.right {
                let r = egui::Panel::right(egui::Id::new(("inspector", epoch))).resizable(true).default_size(layout.right_w).size_range(260.0..=1400.0).frame(theme::panel_frame(p)).show(ui, |ui| {
                    if self.shell.query.trim().is_empty() {
                        inspector::header(ui, p, current, &cx);
                    }
            if !self.shell.query.trim().is_empty() {
                // the search results take the place of the page
                let hit = egui::ScrollArea::vertical().id_salt("search-results").auto_shrink([false, false]).show(ui, |ui| self.shell.results(ui, cx.cur)).inner;
                if let Some(h) = hit {
                    self.page = h.page;
                    self.shell.coming = None;
                    self.shell.query.clear();
                    self.shell.flash = Some((h.pattern.to_string(), now + 2.5));
                }
            } else if let Some(i) = self.shell.coming {
                if i == shell::PACK_ENTRY {
                    let env = content_ui::Env {
                        cfg_name: &self.editor.cfg().name,
                        cfg_hash: self.editor.hash(),
                        valid: self.editor.issues().is_empty(),
                        world: match &self.source {
                            Source::World(w) => Some(w.folder.as_path()),
                            _ => None,
                        },
                        read_only,
                        live: self.live.as_ref(),
                    };
                    if let Some(a) = egui::ScrollArea::vertical().id_salt("pack-page").auto_shrink([false, false]).show(ui, |ui| self.pack_page.show(ui, &env)).inner {
                        pack_actions.push(a);
                    }
                } else if matches!(i, shell::ENTITIES_ENTRY | shell::SPAWNS_ENTRY | shell::TEXTURES_ENTRY) {
                    let pack_id = self.pack_page.effective_id();
                    let biomes = Self::spawn_biomes(self.editor.cfg());
                    let modified = Self::modified_biomes(self.editor.cfg());
                    let env = entities_ui::Env {
                        read_only,
                        world: match &self.source {
                            Source::World(w) => Some(w.folder.as_path()),
                            _ => None,
                        },
                        biomes: &biomes,
                        modified_biomes: &modified,
                        pack_id: &pack_id,
                    };
                    let ents = &mut self.ents;
                    egui::ScrollArea::vertical().id_salt("entities-page").auto_shrink([false, false]).show(ui, |ui| match i {
                        shell::ENTITIES_ENTRY => ents.show_entities(ui, &env),
                        shell::SPAWNS_ENTRY => ents.show_spawns(ui, &env),
                        _ => ents.show_textures(ui, &env),
                    });
                } else if i == shell::STAMPS_ENTRY {
                    let env = stamps_ui::Env { read_only, doc: self.editor.doc() };
                    let stamps = &mut self.stamps;
                    let more = egui::ScrollArea::vertical().id_salt("stamps-page").auto_shrink([false, false]).show(ui, |ui| stamps.show(ui, &env)).inner;
                    ops.extend(more);
                } else if i == shell::ATMOSPHERE_ENTRY {
                    let info = atmos_ui::WorldInfo::of(self.editor.cfg());
                    let env = atmos_ui::Env {
                        read_only,
                        world: match &self.source {
                            Source::World(w) => Some(w.folder.as_path()),
                            _ => None,
                        },
                        connected: self.live.is_some(),
                        pack_id: self.pack_page.effective_id(),
                        info: &info,
                    };
                    let atmos = &mut self.atmos;
                    if let Some(a) = egui::ScrollArea::vertical().id_salt("atmosphere-page").auto_shrink([false, false]).show(ui, |ui| atmos.show(ui, &env)).inner {
                        match a {
                            atmos_ui::Action::Publish => pack_actions.push(content_ui::PackAction::PublishContent),
                        }
                    }
                } else if i == shell::LOOT_ENTRY {
                    let env = loot_ui::Env {
                        read_only,
                        world: match &self.source {
                            Source::World(w) => Some(w.folder.as_path()),
                            _ => None,
                        },
                        connected: self.live.is_some(),
                        pack_id: self.pack_page.effective_id(),
                    };
                    let loot = &mut self.loot;
                    if let Some(a) = egui::ScrollArea::vertical().id_salt("loot-page").auto_shrink([false, false]).show(ui, |ui| loot.show(ui, &env)).inner {
                        match a {
                            loot_ui::Action::Publish => pack_actions.push(content_ui::PackAction::PublishContent),
                        }
                    }
                } else if i == shell::STRUCTURES_ENTRY {
                    let world = match &self.source {
                        Source::World(w) => Some((w.folder.as_path(), w.seed, w.generator.as_str())),
                        _ => None,
                    };
                    let pack_id = self.pack_page.effective_id();
                    let env = structures_ui::Env { world, read_only, pack_id: &pack_id };
                    let want = egui::ScrollArea::vertical().id_salt("structures-page").auto_shrink([false, false]).show(ui, |ui| self.structs.show(ui, &env)).inner;
                    if want {
                        self.tab = PreviewTab::Structures;
                    }
                    // the region export asked to pick its box in the 3D view
                    if self.structs.take_want_3d() {
                        self.tab = PreviewTab::View3d;
                    }
                } else {
                    egui::ScrollArea::vertical().id_salt("coming").auto_shrink([false, false]).show(ui, |ui| Shell::coming_page(ui, i));
                }
            } else {
                Self::middle(ui, self.page, &cx, ops);
            }

                });
                right_w = Some(r.response.rect.width());
            }
            framelog::lap("inspector");
            if layout.bottom {
                let r = egui::Panel::bottom(egui::Id::new(("dock-bottom", epoch))).resizable(true).default_size(layout.bottom_h).size_range(70.0..=600.0).frame(theme::panel_frame(p)).show(ui, |ui| {
                    let live = self.live.is_some();
                    if bottom_tab == dock::BottomTab::Server && !live {
                        bottom_tab = dock::BottomTab::Problems;
                    }
                    ui.horizontal(|ui| {
                        let n = cx.issues.len() + self.advice.1.len();
                        let problems = if n == 0 { "Problems".to_string() } else { format!("Problems ({n})") };
                        let mut tabs = vec![(dock::BottomTab::Problems, problems), (dock::BottomTab::History, "History".to_string())];
                        if live {
                            tabs.push((dock::BottomTab::Server, "Server".to_string()));
                        }
                        for (t, label) in tabs {
                            if theme::tab(ui, p, &label, bottom_tab == t).clicked() {
                                bottom_tab = t;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("x").on_hover_text("Close the panel").clicked() {
                                close_bottom = true;
                            }
                        });
                    });
                    ui.separator();
                    match bottom_tab {
                        dock::BottomTab::Problems => {
                            egui::ScrollArea::vertical().id_salt("problems").auto_shrink([false, false]).show(ui, |ui| {
                                if cx.issues.is_empty() && self.advice.1.is_empty() {
                                    ui.colored_label(p.ok, "No problems: the config is valid.");
                                } else if cx.issues.is_empty() {
                                    ui.colored_label(p.ok, "The config is valid. Things worth a look:");
                                }
                                for issue in cx.issues.iter().take(100) {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(p.error, issue.to_string());
                                        if let Some(target) = ui_pages::page_of_issue_in(cx.cur, &issue.path) {
                                            if ui.small_button(format!("Go to {}", target.title())).clicked() {
                                                jump = Some(target);
                                            }
                                        }
                                    });
                                }
                                if cx.issues.len() > 100 {
                                    ui.weak(format!("... and {} more", cx.issues.len() - 100));
                                }
                                for pr in &self.advice.1 {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.colored_label(if pr.kind == problems::Kind::Warning { p.warn } else { p.weak }, &pr.message);
                                        if let Some(target) = pr.page {
                                            if ui.small_button(format!("Go to {}", target.title())).clicked() {
                                                jump = Some(target);
                                            }
                                        }
                                        if let Some(fix) = &pr.fix {
                                            if ui.add_enabled(!read_only, egui::Button::new(RichText::new(&fix.label).strong())).on_hover_text("Fixes it with ordinary edits: Undo (Ctrl+Z) takes it back").clicked() {
                                                ops.extend(fix.ops.iter().cloned());
                                            }
                                        }
                                    });
                                }
                            });
                        }
                        dock::BottomTab::History => history_go = shell::history_ui(ui, &self.editor, read_only),
                        dock::BottomTab::Server => {
                            if let Some(live) = self.live.as_mut() {
                                let (cfg, hash, valid) = (self.editor.cfg(), self.editor.hash(), self.editor.issues().is_empty());
                                egui::ScrollArea::vertical().id_salt("live-panel").auto_shrink([false, false]).show(ui, |ui| live.panel(ui, cfg, hash, valid));
                            }
                        }
                    }
                });
                bottom_h = Some(r.response.rect.height());
            }
        }
        // (ST-REGEN: the passes View > Preview detail leaves on)
        self.view3d.set_detail(self.shell.dock.layout.detail);
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg).inner_margin(egui::Margin::same(4))).show(ui, |ui| {
            Self::preview(&mut self.map, &mut self.view3d, &mut self.side, &mut self.builder, &mut self.structs, &mut self.atmos, &mut self.tools, &mut self.tab, &mut self.follow_page, &mut self.shell.dock.hidden, ore_focus, self.gizmo_carver, &self.source, &self.editor, self.page, ui, &cx, ops);
        });
        framelog::lap("viewport");

        // (the panels' sizes and tab are remembered; `now` is only for the flash of a search hit)
        let _ = now;
        let l = &mut self.shell.dock.layout;
        if let Some(w) = left_w {
            l.left_w = w.clamp(140.0, 600.0);
        }
        if let Some(w) = right_w {
            l.right_w = w.clamp(260.0, 1400.0);
        }
        if let Some(h) = bottom_h {
            l.bottom_h = h.clamp(70.0, 600.0);
        }
        l.bottom_tab = bottom_tab;
        if close_bottom {
            l.bottom = false;
        }
        if let Some(go) = history_go {
            shell::apply_history(&mut self.editor, go);
        }
        if let Some(d) = picked {
            self.goto(d);
        }
        if let Some(pg) = jump {
            self.goto(Dest::Page(pg));
        }
    }

    /// The progress of whatever the viewport is making: (what, done, total).
    fn active_progress(&mut self) -> Option<(String, usize, usize)> {
        match self.tab {
            PreviewTab::Map => self.map.progress(),
            PreviewTab::View3d => self.view3d.progress(),
            PreviewTab::Side => self.side.progress(),
            PreviewTab::Builder => self.builder.progress(),
            PreviewTab::Structures => self.structs.bed.progress(),
            PreviewTab::Atmosphere => self.atmos.bed_mut().and_then(|b| b.progress()),
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, p: theme::Palette) {
        let progress = self.active_progress();
        let mut open_problems = false;
        ui.horizontal_centered(|ui| {
            let small = |t: String, c: Color32| RichText::new(t).small().color(c);
            let sep = |ui: &mut egui::Ui| {
                ui.label(small("|".into(), p.border));
            };
            let dirty = self.editor.dirty();
            ui.label(small(if dirty { "Unsaved changes".into() } else { "Saved".into() }, if dirty { p.warn } else { p.ok }));
            sep(ui);
            let hash = ui.add(egui::Label::new(small(format!("Config hash {}", self.editor.hash()), p.weak)).sense(egui::Sense::click()));
            if hash.on_hover_text("The content hash of this config (the version stamp). Click to copy.").clicked() {
                ui.ctx().copy_text(self.editor.hash().to_string());
            }
            sep(ui);
            let n = self.editor.issues().len();
            if n == 0 {
                ui.label(small("No problems".into(), p.ok));
            } else if ui.add(egui::Label::new(small(format!("{n} problem{}", if n == 1 { "" } else { "s" }), p.error)).sense(egui::Sense::click())).on_hover_text("Open the problem list").clicked() {
                open_problems = true;
            }
            let fly = self.fly_status.text();
            if !fly.is_empty() {
                sep(ui);
                ui.label(small(fly.to_string(), if self.fly_status.is_error() { p.error } else { p.weak }));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // the preview's statistics (they used to sit under the 3D viewport)
                let on = self.shell.show_stats;
                let text = RichText::new("Stats").small().color(if on { p.text } else { p.weak });
                let text = if on { text.underline() } else { text };
                if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Show the viewport statistics here: chunks, faces, draw calls, timings").clicked() {
                    self.shell.show_stats = !on;
                }
                if on {
                    let stats = match self.tab {
                        PreviewTab::View3d => self.view3d.stats_text(),
                        _ => String::new(),
                    };
                    if !stats.is_empty() {
                        sep(ui);
                        ui.label(small(stats, p.weak));
                    }
                }
                sep(ui);
                match progress {
                    Some((text, done, total)) if total > 0 => {
                        ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(90.0).desired_height(8.0));
                        ui.label(small(format!("{text} {done}/{total}"), p.weak));
                    }
                    Some((text, _, _)) => {
                        ui.label(small(format!("{text}..."), p.weak));
                    }
                    None => {
                        ui.label(small("Preview up to date".into(), p.weak));
                    }
                }
                sep(ui);
                if !self.shell.dock.layout.detail.is_full() {
                    ui.label(small(format!("Preview: {}", self.shell.dock.layout.detail.name()), p.warn)).on_hover_text("Some generation passes are skipped in the preview (View > Preview detail)");
                    sep(ui);
                }
                if let Some((x, z)) = self.map.picked() {
                    ui.label(small(format!("spot x {x}  z {z}"), p.weak));
                    sep(ui);
                }
                ui.label(small(format!("seed {}", self.map.seed()), p.weak));
                if let Some((ok, text)) = &self.message {
                    sep(ui);
                    ui.add(egui::Label::new(small(text.clone(), if *ok { p.weak } else { p.error })).truncate());
                }
            });
        });
        if open_problems {
            self.shell.dock.layout.bottom = true;
            self.shell.dock.layout.bottom_tab = dock::BottomTab::Problems;
        }
    }

    /// The document bar: undo / redo, the document (name, modified mark, where it came from), the problems badge and the one action
    /// that matters for the source (Apply for a world, Publish for a server, Save for a pack).
    fn header(&mut self, ui: &mut egui::Ui, p: theme::Palette) {
        let now = ui.input(|i| i.time);
        let valid = self.editor.issues().is_empty();
        let read_only = self.read_only();
        ui.horizontal_centered(|ui| {
            if ui.add_enabled(self.editor.can_undo() && !read_only, egui::Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                self.editor.undo();
            }
            if ui.add_enabled(self.editor.can_redo() && !read_only, egui::Button::new("Redo")).on_hover_text("Ctrl+Y").clicked() {
                self.editor.redo();
            }
            ui.separator();
            let mut name = self.editor.cfg().name.clone();
            if ui.add(egui::TextEdit::singleline(&mut name).desired_width(170.0)).on_hover_text("The name of this config (it is saved in the pack and shown in the title)").changed() {
                self.editor.set_name(&name, now);
            }
            if self.editor.dirty() {
                ui.label(RichText::new("*").strong().color(p.warn)).on_hover_text("Modified: not saved yet");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // the action for the source
                match &self.source {
                    Source::World(_) => {
                        let can = self.can_apply();
                        let b = ui.add_enabled(can, egui::Button::new("Apply to this world"));
                        let b = if can {
                            b.on_hover_text("Store this config as a new version of the world and make it the active one (blends into existing chunks). Ctrl+S does the same")
                        } else if !valid {
                            b.on_disabled_hover_text("Fix the problems first")
                        } else {
                            b.on_disabled_hover_text("Not possible now: the world is open in the game, or it has no worldgen folder yet (Generate > Enable custom world gen)")
                        };
                        if b.clicked() {
                            self.apply_to_world();
                        }
                    }
                    Source::Live(_) => {
                        let can = valid && self.live.is_some();
                        if ui.add_enabled(can, egui::Button::new("Publish")).on_hover_text("Send this config to the connected server as a new version (Ctrl+S; the Server tab of the bottom panel has Publish and activate)").on_disabled_hover_text("Connect to a server and fix the problems first").clicked() {
                            self.publish_live();
                        }
                    }
                    _ => {
                        let can = valid && (self.editor.dirty() || !matches!(self.source, Source::Pack(_)));
                        if ui.add_enabled(can, egui::Button::new("Save pack")).on_hover_text("Write the canonical config JSON (Ctrl+S)").on_disabled_hover_text("Nothing to save, or fix the problems first").clicked() {
                            self.save();
                        }
                    }
                }
                // the problems badge: the first problem's page
                let issues = self.editor.issues();
                if issues.is_empty() {
                    ui.label(RichText::new("No problems").small().color(p.ok));
                } else {
                    let text = format!("{} problem{}", issues.len(), if issues.len() == 1 { "" } else { "s" });
                    let target = ui_pages::page_of_issue_in(self.editor.doc(), &issues[0].path);
                    let first = issues[0].to_string();
                    if ui.add(egui::Button::new(RichText::new(text).color(p.error))).on_hover_text(format!("{first}\nClick to open the page of the first problem")).clicked() {
                        if let Some(t) = target {
                            self.goto(Dest::Page(t));
                        }
                    }
                }
                ui.add(egui::Label::new(RichText::new(format!("{}  from {}", self.editor.cfg().base.name(), self.source_text())).small().color(p.weak)).truncate());
            });
        });
    }

    /// Whether "Apply to this world" can run now.
    fn can_apply(&self) -> bool {
        let Source::World(w) = &self.source else { return false };
        self.wg.versions.is_some() && self.editor.issues().is_empty() && matches!(self.upgrade, UpgradeUi::Idle) && !self.pack_page.busy() && checks::apply_ok(&w.folder)
    }

    /// The menu bar: File / Edit / View / World / Help. Returns an action that needs the "discard?" check.
    fn menu_bar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let valid = self.editor.issues().is_empty();
        let read_only = self.read_only();
        let sc = |label: &str, keys: &str| egui::Button::new(label).shortcut_text(keys);
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.add(sc("Start screen", "Ctrl+N")).on_hover_text("New from a preset, open a world or a pack, recent files").clicked() {
                    self.shell.start_open = true;
                    ui.close();
                }
                ui.separator();
                ui.menu_button("New from preset", |ui| {
                    for info in PRESETS {
                        if ui.button(info.title).on_hover_text(info.description).clicked() {
                            action = Some(Action::NewPreset(info.id.to_string()));
                            ui.close();
                        }
                    }
                });
                if ui.button("Open world ...").on_hover_text("Open a world folder: its worldgen config, or the vanilla config of its generator type").clicked() {
                    action = Some(Action::OpenWorld);
                    ui.close();
                }
                if ui.button("Open pack ...").on_hover_text("Open a config pack (JSON)").clicked() {
                    action = Some(Action::OpenPack);
                    ui.close();
                }
                ui.separator();
                let can_save = self.can_save();
                if ui.add_enabled(can_save, sc(self.save_label(), "Ctrl+S")).clicked() {
                    self.save();
                    ui.close();
                }
                if ui.add_enabled(valid, sc("Save as ...", "Ctrl+Shift+S")).clicked() {
                    self.save_as();
                    ui.close();
                }
                ui.separator();
                if ui.add(sc("Export pack ...", "Ctrl+E")).on_hover_text("Write this config and its custom biomes into a .mcwg pack to share").clicked() {
                    self.pack.start_export(self.editor.cfg(), &self.pack_author);
                    ui.close();
                }
                if ui.button("Import pack ...").on_hover_text("Read a .mcwg pack: a summary first, then it loads into the editor (undoable)").clicked() {
                    let ctx = ui.ctx().clone();
                    self.import_pack(&ctx);
                    ui.close();
                }
                if ui.button("Export parts ...").on_hover_text("Pick biomes, formations, features, structures, loot ... of this pack and write them (with what they need) into a .mcpart file").clicked() {
                    parts_ui::request(ui.ctx(), parts_ui::Request::Export(Vec::new()));
                    ui.close();
                }
                if ui.add_enabled(!read_only, egui::Button::new("Import parts ...")).on_hover_text("Add the pieces of a .mcpart file to this pack (one undo step); you can also drop the file on the window").clicked() {
                    parts_ui::request(ui.ctx(), parts_ui::Request::Import);
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    action = Some(Action::Close);
                    ui.close();
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui.add_enabled(self.editor.can_undo() && !read_only, sc("Undo", "Ctrl+Z")).clicked() {
                    self.editor.undo();
                }
                if ui.add_enabled(self.editor.can_redo() && !read_only, sc("Redo", "Ctrl+Y")).clicked() {
                    self.editor.redo();
                }
                if ui.add(sc("Undo history", "Ctrl+H")).on_hover_text("The list of edits in the bottom panel: click one to go back to it").clicked() {
                    self.shell.open_bottom(dock::BottomTab::History);
                    ui.close();
                }
                ui.separator();
                if ui.add(sc("Find a field ...", "Ctrl+F")).clicked() {
                    self.shell.focus_search = true;
                    ui.close();
                }
                ui.checkbox(&mut self.shell.changed_only, "Changed rows only").on_hover_text("Hide the rows that equal vanilla (Ctrl+D)");
            });
            ui.menu_button("View", |ui| {
                ui.menu_button("Workspace", |ui| {
                    for name in self.shell.dock.names() {
                        if ui.radio(self.shell.dock.active == name, &name).clicked() {
                            self.apply_workspace(&name);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Save workspace as ...").on_hover_text("Remember the panels as they are now under a name").clicked() {
                        self.shell.ws_dialog = Some(String::new());
                        ui.close();
                    }
                    if ui.button("Reset workspace").clicked() {
                        let active = self.shell.dock.active.clone();
                        if self.shell.dock.saved.iter().any(|(n, _)| *n == active) && !dock::BUILTIN.iter().any(|b| b.name == active) {
                            // (a saved workspace is reset to its saved arrangement by loading it again)
                            self.apply_workspace(&active);
                        } else {
                            self.shell.dock.reset();
                        }
                        ui.close();
                    }
                    let saved: Vec<String> = self.shell.dock.saved.iter().map(|(n, _)| n.clone()).collect();
                    if !saved.is_empty() {
                        ui.menu_button("Delete a saved workspace", |ui| {
                            for n in saved {
                                if ui.button(&n).clicked() {
                                    self.shell.dock.delete(&n);
                                    ui.close();
                                }
                            }
                        });
                    }
                });
                ui.menu_button("Preview detail", |ui| {
                    ui.label(RichText::new("Passes the preview generates (exports and real worlds always generate everything)").small().weak());
                    let l = &mut self.shell.dock.layout;
                    for (bit, label, tip) in dock::Detail::PASSES {
                        let mut on = l.detail.has(bit);
                        if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                            l.detail.set(bit, on);
                        }
                    }
                    ui.separator();
                    for (label, d) in [("Terrain only", dock::Detail::TERRAIN_ONLY), ("Terrain + caves", dock::Detail::TERRAIN_CAVES), ("Full", dock::Detail::FULL)] {
                        if ui.radio(l.detail == d, label).clicked() {
                            l.detail = d;
                        }
                    }
                });
                ui.menu_button("Panels", |ui| {
                    let l = &mut self.shell.dock.layout;
                    ui.checkbox(&mut l.tools, "Tools strip");
                    ui.checkbox(&mut l.left, "Document tree");
                    ui.checkbox(&mut l.right, "Inspector (Ctrl+P)");
                    ui.checkbox(&mut l.bottom, "Problems / History");
                    ui.checkbox(&mut self.shell.dock.hidden, "Hide all panels (Tab)");
                });
                ui.separator();
                if ui.radio(self.dark, "Dark").clicked() {
                    self.dark = true;
                }
                if ui.radio(!self.dark, "Light").clicked() {
                    self.dark = false;
                }
                ui.separator();
                ui.checkbox(&mut self.follow_page, "Follow the page").on_hover_text("Opening a page switches the preview to the view that shows its edits (the seed map for biomes, the caves x-ray for caves, the ore view for ores ...)");
                ui.checkbox(&mut self.shell.show_stats, "Preview statistics in the status bar");
                ui.menu_button("3D look", |ui| self.view3d.look_menu(ui));
                ui.separator();
                for (tab, label) in [(PreviewTab::Map, "Seed map"), (PreviewTab::View3d, "3D view"), (PreviewTab::Side, "Side view"), (PreviewTab::Builder, "Biome builder"), (PreviewTab::Structures, "Structures"), (PreviewTab::Atmosphere, "Atmosphere")] {
                    if ui.radio(self.tab == tab, label).clicked() {
                        self.tab = tab;
                    }
                }
            });
            ui.menu_button("Generate", |ui| {
                if self.live.is_some() {
                    if ui.button("Disconnect").on_hover_text("Close the connection to the server; the document stays open").clicked() {
                        self.live = None;
                        self.message = Some((true, "Disconnected.".to_string()));
                        ui.close();
                    }
                } else if ui.button("Connect to server ...").on_hover_text("Connect to a running server with the worldgen extension on (its folder holds worldgen/admin.json): publish and activate configs live").clicked() {
                    action = Some(Action::PickServer);
                    ui.close();
                }
                ui.separator();
                if self.fly.is_some() {
                    if ui.button("Stop fly-through").on_hover_text("Close the game and stop the throw-away server").clicked() {
                        if let Some(s) = &self.fly {
                            s.stop();
                        }
                        ui.close();
                    }
                } else {
                    let fly = ui.add_enabled(valid, egui::Button::new("Fly through"));
                    let fly = if valid {
                        fly.on_hover_text("Start a throw-away world with this draft at the spot picked on the map, and join it in creative mode in the game")
                    } else {
                        fly.on_disabled_hover_text("Fix the problems first: the server would refuse this config")
                    };
                    if fly.clicked() {
                        self.start_fly();
                        ui.close();
                    }
                }
                ui.horizontal(|ui| {
                    ui.label("Fly-through view distance");
                    ui.add(egui::DragValue::new(&mut self.fly_view_distance).range(flythrough::MIN_VIEW_DISTANCE..=flythrough::MAX_VIEW_DISTANCE).suffix(" chunks"))
                        .on_hover_text("The throw-away server's view-distance: the render distance in the game cannot go past it (the server's own default is 10). Real chunks are generated out to this distance, so a high value takes longer and needs more memory. 3 to 80; the game's own render distance and other options are kept between fly-throughs");
                });
                ui.checkbox(&mut self.fly_keep, "Keep the fly-through world").on_hover_text("Keep the throw-away world's folder when the fly-through ends (its path is shown)");
                ui.separator();
                let can = self.can_apply();
                if ui.add_enabled(can, egui::Button::new("Apply to this world")).on_hover_text("Only for an opened world folder").clicked() {
                    self.apply_to_world();
                    ui.close();
                }
                if ui.add_enabled(self.wg.undo_target().is_some() && !read_only && !self.pack_page.busy() && matches!(self.source, Source::World(_)), egui::Button::new("Activate previous version")).clicked() && !self.pack_page.busy() {
                    self.activate_previous();
                    ui.close();
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.add(sc("Keyboard shortcuts", "F1")).clicked() {
                    self.shell.show_help = true;
                    ui.close();
                }
                if ui.button("Tour").on_hover_text("A short guided tour: pick a preset, layers, regions, the preview, problems, export").clicked() {
                    self.tour.restart();
                    ui.close();
                }
                if ui.button("Start screen").clicked() {
                    self.shell.start_open = true;
                    ui.close();
                }
                ui.label(RichText::new(format!("World Studio - {VERSION}")).weak());
            });
        });
        action
    }

    /// The strip over the columns of an opened world: seed, generator, the enable / apply / upgrade buttons, the version line.
    fn world_strip(&mut self, ui: &mut egui::Ui) {
        let mut want_upgrade = false;
        let mut want_enable = false;
        let mut want_apply = false;
        let mut want_previous = false;
        let valid = self.editor.issues().is_empty();
        let wg = self.wg.clone();
        let dirty = self.editor.dirty();
        let busy = !matches!(self.upgrade, UpgradeUi::Idle) || self.pack_page.busy();
        let want_height = self.editor.cfg().gen.terrain.max_height;
        if let Source::World(w) = &mut self.source {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Seed {}   generator {}", w.seed, w.generator));
                // (WG-UPG: only for a world that can be upgraded: layered, not upgraded yet, nobody has it open)
                // (WG-QUICK: custom world gen at the world's own height, then the apply button and the version line)
                if checks::enable_ok(&w.folder) {
                    let b = ui.add_enabled(!dirty && !busy, egui::Button::new("Enable custom world gen ..."));
                    let b = if dirty { b.on_disabled_hover_text("Save or discard the changes first: the world is read again after this") } else { b.on_hover_text("A backup of the world folder is made first (a .zip next to it); the world keeps its height and its chunks") };
                    want_enable = b.clicked();
                }
                if let Some((active, all)) = &wg.versions {
                    let can = valid && !busy && checks::apply_ok(&w.folder);
                    let b = ui.add_enabled(can, egui::Button::new("Apply to this world"));
                    let b = if can {
                        b.on_hover_text("Store this config as a new version of the world and make it the active one. Chunks made from now on use it and blend into the existing ones; chunks that exist keep their terrain")
                    } else if !valid {
                        b.on_disabled_hover_text("Fix the problems first")
                    } else {
                        b.on_disabled_hover_text("The world is open in the game: close it first")
                    };
                    want_apply = b.clicked();
                    ui.label(format!("Active version {active} of {}", all.len()));
                    let target = wg.undo_target();
                    let back = ui.add_enabled(target.is_some() && !busy && !w.lock.is_held(), egui::Button::new("Activate previous"));
                    let back = match target {
                        Some(t) => back.on_hover_text(format!("Go back to version {t}")),
                        None => back.on_disabled_hover_text("There is no earlier version"),
                    };
                    want_previous = back.clicked();
                }
                if mc_core::worldgen_upgrade::check(&w.folder, mc_worldgen_config::WorldBounds::TALL, false).is_ok() {
                    let b = ui.add_enabled(!dirty && !busy, egui::Button::new("Upgrade to deep & tall world ..."));
                    let b = if dirty { b.on_disabled_hover_text("Save or discard the changes first: the world is read again after the upgrade") } else { b.on_hover_text("One way: a backup of the world folder is made first (a .zip next to it), then the world gets the range -128 to 512") };
                    want_upgrade = b.clicked();
                }
                if let open::Lock::Held(why) = &w.lock {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Read-only: {why}."));
                    if ui.small_button("Check again").clicked() {
                        w.lock = open::lock_state(&w.folder, SystemTime::now());
                    }
                }
                for n in &w.notes {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
                // (WG-TALL-320) the config reaches higher than the world is tall
                if let Some(n) = open::height_note(&w.folder, want_height) {
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                }
            });
        }
        if want_upgrade {
            self.upgrade = UpgradeUi::Asking(WorldOp::Tall);
        }
        if want_enable {
            self.upgrade = UpgradeUi::Asking(WorldOp::Enable);
        }
        if want_apply {
            self.apply_to_world();
        }
        if want_previous {
            self.activate_previous();
        }
    }

    /// The current page (the problem list is in the bottom panel).
    fn middle(ui: &mut egui::Ui, page: Page, cx: &Cx, ops: &mut Vec<Op>) {
        // (MC_STUDIO_SCROLL=<px>: the page starts scrolled, for screenshots of the lower sections)
        let mut area = egui::ScrollArea::both().auto_shrink([false, false]);
        if let Some(px) = std::env::var("MC_STUDIO_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
            area = area.vertical_scroll_offset(px);
        }
        area.show(ui, |ui| ui_pages::show_page(ui, page, cx, ops));
    }

    /// The preview pane: the 2D seed map (WG-B2) or the 3D view (WG-B3), and a summary of the changes.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn preview(map: &mut map_ui::MapView, v3: &mut view3d::View3d, side: &mut side_ui::SideView, builder: &mut builder::BuilderView, structs: &mut structures_ui::StructuresPage, atmos: &mut atmos_ui::AtmosPage, tools: &mut tools::Tools, tab: &mut PreviewTab, follow: &mut bool, big: &mut bool, ore_focus: Option<u8>, gizmo_carver: Option<(bool, usize)>, source: &Source, editor: &Editor, page: Page, ui: &mut egui::Ui, cx: &Cx, ops: &mut Vec<Op>) {
        // the tab strip stays put; the tab's content scrolls under it
        let p = theme::palette(ui.visuals().dark_mode);
        // (studio UX audit 1) a problem anywhere in the draft pauses every preview: say so above them, with the problem and a way to it
        if let Some((text, target)) = ui_pages::paused_banner(cx.cur, cx.issues) {
            egui::Frame::NONE.fill(p.raised).stroke(egui::Stroke::new(1.0, p.warn)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(t) = target.filter(|t| *t != page) {
                            if ui.small_button(format!("Go to {}", t.title())).on_hover_text("Open the page of this problem; the previews update once it is fixed").clicked() {
                                ops.push(Op::Focus(format!("goto:page={}", t.title())));
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(format!("Preview paused: {text}")).color(p.warn)).truncate());
                        });
                    });
                });
            });
            ui.add_space(2.0);
        }
        ui.horizontal(|ui| {
            for (t, label, tip) in [
                (PreviewTab::Map, "Seed map", "The 2D map of the seed: biomes, rivers and the spot the other views look at (M)"),
                (PreviewTab::View3d, "3D view", "The real terrain and decoration of the seed around the spot picked on the map (V)"),
                (PreviewTab::Side, "Side view", "A vertical cut through the terrain coloured by biome: the vertical biomes (bands) show as layers (X)"),
                (PreviewTab::Structures, "Structures", "The selected structure of the Structures page placed in the world: a village with the house forced in, or the structure at the middle of the area (T)"),
                (PreviewTab::Builder, "Biome builder", "Test bed: your biome forced at the middle of a small area with the seed's own biomes around it. Isometric slice: the biome alone, cut away. Both follow every edit (B)"),
                (PreviewTab::Atmosphere, "Atmosphere", "Test bed with the particles and haze of the Atmosphere page running live: time, weather, and a biome border to cross"),
            ] {
                if theme::tab(ui, p, label, *tab == t).on_hover_text(tip).clicked() {
                    *tab = t;
                }
            }
            if *tab == PreviewTab::Map && map.picked().is_some() && ui.small_button("Show the picked spot in 3D").clicked() {
                *tab = PreviewTab::View3d;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(if *big { "Show panels" } else { "Hide panels" }).on_hover_text("Tab: only the viewport, or all the panels again").clicked() {
                    *big = !*big;
                }
                ui.checkbox(follow, "Follow the page").on_hover_text("Opening a page switches the viewport to the view that shows its edits (the seed map for biomes, the caves x-ray for caves, the ore view for ores ...)");
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("preview").auto_shrink([false, false]).show(ui, |ui| {
            let world_seed = match source {
                Source::World(w) => Some(w.seed),
                Source::Live(l) => Some(l.seed),
                _ => None,
            };
            map.area_chunks = if *tab == PreviewTab::Map && map.picked().is_some() { v3.region_chunks() } else { 0 };
            // (ST-ONBOARD) regions the Region tool dropped are in the preview only: the views get the document's config with them forced in
            let forced = tools.preview_gen(&editor.cfg().gen);
            let forced_hash = format!("{}{}", editor.hash(), tools.preview_tag());
            let (view_gen, view_hash): (&GenConfig, &str) = match &forced {
                Some(g) => (g, forced_hash.as_str()),
                None => (&editor.cfg().gen, editor.hash()),
            };
            let pal = theme::palette(ui.visuals().dark_mode);
            tools.bar(ui, pal, view_gen);
            let tool_on = tools.active != tools::Tool::Look;
            let marks = tools.marks();
            map.tool_active = tool_on && *tab == PreviewTab::Map;
            map.marks = marks.clone();
            v3.set_tool_pick(tool_on && *tab == PreviewTab::View3d);
            v3.set_tool_marks(marks);
            // both tabs keep following the document, so switching is instant
            let input = map_ui::MapInput { gen: view_gen, hash: view_hash, valid: editor.issues().is_empty(), world_seed };
            match *tab {
                PreviewTab::Map => map.show(ui, &input),
                PreviewTab::Side => {
                    map.follow(&input, ui.ctx());
                    side.show(ui, &side_ui::Input { gen: input.gen, hash: input.hash, valid: input.valid, seed: map.seed(), pick: map.picked(), map_centre: map.centre_block() });
                }
                PreviewTab::Builder => {
                    map.follow(&input, ui.ctx());
                    let all = surface::all_biomes(cx.cur);
                    let custom = surface::custom_biomes(cx.cur);
                    let first_surface = vertical::arr(cx.cur, "band_biomes").iter().find(|b| b.get("base_height").is_some()).and_then(|b| b.get("id")?.as_i64());
                    builder.sync_look(&v3.look);
                    builder.follow_editor(vertical::selected_biome_id(ui.ctx(), cx.cur));
                    builder.show(ui, &builder::BuilderInput { gen: input.gen, hash: input.hash, valid: input.valid, cfg: editor.cfg(), map_seed: map.seed(), biomes: &all, custom: &custom, gizmo_doc: Some((cx.cur, cx.read_only)) }, first_surface);
                    ops.extend(builder.take_ops());
                }
                PreviewTab::Structures => {
                    map.follow(&input, ui.ctx());
                    let spec = structs.spec();
                    structs.bed.sync_look(&v3.look);
                    structs.bed.show(ui, spec, &structures_ui::BedInput { gen: input.gen, hash: input.hash, valid: input.valid, cfg: editor.cfg(), map_seed: map.seed() });
                }
                PreviewTab::Atmosphere => {
                    map.follow(&input, ui.ctx());
                    let info = atmos_ui::WorldInfo::of(editor.cfg());
                    atmos.show_preview(ui, &atmos_ui::BedInputs { gen: input.gen, hash: input.hash, valid: input.valid, cfg: editor.cfg(), map_seed: map.seed() }, &info, &v3.look);
                }
                PreviewTab::View3d => {
                    map.follow(&input, ui.ctx());
                    // WG-C5: the real world the blend preview blends against (a superflat world has no generator config)
                    let real = match source {
                        Source::World(w) if !w.generator.eq_ignore_ascii_case("flat") => Some(blend_preview::RealWorld::Folder { dir: w.folder.clone(), seed: w.seed, generator: w.generator.clone() }),
                        Source::Live(l) => Some(blend_preview::RealWorld::Live { picked: l.folder.clone(), seed: l.seed, level: l.name.clone() }),
                        _ => None,
                    };
                    // (ST-LAYERS-UI) Alt+click on a layer's eye: the 3D view shows the config with only that layer on
                    let eye_gen = layers_panel::solo_config(ui.ctx(), input.gen);
                    let eye_hash = format!("{}{}", input.hash, layers_panel::solo_tag(ui.ctx()));
                    let focus = match gizmo_carver {
                        Some((deep, i)) if v3.mode() == mesh::Mode::Caves => gizmo::Focus::Carver { deep, i },
                        _ => gizmo::Focus::None,
                    };
                    v3.show(
                        ui,
                        &view3d::Input {
                            gen: eye_gen.as_ref().unwrap_or(input.gen),
                            hash: if eye_gen.is_some() { &eye_hash } else { input.hash },
                            valid: input.valid,
                            seed: map.seed(),
                            pick: map.picked(),
                            map_centre: map.centre_block(),
                            ore_focus,
                            cfg: editor.cfg(),
                            real,
                            gizmo: Some(view3d::GizmoIn { doc: cx.cur, focus, read_only: cx.read_only }),
                        },
                        structs.pick_mut(),
                    );
                    ops.extend(v3.take_ops());
                }
            }
            // a click of the active tool
            if tool_on {
                let seed = map.seed();
                match *tab {
                    PreviewTab::Map => {
                        if let Some((x, z)) = map.take_tool_click() {
                            tools.click(view_gen, seed, x, z, None);
                            ui.ctx().request_repaint();
                        }
                    }
                    PreviewTab::View3d => {
                        if let Some((x, y, z)) = v3.take_tool_hit() {
                            tools.click(view_gen, seed, x, z, Some(y));
                            ui.ctx().request_repaint();
                        }
                    }
                    _ => {}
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

    /// WG-UPG / WG-QUICK: the confirmation (with the warning), the wait, and the reload of the world afterwards.
    fn upgrade_dialog(&mut self, ctx: &egui::Context) {
        let folder = match &self.source {
            Source::World(w) => w.folder.clone(),
            _ => {
                self.upgrade = UpgradeUi::Idle;
                return;
            }
        };
        match &self.upgrade {
            UpgradeUi::Idle => {}
            UpgradeUi::Asking(op) => {
                let op = *op;
                let (title, go_text, warning) = match op {
                    WorldOp::Tall => ("Upgrade to deep & tall world", "Back up and upgrade", mc_core::worldgen_upgrade::warning(mc_worldgen_config::WorldBounds::TALL)),
                    WorldOp::Enable => ("Enable custom world gen", "Back up and enable", mc_core::worldgen_upgrade::enable_warning()),
                };
                let mut go = None;
                egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.set_max_width(460.0);
                    ui.label(warning);
                    ui.horizontal(|ui| {
                        if ui.button(go_text).clicked() {
                            go = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            go = Some(false);
                        }
                    });
                });
                match go {
                    Some(true) => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let (dir, repaint) = (folder, ctx.clone());
                        std::thread::spawn(move || {
                            // (S5: a panic in the worker is an error for the window, not a "Working" window that never ends)
                            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match op {
                                WorldOp::Tall => mc_core::worldgen_upgrade::upgrade_world(&dir, &mc_core::worldgen_upgrade::UpgradeOptions { deep_biome: true, ..Default::default() })
                                    .map(|report| format!("Upgraded to {}..{}. Backup: {}", report.bounds.min_y, report.bounds.max_y, report.backup.display())),
                                WorldOp::Enable => mc_core::worldgen_upgrade::enable_worldgen(&dir, false)
                                    .map(|report| format!("Custom world gen is enabled. Edit the biome rarity, then press Apply to this world. Backup: {}", report.backup.display())),
                            }))
                            .unwrap_or_else(|_| Err("the upgrade stopped unexpectedly".to_string()));
                            let _ = tx.send(result);
                            repaint.request_repaint();
                        });
                        self.upgrade = UpgradeUi::Working(rx);
                    }
                    Some(false) => self.upgrade = UpgradeUi::Idle,
                    None => {}
                }
            }
            UpgradeUi::Working(rx) => {
                let result = upgrade_poll(rx);
                egui::Window::new("Working").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label("Making the backup and changing the world. This can take a while for a big world.");
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                if let Some(r) = result {
                    self.upgrade = UpgradeUi::Idle;
                    match r {
                        Ok(text) => {
                            self.load_world(folder);
                            self.message = Some((true, text));
                        }
                        Err(e) => self.message = Some((false, format!("The world was not changed: {e}"))),
                    }
                }
            }
        }
    }

    /// WG-F5: "Import pack ...": pick a `.mcwg`, read it against the opened world's biome ids and show the summary.
    fn import_pack(&mut self, ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new().set_title("Import a world gen pack").add_filter("World gen pack", &[mc_worldgen_config::pack::EXTENSION]);
        if let Some(path) = dialog.pick_file() {
            self.pack.start_import(ctx, &path, registry_of(&self.source), self.editor.cfg());
        }
    }

    /// MC_STUDIO_EXPORT_TO: the export without the window, once the map has its picture.
    fn auto_export(&mut self, ctx: &egui::Context) {
        let Some(path) = self.export_to.clone() else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let time = ctx.input(|i| i.time);
        if time < 2.0 || !(self.map.settled() || time > 40.0) {
            return;
        }
        self.export_to = None;
        let cfg = self.editor.cfg().clone();
        let meta = mc_worldgen_config::pack::PackMeta { name: cfg.name.clone(), author: "World Studio".into(), description: "Exported by the Studio's test hook.".into() };
        let preview = self.map.snapshot_rgba().and_then(|(w, h, rgba)| pack_ui::encode_preview(w, h, &rgba, pack_ui::PREVIEW_SIDE));
        let result = mc_worldgen_config::pack::write_pack_file(&path, &cfg, &meta, &format!("World Studio {VERSION}"), preview.as_deref());
        println!("export: {} preview {} bytes: {:?}", path.display(), preview.as_ref().map_or(0, Vec::len), result);
        self.allow_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn pack_dialog(&mut self, ctx: &egui::Context) {
        self.auto_export(ctx);
        if !self.pack.is_open() {
            return;
        }
        let outcome = self.pack.show(ctx, self.editor.cfg(), self.editor.issues().is_empty(), &self.map);
        match outcome {
            pack_ui::Outcome::None => {}
            pack_ui::Outcome::Message(ok, text) => self.message = Some((ok, text)),
            pack_ui::Outcome::Load(cfg, text) => {
                // one undoable step on the open document (the source stays: a world is still applied through "Apply to this world")
                let cfg = *cfg;
                if self.vanilla.0 != cfg.base {
                    self.vanilla = vanilla_for(cfg.base);
                }
                if !self.read_only() && self.editor.replace_config(cfg, ctx.input(|i| i.time)) {
                    self.message = Some((true, text));
                } else if self.read_only() {
                    self.message = Some((false, "The game has this world open: read-only. Nothing was loaded.".into()));
                } else {
                    self.message = Some((true, "The pack is the same as the open config.".into()));
                }
            }
        }
    }

    /// The content the pages would write into a pack (what a part export reads); `Err`: the first thing wrong on a page.
    fn parts_content(&self) -> Result<std::collections::BTreeMap<String, Vec<u8>>, String> {
        let mut m = self.structs.pack_entries()?;
        m.extend(self.ents.pack_entries()?);
        m.extend(self.loot.pack_entries()?);
        Ok(m)
    }

    /// The names the pages already use (an import renames what clashes).
    fn parts_names(&self) -> parts::Names {
        parts::Names {
            entities: self.ents.items.iter().map(|i| i.name.clone()).collect(),
            textures: self.ents.textures.iter().map(|t| t.stem.clone()).collect(),
            structures: self.structs.items.iter().map(|i| i.name.clone()).collect(),
            loot: self.loot.items.iter().map(|i| i.name.clone()).collect(),
            stamps: stamps_ui::known().into_iter().map(|k| k.name).collect(),
        }
    }

    /// Parts (`.mcpart`): a request from a button or a dropped file, the windows, and what an import does.
    fn parts_dialog(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(parts::EXTENSION))).collect());
        if let Some(p) = dropped.into_iter().next() {
            parts_ui::request(ctx, parts_ui::Request::ImportFile(p));
        }
        match parts_ui::take_request(ctx) {
            Some(parts_ui::Request::Export(picked)) => match self.parts_content() {
                Ok(content) => {
                    stamps_ui::note_refs(self.editor.doc());
                    let stamps: Vec<(String, String)> = stamps_ui::known().into_iter().map(|k| (k.name, k.sha)).collect();
                    let pack_id = self.pack_page.effective_id();
                    let src = parts::Source { doc: self.editor.doc(), vanilla: &self.vanilla.1, content: &content, pack_id: &pack_id, stamps: &stamps };
                    let cat = parts::catalogue(&src);
                    self.parts.start_export(cat, &picked, &self.pack_page.name, &self.pack_author);
                }
                Err(e) => self.message = Some((false, format!("Fix the pages first, a part is made of valid pieces: {e}"))),
            },
            Some(parts_ui::Request::Import) => {
                let dialog = rfd::FileDialog::new().set_title("Import parts").add_filter("World Studio part", &[parts::EXTENSION]);
                if let Some(path) = dialog.pick_file() {
                    self.parts.start_import(&path);
                }
            }
            Some(parts_ui::Request::ImportFile(path)) => self.parts.start_import(&path),
            None => {}
        }
        if !self.parts.is_open() {
            return;
        }
        let names = self.parts_names();
        let pack_id = self.pack_page.effective_id();
        let read_only = self.read_only();
        let hash = self.editor.hash().to_string();
        let env = parts_ui::Env { doc: self.editor.doc(), hash: &hash, reg: &self.reg_names, pack_id: &pack_id, base: self.editor.cfg().base, names, read_only };
        let outcome = self.parts.show(ctx, &env);
        match outcome {
            parts_ui::Outcome::None => {}
            parts_ui::Outcome::Message(ok, text) => self.message = Some((ok, text)),
            parts_ui::Outcome::Apply(plan, name) => self.apply_parts(ctx, *plan, &name),
            parts_ui::Outcome::Undo => self.undo_parts(),
        }
    }

    /// Puts an import plan into the pack: stamps into the library, the world gen edit as one undo step, the content onto the pages.
    fn apply_parts(&mut self, ctx: &egui::Context, plan: parts::Plan, name: &str) {
        if self.read_only() {
            self.message = Some((false, "The game has this world open: read-only. Nothing was imported.".into()));
            return;
        }
        let mut problems = plan.problems.clone();
        for (n, bytes) in &plan.stamps {
            if let Err(e) = stamps_ui::import_bytes(n, bytes) {
                problems.push(format!("the stamp {n} could not be saved: {e}"));
            }
        }
        let key = self.parts.next_key();
        let mut doc_step = false;
        if !plan.edits.is_empty() {
            let now = ctx.input(|i| i.time);
            match parts_ui::apply_edits(&mut self.editor, &plan.edits, &key, now) {
                Ok(changed) => doc_step = changed,
                Err(e) => {
                    self.message = Some((false, format!("Nothing was imported: {e}")));
                    return;
                }
            }
        }
        let c = plan.content.clone();
        problems.extend(self.ents.add_imported(c.entities.clone(), c.textures.clone(), c.spawns.clone()));
        problems.extend(self.structs.add_imported(c.structures.clone()));
        self.loot.add_imported(c.loot.clone());
        self.parts.undo = Some(parts_ui::UndoInfo {
            key,
            doc_step,
            // (the textures as the page stored them)
            textures: c.textures.iter().filter_map(|(n, _)| self.ents.texture_png(n).map(|p| (n.clone(), p))).collect(),
            entities: c.entities,
            structures: c.structures,
            loot: c.loot,
            rules: c.spawns,
        });
        self.parts.problems = problems.clone();
        self.message = Some((problems.is_empty(), format!("Imported {} piece{} from \"{name}\".{}", plan.added, if plan.added == 1 { "" } else { "s" }, if problems.is_empty() { String::new() } else { format!(" {} problem{}: see Problems.", problems.len(), if problems.len() == 1 { "" } else { "s" }) })));
        self.parts.done = Some(parts_ui::Done { part: name.to_string(), lines: parts::summary(&plan), problems, undoable: true });
    }

    /// "Undo this import": the world gen edit (when nothing was edited after it) and the content the import added.
    fn undo_parts(&mut self) {
        let Some(u) = self.parts.undo.take() else { return };
        let mut note = "Took the import back.".to_string();
        if u.doc_step && !parts_ui::undo_doc(&mut self.editor, &u.key) {
            note = "Took back the entities, structures and loot tables; the world gen edit was followed by other edits, so use Undo / the history for it.".into();
        }
        self.ents.remove_imported(&u.entities, &u.textures, &u.rules);
        self.structs.remove_imported(&u.structures);
        self.loot.remove_imported(&u.loot);
        self.parts.done = None;
        self.parts.problems.clear();
        self.message = Some((true, note));
    }

    /// "Save workspace as": a name box.
    fn workspace_dialog(&mut self, ctx: &egui::Context) {
        let Some(name) = self.shell.ws_dialog.as_mut() else { return };
        let mut done = None;
        egui::Window::new("Save workspace").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("Name of the workspace (the panels as they are now):");
            let edit = ui.add(egui::TextEdit::singleline(name).desired_width(240.0));
            edit.request_focus();
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() || enter {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        if let Some(save) = done {
            let name = self.shell.ws_dialog.take().unwrap_or_default();
            if save {
                match self.shell.dock.save_as(&name) {
                    Some(n) => self.message = Some((true, format!("Saved the workspace '{n}'."))),
                    None => self.message = Some((false, "A workspace needs a name.".into())),
                }
            }
        }
    }

    /// ST-LAYERS-UI: a document that still holds node graphs is offered the move to layers once, when it opens.
    fn layers_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.layers_prompt else { return };
        if self.shell.start_open {
            return;
        }
        let Some(answer) = layers_panel::prompt(ctx, pending, self.read_only()) else { return };
        self.layers_prompt = None;
        let how = match answer {
            layers_panel::Answer::Convert => layers_panel::Migrate::Convert,
            layers_panel::Answer::KeepLegacy => layers_panel::Migrate::KeepLegacy,
            layers_panel::Answer::Later => return,
        };
        let now = ctx.input(|i| i.time);
        if let Some(op) = layers_panel::migrate_all(self.editor.doc(), how) {
            self.apply(vec![op], now);
        }
    }

    /// S1: what a crash would lose, as a draft: the config, the pack page's texts and the pages' content (a page that does not build is left out).
    fn draft_snapshot(&self) -> draft::Snapshot {
        // (item by item: one structure that needs a change or a half-typed entity does not take its page, or the others, out of the draft)
        let mut entries = std::collections::BTreeMap::new();
        for m in [self.structs.draft_entries(), self.ents.draft_entries(), self.loot.draft_entries(), self.atmos.draft_entries()] {
            entries.extend(m);
        }
        let any_item = !self.structs.items.is_empty() || !self.ents.items.is_empty() || !self.ents.textures.is_empty() || !self.ents.rules.is_empty() || !self.loot.items.is_empty() || !self.atmos.emitters.is_empty() || !self.atmos.profiles.is_empty();
        let keep_pages;
        let pages = if entries.is_empty() {
            // (pages that hold something but nothing valid: the last good draft of them stays)
            keep_pages = any_item;
            None
        } else {
            let meta = mc_content::Meta { id: draft::PAGES_ID.into(), name: "Studio draft".into(), author: String::new(), description: String::new(), version: "1".into(), needs: Vec::new() };
            let built = mc_content::ContentPack::build(&meta, "World Studio draft", None, entries).ok().and_then(|p| p.to_bytes().ok());
            // (a build that fails keeps the previous good pages file instead of deleting it)
            keep_pages = built.is_none();
            built
        };
        let p = &self.pack_page;
        draft::Snapshot {
            title: self.editor.cfg().name.clone(),
            cfg_json: self.editor.cfg().version_file_json(),
            pack: serde_json::json!({"name": p.name, "id": p.id, "author": p.author, "version": p.version, "description": p.description, "include_worldgen": p.include_worldgen, "include_preview": p.include_preview}),
            pages,
            keep_pages,
            owns: [self.structs.from_pack, self.ents.from_pack, self.loot.from_pack, self.atmos.from_pack],
        }
    }

    /// S1, once a frame: while something is modified the draft is written every [`draft::INTERVAL`] seconds; when nothing is modified any more (saved,
    /// applied, published, discarded) the draft file goes. Not while the offer of the last run's draft waits for an answer.
    fn draft_tick(&mut self, now: f64, unsaved: bool) {
        if !self.draft.active() {
            return;
        }
        if !unsaved {
            if self.draft.written {
                self.draft.clear();
            }
            self.draft.pending_since = None;
            return;
        }
        let since = *self.draft.pending_since.get_or_insert(now);
        if self.read_only() || now - since.max(self.draft.last_write) < draft::INTERVAL {
            return;
        }
        self.draft.last_write = now;
        let snap = self.draft_snapshot();
        match self.draft.write(&snap) {
            Ok(()) => {
                self.draft.written = true;
                self.draft.error = None;
            }
            Err(e) => {
                // (said once; the next write may work)
                if self.draft.error.is_none() {
                    self.message = Some((false, format!("The recovery draft could not be written: {e}")));
                }
                self.draft.error = Some(e.to_string());
            }
        }
    }

    /// S1: the offer at the start after a crash: the document, the pack texts and the pages of the draft come back as modified work.
    fn draft_dialog(&mut self, ctx: &egui::Context) {
        let Some(found) = self.draft.offer.clone() else { return };
        let mut answer = None;
        egui::Window::new("Recover unsaved work").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("World Studio did not close normally last time. '{}' had changes that were not saved ({}).", found.snapshot.title, draft::ago(found.saved_at)));
            ui.horizontal(|ui| {
                if ui.button("Restore").clicked() {
                    answer = Some(true);
                }
                if ui.button("Discard").clicked() {
                    answer = Some(false);
                }
            });
        });
        match answer {
            Some(true) => {
                self.draft.offer = None;
                self.draft_restore(&found);
                // (the draft files stay: they are the safety net until the work is saved)
                self.draft.written = true;
                self.draft.last_write = ctx.input(|i| i.time);
            }
            Some(false) => self.draft.discard_offer(),
            None => {}
        }
    }

    fn draft_restore(&mut self, found: &draft::Found) {
        let s = &found.snapshot;
        let mut notes = Vec::new();
        // (M4: the pack texts and the pages come back even when the config does not read)
        match mc_worldgen_config::WorldgenConfig::from_json_str(&s.cfg_json) {
            Ok(cfg) => {
                self.shell.start_open = false;
                self.replace(cfg, Source::Untitled("recovered draft".into()));
                self.editor.mark_unsaved();
            }
            Err(e) => {
                notes.push(format!("the world gen could not be read: {e}"));
            }
        };
        self.pack_page.restore_texts(&s.pack);
        if let (Some(bytes), Some(dir)) = (&s.pages, self.draft.dir.clone()) {
            match draft::pages_world(&dir, bytes) {
                Ok(world) => {
                    self.shell.start_open = false;
                    for r in [self.structs.load_from_world(&world, draft::PAGES_ID), self.ents.load_from_world(&world, draft::PAGES_ID), self.loot.load_from_world(&world, draft::PAGES_ID), self.atmos.load_from_world(&world, draft::PAGES_ID)] {
                        if let Err(e) = r {
                            notes.push(format!("the pages could not be restored: {e}"));
                        }
                    }
                    let _ = std::fs::remove_dir_all(&world);
                    self.structs.mark_unsaved();
                    self.ents.mark_unsaved();
                    self.loot.mark_unsaved();
                    self.atmos.mark_unsaved();
                }
                Err(e) => notes.push(format!("the pages could not be restored: {e}")),
            }
        }
        // M2: the pages hold what the draft has, but they own their whole section of a pack only when they did when it was written (an Apply /
        // Publish deletes what a page owning its section lacks: the pack's other structures, entities, spawns and atmosphere)
        [self.structs.from_pack, self.ents.from_pack, self.loot.from_pack, self.atmos.from_pack] = s.owns;
        let src = self.draft.offer_dir.take();
        if notes.is_empty() {
            // (the draft's folder stays until this window has written its own draft, or the work is saved)
            self.draft.adopted = src;
            self.message = Some((true, "Restored the unsaved work of the last run.".to_string()));
        } else {
            // M4: a draft that did not restore completely is never deleted: its files are moved to a folder of their own
            let kept = match (&src, &self.draft.base) {
                (Some(src), Some(base)) => match draft::quarantine(src, base) {
                    Ok(p) => format!("The draft files were kept in {}", p.display()),
                    Err(e) => format!("The draft files stay in {} ({e})", src.display()),
                },
                _ => "The draft files were not moved.".to_string(),
            };
            self.message = Some((false, format!("Restored what could be read; {}. {kept}", notes.join("; "))));
        }
    }

    /// M-S2: the work is written as a recovery draft now (the GPU is gone and the window will close).
    fn emergency_save_draft(&mut self) -> bool {
        if !self.draft.active() || self.read_only() {
            return false;
        }
        let snap = self.draft_snapshot();
        self.draft.write(&snap).is_ok()
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        self.draft_dialog(ctx);
        self.layers_dialog(ctx);
        self.upgrade_dialog(ctx);
        self.pack_dialog(ctx);
        self.parts_dialog(ctx);
        let Some(action) = self.confirm.clone() else { return };
        let mut done = None;
        egui::Window::new("Unsaved changes").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let parts = self.unsaved_parts();
            ui.label(format!("'{}' has changes that are not saved: {}. Discard them?", self.editor.cfg().name, if parts.is_empty() { "the world gen".to_string() } else { parts.join(", ") }));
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

/// What `run_pack_action` needs to know of its action after the match moved it.
enum ActionKind {
    Apply,
    Other,
}

/// What Ctrl+Z / Ctrl+Y act on for the page on screen (S2): the world gen edits belong to the world gen pages only.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum UndoTarget {
    Editor,
    Atmos,
    /// A content page without an undo of its own: the shortcut does nothing (and says so).
    Nothing,
}

fn undo_target(search_empty: bool, coming: Option<usize>) -> UndoTarget {
    match coming {
        _ if !search_empty => UndoTarget::Editor,
        None => UndoTarget::Editor,
        Some(shell::ATMOSPHERE_ENTRY) => UndoTarget::Atmos,
        Some(_) => UndoTarget::Nothing,
    }
}

/// The extra carver a document path or focus names: `carvers.extra[i]...` (surface) or `deep.carvers.extra[i]...`.
fn gizmo_carver_of(path: &str) -> Option<(bool, usize)> {
    let (deep, rest) = match path.strip_prefix("deep.carvers.extra[") {
        Some(r) => (true, r),
        None => (false, path.strip_prefix("carvers.extra[")?),
    };
    let n = rest.split_once(']')?.0;
    Some((deep, n.parse().ok()?))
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
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            draft: draft::DraftState::default(),
            framelog: framelog::FrameLog::from_env(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            side: side_ui::SideView::new(),
            builder: builder::BuilderView::new(),
            profile_gen: (String::new(), std::sync::Arc::new(mc_worldgen_config::GenConfig::default())),
            reg_names: Vec::new(),
            tab: PreviewTab::Map,
            follow_page: true,
            focus_ore: None,
            gizmo_carver: None,
            last_page: Page::Biomes,
            layers_prompt: None,
            fly: None,
            fly_status: flythrough::Status::Idle,
            fly_keep: false,
            fly_view_distance: flythrough::DEFAULT_VIEW_DISTANCE,
            fly_shot: None,
            live: None,
            deferred_sets: None,
            live_hook: None,
            upgrade: UpgradeUi::Idle,
            wg: WorldWg::default(),
            pack: pack_ui::PackUi::Idle,
            pack_author: String::new(),
            pack_page: content_ui::PackPage::default(),
            structs: structures_ui::StructuresPage::default(),
            ents: entities_ui::EntityContent::default(),
            loot: loot_ui::LootPage::default(),
            atmos: atmos_ui::AtmosPage::default(),
            stamps: stamps_ui::StampsPage::default(),
            parts: parts_ui::PartsUi::default(),
            export_to: None,
            shell: Shell::default(),
            tools: tools::Tools::default(),
            tour: tour::Tour::default(),
            advice: (String::new(), Vec::new()),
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

    /// ST-SHELL: a field edit made through the inspector's ops is one undo / redo step (the toolbar and Ctrl+Z go through the same editor),
    /// and a workspace moves the viewport and the inspector page.
    #[test]
    fn a_field_edit_undoes_and_redoes_and_a_workspace_moves_the_views() {
        let mut app = App {
            vanilla: vanilla_for(BaseKind::VanillaDefault),
            editor: Editor::new(WorldgenConfig::vanilla()),
            source: Source::Untitled("vanilla".into()),
            page: Page::Biomes,
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            draft: draft::DraftState::default(),
            framelog: framelog::FrameLog::from_env(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            side: side_ui::SideView::new(),
            builder: builder::BuilderView::new(),
            profile_gen: (String::new(), std::sync::Arc::new(mc_worldgen_config::GenConfig::default())),
            reg_names: Vec::new(),
            tab: PreviewTab::Map,
            follow_page: true,
            focus_ore: None,
            gizmo_carver: None,
            last_page: Page::Biomes,
            layers_prompt: None,
            fly: None,
            fly_status: flythrough::Status::Idle,
            fly_keep: false,
            fly_view_distance: flythrough::DEFAULT_VIEW_DISTANCE,
            fly_shot: None,
            live: None,
            deferred_sets: None,
            live_hook: None,
            upgrade: UpgradeUi::Idle,
            wg: WorldWg::default(),
            pack: pack_ui::PackUi::Idle,
            pack_author: String::new(),
            pack_page: content_ui::PackPage::default(),
            structs: structures_ui::StructuresPage::default(),
            ents: entities_ui::EntityContent::default(),
            loot: loot_ui::LootPage::default(),
            atmos: atmos_ui::AtmosPage::default(),
            stamps: stamps_ui::StampsPage::default(),
            parts: parts_ui::PartsUi::default(),
            export_to: None,
            shell: Shell::default(),
            tools: tools::Tools::default(),
            tour: tour::Tour::default(),
            advice: (String::new(), Vec::new()),
        };
        let before = app.editor.hash().to_string();
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 0.0);
        assert!(app.editor.dirty() && app.editor.can_undo());
        let edited = app.editor.hash().to_string();
        assert_ne!(edited, before);
        assert!(app.editor.undo());
        assert_eq!(app.editor.hash(), before);
        assert!(app.editor.can_redo() && app.editor.redo());
        assert_eq!(app.editor.hash(), edited);
        // the history panel's answer goes through the same editor
        shell::apply_history(&mut app.editor, (false, 1));
        assert_eq!(app.editor.hash(), before);
        shell::apply_history(&mut app.editor, (true, 1));
        assert_eq!(app.editor.hash(), edited);

        app.apply_workspace("Terrain");
        assert_eq!(app.tab, PreviewTab::View3d);
        assert_eq!(app.page, Page::Terrain);
        app.apply_workspace("Essentials");
        assert_eq!(app.tab, PreviewTab::Map);
        // the start screen closes when a document is opened
        app.shell.start_open = true;
        app.new_from_preset("vanilla");
        assert!(!app.shell.start_open);
    }

    /// WG-B4: a page asks for its preview (tab and 3D mode) when it opens, "follow the page" off keeps the preview where it is,
    /// and the ore view emphasises the ore that was edited or picked, on the Ores page only.
    #[test]
    fn opening_a_page_switches_the_preview_and_edits_pick_the_ore() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        assert_eq!((app.tab, app.page), (PreviewTab::Map, Page::Biomes));
        app.page = Page::Caves;
        app.follow_page_change();
        assert_eq!((app.tab, app.view3d.mode()), (PreviewTab::View3d, mesh::Mode::Caves));
        app.page = Page::Biomes;
        app.follow_page_change();
        assert_eq!((app.tab, app.view3d.mode()), (PreviewTab::Map, mesh::Mode::Surface));
        // terrain shows in both: the tab stays where the user put it
        app.tab = PreviewTab::View3d;
        app.page = Page::Terrain;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::View3d);
        // the same page again changes nothing; with the switch off nothing moves
        app.follow_page = false;
        app.page = Page::Biomes;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::View3d);
        app.follow_page = true;
        app.page = Page::Ores;
        app.follow_page_change();
        assert_eq!((app.tab, app.view3d.mode()), (PreviewTab::View3d, mesh::Mode::Ores));
        assert_eq!(app.ore_focus_block(), None, "nothing is emphasised before an ore is picked");

        // an edit of an ore emphasises it; a vanilla config has diamonds at index 6, gravel at 1
        app.apply(vec![Op::Set("ores[6].count".into(), json!(5))], 0.0);
        assert_eq!(app.focus_ore, Some(6));
        assert_eq!(app.ore_focus_block(), Some(56));
        app.apply(vec![Op::Focus("ores[1]".into())], 1.0);
        assert_eq!(app.ore_focus_block(), Some(13));
        assert!(!app.editor.dirty() || app.editor.cfg().gen.ores[6].count == 5.0, "the pointer changes no value");
        // a new ore is the focus, a removed one clears a focus that no longer exists
        let mut list = app.editor.doc()["ores"].as_array().unwrap().clone();
        list.push(json!({"block": 16, "size": 8, "count": 1, "min_y": 0, "max_y": 64, "dist": "linear"}));
        app.apply(vec![Op::Set("ores".into(), serde_json::Value::Array(list.clone()))], 2.0);
        assert_eq!(app.focus_ore, Some(list.len() - 1));
        list.truncate(3);
        app.apply(vec![Op::Set("ores".into(), serde_json::Value::Array(list))], 3.0);
        assert_eq!(app.focus_ore, None, "the focused ore is gone");
        // outside the Ores page nothing is emphasised
        app.apply(vec![Op::Focus("ores[2]".into())], 4.0);
        app.page = Page::Decoration;
        assert_eq!(app.ore_focus_block(), None);
    }

    /// WG-F3: the Surface biomes page edits the biome the builder shows, so opening it keeps the builder; any other page that asks for the seed
    /// map still takes the preview there. The shaping rows' profiles get the last valid document, and a document with problems only pauses them.
    #[test]
    fn the_builder_tab_stays_on_the_surface_page_and_the_profiles_follow_the_document() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        app.tab = PreviewTab::Builder;
        app.page = Page::Surface;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::Builder);
        app.page = Page::Biomes;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::Map);
        app.tab = PreviewTab::Builder;
        app.page = Page::Surface;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::Builder, "from any page");
        app.tab = PreviewTab::View3d;
        app.page = Page::Biomes;
        app.follow_page_change();
        app.page = Page::Surface;
        app.follow_page_change();
        assert_eq!(app.tab, PreviewTab::Map, "only the builder tab is kept: another tab follows the page's own wiring (the seed map)");
        // profiles
        let h0 = app.editor.hash().to_string();
        app.publish_profiles(&ctx);
        assert_eq!(app.profile_gen.0, h0);
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(70))], 1.0);
        app.publish_profiles(&ctx);
        assert_eq!((app.profile_gen.0.as_str(), app.profile_gen.1.terrain.sea_level), (app.editor.hash(), 70));
        app.apply(vec![Op::Set("terrain.sea_level".into(), json!(9999))], 2.0);
        assert!(!app.editor.issues().is_empty());
        app.publish_profiles(&ctx);
        assert_eq!(app.profile_gen.1.terrain.sea_level, 70, "a document with problems keeps the last valid one");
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
            dark: true,
            applied_dark: None,
            message: None,
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            draft: draft::DraftState::default(),
            framelog: framelog::FrameLog::from_env(),
            shot: None,
            map: map_ui::MapView::new(),
            view3d: view3d::View3d::new(),
            side: side_ui::SideView::new(),
            builder: builder::BuilderView::new(),
            profile_gen: (String::new(), std::sync::Arc::new(mc_worldgen_config::GenConfig::default())),
            reg_names: Vec::new(),
            tab: PreviewTab::Map,
            follow_page: true,
            focus_ore: None,
            gizmo_carver: None,
            last_page: Page::Biomes,
            layers_prompt: None,
            fly: None,
            fly_status: flythrough::Status::Idle,
            fly_keep: false,
            fly_view_distance: flythrough::DEFAULT_VIEW_DISTANCE,
            fly_shot: None,
            live: None,
            deferred_sets: None,
            live_hook: None,
            upgrade: UpgradeUi::Idle,
            wg: WorldWg::default(),
            pack: pack_ui::PackUi::Idle,
            pack_author: String::new(),
            pack_page: content_ui::PackPage::default(),
            structs: structures_ui::StructuresPage::default(),
            ents: entities_ui::EntityContent::default(),
            loot: loot_ui::LootPage::default(),
            atmos: atmos_ui::AtmosPage::default(),
            stamps: stamps_ui::StampsPage::default(),
            parts: parts_ui::PartsUi::default(),
            export_to: None,
            shell: Shell::default(),
            tools: tools::Tools::default(),
            tour: tour::Tour::default(),
            advice: (String::new(), Vec::new()),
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
        // (a clean document is replaced by the server's active version; an edited one is kept, see edits_made_while_connecting_are_not_replaced_silently)
        app.editor.mark_saved();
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
    fn content_pages_and_pack_details_count_as_unsaved_changes() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        assert!(!app.has_unsaved(), "a fresh Studio has nothing to lose");
        app.loot.items.push(loot_ui::LootItem { name: "t".into(), table: Default::default() });
        assert_eq!(app.unsaved_parts(), vec!["loot tables"]);
        app.request(&ctx, Action::NewPreset("wild-caves".into()));
        assert_eq!(app.confirm, Some(Action::NewPreset("wild-caves".into())), "the loot page's tables ask before a new document");
        app.confirm = None;
        app.loot.mark_saved();
        assert!(!app.has_unsaved());
        app.ents.items.push(entities_ui::VariantItem { name: "a".into(), def: mc_content::entities::EntityDef { base: "zombie".into(), ..Default::default() } });
        assert_eq!(app.unsaved_parts(), vec!["entities, spawns or textures"]);
        app.ents.mark_saved();
        app.pack_page.author = "me".into();
        assert_eq!(app.unsaved_parts(), vec!["the pack details"]);
        app.pack_page.mark_saved();
        assert!(!app.has_unsaved());
        // the sections a publish owns as a whole are the ones loaded from the pack
        assert!(app.replace_sections().is_empty());
        app.loot.from_pack = true;
        assert_eq!(app.replace_sections(), vec![mc_content::pack::Section::Loot]);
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
        assert_eq!(app.editor.cfg().gen.carvers.caves.rarity, 3.0);
    }
}
