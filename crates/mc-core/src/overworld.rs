//! `net.minecraft.world.gen.chunk.OverworldChunkGenerator` (raw chunk generation) and the cave/ravine carvers,
//! bug-for-bug.
//!
//! Block arrays are 32768 bytes indexed `x << 11 | z << 7 | y`, as in the original. Structure features add nothing
//! to the block array during `getChunk` (they only record structure starts), so the raw blocks are terrain,
//! surface, caves and ravines. Population (`populateChunk`) is a separate, later slice.
//!
//! Float/double promotion follows the Java expressions exactly: `f32` where Java computes in `float`,
//! widening to `f64` at the same point Java does.
//!
//! Extending (mod system, planned, item 3): a mod replaces or wraps the terrain of a dimension through the
//! `core:worldgen.<dim>` slot. `generate` is a pure function of the seed, the generator type and the chunk position,
//! which is what lets the perf layer run it ahead (`perf/terrain.rs`); a replacement that is pure too keeps that. It
//! also has to say what it leaves in the generator `Random`, because population reads that state. Structure scans and
//! population stay on the tick thread in vanilla order.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

// `!(x < a)` is kept as written: unlike `x >= a` it is true for NaN, as in the original.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::biome::block;
use crate::biome_layer::WorldGeneratorType;
use crate::biome_source::BiomeSource;
use crate::gen_config::{CarverConfig, CaveConfig, GenConfig, RavineConfig};
use crate::math_helper::{cos, floor_d, sin, sqrt_f};
use crate::noise::PerlinNoise;
use mc_jvm::JavaRandom;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;
/// `(float) (Math.PI / 2)`.
const HALF_PI_F: f32 = (std::f64::consts::PI / 2.0) as f32;

pub const CHUNK_BLOCKS: usize = 32768;

/// The vanilla column height of a raw chunk (blocks): 17 density rows of 8.
pub const VANILLA_COLUMN: usize = 128;

/// An upper bound of what one `ImprovedNoise` sample can reach in absolute value, for the tall-terrain early-out (WG-D7). A sample is a
/// weighted mean of `g . d` over the eight cell corners (`g` a gradient with two non-zero components of +-1, `d` the offset to the corner),
/// so it is at most 2 whatever the offsets are. The largest value the port's noise can take (vanilla's stale-`dy` corner cache included) is
/// 1.535, found by searching all offsets (`1 + sum w * max(|dx - cx|, |dz - cz|)` at `dy = 1` with the corners cached at `dy = 0`); the
/// samples of `noise_bound_holds` reach 1.499. 1.6 keeps a margin.
const NOISE_BOUND: f64 = 1.6;

/// `ChunkProviderGenerate`'s reference grid height: the shape of a column (`sy / 16`, `sy / 2`) is that of 17 rows whatever the
/// height of the grid is, so the lower part of a tall column is the vanilla one.
const REFERENCE_ROWS: f64 = 17.0;

mod blend_gen;
mod carve_amounts;
pub use carve_amounts::{carve_amounts_key, CarveAmounts};
use carve_amounts::{CarveKind, ColumnAmounts};
mod extra_carvers;
pub use extra_carvers::{field_at, field_slice, graph_slice, placement_present_at, placement_weights, CavityCell, CavityHollow, CellTags};
pub use graph_terrain::terrain_graph_preview;
mod graph_terrain;
pub(crate) mod interior;
pub(crate) mod regions;
pub use regions::{region_at, region_footprints, region_grid, survey_regions, RegionAnchor, RegionSurvey};
mod shaping;
mod formations;
pub use formations::FormationSite;
mod custom_features;
pub use custom_features::CustomSite;
mod surface2;
pub use surface2::{meta_get, meta_set};
#[cfg(test)]
mod tall_tests;
#[cfg(test)]
mod lazy_limit_tests;
#[cfg(test)]
mod id_tests;
pub use blend_gen::BlendLink;
use blend_gen::CarvePlan;

pub struct OverworldGenerator {
    seed: i64,
    /// Every number the stages read (`GenConfig::default()` is vanilla).
    config: std::sync::Arc<GenConfig>,
    /// The generator's one `Random`, shared with population (`populate`): terrain generation reseeds it.
    pub random: std::rc::Rc<JavaRandom>,
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    surface: PerlinNoise,
    #[allow(dead_code)] // computed but unused by the original's height map
    scale: PerlinNoise,
    depth: PerlinNoise,
    #[allow(dead_code)] // used by tree decoration (population)
    forest: PerlinNoise,
    pub biome_source: BiomeSource,
    biome_weights: [f32; 25],
    /// Extension `worldgen` (chunk blending, WG-C2): the context that makes chunks next to older terrain continue it. `None` = vanilla.
    blend: Option<blend_gen::BlendGen>,
    /// The top of the world this generator makes chunks for (exclusive y; 256 = vanilla bounds). Together with
    /// `terrain.max_height` it decides how tall a raw chunk is ([`OverworldGenerator::column_height`]).
    top: i32,
    /// Vertical biomes (WG-E1): the 3D biome cells of the chunk [`generate_base`](Self::generate_base) made last (`None` without band rules,
    /// and when no cell is in a band). The surface stage reads them; [`generate`](Self::generate) hands them to the raw chunk.
    last_cells: Option<crate::band_cells::BiomeCells>,
    /// The shaping toolkit of the config's custom biomes (WG-F2): extra density terms and the wide blend kernel. `None` = the vanilla code. Boxed: its tables are ~4 KB and sat in every
    /// `ChunkSource` / `World` copy on the stack (the spawn-area stack depth of a 2 MB test thread).
    shaping: Option<Box<shaping::Shaping>>,
    /// The surface rules of the config's custom biomes (WG-F2). `None` = the biomes' own top / filler blocks.
    rules: Option<Box<shaping::RuleSet>>,
    /// WG-SURF2: the distance fields the surface rules read (empty = nothing computed), the rock strata of the custom biomes and the meta plane
    /// of the chunk made last (`None` = no rule or stratum placed a metadata).
    distances: surface2::DistanceFields,
    strata: Option<Box<surface2::StrataSet>>,
    /// WG-FORM: the rock formations of the config (`None` = none, the code path is the vanilla one).
    formations: Option<Box<formations::FormationSet>>,
    /// The feature builder's custom features (`None` = none, the code path is the vanilla one).
    custom_features: Option<Box<custom_features::FeatureSet>>,
    last_meta: Option<Vec<u8>>,
    /// Noise-biome windows of a config with a wide blend kernel (WG-F2), made once for 4 x 4 chunks: `(x, z, ids)` of the cell origin.
    noise_tiles: Vec<(i32, i32, Vec<i32>)>,
    /// The interior distance field (WG-INTERIOR), built when a custom biome has an `interior_rise`. `None` = never computed.
    interior: Option<Box<interior::Interior>>,
    /// The deep generator of a config whose deep carvers give band biomes to the cells they make (WG-CAVES2): it runs the deep carvers again
    /// to name those cells in the chunk's biome cells. `None` = no deep carver names a band biome.
    deep_tags: Option<Box<crate::deep_gen::DeepGenerator>>,
    /// WG-PERF-C: a caller that never reads the cells below y 0 (the LOD seed sampler: the Deep is not made there) skips the deep carve of `deep_tags`.
    skip_deep_tags: bool,
    /// WG-PERF-C (tests, benches): the formations' and custom features' ground / water reads take the whole density grid of a chunk, as before.
    full_ground_grids: bool,
    /// WG-REGION: the regions of the config (for the fields terrain graphs read and the river styles), the valley / canyon shaping and the widest
    /// ocean distance any terrain graph reads. `None` = nothing of it is ever computed.
    regions: Option<Box<regions::RegionSet>>,
    rivers: Option<Box<regions::RiverShaper>>,
    ocean_cap: Option<f32>,
    reads_regions: bool,
    /// WG-VOLC: the region definitions the volcano hollows of the config stand in (1-based, empty = any) and how far a hollow reaches from its
    /// centre (blocks); `None` = the config has no hollow.
    cavity_regions: Option<(Vec<u32>, f64)>,
    /// WG-BETA-2: the Beta 1.7.3 generator of the regions with the Beta interior (`None` = the config has none; every code path is then the old one).
    beta_regions: Option<crate::beta::region::BetaRegion>,
}

/// WG-REGION: the extra per-column numbers of one density grid (all empty for a config that needs none): the ocean distance and region fields of
/// the 5 x 5 columns (index `i * 5 + j`), the river distance of the columns and the river style of the 9 x 9 cells round them.
#[derive(Default)]
struct Extras {
    ocean: Vec<f32>,
    regions: Vec<regions::RegionCol>,
    river_dist: Vec<f32>,
    river_styles: Vec<u8>,
}

/// Columns whose noise [`OverworldGenerator::lod_columns`] evaluates together.
const LOD_BATCH: usize = 32;

/// One column the far-terrain sampler asks [`OverworldGenerator::lod_columns`] for: the density column `(i, j)` (`0 <= i, j < 4`; the cell
/// `(4 * chunk_x + i, 4 * chunk_z + j)`) and the block `(x, z)` its biome is wanted at.
#[derive(Clone, Copy, Debug)]
pub struct LodJob {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub i: i32,
    pub j: i32,
    pub x: i32,
    pub z: i32,
}

/// The answer for one [`LodJob`]: the ground and surface heights, and the block biome when asked for and readable (see `lod_columns`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LodCol {
    pub ground: u16,
    pub surface: u16,
    pub biome: Option<i32>,
}

/// The shape of one column of the density grid (see `height_map`).
#[derive(Clone, Copy)]
struct Column {
    /// The row (in vanilla 17-row units) where the falloff is zero.
    center_y: f64,
    /// The height variation: the falloff slope is `falloff / v`.
    v: f64,
    /// How much the part above the sea level is stretched (1 = not).
    stretch: f64,
    /// The column carries terms of a shaped biome (WG-F2); the next three are only read then.
    shaped: bool,
    /// Overhang: the positive part of the terrain noise is multiplied by this.
    noise_mul: f64,
    /// Terraces: the terrain noise is multiplied by this (1 = untouched).
    damp: f64,
}

/// Grid rows for a column of `height` blocks (17 for the vanilla 128).
pub(crate) fn rows_for(height: usize) -> i32 {
    (height / 8) as i32 + 1
}

/// One generated chunk: block ids and the per-column biome ids (`WorldChunk.getBiomes()`, index `x | z << 4`).
#[derive(Clone)]
pub struct RawChunk {
    pub blocks: Vec<u8>,
    pub biomes: [u8; 256],
    /// The generator `Random`'s state after this chunk was made (`JavaRandom::state`). The generator's one `Random` is shared with
    /// population, so a chunk generated in the middle of a population leaves its stream different; a cache of raw chunks
    /// (`ChunkSource::raw_cache`) puts this state back so a cache hit behaves like generating. `None`: leave the stream alone.
    pub random_after: Option<(i64, f64, bool)>,
    /// Vertical biomes (WG-E1): the 3D biome cells where a band biome replaces the column biome (`None` for a vanilla chunk).
    pub bands: Option<Box<crate::band_cells::BiomeCells>>,
    /// WG-SURF2: the block metadata the surface rules and strata placed, one nibble per block (same index as `blocks`, low nibble first);
    /// `None` for every chunk of a config without a rule or stratum that names a metadata (vanilla included).
    pub meta: Option<Box<[u8]>>,
}

impl OverworldGenerator {
    pub fn new(seed: i64, generator_type: WorldGeneratorType) -> Self {
        Self::with_config(seed, std::sync::Arc::new(GenConfig::vanilla(generator_type)))
    }

    /// The generator of a config (`GenConfig::vanilla(type)` is [`OverworldGenerator::new`]).
    pub fn with_config(seed: i64, config: std::sync::Arc<GenConfig>) -> Self {
        let random = std::rc::Rc::new(JavaRandom::new(seed));
        let o = config.terrain.octaves;
        let min_limit = PerlinNoise::new(&random, o[0]);
        let max_limit = PerlinNoise::new(&random, o[1]);
        let main = PerlinNoise::new(&random, o[2]);
        let surface = PerlinNoise::new(&random, o[3]);
        let scale = PerlinNoise::new(&random, o[4]);
        let depth = PerlinNoise::new(&random, o[5]);
        let forest = PerlinNoise::new(&random, o[6]);
        let mut biome_weights = [0f32; 25];
        for i in -2i32..=2 {
            for j in -2i32..=2 {
                biome_weights[(i + 2 + (j + 2) * 5) as usize] =
                    config.terrain.kernel_base / sqrt_f((i * i + j * j) as f32 + config.terrain.kernel_eps);
            }
        }
        let biome_source = BiomeSource::with_gen_config(seed, &config);
        let shaping = shaping::Shaping::new(&config, seed, &biome_source, &biome_weights).map(Box::new);
        let mut distances = surface2::DistanceFields::new(&config);
        // (WG-REGION) the ocean distance a terrain graph reads, the river distance the valleys and canyons follow, the regions
        let ocean_cap = config.band_biomes.iter().filter_map(|b| b.terrain_graph()?.ocean_cap()).fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))));
        if let Some(cap) = ocean_cap {
            distances.ensure(&mc_worldgen_config::DistanceTarget::Ocean, cap + 4.0);
        }
        let rivers = regions::RiverShaper::new(&config).map(Box::new);
        if let Some(rv) = &rivers {
            distances.ensure(&mc_worldgen_config::DistanceTarget::River, rv.cap);
        }
        let reads_regions = config.band_biomes.iter().any(|b| b.terrain_graph().is_some_and(|g| g.reads_regions()));
        let cavity_regions = cavity_regions_of(&config.carvers);
        // (WG-BETA-2) the Beta interior of regions; a standalone Beta world (`config.beta`) is made by the chunk source and never reaches this
        let beta_regions = config.beta.is_none().then(|| config.layers.regions.iter().any(|r| r.interior.beta().is_some())).filter(|b| *b).map(|_| crate::beta::region::BetaRegion::new(seed));
        let regions = regions::RegionSet::new(&config.layers).filter(|_| reads_regions || cavity_regions.is_some() || beta_regions.is_some() || rivers.as_ref().is_some_and(|r| r.uses_regions)).map(|mut r| {
            r.set_seed(seed);
            Box::new(r)
        });
        let rules = shaping::RuleSet::new(&config, seed, &distances).map(Box::new);
        let strata = surface2::StrataSet::new(&config, seed).map(Box::new);
        let formations = formations::FormationSet::new(&config, seed, &mut distances).map(Box::new);
        let custom_features = custom_features::FeatureSet::new(&config, seed).map(Box::new);
        let interior = interior::Interior::new(&config).map(Box::new);
        let deep_tags = (config.deep.enabled && config.deep.carvers.extra.iter().any(|e| e.enabled && e.band_biome.is_some()))
            .then(|| Box::new(crate::deep_gen::DeepGenerator::new(seed, &config.deep, crate::deep_gen::BOTTOM)));
        Self {
            seed,
            config,
            random,
            min_limit,
            max_limit,
            main,
            surface,
            scale,
            depth,
            forest,
            biome_source,
            biome_weights,
            blend: None,
            top: 256,
            last_cells: None,
            shaping,
            rules,
            distances,
            strata,
            formations,
            custom_features,
            last_meta: None,
            noise_tiles: Vec::new(),
            interior,
            deep_tags,
            skip_deep_tags: false,
            full_ground_grids: false,
            regions,
            rivers,
            ocean_cap,
            reads_regions,
            cavity_regions,
            beta_regions,
        }
    }

    /// WG-BETA-2: whether the config has a region with the Beta 1.7.3 interior.
    pub fn has_beta_regions(&self) -> bool {
        self.beta_regions.is_some()
    }

    /// WG-BETA-2: the Beta generator, its `y_shift` and the `structures` flag when chunk `(cx, cz)` is populated by Beta: its population centre (block
    /// `(16 cx + 16, 16 cz + 16)`) is in the core of a Beta region. Every other chunk is populated by the 1.6.4 populator (with the decorators of the
    /// biome at its centre, which is a `beta_*` biome where the column is at least half Beta). A pure function of the chunk.
    pub fn beta_populator(&mut self, cx: i32, cz: i32) -> Option<(std::sync::Arc<crate::beta::BetaGenerator>, i32, bool)> {
        let gen = self.beta_regions.as_ref()?.gen.clone();
        let set = self.regions.as_mut()?;
        let (w, shift, structures) = set.beta_weight(f64::from(cx) * 16.0 + 16.0, f64::from(cz) * 16.0 + 16.0)?;
        (w >= 1.0).then_some((gen, shift, structures))
    }

    /// WG-BETA-2: a chunk all of whose columns are in the core of a Beta region: Beta's own chunk, shifted. `None` for every other chunk.
    fn generate_beta_core(&mut self, chunk_x: i32, chunk_z: i32) -> Option<RawChunk> {
        let region = self.beta_regions.clone()?;
        let cols = self.regions.as_mut()?.beta_cols(chunk_x, chunk_z)?;
        if !cols.all {
            return None;
        }
        self.random.set_seed((chunk_x as i64).wrapping_mul(341873128712).wrapping_add((chunk_z as i64).wrapping_mul(132897987541)));
        let (blocks, biomes) = region.core_chunk(chunk_x, chunk_z, self.column_height(), cols.shift);
        Some(RawChunk { blocks, biomes, random_after: Some(self.random.state()), bands: None, meta: None })
    }

    /// L12 (the distant terrain's sampler): the raw chunk of a chunk all of whose columns are in the core of a Beta region (`None` for every other chunk,
    /// and for a generator without Beta regions): what [`generate`](Self::generate) returns for it.
    pub fn beta_core_raw(&mut self, chunk_x: i32, chunk_z: i32) -> Option<RawChunk> {
        self.generate_beta_core(chunk_x, chunk_z)
    }

    /// L12: whether any column of the chunk is (partly) Beta's: the chunk's terrain is then not what the density grid of the 1.6.4 generator says.
    pub fn beta_touches(&mut self, chunk_x: i32, chunk_z: i32) -> bool {
        self.beta_regions.is_some() && self.regions.as_mut().is_some_and(|r| r.beta_cols(chunk_x, chunk_z).is_some())
    }

    /// WG-BETA-2: the Beta side of a chunk that is partly in a Beta region (`None`: the chunk is the 1.6.4 one).
    fn beta_blend(&mut self, chunk_x: i32, chunk_z: i32) -> Option<crate::beta::region::BetaBlend> {
        let region = self.beta_regions.as_ref()?;
        let cols = self.regions.as_mut()?.beta_cols(chunk_x, chunk_z)?;
        Some(region.blend(chunk_x, chunk_z, cols.shift, cols.w))
    }

    /// WG-VOLC: the regions near the chunk that a volcano hollow of the config stands in (empty without a hollow). Pure: any chunk order or window
    /// gives the same anchors.
    pub fn cavity_anchors(&mut self, chunk_x: i32, chunk_z: i32) -> Vec<RegionAnchor> {
        let (Some((defs, reach)), Some(set)) = (self.cavity_regions.as_ref(), self.regions.as_mut()) else { return Vec::new() };
        let (x0, z0) = (f64::from(chunk_x) * 16.0, f64::from(chunk_z) * 16.0);
        set.anchors_near(defs, x0, z0, x0 + 15.0, z0 + 15.0, *reach)
    }

    /// The top of the world (exclusive y) this generator serves; a world with a high band passes its `max_y`. The raw chunks get taller
    /// than the vanilla 128 only when the config's `terrain.max_height` is above 128 too.
    pub fn set_top(&mut self, top: i32) {
        self.top = top;
    }

    pub fn top(&self) -> i32 {
        self.top
    }

    /// Tests and benches: the formations' and custom features' ground and water reads take the whole density grid of a chunk (the way they did before WG-PERF-C).
    #[doc(hidden)]
    pub fn set_full_ground_grids(&mut self, full: bool) {
        self.full_ground_grids = full;
    }

    /// Whether the deep carvers' band biome cells (world y -128 up to -1) are left out of the chunk's biome cells. For a caller that reads only the rows
    /// from y 0 up (the LOD seed sampler), which then saves a whole carve of the Deep per chunk; the cells at y >= 0 are the same either way.
    #[doc(hidden)]
    pub fn set_skip_deep_tags(&mut self, skip: bool) {
        self.skip_deep_tags = skip;
    }

    /// The biomes the spawn point search looks in: vanilla's seven (`BiomeSource.biomesForSpawnPoint`), then the config's custom land biomes (any
    /// class but ocean and river), in id order. A config without custom biomes gives exactly vanilla's list.
    pub fn spawn_biomes(&self) -> Vec<i32> {
        use mc_worldgen_config::BiomeKind;
        let mut v = crate::biome_source::SPAWN_BIOMES.to_vec();
        v.extend(self.config.band_biomes.iter().filter(|b| !matches!(b.kind, BiomeKind::Ocean | BiomeKind::River)).map(|b| b.id));
        v
    }

    /// Blocks per column of the raw chunk [`generate`](Self::generate) makes: the config's `terrain.max_height`, capped by the world's
    /// top, never below the vanilla 128.
    pub fn column_height(&self) -> usize {
        let m = self.config.terrain.max_height;
        if m <= VANILLA_COLUMN as i32 {
            VANILLA_COLUMN
        } else {
            (m.min(self.top) / 16 * 16).max(VANILLA_COLUMN as i32) as usize
        }
    }

    /// Chunk blending (extension `worldgen`): from now on a chunk close to chunks another config made is blended with them (see
    /// [`blend_gen`]). `None` = the plain generator. Chunks far from every such chunk are made exactly as without.
    pub fn set_blend(&mut self, link: Option<BlendLink>) {
        self.blend = link.map(blend_gen::BlendGen::new);
    }

    /// Whether the last [`generate`](Self::generate) made a blended chunk (its terrain is not the pure output of this config).
    pub fn last_blended(&self) -> bool {
        self.blend.as_ref().is_some_and(|b| b.last_blended)
    }

    /// The 3D biome cells of the chunk [`generate_base`](Self::generate_base) made last (WG-E1), taken out of the generator.
    pub fn take_band_cells(&mut self) -> Option<Box<crate::band_cells::BiomeCells>> {
        self.last_cells.take().map(Box::new)
    }

    /// `getChunk(chunkX, chunkZ)` up to the block array and biome ids (lighting/height map are chunk concerns).
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> RawChunk {
        if self.beta_regions.is_some() {
            if let Some(raw) = self.generate_beta_core(chunk_x, chunk_z) {
                return raw;
            }
        }
        let own = self.column_height();
        // chunk blending: next to a taller old config the raw chunk is as tall as the old terrain needs (see `blend_extent`)
        let height = if self.blend.is_some() { self.blend_extent(chunk_x, chunk_z) } else { own };
        let mut blocks = vec![0u8; 256 * height];
        let biomes = self.generate_stages(chunk_x, chunk_z, &mut blocks, &mut |_, _| {});
        if height > own && !self.last_blended() {
            // (nothing of the old terrain reached the chunk: it is the plain one, with its own height)
            let mut plain = Vec::with_capacity(256 * own);
            for col in blocks.chunks_exact(height) {
                plain.extend_from_slice(&col[..own]);
            }
            blocks = plain;
            // (the meta plane: one nibble per block, indexed like the blocks)
            if let Some(meta) = self.last_meta.take() {
                let nibble = |i: usize| (meta.get(i / 2).copied().unwrap_or(0) >> ((i & 1) * 4)) & 15;
                let mut packed = vec![0u8; 256 * own / 2];
                for i in 0..256 * own {
                    let m = nibble((i / own) * height + i % own);
                    packed[i / 2] |= m << ((i & 1) * 4);
                }
                self.last_meta = Some(packed);
            }
        }
        let mut ids = [0u8; 256];
        for (o, b) in ids.iter_mut().zip(biomes.iter()) {
            *o = *b as u8;
        }
        RawChunk { blocks, biomes: ids, random_after: Some(self.random.state()), bands: self.last_cells.take().map(Box::new), meta: self.last_meta.take().map(Vec::into_boxed_slice) }
    }

    /// WG-SURF2: the meta plane of the chunk [`generate_base`](Self::generate_base) made last, taken out of the generator.
    pub fn take_meta(&mut self) -> Option<Box<[u8]>> {
        self.last_meta.take().map(Vec::into_boxed_slice)
    }

    /// WG-SURF2: the distance (blocks) of each noise-biome cell of a `w * h` window from `(cx, cz)` (index `x + z * w`, one cell = 4 blocks) to a
    /// biome set, capped at `cap_blocks` or a little above it. Built on first use and cached; any window gives the same numbers.
    pub fn distance_cells(&mut self, to: &mc_worldgen_config::DistanceTarget, cap_blocks: f32, cx: i32, cz: i32, w: i32, h: i32) -> Vec<f32> {
        self.distances.window(to, cap_blocks, &mut self.biome_source, cx, cz, w, h)
    }

    /// WG-SURF2: the distance (blocks) of the 256 columns of a chunk to a biome set (index `x | z << 4`), as the surface rules see it.
    pub fn distance_columns(&mut self, to: &mc_worldgen_config::DistanceTarget, cap_blocks: f32, chunk_x: i32, chunk_z: i32) -> Vec<f32> {
        let biomes = self.biome_source.get_biomes(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16);
        let i = self.distances.ensure(to, cap_blocks);
        self.distances.chunk(i, &mut self.biome_source, chunk_x, chunk_z, &biomes).to_vec()
    }

    /// `getChunk` with a callback after each stage (0 terrain, 1 surface, 2 caves, 3 ravines), for tests.
    pub fn generate_stages(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        after: &mut dyn FnMut(usize, &[u8]),
    ) -> Vec<i32> {
        let biomes = self.generate_base(chunk_x, chunk_z, blocks, after);
        let cfg = self.config.clone();
        // chunk blending: caves and ravines of the old config continue into this chunk (only with an old chunk in carver reach)
        let anchors = self.cavity_anchors(chunk_x, chunk_z);
        // (Studio audit C) the per-biome cave and ravine amounts; `None` for a config that sets none (the vanilla path)
        let amounts = CarveAmounts::of(&cfg);
        let tags = match self.carve_plan(chunk_x, chunk_z) {
            None => carve_chunk_amounts(self.seed, &cfg.carvers, amounts.as_ref(), &anchors, chunk_x, chunk_z, blocks, &biomes, self.biome_source.custom_biomes(), after),
            Some(plan) => carve_chunk_mixed(self.seed, &cfg.carvers, amounts.as_ref(), &plan, &anchors, chunk_x, chunk_z, blocks, &biomes, self.biome_source.custom_biomes(), after),
        };
        self.add_cave_tags(chunk_x, chunk_z, tags);
        // (feature builder) custom cave features need the carved chunk
        if let Some(mut fs) = self.custom_features.take() {
            self.apply_custom_cave(&mut fs, chunk_x, chunk_z, blocks);
            self.custom_features = Some(fs);
        }
        biomes
    }

    /// WG-CAVES2: the band biomes the extra carvers give their cells (the surface carvers' `tags` of this chunk, and the deep carvers' when a deep
    /// carver names one) go into the chunk's biome cells, over the cells the band rules made.
    fn add_cave_tags(&mut self, chunk_x: i32, chunk_z: i32, surface: Option<CellTags>) {
        let deep = if self.skip_deep_tags { None } else { self.deep_tags.as_ref().and_then(|g| g.cell_tags(chunk_x, chunk_z)) };
        if surface.is_none() && deep.is_none() {
            return;
        }
        let cells = self.last_cells.get_or_insert_with(crate::band_cells::BiomeCells::new);
        for t in surface.iter().chain(deep.iter()) {
            t.apply(cells);
        }
    }

    /// The first two stages of `getChunk` (0 terrain, 1 surface): the chunk before the carvers. The preview of the world
    /// studio keeps these so a cave edit reruns [`carve_chunk`] only.
    pub fn generate_base(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        after: &mut dyn FnMut(usize, &[u8]),
    ) -> Vec<i32> {
        self.random.set_seed((chunk_x as i64).wrapping_mul(341873128712).wrapping_add((chunk_z as i64).wrapping_mul(132897987541)));
        // chunk blending: only a chunk with an old chunk within reach gets a plan (the common answer is `None`, after a few lookups)
        let plan = if self.blend.is_some() { self.plan_blend(chunk_x, chunk_z, rows_for(blocks.len() / 256)) } else { None };
        // (WG-BETA-2) a chunk in the edge band of a Beta region: the density is blended with Beta's, and the columns that are mostly Beta get Beta's surface
        let beta = if self.beta_regions.is_some() && plan.is_none() { self.beta_blend(chunk_x, chunk_z) } else { None };
        match &plan {
            None => self.build_terrain_ext(chunk_x, chunk_z, blocks, beta.as_ref()),
            Some(p) => {
                let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
                self.fill_terrain(&p.grid, &p.sea, blocks)
            }
        }
        after(0, blocks);
        let pre_surface = beta.as_ref().map(|_| blocks.to_vec());
        let mut biomes = self.biome_source.get_biomes(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16);
        if let Some(p) = &plan {
            p.dither_biomes(self.seed, chunk_x, chunk_z, &mut biomes);
        }
        // vertical biomes (WG-E1): judged by the terrain before the surface rules, which read them
        self.last_cells = if self.config.bands.is_empty() {
            None
        } else {
            let mut columns = [0u8; 256];
            for (o, b) in columns.iter_mut().zip(biomes.iter()) {
                *o = *b as u8;
            }
            crate::band_cells::evaluate(&self.config, &columns, &crate::band_cells::surface_heights(blocks), self.top.max(blocks.len() as i32 / 256))
        };
        self.build_surfaces_ext(chunk_x, chunk_z, blocks, &biomes, plan.as_ref().map(|p| p.surface_blend()));
        if let (Some(bl), Some(pre), Some(region)) = (&beta, &pre_surface, &self.beta_regions) {
            region.overlay_surface(chunk_x, chunk_z, bl, pre, blocks, &mut biomes);
        }
        // (WG-FORM) rock formations stand on the finished surface
        if let Some(mut fs) = self.formations.take() {
            self.apply_formations(&mut fs, chunk_x, chunk_z, blocks);
            self.formations = Some(fs);
        }
        // (feature builder) custom surface features stand on the finished surface too
        if let Some(mut fs) = self.custom_features.take() {
            self.apply_custom_surface(&mut fs, chunk_x, chunk_z, blocks);
            self.custom_features = Some(fs);
        }
        // (WG-SURF2) rock strata replace the stone left under the surface
        if let Some(st) = &self.strata {
            st.apply(chunk_x, chunk_z, blocks, &biomes, &mut self.last_meta);
        }
        after(1, blocks);
        biomes
    }

    /// `buildTerrain`: the 5x17x5 density grid, trilinearly interpolated to stone / water (below y 63) / air.
    ///
    /// With a Beta region in the config the terrain of its columns is Beta's (the density blended by the column's weight, see
    /// [`beta_blend`](Self::beta_blend)), as the generator makes it: the Studio's maps and previews read the region's ground through here.
    pub fn build_terrain(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let beta = if self.beta_regions.is_some() { self.beta_blend(chunk_x, chunk_z) } else { None };
        self.build_terrain_ext(chunk_x, chunk_z, blocks, beta.as_ref());
    }

    /// [`build_terrain`](Self::build_terrain) with the Beta blend of an edge-band chunk (WG-BETA-2).
    fn build_terrain_ext(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], beta: Option<&crate::beta::region::BetaBlend>) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
        // (a tall column, WG-D7: the rows above the vanilla grid are only evaluated where a column can still hold stone)
        let rows = rows_for(blocks.len() / 256);
        let (h, cells) = self.density_grid_rows(chunk_x, chunk_z, rows, rows > 17);
        self.fill_terrain_cells_ext(&h, &[self.config.terrain.sea_level; 256], blocks, cells, beta);
    }

    /// ST-REGEN: the terrain stage's column tops at the 16 columns `(4 i, 4 j)` of a chunk (index `i | j << 2`), from the density grid's corners alone:
    /// no block array is filled. Returns `(ground, surface)` as [`build_terrain`](Self::build_terrain) leaves them: the highest stone block (0 without
    /// one) and the highest non-air block (the water surface over a sea). The density at a corner column is evaluated with the same arithmetic as
    /// `fill_terrain_cells` (its first interpolation column and row), so each number equals what the filled chunk shows at that column. Costs the
    /// density grid and nothing else: the Studio's far field reads these.
    pub fn corner_tops(&mut self, chunk_x: i32, chunk_z: i32) -> ([u16; 16], [u16; 16]) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
        let height = self.column_height() as i32;
        let rows = rows_for(height as usize);
        let (h, layers) = self.density_grid_rows(chunk_x, chunk_z, rows, rows > 17);
        let sea = self.config.terrain.sea_level;
        let at = |i: i32, j: i32, k: i32| h[((i * 5 + j) * rows + k) as usize];
        let (mut ground, mut surface) = ([0u16; 16], [0u16; 16]);
        for i in 0..4i32 {
            for j in 0..4i32 {
                let mut top = 0u16;
                for k in (0..layers as i32).rev() {
                    let (mut d00, mut d01) = (at(i, j, k), at(i, j + 1, k));
                    let (s00, s01) = ((at(i, j, k + 1) - d00) * 0.125, (at(i, j + 1, k + 1) - d01) * 0.125);
                    let mut best: Option<i32> = None;
                    for y8 in 0..8 {
                        let sv = (d01 - d00) * 0.25;
                        let mut v = d00;
                        v -= sv;
                        v += sv;
                        if v > 0.0 {
                            best = Some(k * 8 + y8);
                        }
                        d00 += s00;
                        d01 += s01;
                    }
                    if let Some(y) = best {
                        top = y as u16;
                        break;
                    }
                }
                let n = (i | j << 2) as usize;
                ground[n] = top;
                // (water fills the air below the sea level, up to the column's top)
                surface[n] = top.max((sea.min(height) - 1).max(0) as u16);
            }
        }
        (ground, surface)
    }

    /// ST-REGEN: [`corner_tops`](Self::corner_tops) for only some of the 16 corner columns (`(i, j)` with `0 <= i, j < 4` is the column `(4 i, 4 j)` of the
    /// chunk), each from a density column of its own (one noise column instead of the grid's 25): a far tile whose texels sit 8 blocks apart needs 4 of
    /// them, a coarser one 1. Returns `(ground, surface)` per requested column, or `None` when the terrain also depends on more than the column's
    /// surroundings (see [`lod_columns`](Self::lod_columns)): then the caller takes the whole grid.
    pub fn corner_tops_cols(&mut self, chunk_x: i32, chunk_z: i32, cols: &[(i32, i32)]) -> Option<Vec<(u16, u16)>> {
        let jobs: Vec<LodJob> = cols.iter().map(|&(i, j)| LodJob { chunk_x, chunk_z, i, j, x: 0, z: 0 }).collect();
        Some(self.lod_columns(&jobs, false)?.into_iter().map(|c| (c.ground, c.surface)).collect())
    }

    /// The far-terrain sampler's columns (WG-PERF-A): for each job the ground and surface heights [`corner_tops`](Self::corner_tops) gives at its column
    /// (the density at the column `(4 i, 4 j)` of its chunk, from a density column of its own), and with `biomes` the block biome `get_biomes(x, z, 1, 1)`
    /// gives at the job's block, read from the noise-biome window the density column fetched (one layer-stack descent per column, not two). Every input the
    /// grid reads round a column is read for that column alone (the wide blend kernel's window, the interior and ocean / river distances, the region fields and
    /// the river styles are all pure in the world position), so the answer is the grid's; the noise of up to 32 columns is evaluated together, a
    /// column to a SIMD lane, with the bits of a lone column. Visit the jobs in a spatially coherent order (the generator's tile caches follow it).
    ///
    /// `None` when the terrain also depends on more than the column's surroundings (chunk blending, a Beta region): the caller takes the grid. A job's
    /// `biome` is `None` when the layer stack has no plain Voronoi step to read it from (a Beta region's block wrapper, a fixed source).
    #[allow(clippy::needless_range_loop)]
    pub fn lod_columns(&mut self, jobs: &[LodJob], biomes: bool) -> Option<Vec<LodCol>> {
        if self.blend.is_some() || self.beta_regions.is_some() {
            return None;
        }
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
        let config = self.config.clone();
        let t = &config.terrain;
        let height = self.column_height() as i32;
        let rows = rows_for(height as usize);
        let sea = t.sea_level;
        let margin = self.shaping.as_ref().map_or(2, |s| s.margin);
        let warp = self.shaping.as_ref().is_some_and(|sh| sh.has_y_curve());
        let pivot = t.sea_level as f64 / 8.0;
        let horizontal = t.horizontal_scale;
        let vertical = if t.height_scale != 1.0 { t.vertical_scale / t.height_scale } else { t.vertical_scale };
        let stride = 2 * margin + 2;
        let mut out = Vec::with_capacity(jobs.len());
        for batch in jobs.chunks(LOD_BATCH) {
            let cells: Vec<(i32, i32)> = batch.iter().map(|j| (j.chunk_x.wrapping_mul(4).wrapping_add(j.i), j.chunk_z.wrapping_mul(4).wrapping_add(j.j))).collect();
            // (scaleNoise is sampled by the original too, but its values are never used)
            let depth = self.depth.get_columns(&cells, 10, 1, t.depth_scale, 1.0, t.depth_scale);
            let mut cols: Vec<Column> = Vec::with_capacity(batch.len());
            let mut shares: Vec<shaping::Shares> = Vec::new();
            let mut block_biomes: Vec<Option<i32>> = Vec::with_capacity(batch.len());
            for (k, job) in batch.iter().enumerate() {
                let (ox, oz) = cells[k];
                // (the window the grid's column `(i, j)` reads: `margin` cells each side, one more on the high side)
                let noise_biomes = if margin > 2 {
                    self.wide_noise_window(job.chunk_x, job.chunk_z, job.i, job.j, margin, stride, stride)
                } else {
                    self.biome_source.get_noise_biomes(ox.wrapping_sub(2), oz.wrapping_sub(2), 6, 6)
                };
                block_biomes.push(if biomes { self.biome_source.block_biome_in(&noise_biomes, ox.wrapping_sub(margin), oz.wrapping_sub(margin), stride, job.x, job.z) } else { None });
                let dist = self.interior.as_mut().map(|it| vec![it.at(&mut self.biome_source, ox, oz)]);
                let ex = self.extras(&noise_biomes, margin, ox, oz, 1, 1);
                let (shaped, sh) = self.shape_columns(&noise_biomes, margin, ox, oz, 1, 1, dist.as_deref(), &ex, &depth[k..k + 1]);
                cols.push(shaped[0]);
                shares.extend(sh);
            }
            let rows_eval = if rows > 17 && !warp { self.air_rows(&cols, pivot, rows) } else { rows };
            let n = rows_eval as usize;
            let main = self.main.get_columns(&cells, 0, rows_eval, horizontal / t.main_xz_div, vertical / t.main_y_div, horizontal / t.main_xz_div);
            let min = self.min_limit.get_columns(&cells, 0, rows_eval, horizontal, vertical, horizontal);
            let max = self.max_limit.get_columns(&cells, 0, rows_eval, horizontal, vertical, horizontal);
            let mut h = vec![0f64; n];
            for k in 0..batch.len() {
                let col_shares = if warp { shares.get(k) } else { None };
                let from = k * n;
                self.column_density(&cols[k], col_shares, &main[from..from + n], &min[from..from + n], &max[from..from + n], pivot, rows, &mut h);
                // (the highest solid block of the column: the cells from the top down, as `corner_tops`)
                let mut top = 0u16;
                for cell in (0..n - 1).rev() {
                    let mut d = h[cell];
                    let step = (h[cell + 1] - d) * 0.125;
                    let mut best: Option<usize> = None;
                    for y8 in 0..8 {
                        if d > 0.0 {
                            best = Some(cell * 8 + y8);
                        }
                        d += step;
                    }
                    if let Some(y) = best {
                        top = y as u16;
                        break;
                    }
                }
                // (water fills the air below the sea level, up to the column's top)
                out.push(LodCol { ground: top, surface: top.max((sea.min(height) - 1).max(0) as u16), biome: block_biomes[k] });
            }
        }
        Some(out)
    }

    /// The 5 x rows x 5 density grid of a chunk (index `(i * 5 + j) * rows + k`: i along x, j along z, k up in steps of 8 blocks; the last
    /// row/column of i and j is the neighbour's first), `rows` rows of 8 blocks (17 = the vanilla grid). With `early_out` the rows above the ones
    /// any column of the chunk can still be solid in are not evaluated (WG-D7): the answer is how many cell layers hold data, the rows
    /// above are `-inf` and every cell from that layer on is air. Without it the whole grid is evaluated and the layer count is `rows - 1`.
    pub(crate) fn density_grid_rows(&mut self, chunk_x: i32, chunk_z: i32, rows: i32, early_out: bool) -> (Vec<f64>, usize) {
        self.density_grid_capped(chunk_x, chunk_z, rows, early_out, rows)
    }

    /// [`density_grid_rows`](Self::density_grid_rows) that evaluates at most the first `cap` rows (WG-PERF-C: a caller that reads the cells below some height,
    /// the sinkholes' water test, does not pay for the rows above). The rows it evaluates hold the numbers the whole grid has (a row's density reads nothing of the
    /// rows above it), the rest are `-inf` as with `early_out`, and the answer counts the cell layers that hold data. `cap` is clamped to `2..=rows`.
    pub(crate) fn density_grid_capped(&mut self, chunk_x: i32, chunk_z: i32, rows: i32, early_out: bool, cap: i32) -> (Vec<f64>, usize) {
        let cells = 4i32;
        let (sx, sz) = (cells + 1, cells + 1);
        // (a wide blend kernel needs more biome cells round the 5 x 5 columns than the vanilla 2)
        let margin = self.shaping.as_ref().map_or(2, |s| s.margin);
        let noise_biomes = if margin > 2 {
            self.wide_noise_biomes(chunk_x, chunk_z, margin, sx + 2 * margin + 1, sz + 2 * margin + 1)
        } else {
            self.biome_source.get_noise_biomes(chunk_x.wrapping_mul(4).wrapping_sub(2), chunk_z.wrapping_mul(4).wrapping_sub(2), sx + 5, sz + 5)
        };
        // (WG-INTERIOR) the interior distance of the 5 x 5 columns, if some biome rises with it
        let dist = self.interior.as_mut().map(|it| it.columns(&mut self.biome_source, chunk_x, chunk_z));
        let ex = self.extras(&noise_biomes, margin, chunk_x.wrapping_mul(cells), chunk_z.wrapping_mul(cells), sx, sz);
        self.height_map(&noise_biomes, margin, chunk_x.wrapping_mul(cells), 0, chunk_z.wrapping_mul(cells), sx, rows, sz, early_out, cap, dist.as_ref().map(|d| &d[..]), &ex)
    }

    /// WG-REGION: the ocean distance, region fields and river inputs of the 5 x 5 columns whose first cell is `(cx, cz)` (`noise_biomes`: the grid the
    /// density uses, `margin` cells round the columns). Empty for a config that reads none of them.
    fn extras(&mut self, noise_biomes: &[i32], margin: i32, cx: i32, cz: i32, sx: i32, sz: i32) -> Extras {
        let mut ex = Extras::default();
        if self.ocean_cap.is_none() && self.rivers.is_none() && !self.reads_regions {
            return ex;
        }
        // (the distance windows are indexed `x + z * w`, the density grid `i * sz + j`)
        let transpose = |w: Vec<f32>| -> Vec<f32> { (0..(sx * sz) as usize).map(|k| w[(k / sz as usize) + (k % sz as usize) * sx as usize]).collect() };
        if let Some(cap) = self.ocean_cap {
            let w = self.distances.window(&mc_worldgen_config::DistanceTarget::Ocean, cap + 4.0, &mut self.biome_source, cx, cz, sx, sz);
            ex.ocean = transpose(w);
        }
        if self.reads_regions {
            if let Some(r) = self.regions.as_mut() {
                ex.regions = r.columns(cx, cz, sx, sz);
            }
        }
        if let Some(rv) = &self.rivers {
            let w = self.distances.window(&mc_worldgen_config::DistanceTarget::River, rv.cap, &mut self.biome_source, cx, cz, sx, sz);
            ex.river_dist = transpose(w);
            let stride = sx + 2 * margin + 1;
            let (gw, gh) = (sx + 4, sz + 4);
            for b in 0..gh {
                for a in 0..gw {
                    // the cell (cx + a - 2, cz + b - 2)
                    let id = noise_biomes[((a - 2 + margin) + (b - 2 + margin) * stride) as usize];
                    let def = if rv.uses_regions { self.regions.as_mut().and_then(|r| r.def_at((cx + a - 2) as f64 * 4.0 + 2.0, (cz + b - 2) as f64 * 4.0 + 2.0)) } else { None };
                    ex.river_styles.push(rv.style_index(id, def));
                }
            }
        }
        ex
    }

    /// The interior distance (blocks) of the noise-biome cells `(cx.., cz..)` of a `w * h` window (index `x + z * w`; one cell = 4 blocks), and
    /// the cap the field uses: `None` when no custom biome of the config has an `interior_rise` (nothing is computed then). The World Studio's
    /// map overlay and the tests read it; the numbers are the ones the terrain uses.
    pub fn interior_distances(&mut self, cx: i32, cz: i32, w: i32, h: i32) -> Option<(Vec<f32>, f32)> {
        let it = self.interior.as_mut()?;
        Some((it.region(&mut self.biome_source, cx, cz, w, h), it.cap_blocks()))
    }

    /// The noise-biome cells `(chunk * 4 - margin) .. + w` of a chunk for a wide blend kernel (WG-F2). The layers give the same ids whatever window
    /// they are asked for, so the window is cut from a tile of 4 x 4 chunks that is made once (a 37 x 37 window per chunk would cost a third of
    /// a chunk's terrain time).
    fn wide_noise_biomes(&mut self, chunk_x: i32, chunk_z: i32, margin: i32, w: i32, h: i32) -> Vec<i32> {
        self.wide_noise_window(chunk_x, chunk_z, 0, 0, margin, w, h)
    }

    /// [`wide_noise_biomes`](Self::wide_noise_biomes) for the window that starts `(di, dj)` cells (0..4) further in: the cells
    /// `(chunk * 4 + di - margin) .. + w` of a chunk's tile (a one-column read of the grid's column `(di, dj)`, `w = h = 2 * margin + 2`, lies inside the tile).
    #[allow(clippy::too_many_arguments)]
    fn wide_noise_window(&mut self, chunk_x: i32, chunk_z: i32, di: i32, dj: i32, margin: i32, w: i32, h: i32) -> Vec<i32> {
        const TILE: i32 = 4;
        let side = TILE * 4 + 2 * margin + 2;
        let tile_x = chunk_x.div_euclid(TILE).wrapping_mul(TILE * 4).wrapping_sub(margin);
        let tile_z = chunk_z.div_euclid(TILE).wrapping_mul(TILE * 4).wrapping_sub(margin);
        let at = match self.noise_tiles.iter().position(|t| t.0 == tile_x && t.1 == tile_z) {
            Some(i) => i,
            None => {
                let ids = self.biome_source.get_noise_biomes(tile_x, tile_z, side, side);
                if self.noise_tiles.len() >= 6 {
                    self.noise_tiles.remove(0);
                }
                self.noise_tiles.push((tile_x, tile_z, ids));
                self.noise_tiles.len() - 1
            }
        };
        let ids = &self.noise_tiles[at].2;
        let (ox, oz) = (chunk_x.wrapping_mul(4).wrapping_sub(margin).wrapping_sub(tile_x).wrapping_add(di), chunk_z.wrapping_mul(4).wrapping_sub(margin).wrapping_sub(tile_z).wrapping_add(dj));
        let mut out = Vec::with_capacity((w * h) as usize);
        for j in 0..h {
            let from = (ox + (oz + j) * side) as usize;
            out.extend_from_slice(&ids[from..from + w as usize]);
        }
        out
    }

    /// The trilinear interpolation of a density grid into stone / water (below the column's sea level, `sea[x | z << 4]`) / air.
    pub(crate) fn fill_terrain(&self, h: &[f64], sea: &[i32; 256], blocks: &mut [u8]) {
        let cells = rows_for(blocks.len() / 256) as usize - 1;
        self.fill_terrain_cells(h, sea, blocks, cells);
    }

    /// [`fill_terrain`](Self::fill_terrain) for the first `layers` cell layers of the grid; the cells above are air (water below the sea
    /// level). The block array is `x * 16 * H + z * H + y` with `H = blocks.len() / 256` (128: the vanilla `x << 11 | z << 7 | y`).
    pub(crate) fn fill_terrain_cells(&self, h: &[f64], sea: &[i32; 256], blocks: &mut [u8], layers: usize) {
        self.fill_terrain_cells_ext(h, sea, blocks, layers, None);
    }

    /// [`fill_terrain_cells`](Self::fill_terrain_cells) with the density of each block mixed with Beta's by the column's weight (WG-BETA-2; `None` = the plain fill).
    fn fill_terrain_cells_ext(&self, h: &[f64], sea: &[i32; 256], blocks: &mut [u8], layers: usize, beta: Option<&crate::beta::region::BetaBlend>) {
        let height = (blocks.len() / 256) as i32;
        let (cells, size_y) = (4i32, layers as i32);
        let (sy, sz) = (rows_for(height as usize), cells + 1);
        let at = |i: i32, j: i32, k: i32| h[((i * sz + j) * sy + k) as usize];
        for i in 0..cells {
            for j in 0..cells {
                for k in 0..size_y {
                    let step_y = 0.125f64;
                    let mut d00 = at(i, j, k);
                    let mut d01 = at(i, j + 1, k);
                    let mut d10 = at(i + 1, j, k);
                    let mut d11 = at(i + 1, j + 1, k);
                    let s00 = (at(i, j, k + 1) - d00) * step_y;
                    let s01 = (at(i, j + 1, k + 1) - d01) * step_y;
                    let s10 = (at(i + 1, j, k + 1) - d10) * step_y;
                    let s11 = (at(i + 1, j + 1, k + 1) - d11) * step_y;
                    for y8 in 0..8 {
                        let step_x = 0.25f64;
                        let mut a = d00;
                        let mut b = d01;
                        let sa = (d10 - d00) * step_x;
                        let sb = (d11 - d01) * step_x;
                        for x4 in 0..4 {
                            let mut idx = ((x4 + i * 4) * 16 + j * 4) * height + (k * 8 + y8) - height;
                            let step_z = 0.25f64;
                            let mut v = a;
                            let sv = (b - a) * step_z;
                            v -= sv;
                            for zz in 0..4 {
                                idx += height;
                                v += sv;
                                let dens = match beta {
                                    Some(bl) => bl.mix((x4 + i * 4) as usize, (j * 4 + zz) as usize, k * 8 + y8, v),
                                    None => v,
                                };
                                blocks[idx as usize] = if dens > 0.0 {
                                    block::STONE
                                } else if k * 8 + y8 < sea[((x4 + i * 4) | (j * 4 + zz) << 4) as usize] {
                                    block::WATER
                                } else {
                                    block::AIR
                                };
                            }
                            a += sa;
                            b += sb;
                        }
                        d00 += s00;
                        d01 += s01;
                        d10 += s10;
                        d11 += s11;
                    }
                }
            }
        }
        // (an early-out column: above the evaluated layers everything is air, and water up to the sea level)
        let from = size_y * 8;
        if from < height {
            for x in 0..16i32 {
                for z in 0..16i32 {
                    let top = sea[(x | z << 4) as usize].min(height);
                    for y in from..top {
                        let idx = ((x * 16 + z) * height + y) as usize;
                        if blocks[idx] == block::AIR {
                            blocks[idx] = block::WATER;
                        }
                    }
                }
            }
        }
    }

    /// `generateHeightMap(x, y, z, sizeX, sizeY, sizeZ)` with the 10x10 noise-biome grid around the chunk.
    ///
    /// `sy` rows of 8 blocks: 17 is the vanilla grid. More rows (WG-D7) continue the same column function upwards; with `early_out` the
    /// noise is only evaluated up to the first row from which every column of the chunk is certainly air (see [`air_rows`]), and the
    /// answer says how many cell layers that is (the rows above are `-inf`). Without `early_out` it is `sy - 1`.
    #[allow(clippy::too_many_arguments)]
    fn height_map(&self, biomes: &[i32], margin: i32, x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32, early_out: bool, cap: i32, interior: Option<&[f32]>, ex: &Extras) -> (Vec<f64>, usize) {
        let t = &self.config.terrain;
        let horizontal = t.horizontal_scale;
        let vertical = t.vertical_scale;
        // scaleNoise is sampled by the original too, but its values are never used.
        let depth = self.depth.get_region_2d(None, x, z, sx, sz, t.depth_scale, t.depth_scale, 0.5);
        let pivot = t.sea_level as f64 / 8.0;
        let (cols, shares) = self.shape_columns(biomes, margin, x, z, sx, sz, interior, ex, &depth);
        let warp = self.shaping.as_ref().is_some_and(|sh| sh.has_y_curve());
        let rows_eval = if early_out && !warp { self.air_rows(&cols, pivot, sy) } else { sy }.min(cap.max(2)).min(sy);
        let vertical = if t.height_scale != 1.0 { vertical / t.height_scale } else { vertical };
        let main = self.main.get_region(
            None,
            x,
            y,
            z,
            sx,
            rows_eval,
            sz,
            horizontal / t.main_xz_div,
            vertical / t.main_y_div,
            horizontal / t.main_xz_div,
        );
        // `lerp(lo, hi, mix)` below reads only `lo` when `mix < 0` and only `hi` when `mix > 1` (a NaN mix reads both): the limit
        // noise a point does not read is skipped (`PerlinNoise::get_region_masked`, bit-identical at the points that are read).
        let (need_lo, need_hi) = limit_need_masks(&main, t.main_div);
        let min = self.min_limit.get_region_masked(x, y, z, sx, rows_eval, sz, horizontal, vertical, horizontal, &need_lo);
        let max = self.max_limit.get_region_masked(x, y, z, sx, rows_eval, sz, horizontal, vertical, horizontal, &need_hi);
        let mut out = vec![if rows_eval < sy { f64::NEG_INFINITY } else { 0f64 }; (sx * sy * sz) as usize];
        let n = rows_eval as usize;
        let mut col = 0usize;
        for i in 0..sx {
            for j in 0..sz {
                let col_shares = if warp { shares.get(col) } else { None };
                let base = ((i * sz + j) * sy) as usize;
                let from = col * n;
                self.column_density(&cols[col], col_shares, &main[from..from + n], &min[from..from + n], &max[from..from + n], pivot, sy, &mut out[base..base + n]);
                col += 1;
            }
        }
        (out, rows_eval as usize - 1)
    }

    /// The density of the rows `0..main.len()` of one column (`main` / `min` / `max`: the three noises at those rows; `out` the same length): the column function of
    /// [`height_map`](Self::height_map), for any caller that has the column's shape and noises (`sy`: the rows of the whole grid).
    #[allow(clippy::too_many_arguments)]
    fn column_density(&self, column: &Column, col_shares: Option<&shaping::Shares>, main: &[f64], min: &[f64], max: &[f64], pivot: f64, sy: i32, out: &mut [f64]) {
        let t = &self.config.terrain;
        let Column { center_y, v, stretch, shaped, noise_mul, damp } = *column;
        for k in 0..main.len() as i32 {
            let ku = k as usize;
            let kf = k as f64;
            // (a y curve shifts the world up before the column function is read)
            let kf = match (col_shares, &self.shaping) {
                (Some(cs), Some(sh)) => kf - sh.warp_rows(cs, kf * 8.0),
                _ => kf,
            };
            let ky = if stretch != 1.0 && kf > pivot { pivot + (kf - pivot) / stretch } else { kf };
            let mut falloff = (ky - center_y) * t.falloff * 128.0 / 128.0 / v;
            if falloff < 0.0 {
                falloff *= t.falloff_below_mult;
            }
            let lo = min[ku] / t.limit_div;
            let hi = max[ku] / t.limit_div;
            let mix = limit_mix(main[ku], t.main_div);
            let mut mixed = if mix < 0.0 {
                lo
            } else if mix > 1.0 {
                hi
            } else {
                lo + (hi - lo) * mix
            };
            if shaped {
                mixed *= damp;
                if mixed > 0.0 {
                    mixed *= noise_mul;
                }
            }
            let mut value = mixed - falloff;
            if k > sy - t.top_blend {
                let top = ((k - (sy - t.top_blend)) as f32 / (t.top_blend - 1) as f32) as f64;
                value = value * (1.0 - top) + t.top_value * top;
            }
            out[ku] = value;
        }
    }

    /// The shape of every column of a `sx * sz` grid whose first cell is `(x, z)` (index `i * sz + j`): the blended biome height and variation, the depth noise
    /// (`depth`: the noise of those columns), the shaped biomes' terms, the interior rise and the rivers, and the shares each shaped biome has (empty without
    /// [`Shaping`]). Nothing here depends on the row of the density, or on which other columns are asked with it.
    #[allow(clippy::too_many_arguments)]
    fn shape_columns(&self, biomes: &[i32], margin: i32, x: i32, z: i32, sx: i32, sz: i32, interior: Option<&[f32]>, ex: &Extras, depth: &[f64]) -> (Vec<Column>, Vec<shaping::Shares>) {
        let t = &self.config.terrain;
        // the shape of every column (they do not depend on the row)
        let mut cols: Vec<Column> = Vec::with_capacity((sx * sz) as usize);
        // (WG-F2) the shares each shaped biome has in a column, and the tables the wide kernel's shortcuts read
        let mut shares: Vec<shaping::Shares> = Vec::new();
        let sat = self.shaping.as_ref().and_then(|sh| sh.sat(biomes, sx + 2 * margin + 1, sz + 2 * margin + 1));
        let mut i2 = 0usize;
        for i in 0..sx {
            for j in 0..sz {
                let mut variation = 0f32;
                let mut height = 0f32;
                let mut total = 0f32;
                if let Some(sh) = &self.shaping {
                    let mut sw: shaping::Shares = Default::default();
                    (variation, height, total) = sh.blend(biomes, sx + 2 * margin + 1, i, j, &self.biome_weights, t.height_weight_offset, sat.as_ref(), &mut sw);
                    for w in sw.iter_mut() {
                        *w /= total;
                    }
                    shares.push(sw);
                } else {
                    let center = self.biome_source.biome(biomes[(i + 2 + (j + 2) * (sx + 5)) as usize]);
                    for di in -2..=2 {
                        for dj in -2..=2 {
                            let b = self.biome_source.biome(biomes[(i + di + 2 + (j + dj + 2) * (sx + 5)) as usize]);
                            let mut w = self.biome_weights[(di + 2 + (dj + 2) * 5) as usize] / (b.base_height + t.height_weight_offset);
                            if b.base_height > center.base_height {
                                w /= 2.0f32;
                            }
                            variation += b.height_variation * w;
                            height += b.base_height * w;
                            total += w;
                        }
                    }
                }
                variation /= total;
                height /= total;
                let variation = variation * t.variation_mul + t.variation_add;
                let height = (height * t.height_mul - t.height_sub) / t.height_div;
                let mut d = depth[i2] / t.depth_div;
                if d < 0.0 {
                    d = -d * 0.3;
                }
                let mut d3 = d * 3.0 - 2.0;
                if d3 < 0.0 {
                    let mut half = d3 / 2.0;
                    if half < -1.0 {
                        half = -1.0;
                    }
                    d = half / 1.4;
                    d /= 2.0;
                } else {
                    if d3 > 1.0 {
                        d3 = 1.0;
                    }
                    d = d3 / 8.0;
                }
                i2 += 1;
                let mut h = height as f64;
                let v = variation as f64;
                h += d * t.depth_influence;
                h = h * REFERENCE_ROWS / 16.0;
                let center_y = REFERENCE_ROWS / 2.0 + h * 4.0;
                // (tall terrain: rough columns are stretched upwards from the sea level; 1 = the vanilla column)
                let stretch = if t.height_scale != 1.0 {
                    let r = ((v - 0.5) / 0.9).clamp(0.0, 1.0);
                    1.0 + (t.height_scale - 1.0) * (r * r * (3.0 - 2.0 * r))
                } else {
                    1.0
                };
                cols.push(Column { center_y, v, stretch, shaped: false, noise_mul: 1.0, damp: 1.0 });
            }
        }
        // (WG-F2) the terms of the shaped biomes move the columns they have a share in
        if let Some(sh) = &self.shaping {
            // (WG-INTERIOR) the own noise biome of each column and its interior distance (index `i * sz + j`; the 5 x 5 of a chunk)
            let (mut own, mut dist) = (Vec::new(), Vec::new());
            if let Some(d) = interior.filter(|d| d.len() == (sx * sz) as usize) {
                for i in 0..sx {
                    for j in 0..sz {
                        own.push(biomes[(i + margin + (j + margin) * (sx + 2 * margin + 1)) as usize]);
                    }
                }
                dist.extend_from_slice(d);
            }
            sh.apply_terms(&mut cols, &shares, x, z, sx, sz, &own, &dist, &ex.ocean, &ex.regions);
        }
        // (WG-REGION) valleys and canyons: the ground of the biomes / regions that ask for it lowers towards the river layer's rivers
        if let Some(rv) = self.rivers.as_ref().filter(|_| !ex.river_dist.is_empty() && !ex.river_styles.is_empty()) {
            let gw = sx + 4;
            for i in 0..sx {
                for j in 0..sz {
                    let mut styles = [0u8; 25];
                    let mut weights = [0f32; 25];
                    for dj in 0..5 {
                        for di in 0..5 {
                            styles[(di + dj * 5) as usize] = ex.river_styles[(i + di + (j + dj) * gw) as usize];
                            weights[(di + dj * 5) as usize] = self.biome_weights[(di + dj * 5) as usize];
                        }
                    }
                    if styles.iter().all(|&s| s == 0) {
                        continue;
                    }
                    let c = (i * sz + j) as usize;
                    let h0 = cols[c].center_y * 8.0;
                    let (h, rough) = rv.column(h0, cols[c].stretch, ex.river_dist[c], &styles, &weights);
                    cols[c].center_y = h / 8.0;
                    cols[c].v *= rough;
                }
            }
        }
        (cols, shares)
    }

    /// How many rows of the grid the noise has to be evaluated for (WG-D7): from the first row on where every column of the chunk is
    /// certainly air - the noise cannot lift the density above the falloff any more - the rows are skipped. Never fewer than 2, never
    /// more than `sy`. A chunk whose columns reach the top of the grid evaluates them all.
    ///
    /// The bound: the density is `lerp(lo, hi, mix) - falloff` with `|lo|, |hi| <= (2^octaves - 1) * NOISE_BOUND / limit_div` (octave `i`
    /// has amplitude `2^i`). A column with falloff slope `F / v` is air from `y = centre + bound * v / F` upwards.
    fn air_rows(&self, cols: &[Column], pivot: f64, sy: i32) -> i32 {
        let t = &self.config.terrain;
        // (the fade to the top value only lowers a density that is <= 0 when the top value is <= 0)
        if !(t.falloff > 0.0 && t.top_value <= 0.0 && t.limit_div > 0.0) {
            return sy;
        }
        let amp = |o: usize| (2f64.powi(o.min(60) as i32) - 1.0).max(0.0);
        let bound = amp(t.octaves[0]).max(amp(t.octaves[1])) * NOISE_BOUND / t.limit_div;
        let mut need = 2f64;
        for c in cols {
            if !(c.v > 0.0 && c.v.is_finite() && c.center_y.is_finite()) {
                return sy;
            }
            let air_from = c.center_y + bound * c.noise_mul * c.v / t.falloff;
            let row = if air_from <= pivot { air_from } else { pivot + (air_from - pivot) * c.stretch };
            if !row.is_finite() || row >= sy as f64 {
                return sy;
            }
            // (+2: the first row that is certainly air, and the row above it that the cell below it reads)
            need = need.max(row.floor() + 2.0);
        }
        (need as i32).min(sy)
    }

    /// `buildSurfaces`: bedrock, top/filler blocks per biome, ice/water at sea level, sandstone under sand.
    pub fn build_surfaces(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], biomes: &[i32]) {
        self.build_surfaces_ext(chunk_x, chunk_z, blocks, biomes, None);
    }

    /// [`build_surfaces`](Self::build_surfaces) with, for a blended chunk, the surface blend of its columns (WG-C2b): the sea level, the
    /// beach columns, the surface rules of the old config and the old chunk's top block (see [`blend_gen::SurfaceBlend`]).
    pub(crate) fn build_surfaces_ext(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        biomes: &[i32],
        blended: Option<blend_gen::SurfaceBlend<'_>>,
    ) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Surface);
        let sf = &self.config.surface;
        let config_sea = self.config.terrain.sea_level;
        let scale = sf.noise_scale;
        let height = (blocks.len() / 256) as i32;
        let snow_line = sf.snow_line;
        let cells = self.last_cells.as_ref();
        let config = &*self.config;
        // (WG-F2) the surface rules of the custom biomes in this chunk
        let chunk_rules = self.rules.as_ref().and_then(|r| r.chunk(chunk_x, chunk_z, blocks, biomes, &mut self.distances, &mut self.biome_source)).map(Box::new);
        // (WG-SURF2) the metadata the rules place; created by the first non-zero one
        let mut meta: Option<Vec<u8>> = None;
        self.last_meta = None;
        let depth_buffer = self.surface.get_region(
            None,
            chunk_x.wrapping_mul(16),
            chunk_z.wrapping_mul(16),
            0,
            16,
            16,
            1,
            scale * 2.0,
            scale * 2.0,
            scale * 2.0,
        );
        for a in 0..16i32 {
            for b in 0..16i32 {
                let column = (b + a * 16) as usize;
                let sea = blended.as_ref().map_or(config_sea, |bl| bl.sea[column]);
                let beach = blended.as_ref().is_some_and(|bl| bl.beach[column]);
                // (blend zone) a column the old config wins uses the old config's surface rules and, when the old chunk cannot be
                // re-run, its top block
                let (sf, hint) = match &blended {
                    Some(bl) => (bl.rules(column).unwrap_or(sf), bl.top_hint[column]),
                    None => (sf, 0),
                };
                let biome = self.biome_source.biome(biomes[column]);
                let temperature = biome.temperature;
                let depth =
                    (depth_buffer[(a + b * 16) as usize] / sf.depth_div + sf.depth_base + self.random.next_double() * sf.depth_rand)
                        as i32;
                let mut run = -1i32;
                let mut top = biome.surface_block;
                let mut filler = biome.subsurface_block;
                // (WG-SURF2) the metadata that goes with `top` / `filler` (set only by a surface rule)
                let (mut top_meta, mut fill_meta) = (0u8, 0u8);
                // (a tall column starts at its highest block: the air above it changes nothing, and its rows above 127 draw nothing)
                let start = if height > 128 {
                    let col = &blocks[((b * 16 + a) * height) as usize..][..height as usize];
                    crate::chunk::last_nonzero(col).map_or(0, |p| p as i32).max(127)
                } else {
                    127
                };
                for y in (0..=start).rev() {
                    let idx = ((b * 16 + a) * height + y) as usize;
                    // (above the vanilla 128 rows of a tall column there is no bedrock and no draw: the stream of a column is the vanilla one)
                    if y < 128 && y <= self.random.next_int_bounded(sf.bedrock_thickness) {
                        blocks[idx] = block::BEDROCK;
                        continue;
                    }
                    let current = blocks[idx];
                    if current == block::AIR {
                        run = -1;
                    } else if current == block::STONE {
                        if run == -1 {
                            // (WG-E1) the band biome of the cell here, if any, brings its own surface blocks and climate
                            let band = cells.and_then(|c| c.get(b, y, a)).and_then(|id| config.band_biome(id as i32));
                            let (mut surface_block, mut subsurface_block, temperature) =
                                band.map_or((biome.surface_block, biome.subsurface_block, temperature), |bb| (bb.top_block as u8, bb.filler_block as u8, bb.temperature));
                            let (mut surface_meta, mut subsurface_meta) = (0u8, 0u8);
                            if cells.is_some() {
                                top = surface_block;
                                filler = subsurface_block;
                                (top_meta, fill_meta) = (0, 0);
                            }
                            // (WG-F2) the first surface rule of the biome that holds picks the blocks
                            let pick = chunk_rules.as_ref().and_then(|r| r.pick(column, y, sea));
                            if let Some(pk) = &pick {
                                (surface_block, subsurface_block) = (pk.top, pk.filler);
                                top = pk.top;
                                filler = pk.filler;
                                (surface_meta, subsurface_meta) = (pk.top_meta, pk.filler_meta);
                                (top_meta, fill_meta) = (surface_meta, subsurface_meta);
                            }
                            if depth <= 0 {
                                top = block::AIR;
                                filler = block::STONE;
                                (top_meta, fill_meta) = (0, 0);
                            } else if y >= sea - sf.shore_below && y <= sea + sf.shore_above {
                                top = surface_block;
                                filler = subsurface_block;
                                (top_meta, fill_meta) = (surface_meta, subsurface_meta);
                            }
                            if hint != 0 && depth > 0 {
                                (top, filler) = blend_gen::hint_blocks(hint, subsurface_block);
                                (top_meta, fill_meta) = (0, 0);
                            }
                            // (blend zone) the coast between land and sea made of two configs is sand, not a cliff of grass
                            if beach && depth > 0 && (y - sea).abs() <= 2 {
                                top = block::SAND;
                                filler = block::SAND;
                                (top_meta, fill_meta) = (0, 0);
                            }
                            if y < sea && top == block::AIR {
                                top = if temperature < sf.ice_temperature { block::ICE } else { block::WATER };
                                top_meta = 0;
                            }
                            // (WG-SURF2) the rule's own filler thickness
                            run = pick.and_then(|pk| pk.depth).unwrap_or(depth);
                            let (placed, placed_meta) = if y >= sea - 1 {
                                (top, top_meta)
                            } else if let Some((ub, um)) = pick.and_then(|pk| pk.under_water) {
                                (ub, um)
                            } else {
                                (filler, fill_meta)
                            };
                            blocks[idx] = placed;
                            surface2::put_meta(&mut meta, blocks.len(), idx, placed_meta);
                            if pick.is_some_and(|pk| pk.snow_layer) && y + 1 < height && placed != block::AIR && placed != block::WATER && placed != block::ICE && blocks[idx + 1] == block::AIR {
                                blocks[idx + 1] = block::SNOW_LAYER;
                            }
                            // (tall terrain: snow on the ground from the snow line up)
                            if snow_line > 0 && y >= snow_line && y + 1 < height && blocks[idx] != block::AIR && blocks[idx] != block::WATER && blocks[idx] != block::ICE {
                                let above = idx + 1;
                                if blocks[above] == block::AIR {
                                    blocks[above] = block::SNOW_LAYER;
                                }
                            }
                        } else if run > 0 {
                            run -= 1;
                            blocks[idx] = filler;
                            surface2::put_meta(&mut meta, blocks.len(), idx, fill_meta);
                            if run == 0 && filler == block::SAND {
                                run = self.random.next_int_bounded(4);
                                filler = block::SANDSTONE;
                                fill_meta = 0;
                            }
                        }
                    }
                }
            }
        }
        self.last_meta = meta;
    }
}

/// The last two stages of `getChunk` (2 caves, 3 ravines) on a chunk that went through [`OverworldGenerator::generate_base`].
/// `biomes` are the ids of that call (index `x | z << 4`).
#[allow(clippy::too_many_arguments)]
pub fn carve_chunk(
    seed: i64,
    carvers: &CarverConfig,
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    after: &mut dyn FnMut(usize, &[u8]),
) {
    carve_chunk_inner(seed, carvers, &[], chunk_x, chunk_z, blocks, biomes, custom, true, false, after);
}

/// [`carve_chunk`] that also answers the band biome cells the extra carvers made (WG-CAVES2, `ExtraCarver::band_biome`).
#[allow(clippy::too_many_arguments)]
pub fn carve_chunk_tagged(
    seed: i64,
    carvers: &CarverConfig,
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    carve_chunk_inner(seed, carvers, &[], chunk_x, chunk_z, blocks, biomes, custom, true, false, after)
}

/// [`carve_chunk_tagged`] for a config with volcano hollows (WG-VOLC): `anchors` are the regions near the chunk
/// ([`OverworldGenerator::cavity_anchors`]).
#[allow(clippy::too_many_arguments)]
pub fn carve_chunk_anchored(
    seed: i64,
    carvers: &CarverConfig,
    anchors: &[RegionAnchor],
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    carve_chunk_inner(seed, carvers, anchors, chunk_x, chunk_z, blocks, biomes, custom, true, false, after)
}

/// [`carve_chunk_anchored`] with the per-biome cave and ravine amounts of the config (Studio audit C, [`CarveAmounts::of`]; `None` =
/// every biome has the world's caves, exactly [`carve_chunk_anchored`]).
#[allow(clippy::too_many_arguments)]
pub fn carve_chunk_amounts(
    seed: i64,
    carvers: &CarverConfig,
    amounts: Option<&CarveAmounts>,
    anchors: &[RegionAnchor],
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    carve_chunk_inner_amounts(seed, carvers, amounts, anchors, chunk_x, chunk_z, blocks, biomes, custom, true, false, after)
}

/// The region definitions the volcano hollows of a carver config stand in, and their widest reach (WG-VOLC).
fn cavity_regions_of(k: &CarverConfig) -> Option<(Vec<u32>, f64)> {
    let mut defs: Vec<u32> = Vec::new();
    let mut any = false;
    let mut reach = 0.0f64;
    let mut found = false;
    for e in k.extra.iter().filter(|e| e.enabled && e.kind == mc_worldgen_config::ExtraKind::Cavity) {
        let Some(c) = &e.cavity else { continue };
        found = true;
        reach = reach.max(f64::from(c.radius_max) * 1.3 + 6.0);
        if c.cone.region == 0 {
            any = true;
        } else if !defs.contains(&c.cone.region) {
            defs.push(c.cone.region);
        }
    }
    found.then(|| (if any { Vec::new() } else { defs }, reach))
}

/// [`carve_chunk`] for the deep band (WG-D8): a column of 128 rows without column biomes, so the extra carvers ignore their biome lists.
pub fn carve_chunk_deep(seed: i64, carvers: &CarverConfig, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
    let _ = carve_chunk_deep_tagged(seed, carvers, chunk_x, chunk_z, blocks);
}

/// [`carve_chunk_deep`] that also answers the band biome cells the extra carvers made (rows count from y -128: the tags are for world y -128 up).
pub fn carve_chunk_deep_tagged(seed: i64, carvers: &CarverConfig, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) -> Option<CellTags> {
    carve_chunk_inner(seed, carvers, &[], chunk_x, chunk_z, blocks, &[0i32; 256], &crate::biome::CustomBiomes::default(), false, false, &mut |_, _| {}).map(|t| t.at_y0(-128))
}

/// [`carve_chunk_deep_tagged`] for a caller that keeps only the cells: the carvers' surface rules are not applied to `blocks`.
pub fn carve_chunk_deep_tags_only(seed: i64, carvers: &CarverConfig, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) -> Option<CellTags> {
    carve_chunk_inner(seed, carvers, &[], chunk_x, chunk_z, blocks, &[0i32; 256], &crate::biome::CustomBiomes::default(), false, true, &mut |_, _| {}).map(|t| t.at_y0(-128))
}

#[allow(clippy::too_many_arguments)]
fn carve_chunk_inner(
    seed: i64,
    carvers: &CarverConfig,
    anchors: &[RegionAnchor],
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    column_biomes: bool,
    tags_only: bool,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    carve_chunk_inner_amounts(seed, carvers, None, anchors, chunk_x, chunk_z, blocks, biomes, custom, column_biomes, tags_only, after)
}

/// [`carve_chunk_inner`] with the per-biome amounts (Studio audit C). `amounts` is read only with `column_biomes` (the deep band has none).
#[allow(clippy::too_many_arguments)]
fn carve_chunk_inner_amounts(
    seed: i64,
    carvers: &CarverConfig,
    amounts: Option<&CarveAmounts>,
    anchors: &[RegionAnchor],
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    column_biomes: bool,
    tags_only: bool,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    // World.getBiome(x, z) inside the chunk being generated: never loaded yet, so the biome source - the same
    // ids as `biomes` (index x | z << 4).
    let surface_at = |x: i32, z: i32| custom.get(biomes[((x & 15) | (z & 15) << 4) as usize]).surface_block;
    let amounts = if column_biomes { amounts } else { None };
    if carvers.caves.enabled {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Caves);
        match amounts.and_then(|a| a.columns(CarveKind::Caves, biomes)) {
            None => Carver::new(seed, carvers).place(chunk_x, chunk_z, blocks, &surface_at, Carver::cave_start),
            Some(cols) => {
                for pass in 0..cols.passes {
                    Carver::gated(seed, carvers, CarveKind::Caves, pass, &cols).place(chunk_x, chunk_z, blocks, &surface_at, Carver::cave_start);
                }
            }
        }
    }
    after(2, blocks);
    if carvers.ravines.enabled {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Ravines);
        match amounts.and_then(|a| a.columns(CarveKind::Ravines, biomes)) {
            None => Carver::new(seed, carvers).place(chunk_x, chunk_z, blocks, &surface_at, Carver::ravine_start),
            Some(cols) => {
                for pass in 0..cols.passes {
                    Carver::gated(seed, carvers, CarveKind::Ravines, pass, &cols).place(chunk_x, chunk_z, blocks, &surface_at, Carver::ravine_start);
                }
            }
        }
    }
    // the cave builder's extra carvers (WG-F6; none in a vanilla config)
    let tags = if carvers.extra.is_empty() {
        None
    } else if tags_only {
        extra_carvers::carve_extras_tags_only(seed, carvers, (chunk_x, chunk_z), blocks, column_biomes.then_some(biomes), &surface_at)
    } else {
        extra_carvers::carve_extras_anchored(seed, carvers, anchors, (chunk_x, chunk_z), blocks, column_biomes.then_some(biomes), &surface_at)
    };
    after(3, blocks);
    tags
}

/// [`carve_chunk`] for a chunk near chunks another config made (extension `worldgen`, WG-C3). Every carver start (a chunk within the
/// carvers' range) belongs to one config for its whole life: the old one when an old chunk lies within the old config's range of it
/// (that chunk was carved by this very start, so the tunnel is the same in both), the new one otherwise (such a start cannot reach an
/// old chunk). Starts are decided by their own position, so two new chunks next to each other agree and no tunnel ends in a wall.
#[allow(clippy::too_many_arguments)]
fn carve_chunk_mixed(
    seed: i64,
    carvers: &CarverConfig,
    amounts: Option<&CarveAmounts>,
    plan: &CarvePlan,
    anchors: &[RegionAnchor],
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    custom: &crate::biome::CustomBiomes,
    after: &mut dyn FnMut(usize, &[u8]),
) -> Option<CellTags> {
    type StartFn = fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt);
    let surface_at = |x: i32, z: i32| custom.get(biomes[((x & 15) | (z & 15) << 4) as usize]).surface_block;
    let band = |old: &CarverConfig| old.range.max(carvers.range).min(plan.max_band);
    let reach = plan.olds.iter().flatten().map(|c| c.carvers.range).fold(carvers.range, i32::max).min(plan.max_band);
    // (Studio audit C) the per-biome amounts of each config: the new one's, and the old ones' by stamp
    let old_amounts: Vec<Option<CarveAmounts>> = plan.olds.iter().map(|c| c.as_ref().and_then(|c| CarveAmounts::of(c))).collect();
    let mut tags = None;
    for (stage, start) in [(2usize, Carver::cave_start as StartFn), (3, Carver::ravine_start as StartFn)] {
        let _t = crate::gen_timing::scope(if stage == 2 { crate::gen_timing::Stage::Caves } else { crate::gen_timing::Stage::Ravines });
        let enabled = |c: &CarverConfig| if stage == 2 { c.caves.enabled } else { c.ravines.enabled };
        let kind = if stage == 2 { CarveKind::Caves } else { CarveKind::Ravines };
        // the column amounts of each config in this chunk (`None` = all 1: the vanilla carver, one pass)
        let new_cols = amounts.and_then(|a| a.columns(kind, biomes));
        let old_cols: Vec<Option<ColumnAmounts>> = old_amounts.iter().map(|a| a.as_ref().and_then(|a| a.columns(kind, biomes))).collect();
        let passes_of = |cols: &Option<ColumnAmounts>| cols.as_ref().map_or(1, |c| c.passes);
        let passes = old_cols.iter().map(passes_of).fold(passes_of(&new_cols), i32::max);
        for pass in 0..passes {
            // one carver per config and pass: the new one, and the old ones by stamp (a config has none for a pass past its own amounts)
            let make = |used: &CarverConfig, cols: &Option<ColumnAmounts>| -> Option<Carver> {
                match cols {
                    None => (pass == 0).then(|| Carver::new(seed, used)),
                    Some(c) => (pass < c.passes).then(|| Carver::gated(seed, used, kind, pass, c)),
                }
            };
            let mut new_c = make(carvers, &new_cols);
            let mut old_c: Vec<Option<Carver>> = plan.olds.iter().zip(&old_cols).map(|(c, cols)| c.as_ref().and_then(|c| make(&c.carvers, cols))).collect();
            for sx in chunk_x.wrapping_sub(reach)..=chunk_x.wrapping_add(reach) {
                for sz in chunk_z.wrapping_sub(reach)..=chunk_z.wrapping_add(reach) {
                    let old = plan.map.start(sx, sz).and_then(|(d, i)| {
                        let cfg = plan.olds[i].as_ref()?;
                        (d <= band(&cfg.carvers)).then_some(i)
                    });
                    let (carver, used) = match old {
                        Some(i) => (old_c[i].as_mut(), &plan.olds[i].as_ref().expect("config present").carvers),
                        None => (new_c.as_mut(), carvers),
                    };
                    // (a carver only runs for the chunks within its own range of the start, as in `place`)
                    if let Some(carver) = carver {
                        if enabled(used) && (sx - chunk_x).abs() <= used.range && (sz - chunk_z).abs() <= used.range {
                            carver.place_one(sx, sz, chunk_x, chunk_z, blocks, &surface_at, start);
                        }
                    }
                }
            }
        }
        if stage == 3 {
            // the extra carvers (WG-F6): each start belongs to one config as above; the noise caves are the new config's
            let any = !carvers.extra.is_empty() || plan.olds.iter().flatten().any(|c| !c.carvers.extra.is_empty());
            if any {
                let owner = |sx: i32, sz: i32| -> &CarverConfig {
                    let old = plan.map.start(sx, sz).and_then(|(d, i)| {
                        let cfg = plan.olds[i].as_ref()?;
                        (d <= band(&cfg.carvers)).then_some(i)
                    });
                    match old {
                        Some(i) => &plan.olds[i].as_ref().expect("config present").carvers,
                        None => carvers,
                    }
                };
                let foreign = plan.olds.iter().flatten().flat_map(|c| c.carvers.extra.iter()).filter(|e| e.enabled).map(|e| e.reach_chunks()).max().unwrap_or(0);
                tags = extra_carvers::carve_extras_owned(seed, carvers, (chunk_x, chunk_z), blocks, Some(biomes), &surface_at, &owner, foreign, true, anchors);
            }
        }
        after(stage, blocks);
    }
    tags
}

/// The two `Generator` subclasses used by `getChunk`: `CaveWorldCarver` and `RavineWorldCarver`.
struct Carver {
    world_seed: i64,
    range: i32,
    caves: CaveConfig,
    ravines: RavineConfig,
    /// Carved cells below this y are lava; carving stops at `max_y`.
    lava_level: i32,
    max_y: i32,
    /// What the cells below `lava_level` become (lava in vanilla).
    liquid: crate::gen_config::Fill,
    random: JavaRandom,
    /// `RavineWorldCarver.buffer` (instance field, refilled per ravine).
    ravine_widths: [f32; 1024],
    /// Studio audit C: the amount of each column of the chunk (index `x | z << 4`); `None` = every column is carved (vanilla).
    gate: Option<Box<[f32; 256]>>,
    /// The carver kind and pass of a gated carver, and the bar of the current start (a column keeps its cells where its amount is above).
    gate_kind: CarveKind,
    pass: i32,
    bar: f32,
}

type SurfaceAt<'a> = &'a dyn Fn(i32, i32) -> u8;

impl Carver {
    fn new(world_seed: i64, cfg: &CarverConfig) -> Self {
        Self {
            world_seed,
            range: cfg.range,
            caves: cfg.caves,
            ravines: cfg.ravines,
            lava_level: cfg.lava_level,
            max_y: cfg.max_y,
            liquid: cfg.liquid,
            random: JavaRandom::new(0),
            ravine_widths: [0.0; 1024],
            gate: None,
            gate_kind: CarveKind::Caves,
            pass: 0,
            bar: 0.0,
        }
    }

    /// Pass `pass` of a carver whose columns have their own amounts (Studio audit C): the starts of the pass's own world seed (pass 0: the
    /// vanilla ones), each kept in the columns whose amount is above its bar.
    fn gated(world_seed: i64, cfg: &CarverConfig, kind: CarveKind, pass: i32, cols: &ColumnAmounts) -> Self {
        let mut c = Self::new(carve_amounts::pass_seed(world_seed, kind, pass), cfg);
        c.gate = Some(cols.cols.clone());
        c.gate_kind = kind;
        c.pass = pass;
        c
    }

    /// Seeds the `Random` for a start and, for a gated carver, sets the start's bar (a hash of the seed: no draw).
    fn seed_start(&mut self, start_seed: i64) {
        self.random.set_seed(start_seed);
        if self.gate.is_some() {
            self.bar = carve_amounts::start_bar(start_seed, self.gate_kind, self.pass);
        }
    }

    /// One start of [`place`](Self::place): the start chunk (sx, sz) seeded as the loop does (extension `worldgen`: starts of two
    /// configs are interleaved).
    #[allow(clippy::too_many_arguments)]
    fn place_one(
        &mut self,
        sx: i32,
        sz: i32,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        start: fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt),
    ) {
        self.random.set_seed(self.world_seed);
        let mx = self.random.next_long();
        let mz = self.random.next_long();
        let a = (sx as i64).wrapping_mul(mx);
        let b = (sz as i64).wrapping_mul(mz);
        self.seed_start(a ^ b ^ self.world_seed);
        start(self, sx, sz, chunk_x, chunk_z, blocks, surface_at);
    }

    /// `Generator.place(source, world, chunkX, chunkZ, blocks)`.
    fn place(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        start: fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt),
    ) {
        let r = self.range;
        self.random.set_seed(self.world_seed);
        let mx = self.random.next_long();
        let mz = self.random.next_long();
        for sx in chunk_x.wrapping_sub(r)..=chunk_x.wrapping_add(r) {
            for sz in chunk_z.wrapping_sub(r)..=chunk_z.wrapping_add(r) {
                let a = (sx as i64).wrapping_mul(mx);
                let b = (sz as i64).wrapping_mul(mz);
                self.seed_start(a ^ b ^ self.world_seed);
                start(self, sx, sz, chunk_x, chunk_z, blocks, surface_at);
            }
        }
    }

    /// `CaveWorldCarver.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn cave_start(&mut self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], s: SurfaceAt) {
        let c = self.caves;
        let r = &mut self.random;
        let a = r.next_int_bounded(c.count_max) + 1;
        let b = r.next_int_bounded(a) + 1;
        let mut count = r.next_int_bounded(b);
        if !crate::gen_draw::one_in(r, c.rarity) {
            count = 0;
        }
        for _ in 0..count {
            let x = start_x.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let inner = self.random.next_int_bounded(c.y_span) + c.y_off;
            let y = self.random.next_int_bounded(inner) as f64;
            let z = start_z.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let mut tunnels = 1;
            if crate::gen_draw::one_in(&self.random, c.room_chance) {
                // carveRoom(random.nextLong(), ...): the seed is drawn before the room's width.
                let seed = self.random.next_long();
                let mut width = 1.0f32 + self.random.next_float() * 6.0f32;
                if c.size != 1.0 {
                    width *= c.size as f32;
                }
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, 0.0, 0.0, -1, -1, 0.5);
                tunnels += self.random.next_int_bounded(c.extra_tunnels);
            }
            for _ in 0..tunnels {
                let yaw = self.random.next_float() * PI_F * 2.0f32;
                let pitch = (self.random.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
                let mut width = self.random.next_float() * 2.0f32 + self.random.next_float();
                if self.random.next_int_bounded(10) == 0 {
                    width *= self.random.next_float() * self.random.next_float() * 3.0f32 + 1.0f32;
                }
                if c.size != 1.0 {
                    width *= c.size as f32;
                }
                let seed = self.random.next_long();
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, yaw, pitch, 0, 0, 1.0);
            }
        }
    }

    /// `CaveWorldCarver.carveTunnel`.
    #[allow(clippy::too_many_arguments)]
    fn carve_tunnel(
        &mut self,
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        base_width: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut tunnel: i32,
        mut tunnel_count: i32,
        width_height_ratio: f64,
    ) {
        let center_x = chunk_x.wrapping_mul(16).wrapping_add(8) as f64;
        let center_z = chunk_z.wrapping_mul(16).wrapping_add(8) as f64;
        let mut yaw_change = 0f32;
        let mut pitch_change = 0f32;
        let rnd = JavaRandom::new(seed);
        if tunnel_count <= 0 {
            let max = self.range * 16 - 16;
            tunnel_count = max - rnd.next_int_bounded(max / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = tunnel_count / 2;
            room = true;
        }
        let branch_at = rnd.next_int_bounded(tunnel_count / 2) + tunnel_count / 4;
        let steep = rnd.next_int_bounded(6) == 0;
        while tunnel < tunnel_count {
            let width = 1.5 + (sin(tunnel as f32 * PI_F / tunnel_count as f32) * base_width * 1.0f32) as f64;
            let height = width * width_height_ratio;
            let pc = cos(pitch);
            let ps = sin(pitch);
            x += (cos(yaw) * pc) as f64;
            y += ps as f64;
            z += (sin(yaw) * pc) as f64;
            if steep {
                pitch *= 0.92f32;
            } else {
                pitch *= 0.7f32;
            }
            pitch += pitch_change * 0.1f32;
            yaw += yaw_change * 0.1f32;
            pitch_change *= 0.9f32;
            yaw_change *= 0.75f32;
            pitch_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 2.0f32;
            yaw_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 4.0f32;
            if !room && tunnel == branch_at && base_width > 1.0f32 && tunnel_count > 0 {
                let s1 = rnd.next_long();
                let w1 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(
                    s1,
                    chunk_x,
                    chunk_z,
                    blocks,
                    surface_at,
                    x,
                    y,
                    z,
                    w1,
                    yaw - HALF_PI_F,
                    pitch / 3.0f32,
                    tunnel,
                    tunnel_count,
                    1.0,
                );
                let s2 = rnd.next_long();
                let w2 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(
                    s2,
                    chunk_x,
                    chunk_z,
                    blocks,
                    surface_at,
                    x,
                    y,
                    z,
                    w2,
                    yaw + HALF_PI_F,
                    pitch / 3.0f32,
                    tunnel,
                    tunnel_count,
                    1.0,
                );
                return;
            }
            if room || rnd.next_int_bounded(4) != 0 {
                let dx = x - center_x;
                let dz = z - center_z;
                let remaining = (tunnel_count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - remaining * remaining > reach * reach {
                    return;
                }
                if !(x < center_x - 16.0 - width * 2.0)
                    && !(z < center_z - 16.0 - width * 2.0)
                    && !(x > center_x + 16.0 + width * 2.0)
                    && !(z > center_z + 16.0 + width * 2.0)
                {
                    let carved = carve_ellipsoid(
                        chunk_x,
                        chunk_z,
                        blocks,
                        surface_at,
                        (self.lava_level, self.max_y, self.liquid),
                        self.gate.as_deref().map(|g| (g, self.bar)),
                        x,
                        y,
                        z,
                        width,
                        height,
                        // Java: var51 > -0.7 && rx*rx + ry*ry + rz*rz < 1.0 (left to right)
                        |_, rx, rz, ry| ry > -0.7 && rx * rx + ry * ry + rz * rz < 1.0,
                    );
                    if carved && room {
                        break;
                    }
                }
            }
            tunnel += 1;
        }
    }

    /// `RavineWorldCarver.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn ravine_start(&mut self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], s: SurfaceAt) {
        let rv = self.ravines;
        if crate::gen_draw::one_in(&self.random, rv.rarity) {
            let x = start_x.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let inner = self.random.next_int_bounded(rv.y_span) + rv.y_off;
            let y = (self.random.next_int_bounded(inner) + rv.y_min) as f64;
            let z = start_z.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let yaw = self.random.next_float() * PI_F * 2.0f32;
            let pitch = (self.random.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
            let mut width = (self.random.next_float() * 2.0f32 + self.random.next_float()) * 2.0f32;
            if rv.size != 1.0 {
                width *= rv.size as f32;
            }
            let seed = self.random.next_long();
            self.carve_ravine(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, yaw, pitch, 0, 0, rv.height_ratio);
        }
    }

    /// `RavineWorldCarver.carveRavine`.
    #[allow(clippy::too_many_arguments)]
    fn carve_ravine(
        &mut self,
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        base_width: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut tunnel: i32,
        mut tunnel_count: i32,
        width_height_ratio: f64,
    ) {
        let rnd = JavaRandom::new(seed);
        let center_x = chunk_x.wrapping_mul(16).wrapping_add(8) as f64;
        let center_z = chunk_z.wrapping_mul(16).wrapping_add(8) as f64;
        let mut yaw_change = 0f32;
        let mut pitch_change = 0f32;
        if tunnel_count <= 0 {
            let max = self.range * 16 - 16;
            tunnel_count = max - rnd.next_int_bounded(max / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = tunnel_count / 2;
            room = true;
        }
        let mut f = 1.0f32;
        for k in 0..128 {
            if k == 0 || rnd.next_int_bounded(3) == 0 {
                f = 1.0f32 + rnd.next_float() * rnd.next_float() * 1.0f32;
            }
            self.ravine_widths[k] = f * f;
        }
        while tunnel < tunnel_count {
            let w0 = 1.5 + (sin(tunnel as f32 * PI_F / tunnel_count as f32) * base_width * 1.0f32) as f64;
            let h0 = w0 * width_height_ratio;
            let width = w0 * (rnd.next_float() as f64 * 0.25 + 0.75);
            let height = h0 * (rnd.next_float() as f64 * 0.25 + 0.75);
            let pc = cos(pitch);
            let ps = sin(pitch);
            x += (cos(yaw) * pc) as f64;
            y += ps as f64;
            z += (sin(yaw) * pc) as f64;
            pitch *= 0.7f32;
            pitch += pitch_change * 0.05f32;
            yaw += yaw_change * 0.05f32;
            pitch_change *= 0.8f32;
            yaw_change *= 0.5f32;
            pitch_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 2.0f32;
            yaw_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 4.0f32;
            if room || rnd.next_int_bounded(4) != 0 {
                let dx = x - center_x;
                let dz = z - center_z;
                let remaining = (tunnel_count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - remaining * remaining > reach * reach {
                    return;
                }
                if !(x < center_x - 16.0 - width * 2.0)
                    && !(z < center_z - 16.0 - width * 2.0)
                    && !(x > center_x + 16.0 + width * 2.0)
                    && !(z > center_z + 16.0 + width * 2.0)
                {
                    let widths = self.ravine_widths;
                    let carved = carve_ellipsoid(
                        chunk_x,
                        chunk_z,
                        blocks,
                        surface_at,
                        (self.lava_level, self.max_y, self.liquid),
                        self.gate.as_deref().map(|g| (g, self.bar)),
                        x,
                        y,
                        z,
                        width,
                        height,
                        |yy, rx, rz, ry| (rx * rx + rz * rz) * widths[(yy & 127) as usize] as f64 + ry * ry / 6.0 < 1.0,
                    );
                    if carved && room {
                        break;
                    }
                }
            }
            tunnel += 1;
        }
    }
}

/// The shared carving step of `carveTunnel` / `carveRavine`: bail out if any water is in the box (checking only the
/// box's shell plus the bottom layer below it, as the original's `var44 = var59` skip does), else clear stone, dirt
/// and grass inside the shape (flowing lava below y 10) and, where grass was removed above, turn the dirt below it
/// into the biome's surface block. Returns whether it carved (no water found).
///
/// `inside(y, rx, rz, ry)` decides membership (each carver keeps its own expression order).
#[allow(clippy::too_many_arguments)]
fn carve_ellipsoid(
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    surface_at: SurfaceAt,
    (lava_level, max_y, liquid): (i32, i32, crate::gen_config::Fill),
    gate: Option<(&[f32; 256], f32)>,
    x: f64,
    y: f64,
    z: f64,
    width: f64,
    height: f64,
    inside: impl Fn(i32, f64, f64, f64) -> bool,
) -> bool {
    let base_x = chunk_x.wrapping_mul(16);
    let base_z = chunk_z.wrapping_mul(16);
    let mut x0 = floor_d(x - width).wrapping_sub(base_x).wrapping_sub(1);
    let mut x1 = floor_d(x + width).wrapping_sub(base_x).wrapping_add(1);
    let mut y0 = floor_d(y - height).wrapping_sub(1);
    let mut y1 = floor_d(y + height).wrapping_add(1);
    let mut z0 = floor_d(z - width).wrapping_sub(base_z).wrapping_sub(1);
    let mut z1 = floor_d(z + width).wrapping_sub(base_z).wrapping_add(1);
    if x0 < 0 {
        x0 = 0;
    }
    if x1 > 16 {
        x1 = 16;
    }
    if y0 < 1 {
        y0 = 1;
    }
    // (the column height of the block array: 128 in vanilla, more for a tall chunk; the carvers never reach its top row)
    let col_h = (blocks.len() / 256) as i32;
    let max_y = max_y.min(col_h - 1);
    if y1 > max_y {
        y1 = max_y;
    }
    if z0 < 0 {
        z0 = 0;
    }
    if z1 > 16 {
        z1 = 16;
    }
    // (a flooded cave: water in the box below the fill level is the cave's own, only water above it stops the carving)
    let water_floor = if liquid == crate::gen_config::Fill::Water { lava_level } else { 0 };
    let mut water = false;
    let mut bx = x0;
    while !water && bx < x1 {
        let mut bz = z0;
        while !water && bz < z1 {
            let mut by = y1 + 1;
            while !water && by >= y0 - 1 {
                let idx = (bx * 16 + bz) * col_h + by;
                if (0..col_h).contains(&by) {
                    let b = blocks[idx as usize];
                    if (b == block::FLOWING_WATER || b == block::WATER) && by >= water_floor {
                        water = true;
                    }
                    if by != y0 - 1 && bx != x0 && bx != x1 - 1 && bz != z0 && bz != z1 - 1 {
                        by = y0;
                    }
                }
                by -= 1;
            }
            bz += 1;
        }
        bx += 1;
    }
    if water {
        return false;
    }
    for bx in x0..x1 {
        let rx = (bx.wrapping_add(base_x) as f64 + 0.5 - x) / width;
        for bz in z0..z1 {
            // (Studio audit C) a column whose biome amount is not above the start's bar keeps its blocks; the water test above and the
            // return value are the unmasked carver's
            if let Some((amounts, bar)) = gate {
                if !(amounts[(bx | bz << 4) as usize] > bar) {
                    continue;
                }
            }
            let rz = (bz.wrapping_add(base_z) as f64 + 0.5 - z) / width;
            let mut idx = (bx * 16 + bz) * col_h + y1;
            let mut grass = false;
            if rx * rx + rz * rz < 1.0 {
                let mut by = y1 - 1;
                while by >= y0 {
                    let ry = (by as f64 + 0.5 - y) / height;
                    if inside(by, rx, rz, ry) {
                        let b = blocks[idx as usize];
                        if b == block::GRASS {
                            grass = true;
                        }
                        if b == block::STONE || b == block::DIRT || b == block::GRASS {
                            if by < lava_level {
                                blocks[idx as usize] = match liquid {
                                    crate::gen_config::Fill::Lava => block::FLOWING_LAVA,
                                    crate::gen_config::Fill::Water => block::WATER,
                                    crate::gen_config::Fill::Air => block::AIR,
                                };
                            } else {
                                blocks[idx as usize] = block::AIR;
                                // (tall terrain: the snow layer on the carved block falls with it; the surface builder of a vanilla config places none)
                                if (idx % col_h) + 1 < col_h && blocks[(idx + 1) as usize] == block::SNOW_LAYER {
                                    blocks[(idx + 1) as usize] = block::AIR;
                                }
                                if grass && blocks[(idx - 1) as usize] == block::DIRT {
                                    blocks[(idx - 1) as usize] = surface_at(bx.wrapping_add(base_x), bz.wrapping_add(base_z));
                                }
                            }
                        }
                    }
                    idx -= 1;
                    by -= 1;
                }
            }
        }
    }
    true
}

// Tests: force the old path (both limit noises everywhere) on this thread.
#[cfg(test)]
thread_local! {
    static FULL_LIMIT_NOISE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The blend factor of the two limit noises at a point (vanilla: `(main / mainDiv + 1) / 2`).
#[inline]
fn limit_mix(main: f64, main_div: f64) -> f64 {
    (main / main_div + 1.0) / 2.0
}

/// Which points read the low (`.0`) and the high (`.1`) limit noise: `mix < 0` reads only the low one, `mix > 1` only the high
/// one, anything else (the lerp range, NaN) both.
fn limit_need_masks(main: &[f64], main_div: f64) -> (Vec<bool>, Vec<bool>) {
    #[cfg(test)]
    if FULL_LIMIT_NOISE.with(|f| f.get()) {
        return (vec![true; main.len()], vec![true; main.len()]);
    }
    let mut lo = Vec::with_capacity(main.len());
    let mut hi = Vec::with_capacity(main.len());
    for &m in main {
        let mix = limit_mix(m, main_div);
        lo.push(!(mix > 1.0));
        hi.push(!(mix < 0.0));
    }
    (lo, hi)
}
