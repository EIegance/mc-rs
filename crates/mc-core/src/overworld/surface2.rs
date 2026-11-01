//! Surface rules v2, rock strata, the block-metadata plane and the distance fields the rules read (world gen presets 2, WG-SURF2; plan 3.2 and
//! 3.4).
//!
//! * **Distance fields** ([`DistanceFields`]): per biome set (ocean, land, river, an id list) one cached [`Interior`]-style field on the noise-biome
//!   grid, built only when a surface rule (or a later reader: regions, shore variants, formations) names the set. A chunk reads it at block
//!   resolution (bilinear between the cells, 0 on a column of the set itself). Tiles are made from a window with a margin larger than the cap, so
//!   any generation order gives the same numbers.
//! * **Strata** ([`StrataSet`]): the stone of a custom biome's columns replaced by a repeating band list, a pure function of world coordinates and
//!   the seed (the optional shuffle is a SplitMix64 permutation of `(seed, biome id, stratum index)`; nothing is drawn from the generator `Random`).
//! * **Meta plane**: one nibble per block of the raw chunk (same index as the block array), created only when a rule or stratum places a
//!   non-zero metadata. A chunk without one carries `RawChunk::meta == None`.

use super::interior::Interior;
use super::shaping::{salt, Octaves};
use crate::biome::block;
use crate::biome_source::BiomeSource;
use crate::gen_config::GenConfig;
use mc_worldgen_config::{DistRange, DistanceTarget};

/// The nibble at block index `idx` of a meta plane (0 for an index outside it).
#[inline]
pub fn meta_get(plane: &[u8], idx: usize) -> u8 {
    plane.get(idx >> 1).map_or(0, |b| (b >> ((idx & 1) * 4)) & 15)
}

/// Sets the nibble at block index `idx`.
#[inline]
pub fn meta_set(plane: &mut [u8], idx: usize, v: u8) {
    if let Some(b) = plane.get_mut(idx >> 1) {
        let sh = (idx & 1) * 4;
        *b = (*b & !(15 << sh)) | ((v & 15) << sh);
    }
}

/// Writes `v` (when it is not 0) into the plane of a chunk of `blocks` blocks, creating the plane on the first non-zero write.
#[inline]
pub(super) fn put_meta(plane: &mut Option<Vec<u8>>, blocks: usize, idx: usize, v: u8) {
    if v != 0 {
        meta_set(plane.get_or_insert_with(|| vec![0u8; blocks.div_ceil(2)]), idx, v);
    }
}

/// splitmix64.
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// distance fields

/// The cached distance fields of one generator, one per biome set.
#[derive(Default)]
pub(super) struct DistanceFields {
    entries: Vec<(DistanceTarget, Interior)>,
}

impl DistanceFields {
    /// The fields the surface rules of a config read (none = nothing is ever computed).
    pub(super) fn new(cfg: &GenConfig) -> Self {
        let mut f = Self::default();
        for rule in cfg.band_biomes.iter().flat_map(|b| b.surface_rules.iter()) {
            if let Some(d) = &rule.ocean_distance {
                f.ensure(&DistanceTarget::Ocean, d.cap());
            }
            if let Some(d) = &rule.distance {
                f.ensure(&d.to, d.range().cap());
            }
        }
        f
    }

    pub(super) fn index(&self, t: &DistanceTarget) -> Option<usize> {
        self.entries.iter().position(|(e, _)| e == t)
    }

    /// The field of a set whose cap is at least `cap_blocks` (an existing smaller one is replaced: every value under its old cap is unchanged).
    pub(super) fn ensure(&mut self, t: &DistanceTarget, cap_blocks: f32) -> usize {
        let cap_blocks = cap_blocks.clamp(4.0, mc_worldgen_config::MAX_DISTANCE + 8.0);
        let need = (cap_blocks / 4.0).ceil().max(1.0) as i32;
        match self.index(t) {
            Some(i) => {
                if self.entries[i].1.cap_cells() < need {
                    self.entries[i].1 = Interior::to_set(cap_blocks, t.members());
                }
                i
            }
            None => {
                self.entries.push((t.clone(), Interior::to_set(cap_blocks, t.members())));
                self.entries.len() - 1
            }
        }
    }

    /// The distances (blocks) of the 256 columns of a chunk to field `i` (index `x | z << 4`); `biomes` are the chunk's column biomes.
    pub(super) fn chunk(&mut self, i: usize, src: &mut BiomeSource, chunk_x: i32, chunk_z: i32, biomes: &[i32]) -> Box<[f32; 256]> {
        self.entries[i].1.block_columns(src, chunk_x, chunk_z, biomes)
    }

    /// The distances of a `w * h` window of noise-biome cells (index `x + z * w`; one cell = 4 blocks) to a set, capped at (at least) `cap_blocks`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn window(&mut self, t: &DistanceTarget, cap_blocks: f32, src: &mut BiomeSource, cx: i32, cz: i32, w: i32, h: i32) -> Vec<f32> {
        let i = self.ensure(t, cap_blocks);
        self.entries[i].1.region(src, cx, cz, w, h)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// strata

struct Run {
    min_y: i32,
    max_y: i32,
    /// `(block, meta, thickness)` in the order of the world.
    bands: Vec<(u8, u8, i32)>,
    period: i64,
    tilt: f64,
    tilt_z: f64,
    wobble: Option<(Octaves, f64)>,
}

/// The strata of every custom biome that has some.
pub(super) struct StrataSet {
    slot_of: [u8; 256],
    biomes: Vec<Vec<Run>>,
}

impl StrataSet {
    pub(super) fn new(cfg: &GenConfig, seed: i64) -> Option<Self> {
        let mut set = Self { slot_of: [255; 256], biomes: Vec::new() };
        for b in cfg.band_biomes.iter().filter(|b| !b.strata.is_empty()).take(255) {
            let mut runs = Vec::new();
            for (si, s) in b.strata.iter().enumerate() {
                let mut bands: Vec<(u8, u8, i32)> = s.bands.iter().map(|x| (x.block.clamp(0, 255) as u8, x.meta & 15, x.thickness.max(1))).collect();
                if bands.is_empty() {
                    continue;
                }
                if s.shuffle {
                    let mut h = mix64(seed as u64 ^ mix64((b.id as u64) << 8 | si as u64 | 0x57A7_A000_0000));
                    for k in (1..bands.len()).rev() {
                        h = mix64(h);
                        bands.swap(k, (h % (k as u64 + 1)) as usize);
                    }
                }
                let period = bands.iter().map(|x| x.2 as i64).sum();
                runs.push(Run {
                    min_y: s.min_y.unwrap_or(0).max(0),
                    max_y: s.max_y.unwrap_or(i32::MAX),
                    bands,
                    period,
                    tilt: s.tilt as f64,
                    tilt_z: s.tilt_z as f64,
                    wobble: s.wobble.map(|w| (Octaves::new(seed, salt(b.id, 500 + si as i64), w.scale, w.octaves), w.amplitude as f64)),
                });
            }
            if !runs.is_empty() {
                set.slot_of[b.id.clamp(0, 254) as usize] = set.biomes.len() as u8;
                set.biomes.push(runs);
            }
        }
        (!set.biomes.is_empty()).then_some(set)
    }

    /// Replaces the stone of the chunk's columns that have strata; metadata goes into `meta`.
    pub(super) fn apply(&self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], biomes: &[i32], meta: &mut Option<Vec<u8>>) {
        let height = blocks.len() / 256;
        let mut grids: Vec<Vec<Option<Vec<f64>>>> = Vec::new();
        let mut present = vec![false; self.biomes.len()];
        for &id in biomes.iter().take(256) {
            let s = self.slot_of[id.clamp(0, 255) as usize];
            if s != 255 {
                present[s as usize] = true;
            }
        }
        if !present.iter().any(|&p| p) {
            return;
        }
        for (i, runs) in self.biomes.iter().enumerate() {
            grids.push(
                runs.iter()
                    .map(|r| match &r.wobble {
                        Some((o, _)) if present[i] => {
                            let g = o.grid(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16, 1.0);
                            let mut out = vec![0f64; 256];
                            for x in 0..16 {
                                for z in 0..16 {
                                    out[x | z << 4] = g[x * 16 + z];
                                }
                            }
                            Some(out)
                        }
                        _ => None,
                    })
                    .collect(),
            );
        }
        let (wx0, wz0) = (chunk_x.wrapping_mul(16) as f64, chunk_z.wrapping_mul(16) as f64);
        for x in 0..16usize {
            for z in 0..16usize {
                let col = x | z << 4;
                let s = self.slot_of[biomes[col].clamp(0, 255) as usize];
                if s == 255 {
                    continue;
                }
                let base = (x * 16 + z) * height;
                for (ri, run) in self.biomes[s as usize].iter().enumerate() {
                    let wobble = match (&run.wobble, &grids[s as usize][ri]) {
                        (Some((_, amp)), Some(g)) => g[col] * amp,
                        _ => 0.0,
                    };
                    let off = run.tilt * (wx0 + x as f64) / 100.0 + run.tilt_z * (wz0 + z as f64) / 100.0 + wobble;
                    let hi = run.max_y.min(height as i32 - 1);
                    for y in run.min_y..=hi {
                        let idx = base + y as usize;
                        if blocks[idx] != block::STONE {
                            continue;
                        }
                        let mut k = ((y as f64 + off).floor() as i64).rem_euclid(run.period);
                        for &(b, m, t) in &run.bands {
                            if k < t as i64 {
                                blocks[idx] = b;
                                put_meta(meta, blocks.len(), idx, m);
                                break;
                            }
                            k -= t as i64;
                        }
                    }
                }
            }
        }
    }
}

/// What a matching surface rule decides for a column.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pick {
    pub top: u8,
    pub filler: u8,
    pub top_meta: u8,
    pub filler_meta: u8,
    /// A filler thickness of the rule (replaces the column's natural depth).
    pub depth: Option<i32>,
    pub snow_layer: bool,
    /// The block (and meta) of the sea floor.
    pub under_water: Option<(u8, u8)>,
}

/// A number in 0..1 that is a pure function of the world seed, a tag and a block column (the per-column dice of a blend band).
#[inline]
pub(super) fn column_unit(seed: i64, tag: i64, wx: i32, wz: i32) -> f64 {
    let h = mix64(mix64(mix64(seed as u64 ^ mix64(tag as u64)).wrapping_add(wx as u32 as u64)).wrapping_add((wz as u32 as u64) << 1 | 1));
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// The chance (0..1) that an altitude test holds at height `y` when the thresholds have a blend band of `blend` blocks centred on them.
#[inline]
pub(super) fn altitude_chance(min_y: Option<i32>, max_y: Option<i32>, y: f64, blend: f64) -> f64 {
    let mut p = 1f64;
    if let Some(m) = min_y {
        p = p.min(((y - (m as f64 - blend / 2.0)) / blend).clamp(0.0, 1.0));
    }
    if let Some(m) = max_y {
        p = p.min((((m as f64 + blend / 2.0) - y) / blend).clamp(0.0, 1.0));
    }
    p
}

/// Whether a rule's altitude test passes at `y` (a jitter shifts the height the test sees).
#[inline]
pub(super) fn altitude_ok(min_y: Option<i32>, max_y: Option<i32>, y: f64) -> bool {
    !(min_y.is_some_and(|m| y < m as f64) || max_y.is_some_and(|m| y > m as f64))
}

/// Whether a distance range holds for the value of a capped field.
#[inline]
pub(super) fn dist_ok(r: &DistRange, d: f32) -> bool {
    r.holds(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{BandBiome, NoiseTerm, Strata, StrataBand};

    #[test]
    fn nibbles_round_trip() {
        let mut p = vec![0u8; 8];
        for (i, v) in [(0usize, 5u8), (1, 9), (2, 15), (7, 3), (15, 12)] {
            meta_set(&mut p, i, v);
            assert_eq!(meta_get(&p, i), v);
        }
        meta_set(&mut p, 0, 1);
        assert_eq!((meta_get(&p, 0), meta_get(&p, 1)), (1, 9));
        assert_eq!(meta_get(&p, 100), 0);
    }

    const ID: i32 = 40;

    fn cfg_with(strata: Vec<Strata>) -> GenConfig {
        let mut c = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.id = ID;
        b.strata = strata;
        c.band_biomes.push(b);
        c
    }

    fn stone_chunk() -> Vec<u8> {
        vec![block::STONE; 256 * 128]
    }

    fn at(blocks: &[u8], meta: &Option<Vec<u8>>, x: usize, z: usize, y: usize) -> (u8, u8) {
        let idx = (x * 16 + z) * 128 + y;
        (blocks[idx], meta.as_ref().map_or(0, |m| meta_get(m, idx)))
    }

    #[test]
    fn strata_repeat_their_bands_with_tilt_and_leave_other_blocks_and_biomes_alone() {
        let mut s = Strata::new(vec![StrataBand::new(172, 0, 2), StrataBand::new(159, 1, 1), StrataBand::new(159, 8, 3)]);
        s.min_y = Some(50);
        s.max_y = Some(100);
        s.tilt = 50.0;
        let set = StrataSet::new(&cfg_with(vec![s]), 7).unwrap();
        let mut blocks = stone_chunk();
        blocks[(3 * 16 + 4) * 128 + 70] = block::DIRT; // not stone: kept
        let mut biomes = [ID; 256];
        biomes[5] = 1; // column x 5, z 0: another biome
        let mut meta = None;
        set.apply(-3, 2, &mut blocks, &biomes, &mut meta);
        let bands = [(172u8, 0u8, 2i64), (159, 1, 1), (159, 8, 3)];
        for x in 0..16usize {
            for z in 0..16usize {
                for y in 0..128usize {
                    let got = at(&blocks, &meta, x, z, y);
                    if (x, z) == (5, 0) || !(50..=100).contains(&y) || (x, z, y) == (3, 4, 70) {
                        assert_eq!(got.0, if (x, z, y) == (3, 4, 70) { block::DIRT } else { block::STONE }, "{x} {z} {y}");
                        continue;
                    }
                    let wx = (-3 * 16 + x as i32) as f64;
                    let mut k = ((y as f64 + 0.5 * wx).floor() as i64).rem_euclid(6);
                    let want = bands.iter().find(|b| {
                        let hit = k < b.2;
                        k -= b.2;
                        hit
                    });
                    let w = want.unwrap();
                    assert_eq!(got, (w.0, w.1), "{x} {z} {y}");
                }
            }
        }
    }

    #[test]
    fn strata_shuffle_is_a_seeded_permutation_and_a_wobble_is_chunk_independent() {
        let bands: Vec<StrataBand> = (0..6).map(|i| StrataBand::new(159, i + 1, 1)).collect();
        let order = |seed: i64, shuffle: bool| {
            let mut s = Strata::new(bands.clone());
            s.shuffle = shuffle;
            let set = StrataSet::new(&cfg_with(vec![s]), seed).unwrap();
            let (mut blocks, mut meta) = (stone_chunk(), None);
            set.apply(0, 0, &mut blocks, &[ID; 256], &mut meta);
            (0..6).map(|y| at(&blocks, &meta, 0, 0, y).1).collect::<Vec<u8>>()
        };
        assert_eq!(order(1, false), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(order(11, true), order(11, true));
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..12 {
            let mut o = order(seed, true);
            assert_eq!(o.iter().copied().collect::<std::collections::BTreeSet<_>>().len(), 6);
            seen.insert(o.clone());
            o.sort();
            assert_eq!(o, vec![1, 2, 3, 4, 5, 6]);
        }
        assert!(seen.len() >= 6, "{}", seen.len());
        // a wobble reads world coordinates only: the same chunk gives the same bytes whatever was applied before
        let mut s = Strata::new(bands);
        s.wobble = Some(NoiseTerm::new(64.0, 5.0, 2));
        let set = StrataSet::new(&cfg_with(vec![s]), 5).unwrap();
        let run = |first: Option<(i32, i32)>| {
            let (mut blocks, mut meta) = (stone_chunk(), None);
            if let Some((a, b)) = first {
                let (mut other, mut m2) = (stone_chunk(), None);
                set.apply(a, b, &mut other, &[ID; 256], &mut m2);
            }
            set.apply(9, -4, &mut blocks, &[ID; 256], &mut meta);
            (blocks, meta)
        };
        assert!(run(None) == run(Some((0, 0))) && run(None) == run(Some((9, -3))));
        let (blocks, _) = run(None);
        assert!(blocks.iter().all(|&b| b == 159));
    }

    #[test]
    fn a_meta_plane_reaches_the_chunk_but_not_air_or_fluids() {
        let mut blocks = vec![0u8; 256 * 128];
        let mut plane = vec![0u8; 256 * 128 / 2];
        for (y, id) in [(10usize, 159u8), (11, 9), (12, 0), (13, 172)] {
            let idx = (2 * 16 + 3) * 128 + y;
            blocks[idx] = id;
            meta_set(&mut plane, idx, 11);
        }
        let raw = super::super::RawChunk { blocks, biomes: [1; 256], random_after: None, bands: None, meta: Some(plane.into_boxed_slice()) };
        let c = crate::world::World::chunk_from_raw(&raw, 0, 0, true, false);
        let got: Vec<i32> = (10..14).map(|y| c.get_metadata(2, y, 3)).collect();
        assert_eq!(got, vec![11, 0, 0, 11]);
    }
}
