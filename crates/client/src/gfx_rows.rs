//! The rows of the in-game Rust graphics screens (slice VK-UI; **not vanilla**, an extension): which option each button edits, how its
//! text reads, what a click or a slider position sets, and the hover text. No drawing and no game state here: a row reads the options
//! (`gfx_options::GfxOptions`) and answers with an [`Edit`] the screen hands to `gfx_options::edit_many`.

use crate::gfx_options::{self, GfxOptions};

/// What a row's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// ON / OFF.
    Toggle,
    /// One of these (file value, label) in turn.
    Choice(&'static [(&'static str, &'static str)]),
    /// A slider, 0 to 100 per cent.
    Percent,
    /// A slider: Game Setting (no `fps_limit` key), 10 to 260 frames per second in steps of 10, Unlimited.
    Fps,
    /// A slider: the fog's reach, 25 to 400 per cent in steps of 5.
    FogScale,
    /// A slider over whole numbers, `lo` to `hi` (the light overlay's radius and threshold).
    Range(i32, i32),
    /// A slider over the whole numbers `min` to `max`, shown with `suffix` (`4x`).
    Steps { min: u8, max: u8, suffix: &'static str },
}

/// One button of a settings screen.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The key in the options file.
    pub key: &'static str,
    pub label: &'static str,
    pub control: Control,
    /// Only the Vulkan renderer has it: greyed while OpenGL runs.
    pub vulkan_only: bool,
    /// A change applies after the next start (the screen says so).
    pub restart: bool,
    /// The hover text.
    pub hint: &'static str,
}

/// What a click or a slider sets: a value, or the removal of the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Set(String),
    Remove,
}

impl Edit {
    pub fn value(&self) -> Option<&str> {
        match self {
            Edit::Set(v) => Some(v),
            Edit::Remove => None,
        }
    }
}

/// The notches of the frame rate slider: 0 is Game Setting, 1 to 26 are 10 to 260, 27 is Unlimited.
pub const FPS_NOTCHES: i32 = 27;
/// The range of the Fog Scale slider, in per cent, and its step.
pub const FOG_SCALE_PERCENT: (i32, i32, i32) = (25, 400, 5);

const fn row(key: &'static str, label: &'static str, control: Control, vulkan_only: bool, restart: bool, hint: &'static str) -> Row {
    Row { key, label, control, vulkan_only, restart, hint }
}

const AUTO_BASELINE_MODERN: &[(&str, &str)] = &[("auto", "Auto"), ("baseline", "Baseline"), ("modern", "Modern")];
const NATIVE_EMULATED: &[(&str, &str)] = &[("native", "Native"), ("emulated", "Emulated")];
const FRAME_LIMITERS: &[(&str, &str)] = &[("smooth", "Smooth"), ("vanilla", "Vanilla")];
const LIMITER_POINTS: &[(&str, &str)] = &[("before_present", "Before Present"), ("before_input", "Before Input"), ("after_present", "After Present")];
const FOG_MODES: &[(&str, &str)] = &[("vanilla", "Vanilla"), ("preset", "Preset"), ("curve", "Custom Curve")];
const FOG_STARTS: &[(&str, &str)] = &[("off", "Off"), ("0.8", "0.8"), ("0.6", "0.6"), ("0.4", "0.4"), ("0.2", "0.2")];
const ZOOM_HIDES: &[(&str, &str)] = &[("nothing", "Nothing"), ("crosshair", "Crosshair"), ("hud", "HUD"), ("both", "Both")];
const RAIN_RADII: &[(&str, &str)] = &[("fancy", "Fancy"), ("fast", "Fast")];
const RENDERERS: &[(&str, &str)] = &[("gl", "OpenGL"), ("vulkan", "Vulkan")];
const MIPMAP_LEVELS: &[(&str, &str)] = &[("0", "Off"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")];
const OVERLAY_MODES: &[(&str, &str)] = &[("cross", "Cross"), ("carpet", "Carpet"), ("number", "Numbers"), ("marker", "Marker")];
const OVERLAY_SOURCES: &[(&str, &str)] = &[("block", "Block"), ("both", "Block + Sky")];
const CONNECTED_TEXTURES: &[(&str, &str)] = &[("off", "Off"), ("pack", "Resource Pack"), ("glass", "Glass"), ("glass+panes", "Glass + Panes")];
const ANISOTROPIC: &[(&str, &str)] = &[("off", "Off"), ("2", "2x"), ("4", "4x"), ("8", "8x"), ("16", "16x")];

/// Renderer: the renderer and the Vulkan paths.
pub const RENDERER: &[Row] = &[
    row("renderer", "Renderer", Control::Choice(RENDERERS), false, true, "OpenGL is the original-exact renderer. Vulkan is the performance renderer; it needs a graphics card with Vulkan 1.2, otherwise the game says why in its log and starts OpenGL."),
    row("vk_tier", "Vulkan Tier", Control::Choice(AUTO_BASELINE_MODERN), true, true, "Auto uses the modern paths (bindless entity textures) where the card has descriptor indexing. Baseline never does (for comparison). Modern insists and says so when the card cannot. The picture is the same."),
    row("terrain_path", "Terrain", Control::Choice(NATIVE_EMULATED), true, false, "Native: the Vulkan renderer's own terrain pass. Emulated: the game's display lists through the GL emulator (debugging, comparison). The picture is the same."),
    row("particle_path", "Particles", Control::Choice(NATIVE_EMULATED), true, false, "Native: instanced billboards drawn by the Vulkan renderer. Emulated: the game's immediate mode through the GL emulator (debugging, comparison). The picture is the same."),
    row("entity_path", "Entities", Control::Choice(NATIVE_EMULATED), true, false, "Native: the model parts of mobs, players and block entities as instances of device meshes. Emulated: one display list per part through the GL emulator (debugging, comparison). The picture is the same."),
    row("gui_path", "GUI and Text", Control::Choice(NATIVE_EMULATED), true, false, "Native: glyphs and the GUI's batches go to the Vulkan renderer whole, and draws in a row under the same state become one. Emulated: every GL call through the GL emulator (debugging, comparison). The picture is the same."),
    row("sky_path", "Sky", Control::Choice(NATIVE_EMULATED), true, false, "Native: the sky's display lists (sky, stars, void) are a few draws instead of hundreds. Emulated: one draw per tile through the GL emulator (debugging, comparison). The picture is the same."),
    row("item_path", "Items", Control::Choice(NATIVE_EMULATED), true, false, "Native: the extruded sprites of dropped, held and framed items are meshes made once and drawn as instances. Emulated: the vanilla tesselator batches through the GL emulator (debugging, comparison). The picture is the same."),
    row("gpu_culling", "GPU Culling", Control::Toggle, true, false, "The native terrain's frustum and facing tests run in a compute shader that writes the draw commands (needs drawIndirectCount, otherwise the CPU lists are used). The picture is the same."),
    row("section_graph", "Graph Culling", Control::Toggle, true, false, "Terrain sections that no line of sight from the eye can reach past the solid faces drawn in front of them (caves behind rock, valleys behind mountains) are not drawn. Every frame is pixel-identical to drawing them. It saves GPU time underground and in mountains."),
    row("vk_watertight_seams", "Watertight Seams", Control::Toggle, true, false, "Not vanilla: the terrain's vertices are placed exactly, so no pixel shows through where two sections meet (the original sparkles there now and then). Graph Culling then also uses the faces on a section's edge and leaves out many more sections. With the native terrain only. Off is the original's picture."),
    row("emu_thread", "Emulator Thread", Control::Toggle, true, false, "The GL emulator's work (state, batching, recording the Vulkan commands) runs on a worker thread, which also submits and presents the frames; the main thread only queues the GL calls and goes on to the next frame. The picture is the same."),
];

/// Performance: culling and the frame rate (the particle amounts are their own screen, [`PARTICLES`]).
pub const PERFORMANCE: &[Row] = &[
    row("lazy_animation", "Lazy Animated Textures", Control::Toggle, false, false, "Not vanilla, and you cannot see it: an animated texture (water, lava, fire, the portal, the clock and the compass) is written to the graphics card only when something drawn shows it, instead of every frame it changes. The picture is the same. Default: on with Vulkan, off with OpenGL."),
    row("particle_culling", "Particle Culling", Control::Toggle, false, false, "Particles whose picture lies wholly outside the view are not built. Every frame is pixel-identical to drawing them all; it saves frame time with many particles."),
    row("section_graph_gl", "Graph Culling (OpenGL)", Control::Toggle, false, false, "With the OpenGL renderer: terrain sections that no line of sight from the eye can reach past the solid faces drawn in front of them are not drawn. The picture is the same, but the OpenGL renderer then no longer makes the original's exact sequence of draw calls (it is the parity reference), so this is off by default. The Vulkan renderer has its own switch (Renderer screen)."),
    row("fps_limit", "Max FPS", Control::Fps, false, false, "10 to 260, then Unlimited. Game Setting follows the Max Framerate option of Video Settings (none, Balanced 120, Power saver 35)."),
    row("vk_native_model_walk", "Batched Model Walk", Control::Toggle, true, false, "The matrix calls of a mob's model parts (move, turn, scale, draw, step back: most of what the game hands the emulator with a crowd of mobs) wait in a buffer and reach the render thread as one command instead of one each. Needs the render thread (Emulator Thread). The picture is the same."),
    row("frame_limiter", "Frame Limiter", Control::Choice(FRAME_LIMITERS), false, false, "Smooth: absolute-deadline pacing on a high-resolution timer with a short spin at the end, like NVIDIA's or RTSS's limiter (flat frame times, no pixel changes). Vanilla: the original's sleep sync."),
    row("limiter_point", "Limiter Point", Control::Choice(LIMITER_POINTS), false, false, "Where the smooth limiter waits. Before Present: right before the buffer swap, the swaps are evenly spaced (flattest frame times). Before Input: at the start of the frame, the freshest input. After Present: right after the swap."),
    row("entity_indirect", "Indirect Entity Draws", Control::Toggle, true, false, "A batch of mobs, items and item frames is one indirect draw instead of one draw per mesh: about a hundred draw calls a frame instead of a thousand or more, which a weak graphics card's driver feels. Needs the modern tier (bindless entity textures). The picture is the same."),
    row("vk_cached_clouds", "Cached Clouds", Control::Toggle, true, false, "The fancy clouds are no longer built again every frame: their cells are kept on the graphics card and the cloud's slow drift is added by the graphics card, in the exact steps the game uses. The picture is the same; it saves the game thread and the graphics card's bandwidth, which helps on weak and integrated graphics cards. Fancy graphics and the Vulkan renderer only."),
    row("vk_dry_entities_sink", "Cheap Hidden Entities", Control::Toggle, true, false, "A mob or chest hidden behind terrain still runs all of its code, but its graphics calls no longer go one by one to the emulator: only what it changes for the next object is passed on, in one command. Hundreds of hidden mobs cost the render thread a fraction of what they did. The picture is the same."),
];

/// Terrain: how the Vulkan renderer's native terrain is made and drawn (every row is invisible: the picture is the same).
pub const TERRAIN: &[Row] = &[
    row("vk_gpu_translucent", "GPU Translucent", Control::Toggle, true, false, "The water, ice and glass pass is made by the compute shader too: it keeps the game's near-to-far order of the sections (nothing is sorted), so the picture is the same. Needs drawIndirectCount, otherwise the CPU lists are used. The OpenGL renderer has no such pass."),
    row("vk_opaque_front_to_back", "Near-to-Far Terrain", Control::Toggle, true, false, "The opaque terrain's regions are drawn nearest first, so the depth test rejects the hidden fragments (terrain behind terrain) before they are shaded. Only the order of the draws changes, so the picture is the same; it saves graphics time, most on weak and integrated graphics cards at high resolutions. Needs GPU Culling and the native terrain."),
    row("vk_solid_split", "Early-Z Terrain", Control::Toggle, true, false, "The opaque terrain's quads that no alpha test can discard (stone, dirt, grass: texels opaque in every frame and mip level) are drawn first by a shader without the alpha test, so the graphics card can test and write depth before it shades them. The picture is the same. A fast desktop card gains nothing from it (it makes a second pass), so it is off by default; it is meant for weak and integrated cards. The sections are built again when it changes. Needs the native terrain."),
    row("vk_vertex_palette", "Compact Vertices", Control::Toggle, true, false, "The terrain's vertices take 16 bytes on the graphics card instead of 28: each section keeps a palette of the exact values and a vertex holds indices into it. The picture is the same; it saves graphics memory and bandwidth, which helps on weak and integrated graphics cards. Changing it builds the world's sections again. With the native terrain only."),
];

/// The particle amounts: ten groups and two switches.
pub const PARTICLES: &[Row] = &[
    row("particle_amount_block_break", "Block Break", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_explosion", "Explosion", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_smoke", "Smoke", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_water", "Water and Rain", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_potion", "Potion Swirl", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_crit", "Crit", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_portal", "Portal", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_redstone", "Redstone Dust", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_flame", "Flame and Lava", Control::Percent, false, false, PARTICLE_HINT),
    row("particle_amount_other", "Other", Control::Percent, false, false, PARTICLE_HINT),
    row("potion_particles", "Potion Swirls", Control::Toggle, false, false, "Off drops the swirls of mobs and witches that have a potion effect."),
    row("far_block_particles", "Far Block Chips", Control::Toggle, false, false, "Off drops the block-break chips farther than 8 blocks from the camera."),
];

const PARTICLE_HINT: &str = "The share of this group's particles that are kept (100% is vanilla). A dropped particle is still made, so the game's random numbers stay vanilla's; it is only not drawn.";

/// Details: what to leave out of the picture.
pub const DETAILS: &[Row] = &[
    row("sky", "Sky", Control::Toggle, false, false, "Off: no sky planes, no dark disc at the horizon, no sunrise glow (the fog colour fills the background)."),
    row("stars", "Stars", Control::Toggle, false, false, "Off: the stars are not drawn."),
    row("sun_moon", "Sun and Moon", Control::Toggle, false, false, "Off: the sun and the moon are not drawn."),
    row("clouds", "Clouds", Control::Toggle, false, false, "Off: the clouds are not drawn (whatever the Clouds option of Video Settings says)."),
    row("animated_textures", "Animated Textures", Control::Toggle, false, false, "Off: water, lava, fire, the portal, the compass and the clock keep their first frame."),
    row("name_tags", "Name Tags", Control::Toggle, false, false, "Off: no name tags above players and named mobs."),
    row("beacon_beam", "Beacon Beams", Control::Toggle, false, false, "Off: the beam above a beacon is not drawn."),
    row("fps_overlay", "FPS Counter", Control::Toggle, false, false, "A small frame-rate counter at the top left (not in vanilla)."),
    row("fog_scale", "Fog Scale", Control::FogScale, false, false, "Where the fog over the render distance starts and ends, as a share of the game's own (100% is vanilla). Below 100% the world fades out nearer. The fog in water, lava and under Blindness is not changed."),
    row("rod_fix", "Fishing Line Fix", Control::Toggle, false, false, "The fishing line leaves the tip of the rod as it is drawn (first and third person, any FOV, sneaking, riding) instead of vanilla's approximate place. Off is exactly the original."),
    row("mipmap_levels", "Mipmaps", Control::Choice(MIPMAP_LEVELS), true, false, "The terrain's textures get smaller copies that distant blocks use, so far ground and leaves shimmer less (the original has none, and so is sharper and noisier in the distance). 1 to 4 levels; close up the pixels stay sharp. Cut-out leaves and grass keep their coverage and do not bleed into the next texture."),
    row("anisotropic", "Anisotropic Filter", Control::Choice(ANISOTROPIC), true, false, "Keeps ground and walls seen at a shallow angle sharp instead of blurred. It works on mipmaps, so it does nothing while Mipmaps is Off."),
];

/// Lighting.
pub const LIGHTING: &[Row] = &[
    row(
        "slab_shading_fix",
        "Slab Shading Fix",
        Control::Toggle,
        false,
        false,
        "A top slab or an upside-down stair also takes the light of the open half under it, so the walls and the ceiling beside it lose the black band vanilla draws there. Off is exactly the original.",
    ),
];

/// Fog: the mode and the preset start (the curve has its own editor).
pub const FOG: &[Row] = &[
    row("fog_mode", "Fog Mode", Control::Choice(FOG_MODES), false, false, "Vanilla: the original's fog. Preset: OptiFine's Fog Start. Custom Curve: your own curve (Edit Fog Curve), drawn by the Vulkan renderer only; the OpenGL renderer draws vanilla fog in this mode."),
    row("fog_start", "Fog Start", Control::Choice(FOG_STARTS), false, false, "Preset mode: where the fog begins as a share of where it ends (the render distance). 0.8 starts late (thin fog), 0.2 starts early (the thickest). Off draws no fog over the render distance."),
    row("depth_fog", "Depth Fog", Control::Percent, false, false, ""),
    row("weather_opacity", "Rain and Snow", Control::Percent, false, false, "Not vanilla unless 100%: the alpha of the rain and snow falling around you, as a share of vanilla's (0% draws none). The splashes are not changed. Applies at once."),
    row("rain_radius", "Rain", Control::Choice(RAIN_RADII), false, false, "Fast draws the falling rain and snow over the radius of fast graphics (11 x 11 columns instead of 21 x 21) also with fancy graphics, which is lighter for a weak graphics card. The splashes and the sound are not changed. Applies at once."),
];

/// Light Overlay (EXT-LIGHTOV): no hover text (the labels say it).
pub const LIGHT_OVERLAY: &[Row] = &[
    row("light_overlay", "Light Overlay", Control::Toggle, false, false, ""),
    row("light_overlay_mode", "Style", Control::Choice(OVERLAY_MODES), false, false, ""),
    row("light_overlay_radius", "Radius", Control::Range(crate::light_overlay::RADIUS_RANGE.0 as i32, crate::light_overlay::RADIUS_RANGE.1 as i32), false, false, ""),
    row("light_overlay_red", "Red At Or Below", Control::Range(0, crate::light_overlay::RED_MAX as i32), false, false, ""),
    row("light_overlay_source", "Light", Control::Choice(OVERLAY_SOURCES), false, false, ""),
    row("light_overlay_hide_safe", "Hide Safe", Control::Toggle, false, false, ""),
];

/// Textures (EXT-CTM): connected textures.
pub const TEXTURES: &[Row] = &[
    row("connected_textures", "Connected Textures", Control::Choice(CONNECTED_TEXTURES), false, false, "Not vanilla unless Off: like OptiFine's connected textures, glass next to glass drops its border on that side, so a wall or floor of glass is one seamless sheet. Glass + Panes does the same for glass panes and iron bars where they join. Resource Pack uses only the connected-texture files of the resource pack (OptiFine and MCPatcher format); Glass and Glass + Panes use them too, where the pack has none the textures are made from the original ones. Applies at once (the textures are loaded again, which takes a moment)."),
];

/// Zoom (EXT-ZOOM2): the zoom key and what the zoom does. The defaults are the plain zoom of EXT-ZOOM.
pub const ZOOM: &[Row] = &[
    row("zoom_key", "Zoom Key", Control::Toggle, false, false, ""),
    row("zoom_amount", "Zoom Amount", Control::Steps { min: crate::zoom::AMOUNT_RANGE.0, max: crate::zoom::AMOUNT_RANGE.1, suffix: "x" }, false, false, ""),
    row("zoom_easing", "Zoom Easing", Control::Toggle, false, false, ""),
    row("zoom_easing_speed", "Easing Speed", Control::Steps { min: crate::zoom::SPEED_RANGE.0, max: crate::zoom::SPEED_RANGE.1, suffix: "" }, false, false, ""),
    row("zoom_scroll", "Scroll to Zoom", Control::Toggle, false, false, ""),
    row("zoom_hide", "Zoom Hides", Control::Choice(ZOOM_HIDES), false, false, ""),
];

/// Music & Sounds (EXT-SND): the volume level of each sound category. All at 100% is vanilla.
pub const SOUNDS: &[Row] = &[
    row("sound_master", "Master Volume", Control::Percent, false, false, "Not vanilla unless 100%: scales every sound and the music, on top of the Music and Sound sliders of Options."),
    row("sound_music", "Music", Control::Percent, false, false, "The background music, on top of the Music slider of Options."),
    row("sound_jukebox", "Jukebox/Note Blocks", Control::Percent, false, false, "Records played by jukeboxes and the notes of note blocks."),
    row("sound_weather", "Weather", Control::Percent, false, false, "Rain and thunder."),
    row("sound_blocks", "Blocks", Control::Percent, false, false, "Footsteps, digging and placing, doors, chests, pistons, fire, water and lava, explosions, buttons and dispensers."),
    row("sound_hostile", "Hostile Creatures", Control::Percent, false, false, "Zombies, skeletons, creepers, spiders, endermen, ghasts, blazes, slimes, witches, withers and the ender dragon."),
    row("sound_friendly", "Friendly Creatures", Control::Percent, false, false, "Animals, villagers, iron golems, bats and minecarts."),
    row("sound_players", "Players", Control::Percent, false, false, "Damage and falls, eating and drinking, experience, bows, tool breaks and splashes."),
    row("sound_ambient", "Ambient/Environment", Control::Percent, false, false, "Cave noises, fireworks and the nether portal."),
];

/// Every row of every screen.
#[cfg(test)]
pub fn all_rows() -> impl Iterator<Item = &'static Row> {
    [RENDERER, PERFORMANCE, TERRAIN, PARTICLES, DETAILS, LIGHTING, TEXTURES, FOG, ZOOM, SOUNDS, LIGHT_OVERLAY].into_iter().flatten()
}

fn choice_label(choices: &[(&str, &'static str)], value: &str) -> Option<&'static str> {
    choices.iter().find(|(v, _)| *v == value).map(|(_, l)| *l)
}

fn on(value: &str) -> bool {
    value == "on"
}

impl Row {
    /// Whether the button can be used: a Vulkan-only row waits for the Vulkan renderer to run, the renderer row for a build that has it.
    pub fn enabled(&self, vulkan_running: bool, vulkan_built: bool) -> bool {
        if self.key == "renderer" {
            return vulkan_built;
        }
        !self.vulkan_only || vulkan_running
    }

    /// The row's value in the file's own words.
    pub fn value(&self, o: &GfxOptions) -> Option<String> {
        gfx_options::entry(o, self.key)
    }

    /// The notch of a frame rate value: 0 Game Setting, 1 to 26 for 10 to 260, 27 Unlimited.
    pub fn fps_notch(value: Option<&str>) -> i32 {
        match value {
            None => 0,
            Some("unlimited") => FPS_NOTCHES,
            Some(v) => (v.parse::<i32>().unwrap_or(10).clamp(10, 260) + 5) / 10,
        }
    }

    /// The button text: `Label: Value`.
    pub fn text(&self, o: &GfxOptions) -> String {
        let value = self.value(o);
        let shown = match self.control {
            Control::Toggle => if value.as_deref().is_some_and(on) { "ON" } else { "OFF" }.to_string(),
            Control::Choice(choices) => value.as_deref().map(|v| choice_label(choices, v).unwrap_or("?").to_string()).unwrap_or_default(),
            Control::Percent => format!("{}%", value.as_deref().unwrap_or("100")),
            Control::Fps => match Row::fps_notch(value.as_deref()) {
                0 => "Game Setting".to_string(),
                FPS_NOTCHES => "Unlimited".to_string(),
                n => (n * 10).to_string(),
            },
            Control::FogScale => format!("{}%", self.fog_scale_percent(value.as_deref())),
            Control::Range(lo, hi) => value.as_deref().and_then(|v| v.parse::<i32>().ok()).unwrap_or(lo).clamp(lo, hi).to_string(),
            Control::Steps { min, max, suffix } => format!("{}{suffix}", Row::steps_value(value.as_deref(), min, max)),
        };
        format!("{}: {shown}", self.label)
    }

    /// The whole number of a `Steps` row: the file's, within the range (the first of it when the file has none).
    fn steps_value(value: Option<&str>, min: u8, max: u8) -> u8 {
        value.and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(min).clamp(min, max)
    }

    fn fog_scale_percent(&self, value: Option<&str>) -> i32 {
        let (lo, hi, step) = FOG_SCALE_PERCENT;
        let pct = (value.and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0) * 100.0).round() as i32;
        ((pct.clamp(lo, hi) - lo + step / 2) / step * step + lo).min(hi)
    }

    pub fn is_slider(&self) -> bool {
        matches!(self.control, Control::Percent | Control::Fps | Control::FogScale | Control::Range(..) | Control::Steps { .. })
    }

    /// The knob position (0 to 1) of a slider row. 
    pub fn slider_pos(&self, o: &GfxOptions) -> f32 {
        let value = self.value(o);
        match self.control {
            Control::Percent => value.as_deref().and_then(|v| v.parse::<f32>().ok()).unwrap_or(100.0).clamp(0.0, 100.0) / 100.0,
            Control::Fps => Row::fps_notch(value.as_deref()) as f32 / FPS_NOTCHES as f32,
            Control::FogScale => {
                let (lo, hi, _) = FOG_SCALE_PERCENT;
                (self.fog_scale_percent(value.as_deref()) - lo) as f32 / (hi - lo) as f32
            }
            Control::Range(lo, hi) => (value.as_deref().and_then(|v| v.parse::<i32>().ok()).unwrap_or(lo).clamp(lo, hi) - lo) as f32 / (hi - lo) as f32,
            Control::Steps { min, max, .. } => f32::from(Row::steps_value(value.as_deref(), min, max) - min) / f32::from(max - min),
            Control::Toggle | Control::Choice(_) => 0.0,
        }
    }

    /// What the knob at `pos` (0 to 1) sets, for a slider row.
    pub fn slider_edit(&self, pos: f32) -> Option<Edit> {
        let pos = pos.clamp(0.0, 1.0);
        Some(match self.control {
            Control::Percent => Edit::Set(((pos * 100.0).round() as i32).to_string()),
            Control::Fps => match (pos * FPS_NOTCHES as f32).round() as i32 {
                0 => Edit::Remove,
                FPS_NOTCHES => Edit::Set("unlimited".to_string()),
                n => Edit::Set((n * 10).to_string()),
            },
            Control::FogScale => {
                let (lo, hi, step) = FOG_SCALE_PERCENT;
                let pct = lo + ((pos * (hi - lo) as f32) / step as f32).round() as i32 * step;
                Edit::Set(gfx_options::fog_scale_text(pct.min(hi) as f32 / 100.0))
            }
            Control::Range(lo, hi) => Edit::Set((lo + (pos * (hi - lo) as f32).round() as i32).to_string()),
            Control::Steps { min, max, .. } => Edit::Set((i32::from(min) + (pos * f32::from(max - min)).round() as i32).to_string()),
            Control::Toggle | Control::Choice(_) => return None,
        })
    }

    /// What a click on a toggle or choice button sets: the other state, or the next choice (the first after the last). The renderer skips Vulkan
    /// in a build that does not have it.
    pub fn click(&self, o: &GfxOptions, vulkan_built: bool) -> Option<Edit> {
        let value = self.value(o);
        match self.control {
            Control::Toggle => Some(Edit::Set(if value.as_deref().is_some_and(on) { "off" } else { "on" }.to_string())),
            Control::Choice(choices) => {
                let at = choices.iter().position(|(v, _)| Some(*v) == value.as_deref()).unwrap_or(0);
                let mut next = (at + 1) % choices.len();
                if self.key == "renderer" && !vulkan_built && choices[next].0 == "vulkan" {
                    next = 0;
                }
                Some(Edit::Set(choices[next].0.to_string()))
            }
            _ => None,
        }
    }

    /// The hover text: the row's, and what is true of it now.
    pub fn tooltip(&self, vulkan_running: bool, vulkan_built: bool) -> String {
        let mut t = self.hint.to_string();
        if self.key == "renderer" && !vulkan_built {
            t.push_str("\n\u{a7}cThis build has no Vulkan renderer.");
        } else if self.vulkan_only && !vulkan_running {
            t.push_str("\n\u{a7}cNeeds the Vulkan renderer; the OpenGL renderer is running.");
        }
        if self.restart {
            t.push_str("\n\u{a7}eTakes effect after the next start of the game.");
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx_options::{entries, file_order, resolve, resolve_store};
    use crate::settings_store::{parse_file, Store};

    fn opts(file: &str) -> GfxOptions {
        let mut w = Vec::new();
        resolve(&parse_file(file, &mut w), &|_| None, &mut w)
    }

    fn row(rows: &'static [Row], key: &str) -> &'static Row {
        rows.iter().find(|r| r.key == key).unwrap()
    }

    #[test]
    fn every_row_edits_a_key_the_file_lists_and_no_key_twice() {
        let order = file_order();
        let mut seen = std::collections::HashSet::new();
        for r in all_rows() {
            assert!(order.iter().any(|k| k == r.key), "{} is not in the file order", r.key);
            assert!(seen.insert(r.key), "{} twice", r.key);
            // (the light overlay's and the zoom's rows and the depth fog have no hover text)
            assert!((!r.hint.is_empty() || r.key.starts_with("light_overlay") || r.key.starts_with("zoom_") || r.key == "depth_fog") && !r.label.is_empty());
        }
        // (the keys without a row: client_relight is a fallback for vanilla servers, left in the file by hand since the server's
        // `server-relight` (P7-14) replaced its checkbox; fog_curve has the editor, the render distances the sliders of Video Settings)
        let missing: Vec<&String> = order.iter().filter(|k| !seen.contains(k.as_str())).collect();
        assert_eq!(missing, ["client_relight", "render_distance", "render_distance_gl", "fog_curve"], "keys without a button");
    }

    #[test]
    fn the_sound_rows_are_the_categories_in_order() {
        use crate::sound_category::{ALL, KEYS};
        assert_eq!(SOUNDS.len(), ALL.len());
        for ((r, c), key) in SOUNDS.iter().zip(ALL).zip(KEYS) {
            assert_eq!((r.key, r.label), (key, c.label()));
            assert_eq!(r.control, Control::Percent);
            assert_eq!(r.text(&GfxOptions::default()), format!("{}: 100%", c.label()));
        }
    }

    #[test]
    fn every_row_has_a_value_in_the_default_options() {
        let o = GfxOptions::default();
        for r in all_rows() {
            // (fps_limit is absent by default: the game's own option decides)
            if r.key != "fps_limit" {
                assert!(r.value(&o).is_some(), "{}", r.key);
            }
            assert!(r.text(&o).starts_with(&format!("{}: ", r.label)));
        }
    }

    #[test]
    fn a_toggle_reads_on_and_off_and_clicks_to_the_other() {
        let r = row(PERFORMANCE, "particle_culling");
        let o = GfxOptions::default();
        assert_eq!(r.text(&o), "Particle Culling: ON");
        assert_eq!(r.click(&o, true), Some(Edit::Set("off".into())));
        let off = opts("particle_culling=off");
        assert_eq!(r.text(&off), "Particle Culling: OFF");
        assert_eq!(r.click(&off, true), Some(Edit::Set("on".into())));
    }

    #[test]
    fn a_choice_cycles_through_its_values_and_back() {
        let r = row(FOG, "fog_start");
        let mut file = String::new();
        let mut seen = Vec::new();
        for _ in 0..5 {
            let o = opts(&file);
            seen.push(r.text(&o));
            let Some(Edit::Set(v)) = r.click(&o, true) else { panic!() };
            file = format!("fog_start={v}");
        }
        assert_eq!(seen, ["Fog Start: 0.8", "Fog Start: 0.6", "Fog Start: 0.4", "Fog Start: 0.2", "Fog Start: Off"]);
        assert_eq!(opts(&file).fog.start.key(), "0.8", "the fifth click is back at the first");
        let mode = row(FOG, "fog_mode");
        assert_eq!(mode.text(&opts("fog_mode=curve")), "Fog Mode: Custom Curve");
    }

    #[test]
    fn the_mipmap_rows_cycle_through_their_values_and_are_vulkan_only() {
        let levels = row(DETAILS, "mipmap_levels");
        let aniso = row(DETAILS, "anisotropic");
        let mut file = String::new();
        let mut seen = Vec::new();
        for _ in 0..6 {
            let o = opts(&file);
            seen.push(levels.text(&o));
            let Some(Edit::Set(v)) = levels.click(&o, true) else { panic!() };
            file = format!("mipmap_levels={v}");
        }
        assert_eq!(seen, ["Mipmaps: Off", "Mipmaps: 1", "Mipmaps: 2", "Mipmaps: 3", "Mipmaps: 4", "Mipmaps: Off"]);
        let mut file = String::new();
        let mut seen = Vec::new();
        for _ in 0..6 {
            let o = opts(&file);
            seen.push(aniso.text(&o));
            let Some(Edit::Set(v)) = aniso.click(&o, true) else { panic!() };
            file = format!("anisotropic={v}");
        }
        assert_eq!(
            seen,
            ["Anisotropic Filter: Off", "Anisotropic Filter: 2x", "Anisotropic Filter: 4x", "Anisotropic Filter: 8x", "Anisotropic Filter: 16x", "Anisotropic Filter: Off"]
        );
        for r in [levels, aniso] {
            assert!(!r.enabled(false, true) && r.enabled(true, true), "{}", r.key);
            assert!(!r.tooltip(true, true).contains("next start"), "{}: applies at once", r.key);
        }
    }

    #[test]
    fn only_the_rows_that_need_a_new_device_wait_for_a_restart() {
        // (LIVE-GFX: everything else applies while the game runs; `docs/decisions/pending/live-gfx.md` says why these two cannot)
        let waiting: Vec<&str> = all_rows().filter(|r| r.restart).map(|r| r.key).collect();
        assert_eq!(waiting, ["renderer", "vk_tier"]);
    }

    #[test]
    fn the_renderer_row_skips_vulkan_in_a_build_without_it() {
        let r = row(RENDERER, "renderer");
        let o = GfxOptions::default();
        assert_eq!(r.text(&o), "Renderer: OpenGL");
        assert_eq!(r.click(&o, true), Some(Edit::Set("vulkan".into())));
        assert_eq!(r.click(&o, false), Some(Edit::Set("gl".into())));
        assert!(!r.enabled(false, false) && r.enabled(false, true));
    }

    #[test]
    fn vulkan_only_rows_wait_for_the_vulkan_renderer() {
        let tier = row(RENDERER, "vk_tier");
        assert!(!tier.enabled(false, true) && tier.enabled(true, true));
        let culling = row(PERFORMANCE, "particle_culling");
        assert!(culling.enabled(false, false));
        assert!(tier.tooltip(false, true).contains("Needs the Vulkan renderer"));
        assert!(!tier.tooltip(true, true).contains("Needs the Vulkan renderer"));
        assert!(tier.tooltip(true, true).contains("next start"));
        assert!(!culling.tooltip(false, false).contains("next start"));
        assert!(row(RENDERER, "renderer").tooltip(false, false).contains("no Vulkan"));
    }

    #[test]
    fn the_frame_rate_slider_has_game_setting_10_to_260_and_unlimited() {
        let r = row(PERFORMANCE, "fps_limit");
        let o = GfxOptions::default();
        assert_eq!(r.text(&o), "Max FPS: Game Setting");
        assert_eq!(r.slider_pos(&o), 0.0);
        assert_eq!(r.slider_edit(0.0), Some(Edit::Remove));
        assert_eq!(r.slider_edit(1.0), Some(Edit::Set("unlimited".into())));
        assert_eq!(r.slider_edit(1.0 / 27.0), Some(Edit::Set("10".into())));
        assert_eq!(r.slider_edit(26.0 / 27.0), Some(Edit::Set("260".into())));
        for n in 0..=FPS_NOTCHES {
            let pos = n as f32 / FPS_NOTCHES as f32;
            let edit = r.slider_edit(pos).unwrap();
            let file = edit.value().map(|v| format!("fps_limit={v}")).unwrap_or_default();
            let back = opts(&file);
            assert_eq!(r.slider_pos(&back), pos, "notch {n}");
        }
        assert_eq!(r.text(&opts("fps_limit=144")), "Max FPS: 140", "a value off the notches shows the nearest");
        assert_eq!(r.text(&opts("fps_limit=unlimited")), "Max FPS: Unlimited");
        assert_eq!(r.text(&opts("fps_limit=60")), "Max FPS: 60");
    }

    #[test]
    fn the_rain_slider_is_a_percent_that_starts_at_100() {
        let r = row(FOG, "weather_opacity");
        assert_eq!(r.text(&opts("")), "Rain and Snow: 100%");
        assert_eq!(r.slider_pos(&opts("")), 1.0);
        assert_eq!(r.slider_edit(0.4), Some(Edit::Set("40".into())));
        assert_eq!(r.text(&opts("weather_opacity=40")), "Rain and Snow: 40%");
    }

    #[test]
    fn the_zoom_page_has_its_rows_with_todays_zoom_as_the_default() {
        let o = GfxOptions::default();
        let texts: Vec<String> = ZOOM.iter().map(|r| r.text(&o)).collect();
        assert_eq!(texts, ["Zoom Key: ON", "Zoom Amount: 4x", "Zoom Easing: OFF", "Easing Speed: 5", "Scroll to Zoom: OFF", "Zoom Hides: Nothing"]);
        let amount = row(ZOOM, "zoom_amount");
        assert_eq!((amount.slider_edit(0.0), amount.slider_edit(1.0)), (Some(Edit::Set("2".into())), Some(Edit::Set("10".into()))));
        for n in 2..=10u8 {
            let pos = f32::from(n - 2) / 8.0;
            assert_eq!(amount.slider_edit(pos), Some(Edit::Set(n.to_string())));
            let o = opts(&format!("zoom_amount={n}"));
            assert_eq!(amount.text(&o), format!("Zoom Amount: {n}x"));
            assert!((amount.slider_pos(&o) - pos).abs() < 1e-6);
        }
        let speed = row(ZOOM, "zoom_easing_speed");
        assert_eq!((speed.slider_edit(0.0), speed.slider_edit(1.0), speed.slider_edit(0.5)), (Some(Edit::Set("1".into())), Some(Edit::Set("10".into())), Some(Edit::Set("6".into()))));
        assert_eq!(speed.text(&opts("zoom_easing_speed=9")), "Easing Speed: 9");
        // the hide row cycles through its four values
        let hide = row(ZOOM, "zoom_hide");
        let mut file = String::new();
        let mut seen = Vec::new();
        for _ in 0..5 {
            let o = opts(&file);
            seen.push(hide.text(&o));
            let Some(Edit::Set(v)) = hide.click(&o, true) else { panic!() };
            file = format!("zoom_hide={v}");
        }
        assert_eq!(seen, ["Zoom Hides: Nothing", "Zoom Hides: Crosshair", "Zoom Hides: HUD", "Zoom Hides: Both", "Zoom Hides: Nothing"]);
        assert_eq!(hide.tooltip(true, true), "");
    }

    #[test]
    fn the_depth_fog_slider_is_a_percent_that_starts_at_vanilla() {
        let r = row(FOG, "depth_fog");
        assert_eq!(r.text(&opts("")), "Depth Fog: 100%");
        assert_eq!(r.slider_pos(&opts("")), 1.0);
        assert_eq!(r.slider_edit(0.0), Some(Edit::Set("0".into())));
        assert_eq!(r.text(&opts("depth_fog=0")), "Depth Fog: 0%");
        // (next to the other fog rows, before the rain)
        let keys: Vec<&str> = FOG.iter().map(|r| r.key).collect();
        assert_eq!(keys, ["fog_mode", "fog_start", "depth_fog", "weather_opacity", "rain_radius"]);
    }

    #[test]
    fn the_percent_sliders_run_from_0_to_100() {
        let r = row(PARTICLES, "particle_amount_smoke");
        assert_eq!(r.text(&GfxOptions::default()), "Smoke: 100%");
        assert_eq!(r.slider_edit(0.0), Some(Edit::Set("0".into())));
        assert_eq!(r.slider_edit(0.5), Some(Edit::Set("50".into())));
        assert_eq!(r.slider_edit(1.0), Some(Edit::Set("100".into())));
        assert_eq!(r.slider_edit(7.0), Some(Edit::Set("100".into())), "limited");
        let o = opts("particle_amount_smoke=35");
        assert_eq!(r.text(&o), "Smoke: 35%");
        assert_eq!(r.slider_pos(&o), 0.35);
    }

    #[test]
    fn the_fog_scale_slider_runs_from_25_to_400_in_steps_of_5() {
        let r = row(DETAILS, "fog_scale");
        assert_eq!(r.text(&GfxOptions::default()), "Fog Scale: 100%");
        assert_eq!(r.slider_edit(0.0), Some(Edit::Set("0.25".into())));
        assert_eq!(r.slider_edit(1.0), Some(Edit::Set("4".into())));
        for pct in (25..=400).step_by(5) {
            let pos = (pct - 25) as f32 / 375.0;
            let Some(Edit::Set(v)) = r.slider_edit(pos) else { panic!() };
            assert_eq!(v, gfx_options::fog_scale_text(pct as f32 / 100.0), "{pct}");
            let o = opts(&format!("fog_scale={v}"));
            assert_eq!(r.text(&o), format!("Fog Scale: {pct}%"));
            assert!((r.slider_pos(&o) - pos).abs() < 1e-4, "{pct}");
        }
        assert_eq!(r.slider_edit(0.2), Some(Edit::Set("1".into())), "100%: the text vanilla's 1.0 reads as");
    }

    #[test]
    fn a_click_on_every_row_changes_the_options_in_the_store() {
        // the bindings end to end: a row's edit goes into the file map and the options the map gives show it
        let mut store = Store::new(Default::default(), None);
        let o = GfxOptions::default();
        for r in all_rows() {
            // (the renderer: a build without Vulkan resolves "vulkan" to "gl"; its click is tested above)
            if r.is_slider() || r.key == "renderer" {
                continue;
            }
            let edit = r.click(&o, true).unwrap();
            assert!(store.set(r.key, edit.value()), "{}", r.key);
            let now = resolve_store(&store, &|_| None, false);
            let after = entries(&now).into_iter().find(|(k, _)| k == r.key).map(|(_, v)| v);
            assert_eq!(after.as_deref(), edit.value(), "{}", r.key);
            assert_ne!(r.text(&now), r.text(&o), "{}", r.key);
        }
        let sky = resolve_store(&store, &|_| None, false);
        assert!(!sky.details.flags[0], "sky is off");
        assert!(store.dirty());
    }

    #[test]
    fn the_sliders_end_to_end_set_the_options() {
        let mut store = Store::new(Default::default(), None);
        for (rows, key, pos) in [(PARTICLES, "particle_amount_crit", 0.4), (PERFORMANCE, "fps_limit", 6.0 / 27.0), (DETAILS, "fog_scale", 0.2), (ZOOM, "zoom_amount", 0.75)] {
            let r = row(rows, key);
            let edit = r.slider_edit(pos).unwrap();
            store.set(key, edit.value());
        }
        let o = resolve_store(&store, &|_| None, false);
        assert_eq!(o.particles.amounts[5], 40);
        assert_eq!(o.fps_limit.and_then(|l| l.target()), Some(60));
        assert_eq!(o.details.fog_scale, 1.0);
        assert_eq!(o.zoom_amount, 8);
        // fps_limit back to Game Setting removes the key again
        store.set("fps_limit", row(PERFORMANCE, "fps_limit").slider_edit(0.0).unwrap().value());
        assert_eq!(resolve_store(&store, &|_| None, false).fps_limit, None);
    }
}
