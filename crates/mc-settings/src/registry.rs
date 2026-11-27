//! The table: the pages (the tree of 3b, adjusted by the user's decisions 5b: Details under Video) and every key of the extension files.
//! Defaults are the game's own (`GfxOptions::default()`, `ExtOptions::default()`); where the launcher differs, [`LAUNCHER_DIFFERENCES`] lists it.
//! The order of [`SETTINGS`] is the order of the file and of the pages.

use super::DefaultValue::{ByBuild, ByRenderer, Fixed};
use super::Apply::{Live, NextWorld, Restart};
use super::PageId::*;
use super::Cost as C;
use super::UiPage as U;
use super::{Apply, Control, End, Page, PageId, Setting, Shown};

/// Where the launcher's own default differs from the game's. SET-5 migrates with these in mind: the launcher wrote every key at each launch,
/// so a launcher value equal to the game's default cannot be told from a chosen one, and these two cannot be dropped as defaults.
/// `(key, the launcher's default, why)`.
pub const LAUNCHER_DIFFERENCES: &[(&str, &str, &str)] = &[
    ("occlusion_culling", "on", "the game follows the build (on only with the performance layer), the launcher always says on"),
    ("render_distance", "12", "the game has no key (Video Settings' preset decides), the launcher writes 12"),
];

/// Where a dedicated server's default differs from the registry's: the value the server reads for a key its file lacks, and the one the Server
/// Manager shows and writes for a new profile. The registry (the game's, the core's) keeps the vanilla-side default, so the parity and oracle
/// tests see no change. `(setting key, the server's default, why)`. Like `enderman-griefing` and `snow-golem-damage`, the key is never written
/// to a file that lacks it.
pub const SERVER_DIFFERENCES: &[(&str, &str, &str)] = &[
    ("server_view_distance", "10", "a dedicated server keeps vanilla's view-distance 10; the single-player default of 20 is the cap of the built-in server"),
];

const fn page(id: PageId, title: &'static str, parent: Option<PageId>, nav: &'static str) -> Page {
    Page { id, title, parent, nav, dedicated_only: false }
}

/// The pages. A page without a parent is a button of the hub (Music & Sounds is also the button of Options, decision 5b.2).
pub static PAGES: &[Page] = &[
    page(Video, "Video", None, "Video..."),
    page(FogSkyClouds, "Fog, Sky & Clouds", Some(Video), "Fog, Sky & Clouds..."),
    page(Details, "Details", Some(Video), "Details..."),
    page(Fixes, "Fixes", Some(Video), "Fixes..."),
    page(DistantTerrain, "Distant Terrain", None, "Distant Terrain..."),
    page(DistantSeed, "Terrain From Seed", Some(DistantTerrain), "Terrain From Seed..."),
    page(Shine, "Shine", None, "Shine..."),
    page(Atmosphere, "Atmosphere", None, "Atmosphere..."),
    // (Frame Rate is a button of the hub, two clicks from Options: the cap, the limiter and the Video Settings slider)
    page(FrameRate, "Frame Rate", None, "Frame Rate..."),
    page(Performance, "Performance", None, "Performance..."),
    page(Vulkan, "Vulkan", Some(Performance), "Vulkan..."),
    // (PERF-ADVANCED: the same-picture options are behind Performance > Advanced Performance; its sub-pages sort them)
    page(PerfAdvanced, "Advanced Performance", Some(Performance), "Advanced Performance..."),
    page(Optimisations, "Optimisations", Some(PerfAdvanced), "Optimisations..."),
    page(PerfCulling, "Culling", Some(PerfAdvanced), "Culling..."),
    page(VulkanOptimisations, "Vulkan Optimisations", Some(PerfAdvanced), "Vulkan Optimisations..."),
    page(LowEnd, "Low-End", None, "Low-End..."),
    page(Particles, "Particles", Some(LowEnd), "Particles..."),
    page(Sounds, "Music & Sounds", None, "Music & Sounds..."),
    page(VoiceChat, "Voice Chat", Some(Sounds), "Voice Chat..."),
    // (SETTINGS-AUDIT: the rules of the voice relay of a world opened to LAN; the dedicated server's `voice-*` keys of the same names)
    page(VoiceLan, "Voice on LAN", None, "Voice on LAN..."),
    // (a button of the hub, not a child of Music & Sounds: that page holds twelve controls and navs already; the game opens it from its "Villager Sounds..." button)
    page(VillagerSounds, "Villager Sounds", None, "Villager Sounds..."),
    page(QualityOfLife, "Quality of Life", None, "Quality of Life..."),
    page(Zoom, "Camera", Some(QualityOfLife), "Camera..."),
    page(LightOverlay, "Light Overlay", Some(QualityOfLife), "Light Overlay..."),
    page(Hud, "HUD", Some(QualityOfLife), "HUD..."),
    page(InventorySorting, "Sorting", Some(QualityOfLife), "Sorting..."),
    page(Gameplay, "Gameplay", None, "Gameplay..."),
    // (SETTINGS-AUDIT: the pages of rows the launcher filed under unrelated headings; each holds what the game's list has under the same header)
    page(Multiplayer, "Multiplayer", None, "Multiplayer..."),
    page(Simulation, "Simulation", None, "Simulation..."),
    page(Controls, "Controls", None, "Controls..."),
    page(WorldRules, "World Rules", Some(Gameplay), "World Rules..."),
    // (INTEG 2026-11-12: World Rules was full at 12 with the ruins rows; the world content switches moved to a sub-page)
    page(Structures, "Structures", Some(WorldRules), "Structures..."),
    // (VOX: the Villager Overhaul's switches; the game lists them under Gameplay > Villagers, `UiPage::Gameplay`)
    page(Villagers, "Villagers", None, "Villagers..."),
    // (SP-SERVER-ROWS: the mob rules and caps of the dedicated server, also the single-player server's; the Server Manager shows them in its Mobs category)
    page(MobRules, "Mobs", None, "Mobs..."),
    page(MobCaps, "Mob Caps", Some(MobRules), "Mob Caps..."),
    page(Ragdolls, "Ragdolls", Some(MobRules), "Ragdolls..."),
    // (the Backports pages have rows only for the launcher: the game's hub skips them, `Shown::Launcher`)
    page(Backports, "Backports", None, "Backports..."),
    page(BackportFixes, "Backport Fixes", Some(Backports), "Backport Fixes..."),
    page(BackportBuilding, "Backport Building", Some(Backports), "Backport Building..."),
    page(BackportGameplay, "Backport Gameplay", Some(Backports), "Backport Gameplay..."),
    page(NewBlocks, "New Blocks", Some(Backports), "New Blocks..."),
    page(Advanced, "Advanced", None, "Advanced..."),
    page(FlightRecorder, "Flight Recorder", Some(Advanced), "Flight Recorder..."),
    Page { id: Server, title: "Server", parent: None, nav: "Server...", dedicated_only: true },
    Page { id: WorldGen, title: "World Gen", parent: None, nav: "World Gen...", dedicated_only: true },
    Page { id: ClientUpdates, title: "Client Updates", parent: None, nav: "Client Updates...", dedicated_only: true },
    Page { id: VoiceServer, title: "Voice Chat", parent: None, nav: "Voice Chat...", dedicated_only: true },
    // (SETTINGS-AUDIT: the art store's rules are single-player rows too, so these two pages are no longer the Server Manager's alone)
    page(CustomArtServer, "Custom Art", None, "Custom Art..."),
    page(CustomArtFallbacks, "Art Fallbacks", Some(CustomArtServer), "Art Fallbacks..."),
];

const fn tog(key: &'static str, page: PageId, label: &'static str, default: &'static str, apply: Apply) -> Setting {
    Setting::new(key, page, label, Control::Toggle, Fixed(default), apply)
}

const fn choice(key: &'static str, page: PageId, label: &'static str, list: &'static [(&'static str, &'static str)], default: &'static str, apply: Apply) -> Setting {
    Setting::new(key, page, label, Control::Choice(list), Fixed(default), apply)
}

#[allow(clippy::too_many_arguments)]
const fn slider(key: &'static str, page: PageId, label: &'static str, min: i32, max: i32, step: i32, unit: &'static str, default: &'static str, apply: Apply) -> Setting {
    Setting::new(key, page, label, Control::Slider { min, max, step, unit, low: None, high: None, file_div: 1 }, Fixed(default), apply)
}

/// A Backports switch (BP-0): on by default (the core's own defaults are off, `mc_backports::Backports::default()`), launcher only, usable only with
/// the master switch on, applied with the next world. The caller adds `.integrated(..)` when the server acts on it.
const fn bp(key: &'static str, page: PageId, label: &'static str, hint: &'static str) -> Setting {
    tog(key, page, label, "on", NextWorld).needs("backports").shown(Shown::Launcher).store().hint(hint)
}

/// A 0 to 100 per cent slider at 100.
const fn pct(key: &'static str, page: PageId, label: &'static str) -> Setting {
    slider(key, page, label, 0, 100, 1, "%", "100", Live)
}

/// A slider with extra notches at its ends.
const fn ends(s: Setting, low: Option<End>, high: Option<End>) -> Setting {
    let Control::Slider { min, max, step, unit, file_div, .. } = s.control else { panic!("ends() needs a slider") };
    Setting { control: Control::Slider { min, max, step, unit, low, high, file_div }, ..s }
}

/// The microphones by position in the system's list (the game shows the device's name in place of "Device 3" and keeps the name beside the word).
const MIC_DEVICES: &[(&str, &str)] =
    &[("default", "Default"), ("1", "Device 1"), ("2", "Device 2"), ("3", "Device 3"), ("4", "Device 4"), ("5", "Device 5"), ("6", "Device 6"), ("7", "Device 7"), ("8", "Device 8"),
      ("9", "Device 9"), ("10", "Device 10"), ("11", "Device 11"), ("12", "Device 12"), ("13", "Device 13"), ("14", "Device 14"), ("15", "Device 15"), ("16", "Device 16")];
const MT_WHEELS: &[(&str, &str)] = &[("off", "Off"), ("down", "Down Moves Out"), ("up", "Up Moves Out")];
const TALK_MODES: &[(&str, &str)] = &[("ptt", "Push to Talk"), ("activation", "Activation")];
const VOICE_BITRATES: &[(&str, &str)] = &[("16", "16 kbit/s"), ("24", "24 kbit/s"), ("32", "32 kbit/s"), ("48", "48 kbit/s")];
/// LOD: how small a far voxel may get on screen before a finer level is drawn (`docs/extensions/lod/PLAN.md` section 5).
const LOD_QUALITIES: &[(&str, &str)] = &[("fast", "Fast"), ("balanced", "Balanced"), ("fine", "Fine")];
const LOD_FOGS: &[(&str, &str)] = &[("far", "Far"), ("scaled", "Scaled"), ("off", "Off")];
const CA_UPLOADS: &[(&str, &str)] = &[("everyone", "Everyone"), ("ops", "Ops"), ("nobody", "Nobody")];
const CA_MAX_PX: &[(&str, &str)] = &[("16", "16 px"), ("32", "32 px"), ("64", "64 px")];
const CA_FALLBACK_PAINTING: &[(&str, &str)] = &[("canvas", "Blank Canvas"), ("placeholder", "Canvas with ?"), ("vanilla", "Vanilla Art")];
const CA_FALLBACK_DISC: &[(&str, &str)] = &[
    ("silent", "Silence"),
    ("13", "Record 13"),
    ("cat", "Record cat"),
    ("blocks", "Record blocks"),
    ("chirp", "Record chirp"),
    ("far", "Record far"),
    ("mall", "Record mall"),
    ("mellohi", "Record mellohi"),
    ("stal", "Record stal"),
    ("strad", "Record strad"),
    ("ward", "Record ward"),
    ("11", "Record 11"),
    ("wait", "Record wait"),
];
const RAIN_RADII: &[(&str, &str)] = &[("fancy", "Fancy"), ("fast", "Fast")];
const FOG_CULLS: &[(&str, &str)] = &[("off", "Off"), ("exact", "Exact"), ("on", "On")];
const RENDERERS: &[(&str, &str)] = &[("gl", "OpenGL"), ("vulkan", "Vulkan")];
const SOLID_SPLITS: &[(&str, &str)] = &[("auto", "Auto"), ("on", "On"), ("off", "Off")];
const TIERS: &[(&str, &str)] = &[("auto", "Auto"), ("baseline", "Baseline"), ("modern", "Modern")];
const HDR_GAMMAS: &[(&str, &str)] = &[("2.2", "2.2"), ("srgb", "sRGB")];
const CHUNK_AUDITS: &[(&str, &str)] = &[("off", "Off"), ("light", "Light"), ("full", "Full")];
const PATHS: &[(&str, &str)] = &[("native", "Native"), ("emulated", "Emulated")];
const FILL_ORDERS: &[(&str, &str)] = &[("vanilla", "Vanilla"), ("fast", "Fastest")];
const LIMITERS: &[(&str, &str)] = &[("smooth", "Smooth"), ("vanilla", "Vanilla")];
const LIMITER_POINTS: &[(&str, &str)] = &[("before_present", "Before Present"), ("before_input", "Before Input"), ("after_present", "After Present")];
const FOG_MODES: &[(&str, &str)] = &[("vanilla", "Vanilla"), ("preset", "Preset"), ("curve", "Custom Curve")];
/// (seconds a new terrain section takes to fade in)
const CHUNK_FADE_TIMES: &[(&str, &str)] = &[("0.2", "0.2 s"), ("0.3", "0.3 s"), ("0.4", "0.4 s"), ("0.6", "0.6 s"), ("0.8", "0.8 s"), ("1.0", "1.0 s"), ("1.5", "1.5 s"), ("2.0", "2.0 s")];
const FOG_STARTS: &[(&str, &str)] = &[("off", "Off"), ("0.8", "0.8"), ("0.6", "0.6"), ("0.4", "0.4"), ("0.2", "0.2")];
/// The orders of a sorted chest (`mc_core::inv_sort::Order`).
const SORT_CHESTS: &[(&str, &str)] = &[("rows", "Rows"), ("columns", "Columns"), ("groups", "Groups"), ("group_columns", "Group Columns")];
/// The world gen presets of `mc_worldgen_config::PRESETS` (a test in mc-server keeps the two lists equal).
const WORLDGEN_PRESETS: &[(&str, &str)] = &[
    ("vanilla", "Vanilla"),
    ("vanilla-large-biomes", "Large Biomes"),
    ("more-mountains", "More Mountains"),
    ("rare-diamonds", "Rare Diamonds"),
    ("wild-caves", "Wild Caves"),
    ("tall-mountains", "Tall Mountains"),
    ("beta-1.7.3", "Beta 1.7.3"),
    ("chalk-coasts", "Chalk Coasts"),
    ("grand-range", "Grand Range"),
    ("grand-range-tall", "Grand Range (tall)"),
    ("volcanoes", "Volcanoes"),
    ("volcanoes-tall", "Volcanoes (tall)"),
    ("frontier", "Frontier"),
    ("beta-lands", "Beta Lands"),
    ("wonders", "Wonders"),
    ("wonders-tall", "Wonders (tall)"),
    ("more-biomes", "More Biomes"),
    ("fjordland", "Fjordland"),
    ("lush-grottos", "Lush Grottos"),
    ("lava-tubes", "Lava Tubes"),
    ("echoing-chasms", "Echoing Chasms"),
    ("wonders-plus", "Wonders+"),
    ("wonders-plus-tall", "Wonders+ (tall)"),
    // WG-PRESETS-C (PRESETS-3)
    ("jagged-peaks", "Jagged Peaks"),
    ("jagged-peaks-tall", "Jagged Peaks (tall)"),
    ("stony-peaks", "Stony Peaks"),
    ("stony-peaks-tall", "Stony Peaks (tall)"),
    ("peaks-and-valleys", "Peaks+Valleys"),
    ("peaks-and-valleys-tall", "Peaks+Valleys (tall)"),
    ("new-lands", "New Lands"),
    ("winding-caverns", "Winding Caverns"),
    ("cheese-hollows", "Cheese Hollows"),
    ("underground-rivers", "Underground Rivers"),
    ("cathedral-halls", "Cathedral Halls"),
    // WG-PRESETS-D
    ("alpine-tarns", "Alpine Tarns"),
    ("maple-ridges", "Maple Ridges"),
    ("terraced-hills", "Terraced Hills"),
    ("red-arches", "Red Arches"),
    ("basalt-shore", "Basalt Shore"),
    ("fungal-hollow", "Fungal Hollow"),
    ("dune-sea", "Dune Sea"),
    ("ice-needles", "Ice Needles"),
    // WG-PRESETS-E
    ("cenote-jungle", "Cenote Jungle"),
    ("hollow-hills", "Hollow Hills"),
    ("geyser-basin", "Geyser Basin"),
    ("windcut-steppe", "Windcut Steppe"),
    ("crevasse-glacier", "Crevasse Glacier"),
    ("sunken-groves", "Sunken Groves"),
];
/// The vertical bounds of a new world (`mc_worldgen_config::WorldBounds`): Vanilla is `0..256`, Tall is `-128..512`.
const WORLDGEN_HEIGHTS: &[(&str, &str)] = &[("vanilla", "Vanilla"), ("tall", "Tall")];
const SORT_SPEEDS: &[(&str, &str)] = &[("fast", "Fast"), ("normal", "Normal"), ("slow", "Slow")];
const ZOOM_HIDES: &[(&str, &str)] = &[("nothing", "Nothing"), ("crosshair", "Crosshair"), ("hud", "HUD"), ("both", "Both")];
const OVERLAY_MODES: &[(&str, &str)] = &[("cross", "Cross"), ("carpet", "Carpet"), ("number", "Numbers"), ("marker", "Marker")];
const OVERLAY_SOURCES: &[(&str, &str)] = &[("block", "Block"), ("both", "Block + Sky")];
const UPSCALERS: &[(&str, &str)] = &[("nearest", "Nearest"), ("bilinear", "Bilinear"), ("sharp", "Sharp Bilinear"), ("fsr", "FSR 1"), ("taau", "TAAU")];
const MIPMAPS: &[(&str, &str)] = &[("0", "Off"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")];
const ANTIALIASING: &[(&str, &str)] = &[("off", "Off"), ("fxaa", "FXAA"), ("smaa", "SMAA"), ("msaa2", "MSAA 2x"), ("msaa4", "MSAA 4x"), ("msaa8", "MSAA 8x")];
const ANISOTROPIC: &[(&str, &str)] = &[("off", "Off"), ("2", "2x"), ("4", "4x"), ("8", "8x"), ("16", "16x")];
/// (the radius of the square of biome columns: 1 is vanilla's 3 x 3)
const BIOME_BLEND: &[(&str, &str)] = &[("0", "Off"), ("1", "3x3"), ("2", "5x5"), ("3", "7x7"), ("4", "9x9"), ("5", "11x11"), ("6", "13x13"), ("7", "15x15")];
/// ATM-2: the biome atmosphere's particle quality (`auto` follows the graphics card until the micro-bench exists).
const ATMOS_PARTICLES: &[(&str, &str)] = &[("auto", "Auto"), ("off", "Off"), ("low", "Low"), ("medium", "Medium"), ("high", "High")];
/// ATM-3: the tier of a biome profile's haze (`auto` is the best one the card handles: Simple until a fuller tier exists).
const ATMOS_FOG: &[(&str, &str)] = &[("auto", "Auto"), ("off", "Off"), ("simple", "Simple"), ("full", "Full")];
const DYNAMIC_LIGHTS: &[(&str, &str)] = &[("off", "Off"), ("fast", "Fast"), ("fancy", "Fancy")];
const CULL_LEAVES: &[(&str, &str)] = &[("off", "Off"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")];
/// The letters F3 + letter does not already use in 1.6.4 (`ext_rows::FLIGHT_LETTERS`).
const FLIGHT_KEYS: &[(&str, &str)] = &[
    ("E", "F3 + E"),
    ("G", "F3 + G"),
    ("I", "F3 + I"),
    ("J", "F3 + J"),
    ("K", "F3 + K"),
    ("L", "F3 + L"),
    ("M", "F3 + M"),
    ("N", "F3 + N"),
    ("O", "F3 + O"),
    ("Q", "F3 + Q"),
    ("R", "F3 + R"),
    ("U", "F3 + U"),
    ("V", "F3 + V"),
    ("W", "F3 + W"),
    ("X", "F3 + X"),
    ("Y", "F3 + Y"),
    ("Z", "F3 + Z"),
];

/// Every key, in the order of the file.
pub static SETTINGS: &[Setting] = &[
    // ---- Video ----
    ends(slider("render_distance", Video, "Render Dist.", 2, 80, 1, "", "", Live), Some(End::GameSetting), None)
        .absent()
        .vk()
        .env(&["MC_GFX_RENDER_DISTANCE"])
        .hint("Chunks drawn, 2 to 80; a server may send fewer (it shows its max).")
        .at(U::Graphics, "Rendering").cost(C::HighCost),
    ends(slider("render_distance_gl", Video, "Render Dist.", 2, 16, 1, "", "", Live), Some(End::GameSetting), None)
        .absent()
        .gl()
        .shown(Shown::With("render_distance"))
        .env(&["MC_GFX_RENDER_DISTANCE_GL"])
        .hint("How many chunks the OpenGL renderer draws; the leftmost notch follows Video Settings.")
        .at(U::Graphics, "Rendering").cost(C::HighCost),
    slider("entity_distance", Video, "Entity Distance", 25, 400, 5, "%", "100", Live)
        .ext()
        .env(&["MC_ENTITY_DISTANCE"])
        .hint("How far mobs, items and chests are drawn, as a share of vanilla's; 100% is vanilla, 25% the least.")
        .at(U::Graphics, "Rendering").cost(C::MediumCost),
    tog("entity_shadows", Video, "Entity Shadows", "on", Live)
        .env(&["MC_GFX_ENTITY_SHADOWS"])
        .hint("Off skips the dark shadows under mobs and players; the picture is otherwise the same.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    pct("weather_opacity", Video, "Rain and Snow")
        .env(&["MC_GFX_WEATHER_OPACITY"])
        .hint("How solid the falling rain and snow are drawn; 100% is vanilla.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    tog("skin_transparency", Video, "Skin Transparency", "off", Live)
        .ext()
        .env(&["MC_SKIN_TRANSPARENCY"])
        .hint("Semi-transparent pixels of a player's skin blend with what is behind them; off is vanilla's opaque draw.")
        .at(U::Graphics, "Rendering").cost(C::NoCost),
    tog("connected_textures", Video, "Connected Textures", "on", Live)
        .env(&["MC_GFX_CONNECTED_TEXTURES"])
        .hint("Glass, stained glass, panes and iron bars join into one sheet, and a resource pack's connected-texture rules apply.")
        .at(U::Graphics, "Rendering").cost(C::NoCost),
    tog("clear_glass_water", Details, "Clear Glass in Water", "on", Live)
        .env(&["MC_GFX_CLEAR_GLASS_WATER"])
        .hint("Water draws no texture over glass or stained glass, so glass under water looks clear; off is vanilla's overlay.")
        .at(U::Graphics, "Details").cost(C::NoCost),
    tog("translucent_sort", Details, "Translucent Sorting", "on", Live)
        .env(&["MC_GFX_TRANSLUCENT_SORT"])
        .hint("Water, ice and stained glass are drawn back to front, so each shows through the other; off is vanilla.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    choice("mipmap_levels", Video, "Mipmaps", MIPMAPS, "0", Live)
        .vk()
        .env(&["MC_GFX_MIPMAP_LEVELS"])
        .hint("Smaller copies of the terrain textures make distant ground and leaves shimmer less; off is vanilla.")
        .at(U::Graphics, "Rendering").cost(C::LowCost),
    choice("anisotropic", Video, "Anisotropic Filter", ANISOTROPIC, "off", Live)
        .vk()
        .env(&["MC_GFX_ANISOTROPIC"])
        .hint("Keeps ground and walls seen at a shallow angle sharp; it needs Mipmaps.")
        .at(U::Graphics, "Rendering").cost(C::LowCost),
    choice("antialiasing", Details, "Anti-Aliasing", ANTIALIASING, "off", Live)
        .vk()
        .env(&["MC_GFX_ANTIALIASING"])
        .hint("Smooths the 3D world's jagged edges, not the menus: FXAA and SMAA filter, MSAA draws more samples; TAAU replaces it.")
        .at(U::Graphics, "Rendering").cost(C::MediumCost),
    choice("biome_blend", Video, "Biome Blend", BIOME_BLEND, "1", Live)
        .env(&["MC_GFX_BIOME_BLEND"])
        .hint("The square of columns grass, leaves and water average their biome colour over; 3x3 is vanilla, Off blends none.")
        .at(U::Graphics, "Rendering").cost(C::LowCost),
    choice("dynamic_lights", Details, "Dynamic Lights", DYNAMIC_LIGHTS, "off", Live)
        .vk()
        .env(&["MC_GFX_DYNAMIC_LIGHTS"])
        .hint("Held, dropped and burning lights (torches, lava, fire) light up their surroundings; Fast moves them 20 times a second.")
        .at(U::Graphics, "Lighting").cost(C::LowCost),
    slider("dynamic_lights_strength", Details, "Dyn. Light Strength", 0, 100, 5, "%", "50", Live)
        .vk()
        .env(&["MC_GFX_DYNAMIC_LIGHTS_STRENGTH"])
        .hint("How strongly dynamic lights shine; 100% is full strength, lower reaches less far and fades out quickly.")
        .at(U::Graphics, "Lighting").cost(C::NoCost),
    // ---- ATM-2: the biome atmosphere (the packs' particles; Vulkan only) ----
    tog("biome_atmosphere", Atmosphere, "Biome Atmosphere", "off", Live)
        .env(&["MC_GFX_BIOME_ATMOSPHERE"])
        .hint("A world's packs may bring drifting particles (Vulkan only) and haze for their biomes; off draws none.")
        .at(U::Graphics, "Atmosphere").cost(C::LowCost),
    choice("atmos_particles", Atmosphere, "Atmosphere Particles", ATMOS_PARTICLES, "auto", Live)
        .vk()
        .needs("biome_atmosphere")
        .env(&["MC_GFX_ATMOS_PARTICLES"])
        .hint("The most atmosphere particles alive at once; Auto picks by your graphics card.")
        .at(U::Graphics, "Atmosphere").cost(C::MediumCost),
    choice("atmos_fog", Atmosphere, "Atmosphere Fog", ATMOS_FOG, "auto", Live)
        .needs("biome_atmosphere")
        .env(&["MC_GFX_ATMOS_FOG"])
        .hint("A biome's haze: Simple tints the fog and brings it nearer; Full (Vulkan) is a drifting height fog.")
        .at(U::Graphics, "Atmosphere").cost(C::NoCost),
    // ---- ATM-7: light shafts (screen space, Vulkan only; works without the master switch) ----
    tog("light_shafts", Atmosphere, "Light Shafts", "off", Live)
        .vk()
        .env(&["MC_GFX_LIGHT_SHAFTS"])
        .hint("Rays of light fan out from the sun or the moon past trees and hills (Vulkan only).")
        .at(U::Graphics, "Atmosphere").cost(C::LowCost),
    // ---- Video > Fog, Sky & Clouds (one page: the fog rows, then the sky and the clouds) ----
    choice("fog_mode", FogSkyClouds, "Fog Mode", FOG_MODES, "vanilla", Live)
        .env(&["MC_GFX_FOG_MODE"])
        .hint("Vanilla keeps the original fog, Preset uses Fog Start, and Custom Curve (Vulkan only) draws its own curve.")
        .at(U::Graphics, "Fog").cost(C::NoCost),
    choice("fog_start", FogSkyClouds, "Fog Start", FOG_STARTS, "0.8", Live)
        .env(&["MC_GFX_FOG_START"])
        .hint("With the Preset mode, where the fog begins as a share of the render distance; Off draws none.")
        .at(U::Graphics, "Fog").cost(C::NoCost),
    Setting::new("fog_scale", FogSkyClouds, "Fog Scale", Control::Slider { min: 25, max: 400, step: 5, unit: "%", low: None, high: None, file_div: 100 }, Fixed("1"), Live)
        .env(&["MC_GFX_FOG_SCALE"])
        .hint("Where the fog over the render distance starts and ends, as a share of the game's own; 100% is vanilla.")
        .at(U::Graphics, "Fog").cost(C::NoCost),
    Setting::new("fog_curve", FogSkyClouds, "Edit Fog Curve...", Control::FogCurve, Fixed("0.25:0,1:1"), Live)
        .vk()
        .env(&["MC_GFX_FOG_CURVE"])
        .hint("Your own fog curve for the Custom Curve mode; the default is vanilla's linear fog.")
        .at(U::Graphics, "Fog").cost(C::NoCost),
    pct("depth_fog", FogSkyClouds, "Depth Fog")
        .env(&["MC_GFX_DEPTH_FOG"])
        .hint("How far the fog colour darkens towards the void as you go down; 100% is vanilla, 0% keeps the surface colour.")
        .at(U::Graphics, "Fog").cost(C::NoCost),
    tog("sky", FogSkyClouds, "Sky", "on", Live).env(&["MC_GFX_SKY"]).hint("Off draws no sky planes, no dark disc at the horizon and no sunrise glow.")
        .at(U::Graphics, "Sky and Clouds").cost(C::NoCost),
    tog("stars", FogSkyClouds, "Stars", "on", Live).env(&["MC_GFX_STARS"]).hint("Off leaves the stars out.")
        .at(U::Graphics, "Sky and Clouds").cost(C::NoCost),
    tog("sun_moon", FogSkyClouds, "Sun and Moon", "on", Live).env(&["MC_GFX_SUN_MOON"]).hint("Off leaves the sun and the moon out.")
        .at(U::Graphics, "Sky and Clouds").cost(C::NoCost),
    // (user 2026-11-25: vanilla's Clouds option does this, so the second off switch is dropped from every screen; the key still parses and the one-time
    // migration `file::migrate` removes an old `off`)
    tog("clouds", FogSkyClouds, "Clouds", "on", Live).shown(Shown::FileOnly).env(&["MC_GFX_CLOUDS"]).hint("Off leaves the clouds out, whatever Video Settings says.")
        .at(U::Graphics, "Sky and Clouds").cost(C::LowCost),
    tog("clouds_far", FogSkyClouds, "Far Clouds", "off", Live)
        .env(&["MC_GFX_CLOUDS_FAR"])
        .hint("The clouds reach past the render distance and fade out towards their end instead of stopping in the fog; off is vanilla's.")
        .at(U::Graphics, "Sky and Clouds").cost(C::LowCost),
    slider("clouds_far_distance", FogSkyClouds, "Far Cloud Dist.", 8, 64, 1, "", "32", Live)
        .needs("clouds_far")
        .env(&["MC_GFX_CLOUDS_FAR_DISTANCE"])
        .hint("How many chunks away the far clouds end.")
        .at(U::Graphics, "Sky and Clouds").cost(C::LowCost),
    slider("clouds_far_fade", FogSkyClouds, "Far Cloud Fade", 0, 100, 5, "%", "70", Live)
        .needs("clouds_far")
        .env(&["MC_GFX_CLOUDS_FAR_FADE"])
        .hint("Where the far clouds begin to fade, as a share of their distance; 100% is a hard edge.")
        .at(U::Graphics, "Sky and Clouds").cost(C::NoCost),
    // ---- Video > Details ----
    tog("animated_textures", Details, "Animated Textures", "on", Live)
        .env(&["MC_GFX_ANIMATED_TEXTURES"])
        .hint("Off keeps water, lava, fire, the portal, the compass and the clock on their first frame.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    tog("name_tags", Details, "Name Tags", "on", Live).env(&["MC_GFX_NAME_TAGS"]).hint("Off draws no name tags above players and named mobs.")
        .at(U::Graphics, "Details").cost(C::NoCost),
    tog("beacon_beam", Details, "Beacon Beams", "on", Live).env(&["MC_GFX_BEACON_BEAM"]).hint("Off leaves out the beam above a beacon.")
        .at(U::Graphics, "Details").cost(C::NoCost),
    // (WG-D6: the Fog, Sky & Clouds page is full at 12 buttons, so the cloud layer's height sits with the details)
    slider("cloud_height", Details, "Cloud Height", 128, 512, 8, "", "128", Live)
        .env(&["MC_GFX_CLOUD_HEIGHT"])
        .hint("The cloud layer's height in blocks, 128 being vanilla's; raise it above the mountains of a tall world.")
        .at(U::Graphics, "Sky and Clouds").cost(C::NoCost),
    // FADE-IN (Vulkan only): the LOD birth fade (user 2026-11-25, verbatim: "the dithering should be exclusively for LOD terrian not native terrain"):
    // the switch never touches real chunks; it replaces `lod_fade` (the one-time migration turns either old key on into on)
    // (user 2026-11-25, verbatim: "i dont even want dithering for chunks loading in, not even lod chunks, dithering is only for trasitioning existing chunks into different
    // levels of detail": nothing fades in any more; the level swaps follow the Level Blend slider. The switch has no job left: hidden everywhere, the file key still parses)
    tog("chunk_fade_in", Details, "Fade In", "on", Live)
        .vk()
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_CHUNK_FADE_IN"])
        .hint("Unused: nothing fades in; the level swaps of the distant terrain follow Level Blend.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    // (no longer used since 2026-11-25: it timed the real-chunk fade; the file key still parses)
    choice("chunk_fade_time", Details, "Fade Time", CHUNK_FADE_TIMES, "0.6", Live)
        .vk()
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_CHUNK_FADE_TIME"])
        .hint("Unused: nearby chunks never fade in.")
        .at(U::Graphics, "Details").cost(C::NoCost),
    // DEEP-EXPOSED-VIEW: the client tells the server (a 2-byte message on MCRS|Proto2) and draws what comes
    tog("deep_view", Details, "Deep View", "on", Live)
        .env(&["MC_GFX_DEEP_VIEW"])
        .hint("Looking down a hole through the bedrock draws the Deep below it; off leaves a dark floor there.")
        .at(U::Graphics, "Details").cost(C::LowCost),
    // ---- Video > Fixes ----
    tog("slab_shading_fix", Fixes, "Slab Shading Fix", "off", Live)
        .env(&["MC_GFX_SLAB_SHADING_FIX"])
        .hint("Top slabs and stairs take the light of their open half, also through a slab or stair beside them, as vanilla does not.")
        .at(U::Graphics, "Fixes").cost(C::NoCost),
    Setting::new("rod_fix", Fixes, "Fishing Line Fix", Control::Toggle, ByRenderer { gl: "off", vk: "on" }, Live)
        .env(&["MC_GFX_ROD_FIX"])
        .hint("The fishing line leaves the tip of the rod instead of vanilla's approximate place; off with OpenGL, on with Vulkan.")
        .at(U::Graphics, "Fixes").cost(C::NoCost),
    tog("vk_watertight_seams", Fixes, "Watertight Seams", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_WATERTIGHT_SEAMS"])
        .hint("The terrain's vertices are placed exactly, so no pixel shows through where two sections meet.")
        .at(U::Graphics, "Fixes").cost(C::NoCost),
    tog("item_model_fix", Fixes, "Item Model Fix", "on", Live)
        .ext()
        .env(&["MC_ITEM_MODEL_FIX"])
        .hint("Held and dropped items are built without the thin gaps along their edges.")
        .at(U::Graphics, "Fixes").cost(C::NoCost),
    // ---- Performance ----
    // (VULKAN-DEFAULT, user 2026-11-09: Vulkan is the default; a build without the `vulkan` feature, or a machine without a usable Vulkan 1.2 card, starts OpenGL)
    choice("renderer", Performance, "Renderer", RENDERERS, "vulkan", Restart)
        .env(&["MC_GFX_RENDERER"])
        .hint("Vulkan is the fast one (needs a Vulkan 1.2 card, else OpenGL starts); OpenGL is the original-exact one; needs a restart.")
        .at(U::Performance, "Renderer").cost(C::SavesTime),
    tog("perf_layer", Performance, "Performance Layer", "on", Restart)
        .ext()
        .env(&["MC_PERF_LAYER"])
        .hint("Chunk generation, meshing and saving run on several threads; the game behaves the same; needs a restart.")
        .at(U::Performance, "Renderer").cost(C::SavesTime),
    choice("fill_order", Performance, "Chunk Fill", FILL_ORDERS, "vanilla", NextWorld)
        .ext()
        .needs("perf_layer")
        .env(&["MC_FILL_ORDER"])
        .hint("Fastest meshes every section as its chunk arrives; vanilla grows the world as a disc; applies when a world opens.")
        .at(U::Performance, "Chunk Loading").cost(C::SavesTime),
    ends(slider("chunk_send_rate", Performance, "Chunks Per Tick", 5, 40, 1, "", "0", Live), Some(End::Auto), None)
        .ext()
        .integrated("chunk-send-rate")
        .needs("perf_layer")
        .env(&["MC_CHUNK_SEND_RATE"])
        .hint("Chunks sent a tick while the world fills in; vanilla is 5, Auto follows how fast your game meshes them.")
        .at(U::Performance, "Chunk Loading").cost(C::LowCost),
    tog("local_chunks_raw", Optimisations, "Raw Local Chunks", "on", Live)
        .ext()
        .env(&["MC_LOCAL_CHUNKS_RAW"])
        .hint("Single-player sends the world's chunks to your game without compressing them; the same chunks, less processor time.")
        .at(U::PerfAdvanced, "Chunk Loading").cost(C::SavesTime),
    tog("net_decode_thread", Optimisations, "Network Decode Thread", "on", NextWorld)
        .ext()
        .env(&["MC_NET_DECODE_THREAD"])
        .hint("Server packets are parsed on a thread of their own, the same ones in the same order; applies when a world opens.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("toroidal_window", Optimisations, "Toroidal Window", "on", Live)
        .ext()
        .env(&["MC_TOROIDAL_WINDOW"])
        .hint("Moving only re-targets the terrain slots at the edge of your view; the same picture, a shorter hitch while running.")
        .at(U::PerfAdvanced, "Chunk Loading").cost(C::SavesTime),
    tog("chunk_prep_thread", Optimisations, "Chunk Prep Thread", "on", Live)
        .ext()
        .env(&["MC_CHUNK_PREP_THREAD"])
        .hint("What can be worked out from a chunk's bytes alone is done on the decoder thread; the same chunks, less time when they arrive.")
        .at(U::PerfAdvanced, "Chunk Loading").cost(C::SavesTime),
    tog("mesh_inline_cap", Optimisations, "Mesh Inline Cap", "on", Live)
        .ext()
        .env(&["MC_MESH_INLINE_CAP"])
        .hint("If the mesh threads lag, the game builds at most 2 ms of terrain itself a frame, nearest first; the same terrain.")
        .at(U::PerfAdvanced, "Chunk Loading").cost(C::SavesTime),
    tog("chunk_apply_cap", Optimisations, "Chunk Apply Cap", "on", Live)
        .ext()
        .env(&["MC_CHUNK_APPLY_CAP"])
        .hint("A burst of received chunks (a teleport) goes into the world over several frames; the same chunks in the same order.")
        .at(U::PerfAdvanced, "Chunk Loading").cost(C::SavesTime),
    tog("hud_cache", Optimisations, "HUD Cache", "on", Live)
        .ext()
        .env(&["MC_HUD_CACHE"])
        .hint("The hotbar and status bars are drawn from a copy kept while nothing in them changes; the picture is the same.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("entity_parallel", PerfAdvanced, "Parallel Entities", "off", Live)
        .ext()
        .env(&["MC_ENTITY_PAR"])
        .hint("Worker threads draw the plain mobs in view for the emulator thread; the picture is the same.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("far_chunks", Performance, "Far Chunks", "on", NextWorld)
        .ext()
        .env(&["MC_FAR_CHUNKS"])
        .hint("Terrain past the server's view distance is drawn from its save, never simulated; applies when a world opens.")
        .at(U::Performance, "Chunk Loading").cost(C::LowCost),
    // ---- Performance > Optimisations (the same picture, faster; the Vulkan-only ones are in Vulkan > Optimisations) ----
    tog("gl_no_error_context", Optimisations, "No-Error Context", "off", Restart)
        .gl()
        .env(&["MC_GFX_GL_NO_ERROR_CONTEXT"])
        .hint("The OpenGL driver skips its error checks, less CPU per draw call; ignored without driver support; needs a restart.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    Setting::new("occlusion_culling", PerfCulling, "Occlusion Culling", Control::Toggle, ByBuild { perf_layer: "on", faithful: "off" }, Live)
        .ext()
        .env(&["MC_OCCLUSION_CULLING"])
        .hint("Entities and chests wholly behind drawn terrain are skipped; every frame stays pixel-identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("particle_culling", PerfCulling, "Particle Culling", "on", Live)
        .env(&["MC_GFX_PARTICLE_CULLING"])
        .hint("Particles wholly outside the view are not built; every frame stays pixel-identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    Setting::new("lazy_animation", Optimisations, "Lazy Animation", Control::Toggle, ByRenderer { gl: "off", vk: "on" }, Live)
        .env(&["MC_GFX_LAZY_ANIMATION", "MC_LAZY_ANIMATION"])
        .hint("An animated texture is sent to the graphics card only when something drawn shows it; off with OpenGL, on with Vulkan.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("region_cull", PerfCulling, "Region Culling", "on", Live)
        .env(&["MC_GFX_REGION_CULL"])
        .hint("Whole regions of terrain sections in or out of view are decided at once, not one by one; every frame stays identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("cull_faces", PerfCulling, "Cull Hidden Faces", "on", Live)
        .env(&["MC_GFX_CULL_FACES"])
        .hint("Faces of slabs, stairs, fences and doors that only look into a solid block are not built; every frame stays pixel-identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("entity_graph_cull", PerfCulling, "Entity Graph Culling", "on", Live)
        .env(&["MC_GFX_ENTITY_GRAPH_CULL"])
        .hint("With Graph Culling: mobs and chests in sections no line of sight can reach are skipped; every frame stays identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("draw_lists", Optimisations, "Draw Lists", "on", Live)
        .env(&["MC_GFX_DRAW_LISTS"])
        .hint("Less CPU per frame: terrain passes skip empty sections, F3 counts only while shown; every frame stays identical.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("section_graph", PerfCulling, "Graph Culling", "on", Live)
        .vk()
        .env(&["MC_GFX_SECTION_GRAPH"])
        .hint("Terrain sections no line of sight can reach are not drawn; every frame stays pixel-identical.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("section_graph_gl", PerfCulling, "Graph Culling", "off", Live)
        .gl()
        .shown(Shown::With("section_graph"))
        .env(&["MC_GFX_SECTION_GRAPH_GL"])
        .hint("The same with OpenGL, which then no longer makes the original's exact draw calls.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    // ---- Frame Rate ----
    ends(slider("fps_limit", FrameRate, "Max FPS", 10, 260, 10, "", "", Live), Some(End::GameSetting), Some(End::Unlimited))
        .absent()
        .env(&["MC_GFX_FPS_LIMIT"])
        .hint("10 to 260 frames a second, or Unlimited; the Max Framerate slider in Video Settings is the same cap.")
        .at(U::Performance, "Frame Rate"),
    choice("frame_limiter", PerfAdvanced, "Frame Limiter", LIMITERS, "smooth", Live)
        .env(&["MC_GFX_FRAME_LIMITER"])
        .hint("Smooth paces frames on a high-resolution timer; Vanilla is the original's sleep.")
        .at(U::PerfAdvanced, "Frame Rate"),
    choice("limiter_point", PerfAdvanced, "Limiter Point", LIMITER_POINTS, "before_present", Live)
        .env(&["MC_GFX_LIMITER_POINT"])
        .hint("Where the smooth limiter waits: before the buffer swap, before input is read or right after the swap.")
        .at(U::PerfAdvanced, "Frame Rate"),
    ends(slider("background_fps", FrameRate, "Background FPS", 1, 60, 1, " fps", "0", Live), Some(End::Off), None)
        .ext()
        .env(&["MC_BG_FPS"])
        .hint("While the window is unfocused it draws at most this many frames a second; the game still ticks 20 times.")
        .at(U::Performance, "Frame Rate").cost(C::SavesTime),
    // (user 2026-11-25: Max FPS "Unlimited" plus the vanilla VSync option do this; the row is off every screen, `--uncapped-fps` / `MC_UNCAPPED_FPS` still work for
    // perf tests, and the one-time migration turns an old `on` into `fps_limit=unlimited`)
    tog("uncapped_fps", FrameRate, "Uncapped FPS", "off", Live)
        .ext()
        .shown(Shown::FileOnly)
        .env(&["MC_UNCAPPED_FPS"])
        .hint("No vsync and no frame limit, for performance testing.")
        .at(U::Performance, "Frame Rate").cost(C::HighCost),
    // ---- Performance > Vulkan ----
    choice("vk_tier", Vulkan, "Vulkan Tier", TIERS, "auto", Restart)
        .vk()
        .env(&["MC_GFX_VK_TIER"])
        .hint("Auto uses the modern paths where the card can; Baseline never does; Modern insists; needs a restart.")
        .at(U::Performance, "Renderer").cost(C::NoCost),
    choice("chunk_audit", Vulkan, "Chunk Self-Check", CHUNK_AUDITS, "light", Live)
        .vk()
        .env(&["MC_GFX_CHUNK_AUDIT"])
        .hint("Light checks the drawn sections and heals losses, Off checks nothing, and Full checks the whole table at more cost.")
        .at(U::Performance, "Renderer").cost(C::LowCost),
    // GPU-MICROBENCH (MB-2, docs/extensions/perf/GPU-MICROBENCH-PLAN.md): the one-time measurement of the card; this screen shows it and measures again
    Setting::new("gpu_bench_screen", Vulkan, "Graphics Card Test...", Control::Editor("gpu_bench"), Fixed(""), Live)
        .absent()
        .vk()
        .hint("What the one-time test of your graphics card found and what Auto picks from it; Test Again measures anew.")
        .at(U::Graphics, "Rendering").cost(C::NoCost),
    // ---- Performance > Vulkan Optimisations (the same picture, faster) ----
    tog("gpu_culling", PerfCulling, "GPU Culling", "on", Live)
        .vk()
        .env(&["MC_GFX_GPU_CULLING"])
        .hint("The terrain's frustum and facing tests run in a compute shader.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("vk_gpu_translucent", VulkanOptimisations, "GPU Translucent", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_GPU_TRANSLUCENT"])
        .hint("The water, ice and glass pass is made by the compute shader too, in the same near-to-far order.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_opaque_front_to_back", VulkanOptimisations, "Near-to-Far Terrain", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_OPAQUE_FRONT_TO_BACK"])
        .hint("The opaque terrain's regions are drawn nearest first, so hidden fragments fail the depth test early; the picture is the same.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    choice("vk_solid_split", VulkanOptimisations, "Early-Z Terrain", SOLID_SPLITS, "auto", Live)
        .vk()
        .env(&["MC_GFX_VK_SOLID_SPLIT"])
        .hint("Solid quads skip the alpha test for early depth rejection, auto lets the graphics card test choose; same picture.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_gpu_occlusion", PerfCulling, "GPU Occlusion Culling", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_GPU_OCCLUSION"])
        .hint("Terrain hidden behind other terrain is not drawn, and its section boxes are tested on the GPU with the same picture.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    tog("vk_vertex_palette", VulkanOptimisations, "Compact Vertices", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_VERTEX_PALETTE"])
        .hint("Terrain vertices take 16 bytes on the graphics card instead of 28; changing it builds the sections again.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("entity_indirect", VulkanOptimisations, "Indirect Entities", "on", Live)
        .vk()
        .env(&["MC_GFX_ENTITY_INDIRECT"])
        .hint("A batch of mobs, items and item frames is one indirect draw instead of one per mesh.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("emu_thread", VulkanOptimisations, "Emulator Thread", "on", Live)
        .vk()
        .env(&["MC_GFX_EMU_THREAD"])
        .hint("The GL emulator's work runs on a worker thread while the main thread goes on to the next frame.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_native_model_walk", VulkanOptimisations, "Native Model Walk", "on", Live)
        .vk()
        .needs("emu_thread")
        .env(&["MC_GFX_VK_NATIVE_MODEL_WALK"])
        .hint("The matrix calls of a mob's model parts reach the emulator thread as one command per batch.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_gpu_pose", VulkanOptimisations, "GPU Model Pose", "on", Live)
        .vk()
        .needs("emu_thread")
        .env(&["MC_GFX_VK_GPU_POSE"])
        .hint("A mob's part matrices are made on the graphics card, not the emulator thread; the picture is nearly the same.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_dry_entities_sink", VulkanOptimisations, "Cheap Hidden Entities", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_DRY_ENTITIES_SINK"])
        .hint("A mob hidden behind terrain passes only what it changes on to the emulator, in one command.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_cached_clouds", VulkanOptimisations, "Cached Clouds", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_CACHED_CLOUDS"])
        .hint("The fancy clouds are a mesh kept on the graphics card instead of built again every frame; the picture is the same.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_sky_after_opaque", VulkanOptimisations, "Sky After Terrain", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_SKY_AFTER_OPAQUE"])
        .hint("The sky is drawn after the terrain, only where it is visible; the picture is the same.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_early_alpha", VulkanOptimisations, "Early Alpha", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_EARLY_ALPHA"])
        .hint("Rain, snow and other cut-out draws skip the lightmap lookup of the pixels they discard; the picture is the same.")
        .at(U::PerfAdvanced, "Vulkan Optimisations").cost(C::SavesTime),
    tog("vk_pipeline_cache", Optimisations, "Pipeline Cache", "on", Live)
        .vk()
        .env(&["MC_GFX_VK_PIPELINE_CACHE"])
        .hint("The card's compiled pipelines are kept in a file, so rain, water and menus stall less after the first run; same picture.")
        .at(U::PerfAdvanced, "Optimisations").cost(C::SavesTime),
    tog("be_cheap_culling", PerfCulling, "Cheap Culling", "on", Live)
        .vk()
        .env(&["MC_GFX_BE_CHEAP_CULLING"])
        .hint("Hiding chests, signs, skulls and mobs behind terrain costs less and is kept while you stand still; the picture is the same.")
        .at(U::PerfAdvanced, "Culling").cost(C::SavesTime),
    // ---- Low-End ----
    choice("cull_leaves", LowEnd, "Cull Leaves", CULL_LEAVES, "off", Live)
        .ext()
        .env(&["MC_CULL_LEAVES"])
        .hint("Fancy leaves skip the faces hidden inside the canopy; the number is how many leaf blocks must lie in front.")
        .at(U::Performance, "Culling").cost(C::SavesTime),
    // (user 2026-11-25: the two toggles are dropped from every screen, the Particles sliders do the same: an old `off` becomes 0% of that group in the one-time
    // migration `file::migrate`; the keys still parse)
    tog("far_block_particles", LowEnd, "Far Block Chips", "on", Live)
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_FAR_BLOCK_PARTICLES"])
        .hint("Off drops the block-break chips farther than 8 blocks from the camera.")
        .at(U::Performance, "Low-End").cost(C::SavesTime),
    tog("potion_particles", LowEnd, "Potion Swirls", "on", Live)
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_POTION_PARTICLES"])
        .hint("Off drops the swirls of mobs and witches that have a potion effect.")
        .at(U::Performance, "Low-End").cost(C::SavesTime),
    tog("non_native_rendering", LowEnd, "Non-Native Rendering", "off", Live)
        .ext()
        .vk()
        .env(&["MC_NON_NATIVE_RENDERING"])
        .hint("Off draws the world at the window's own size, with no scaling or upscaling; On lets Render Scale and the upscaler apply.")
        .at(U::Performance, "Resolution").cost(C::SavesTime),
    slider("render_scale", LowEnd, "Render Scale", 25, 100, 5, "%", "100", Live)
        .ext()
        .vk()
        .needs("non_native_rendering")
        .env(&["MC_RENDER_SCALE"])
        .hint("The world is drawn at this share of the window's size and stretched to fit; the menus stay sharp, 100% is the normal picture.")
        .at(U::Performance, "Resolution").cost(C::SavesTime),
    choice("upscaler", LowEnd, "Upscaler", UPSCALERS, "bilinear", Live)
        .ext()
        .vk()
        .needs("non_native_rendering")
        .env(&["MC_UPSCALER"])
        .hint("How the smaller picture is stretched; Sharp Bilinear and FSR 1 sharpen it, TAAU uses past frames and replaces Anti-Aliasing.")
        .at(U::Performance, "Resolution").cost(C::LowCost),
    slider("upscale_sharpness", LowEnd, "Sharpness", 0, 100, 5, "%", "50", Live)
        .ext()
        .vk()
        .needs("non_native_rendering")
        .env(&["MC_UPSCALE_SHARPNESS"])
        .hint("How much Sharp Bilinear and FSR 1 sharpen the stretched picture; it has no effect with another upscaler.")
        .at(U::Performance, "Resolution").cost(C::LowCost),
    slider("taau_sharpness", LowEnd, "TAAU Sharpness", 0, 100, 5, "%", "70", Live)
        .ext()
        .vk()
        .needs("non_native_rendering")
        .env(&["MC_TAAU_SHARPNESS"])
        .hint("How much the TAAU upscaler sharpens its picture; it has no effect with another upscaler.")
        .at(U::Performance, "Resolution").cost(C::LowCost),
    choice("rain_radius", LowEnd, "Rain", RAIN_RADII, "fancy", Live)
        .env(&["MC_GFX_RAIN_RADIUS"])
        .hint("Fast draws the falling rain and snow over 11 x 11 columns, not 21 x 21; splashes and sounds stay.")
        .at(U::Performance, "Low-End").cost(C::SavesTime),
    choice("fog_cull", LowEnd, "Fog Culling", FOG_CULLS, "exact", Live)
        .vk()
        .env(&["MC_GFX_FOG_CULL"])
        .hint("Skips terrain wholly past the fog's end: Exact where the picture stays the same (the Nether), On everywhere (sky shows).")
        .at(U::Performance, "Culling").cost(C::SavesTime),
    // ---- Low-End > Particles ----
    pct("particle_amount_block_break", Particles, "Block Break").env(&["MC_GFX_PARTICLE_AMOUNT_BLOCK_BREAK"]).hint("The share of the block-break crumbs that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_explosion", Particles, "Explosion").env(&["MC_GFX_PARTICLE_AMOUNT_EXPLOSION"]).hint("The share of the explosion puffs that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_smoke", Particles, "Smoke").env(&["MC_GFX_PARTICLE_AMOUNT_SMOKE"]).hint("The share of the smoke that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_water", Particles, "Water and Rain").env(&["MC_GFX_PARTICLE_AMOUNT_WATER"]).hint("The share of the splashes and rain drops that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_potion", Particles, "Potion Swirl").env(&["MC_GFX_PARTICLE_AMOUNT_POTION"]).hint("The share of the potion swirls that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_crit", Particles, "Crit").env(&["MC_GFX_PARTICLE_AMOUNT_CRIT"]).hint("The share of the crit stars that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_portal", Particles, "Portal").env(&["MC_GFX_PARTICLE_AMOUNT_PORTAL"]).hint("The share of the portal swirls that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_redstone", Particles, "Redstone Dust").env(&["MC_GFX_PARTICLE_AMOUNT_REDSTONE"]).hint("The share of the redstone dust that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_flame", Particles, "Flame and Lava").env(&["MC_GFX_PARTICLE_AMOUNT_FLAME"]).hint("The share of the flames and lava sparks that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    pct("particle_amount_other", Particles, "Other").env(&["MC_GFX_PARTICLE_AMOUNT_OTHER"]).hint("The share of the other particles that are drawn; 100% is vanilla.")
        .at(U::Performance, "Particles").cost(C::SavesTime),
    // ---- Music & Sounds ----
    pct("sound_master", Sounds, "Master Volume").env(&["MC_GFX_SOUND_MASTER"]).hint("Scales every sound and the music, on top of the Music and Sound sliders of Options.")
        .at(U::Sounds, "Sound"),
    pct("sound_music", Sounds, "Music").env(&["MC_GFX_SOUND_MUSIC"]).hint("The background music, on top of the Music slider of Options.")
        .at(U::Sounds, "Sound"),
    pct("sound_jukebox", Sounds, "Jukebox/Note Blocks").env(&["MC_GFX_SOUND_JUKEBOX"]).hint("Records played by jukeboxes and the notes of note blocks.")
        .at(U::Sounds, "Sound"),
    pct("sound_weather", Sounds, "Weather").env(&["MC_GFX_SOUND_WEATHER"]).hint("Rain and thunder.")
        .at(U::Sounds, "Sound"),
    pct("sound_blocks", Sounds, "Blocks").env(&["MC_GFX_SOUND_BLOCKS"]).hint("Footsteps, digging and placing, doors, chests, pistons, fire, water, lava and explosions.")
        .at(U::Sounds, "Sound"),
    pct("sound_hostile", Sounds, "Hostile Creatures").env(&["MC_GFX_SOUND_HOSTILE"]).hint("Zombies, skeletons, creepers, spiders, endermen, ghasts, blazes, slimes, witches and the bosses.")
        .at(U::Sounds, "Sound"),
    pct("sound_friendly", Sounds, "Friendly Creatures").env(&["MC_GFX_SOUND_FRIENDLY"]).hint("Animals, villagers, iron golems, bats and minecarts.")
        .at(U::Sounds, "Sound"),
    pct("sound_players", Sounds, "Players").env(&["MC_GFX_SOUND_PLAYERS"]).hint("Damage and falls, eating and drinking, experience, bows and tool breaks.")
        .at(U::Sounds, "Sound"),
    pct("sound_ambient", Sounds, "Ambient/Environment").env(&["MC_GFX_SOUND_AMBIENT"]).hint("Cave noises, fireworks and the nether portal.")
        .at(U::Sounds, "Sound"),
    pct("sound_voice", Sounds, "Voice Volume").env(&["MC_GFX_SOUND_VOICE"]).hint("The voices of other players (proximity voice chat), on top of Master Volume.")
        .at(U::Sounds, "Sound"),
    // ---- Music & Sounds > Villager Sounds (VOX-SND: client sound options, a share on top of Master Volume and the sound's own category) ----
    slider("sound_villager_voices", VillagerSounds, "Villager Voices", 0, 100, 1, "%", "100", Live)
        .store()
        .hint("Idle, trade, hurt and death sounds of the villagers, on top of Friendly Creatures.")
        .at(U::Sounds, "Villager Sounds"),
    slider("sound_villager_doors", VillagerSounds, "Doors", 0, 100, 1, "%", "25", Live)
        .store()
        .hint("Doors and gates the villagers open and close; a player's doors keep their sound.")
        .at(U::Sounds, "Villager Sounds"),
    slider("sound_villager_bell", VillagerSounds, "Village Bell", 0, 100, 1, "%", "100", Live)
        .store()
        .hint("The village bell and the chimes that go with it, on top of Blocks.")
        .at(U::Sounds, "Villager Sounds"),
    slider("sound_villager_work", VillagerSounds, "Work Sounds", 0, 100, 1, "%", "100", Live)
        .store()
        .hint("The farmer's harvest, the fisher's rod, drop-offs in a store and the mason's scaffold.")
        .at(U::Sounds, "Villager Sounds"),
    slider("sound_villager_guards", VillagerSounds, "Guards", 0, 100, 1, "%", "100", Live)
        .store()
        .hint("A guard putting its armour on and off, and its bow.")
        .at(U::Sounds, "Villager Sounds"),
    slider("sound_villager_children", VillagerSounds, "Children", 0, 100, 1, "%", "100", Live)
        .store()
        .hint("The voices of the villager children and their play.")
        .at(U::Sounds, "Villager Sounds"),
    tog("directional_music", Sounds, "Directional Music", "off", Live)
        .ext()
        .hint("Records sound as if they play from the jukebox: panned by its direction, quieter with distance; off is vanilla's.")
        .at(U::Sounds, "Sound"),
    // ---- Voice Chat (VOICE V1: the microphone side; the network comes with V2) ----
    tog("voice_enabled", VoiceChat, "Voice Chat", "on", Live)
        .store()
        .hint("Proximity voice chat; off never opens the microphone and sends or plays nothing.")
        .at(U::Gameplay, "Voice Chat"),
    choice("voice_mode", VoiceChat, "Talk Mode", TALK_MODES, "ptt", Live)
        .store()
        .needs("voice_enabled")
        .hint("Push to Talk holds the Voice Chat key (V) to talk, Activation opens the microphone when you speak.")
        .at(U::Gameplay, "Voice Chat"),
    choice("voice_mic_device", VoiceChat, "Microphone", MIC_DEVICES, "default", Live)
        .store()
        .needs("voice_enabled")
        .hint("Which input device to use; Default follows the system.")
        .at(U::Gameplay, "Voice Chat"),
    slider("voice_activation_db", VoiceChat, "Activation Level", -80, 0, 1, " dB", "-50", Live)
        .store()
        .needs("voice_enabled")
        .hint("The level your voice must reach to open the microphone in Activation mode.")
        .at(U::Gameplay, "Voice Chat"),
    slider("voice_mic_gain", VoiceChat, "Mic Volume", 0, 400, 5, "%", "100", Live)
        .store()
        .needs("voice_enabled")
        .hint("Amplifies or lowers the microphone before anything else.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_denoise", VoiceChat, "Noise Suppression", "off", Live)
        .store()
        .needs("voice_enabled")
        .hint("Removes steady background noise (RNNoise); costs a little CPU while you talk.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_agc", VoiceChat, "Auto Gain", "off", Live)
        .store()
        .needs("voice_enabled")
        .hint("Evens out how loud you are, quiet voices up and shouts down.")
        .at(U::Gameplay, "Voice Chat"),
    choice("voice_bitrate", VoiceChat, "Voice Quality", VOICE_BITRATES, "24", Live)
        .store()
        .needs("voice_enabled")
        .hint("Opus bitrate of your voice; higher sounds better and sends more data, and a server may cap it.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_mic_test", VoiceChat, "Mic Test", "off", Live)
        .store()
        .needs("voice_enabled")
        .hint("Plays your microphone back through the game (hold the Voice Chat key in Push to Talk); it turns off at the next start.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_icons", VoiceChat, "Voice Icons", "on", Live)
        .store()
        .needs("voice_enabled")
        .hint("A speaker beside the name of a player who talks, a red one for a player you muted: above heads and in the Tab list.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_hud", VoiceChat, "Voice Indicator", "on", Live)
        .store()
        .needs("voice_enabled")
        .hint("A microphone at the bottom left and who is talking at the top left, while a server has voice chat.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_lan", VoiceChat, "Voice on LAN", "off", NextWorld)
        .store()
        .needs("voice_enabled")
        .hint("Runs proximity voice for the players who join when this world is opened to LAN; off keeps a LAN world silent.")
        .at(U::Gameplay, "Voice Chat"),
    Setting::new("voice_editor", Gameplay, "Voice Chat Screen...", Control::Editor("voice"), Fixed(""), Live)
        .absent()
        .hint("Microphone, mic test with a level meter, talk mode and the volume and mute of each player.")
        .at(U::Gameplay, "Voice Chat"),
    // ---- Video > Distant Terrain (LOD, docs/extensions/lod/PLAN.md; Vulkan only: L1 has the data model and the cache, the drawing comes with L3/L4) ----
    tog("lod", DistantTerrain, "Distant Terrain", "off", Live)
        .store()
        .vk()
        .hint("Draws simplified terrain past the render distance, up to Terrain Distance and the server's limit; off changes nothing.")
        .at(U::Graphics, "Distant Terrain").cost(C::MediumCost),
    slider("lod_distance", DistantTerrain, "Terrain Distance", 16, 256, 8, "", "80", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("How many chunks away the distant terrain reaches; a server may allow less.")
        .at(U::Graphics, "Distant Terrain").cost(C::MediumCost),
    choice("lod_quality", DistantTerrain, "Detail", LOD_QUALITIES, "balanced", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("How small a block may get on screen before a finer level of detail is used; Fine looks best and draws most.")
        .at(U::Graphics, "Distant Terrain").cost(C::MediumCost),
    choice("lod_fog", DistantTerrain, "Distant Fog", LOD_FOGS, "far", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("Far fogs the last quarter of the distant terrain, Scaled starts the fog as near as usual, Off draws none.")
        .at(U::Graphics, "Distant Terrain").cost(C::NoCost),
    // LOD-HAZE (user 2026-11-24, lod-look-audit finding 5): aerial perspective from the real chunks' edge outward, off by default
    tog("lod_haze", DistantTerrain, "Distance Haze", "off", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("A soft haze toward the sky colour grows from the nearby chunks outward, so far land and sea blend into the horizon.")
        .at(U::Graphics, "Distant Terrain").cost(C::NoCost),
    // GP-1 R1 (docs/extensions/perf/GPU-PLAN.md): real chunk meshes out to N chunks, the distant terrain's finest level beyond (default off until the seam is accepted)
    tog("lod_ring", DistantTerrain, "Full Detail Ring", "off", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("Draws full chunks only near you and the distant terrain's finest level beyond, which is lighter on weak cards.")
        .at(U::Graphics, "Distant Terrain").cost(C::NoCost),
    slider("lod_ring_chunks", DistantTerrain, "Full Detail Distance", 2, 32, 1, "", "8", Live)
        .store()
        .vk()
        .needs("lod_ring")
        .hint("How many chunks around you are drawn as full chunks; the distant terrain starts there.")
        .at(U::Graphics, "Distant Terrain").cost(C::NoCost),
    // LOD-LOOK LK-6: crossed-square plants of the finest level as cards
    tog("lod_plants", DistantTerrain, "Distant Plants", "on", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("Draws grass and flowers as real plants just past the full chunks; further out the ground takes their colour.")
        .at(U::Graphics, "Distant Terrain").cost(C::LowCost),
    // V2-6 (user 2026-11-24: "Have a slider"): the level crossfade's strength; 0 = the hard level switch
    slider("lod_fade_band", DistantTerrain, "Level Blend", 0, 30, 5, "%", "10", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("How much distant detail levels blend where they meet (more costs GPU time); 0% switches them at once.")
        .at(U::Graphics, "Distant Terrain").cost(C::LowCost),
    slider("lod_cache_mb", DistantTerrain, "Terrain Cache", 256, 16384, 256, " MB", "2048", Live)
        .store()
        .vk()
        .hint("Disk space for the distant terrain you have seen; the oldest regions are dropped when it is full.")
        .at(U::Performance, "Chunk Loading").cost(C::NoCost),
    // SEEDGEN-LOD (docs/extensions/lod/SEEDGEN-LOD-PLAN.md): the client makes the distant terrain it has no real data for from the world's seed
    tog("lod_seed", DistantSeed, "Terrain From Seed", "on", Live)
        .store()
        .vk()
        .needs("lod")
        .hint("Makes distant unvisited terrain from the world's seed on spare processor threads; off shows only land you have seen.")
        .at(U::Graphics, "Distant Terrain").cost(C::MediumCost),
    ends(slider("lod_seed_threads", DistantSeed, "Seed Terrain Threads", 1, 16, 1, "", "0", Live), Some(End::Auto), None)
        .store()
        .vk()
        .needs("lod_seed")
        .hint("Processor threads that make distant terrain from the seed; Auto uses a quarter of your cores, from 1 to 6.")
        .at(U::Graphics, "Distant Terrain").cost(C::NoCost),
    // LOD v2 V2-7 (docs/decisions/pending/lod-v2-7-near.md): the near seed land from the world's own population (coordinator default on, user to confirm)
    tog("lod_seed_populate", DistantSeed, "Accurate Near Trees", "on", Live)
        .store()
        .vk()
        .needs("lod_seed")
        .hint("Grows the trees, ponds and villages of unseen land near you where the world will have them; off places them by chance.")
        .at(U::Graphics, "Distant Terrain").cost(C::MediumCost),
    // ---- Shine (docs/extensions/shine/PLAN.md): emissive glow, coloured light and masked bloom; slice 1 is the glow ----
    tog("shine_emissive", Shine, "Emissive Glow", "off", Live)
        .env(&["MC_GFX_SHINE_EMISSIVE"])
        .hint("Redstone, lava, glowstone, torch flames, furnace fire and XP orbs stay bright in the dark; terrain pixels need Vulkan.")
        .at(U::Graphics, "Shine").cost(C::LowCost),
    slider("shine_glow", Shine, "Glow Strength", 0, 100, 5, "%", "100", Live)
        .needs("shine_emissive")
        .env(&["MC_GFX_SHINE_GLOW"])
        .hint("How far the glowing pixels leave the darkness; 100% is fully bright, 0% is vanilla's lighting.")
        .at(U::Graphics, "Shine").cost(C::NoCost),
    // (not built yet: in the file only, no screen shows them)
    tog("shine_tint", Shine, "Coloured Light", "off", Live)
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_SHINE_TINT"])
        .hint("Block light takes the colour of its source: warm torches, orange lava, red redstone, purple portals.")
        .at(U::Graphics, "Shine").cost(C::LowCost),
    tog("shine_bloom", Shine, "Glow Bloom", "off", Live)
        .shown(Shown::FileOnly)
        .env(&["MC_GFX_SHINE_BLOOM"])
        .hint("A soft halo around the glowing pixels only.")
        .at(U::Graphics, "Shine").cost(C::MediumCost),
    // ---- HDR (docs/extensions/hdr/PLAN.md): HDR10 / scRGB output with the light sources above paper white; Vulkan only ----
    tog("hdr", Shine, "HDR", "off", Restart)
        .vk()
        .env(&["MC_GFX_HDR"])
        .hint("The sun, lava, glowstone and torches shine brighter on an HDR display (HDR on in Windows); applies on restart.")
        .at(U::Graphics, "Shine").cost(C::LowCost),
    slider("hdr_paper_white", Shine, "Paper White", 80, 400, 10, " nits", "200", Live)
        .vk()
        .needs("hdr")
        .env(&["MC_GFX_HDR_PAPER_WHITE"])
        .hint("How bright white is in HDR: the GUI, the sky and everything that is not a light.")
        .at(U::Graphics, "Shine").cost(C::NoCost),
    ends(slider("hdr_max_nits", Shine, "Max Brightness", 400, 4000, 100, " nits", "0", Live), Some(End::Auto), None)
        .vk()
        .needs("hdr")
        .env(&["MC_GFX_HDR_MAX_NITS"])
        .hint("How bright the sun and the lights get in HDR, best your display's peak brightness (Auto is 1000 nits).")
        .at(U::Graphics, "Shine").cost(C::NoCost),
    choice("hdr_gamma", Shine, "SDR Gamma", HDR_GAMMAS, "2.2", Live)
        .vk()
        .needs("hdr")
        .env(&["MC_GFX_HDR_GAMMA"])
        .hint("How the normal picture is turned into HDR: 2.2 is what an SDR monitor shows (deeper shadows), sRGB lifts the shadows.")
        .at(U::Graphics, "Shine").cost(C::NoCost),
    // (the HDR calibration screen: the max brightness test, a paper white reference and a shadow test; its sliders are the rows above)
    Setting::new("hdr_calibrate", Shine, "Calibrate HDR...", Control::Editor("hdr_calibrate"), Fixed(""), Live)
        .absent()
        .vk()
        .needs("hdr")
        .hint("Three test screens to set Max Brightness, Paper White and the shadows for your display (HDR must be on).")
        .at(U::Graphics, "Shine").cost(C::NoCost),
    // ---- Quality of Life ----
    tog("ctrl_sprint", QualityOfLife, "Ctrl to Sprint", "off", Live)
        .ext()
        .env(&["MC_CTRL_SPRINT"])
        .hint("Holding Left Ctrl while moving forward starts the sprint, besides the double tap.")
        .at(U::Gameplay, "Controls"),
    tog("instant_travel", QualityOfLife, "Instant Travel", "on", Live)
        .ext()
        .env(&["MC_INSTANT_TRAVEL"])
        .hint("No Downloading terrain screen when you change dimension; off is vanilla's screen.")
        .at(U::Gameplay, "Travel"),
    tog("portal_death_screen", Fixes, "Respawn In Portals", "on", Live)
        .ext()
        .hint("Dying in a nether portal keeps the death screen, so Respawn works; off is vanilla, where its button never comes on.")
        .at(U::Gameplay, "Travel"),
    tog("survival_pick_block", QualityOfLife, "Survival Pick Block", "on", Live)
        .ext()
        .hint("The middle click in survival brings the block's item from your inventory into the hotbar; off is vanilla's pick.")
        .at(U::Gameplay, "Controls"),
    tog("bed_chat_history", Fixes, "Bed Chat History", "on", Live)
        .ext()
        .hint("Lines sent from the chat in bed are kept, so Up brings them back; off is vanilla, where they are forgotten.")
        .at(U::Interface, "Screens"),
    tog("vox_looks", Villagers, "Villager Looks", "on", Live)
        .ext()
        .part_of("villager_overhaul")
        .hint("Villagers wear the hats, faces and level badges you draw as PNG files; without the files nothing changes.")
        .at(U::Gameplay, "Villagers"),
    tog("command_suggestions", Fixes, "Command Suggestions", "on", Live)
        .ext()
        .hint("Typing a command in the chat lists matching commands and arguments, Tab inserts; off is vanilla's plain Tab completion.")
        .at(U::Gameplay, "Controls"),
    tog("modern_stats_screen", QualityOfLife, "Modern Stats Screen", "on", Live)
        .ext()
        .env(&["MC_MODERN_STATS_SCREEN"])
        .hint("The Statistics button opens a modern-style screen with tabs and sortable columns; off is vanilla's.")
        .at(U::Interface, "Screens"),
    tog("stats_per_world", QualityOfLife, "Stats per World", "on", NextWorld)
        .ext()
        .env(&["MC_STATS_PER_WORLD"])
        .hint("Each world and server keeps its own achievements and statistics; off is vanilla's one record per user.")
        .at(U::Gameplay, "Statistics"),
    // (SETTINGS-AUDIT: the two world rules of the server a LAN world runs, single-player rows of the dedicated server's `lod-share-worldgen` and `share-skins`)
    tog("lod_share_worldgen", Multiplayer, "Share World Generation", "on", NextWorld)
        .store()
        .integrated("lod-share-worldgen")
        .hint("Rust clients are sent the seed and generator settings, so they build the distant terrain of unexplored land themselves.")
        .at(U::Gameplay, "Multiplayer"),
    tog("share_skins", Multiplayer, "Share Skins", "on", NextWorld)
        .store()
        .integrated("share-skins")
        .hint("Rust-client players see each other's skins; vanilla clients never do.")
        .at(U::Gameplay, "Multiplayer"),
    // The client's half of skin sharing: the server hands a skin out only while its `share-skins` is on.
    tog("share_skin", Multiplayer, "Share My Skin", "on", NextWorld)
        .ext()
        .hint("Your skin is sent to the server, which hands it to the other Rust players; off sends nothing.")
        .at(U::Gameplay, "Multiplayer"),
    // EXT-SORT: the whole extension is off until this is on (user 2026-10-25); the sort key is a row of Controls
    tog("inv_sort", QualityOfLife, "Inventory Sorting", "off", Live)
        .store()
        .hint("Turns on sorting of the inventory and of chests with the sort key (R, set in Controls); off, nothing changes.")
        .at(U::Interface, "Inventory Sorting"),
    tog("option_hints", QualityOfLife, "Option Hints", "off", Live)
        .store()
        .hint("Shows hover hints on the sorting screens, the container buttons and the vanilla option pages.")
        .at(U::Interface, "Screens"),
    // ---- Quality of Life > Zoom ----
    tog("zoom_key", Zoom, "Zoom Key", "on", Live)
        .env(&["MC_GFX_ZOOM_KEY"])
        .hint("Holding the zoom key (C, set in Controls) zooms in; off disables it.")
        .at(U::Interface, "Camera"),
    slider("zoom_amount", Zoom, "Zoom Amount", 2, 10, 1, "x", "4", Live)
        .env(&["MC_GFX_ZOOM_AMOUNT"])
        .hint("How many times the view is magnified while the zoom key is held; 4x is the plain zoom.")
        .at(U::Interface, "Camera"),
    tog("zoom_easing", Zoom, "Zoom Easing", "off", Live)
        .env(&["MC_GFX_ZOOM_EASING"])
        .hint("The zoom glides in and out instead of jumping.")
        .at(U::Interface, "Camera"),
    slider("zoom_easing_speed", Zoom, "Easing Speed", 1, 10, 1, "", "5", Live)
        .needs("zoom_easing")
        .env(&["MC_GFX_ZOOM_EASING_SPEED"])
        .hint("How fast the glide is; higher is quicker.")
        .at(U::Interface, "Camera"),
    tog("zoom_scroll", Zoom, "Scroll to Zoom", "off", Live)
        .env(&["MC_GFX_ZOOM_SCROLL"])
        .hint("While the zoom key is held the mouse wheel sets the zoom amount instead of the hotbar slot.")
        .at(U::Interface, "Camera"),
    choice("zoom_hide", Zoom, "Zoom Hides", ZOOM_HIDES, "nothing", Live)
        .env(&["MC_GFX_ZOOM_HIDE"])
        .hint("What the HUD leaves out while zoomed: the crosshair, everything else, or both.")
        .at(U::Interface, "Camera"),
    // ---- Quality of Life > Camera (the Zoom page, which takes the orbit camera too: Quality of Life holds twelve controls already) ----
    tog("orbit_cam", Zoom, "Orbit Camera", "on", Live)
        .store()
        .hint("The orbit key (F4, set in Controls) swings the view out to look at yourself from every side; off disables it.")
        .at(U::Interface, "Camera"),
    slider("orbit_min_distance", Zoom, "Orbit Min Dist", 2, 8, 1, "", "4", Live)
        .needs("orbit_cam")
        .store()
        .hint("The closest the orbit camera comes to you, in blocks, when the wheel zooms in.")
        .at(U::Interface, "Camera"),
    slider("orbit_max_distance", Zoom, "Orbit Max Dist", 8, 32, 1, "", "24", Live)
        .needs("orbit_cam")
        .store()
        .hint("The farthest the orbit camera goes from you, in blocks, when the wheel zooms out.")
        .at(U::Interface, "Camera"),
    slider("orbit_fov", Zoom, "Orbit FOV", 50, 100, 1, "%", "100", Live)
        .needs("orbit_cam")
        .store()
        .hint("How much of the normal field of view the orbit camera keeps; less looks flatter, more like an isometric view.")
        .at(U::Interface, "Camera"),
    // ---- Quality of Life > HUD (HUD-FADE; the FPS Counter moved here from Quality of Life, which held 12 controls already) ----
    tog("fps_overlay", Hud, "FPS Counter", "off", Live)
        .env(&["MC_GFX_FPS_OVERLAY"])
        .hint("A small frame-rate counter at the top left.")
        .at(U::Interface, "HUD"),
    tog("hud_opacity_link", Hud, "Link Opacities", "off", Live)
        .env(&["MC_GFX_HUD_OPACITY_LINK"])
        .hint("Moving one of the four opacity sliders below moves the other three to the same value.")
        .at(U::Interface, "HUD"),
    pct("hud_opacity_hotbar", Hud, "Hotbar")
        .env(&["MC_GFX_HUD_OPACITY_HOTBAR"])
        .hint("How solid the hotbar, its items and the held item's name are; 100% is vanilla.")
        .at(U::Interface, "HUD"),
    pct("hud_opacity_status", Hud, "Status Bars")
        .env(&["MC_GFX_HUD_OPACITY_STATUS"])
        .hint("How solid the hearts, food, armour, air, experience bar and its level are; 100% is vanilla.")
        .at(U::Interface, "HUD"),
    pct("hud_opacity_crosshair", Hud, "Crosshair")
        .env(&["MC_GFX_HUD_OPACITY_CROSSHAIR"])
        .hint("How solid the crosshair is; 100% is vanilla.")
        .at(U::Interface, "HUD"),
    pct("hud_opacity_chat", Hud, "Chat")
        .env(&["MC_GFX_HUD_OPACITY_CHAT"])
        .hint("How solid the chat text and its background are, on top of the Chat Opacity option of Options; 100% is vanilla.")
        .at(U::Interface, "HUD"),
    tog("hud_fade", Hud, "Idle Fade", "off", Live)
        .env(&["MC_GFX_HUD_FADE"])
        .hint("The hotbar, the status bars and the crosshair fade out while nothing about them changes and return at once when it does.")
        .at(U::Interface, "HUD"),
    slider("hud_fade_delay", Hud, "Fade Delay", 1, 60, 1, "s", "10", Live)
        .needs("hud_fade")
        .env(&["MC_GFX_HUD_FADE_DELAY"])
        .hint("Seconds a part stays unchanged before it starts to fade out.")
        .at(U::Interface, "HUD"),
    slider("hud_fade_time", Hud, "Fade Time", 1, 10, 1, "s", "2", Live)
        .needs("hud_fade")
        .env(&["MC_GFX_HUD_FADE_TIME"])
        .hint("Seconds the fade takes from fully shown to gone.")
        .at(U::Interface, "HUD"),
    // TAB-PING (the page of Quality of Life is full: 12 rows): the player list's ping in ms beside the bars; the store reads it
    tog("tab_ping_number", Hud, "Ping in Tab List", "on", Live)
        .store()
        .hint("The player list shows each player's ping in ms beside the bars; off shows the bars only.")
        .at(U::Interface, "Screens"),
    // (a Backports feature that is also in the game; client only, so it does not need the launcher-only master switch)
    tog("bp_modern_f3", Hud, "Modern Debug Screen", "on", Live)
        .store()
        .hint("The F3 screen is laid out as in modern Minecraft; off is 1.6.4's debug text.")
        .at(U::Interface, "Screens"),
    // F3 day counter (client only): the modern debug screen's "Day N" counts the days played (time with a player online, skipped nights included) instead of the time of day
    tog("f3_day_counter", Hud, "F3 Day Counter", "on", Live)
        .store()
        .hint("The F3 screen counts the days played (time with a player online, slept nights count); off counts the time of day.")
        .at(U::Interface, "Screens"),
    // HIRES-SHOT: the High-Res Screenshot key (Shift + F2, set in Controls) draws one frame at this many times the window's size. The slider has
    // the notches 1, 1.25, 1.5, 1.75, 2, 2.5, 3 and 4 (the game's row snaps to them; the launcher's generic slider moves in quarters and the game
    // takes the nearest of the eight).
    Setting::new("screenshot_scale", Zoom, "Screenshot Scale", Control::Slider { min: 100, max: 400, step: 25, unit: "%", low: None, high: None, file_div: 100 }, Fixed("2"), Live)
        .store()
        .vk()
        .hint("The High-Res Screenshot key (Shift + F2, set in Controls) saves a picture this many times the window's size.")
        .at(U::Interface, "Camera"),
    // ---- Quality of Life > Light Overlay ----
    tog("light_overlay", LightOverlay, "Light Overlay", "off", Live)
        .env(&["MC_GFX_LIGHT_OVERLAY"])
        .hint("Shows the light level on the blocks a mob could spawn on; the key (F9, set in Controls) flips it.")
        .at(U::Interface, "Light Overlay"),
    choice("light_overlay_mode", LightOverlay, "Style", OVERLAY_MODES, "cross", Live)
        .needs("light_overlay")
        .env(&["MC_GFX_LIGHT_OVERLAY_MODE"])
        .hint("How a mark looks: a cross, a thin carpet, the light level as digits or a small floating box.")
        .at(U::Interface, "Light Overlay"),
    slider("light_overlay_radius", LightOverlay, "Radius", 4, 32, 1, "", "16", Live)
        .needs("light_overlay")
        .env(&["MC_GFX_LIGHT_OVERLAY_RADIUS"])
        .hint("How far round the camera, in blocks, the marks are drawn.")
        .at(U::Interface, "Light Overlay"),
    slider("light_overlay_red", LightOverlay, "Red At Or Below", 0, 7, 1, "", "0", Live)
        .needs("light_overlay")
        .env(&["MC_GFX_LIGHT_OVERLAY_RED"])
        .hint("Marks at or below this light level are red; 0 is the modern spawn rule, 7 is 1.6.4's.")
        .at(U::Interface, "Light Overlay"),
    choice("light_overlay_source", LightOverlay, "Light", OVERLAY_SOURCES, "block", Live)
        .needs("light_overlay")
        .env(&["MC_GFX_LIGHT_OVERLAY_SOURCE"])
        .hint("The level is the block light alone, or the larger of it and the sky light less the time of day's darkness.")
        .at(U::Interface, "Light Overlay"),
    tog("light_overlay_hide_safe", LightOverlay, "Hide Safe", "off", Live)
        .needs("light_overlay")
        .env(&["MC_GFX_LIGHT_OVERLAY_HIDE_SAFE"])
        .hint("Only the red marks are drawn.")
        .at(U::Interface, "Light Overlay"),
    // ---- Quality of Life > Sorting (the rows act only while Inventory Sorting is on: greyed otherwise) ----
    choice("inv_sort_chest", InventorySorting, "Chests", SORT_CHESTS, "groups", Live)
        .needs("inv_sort")
        .store()
        .hint("How a sorted chest is laid out: in rows, in columns, or by group of items.")
        .at(U::Interface, "Inventory Sorting"),
    choice("inv_sort_inventory", InventorySorting, "Inventory", SORT_CHESTS, "groups", Live)
        .needs("inv_sort")
        .store()
        .hint("How the main inventory is laid out after the slot rules.")
        .at(U::Interface, "Inventory Sorting"),
    choice("inv_sort_speed", InventorySorting, "Sort Speed", SORT_SPEEDS, "fast", Live)
        .needs("inv_sort")
        .store()
        .hint("Slow sorts work on servers that limit how fast you may click.")
        .at(U::Interface, "Inventory Sorting"),
    // EXT-SORT-7: both change a vanilla screen or input, so both are off even with sorting on
    tog("inv_sort_buttons", InventorySorting, "Sort Buttons", "off", Live)
        .needs("inv_sort")
        .store()
        .hint("Sort buttons on the chest and inventory screens: left click sorts, Shift stacks or restocks, right click remembers.")
        .at(U::Interface, "Inventory Sorting"),
    tog("inv_sort_middle", InventorySorting, "Middle-Click Sort", "off", Live)
        .needs("inv_sort")
        .store()
        .hint("The middle mouse button sorts what the mouse is over; in creative a stack under it is still copied.")
        .at(U::Interface, "Inventory Sorting"),
    // MOUSETWEAKS (docs/extensions/mousetweaks/PLAN.md): client only, no server row (every gesture is a few ordinary window clicks); all act on gestures vanilla ignores
    tog("mouse_tweaks", InventorySorting, "Mouse Tweaks", "on", Live)
        .store()
        .hint("Inventory gestures vanilla ignores: drag to collect, Shift-drag to move, the wheel moves one item; off is vanilla's.")
        .at(U::Interface, "Mouse Tweaks"),
    tog("mt_collect", InventorySorting, "Drag to Collect", "on", Live)
        .needs("mouse_tweaks")
        .store()
        .hint("Pick a stack up and drag over stacks of the same kind: each that fits joins the one in your hand.")
        .at(U::Interface, "Mouse Tweaks"),
    tog("mt_shift_drag", InventorySorting, "Shift-Drag to Move", "on", Live)
        .needs("mouse_tweaks")
        .store()
        .hint("Shift-click a stack and keep the button down: every stack the mouse passes is shift-clicked too.")
        .at(U::Interface, "Mouse Tweaks"),
    choice("mt_wheel", InventorySorting, "Wheel", MT_WHEELS, "down", Live)
        .needs("mouse_tweaks")
        .store()
        .hint("With an empty hand the wheel over a stack moves one item to the other part of the window or brings one in.")
        .at(U::Interface, "Mouse Tweaks"),
    // (SETTINGS-AUDIT: the dedicated server's `craft-shift-into-grid` now has its row; in single player this row is the switch, live: the client asks for the grid
    // only while it is on, and the single-player server always serves the button)
    tog("craft_shift_into_grid", Controls, "Shift-Click to Grid", "on", Live)
        .ext()
        .integrated("craft-shift-into-grid")
        .hint("Shift-clicking at a crafting table fills the grid first, in your worlds and on servers; off is vanilla's shift-click.")
        .at(U::Gameplay, "Controls"),
    tog("craft_shift_into_inv_grid", Controls, "Shift-Click to 2x2 Grid", "off", Live)
        .ext()
        .needs("craft_shift_into_grid")
        .hint("Shift-clicking an item in the inventory screen puts it in its 2x2 crafting grid first; off is vanilla.")
        .at(U::Gameplay, "Controls"),
    Setting::new("inv_sort_editor", InventorySorting, "Edit Layouts...", Control::Editor("inv_sort"), Fixed(""), Live)
        .absent()
        .hint("Set what each inventory slot should hold, and which slots a deposit leaves alone.")
        .at(U::Interface, "Inventory Sorting"),
    // ---- Gameplay ----
    slider("simulation_distance", Gameplay, "Simulation", 1, 15, 1, "", "7", NextWorld)
        .ext()
        .integrated("simulation-distance")
        .env(&["MC_SIMULATION_DISTANCE"])
        .hint("Single-player: the radius in chunks where crops, fire, ice and leaves tick; vanilla is 7.")
        .at(U::World, "Simulation"),
    slider("server_view_distance", Gameplay, "Server View", 3, 80, 1, "", "20", Live)
        .ext()
        .integrated("view-distance")
        .env(&["MC_INTEGRATED_VIEW"])
        .hint("Single-player: the most chunks around you the world loads, like a server's view distance; farther is drawn from saved chunks.")
        .at(U::World, "Simulation"),
    tog("tick_limit_to_view", Simulation, "Tick Only Held Chunks", "on", NextWorld)
        .ext()
        .integrated("tick-limit-to-view")
        .hint("Ticks, lightning and spawning stay inside the view distance; off ticks the whole Simulation radius (vanilla's 7).")
        .at(U::World, "Simulation"),
    tog("drop_unloaded_ticks", Simulation, "Forget Unloaded Ticks", "on", NextWorld)
        .ext()
        .integrated("drop-unloaded-ticks")
        .hint("A chunk that unloads takes its waiting block updates with it (they come back with it); off keeps them like vanilla, which grows memory while exploring fast.")
        .at(U::World, "Simulation"),
    tog("announce_achievements", Gameplay, "Announce Achievements", "off", NextWorld)
        .ext()
        .integrated("announce-achievements")
        .hint("The chat tells everyone when a player earns an achievement for the first time.")
        .at(U::Gameplay, "Statistics"),
    tog("entity_net_smooth", Multiplayer, "Smooth Mob Movement", "on", NextWorld)
        .ext()
        .integrated("entity-net-smooth")
        .hint("Crowded mobs stop walking through walls and snapping back: the server sends exact positions, in your worlds and on servers.")
        .at(U::Gameplay, "Multiplayer"),
    tog("stats_survival_only", Gameplay, "Stats in Survival Only", "on", NextWorld)
        .ext()
        .integrated("stats-survival-only")
        .hint("Statistics count only in survival and hardcore; creative and adventure pause them.")
        .at(U::Gameplay, "Statistics"),
    tog("enchanting_rework", Gameplay, "Enchanting Rework", "off", NextWorld)
        .ext()
        .integrated("enchanting-rework")
        .hint("Reworks the enchanting table, the anvil and repair costs, with its numbers set in a config file.")
        .at(U::Gameplay, "Enchanting"),
    tog("illumination_enchant", Gameplay, "Illumination Enchant", "on", NextWorld)
        .ext()
        .integrated("illumination-enchant")
        .hint("Helmets can get Illumination (I to III) at the enchanting table: a light cone where you look (Vulkan renderer).")
        .at(U::Gameplay, "Enchanting"),
    tog("mob_difficulty", Gameplay, "Dynamic Mob Difficulty", "off", NextWorld)
        .ext()
        .integrated("mob-difficulty")
        .hint("Hostile mobs grow faster, stronger and smarter with the level of the player they chase.")
        .at(U::Gameplay, "Mobs"),
    // ---- Gameplay > Villagers (VOX, `docs/extensions/villagers/PLAN.md` section 0): the master switch and the parts; the numbers are in villagers.properties ----
    tog("villager_overhaul", Villagers, "Villager Overhaul", "on", NextWorld)
        .ext()
        .integrated("villager-overhaul")
        .hint("Villagers get jobs, needs, levels, a village economy and guards; the numbers are in villagers.properties.")
        .at(U::Gameplay, "Villagers"),
    Setting::new("villager_editor", Villagers, "Customize Villagers...", Control::Editor("villagers"), Fixed(""), Live)
        .absent()
        .needs("villager_overhaul")
        .hint("Turn single parts of the overhaul on or off: needs, economy, guards, clerics, village life and more.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_levels", Villagers, "Needs & Levels", "on", NextWorld)
        .ext()
        .integrated("vox-levels")
        .parent("villager_overhaul")
        .hint("Villagers level up when their home, food, company, freedom and work area are good, and lose levels when not.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_economy", Villagers, "Village Economy", "on", NextWorld)
        .ext()
        .integrated("vox-economy")
        .parent("villager_overhaul")
        .hint("Offers re-roll every two days with a stock; village size and happiness change the prices.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_happiness", Villagers, "Village Happiness", "on", NextWorld)
        .ext()
        .integrated("vox-happiness")
        .parent("villager_overhaul")
        .hint("Each village has a happiness from its needs, safety and leisure, and villagers mourn their dead.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_guards", Villagers, "Guards", "on", NextWorld)
        .ext()
        .integrated("vox-guards")
        .parent("villager_overhaul")
        .hint("The guard profession and the guard post; the smiths of the village arm the guards.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_patrols", Villagers, "Guard Patrols", "on", NextWorld)
        .ext()
        .integrated("vox-patrols")
        .parent("villager_overhaul")
        .needs("vox_guards")
        .hint("Guards form ranked patrol groups that march out at dusk and keep monsters away from the walls.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_cleric_magic", Villagers, "Cleric Magic", "on", NextWorld)
        .ext()
        .integrated("vox-cleric-magic")
        .parent("villager_overhaul")
        .hint("Clerics splash potions to defend the village by day; high-level clerics support a patrol at night.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_cleric_summon", Villagers, "Cleric Summons", "on", NextWorld)
        .ext()
        .integrated("vox-cleric-summon")
        .parent("villager_overhaul")
        .hint("In a village fight, a master cleric conjures two or three spectral minions that fight the monsters for half a minute.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_village_life", Villagers, "Village Life", "on", NextWorld)
        .ext()
        .integrated("vox-village-life")
        .parent("villager_overhaul")
        .hint("Funerals, feasts, village tiers, a food chest at the bell, animal pens, moving house and clothing.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_hostile", Villagers, "Hostile Villages", "on", NextWorld)
        .ext()
        .integrated("vox-hostile-villages")
        .parent("villager_overhaul")
        .hint("About one new village in forty is held by bandits; kill their guards to conquer it and open its vault.")
        .at(U::Gameplay, "Villagers"),
    tog("vox_village_work", Villagers, "Village Work", "on", NextWorld)
        .ext()
        .integrated("vox-village-work")
        .parent("villager_overhaul")
        .hint("Villagers meet on open ground, hand out food, keep workstation stores, deliver goods and farm like 1.14.")
        .at(U::Gameplay, "Villagers"),
    // ---- Gameplay > World Rules (the Gameplay page keeps room; the rows stay in this order, which is the page's) ----
    tog("breakable_bedrock", WorldRules, "Breakable Bedrock", "on", NextWorld)
        .ext()
        .integrated("breakable-bedrock")
        .hint("TNT and TNT minecarts break bedrock, ten blasts next to a block and fewer at once.")
        .at(U::World, "Rules"),
    tog("fix_traveller_position", WorldRules, "Traveller Position Fix", "on", NextWorld)
        .ext()
        .integrated("fix-traveller-position")
        .hint("Watchers see a player who came through a portal at its real place; vanilla shows it misplaced for about 40 s.")
        .at(U::World, "Rules"),
    tog("dry_nether_end", WorldRules, "Dry Nether and End", "on", NextWorld)
        .ext()
        .integrated("dry-nether-end")
        .hint("The Nether and the End stay dry when the world starts while it rains; vanilla keeps them raining until the server stops.")
        .at(U::World, "Rules"),
    tog("announce_sleep", WorldRules, "Sleep Announcements", "on", NextWorld)
        .ext()
        .integrated("announce-sleep")
        .hint("Adds the announceSleep game rule: chat says who got into a bed and how many sleep; off is vanilla.")
        .at(U::World, "Rules"),
    tog("spectator_mode", WorldRules, "Spectator Mode", "on", NextWorld)
        .ext()
        .integrated("spectator-mode")
        .hint("Adds game mode 3, Spectator (/gamemode spectator): fly through blocks unseen, touching nothing.")
        .at(U::World, "Rules"),
    // RAGDOLL V2 (docs/extensions/ragdoll/PLAN.md section 9): the server simulates the collapse of the ragdoll key (Rapier) and streams the body
    tog("ragdoll_physics", Ragdolls, "Ragdoll Physics", "on", NextWorld)
        .ext()
        .integrated("ragdoll-physics")
        .hint("The ragdoll key drops you into a real physics ragdoll that every player sees; off keeps the simple local collapse.")
        .at(U::World, "Rules"),
    // RAGDOLL V2 easter egg (user 2026-11-23): a mob a player kills dies as a physics ragdoll, 1 in N (0 = never)
    slider("ragdoll_mob_death_odds", Ragdolls, "Mob Ragdoll Odds", 0, 10000, 1, "", "10000", NextWorld)
        .ext()
        .integrated("ragdoll-mob-death-odds")
        .hint("A mob you kill dies as a physics ragdoll once in this many kills; 0 never.")
        .at(U::Gameplay, "Mobs"),
    tog("server_hardening", WorldRules, "Server Hardening", "on", NextWorld)
        .ext()
        .integrated("server-hardening")
        .hint("Refuses far move jumps, block uses far away or in unloaded chunks, and books over 50 pages; off is vanilla 1.6.4.")
        .at(U::World, "Rules"),
    tog("modern_commands", WorldRules, "Modern Commands", "on", NextWorld)
        .ext()
        .integrated("modern-commands")
        .hint("Adds /locate, /setblock, /fill, /clone, /summon of any mob, and names instead of ids in /give, /effect and /enchant.")
        .at(U::World, "Rules"),
    tog("modern_trapdoors", WorldRules, "Modern Trapdoors", "on", NextWorld)
        .ext()
        .integrated("modern-trapdoors")
        .hint("Trapdoors place on floors and ceilings and need no supporting block, as in modern Minecraft.")
        .at(U::World, "Rules"),
    tog("world_gen", Structures, "World Generation", "off", NextWorld)
        .ext()
        .integrated("worldgen")
        .hint("New worlds keep their own world generation settings in a worldgen folder; Create World offers presets.")
        .at(U::World, "World Generation"),
    tog("content_packs", Structures, "Content Packs", "on", NextWorld)
        .ext()
        .integrated("content-packs")
        .hint("Worlds load the packs in their content folder and servers send them to joining players.")
        .at(U::World, "Rules"),
    tog("world_newer_warning", WorldRules, "Newer World Warning", "on", NextWorld)
        .ext()
        .integrated("world-newer-warning")
        .hint("Saves stamp the world with this build; opening one a newer build saved asks first, and nothing is backed up.")
        .at(U::World, "Rules"),
    tog("ca_enabled", WorldRules, "Custom Art", "on", NextWorld)
        .ext()
        .integrated("ca-enabled")
        .hint("Adds the Easel and Disc Lathe blocks (recipes, creative entries); off hides them, placed ones keep working.")
        .at(U::World, "Rules"),
    // (user 2026-11-25: hidden from every screen until SN-3 builds its view; the key and the server's `sonar-block` stay)
    tog("sonar_block", WorldRules, "Sonar Block", "off", NextWorld)
        .ext()
        .integrated("sonar-block")
        .shown(Shown::FileOnly)
        .hint("Adds the craftable Sonar block (its view of dark cave pockets is not built yet); off hides the recipe.")
        .at(U::World, "Rules"),
    slider("snow_golem_damage", Gameplay, "Snow Golem Damage", 0, 20, 1, "", "1", NextWorld)
        .ext()
        .integrated("snow-golem-damage")
        .hint("Damage a snow golem's snowball does to a mob it hits (1 is half a heart); 0 is vanilla, and a blaze takes at least 3.")
        .at(U::Gameplay, "Mobs"),
    // ---- Gameplay > Mobs, Mob Caps (SP-SERVER-ROWS: the single-player server reads these; the dedicated server has the same keys in server.properties) ----
    tog("enderman_griefing", MobRules, "Enderman Griefing", "on", NextWorld)
        .ext()
        .integrated("enderman-griefing")
        .hint("Endermen pick up and put down blocks, and off stops it as the mobGriefing rule does (on is vanilla).")
        .at(U::Gameplay, "Mobs"),
    slider("monster_spawn_max_light", MobRules, "Monster Spawn Light", 0, 15, 1, "", "7", NextWorld)
        .ext()
        .integrated("monster-spawn-max-light")
        .hint("Hostile mobs spawn only where torch and lava light is at most this (the night sky does not count), and 7 is vanilla.")
        .at(U::Gameplay, "Mobs"),
    tog("deep_hunt", MobRules, "Deep Hunt", "on", NextWorld)
        .ext()
        .integrated("deep-hunt")
        .hint("Hostile mobs in the Deep hunt players there from 32 blocks, through walls and light, and never sleep; off is vanilla.")
        .at(U::Gameplay, "Mobs"),
    tog("deep_no_portals", MobRules, "No Deep Portals", "on", NextWorld)
        .ext()
        .integrated("deep-no-portals")
        .hint("No Nether portal can be lit below y 0, and the Nether never leads to one there; portals already down there keep working.")
        .at(U::Gameplay, "Mobs"),
    tog("dormant_mobs", MobRules, "Dormant Mobs", "on", NextWorld)
        .ext()
        .integrated("dormant-mobs")
        .hint("Crammed zombies and creepers that cannot reach their target skip their goal work until something changes; off is vanilla.")
        .at(U::World, "Simulation"),
    tog("crowd_push_cap", MobRules, "Crowd Push Cap", "on", NextWorld)
        .ext()
        .integrated("crowd-push-cap")
        .hint("Mobs crammed in a crowd push their neighbours every second or fourth tick, harder; off is vanilla.")
        .at(U::World, "Simulation"),
    slider("mob_cap_monsters", MobCaps, "Monster Cap", 0, 1000, 1, "", "70", NextWorld)
        .ext()
        .integrated("mob-cap-monsters")
        .hint("Hostile mobs per player area before natural spawning stops; 70 is vanilla.")
        .at(U::World, "Simulation"),
    tog("mob_cap_split_monsters", MobCaps, "Split Monster Cap", "off", NextWorld)
        .ext()
        .integrated("mob-cap-split-monsters")
        .hint("Gives hostile mobs under the open sky and under blocks separate caps; off is vanilla's single cap.")
        .at(U::World, "Simulation"),
    slider("mob_cap_monsters_surface", MobCaps, "Surface Cap", 0, 1000, 1, "", "70", NextWorld)
        .needs("mob_cap_split_monsters")
        .ext()
        .integrated("mob-cap-monsters-surface")
        .hint("With the split on, the cap of hostile mobs that can see the sky (low keeps surface farms fast).")
        .at(U::World, "Simulation"),
    slider("mob_cap_monsters_underground", MobCaps, "Underground Cap", 0, 1000, 1, "", "70", NextWorld)
        .needs("mob_cap_split_monsters")
        .ext()
        .integrated("mob-cap-monsters-underground")
        .hint("With the split on, the cap of hostile mobs under blocks (high makes caves more dangerous).")
        .at(U::World, "Simulation"),
    slider("mob_cap_animals", MobCaps, "Animal Cap", 0, 1000, 1, "", "10", NextWorld)
        .ext()
        .integrated("mob-cap-animals")
        .hint("Passive animals per player area before natural spawning stops; 10 is vanilla.")
        .at(U::World, "Simulation"),
    slider("mob_cap_ambient", MobCaps, "Ambient Cap", 0, 1000, 1, "", "15", NextWorld)
        .ext()
        .integrated("mob-cap-ambient")
        .hint("Ambient mobs (bats) per player area before natural spawning stops; 15 is vanilla.")
        .at(U::World, "Simulation"),
    slider("mob_cap_water", MobCaps, "Water Mob Cap", 0, 1000, 1, "", "5", NextWorld)
        .ext()
        .integrated("mob-cap-water")
        .hint("Water creatures (squid) per player area before natural spawning stops; 5 is vanilla.")
        .at(U::World, "Simulation"),
    tog("deep_mob_cap", MobCaps, "Deep Mob Cap", "on", NextWorld)
        .ext()
        .integrated("deep-mob-cap")
        .hint("In a world with a Deep, mobs spawn there only near players in it, above only near players above; each has its own cap.")
        .at(U::World, "Simulation"),
    slider("mob_cap_deep_monsters", MobCaps, "Deep Monster Cap", 0, 1000, 1, "", "70", NextWorld)
        .needs("deep_mob_cap")
        .ext()
        .integrated("mob-cap-deep-monsters")
        .hint("Hostile mobs in the Deep per player area before natural spawning there stops; with Deep Mob Cap on.")
        .at(U::World, "Simulation"),
    slider("mob_cap_deep_animals", MobCaps, "Deep Animal Cap", 0, 1000, 1, "", "10", NextWorld)
        .needs("deep_mob_cap")
        .ext()
        .integrated("mob-cap-deep-animals")
        .hint("Passive animals in the Deep per player area before natural spawning there stops; with Deep Mob Cap on.")
        .at(U::World, "Simulation"),
    slider("mob_cap_deep_ambient", MobCaps, "Deep Ambient Cap", 0, 1000, 1, "", "15", NextWorld)
        .needs("deep_mob_cap")
        .ext()
        .integrated("mob-cap-deep-ambient")
        .hint("Ambient mobs (bats) in the Deep per player area before natural spawning there stops; with Deep Mob Cap on.")
        .at(U::World, "Simulation"),
    slider("mob_cap_deep_water", MobCaps, "Deep Water Cap", 0, 1000, 1, "", "5", NextWorld)
        .needs("deep_mob_cap")
        .ext()
        .integrated("mob-cap-deep-water")
        .hint("Water creatures in the Deep per player area before natural spawning there stops; with Deep Mob Cap on.")
        .at(U::World, "Simulation"),
    tog("server_relight", Simulation, "Server Relight", "on", NextWorld)
        .ext()
        .integrated("server-relight")
        .hint("The server repairs the stale light vanilla leaves (dark patches) and resends it to clients; off is vanilla.")
        .at(U::World, "Simulation"),
    tog("network_io_threads", Simulation, "Network I/O Threads", "on", NextWorld)
        .ext()
        .integrated("network-io-threads")
        .hint("Connections run on their own threads, shortening the worst tick; read at server start or Open to LAN; off is vanilla.")
        .at(U::World, "Simulation"),
    // (a single-player row too since the review of batch 3b; SETTINGS-AUDIT: on the Sorting page, the craft shift rows moved to Controls)
    tog("sort_assist", InventorySorting, "Sort Assist", "on", NextWorld)
        .ext()
        .integrated("sort-assist")
        .hint("Rust clients with Inventory Sorting can sort a chest or inventory in one step; off, they sort by clicks.")
        .at(U::Interface, "Inventory Sorting"),
    tog("enchanting_hints", Gameplay, "Enchanting Hints", "off", Live)
        .ext()
        .env(&["MC_ENCHANTING_HINTS"])
        .hint("With the rework on, the table and the anvil spell out what it changes.")
        .at(U::Gameplay, "Enchanting"),
    // ---- Backports (launcher only; every feature is its own switch, all on by default; the master switch turns them all off) ----
    tog("backports", Backports, "Backports", "on", NextWorld)
        .store()
        .integrated("bp-master")
        .shown(Shown::Launcher)
        .hint("Modern Minecraft features in 1.6.4; off turns every backport below off, on lets each switch decide.")
        .at(U::Backports, "Backports"),
    // ---- Backports > Fixes ----
    bp("bp_ghast_aim", BackportFixes, "Ghast Aim Fix", "Ghast fireballs fly at the middle of the target instead of half a block above it.")
        .integrated("bp-ghast-aim")
        .at(U::Backports, "Fixes"),
    bp("bp_mushroom_silk", BackportFixes, "Silk Mushrooms", "Silk touch on a giant mushroom block gives a cap or stem block that places with its skin on every side.")
        .integrated("bp-mushroom-silk")
        .at(U::Backports, "Fixes"),
    bp("bp_ender_chest_sound", BackportFixes, "Ender Chest Sounds", "Ender chests have their own opening and closing sounds.")
        .integrated("bp-ender-chest-sound")
        .at(U::Backports, "Fixes"),
    bp("bp_witch_sounds", BackportFixes, "Witch Sounds", "Witches make their idle, hurt and death sounds; 1.6.4 has no sound files for them.")
        .apply(Live)
        .at(U::Backports, "Fixes"),
    bp("bp_jukebox_automation", BackportBuilding, "Jukebox Automation", "A playing jukebox gives redstone power, and hoppers and droppers load and unload it.")
        .integrated("bp-jukebox-automation")
        .at(U::Backports, "Building"),
    bp("bp_hopper_bowl", BackportBuilding, "Hopper Bowl", "A hopper is a bowl, not a full block: drops over it stay in it and are taken instead of being pushed out.")
        .integrated("bp-hopper-bowl")
        .at(U::Backports, "Building"),
    // (client only: every jukebox gets its own sound stream)
    bp("bp_jukebox_multi", BackportBuilding, "Several Jukeboxes", "Several jukeboxes can play at once, each from its own place, instead of the newest stopping the others.")
        .apply(Live)
        .at(U::Backports, "Building"),
    bp("bp_witch_spawn", BackportFixes, "Witch Spawns", "Witches spawn in the overworld as an uncommon hostile mob, as in modern Minecraft.")
        .integrated("bp-witch-spawn")
        .at(U::Backports, "Fixes"),
    bp("bp_hoe_speed", BackportFixes, "Hoe Speeds", "Hoes mine leaves, hay and sponges fast, by tier, and wear out doing it.")
        .integrated("bp-hoe-speed")
        .at(U::Backports, "Fixes"),
    bp("bp_axe_ladder", BackportFixes, "Axe on Ladders", "Axes break ladders at their tool speed.")
        .integrated("bp-axe-ladder")
        .at(U::Backports, "Fixes"),
    bp("bp_bed_wood", BackportFixes, "Wood Beds", "Beds make the wood sound, and an axe breaks them at its tool speed, as in modern Minecraft.")
        .integrated("bp-bed-wood")
        .at(U::Backports, "Fixes"),
    bp("bp_pet_death", BackportFixes, "Pet Death Messages", "A named tamed wolf, cat or horse that dies tells its owner how, as a player's death does.")
        .integrated("bp-pet-death")
        .at(U::Backports, "Fixes"),
    bp("bp_dupe_guards", BackportFixes, "Dupe Fixes", "Closes item duplications of 1.6.4, such as emptying a chest minecart twice through a portal.")
        .integrated("bp-dupe-guards")
        .at(U::Backports, "Fixes"),
    // ---- Backports > Building ----
    bp("bp_floor_buttons", BackportBuilding, "Floor Buttons", "Buttons can be placed on the top and underside of blocks.")
        .integrated("bp-floor-buttons")
        .at(U::Backports, "Building"),
    bp("bp_post_mounts", BackportBuilding, "Buttons on Posts", "Floor buttons and levers can sit on top of fences, cobblestone walls and standing signs.")
        .integrated("bp-post-mounts")
        .at(U::Backports, "Building"),
    bp("bp_pane_post", BackportBuilding, "Pane Posts", "A glass pane or iron bar with nothing beside it is a thin post instead of a full cross.")
        .integrated("bp-pane-post")
        .at(U::Backports, "Building"),
    bp("bp_cart_stacking", BackportBuilding, "Minecart Stacking", "Clicking a minecart on a rail with a minecart in hand places a second one on that rail.")
        .integrated("bp-cart-stacking")
        .at(U::Backports, "Building"),
    bp("bp_egg_spawner", BackportBuilding, "Spawner Eggs", "A spawn egg used on a monster spawner changes the mob it spawns and is used up.")
        .integrated("bp-egg-spawner")
        .at(U::Backports, "Building"),
    bp("bp_dye_wool", BackportBuilding, "Re-dye Wool", "Crafting any coloured wool or carpet with a dye gives it that colour.")
        .integrated("bp-dye-wool")
        .at(U::Backports, "Building"),
    bp("bp_pick_nbt", BackportBuilding, "Pick Block Data", "Ctrl and pick block in creative keeps a block's contents and settings in the item.")
        .integrated("bp-pick-nbt")
        .at(U::Backports, "Building"),
    bp("bp_sponge", BackportBuilding, "Modern Sponges", "Sponges soak up water around them and turn wet; a furnace or the Nether dries them.")
        .integrated("bp-sponge")
        .at(U::Backports, "Building"),
    bp("bp_dust_dots", BackportBuilding, "Redstone Dust Dots", "Right-click a lone redstone dust to switch it between a dot, which powers only down, and a cross.")
        .integrated("bp-dust-dots")
        .at(U::Backports, "Building"),
    // ---- Backports > Gameplay ----
    bp("bp_more_stats", BackportGameplay, "More Statistics", "Counts items picked up and dropped, mobs killed, and the modern general statistics.")
        .integrated("bp-more-stats")
        .at(U::Backports, "Gameplay"),
    bp("bp_tempt", BackportGameplay, "Animals Follow Food", "Animals follow a wider range of foods, as in modern Minecraft.")
        .integrated("bp-tempt")
        .at(U::Backports, "Gameplay"),
    bp("bp_arrow_momentum", BackportGameplay, "Arrow Momentum", "An arrow keeps the shooter's own movement, so shooting while running hits harder.")
        .integrated("bp-arrow-momentum")
        .at(U::Backports, "Gameplay"),
    bp("bp_rod_pull", BackportGameplay, "Rod Pulls Players", "Reeling in a fishing rod pulls a hooked player towards you as well as animals.")
        .integrated("bp-rod-pull")
        .at(U::Backports, "Gameplay"),
    bp("bp_explosion_drops", BackportGameplay, "Explosions Drop All", "TNT, TNT minecarts and creepers drop every block they destroy.")
        .integrated("bp-explosion-drops")
        .at(U::Backports, "Gameplay"),
    bp("bp_fishing", BackportGameplay, "Modern Fishing", "Fishing works as in modern Minecraft: bite times, junk, treasure and experience.")
        .integrated("bp-fishing")
        .at(U::Backports, "Gameplay"),
    bp("bp_fishing_enchants", BackportGameplay, "Fishing Enchants", "Fishing rods can have Luck of the Sea and Lure.")
        .integrated("bp-fishing-enchants")
        .at(U::Backports, "Gameplay"),
    bp("bp_leads", BackportGameplay, "Modern Leads", "Leads stretch, break and cut as in modern Minecraft, and can hold a boat.")
        .integrated("bp-leads")
        .at(U::Backports, "Gameplay"),
    bp("bp_boats", BackportGameplay, "Modern Boats", "Boats steer with A/D and go with W/S, move smoothly and do not break on a bump; one rider, player or animal.")
        .integrated("bp-boats")
        .at(U::Backports, "Gameplay"),
    bp("bp_baby_zombies", BackportGameplay, "Baby Zombie Drops", "Baby zombies, zombie pigmen and zombie villagers drop their loot, what they picked up, and experience, as adults do.")
        .integrated("bp-baby-zombies")
        .at(U::Backports, "Gameplay"),
    bp("bp_air_refill", BackportGameplay, "Gradual Air Refill", "Out of the water the air bubbles refill one by one, 4 a tick, as in modern Minecraft, not all at once.")
        .integrated("bp-air-refill")
        .at(U::Backports, "Gameplay"),
    bp("bp_dispenser_jukebox", BackportGameplay, "Dispenser Jukebox", "A dispenser facing an empty jukebox puts a music disc into it, and it plays.")
        .integrated("bp-dispenser-jukebox")
        .at(U::Backports, "Gameplay"),
    // ---- Backports > New Blocks ----
    bp("bp_inverted_detector", NewBlocks, "Inverted Detectors", "Right-clicking a daylight detector inverts it: it is strongest at night.")
        .integrated("bp-inverted-detector")
        .at(U::Backports, "New Blocks"),
    bp("bp_stained_glass", NewBlocks, "Stained Glass", "Stained glass and panes in 16 colours with the old textures: 8 glass round a dye make 8 pieces.")
        .integrated("bp-stained-glass")
        .at(U::Backports, "New Blocks"),
    // (client only like the witch sounds: the beam is drawn by the client from the blocks it has)
    bp("bp_beacon_tint", NewBlocks, "Beacon Beam Tint", "Stained glass and panes in a beacon's column tint the beam above them, each glass mixing its colour with the beam's.")
        .apply(Live)
        .at(U::Backports, "New Blocks"),
    // (client only: the beam is drawn by the client; 1024 blocks above the beacon, vanilla's 256 with it off)
    bp("bp_beacon_tall_beam", NewBlocks, "Tall Beacon Beam", "A beacon's beam reaches 1024 blocks up instead of 256.")
        .apply(Live)
        .at(U::Backports, "New Blocks"),
    bp("bp_wither_rose", NewBlocks, "Wither Roses", "Mobs killed by a wither leave a wither rose, which poisons with wither on touch.")
        .integrated("bp-wither-rose")
        .at(U::Backports, "New Blocks"),
    bp("bp_observer", NewBlocks, "Observers", "Observers send a short redstone pulse when the block they face changes.")
        .integrated("bp-observer")
        .at(U::Backports, "New Blocks"),
    bp("bp_stonecutter", NewBlocks, "Stonecutter", "A stonecutter block cuts stone blocks into stairs, slabs and walls with one click.")
        .integrated("bp-stonecutter")
        .at(U::Backports, "New Blocks"),
    bp("bp_vox_blocks", NewBlocks, "Villager Workstations", "Craftable villager workstations (kiln, barrel, ledger and more) with your own textures, also on the Easel and Disc Lathe.")
        .integrated("bp-vox-blocks")
        .at(U::Backports, "New Blocks"),
    bp("bp_packed_ice", NewBlocks, "Packed Ice", "Packed ice: a solid, very slippery ice block that never melts and drops only with Silk Touch.")
        .integrated("bp-packed-ice")
        .at(U::Backports, "New Blocks"),
    bp("bp_coarse_dirt", NewBlocks, "Coarse Dirt", "Coarse dirt: grass never spreads onto it and a hoe turns it into dirt; 2 dirt and 2 gravel make 4.")
        .integrated("bp-coarse-dirt")
        .at(U::Backports, "New Blocks"),
    // ---- Advanced ----
    choice("terrain_path", Advanced, "Terrain", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_TERRAIN_PATH"])
        .hint("Native is the Vulkan renderer's own terrain pass; Emulated goes through the GL emulator, for comparison.")
        .at(U::PerfAdvanced, "Render Paths"),
    choice("particle_path", Advanced, "Particles", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_PARTICLE_PATH"])
        .hint("Native draws particles as instanced billboards; Emulated goes through the GL emulator.")
        .at(U::PerfAdvanced, "Render Paths"),
    choice("entity_path", Advanced, "Entities", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_ENTITY_PATH"])
        .hint("Native draws model parts as instances of device meshes; Emulated uses one display list per part.")
        .at(U::PerfAdvanced, "Render Paths"),
    choice("gui_path", Advanced, "GUI and Text", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_GUI_PATH"])
        .hint("Native hands glyphs and GUI batches to the Vulkan renderer whole; Emulated sends every GL call.")
        .at(U::PerfAdvanced, "Render Paths"),
    choice("sky_path", Advanced, "Sky Path", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_SKY_PATH"])
        .hint("Native draws the sky's display lists as a few draws; Emulated draws one per tile.")
        .at(U::PerfAdvanced, "Render Paths"),
    choice("item_path", Advanced, "Items", PATHS, "native", Live)
        .vk()
        .env(&["MC_GFX_ITEM_PATH"])
        .hint("Native draws dropped, held and framed items as instances of meshes made once; Emulated batches them.")
        .at(U::PerfAdvanced, "Render Paths"),
    // SRV-UPDATE: the server's half is `serve-client-updates` (Server section below)
    tog("update_from_servers", Multiplayer, "Update From Servers", "on", Live)
        .store()
        .hint("A server on a newer version says so in the chat when you join, and the launcher offers the update; off says nothing.")
        .at(U::Gameplay, "Multiplayer"),
    tog("update_auto", Multiplayer, "Update Automatically", "off", Live)
        .store()
        .hint("After you join a server on a newer version, the update downloads in the background and installs at the next start.")
        .at(U::Gameplay, "Multiplayer"),
    tog("client_relight", Advanced, "Client Relight", "off", Live)
        .env(&["MC_GFX_CLIENT_RELIGHT"])
        .hint("The client repairs stale light itself on servers that do not (the server's server-relight does it better).")
        .at(U::Performance, "Diagnostics"),
    tog("relaunch_after_gpu_reset", Advanced, "Relaunch on GPU Reset", "on", Live)
        .store()
        .vk()
        .hint("After a graphics driver reset the game saves and restarts in the same world; 3 resets in 10 minutes use OpenGL.")
        .at(U::Performance, "Diagnostics"),
    // ---- Advanced > Flight Recorder ----
    tog("flight_recorder", FlightRecorder, "Flight Recorder", "on", Live)
        .ext()
        .env(&["MC_FLIGHT_RECORDER"])
        .hint("Keeps the last seconds of the game in memory; F3 plus the capture key, or a crash, writes them to a file.")
        .at(U::Performance, "Diagnostics").cost(C::LowCost),
    slider("flight_seconds", FlightRecorder, "Seconds Kept", 5, 120, 5, " s", "30", Live)
        .ext()
        .needs("flight_recorder")
        .env(&["MC_FLIGHT_SECONDS"])
        .hint("How much history a capture holds; the memory grows with it.")
        .at(U::Performance, "Diagnostics").cost(C::LowCost),
    choice("flight_key", FlightRecorder, "Capture Key", FLIGHT_KEYS, "R", Live)
        .ext()
        .needs("flight_recorder")
        .env(&["MC_FLIGHT_KEY"])
        .hint("The letter pressed with F3 to save a capture; the letters 1.6.4 already uses with F3 are not offered.")
        .at(U::Performance, "Diagnostics"),
    // ---- Server (dedicated server.properties only; the integrated ones are above with `Side::Integrated`) ----
    slider("pause-when-empty-seconds", Server, "Pause When Empty", 0, 3600, 30, " s", "300", Restart)
        .dedicated()
        .hint("After this many seconds with no player the server saves and stops ticking until the next join; 0 is off.")
        .at(U::Server, "Server"),
    slider("max-lod-render-distance", Server, "Max LOD Distance", 0, 80, 1, "", "0", Restart)
        .dedicated()
        .hint("Past view-distance, up to this many chunks, clients are sent saved chunks that are never ticked; 0 is off.")
        .at(U::Server, "Server"),
    slider("far-upload-limit", Server, "Far Upload Limit", 0, 1000, 1, " Mbit/s", "8", Restart)
        .dedicated()
        .hint("The most distant saved-chunk data all players together are sent each second (Max LOD Distance); 0 is no limit.")
        .at(U::Server, "Server"),
    tog("lod-server-cache", Server, "LOD Server Cache", "false", Restart)
        .dedicated()
        .hint("With Max LOD Distance above 0 the server keeps a distant-terrain store and sends it to Rust clients that ask.")
        .at(U::Server, "Server"),
    slider("max-connections-per-ip", Server, "Connections per IP", 0, 10000, 1, "", "32", Restart)
        .dedicated()
        .hint("The most connections one address may have open at once, 0 for no limit; loopback is never limited.")
        .at(U::Server, "Server"),
    slider("login-timeout", Server, "Login Timeout", 0, 3600, 5, " s", "60", Restart)
        .dedicated()
        .hint("A connection that has not finished logging in after this many seconds is dropped; 0 is no limit.")
        .at(U::Server, "Server"),
    slider("max-pending-logins", Server, "Pending Logins", 0, 100000, 16, "", "256", Restart)
        .dedicated()
        .hint("Most connections the server holds that have not finished logging in (list pings count); 0 is no limit, loopback is exempt.")
        .at(U::Server, "Server"),
    slider("max-pending-per-ip", Server, "Pending per IP", 0, 100, 1, "", "16", Restart)
        .dedicated()
        .hint("Most unfinished logins one address may hold, an IPv6 address counting by its /64 (all of one machine); 0 is no limit.")
        .at(U::Server, "Server"),
    tog("server-log-times", Server, "Log Time Stamps", "true", Restart)
        .dedicated()
        .hint("Console and server.log lines start with the date and time, like vanilla's server.log; off writes no file.")
        .at(U::Server, "Server"),
    tog("refuse-newer-world", Server, "Refuse Newer World", "false", Restart)
        .dedicated()
        .hint("The server stops at the start instead of only warning when the world was saved by a newer build; needs the warning on.")
        .at(U::Server, "Server"),
    // ---- Client Updates (dedicated server.properties only) ----
    tog("serve-client-updates", ClientUpdates, "Serve Client Updates", "true", Restart)
        .dedicated()
        .hint("Rust clients too old for this server can download the signed update in the updates folder before joining.")
        .at(U::Server, "Client Updates"),
    // ---- Voice Chat (dedicated server.properties only; the client's rows are above) ----
    tog("voice-enabled", VoiceServer, "Voice Chat", "false", Restart)
        .dedicated()
        .hint("Proximity voice chat for Rust clients (UDP beside the game port, TCP as the fallback); a new profile starts with it on.")
        .at(U::Server, "Voice Chat"),
    slider("voice-port", VoiceServer, "Voice Port", 0, 65535, 1, "", "0", Restart)
        .dedicated()
        .hint("The UDP port of voice (0 is the game port's number); forward it on the router as well as the TCP game port.")
        .at(U::Server, "Voice Chat"),
    slider("voice_range", VoiceLan, "Talk Range", 8, 64, 1, " blocks", "48", NextWorld)
        .store()
        .integrated("voice-range")
        .hint("How far a normal voice carries; the volume falls to a fifth at this distance.")
        .at(U::Gameplay, "Voice Chat"),
    slider("voice_shout_range", VoiceLan, "Shout Range", 96, 128, 1, " blocks", "112", NextWorld)
        .store()
        .integrated("voice-shout-range")
        .hint("Past the talk range a voice can still be heard, faint, muffled and echoing, out to this distance.")
        .at(U::Gameplay, "Voice Chat"),
    slider("voice_max_bitrate", VoiceLan, "Max Bitrate", 8, 128, 8, " kbit/s", "48", NextWorld)
        .store()
        .integrated("voice-max-bitrate")
        .hint("The most a client may encode its voice at; it is also the bandwidth ceiling per talking player.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_groups", VoiceLan, "Groups", "on", NextWorld)
        .store()
        .integrated("voice-groups")
        .hint("Players can make and join voice groups (optional password); members hear each other at any distance.")
        .at(U::Gameplay, "Voice Chat"),
    tog("voice_group_cross_dimension", VoiceLan, "Cross-Dim Groups", "off", NextWorld)
        .store()
        .integrated("voice-group-cross-dimension")
        .hint("Members of a group hear each other even when one is in the Nether or the End.")
        .at(U::Gameplay, "Voice Chat"),
    // ---- Custom Art (dedicated server.properties only; `ca_enabled` above is the switch; the rows are single-player rows too) ----
    choice("ca_uploads", CustomArtServer, "Who Can Upload", CA_UPLOADS, "everyone", NextWorld)
        .store()
        .integrated("ca-uploads")
        .hint("Who may upload paintings and discs to the world's art store; everyone can see and hear what is stored.")
        .at(U::World, "Custom Art"),
    // ART-MANAGE M1: the per-player limits replace `ca-quota-mb` (an old explicit value is still read: it feeds both MB keys). Players with an entry in the world's
    // `custom_art/players.json` (the `art limit` / `art ban` commands) override them. Single player has the same rows (SETTINGS-AUDIT) with everyone an operator.
    slider("ca_max_paintings", CustomArtServer, "Paintings per Player", 10, 1000, 10, "", "100", NextWorld)
        .store()
        .integrated("ca-max-paintings")
        .hint("How many custom paintings one player may keep stored in the world; a file two players uploaded counts for both.")
        .at(U::World, "Custom Art"),
    slider("ca_paintings_mb", CustomArtServer, "Painting Space", 8, 1024, 8, " MB", "32", NextWorld)
        .store()
        .integrated("ca-paintings-mb")
        .hint("How much space the custom paintings of one player may take in the world.")
        .at(U::World, "Custom Art"),
    slider("ca_max_discs", CustomArtServer, "Discs per Player", 1, 100, 1, "", "20", NextWorld)
        .store()
        .integrated("ca-max-discs")
        .hint("How many custom discs one player may keep stored in the world.")
        .at(U::World, "Custom Art"),
    slider("ca_discs_mb", CustomArtServer, "Disc Space", 8, 2048, 8, " MB", "128", NextWorld)
        .store()
        .integrated("ca-discs-mb")
        .hint("How much space the custom discs of one player may take in the world.")
        .at(U::World, "Custom Art"),
    slider("ca_total_mb", CustomArtServer, "Art Store Cap", 256, 102400, 256, " MB", "2048", NextWorld)
        .store()
        .integrated("ca-total-mb")
        .hint("The most art the whole world may store, every file counted once; applies to operators too.")
        .at(U::World, "Custom Art"),
    tog("ca_ops_unlimited", CustomArtServer, "Operators Unlimited", "on", NextWorld)
        .store()
        .integrated("ca-ops-unlimited")
        .hint("Operators have no per-player art limit (the store cap still applies).")
        .at(U::World, "Custom Art"),
    slider("ca_trash_days", CustomArtServer, "Trash Days", 0, 365, 1, " days", "30", NextWorld)
        .store()
        .integrated("ca-trash-days")
        .hint("Deleted art stays in the trash and can be restored for this many days (0: deleted for good at once).")
        .at(U::World, "Custom Art"),
    slider("ca_rate_kbps", CustomArtServer, "Art Speed", 64, 4096, 64, " kB/s", "512", NextWorld)
        .store()
        .integrated("ca-rate-kbps")
        .hint("The most art data sent to one player each second, so terrain and entities are never starved.")
        .at(U::World, "Custom Art"),
    choice("ca_max_px", CustomArtServer, "Painting Detail", CA_MAX_PX, "64", NextWorld)
        .store()
        .integrated("ca-max-px")
        .hint("The most pixels per block a custom painting may have; the Easel defaults to 16, like a vanilla painting.")
        .at(U::World, "Custom Art"),
    slider("ca_max_disc_secs", CustomArtServer, "Longest Disc", 60, 900, 30, " s", "360", NextWorld)
        .store()
        .integrated("ca-max-disc-secs")
        .hint("The longest sound a Disc Lathe may write; a longer file is cut there with a fade-out.")
        .at(U::World, "Custom Art"),
    // ART-MANAGE M2: what the clients show for art that was removed, is missing or is slow to arrive. An image or sound of the owner's own is set with `art fallback`
    // (the world's custom_art/fallbacks.json), which overrides these two defaults. Single player has the same rows (SETTINGS-AUDIT).
    slider("ca_fetch_timeout", CustomArtFallbacks, "Fetch Timeout", 0, 120, 5, " s", "20", NextWorld)
        .store()
        .integrated("ca-fetch-timeout")
        .hint("Seconds a client waits for art to download before showing the fallback; the art replaces it on arrival (0: never).")
        .at(U::World, "Custom Art"),
    choice("ca_fallback_painting", CustomArtFallbacks, "Lost Painting", CA_FALLBACK_PAINTING, "canvas", NextWorld)
        .store()
        .integrated("ca-fallback-painting")
        .hint("What a painting shows when its picture is removed, missing or slow: the blank canvas, a canvas with ?, or a vanilla one.")
        .at(U::World, "Custom Art"),
    choice("ca_fallback_disc", CustomArtFallbacks, "Lost Disc", CA_FALLBACK_DISC, "silent", NextWorld)
        .store()
        .integrated("ca-fallback-disc")
        .hint("What a disc plays when its sound is removed, missing or slow: silence (the name still shows) or a vanilla record.")
        .at(U::World, "Custom Art"),
    // ---- World Gen (dedicated server.properties only) ----
    choice("worldgen-preset", WorldGen, "Preset", WORLDGEN_PRESETS, "vanilla", NextWorld)
        .dedicated()
        .hint("The world generation preset of a new world; used when World Generation is on.")
        .at(U::Server, "World Generation"),
    choice("worldgen-height", WorldGen, "World Height", WORLDGEN_HEIGHTS, "vanilla", NextWorld)
        .dedicated()
        .hint("A new world's height: Tall adds a deep layer below bedrock and a high one above y 256; needs World Generation.")
        .at(U::Server, "World Generation"),
];

