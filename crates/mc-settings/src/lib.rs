//! The one registry of the non-vanilla settings (SET-ORG, `docs/decisions/pending/settings-organization.md`). **Data only, no dependencies**:
//! the game (`crates/client`), the launcher and the Server Manager read the same table, so adding an option is adding one row to
//! [`registry`] (SET-1; nothing reads it yet, SET-2 onwards move the callers over).
//!
//! A [`Setting`] is one key of one file: its page, its label (the same text in the game and the launcher), the kind of control, the
//! default, when a change applies, which renderer and which side (client, integrated or dedicated server) it belongs to, the old
//! environment variable names, and a one-sentence hint (the description beside the control in the game's pages). A [`Page`] is a screen of the
//! old tree (SET-3): a top-level page is a button of the hub; a page with a `parent` is a "..." button of that page. A page shows at most
//! [`MAX_CONTROLS`] controls and navigation buttons. The launcher and the Server Manager still group by [`Page`]; the game (SET-UI,
//! `docs/extensions/settings-ui/PLAN.md`) groups by [`UiPage`]: a few long scrolling pages, each row under a `category` header, with an
//! optional [`Cost`] tag on the graphics and performance rows. [`ui_page_settings`] lists a page in that order.
//!
//! Differences from the design text (3a): a key that has one partner per renderer (Render Distance: `render_distance` for Vulkan,
//! `render_distance_gl` for OpenGL; Graph Culling: `section_graph` / `section_graph_gl`) is two ordinary rows of the table - each key
//! has its own default, range and renderer - and the OpenGL one is [`Shown::With`] the Vulkan one: one button, which edits the key of the
//! running renderer. `KeyBinding` is not a control yet: the zoom key binding stays in Controls (decision 5b.3); the registry has only
//! the `zoom_key` switch.
//!
//! [`ext`], [`ext_ench`] and [`ext_files`] (SET-6b) are the same idea for the extensions' parameter files (`enchanting-rework.properties`,
//! `mob-difficulty.properties`): the schema of a commented `key=value` file, its explanations (the Server Manager's tooltips and the comments
//! written into the file), and the editor that keeps the comments.
//!
//! [`gpu_profile`] and [`gpu_tiers`] are the data of the GPU micro-bench (`docs/extensions/perf/GPU-MICROBENCH-PLAN.md`): the results file and the rules that turn an `auto` word into a tier.
//!
//! [`file`] is the one format of `rust-extensions.txt` (parse, the default rule, the text written, the atomic write) for the game's and the launcher's store.

pub mod ext;
pub mod ext_ench;
pub mod ext_files;
pub mod ext_vox;
pub mod file;
pub mod gpu_profile;
pub mod gpu_tiers;
pub mod logtime;
mod registry;

pub use registry::{LAUNCHER_DIFFERENCES, PAGES, SERVER_DIFFERENCES, SETTINGS};

/// The most controls plus navigation buttons one page shows (6 rows of vanilla's two-column grid).
pub const MAX_CONTROLS: usize = 12;

/// The inner width in GUI pixels a `Label: Value` button text must fit (a 150 px button; vanilla draws the text centred with no padding
/// but leaves the frame's pixel on both sides).
pub const BUTTON_TEXT_WIDTH: i32 = 148;

/// A page of the settings tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageId {
    Video,
    /// Video > Fog, Sky & Clouds: the fog (mode, start, scale, curve editor, depth fog), the sky, the stars, the sun and moon, and the clouds (near and far).
    FogSkyClouds,
    Details,
    /// Video > Fixes: the look fixes that are not vanilla (Slab Shading, Fishing Line, Watertight Seams, Item Model Fix).
    Fixes,
    /// Distant Terrain (LOD; a hub page, Video > Fog, Sky & Clouds is full and so is Video): the switch, the distance, the detail, the fade, the fog and the cache.
    DistantTerrain,
    /// Distant Terrain > Terrain From Seed (V2-7: the page held twelve): the seed switch, its threads and Accurate Near Trees.
    DistantSeed,
    /// Shine (SHINE, `docs/extensions/shine/PLAN.md`): the emissive glow, the coloured block light and the masked bloom.
    Shine,
    /// Atmosphere (ATM, `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md`): the master switch, the particles and the fog of a world's biome profiles (Particles holds twelve).
    Atmosphere,
    Performance,
    FrameRate,
    Vulkan,
    /// Performance > Advanced Performance (PERF-ADVANCED, user 2026-11-09): everything that gives the same picture faster is behind this page, not on the
    /// main Performance pages, which keep only what trades quality for speed. Its sub-pages are Optimisations, Culling and Vulkan Optimisations.
    PerfAdvanced,
    /// Performance > Advanced Performance > Optimisations: the same picture, faster, for both renderers and OpenGL (the rows that are not Vulkan-only): chunk
    /// loading threads and caps, the HUD cache, lazy animation, draw lists, parallel entities.
    Optimisations,
    /// Performance > Advanced Performance > Culling: the culling rows that leave the picture as it is (occlusion, graph, region, particle, face and GPU culling).
    PerfCulling,
    /// Performance > Advanced Performance > Vulkan Optimisations: the Vulkan renderer's same-picture rows (the page holds eleven already).
    VulkanOptimisations,
    LowEnd,
    Particles,
    Sounds,
    /// Music & Sounds > Voice Chat (VOICE): the microphone, the talk mode and the voice quality.
    VoiceChat,
    /// Voice on LAN (SETTINGS-AUDIT): the talk range, the shout range, the bitrate cap and the groups of the voice relay of a world opened to LAN (the dedicated server's `voice-*` keys).
    VoiceLan,
    /// Music & Sounds > "Villager Sounds..." (VOX-SND): one volume slider per kind of sound the villagers cause (a client sound option, not an overhaul switch).
    VillagerSounds,
    QualityOfLife,
    /// Quality of Life > Camera (shown as "Camera", was Zoom): the zoom key and what the zoom does (EXT-ZOOM, EXT-ZOOM2) and the orbit camera (ORBIT-CAM).
    Zoom,
    /// Quality of Life > Light Overlay (EXT-LIGHTOV).
    LightOverlay,
    /// Quality of Life > HUD: the opacity of the hotbar, the bars, the crosshair and the chat, and the idle fade (HUD-FADE).
    Hud,
    /// Quality of Life > Sorting: how a chest is laid out and how fast the clicks go (EXT-SORT).
    InventorySorting,
    Gameplay,
    /// Multiplayer (SETTINGS-AUDIT): what the game's lists file under Gameplay > Multiplayer: the update switches, skin sharing, the exact mob positions and the world rules of players who join.
    Multiplayer,
    /// Simulation (SETTINGS-AUDIT): the world's tick radius, the held chunks, relight and the network threads (the World > Simulation header of the game).
    Simulation,
    /// Controls (SETTINGS-AUDIT): the crafting shift-click switches (the Gameplay > Controls header of the game).
    Controls,
    /// Gameplay > World Rules (titled "World Rules"): the bedrock and TNT switch (BEDROCK-TNT), the trapdoors, the world generation and the content packs.
    /// It holds the four rows that did not fit the Gameplay page (12 controls and navs at most).
    WorldRules,
    /// Gameplay > World Rules > Structures: the world generation and content packs switches (they did not fit World Rules, 12 controls and navs at most).
    Structures,
    /// Villagers (VOX, the Balanced Villager Overhaul, `docs/extensions/villagers/PLAN.md`): the master switch and the four part switches. A hub page of its
    /// own (the in-game screen lists the rows under Gameplay > Villagers; Gameplay itself is full at 12 controls and navs).
    Villagers,
    /// Backports (launcher only, BP-0, `docs/extensions/backports/PLAN.md`): the master switch and four sub-pages. Modern features in 1.6.4, all on by default.
    Backports,
    /// Backports > Fixes (titled "Backport Fixes": Video > Fixes is another page).
    BackportFixes,
    /// Backports > Building.
    BackportBuilding,
    /// Backports > Gameplay (titled "Backport Gameplay").
    BackportGameplay,
    /// Backports > New Blocks.
    NewBlocks,
    Advanced,
    FlightRecorder,
    /// The dedicated server's own keys (Server Manager only).
    Server,
    /// The dedicated server's world generation keys (Server Manager only; the Server page holds twelve already).
    WorldGen,
    /// Mobs (SP-SERVER-ROWS): the mob rules both servers read, the endermen's block griefing, the monster spawn light, the Deep's hunt and portal rules, the
    /// dormant mobs and the crowd push cap. The Server Manager shows them in its Mobs category.
    MobRules,
    /// Mobs > Mob Caps: the natural spawner's caps (the sky / underground split and the Deep's own caps).
    MobCaps,
    /// Mobs > Ragdolls (RAGDOLL V2): the server-simulated ragdoll of the key and the odds of a mob dying as one (World Rules and Mobs were full).
    Ragdolls,
    /// The dedicated server's client update service (Server Manager only; the Server page holds twelve already).
    ClientUpdates,
    /// The dedicated server's proximity voice chat (Server Manager only): the switch, the port and the ranges.
    VoiceServer,
    /// The dedicated server's Custom Art service (Server Manager only): who may upload, the space per player and the download speed.
    CustomArtServer,
    /// Custom Art > Art Fallbacks (ART-MANAGE M2, Server Manager only; the Custom Art page holds twelve controls and navs already): the fetch timeout and what a
    /// removed, missing or slow painting and disc show.
    CustomArtFallbacks,
}

/// A big scrolling page of the game's settings screen (SET-UI): the user's grouping of every extension setting. The old [`PageId`] tree stays
/// the launcher's and the Server Manager's grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiPage {
    Graphics,
    Performance,
    /// Performance > Advanced (PERF-ADVANCED, user 2026-11-09): the same-picture options (optimisations, culling, render paths, Vulkan optimisations). Not a
    /// tab: the Performance page has an Advanced button that opens it, and the Performance tab stays the selected one ([`UiPage::tab`]).
    PerfAdvanced,
    Gameplay,
    Interface,
    Backports,
    World,
    /// Music & Sounds: its own window, opened from Options (not a tab of `UI_PAGES`): the nine sound sliders of the `Sounds` page.
    Sounds,
    /// The dedicated server's keys (Server Manager only; no page of the game).
    Server,
}

/// The pages of the game's screen, in the order of its tabs (Music & Sounds is a window of its own, `UiPage::Sounds`).
pub const UI_PAGES: [UiPage; 6] = [UiPage::Graphics, UiPage::Performance, UiPage::Gameplay, UiPage::Interface, UiPage::Backports, UiPage::World];

/// The pages the search looks through and the order it lists them in: the tabs, with Performance > Advanced right after Performance.
pub const SEARCH_PAGES: [UiPage; 7] = [UiPage::Graphics, UiPage::Performance, UiPage::PerfAdvanced, UiPage::Gameplay, UiPage::Interface, UiPage::Backports, UiPage::World];

impl UiPage {
    /// The tab's text and the screen's title.
    pub const fn title(self) -> &'static str {
        match self {
            UiPage::Graphics => "Graphics",
            UiPage::Performance => "Performance",
            UiPage::PerfAdvanced => "Advanced Performance",
            UiPage::Gameplay => "Gameplay",
            UiPage::Interface => "Interface",
            UiPage::Backports => "Backports",
            UiPage::World => "World",
            UiPage::Sounds => "Music & Sounds",
            UiPage::Server => "Server",
        }
    }

    /// A shorter tab text for a narrow window.
    pub const fn short(self) -> &'static str {
        match self {
            UiPage::Performance => "Perf.",
            UiPage::PerfAdvanced => "Advanced",
            UiPage::Interface => "Interf.",
            UiPage::Backports => "Backp.",
            other => other.title(),
        }
    }

    /// Whether the game shows the page (the dedicated server's keys have none).
    pub const fn in_game(self) -> bool {
        !matches!(self, UiPage::Server)
    }

    /// The category headers of the page, in the order they are listed.
    pub const fn categories(self) -> &'static [&'static str] {
        match self {
            UiPage::Graphics => &["Rendering", "Lighting", "Fog", "Sky and Clouds", "Atmosphere", "Distant Terrain", "Shine", "Details", "Fixes"],
            UiPage::Performance => &["Renderer", "Chunk Loading", "Frame Rate", "Culling", "Resolution", "Particles", "Low-End", "Diagnostics"],
            UiPage::PerfAdvanced => &["Chunk Loading", "Culling", "Frame Rate", "Optimisations", "Vulkan Optimisations", "Render Paths"],
            UiPage::Gameplay => &["Controls", "Travel", "Enchanting", "Mobs", "Villagers", "Statistics", "Multiplayer", "Voice Chat"],
            UiPage::Interface => &["HUD", "Screens", "Camera", "Light Overlay", "Inventory Sorting", "Mouse Tweaks"],
            UiPage::Backports => &["Backports", "Fixes", "Building", "Gameplay", "New Blocks"],
            UiPage::World => &["World Generation", "Rules", "Simulation", "Custom Art"],
            UiPage::Sounds => &["Sound", "Villager Sounds"],
            UiPage::Server => &["Server", "World Generation", "Client Updates", "Voice Chat", "Custom Art"],
        }
    }

    /// Whether rows of this page may carry a [`Cost`] tag: only the graphics and performance pages.
    pub const fn has_costs(self) -> bool {
        matches!(self, UiPage::Graphics | UiPage::Performance | UiPage::PerfAdvanced)
    }

    /// The tab that stands for the page: Performance > Advanced is reached from the Performance tab and keeps it marked.
    pub const fn tab(self) -> UiPage {
        match self {
            UiPage::PerfAdvanced => UiPage::Performance,
            other => other,
        }
    }
}

/// What a graphics or performance row costs a weak integrated GPU when it is turned up (or saves when it is turned on), from the measurements of
/// `docs/CLIENT_PERF_VULKAN.md` and the decision files where there are any, else from what the row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cost {
    NoCost,
    LowCost,
    MediumCost,
    HighCost,
    /// The row exists to make the game faster.
    SavesTime,
}

impl Cost {
    /// The tag before the description.
    pub const fn label(self) -> &'static str {
        match self {
            Cost::NoCost => "No cost",
            Cost::LowCost => "Low cost",
            Cost::MediumCost => "Medium cost",
            Cost::HighCost => "High cost",
            Cost::SavesTime => "Saves time",
        }
    }
}

/// One page.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub id: PageId,
    /// The screen's title.
    pub title: &'static str,
    /// The page whose "..." button opens this one; none: a button of the hub (the Extensions screen; the Options screen for Music & Sounds).
    pub parent: Option<PageId>,
    /// The text of the button that opens it (`Video...`).
    pub nav: &'static str,
    /// Only the Server Manager shows it (the game and the launcher have no dedicated server).
    pub dedicated_only: bool,
}

/// What a slider's extra notch beyond the numbers means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// No key: the vanilla option decides (Max FPS, Render Distance). The key is removed from the file.
    GameSetting,
    /// `0` (Background FPS).
    Off,
    /// `0` (Chunks Per Tick: the server follows the client's mesh backlog).
    Auto,
    /// `unlimited` (Max FPS).
    Unlimited,
}

impl End {
    /// The text on the button.
    pub const fn label(self) -> &'static str {
        match self {
            End::GameSetting => "Game Setting",
            End::Off => "Off",
            End::Auto => "Auto",
            End::Unlimited => "Unlimited",
        }
    }

    /// The value in the file (`None`: the key is absent).
    pub const fn file_value(self) -> Option<&'static str> {
        match self {
            End::GameSetting => None,
            End::Off => Some("0"),
            End::Auto => Some("0"),
            End::Unlimited => Some("unlimited"),
        }
    }
}

/// The kind of control.
#[derive(Clone, Copy, Debug)]
pub enum Control {
    /// ON / OFF; the file says `on` / `off`.
    Toggle,
    /// One of these (file value, label) in turn.
    Choice(&'static [(&'static str, &'static str)]),
    /// A slider over the whole numbers `min` to `max` in steps of `step`. `low` is an extra notch left of `min` and `high` one right of
    /// `max`. The file holds the shown number divided by `file_div` (Fog Scale shows 25..400 per cent and the file says `0.25`..`4`).
    Slider { min: i32, max: i32, step: i32, unit: &'static str, low: Option<End>, high: Option<End>, file_div: i32 },
    /// The fog curve: a button that opens the curve editor; the file holds `x:y,x:y,...`.
    FogCurve,
    /// A button that opens a custom screen of the game by name (`"inv_sort"`: the sorting layout editor). It holds no value: the file never has
    /// the key, and Defaults leaves it alone.
    Editor(&'static str),
}

/// The value a key has when the file does not name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultValue {
    Fixed(&'static str),
    /// Depends on the running renderer (`lazy_animation`, `rod_fix`).
    ByRenderer { gl: &'static str, vk: &'static str },
    /// Depends on the build (`occlusion_culling`: on in a build with the performance layer, off in the faithful core).
    ByBuild { perf_layer: &'static str, faithful: &'static str },
    /// The key is absent: the vanilla option decides (Max FPS, Render Distance).
    Absent,
}

/// When a change takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    /// At once, while the game runs.
    Live,
    /// When the next world or server is opened.
    NextWorld,
    /// After the next start of the game (or of the server).
    Restart,
}

/// Which renderer reads a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    Both,
    Gl,
    Vulkan,
}

/// Whose file the key is in and who acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The client only (`rust-extensions.txt`).
    Client,
    /// The integrated (single-player) server reads it from the client file; the dedicated server has the same setting as `server_key`
    /// in `server.properties`.
    Integrated { server_key: &'static str },
    /// A key of the dedicated server's `server.properties` only (`key` is that file's key).
    Dedicated,
}

/// Where a key is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Everywhere,
    /// In the file and in the launcher's Extensions page, but on no screen of the game (the Backports switches, BP-0): [`Setting::has_button`] is
    /// false, [`Setting::has_launcher_button`] true, so the game's pages skip it and a page of such rows has no button in the game's hub.
    Launcher,
    /// In the file only, on no screen (`client_relight`).
    FileOnly,
    /// The button of this other key edits this one too: it takes the key of the running renderer (Render Distance, Graph Culling).
    With(&'static str),
}

/// Which part of the client holds a row's value (the file `rust-extensions.txt` has them all; this says which typed view reads and writes the
/// word in the running game). The game's screens route an edit by it, and the tests keep it equal to the code's own key lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// `gfx_options` (the graphics options; the default of a client row: a new key that is in no other view fails the registry test).
    Gfx,
    /// `ext_options` (the extension options; the keys of `ext_options::KEYS`, which the integrated server and the live hooks read).
    Ext,
    /// `settings_store` only: no typed view, the feature reads the word from the store (a module's own words, option hints, the Backports
    /// switches, the update switches).
    Store,
    /// A key of the dedicated server's `server.properties`: no client view.
    Server,
    /// No value: the row opens a screen (`Control::Editor`).
    None,
}

/// One key.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    /// The key in its file, never renamed (the file, the `MC_OPT_<KEY>` override and old files use it). snake_case; the dedicated server's
    /// keys keep `server.properties`' hyphens.
    pub key: &'static str,
    pub page: PageId,
    /// The vanilla-style short label, the SAME text in the game and the launcher.
    pub label: &'static str,
    pub control: Control,
    pub default: DefaultValue,
    pub apply: Apply,
    pub renderer: Renderer,
    pub side: Side,
    /// A toggle key that must be on for this one to be usable (greyed otherwise).
    pub needs: Option<&'static str>,
    /// The toggle key this row is a sub-option of (VOX one switch, user 2026-11-18): the row is not listed on its own, the lists show only the parent
    /// and reach the sub-options through it (the game's "Customize Villagers..." window, the launcher's and the Server Manager's fold-out). The key,
    /// the default and the file are unchanged, and a sub-option also `needs` its parent, so it is greyed while the parent is off (a client part such as
    /// `vox_looks` names the parent but has no `needs`: it stays usable).
    pub parent: Option<&'static str>,
    /// One short sentence, shown only with Option Hints on.
    pub hint: &'static str,
    /// Old environment variable names still honoured (`MC_GFX_<KEY>`, `MC_CTRL_SPRINT`, ...).
    pub env_aliases: &'static [&'static str],
    pub shown: Shown,
    /// Which part of the client stores the word ([`View`]).
    pub view: View,
    /// The big page of the game's screen this row is on (SET-UI).
    pub ui: UiPage,
    /// The header within that page; one of `ui.categories()`. Empty means not placed yet (a test refuses it).
    pub category: &'static str,
    /// The cost tag (graphics and performance pages only).
    pub cost: Option<Cost>,
}

impl Setting {
    /// The default value in the file's words, for a running renderer and a build (`None`: the key is absent).
    pub fn default_value(&self, vulkan: bool, perf_layer_build: bool) -> Option<&'static str> {
        match self.default {
            DefaultValue::Fixed(v) => Some(v),
            DefaultValue::ByRenderer { gl, vk } => Some(if vulkan { vk } else { gl }),
            DefaultValue::ByBuild { perf_layer, faithful } => Some(if perf_layer_build { perf_layer } else { faithful }),
            DefaultValue::Absent => None,
        }
    }

    /// Every value this key's default can be (both renderers, both builds).
    pub fn default_values(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = [(false, false), (false, true), (true, false), (true, true)].iter().filter_map(|&(r, b)| self.default_value(r, b)).collect();
        v.dedup();
        v
    }

    /// Whether `value` is a word of this key's file (a toggle's `on` / `off`, one of the choices, a number in the slider's range or one of its
    /// ends, a valid fog curve shape).
    pub fn accepts(&self, value: &str) -> bool {
        match self.control {
            Control::Toggle if self.side == Side::Dedicated => value == "true" || value == "false",
            Control::Toggle => value == "on" || value == "off",
            Control::Choice(list) => list.iter().any(|(v, _)| *v == value),
            Control::Slider { min, max, step, low, high, file_div, .. } => {
                if [low, high].into_iter().flatten().any(|e| e.file_value() == Some(value)) {
                    return true;
                }
                let Ok(x) = value.parse::<f64>() else { return false };
                let shown = (x * f64::from(file_div)).round() as i32;
                (min..=max).contains(&shown) && (shown - min) % step == 0
            }
            Control::Editor(_) => value.is_empty(),
            Control::FogCurve => value.split(',').all(|p| p.split_once(':').is_some_and(|(x, y)| x.parse::<f32>().is_ok() && y.parse::<f32>().is_ok())),
        }
    }

    /// The texts the button shows after `Label: ` over all of the control's values, for fitting the label in a button. A fog curve has no value.
    pub fn value_texts(&self) -> Vec<String> {
        match self.control {
            Control::Toggle => vec!["ON".into(), "OFF".into()],
            Control::Choice(list) => list.iter().map(|(_, l)| (*l).to_string()).collect(),
            Control::Slider { min, max, unit, low, high, .. } => {
                let mut v = vec![format!("{min}{unit}"), format!("{max}{unit}")];
                v.extend([low, high].into_iter().flatten().map(|e| e.label().to_string()));
                v
            }
            Control::FogCurve | Control::Editor(_) => Vec::new(),
        }
    }

    /// Whether the row is a sub-option of another switch ([`Setting::parent`]): the lists show it only inside its parent.
    pub fn is_sub_option(&self) -> bool {
        self.parent.is_some()
    }

    /// Whether a page lists a button for it (not a file-only key, not the partner key of another button).
    pub fn has_button(&self) -> bool {
        self.shown == Shown::Everywhere
    }

    /// Whether the game's big pages list a row for it: the rows of the game and the Backports switches, not a file-only key, not the partner key of
    /// another row, not a dedicated server's key.
    pub fn has_ui_row(&self) -> bool {
        self.side != Side::Dedicated && matches!(self.shown, Shown::Everywhere | Shown::Launcher)
    }

    /// Whether the launcher's Extensions page lists a button for it: the rows of the game and the launcher-only ones.
    pub fn has_launcher_button(&self) -> bool {
        matches!(self.shown, Shown::Everywhere | Shown::Launcher)
    }

    const fn new(key: &'static str, page: PageId, label: &'static str, control: Control, default: DefaultValue, apply: Apply) -> Setting {
        Setting { key, page, label, control, default, apply, renderer: Renderer::Both, side: Side::Client, needs: None, parent: None, hint: "", env_aliases: &[], shown: Shown::Everywhere, view: if matches!(control, Control::Editor(_)) { View::None } else { View::Gfx }, ui: UiPage::Interface, category: "", cost: None }
    }

    /// Places the row on a big page under a category header (SET-UI).
    const fn at(self, ui: UiPage, category: &'static str) -> Setting {
        Setting { ui, category, ..self }
    }

    const fn cost(self, cost: Cost) -> Setting {
        Setting { cost: Some(cost), ..self }
    }

    const fn hint(self, hint: &'static str) -> Setting {
        Setting { hint, ..self }
    }

    const fn absent(self) -> Setting {
        Setting { default: DefaultValue::Absent, ..self }
    }

    const fn apply(self, apply: Apply) -> Setting {
        Setting { apply, ..self }
    }

    const fn vk(self) -> Setting {
        Setting { renderer: Renderer::Vulkan, ..self }
    }

    const fn gl(self) -> Setting {
        Setting { renderer: Renderer::Gl, ..self }
    }

    const fn env(self, env_aliases: &'static [&'static str]) -> Setting {
        Setting { env_aliases, ..self }
    }

    const fn needs(self, key: &'static str) -> Setting {
        Setting { needs: Some(key), ..self }
    }

    /// A sub-option of the toggle `key` (also `needs` it).
    const fn parent(self, key: &'static str) -> Setting {
        Setting { parent: Some(key), needs: Some(key), ..self }
    }

    /// A part of the toggle `key` that works without it (`vox_looks`, user 2026-11-22: a client part inside the Customize Villagers window, kept on
    /// while the overhaul is off): listed inside the parent like a sub-option, but not greyed with it.
    const fn part_of(self, key: &'static str) -> Setting {
        Setting { parent: Some(key), ..self }
    }

    const fn integrated(self, server_key: &'static str) -> Setting {
        Setting { side: Side::Integrated { server_key }, ..self }
    }

    const fn dedicated(self) -> Setting {
        Setting { side: Side::Dedicated, view: View::Server, ..self }
    }

    /// The row's word is an extension option ([`View::Ext`]).
    const fn ext(self) -> Setting {
        Setting { view: View::Ext, ..self }
    }

    /// The row's word has no typed view, the store holds it ([`View::Store`]).
    const fn store(self) -> Setting {
        Setting { view: View::Store, ..self }
    }

    const fn shown(self, shown: Shown) -> Setting {
        Setting { shown, ..self }
    }
}

/// The page `id`.
pub fn page(id: PageId) -> &'static Page {
    PAGES.iter().find(|p| p.id == id).expect("every PageId has a page")
}

/// The setting with this key (a key of the file, or a `server.properties` key of a dedicated-only setting).
pub fn setting(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}

/// The sub-options of the switch `key`, in registry order.
pub fn sub_options(key: &str) -> impl Iterator<Item = &'static Setting> + '_ {
    SETTINGS.iter().filter(move |s| s.parent == Some(key))
}

/// The "..." pages of a page, in order.
pub fn children(id: PageId) -> impl Iterator<Item = &'static Page> {
    PAGES.iter().filter(move |p| p.parent == Some(id))
}

/// The pages of the hub, in order.
pub fn top_pages() -> impl Iterator<Item = &'static Page> {
    PAGES.iter().filter(|p| p.parent.is_none())
}

/// The buttons of a page, in order (the keys another button edits too and the file-only keys are not among them).
pub fn page_settings(id: PageId) -> impl Iterator<Item = &'static Setting> {
    SETTINGS.iter().filter(move |s| s.page == id && s.has_button())
}

/// The rows of a page in the launcher's Extensions page, in order: [`page_settings`] plus the launcher-only rows ([`Shown::Launcher`]).
pub fn launcher_page_settings(id: PageId) -> impl Iterator<Item = &'static Setting> {
    SETTINGS.iter().filter(move |s| s.page == id && s.has_launcher_button())
}

/// The rows of a big page, in the order the game lists them: by category (the order of [`UiPage::categories`]), the registry order within one.
pub fn ui_page_settings(page: UiPage) -> Vec<&'static Setting> {
    let cats = page.categories();
    let mut rows: Vec<&'static Setting> = SETTINGS.iter().filter(|s| s.ui == page && s.has_ui_row()).collect();
    rows.sort_by_key(|s| cats.iter().position(|c| *c == s.category).unwrap_or(usize::MAX));
    rows
}

/// The keys a dedicated server's `server.properties` knows as extensions: the dedicated-only settings and the integrated ones' server keys.
pub fn server_keys() -> Vec<&'static str> {
    SETTINGS
        .iter()
        .filter_map(|s| match s.side {
            Side::Dedicated => Some(s.key),
            Side::Integrated { server_key } => Some(server_key),
            Side::Client => None,
        })
        .collect()
}

/// The keys of the client files (`rust-extensions.txt`; formerly also `rust-graphics.txt`), in registry order.
pub fn client_keys() -> impl Iterator<Item = &'static str> {
    SETTINGS.iter().filter(|s| s.side != Side::Dedicated).map(|s| s.key)
}

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;
