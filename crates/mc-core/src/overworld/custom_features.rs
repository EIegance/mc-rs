//! Custom features in the generator (World Studio feature builder; shapes in `crate::custom_feature`, config types in
//! `mc-worldgen-config/src/custom_features.rs`).
//!
//! * **Points are a pure lattice** (`custom_feature::candidates`): hashes of the world seed, the feature's index and the cell, never the generator
//!   `Random`. A chunk visits every point whose box touches it, builds the copy (cached) and writes only the cells inside the chunk, so a copy
//!   across a chunk border is whole whichever chunk is made first.
//! * **Ground.** Surface, sea floor and floating copies read the ground off the density grid column of their (4-block snapped) centre, as the rock
//!   formations do, and are written into the raw chunk after the formations (`generate_base`: the Studio's map and the LOD seed see them).
//! * **Caves.** Cave floor and ceiling copies need the carved chunk: they are written after the carvers (`generate_stages`), and the verdict of a
//!   point (which cave of its centre column, if any) is always read from a scratch generator (the same config without custom features and
//!   without chunk blending) of the centre's chunk, never from the live chunk: the live chunk already holds the surface features (an arch over
//!   a cave mouth) and maybe a blended carve, so a verdict taken from it would depend on which chunk asked first.
//! * **Caches.** The built copies, the density grounds of the chunks and the scratch generator's carved chunks are kept in LRU caches that
//!   hold more than one chunk's worth (a dense feature touches a chunk from 100 copies or more); every cached value is a pure function of
//!   its key, so a cache never changes what is generated.
//! * **Writing.** The replace rule decides what may be overwritten (air, water and plants by default); a column whose lowest block hangs over air
//!   or water is extended down by `foot` blocks.

use super::{rows_for, surface2, OverworldGenerator};
use crate::custom_feature::{build_grid, candidates, writable, Candidate, FeatureGrid};
use crate::gen_config::GenConfig;
use mc_worldgen_config::custom_features::{CustomFeature, Placement, Replace, Water, Where, DRAPE_MAX, FEATURE_HALF};
use std::collections::HashMap;
use std::sync::Arc;

const CACHE_MAX: usize = 1 << 14;
/// The built copies kept (a chunk can touch over 100 copies of a dense feature; a grid is a few KB).
const GRID_CACHE_MAX: usize = 1024;
/// The density grids (ground heights) of the chunks kept (each ~7 KB).
const GROUND_CACHE_MAX: usize = 256;
/// The carved chunks of the scratch generator kept: a chunk's cave points have their centres in up to 25 chunks.
const PROBE_CHUNKS: usize = 32;

/// `(feature index, x, z, shape seed)` of a point.
type Key = (u16, i32, i32, u64);

/// A small least-recently-used cache. Values are pure functions of their keys, so what is evicted never changes a result.
struct Lru<K, V> {
    map: HashMap<K, (V, u64)>,
    tick: u64,
    cap: usize,
}

impl<K: std::hash::Hash + Eq + Copy, V: Clone> Lru<K, V> {
    fn new(cap: usize) -> Self {
        Self { map: HashMap::new(), tick: 0, cap }
    }

    fn get(&mut self, k: &K) -> Option<V> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(k).map(|e| {
            e.1 = t;
            e.0.clone()
        })
    }

    fn put(&mut self, k: K, v: V) {
        if self.map.len() >= self.cap && !self.map.contains_key(&k) {
            if let Some(old) = self.map.iter().min_by_key(|(_, e)| e.1).map(|(k, _)| *k) {
                self.map.remove(&old);
            }
        }
        self.tick += 1;
        self.map.insert(k, (v, self.tick));
    }
}

/// Where a copy stands: the world y of its layer 0 and whether it hangs (the shape is turned upside down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Anchor {
    pub y: i32,
    pub flip: bool,
}

struct Compiled {
    f: CustomFeature,
    idx: usize,
    /// The seed number of the feature's points (its salt, else its list position).
    salt: u64,
    reach: i32,
}

/// The custom features of a config, compiled, with the caches of the verdicts and of the built copies.
pub(super) struct FeatureSet {
    feats: Vec<Compiled>,
    seed: u64,
    seed_i: i64,
    cache: HashMap<Key, Option<Anchor>>,
    grids: Lru<Key, Arc<FeatureGrid>>,
    /// The density grid of a chunk `(cx, cz, rows)` (the ground of the surface-class verdicts).
    grounds: GroundCache,
    probe_cfg: Option<Arc<GenConfig>>,
    probe: Option<Box<OverworldGenerator>>,
    /// The scratch generator's carved chunks by `(cx, cz, rows per column)`.
    probe_chunks: Lru<(i32, i32, usize), Arc<Vec<u8>>>,
}

impl FeatureSet {
    /// `None` for a config without (visible) custom features.
    pub(super) fn new(cfg: &GenConfig, seed: i64) -> Option<Self> {
        let feats: Vec<Compiled> = cfg
            .custom_features
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.hidden && !f.variants.is_empty() && f.total_weight() > 0.0)
            .map(|(idx, f)| Compiled { f: f.clone(), idx, salt: f.point_salt(idx), reach: f.placement.reach() })
            .collect();
        if feats.is_empty() {
            return None;
        }
        let probe_cfg = feats.iter().any(|c| c.f.placement.place.is_cave()).then(|| {
            let mut c = cfg.clone();
            c.custom_features.clear();
            Arc::new(c)
        });
        Some(Self {
            feats,
            seed: seed as u64,
            seed_i: seed,
            cache: HashMap::new(),
            grids: Lru::new(GRID_CACHE_MAX),
            grounds: Lru::new(GROUND_CACHE_MAX),
            probe_cfg,
            probe: None,
            probe_chunks: Lru::new(PROBE_CHUNKS),
        })
    }

    fn grid(&mut self, fi: usize, c: &Candidate) -> Arc<FeatureGrid> {
        let key: Key = (fi as u16, c.wx, c.wz, c.seed);
        if let Some(g) = self.grids.get(&key) {
            return g;
        }
        let g = Arc::new(build_grid(&self.feats[fi].f, c.variant, c.seed));
        self.grids.put(key, g.clone());
        g
    }

    /// The carved chunk `(cx, cz)` as the scratch generator makes it (without custom features, without chunk blending; the live generator's
    /// top), the most recently used [`PROBE_CHUNKS`] kept.
    fn probe_chunk(&mut self, cx: i32, cz: i32, height: usize, top: i32) -> Arc<Vec<u8>> {
        if let Some(b) = self.probe_chunks.get(&(cx, cz, height)) {
            return b;
        }
        let (seed, cfg) = (self.seed_i, self.probe_cfg.clone());
        let g = self.probe.get_or_insert_with(|| {
            let mut g = Box::new(OverworldGenerator::with_config(seed, cfg.unwrap_or_default()));
            g.set_top(top);
            g
        });
        let mut blocks = vec![0u8; 256 * height];
        g.generate_stages(cx, cz, &mut blocks, &mut |_, _| {});
        let b = Arc::new(blocks);
        self.probe_chunks.put((cx, cz, height), b.clone());
        b
    }
}

/// One accepted copy (for the Studio's markers and the tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomSite {
    /// Index into `GenConfig::custom_features`.
    pub feature: usize,
    pub x: i32,
    pub z: i32,
    /// The y of the copy's layer 0.
    pub y: i32,
    pub variant: usize,
}

#[inline]
fn is_solid(b: u8) -> bool {
    !matches!(b, 0 | 8..=11)
}

/// The air runs of a column that are caves: `(lowest air y, highest air y)`, with solid under the first block, solid for at least 2 blocks over the
/// last and at least 3 blocks of air.
pub(super) fn cave_runs(col: &[u8]) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let n = col.len() as i32;
    let mut y = 1;
    while y < n {
        if col[y as usize] == 0 && is_solid(col[(y - 1) as usize]) {
            let a = y;
            let mut b = y;
            while b + 1 < n && col[(b + 1) as usize] == 0 {
                b += 1;
            }
            if b + 2 < n && b - a + 1 >= 3 && is_solid(col[(b + 1) as usize]) && is_solid(col[(b + 2) as usize]) {
                out.push((a, b));
            }
            y = b + 1;
        } else {
            y += 1;
        }
    }
    out
}

fn put(blocks: &mut [u8], meta: &mut Option<Vec<u8>>, idx: usize, b: u8, m: u8) {
    blocks[idx] = b;
    if m != 0 {
        surface2::put_meta(meta, blocks.len(), idx, m);
    } else if let Some(p) = meta.as_mut() {
        surface2::meta_set(p, idx, 0);
    }
}

/// The density grids of chunks (by chunk and row count) with the number of cell layers that hold data in each (WG-PERF-C).
type GroundCache = Lru<(i32, i32, i32), (Arc<Vec<f64>>, usize)>;

/// The ground y of the density column `(i, j)` of a grid of `nrows` rows, `layers` of which hold data (the cells above are air: WG-PERF-C).
pub(super) fn column_ground(grid: &[f64], nrows: usize, layers: usize, i: usize, j: usize) -> Option<i32> {
    let col = &grid[(i * 5 + j) * nrows..][..nrows];
    (0..(layers * 8) as i32).rev().find(|&y| {
        let (k, s) = ((y / 8) as usize, (y % 8) as f64 / 8.0);
        col[k] + (col[k + 1] - col[k]) * s > 0.0
    })
}

/// The half-extent (blocks) of a copy's footprint.
fn footprint(g: &FeatureGrid) -> i32 {
    g.blocks().map(|(x, _, z, _, _)| x.abs().max(z.abs())).max().unwrap_or(0)
}

impl OverworldGenerator {
    /// The surface-class copies (surface, sea floor, floating) whose box touches the block window, in the order they are painted.
    pub fn custom_feature_sites(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, height: usize) -> Vec<CustomSite> {
        let Some(mut fs) = self.custom_features.take() else { return Vec::new() };
        let mut out = Vec::new();
        self.visit_custom(&mut fs, false, x0, z0, x1, z1, height as i32, |c, cand, a, _| {
            out.push(CustomSite { feature: c.idx, x: cand.wx, z: cand.wz, y: a.y, variant: cand.variant });
        });
        self.custom_features = Some(fs);
        out
    }

    /// Calls `f` for every accepted copy of the surface class (`cave == false`) or the cave class touching the window, in the global lattice order.
    #[allow(clippy::too_many_arguments)]
    fn visit_custom(
        &mut self,
        fs: &mut FeatureSet,
        cave: bool,
        x0: i32,
        z0: i32,
        x1: i32,
        z1: i32,
        height: i32,
        mut f: impl FnMut(&Compiled, &Candidate, Anchor, &FeatureGrid),
    ) {
        let rows = rows_for(height as usize);
        for fi in 0..fs.feats.len() {
            if fs.feats[fi].f.placement.place.is_cave() != cave {
                continue;
            }
            let (reach, cell) = (fs.feats[fi].reach, fs.feats[fi].f.placement.cell() as i32);
            let (ix0, ix1) = ((x0 - reach).div_euclid(cell), (x1 + reach).div_euclid(cell));
            let (iz0, iz1) = ((z0 - reach).div_euclid(cell), (z1 + reach).div_euclid(cell));
            for ix in ix0..=ix1 {
                for iz in iz0..=iz1 {
                    for cand in candidates(&fs.feats[fi].f, fs.feats[fi].salt as usize, fs.seed, ix, iz) {
                        if cand.wx + FEATURE_HALF < x0 || cand.wx - FEATURE_HALF > x1 || cand.wz + FEATURE_HALF < z0 || cand.wz - FEATURE_HALF > z1 {
                            continue;
                        }
                        let key: Key = (fi as u16, cand.wx, cand.wz, cand.seed);
                        let grid = fs.grid(fi, &cand);
                        let anchor = match fs.cache.get(&key) {
                            Some(a) => *a,
                            None => {
                                let a = if cave { self.custom_cave_verdict(fs, fi, &cand, height) } else { self.custom_surface_verdict(fs, fi, &cand, &grid, rows) };
                                if fs.cache.len() >= CACHE_MAX {
                                    fs.cache.clear();
                                }
                                fs.cache.insert(key, a);
                                a
                            }
                        };
                        if let Some(a) = anchor {
                            f(&fs.feats[fi], &cand, a, &grid);
                        }
                    }
                }
            }
        }
    }

    /// The ground y at a world column on the 4-block grid (`x` and `z` multiples of 4), reading the density grid of its chunk (shared by all
    /// the verdicts through the set's ground cache).
    fn custom_ground(&mut self, grounds: &mut GroundCache, x: i32, z: i32, rows: i32) -> Option<i32> {
        let (cx, cz) = (x >> 4, z >> 4);
        let g = match grounds.get(&(cx, cz, rows)) {
            Some(g) => g,
            None => {
                // (the rows above the ones any column can still be solid in are not evaluated; the cells there are air)
                let (grid, layers) = self.density_grid_capped(cx, cz, rows, !self.full_ground_grids, rows);
                let g = (Arc::new(grid), layers);
                grounds.put((cx, cz, rows), g.clone());
                g
            }
        };
        column_ground(&g.0, rows as usize, g.1, ((x & 15) >> 2) as usize, ((z & 15) >> 2) as usize)
    }

    fn custom_biome_ok(&mut self, pl: &Placement, x: i32, z: i32) -> bool {
        if pl.biomes.is_empty() {
            return true;
        }
        let b = self.biome_source.get_biomes(x, z, 1, 1);
        pl.biomes.contains(&b[0])
    }

    /// The anchor of a surface, sea floor or floating point, `None` when a placement rule refuses it.
    fn custom_surface_verdict(&mut self, fs: &mut FeatureSet, fi: usize, cand: &Candidate, grid: &FeatureGrid, rows: i32) -> Option<Anchor> {
        let pl = fs.feats[fi].f.placement.clone();
        if self.feature_near_foreign(cand.wx, cand.wz, fs.feats[fi].reach) || !self.custom_biome_ok(&pl, cand.wx, cand.wz) {
            return None;
        }
        let ground = self.custom_ground(&mut fs.grounds, cand.wx, cand.wz, rows)?;
        let sea = self.config.terrain.sea_level;
        let depth = ((sea - 1) - ground).max(0);
        match pl.effective_water() {
            Water::Avoid if depth > 0 => return None,
            Water::Only if depth < pl.water_depth[0].max(1) || depth > pl.water_depth[1] => return None,
            _ => {}
        }
        if let Some(max) = pl.slope_max {
            let ext = footprint(grid).max(1);
            let (mut lo, mut hi) = (ground, ground);
            // every grid column the footprint touches (rounded out to the 4-block grid)
            let mut sx = (cand.wx - ext) & !3;
            while sx < cand.wx + ext + 4 {
                let mut sz = (cand.wz - ext) & !3;
                while sz < cand.wz + ext + 4 {
                    if let Some(g) = self.custom_ground(&mut fs.grounds, sx, sz, rows) {
                        lo = lo.min(g);
                        hi = hi.max(g);
                    }
                    sz += 4;
                }
                sx += 4;
            }
            if hi - lo > max {
                return None;
            }
        }
        let y = match pl.place {
            Where::Floating => (if depth > 0 { sea - 1 } else { ground }) + cand.lift,
            _ => ground + 1 - cand.sink,
        };
        if pl.y_range.is_some_and(|r| y < r[0] || y > r[1]) {
            return None;
        }
        Some(Anchor { y, flip: false })
    }

    /// The anchor of a cave point: one of the caves of the centre column, picked by the point's draw.
    fn custom_cave_verdict(&mut self, fs: &mut FeatureSet, fi: usize, cand: &Candidate, height: i32) -> Option<Anchor> {
        let pl = fs.feats[fi].f.placement.clone();
        if self.feature_near_foreign(cand.wx, cand.wz, fs.feats[fi].reach) || !self.custom_biome_ok(&pl, cand.wx, cand.wz) {
            return None;
        }
        let (cx, cz) = (cand.wx >> 4, cand.wz >> 4);
        let col_at = (((cand.wx & 15) * 16 + (cand.wz & 15)) * height) as usize;
        // always the scratch generator's chunk, also for the chunk being made: its blocks hold no custom feature and no blended carve, so the
        // verdict is the same whichever chunk asks first
        let b = fs.probe_chunk(cx, cz, height as usize, self.top);
        let runs = cave_runs(&b[col_at..col_at + height as usize]);
        let ceiling = pl.place == Where::CaveCeiling;
        let anchors: Vec<Anchor> = runs
            .iter()
            .map(|&(a, b)| if ceiling { Anchor { y: b + cand.sink, flip: true } } else { Anchor { y: a - cand.sink, flip: false } })
            .filter(|a| pl.y_range.is_none_or(|r| a.y >= r[0] && a.y <= r[1]))
            .collect();
        if anchors.is_empty() {
            return None;
        }
        Some(anchors[((cand.pick * anchors.len() as f64) as usize).min(anchors.len() - 1)])
    }

    /// Paints the surface-class copies that touch a chunk (after the formations, before the strata).
    pub(super) fn apply_custom_surface(&mut self, fs: &mut FeatureSet, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let height = (blocks.len() / 256) as i32;
        let (x0, z0) = (chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16));
        let mut meta = self.last_meta.take();
        let mut falling = Vec::new();
        self.visit_custom(fs, false, x0, z0, x0 + 15, z0 + 15, height, |c, cand, a, grid| {
            paint(&c.f, cand, a, grid, x0, z0, height, blocks, &mut meta, &mut falling);
        });
        settle(blocks, &mut meta, height, falling);
        self.last_meta = meta;
    }

    /// Paints the cave-class copies that touch a chunk (after the carvers).
    pub(super) fn apply_custom_cave(&mut self, fs: &mut FeatureSet, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        if fs.probe_cfg.is_none() {
            return;
        }
        let height = (blocks.len() / 256) as i32;
        let (x0, z0) = (chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16));
        let mut meta = self.last_meta.take();
        let mut falling = Vec::new();
        self.visit_custom(fs, true, x0, z0, x0 + 15, z0 + 15, height, |c, cand, a, grid| {
            paint(&c.f, cand, a, grid, x0, z0, height, blocks, &mut meta, &mut falling);
        });
        settle(blocks, &mut meta, height, falling);
        self.last_meta = meta;
    }
}

/// Sand (12) and gravel (13): they fall when updated with nothing under them.
#[inline]
fn falls(b: u8) -> bool {
    matches!(b, 12 | 13)
}

/// What a falling block a copy wrote becomes when nothing holds it up: sandstone for sand, stone for gravel (as the extra carvers do with
/// the sand and gravel they undercut).
fn stand_in(b: u8) -> u8 {
    if b == 12 {
        24
    } else {
        1
    }
}

/// After a pass: every sand or gravel block the copies wrote that hangs over air, a fluid or fire turns into its stand-in, from the lowest up
/// (a column lies in one chunk, so this reads nothing outside it). Sand or gravel that a later carver undercuts floats, as vanilla's does.
pub(super) fn settle(blocks: &mut [u8], meta: &mut Option<Vec<u8>>, height: i32, mut falling: Vec<usize>) {
    falling.sort_unstable();
    falling.dedup();
    for idx in falling {
        if (idx as i32) % height == 0 || !falls(blocks[idx]) {
            continue;
        }
        if matches!(blocks[idx - 1], 0 | 8..=11 | 51) {
            let b = stand_in(blocks[idx]);
            put(blocks, meta, idx, b, 0);
        }
    }
}

/// The move (blocks, up or down) of a draped column: from the anchor's ground `ground_ref` to the ground of the column itself, the first
/// block that is not air, water or a plant looking down from `DRAPE_MAX` above. `None` leaves the column out: no ground within reach (a
/// cliff, an overhang), a ground block the placement does not name, or ground under water for a feature that avoids water. It reads its
/// own column only, as it is when the copy is painted: the terrain and the copies before this one in the lattice order, which are the
/// same whichever chunk is made first.
fn drape_shift(col: &[u8], ground_ref: i32, pl: &Placement) -> Option<i32> {
    let top = (ground_ref + DRAPE_MAX).min(col.len() as i32 - 1);
    let low = (ground_ref - DRAPE_MAX).max(0);
    if top < low || !writable(col[top as usize], Replace::Soft) {
        return None;
    }
    let mut y = top;
    while y >= low && writable(col[y as usize], Replace::Soft) {
        y -= 1;
    }
    if y < low {
        return None;
    }
    if !pl.drape_on.is_empty() && !pl.drape_on.contains(&(col[y as usize] as i32)) {
        return None;
    }
    if pl.effective_water() == Water::Avoid && matches!(col[(y + 1) as usize], 8 | 9) {
        return None;
    }
    Some(y - ground_ref)
}

/// Writes the cells of a copy that lie in the chunk `(x0, z0)`; the indices of the sand and gravel it wrote go to `falling`.
#[allow(clippy::too_many_arguments)]
fn paint(f: &CustomFeature, cand: &Candidate, a: Anchor, grid: &FeatureGrid, x0: i32, z0: i32, height: i32, blocks: &mut [u8], meta: &mut Option<Vec<u8>>, falling: &mut Vec<usize>) {
    let rule = f.placement.replace;
    let foot = if f.placement.place == Where::Floating { 0 } else { f.placement.foot };
    let mut seen = [false; (FEATURE_HALF as usize * 2 + 1).pow(2)];
    // follow the ground: the move of each column, found when its first cell comes up (`NO_GROUND` = the column is left out)
    const NO_GROUND: i8 = i8::MAX;
    let drape = f.placement.drape && matches!(f.placement.place, Where::Surface | Where::SeaFloor);
    let ground_ref = a.y - 1 + cand.sink;
    let mut shift = [0i8; (FEATURE_HALF as usize * 2 + 1).pow(2)];
    // the cells run from the lowest layer up: the first cell of a column is its lowest
    for (lx, ly, lz, b, m) in grid.blocks() {
        let (x, z) = (cand.wx + lx, cand.wz + lz);
        if x < x0 || x > x0 + 15 || z < z0 || z > z0 + 15 {
            continue;
        }
        let mut y = if a.flip { a.y - ly } else { a.y + ly };
        let col = (((x - x0) * 16 + (z - z0)) * height) as usize;
        let cell = ((lx + FEATURE_HALF) * (FEATURE_HALF * 2 + 1) + (lz + FEATURE_HALF)) as usize;
        let first = !std::mem::replace(&mut seen[cell], true);
        if drape {
            if first {
                shift[cell] = drape_shift(&blocks[col..col + height as usize], ground_ref, &f.placement).map_or(NO_GROUND, |s| s as i8);
            }
            if shift[cell] == NO_GROUND {
                continue;
            }
            y += shift[cell] as i32;
        }
        if y < 0 || y >= height {
            continue;
        }
        let idx = col + y as usize;
        if !writable(blocks[idx], rule) {
            continue;
        }
        put(blocks, meta, idx, b, m);
        if falls(b) {
            falling.push(idx);
        }
        if first && foot > 0 {
            let dir = if a.flip { 1 } else { -1 };
            for k in 1..=foot {
                let yy = y + dir * k;
                if yy < 0 || yy >= height || !writable(blocks[col + yy as usize], Replace::Soft) {
                    break;
                }
                put(blocks, meta, col + yy as usize, b, m);
                if falls(b) {
                    falling.push(col + yy as usize);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cave_runs_need_floor_roof_and_room() {
        let mut col = vec![1u8; 40];
        col[10..16].fill(0);
        assert_eq!(cave_runs(&col), vec![(10, 15)]);
        // too low a cave, open sky and water are not caves
        let mut low = vec![1u8; 40];
        low[10] = 0;
        low[11] = 0;
        assert!(cave_runs(&low).is_empty());
        let mut sky = vec![1u8; 40];
        sky[10..40].fill(0);
        assert!(cave_runs(&sky).is_empty());
        let mut wet = vec![1u8; 40];
        wet[10..16].fill(9);
        assert!(cave_runs(&wet).is_empty());
        // two caves
        col[20..25].fill(0);
        assert_eq!(cave_runs(&col), vec![(10, 15), (20, 24)]);
    }
}
