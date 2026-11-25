//! Rock formations in the raw pass (world gen presets 2, WG-FORM; plan section 3.5; config types in `mc-worldgen-config/src/formations.rs`).
//!
//! * **Placement is a pure lattice.** One candidate per `spacing` cell of a formation definition; whether it exists, where it stands in the cell
//!   (snapped to the 4-block density grid), its radius, height, angle and shape seed are SplitMix64 hashes of `(world seed, definition index,
//!   cell)`. Nothing is drawn from the generator `Random`.
//! * **Ground.** The ground under a candidate is read from the density grid column at its (snapped) centre: the generator evaluates the 5 x 5
//!   grid of the chunk the centre lies in, which is a pure function of world coordinates, and takes the highest solid block of the corner
//!   column. The filter (biome, region, distances, water depth, ground height, slope) reads the same column, so every chunk the formation
//!   touches reaches the same verdict; results are cached per candidate.
//! * **Painting.** A chunk visits every candidate whose reach touches it, in lattice order, evaluates the shape in its own box and writes the
//!   cells that are air or water (solid ground stays). The pass runs after the surface rules and before the strata, so a formation is not
//!   dressed by the biome's top block: it carries its own `top` dressing, and a stone body in a strata biome gets the biome's bands.
//! * **The kinds of WG-PRESETS-E.** A *yardang* and a *crater* are bodies like the rest (a crater also writes its pool into the air of its
//!   bowl, which its rim seals). A *sinkhole* is the one kind that removes: it empties the cells of its shape whatever they are, except bedrock
//!   and fluids, leaves every column that holds water at the sea level alone, never stands where the centre is under water, and writes its pool
//!   and floor dressing into its own columns only. Like the bodies it is a function of the column and the lattice, so chunk order never matters.

use super::{regions, rows_for, surface2, OverworldGenerator};
use crate::biome::block;
use crate::gen_config::GenConfig;
use mc_worldgen_config::{DistanceTarget, Formation, FormationKind, FormationMaterial, HeightFrom};
use std::collections::HashMap;

const SALT: u64 = 0xF04D_A710_5EED_0001;
const CACHE_MAX: usize = 1 << 14;

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn u01(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

fn cell_hash(seed: u64, fi: usize, ix: i32, iz: i32) -> u64 {
    mix64(mix64(mix64(seed ^ SALT ^ mix64(fi as u64 + 1)).wrapping_add(ix as u32 as u64)).wrapping_add((iz as u32 as u64) << 1 | 1))
}

/// Value noise in -1..1 along the sheared slice of a 3D position (a smooth function of x, y and z).
fn noise3(seed: u64, x: f64, y: f64, z: f64, scale: f64) -> f64 {
    regions::value_noise(seed, (x + 0.61 * y) / scale, (z + 0.43 * y) / scale)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// compiled formations

struct CStrata {
    bands: Vec<(u8, u8, i32)>,
    period: i64,
    tilt: f64,
    tilt_z: f64,
    /// `(seed, scale, amplitude, octaves)`.
    wobble: Option<(u64, f64, f64, u32)>,
    min_y: i32,
    max_y: i32,
}

enum CMaterial {
    Block(u8, u8),
    Strata(CStrata),
}

struct CTop {
    block: u8,
    meta: u8,
    filler: u8,
    filler_meta: u8,
    depth: i32,
}

struct Compiled {
    f: Formation,
    idx: usize,
    reach: i32,
    taper: f64,
    material: CMaterial,
    top: Option<CTop>,
    /// The region definitions (indices of `layers.regions`) the filter allows; empty = anywhere.
    regions: Vec<usize>,
    /// The wind of the definition (radians): its yardangs point this way, give or take a quarter radian.
    wind: f64,
}

/// The formations of a config, compiled, with the cache of the verdicts.
pub(super) struct FormationSet {
    forms: Vec<Compiled>,
    seed: u64,
    /// `(definition, cell x, cell z)` -> the ground y of an accepted candidate (`None` = the filter refused it).
    cache: HashMap<(u16, i32, i32), Option<i32>>,
    regions: Option<regions::RegionSet>,
}

impl FormationSet {
    /// `None` for a config without (visible) formations. Registers the distance fields the filters read.
    pub(super) fn new(cfg: &GenConfig, seed: i64, distances: &mut surface2::DistanceFields) -> Option<Self> {
        let mut forms = Vec::new();
        let mut needs_regions = false;
        for (idx, f) in cfg.formations.iter().enumerate().filter(|(_, f)| !f.hidden) {
            let material = match &f.material {
                FormationMaterial::Stone => CMaterial::Block(block::STONE, 0),
                FormationMaterial::Block { block, meta } => CMaterial::Block((*block).clamp(1, 255) as u8, meta & 15),
                FormationMaterial::Strata(s) => {
                    let mut bands: Vec<(u8, u8, i32)> = s.bands.iter().map(|b| (b.block.clamp(0, 255) as u8, b.meta & 15, b.thickness.max(1))).collect();
                    if bands.is_empty() {
                        CMaterial::Block(block::STONE, 0)
                    } else {
                        if s.shuffle {
                            let mut h = mix64(seed as u64 ^ mix64(SALT ^ idx as u64));
                            for k in (1..bands.len()).rev() {
                                h = mix64(h);
                                bands.swap(k, (h % (k as u64 + 1)) as usize);
                            }
                        }
                        let period = bands.iter().map(|b| b.2 as i64).sum();
                        CMaterial::Strata(CStrata {
                            bands,
                            period,
                            tilt: s.tilt as f64,
                            tilt_z: s.tilt_z as f64,
                            wobble: s.wobble.map(|w| (mix64(seed as u64 ^ SALT ^ 0x30BB1E ^ idx as u64), w.scale.max(1.0) as f64, w.amplitude as f64, w.octaves.clamp(1, 4) as u32)),
                            min_y: s.min_y.unwrap_or(i32::MIN),
                            max_y: s.max_y.unwrap_or(i32::MAX),
                        })
                    }
                }
            };
            let top = f.top.map(|t| CTop {
                block: t.block.clamp(1, 255) as u8,
                meta: t.meta & 15,
                filler: t.filler_block.unwrap_or(t.block).clamp(1, 255) as u8,
                filler_meta: if t.filler_block.is_some() { t.filler_meta & 15 } else { t.meta & 15 },
                depth: t.depth.clamp(1, 8),
            });
            let regions: Vec<usize> = cfg.layers.regions.iter().enumerate().filter(|(_, r)| f.filter.regions.contains(&r.name)).map(|(i, _)| i).collect();
            needs_regions |= !f.filter.regions.is_empty();
            if let Some(d) = &f.filter.ocean_distance {
                distances.ensure(&DistanceTarget::Ocean, d.cap());
            }
            for d in &f.filter.distance {
                distances.ensure(&d.to, d.range().cap());
            }
            let wind = u01(mix64(seed as u64 ^ SALT ^ 0x5714D ^ mix64(idx as u64 + 1))) * std::f64::consts::TAU;
            forms.push(Compiled { f: f.clone(), idx, reach: f.reach(), taper: f.taper_or_default() as f64, material, top, regions, wind });
        }
        if forms.is_empty() {
            return None;
        }
        let regions = if needs_regions {
            regions::RegionSet::new(&cfg.layers).map(|mut r| {
                r.set_seed(seed);
                r
            })
        } else {
            None
        };
        Some(Self { forms, seed: seed as u64, cache: HashMap::new(), regions })
    }
}

/// The numbers of one candidate that depend on the lattice cell only.
struct Draft {
    wx: i32,
    wz: i32,
    r: f64,
    h: f64,
    angle: f64,
    span: f64,
    shape_seed: u64,
    /// A boulder's extra balls: `(x offset, z offset, radius share)`.
    balls: [(f64, f64, f64); 3],
}

impl Compiled {
    fn draft(&self, seed: u64, ix: i32, iz: i32) -> Option<Draft> {
        let f = &self.f;
        let h0 = cell_hash(seed, self.idx, ix, iz);
        if u01(h0) >= f.chance as f64 {
            return None;
        }
        let mut h = h0;
        let mut next = || {
            h = mix64(h);
            u01(h)
        };
        let sp = f.spacing as i64;
        let lerp = |r: [f32; 2], u: f64| r[0] as f64 + (r[1] - r[0]) as f64 * u;
        let wx = ((ix as i64 * sp + (next() * sp as f64) as i64) as i32) & !3;
        let wz = ((iz as i64 * sp + (next() * sp as f64) as i64) as i32) & !3;
        let r = lerp(f.radius, next());
        let height = lerp(f.height, next());
        let angle = next() * std::f64::consts::TAU;
        let span = lerp(f.span, next());
        let shape_seed = mix64(h0 ^ 0x5A4E);
        let balls = [(); 3].map(|_| {
            let a = next() * std::f64::consts::TAU;
            let d = next().sqrt() * 0.9;
            (mc_jvm::det_math::cos(a) * d, mc_jvm::det_math::sin(a) * d, 0.5 + 0.3 * next())
        });
        Some(Draft { wx, wz, r, h: height, angle, span, shape_seed, balls })
    }
}

/// A placed formation: the draft, the ground and the vertical extent.
struct Shape<'a> {
    c: &'a Compiled,
    d: &'a Draft,
    ground: i32,
    top: i32,
    base: i32,
    // arch
    half: f64,
    yc: f64,
    ha: f64,
    t_r: f64,
    cos: f64,
    sin: f64,
}

impl<'a> Shape<'a> {
    fn new(c: &'a Compiled, d: &'a Draft, ground: i32, sea: i32, height: i32) -> Option<Self> {
        if c.f.kind == FormationKind::Sinkhole {
            // `base` is the floor (the lowest emptied row), `top` the highest row the flared mouth trims
            let floor = match c.f.height_from {
                HeightFrom::Ground => ground as f64 - d.h,
                HeightFrom::Sea => (sea - 1) as f64 - d.h,
                HeightFrom::Absolute => d.h,
            }
            .round() as i32;
            let base = floor.max(SINK_MIN_Y);
            if ground - base < 3 {
                return None;
            }
            return Some(Self { c, d, ground, top: (ground + SINK_FLARE).min(height - 1), base, half: 0.0, yc: 0.0, ha: 1.0, t_r: 0.0, cos: 1.0, sin: 0.0 });
        }
        let top = match c.f.height_from {
            HeightFrom::Ground => ground as f64 + d.h,
            HeightFrom::Sea => (sea - 1) as f64 + d.h,
            HeightFrom::Absolute => d.h,
        }
        .round() as i32;
        let top = top.min(height - 1);
        if top <= ground {
            return None;
        }
        let base = (ground - c.f.foot).max(0);
        let (mut half, mut yc, mut ha, mut t_r) = (0.0, 0.0, 1.0, 0.0);
        if c.f.kind == FormationKind::Arch {
            half = (d.span * 0.5).max(2.0);
            yc = ground as f64 + (top - ground) as f64 * 0.5;
            let rise = (top as f64 - yc).max(2.0);
            t_r = d.r / (0.5 * (half + rise));
            ha = rise / (1.0 + t_r);
        }
        let mut angle = d.angle;
        if c.f.kind == FormationKind::Yardang {
            half = (d.span * 0.5).max(d.r);
            angle = c.wind + (d.angle / std::f64::consts::TAU - 0.5) * 0.5;
        }
        Some(Self { c, d, ground, top, base, half, yc, ha, t_r, cos: mc_jvm::det_math::cos(angle), sin: mc_jvm::det_math::sin(angle) })
    }

    /// A crater's bowl: `(radius at the rim, depth)`. A bowl with a pool is one block deeper than the pool, so the fluid fills it from its
    /// bottom to one block under the rim. The bowl never reaches the foot of the cone, so the body closes it from below.
    fn bowl(&self) -> (f64, f64) {
        let r = self.d.r;
        let rc = (r * self.c.f.neck as f64).clamp(1.0, (r - 2.0).max(1.0));
        let span = ((self.top - self.ground) as f64).max(1.0);
        let pool = self.c.f.pool as f64;
        let depth = if pool > 0.0 { pool + 1.0 } else { (0.7 * span).max(1.5) };
        let depth = depth.clamp(1.0, ((self.top - self.base - 1) as f64).max(1.0));
        (rc, depth)
    }

    /// Whether the cell is in the bowl of a crater (the hollow the body leaves).
    fn in_bowl(&self, x: i32, y: i32, z: i32) -> bool {
        let (rc, depth) = self.bowl();
        let dy = (self.top - y) as f64;
        let (ex, ez) = ((x - self.d.wx) as f64, (z - self.d.wz) as f64);
        dy >= 0.0 && dy < depth && ex * ex + ez * ez < rc * rc * (1.0 - dy / depth)
    }

    /// Whether the cell of a crater's bowl holds the pool: every row of the bowl under the rim's own.
    fn pool_at(&self, x: i32, y: i32, z: i32) -> bool {
        self.c.f.kind == FormationKind::Crater && self.c.f.pool > 0 && y < self.top && self.in_bowl(x, y, z)
    }

    fn wobble(&self, x: i32, y: i32, z: i32) -> f64 {
        match self.c.f.noise {
            Some(n) if n.amount > 0.0 => 1.0 + n.amount as f64 * noise3(self.d.shape_seed, x as f64, y as f64, z as f64, n.scale.max(1.0) as f64),
            _ => 1.0,
        }
    }

    /// How far the top is eroded at a column (blocks).
    fn erosion(&self, x: i32, z: i32) -> f64 {
        match (self.c.f.noise, self.c.f.kind) {
            (Some(n), FormationKind::Pillar | FormationKind::Butte | FormationKind::Hoodoo) if n.amount > 0.0 => {
                let s = (n.scale.max(1.0) * 0.6) as f64;
                let v = regions::value_noise(self.d.shape_seed ^ 0xE205, x as f64 / s, z as f64 / s);
                n.amount as f64 * self.d.r * 0.9 * (0.5 + 0.5 * v)
            }
            _ => 0.0,
        }
    }

    /// The top y of the box the shape can fill.
    fn y_top(&self) -> i32 {
        if self.c.f.kind == FormationKind::Arch {
            self.top + 2
        } else {
            self.top
        }
    }

    fn inside(&self, x: i32, y: i32, z: i32, erosion: f64) -> bool {
        let d = self.d;
        let (ex, ez) = ((x - d.wx) as f64, (z - d.wz) as f64);
        let span = ((self.top - self.ground) as f64).max(1.0);
        let t = ((y - self.ground) as f64 / span).clamp(0.0, 1.0);
        let r = d.r;
        let taper = self.c.taper;
        if erosion > 0.0 && y as f64 > self.top as f64 - erosion {
            return false;
        }
        let rr = match self.c.f.kind {
            FormationKind::Pillar => r * (1.0 - taper * t),
            FormationKind::Spire => {
                let rr = r * mc_jvm::det_math::powf(1.0 - t, 1.0 + taper);
                if rr < 0.45 {
                    return false;
                }
                rr
            }
            FormationKind::Butte => {
                let s = self.c.f.steps.max(1) as f64;
                let tt = (t * s).floor().min(s - 1.0) / s;
                r * (1.0 - taper * tt)
            }
            FormationKind::Hoodoo => {
                let neck = self.c.f.neck as f64;
                const CAP: f64 = 0.78;
                if t < CAP {
                    r * neck * (1.0 + 0.3 * (1.0 - t / CAP))
                } else {
                    let u = (t - CAP) / (1.0 - CAP);
                    r * (1.0 - 0.35 * u * u)
                }
            }
            FormationKind::Arch => {
                let (u, v) = (ex * self.cos + ez * self.sin, -ex * self.sin + ez * self.cos);
                let w = self.wobble(x, y, z);
                let leg = r * w;
                if (y as f64) <= self.yc {
                    let du = u.abs() - self.half;
                    return du * du + v * v <= leg * leg;
                }
                if v.abs() > leg {
                    return false;
                }
                let e = ((u / self.half).powi(2) + ((y as f64 - self.yc) / self.ha).powi(2)).sqrt();
                return (e - 1.0).abs() <= self.t_r * w;
            }
            FormationKind::Yardang => {
                // u runs down the wind from the nose (s = 0) to the tail (s = 1), v across
                let (u, v) = (ex * self.cos + ez * self.sin, -ex * self.sin + ez * self.cos);
                let s = (u + self.half) / (2.0 * self.half);
                if !(0.0..=1.0).contains(&s) {
                    return false;
                }
                // the plan: a blunt nose, the widest point a fifth of the way down, a tail that narrows to a point
                let plan = if s < 0.22 {
                    (s / 0.22).sqrt()
                } else {
                    let q = (s - 0.22) / 0.78;
                    1.0 - q * q
                };
                // the crest: the nose stands at over half the height, the top is just behind it, the tail sinks to a fifth
                let crest = if s < 0.15 { 0.55 + 0.45 * (s / 0.15) } else { 1.0 - 0.8 * (s - 0.15) / 0.85 };
                let w = r * plan * self.wobble(x, y, z);
                let hgt = (span * crest).max(1.0);
                let yy = (y - self.ground) as f64;
                // the waist the sand cuts into the foot
                let waist = 1.0 - 0.4 * taper;
                let half_width = if yy <= 0.0 {
                    w * waist
                } else if yy > hgt {
                    return false;
                } else {
                    let k = yy / hgt;
                    let cross = (1.0 - k * k * k).max(0.0).sqrt();
                    let cut = if k < 0.3 { waist + (1.0 - waist) * (k / 0.3) } else { 1.0 };
                    w * cross * cut
                };
                return half_width >= 0.5 && v.abs() <= half_width;
            }
            FormationKind::Crater => {
                let rho2 = ex * ex + ez * ez;
                let (rc, _) = self.bowl();
                // the cone: a concave slope from the foot to a rim a block and a half thick (the rim's radius is exact, so it holds the pool)
                let rim = rc + 1.5;
                let fall = (1.0 - t) * (0.5 + 0.5 * (1.0 - t));
                let outer = rim + (r - rim).max(0.0) * fall * self.wobble(x, y, z);
                return rho2 <= outer * outer && !self.in_bowl(x, y, z);
            }
            FormationKind::Sinkhole => {
                // rows under the ground at the centre: the throat, the bell (wider by `taper`), a rounded floor; over it the mouth flares
                let below = (self.ground - y) as f64;
                let k = if below < 0.0 {
                    1.0 - 0.06 * below
                } else {
                    let q = (below / ((self.ground - self.base) as f64).max(1.0)).clamp(0.0, 1.0);
                    let s = ((q - 0.12) / 0.6).clamp(0.0, 1.0);
                    let bell = s * s * (3.0 - 2.0 * s);
                    let round = if q > 0.85 {
                        let e = (q - 0.85) / 0.15;
                        1.0 - 0.45 * e * e
                    } else {
                        1.0
                    };
                    (1.0 + 1.5 * taper * bell) * round
                };
                let rr = r * k * self.wobble(x, y, z);
                return ex * ex + ez * ez <= rr * rr;
            }
            FormationKind::Boulder => {
                let w = self.wobble(x, y, z);
                let hh = (self.top - self.ground) as f64;
                let mut balls = [(0.0, 0.0, 1.0)].to_vec();
                balls.extend(d.balls.iter().map(|&(a, b, k)| (a * r, b * r, k)));
                return balls.iter().any(|&(ox, oz, k)| {
                    let (rh, rv) = (r * k, hh * 0.65 * k);
                    let cy = self.ground as f64 + rv * 0.55;
                    let (a, b, c) = ((ex - ox) / rh, (ez - oz) / rh, (y as f64 + 0.5 - cy) / rv.max(0.5));
                    a * a + b * b + c * c <= w
                });
            }
        };
        let rr = rr * self.wobble(x, y, z);
        ex * ex + ez * ez <= rr * rr
    }
}

impl CMaterial {
    fn at(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        match self {
            CMaterial::Block(b, m) => (*b, *m),
            CMaterial::Strata(s) => {
                if y < s.min_y || y > s.max_y {
                    return (block::STONE, 0);
                }
                let mut off = s.tilt * x as f64 / 100.0 + s.tilt_z * z as f64 / 100.0;
                if let Some((seed, scale, amp, oct)) = s.wobble {
                    let (mut sum, mut norm, mut sc, mut a) = (0.0, 0.0, scale, 1.0);
                    for o in 0..oct {
                        sum += a * regions::value_noise(seed.wrapping_add(o as u64), x as f64 / sc, z as f64 / sc);
                        norm += a;
                        sc = (sc * 0.5).max(1.0);
                        a *= 0.5;
                    }
                    off += sum / norm * amp;
                }
                let mut k = ((y as f64 + off).floor() as i64).rem_euclid(s.period);
                for &(b, m, t) in &s.bands {
                    if k < t as i64 {
                        return (b, m);
                    }
                    k -= t as i64;
                }
                (block::STONE, 0)
            }
        }
    }
}

#[inline]
fn writable(b: u8) -> bool {
    matches!(b, 0 | 8 | 9)
}

/// The lowest row a sinkhole empties.
const SINK_MIN_Y: i32 = 6;
/// Rows over the ground at its centre that a sinkhole's mouth trims (hummocks at the rim).
const SINK_FLARE: i32 = 5;

/// The blocks a sinkhole never changes: bedrock and the fluids.
#[inline]
fn sink_keeps(b: u8) -> bool {
    matches!(b, block::BEDROCK | block::FLOWING_WATER | block::WATER | block::FLOWING_LAVA | block::LAVA)
}

fn fluid_block(f: &Formation) -> u8 {
    match f.fluid {
        mc_worldgen_config::FormationFluid::Water => block::WATER,
        mc_worldgen_config::FormationFluid::Lava => block::LAVA,
    }
}

fn put(blocks: &mut [u8], meta: &mut Option<Vec<u8>>, idx: usize, b: u8, m: u8) {
    blocks[idx] = b;
    if m != 0 {
        surface2::put_meta(meta, blocks.len(), idx, m);
    } else if let Some(p) = meta.as_mut() {
        surface2::meta_set(p, idx, 0);
    }
}

/// One accepted formation (for the Studio's markers and the tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormationSite {
    /// Index into `GenConfig::formations`.
    pub formation: usize,
    pub x: i32,
    pub z: i32,
    /// The top solid block of the ground at the centre.
    pub ground: i32,
    /// The top of the shape (y, inclusive).
    pub top: i32,
    pub radius: f32,
}

impl OverworldGenerator {
    /// The formations of the config whose reach touches the block window `x0..=x1`, `z0..=z1` and whose filter accepts them, in the order the
    /// generator paints them. `height` is the raw chunk height.
    pub fn formation_sites(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, height: usize) -> Vec<FormationSite> {
        let Some(mut fs) = self.formations.take() else { return Vec::new() };
        let sea = self.config.terrain.sea_level;
        let mut out = Vec::new();
        self.visit_formations(&mut fs, x0, z0, x1, z1, height as i32, |_, c, d, g| {
            if let Some(s) = Shape::new(c, d, g, sea, height as i32) {
                out.push(FormationSite { formation: c.idx, x: d.wx, z: d.wz, ground: g, top: s.top, radius: d.r as f32 });
            }
        });
        self.formations = Some(fs);
        out
    }

    /// Calls `f` for every accepted candidate touching the window, in the global lattice order.
    #[allow(clippy::too_many_arguments)]
    fn visit_formations(&mut self, fs: &mut FormationSet, x0: i32, z0: i32, x1: i32, z1: i32, height: i32, mut f: impl FnMut(&mut Self, &Compiled, &Draft, i32)) {
        let rows = rows_for(height as usize);
        for fi in 0..fs.forms.len() {
            let (reach, sp) = (fs.forms[fi].reach, fs.forms[fi].f.spacing as i32);
            let (ix0, ix1) = ((x0 - reach).div_euclid(sp), (x1 + reach).div_euclid(sp));
            let (iz0, iz1) = ((z0 - reach).div_euclid(sp), (z1 + reach).div_euclid(sp));
            for ix in ix0..=ix1 {
                for iz in iz0..=iz1 {
                    let Some(d) = fs.forms[fi].draft(fs.seed, ix, iz) else { continue };
                    if d.wx + reach < x0 || d.wx - reach > x1 || d.wz + reach < z0 || d.wz - reach > z1 {
                        continue;
                    }
                    let key = (fi as u16, ix, iz);
                    let ground = match fs.cache.get(&key) {
                        Some(g) => *g,
                        None => {
                            let g = self.formation_verdict(fs, fi, &d, rows);
                            if fs.cache.len() >= CACHE_MAX {
                                fs.cache.clear();
                            }
                            fs.cache.insert(key, g);
                            g
                        }
                    };
                    if let Some(g) = ground {
                        f(self, &fs.forms[fi], &d, g);
                    }
                }
            }
        }
    }

    /// The filter of formation `fi` at a candidate: the ground y when it stands, `None` when the filter refuses it.
    fn formation_verdict(&mut self, fs: &mut FormationSet, fi: usize, d: &Draft, rows: i32) -> Option<i32> {
        let c = &fs.forms[fi];
        if self.feature_near_foreign(d.wx, d.wz, c.reach) {
            return None;
        }
        let fl = &c.f.filter;
        if !fl.biomes.is_empty() {
            let b = self.biome_source.get_biomes(d.wx, d.wz, 1, 1);
            if !fl.biomes.contains(&b[0]) {
                return None;
            }
        }
        if !fl.regions.is_empty() {
            let def = fs.regions.as_mut().and_then(|r| r.def_at(d.wx as f64, d.wz as f64));
            if !def.is_some_and(|i| c.regions.contains(&i)) {
                return None;
            }
        }
        // the ground: the highest solid block of the density grid column at the centre
        let (cx, cz) = (d.wx >> 4, d.wz >> 4);
        let (i, j) = (((d.wx & 15) >> 2) as usize, ((d.wz & 15) >> 2) as usize);
        // (WG-PERF-C: the rows above the ones any column of the chunk can still be solid in are not evaluated; the cells there are air)
        let (grid, layers) = self.density_grid_capped(cx, cz, rows, !self.full_ground_grids, rows);
        let nrows = rows as usize;
        let ground_at = |i: usize, j: usize| -> Option<i32> {
            let col = &grid[(i * 5 + j) * nrows..][..nrows];
            (0..(layers * 8) as i32).rev().find(|&y| {
                let (k, s) = ((y / 8) as usize, (y % 8) as f64 / 8.0);
                col[k] + (col[k + 1] - col[k]) * s > 0.0
            })
        };
        let ground = ground_at(i, j)?;
        let sea = self.config.terrain.sea_level;
        let water = ((sea - 1) - ground).max(0) as f32;
        // a hole is never cut under water, nor into ground too low to hold one, nor beside water (the sea, a river, a flooded pocket: it
        // would pour in)
        if c.f.kind.carves() && (ground < sea || ground < SINK_MIN_Y + 4 || self.water_near(d.wx, d.wz, c.reach, rows, sea)) {
            return None;
        }
        if fl.depth.is_some_and(|r| !r.holds(water)) || fl.ground_y.is_some_and(|r| !r.holds(ground as f32)) {
            return None;
        }
        if let Some(max) = fl.slope_max {
            let mut worst = 0i32;
            for (di, dj) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (ni, nj) = (i as i32 + di, j as i32 + dj);
                if (0..5).contains(&ni) && (0..5).contains(&nj) {
                    if let Some(g) = ground_at(ni as usize, nj as usize) {
                        worst = worst.max((g - ground).abs());
                    }
                }
            }
            if worst as f32 > max {
                return None;
            }
        }
        let (cell_x, cell_z) = (d.wx >> 2, d.wz >> 2);
        if let Some(r) = fl.ocean_distance {
            let v = self.distances.window(&DistanceTarget::Ocean, r.cap(), &mut self.biome_source, cell_x, cell_z, 1, 1)[0];
            if !r.holds(v) {
                return None;
            }
        }
        for cond in &fl.distance {
            let r = cond.range();
            let v = self.distances.window(&cond.to, r.cap(), &mut self.biome_source, cell_x, cell_z, 1, 1)[0];
            if !r.holds(v) {
                return None;
            }
        }
        Some(ground)
    }

    /// Whether the terrain within `reach` blocks of (wx, wz) holds water: a density grid column (the 4-block grid, one step beyond the reach so
    /// the blocks between the columns count too) with a cell from the sinkhole's lowest row up to the sea level that is not solid, which the
    /// raw terrain fills with water. The grid is a function of the position alone, so the verdict does not depend on the chunk order.
    fn water_near(&mut self, wx: i32, wz: i32, reach: i32, rows: i32, sea: i32) -> bool {
        let nrows = rows as usize;
        let hi = (sea - 1).min(((nrows - 1) * 8) as i32 - 1);
        let r = reach + 4;
        // (the cells read are the ones up to `hi`: the rows above the one over them are not evaluated)
        let cap = if self.full_ground_grids { rows } else { hi.max(0) / 8 + 2 };
        let mut grids: HashMap<(i32, i32), Vec<f64>> = HashMap::new();
        let mut sx = (wx - r) & !3;
        while sx <= wx + r {
            let mut sz = (wz - r) & !3;
            while sz <= wz + r {
                let (dx, dz) = ((sx - wx) as i64, (sz - wz) as i64);
                if dx * dx + dz * dz <= (r as i64) * (r as i64) {
                    let (cx, cz) = (sx >> 4, sz >> 4);
                    let grid = match grids.entry((cx, cz)) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(self.density_grid_capped(cx, cz, rows, false, cap).0),
                    };
                    let (i, j) = (((sx & 15) >> 2) as usize, ((sz & 15) >> 2) as usize);
                    let col = &grid[(i * 5 + j) * nrows..][..nrows];
                    for y in SINK_MIN_Y..=hi {
                        let (k, s) = ((y / 8) as usize, (y % 8) as f64 / 8.0);
                        if col[k] + (col[k + 1] - col[k]) * s <= 0.0 {
                            return true;
                        }
                    }
                }
                sz += 4;
            }
            sx += 4;
        }
        false
    }

    /// Paints the formations that touch a chunk into its blocks (after the surface rules, before the strata).
    pub(super) fn apply_formations(&mut self, fs: &mut FormationSet, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let height = (blocks.len() / 256) as i32;
        let sea = self.config.terrain.sea_level;
        let (x0, z0) = (chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16));
        let mut meta = self.last_meta.take();
        self.visit_formations(fs, x0, z0, x0 + 15, z0 + 15, height, |_, c, d, ground| {
            if let Some(shape) = Shape::new(c, d, ground, sea, height) {
                if c.f.kind.carves() {
                    paint_sinkhole(&shape, x0, z0, height, sea, blocks, &mut meta);
                } else {
                    paint(&shape, x0, z0, height, blocks, &mut meta);
                }
            }
        });
        self.last_meta = meta;
    }
}

fn paint(s: &Shape, x0: i32, z0: i32, height: i32, blocks: &mut [u8], meta: &mut Option<Vec<u8>>) {
    let reach = s.c.reach;
    let (d, c) = (s.d, s.c);
    let y_hi = s.y_top().min(height - 1);
    for x in (x0.max(d.wx - reach))..=(x0 + 15).min(d.wx + reach) {
        for z in (z0.max(d.wz - reach))..=(z0 + 15).min(d.wz + reach) {
            let (dx, dz) = ((x - d.wx) as i64, (z - d.wz) as i64);
            if dx * dx + dz * dz > (reach as i64) * (reach as i64) {
                continue;
            }
            let erosion = s.erosion(x, z);
            let col = (((x - x0) * 16 + (z - z0)) * height) as usize;
            // the written run from the top of the body down (for the dressing)
            let mut run: [i32; 8] = [0; 8];
            let (mut run_len, mut first, mut run_open) = (0usize, None::<i32>, true);
            for y in (s.base..=y_hi).rev() {
                if !s.inside(x, y, z, erosion) {
                    // (a crater's pool: the air of the bowl under the rim)
                    if s.pool_at(x, y, z) && blocks[col + y as usize] == block::AIR {
                        put(blocks, meta, col + y as usize, fluid_block(&c.f), 0);
                    }
                    continue;
                }
                let idx = col + y as usize;
                if first.is_none() {
                    first = Some(y);
                }
                if !writable(blocks[idx]) {
                    run_open = false;
                    continue;
                }
                let (b, m) = c.material.at(x, y, z);
                put(blocks, meta, idx, b, m);
                if run_open && run_len < run.len() {
                    run[run_len] = y;
                    run_len += 1;
                } else {
                    run_open = false;
                }
            }
            // the dressing of the top: only when the highest cell of the body in this column was written and open sky is over it
            if let (Some(t), Some(f0)) = (&c.top, first) {
                if run_len > 0 && run[0] == f0 {
                    let above = f0 + 1;
                    if above >= height || blocks[col + above as usize] == block::AIR {
                        for (k, &y) in run[..run_len.min(t.depth as usize)].iter().enumerate() {
                            let (b, m) = if k == 0 { (t.block, t.meta) } else { (t.filler, t.filler_meta) };
                            put(blocks, meta, col + y as usize, b, m);
                        }
                    }
                }
            }
        }
    }
}

/// A sinkhole in a chunk: the cells of its shape are emptied (the lowest `pool` rows take the fluid), whatever they were, except bedrock and
/// fluids. A column that holds water at the sea level (the sea, a river, a lake basin) is left whole. The `top` dressing is laid on the floor:
/// the ground under the lowest emptied cell of a column, when that cell lies under the mouth.
fn paint_sinkhole(s: &Shape, x0: i32, z0: i32, height: i32, sea: i32, blocks: &mut [u8], meta: &mut Option<Vec<u8>>) {
    let reach = s.c.reach;
    let (d, c) = (s.d, s.c);
    let y_hi = s.top.min(height - 2);
    let y_lo = s.base.max(1);
    let pool_top = y_lo + c.f.pool as i32;
    let fluid = fluid_block(&c.f);
    let sea_row = (sea - 1).clamp(0, height - 1) as usize;
    for x in (x0.max(d.wx - reach))..=(x0 + 15).min(d.wx + reach) {
        for z in (z0.max(d.wz - reach))..=(z0 + 15).min(d.wz + reach) {
            let (dx, dz) = ((x - d.wx) as i64, (z - d.wz) as i64);
            if dx * dx + dz * dz > (reach as i64) * (reach as i64) {
                continue;
            }
            let col = (((x - x0) * 16 + (z - z0)) * height) as usize;
            if matches!(blocks[col + sea_row], block::FLOWING_WATER | block::WATER) {
                continue;
            }
            let mut lowest = None::<i32>;
            for y in (y_lo..=y_hi).rev() {
                if !s.inside(x, y, z, 0.0) {
                    continue;
                }
                let idx = col + y as usize;
                let b = blocks[idx];
                if sink_keeps(b) {
                    continue;
                }
                let new = if y < pool_top { fluid } else { block::AIR };
                if b != new {
                    put(blocks, meta, idx, new, 0);
                }
                lowest = Some(y);
            }
            // the floor: only under the hole itself, not under a hummock the mouth trimmed
            if let (Some(t), Some(low)) = (&c.top, lowest) {
                if low < s.ground - 1 {
                    for k in 0..t.depth {
                        let y = low - 1 - k;
                        if y < 1 {
                            break;
                        }
                        let idx = col + y as usize;
                        let b = blocks[idx];
                        if b == block::AIR || sink_keeps(b) {
                            break;
                        }
                        let (nb, nm) = if k == 0 { (t.block, t.meta) } else { (t.filler, t.filler_meta) };
                        put(blocks, meta, idx, nb, nm);
                    }
                }
            }
        }
    }
}
