//! The data of the `particles/`, `atmosphere/` and `textures/particle/` sections (ATM-1): one emitter per `particles/<name>.json`, one profile (where it
//! applies, which emitters, which fog) per `atmosphere/<name>.json`. Parsing refuses unknown fields (a typo is an error that says which field) and
//! [`EmitterDef::validate`] / [`ProfileDef::validate`] give the first thing wrong, in words, with the allowed range.

use serde::{Deserialize, Serialize};

use crate::pack::valid_item_name;

/// The `format` of the JSON files this code writes (a newer one is refused with a message).
pub const FORMAT: u32 = 1;
pub const MAX_EMITTER_JSON: usize = 32 << 10;
pub const MAX_PROFILE_JSON: usize = 64 << 10;
/// Keys of a curve or a gradient.
pub const MAX_KEYS: usize = 4;
pub const MAX_LIFETIME: u32 = 600;
pub const MAX_RADIUS: f32 = 32.0;
pub const MAX_FRAMES: u32 = 16;
pub const MAX_RATE: f32 = 400.0;
/// The most emitters one profile lists.
pub const MAX_PROFILE_EMITTERS: usize = 8;
pub const MAX_PROFILE_BIOMES: usize = 256;
/// A particle strip's frame side, in pixels.
pub const FRAME_PX: std::ops::RangeInclusive<u32> = 8..=32;
/// The most vanilla `particles.png` frame index (a 16 x 16 sheet).
pub const MAX_VANILLA_FRAME: u32 = 255;

fn bad<T>(m: impl Into<String>) -> Result<T, String> {
    Err(m.into())
}

fn range(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        bad(format!("{what} must be {lo} to {hi} (you gave {v})"))
    }
}

fn pair(what: &str, v: [f32; 2], lo: f32, hi: f32) -> Result<(), String> {
    range(&format!("{what} (low end)"), v[0], lo, hi)?;
    range(&format!("{what} (high end)"), v[1], lo, hi)?;
    if v[0] > v[1] {
        return bad(format!("{what}: the low end ({}) is above the high end ({})", v[0], v[1]));
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------------------------------------ small enums

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FrameMode {
    /// One frame of the strip, chosen when the particle spawns.
    #[default]
    Random,
    /// The strip plays over the particle's life at `fps`.
    OverLife,
}

/// Which colour multiplies the sprite (the renderer resolves it from the biome at the particle).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    #[default]
    None,
    BiomeGrass,
    BiomeFoliage,
    BiomeWater,
    BiomeFog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    #[default]
    Alpha,
    Additive,
}

/// Where a particle spawns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// A random air cell within `radius` of the camera (as vanilla's `randomDisplayTick`).
    #[default]
    Air,
    /// The top of a random column (the heightmap), plus `offset` blocks.
    Surface,
    /// An air cell with a solid block at most 4 above it (spores, drips).
    Ceiling,
    /// A water cell.
    Water,
    /// An air cell right under a leaf block (falling leaves).
    Leaves,
    /// A slab `height` blocks above the camera, only where the sky is open (flurries, ash fall).
    Sky,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum LightSource {
    /// The brighter of sky and block light.
    #[default]
    Any,
    Sky,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Collide {
    #[default]
    None,
    /// The particle ends when it enters a solid cell (a cell test, cheap).
    Die,
}

/// The time of day: day 0..12000, dusk 12000..13800, night 13800..22200, dawn 22200..24000 (ticks of the day).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TimeCond {
    #[default]
    Any,
    Day,
    Night,
    DuskDawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum WeatherCond {
    #[default]
    Any,
    Clear,
    /// Rain or a thunderstorm.
    Rain,
    Thunder,
    /// Rain or a thunderstorm where the biome is cold (it snows there).
    Snow,
}

/// Where the world is now (the same for every emitter): the shared wind and the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Thunder,
}

/// The conditions of an emitter or a fog volume.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct When {
    pub time: TimeCond,
    pub weather: WeatherCond,
    /// The absolute y range of the spawn cell (min, max).
    pub y: Option<[i32; 2]>,
    /// How far below the surface (the heightmap) the spawn cell is (min, max; negative = above it).
    pub depth_below_surface: Option<[i32; 2]>,
    /// The dimension id (0 overworld, -1 nether, 1 end); none = any.
    pub dimension: Option<i32>,
}

impl When {
    pub fn validate(&self, what: &str) -> Result<(), String> {
        for (n, r, lim) in [("y", self.y, (-1024, 4096)), ("depth_below_surface", self.depth_below_surface, (-4096, 4096))] {
            if let Some([lo, hi]) = r {
                if lo > hi {
                    return bad(format!("{what} when.{n}: the low end ({lo}) is above the high end ({hi})"));
                }
                if lo < lim.0 || hi > lim.1 {
                    return bad(format!("{what} when.{n} must be within {} to {}", lim.0, lim.1));
                }
            }
        }
        if let Some(d) = self.dimension {
            if !(-1..=1).contains(&d) {
                return bad(format!("{what} when.dimension must be -1, 0 or 1"));
            }
        }
        Ok(())
    }

    pub fn time_ok(&self, time: u32) -> bool {
        let t = time % 24000;
        match self.time {
            TimeCond::Any => true,
            TimeCond::Day => t < 12000,
            TimeCond::Night => (13800..22200).contains(&t),
            TimeCond::DuskDawn => (12000..13800).contains(&t) || t >= 22200,
        }
    }

    /// `cold`: whether it snows rather than rains where this is asked (the spawn cell, or the camera for a fog).
    pub fn weather_ok(&self, w: Weather, cold: bool) -> bool {
        match self.weather {
            WeatherCond::Any => true,
            WeatherCond::Clear => w == Weather::Clear,
            WeatherCond::Rain => w != Weather::Clear,
            WeatherCond::Thunder => w == Weather::Thunder,
            WeatherCond::Snow => w != Weather::Clear && cold,
        }
    }

    pub fn dimension_ok(&self, dim: i32) -> bool {
        self.dimension.is_none_or(|d| d == dim)
    }

    /// Whether the spawn cell at `y` (and `depth` under the surface) passes the cell conditions.
    pub fn cell_ok(&self, y: i32, depth: i32) -> bool {
        self.y.is_none_or(|[lo, hi]| (lo..=hi).contains(&y)) && self.depth_below_surface.is_none_or(|[lo, hi]| (lo..=hi).contains(&depth))
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ curves

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveKey {
    /// 0 to 1 over the particle's life.
    pub t: f32,
    pub v: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorKey {
    pub t: f32,
    /// RGBA, each 0 to 1.
    pub color: [f32; 4],
}

fn check_keys<'a>(what: &str, ts: impl Iterator<Item = f32> + 'a) -> Result<(), String> {
    let ts: Vec<f32> = ts.collect();
    if ts.len() > MAX_KEYS {
        return bad(format!("{what} has {} keys; at most {MAX_KEYS}", ts.len()));
    }
    let mut last = -1.0f32;
    for (i, t) in ts.iter().enumerate() {
        if !t.is_finite() || !(0.0..=1.0).contains(t) {
            return bad(format!("{what} key {}: t must be 0 to 1", i + 1));
        }
        if *t <= last {
            return bad(format!("{what} key {}: t must be above the key before", i + 1));
        }
        last = *t;
    }
    Ok(())
}

/// The value of a piecewise linear curve at `t` (holds the first / last key outside them); `default` for no keys.
pub fn curve_at(keys: &[CurveKey], t: f32, default: f32) -> f32 {
    let Some(first) = keys.first() else { return default };
    if t <= first.t {
        return first.v;
    }
    for w in keys.windows(2) {
        if t <= w[1].t {
            let k = (t - w[0].t) / (w[1].t - w[0].t).max(1e-6);
            return w[0].v + (w[1].v - w[0].v) * k;
        }
    }
    keys[keys.len() - 1].v
}

/// The colour of a gradient at `t`; white for no keys.
pub fn gradient_at(keys: &[ColorKey], t: f32) -> [f32; 4] {
    let Some(first) = keys.first() else { return [1.0; 4] };
    if t <= first.t {
        return first.color;
    }
    for w in keys.windows(2) {
        if t <= w[1].t {
            let k = (t - w[0].t) / (w[1].t - w[0].t).max(1e-6);
            let mut out = [0.0; 4];
            for (i, o) in out.iter_mut().enumerate() {
                *o = w[0].color[i] + (w[1].color[i] - w[0].color[i]) * k;
            }
            return out;
        }
    }
    keys[keys.len() - 1].color
}

// ------------------------------------------------------------------------------------------------------------------------------ the emitter

/// Gradient noise that pushes a particle around (CPU, a 3D value-noise vector field).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Turbulence {
    /// Blocks per tick at most (0 = off).
    pub strength: f32,
    /// Blocks per noise cell.
    pub scale: f32,
    /// How fast the field moves, in blocks per second.
    pub speed: f32,
}

impl Default for Turbulence {
    fn default() -> Self {
        Turbulence { strength: 0.0, scale: 8.0, speed: 1.0 }
    }
}

/// One emitter: `particles/<name>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmitterDef {
    pub format: u32,
    /// The title in the Studio.
    pub name: String,
    // look
    /// `vanilla:<n>` (a frame of the game's `particles.png`) or the file stem of `textures/particle/<stem>.png`.
    pub sprite: String,
    /// How many frames the sprite has (a strip of squares, or consecutive `particles.png` frames).
    pub frames: u32,
    pub frame_mode: FrameMode,
    /// Frames per second for `over_life`.
    pub fps: f32,
    /// Edge length in blocks (min, max); at most 1.
    pub size: [f32; 2],
    /// A multiplier of the size over the life (no keys = 1).
    pub size_over_life: Vec<CurveKey>,
    /// RGBA over the life (no keys = opaque white).
    pub color_over_life: Vec<ColorKey>,
    pub tint: Tint,
    pub blend: Blend,
    /// Full-bright, as vanilla's lit layer.
    pub emissive: bool,
    // life
    /// Ticks (min, max), at most [`MAX_LIFETIME`].
    pub lifetime: [u32; 2],
    pub fade_in: u32,
    pub fade_out: u32,
    // spawn
    /// Particles per second at full weight.
    pub rate: f32,
    pub area: Area,
    /// Blocks around the camera the spawn cells are picked in, at most [`MAX_RADIUS`].
    pub radius: f32,
    /// `sky`: how far above the camera the slab is.
    pub height: f32,
    /// `surface`: blocks above the top of the column.
    pub offset: f32,
    /// The light level of the spawn cell (min, max), 0 to 15.
    pub light: [u8; 2],
    pub light_source: LightSource,
    // motion
    /// Blocks per tick (min xyz, max xyz); each particle draws between them.
    pub velocity: [[f32; 3]; 2],
    /// Blocks per tick squared, downwards (negative rises).
    pub gravity: f32,
    /// Multiplier of the velocity per tick (1 = none, vanilla uses 0.98).
    pub drag: f32,
    /// The share of the world's wind vector this particle takes.
    pub wind: f32,
    pub turbulence: Turbulence,
    /// Degrees per tick.
    pub spin: f32,
    pub collide: Collide,
    // when
    pub when: When,
}

impl Default for EmitterDef {
    fn default() -> Self {
        EmitterDef {
            format: FORMAT,
            name: String::new(),
            sprite: "vanilla:0".into(),
            frames: 1,
            frame_mode: FrameMode::Random,
            fps: 8.0,
            size: [0.1, 0.2],
            size_over_life: Vec::new(),
            color_over_life: Vec::new(),
            tint: Tint::None,
            blend: Blend::Alpha,
            emissive: false,
            lifetime: [40, 80],
            fade_in: 0,
            fade_out: 0,
            rate: 4.0,
            area: Area::Air,
            radius: 16.0,
            height: 16.0,
            offset: 0.0,
            light: [0, 15],
            light_source: LightSource::Any,
            velocity: [[0.0; 3]; 2],
            gravity: 0.0,
            drag: 1.0,
            wind: 0.0,
            turbulence: Turbulence::default(),
            spin: 0.0,
            collide: Collide::None,
            when: When::default(),
        }
    }
}

/// A sprite reference, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpriteRef {
    /// The first of the frames in the game's `particles.png`.
    Vanilla(u32),
    /// `textures/particle/<stem>.png`.
    Pack(String),
}

impl EmitterDef {
    pub fn parse(bytes: &[u8]) -> Result<EmitterDef, String> {
        if bytes.len() > MAX_EMITTER_JSON {
            return bad(format!("the emitter file is {} bytes (the limit is {MAX_EMITTER_JSON})", bytes.len()));
        }
        let def: EmitterDef = serde_json::from_slice(bytes).map_err(|e| format!("not an emitter file: {e}"))?;
        if def.format > FORMAT {
            return bad(format!("emitter format {} was made by a newer version of the game (this one reads up to {FORMAT})", def.format));
        }
        def.validate()?;
        Ok(def)
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("an emitter def serialises");
        s.push('\n');
        s
    }

    pub fn sprite_ref(&self) -> Result<SpriteRef, String> {
        if let Some(n) = self.sprite.strip_prefix("vanilla:") {
            let n: u32 = n.parse().map_err(|_| format!("the sprite \"{}\" must be vanilla:0 to vanilla:{MAX_VANILLA_FRAME}", self.sprite))?;
            if n > MAX_VANILLA_FRAME {
                return bad(format!("the sprite \"{}\" must be vanilla:0 to vanilla:{MAX_VANILLA_FRAME}", self.sprite));
            }
            Ok(SpriteRef::Vanilla(n))
        } else if valid_item_name(&self.sprite) {
            Ok(SpriteRef::Pack(self.sprite.clone()))
        } else {
            bad(format!("the sprite \"{}\" must be vanilla:<frame> or a texture name (1 to 64 characters of a-z 0-9 _ -)", self.sprite))
        }
    }

    /// The first thing wrong, in words.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.chars().count() > 48 || self.name.chars().any(char::is_control) {
            return bad("the name must be at most 48 characters, no control characters");
        }
        if !(1..=MAX_FRAMES).contains(&self.frames) {
            return bad(format!("frames must be 1 to {MAX_FRAMES}"));
        }
        if let SpriteRef::Vanilla(n) = self.sprite_ref()? {
            if n + self.frames > MAX_VANILLA_FRAME + 1 {
                return bad(format!("vanilla:{n} with {} frames runs past the end of particles.png", self.frames));
            }
        }
        range("fps", self.fps, 0.1, 60.0)?;
        pair("size", self.size, 0.01, 1.0)?;
        check_keys("size_over_life", self.size_over_life.iter().map(|k| k.t))?;
        if let Some(k) = self.size_over_life.iter().find(|k| !k.v.is_finite() || !(0.0..=4.0).contains(&k.v)) {
            return bad(format!("size_over_life: the multiplier {} must be 0 to 4", k.v));
        }
        check_keys("color_over_life", self.color_over_life.iter().map(|k| k.t))?;
        if let Some(k) = self.color_over_life.iter().find(|k| k.color.iter().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))) {
            return bad(format!("color_over_life: the colour {:?} must have every channel 0 to 1", k.color));
        }
        if self.lifetime[0] < 1 || self.lifetime[1] > MAX_LIFETIME || self.lifetime[0] > self.lifetime[1] {
            return bad(format!("lifetime must be 1 to {MAX_LIFETIME} ticks, the low end not above the high end"));
        }
        if self.fade_in > MAX_LIFETIME || self.fade_out > MAX_LIFETIME {
            return bad(format!("fade_in and fade_out must be 0 to {MAX_LIFETIME} ticks"));
        }
        range("rate", self.rate, 0.0, MAX_RATE)?;
        range("radius", self.radius, 1.0, MAX_RADIUS)?;
        range("height", self.height, 1.0, MAX_RADIUS)?;
        range("offset", self.offset, -16.0, 64.0)?;
        if self.light[0] > self.light[1] || self.light[1] > 15 {
            return bad("light must be 0 to 15, the low end not above the high end");
        }
        for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
            pair(&format!("velocity.{axis}"), [self.velocity[0][i], self.velocity[1][i]], -2.0, 2.0)?;
        }
        range("gravity", self.gravity, -0.1, 0.1)?;
        range("drag", self.drag, 0.5, 1.0)?;
        range("wind", self.wind, 0.0, 2.0)?;
        range("turbulence.strength", self.turbulence.strength, 0.0, 0.5)?;
        range("turbulence.scale", self.turbulence.scale, 0.5, 64.0)?;
        range("turbulence.speed", self.turbulence.speed, 0.0, 16.0)?;
        range("spin", self.spin, -45.0, 45.0)?;
        self.when.validate("the emitter's")?;
        Ok(())
    }

    /// The most half-size a particle of this emitter reaches, in blocks (the fill guard: at most 0.5).
    pub fn max_half_size(&self) -> f32 {
        let mult = self.size_over_life.iter().map(|k| k.v).fold(1.0f32, f32::max);
        (self.size[1] * mult * 0.5).min(0.5)
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the fog volume

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FogColor {
    Rgb([f32; 3]),
    /// `"biome_fog"`: the fog colour of the biome at the camera.
    Named(String),
}

impl FogColor {
    pub fn is_biome(&self) -> bool {
        matches!(self, FogColor::Named(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FogNoise {
    /// How much the density swings, 0 to 1.
    pub amount: f32,
    /// Blocks per noise cell.
    pub scale: f32,
    /// Blocks per second the noise moves.
    pub speed: f32,
    /// The share of the world's wind that moves it.
    pub wind: f32,
}

impl Default for FogNoise {
    fn default() -> Self {
        FogNoise { amount: 0.0, scale: 16.0, speed: 1.0, wind: 0.0 }
    }
}

/// The fog volume of a profile (section 3 of the plan).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FogDef {
    pub color: FogColor,
    /// Optical density per block at `base_y`.
    pub density: f32,
    pub base_y: f32,
    /// Exponential height falloff: density x exp(-falloff x (y - base_y)); 0 = uniform haze.
    pub falloff: f32,
    /// Blocks of clear air before the haze.
    pub start: f32,
    pub noise: FogNoise,
    /// How far the sky's horizon takes the haze colour, 0 to 1.
    pub sky_tint: f32,
    pub when: When,
    /// Seconds the volume takes to fade in or out when `when` changes.
    pub fade: f32,
    /// The thickest the haze gets (0.2: always see-through, 1: can hide distant land); the density sets the distance.
    pub max_opacity: f32,
}

impl Default for FogDef {
    fn default() -> Self {
        FogDef {
            color: FogColor::Rgb([0.7, 0.7, 0.7]),
            density: 0.02,
            base_y: 64.0,
            falloff: 0.0,
            start: 0.0,
            noise: FogNoise::default(),
            sky_tint: 0.0,
            when: When::default(),
            fade: 1.0,
            max_opacity: 0.9,
        }
    }
}

impl FogDef {
    pub fn validate(&self) -> Result<(), String> {
        match &self.color {
            FogColor::Rgb(c) => {
                if c.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) {
                    return bad("fog.color must be [r, g, b] with each 0 to 1, or \"biome_fog\"");
                }
            }
            FogColor::Named(n) if n == "biome_fog" => {}
            FogColor::Named(n) => return bad(format!("fog.color \"{n}\" must be [r, g, b] with each 0 to 1, or \"biome_fog\"")),
        }
        range("fog.density", self.density, 0.0, 1.0)?;
        range("fog.base_y", self.base_y, -512.0, 1024.0)?;
        range("fog.falloff", self.falloff, 0.0, 2.0)?;
        range("fog.start", self.start, 0.0, 512.0)?;
        range("fog.noise.amount", self.noise.amount, 0.0, 1.0)?;
        range("fog.noise.scale", self.noise.scale, 1.0, 256.0)?;
        range("fog.noise.speed", self.noise.speed, 0.0, 16.0)?;
        range("fog.noise.wind", self.noise.wind, 0.0, 2.0)?;
        range("fog.sky_tint", self.sky_tint, 0.0, 1.0)?;
        range("fog.fade", self.fade, 0.0, 30.0)?;
        range("fog.max_opacity", self.max_opacity, 0.05, 1.0)?;
        self.when.validate("the fog's")
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the profile

/// A biome name as a profile writes it: vanilla names (`swamp`, `Extreme Hills`), custom ones (`pack:name`), band biomes. 1 to 64 characters of
/// letters, digits, space, `_`, `-`, with one `:` allowed.
pub fn valid_biome_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.matches(':').count() <= 1 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-' | b':')) && !s.starts_with(' ') && !s.ends_with(' ')
}

/// The form biome names are compared in: lower case, spaces as `_` (`Extreme Hills` = `extreme_hills`).
pub fn normalize_biome_name(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace(' ', "_")
}

/// One profile: `atmosphere/<name>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileDef {
    pub format: u32,
    pub name: String,
    /// The biomes it applies to, by name (a region is expanded to its biomes by the Studio).
    pub biomes: Vec<String>,
    /// The emitters (`particles/<name>.json` of the same pack, by name).
    pub emitters: Vec<String>,
    pub fog: Option<FogDef>,
    /// In the Deep (the void's `depthsuspend` dust) this profile switches the vanilla dust off in its biomes (user decision 6: a pack may replace it).
    pub replaces_void_dust: bool,
}

impl Default for ProfileDef {
    fn default() -> Self {
        ProfileDef { format: FORMAT, name: String::new(), biomes: Vec::new(), emitters: Vec::new(), fog: None, replaces_void_dust: false }
    }
}

impl ProfileDef {
    pub fn parse(bytes: &[u8]) -> Result<ProfileDef, String> {
        if bytes.len() > MAX_PROFILE_JSON {
            return bad(format!("the atmosphere file is {} bytes (the limit is {MAX_PROFILE_JSON})", bytes.len()));
        }
        let def: ProfileDef = serde_json::from_slice(bytes).map_err(|e| format!("not an atmosphere file: {e}"))?;
        if def.format > FORMAT {
            return bad(format!("atmosphere format {} was made by a newer version of the game (this one reads up to {FORMAT})", def.format));
        }
        def.validate()?;
        Ok(def)
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a profile def serialises");
        s.push('\n');
        s
    }

    /// The first thing wrong, in words (a profile of no biomes is wrong; a preset template is checked with [`validate_template`](Self::validate_template)).
    pub fn validate(&self) -> Result<(), String> {
        if self.biomes.is_empty() {
            return bad("the profile lists no biomes, so it applies nowhere");
        }
        self.validate_template()
    }

    /// As [`validate`](Self::validate), but a list of no biomes is fine (a preset before it is attached).
    pub fn validate_template(&self) -> Result<(), String> {
        if self.name.chars().count() > 48 || self.name.chars().any(char::is_control) {
            return bad("the name must be at most 48 characters, no control characters");
        }
        if self.biomes.len() > MAX_PROFILE_BIOMES {
            return bad(format!("at most {MAX_PROFILE_BIOMES} biomes"));
        }
        if let Some(b) = self.biomes.iter().find(|b| !valid_biome_name(b)) {
            return bad(format!("the biome name \"{b}\" must be 1 to 64 characters of letters, digits, space, _ and -, with at most one :"));
        }
        if self.emitters.len() > MAX_PROFILE_EMITTERS {
            return bad(format!("at most {MAX_PROFILE_EMITTERS} emitters per profile"));
        }
        if let Some(e) = self.emitters.iter().find(|e| !valid_item_name(e)) {
            return bad(format!("the emitter name \"{e}\" must be 1 to 64 characters of a-z 0-9 _ -"));
        }
        for (i, e) in self.emitters.iter().enumerate() {
            if self.emitters[..i].contains(e) {
                return bad(format!("the emitter \"{e}\" is listed twice"));
            }
        }
        if let Some(f) = &self.fog {
            f.validate()?;
        }
        if self.emitters.is_empty() && self.fog.is_none() && !self.replaces_void_dust {
            return bad("the profile has no emitters, no fog and does not replace the void dust, so it does nothing");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate_and_round_trip() {
        let e = EmitterDef::default();
        e.validate().unwrap();
        assert_eq!(EmitterDef::parse(e.to_json().as_bytes()).unwrap(), e);
        let mut p = ProfileDef { biomes: vec!["swamp".into()], emitters: vec!["dust".into()], fog: Some(FogDef::default()), ..ProfileDef::default() };
        p.fog.as_mut().unwrap().color = FogColor::Named("biome_fog".into());
        assert_eq!(ProfileDef::parse(p.to_json().as_bytes()).unwrap(), p);
    }

    #[test]
    fn unknown_field_and_bad_json_are_named() {
        let e = EmitterDef::parse(br#"{"rat": 3}"#).unwrap_err();
        assert!(e.contains("unknown field `rat`"), "{e}");
        assert!(EmitterDef::parse(b"{").unwrap_err().contains("not an emitter file"));
        assert!(EmitterDef::parse(br#"{"format": 9}"#).unwrap_err().contains("newer version"));
    }

    #[test]
    fn emitter_limits() {
        let ok = EmitterDef::default;
        let cases: Vec<(EmitterDef, &str)> = vec![
            (EmitterDef { size: [0.5, 1.5], ..ok() }, "size (high end)"),
            (EmitterDef { size: [0.5, 0.2], ..ok() }, "low end"),
            (EmitterDef { lifetime: [10, 601], ..ok() }, "lifetime"),
            (EmitterDef { lifetime: [0, 10], ..ok() }, "lifetime"),
            (EmitterDef { radius: 33.0, ..ok() }, "radius"),
            (EmitterDef { rate: f32::NAN, ..ok() }, "rate"),
            (EmitterDef { rate: 401.0, ..ok() }, "rate"),
            (EmitterDef { frames: 17, ..ok() }, "frames"),
            (EmitterDef { frames: 0, ..ok() }, "frames"),
            (EmitterDef { sprite: "Bad Name".into(), ..ok() }, "sprite"),
            (EmitterDef { sprite: "vanilla:256".into(), ..ok() }, "vanilla"),
            (EmitterDef { sprite: "vanilla:250".into(), frames: 16, ..ok() }, "runs past"),
            (EmitterDef { drag: 0.2, ..ok() }, "drag"),
            (EmitterDef { light: [9, 3], ..ok() }, "light"),
            (EmitterDef { light: [0, 16], ..ok() }, "light"),
            (EmitterDef { velocity: [[0.0, 0.5, 0.0], [0.0, 0.1, 0.0]], ..ok() }, "velocity.y"),
            (EmitterDef { size_over_life: (0..5).map(|i| CurveKey { t: i as f32 / 5.0, v: 1.0 }).collect(), ..ok() }, "at most 4"),
            (EmitterDef { size_over_life: vec![CurveKey { t: 0.5, v: 1.0 }, CurveKey { t: 0.5, v: 1.0 }], ..ok() }, "above the key before"),
            (EmitterDef { color_over_life: vec![ColorKey { t: 0.0, color: [1.0, 1.0, 1.0, 2.0] }], ..ok() }, "channel"),
            (EmitterDef { when: When { y: Some([10, 5]), ..When::default() }, ..ok() }, "when.y"),
            (EmitterDef { when: When { dimension: Some(7), ..When::default() }, ..ok() }, "dimension"),
        ];
        for (e, needle) in cases {
            let err = e.validate().unwrap_err();
            assert!(err.contains(needle), "{err} should mention {needle}");
        }
    }

    #[test]
    fn fog_and_profile_limits() {
        let fog = |f: FogDef| ProfileDef { biomes: vec!["swamp".into()], fog: Some(f), ..ProfileDef::default() };
        assert!(fog(FogDef { density: 2.0, ..FogDef::default() }).validate().unwrap_err().contains("fog.density"));
        assert!(fog(FogDef { color: FogColor::Named("red".into()), ..FogDef::default() }).validate().unwrap_err().contains("biome_fog"));
        assert!(fog(FogDef { max_opacity: 0.0, ..FogDef::default() }).validate().unwrap_err().contains("max_opacity"));
        fog(FogDef::default()).validate().unwrap();
        let empty = ProfileDef { biomes: vec!["swamp".into()], ..ProfileDef::default() };
        assert!(empty.validate().unwrap_err().contains("does nothing"));
        assert!(ProfileDef { emitters: vec!["a".into()], ..ProfileDef::default() }.validate().unwrap_err().contains("no biomes"));
        assert!(ProfileDef { biomes: vec!["a\nb".into()], emitters: vec!["a".into()], ..ProfileDef::default() }.validate().unwrap_err().contains("biome name"));
        assert!(ProfileDef { biomes: vec!["x".into()], emitters: vec!["a".into(), "a".into()], ..ProfileDef::default() }.validate().unwrap_err().contains("twice"));
        let too_many = ProfileDef { biomes: vec!["x".into()], emitters: (0..9).map(|i| format!("e{i}")).collect(), ..ProfileDef::default() };
        assert!(too_many.validate().unwrap_err().contains("at most 8"));
        // a pack may replace the Deep dust with nothing else
        ProfileDef { biomes: vec!["the_deep".into()], replaces_void_dust: true, ..ProfileDef::default() }.validate().unwrap();
    }

    #[test]
    fn conditions() {
        let w = When { time: TimeCond::Night, ..When::default() };
        assert!(!w.time_ok(6000) && w.time_ok(15000) && !w.time_ok(23000) && w.time_ok(15000 + 24000));
        let w = When { time: TimeCond::DuskDawn, ..When::default() };
        assert!(w.time_ok(12500) && w.time_ok(23000) && !w.time_ok(6000) && !w.time_ok(15000));
        let w = When { weather: WeatherCond::Snow, ..When::default() };
        assert!(w.weather_ok(Weather::Rain, true) && !w.weather_ok(Weather::Rain, false) && !w.weather_ok(Weather::Clear, true));
        let w = When { weather: WeatherCond::Thunder, ..When::default() };
        assert!(w.weather_ok(Weather::Thunder, false) && !w.weather_ok(Weather::Rain, false));
        let w = When { y: Some([-10, 0]), depth_below_surface: Some([5, 40]), dimension: Some(0), ..When::default() };
        assert!(w.cell_ok(-5, 10) && !w.cell_ok(5, 10) && !w.cell_ok(-5, 2) && w.dimension_ok(0) && !w.dimension_ok(-1));
    }

    #[test]
    fn curves_and_gradients() {
        let keys = [CurveKey { t: 0.0, v: 0.0 }, CurveKey { t: 0.5, v: 2.0 }];
        assert_eq!(curve_at(&keys, 0.25, 1.0), 1.0);
        assert_eq!(curve_at(&keys, 0.9, 1.0), 2.0);
        assert_eq!(curve_at(&[], 0.9, 1.0), 1.0);
        let g = [ColorKey { t: 0.0, color: [0.0, 0.0, 0.0, 1.0] }, ColorKey { t: 1.0, color: [1.0, 1.0, 1.0, 0.0] }];
        assert_eq!(gradient_at(&g, 0.5), [0.5, 0.5, 0.5, 0.5]);
        assert_eq!(gradient_at(&[], 0.5), [1.0; 4]);
    }

    #[test]
    fn biome_names() {
        assert!(valid_biome_name("swamp") && valid_biome_name("Extreme Hills") && valid_biome_name("mypack:glow_moss"));
        assert!(!valid_biome_name("") && !valid_biome_name("a:b:c") && !valid_biome_name(" x") && !valid_biome_name("x/y"));
        assert_eq!(normalize_biome_name("Extreme Hills"), "extreme_hills");
    }
}
