//! `GameOptions`: the settings and options.txt, in vanilla's format and order (so the file is shared with the original
//! game), and `GameOptions.Option`.

use crate::lang::Lang;
use std::path::PathBuf;

/// How many times [`Options::save`] was called (`GameOptions.save` -> `syncClientSettings`).
static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The number of `Options::save` calls so far: a game with a connection sends the client settings again when it grows.
pub fn saves() -> u64 {
    SAVES.load(std::sync::atomic::Ordering::Relaxed)
}
use std::sync::atomic::{AtomicBool, Ordering};

/// Parity mode of the visual oracle (`vanilla_menus=1` in a scene, or the environment variable `MC_VANILLA_MENUS=1`): Options, Video Settings and
/// Controls are drawn exactly as the original draws them, without the entries of the Rust client (Music & Sounds..., Extensions..., the
/// frame rate slider and Rust Graphics..., the render distance slider, the zoom key row).
static VANILLA_MENUS: AtomicBool = AtomicBool::new(false);

pub fn set_vanilla_menus(on: bool) {
    VANILLA_MENUS.store(on, Ordering::Relaxed);
}

pub fn vanilla_menus() -> bool {
    VANILLA_MENUS.load(Ordering::Relaxed) || std::env::var_os("MC_VANILLA_MENUS").is_some_and(|v| v == "1")
}

/// `GameOptions.Option` (the ordinal is the option button's id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opt {
    Music,
    Sound,
    InvertMouse,
    Sensitivity,
    Fov,
    Gamma,
    RenderDistance,
    ViewBobbing,
    Anaglyph,
    AdvancedOpengl,
    FramerateLimit,
    Difficulty,
    Graphics,
    AmbientOcclusion,
    GuiScale,
    RenderClouds,
    Particles,
    ChatVisibility,
    ChatColor,
    ChatLinks,
    ChatOpacity,
    ChatLinksPrompt,
    UseServerTextures,
    SnooperEnabled,
    UseFullscreen,
    EnableVsync,
    ShowCape,
    Touchscreen,
    ChatScale,
    ChatWidth,
    ChatHeightFocused,
    ChatHeightUnfocused,
}

const ALL: [Opt; 32] = [
    Opt::Music,
    Opt::Sound,
    Opt::InvertMouse,
    Opt::Sensitivity,
    Opt::Fov,
    Opt::Gamma,
    Opt::RenderDistance,
    Opt::ViewBobbing,
    Opt::Anaglyph,
    Opt::AdvancedOpengl,
    Opt::FramerateLimit,
    Opt::Difficulty,
    Opt::Graphics,
    Opt::AmbientOcclusion,
    Opt::GuiScale,
    Opt::RenderClouds,
    Opt::Particles,
    Opt::ChatVisibility,
    Opt::ChatColor,
    Opt::ChatLinks,
    Opt::ChatOpacity,
    Opt::ChatLinksPrompt,
    Opt::UseServerTextures,
    Opt::SnooperEnabled,
    Opt::UseFullscreen,
    Opt::EnableVsync,
    Opt::ShowCape,
    Opt::Touchscreen,
    Opt::ChatScale,
    Opt::ChatWidth,
    Opt::ChatHeightFocused,
    Opt::ChatHeightUnfocused,
];

impl Opt {
    /// `Option.byId`.
    pub fn by_id(id: i32) -> Option<Opt> {
        ALL.get(usize::try_from(id).ok()?).copied()
    }

    pub fn id(self) -> i32 {
        self as i32
    }

    /// (translation key, isFloat, isBoolean).
    fn info(self) -> (&'static str, bool, bool) {
        use Opt::*;
        match self {
            Music => ("options.music", true, false),
            Sound => ("options.sound", true, false),
            InvertMouse => ("options.invertMouse", false, true),
            Sensitivity => ("options.sensitivity", true, false),
            Fov => ("options.fov", true, false),
            Gamma => ("options.gamma", true, false),
            RenderDistance => ("options.renderDistance", false, false),
            ViewBobbing => ("options.viewBobbing", false, true),
            Anaglyph => ("options.anaglyph", false, true),
            AdvancedOpengl => ("options.advancedOpengl", false, true),
            FramerateLimit => ("options.framerateLimit", false, false),
            Difficulty => ("options.difficulty", false, false),
            Graphics => ("options.graphics", false, false),
            AmbientOcclusion => ("options.ao", false, false),
            GuiScale => ("options.guiScale", false, false),
            RenderClouds => ("options.renderClouds", false, true),
            Particles => ("options.particles", false, false),
            ChatVisibility => ("options.chat.visibility", false, false),
            ChatColor => ("options.chat.color", false, true),
            ChatLinks => ("options.chat.links", false, true),
            ChatOpacity => ("options.chat.opacity", true, false),
            ChatLinksPrompt => ("options.chat.links.prompt", false, true),
            UseServerTextures => ("options.serverTextures", false, true),
            SnooperEnabled => ("options.snooper", false, true),
            UseFullscreen => ("options.fullscreen", false, true),
            EnableVsync => ("options.vsync", false, true),
            ShowCape => ("options.showCape", false, true),
            Touchscreen => ("options.touchscreen", false, true),
            ChatScale => ("options.chat.scale", true, false),
            ChatWidth => ("options.chat.width", true, false),
            ChatHeightFocused => ("options.chat.height.focused", true, false),
            ChatHeightUnfocused => ("options.chat.height.unfocused", true, false),
        }
    }

    /// A slider: the float options, and the render distance (not in the parity mode, `vanilla_menus`; VK-UI: any number of chunks, 2 to 16 with OpenGL and 2 to 32 with Vulkan, not the four presets).
    pub fn is_float(self) -> bool {
        self.info().1 || (self == Opt::RenderDistance && !vanilla_menus())
    }
}

const RENDER_DISTANCE: [&str; 4] =
    ["options.renderDistance.far", "options.renderDistance.normal", "options.renderDistance.short", "options.renderDistance.tiny"];
const DIFFICULTY: [&str; 4] =
    ["options.difficulty.peaceful", "options.difficulty.easy", "options.difficulty.normal", "options.difficulty.hard"];
const GUI_SCALE: [&str; 4] = ["options.guiScale.auto", "options.guiScale.small", "options.guiScale.normal", "options.guiScale.large"];
const CHAT_VISIBILITY: [&str; 3] =
    ["options.chat.visibility.full", "options.chat.visibility.system", "options.chat.visibility.hidden"];
const PARTICLES: [&str; 3] = ["options.particles.all", "options.particles.decreased", "options.particles.minimal"];
const FPS_LIMIT: [&str; 3] = ["performance.max", "performance.balanced", "performance.powersaver"];
const AO: [&str; 3] = ["options.ao.off", "options.ao.min", "options.ao.max"];

/// `KeyBinding(name, keyCode)`.
#[derive(Clone, Debug)]
pub struct KeyBinding {
    pub name: &'static str,
    pub code: i32,
}

pub struct GameOptions {
    file: PathBuf,
    pub music: f32,
    pub sound: f32,
    pub sensitivity: f32,
    pub invert_mouse: bool,
    pub view_distance: i32,
    pub view_bobbing: bool,
    pub anaglyph: bool,
    pub advanced_opengl: bool,
    pub fps_limit: i32,
    pub fancy_graphics: bool,
    pub ambient_occlusion: i32,
    pub render_clouds: bool,
    pub skin: String,
    pub chat_visibility: i32,
    /// `GameOptions.smoothCamera` (F8, the cinematic camera; not saved).
    pub smooth_camera: bool,
    pub chat_colors: bool,
    pub chat_links: bool,
    pub chat_links_prompt: bool,
    pub chat_opacity: f32,
    pub server_textures: bool,
    pub snooper_enabled: bool,
    pub fullscreen: bool,
    pub vsync: bool,
    pub hide_server_address: bool,
    pub advanced_item_tooltips: bool,
    pub pause_on_lost_focus: bool,
    pub show_cape: bool,
    pub touchscreen: bool,
    pub override_width: i32,
    pub override_height: i32,
    pub held_item_tooltips: bool,
    pub chat_scale: f32,
    pub chat_width: f32,
    pub chat_height_unfocused: f32,
    pub chat_height_focused: f32,
    /// `keyBindings`: attack, use, forward, left, back, right, jump, sneak, drop, inventory, chat, playerlist,
    /// pickItem, command.
    pub keys: Vec<KeyBinding>,
    pub difficulty: i32,
    pub last_server: String,
    pub fov: f32,
    pub gamma: f32,
    pub gui_scale: i32,
    pub particles: i32,
    pub language: String,
}

/// Java's `String.valueOf(float)` for the values the options hold (the shortest round-tripping decimal, at least
/// one fractional digit, scientific notation below 1e-3 and from 1e7).
pub fn java_float(v: f32) -> String {
    let a = v.abs();
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if a == 0.0 || (1.0e-3..1.0e7).contains(&a) {
        let s = format!("{v:?}");
        return if s.contains('.') { s } else { format!("{s}.0") };
    }
    // d.dddE±n
    let s = format!("{v:e}"); // e.g. 1e-4, 1.5e-4
    let (mant, exp) = s.split_once('e').unwrap();
    let mant = if mant.contains('.') { mant.to_string() } else { format!("{mant}.0") };
    format!("{mant}E{exp}")
}

/// The old default of the orbit camera key and of the Deposit key, V (LWJGL 47): the voice chat took V for push-to-talk (user 2026-11-03).
const OLD_V_DEFAULT: i32 = 47;

/// A stored binding of the key `name` read from options.txt: a binding that still is the old default V moves to the new default (F4 for the
/// orbit camera, G for the Deposit key); anything else, a custom key included, stays as it was stored.
pub fn migrate_key(name: &str, stored: i32) -> i32 {
    if stored != OLD_V_DEFAULT {
        return stored;
    }
    match name {
        crate::orbit_cam::KEY_NAME => crate::orbit_cam::DEFAULT_KEY,
        crate::inv_sort::DEPOSIT_KEY_NAME => crate::inv_sort::DEPOSIT_DEFAULT_KEY,
        _ => stored,
    }
}

impl GameOptions {
    /// `new GameOptions(minecraft, gameDir)`: defaults, then `load()`.
    pub fn new(game_dir: &std::path::Path) -> Self {
        let k = |name, code| KeyBinding { name, code };
        let mut o = Self {
            file: game_dir.join("options.txt"),
            music: 1.0,
            sound: 1.0,
            sensitivity: 0.5,
            invert_mouse: false,
            view_distance: 0,
            view_bobbing: true,
            anaglyph: false,
            advanced_opengl: false,
            fps_limit: 1,
            fancy_graphics: true,
            ambient_occlusion: 2,
            render_clouds: true,
            skin: "Default".into(),
            chat_visibility: 0,
            smooth_camera: false,
            chat_colors: true,
            chat_links: true,
            chat_links_prompt: true,
            chat_opacity: 1.0,
            server_textures: true,
            snooper_enabled: true,
            fullscreen: false,
            vsync: true,
            hide_server_address: false,
            advanced_item_tooltips: false,
            pause_on_lost_focus: true,
            show_cape: true,
            touchscreen: false,
            override_width: 0,
            override_height: 0,
            held_item_tooltips: true,
            chat_scale: 1.0,
            chat_width: 1.0,
            chat_height_unfocused: 0.44366196,
            chat_height_focused: 1.0,
            keys: vec![
                k("key.attack", -100),
                k("key.use", -99),
                k("key.forward", 17),
                k("key.left", 30),
                k("key.back", 31),
                k("key.right", 32),
                k("key.jump", 57),
                k("key.sneak", 42),
                k("key.drop", 16),
                k("key.inventory", 18),
                k("key.chat", 20),
                k("key.playerlist", 15),
                k("key.pickItem", -98),
                k("key.command", 53),
                k("key.zoom", 46),
                k(crate::light_overlay::KEY_NAME, crate::light_overlay::DEFAULT_KEY),
                k(crate::orbit_cam::KEY_NAME, crate::orbit_cam::DEFAULT_KEY),
                k(crate::voice::KEY_NAME, crate::voice::DEFAULT_KEY),
                k(crate::voice::WHISPER_KEY_NAME, crate::voice::NO_KEY),
                k(crate::voice::SCREEN_KEY_NAME, crate::voice::NO_KEY),
                k(crate::inv_sort::KEY_NAME, crate::inv_sort::DEFAULT_KEY),
                k(crate::inv_sort::DEPOSIT_KEY_NAME, crate::inv_sort::DEPOSIT_DEFAULT_KEY),
                k(crate::ragdoll::KEY_NAME, crate::ragdoll::NO_KEY),
                k(crate::hires_shot::KEY_NAME, crate::hires_shot::DEFAULT_KEY),
            ],
            difficulty: 2,
            last_server: String::new(),
            fov: 0.0,
            gamma: 0.0,
            gui_scale: 0,
            particles: 0,
            language: "en_US".into(),
        };
        o.load();
        o
    }

    /// `load()`: unknown lines are ignored, a line that fails to parse is skipped ("Skipping bad option").
    pub fn load(&mut self) {
        let Ok(bytes) = std::fs::read(&self.file) else { return };
        let text = cp1252_decode(&bytes);
        // BufferedReader.readLine: \n, \r or \r\n
        for line in text.split("\r\n").flat_map(|l| l.split(['\n', '\r'])) {
            if line.is_empty() {
                continue; // "".split(":") is [""]: matches nothing, silently
            }
            if self.load_line(line).is_none() {
                eprintln!("[client] Skipping bad option: {line}");
            }
        }
    }

    fn load_line(&mut self, line: &str) -> Option<()> {
        // String.split(":") drops trailing empty strings
        let mut parts: Vec<&str> = line.split(':').collect();
        while parts.len() > 1 && parts.last() == Some(&"") {
            parts.pop();
        }
        if parts.len() == 1 && parts[0].is_empty() {
            parts.clear();
        }
        let key = *parts.first()?;
        let val = || parts.get(1).copied();
        let float = |s: Option<&str>| -> Option<f32> {
            match s? {
                "true" => Some(1.0),
                "false" => Some(0.0),
                s => s.trim().parse().ok(),
            }
        };
        let int = |s: Option<&str>| -> Option<i32> { s?.parse().ok() };
        let boolean = |s: Option<&str>| -> Option<bool> { Some(s? == "true") };
        match key {
            "music" => self.music = float(val())?,
            "sound" => self.sound = float(val())?,
            "mouseSensitivity" => self.sensitivity = float(val())?,
            "fov" => self.fov = float(val())?,
            "gamma" => self.gamma = float(val())?,
            "invertYMouse" => self.invert_mouse = boolean(val())?,
            "viewDistance" => self.view_distance = int(val())?,
            "guiScale" => self.gui_scale = int(val())?,
            "particles" => self.particles = int(val())?,
            "bobView" => self.view_bobbing = boolean(val())?,
            "anaglyph3d" => self.anaglyph = boolean(val())?,
            "advancedOpengl" => self.advanced_opengl = boolean(val())?,
            "fpsLimit" => self.fps_limit = int(val())?,
            "difficulty" => self.difficulty = int(val())?,
            "fancyGraphics" => self.fancy_graphics = boolean(val())?,
            "ao" => {
                self.ambient_occlusion = match val()? {
                    "true" => 2,
                    "false" => 0,
                    s => s.parse().ok()?,
                }
            }
            "clouds" => self.render_clouds = boolean(val())?,
            "skin" => self.skin = val()?.to_string(),
            "lastServer" => {
                if parts.len() >= 2 {
                    self.last_server = line[line.find(':')? + 1..].to_string();
                }
            }
            "lang" => {
                if parts.len() >= 2 {
                    self.language = val()?.to_string();
                }
            }
            "chatVisibility" => self.chat_visibility = int(val())?,
            "chatColors" => self.chat_colors = boolean(val())?,
            "chatLinks" => self.chat_links = boolean(val())?,
            "chatLinksPrompt" => self.chat_links_prompt = boolean(val())?,
            "chatOpacity" => self.chat_opacity = float(val())?,
            "serverTextures" => self.server_textures = boolean(val())?,
            "snooperEnabled" => self.snooper_enabled = boolean(val())?,
            "fullscreen" => self.fullscreen = boolean(val())?,
            "enableVsync" => self.vsync = boolean(val())?,
            "hideServerAddress" => self.hide_server_address = boolean(val())?,
            "advancedItemTooltips" => self.advanced_item_tooltips = boolean(val())?,
            "pauseOnLostFocus" => self.pause_on_lost_focus = boolean(val())?,
            "showCape" => self.show_cape = boolean(val())?,
            "touchscreen" => self.touchscreen = boolean(val())?,
            "overrideHeight" => self.override_height = int(val())?,
            "overrideWidth" => self.override_width = int(val())?,
            "heldItemTooltips" => self.held_item_tooltips = boolean(val())?,
            "chatHeightFocused" => self.chat_height_focused = float(val())?,
            "chatHeightUnfocused" => self.chat_height_unfocused = float(val())?,
            "chatScale" => self.chat_scale = float(val())?,
            "chatWidth" => self.chat_width = float(val())?,
            _ => {
                for i in 0..self.keys.len() {
                    if key == format!("key_{}", self.keys[i].name) {
                        let name = self.keys[i].name;
                        self.keys[i].code = migrate_key(name, int(val())?);
                    }
                }
            }
        }
        Some(())
    }

    /// `save()`: every option in vanilla's order. It ends with `syncClientSettings()` (a game in progress sends packet 204 again: the
    /// difficulty of a single-player world, the chat visibility, the cape): [`saves`] counts the calls so the game can see them.
    pub fn save(&self) {
        SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let f = java_float;
        let mut s = String::new();
        let mut line = |k: &str, v: String| {
            s.push_str(k);
            s.push(':');
            s.push_str(&v);
            s.push_str(if cfg!(windows) { "\r\n" } else { "\n" }); // PrintWriter.println: line.separator
        };
        line("music", f(self.music));
        line("sound", f(self.sound));
        line("invertYMouse", self.invert_mouse.to_string());
        line("mouseSensitivity", f(self.sensitivity));
        line("fov", f(self.fov));
        line("gamma", f(self.gamma));
        line("viewDistance", self.view_distance.to_string());
        line("guiScale", self.gui_scale.to_string());
        line("particles", self.particles.to_string());
        line("bobView", self.view_bobbing.to_string());
        line("anaglyph3d", self.anaglyph.to_string());
        line("advancedOpengl", self.advanced_opengl.to_string());
        line("fpsLimit", self.fps_limit.to_string());
        line("difficulty", self.difficulty.to_string());
        line("fancyGraphics", self.fancy_graphics.to_string());
        line("ao", self.ambient_occlusion.to_string());
        line("clouds", self.render_clouds.to_string());
        line("skin", self.skin.clone());
        line("lastServer", self.last_server.clone());
        line("lang", self.language.clone());
        line("chatVisibility", self.chat_visibility.to_string());
        line("chatColors", self.chat_colors.to_string());
        line("chatLinks", self.chat_links.to_string());
        line("chatLinksPrompt", self.chat_links_prompt.to_string());
        line("chatOpacity", f(self.chat_opacity));
        line("serverTextures", self.server_textures.to_string());
        line("snooperEnabled", self.snooper_enabled.to_string());
        line("fullscreen", self.fullscreen.to_string());
        line("enableVsync", self.vsync.to_string());
        line("hideServerAddress", self.hide_server_address.to_string());
        line("advancedItemTooltips", self.advanced_item_tooltips.to_string());
        line("pauseOnLostFocus", self.pause_on_lost_focus.to_string());
        line("showCape", self.show_cape.to_string());
        line("touchscreen", self.touchscreen.to_string());
        line("overrideWidth", self.override_width.to_string());
        line("overrideHeight", self.override_height.to_string());
        line("heldItemTooltips", self.held_item_tooltips.to_string());
        line("chatHeightFocused", f(self.chat_height_focused));
        line("chatHeightUnfocused", f(self.chat_height_unfocused));
        line("chatScale", f(self.chat_scale));
        line("chatWidth", f(self.chat_width));
        for k in &self.keys {
            line(&format!("key_{}", k.name), k.code.to_string());
        }
        if let Err(e) = mc_core::atomic_io::write_atomic(self.file.as_ref(), &cp1252_encode(&s)) {
            eprintln!("[client] Failed to save options: {e}");
        }
        // (VK-UI: the Rust graphics file when the in-game screens or the render distance slider changed it)
        crate::gfx_options::save_if_dirty();
    }

    /// `set(option, float)` (sound and chat side effects are not ported).
    pub fn set_float(&mut self, o: Opt, v: f32) {
        match o {
            Opt::Music => self.music = v,
            Opt::Sound => self.sound = v,
            Opt::Sensitivity => self.sensitivity = v,
            Opt::Fov => self.fov = v,
            Opt::Gamma => self.gamma = v,
            Opt::ChatOpacity => self.chat_opacity = v,
            Opt::ChatHeightFocused => self.chat_height_focused = v,
            Opt::ChatHeightUnfocused => self.chat_height_unfocused = v,
            Opt::ChatWidth => self.chat_width = v,
            Opt::ChatScale => self.chat_scale = v,
            Opt::RenderDistance => {
                let (lo, hi) = crate::gfx_options::render_distance_range();
                let chunks = crate::gfx_options::set_render_distance(lo + (v.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32);
                // (options.txt keeps the nearest preset, so a vanilla game reads a sensible `viewDistance`; the exact value is in rust-graphics.txt)
                self.view_distance = crate::gfx_options::nearest_preset(chunks);
            }
            _ => {}
        }
    }

    /// `set(option, int)`: cycles or toggles, then saves. Side effects on the renderer, fullscreen and vsync are
    /// applied by the client when it next reads the options.
    pub fn cycle(&mut self, o: Opt, v: i32) {
        match o {
            Opt::InvertMouse => self.invert_mouse = !self.invert_mouse,
            Opt::RenderDistance => self.view_distance = (self.view_distance + v) & 3,
            Opt::GuiScale => self.gui_scale = (self.gui_scale + v) & 3,
            Opt::Particles => self.particles = (self.particles + v) % 3,
            Opt::ViewBobbing => self.view_bobbing = !self.view_bobbing,
            Opt::RenderClouds => self.render_clouds = !self.render_clouds,
            Opt::AdvancedOpengl => self.advanced_opengl = !self.advanced_opengl,
            Opt::Anaglyph => self.anaglyph = !self.anaglyph,
            Opt::FramerateLimit => self.fps_limit = (self.fps_limit + v + 3) % 3,
            Opt::Difficulty => self.difficulty = (self.difficulty + v) & 3,
            Opt::Graphics => self.fancy_graphics = !self.fancy_graphics,
            Opt::AmbientOcclusion => self.ambient_occlusion = (self.ambient_occlusion + v) % 3,
            Opt::ChatVisibility => self.chat_visibility = (self.chat_visibility + v) % 3,
            Opt::ChatColor => self.chat_colors = !self.chat_colors,
            Opt::ChatLinks => self.chat_links = !self.chat_links,
            Opt::ChatLinksPrompt => self.chat_links_prompt = !self.chat_links_prompt,
            Opt::UseServerTextures => self.server_textures = !self.server_textures,
            Opt::SnooperEnabled => self.snooper_enabled = !self.snooper_enabled,
            Opt::ShowCape => self.show_cape = !self.show_cape,
            Opt::Touchscreen => self.touchscreen = !self.touchscreen,
            Opt::UseFullscreen => self.fullscreen = !self.fullscreen,
            Opt::EnableVsync => self.vsync = !self.vsync,
            _ => {}
        }
        self.save();
    }

    pub fn get_float(&self, o: Opt) -> f32 {
        match o {
            Opt::Fov => self.fov,
            Opt::Gamma => self.gamma,
            Opt::Music => self.music,
            Opt::Sound => self.sound,
            Opt::Sensitivity => self.sensitivity,
            Opt::ChatOpacity => self.chat_opacity,
            Opt::ChatHeightFocused => self.chat_height_focused,
            Opt::ChatHeightUnfocused => self.chat_height_unfocused,
            Opt::ChatScale => self.chat_scale,
            Opt::ChatWidth => self.chat_width,
            Opt::RenderDistance => {
                let (lo, hi) = crate::gfx_options::render_distance_range();
                (self.render_distance_requested_value().clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
            }
            _ => 0.0,
        }
    }

    /// The render distance in chunks the Vulkan renderer draws and the single-player server sends (`render_distance` of the graphics file, or
    /// the in-game slider): none with the GL renderer, or without a value, where the Far / Normal / Short / Tiny preset decides.
    pub fn render_distance_chunks(&self) -> Option<i32> {
        crate::gfx_options::render_distance()
    }

    /// The render distance in chunks as the slider shows it: the custom value, else the preset's (16 / 8 / 4 / 2).
    pub fn render_distance_value(&self) -> i32 {
        self.render_distance_chunks().unwrap_or_else(|| crate::gfx_options::preset_chunks(self.view_distance))
    }

    /// The render distance the slider shows: what was asked for (up to 80 with Vulkan), which the game may draw shorter (`rd_state::cap_label`).
    pub fn render_distance_requested_value(&self) -> i32 {
        crate::gfx_options::render_distance_requested().unwrap_or_else(|| crate::gfx_options::preset_chunks(self.view_distance))
    }

    /// `viewDistance` (0 Far .. 3 Tiny) as the code keyed on the preset reads it (the sunrise tint and the sky pass at `< 2`, the fog colour's
    /// `4 - viewDistance`, the fog brightness): the option itself, or with a custom render distance the preset nearest below it.
    pub fn view_preset(&self) -> i32 {
        crate::rd_state::view_preset(self.view_distance, self.render_distance_chunks())
    }

    /// LOD-SKY (not vanilla): the preset the sky pass, the sun / moon and the sunrise tint read. While the distant terrain is drawn
    /// (`lod_draw::fog_extent`) it is the preset of the distance the land reaches, so a short real render distance still gets the Far sky
    /// over the distant land; with the LOD off it is [`Self::view_preset`] exactly.
    pub fn sky_preset(&self) -> i32 {
        crate::rd_state::lod_sky_preset(self.view_preset(), crate::lod_draw::fog_extent())
    }

    /// LOD-SKY: the preset the fog colour's `4 - preset` and the fog brightness read, as a number that eases from the real render
    /// distance's preset to [`Self::sky_preset`] with `lod_draw::fog_ease` (the fog moves out over 1.5 s, the colour with it).
    pub fn fog_preset_f(&self) -> f32 {
        crate::rd_state::blend_preset(self.view_preset(), self.sky_preset(), crate::lod_draw::fog_ease())
    }

    /// `GameRenderer.renderDistance`: `256 >> viewDistance` blocks, or a custom render distance's chunks times 16.
    pub fn render_distance_blocks(&self) -> i32 {
        crate::rd_state::distance_blocks(self.view_distance, self.render_distance_chunks())
    }

    /// What `WorldRenderer.reload` and the mesh queue size their window by (`render_world::chunk_count`): the preset, or a custom render distance.
    pub fn window_key(&self) -> i32 {
        crate::rd_state::window_key(self.view_distance, self.render_distance_chunks())
    }

    pub fn get_bool(&self, o: Opt) -> bool {
        match o {
            Opt::InvertMouse => self.invert_mouse,
            Opt::ViewBobbing => self.view_bobbing,
            Opt::Anaglyph => self.anaglyph,
            Opt::AdvancedOpengl => self.advanced_opengl,
            Opt::RenderClouds => self.render_clouds,
            Opt::ChatColor => self.chat_colors,
            Opt::ChatLinks => self.chat_links,
            Opt::ChatLinksPrompt => self.chat_links_prompt,
            Opt::UseServerTextures => self.server_textures,
            Opt::SnooperEnabled => self.snooper_enabled,
            Opt::UseFullscreen => self.fullscreen,
            Opt::EnableVsync => self.vsync,
            Opt::ShowCape => self.show_cape,
            Opt::Touchscreen => self.touchscreen,
            _ => false,
        }
    }

    /// `getAsString(option)`: the button text.
    pub fn get_as_string(&self, o: Opt, lang: &Lang) -> String {
        let t = |k: &str| lang.translate(k);
        let (name, _, is_bool) = o.info();
        let is_float = o.is_float();
        let prefix = format!("{}: ", t(name));
        let pick = |keys: &[&str], v: i32| {
            let v = if v < 0 || v as usize >= keys.len() { 0 } else { v as usize };
            t(keys[v])
        };
        if is_float {
            let v = self.get_float(o);
            return match o {
                Opt::Sensitivity => {
                    if v == 0.0 {
                        prefix + &t("options.sensitivity.min")
                    } else if v == 1.0 {
                        prefix + &t("options.sensitivity.max")
                    } else {
                        format!("{prefix}{}%", (v * 200.0) as i32)
                    }
                }
                Opt::Fov => {
                    if v == 0.0 {
                        prefix + &t("options.fov.min")
                    } else if v == 1.0 {
                        prefix + &t("options.fov.max")
                    } else {
                        format!("{prefix}{}", (70.0 + v * 40.0) as i32)
                    }
                }
                Opt::Gamma => {
                    if v == 0.0 {
                        prefix + &t("options.gamma.min")
                    } else if v == 1.0 {
                        prefix + &t("options.gamma.max")
                    } else {
                        format!("{prefix}+{}%", (v * 100.0) as i32)
                    }
                }
                Opt::ChatOpacity => format!("{prefix}{}%", (v * 90.0 + 10.0) as i32),
                Opt::ChatHeightUnfocused | Opt::ChatHeightFocused => format!("{prefix}{}px", chat_height(v)),
                Opt::ChatWidth => format!("{prefix}{}px", chat_width(v)),
                Opt::RenderDistance => {
                    let asked = self.render_distance_requested_value();
                    match crate::rd_state::cap_label(asked, crate::rd_state::served_radius()) {
                        Some(l) => format!("{prefix}{l}"),
                        None => format!("{prefix}{asked} chunks"),
                    }
                }
                _ => {
                    if v == 0.0 {
                        prefix + &t("options.off")
                    } else {
                        format!("{prefix}{}%", (v * 100.0) as i32)
                    }
                }
            };
        }
        if is_bool {
            return prefix + &t(if self.get_bool(o) { "options.on" } else { "options.off" });
        }
        match o {
            Opt::RenderDistance => prefix + &pick(&RENDER_DISTANCE, self.view_distance),
            Opt::Difficulty => prefix + &pick(&DIFFICULTY, self.difficulty),
            Opt::GuiScale => prefix + &pick(&GUI_SCALE, self.gui_scale),
            Opt::ChatVisibility => prefix + &pick(&CHAT_VISIBILITY, self.chat_visibility),
            Opt::Particles => prefix + &pick(&PARTICLES, self.particles),
            Opt::FramerateLimit => prefix + &pick(&FPS_LIMIT, self.fps_limit),
            Opt::AmbientOcclusion => prefix + &pick(&AO, self.ambient_occlusion),
            Opt::Graphics => {
                prefix + &t(if self.fancy_graphics { "options.graphics.fancy" } else { "options.graphics.fast" })
            }
            _ => prefix,
        }
    }

    /// `getKeyName(code)`: mouse buttons are negative ("Button N").
    pub fn key_name(code: i32, lang: &Lang) -> String {
        if code < 0 {
            lang.translate_format("key.mouseButton", &[&(code + 101).to_string()])
        } else {
            crate::keys::name(code)
        }
    }
}

/// windows-1252 bytes 0x80..0x9F (0 = undefined: decoded as the same code point, like Java's Cp1252 does not;
/// those bytes do not occur in files the game writes).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0,
    0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E,
    0x0178,
];

/// `FileReader` with the Windows default charset (windows-1252).
fn cp1252_decode(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F if CP1252_HIGH[(b - 0x80) as usize] != 0 => {
                char::from_u32(CP1252_HIGH[(b - 0x80) as usize] as u32).unwrap_or('\u{fffd}')
            }
            0x80..=0x9F => '\u{fffd}',
            _ => b as char,
        })
        .collect()
}

/// `FileWriter` with windows-1252: unmappable characters become '?'.
fn cp1252_encode(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if u < 0x80 || (0xA0..=0xFF).contains(&u) {
                u as u8
            } else {
                CP1252_HIGH.iter().position(|&h| h != 0 && h as u32 == u).map_or(b'?', |i| 0x80 + i as u8)
            }
        })
        .collect()
}

/// `ChatGui.getHeight(float)`.
fn chat_height(v: f32) -> i32 {
    (v * (180 - 20) as f32 + 20.0).floor() as i32
}

/// `ChatGui.getWidth(float)`.
fn chat_width(v: f32) -> i32 {
    (v * (320 - 40) as f32 + 40.0).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packet coverage audit: `GameOptions.save()` ends with `syncClientSettings()`; the game counts the saves to send packet 204 again.
    #[test]
    fn every_save_of_the_options_is_counted() {
        let dir = std::env::temp_dir().join(format!("mc-options-saves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = GameOptions::new(&dir);
        let before = saves();
        o.save();
        o.save();
        assert!(saves() >= before + 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stored_orbit_or_deposit_key_that_is_the_old_v_default_moves_to_the_new_default() {
        let dir = std::env::temp_dir().join(format!("mcr-options-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("options.txt"),
            "key_key.orbitcam:47\nkey_key.sortdeposit:47\nkey_key.voice:47\nkey_key.zoom:47\nkey_key.sort:19\n",
        )
        .unwrap();
        let o = GameOptions::new(&dir);
        let code = |name: &str| o.keys.iter().find(|k| k.name == name).unwrap().code;
        assert_eq!(code(crate::orbit_cam::KEY_NAME), 62, "F4");
        assert_eq!(code(crate::inv_sort::DEPOSIT_KEY_NAME), 34, "G");
        // the voice key stays V (it is V's owner now); another binding that happens to hold 47 is not touched
        assert_eq!(code(crate::voice::KEY_NAME), 47);
        assert_eq!(code("key.zoom"), 47);
        assert_eq!(code("key.sort"), 19);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_orbit_and_deposit_keys_stay_as_stored() {
        assert_eq!(migrate_key(crate::orbit_cam::KEY_NAME, 36), 36);
        assert_eq!(migrate_key(crate::inv_sort::DEPOSIT_KEY_NAME, 21), 21);
        assert_eq!(migrate_key(crate::orbit_cam::KEY_NAME, -100), -100);
        // the new defaults themselves are stable
        assert_eq!(migrate_key(crate::orbit_cam::KEY_NAME, 62), 62);
        assert_eq!(migrate_key(crate::inv_sort::DEPOSIT_KEY_NAME, 34), 34);
        // saved with the new defaults, a second load leaves them
        let dir = std::env::temp_dir().join(format!("mcr-options-migrate2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        GameOptions::new(&dir).save();
        let o = GameOptions::new(&dir);
        assert_eq!(o.keys[crate::orbit_cam::KEY_INDEX].code, 62);
        assert_eq!(o.keys[crate::inv_sort::DEPOSIT_KEY_INDEX].code, 34);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn java_float_format() {
        assert_eq!(java_float(1.0), "1.0");
        assert_eq!(java_float(0.0), "0.0");
        assert_eq!(java_float(0.5), "0.5");
        assert_eq!(java_float(0.44366196), "0.44366196");
        assert_eq!(java_float(1.0e-4), "1.0E-4");
    }

    #[test]
    fn defaults_round_trip() {
        let dir = std::env::temp_dir().join(format!("mcr-options-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut o = GameOptions::new(&dir);
        o.fov = 0.25;
        o.keys[2].code = 200;
        o.last_server = "localhost:25565".into();
        o.save();
        let text = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(text.starts_with("music:1.0"));
        assert!(text.contains("chatHeightUnfocused:0.44366196"));
        let back = GameOptions::new(&dir);
        assert_eq!(back.fov, 0.25);
        assert_eq!(back.keys[2].code, 200);
        assert_eq!(back.last_server, "localhost:25565");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// RP1: the selected resource pack is `skin:<file name>` in vanilla's place among the lines (after `clouds`, before `lastServer`); a
    /// name with a colon reads back cut at it (`String.split(":")`), "Default" is the default.
    #[test]
    fn the_selected_pack_is_the_skin_line() {
        let dir = std::env::temp_dir().join(format!("mcr-options-skin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut o = GameOptions::new(&dir);
        assert_eq!(o.skin, "Default");
        o.skin = "My Pack v2.zip".into();
        o.save();
        let text = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|l| *l == "skin:My Pack v2.zip").expect("the skin line");
        assert_eq!(lines[at - 1], "clouds:true");
        assert!(lines[at + 1].starts_with("lastServer:"));
        assert_eq!(GameOptions::new(&dir).skin, "My Pack v2.zip");
        // a folder pack with a colon in its name (possible off Windows): the file keeps the whole name, the reader the part before it
        o.skin = "a:b".into();
        o.save();
        assert_eq!(GameOptions::new(&dir).skin, "a");
        // an options.txt from the original game with the line missing: Default
        std::fs::write(dir.join("options.txt"), "music:0.5\n").unwrap();
        assert_eq!(GameOptions::new(&dir).skin, "Default");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
