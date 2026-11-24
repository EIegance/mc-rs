//! Regions, shore variants and river shaping (world gen presets 2, WG-REGION; plan `docs/extensions/worldgen/PRESETS-2.md` 3.1 and 3.3).
//!
//! * **Placement** ([`RegionSet`]): per region definition one candidate per `spacing` lattice cell, a pure SplitMix64 hash of `(world seed, definition,
//!   cell)`; the candidate's whole footprint lies inside its cell (the validator keeps the spacing above twice the largest footprint), so a world position
//!   belongs to at most one candidate per definition and any window, order or generator instance gives the same answer. The land / climate tests sample a
//!   private regionless copy of the biome stack (a pure query: the layers are functions of coordinates); `not_within` looks at the earlier definitions.
//! * **Fields** ([`Hit`], [`RegionCol`]): per world position the radial / edge / axis / along / inside values of the region the position is in.
//! * **Interiors**: Voronoi, rings, ridge bands and a private layer stack, evaluated per noise-biome cell by [`RegionSet::apply`] (the `Region` layer of
//!   `biome_layer.rs`, right before the ocean / river mixer).
//! * **Rivers** ([`RiverShaper`]): the valley and canyon profiles that lower the ground towards the river layer's rivers.
//!
//! Nothing here draws from the generator `Random`; a config without regions, shore variants or river entries builds none of it.

use crate::biome_layer::Layer;
use mc_worldgen_config::{LayerConfig, RegionDef, RegionField, RegionInterior, RegionShape, RiverMode, RiverStyle};
use std::collections::HashMap;

/// The flag the region layer sets on a cell (above any biome id) whose region keeps rivers out; the ocean / river mixer strips it.
pub(crate) const NO_RIVER: i32 = 1 << 16;

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn hash4(seed: u64, a: u64, b: u64, c: u64) -> u64 {
    mix64(mix64(mix64(seed ^ a.wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ b.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)) ^ c.wrapping_mul(0x1656_67b1_9e37_79f9))
}

fn u01(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise in `-1..1` at lattice coordinates `(fx, fz)` (one lattice step = 1.0); a pure hash per lattice point.
pub(crate) fn value_noise(seed: u64, fx: f64, fz: f64) -> f64 {
    let (ix, iz) = (fx.floor(), fz.floor());
    let (tx, tz) = (smooth(fx - ix), smooth(fz - iz));
    let (ix, iz) = (ix as i64, iz as i64);
    let at = |x: i64, z: i64| u01(hash4(seed, x as u64, z as u64, 0x5eed)) * 2.0 - 1.0;
    let (a, b) = (at(ix, iz), at(ix + 1, iz));
    let (c, d) = (at(ix, iz + 1), at(ix + 1, iz + 1));
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    top + (bottom - top) * tz
}

/// The per-column region fields the terrain graphs read: the definition index (`-1` outside every region) and the five fields in the order of
/// [`RegionField::ALL`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RegionCol {
    pub def: i16,
    pub f: [f32; 5],
    /// WG-VOLC: the block offset of the column from the region's centre, and the region's draws (see [`mc_worldgen_config::RegionDraws`]) and hash.
    pub rel: [f32; 2],
    pub u: [f32; 2],
    pub key: u64,
}

impl RegionCol {
    pub const OUTSIDE: RegionCol = RegionCol { def: -1, f: [1.0, 0.0, 0.0, 0.0, 0.0], rel: [0.0, 0.0], u: [0.0, 0.0], key: 0 };

    pub fn field(&self, field: usize, def: u32) -> f32 {
        if def == 0 || self.def + 1 == def as i16 {
            self.f[field]
        } else {
            RegionField::ALL[field].outside()
        }
    }
}

/// One placed region.
struct Placed {
    def: usize,
    cx: f64,
    cz: f64,
    /// Semi-axes along / across the axis (blocks, before the wobble).
    a: f64,
    b: f64,
    cos: f64,
    sin: f64,
    /// The farthest the footprint can reach from the centre (blocks).
    ext: f64,
    /// The region's own hash (interior points, private stack seed, wobble noise).
    key: u64,
    /// The Voronoi points of a patchwork interior: `(u, v)` in the unit disc and the biome.
    points: Vec<(f32, f32, i32)>,
    /// The region's draws (WG-VOLC): its size fraction and a height fraction.
    u: [f32; 2],
}

/// WG-BETA-2: the Beta blend weights of a chunk's columns.
pub(crate) struct BetaCols {
    pub shift: i32,
    pub structures: bool,
    /// The `inside` field of the Beta region per column (`x | z << 4`; 0 outside it).
    pub w: [f32; 256],
    /// Some column is inside a Beta region.
    pub any: bool,
    /// Every column has weight 1: the chunk is Beta's own.
    pub all: bool,
}

/// A placed region as the volcano cavity carver sees it: the centre, the draws and the hash.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionAnchor {
    /// The definition (1 = the first of `layers.regions`).
    pub def: u32,
    pub cx: f64,
    pub cz: f64,
    pub u: [f32; 2],
    pub key: u64,
}

/// A world position inside a region.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pid: usize,
    pub def: usize,
    /// The wobbled normalised radius (< 1 inside).
    pub rho: f32,
    /// Blocks to the (wobbled) edge.
    pub edge: f32,
    pub inside: f32,
    pub axis: f32,
    pub along: f32,
    /// The offset from the region's centre (blocks).
    pub rel: [f32; 2],
}

/// The tests a candidate has to pass need the biome stack; these are the ids that count as sea / cold.
fn is_ocean(id: i32) -> bool {
    matches!(id, 0 | 10 | 24)
}
/// The ids the region layer leaves alone (ocean, river and mushroom island cells; [`RegionSet::apply`]).
fn is_skipped_id(id: i32) -> bool {
    matches!(id, 0 | 14 | 15 | 7 | 11)
}
fn is_cold(id: i32) -> bool {
    matches!(id, 5 | 10 | 11 | 12 | 13 | 19)
}

/// The regions of a world.
pub(crate) struct RegionSet {
    defs: Vec<RegionDef>,
    /// The config the probe stack is made from (no regions, no shore variants).
    probe_cfg: LayerConfig,
    seed: u64,
    probe: Option<Layer>,
    arena: Vec<Placed>,
    cache: crate::pos_hash::PosMap<(u16, i32, i32), Option<usize>>,
    stacks: HashMap<usize, Layer>,
    /// ST-ONBOARD: the regions the Studio's Region-place tool forces (`LayerConfig::test_regions`): `(definition, x, z)`. Empty for every real world.
    forced: Vec<(usize, i32, i32)>,
    /// STUDIO-REGION-BIOME: some definition has the Beta interior (its biomes then replace the vanilla ones at the columns that are at least half Beta).
    has_beta: bool,
    /// The Beta climate of the world (made by [`set_seed`](Self::set_seed) when `has_beta`) and its biome indices per 16 x 16 tile (`x | z << 4`, tiles
    /// aligned to the chunk grid like the chunk generator's own climate windows, so the ids are the generator's to the last bit).
    beta_climate: Option<crate::beta::climate::BiomeSource>,
    beta_tiles: HashMap<(i32, i32), Box<[u8; 256]>>,
}

/// The `inside` weight from which a column is Beta's (the chunk generator's `overlay_surface` uses the same bound).
pub(crate) const BETA_HALF: f32 = 0.5;

impl RegionSet {
    /// `None` for a config without regions.
    pub(crate) fn new(cfg: &LayerConfig) -> Option<Self> {
        if cfg.regions.is_empty() {
            return None;
        }
        let mut probe_cfg = cfg.clone();
        probe_cfg.regions.clear();
        probe_cfg.shore_variants.clear();
        probe_cfg.biome_rivers.clear();
        probe_cfg.test_bed = None;
        let has_beta = cfg.regions.iter().any(|d| d.interior.beta().is_some());
        Some(Self {
            defs: cfg.regions.clone(),
            probe_cfg,
            seed: 0,
            probe: None,
            arena: Vec::new(),
            cache: Default::default(),
            stacks: HashMap::new(),
            forced: cfg.test_regions.iter().copied().filter(|f| f.0 < cfg.regions.len()).collect(),
            has_beta,
            beta_climate: None,
            beta_tiles: HashMap::new(),
        })
    }

    /// Whether some region definition has the Beta interior.
    pub(crate) fn has_beta(&self) -> bool {
        self.has_beta
    }

    /// Sets the world seed (forgets every placement made before).
    pub(crate) fn set_seed(&mut self, world_seed: i64) {
        self.seed = world_seed as u64;
        self.probe = None;
        self.arena.clear();
        self.cache.clear();
        self.stacks.clear();
        self.beta_tiles.clear();
        self.beta_climate = self.has_beta.then(|| crate::beta::climate::BiomeSource::new(world_seed));
    }

    /// Whether some region keeps rivers out (the layer then flags its cells).
    pub(crate) fn any_avoid(&self) -> bool {
        self.defs.iter().any(|d| d.rivers == RiverMode::Avoid)
    }

    fn probe_id(&mut self, x: f64, z: f64) -> i32 {
        if self.probe.is_none() {
            let mut l = Layer::init_config(self.seed as i64, &self.probe_cfg).0;
            l.set_local_world_seed(self.seed as i64);
            self.probe = Some(l);
        }
        let (cx, cz) = ((x / 4.0).floor() as i32, (z / 4.0).floor() as i32);
        self.probe.as_mut().map_or(0, |p| p.get_area(cx, cz, 1, 1)[0])
    }

    /// Forgets the placements when there are very many (called between the public operations, never in the middle of one).
    fn trim(&mut self) {
        if self.cache.len() > 16_384 {
            self.cache.clear();
            self.arena.clear();
            self.stacks.clear();
        }
    }

    /// The region of definition `d` in lattice cell `(cx, cz)`, if the cell has one (an index into the arena).
    fn placed(&mut self, d: usize, cx: i32, cz: i32) -> Option<usize> {
        let key = (d as u16, cx, cz);
        if let Some(&p) = self.cache.get(&key) {
            return p;
        }
        let r = self.place(d, cx, cz);
        self.cache.insert(key, r);
        r
    }

    fn place(&mut self, d: usize, cx: i32, cz: i32) -> Option<usize> {
        let def = self.defs[d].clone();
        let seed = self.seed;
        let h = |k: u64| hash4(seed, d as u64 + 1, ((cx as i64 as u64) << 3) ^ k, ((cz as i64 as u64) << 3) | 1);
        let sp0 = def.spacing as f64;
        let forced = self.forced.iter().find(|f| f.0 == d && ((f.1 as f64 / sp0).floor() as i32, (f.2 as f64 / sp0).floor() as i32) == (cx, cz)).map(|f| (f.1 as f64, f.2 as f64));
        if forced.is_none() && u01(h(1)) >= def.chance {
            return None;
        }
        let radius = def.radius[0] as f64 + (def.radius[1] - def.radius[0]) as f64 * u01(h(2));
        let length = match &def.interior {
            RegionInterior::Ridge { length, .. } => length[0] as f64 + (length[1] - length[0]) as f64 * u01(h(3)),
            _ => 0.0,
        };
        let angle = u01(h(4)) * std::f64::consts::PI;
        let (a, b) = def.semi_axes(radius as f32, length as f32);
        let (a, b) = (a as f64, b as f64);
        let ext = a.max(b) * (1.0 + def.wobble_amount() as f64);
        let sp = def.spacing as f64;
        let lo = ext.min(sp * 0.5);
        let hi = (sp - ext).max(sp * 0.5);
        let px = forced.map_or_else(|| (cx as f64) * sp + lo + (hi - lo) * u01(h(5)), |f| f.0);
        let pz = forced.map_or_else(|| (cz as f64) * sp + lo + (hi - lo) * u01(h(6)), |f| f.1);
        let key = h(7);
        // the Voronoi points
        let mut points = Vec::new();
        if let RegionInterior::Voronoi { cells, biomes } = &def.interior {
            let total: f64 = biomes.iter().map(|w| w.weight.max(0.0)).sum();
            for k in 0..(*cells).min(64) as u64 {
                let hk = |s: u64| hash4(key, k, s, 0xce11);
                let (r, t) = (u01(hk(1)).sqrt(), u01(hk(2)) * std::f64::consts::TAU);
                let mut pick = u01(hk(3)) * total;
                let mut id = biomes.last().map_or(0, |w| w.biome);
                for w in biomes {
                    pick -= w.weight.max(0.0);
                    if pick < 0.0 {
                        id = w.biome;
                        break;
                    }
                }
                points.push(((r * mc_jvm::det_math::cos(t)) as f32, (r * mc_jvm::det_math::sin(t)) as f32, id));
            }
        }
        // the tests
        let u = [u01(h(2)) as f32, u01(hash4(key, 0xc0de, 1, 2)) as f32];
        let p = Placed { def: d, cx: px, cz: pz, a, b, cos: mc_jvm::det_math::cos(angle), sin: mc_jvm::det_math::sin(angle), ext, key, points, u };
        if forced.is_none() && (def.allow.land_fraction_min > 0.0 || def.allow.climate != mc_worldgen_config::Climate::Any) {
            let centre = self.probe_id(p.cx, p.cz);
            match def.allow.climate {
                mc_worldgen_config::Climate::Cold if !is_cold(centre) => return None,
                mc_worldgen_config::Climate::Temperate if is_cold(centre) => return None,
                _ => {}
            }
            if def.allow.land_fraction_min > 0.0 {
                let mut land = u32::from(!is_ocean(centre));
                for k in 0..8 {
                    let t = k as f64 * std::f64::consts::FRAC_PI_4;
                    let (u, v) = (0.7 * a * mc_jvm::det_math::cos(t), 0.7 * b * mc_jvm::det_math::sin(t));
                    let (x, z) = (p.cx + u * p.cos - v * p.sin, p.cz + u * p.sin + v * p.cos);
                    land += u32::from(!is_ocean(self.probe_id(x, z)));
                }
                if (land as f64) / 9.0 < def.allow.land_fraction_min - 1e-9 {
                    return None;
                }
            }
        }
        if forced.is_none() && def.allow.not_within > 0 {
            let reach = def.allow.not_within as f64 + ext;
            for e in 0..d {
                let (spe, exte) = (self.defs[e].spacing as f64, self.defs[e].max_extent() as f64);
                let r = reach + exte;
                let (c0, c1) = (((p.cx - r) / spe).floor() as i32, ((p.cx + r) / spe).floor() as i32);
                let (z0, z1) = (((p.cz - r) / spe).floor() as i32, ((p.cz + r) / spe).floor() as i32);
                for ez in z0..=z1.min(z0 + 8) {
                    for ex in c0..=c1.min(c0 + 8) {
                        if let Some(o) = self.placed(e, ex, ez) {
                            let q = &self.arena[o];
                            let dist = ((q.cx - p.cx).powi(2) + (q.cz - p.cz).powi(2)).sqrt();
                            if dist - q.ext - ext < def.allow.not_within as f64 {
                                return None;
                            }
                        }
                    }
                }
            }
        }
        self.arena.push(p);
        Some(self.arena.len() - 1)
    }

    /// The region at block position `(x, z)`: the first definition (lowest index) whose footprint contains it.
    pub(crate) fn hit(&mut self, x: f64, z: f64) -> Option<Hit> {
        for d in 0..self.defs.len() {
            let sp = self.defs[d].spacing as f64;
            let (cx, cz) = ((x / sp).floor() as i32, (z / sp).floor() as i32);
            if let Some(pid) = self.placed(d, cx, cz) {
                if let Some(h) = self.geometry(pid, x, z) {
                    return Some(h);
                }
            }
            // (a forced region may reach over the edge of its lattice cell: the cells round the point are looked at too)
            if self.forced.iter().any(|f| f.0 == d) {
                for (ox, oz) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    if let Some(pid) = self.placed(d, cx + ox, cz + oz) {
                        if let Some(h) = self.geometry(pid, x, z) {
                            return Some(h);
                        }
                    }
                }
            }
        }
        None
    }

    fn geometry(&self, pid: usize, x: f64, z: f64) -> Option<Hit> {
        let p = &self.arena[pid];
        let def = &self.defs[p.def];
        let (dx, dz) = (x - p.cx, z - p.cz);
        let (u, v) = (dx * p.cos + dz * p.sin, -dx * p.sin + dz * p.cos);
        let (nu, nv) = ((u / p.a).abs(), (v / p.b).abs());
        let rho0 = match &def.interior {
            RegionInterior::Ridge { taper, .. } => {
                let e = (2.0 - (*taper as f64).clamp(0.0, 1.0)).max(1.0);
                mc_jvm::det_math::powf(mc_jvm::det_math::powf(nu, e) + mc_jvm::det_math::powf(nv, e), 1.0 / e)
            }
            _ => (nu * nu + nv * nv).sqrt(),
        };
        let amount = def.wobble_amount() as f64;
        let scale = def.wobble.scale as f64;
        let rho = if amount > 0.0 {
            let mut n = value_noise(p.key, x / scale, z / scale);
            if def.shape == RegionShape::Blob {
                n = n * 0.7 + 0.3 * value_noise(p.key ^ 0xb10b, x / scale * 2.3, z / scale * 2.3);
            }
            rho0 / (1.0 + amount * n)
        } else {
            rho0
        };
        if rho >= 1.0 {
            return None;
        }
        let edge = ((1.0 - rho) * p.a.min(p.b)) as f32;
        let inside = smooth((edge / def.edge.max(1) as f32) as f64) as f32;
        Some(Hit { pid, def: p.def, rho: rho as f32, edge, inside, axis: v as f32, along: (u / (2.0 * p.a) + 0.5).clamp(0.0, 1.0) as f32, rel: [dx as f32, dz as f32] })
    }

    /// The regions of the definitions `defs` (1-based; empty = all) whose centre lies within `reach` blocks of the box `(x0, z0)..=(x1, z1)`.
    /// A pure function of the world: any box gives the same regions.
    pub(crate) fn anchors_near(&mut self, defs: &[u32], x0: f64, z0: f64, x1: f64, z1: f64, reach: f64) -> Vec<RegionAnchor> {
        self.trim();
        let mut out = Vec::new();
        for d in 0..self.defs.len() {
            if !defs.is_empty() && !defs.contains(&(d as u32 + 1)) {
                continue;
            }
            let sp = self.defs[d].spacing as f64;
            let (c0, c1) = (((x0 - reach) / sp).floor() as i32, ((x1 + reach) / sp).floor() as i32);
            let (e0, e1) = (((z0 - reach) / sp).floor() as i32, ((z1 + reach) / sp).floor() as i32);
            for cz in e0..=e1.min(e0 + 8) {
                for cx in c0..=c1.min(c0 + 8) {
                    let Some(pid) = self.placed(d, cx, cz) else { continue };
                    let p = &self.arena[pid];
                    let (nx, nz) = (p.cx.clamp(x0, x1), p.cz.clamp(z0, z1));
                    if mc_jvm::det_math::hypot(p.cx - nx, p.cz - nz) <= reach {
                        out.push(RegionAnchor { def: d as u32 + 1, cx: p.cx, cz: p.cz, u: p.u, key: p.key });
                    }
                }
            }
        }
        out
    }

    /// The region fields at a block position.
    pub(crate) fn col(&mut self, x: f64, z: f64) -> RegionCol {
        match self.hit(x, z) {
            None => RegionCol::OUTSIDE,
            Some(h) => {
                let p = &self.arena[h.pid];
                RegionCol { def: h.def as i16, f: [h.rho.clamp(0.0, 1.0), h.edge, h.axis, h.along, h.inside], rel: h.rel, u: p.u, key: p.key }
            }
        }
    }

    /// The fields of a `w * h` grid of columns whose cell `(cx + i, cz + j)` sits at block `4 * cell` (index `i * h + j`, like the density grid).
    pub(crate) fn columns(&mut self, cx: i32, cz: i32, w: i32, h: i32) -> Vec<RegionCol> {
        self.trim();
        let mut out = Vec::with_capacity((w * h) as usize);
        for i in 0..w {
            for j in 0..h {
                out.push(self.col((cx + i) as f64 * 4.0, (cz + j) as f64 * 4.0));
            }
        }
        out
    }

    /// The index of the region definition at a position.
    pub(crate) fn def_at(&mut self, x: f64, z: f64) -> Option<usize> {
        self.hit(x, z).map(|h| h.def)
    }

    /// WG-BETA-2: the Beta share `(inside 0..1, y shift, structures)` of the block column `(x, z)`; `None` outside every Beta region.
    pub(crate) fn beta_weight(&mut self, x: f64, z: f64) -> Option<(f32, i32, bool)> {
        let h = self.hit(x, z)?;
        let (shift, structures) = self.defs[h.def].interior.beta()?;
        Some((h.inside, shift, structures))
    }

    /// STUDIO-REGION-BIOME: the Beta biome index (0..11) of block column `(x, z)` (the generator's own climate, read in chunk-aligned tiles).
    fn beta_index(&mut self, x: i32, z: i32) -> u8 {
        let (tx, tz) = (x >> 4, z >> 4);
        if self.beta_tiles.len() > 4096 {
            self.beta_tiles.clear();
        }
        let climate = &self.beta_climate;
        let tile = self.beta_tiles.entry((tx, tz)).or_insert_with(|| {
            let mut t = Box::new([0u8; 256]);
            if let Some(c) = climate {
                let raw = c.get_biomes(tx.wrapping_mul(16), tz.wrapping_mul(16), 16, 16);
                for xi in 0..16 {
                    for zi in 0..16 {
                        t[xi | zi << 4] = raw.biomes[xi * 16 + zi] as u8;
                    }
                }
            }
            t
        });
        tile[(x & 15) as usize | ((z & 15) as usize) << 4]
    }

    /// STUDIO-REGION-BIOME: the biome id (`beta_*`, 40..=50) of the block column `(x, z)` when it lies at least half inside a Beta region, else `None`.
    /// A pure function of the world position: the chunk generator, the biome source and the Studio's map all read the columns through it.
    pub(crate) fn beta_biome_at(&mut self, x: i32, z: i32) -> Option<i32> {
        if !self.has_beta {
            return None;
        }
        let h = self.hit(f64::from(x) + 0.5, f64::from(z) + 0.5)?;
        if h.inside < BETA_HALF || self.defs[h.def].interior.beta().is_none() {
            return None;
        }
        Some(40 + i32::from(self.beta_index(x, z)))
    }

    /// Whether a Beta region may reach the block box `(x0, z0)..=(x1, z1)` (a cheap test from the placements: no column lookups).
    fn beta_near(&mut self, x0: f64, z0: f64, x1: f64, z1: f64) -> bool {
        if !self.has_beta {
            return false;
        }
        for d in 0..self.defs.len() {
            if self.defs[d].interior.beta().is_none() {
                continue;
            }
            let sp = self.defs[d].spacing as f64;
            let reach = self.defs[d].max_extent() as f64;
            let (c0, c1) = (((x0 - reach) / sp).floor() as i32, ((x1 + reach) / sp).floor() as i32);
            let (e0, e1) = (((z0 - reach) / sp).floor() as i32, ((z1 + reach) / sp).floor() as i32);
            for cz in e0..=e1.min(e0 + 8) {
                for cx in c0..=c1.min(c0 + 8) {
                    if let Some(pid) = self.placed(d, cx, cz) {
                        let p = &self.arena[pid];
                        if p.cx + p.ext >= x0 && p.cx - p.ext <= x1 && p.cz + p.ext >= z0 && p.cz - p.ext <= z1 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// STUDIO-REGION-BIOME: puts the Beta biomes into a `sx * sz` window of block-resolution ids whose first column is `(x, z)`.
    pub(crate) fn apply_beta_blocks(&mut self, x: i32, z: i32, sx: i32, sz: i32, out: &mut [i32]) {
        if !self.has_beta || !self.beta_near(f64::from(x), f64::from(z), f64::from(x.wrapping_add(sx)), f64::from(z.wrapping_add(sz))) {
            return;
        }
        self.trim();
        for j in 0..sz {
            for i in 0..sx {
                if let Some(id) = self.beta_biome_at(x.wrapping_add(i), z.wrapping_add(j)) {
                    out[(i + j * sx) as usize] = id;
                }
            }
        }
    }

    /// WG-BETA-2: the Beta blend weights of the 256 columns of chunk `(cx, cz)` (index `x | z << 4`), a pure function of the world position.
    /// `None` when no column is in a Beta region. A column of another Beta region with a different `y_shift` than the first one in the chunk gets weight 0
    /// (two such regions never touch in practice).
    pub(crate) fn beta_cols(&mut self, cx: i32, cz: i32) -> Option<BetaCols> {
        self.trim();
        let mut cols = BetaCols { shift: 0, structures: false, w: [0.0; 256], any: false, all: true };
        for z in 0..16 {
            for x in 0..16 {
                let (bx, bz) = (f64::from(cx) * 16.0 + f64::from(x) + 0.5, f64::from(cz) * 16.0 + f64::from(z) + 0.5);
                match self.beta_weight(bx, bz) {
                    Some((w, shift, structures)) if !cols.any || shift == cols.shift => {
                        if !cols.any {
                            cols.any = true;
                            cols.shift = shift;
                            cols.structures = structures;
                        }
                        cols.w[(x | z << 4) as usize] = w;
                        cols.all &= w >= 1.0;
                    }
                    _ => cols.all = false,
                }
            }
        }
        cols.any.then_some(cols)
    }

    /// The interior biome of region hit `h` at block `(x, z)` (`None` = keep the parent; a private stack is [`stack_id`]).
    fn interior_id(&self, h: &Hit, x: f64, z: f64) -> Option<i32> {
        let p = &self.arena[h.pid];
        let def = &self.defs[h.def];
        if let Some(e) = &def.edge_biome {
            if h.edge < e.width {
                return Some(e.biome);
            }
        }
        match &def.interior {
            RegionInterior::Voronoi { .. } => {
                let (dx, dz) = (x - p.cx, z - p.cz);
                let (u, v) = (dx * p.cos + dz * p.sin, -dx * p.sin + dz * p.cos);
                let (nu, nv) = ((u / p.a) as f32, (v / p.b) as f32);
                p.points.iter().min_by(|a, b| ((a.0 - nu).powi(2) + (a.1 - nv).powi(2)).total_cmp(&((b.0 - nu).powi(2) + (b.1 - nv).powi(2)))).map(|q| q.2)
            }
            RegionInterior::Rings { rings, wobble } => {
                let mut r = h.rho as f64;
                if *wobble > 0.0 {
                    r *= 1.0 + *wobble as f64 * value_noise(p.key ^ 0x71d9, x / 192.0, z / 192.0);
                }
                rings.iter().find(|b| r >= b.from as f64 && r < b.to as f64).map(|b| b.biome)
            }
            RegionInterior::Ridge { bands, .. } => bands.iter().find(|b| h.axis >= b.from && h.axis < b.to).map(|b| b.biome),
            RegionInterior::Stack { .. } | RegionInterior::Beta { .. } => None,
        }
    }

    /// The private stack of region `pid` (made on first use).
    fn stack(&mut self, pid: usize) -> Option<&mut Layer> {
        if !self.stacks.contains_key(&pid) {
            let p = &self.arena[pid];
            let RegionInterior::Stack { table, zooms, hills } = &self.defs[p.def].interior else { return None };
            let mut l = Layer::region_stack(table, *zooms, hills);
            l.set_local_world_seed(p.key as i64);
            self.stacks.insert(pid, l);
        }
        self.stacks.get_mut(&pid)
    }

    /// Puts the regions into a `sx * sz` window of noise-biome ids whose first cell is `(x, z)` (cells of 4 blocks): cells inside a region take
    /// its interior biome (ocean, river and mushroom island cells stay), and cells of a region that keeps rivers out get the [`NO_RIVER`] flag.
    pub(crate) fn apply(&mut self, x: i32, z: i32, sx: i32, sz: i32, out: &mut [i32]) {
        self.trim();
        let flag = self.any_avoid();
        let mut hits: Vec<Option<Hit>> = Vec::with_capacity(out.len());
        // the cell bounds per private stack
        let mut bounds: std::collections::BTreeMap<usize, (i32, i32, i32, i32)> = std::collections::BTreeMap::new();
        for j in 0..sz {
            for i in 0..sx {
                let k = (i + j * sx) as usize;
                let id = out[k];
                // (frozen ocean cells are not replaced, but the vanilla mixer lets rivers cut them, so they are looked at for the river flag)
                // (ocean, river and mushroom cells are not looked at, except for a Beta region, which replaces them too)
                let h = if is_skipped_id(id) && !self.has_beta { None } else { self.hit((x.wrapping_add(i)) as f64 * 4.0 + 2.0, (z.wrapping_add(j)) as f64 * 4.0 + 2.0) };
                if let Some(h) = h {
                    if matches!(self.defs[h.def].interior, RegionInterior::Stack { .. }) {
                        let (cx, cz) = (x.wrapping_add(i), z.wrapping_add(j));
                        let e = bounds.entry(h.pid).or_insert((cx, cz, cx, cz));
                        *e = (e.0.min(cx), e.1.min(cz), e.2.max(cx), e.3.max(cz));
                    }
                }
                hits.push(h);
            }
        }
        let mut areas: HashMap<usize, (i32, i32, i32, Vec<i32>)> = HashMap::new();
        for (&pid, &(x0, z0, x1, z1)) in &bounds {
            let (ccx, ccz) = (((self.arena[pid].cx / 4.0).floor()) as i32, ((self.arena[pid].cz / 4.0).floor()) as i32);
            let (w, hgt) = (x1 - x0 + 1, z1 - z0 + 1);
            if let Some(l) = self.stack(pid) {
                let a = l.get_area(x0.wrapping_sub(ccx), z0.wrapping_sub(ccz), w, hgt);
                areas.insert(pid, (x0, z0, w, a));
            }
        }
        for j in 0..sz {
            for i in 0..sx {
                let k = (i + j * sx) as usize;
                let Some(h) = hits[k] else { continue };
                // (STUDIO-REGION-BIOME) a cell that is at least half inside a Beta region takes Beta's biome whatever the vanilla layers made there (ocean,
                // swamp, mushroom island ...); the other cells of the band keep theirs, so the border blends
                if h.inside >= BETA_HALF && self.defs[h.def].interior.beta().is_some() {
                    let (cx, cz) = ((x.wrapping_add(i)) as f64 * 4.0 + 2.0, (z.wrapping_add(j)) as f64 * 4.0 + 2.0);
                    out[k] = 40 + i32::from(self.beta_index(cx.floor() as i32, cz.floor() as i32));
                    if flag && self.defs[h.def].rivers == RiverMode::Avoid {
                        out[k] |= NO_RIVER;
                    }
                    continue;
                }
                // (the vanilla code never looks at these cells)
                if is_skipped_id(out[k]) {
                    continue;
                }
                if is_ocean(out[k]) {
                    if flag && self.defs[h.def].rivers == RiverMode::Avoid {
                        out[k] |= NO_RIVER;
                    }
                    continue;
                }
                let (bx, bz) = ((x.wrapping_add(i)) as f64 * 4.0 + 2.0, (z.wrapping_add(j)) as f64 * 4.0 + 2.0);
                let mut id = self.interior_id(&h, bx, bz);
                if id.is_none() && matches!(self.defs[h.def].interior, RegionInterior::Stack { .. }) {
                    if let Some((x0, z0, w, a)) = areas.get(&h.pid) {
                        id = a.get(((x.wrapping_add(i) - x0) + (z.wrapping_add(j) - z0) * w) as usize).copied();
                    }
                }
                if let Some(id) = id {
                    out[k] = id;
                }
                if flag && self.defs[h.def].rivers == RiverMode::Avoid {
                    out[k] |= NO_RIVER;
                }
            }
        }
    }

    /// WG-REGION rarity simulator: where the regions of every definition lie in the square `[x0, x0 + size) x [z0, z0 + size)` (blocks): the accepted
    /// candidates as `(definition, centre x, centre z, extent)`.
    pub(crate) fn candidates_in(&mut self, x0: f64, z0: f64, size: f64) -> Vec<(usize, f64, f64, f64)> {
        let mut out = Vec::new();
        for d in 0..self.defs.len() {
            let sp = self.defs[d].spacing as f64;
            let (c0, c1) = ((x0 / sp).floor() as i32, ((x0 + size) / sp).floor() as i32);
            let (z0c, z1c) = ((z0 / sp).floor() as i32, ((z0 + size) / sp).floor() as i32);
            for cz in z0c..=z1c {
                for cx in c0..=c1 {
                    if let Some(pid) = self.placed(d, cx, cz) {
                        let p = &self.arena[pid];
                        if p.cx >= x0 && p.cx < x0 + size && p.cz >= z0 && p.cz < z0 + size {
                            out.push((d, p.cx, p.cz, p.ext));
                        }
                    }
                }
            }
        }
        out
    }
}

/// Rarity of the regions of a config over a square: for each definition the number of regions whose centre lies in the square and the mean distance
/// (blocks) from a region to the nearest other of its kind (`None` below two regions).
#[derive(Clone, Debug, PartialEq)]
pub struct RegionSurvey {
    pub name: String,
    pub count: usize,
    pub per_100km2: f64,
    pub mean_nearest: Option<f64>,
    /// The first region of the kind nearest to the origin: `(x, z)` of its centre.
    pub nearest_to_origin: Option<(i64, i64)>,
}

/// Surveys the regions of `cfg` for a world seed in the square `[x0, x0 + size)^2` (blocks). Empty without regions. The numbers are the generator's
/// own placement (land and climate tests included).
pub fn survey_regions(cfg: &LayerConfig, seed: i64, x0: f64, z0: f64, size: f64) -> Vec<RegionSurvey> {
    let Some(mut set) = RegionSet::new(cfg) else { return Vec::new() };
    set.set_seed(seed);
    let all = set.candidates_in(x0, z0, size);
    let area_km2 = (size / 1000.0).powi(2);
    (0..cfg.regions.len())
        .map(|d| {
            let mine: Vec<(f64, f64)> = all.iter().filter(|c| c.0 == d).map(|c| (c.1, c.2)).collect();
            let mean_nearest = (mine.len() >= 2).then(|| {
                let sum: f64 = mine
                    .iter()
                    .map(|a| mine.iter().filter(|b| *b != a).map(|b| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()).fold(f64::INFINITY, f64::min))
                    .sum();
                sum / mine.len() as f64
            });
            let nearest_to_origin = mine.iter().min_by(|a, b| (a.0 * a.0 + a.1 * a.1).total_cmp(&(b.0 * b.0 + b.1 * b.1))).map(|a| (a.0 as i64, a.1 as i64));
            RegionSurvey { name: cfg.regions[d].name.clone(), count: mine.len(), per_100km2: mine.len() as f64 * 100.0 / area_km2, mean_nearest, nearest_to_origin }
        })
        .collect()
}

/// ST-ONBOARD: where the regions of `cfg` lie in the square `[x0, x0 + size)^2` for a world seed, for the Studio's outlines on the map:
/// `(definition index, centre x, centre z, extent)` where the extent is the largest reach of the footprint from the centre (blocks).
pub fn region_footprints(cfg: &LayerConfig, seed: i64, x0: f64, z0: f64, size: f64) -> Vec<(usize, f64, f64, f64)> {
    let Some(mut set) = RegionSet::new(cfg) else { return Vec::new() };
    set.set_seed(seed);
    let pad = cfg.regions.iter().map(|d| d.max_extent() as f64).fold(0.0, f64::max).min(16_384.0);
    set.candidates_in(x0 - pad, z0 - pad, size + 2.0 * pad).into_iter().filter(|c| c.1 + c.3 >= x0 && c.1 - c.3 <= x0 + size && c.2 + c.3 >= z0 && c.2 - c.3 <= z0 + size).collect()
}

/// ST-ONBOARD: which region definition covers each point of a `w * h` grid whose point `(i, j)` lies at block `(x0 + i * step, z0 + j * step)` (row-major
/// by `j`): the definition's index, or -1 outside every region. One pass with one region set, for the outlines the Studio draws on its map.
pub fn region_grid(cfg: &LayerConfig, seed: i64, x0: f64, z0: f64, step: f64, w: usize, h: usize) -> Vec<i16> {
    let Some(mut set) = RegionSet::new(cfg) else { return vec![-1; w * h] };
    set.set_seed(seed);
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            out.push(set.def_at(x0 + i as f64 * step, z0 + j as f64 * step).map_or(-1, |d| d as i16));
        }
    }
    out
}

/// The region at a block position for a world seed: `(definition index, wobbled radial 0..1)`; `None` outside every region. The Studio's probe and
/// the tests read it; it is the generator's own placement.
pub fn region_at(cfg: &LayerConfig, seed: i64, x: f64, z: f64) -> Option<(usize, f32)> {
    let mut set = RegionSet::new(cfg)?;
    set.set_seed(seed);
    set.hit(x, z).map(|h| (h.def, h.rho))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// rivers

/// The share of its roughness the ground keeps at the river (it grows back to 1 at the end of the valley).
const ROUGH_FLOOR: f64 = 0.3;

/// The most distinct valley / canyon styles in one world (the entries of `biome_rivers` plus the regions).
const MAX_STYLES: usize = 12;

/// The valley and canyon shaping of a config.
pub(crate) struct RiverShaper {
    /// Per biome id: 0 = none, else `1 +` the index into `styles`.
    biome: [u8; 256],
    /// Per region definition, the same.
    region: Vec<u8>,
    styles: Vec<RiverStyle>,
    /// The river distance field's cap (blocks).
    pub(crate) cap: f32,
    sea: f64,
    /// Some region shapes terrain (the generator then asks the region set for the style of every cell).
    pub(crate) uses_regions: bool,
}

impl RiverShaper {
    /// `None` unless some biome or region has a valley or canyon.
    pub(crate) fn new(cfg: &mc_worldgen_config::GenConfig) -> Option<Self> {
        let l = &cfg.layers;
        let mut styles: Vec<RiverStyle> = Vec::new();
        let index = |s: RiverStyle, styles: &mut Vec<RiverStyle>| -> u8 {
            if let Some(i) = styles.iter().position(|e| *e == s) {
                return i as u8 + 1;
            }
            if styles.len() >= MAX_STYLES {
                return 0;
            }
            styles.push(s);
            styles.len() as u8
        };
        let mut biome = [0u8; 256];
        for e in &l.biome_rivers {
            if e.rivers.shapes_terrain() && (0..256).contains(&e.biome) {
                biome[e.biome as usize] = index(e.style(), &mut styles);
            }
        }
        let region: Vec<u8> = l.regions.iter().map(|r| if r.rivers.shapes_terrain() { index(r.style(), &mut styles) } else { 0 }).collect();
        if styles.is_empty() {
            return None;
        }
        let cap = styles.iter().map(|s| s.width).fold(0.0f32, f32::max) + 8.0;
        let uses_regions = region.iter().any(|&r| r != 0);
        Some(Self { biome, region, styles, cap, sea: cfg.terrain.sea_level as f64, uses_regions })
    }

    /// The style index (0 = none) of a cell: its region's if the region shapes the terrain, else its biome's.
    pub(crate) fn style_index(&self, biome: i32, region: Option<usize>) -> u8 {
        if let Some(d) = region {
            if self.region.get(d).copied().unwrap_or(0) != 0 {
                return self.region[d];
            }
        }
        self.biome[biome.clamp(0, 255) as usize]
    }

    /// The new ground height (blocks, as `Column::center_y * 8`) of a column and the factor on its roughness: `h0` lowered towards the river at
    /// distance `d` by the styles of the cells round it (`styles`: their indexes in the column's 5 x 5 kernel, row-major, weights `weights`). The
    /// mountains of a valley or canyon calm down towards the river too (a lower centre alone would leave the crests as tall as before).
    pub(crate) fn column(&self, h0: f64, stretch: f64, d: f32, styles: &[u8; 25], weights: &[f32; 25]) -> (f64, f64) {
        let mut share = [0f32; MAX_STYLES + 1];
        let mut total = 0f32;
        for k in 0..25 {
            share[styles[k] as usize] += weights[k];
            total += weights[k];
        }
        if total <= 0.0 || share[0] >= total {
            return (h0, 1.0);
        }
        // (beyond every reach nothing changes: not even a float rounding)
        let reach = self.styles.iter().enumerate().filter(|(i, _)| share[i + 1] > 0.0).map(|(_, st)| st.width).fold(0.0f32, f32::max);
        if d >= reach {
            return (h0, 1.0);
        }
        let sea = self.sea;
        let real = if h0 > sea { sea + (h0 - sea) * stretch } else { h0 };
        let mut new_real = real * (share[0] / total) as f64;
        let mut rough = (share[0] / total) as f64;
        for (i, st) in self.styles.iter().enumerate() {
            let s = (share[i + 1] / total) as f64;
            if s <= 0.0 {
                continue;
            }
            let floor = sea + st.depth as f64;
            let p = smooth(d as f64 / st.width.max(1.0) as f64);
            let lowered = if real > floor { floor + (real - floor) * p } else { real };
            new_real += s * lowered;
            rough += s * (ROUGH_FLOOR + (1.0 - ROUGH_FLOOR) * p);
        }
        (if new_real > sea { sea + (new_real - sea) / stretch } else { new_real }, rough)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{RegionAllow, RingBand};

    fn rings(spacing: u32, chance: f64) -> RegionDef {
        let mut d = RegionDef::new("r", RegionInterior::Rings { rings: vec![RingBand { biome: 3, from: 0.0, to: 0.5 }, RingBand { biome: 2, from: 0.5, to: 1.0 }], wobble: 0.0 });
        d.spacing = spacing;
        d.chance = chance;
        d.radius = [200.0, 300.0];
        d
    }

    fn cfg_of(defs: Vec<RegionDef>) -> LayerConfig {
        let mut l = LayerConfig::vanilla(mc_worldgen_config::BaseKind::VanillaDefault);
        l.regions = defs;
        l
    }

    fn set_of(defs: Vec<RegionDef>, seed: i64) -> RegionSet {
        let mut s = RegionSet::new(&cfg_of(defs)).unwrap();
        s.set_seed(seed);
        s
    }

    #[test]
    fn placement_is_deterministic_per_seed_and_independent_of_the_query_order() {
        let defs = vec![rings(2048, 0.5)];
        let pts: Vec<(f64, f64)> = (0..400).map(|i| ((i % 20) as f64 * 311.0 - 3000.0, (i / 20) as f64 * 297.0 - 3000.0)).collect();
        let mut a = set_of(defs.clone(), 99);
        let mut b = set_of(defs.clone(), 99);
        let fa: Vec<_> = pts.iter().map(|&(x, z)| a.col(x, z)).collect();
        let fb: Vec<_> = pts.iter().rev().map(|&(x, z)| b.col(x, z)).collect();
        assert_eq!(fa, fb.into_iter().rev().collect::<Vec<_>>());
        assert!(fa.iter().any(|c| c.def == 0) && fa.iter().any(|c| c.def == -1));
        // another seed lays them elsewhere
        let mut c = set_of(defs, 100);
        let fc: Vec<_> = pts.iter().map(|&(x, z)| c.col(x, z)).collect();
        assert_ne!(fa, fc);
    }

    #[test]
    fn a_forced_region_stands_where_it_is_put_and_no_forced_list_changes_nothing() {
        // ST-ONBOARD: the Region-place tool. chance 0 = the config alone never places one
        let defs = vec![rings(2048, 0.0)];
        let mut cfg = cfg_of(defs);
        let mut none = RegionSet::new(&cfg).unwrap();
        none.set_seed(5);
        assert!(none.hit(1500.0, 900.0).is_none());
        assert!(region_footprints(&cfg, 5, -4000.0, -4000.0, 8000.0).is_empty());
        cfg.test_regions = vec![(0, 1500, 900)];
        let mut set = RegionSet::new(&cfg).unwrap();
        set.set_seed(5);
        assert_eq!(set.hit(1500.0, 900.0).map(|h| h.def), Some(0), "the centre is inside");
        assert_eq!(region_at(&cfg, 5, 1500.0, 900.0).map(|r| r.0), Some(0));
        assert!(set.hit(1500.0 + 20_000.0, 900.0).is_none());
        let fp = region_footprints(&cfg, 5, -4000.0, -4000.0, 8000.0);
        assert_eq!(fp.len(), 1);
        assert_eq!((fp[0].0, fp[0].1, fp[0].2), (0, 1500.0, 900.0));
        // the grid agrees with the point query
        let grid = region_grid(&cfg, 5, 1000.0, 400.0, 100.0, 12, 10);
        assert_eq!(grid.len(), 120);
        for (n, g) in grid.iter().enumerate() {
            let (i, j) = (n % 12, n / 12);
            assert_eq!(*g >= 0, region_at(&cfg, 5, 1000.0 + i as f64 * 100.0, 400.0 + j as f64 * 100.0).is_some(), "{i},{j}");
        }
        assert!(grid.contains(&0), "the forced region is in the grid");
        // a forced list that names a definition the config lacks is ignored
        cfg.test_regions = vec![(7, 0, 0)];
        assert!(RegionSet::new(&cfg).unwrap().hit(0.0, 0.0).is_none());
    }

    #[test]
    fn the_rate_follows_the_chance_over_many_seeds() {
        // no land test: the accepted share of the cells is the chance (binomial: 100 seeds x 100 cells)
        let defs = vec![rings(1024, 0.3)];
        let mut found = 0usize;
        for seed in 0..100 {
            let mut s = set_of(defs.clone(), seed);
            found += s.candidates_in(0.0, 0.0, 10_240.0).len();
        }
        let expect = 100.0 * 100.0 * 0.3;
        assert!((found as f64 - expect).abs() < expect * 0.1, "{found} vs {expect}");
    }

    #[test]
    fn a_footprint_stays_inside_its_cell_and_regions_of_one_kind_never_overlap() {
        let mut d = rings(2048, 1.0);
        d.shape = RegionShape::Ellipse { ratio: 1.6 };
        d.radius = [300.0, 400.0];
        d.wobble.amount = 0.3;
        let sp = d.spacing as f64;
        let mut s = set_of(vec![d], 7);
        for cz in -3..3 {
            for cx in -3..3 {
                let pid = s.placed(0, cx, cz).expect("chance 1");
                let p = &s.arena[pid];
                assert!(p.cx - p.ext >= cx as f64 * sp - 1e-6 && p.cx + p.ext <= (cx + 1) as f64 * sp + 1e-6, "{} {} {}", p.cx, p.ext, cx);
                assert!(p.cz - p.ext >= cz as f64 * sp - 1e-6 && p.cz + p.ext <= (cz + 1) as f64 * sp + 1e-6);
            }
        }
    }

    #[test]
    fn fields_run_from_the_centre_to_the_edge() {
        let mut d = rings(4096, 1.0);
        d.wobble.amount = 0.0;
        d.radius = [500.0, 500.0];
        d.edge = 100;
        let mut s = set_of(vec![d], 3);
        let pid = s.placed(0, 0, 0).unwrap();
        let (cx, cz) = (s.arena[pid].cx, s.arena[pid].cz);
        let c = s.col(cx, cz);
        assert_eq!(c.def, 0);
        assert!(c.f[0] < 0.01 && (c.f[1] - 500.0).abs() < 1.0 && c.f[4] > 0.99);
        let near_edge = s.col(cx + 480.0 * s.arena[pid].cos, cz + 480.0 * s.arena[pid].sin);
        assert!(near_edge.f[0] > 0.9 && near_edge.f[1] < 40.0 && near_edge.f[4] < 0.8, "{near_edge:?}");
        assert_eq!(s.col(cx + 510.0 * s.arena[pid].cos, cz + 510.0 * s.arena[pid].sin), RegionCol::OUTSIDE);
        // a field of another definition reads its outside value
        assert_eq!(c.field(1, 2), 0.0);
        assert!((c.field(1, 1) - c.f[1]).abs() < 1e-6);
    }

    #[test]
    fn not_within_keeps_later_regions_away_from_earlier_ones() {
        let a = rings(2048, 1.0);
        let mut b = rings(2048, 1.0);
        b.allow = RegionAllow { not_within: 4000, ..Default::default() };
        let mut s = set_of(vec![a, b], 5);
        let all = s.candidates_in(-8192.0, -8192.0, 16_384.0);
        let first: Vec<_> = all.iter().filter(|c| c.0 == 0).collect();
        let second: Vec<_> = all.iter().filter(|c| c.0 == 1).collect();
        assert!(first.len() > 20);
        for q in &second {
            for p in &first {
                let dist = ((p.1 - q.1).powi(2) + (p.2 - q.2).powi(2)).sqrt();
                assert!(dist - p.3 - q.3 >= 4000.0 - 1e-6);
            }
        }
        assert!(second.len() < first.len());
    }

    #[test]
    fn river_profile_lowers_gradually_and_a_canyon_is_steeper() {
        use mc_worldgen_config::BiomeRivers;
        let mut cfg = mc_worldgen_config::GenConfig::vanilla(mc_worldgen_config::BaseKind::VanillaDefault);
        cfg.layers.biome_rivers.push(BiomeRivers { biome: 3, rivers: RiverMode::Valley, width: Some(200.0), depth: None });
        cfg.layers.biome_rivers.push(BiomeRivers { biome: 2, rivers: RiverMode::Canyon, width: Some(16.0), depth: None });
        let rv = RiverShaper::new(&cfg).unwrap();
        let w = [1.0f32; 25];
        let valley = [rv.style_index(3, None); 25];
        let canyon = [rv.style_index(2, None); 25];
        assert_ne!(valley[0], 0);
        let h0 = 120.0;
        let at = |s: &[u8; 25], d: f32| rv.column(h0, 1.0, d, s, &w).0;
        // far away: untouched; at the river: the floor; between: monotone
        assert_eq!(at(&valley, 300.0), h0);
        assert!((at(&valley, 0.0) - 65.0).abs() < 1e-6);
        let mut prev = at(&valley, 0.0);
        for d in 1..=200 {
            let v = at(&valley, d as f32);
            assert!(v >= prev - 1e-9);
            // no vertical cut: the step per block of distance is small
            assert!(v - prev < 2.5, "{} -> {}", prev, v);
            prev = v;
        }
        // the canyon floor is below the water and its walls are much steeper
        assert!(at(&canyon, 0.0) < 63.0);
        assert!(at(&canyon, 16.0) == h0);
        assert!(at(&canyon, 8.0) - at(&canyon, 0.0) > (at(&valley, 8.0) - at(&valley, 0.0)) * 5.0);
        // a column of other biomes is untouched
        assert_eq!(rv.column(h0, 1.0, 0.0, &[0u8; 25], &w), (h0, 1.0));
        // the roughness calms down towards the river
        assert!((rv.column(h0, 1.0, 0.0, &valley, &w).1 - 0.3).abs() < 1e-9);
        assert_eq!(rv.column(h0, 1.0, 300.0, &valley, &w).1, 1.0);
    }
}
