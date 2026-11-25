//! Chunk blending inside the generator (world gen project, WG-C2). Used only for a chunk with a foreign frontier chunk within
//! [`crate::blend::MAX_BLEND_BLOCKS`] ([`BlendContext::field`] says so; everything else runs the plain generator, at the cost of that
//! lookup).
//!
//! For such a chunk the 5 x 17 x 5 density grid is a mix of the new generator's and the old terrain's, point by point:
//!
//! * **Exact continuation.** The old chunk's own generator (its stamp's config, this world's seed) is run for the same grid; the
//!   result is what the old generator would have made here. Used when the nearest old chunk is a pure product of a known config.
//! * **Proxy.** A chunk that was itself blended, was made by an unknown engine, or whose version file is gone cannot be re-run. Its
//!   blend summary gives the ground height at the border column, and a height-target density `(H - y) * slope` stands in for it
//!   (the slope is the new column's own, so the mix moves the surface smoothly).
//! * **Weight and width.** `w = smootherstep(1 - d / W)`, `d` the distance from the grid point to the old chunk's nearest column
//!   (less its first block, so the grid line next to the old chunk is exactly the old density), `W = blend_width(|H_old - H_new|,
//!   MAX_SLOPE, biome term)`: the more the heights differ, the wider the transition (16..96 blocks). Every input is a function of
//!   the grid point's world position, so two new chunks next to each other agree on their shared edge, as in vanilla.
//! * **Sea level** is mixed with the same weight (a stepped water ramp between two sea levels), per column.
//! * **Biomes** are dithered from the old to the new with a noise threshold, so surface blocks and colours do not follow a line.
//! * **Surface** (WG-C2b): columns the old side wins (the biome dither's noise) keep the old config's surface rules, and the top block
//!   of a proxy old chunk. **Beaches**: ground within two blocks of the local sea level is sand, but only in the middle of the
//!   transition (`4 w (1 - w)` against a dithered threshold), so the old coast and the new coast are not turned into a sand line.
//! * **Rivers** (WG-C3): an old river biome is kept while the old weight is above [`RIVER_WEIGHT`] (no dither) and its channel gets a
//!   wider blend ([`RIVER_WIDTH_MUL`]), so the valley goes on into the zone.
//! * **Carvers** (WG-C3): [`CarvePlan`]: each carver start belongs to the old or the new config as a whole (see `carve_chunk_mixed`).

use std::collections::HashMap;
use std::sync::Arc;

use mc_worldgen_config::{GenConfig, GenStamp, SurfaceConfig};

use super::{rows_for, OverworldGenerator};
use crate::blend::{blend_width, BlendContext, GRID, MAX_BLEND_BLOCKS};

/// The steepest slope of the transition, blocks of height per block of width: a height difference of 20 gets 40 blocks of width.
pub const MAX_SLOPE: f32 = 0.5;
/// Extra width where the old and the new biome at a point differ: room for the biome dither.
pub const BIOME_TERM: f32 = 8.0;
/// The blend width along an old river's channel is this many times the ordinary one (at most [`crate::blend::MAX_BLEND_BLOCKS`]).
pub const RIVER_WIDTH_MUL: f32 = 1.75;
/// An old river biome stays (no dither) while the old weight of the column is above this (plan: 0.3).
pub const RIVER_WEIGHT: f32 = 0.3;

/// A beach forms where `4 w (1 - w) > BEACH_BASE + BEACH_DITHER * noise` (w the old weight): never at either end of the transition.
const BEACH_BASE: f32 = 0.35;
const BEACH_DITHER: f32 = 0.3;

/// Whether a ground within 2 of the sea level is a beach at a column with old weight `w` and dither noise `n`.
fn beach_at(w: f32, n: f32) -> bool {
    4.0 * w * (1.0 - w) > BEACH_BASE + BEACH_DITHER * n
}

/// River and frozen river.
fn is_river(biome: i32) -> bool {
    biome == 7 || biome == 11
}

/// What a generator needs to blend: the context and the config an unstamped old chunk was made with (the vanilla config of the
/// world's level type).
#[derive(Clone)]
pub struct BlendLink {
    pub ctx: Arc<BlendContext>,
    pub unstamped: Arc<GenConfig>,
}

pub(super) struct BlendGen {
    link: BlendLink,
    /// The generators of the old configs seen so far (`None`: the config cannot be run). Each is a full generator with its noise
    /// tables, so they are made once per stamp and kept.
    olds: HashMap<Option<GenStamp>, Option<Box<OverworldGenerator>>>,
    pub(super) last_blended: bool,
}

impl BlendGen {
    pub(super) fn new(link: BlendLink) -> Self {
        Self { link, olds: HashMap::new(), last_blended: false }
    }

    /// Audit 1125 S1: whether a feature of `reach` blocks centred at (wx, wz) is too near a chunk another config made (see
    /// [`BlendContext::foreign_within`]): its ground is blended there and the seam would cut it, so it is not placed.
    pub(super) fn too_near_foreign(&self, wx: i32, wz: i32, reach: i32) -> bool {
        self.link.ctx.foreign_within(wx, wz, reach + MAX_BLEND_BLOCKS)
    }

    /// The config an old chunk's stamp names.
    fn config_of(&self, stamp: &Option<GenStamp>) -> Option<Arc<GenConfig>> {
        match stamp {
            None => Some(self.link.unstamped.clone()),
            Some(s) => self.link.ctx.old_config(s),
        }
    }
}

/// One old generator whose output the plan uses.
struct Source {
    grid: Vec<f64>,
    /// Rows of the grid (17 for a vanilla-height config; the old config's own count, which can differ from the new one's).
    rows: usize,
    sea: i32,
    biomes: Vec<i32>,
}

/// The blend of one chunk.
pub(super) struct BlendPlan {
    /// The mixed density grid, to replace the new generator's.
    pub grid: Vec<f64>,
    /// The sea level of each column (`x | z << 4`).
    pub sea: [i32; 256],
    /// Columns where a ground within 2 of the local sea level is a beach (WG-C2b: only in the middle of the transition, dithered).
    pub beach: [bool; 256],
    /// The old weight of each column.
    weight: [f32; 256],
    /// Per column: the old biome to dither in (255: none).
    old_biome: [u8; 256],
    /// Per column: the index into `surfaces` of the old config whose surface rules win here (255: the new config's).
    rules: [u8; 256],
    /// The surface rules of the old configs the columns refer to.
    surfaces: Vec<SurfaceConfig>,
    /// Per column: the top block of the old chunk to carry over (0: none). Only where the old chunk cannot be re-run (proxy).
    top_hint: [u8; 256],
}

/// What the surface builder takes from a [`BlendPlan`].
pub(crate) struct SurfaceBlend<'a> {
    pub sea: &'a [i32; 256],
    pub beach: &'a [bool; 256],
    pub top_hint: &'a [u8; 256],
    rules: &'a [u8; 256],
    surfaces: &'a [SurfaceConfig],
}

impl<'a> SurfaceBlend<'a> {
    /// The old config's surface rules for a column the old config wins.
    pub fn rules(&self, column: usize) -> Option<&'a SurfaceConfig> {
        self.surfaces.get(*self.rules.get(column)? as usize)
    }
}

/// The top and filler block for a carried-over top block `hint` of the old chunk (`biome_filler` otherwise).
pub(crate) fn hint_blocks(hint: u8, biome_filler: u8) -> (u8, u8) {
    use crate::biome::block;
    match hint {
        block::SAND => (block::SAND, block::SAND),
        13 => (13, 13), // gravel
        block::GRASS | block::MYCELIUM => (hint, block::DIRT),
        block::DIRT => (block::DIRT, block::DIRT),
        block::STONE => (block::STONE, block::STONE),
        _ => (hint, biome_filler),
    }
}

fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Where a density column crosses zero (top-down: the highest block with density > 0), as a y, and the slope there (density per
/// block). `None`: no solid in the column.
fn surface_of(col: &[f64]) -> Option<(f32, f32)> {
    let sy = col.len();
    for k in (0..sy).rev() {
        if col[k] > 0.0 {
            return Some(if k == sy - 1 {
                ((k * 8) as f32, 1.0)
            } else {
                let (a, b) = (col[k], col[k + 1]);
                // b <= 0 < a here; the crossing is a fraction a / (a - b) of the 8 blocks up
                ((k * 8) as f32 + 8.0 * (a / (a - b)) as f32, ((a - b) / 8.0) as f32)
            });
        }
    }
    None
}

/// Integer hash to [-1, 1).
fn lattice(seed: i64, x: i32, z: i32) -> f32 {
    let mut h = (seed as u64) ^ (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (z as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    ((h >> 40) as f32 / 8_388_608.0) - 1.0
}

fn value_noise(seed: i64, x: f32, z: f32) -> f32 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (xi, zi) = (x0 as i32, z0 as i32);
    let a = lattice(seed, xi, zi);
    let b = lattice(seed, xi + 1, zi);
    let c = lattice(seed, xi, zi + 1);
    let d = lattice(seed, xi + 1, zi + 1);
    (a + (b - a) * sx) + ((c + (d - c) * sx) - (a + (b - a) * sx)) * sz
}

/// The dither of the biome boundary at a column: a smooth noise in [-1, 1] with features of about 8 and 3 blocks. A function of the
/// seed and the position only.
pub(super) fn dither_noise(seed: i64, x: i32, z: i32) -> f32 {
    let (fx, fz) = (x as f32, z as f32);
    (0.65 * value_noise(seed ^ 0x51F1_5EED, fx / 8.0, fz / 8.0) + 0.35 * value_noise(seed ^ 0x2C0F_FEE5, fx / 3.0, fz / 3.0)).clamp(-1.0, 1.0)
}

impl BlendPlan {
    pub(crate) fn surface_blend(&self) -> SurfaceBlend<'_> {
        SurfaceBlend { sea: &self.sea, beach: &self.beach, top_hint: &self.top_hint, rules: &self.rules, surfaces: &self.surfaces }
    }

    /// The biome of every column: the old one where the old weight beats a noise threshold around one half.
    pub(super) fn dither_biomes(&self, seed: i64, cx: i32, cz: i32, biomes: &mut [i32]) {
        for z in 0..16usize {
            for x in 0..16usize {
                let i = x | z << 4;
                let old = self.old_biome[i];
                // an old river is not dithered: it continues as a whole while the old terrain still has some weight
                if old != 255 && is_river(old as i32) && self.weight[i] > RIVER_WEIGHT {
                    biomes[i] = old as i32;
                } else if old != 255 && self.weight[i] > 0.0 {
                    let n = dither_noise(seed, cx.wrapping_mul(16).wrapping_add(x as i32), cz.wrapping_mul(16).wrapping_add(z as i32));
                    if self.weight[i] > 0.5 + 0.2 * n {
                        biomes[i] = old as i32;
                    }
                }
            }
        }
    }
}

/// The carvers' view of the old chunks around a new chunk (WG-C3).
pub(super) struct CarvePlan {
    pub map: crate::blend::CarveMap,
    /// The old config of each stamp of the map (`None`: it cannot be run, its starts are the new config's).
    pub olds: Vec<Option<Arc<GenConfig>>>,
    /// The widest carver reach (chunks) the map's window supports.
    pub max_band: i32,
}

/// Half the side of the carve window for ordinary ranges (<= 8): starts within 8 of the chunk, each looking 8 further.
const CARVE_HALF_SMALL: i32 = 16;
const CARVE_HALF_LARGE: i32 = 32;

impl OverworldGenerator {
    /// The carver plan of chunk (cx, cz): `None` when no foreign chunk can matter (the plain carvers run).
    pub(super) fn carve_plan(&self, cx: i32, cz: i32) -> Option<CarvePlan> {
        let bg = self.blend.as_ref()?;
        let half = if self.config.carvers.range <= 8 { CARVE_HALF_SMALL } else { CARVE_HALF_LARGE };
        let map = bg.link.ctx.carve_map(cx, cz, half)?;
        let olds = map.stamps.iter().map(|s| bg.config_of(s)).collect();
        Some(CarvePlan { map, olds, max_band: half / 2 })
    }

    /// The old generator for `key`, made on first use. `None` when its config cannot be run.
    fn old_generator<'a>(&self, bg: &'a mut BlendGen, key: &Option<GenStamp>) -> Option<&'a mut OverworldGenerator> {
        if !bg.olds.contains_key(key) {
            let made = bg.config_of(key).map(|cfg| {
                let mut g = Box::new(OverworldGenerator::with_config(self.seed, cfg));
                g.set_top(self.top);
                g
            });
            bg.olds.insert(key.clone(), made);
        }
        bg.olds.get_mut(key).and_then(|g| g.as_deref_mut())
    }

    /// The blend of chunk (cx, cz): `None` when no old terrain is near enough to matter (then nothing differs from the plain
    /// generator). Sets `last_blended`.
    pub(super) fn plan_blend(&mut self, cx: i32, cz: i32, rows: i32) -> Option<BlendPlan> {
        let mut bg = self.blend.take()?;
        bg.last_blended = false;
        let plan = self.plan_with(&mut bg, cx, cz, rows);
        bg.last_blended = plan.is_some();
        self.blend = Some(bg);
        plan
    }

    /// Blocks per column the raw chunk (cx, cz) needs: [`column_height`](Self::column_height), or more where an old chunk's config (or a
    /// blended old chunk's ground) is taller, so the old terrain can continue above the new config's own height and fade out there instead of
    /// ending in a wall at the frontier. Capped by the world's top. Without a blend it is `column_height`.
    pub(super) fn blend_extent(&mut self, cx: i32, cz: i32) -> usize {
        let own = self.column_height();
        let Some(mut bg) = self.blend.take() else { return own };
        let n = self.extent_with(&mut bg, cx, cz, own);
        self.blend = Some(bg);
        n
    }

    fn extent_with(&mut self, bg: &mut BlendGen, cx: i32, cz: i32, own: usize) -> usize {
        let ctx = bg.link.ctx.clone();
        let Some(field) = ctx.field(cx, cz) else { return own };
        let cap = (self.top.max(0) as usize / 16 * 16).max(own);
        let mut need = own;
        let mut seen: HashMap<Option<GenStamp>, usize> = HashMap::new();
        for p in field.points.iter() {
            if p.nearest.is_none() || p.old_height < 0 {
                continue;
            }
            let Some(summary) = ctx.summary(p.nearest.chunk.0, p.nearest.chunk.1) else { continue };
            // (a proxy's density is a slope through its height: the rows must reach a little above it)
            let proxy = ((p.old_height as usize + 24) / 16 + 1) * 16;
            let h = if summary.blended {
                proxy
            } else {
                match seen.get(&summary.stamp) {
                    Some(&h) => h,
                    None => {
                        let h = self.old_generator(bg, &summary.stamp).map_or(proxy, |o| o.column_height());
                        seen.insert(summary.stamp.clone(), h);
                        h
                    }
                }
            };
            need = need.max(h.min(cap));
        }
        need
    }

    fn plan_with(&mut self, bg: &mut BlendGen, cx: i32, cz: i32, rows: i32) -> Option<BlendPlan> {
        let ctx = bg.link.ctx.clone();
        let field = ctx.field(cx, cz)?;
        let new_sea = self.config.terrain.sea_level;
        let (top_blend, top_value) = (self.config.terrain.top_blend, self.config.terrain.top_value);
        // (a blended chunk evaluates the whole grid: the mix of two densities is not a function of the early-out rows)
        // (the new config's own rows; a chunk taller than it, because an old config there is taller, continues the last row upwards: air,
        // as the plain chunk has nothing above its column height either)
        let own_rows = rows.min(rows_for(self.column_height()));
        let mut grid = self.density_grid_rows(cx, cz, own_rows, false).0;
        if own_rows < rows {
            let (r0, r1) = (own_rows as usize, rows as usize);
            let mut tall = Vec::with_capacity(GRID * GRID * r1);
            for col in grid.chunks_exact(r0) {
                tall.extend_from_slice(col);
                tall.resize(tall.len() + (r1 - r0), col[r0 - 1]);
            }
            grid = tall;
        }
        // (rows of the new grid: 17, or more for a tall config; an old config's grid can have another count, then the rows above its
        // top continue its last one, which is air)
        let sy = grid.len() / (GRID * GRID);
        // the new generator's biomes at the 17 x 17 block corners of the grid cells (the dither needs the chunk's own later)
        let new_biomes = self.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 17, 17);

        let mut sources: Vec<Source> = Vec::new();
        let mut source_of: HashMap<Option<GenStamp>, Option<usize>> = HashMap::new();
        let mut weight = [0f32; GRID * GRID];
        let mut sea_pt = [new_sea as f32; GRID * GRID];
        let mut src_pt = [-1i8; GRID * GRID];
        let mut proxy_biome = [255u8; GRID * GRID];
        // the surface rules of the old configs (WG-C2b) and, for a proxy, the old chunk's top block, per grid point
        let mut surfaces: Vec<SurfaceConfig> = Vec::new();
        let mut surf_of: HashMap<Option<GenStamp>, Option<u8>> = HashMap::new();
        let mut surf_pt = [255u8; GRID * GRID];
        let mut top_pt = [0u8; GRID * GRID];
        let mut any = false;

        for iz in 0..GRID {
            for ix in 0..GRID {
                let at = ix + GRID * iz;
                let p = field.points[at];
                if p.nearest.is_none() || p.old_height < 0 {
                    continue;
                }
                let Some(summary) = ctx.summary(p.nearest.chunk.0, p.nearest.chunk.1) else { continue };
                // exact continuation when the old chunk is a pure product of a config we can run
                let src = if summary.blended {
                    None
                } else {
                    let key = summary.stamp.clone();
                    *source_of.entry(key.clone()).or_insert_with(|| {
                        let old = self.old_generator(bg, &key)?;
                        let orows = rows_for(old.column_height()).min(rows);
                        let (ogrid, osea) = (old.density_grid_rows(cx, cz, orows, false).0, old.config.terrain.sea_level);
                        let obiomes = old.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
                        sources.push(Source { rows: ogrid.len() / (GRID * GRID), grid: ogrid, sea: osea, biomes: obiomes });
                        Some(sources.len() - 1)
                    })
                };
                let base = (ix * GRID + iz) * sy;
                let new_col: Vec<f64> = grid[base..base + sy].to_vec();
                let new_surface = surface_of(&new_col);
                let (h_old, old_sea, old_biome) = match src {
                    Some(s) => {
                        let o = &sources[s];
                        let ob = (ix * GRID + iz) * o.rows;
                        let h = surface_of(&o.grid[ob..ob + o.rows]).map_or(0.0, |(y, _)| y);
                        (h, o.sea, o.biomes[(4 * iz).min(15) * 16 + (4 * ix).min(15)] as u8)
                    }
                    None => {
                        let sea = if p.old_water >= 0 {
                            p.old_water as i32 + 1
                        } else {
                            bg.config_of(&summary.stamp).map_or(63, |c| c.terrain.sea_level)
                        };
                        (p.old_height as f32 + 0.5, sea, p.old_biome)
                    }
                };
                let h_new = new_surface.map_or(0.0, |(y, _)| y);
                let new_biome = new_biomes[4 * ix + 17 * 4 * iz];
                let term = if old_biome != 255 && old_biome as i32 != new_biome { BIOME_TERM } else { 0.0 };
                let mut width = blend_width(h_old - h_new, MAX_SLOPE, term);
                // an old river keeps its valley further into the zone: the weight is higher along its channel (a function of the
                // grid point, as everything else)
                if is_river(old_biome as i32) && !is_river(new_biome) {
                    width = (width * RIVER_WIDTH_MUL).min(MAX_BLEND_BLOCKS as f32);
                }
                let w = smootherstep(1.0 - (p.nearest.distance - 1.0).max(0.0) / width);
                if w <= 0.0 {
                    continue;
                }
                any = true;
                weight[at] = w;
                sea_pt[at] = new_sea as f32 * (1.0 - w) + old_sea as f32 * w;
                src_pt[at] = src.map_or(-1, |s| s as i8);
                proxy_biome[at] = if src.is_some() { 255 } else { p.old_biome };
                surf_pt[at] = (*surf_of.entry(summary.stamp.clone()).or_insert_with(|| {
                    let cfg = bg.config_of(&summary.stamp)?;
                    surfaces.push(cfg.surface.clone());
                    Some((surfaces.len() - 1).min(254) as u8)
                }))
                .unwrap_or(255);
                top_pt[at] = if src.is_none() && p.old_top_block < 256 { p.old_top_block as u8 } else { 0 };
                let w = w as f64;
                // the proxy's slope: the new column's own at its surface, so the mixed surface moves about linearly with the weight
                let slope = new_surface.map_or(1.5, |(_, g)| g).clamp(0.3, 8.0) as f64;
                for k in 0..sy {
                    let old = match src {
                        Some(s) => {
                            let o = &sources[s];
                            o.grid[(ix * GRID + iz) * o.rows + k.min(o.rows - 1)]
                        }
                        None => {
                            let mut v = (h_old as f64 - (k * 8) as f64) * slope;
                            if k as i32 > sy as i32 - top_blend {
                                let top = ((k as i32 - (sy as i32 - top_blend)) as f32 / (top_blend - 1) as f32) as f64;
                                v = v * (1.0 - top) + top_value * top;
                            }
                            v
                        }
                    };
                    grid[base + k] = new_col[k] * (1.0 - w) + old * w;
                }
            }
        }
        if !any {
            return None;
        }

        // per column: bilinear weight and sea level, the old biome of the nearest point
        let mut plan = BlendPlan {
            grid,
            sea: [new_sea; 256],
            beach: [false; 256],
            weight: [0.0; 256],
            old_biome: [255; 256],
            rules: [255; 256],
            surfaces,
            top_hint: [0; 256],
        };
        for z in 0..16usize {
            for x in 0..16usize {
                let (i0, j0) = ((x / 4).min(3), (z / 4).min(3));
                let (fx, fz) = ((x - 4 * i0) as f32 / 4.0, (z - 4 * j0) as f32 / 4.0);
                let bil = |a: &[f32; GRID * GRID]| {
                    let (v00, v10) = (a[i0 + GRID * j0], a[i0 + 1 + GRID * j0]);
                    let (v01, v11) = (a[i0 + GRID * (j0 + 1)], a[i0 + 1 + GRID * (j0 + 1)]);
                    (v00 * (1.0 - fx) + v10 * fx) * (1.0 - fz) + (v01 * (1.0 - fx) + v11 * fx) * fz
                };
                let col = x | z << 4;
                let w = bil(&weight);
                plan.weight[col] = w;
                plan.sea[col] = (bil(&sea_pt) + 0.5).floor() as i32;
                let near = ((x + 2) / 4).min(4) + GRID * ((z + 2) / 4).min(4);
                plan.old_biome[col] = match src_pt[near] {
                    s if s >= 0 => sources[s as usize].biomes[col] as u8,
                    _ => proxy_biome[near],
                };
                // surface (WG-C2b): the column is decided with the same noise as its biome. Where the old side wins it keeps the old
                // config's surface rules (and, for a proxy, its top block); a beach (ground within 2 of the sea level made of two
                // configs becomes sand) only forms in the middle of the transition, never at the old chunk (p = 0 at w = 1) nor at the
                // end of the zone (p = 0 at w = 0), so the first columns are the old surface and the zone fades into the new one.
                let n = dither_noise(self.seed, cx.wrapping_mul(16).wrapping_add(x as i32), cz.wrapping_mul(16).wrapping_add(z as i32));
                if plan.old_biome[col] != 255 && w > 0.5 + 0.2 * n {
                    plan.rules[col] = surf_pt[near];
                    if src_pt[near] < 0 {
                        plan.top_hint[col] = top_pt[near];
                    }
                }
                plan.beach[col] = beach_at(w, n);
            }
        }
        Some(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beach_forms_only_in_the_middle_of_the_transition() {
        // never at either end, whatever the noise: the first columns keep the old coast, the end of the zone the new one
        for i in 0..=20 {
            let n = -1.0 + i as f32 / 10.0;
            assert!(!beach_at(1.0, n) && !beach_at(0.0, n), "n {n}");
        }
        // a column at the old chunk (w = 0.9997) is not a beach for the usual noise, the middle always is
        assert!(!beach_at(0.9997, 0.0) && beach_at(0.5, 1.0) && beach_at(0.5, -1.0) && beach_at(0.5, 0.0));
        // it is a ragged border, not a line: at weight 0.9 some noise values give sand and some do not
        let sand = (0..40).filter(|i| beach_at(0.9, -1.0 + *i as f32 / 20.0)).count();
        assert!(sand > 5 && sand < 35, "{sand}");
        // monotone in the weight's distance from the ends
        assert!(beach_at(0.6, 0.0) && beach_at(0.4, 0.0) && !beach_at(0.97, 0.0) && !beach_at(0.03, 0.0));
    }

    #[test]
    fn a_carried_over_top_block_keeps_its_filler_pair() {
        use crate::biome::block;
        assert_eq!(hint_blocks(block::SAND, block::DIRT), (block::SAND, block::SAND));
        assert_eq!(hint_blocks(block::GRASS, block::SAND), (block::GRASS, block::DIRT));
        assert_eq!(hint_blocks(13, block::DIRT), (13, 13));
        assert_eq!(hint_blocks(block::STONE, block::DIRT), (block::STONE, block::STONE));
        assert_eq!(hint_blocks(80, block::DIRT), (80, block::DIRT));
    }

    #[test]
    fn the_surface_rules_of_the_old_config_win_where_the_old_side_does() {
        let mut surfaces = vec![SurfaceConfig::default()];
        surfaces[0].depth_base = 9.0;
        let mut plan = BlendPlan {
            grid: Vec::new(),
            sea: [63; 256],
            beach: [false; 256],
            weight: [1.0; 256],
            old_biome: [1; 256],
            rules: [255; 256],
            surfaces,
            top_hint: [0; 256],
        };
        plan.rules[3] = 0;
        let sb = plan.surface_blend();
        assert_eq!(sb.rules(3).map(|s| s.depth_base), Some(9.0));
        assert!(sb.rules(4).is_none() && sb.rules(255).is_none());
    }

    #[test]
    fn smootherstep_is_flat_at_the_ends_and_monotone() {
        assert_eq!(smootherstep(0.0), 0.0);
        assert_eq!(smootherstep(1.0), 1.0);
        assert_eq!(smootherstep(-3.0), 0.0);
        assert_eq!(smootherstep(2.0), 1.0);
        let mut last = 0.0;
        for i in 1..=100 {
            let v = smootherstep(i as f32 / 100.0);
            assert!(v >= last);
            last = v;
        }
        assert!((smootherstep(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn surface_of_a_column() {
        const SY: usize = 17;
        let mut col = [0f64; SY];
        for (k, v) in col.iter_mut().enumerate() {
            *v = 4.0 - k as f64; // positive below k = 4
        }
        let (y, slope) = surface_of(&col).unwrap();
        assert!((y - 32.0).abs() < 1e-4, "{y}"); // density 0 at k = 4 -> y 32 (the last positive is k = 3 (1.0) -> 24 + 8 * 1 / 1)
        assert!((slope - 0.125).abs() < 1e-6);
        assert!(surface_of(&[-1.0; SY]).is_none());
    }

    #[test]
    fn the_biome_boundary_is_ragged_not_a_line() {
        // old weight falling from 1 at x = 0 to 0 at x = 15, the same in every row; old biome 1, new biome 0
        let mut plan = BlendPlan { grid: Vec::new(), sea: [63; 256], beach: [true; 256], weight: [0.0; 256], old_biome: [1; 256], rules: [255; 256], surfaces: Vec::new(), top_hint: [0; 256] };
        for z in 0..16 {
            for x in 0..16 {
                plan.weight[x | z << 4] = 1.0 - x as f32 / 15.0;
            }
        }
        let mut edges = std::collections::BTreeSet::new();
        let mut old_total = 0;
        for chunk in 0..8 {
            let mut biomes = vec![0i32; 256];
            plan.dither_biomes(7, chunk * 3, chunk, &mut biomes);
            for z in 0..16 {
                // the first column that is new again
                edges.insert((0..16).find(|&x| biomes[x | z << 4] == 0).unwrap_or(16));
            }
            old_total += biomes.iter().filter(|&&b| b == 1).count();
            // the west end (weight 1) is all old, the east end (weight 0) all new
            assert!((0..16).all(|z| biomes[z << 4] == 1 && biomes[15 | z << 4] == 0));
        }
        assert!(edges.len() >= 4, "the first new column varies from row to row: {edges:?}");
        assert!(old_total > 8 * 256 / 4 && old_total < 8 * 256 * 3 / 4, "about half the columns are old: {old_total}");
        // no old biome known: nothing changes
        plan.old_biome = [255; 256];
        let mut biomes = vec![0i32; 256];
        plan.dither_biomes(7, 0, 0, &mut biomes);
        assert!(biomes.iter().all(|&b| b == 0));
    }

    #[test]
    fn an_old_river_is_not_dithered_while_it_has_weight() {
        let mut plan = BlendPlan { grid: Vec::new(), sea: [63; 256], beach: [true; 256], weight: [0.35; 256], old_biome: [7; 256], rules: [255; 256], surfaces: Vec::new(), top_hint: [0; 256] };
        // weight 0.35 is below the dither threshold (0.3 .. 0.7) almost everywhere: an ordinary old biome is dropped, a river stays
        let mut kept = [0usize; 2];
        for (k, old) in [1u8, 7].into_iter().enumerate() {
            plan.old_biome = [old; 256];
            for chunk in 0..16 {
                let mut biomes = vec![0i32; 256];
                plan.dither_biomes(5, chunk, -chunk, &mut biomes);
                kept[k] += biomes.iter().filter(|&&b| b == old as i32).count();
            }
        }
        assert!(kept[0] < 16 * 256 / 20, "an ordinary biome at weight 0.35 is almost all new: {}", kept[0]);
        assert_eq!(kept[1], 16 * 256, "the river is kept everywhere");
        // below the river weight it goes through the dither like any other biome
        plan.weight = [0.2; 256];
        let mut biomes = vec![0i32; 256];
        plan.dither_biomes(5, 0, 0, &mut biomes);
        assert!(biomes.iter().all(|&b| b == 0));
        assert!(is_river(11) && !is_river(1));
    }

    #[test]
    fn dither_noise_is_deterministic_smooth_and_in_range() {
        let mut lo = 1f32;
        let mut hi = -1f32;
        for x in -64..64 {
            for z in -64..64 {
                let n = dither_noise(7, x, z);
                assert_eq!(n, dither_noise(7, x, z));
                assert!((-1.0..=1.0).contains(&n));
                lo = lo.min(n);
                hi = hi.max(n);
                // neighbouring columns differ by little (features are several blocks wide)
                assert!((n - dither_noise(7, x + 1, z)).abs() < 0.5);
            }
        }
        assert!(lo < -0.3 && hi > 0.3, "the noise should use its range: {lo}..{hi}");
        assert_ne!(dither_noise(7, 5, 5), dither_noise(8, 5, 5));
    }
}
