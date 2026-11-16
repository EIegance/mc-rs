//! Dynamic Lights (slice GFXFIX-3; **not vanilla**; option `dynamic_lights`, Video page, Vulkan renderer, applies live, default off).
//!
//! Light sources that vanilla only shows as bright models make light around them, on the client alone (what LambDynamicLights does):
//!
//! | source | level |
//! |---|---|
//! | the held item of a player (the own one: the hand's stack; the others: the selected slot) or a dropped item, when it is a block item | `Block.LIGHT[id]`: torch 14, glowstone / jack o'lantern / beacon / lava 15, redstone torch 7 |
//! | the same, a lava bucket (item 327) | 15 |
//! | the same, any other item | 0 |
//! | an entity that [`is_on_fire`](crate::entity_render::is_on_fire) (burning mobs and players, a charging blaze, flaming arrows) | 15 |
//! | a fireball | 15 |
//!
//! The light of a source is `level - distance` at a point (euclidean, no occlusion: it passes walls, as LambDynamicLights' does), and a point's block light is
//! raised to the brightest source's, `max(block light, dyn * 16)` in the lightmap's 0..240 units, so a dynamic light never darkens anything. Sky light is
//! unchanged.
//!
//! - **Terrain**: the per-vertex term of `terrain.wgsl` (`render-vk/src/terrain/dynlight.rs`); no remeshing. [`gather`] picks up to [`Mode::max_lights`] sources
//!   per frame, [`WorldRenderer::set_dyn_lights`](crate::render_world::WorldRenderer::set_dyn_lights) hands them to the sink.
//! - **Models and hand** (the CPU lightmap coordinate): [`raise`] with the same list and formula, in `Game::render_entities`' light function, the block entities,
//!   the first-person hand and the particles' cell light.
//! - `fast` takes the sources' tick positions (they move at 20 Hz) and the nearest 8; `fancy` the interpolated positions and the nearest 32.
//! - Only the native Vulkan terrain draws it: under GL, or `terrain_path=emulated`, nothing is gathered and every hook is the identity.
//!
//! **Helmet cones** (LIGHT-HELMET, **not vanilla**; setting `illumination_enchant`, default on): a player whose helmet has Illumination (I to III) is a
//! [`Cone`] source: at the eye, along the look vector (the own player: the camera's, the others: their head yaw and pitch), `15 * (1 - (d / reach)^2)`
//! times a smooth angular falloff (full inside 11 degrees off the axis, none from 32, 0 behind), reach 12 / 20 / 28 blocks for I / II / III
//! (`mc_core::illum::reach`), plus a small point glow of level `4 + enchantment level` round the wearer so the surroundings are not pitch black. A cone is
//! one entry of the frame's budget. The cones are gathered when the option is on and the native Vulkan terrain draws, **whatever `dynamic_lights` says**
//! (with it off, only cones are gathered, at most [`CONE_ONLY_MAX`]); the dynamic lights' strength slider does not scale them. Like the points a cone is
//! not occluded: it lights the far side of a thin wall (a per-vertex ray test is not cheap).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

use mc_core::entity::Entity;

/// `Items.lava_bucket`.
pub const LAVA_BUCKET: i32 = 327;
/// The level of a burning entity, a fireball and a lava bucket.
pub const FIRE_LEVEL: i32 = 15;
/// How far past the render distance a source can still light something that is drawn (the brightest level reaches 15 blocks).
pub const RANGE_MARGIN: f64 = 15.0;

/// The `dynamic_lights` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Vanilla: no light but the world's own.
    #[default]
    Off,
    /// The 8 nearest sources, at their tick positions.
    Fast,
    /// The 32 nearest sources, at their interpolated positions.
    Fancy,
}

impl Mode {
    pub fn parse(v: &str) -> Option<Mode> {
        match v.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Mode::Off),
            "fast" => Some(Mode::Fast),
            "fancy" => Some(Mode::Fancy),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Fast => "fast",
            Mode::Fancy => "fancy",
        }
    }

    /// The most sources a frame has.
    pub fn max_lights(self) -> usize {
        match self {
            Mode::Off => 0,
            Mode::Fast => 8,
            Mode::Fancy => 32,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// The default `dynamic_lights_strength`, in per cent.
pub const DEFAULT_STRENGTH: u8 = 50;
static STRENGTH: AtomicU8 = AtomicU8::new(DEFAULT_STRENGTH);

/// `dynamic_lights_strength` as the settings say (per cent).
pub fn strength() -> u8 {
    STRENGTH.load(Ordering::Relaxed)
}

/// Sets the strength's live value (per cent, at most 100).
pub fn set_strength(percent: u8) {
    STRENGTH.store(percent.min(100), Ordering::Relaxed);
}

/// The sources at `percent` strength (PT9-DYNLIGHT): the light's brightness is `strength` times the full one. A light level is a step of the lightmap's
/// curve, which falls by a factor of 0.8 per level (`Block.lightValue` ... `0.8^(15 - level)`), so a brightness factor `k` is the level lowered by
/// `ln(k) / ln(1.25)` (50 % is 3.1 levels lower, a bit less than a quarter of the way to dark). The weaker light is dimmer and also reaches less
/// far; the sources that no longer shine are dropped (0 % is none). Smooth and monotonic in the strength; 100 returns the sources untouched, bit for bit.
pub fn scale_strength(mut sources: Vec<Source>, percent: u8) -> Vec<Source> {
    if percent >= 100 {
        return sources;
    }
    if percent == 0 {
        return Vec::new();
    }
    let drop = (f32::from(percent) / 100.0).ln() / 1.25f32.ln();
    for s in &mut sources {
        s.level += drop;
    }
    sources.retain(|s| s.level > 0.0);
    sources
}

/// How much of the dropped levels the centre of a point light keeps under the strength curve (a quarter: 50 % drops 3.1 levels, the centre only 0.8).
pub const CURVE_KEEP: f32 = 0.25;
/// The exponent of the curve at 0 % (it falls linearly to 0 as the strength goes up to 100 %): `k = CURVE_K * (1 - strength)`.
pub const CURVE_K: f32 = 2.5;

/// The strength curve of the point lights (the mode's `dynamic_lights_strength` below 100 %): a light of reach `r` (its level lowered as in [`scale_strength`], so the
/// reach is what it always was) shines `(r + bonus) * (e^(-k x) - e^(-k)) / (1 - e^(-k))` at the distance `x * r`: brighter than before near the source, the
/// same reach, an exponential fall between. `bonus` is the share `1 - CURVE_KEEP` of the dropped levels given back at the centre and `k` grows as the strength falls,
/// so the curve is the old line `r - distance` at 100 % (`bonus` 0, `k` 0) and every strength between is a smooth blend; the stronger the light, the brighter
/// at every distance. The values are those of the GPU word (`packed`), so the CPU hooks and the shader agree to the bit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Curve {
    pub bonus: f32,
    pub k: f32,
}

impl Curve {
    /// No curve: the line `level - distance`.
    pub const LINEAR: Curve = Curve { bonus: 0.0, k: 0.0 };

    /// The curve of a strength in per cent (100 and 0 are the line: 0 has no light to shape).
    pub fn for_strength(percent: u8) -> Curve {
        if percent >= 100 || percent == 0 {
            return Curve::LINEAR;
        }
        let s = f32::from(percent) / 100.0;
        let drop = -s.ln() / 1.25f32.ln();
        Curve::from_packed(Curve { bonus: (1.0 - CURVE_KEEP) * drop, k: CURVE_K * (1.0 - s) }.packed())
    }

    /// The GPU word (`render_vk::terrain::dynlight::unpack_curve`): the bonus in 1/256 levels, the exponent in 1/4096.
    pub fn packed(self) -> u32 {
        let b = (self.bonus.max(0.0) * 256.0).round().min(65535.0) as u32;
        let k = (self.k.max(0.0) * 4096.0).round().min(65535.0) as u32;
        b | (k << 16)
    }

    pub fn from_packed(word: u32) -> Curve {
        Curve { bonus: (word & 0xFFFF) as f32 * (1.0 / 256.0), k: (word >> 16) as f32 * (1.0 / 4096.0) }
    }

    /// The level of a point light of reach `level` at `dist` blocks (0 past the reach).
    pub fn level(self, level: f32, dist: f32) -> f32 {
        if self.k <= 0.0 {
            return (level - dist).max(0.0);
        }
        if dist >= level {
            return 0.0;
        }
        let ek = (-self.k).exp();
        (level + self.bonus) * ((-self.k * dist / level).exp() - ek) * (1.0 / (1.0 - ek))
    }
}

static CURVE: AtomicU32 = AtomicU32::new(0);

/// The curve of the frame's point lights (set with the frame's sources by `Game::update_dyn_lights`).
pub fn curve() -> Curve {
    Curve::from_packed(CURVE.load(Ordering::Relaxed))
}

pub fn set_curve(c: Curve) {
    CURVE.store(c.packed(), Ordering::Relaxed);
}

/// The option as the settings say (what the in-game screens set).
pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Fast,
        2 => Mode::Fancy,
        _ => Mode::Off,
    }
}

/// Sets the option's live value.
pub fn set_mode(m: Mode) {
    MODE.store(m as u8, Ordering::Relaxed);
}

/// What `MC_GFX_DIFF` / `MC_GFX_BENCH` put in the place of the world's sources (the test lights of the proofs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// One level 15 light far outside the world: the shader's path runs, no section is touched, so the frame must not change.
    Far,
    /// `n` level 14 lights on a ring of 4 blocks round the camera.
    Near(u32),
    /// An Illumination cone of that level (1..=3) at the camera along its view, as a helmet makes (`MC_GFX_DYN_PROBE=cone:<level>`, the screenshot scenes of ILLUM-EDGES).
    Cone(i32),
}

static PROBE: AtomicU8 = AtomicU8::new(0);
static PROBE_N: AtomicU8 = AtomicU8::new(0);

/// Forces the test lights (None: the world's sources), whatever the option says (with the option at `fancy`).
pub fn force_probe(p: Option<Probe>) {
    let (code, n) = match p {
        None => (0, 0),
        Some(Probe::Far) => (1, 0),
        Some(Probe::Near(n)) => (2, n.min(32) as u8),
        // (the cone probe is the environment's only)
        Some(Probe::Cone(_)) => (0, 0),
    };
    PROBE_N.store(n, Ordering::Relaxed);
    PROBE.store(code, Ordering::Relaxed);
}

fn probe() -> Option<Probe> {
    match PROBE.load(Ordering::Relaxed) {
        1 => Some(Probe::Far),
        2 => Some(Probe::Near(u32::from(PROBE_N.load(Ordering::Relaxed)))),
        _ => env_probe(),
    }
}

/// `MC_GFX_DYN_PROBE=far|near:<n>` (the bench scripts): the test lights of a whole run, as [`force_probe`] makes them for part of one.
fn env_probe() -> Option<Probe> {
    static ENV: std::sync::OnceLock<Option<Probe>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| {
        let v = std::env::var("MC_GFX_DYN_PROBE").ok()?;
        let v = v.trim().to_ascii_lowercase();
        if v == "far" {
            return Some(Probe::Far);
        }
        if let Some(l) = v.strip_prefix("cone:") {
            return l.parse().ok().filter(|l| (1..=3).contains(l)).map(Probe::Cone);
        }
        let n: u32 = v.strip_prefix("near:")?.parse().ok().filter(|n| (1..=32).contains(n))?;
        Some(Probe::Near(n))
    })
}

/// The number of lights a bench's `Probe::Near` makes (`MC_GFX_BENCH=dynamic_lights_near=<n>:...`).
static BENCH_N: AtomicU8 = AtomicU8::new(1);

pub fn set_bench_n(n: u32) {
    BENCH_N.store(n.min(32) as u8, Ordering::Relaxed);
}

pub fn bench_n() -> u32 {
    u32::from(BENCH_N.load(Ordering::Relaxed))
}

/// Frames that had sources, and the sources they had (the counts of `MC_GFX_DIFF` / `MC_GFX_BENCH`).
pub static FRAMES: AtomicU64 = AtomicU64::new(0);
pub static LIGHTS: AtomicU64 = AtomicU64::new(0);

/// The mode in force: the test's (`fancy`), else the option's.
pub fn effective_mode() -> Mode {
    if probe().is_some() {
        Mode::Fancy
    } else {
        mode()
    }
}

/// The brightest level of a cone (on its axis, at the wearer).
pub const CONE_PEAK: f32 = 15.0;
/// The shader's cone constants (`render_vk::terrain::dynlight`): the tangent of the half angle far from the light (32 degrees), the margin in blocks added to the
/// width at every distance (and the axial ramp-in), and the share of the width at full strength.
pub const CONE_TAN: f32 = 0.624_869_35;
pub const CONE_SOFT: f32 = 3.0;
/// The length in blocks over which a cone ramps in along its axis (no step across the plane through the light).
pub const CONE_RAMP: f32 = 1.5;
pub const CONE_CORE: f32 = 0.25;
/// The most sources a frame has with `dynamic_lights` off (only helmet cones are gathered then).
pub const CONE_ONLY_MAX: usize = 8;

/// A light that shines along one direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// The axis, a unit vector.
    pub dir: [f32; 3],
    /// How far the cone reaches along the axis, in blocks.
    pub reach: f32,
}

/// A light source: a world position and the level it shines at its centre, and for a helmet a cone out of the same point (then `level` is the glow round
/// the wearer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub pos: [f64; 3],
    pub level: f32,
    pub cone: Option<Cone>,
}

impl Source {
    /// A point source.
    pub fn point(pos: [f64; 3], level: f32) -> Source {
        Source { pos, level, cone: None }
    }

    /// The radius of the sphere that holds everything the source lights.
    pub fn radius(&self) -> f32 {
        self.cone.map_or(self.level, |c| c.reach.max(self.level))
    }
}

/// `smoothstep` as the shader has it (`e0 > e1` runs the curve down).
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The level of a cone at `v`, the vector from the wearer: 0 past the reach or behind, else `15 * (1 - (d / reach)^2)` times a lateral falloff across the axis
/// (width `a * CONE_TAN + CONE_SOFT`, full inside `CONE_CORE` of it) and an axial ramp-in over `CONE_RAMP` blocks (`a` = the distance along the axis).
pub fn cone_level(v: [f32; 3], c: Cone) -> f32 {
    let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if c.reach <= 0.0 || d2 >= c.reach * c.reach {
        return 0.0;
    }
    let a = v[0] * c.dir[0] + v[1] * c.dir[1] + v[2] * c.dir[2];
    if a <= 0.0 {
        return 0.0;
    }
    let u = (d2 - a * a).max(0.0).sqrt() / (a * CONE_TAN + CONE_SOFT);
    if u >= 1.0 {
        return 0.0;
    }
    let t = d2.sqrt() / c.reach;
    CONE_PEAK * (1.0 - t * t) * (1.0 - smoothstep(CONE_CORE, 1.0, u)) * smoothstep(0.0, CONE_RAMP, a)
}

/// The glow round a wearer of Illumination `level` (1..=3): 5, 6 or 7 blocks of `level - distance`.
pub fn glow_level(level: i32) -> f32 {
    (4 + level) as f32
}

/// The cone source of an Illumination helmet of `level` (0: none) at the eye `pos`, looking along (`yaw`, `pitch`) in degrees.
pub fn cone_source(level: i32, pos: [f64; 3], yaw: f32, pitch: f32) -> Option<Source> {
    let reach = mc_core::illum::reach(level);
    if reach <= 0.0 {
        return None;
    }
    let (x, y, z) = mc_core::world::World::look_vector_of(yaw, pitch);
    let len = (x * x + y * y + z * z).sqrt();
    if len.is_nan() || len < 1.0e-6 || !pos.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(Source { pos, level: glow_level(level), cone: Some(Cone { dir: [(x / len) as f32, (y / len) as f32, (z / len) as f32], reach }) })
}

/// The helmet cone of a player entity (None: not a player, no Illumination helmet): at the eye, along the head (the yaw and pitch interpolated with
/// `partial`, the tick values for None).
pub fn entity_cone(e: &Entity, partial: Option<f32>) -> Option<Source> {
    let Entity::Player(p) = e else { return None };
    let level = mc_core::illum::level_of(p.inventory.armor[3].as_ref());
    if level == 0 {
        return None;
    }
    let b = e.base();
    let (x, y, z) = match partial {
        Some(t) => crate::entity_render::position(e, t),
        None => (b.x, b.y, b.z),
    };
    let eye = [x, y + (b.shape.min_y + 1.62 - b.y), z];
    let (yaw, pitch) = match partial {
        Some(t) => (lerp_degrees(p.living.last_head_yaw, p.living.head_yaw, t), p.living.last_pitch + (p.living.pitch - p.living.last_pitch) * t),
        None => (p.living.head_yaw, p.living.pitch),
    };
    cone_source(level, eye, yaw, pitch)
}

/// `a` towards `b` by `t` along the shorter way round (degrees).
fn lerp_degrees(a: f32, b: f32, t: f32) -> f32 {
    let mut d = (b - a) % 360.0;
    if d >= 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    a + d * t
}

/// The light of an item: a block item gives `Block.LIGHT[id]`, a lava bucket 15, anything else 0.
pub fn item_level(id: i32) -> i32 {
    if id <= 0 {
        0
    } else if id < 256 {
        mc_core::block::light(id)
    } else if id == LAVA_BUCKET {
        FIRE_LEVEL
    } else {
        0
    }
}

/// The level an entity shines at: the brightest of what it holds, what it is and whether it burns.
pub fn entity_level(e: &Entity) -> i32 {
    let mut level = match e {
        Entity::Item(it) => item_level(it.stack.id),
        Entity::Player(p) => p.equipment(0).map_or(0, |s| item_level(s.id)),
        Entity::Fireball(_) => FIRE_LEVEL,
        _ => 0,
    };
    if level < FIRE_LEVEL && crate::entity_render::is_on_fire(e) {
        level = FIRE_LEVEL;
    }
    level
}

/// `Entity.isOnFire()` for an entity with the common rules only (the player's body).
pub fn base_on_fire(b: &mc_core::entity::EntityBase) -> bool {
    !b.immune_to_fire && (b.on_fire_timer > 0 || b.fire_flag)
}

/// The test lights in force (see [`force_probe`]).
pub fn forced_probe() -> Option<Probe> {
    probe()
}

/// The place a source of `e` shines from: the centre of its box, the eye height (1.62 above the feet) for the light a player holds. `partial` is the tick
/// fraction to interpolate with (None: the tick position, `fast`).
pub fn entity_position(e: &Entity, partial: Option<f32>) -> [f64; 3] {
    let b = e.base();
    let (x, y, z) = match partial {
        Some(p) => crate::entity_render::position(e, p),
        None => (b.x, b.y, b.z),
    };
    // (the box moves with the position; the offset to its centre is the same at any point of the tick)
    let top = if matches!(e, Entity::Player(_)) && entity_level_held(e) { b.shape.min_y + 1.62 } else { (b.shape.min_y + b.shape.max_y) * 0.5 };
    [x, y + (top - b.y), z]
}

/// Whether the light of a player comes from what it holds (and not from burning), which puts it at the hand's height.
fn entity_level_held(e: &Entity) -> bool {
    matches!(e, Entity::Player(p) if p.equipment(0).is_some_and(|s| item_level(s.id) > 0))
}

/// The nearest `max` of `sources` to `cam` that reach into the view (`visible` is given the source's box, grown by its level) and lie within `far` (the
/// render distance in blocks) + [`RANGE_MARGIN`] of the camera; nearest first.
pub fn select(mut sources: Vec<Source>, cam: (f64, f64, f64), far: f64, max: usize, visible: &dyn Fn([f64; 3], [f64; 3]) -> bool) -> Vec<Source> {
    let reach = far + RANGE_MARGIN;
    let d2 = |s: &Source| (s.pos[0] - cam.0).powi(2) + (s.pos[1] - cam.1).powi(2) + (s.pos[2] - cam.2).powi(2);
    sources.retain(|s| {
        let r = f64::from(s.radius());
        s.level > 0.0 && d2(s) <= reach * reach && visible([s.pos[0] - r, s.pos[1] - r, s.pos[2] - r], [s.pos[0] + r, s.pos[1] + r, s.pos[2] + r])
    });
    sources.sort_by(|a, b| d2(a).total_cmp(&d2(b)));
    sources.truncate(max);
    sources
}

/// The test lights of a probe, for a camera at `cam`.
pub fn probe_sources(p: Probe, cam: (f64, f64, f64)) -> Vec<Source> {
    match p {
        Probe::Far => vec![Source::point([cam.0 + 1.0e6, 64.0, cam.2], 15.0)],
        // (the cone needs the view's angles: the game makes it, `Game::update_dyn_lights`)
        Probe::Cone(_) => Vec::new(),
        Probe::Near(n) => (0..n)
            .map(|i| {
                let a = f64::from(i) / f64::from(n.max(1)) * std::f64::consts::TAU;
                Source::point([cam.0 + 4.0 * a.cos(), cam.1, cam.2 + 4.0 * a.sin()], 14.0)
            })
            .collect(),
    }
}

/// `max over sources of (level - distance)`, clamped at 0: the dynamic light at a point, in the lightmap's 0..15 units. This is the vertex shader's loop.
pub fn level_at(sources: &[Source], p: [f64; 3]) -> f32 {
    level_at_curve(sources, p, curve())
}

/// [`level_at`] under `curve` (the strength curve of the point lights; the glow of a cone stays the line).
pub fn level_at_curve(sources: &[Source], p: [f64; 3], curve: Curve) -> f32 {
    let mut d = 0f32;
    for s in sources {
        let (dx, dy, dz) = (p[0] - s.pos[0], p[1] - s.pos[1], p[2] - s.pos[2]);
        let dist = (dx * dx + dy * dy + dz * dz).sqrt() as f32;
        d = d.max(if s.cone.is_some() { s.level - dist } else { curve.level(s.level, dist) });
        if let Some(c) = s.cone {
            d = d.max(cone_level([dx as f32, dy as f32, dz as f32], c));
        }
    }
    d
}

/// A lightmap coordinate `sky << 16 | block` (`Entity.getLightLevel`'s `skyLight << 20 | blockLight << 4`) with its block part raised to the dynamic light
/// at `p`: `max(block, round(dyn * 16))`, at most 240. Sky light is untouched.
pub fn raise_with(sources: &[Source], level: i32, p: [f64; 3]) -> i32 {
    let d = level_at(sources, p);
    if d <= 0.0 {
        return level;
    }
    let block = ((d * 16.0).round() as i32).min(240);
    if block > (level & 0xFFFF) {
        (level & !0xFFFF) | block
    } else {
        level
    }
}

thread_local! {
    /// The frame's sources for the CPU lightmap hooks (the render thread's).
    static FRAME: RefCell<Vec<Source>> = const { RefCell::new(Vec::new()) };
}
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// The sources of the frame being drawn (an empty list switches the hooks off).
pub fn set_frame(sources: &[Source]) {
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        f.clear();
        f.extend_from_slice(sources);
    });
    ACTIVE.store(!sources.is_empty(), Ordering::Relaxed);
}

/// Whether the frame has sources (the hooks' early out).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// [`raise_with`] the frame's sources: the lightmap coordinate `level` of a thing at `p`. The identity while there are none.
pub fn raise(level: i32, p: [f64; 3]) -> i32 {
    if !active() {
        return level;
    }
    FRAME.with(|f| raise_with(&f.borrow(), level, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::entity::{Entity, ItemEntity};
    use mc_core::item::ItemStack;

    fn src(x: f64, y: f64, z: f64, level: f32) -> Source {
        Source::point([x, y, z], level)
    }

    fn cone(x: f64, y: f64, z: f64, glow: f32, dir: [f32; 3], reach: f32) -> Source {
        Source { pos: [x, y, z], level: glow, cone: Some(Cone { dir, reach }) }
    }

    fn helmet(level: i32) -> mc_core::item::ItemStack {
        let mut s = mc_core::item::ItemStack::new(306, 1, 0);
        if level > 0 {
            mc_core::enchant::add_enchantment(&mut s, mc_core::illum::ID, level);
        }
        s
    }

    #[test]
    fn a_cone_lights_on_the_axis_not_behind_and_its_glow_lights_all_round() {
        let c = [cone(0.0, 64.0, 0.0, 6.0, [0.0, 0.0, 1.0], 20.0)];
        // on the axis: the cone's 15 * (1 - (d / 20)^2); behind: the glow only (6 - d); far to the side: nothing
        assert!((level_at(&c, [0.0, 64.0, 10.0]) - 11.25).abs() < 1e-4);
        assert_eq!(level_at(&c, [0.0, 64.0, -2.0]), 4.0);
        assert_eq!(level_at(&c, [0.0, 64.0, -7.0]), 0.0);
        assert_eq!(level_at(&c, [10.0, 64.0, 0.0]), 0.0);
        assert_eq!(level_at(&c, [0.0, 64.0, 20.0]), 0.0, "the reach");
        // the soft edge: full near the axis, nothing past about 47 degrees 10 blocks out (the cone is 3 blocks wider than its 32 degrees, ILLUM-EDGES)
        let at = |deg: f64| level_at(&c, [10.0 * deg.to_radians().sin(), 64.0, 10.0 * deg.to_radians().cos()]);
        assert!((at(5.0) - 11.25).abs() < 0.3 && at(60.0) == 0.0 && at(35.0) > 0.0 && at(35.0) < 11.25);
        // the raise of a lightmap coordinate follows: on the axis 10 blocks out it is 11.25 * 16 = 180
        assert_eq!(raise_with(&c, 0, [0.0, 64.0, 10.0]), 180);
    }

    #[test]
    fn the_cone_formula_is_the_same_for_every_level_of_the_helmet() {
        for (lvl, reach) in [(1, 12.0f32), (2, 20.0), (3, 28.0)] {
            let s = cone_source(lvl, [0.0, 64.0, 0.0], 0.0, 0.0).unwrap();
            let c = s.cone.unwrap();
            assert_eq!((c.reach, s.level), (reach, glow_level(lvl)));
            // yaw 0, pitch 0 looks along +z; on the axis it is bright at half the reach and dark at the reach
            assert!(c.dir[0].abs() < 1e-6 && c.dir[1] == 0.0 && (c.dir[2] - 1.0).abs() < 1e-6, "{:?}", c.dir);
            assert!(cone_level([0.0, 0.0, reach * 0.5], c) > 10.0 && cone_level([0.0, 0.0, reach], c) == 0.0);
        }
        assert!(cone_source(0, [0.0; 3], 0.0, 0.0).is_none());
        // the look vector follows the angles: yaw 90 looks along -x, pitch -90 straight up
        let west = cone_source(1, [0.0; 3], 90.0, 0.0).unwrap().cone.unwrap().dir;
        assert!((west[0] + 1.0).abs() < 1e-5 && west[2].abs() < 1e-5, "{west:?}");
        let up = cone_source(1, [0.0; 3], 0.0, -90.0).unwrap().cone.unwrap().dir;
        assert!((up[1] - 1.0).abs() < 1e-5, "{up:?}");
        assert!(cone_source(1, [f64::NAN, 0.0, 0.0], 0.0, 0.0).is_none());
    }

    #[test]
    fn another_players_cone_comes_from_the_helmet_in_its_armour_and_its_head() {
        let mut e0 = crate::scene_entities::build(&["player 8 4 8".to_string()]).remove(0);
        e0.base_mut().set_position(10.0, 64.0, -5.0);
        let Entity::Player(mut p) = e0 else { panic!("a player") };
        let bare = Entity::Player(p.clone());
        assert!(entity_cone(&bare, None).is_none() && entity_cone(&bare, Some(0.5)).is_none(), "no helmet");
        p.inventory.armor[3] = Some(helmet(2));
        p.living.head_yaw = 90.0;
        p.living.last_head_yaw = 90.0;
        p.living.pitch = 0.0;
        let e = Entity::Player(p.clone());
        let s = entity_cone(&e, None).unwrap();
        assert_eq!(s.cone.unwrap().reach, 20.0);
        assert!((s.cone.unwrap().dir[0] + 1.0).abs() < 1e-5, "yaw 90 looks west");
        assert!((s.pos[1] - 65.62).abs() < 1e-3 && s.pos[0] == 10.0, "{:?}", s.pos);
        // a plain helmet is none
        p.inventory.armor[3] = Some(helmet(0));
        assert!(entity_cone(&Entity::Player(p.clone()), None).is_none());
        // the head yaw is interpolated along the shorter way round
        assert!((lerp_degrees(350.0, 10.0, 0.5) - 360.0).abs() < 1e-4 && (lerp_degrees(10.0, 350.0, 0.5) - 0.0).abs() < 1e-4);
        // other entities have none
        let item = Entity::Item(ItemEntity::new(0.5, 70.0, 0.5, ItemStack::new(50, 1, 0)));
        assert!(entity_cone(&item, None).is_none());
    }

    #[test]
    fn a_cone_is_selected_by_its_reach_and_counts_as_one_source() {
        let cam = (0.0, 64.0, 0.0);
        let all_visible = |_: [f64; 3], _: [f64; 3]| true;
        // a cone 70 blocks away with a reach of 28 is within render distance 64 + 15 margin; one at 100 is not
        let v = vec![cone(70.0, 64.0, 0.0, 7.0, [1.0, 0.0, 0.0], 28.0), cone(100.0, 64.0, 0.0, 7.0, [1.0, 0.0, 0.0], 28.0), cone(0.0, 64.0, 0.0, 7.0, [1.0, 0.0, 0.0], 12.0)];
        let got = select(v.clone(), cam, 64.0, 8, &all_visible);
        assert_eq!(got.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), vec![0.0, 70.0]);
        assert_eq!(select(v, cam, 64.0, 1, &all_visible).len(), 1, "the budget counts a cone once");
        // visibility is asked with the box grown by the reach (28), not by the glow (7)
        let seen = std::cell::RefCell::new(Vec::new());
        select(vec![cone(0.0, 64.0, 0.0, 7.0, [1.0, 0.0, 0.0], 28.0)], cam, 64.0, 8, &|lo, hi| {
            seen.borrow_mut().push((lo[0], hi[0]));
            true
        });
        assert_eq!(seen.into_inner(), vec![(-28.0, 28.0)]);
    }

    #[cfg(feature = "vulkan")]
    #[test]
    fn the_cpu_cone_is_the_shaders() {
        use render_vk::terrain::dynlight::{shader_level_cones, Cone as GpuCone, DynLight, DynLights};
        let s = [cone(100.5, 64.0, -20.25, 6.0, [0.6, 0.0, 0.8], 28.0)];
        let lights = DynLights::new(&s.map(|s| DynLight { pos: s.pos, level: s.level, cone: s.cone.map(|c| GpuCone { dir: c.dir, reach: c.reach }) }));
        let cam = (100.0, 64.0, -21.0);
        let (packed, cones) = (lights.pack(cam), lights.pack_cones());
        for p in [[100.5, 64.0, -20.25], [110.0, 64.0, -10.0], [120.0, 65.0, 0.0], [104.0, 64.5, -18.0], [90.0, 64.0, -30.0], [100.5, 80.0, -20.0]] {
            let cpu = level_at(&s, p);
            let gpu = shader_level_cones([(p[0] - cam.0) as f32, (p[1] - cam.1) as f32, (p[2] - cam.2) as f32], &packed, &cones, 0b1);
            assert!((cpu - gpu).abs() < 1e-3, "{p:?}: {cpu} vs {gpu}");
        }
    }

    #[test]
    fn the_strength_scales_the_levels_and_100_changes_nothing() {
        let a = vec![src(0.0, 0.0, 0.0, 14.0), src(1.0, 2.0, 3.0, 15.0)];
        assert_eq!(scale_strength(a.clone(), 100), a);
        let half = scale_strength(a.clone(), 50);
        // (a brightness of 0.5 is 3.106 light levels lower: the lightmap's step is a factor of 0.8)
        assert!((half[0].level - (14.0 - 3.1063)).abs() < 1e-3 && (half[1].level - (15.0 - 3.1063)).abs() < 1e-3 && half[1].pos == [1.0, 2.0, 3.0], "{half:?}");
        assert!(scale_strength(a.clone(), 5)[..].iter().all(|s| s.level > 0.0 && s.level < 3.0), "5 %: a faint glow close to the light");
        assert!(scale_strength(a.clone(), 0).is_empty(), "0 % lights nothing");
        // monotonic: a stronger light never lights a point less
        let at = |pc: u8| level_at(&scale_strength(a.clone(), pc), [3.0, 0.0, 0.0]);
        let mut last = 0.0;
        for pc in (0..=100).step_by(5) {
            let l = at(pc);
            assert!(l >= last, "{pc}: {l} < {last}");
            last = l;
        }
        assert_eq!(DEFAULT_STRENGTH, 50);
    }

    /// The light of one point source of level `l0` at `d` blocks at strength `pc` per cent, as the game makes it (`scale_strength` + the curve).
    fn lit(pc: u8, l0: f32, d: f64) -> f32 {
        level_at_curve(&scale_strength(vec![src(0.0, 0.0, 0.0, l0)], pc), [d, 0.0, 0.0], Curve::for_strength(pc))
    }

    #[test]
    fn the_strength_curve_matches_the_lines_at_the_ends_and_is_smooth_and_monotonic_between() {
        // 100 %: the line, bit for bit; 0 %: nothing
        assert_eq!(Curve::for_strength(100), Curve::LINEAR);
        assert_eq!(Curve::for_strength(0), Curve::LINEAR);
        for d in [0.0, 0.5, 3.0, 9.0, 14.0, 15.0] {
            assert_eq!(lit(100, 14.0, d), (14.0 - d as f32).max(0.0), "{d}");
            assert_eq!(lit(0, 14.0, d), 0.0, "{d}");
        }
        // the old 50 % mode: its centre is 14 - 3.1 and its reach 10.9 blocks. The curve is brighter next to the source and reaches no farther
        let old = |d: f32| (14.0 - 3.1063 - d).max(0.0);
        assert!(lit(50, 14.0, 0.0) > old(0.0) + 1.0, "centre {} vs {}", lit(50, 14.0, 0.0), old(0.0));
        assert!(lit(50, 14.0, 0.5) > old(0.5) + 1.0 && lit(50, 14.0, 1.0) > old(1.0));
        assert_eq!(lit(50, 14.0, 10.95), 0.0, "no farther than the old 50 %");
        assert!(lit(50, 14.0, 10.8) < 0.1 && lit(50, 14.0, 10.8) >= 0.0, "it falls to 0 at the reach");
        // exponential: it falls faster than the line in the middle of the reach
        assert!(lit(50, 14.0, 5.0) < old(5.0), "the exponential dips under the line");
        // every distance: a stronger light is never dimmer (the blend is monotonic), and each curve falls with the distance
        for d in (0..=60).map(|i| f64::from(i) * 0.25) {
            let mut last = 0.0;
            for pc in (0..=100).step_by(5) {
                let l = lit(pc, 14.0, d);
                assert!(l >= last - 1e-3, "{pc} % at {d}: {l} < {last}");
                last = l;
            }
        }
        for pc in (5..100).step_by(5) {
            let mut last = f32::MAX;
            for d in (0..=60).map(|i| f64::from(i) * 0.25) {
                let l = lit(pc, 15.0, d);
                assert!(l <= last + 1e-6, "{pc} % falls with the distance: {l} > {last} at {d}");
                last = l;
            }
        }
        // smooth in the strength: neighbouring strengths differ little (no jump where the mode changes)
        for d in [0.0, 1.0, 4.0] {
            for pc in 50..99u8 {
                assert!((lit(pc + 1, 14.0, d) - lit(pc, 14.0, d)).abs() < 0.4, "{pc} % at {d}");
            }
        }
        // 99 % is almost the line
        assert!((lit(99, 14.0, 0.0) - 14.0).abs() < 0.1 && (lit(99, 14.0, 6.0) - 8.0).abs() < 0.1);
    }

    #[test]
    fn a_cone_ignores_the_strength_curve() {
        let c = [cone(0.0, 0.0, 0.0, 6.0, [1.0, 0.0, 0.0], 28.0)];
        let k = Curve::for_strength(40);
        assert_eq!(level_at_curve(&c, [2.0, 3.0, 0.0], k), level_at_curve(&c, [2.0, 3.0, 0.0], Curve::LINEAR));
    }

    #[cfg(feature = "vulkan")]
    #[test]
    fn the_cpu_curve_is_the_shaders() {
        use render_vk::terrain::dynlight::{shader_level_curve, DynLight, DynLights};
        let cam = (10.0, 64.0, -3.0);
        for pc in [5u8, 20, 50, 75, 95] {
            let curve = Curve::for_strength(pc);
            let s = scale_strength(vec![src(11.5, 64.5, -2.5, 15.0), src(2.0, 66.0, -9.0, 12.0)], pc);
            let lights = DynLights::new(&s.iter().map(|s| DynLight::point(s.pos, s.level)).collect::<Vec<_>>()).with_curve(curve.packed());
            assert_eq!(lights.curve(), curve.packed());
            let (packed, cones) = (lights.pack(cam), lights.pack_cones());
            for p in [[11.5, 64.5, -2.5], [12.0, 64.0, -1.0], [14.0, 65.0, 0.0], [8.0, 66.0, -8.0], [3.0, 66.0, -9.5], [20.0, 64.0, 5.0]] {
                let cpu = level_at_curve(&s, p, curve);
                let gpu = shader_level_curve([(p[0] - cam.0) as f32, (p[1] - cam.1) as f32, (p[2] - cam.2) as f32], &packed, &cones, 0b11, curve.packed());
                assert!((cpu - gpu).abs() < 1e-3, "{pc} % at {p:?}: {cpu} vs {gpu}");
            }
        }
    }

    #[test]
    fn the_modes_parse_and_name_themselves() {
        for (t, m) in [("off", Mode::Off), ("Fast", Mode::Fast), (" FANCY ", Mode::Fancy)] {
            assert_eq!(Mode::parse(t), Some(m));
            assert_eq!(Mode::parse(m.key()), Some(m));
        }
        assert_eq!(Mode::parse("on"), None);
        assert_eq!((Mode::Off.max_lights(), Mode::Fast.max_lights(), Mode::Fancy.max_lights()), (0, 8, 32));
    }

    #[test]
    fn items_light_as_their_block_does_the_lava_bucket_15_and_the_rest_0() {
        // Block.LIGHT: torch 50 = 14, glowstone 89 = 15, jack o'lantern 91 = 15, lit redstone torch 76 = 7, lava 11 = 15, beacon 138 = 15
        for (id, l) in [(50, 14), (89, 15), (91, 15), (76, 7), (11, 15), (138, 15), (LAVA_BUCKET, 15)] {
            assert_eq!(item_level(id), l, "item {id}");
        }
        // stone, a pumpkin (the unlit one), an unlit redstone torch, a sword, a water bucket, a blaze rod, nothing
        for id in [1, 86, 75, 267, 326, 369, 0, -1] {
            assert_eq!(item_level(id), 0, "item {id}");
        }
    }

    #[test]
    fn a_dropped_torch_and_a_burning_entity_are_sources_and_a_dropped_stone_is_not() {
        let item = |id: i32| {
            let mut it = ItemEntity::new(0.5, 70.0, 0.5, ItemStack::new(id, 1, 0));
            it.base.id = 7;
            Entity::Item(it)
        };
        assert_eq!(entity_level(&item(50)), 14);
        assert_eq!(entity_level(&item(1)), 0);
        let mut burning = item(1);
        if let Entity::Item(it) = &mut burning {
            it.base.on_fire_timer = 40;
        }
        assert_eq!(entity_level(&burning), 15, "a burning item entity is a fire");
        // (a burning torch is 15, not 14)
        if let Entity::Item(it) = &mut burning {
            it.stack = ItemStack::new(50, 1, 0);
        }
        assert_eq!(entity_level(&burning), 15);
    }

    #[test]
    fn the_light_at_a_point_is_the_brightest_level_minus_distance_and_never_negative() {
        let s = [src(0.0, 0.0, 0.0, 14.0), src(10.0, 0.0, 0.0, 15.0)];
        assert_eq!(level_at(&s, [0.0, 0.0, 0.0]), 14.0);
        assert_eq!(level_at(&s, [3.0, 4.0, 0.0]), 9.0f32.max(15.0 - (49.0f32 + 16.0).sqrt()));
        assert_eq!(level_at(&s, [10.0, 0.0, 0.0]), 15.0);
        assert_eq!(level_at(&s, [40.0, 0.0, 0.0]), 0.0);
        assert_eq!(level_at(&[], [0.0, 0.0, 0.0]), 0.0);
    }

    /// The CPU hooks (models, hand) and the vertex shader agree: `render-vk`'s `shader_level` (the shader's loop in Rust) on the lights relative to a camera in
    /// `f32` gives what `level_at` gives in `f64`.
    #[cfg(feature = "vulkan")]
    #[test]
    fn the_cpu_formula_is_the_shaders() {
        use render_vk::terrain::dynlight::{shader_level, DynLight, DynLights};
        let s = [src(100.5, 64.0, -20.25, 14.0), src(103.0, 66.0, -20.0, 15.0)];
        let lights = DynLights::new(&s.map(|s| DynLight::point(s.pos, s.level)));
        let cam = (100.0, 64.0, -21.0);
        let packed = lights.pack(cam);
        for p in [[100.5, 64.0, -20.25], [101.0, 60.0, -18.0], [110.0, 70.0, -25.0], [90.0, 64.0, -20.0]] {
            let cpu = level_at(&s, p);
            let gpu = shader_level([(p[0] - cam.0) as f32, (p[1] - cam.1) as f32, (p[2] - cam.2) as f32], &packed, 0b11);
            assert!((cpu - gpu).abs() < 1e-4, "{p:?}: {cpu} vs {gpu}");
        }
    }

    #[test]
    fn raising_a_lightmap_coordinate_touches_only_the_block_part_and_never_lowers_it() {
        let s = [src(0.0, 0.0, 0.0, 14.0)];
        // sky 12, block 5: coordinate sky << 16 | block * 16
        let level = (12 << 16) | (5 * 16);
        let r = raise_with(&s, level, [0.0, 0.0, 0.0]);
        assert_eq!(r >> 16, 12, "sky light untouched");
        assert_eq!(r & 0xFFFF, 14 * 16);
        // already brighter than the dynamic light there: unchanged
        let bright = (3 << 16) | (15 * 16);
        assert_eq!(raise_with(&s, bright, [0.0, 0.0, 6.0]), bright);
        // out of reach: unchanged; no sources: unchanged
        assert_eq!(raise_with(&s, level, [30.0, 0.0, 0.0]), level);
        assert_eq!(raise_with(&[], level, [0.0, 0.0, 0.0]), level);
        // capped at 240
        assert_eq!(raise_with(&[src(0.0, 0.0, 0.0, 15.0)], 0, [0.0, 0.0, 0.0]) & 0xFFFF, 240);
    }

    #[test]
    fn the_frame_hooks_are_the_identity_until_a_frame_has_sources() {
        set_frame(&[]);
        assert!(!active());
        assert_eq!(raise(0x0005_0020, [1.0, 2.0, 3.0]), 0x0005_0020);
        set_frame(&[src(1.0, 2.0, 3.0, 15.0)]);
        assert!(active());
        assert_eq!(raise(0x0005_0000, [1.0, 2.0, 3.0]), 0x0005_0000 | 240);
        set_frame(&[]);
        assert_eq!(raise(0x0005_0000, [1.0, 2.0, 3.0]), 0x0005_0000);
    }

    #[test]
    fn the_nearest_sources_in_range_and_in_view_are_kept() {
        let cam = (0.0, 64.0, 0.0);
        let all = vec![
            src(50.0, 64.0, 0.0, 14.0),
            src(5.0, 64.0, 0.0, 14.0),
            src(20.0, 64.0, 0.0, 0.0),
            src(500.0, 64.0, 0.0, 15.0),
            src(-3.0, 64.0, 0.0, 14.0),
            src(30.0, 64.0, 0.0, 14.0),
        ];
        let all_visible = |_: [f64; 3], _: [f64; 3]| true;
        let got = select(all.clone(), cam, 64.0, 3, &all_visible);
        assert_eq!(got.iter().map(|s| s.pos[0]).collect::<Vec<_>>(), vec![-3.0, 5.0, 30.0], "nearest first, out of range and dark ones dropped, capped");
        // the source at 50 is in range with a bigger render distance
        assert_eq!(select(all.clone(), cam, 64.0, 8, &all_visible).len(), 4);
        // only the ones whose box (grown by the level) reaches into the view: here x > 0 only
        let right = |_: [f64; 3], hi: [f64; 3]| hi[0] > 0.0;
        assert_eq!(select(all, cam, 64.0, 8, &right).iter().map(|s| s.pos[0]).collect::<Vec<_>>(), vec![-3.0, 5.0, 30.0, 50.0]);
    }

    #[test]
    fn the_probes_make_their_lights() {
        let far = probe_sources(Probe::Far, (10.0, 64.0, 10.0));
        assert_eq!(far.len(), 1);
        assert!(far[0].pos[0] > 1.0e5);
        let near = probe_sources(Probe::Near(8), (10.0, 64.0, 10.0));
        assert_eq!(near.len(), 8);
        for s in &near {
            let d = ((s.pos[0] - 10.0).powi(2) + (s.pos[2] - 10.0).powi(2)).sqrt();
            assert!((d - 4.0).abs() < 1e-9 && s.level == 14.0);
        }
        force_probe(Some(Probe::Near(8)));
        assert_eq!((probe(), effective_mode()), (Some(Probe::Near(8)), Mode::Fancy));
        force_probe(None);
        assert_eq!((probe(), effective_mode()), (None, mode()));
    }
}
