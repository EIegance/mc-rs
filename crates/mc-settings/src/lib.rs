//! The one registry of the non-vanilla settings (SET-ORG, `docs/decisions/pending/settings-organization.md`). **Data only, no dependencies**:
//! the game (`crates/client`), the launcher and the Server Manager read the same table, so adding an option is adding one row to
//! [`registry`] (SET-1; nothing reads it yet, SET-2 onwards move the callers over).
//!
//! A [`Setting`] is one key of one file: its page, its label (the same text in the game and the launcher), the kind of control, the
//! default, when a change applies, which renderer and which side (client, integrated or dedicated server) it belongs to, the old
//! environment variable names, and a one-sentence hint (shown only with Option Hints on). A [`Page`] is a screen: a top-level page is a
//! button of the hub; a page with a `parent` is a "..." button of that page. A page shows at most [`MAX_CONTROLS`] controls and
//! navigation buttons.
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
//! [`file`] is the one format of `rust-extensions.txt` (parse, the default rule, the text written, the atomic write) for the game's and the launcher's store.

pub mod ext;
pub mod ext_ench;
pub mod ext_files;
pub mod file;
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
    Performance,
    FrameRate,
    Vulkan,
    /// Performance > Optimisations: the same picture, faster, for both renderers and OpenGL (the rows that are not Vulkan-only).
    Optimisations,
    /// Performance > Vulkan Optimisations: the Vulkan renderer's same-picture rows (the page holds twelve already).
    VulkanOptimisations,
    LowEnd,
    Particles,
    Sounds,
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
    /// Gameplay > World Rules (titled "World Rules"): the bedrock and TNT switch (BEDROCK-TNT), the trapdoors, the world generation and the content packs.
    /// It holds the four rows that did not fit the Gameplay page (12 controls and navs at most).
    WorldRules,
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
    /// The dedicated server's mob rules (Server Manager only; the Server page holds twelve already): the endermen's block griefing, the snow golems' damage.
    MobRules,
    /// The dedicated server's client update service (Server Manager only; the Server page holds twelve already).
    ClientUpdates,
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
    /// `unlimited` (Max FPS).
    Unlimited,
}

impl End {
    /// The text on the button.
    pub const fn label(self) -> &'static str {
        match self {
            End::GameSetting => "Game Setting",
            End::Off => "Off",
            End::Unlimited => "Unlimited",
        }
    }

    /// The value in the file (`None`: the key is absent).
    pub const fn file_value(self) -> Option<&'static str> {
        match self {
            End::GameSetting => None,
            End::Off => Some("0"),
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
    /// One short sentence, shown only with Option Hints on.
    pub hint: &'static str,
    /// Old environment variable names still honoured (`MC_GFX_<KEY>`, `MC_CTRL_SPRINT`, ...).
    pub env_aliases: &'static [&'static str],
    pub shown: Shown,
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

    /// Whether a page lists a button for it (not a file-only key, not the partner key of another button).
    pub fn has_button(&self) -> bool {
        self.shown == Shown::Everywhere
    }

    /// Whether the launcher's Extensions page lists a button for it: the rows of the game and the launcher-only ones.
    pub fn has_launcher_button(&self) -> bool {
        matches!(self.shown, Shown::Everywhere | Shown::Launcher)
    }

    const fn new(key: &'static str, page: PageId, label: &'static str, control: Control, default: DefaultValue, apply: Apply) -> Setting {
        Setting { key, page, label, control, default, apply, renderer: Renderer::Both, side: Side::Client, needs: None, hint: "", env_aliases: &[], shown: Shown::Everywhere }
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

    const fn integrated(self, server_key: &'static str) -> Setting {
        Setting { side: Side::Integrated { server_key }, ..self }
    }

    const fn dedicated(self) -> Setting {
        Setting { side: Side::Dedicated, ..self }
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
mod tests;
