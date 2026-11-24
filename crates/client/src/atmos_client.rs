//! ATM-2 (not vanilla; `docs/extensions/studio/ATM-IMPL.md` section 4): the biome atmosphere's particles on the client. A world's packs may carry
//! emitters and profiles (`mc_content::atmos`); this module holds them (the registry), runs their simulation beside the vanilla particles (the
//! client's tick, after `particles::client_tick`) and builds the frame's draw list for the native Vulkan particle pass.
//!
//! Keys (Graphics, live): `biome_atmosphere=on|off` (default **off**: nothing here runs, nothing is drawn, the Deep's void dust is never touched) and
//! `atmos_particles=auto|off|low|medium|high` (default `auto`, read only with the master on). `auto` is, until the shared GPU micro-bench exists,
//! the device type: Medium on a discrete GPU, Low on an integrated one, Off on a CPU rasteriser / unknown device.
//!
//! Vulkan only: with the OpenGL renderer, or without `particle_path=native`, the quality is Off (the GL particle sink draws no content particles).
//!
//! The atmosphere has its own random stream (`SplitMix64`); nothing of vanilla's is drawn from. The only vanilla code that looks here is
//! `display.rs`'s Deep dust: [`replaces_dust_at`] is false at once unless the master is on, the particles are drawn and a profile with
//! `replaces_void_dust` covers the cell's biome.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use mc_content::atmos::blend::{target_weights, BlendState};
use mc_content::atmos::def::{normalize_biome_name, SpriteRef, Tint, Weather};
use mc_content::atmos::fog::{FogBlender, FogParams};
use mc_content::atmos::sim::{AtmosSim, AtmosWorld, CpuGuard, Env, Quality};
use mc_content::atmos::AtmosSet;
use mc_content::ContentPack;
use mc_core::world::World;

use crate::gfx_options::parse_bool;

// ------------------------------------------------------------------------------------------------------------------------------- options

/// The keys in the order of the file.
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: &[&str] = &["biome_atmosphere", "atmos_particles", "atmos_fog", "light_shafts"];

/// `atmos_particles`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ParticleSetting {
    #[default]
    Auto,
    Off,
    Low,
    Medium,
    High,
}

impl ParticleSetting {
    pub fn key(self) -> &'static str {
        match self {
            ParticleSetting::Auto => "auto",
            ParticleSetting::Off => "off",
            ParticleSetting::Low => "low",
            ParticleSetting::Medium => "medium",
            ParticleSetting::High => "high",
        }
    }

    pub fn parse(v: &str) -> Option<ParticleSetting> {
        Some(match v.trim().to_ascii_lowercase().as_str() {
            "auto" => ParticleSetting::Auto,
            "off" => ParticleSetting::Off,
            "low" => ParticleSetting::Low,
            "medium" => ParticleSetting::Medium,
            "high" => ParticleSetting::High,
            _ => return None,
        })
    }
}

/// `atmos_fog` (ATM-3, ATM-4): the fog tier of the profiles' haze. `Auto` is the best tier the card handles: Full (the Vulkan shaders' height fog) on a
/// Vulkan device that is a real GPU, else Simple (the game's own linear fog, tinted and shortened). `Full` asks for the shaders' tier and falls back to
/// Simple on the OpenGL renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FogSetting {
    #[default]
    Auto,
    Off,
    Simple,
    Full,
}

/// The fog tier that runs (the setting resolved against the renderer and the device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogTier {
    Off,
    /// The game's own linear fog, tinted and shortened (CPU only, both renderers).
    Simple,
    /// `parts/atmos.wgsl` in the Vulkan passes (ATM-4).
    Full,
}

impl FogSetting {
    pub fn key(self) -> &'static str {
        match self {
            FogSetting::Auto => "auto",
            FogSetting::Off => "off",
            FogSetting::Simple => "simple",
            FogSetting::Full => "full",
        }
    }

    pub fn parse(v: &str) -> Option<FogSetting> {
        Some(match v.trim().to_ascii_lowercase().as_str() {
            "auto" => FogSetting::Auto,
            "off" => FogSetting::Off,
            "simple" => FogSetting::Simple,
            "full" => FogSetting::Full,
            _ => return None,
        })
    }

    /// Whether any tier runs (the profiles' fog is read at all).
    pub fn simple(self) -> bool {
        self != FogSetting::Off
    }

    /// The tier this setting gives on a renderer (`vulkan`: the Vulkan renderer runs the passes that carry `parts/atmos.wgsl`) and a device type (the
    /// `Auto` rule, until the shared GPU micro-bench exists, is the device class: a real GPU, integrated included, gets Full; a CPU rasteriser or an
    /// unknown device gets Simple).
    pub fn tier(self, vulkan: bool, device_type: &str) -> FogTier {
        match self {
            FogSetting::Off => FogTier::Off,
            FogSetting::Simple => FogTier::Simple,
            FogSetting::Full if vulkan => FogTier::Full,
            FogSetting::Auto if vulkan && device_class(device_type) != DeviceClass::Other => FogTier::Full,
            FogSetting::Full | FogSetting::Auto => FogTier::Simple,
        }
    }
}

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtmosOptions {
    /// `biome_atmosphere`: the master switch.
    pub on: bool,
    pub particles: ParticleSetting,
    /// `atmos_fog`: read only while the master is on.
    pub fog: FogSetting,
    /// `light_shafts` (ATM-7, Vulkan only): screen-space shafts of the sun and the moon; independent of the master (a profile's haze colour only tints them).
    pub shafts: bool,
}

impl Default for AtmosOptions {
    fn default() -> Self {
        AtmosOptions { on: false, particles: ParticleSetting::Auto, fog: FogSetting::Auto, shafts: false }
    }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> AtmosOptions {
    let mut o = AtmosOptions::default();
    if let Some(v) = value("biome_atmosphere") {
        match parse_bool(&v) {
            Some(b) => o.on = b,
            None => warnings.push(format!("biome_atmosphere '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("atmos_particles") {
        match ParticleSetting::parse(&v) {
            Some(p) => o.particles = p,
            None => warnings.push(format!("atmos_particles '{v}' is not auto, off, low, medium or high, using auto")),
        }
    }
    if let Some(v) = value("atmos_fog") {
        match FogSetting::parse(&v) {
            Some(f) => o.fog = f,
            None => warnings.push(format!("atmos_fog '{v}' is not auto, off, simple or full, using auto")),
        }
    }
    if let Some(v) = value("light_shafts") {
        match parse_bool(&v) {
            Some(b) => o.shafts = b,
            None => warnings.push(format!("light_shafts '{v}' is not on or off, using off")),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &AtmosOptions) -> Vec<(String, String)> {
    vec![("biome_atmosphere".into(), if o.on { "on" } else { "off" }.into()), ("atmos_particles".into(), o.particles.key().into()), ("atmos_fog".into(), o.fog.key().into()), ("light_shafts".into(), if o.shafts { "on" } else { "off" }.into())]
}

/// The coarse class of a Vulkan `device_type` string (`DISCRETE_GPU`, `IntegratedGpu`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceClass {
    Discrete,
    Integrated,
    /// A CPU rasteriser, a virtual GPU, or nothing known.
    Other,
}

pub fn device_class(device_type: &str) -> DeviceClass {
    let t: String = device_type.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    if t.contains("discrete") {
        DeviceClass::Discrete
    } else if t.contains("integrated") {
        DeviceClass::Integrated
    } else {
        DeviceClass::Other
    }
}

/// The quality the settings and the device give. `native`: the Vulkan native particle pass is in use (the only path that draws content particles).
pub fn quality_for(setting: ParticleSetting, device_type: &str, native: bool) -> Quality {
    if !native {
        return Quality::Off;
    }
    match setting {
        ParticleSetting::Off => Quality::Off,
        ParticleSetting::Low => Quality::Low,
        ParticleSetting::Medium => Quality::Medium,
        ParticleSetting::High => Quality::High,
        // (until the shared GPU micro-bench exists: the device type)
        ParticleSetting::Auto => match device_class(device_type) {
            DeviceClass::Discrete => Quality::Medium,
            DeviceClass::Integrated => Quality::Low,
            DeviceClass::Other => Quality::Off,
        },
    }
}

static DEVICE_TYPE: Mutex<String> = Mutex::new(String::new());

/// The Vulkan device's type, recorded when the renderer starts (the `auto` quality reads it).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_device_type(t: &str) {
    *DEVICE_TYPE.lock().unwrap_or_else(|e| e.into_inner()) = t.to_string();
}

fn device_type() -> String {
    DEVICE_TYPE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---------------------------------------------------------------------------------------------------------------------------- the atlas

/// The content atlas' side in pixels.
pub const ATLAS_SIZE: u32 = 512;
/// A cell of `particles.png` (16 x 16 cells) as vanilla's particles take it.
const CELL: f32 = 0.0624375;

/// Which texture an emitter's frames are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// The game's `particles.png` (the `vanilla:<n>` sprites).
    Vanilla,
    /// The content atlas (the pack's strips).
    Content,
}

/// The texture coordinates of an emitter's frames.
#[derive(Clone, Debug)]
pub struct EmitterSprites {
    pub sheet: Sheet,
    /// `[uA, uB, vA, vB]` per frame, in the order the particle pass takes them (as vanilla's particles: `[u1, u0, v0, v1]`). Empty: the strip did
    /// not fit, the emitter's particles are not drawn.
    pub frames: Vec<[f32; 4]>,
}

/// The pack particles' strips shelf-packed into one image, and where each emitter's frames are.
#[derive(Clone, Debug, Default)]
pub struct ContentAtlas {
    /// `ATLAS_SIZE` x `ATLAS_SIZE` RGBA8; empty when no emitter has a strip of its own.
    pub rgba: Vec<u8>,
    /// By emitter index of the [`AtmosSet`].
    pub sprites: Vec<EmitterSprites>,
    pub problems: Vec<String>,
}

fn vanilla_frames(first: u32, count: u32) -> Vec<[f32; 4]> {
    (0..count.max(1))
        .map(|f| {
            let i = (first + f).min(255);
            let (u, v) = ((i % 16) as f32 / 16.0, (i / 16) as f32 / 16.0);
            [u + CELL, u, v, v + CELL]
        })
        .collect()
}

/// Shelf-pack the strips of `set`'s emitters (each frame on its own, 8 to 32 px squares) into one atlas. A strip that is not a PNG, is not
/// `frames` squares wide or does not fit is left out with a problem line (its emitter draws nothing).
pub fn build_atlas(set: &AtmosSet) -> ContentAtlas {
    let mut atlas = ContentAtlas::default();
    let size = ATLAS_SIZE as usize;
    let (mut x, mut y, mut row_h) = (0usize, 0usize, 0usize);
    // the same strip of the same emitter size is packed once
    let mut done: HashMap<(&[u8], u32), Vec<[f32; 4]>> = HashMap::new();
    for entry in &set.emitters {
        let def = &entry.def;
        let sprites = match (def.sprite_ref(), entry.texture.as_deref()) {
            (Ok(SpriteRef::Vanilla(n)), _) => EmitterSprites { sheet: Sheet::Vanilla, frames: vanilla_frames(n, def.frames) },
            (Ok(SpriteRef::Pack(stem)), Some(png)) => {
                let frames = if let Some(f) = done.get(&(png, def.frames)) {
                    f.clone()
                } else {
                    let packed = pack_strip(&mut atlas, (x, y, row_h), size, png, def.frames, &entry.key, &stem);
                    (x, y, row_h) = packed.1;
                    done.insert((png, def.frames), packed.0.clone());
                    packed.0
                };
                EmitterSprites { sheet: Sheet::Content, frames }
            }
            _ => EmitterSprites { sheet: Sheet::Content, frames: Vec::new() },
        };
        atlas.sprites.push(sprites);
    }
    atlas
}

type Shelf = (usize, usize, usize);

fn pack_strip(atlas: &mut ContentAtlas, shelf: Shelf, size: usize, png: &[u8], frames: u32, key: &str, stem: &str) -> (Vec<[f32; 4]>, Shelf) {
    let (mut x, mut y, mut row_h) = shelf;
    let img = match render_gl::Image::decode_png(png) {
        Ok(i) => i,
        Err(e) => {
            atlas.problems.push(format!("{key}: the texture {stem}: {e}"));
            return (Vec::new(), (x, y, row_h));
        }
    };
    let (w, h) = (img.width as usize, img.height as usize);
    if h == 0 || w != h * frames as usize || img.rgba.len() < w * h * 4 {
        atlas.problems.push(format!("{key}: the texture {stem} is {w}x{h}, not {frames} square frame(s)"));
        return (Vec::new(), (x, y, row_h));
    }
    if atlas.rgba.is_empty() {
        atlas.rgba = vec![0u8; size * size * 4];
    }
    let mut out = Vec::with_capacity(frames as usize);
    for f in 0..frames as usize {
        if x + h > size {
            x = 0;
            y += row_h;
            row_h = 0;
        }
        if y + h > size {
            atlas.problems.push(format!("{key}: the texture {stem} does not fit in the {size} x {size} atlas (its frames from {f} on are left out)"));
            return (Vec::new(), (x, y, row_h));
        }
        for row in 0..h {
            let src = (row * w + f * h) * 4;
            let dst = ((y + row) * size + x) * 4;
            atlas.rgba[dst..dst + h * 4].copy_from_slice(&img.rgba[src..src + h * 4]);
        }
        let s = size as f32;
        let (u0, u1, v0, v1) = (x as f32 / s, (x + h) as f32 / s, y as f32 / s, (y + h) as f32 / s);
        out.push([u1, u0, v0, v1]);
        x += h;
        row_h = row_h.max(h);
    }
    (out, (x, y, row_h))
}

// ------------------------------------------------------------------------------------------------------------------------- the registry

/// The packs' atmosphere, as `set_packs` read it (biome names not resolved yet: the world's registry is only known in-game).
pub struct Loaded {
    pub generation: u64,
    pub set: AtmosSet,
    pub atlas: Arc<ContentAtlas>,
}

static REGISTRY: RwLock<Option<Arc<Loaded>>> = RwLock::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// [`mc_content::atmos::atmos_key`] of the packs `set_packs` last read (the live re-offer's no-op check).
static KEY: Mutex<Option<String>> = Mutex::new(None);
/// Whether the Deep's dust is replaced anywhere right now (the one predictable branch of `display.rs`).
static DUST_ON: AtomicBool = AtomicBool::new(false);
static DUST_BIOMES: RwLock<Vec<u32>> = RwLock::new(Vec::new());
static F3_LINE: Mutex<String> = Mutex::new(String::new());

/// The atmosphere of a world's packs (called beside `content_entities::set_packs` when the join sync completes, with an empty list on a
/// disconnect). A set without profiles empties the registry.
pub fn set_packs(packs: &[(String, ContentPack)]) {
    // (ATM-6: a live re-offer whose atmosphere is the one already loaded changes nothing: no new generation, so the running particles and the fog
    // blend go on, and the atlas is not uploaded again)
    let key = mc_content::atmos::atmos_key(packs.iter().map(|p| &p.1));
    if !take_new_key(&mut KEY.lock().unwrap_or_else(|e| e.into_inner()), key, loaded().is_some()) {
        return;
    }
    // (a rebuilt set: nothing of the old one may still replace the Deep's dust)
    DUST_ON.store(false, Ordering::Relaxed);
    let loaded = load_packs(packs.iter().map(|p| &p.1));
    if let Some(l) = &loaded {
        for p in l.set.problems.iter().chain(&l.atlas.problems) {
            eprintln!("[client] atmosphere: {p}");
        }
        eprintln!("[client] atmosphere: {} profile(s), {} emitter(s)", l.set.profiles.len(), l.set.emitters.len());
    }
    *REGISTRY.write().unwrap_or_else(|e| e.into_inner()) = loaded;
}

/// Whether `key` is a new atmosphere for a registry that is (`have`) or is not holding one; `last` takes it when it is.
fn take_new_key(last: &mut Option<String>, key: Option<String>, have: bool) -> bool {
    if *last == key && key.is_some() == have {
        return false;
    }
    *last = key;
    true
}

/// The atmosphere of some packs, or `None` when they bring no profile.
pub fn load_packs<'a>(packs: impl IntoIterator<Item = &'a ContentPack>) -> Option<Arc<Loaded>> {
    let set = AtmosSet::from_packs(packs);
    if set.is_empty() {
        return None;
    }
    let atlas = build_atlas(&set);
    Some(Arc::new(Loaded { generation: GENERATION.fetch_add(1, Ordering::Relaxed) + 1, set, atlas: Arc::new(atlas) }))
}

fn loaded() -> Option<Arc<Loaded>> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The F3 line of the atmosphere, if there is one to show.
pub fn f3_line() -> Option<String> {
    let l = F3_LINE.lock().unwrap_or_else(|e| e.into_inner());
    (!l.is_empty()).then(|| l.clone())
}

fn set_f3(line: String) {
    *F3_LINE.lock().unwrap_or_else(|e| e.into_inner()) = line;
}

use mc_core::atmos_world::biome_at;

/// Whether the Deep's vanilla void dust (`depthsuspend`) is switched off at the cell: false at once unless the master is on, the atmosphere's
/// particles are drawn and a profile with `replaces_void_dust` covers the cell's biome (decision 6).
pub fn replaces_dust_at(w: &World, x: i32, y: i32, z: i32) -> bool {
    if !DUST_ON.load(Ordering::Relaxed) {
        return false;
    }
    dust_replaced(&DUST_BIOMES.read().unwrap_or_else(|e| e.into_inner()), w, x, y, z)
}

/// Whether the biome of the cell is one of `ids` (sorted).
fn dust_replaced(ids: &[u32], w: &World, x: i32, y: i32, z: i32) -> bool {
    ids.binary_search(&biome_at(w, x, y, z)).is_ok()
}

/// The biome ids where the vanilla dust is replaced: the biomes of the profiles that say `replaces_void_dust`, as far as such a profile is the
/// one that applies there (a later profile without the flag takes a shared biome). Sorted.
fn dust_ids(set: &AtmosSet) -> Vec<u32> {
    let mut ids: Vec<u32> = Vec::new();
    for (pi, p) in set.profiles.iter().enumerate() {
        if p.def.replaces_void_dust {
            ids.extend(p.biome_ids.iter().copied().filter(|id| set.profile_for_biome(*id) == Some(pi)));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

// --------------------------------------------------------------------------------------------------------------------------- the adapter

/// The client's chunks as the simulation sees them (the adapter the World Studio's preview shares).
pub use mc_core::atmos_world::WorldAtmos as ClientAtmosWorld;

/// The shared wind in blocks per tick (x, z): a slow drift that is a pure function of the clock (no random), stronger in rain and a storm.
pub fn wind(time: i64, weather: Weather) -> [f32; 2] {
    mc_content::atmos::sim::shared_wind(time, weather)
}

fn weather_of(w: &World) -> Weather {
    let (rain, thunder) = (w.weather.rain, w.weather.thunder);
    if thunder * rain > 0.9 {
        Weather::Thunder
    } else if rain > 0.2 {
        Weather::Rain
    } else {
        Weather::Clear
    }
}

/// The vanilla names (and the band biomes' titles) of ids 0 to 255, normalised, the first id winning a duplicate (an unregistered id reads as
/// plains, so `plains` stays id 1).
pub fn biome_names(w: &World) -> BTreeMap<String, u32> {
    let mut m = BTreeMap::new();
    for id in 0..=255i32 {
        m.entry(normalize_biome_name(w.biome_for_id(id).name)).or_insert(id as u32);
    }
    m
}

// ------------------------------------------------------------------------------------------------------------------------------- the draw

/// One content particle of the frame, ready for the particle pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentParticle {
    /// Relative to the camera.
    pub pos: [f32; 3],
    pub half: f32,
    pub uv: [f32; 4],
    pub color: [u8; 4],
    /// The lightmap coordinate (`sky << 20 | block << 4`).
    pub light: i32,
    pub rot: f32,
    pub sheet: Sheet,
    pub additive: bool,
}

/// What the sink gets: the frame's content particles (alpha ones first, additive ones last) and the atlas they sample. (Only the Vulkan sink reads it.)
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub struct ContentBatch<'a> {
    pub view: crate::particles::fx::ViewVectors,
    pub particles: &'a [ContentParticle],
    /// (generation, atlas): the sink uploads the image when the generation changed.
    pub atlas: Option<(u64, &'a ContentAtlas)>,
}

/// The colour a tint multiplies a sprite with.
pub fn tint_rgb(tint: Tint, w: &World, colors: &crate::render_world::Colormaps, biome_fog: [f32; 3], x: i32, y: i32, z: i32) -> [f32; 3] {
    let unpack = |c: i32| [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0];
    let biome = || {
        let id = biome_at(w, x, y, z);
        (id != u32::MAX).then(|| w.biome_for_id(id as i32))
    };
    match tint {
        Tint::None => [1.0; 3],
        Tint::BiomeGrass => biome().map_or([1.0; 3], |b| unpack(colors.grass_color(b))),
        Tint::BiomeFoliage => biome().map_or([1.0; 3], |b| unpack(colors.foliage_color(b))),
        // (water has no per-biome colour in the port's biome table: the default water blue)
        Tint::BiomeWater => unpack(0x3F76E4),
        Tint::BiomeFog => biome_fog,
    }
}

// --------------------------------------------------------------------------------------------------------------------------- the client

/// What a tick needs of the game.
pub struct TickInput<'a> {
    pub world: &'a World,
    pub cam: [f64; 3],
    pub light: &'a dyn Fn(i32, i32, i32) -> i32,
    /// The player's entity id (part of the per-client seed).
    pub entity_id: i32,
}

/// The seed of the simulation: `MC_ATMOS_SEED` (the shots and benches pin it), else per client from the clock and the entity id.
fn seed(entity_id: i32) -> u64 {
    if let Some(s) = std::env::var("MC_ATMOS_SEED").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
        return s;
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    nanos ^ (u64::from(entity_id as u32) << 32 | 0x9E37_79B9)
}

/// The per-game state of the atmosphere (one in `Game`): the resolved set, the profile blend, the simulation and the fog blender.
pub struct AtmosClient {
    loaded: Option<Arc<Loaded>>,
    /// The loaded set with the biome names resolved against this world.
    set: Option<Arc<AtmosSet>>,
    resolved_bands: u64,
    blend: BlendState,
    sim: AtmosSim,
    fog: FogBlender,
    guard: CpuGuard,
    started: bool,
    last_cam: [f64; 3],
    last_dim: i32,
    env: Env,
    dust_published: bool,
    /// The last line the client log got about running / not running (each state once).
    logged: Option<bool>,
    /// The fog the profiles around the camera ask for this tick and the tick before (ATM-3: the Simple tier reads them, `fog_params` is `None` while
    /// `atmos_fog` is off).
    pub fog_params: Option<FogParams>,
    prev_fog_params: Option<FogParams>,
    /// ATM-4: the Full tier runs (the setting resolved on the Vulkan renderer): the shaders draw the haze, `simple_fog` only tints the fog colour and the sky.
    full: bool,
    /// ATM-4: how far the haze's noise has drifted (blocks; speed and the shared wind, summed per tick) and the value a tick ago, for the frame's blend.
    drift: [f64; 3],
    prev_drift: [f64; 3],
}

/// What the Full tier hands the renderer once a frame: the blended haze, the camera and the drift of the noise (`render_vk::atmos` turns it into the shaders' block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullFrame {
    pub fog: FogParams,
    /// The camera's world position (the eye; third person included).
    pub cam: [f64; 3],
    pub drift: [f64; 3],
    /// The world model-view matrix (column major), as the camera was set up.
    pub modelview: [f32; 16],
}

impl Default for AtmosClient {
    fn default() -> Self {
        AtmosClient {
            loaded: None,
            set: None,
            resolved_bands: 0,
            blend: BlendState::default(),
            sim: AtmosSim::new(0, Quality::Off),
            fog: FogBlender::default(),
            guard: CpuGuard::default(),
            started: false,
            last_cam: [0.0; 3],
            last_dim: 0,
            env: Env::default(),
            dust_published: false,
            logged: None,
            fog_params: None,
            prev_fog_params: None,
            full: false,
            drift: [0.0; 3],
            prev_drift: [0.0; 3],
        }
    }
}

impl AtmosClient {
    /// Whether the simulation is running (it has a set and a quality above Off).
    pub fn active(&self) -> bool {
        self.set.is_some() && self.sim.quality() != Quality::Off
    }

    /// Nothing is loaded or published: a tick with the master off has nothing to undo.
    pub fn idle(&self) -> bool {
        self.set.is_none() && self.loaded.is_none() && !self.dust_published
    }

    /// The game left its world: everything off (the registry may still hold the packs).
    pub fn stop(&mut self) {
        self.deactivate();
    }

    #[cfg(test)]
    pub fn stats(&self) -> mc_content::atmos::sim::Stats {
        self.sim.stats
    }

    /// Everything off: no particles, no state, the Deep's dust is vanilla's again. Cheap when already off.
    fn deactivate(&mut self) {
        if self.dust_published {
            DUST_ON.store(false, Ordering::Relaxed);
            self.dust_published = false;
        }
        if self.set.is_some() || self.loaded.is_some() {
            self.set = None;
            self.loaded = None;
            self.sim.clear();
            self.sim.set_quality(Quality::Off);
            self.blend = BlendState::default();
            self.fog = FogBlender::default();
            self.fog_params = None;
            self.prev_fog_params = None;
            self.started = false;
            set_f3(String::new());
        }
    }

    /// The set of the loaded packs resolved against this world's biomes. The simulation is cleared: its emitter indices belong to the old set.
    fn rebuild(&mut self, loaded: Arc<Loaded>, w: &World, first: bool) {
        let mut set = loaded.set.clone();
        // (the problems of the pack are logged by `set_packs`; resolving adds the unknown biome names)
        let before = set.problems.len();
        let names = biome_names(w);
        set.resolve_biomes(|n| names.get(&normalize_biome_name(n)).copied());
        if first {
            for p in &set.problems[before..] {
                eprintln!("[client] atmosphere: {p}");
            }
        }
        eprintln!("[client] atmosphere: running, {} of {} profile(s) have a biome in this world", set.profiles.iter().filter(|p| !p.biome_ids.is_empty()).count(), set.profiles.len());
        self.logged = Some(true);
        self.sim.clear();
        self.started = false;
        // (the fade states are keyed by profile index: the new set's profile N must not start from the old profile N's)
        self.fog = FogBlender::default();
        self.fog_params = None;
        self.prev_fog_params = None;
        self.resolved_bands = mc_core::client_bands::generation();
        self.loaded = Some(loaded);
        self.set = Some(Arc::new(set));
        self.dust_published = false;
    }

    /// One client tick (20 Hz), after the vanilla particles'. Off (the default) it is one comparison and returns.
    pub fn tick(&mut self, opts: AtmosOptions, native: bool, input: &TickInput) {
        let quality = if opts.on { quality_for(opts.particles, &device_type(), native) } else { Quality::Off };
        let fog_on = opts.on && opts.fog.simple();
        self.full = fog_on && opts.fog.tier(crate::vk_backend::fog_curve_active(), &device_type()) == FogTier::Full;
        if opts.on && quality == Quality::Off && !fog_on && self.logged != Some(false) && self::loaded().is_some() {
            self.logged = Some(false);
            eprintln!("[client] atmosphere: not drawn ({})", if native { "atmos_particles is off, or auto on a device without a GPU class" } else { "it needs the Vulkan renderer's native particle pass" });
        }
        let loaded = if quality == Quality::Off && !fog_on { None } else { loaded() };
        self.tick_with(quality, fog_on, loaded, input);
    }

    /// [`tick`](Self::tick) with the quality, the fog switch and the loaded packs given (the registry is a process-wide static; the tests hand theirs in).
    fn tick_with(&mut self, quality: Quality, fog_on: bool, loaded: Option<Arc<Loaded>>, input: &TickInput) {
        let particles = quality != Quality::Off;
        let Some(loaded) = loaded.filter(|_| particles || fog_on) else {
            self.deactivate();
            return;
        };
        let w = input.world;
        let new_pack = self.loaded.as_ref().is_none_or(|l| l.generation != loaded.generation);
        if new_pack || self.resolved_bands != mc_core::client_bands::generation() {
            self.rebuild(loaded, w, new_pack);
        }
        let Some(set) = self.set.clone() else { return };
        if self.sim.quality() != quality {
            if self.sim.quality() == Quality::Off {
                // (first start of a run: the seed is per client)
                self.sim = AtmosSim::new(seed(input.entity_id), quality);
            } else {
                self.sim.set_quality(quality);
            }
        }
        // the Deep's dust: replaced only in the biomes of a profile that says so, and only while the particles are drawn
        if !particles {
            if self.dust_published {
                DUST_ON.store(false, Ordering::Relaxed);
                self.dust_published = false;
            }
        } else if !self.dust_published {
            let ids = dust_ids(&set);
            let on = !ids.is_empty();
            *DUST_BIOMES.write().unwrap_or_else(|e| e.into_inner()) = ids;
            DUST_ON.store(on, Ordering::Relaxed);
            self.dust_published = true;
        }
        let cam = input.cam;
        let adapter = ClientAtmosWorld { w, light: input.light };
        let (cx, cy, cz) = (cam[0].floor() as i32, cam[1].floor() as i32, cam[2].floor() as i32);
        let weather = weather_of(w);
        let time = w.day_time;
        let biome_fog = w
            .band_id_at(cx, cy, cz)
            .and_then(mc_core::client_bands::get)
            .filter(|b| b.fog != 0)
            .map_or(Env::default().biome_fog, |b| [((b.fog >> 16) & 255) as f32 / 255.0, ((b.fog >> 8) & 255) as f32 / 255.0, (b.fog & 255) as f32 / 255.0]);
        self.env = Env { time: time.rem_euclid(24000) as u32, weather, dimension: w.dimension, wind: wind(time, weather), cold: adapter.cold(cx, cy, cz), biome_fog };
        let teleported = self.started && (cam[0] - self.last_cam[0]).abs().max((cam[2] - self.last_cam[2]).abs()).max((cam[1] - self.last_cam[1]).abs()) > 32.0;
        let snap = !self.started || self.last_dim != w.dimension || teleported;
        let targets = target_weights(&set, &adapter, cam);
        if snap {
            self.sim.clear();
            self.blend.snap(&targets);
        } else {
            self.blend.step(&targets);
        }
        self.started = true;
        self.last_cam = cam;
        self.last_dim = w.dimension;
        if particles {
            let t0 = Instant::now();
            self.sim.tick(&set, self.blend.weights(), &self.env, &adapter, cam);
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            self.sim.set_rate_scale(self.guard.observe(ms));
        }
        self.prev_fog_params = self.fog_params;
        self.fog_params = if fog_on { self.fog.update(&set, self.blend.weights(), &self.env, 0.05) } else { None };
        if snap {
            self.prev_fog_params = self.fog_params;
        }
        // (ATM-4: the noise drifts with its own speed along +x and with the shared wind, a displacement per tick; it keeps going while the haze is faded out)
        self.prev_drift = self.drift;
        if let Some(p) = self.fog_params.as_ref() {
            self.drift[0] += f64::from(p.noise_speed) * 0.05 + f64::from(self.env.wind[0] * p.noise_wind);
            self.drift[2] += f64::from(self.env.wind[1] * p.noise_wind);
        }
        set_f3(self.f3_text(&set, particles));
    }

    fn f3_text(&self, set: &AtmosSet, particles: bool) -> String {
        if set.is_empty() {
            return String::new();
        }
        let weights: Vec<String> = self.blend.weights().iter().filter_map(|&(pi, w)| set.profiles.get(pi).map(|p| format!("{} {w:.2}", p.key))).collect();
        let weights = if weights.is_empty() { "none".to_string() } else { weights.join(" / ") };
        let fog = self.fog_params.as_ref().map_or(String::new(), |f| format!(" | fog {:.3}", f.density));
        if !particles {
            return format!("Atmos: {weights}{fog}");
        }
        let s = self.sim.stats;
        format!("Atmos: {weights} | {}/{} (+{} -{}) x{:.2}{fog}", s.alive_cost, self.sim.quality().budget().alive, s.spawned_last, s.refused_last, self.guard.scale())
    }

    /// The Simple fog tier for the camera at height `cam_y` on top of the game's fog end `far` (ATM-3), between two ticks at `partial`. `None`: no
    /// profile fog here (the master or `atmos_fog` off, no pack, no fog block at the camera): the game's fog is then untouched.
    pub fn simple_fog(&self, partial: f32, cam_y: f64, far: f32) -> Option<mc_content::atmos::fog::SimpleFog> {
        let p = mc_content::atmos::fog::lerp_params(self.prev_fog_params.as_ref(), self.fog_params.as_ref(), partial)?;
        if self.full {
            // (ATM-4: the shaders do the haze; the game's fog colour and the sky take its tint, and the fog's end stays where the game put it)
            return Some(mc_content::atmos::fog::full_tint(&p, cam_y as f32, far));
        }
        Some(mc_content::atmos::fog::simple_tier(&p, cam_y as f32, far))
    }

    /// ATM-7: the haze colour of the profiles around the camera, between two ticks at `partial`, for tinting the light shafts. `None`: no profile fog here
    /// (the master or `atmos_fog` off, no pack, no fog block at the camera).
    pub fn shaft_tint(&self, partial: f32) -> Option<[f32; 3]> {
        mc_content::atmos::fog::lerp_params(self.prev_fog_params.as_ref(), self.fog_params.as_ref(), partial).map(|p| p.color)
    }

    /// Whether the Full tier runs now (the renderer's block is worth building).
    pub fn full_active(&self) -> bool {
        self.full
    }

    /// The Full tier's frame between two ticks at `partial`: the blended haze, the camera and the noise's drift. `None`: the Full tier is not running, or no
    /// profile's fog is on at the camera (the renderer then gets no block and every shader skips the part).
    pub fn full_frame(&self, partial: f32, cam: [f64; 3], modelview: [f32; 16]) -> Option<FullFrame> {
        if !self.full {
            return None;
        }
        let fog = mc_content::atmos::fog::lerp_params(self.prev_fog_params.as_ref(), self.fog_params.as_ref(), partial)?;
        let t = f64::from(partial.clamp(0.0, 1.0));
        let drift = std::array::from_fn(|i| self.prev_drift[i] + (self.drift[i] - self.prev_drift[i]) * t);
        Some(FullFrame { fog, cam, drift, modelview })
    }

    /// The frame's draw list: the simulation's particles at `partial`, tinted and lit, alpha ones first. Nothing while the atmosphere is not
    /// active. `view_cull` drops particles whose quad lies wholly outside the view (no pixel changes).
    pub fn draw_list(
        &self,
        partial: f32,
        cam: (f64, f64, f64),
        world: &World,
        colors: &crate::render_world::Colormaps,
        light: &dyn Fn(i32, i32, i32) -> i32,
        view_cull: Option<&crate::frustum::Frustum>,
    ) -> Vec<ContentParticle> {
        let (Some(set), Some(loaded)) = (self.set.as_ref(), self.loaded.as_ref()) else { return Vec::new() };
        if self.sim.quality() == Quality::Off {
            return Vec::new();
        }
        let atlas = &loaded.atlas;
        let mut out = Vec::new();
        for inst in self.sim.instances(set, partial) {
            let Some(sprites) = atlas.sprites.get(inst.emitter) else { continue };
            let Some(uv) = sprites.frames.get(inst.frame as usize).or(sprites.frames.last()) else { continue };
            let rel = [(inst.pos[0] - cam.0) as f32, (inst.pos[1] - cam.1) as f32, (inst.pos[2] - cam.2) as f32];
            if let Some(f) = view_cull {
                // (a turned quad reaches 1.42 times its half size; the box is the cube round it)
                let r = f64::from(inst.half_size) * 1.5;
                let p = [f64::from(rel[0]), f64::from(rel[1]), f64::from(rel[2])];
                if !f.contains([p[0] - r, p[1] - r, p[2] - r], [p[0] + r, p[1] + r, p[2] + r]) {
                    continue;
                }
            }
            let (bx, by, bz) = (inst.pos[0].floor() as i32, inst.pos[1].floor() as i32, inst.pos[2].floor() as i32);
            let tint = tint_rgb(inst.tint, world, colors, self.env.biome_fog, bx, by, bz);
            let packed = if inst.emissive { 0x00F0_00F0 } else { light(bx, by, bz) };
            let c = |v: f32| ((v * 255.0) as i32).clamp(0, 255) as u8;
            out.push(ContentParticle {
                pos: rel,
                half: inst.half_size,
                uv: *uv,
                color: [c(inst.color[0] * tint[0]), c(inst.color[1] * tint[1]), c(inst.color[2] * tint[2]), c(inst.color[3])],
                light: packed,
                rot: inst.rot,
                sheet: sprites.sheet,
                additive: inst.additive,
            });
        }
        // alpha first, additive last (a stable sort keeps each group's order)
        out.sort_by_key(|p| p.additive);
        out
    }

    /// The atlas and its generation, for the sink.
    pub fn atlas(&self) -> Option<(u64, Arc<ContentAtlas>)> {
        self.loaded.as_ref().map(|l| (l.generation, Arc::clone(&l.atlas)))
    }
}

#[cfg(test)]
mod tests;
