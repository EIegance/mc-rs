//! `net.minecraft.world.biome.layer` (the 1.6.4 biome layer stack), bug-for-bug.
//!
//! Each layer has its own LCG (`Layer.nextInt`: `(chunkSeed >> 24) % bound`), seeded per cell with
//! `setChunkSeed(x, z)`. `IntCache` reuses arrays with stale contents, but every cell a layer reads was written
//! first (checked for each layer), so fresh vectors give identical results.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

/// Biome ids used by the layers (`Biome.*.id`).
pub mod biome {
    pub const OCEAN: i32 = 0;
    pub const PLAINS: i32 = 1;
    pub const DESERT: i32 = 2;
    pub const EXTREME_HILLS: i32 = 3;
    pub const FOREST: i32 = 4;
    pub const TAIGA: i32 = 5;
    pub const SWAMPLAND: i32 = 6;
    pub const RIVER: i32 = 7;
    pub const HELL: i32 = 8;
    pub const THE_END: i32 = 9;
    pub const FROZEN_OCEAN: i32 = 10;
    pub const FROZEN_RIVER: i32 = 11;
    pub const ICE_PLAINS: i32 = 12;
    pub const ICE_MOUNTAINS: i32 = 13;
    pub const MUSHROOM_ISLAND: i32 = 14;
    pub const MUSHROOM_ISLAND_SHORE: i32 = 15;
    pub const BEACH: i32 = 16;
    pub const DESERT_HILLS: i32 = 17;
    pub const FOREST_HILLS: i32 = 18;
    pub const TAIGA_HILLS: i32 = 19;
    pub const EXTREME_HILLS_EDGE: i32 = 20;
    pub const JUNGLE: i32 = 21;
    pub const JUNGLE_HILLS: i32 = 22;
}

use biome::*;
use mc_worldgen_config::decimal::{Chance, PickTable};
use mc_worldgen_config::ForceBiome;
use crate::overworld::regions::{value_noise, RegionSet, NO_RIVER};

pub use crate::gen_config::LayerConfig;

/// The world types that affect the layer stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldGeneratorType {
    Default,
    LargeBiomes,
    /// `default_1_1`: worlds from 1.1 (no jungle).
    Default11,
}

const MUL: i64 = 6364136223846793005;
const ADD: i64 = 1442695040888963407;

#[inline]
fn step(s: i64) -> i64 {
    s.wrapping_mul(s.wrapping_mul(MUL).wrapping_add(ADD))
}

enum Kind {
    /// Land where `nextInt(chance) == 0` (a fractional chance: `nextInt(FIXED) < FIXED / chance`).
    Island(Chance),
    FuzzyZoom(Box<Layer>),
    AddIsland(Box<Layer>),
    NormalZoom(Box<Layer>),
    AddSnowyBiomes(Box<Layer>, Chance),
    AddMushroomIsland(Box<Layer>, Chance),
    RiverInit(Box<Layer>),
    River(Box<Layer>),
    Smooth(Box<Layer>),
    BiomeInit(Box<Layer>, BiomeTable),
    /// A custom rare variant like the mushroom island (WG-F1); only built for configs that have `rare_variants`.
    RareVariant(Box<Layer>, VariantRule),
    RegionHills(Box<Layer>, Chance),
    /// A per-biome size (WG-BS); only built for configs that have `biome_sizes`.
    BiomeSize(Box<Layer>, SizeRule),
    /// Keeps a grown biome whole (WORLDGEN-FIX-B), after the last smoothing: see [`KeepRule`]; only built for a config with a biome size above 1.
    SizeKeep(Box<Layer>, KeepRule),
    /// A custom sub-biome rule like the hills (WG-F1); only built for configs that have `sub_biomes`.
    SubBiome(Box<Layer>, SubRule),
    /// `ShoreLayer`; the pairs are the custom variants with a shore biome of their own (WG-F1, empty for vanilla).
    Shore(Box<Layer>, Vec<(i32, i32)>),
    HumidLakes(Box<Layer>),
    /// `OceanRiverMixerLayer`; the ids are the ocean-parent variants (and their shores) the rivers must not overwrite (WG-F1, empty for vanilla).
    OceanRiverMixer(Box<Layer>, Box<Layer>, Vec<i32>),
    VoronoiZoom(Box<Layer>),
    /// WG-F3 test bed: a disc of the output forced to one biome. Only built when `LayerConfig::test_bed` is set (never for a server or a saved world).
    Force(Box<Layer>, ForceBiome),
    /// A constant (the land input of a region's private stack, WG-REGION).
    Fill(i32),
    /// The regions of a config (WG-REGION), right before the ocean / river mixer; only built for configs that have `regions`.
    Region(Box<Layer>, Box<RegionSet>),
    /// Shore variants (WG-REGION): cliff coasts; only built for configs that have `shore_variants`.
    ShoreVar(Box<Layer>, Vec<ShoreRule>),
    /// STUDIO-REGION-BIOME: the block-resolution biomes of the columns that are at least half inside a Beta region are the region's own `beta_*` biomes
    /// (per block, like the chunk generator's). Wraps the Voronoi layer; only built for configs with a Beta region.
    BetaBlock(Box<Layer>, Box<RegionSet>),
}

/// A shore variant ready to apply (see `mc_worldgen_config::ShoreVariant`).
struct ShoreRule {
    biome: i32,
    /// The ids the variant may take the place of.
    eligible: Box<[bool; 256]>,
    /// `only_behind`: the ids of the beach cells that need a neighbour in `parents` (empty = every eligible cell qualifies).
    behind_needed: Box<[bool; 256]>,
    parents: Box<[bool; 256]>,
    /// The ocean set the distance is measured to.
    members: Box<[bool; 256]>,
    scale: f64,
    threshold: f64,
    taper: f64,
    wmin: f64,
    wmax: f64,
    salt: u64,
}

/// `Layer`'s seed fields and its LCG.
struct Rng {
    seed: i64,
    local_world_seed: i64,
    chunk_seed: i64,
}

pub struct Layer {
    rng: Rng,
    kind: Kind,
}

/// `BiomeInit`'s pick table: the weighted list expanded to one entry per weight unit (so `table[nextInt(len)]`, as
/// the original's uniform pick when every weight is 1; fractional weights pick by cumulative weight, see `PickTable`), and what the
/// snowy regions keep / turn the rest into.
struct BiomeTable {
    table: PickTable,
    /// The table of the snowy regions (the same as `table` unless custom biomes are placed in one group only, WG-F1).
    cold_table: PickTable,
    cold_keep: i32,
    /// Placed biomes the snowy regions keep besides `cold_keep` (WG-F1).
    cold_kept: Vec<i32>,
    cold_fallback: i32,
}

/// A rare variant ready to draw (WG-F1, see `mc_worldgen_config::RareVariant`).
struct VariantRule {
    biome: i32,
    chance: Chance,
    parents: Vec<i32>,
    neighbours: Vec<i32>,
    radius: i32,
}

/// A per-biome size ready to apply (WG-BS, see `mc_worldgen_config::BiomeSize`). The layer works on a grid whose cells are `t` (at least 1)
/// cells of its parent grid wide.
///
/// * `grow` (size above 1, on the `BiomeInit` grid, `t` = the size): a coarse cell is the biome with the biome's share of the pick table, like
///   the shrinking path: a patch becomes `t` times as wide and the biome's share of the land stays whatever the first cell of a coarse cell is
///   (WORLDGEN-FIX-B: it used to be "the biome if the pick of its first cell is", which made a larger size rarer and seed dependent). A biome
///   with no share in the pick table (a rare variant) keeps the old rule: the coarse cell is the biome if the pick of its first cell (its
///   representative) is, and a cell of the biome whose representative is another biome becomes a neighbouring land biome.
/// * shrink (size below 1, after `m` zooms, `t` = size * 2^m): the same share draw; the
///   cells it takes away from other biomes and the ones it gives up (replaced by a table pick) are seeded by the coarse cell, so all of it is
///   one patch of the new size.
///
/// Land next to a snowy cell (ice plains within one cell) is never touched: the snowy regions keep their own picks.
struct SizeRule {
    biome: i32,
    t: f64,
    grow: bool,
    /// The biome's share of the land as a threshold of `FIXED` (0 for a growing biome that is not in the temperate pick table: the old rule).
    share: i32,
    table: PickTable,
}

/// `Kind::SizeKeep` (WORLDGEN-FIX-B): the zooms, the shore and the smoothing leave a grown biome (size above 1) as many small patches along its
/// edges (a one-cell speckle of an early zoom is 16 cells wide at the end). Over a window of [`KEEP_R`] cells each side, among the land cells
/// (not ocean, river, beach, mushroom island or hills edge): a cell of the biome (or its hills) whose family is under [`KEEP_LOW`] percent of the
/// land becomes the nearest other land cell's biome; another land cell whose window is over [`KEEP_HIGH`] percent family becomes the window's
/// commonest family member. Pure in the window (the parent is read a margin wider), so any area answers alike.
struct KeepRule {
    biome: i32,
    /// The biome and the variants that belong to its patch (vanilla hills, the config's sub-biomes of it).
    family: Vec<i32>,
}

/// Tests: the keep layers are left out (to measure what they do).
#[cfg(test)]
thread_local! {
    static KEEP_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const KEEP_R: i32 = 5;
const KEEP_LOW: i32 = 25;
const KEEP_HIGH: i32 = 75;

/// A cell that is neither the biome's nor another land biome's to give: water, beaches, the mushroom island, the hills edge.
fn keep_neutral(v: i32) -> bool {
    matches!(v, OCEAN | RIVER | FROZEN_OCEAN | FROZEN_RIVER | MUSHROOM_ISLAND | MUSHROOM_ISLAND_SHORE | BEACH | EXTREME_HILLS_EDGE) || !(0..256).contains(&v)
}

fn keep_area(p: &mut Layer, rule: &KeepRule, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
    let r = KEEP_R;
    let (pw, ph) = (sx + 2 * r, sz + 2 * r);
    let parent = p.get_area(x.wrapping_sub(r), z.wrapping_sub(r), pw, ph);
    // summed areas of the land cells and of the family cells: (pw + 1) x (ph + 1)
    let sw = (pw + 1) as usize;
    let mut land = vec![0i32; sw * (ph + 1) as usize];
    let mut fam = vec![0i32; sw * (ph + 1) as usize];
    for j in 0..ph as usize {
        let (mut l, mut f) = (0, 0);
        for i in 0..pw as usize {
            let v = parent[i + j * pw as usize];
            let is_fam = rule.family.contains(&v);
            l += i32::from(!keep_neutral(v) || is_fam);
            f += i32::from(is_fam);
            land[(i + 1) + (j + 1) * sw] = land[(i + 1) + j * sw] + l;
            fam[(i + 1) + (j + 1) * sw] = fam[(i + 1) + j * sw] + f;
        }
    }
    let boxsum = |t: &[i32], i: i32, j: i32| {
        let (a, b, c, d) = (i as usize, j as usize, (i + 2 * r + 1) as usize, (j + 2 * r + 1) as usize);
        t[c + d * sw] - t[a + d * sw] - t[c + b * sw] + t[a + b * sw]
    };
    let mut out = vec![0i32; (sx * sz) as usize];
    for j in 0..sz {
        for i in 0..sx {
            let v = parent[(i + r + (j + r) * pw) as usize];
            let mut o = v;
            let is_fam = rule.family.contains(&v);
            if is_fam || !keep_neutral(v) {
                let (l, f) = (boxsum(&land, i, j), boxsum(&fam, i, j));
                if is_fam && f * 100 < l * KEEP_LOW {
                    // the nearest other land cell, ring by ring (rows top to bottom, left to right)
                    'rings: for d in 1..=r {
                        for dj in -d..=d {
                            for di in -d..=d {
                                if di.abs().max(dj.abs()) != d {
                                    continue;
                                }
                                let q = parent[(i + r + di + (j + r + dj) * pw) as usize];
                                if !keep_neutral(q) && !rule.family.contains(&q) {
                                    o = q;
                                    break 'rings;
                                }
                            }
                        }
                    }
                } else if !is_fam && f * 100 > l * KEEP_HIGH {
                    // the commonest family member of the window (the lowest id on a tie)
                    let mut best = (0, rule.biome);
                    for &m in &rule.family {
                        let mut n = 0;
                        for dj in 0..=2 * r {
                            for di in 0..=2 * r {
                                n += i32::from(parent[(i + di + (j + dj) * pw) as usize] == m);
                            }
                        }
                        if n > best.0 || (n == best.0 && m < best.1) {
                            best = (n, m);
                        }
                    }
                    o = best.1;
                }
            }
            out[(i + j * sx) as usize] = o;
        }
    }
    out
}

/// The first cell of coarse cell `c` (cells `t` wide): widths alternate (2.5 is 2, 3, 2, 3 ...), the origin is a cell start for every `t`.
fn coarse_start(c: i32, t: f64) -> i32 {
    (c as f64 * t).ceil() as i32
}

/// The coarse cell (of width `t` cells) that cell `v` lies in.
fn coarse_cell(v: i32, t: f64) -> i32 {
    let mut c = (v as f64 / t).floor() as i32;
    while coarse_start(c + 1, t) <= v {
        c += 1;
    }
    while coarse_start(c, t) > v {
        c -= 1;
    }
    c
}

/// A cell the size layers may turn into another biome: not ocean and not the mushroom island.
fn is_land(v: i32) -> bool {
    v != OCEAN && v != MUSHROOM_ISLAND
}

/// A sub-biome rule ready to draw (WG-F1, see `mc_worldgen_config::SubBiomeRule`).
struct SubRule {
    parent: i32,
    biome: i32,
    chance: Chance,
}

impl Layer {
    fn new(seed: i64, kind: Kind) -> Self {
        let mut s = seed;
        for _ in 0..3 {
            s = step(s).wrapping_add(seed);
        }
        Self { rng: Rng { seed: s, local_world_seed: 0, chunk_seed: 0 }, kind }
    }

    fn boxed(seed: i64, kind: Kind) -> Box<Layer> {
        Box::new(Self::new(seed, kind))
    }

    /// `Layer.init(seed, type)`: `(generation layer, voronoi layer)` (the original returns the generation layer a
    /// second time as the third element).
    pub fn init(seed: i64, generator_type: WorldGeneratorType) -> (Layer, Layer) {
        Self::init_config(seed, &LayerConfig::vanilla(generator_type))
    }

    /// [`Layer::init`] with the stack's numbers from a config (`LayerConfig::vanilla(type)` is the original).
    pub fn init_config(seed: i64, cfg: &LayerConfig) -> (Layer, Layer) {
        // The original shares objects (the AddMushroomIsland layer feeds both branches, the voronoi layer wraps the
        // returned mixer). Once seeded a layer is a pure function of its arguments: `chunkSeed` is reset by
        // `setChunkSeed` before every use and re-seeding with the same world seed is idempotent. So separate
        // identical instances give identical results.
        let mut mixer = Self::forced(Self::mixer(cfg), cfg);
        let mut voronoi = Layer::new(10, Kind::VoronoiZoom(Box::new(Self::forced(Self::mixer(cfg), cfg))));
        // (STUDIO-REGION-BIOME) a Beta region's own biomes at block resolution
        if let Some(set) = RegionSet::new(cfg).filter(RegionSet::has_beta) {
            voronoi = Layer::new(12, Kind::BetaBlock(Box::new(voronoi), Box::new(set)));
        }
        mixer.set_local_world_seed(seed);
        voronoi.set_local_world_seed(seed);
        (mixer, voronoi)
    }

    /// The test bed's forced disc on top of a stack (WG-F3); the stack itself for every config without one.
    fn forced(stack: Layer, cfg: &LayerConfig) -> Layer {
        match cfg.test_bed {
            Some(f) if f.radius > 0 => Layer::new(11, Kind::Force(Box::new(stack), f)),
            _ => stack,
        }
    }

    /// The unseeded `OceanRiverMixerLayer` stack built by `Layer.init`.
    fn mixer(cfg: &LayerConfig) -> Layer {
        let islands = || -> Box<Layer> {
            let l = Self::boxed(1, Kind::Island(Chance::new(cfg.island_chance)));
            let l = Self::boxed(2000, Kind::FuzzyZoom(l));
            let l = Self::boxed(1, Kind::AddIsland(l));
            let l = Self::boxed(2001, Kind::NormalZoom(l));
            let l = Self::boxed(2, Kind::AddIsland(l));
            let l = Self::boxed(2, Kind::AddSnowyBiomes(l, Chance::new(cfg.snowy_chance)));
            let l = Self::boxed(2002, Kind::NormalZoom(l));
            let l = Self::boxed(3, Kind::AddIsland(l));
            let l = Self::boxed(2003, Kind::NormalZoom(l));
            let l = Self::boxed(4, Kind::AddIsland(l));
            Self::boxed(5, Kind::AddMushroomIsland(l, Chance::new(cfg.mushroom_chance)))
        };
        let zoom_count = cfg.zoom_count;

        let mut river = zoom(1000, islands(), 0);
        river = Self::boxed(100, Kind::RiverInit(river));
        river = zoom(1000, river, zoom_count + cfg.river_zoom_extra);
        river = Self::boxed(1, Kind::River(river));
        let river = Self::boxed(1000, Kind::Smooth(river));

        let mut biomes = zoom(1000, islands(), 0);
        let table = BiomeTable {
            table: PickTable::new(&cfg.group_table(false)),
            cold_table: PickTable::new(&cfg.group_table(true)),
            cold_keep: cfg.cold_keep,
            cold_kept: cfg.cold_kept(),
            cold_fallback: cfg.cold_fallback,
        };
        biomes = Self::boxed(200, Kind::BiomeInit(biomes, table));
        // (WG-F1) the rare variants, on the grid of BiomeInit (where the mushroom islands of the island layers would be)
        for (i, v) in cfg.rare_variants.iter().enumerate() {
            let rule = VariantRule { biome: v.biome, chance: Chance::new(v.odds), parents: v.parents.clone(), neighbours: v.neighbours.clone(), radius: v.min_size.max(0) };
            biomes = Self::boxed(9000 + i as i64, Kind::RareVariant(biomes, rule));
        }
        // (WG-BS) the per-biome sizes: growing ones on the BiomeInit grid, shrinking ones after the zoom that makes their cells fine enough.
        // Without `biome_sizes` this loop is `zoom(1000, biomes, biome_zooms)`.
        let (grow, mut shrink) = Self::size_rules(cfg);
        for (k, rule) in grow.into_iter().enumerate() {
            biomes = Self::boxed(9700 + k as i64, Kind::BiomeSize(biomes, rule));
        }
        let mut level = 0;
        loop {
            let (now, later): (Vec<_>, Vec<_>) = shrink.into_iter().partition(|(m, _)| *m <= level);
            shrink = later;
            for (k, (_, rule)) in now.into_iter().enumerate() {
                biomes = Self::boxed(9800 + level as i64 * 100 + k as i64, Kind::BiomeSize(biomes, rule));
            }
            if level >= cfg.biome_zooms {
                break;
            }
            biomes = Self::boxed(1000 + level as i64, Kind::NormalZoom(biomes));
            level += 1;
        }
        let mut hills = Self::boxed(1000, Kind::RegionHills(biomes, Chance::new(cfg.hills_chance)));
        // (WG-F1) the custom sub-biomes, right after the vanilla hills
        for (i, r) in cfg.sub_biomes.iter().enumerate() {
            let rule = SubRule { parent: r.parent, biome: r.biome, chance: Chance::new(r.odds) };
            hills = Self::boxed(9500 + i as i64, Kind::SubBiome(hills, rule));
        }
        let shores: Vec<(i32, i32)> = cfg.rare_variants.iter().filter_map(|v| v.shore.map(|sh| (v.biome, sh))).collect();
        for i in 0..zoom_count {
            hills = Self::boxed(1000 + i as i64, Kind::NormalZoom(hills));
            if i == 0 {
                hills = Self::boxed(3, Kind::AddIsland(hills));
            }
            if i == 1 {
                hills = Self::boxed(1000, Kind::Shore(hills, shores.clone()));
            }
            if i == 1 {
                hills = Self::boxed(1000, Kind::HumidLakes(hills));
            }
        }
        // (WG-REGION) the shore variants: cliff coasts instead of the beach strip, after the last zoom and before the smoothing
        if !cfg.shore_variants.is_empty() {
            hills = Self::boxed(9400, Kind::ShoreVar(hills, Self::shore_rules(cfg)));
        }
        let mut smooth = Self::boxed(1000, Kind::Smooth(hills));
        // (WORLDGEN-FIX-B) a grown biome (size above 1) stays whole through the zooms, the shore and the smoothing: the speckle they leave of it is
        // taken away and the holes in it are filled
        for (k, rule) in Self::keep_rules(cfg).into_iter().enumerate() {
            smooth = Self::boxed(9900 + k as i64, Kind::SizeKeep(smooth, rule));
        }
        // (WG-REGION) the regions replace the biomes inside their footprints, right before the mixer (so the river layer sees them)
        if let Some(set) = RegionSet::new(cfg) {
            smooth = Self::boxed(9300, Kind::Region(smooth, Box::new(set)));
        }
        // an ocean-parent variant (an island in the open sea) exists only on the biome branch: the river branch sees ocean there and would overwrite it
        let mut keep: Vec<i32> = cfg
            .rare_variants
            .iter()
            .filter(|v| v.parents.contains(&OCEAN))
            .flat_map(|v| std::iter::once(v.biome).chain(v.shore))
            .collect();
        // (WG-REGION) a biome whose rivers are `avoid` keeps the river layer out
        keep.extend(cfg.biome_rivers.iter().filter(|e| e.rivers == mc_worldgen_config::RiverMode::Avoid).map(|e| e.biome));
        Layer::new(100, Kind::OceanRiverMixer(smooth, river, keep))
    }

    /// The shore variants of a config ready to apply.
    fn shore_rules(cfg: &LayerConfig) -> Vec<ShoreRule> {
        cfg.shore_variants
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let mut eligible = Box::new([false; 256]);
                for id in v.replaced().into_iter().chain(v.parents.iter().copied()) {
                    if (0..256).contains(&id) {
                        eligible[id as usize] = true;
                    }
                }
                let mut behind_needed = Box::new([false; 256]);
                let mut parents = Box::new([false; 256]);
                if v.only_behind {
                    for id in v.replaced() {
                        if (0..256).contains(&id) && !v.parents.contains(&id) {
                            behind_needed[id as usize] = true;
                        }
                    }
                    for &id in &v.parents {
                        if (0..256).contains(&id) {
                            parents[id as usize] = true;
                        }
                    }
                }
                let mut members = Box::new([false; 256]);
                members[24] = true;
                if !v.deep_only {
                    members[OCEAN as usize] = true;
                }
                ShoreRule {
                    biome: v.biome,
                    eligible,
                    behind_needed,
                    parents,
                    members,
                    scale: v.segment.scale.max(64.0) as f64,
                    threshold: v.segment.threshold as f64,
                    taper: v.segment.taper as f64,
                    wmin: v.width[0] as f64,
                    wmax: v.width[1].max(v.width[0]) as f64,
                    salt: 0x5405_0000 + i as u64,
                }
            })
            .collect()
    }

    /// The private layer stack of a region with a `stack` interior: every cell land, the weighted pick, `zooms` enlargements, then the hill rules.
    pub(crate) fn region_stack(table: &[mc_worldgen_config::WeightedBiome], zooms: i32, hills: &[mc_worldgen_config::SubBiomeRule]) -> Layer {
        let pairs: Vec<(i32, f64)> = table.iter().map(|w| (w.biome, w.weight)).collect();
        let bt = BiomeTable { table: PickTable::new(&pairs), cold_table: PickTable::new(&pairs), cold_keep: -1, cold_kept: Vec::new(), cold_fallback: -1 };
        let mut l = Self::boxed(1, Kind::Fill(1));
        l = Self::boxed(200, Kind::BiomeInit(l, bt));
        l = zoom(1000, l, zooms);
        for (i, r) in hills.iter().enumerate() {
            let rule = SubRule { parent: r.parent, biome: r.biome, chance: Chance::new(r.odds) };
            l = Self::boxed(9500 + i as i64, Kind::SubBiome(l, rule));
        }
        *l
    }

    /// The per-biome size rules of a config, sorted by biome id: those that grow, and those that shrink with the number of zooms after which they
    /// run (WG-BS). Both empty for a config without `biome_sizes`.
    fn size_rules(cfg: &LayerConfig) -> (Vec<SizeRule>, Vec<(i32, SizeRule)>) {
        use mc_worldgen_config::decimal::FIXED;
        let mut entries: Vec<(i32, f64)> = cfg
            .biome_sizes
            .iter()
            .map(|e| (e.biome, if e.size.is_finite() { e.size.clamp(mc_worldgen_config::BIOME_SIZE_MIN, mc_worldgen_config::BIOME_SIZE_MAX) } else { 1.0 }))
            .filter(|&(_, s)| (s - 1.0).abs() > 1e-9)
            .collect();
        entries.sort_by_key(|e| e.0);
        entries.dedup_by_key(|e| e.0);
        let temperate = cfg.group_table(false);
        let total: f64 = temperate.iter().map(|&(_, w)| w.max(0.0)).sum();
        let (mut grow, mut shrink) = (Vec::new(), Vec::new());
        for (biome, s) in entries {
            let table = PickTable::new(&temperate);
            let w: f64 = temperate.iter().filter(|e| e.0 == biome).map(|e| e.1.max(0.0)).sum();
            let share = if total > 0.0 { (w / total * FIXED as f64).round() as i32 } else { 0 };
            if s > 1.0 {
                grow.push(SizeRule { biome, t: s, grow: true, share, table });
            } else {
                let m = (mc_jvm::det_math::log2(1.0 / s).ceil().max(1.0) as i32).min(cfg.biome_zooms.max(0));
                let t = (s * (1u32 << m) as f64).max(1.0);
                if share == 0 {
                    continue; // not in the temperate pick (weight 0 or snowy only): nothing to cut
                }
                shrink.push((m, SizeRule { biome, t, grow: false, share, table }));
            }
        }
        (grow, shrink)
    }

    /// The keep rules of a config: one per biome with a size above 1 (see [`Layer::size_rules`]), sorted by biome id; none without `biome_sizes`.
    fn keep_rules(cfg: &LayerConfig) -> Vec<KeepRule> {
        #[cfg(test)]
        if KEEP_OFF.with(std::cell::Cell::get) {
            return Vec::new();
        }
        let mut grown: Vec<i32> = cfg
            .biome_sizes
            .iter()
            .filter(|e| e.size.is_finite() && e.size.clamp(mc_worldgen_config::BIOME_SIZE_MIN, mc_worldgen_config::BIOME_SIZE_MAX) > 1.0 + 1e-9)
            .map(|e| e.biome)
            .collect();
        grown.sort_unstable();
        grown.dedup();
        grown
            .into_iter()
            .map(|biome| {
                let mut family = vec![biome];
                match biome {
                    DESERT => family.push(DESERT_HILLS),
                    FOREST => family.push(FOREST_HILLS),
                    TAIGA => family.push(TAIGA_HILLS),
                    JUNGLE => family.push(JUNGLE_HILLS),
                    ICE_PLAINS => family.push(ICE_MOUNTAINS),
                    _ => {}
                }
                family.extend(cfg.sub_biomes.iter().filter(|r| r.parent == biome).map(|r| r.biome));
                family.dedup();
                KeepRule { biome, family }
            })
            .collect()
    }

    /// `setLocalWorldSeed`: parents first (the mixer seeds both inputs), then this layer.
    pub fn set_local_world_seed(&mut self, world_seed: i64) {
        self.rng.local_world_seed = world_seed;
        match &mut self.kind {
            Kind::Island(_) | Kind::Fill(_) => {}
            Kind::Region(p, set) | Kind::BetaBlock(p, set) => {
                p.set_local_world_seed(world_seed);
                set.set_seed(world_seed);
            }
            Kind::OceanRiverMixer(a, b, _) => {
                a.set_local_world_seed(world_seed);
                b.set_local_world_seed(world_seed);
            }
            Kind::FuzzyZoom(p)
            | Kind::AddIsland(p)
            | Kind::NormalZoom(p)
            | Kind::AddSnowyBiomes(p, _)
            | Kind::AddMushroomIsland(p, _)
            | Kind::RiverInit(p)
            | Kind::River(p)
            | Kind::Smooth(p)
            | Kind::BiomeInit(p, _)
            | Kind::RareVariant(p, _)
            | Kind::RegionHills(p, _)
            | Kind::BiomeSize(p, _)
            | Kind::SizeKeep(p, _)
            | Kind::SubBiome(p, _)
            | Kind::Shore(p, _)
            | Kind::HumidLakes(p)
            | Kind::VoronoiZoom(p)
            | Kind::ShoreVar(p, _)
            | Kind::Force(p, _) => p.set_local_world_seed(world_seed),
        }
        let mut s = world_seed;
        for _ in 0..3 {
            s = step(s).wrapping_add(self.rng.seed);
        }
        self.rng.local_world_seed = s;
    }
}

impl Rng {
    fn set_chunk_seed(&mut self, x: i64, z: i64) {
        let mut s = self.local_world_seed;
        s = step(s).wrapping_add(x);
        s = step(s).wrapping_add(z);
        s = step(s).wrapping_add(x);
        s = step(s).wrapping_add(z);
        self.chunk_seed = s;
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        let mut r = ((self.chunk_seed >> 24).wrapping_rem(bound as i64)) as i32;
        if r < 0 {
            r += bound;
        }
        self.chunk_seed = step(self.chunk_seed).wrapping_add(self.local_world_seed);
        r
    }

    /// A "1 in N" chance (`nextInt(N) == 0`, or the fixed-point draw of a fractional N).
    fn hit(&mut self, chance: Chance) -> bool {
        chance.hit(|b| self.next_int(b))
    }

    fn pick2(&mut self, a: i32, b: i32) -> i32 {
        if self.next_int(2) == 0 {
            a
        } else {
            b
        }
    }

    fn pick4(&mut self, a: i32, b: i32, c: i32, d: i32) -> i32 {
        match self.next_int(4) {
            0 => a,
            1 => b,
            2 => c,
            _ => d,
        }
    }

    /// `NormalZoomLayer.getModeOrRandom` (kept with its redundant and asymmetric branches).
    #[allow(clippy::if_same_then_else, clippy::ifs_same_cond)]
    fn mode_or_random(&mut self, i1: i32, i2: i32, i3: i32, i4: i32) -> i32 {
        if i2 == i3 && i3 == i4 {
            i2
        } else if i1 == i2 && i1 == i3 {
            i1
        } else if i1 == i2 && i1 == i4 {
            i1
        } else if i1 == i3 && i1 == i4 {
            i1
        } else if i1 == i2 && i3 != i4 {
            i1
        } else if i1 == i3 && i2 != i4 {
            i1
        } else if i1 == i4 && i2 != i3 {
            i1
        } else if i2 == i1 && i3 != i4 {
            i2
        } else if i2 == i3 && i1 != i4 {
            i2
        } else if i2 == i4 && i1 != i3 {
            i2
        } else if i3 == i1 && i2 != i4 {
            i3
        } else if i3 == i2 && i1 != i4 {
            i3
        } else if i3 == i4 && i1 != i2 {
            i3
        } else if i4 == i1 && i2 != i3 {
            i3
        } else if i4 == i2 && i1 != i3 {
            i3
        } else if i4 == i3 && i1 != i2 {
            i3
        } else {
            self.pick4(i1, i2, i3, i4)
        }
    }
}

impl Layer {
    /// `getArea(x, z, sizeX, sizeZ)`: `sizeX * sizeZ` ids, row-major by z.
    pub fn get_area(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
        let n = (sx * sz) as usize;
        let mut out = vec![0i32; n];
        let rng = &mut self.rng;
        match &mut self.kind {
            Kind::Island(chance) => {
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(x.wrapping_add(i) as i64, z.wrapping_add(j) as i64);
                        out[(i + j * sx) as usize] = if rng.hit(*chance) { 1 } else { 0 };
                    }
                }
                if x > -sx && x <= 0 && z > -sz && z <= 0 {
                    out[(-x + -z * sx) as usize] = 1;
                }
            }
            Kind::FuzzyZoom(p) => out = zoom_area(rng, p, x, z, sx, sz, true),
            Kind::NormalZoom(p) => out = zoom_area(rng, p, x, z, sx, sz, false),
            Kind::AddIsland(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let a = parent[(i + j * pw) as usize];
                        let b = parent[(i + 2 + j * pw) as usize];
                        let c = parent[(i + (j + 2) * pw) as usize];
                        let d = parent[(i + 2 + (j + 2) * pw) as usize];
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let o = &mut out[(i + j * sx) as usize];
                        if e != 0 || (a == 0 && b == 0 && c == 0 && d == 0) {
                            if e > 0 && (a == 0 || b == 0 || c == 0 || d == 0) {
                                if rng.next_int(5) == 0 {
                                    *o = if e == ICE_PLAINS { FROZEN_OCEAN } else { 0 };
                                } else {
                                    *o = e;
                                }
                            } else {
                                *o = e;
                            }
                        } else {
                            let mut bound = 1;
                            let mut pick = 1;
                            for v in [a, b, c, d] {
                                if v != 0 {
                                    let r = rng.next_int(bound);
                                    bound += 1;
                                    if r == 0 {
                                        pick = v;
                                    }
                                }
                            }
                            *o = if rng.next_int(3) == 0 {
                                pick
                            } else if pick == ICE_PLAINS {
                                FROZEN_OCEAN
                            } else {
                                0
                            };
                        }
                    }
                }
            }
            Kind::AddSnowyBiomes(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        out[(i + j * sx) as usize] = if e == 0 {
                            0
                        } else if rng.hit(*chance) {
                            ICE_PLAINS
                        } else {
                            1
                        };
                    }
                }
            }
            Kind::AddMushroomIsland(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let a = parent[(i + j * pw) as usize];
                        let b = parent[(i + 2 + j * pw) as usize];
                        let c = parent[(i + (j + 2) * pw) as usize];
                        let d = parent[(i + 2 + (j + 2) * pw) as usize];
                        let e = parent[(i + 1 + (j + 1) * pw) as usize];
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        // && short-circuits: next_int(100) only runs when all five are ocean.
                        out[(i + j * sx) as usize] =
                            if e == 0 && a == 0 && b == 0 && c == 0 && d == 0 && rng.hit(*chance) {
                                MUSHROOM_ISLAND
                            } else {
                                e
                            };
                    }
                }
            }
            Kind::RiverInit(p) => {
                let parent = p.get_area(x, z, sx, sz);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let k = (i + j * sx) as usize;
                        out[k] = if parent[k] > 0 { rng.next_int(2) + 2 } else { 0 };
                    }
                }
            }
            Kind::River(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        out[(i + j * sx) as usize] =
                            if c != 0 && w != 0 && e != 0 && n != 0 && s != 0 && c == w && c == n && c == e && c == s {
                                -1
                            } else {
                                RIVER
                            };
                    }
                }
            }
            Kind::Smooth(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        let mut c = parent[(i + 1 + (j + 1) * pw) as usize];
                        if w == e && n == s {
                            rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                            c = if rng.next_int(2) == 0 { w } else { n };
                        } else {
                            if w == e {
                                c = w;
                            }
                            if n == s {
                                c = n;
                            }
                        }
                        out[(i + j * sx) as usize] = c;
                    }
                }
            }
            Kind::BiomeInit(p, bt) => {
                let parent = p.get_area(x, z, sx, sz);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let k = (i + j * sx) as usize;
                        let v = parent[k];
                        out[k] = if v == 0 {
                            0
                        } else if v == MUSHROOM_ISLAND {
                            v
                        } else if v == 1 {
                            bt.table.pick(|b| rng.next_int(b))
                        } else {
                            let b = bt.cold_table.pick(|b| rng.next_int(b));
                            if b == bt.cold_keep || bt.cold_kept.contains(&b) {
                                b
                            } else {
                                bt.cold_fallback
                            }
                        };
                    }
                }
            }
            Kind::RareVariant(p, rule) => {
                let r = rule.radius;
                let pw = sx + 2 * r;
                let parent = p.get_area(x.wrapping_sub(r), z.wrapping_sub(r), pw, sz + 2 * r);
                for j in 0..sz {
                    for i in 0..sx {
                        let c = parent[(i + r + (j + r) * pw) as usize];
                        let mut v = c;
                        if rule.parents.contains(&c) {
                            rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                            let roomy = (0..=2 * r).all(|dj| (0..=2 * r).all(|di| {
                                let n = parent[(i + di + (j + dj) * pw) as usize];
                                n == c || rule.neighbours.contains(&n)
                            }));
                            if roomy && rng.hit(rule.chance) {
                                v = rule.biome;
                            }
                        }
                        out[(i + j * sx) as usize] = v;
                    }
                }
            }
            Kind::BiomeSize(p, rule) => out = size_area(rng, p, rule, x, z, sx, sz),
            Kind::SizeKeep(p, rule) => out = keep_area(p, rule, x, z, sx, sz),
            Kind::SubBiome(p, rule) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        let mut v = c;
                        if c == rule.parent {
                            rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                            if rng.hit(rule.chance) {
                                let n = parent[(i + 1 + j * pw) as usize];
                                let e = parent[(i + 2 + (j + 1) * pw) as usize];
                                let w = parent[(i + (j + 1) * pw) as usize];
                                let so = parent[(i + 1 + (j + 2) * pw) as usize];
                                if n == c && e == c && w == c && so == c {
                                    v = rule.biome;
                                }
                            }
                        }
                        out[(i + j * sx) as usize] = v;
                    }
                }
            }
            Kind::RegionHills(p, chance) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        let o = &mut out[(i + j * sx) as usize];
                        if rng.hit(*chance) {
                            let hill = match c {
                                DESERT => DESERT_HILLS,
                                FOREST => FOREST_HILLS,
                                TAIGA => TAIGA_HILLS,
                                PLAINS => FOREST,
                                ICE_PLAINS => ICE_MOUNTAINS,
                                JUNGLE => JUNGLE_HILLS,
                                other => other,
                            };
                            if hill == c {
                                *o = c;
                            } else {
                                let n = parent[(i + 1 + j * pw) as usize];
                                let e = parent[(i + 2 + (j + 1) * pw) as usize];
                                let w = parent[(i + (j + 1) * pw) as usize];
                                let s = parent[(i + 1 + (j + 2) * pw) as usize];
                                *o = if n == c && e == c && w == c && s == c { hill } else { c };
                            }
                        } else {
                            *o = c;
                        }
                    }
                }
            }
            Kind::Shore(p, shores) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        let n = parent[(i + 1 + j * pw) as usize];
                        let e = parent[(i + 2 + (j + 1) * pw) as usize];
                        let w = parent[(i + (j + 1) * pw) as usize];
                        let s = parent[(i + 1 + (j + 2) * pw) as usize];
                        out[(i + j * sx) as usize] = if c == MUSHROOM_ISLAND {
                            if n != OCEAN && e != OCEAN && w != OCEAN && s != OCEAN {
                                c
                            } else {
                                MUSHROOM_ISLAND_SHORE
                            }
                        } else if let Some(&(_, shore)) = shores.iter().find(|(v, _)| *v == c) {
                            // (WG-F1) a custom variant with a shore biome of its own
                            if n != OCEAN && e != OCEAN && w != OCEAN && s != OCEAN {
                                c
                            } else {
                                shore
                            }
                        } else if c != OCEAN && c != RIVER && c != SWAMPLAND && c != EXTREME_HILLS {
                            if n != OCEAN && e != OCEAN && w != OCEAN && s != OCEAN {
                                c
                            } else {
                                BEACH
                            }
                        } else if c == EXTREME_HILLS {
                            if n == EXTREME_HILLS && e == EXTREME_HILLS && w == EXTREME_HILLS && s == EXTREME_HILLS {
                                c
                            } else {
                                EXTREME_HILLS_EDGE
                            }
                        } else {
                            c
                        };
                    }
                }
            }
            Kind::HumidLakes(p) => {
                let pw = sx + 2;
                let parent = p.get_area(x.wrapping_sub(1), z.wrapping_sub(1), sx + 2, sz + 2);
                for j in 0..sz {
                    for i in 0..sx {
                        rng.set_chunk_seed(i.wrapping_add(x) as i64, j.wrapping_add(z) as i64);
                        let c = parent[(i + 1 + (j + 1) * pw) as usize];
                        // Short-circuit order as in the original condition.
                        let keep_swamp = c != SWAMPLAND || rng.next_int(6) != 0;
                        let keep = keep_swamp && ((c != JUNGLE && c != JUNGLE_HILLS) || rng.next_int(8) != 0);
                        out[(i + j * sx) as usize] = if keep { c } else { RIVER };
                    }
                }
            }
            Kind::OceanRiverMixer(biomes, rivers, keep) => {
                let b = biomes.get_area(x, z, sx, sz);
                let r = rivers.get_area(x, z, sx, sz);
                for k in 0..n {
                    // (WG-REGION) the region layer flags the cells of a region that keeps rivers out; vanilla ids never carry the flag
                    let no_river = b[k] & NO_RIVER != 0;
                    let bk = b[k] & !NO_RIVER;
                    out[k] = if bk == OCEAN || no_river || (!keep.is_empty() && keep.contains(&bk)) {
                        bk
                    } else if r[k] >= 0 {
                        if bk == ICE_PLAINS {
                            FROZEN_RIVER
                        } else if bk != MUSHROOM_ISLAND && bk != MUSHROOM_ISLAND_SHORE {
                            r[k]
                        } else {
                            MUSHROOM_ISLAND_SHORE
                        }
                    } else {
                        bk
                    };
                }
            }
            Kind::Fill(v) => out.fill(*v),
            Kind::Region(p, set) => {
                out = p.get_area(x, z, sx, sz);
                set.apply(x, z, sx, sz, &mut out);
            }
            Kind::BetaBlock(p, set) => {
                out = p.get_area(x, z, sx, sz);
                set.apply_beta_blocks(x, z, sx, sz, &mut out);
            }
            Kind::ShoreVar(p, rules) => {
                let m = rules.iter().map(|r| (r.wmax / 4.0).ceil() as i32 + 2).max().unwrap_or(2);
                let (w, h) = (sx + 2 * m, sz + 2 * m);
                let parent = p.get_area(x.wrapping_sub(m), z.wrapping_sub(m), w, h);
                for j in 0..sz {
                    for i in 0..sx {
                        out[(i + j * sx) as usize] = parent[(i + m + (j + m) * w) as usize];
                    }
                }
                let world = rng.local_world_seed as u64;
                for r in rules.iter() {
                    let cap_cells = (r.wmax / 4.0).ceil() as i32 + 1;
                    let dist = crate::overworld::interior::distance_to_set(&parent, w, h, cap_cells, &r.members);
                    for j in 0..sz {
                        for i in 0..sx {
                            let k = (i + j * sx) as usize;
                            let pk = (i + m + (j + m) * w) as usize;
                            let id = parent[pk];
                            // (a cell an earlier variant took is left alone)
                            if out[k] != id || !(0..256).contains(&id) || !r.eligible[id as usize] {
                                continue;
                            }
                            let d = dist[pk] as f64;
                            if d <= 0.0 {
                                continue;
                            }
                            if r.behind_needed[id as usize] {
                                let mut behind = false;
                                for dj in -5..=5i32 {
                                    for di in -5..=5i32 {
                                        let q = parent[((i + m + di) + (j + m + dj) * w) as usize];
                                        behind |= (0..256).contains(&q) && r.parents[q as usize];
                                    }
                                }
                                if !behind {
                                    continue;
                                }
                            }
                            let (bx, bz) = (x.wrapping_add(i) as f64 * 4.0, z.wrapping_add(j) as f64 * 4.0);
                            let n = 0.5 + 0.5 * value_noise(world ^ r.salt, bx / r.scale, bz / r.scale);
                            let t = if r.taper > 0.0 {
                                let t = ((n - r.threshold) / r.taper).clamp(0.0, 1.0);
                                t * t * (3.0 - 2.0 * t)
                            } else {
                                f64::from(n > r.threshold)
                            };
                            if t <= 0.0 {
                                continue;
                            }
                            let wn = 0.5 + 0.5 * value_noise(world ^ r.salt ^ 0x77, bx / (r.scale * 0.5), bz / (r.scale * 0.5));
                            if d <= (r.wmin + (r.wmax - r.wmin) * wn) * t {
                                out[k] = r.biome;
                            }
                        }
                    }
                }
            }
            Kind::VoronoiZoom(p) => {
                out = voronoi_area(rng, p, x, z, sx, sz);
            }
            Kind::Force(p, f) => {
                out = p.get_area(x, z, sx, sz);
                for j in 0..sz {
                    for i in 0..sx {
                        if f.forces_cell(x.wrapping_add(i), z.wrapping_add(j)) {
                            out[(i + j * sx) as usize] = f.biome;
                        }
                    }
                }
            }
        }
        out
    }
}

/// `Kind::BiomeSize` (WG-BS), see [`SizeRule`].
fn size_area(rng: &mut Rng, p: &mut Layer, rule: &SizeRule, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
    let t = rule.t;
    let b = rule.biome;
    let mut out = vec![0i32; (sx * sz) as usize];
    // the parent window: a border of one cell for neighbours, and (growing) back to the representative of the first coarse cell
    let by_rep = rule.grow && rule.share == 0;
    let (bx, bz) = if by_rep { (coarse_start(coarse_cell(x, t), t) - 1, coarse_start(coarse_cell(z, t), t) - 1) } else { (x - 1, z - 1) };
    let (pw, ph) = (x + sx + 1 - bx, z + sz + 1 - bz);
    let parent = p.get_area(bx, bz, pw, ph);
    let at = |ax: i32, az: i32| parent[((ax - bx) + (az - bz) * pw) as usize];
    for j in 0..sz {
        for i in 0..sx {
            let (xx, zz) = (x + i, z + j);
            let own = at(xx, zz);
            let (cx, cz) = (coarse_cell(xx, t), coarse_cell(zz, t));
            let snowy = b != ICE_PLAINS && (-1..=1).any(|dz| (-1..=1).any(|dx| at(xx + dx, zz + dz) == ICE_PLAINS));
            out[(i + j * sx) as usize] = if snowy || (!is_land(own) && own != b) {
                own
            } else if by_rep {
                let rep = at(coarse_start(cx, t), coarse_start(cz, t));
                if rep == b && own != b {
                    if is_land(own) {
                        b
                    } else {
                        own
                    }
                } else if own == b && rep != b {
                    // a cell of the biome whose coarse cell is not: one of the land neighbours takes it
                    let cand: Vec<i32> = [rep, at(xx - 1, zz), at(xx + 1, zz), at(xx, zz - 1), at(xx, zz + 1)].into_iter().filter(|&v| v != b && is_land(v)).collect();
                    if cand.is_empty() {
                        b
                    } else {
                        rng.set_chunk_seed(xx as i64, zz as i64);
                        cand[rng.next_int(cand.len() as i32) as usize]
                    }
                } else {
                    own
                }
            } else {
                // the coarse cell decides, for every cell in it alike (growing or shrinking)
                rng.set_chunk_seed(cx as i64, cz as i64);
                if rng.next_int(mc_worldgen_config::decimal::FIXED) < rule.share {
                    b
                } else if own != b {
                    own
                } else {
                    let mut v = b;
                    if rule.table.bound() > 0 {
                        for _ in 0..8 {
                            let c = rule.table.pick(|n| rng.next_int(n));
                            if c != b && is_land(c) {
                                v = c;
                                break;
                            }
                        }
                    }
                    v
                }
            };
        }
    }
    out
}

/// `NormalZoomLayer` / `FuzzyZoomLayer` (fuzzy picks a random corner instead of the mode).
fn zoom_area(r: &mut Rng, p: &mut Layer, x: i32, z: i32, sx: i32, sz: i32, fuzzy: bool) -> Vec<i32> {
    let px = x >> 1;
    let pz = z >> 1;
    let pw = (sx >> 1) + 3;
    let ph = (sz >> 1) + 3;
    let parent = p.get_area(px, pz, pw, ph);
    let w2 = pw << 1;
    let mut big = vec![0i32; (pw * 2 * ph * 2) as usize];
    for j in 0..ph - 1 {
        let mut idx = ((j << 1) * w2) as usize;
        let mut a = parent[(j * pw) as usize];
        let mut b = parent[((j + 1) * pw) as usize];
        for i in 0..pw - 1 {
            r.set_chunk_seed((i.wrapping_add(px) << 1) as i64, (j.wrapping_add(pz) << 1) as i64);
            let c = parent[(i + 1 + j * pw) as usize];
            let d = parent[(i + 1 + (j + 1) * pw) as usize];
            big[idx] = a;
            big[idx + w2 as usize] = r.pick2(a, b);
            idx += 1;
            big[idx] = r.pick2(a, c);
            big[idx + w2 as usize] = if fuzzy { r.pick4(a, c, b, d) } else { r.mode_or_random(a, c, b, d) };
            idx += 1;
            a = c;
            b = d;
        }
    }
    let mut out = vec![0i32; (sx * sz) as usize];
    for j in 0..sz {
        let src = ((j + (z & 1)) * w2 + (x & 1)) as usize;
        out[(j * sx) as usize..(j * sx + sx) as usize].copy_from_slice(&big[src..src + sx as usize]);
    }
    out
}

/// `VoronoiZoomLayer.getArea` (int/double mixing kept exactly).
#[allow(clippy::explicit_counter_loop)] // mirrors the original `var40++` indexing
fn voronoi_area(r: &mut Rng, p: &mut Layer, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
    let x0 = x.wrapping_sub(2);
    let z0 = z.wrapping_sub(2);
    let bits = 2;
    let cell = 1 << bits; // 4
    let px = x0 >> bits;
    let pz = z0 >> bits;
    let pw = (sx >> bits) + 3;
    let ph = (sz >> bits) + 3;
    let parent = p.get_area(px, pz, pw, ph);
    let bw = pw << bits;
    let bh = ph << bits;
    let mut big = vec![0i32; (bw * bh) as usize];
    let jitter = |l: &mut Rng| (l.next_int(1024) as f64 / 1024.0 - 0.5) * (cell as f64 * 0.9);
    for j in 0..ph - 1 {
        let mut v00 = parent[(j * pw) as usize];
        let mut v01 = parent[((j + 1) * pw) as usize];
        for i in 0..pw - 1 {
            r.set_chunk_seed((i.wrapping_add(px) << bits) as i64, (j.wrapping_add(pz) << bits) as i64);
            let ax = jitter(r);
            let az = jitter(r);
            r.set_chunk_seed((i.wrapping_add(px).wrapping_add(1) << bits) as i64, (j.wrapping_add(pz) << bits) as i64);
            let bx = jitter(r) + cell as f64;
            let bz = jitter(r);
            r.set_chunk_seed((i.wrapping_add(px) << bits) as i64, (j.wrapping_add(pz).wrapping_add(1) << bits) as i64);
            let cx = jitter(r);
            let cz = jitter(r) + cell as f64;
            r.set_chunk_seed(
                (i.wrapping_add(px).wrapping_add(1) << bits) as i64,
                (j.wrapping_add(pz).wrapping_add(1) << bits) as i64,
            );
            let dx = jitter(r) + cell as f64;
            let dz = jitter(r) + cell as f64;
            let v10 = parent[(i + 1 + j * pw) as usize];
            let v11 = parent[(i + 1 + (j + 1) * pw) as usize];
            for zz in 0..cell {
                let mut idx = (((j << bits) + zz) * bw + (i << bits)) as usize;
                for xx in 0..cell {
                    let (fz, fx) = (zz as f64, xx as f64);
                    let da = (fz - az) * (fz - az) + (fx - ax) * (fx - ax);
                    let db = (fz - bz) * (fz - bz) + (fx - bx) * (fx - bx);
                    let dc = (fz - cz) * (fz - cz) + (fx - cx) * (fx - cx);
                    let dd = (fz - dz) * (fz - dz) + (fx - dx) * (fx - dx);
                    big[idx] = if da < db && da < dc && da < dd {
                        v00
                    } else if db < da && db < dc && db < dd {
                        v10
                    } else if dc < da && dc < db && dc < dd {
                        v01
                    } else {
                        v11
                    };
                    idx += 1;
                }
            }
            v00 = v10;
            v01 = v11;
        }
    }
    let mut out = vec![0i32; (sx * sz) as usize];
    for j in 0..sz {
        let src = ((j + (z0 & (cell - 1))) * bw + (x0 & (cell - 1))) as usize;
        out[(j * sx) as usize..(j * sx + sx) as usize].copy_from_slice(&big[src..src + sx as usize]);
    }
    out
}

#[cfg(test)]
mod f1_tests;
#[cfg(test)]
mod size_tests;

/// `NormalZoomLayer.zoom(seed, layer, magnification)`.
fn zoom(seed: i64, mut layer: Box<Layer>, times: i32) -> Box<Layer> {
    for i in 0..times {
        layer = Layer::boxed(seed + i as i64, Kind::NormalZoom(layer));
    }
    layer
}
