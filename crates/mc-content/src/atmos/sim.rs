//! The particle simulation (ATM-1): what the game client and the World Studio preview both run. 20 Hz, over the small [`AtmosWorld`] trait, with its own
//! [`SplitMix64`] stream (seeded per client; nothing of vanilla's randoms is drawn from) and a hard budget: a cap on the alive particles, on the spawns
//! per tick and on the active emitters, and a refusal (not an oldest-first drop) at the cap, so nothing pops.
//!
//! Order of a tick: every alive particle moves and ages, then the active emitters of the blended profiles spawn (round robin, so a small cap does not
//! starve the later emitters). With no weights (no profile around the camera) a tick does no work and draws no random number.

use super::def::{curve_at, gradient_at, Area, Blend, Collide, FrameMode, LightSource, Tint, Weather};
use super::rng::{vec_noise, SplitMix64};
use super::AtmosSet;

/// The most emitters running at once, over all profiles.
pub const MAX_ACTIVE_EMITTERS: usize = 8;
/// Tries to find a valid spawn cell for one particle.
const SPAWN_TRIES: u32 = 4;
/// Particles further than this from the camera end (they cannot be seen and only cost).
const FAR: f64 = 80.0;

/// What a cell is, as far as particles care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Air,
    /// Stops a particle that collides (`die`) and holds ceilings.
    Solid,
    Water,
    Leaves,
    /// Lava, plants, anything else: not air, not solid.
    Other,
}

/// The world the simulation looks at: the client's chunks, or the Studio's test bed. `None` / unloaded cells never spawn anything.
pub trait AtmosWorld {
    /// The cell at the block position; `None` where the chunk is not loaded.
    fn cell(&self, x: i32, y: i32, z: i32) -> Option<Cell>;
    /// The biome id at the cell (the band cell first, then the column), in the id space the [`AtmosSet`] was resolved with.
    fn biome(&self, x: i32, y: i32, z: i32) -> u32;
    /// (sky, block) light of the cell, 0 to 15.
    fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8);
    /// The y of the first air cell above the highest solid block of the column (the heightmap); `None` where unloaded.
    fn height(&self, x: i32, z: i32) -> Option<i32>;
    /// Whether it snows (rather than rains) at the cell.
    fn cold(&self, x: i32, y: i32, z: i32) -> bool;
    /// The fog colour of the custom (band) biome the cell is in, when it has one: what `"biome_fog"` stands for there (the default elsewhere).
    fn biome_fog(&self, _x: i32, _y: i32, _z: i32) -> Option<[f32; 3]> {
        None
    }
}

/// The shared wind in blocks per tick (x, z): a slow drift that is a pure function of the clock (no random), stronger in rain and a storm. The game
/// client and the World Studio's preview both read it, so a preview at a given time blows as the game does.
pub fn shared_wind(time: i64, weather: Weather) -> [f32; 2] {
    let t = time.rem_euclid(1 << 24) as f32;
    let k = match weather {
        Weather::Clear => 1.0,
        Weather::Rain => 2.0,
        Weather::Thunder => 3.0,
    };
    [0.02 * k * (t / 2400.0).cos(), 0.02 * k * (t / 3100.0).sin()]
}

/// The world's state for a tick (the same for every emitter).
#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// The clock in ticks of the day (0..24000).
    pub time: u32,
    pub weather: Weather,
    pub dimension: i32,
    /// The shared wind, blocks per tick (x, z).
    pub wind: [f32; 2],
    /// Whether it snows rather than rains at the camera (for fog conditions).
    pub cold: bool,
    /// The fog colour of the biome at the camera (for `"biome_fog"`).
    pub biome_fog: [f32; 3],
}

impl Default for Env {
    fn default() -> Self {
        Env { time: 6000, weather: Weather::Clear, dimension: 0, wind: [0.0; 2], cold: false, biome_fog: [0.75, 0.82, 1.0] }
    }
}

/// The player's particle quality (the setting `atmos_particles`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Quality {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

/// The hard caps of a quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Alive particles (an additive one counts double).
    pub alive: u32,
    /// Spawns per tick over all emitters.
    pub spawns: u32,
    pub emitters: usize,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Off, Quality::Low, Quality::Medium, Quality::High];

    pub fn budget(self) -> Budget {
        match self {
            Quality::Off => Budget { alive: 0, spawns: 0, emitters: 0 },
            Quality::Low => Budget { alive: 512, spawns: 16, emitters: MAX_ACTIVE_EMITTERS },
            Quality::Medium => Budget { alive: 1024, spawns: 32, emitters: MAX_ACTIVE_EMITTERS },
            Quality::High => Budget { alive: 2048, spawns: 64, emitters: MAX_ACTIVE_EMITTERS },
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Quality::Off => "Off",
            Quality::Low => "Low",
            Quality::Medium => "Medium",
            Quality::High => "High",
        }
    }
}

/// The CPU guard: when the average tick of a second takes more than [`CpuGuard::LIMIT_MS`] the spawn rate is halved for the next second (at least a
/// tenth is kept); a second under the limit gives a quarter back. The caller times the tick (the simulation itself never reads a clock, so its output
/// stays deterministic).
#[derive(Clone, Debug)]
pub struct CpuGuard {
    scale: f32,
    sum_ms: f32,
    ticks: u32,
}

impl Default for CpuGuard {
    fn default() -> Self {
        CpuGuard { scale: 1.0, sum_ms: 0.0, ticks: 0 }
    }
}

impl CpuGuard {
    pub const LIMIT_MS: f32 = 0.25;

    /// Record one tick's time; returns the rate scale to use from now on.
    pub fn observe(&mut self, ms: f32) -> f32 {
        self.sum_ms += ms;
        self.ticks += 1;
        if self.ticks >= 20 {
            let avg = self.sum_ms / self.ticks as f32;
            self.scale = if avg > Self::LIMIT_MS { (self.scale * 0.5).max(0.1) } else { (self.scale + 0.25).min(1.0) };
            self.sum_ms = 0.0;
            self.ticks = 0;
        }
        self.scale
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }
}

/// One alive particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub pos: [f64; 3],
    pub prev: [f64; 3],
    pub vel: [f32; 3],
    pub age: u16,
    pub life: u16,
    /// Index into [`AtmosSet::emitters`].
    pub emitter: u16,
    /// Edge length in blocks.
    pub size: f32,
    pub frame: u16,
    /// Radians.
    pub rot: f32,
    /// 1, or 2 for an additive sprite (how much of the alive cap it takes).
    pub cost: u8,
}

/// What the renderers draw for a particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub pos: [f64; 3],
    /// At most 0.5 block (the fill guard).
    pub half_size: f32,
    /// RGBA with the fades applied.
    pub color: [f32; 4],
    /// The frame of the strip (or the offset from the first `particles.png` frame).
    pub frame: u32,
    pub rot: f32,
    pub emitter: usize,
    pub tint: Tint,
    pub additive: bool,
    pub emissive: bool,
}

/// Counts for F3 and the bench.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub alive: u32,
    /// The alive cap taken (additive sprites count double).
    pub alive_cost: u32,
    pub spawned_last: u32,
    pub refused_last: u32,
    pub spawned_total: u64,
    pub refused_total: u64,
}

enum Spawn {
    Done,
    /// No valid cell was found (not a refusal: nothing was wanted there).
    NoCell,
    /// The alive cap is full.
    Full,
}

#[derive(Clone, Debug)]
pub struct AtmosSim {
    rng: SplitMix64,
    noise_seed: u64,
    pub particles: Vec<Particle>,
    accum: Vec<f32>,
    quality: Quality,
    rate_scale: f32,
    tick_no: u64,
    alive_cost: u32,
    pub stats: Stats,
}

impl AtmosSim {
    /// A simulation seeded for this client (the seed only changes the picture, never the rules).
    pub fn new(seed: u64, quality: Quality) -> AtmosSim {
        let mut rng = SplitMix64::new(seed);
        let noise_seed = rng.next_u64();
        AtmosSim { rng, noise_seed, particles: Vec::new(), accum: Vec::new(), quality, rate_scale: 1.0, tick_no: 0, alive_cost: 0, stats: Stats::default() }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    pub fn set_quality(&mut self, q: Quality) {
        self.quality = q;
        if q == Quality::Off {
            self.clear();
        }
    }

    /// The CPU guard's scale (1 = full rate).
    pub fn set_rate_scale(&mut self, s: f32) {
        self.rate_scale = s.clamp(0.0, 1.0);
    }

    /// Drop every particle (a dimension change, a disconnect, a new pack set).
    pub fn clear(&mut self) {
        self.particles.clear();
        self.accum.clear();
        self.alive_cost = 0;
        self.stats.alive = 0;
        self.stats.alive_cost = 0;
    }

    /// One 20 Hz step. `weights` are the blended profile weights (see [`super::blend`]); `cam` the camera's position.
    pub fn tick(&mut self, set: &AtmosSet, weights: &[(usize, f32)], env: &Env, world: &dyn AtmosWorld, cam: [f64; 3]) {
        self.tick_no += 1;
        self.stats.spawned_last = 0;
        self.stats.refused_last = 0;
        let budget = self.quality.budget();
        if budget.alive == 0 {
            if !self.particles.is_empty() {
                self.clear();
            }
            return;
        }
        self.advance(set, env, world, cam);
        if !weights.is_empty() {
            self.spawn(set, weights, env, world, cam, budget);
        }
        self.stats.alive = self.particles.len() as u32;
        self.stats.alive_cost = self.alive_cost;
    }

    fn advance(&mut self, set: &AtmosSet, env: &Env, world: &dyn AtmosWorld, cam: [f64; 3]) {
        let seed = self.noise_seed;
        let t_s = (self.tick_no % (1 << 20)) as f32 / 20.0;
        let mut cost = 0u32;
        self.particles.retain_mut(|p| {
            let Some(entry) = set.emitters.get(p.emitter as usize) else { return false };
            let def = &entry.def;
            p.prev = p.pos;
            p.age += 1;
            if p.age >= p.life {
                return false;
            }
            p.vel[1] -= def.gravity;
            for v in &mut p.vel {
                *v *= def.drag;
            }
            let mut d = [f64::from(p.vel[0]), f64::from(p.vel[1]), f64::from(p.vel[2])];
            d[0] += f64::from(env.wind[0] * def.wind);
            d[2] += f64::from(env.wind[1] * def.wind);
            let tb = &def.turbulence;
            if tb.strength > 0.0 {
                let shift = f64::from(tb.speed * t_s);
                let q = |c: f64, s: f64| ((c - s).rem_euclid(4096.0) / f64::from(tb.scale)) as f32;
                let n = vec_noise(seed, [q(p.pos[0], shift), q(p.pos[1], 0.0), q(p.pos[2], 0.0)]);
                for (dk, nk) in d.iter_mut().zip(n) {
                    *dk += f64::from(nk * tb.strength);
                }
            }
            for (pk, dk) in p.pos.iter_mut().zip(d) {
                *pk += dk;
            }
            if def.spin != 0.0 {
                p.rot += def.spin.to_radians();
            }
            if (p.pos[0] - cam[0]).abs() > FAR || (p.pos[1] - cam[1]).abs() > FAR || (p.pos[2] - cam[2]).abs() > FAR {
                return false;
            }
            if def.collide == Collide::Die && !matches!(world.cell(p.pos[0].floor() as i32, p.pos[1].floor() as i32, p.pos[2].floor() as i32), Some(Cell::Air | Cell::Water | Cell::Leaves | Cell::Other)) {
                return false;
            }
            cost += u32::from(p.cost);
            true
        });
        self.alive_cost = cost;
    }

    fn spawn(&mut self, set: &AtmosSet, weights: &[(usize, f32)], env: &Env, world: &dyn AtmosWorld, cam: [f64; 3], budget: Budget) {
        if self.accum.len() != set.emitters.len() {
            self.accum.resize(set.emitters.len(), 0.0);
        }
        // (emitter, profile, spawns wanted this tick)
        let mut wants: Vec<(usize, usize, u32)> = Vec::new();
        let mut active = 0usize;
        for &(pi, w) in weights {
            let Some(profile) = set.profiles.get(pi) else { continue };
            if w <= 0.0 {
                continue;
            }
            for &ei in &profile.emitters {
                if active >= budget.emitters {
                    break;
                }
                let def = &set.emitters[ei].def;
                if !def.when.time_ok(env.time) || !def.when.dimension_ok(env.dimension) || !def.when.weather_ok(env.weather, true) {
                    continue;
                }
                active += 1;
                self.accum[ei] = (self.accum[ei] + def.rate * w * self.rate_scale / 20.0).min(64.0);
                let n = self.accum[ei].floor();
                self.accum[ei] -= n;
                if n >= 1.0 {
                    wants.push((ei, pi, n as u32));
                }
            }
        }
        let mut left = budget.spawns;
        while left > 0 {
            let mut any = false;
            for want in wants.iter_mut().filter(|w| w.2 > 0) {
                if left == 0 {
                    break;
                }
                want.2 -= 1;
                any = true;
                match self.try_spawn(set, want.0, want.1, env, world, cam, budget.alive) {
                    Spawn::Done => {
                        left -= 1;
                        self.stats.spawned_last += 1;
                        self.stats.spawned_total += 1;
                    }
                    Spawn::NoCell => {}
                    Spawn::Full => {
                        self.stats.refused_last += 1;
                        self.stats.refused_total += 1;
                    }
                }
            }
            if !any {
                break;
            }
        }
        // what the per-tick cap held back
        let held: u32 = wants.iter().map(|w| w.2).sum();
        self.stats.refused_last += held;
        self.stats.refused_total += u64::from(held);
    }

    #[allow(clippy::too_many_arguments)]
    fn try_spawn(&mut self, set: &AtmosSet, ei: usize, pi: usize, env: &Env, world: &dyn AtmosWorld, cam: [f64; 3], alive_cap: u32) -> Spawn {
        let def = &set.emitters[ei].def;
        let profile = &set.profiles[pi];
        let cost: u32 = if def.blend == Blend::Additive { 2 } else { 1 };
        if self.alive_cost + cost > alive_cap {
            return Spawn::Full;
        }
        let (cx, cy, cz) = (cam[0].floor() as i32, cam[1].floor() as i32, cam[2].floor() as i32);
        let r = def.radius.floor() as i32;
        for _ in 0..SPAWN_TRIES {
            let (x, y, z) = match def.area {
                Area::Air | Area::Ceiling | Area::Water | Area::Leaves => (cx + self.rng.offset(r), cy + self.rng.offset(r), cz + self.rng.offset(r)),
                Area::Surface => {
                    let (x, z) = (cx + self.rng.offset(r), cz + self.rng.offset(r));
                    let Some(h) = world.height(x, z) else { continue };
                    (x, h + def.offset.floor() as i32, z)
                }
                Area::Sky => {
                    let (x, z) = (cx + self.rng.offset(r), cz + self.rng.offset(r));
                    (x, cy + def.height.floor() as i32, z)
                }
            };
            let Some(here) = world.cell(x, y, z) else { continue };
            let shape_ok = match def.area {
                Area::Air | Area::Surface => here == Cell::Air,
                Area::Sky => here == Cell::Air && world.height(x, z).is_some_and(|h| h <= y),
                Area::Water => here == Cell::Water,
                Area::Leaves => here == Cell::Air && world.cell(x, y + 1, z) == Some(Cell::Leaves),
                Area::Ceiling => here == Cell::Air && (1..=4).find_map(|dy| world.cell(x, y + dy, z).filter(|c| *c != Cell::Air)) == Some(Cell::Solid),
            };
            if !shape_ok || !profile.has_biome(world.biome(x, y, z)) {
                continue;
            }
            let wh = &def.when;
            if wh.y.is_some() || wh.depth_below_surface.is_some() {
                let Some(h) = world.height(x, z) else { continue };
                if !wh.cell_ok(y, h - y) {
                    continue;
                }
            }
            if !wh.weather_ok(env.weather, wh.weather == super::def::WeatherCond::Snow && world.cold(x, y, z)) {
                continue;
            }
            if def.light != [0, 15] {
                let (s, b) = world.light(x, y, z);
                let l = match def.light_source {
                    LightSource::Any => s.max(b),
                    LightSource::Sky => s,
                    LightSource::Block => b,
                };
                if l < def.light[0] || l > def.light[1] {
                    continue;
                }
            }
            let pos = [f64::from(x) + f64::from(self.rng.next_f32()), f64::from(y) + f64::from(self.rng.next_f32()), f64::from(z) + f64::from(self.rng.next_f32())];
            let mut vel = [0.0f32; 3];
            for (k, v) in vel.iter_mut().enumerate() {
                *v = self.rng.range_f32(def.velocity[0][k], def.velocity[1][k]);
            }
            let life = self.rng.range_u32(def.lifetime[0], def.lifetime[1]);
            let size = self.rng.range_f32(def.size[0], def.size[1]);
            let frame = if def.frame_mode == FrameMode::Random && def.frames > 1 { self.rng.below(def.frames) } else { 0 };
            let rot = if def.spin != 0.0 { self.rng.next_f32() * std::f32::consts::TAU } else { 0.0 };
            self.particles.push(Particle { pos, prev: pos, vel, age: 0, life: life as u16, emitter: ei as u16, size, frame: frame as u16, rot, cost: cost as u8 });
            self.alive_cost += cost;
            return Spawn::Done;
        }
        Spawn::NoCell
    }

    /// The draw list at `partial` (0..1) between the last two ticks.
    pub fn instances(&self, set: &AtmosSet, partial: f32) -> Vec<Instance> {
        let mut out = Vec::with_capacity(self.particles.len());
        for p in &self.particles {
            let Some(entry) = set.emitters.get(p.emitter as usize) else { continue };
            let def = &entry.def;
            let t = f32::from(p.age) / f32::from(p.life.max(1));
            let mut color = gradient_at(&def.color_over_life, t);
            let (age, life) = (u32::from(p.age), u32::from(p.life));
            let mut fade = 1.0f32;
            if def.fade_in > 0 && age < def.fade_in {
                fade = fade.min(age as f32 / def.fade_in as f32);
            }
            if def.fade_out > 0 && life - age < def.fade_out {
                fade = fade.min((life - age) as f32 / def.fade_out as f32);
            }
            color[3] *= fade.clamp(0.0, 1.0);
            let frame = match def.frame_mode {
                FrameMode::Random => u32::from(p.frame),
                FrameMode::OverLife => (age as f32 / 20.0 * def.fps) as u32 % def.frames.max(1),
            };
            let k = f64::from(partial.clamp(0.0, 1.0));
            let pos = [p.prev[0] + (p.pos[0] - p.prev[0]) * k, p.prev[1] + (p.pos[1] - p.prev[1]) * k, p.prev[2] + (p.pos[2] - p.prev[2]) * k];
            out.push(Instance {
                pos,
                half_size: (p.size * curve_at(&def.size_over_life, t, 1.0) * 0.5).min(0.5),
                color,
                frame,
                rot: p.rot,
                emitter: p.emitter as usize,
                tint: def.tint,
                additive: def.blend == Blend::Additive,
                emissive: def.emissive,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::def::{ColorKey, CurveKey, EmitterDef, ProfileDef, TimeCond, Turbulence, When, WeatherCond};
    use super::super::test_set;
    use super::*;

    /// Solid below y 64, air above; biome 1 for x < 0, biome 2 from x 0; optional roof, water and leaves.
    struct Flat {
        roof: Option<i32>,
        water_x: Option<i32>,
        leaves: bool,
        loaded: bool,
        cold: bool,
    }

    impl Flat {
        fn new() -> Flat {
            Flat { roof: None, water_x: None, leaves: false, loaded: true, cold: false }
        }
    }

    impl AtmosWorld for Flat {
        fn cell(&self, x: i32, y: i32, _z: i32) -> Option<Cell> {
            if !self.loaded {
                return None;
            }
            Some(if y < 64 || self.roof == Some(y) {
                Cell::Solid
            } else if self.leaves && y == 70 {
                Cell::Leaves
            } else if self.water_x.is_some_and(|wx| x >= wx) && y < 66 {
                Cell::Water
            } else {
                Cell::Air
            })
        }
        fn biome(&self, x: i32, _y: i32, _z: i32) -> u32 {
            if x < 0 {
                1
            } else {
                2
            }
        }
        fn light(&self, _x: i32, y: i32, _z: i32) -> (u8, u8) {
            if y >= 64 {
                (15, 0)
            } else {
                (0, 3)
            }
        }
        fn height(&self, _x: i32, _z: i32) -> Option<i32> {
            self.loaded.then_some(64)
        }
        fn cold(&self, _x: i32, _y: i32, _z: i32) -> bool {
            self.cold
        }
    }

    const CAM: [f64; 3] = [0.0, 66.0, 0.0];

    fn run(set: &AtmosSet, w: &Flat, env: &Env, seed: u64, q: Quality, ticks: usize) -> AtmosSim {
        let mut s = AtmosSim::new(seed, q);
        let weights = [(0, 1.0)];
        for _ in 0..ticks {
            s.tick(set, &weights, env, w, CAM);
        }
        s
    }

    fn one(def: EmitterDef, ids: &[u32]) -> AtmosSet {
        test_set(ProfileDef { biomes: vec!["x".into()], emitters: vec!["e".into()], ..ProfileDef::default() }, vec![("e", def)], ids)
    }

    fn busy() -> EmitterDef {
        EmitterDef { area: Area::Surface, rate: 400.0, lifetime: [200, 300], radius: 16.0, ..EmitterDef::default() }
    }

    #[test]
    fn deterministic_per_seed() {
        let set = one(EmitterDef { turbulence: Turbulence { strength: 0.05, ..Turbulence::default() }, rate: 40.0, ..busy() }, &[1, 2]);
        let (w, env) = (Flat::new(), Env::default());
        let a = run(&set, &w, &env, 99, Quality::High, 150);
        let b = run(&set, &w, &env, 99, Quality::High, 150);
        assert!(a.particles.len() > 50);
        assert_eq!(a.particles, b.particles);
        assert_eq!(a.stats, b.stats);
        let c = run(&set, &w, &env, 100, Quality::High, 150);
        assert_ne!(a.particles, c.particles);
    }

    #[test]
    fn budget_caps_hold_for_every_quality() {
        let set = one(busy(), &[1, 2]);
        let (w, env) = (Flat::new(), Env::default());
        for q in Quality::ALL {
            let b = q.budget();
            let mut s = AtmosSim::new(1, q);
            let weights = [(0, 1.0)];
            for _ in 0..300 {
                s.tick(&set, &weights, &env, &w, CAM);
                assert!(s.stats.spawned_last <= b.spawns, "{q:?}: {} spawns in a tick", s.stats.spawned_last);
                assert!(s.particles.len() as u32 <= b.alive, "{q:?}: {} alive", s.particles.len());
            }
            if q == Quality::Off {
                assert!(s.particles.is_empty() && s.stats.spawned_total == 0);
            } else {
                assert_eq!(s.particles.len() as u32, b.alive, "{q:?} fills to its cap");
                assert!(s.stats.refused_total > 0, "{q:?} refuses at the cap");
            }
        }
    }

    #[test]
    fn additive_counts_double_and_refusal_does_not_drop_the_old() {
        let set = one(EmitterDef { blend: Blend::Additive, ..busy() }, &[1, 2]);
        let (w, env) = (Flat::new(), Env::default());
        let s = run(&set, &w, &env, 3, Quality::Low, 200);
        assert_eq!(s.particles.len(), 256);
        assert_eq!(s.stats.alive_cost, 512);
        // the first particle spawned is still alive and in front: nothing was dropped to make room (a life is 200 ticks or more)
        assert_eq!(s.particles[0].age, 199);
    }

    #[test]
    fn no_weights_does_nothing() {
        let set = one(busy(), &[1, 2]);
        let (w, env) = (Flat::new(), Env::default());
        let mut s = AtmosSim::new(5, Quality::High);
        for _ in 0..40 {
            s.tick(&set, &[], &env, &w, CAM);
        }
        assert!(s.particles.is_empty() && s.stats.spawned_total == 0);
        // an empty set, weights pointing nowhere, a zero weight
        let empty = AtmosSet::default();
        s.tick(&empty, &[(3, 1.0)], &env, &w, CAM);
        s.tick(&set, &[(0, 0.0)], &env, &w, CAM);
        assert!(s.particles.is_empty());
    }

    #[test]
    fn particles_end_and_rate_follows_weight() {
        let set = one(EmitterDef { area: Area::Surface, rate: 20.0, lifetime: [10, 10], ..EmitterDef::default() }, &[1, 2]);
        let (w, env) = (Flat::new(), Env::default());
        let mut full = AtmosSim::new(2, Quality::High);
        let mut half = AtmosSim::new(2, Quality::High);
        for _ in 0..200 {
            full.tick(&set, &[(0, 1.0)], &env, &w, CAM);
            half.tick(&set, &[(0, 0.5)], &env, &w, CAM);
        }
        // 20 per second = 1 per tick; a life of 10 ticks keeps about 10 alive
        assert!((9..=10).contains(&full.particles.len()), "{}", full.particles.len());
        assert!((4..=5).contains(&half.particles.len()), "{}", half.particles.len());
        assert!(full.particles.iter().all(|p| p.age < p.life));
        let spawned = full.stats.spawned_total;
        assert!((199..=200).contains(&spawned), "{spawned}");
    }

    #[test]
    fn only_spawns_in_the_profiles_biomes() {
        // the profile applies to biome 1 (x < 0) only
        let set = one(EmitterDef { area: Area::Surface, rate: 100.0, lifetime: [200, 200], ..EmitterDef::default() }, &[1]);
        let s = run(&set, &Flat::new(), &Env::default(), 4, Quality::High, 100);
        assert!(s.particles.len() > 100);
        assert!(s.particles.iter().all(|p| p.pos[0] < 0.0 && p.pos[0] >= -17.0), "all in the biome's cells");
        // biome 2 listed too: both sides
        let set = one(EmitterDef { area: Area::Surface, rate: 100.0, lifetime: [200, 200], ..EmitterDef::default() }, &[1, 2]);
        let s = run(&set, &Flat::new(), &Env::default(), 4, Quality::High, 100);
        assert!(s.particles.iter().any(|p| p.pos[0] > 0.0) && s.particles.iter().any(|p| p.pos[0] < 0.0));
    }

    #[test]
    fn spawn_areas() {
        let (env, ids) = (Env::default(), [1u32, 2]);
        let look = |area: Area, w: &Flat, extra: EmitterDef| {
            let def = EmitterDef { area, rate: 100.0, lifetime: [300, 300], ..extra };
            run(&one(def, &ids), w, &env, 8, Quality::High, 30)
        };
        // air: above the ground only
        let s = look(Area::Air, &Flat::new(), EmitterDef::default());
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| p.pos[1] >= 64.0));
        // surface: right on the ground, plus the offset
        let s = look(Area::Surface, &Flat::new(), EmitterDef { offset: 2.0, ..EmitterDef::default() });
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| (66.0..67.0).contains(&p.pos[1])));
        // ceiling: only under a roof (y 68), within 4 of it
        let s = look(Area::Ceiling, &Flat { roof: Some(68), ..Flat::new() }, EmitterDef::default());
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| (64.0..68.0).contains(&p.pos[1])));
        assert!(look(Area::Ceiling, &Flat::new(), EmitterDef::default()).particles.is_empty(), "no roof, no ceiling spawns");
        // water: inside water cells (x >= 0, y < 66)
        let s = look(Area::Water, &Flat { water_x: Some(0), ..Flat::new() }, EmitterDef::default());
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| p.pos[0] >= 0.0 && p.pos[1] < 66.0));
        // leaves: right under the leaf layer at y 70
        let s = look(Area::Leaves, &Flat { leaves: true, ..Flat::new() }, EmitterDef::default());
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| (69.0..70.0).contains(&p.pos[1])));
        // sky: a slab above the camera, where the sky is open
        let s = look(Area::Sky, &Flat::new(), EmitterDef { height: 10.0, ..EmitterDef::default() });
        assert!(!s.particles.is_empty() && s.particles.iter().all(|p| (76.0..77.0).contains(&p.pos[1])));
        // a camera under the ground: the sky slab is in the rock, nothing spawns
        let mut deep = AtmosSim::new(1, Quality::High);
        let set = one(EmitterDef { area: Area::Sky, height: 8.0, rate: 100.0, ..EmitterDef::default() }, &ids);
        for _ in 0..20 {
            deep.tick(&set, &[(0, 1.0)], &env, &Flat::new(), [0.0, 40.0, 0.0]);
        }
        assert!(deep.particles.is_empty());
    }

    #[test]
    fn conditions_gate_spawns() {
        let w = Flat::new();
        let spawned = |when: When, env: Env, cold: bool| {
            let set = one(EmitterDef { rate: 100.0, when, ..EmitterDef::default() }, &[1, 2]);
            run(&set, &Flat { cold, ..w_clone(&w) }, &env, 6, Quality::High, 20).stats.spawned_total
        };
        let night = When { time: TimeCond::Night, ..When::default() };
        assert_eq!(spawned(night.clone(), Env { time: 6000, ..Env::default() }, false), 0);
        assert!(spawned(night, Env { time: 15000, ..Env::default() }, false) > 0);
        let snow = When { weather: WeatherCond::Snow, ..When::default() };
        let rain = Env { weather: Weather::Rain, ..Env::default() };
        assert_eq!(spawned(snow.clone(), Env::default(), true), 0, "clear weather");
        assert_eq!(spawned(snow.clone(), rain, false), 0, "rain in a warm biome is not snow");
        assert!(spawned(snow, rain, true) > 0);
        assert_eq!(spawned(When { dimension: Some(-1), ..When::default() }, Env::default(), false), 0);
        assert_eq!(spawned(When { y: Some([0, 60]), ..When::default() }, Env::default(), false), 0, "the cells are above y 60");
        assert!(spawned(When { depth_below_surface: Some([-10, -1]), ..When::default() }, Env::default(), false) > 0);
        // light: sky 15 above the ground; block light 0 there
        let set = one(EmitterDef { rate: 100.0, light: [0, 5], light_source: LightSource::Block, ..EmitterDef::default() }, &[1, 2]);
        assert!(run(&set, &w, &Env::default(), 6, Quality::High, 20).stats.spawned_total > 0);
        let set = one(EmitterDef { rate: 100.0, light: [0, 5], light_source: LightSource::Sky, ..EmitterDef::default() }, &[1, 2]);
        assert_eq!(run(&set, &w, &Env::default(), 6, Quality::High, 20).stats.spawned_total, 0);
    }

    fn w_clone(w: &Flat) -> Flat {
        Flat { roof: w.roof, water_x: w.water_x, leaves: w.leaves, loaded: w.loaded, cold: w.cold }
    }

    #[test]
    fn unloaded_world_spawns_nothing_and_does_not_crash() {
        let set = one(EmitterDef { rate: 100.0, collide: Collide::Die, ..EmitterDef::default() }, &[1, 2]);
        for area in [Area::Air, Area::Surface, Area::Ceiling, Area::Water, Area::Leaves, Area::Sky] {
            let set = one(EmitterDef { area, rate: 100.0, ..EmitterDef::default() }, &[1, 2]);
            let s = run(&set, &Flat { loaded: false, ..Flat::new() }, &Env::default(), 1, Quality::High, 10);
            assert!(s.particles.is_empty());
        }
        // particles alive when their chunk unloads end (collide: die reads a missing cell as solid)
        let mut s = run(&set, &Flat::new(), &Env::default(), 1, Quality::High, 10);
        assert!(!s.particles.is_empty());
        s.tick(&set, &[], &Env::default(), &Flat { loaded: false, ..Flat::new() }, CAM);
        assert!(s.particles.is_empty());
        // a camera at the coordinate limits and below the world
        let mut s = AtmosSim::new(1, Quality::High);
        for cam in [[29_999_990.0, 300.0, -29_999_990.0], [0.0, -500.0, 0.0]] {
            s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), cam);
        }
    }

    #[test]
    fn motion_gravity_wind_collision() {
        let ids = [1u32, 2];
        let base = EmitterDef { area: Area::Surface, rate: 20.0, lifetime: [60, 60], size: [0.1, 0.1], ..EmitterDef::default() };
        // gravity pulls down, wind pushes along its share
        let set = one(EmitterDef { gravity: 0.02, wind: 0.5, ..base.clone() }, &ids);
        let env = Env { wind: [0.1, -0.2], ..Env::default() };
        let mut s = AtmosSim::new(1, Quality::High);
        s.tick(&set, &[(0, 1.0)], &env, &Flat::new(), CAM);
        let p0 = s.particles[0];
        s.tick(&set, &[(0, 1.0)], &env, &Flat::new(), CAM);
        let p1 = s.particles[0];
        assert!(p1.pos[1] < p0.pos[1]);
        assert!((p1.pos[0] - p0.pos[0] - 0.05).abs() < 1e-6 && (p1.pos[2] - p0.pos[2] + 0.1).abs() < 1e-5);
        // drag shrinks the velocity
        let set = one(EmitterDef { velocity: [[0.2, 0.0, 0.0], [0.2, 0.0, 0.0]], drag: 0.5, ..base.clone() }, &ids);
        let mut s = AtmosSim::new(1, Quality::High);
        for _ in 0..3 {
            s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        }
        assert!((s.particles[0].vel[0] - 0.2 * 0.25).abs() < 1e-6, "{}", s.particles[0].vel[0]);
        // die on the ground
        let set = one(EmitterDef { gravity: 0.1, collide: Collide::Die, rate: 5.0, lifetime: [200, 200], ..base.clone() }, &ids);
        let mut s = AtmosSim::new(1, Quality::High);
        for _ in 0..120 {
            s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        }
        assert!(s.particles.iter().all(|p| p.pos[1] >= 64.0));
        // turbulence moves a still particle, the same way for the same seed
        let set = one(EmitterDef { turbulence: Turbulence { strength: 0.1, scale: 4.0, speed: 2.0 }, ..base }, &ids);
        let mut s = AtmosSim::new(1, Quality::High);
        s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        let a = s.particles[0].pos;
        s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        assert_ne!(a, s.particles[0].pos);
    }

    #[test]
    fn instances_apply_curves_fades_and_the_size_cap() {
        let def = EmitterDef {
            area: Area::Surface,
            rate: 20.0,
            lifetime: [20, 20],
            size: [1.0, 1.0],
            size_over_life: vec![CurveKey { t: 0.0, v: 1.0 }, CurveKey { t: 1.0, v: 4.0 }],
            color_over_life: vec![ColorKey { t: 0.0, color: [1.0, 0.0, 0.0, 1.0] }, ColorKey { t: 1.0, color: [0.0, 0.0, 1.0, 1.0] }],
            fade_in: 4,
            fade_out: 4,
            frames: 4,
            frame_mode: FrameMode::OverLife,
            fps: 20.0,
            tint: Tint::BiomeFoliage,
            blend: Blend::Additive,
            emissive: true,
            ..EmitterDef::default()
        };
        let set = one(def, &[1, 2]);
        let mut s = AtmosSim::new(1, Quality::High);
        for _ in 0..11 {
            s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        }
        let list = s.instances(&set, 1.0);
        assert_eq!(list.len(), s.particles.len());
        let oldest = list.iter().zip(&s.particles).max_by_key(|(_, p)| p.age).unwrap();
        assert_eq!(oldest.1.age, 10);
        let i = oldest.0;
        assert_eq!(i.half_size, 0.5, "the fill guard caps the half size");
        assert!((i.color[0] - 0.5).abs() < 1e-5 && (i.color[2] - 0.5).abs() < 1e-5 && i.color[3] == 1.0);
        assert_eq!(i.frame, 10 % 4);
        assert!(i.additive && i.emissive && i.tint == Tint::BiomeFoliage);
        let youngest = list.iter().zip(&s.particles).min_by_key(|(_, p)| p.age).unwrap();
        assert!(youngest.0.color[3] < 0.5, "fading in");
        // the interpolation runs from the last position to this one
        let mid = s.instances(&set, 0.0);
        assert_eq!(mid[0].pos, s.particles[0].prev);
    }

    #[test]
    fn emitter_count_is_capped_and_cap_does_not_starve() {
        // ten emitters in one profile are cut by the profile limit; here the sim limit: 8 run
        let emitters: Vec<(String, EmitterDef)> = (0..8).map(|i| (format!("e{i}"), EmitterDef { area: Area::Surface, rate: 400.0, ..EmitterDef::default() })).collect();
        let profile = ProfileDef { biomes: vec!["x".into()], emitters: emitters.iter().map(|e| e.0.clone()).collect(), ..ProfileDef::default() };
        let set = test_set(profile, emitters.iter().map(|(n, d)| (n.as_str(), d.clone())).collect(), &[1, 2]);
        let mut s = AtmosSim::new(1, Quality::Low);
        s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        // 16 spawns shared round robin: two of each emitter
        for e in 0..8u16 {
            assert_eq!(s.particles.iter().filter(|p| p.emitter == e).count(), 2);
        }
        assert!(s.stats.refused_last > 0);
    }

    #[test]
    fn guard_scales_down_and_recovers() {
        let mut g = CpuGuard::default();
        for _ in 0..19 {
            assert_eq!(g.observe(1.0), 1.0);
        }
        assert_eq!(g.observe(1.0), 0.5);
        for _ in 0..20 {
            g.observe(1.0);
        }
        assert_eq!(g.scale(), 0.25);
        for _ in 0..40 {
            g.observe(1.0);
        }
        assert_eq!(g.scale(), 0.1);
        for _ in 0..20 {
            g.observe(0.01);
        }
        assert!((g.scale() - 0.35).abs() < 1e-6);
        let set = one(busy(), &[1, 2]);
        let mut s = AtmosSim::new(1, Quality::High);
        s.set_rate_scale(0.0);
        s.tick(&set, &[(0, 1.0)], &Env::default(), &Flat::new(), CAM);
        assert!(s.particles.is_empty());
    }
}
