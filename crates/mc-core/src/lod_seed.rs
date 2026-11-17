//! SEEDGEN-LOD slice S1 (`docs/extensions/lod/SEEDGEN-LOD-PLAN.md` section 2.3; **not vanilla**, an extension): the sampler. It makes distant-terrain
//! sections (`mc_lod`, `Source::Seed`) straight from the world's seed and generator config, on the caller's thread, with the generator the server itself
//! uses ([`OverworldGenerator`], the stages `generate_base` runs: terrain, surface rules, formations, strata; no caves, ravines, ores, population or
//! structures). It never makes a `Chunk` or a `World`, never opens a region file and reads no clock: the sections of a node are a pure function of
//! (seed, config, bounds, node).
//!
//! - **Level 0** (a node is 2 x 2 chunks): the generator's raw chunk becomes the voxels the voxelizer ([`crate::lod_vox`]) would make of the chunk after
//!   `populateHeightMap` (straight-down sky light, the column's biome, the metadata the surface rules placed), then ice and snow by the population's rule
//!   (cold biome, at the precipitation height). The Deep (y < 0) is not made: its rows are absent (slice S7).
//! - **Level 1** (4 x 4 chunks): the level-0 sections of its eight children reduced by the mip rule (`mc_lod::mip::downsample`), exactly the chain a real
//!   chunk goes through.
//! - **Level 2 and up**: heights only, at the voxel spacing, from the density columns (`corner_tops_cols`, or the whole grid for a config whose density
//!   reads its surroundings); the biome's top and filler blocks, water to the sea level, snow and ice in cold biomes. An approximation of what the mips of
//!   the real chunks would show; a level-L node is made at level L and never pays for level 0.
//!
//! The sampler holds a generator (`!Send`): make one per worker thread from the [`SeedInfo`], which is `Send`.

use crate::block;
use crate::overworld::OverworldGenerator;
use crate::lod_vox::{class_table, ChunkColumn, SLAB_HEIGHT, SLAB_VOLUME};
use mc_lod::mesh::{water_fill_meta, WATER_DROP};
use mc_lod::mip::downsample;
use mc_lod::select::column_y_range;
use mc_lod::voxel::{self, Voxel};
use mc_lod::{Section, SectionKey, Source, MAX_LEVEL};
use mc_worldgen_config::{BaseKind, GenConfig, WorldBounds, WorldgenConfig, ENGINE_VERSION};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

/// The largest generator config (JSON bytes) a client reads from a server.
pub const MAX_WIRE_CONFIG: usize = 16 << 20;

/// Bumped when the sampler's output changes (it is part of the stamp of every section it makes).
pub const SAMPLER_VERSION: u32 = 2;

/// The sky light the air of a seed-made level-0 section never falls below (the sampler lights straight down only, so the air under an overhang or in a recess would be 0
/// and every face seen inside it black; a real chunk has the light the server spread sideways, grey there). Water keeps its depth falloff.
pub const SEED_SHADE_SKY: u8 = 12;

const ICE: u8 = 79;
const SNOW_LAYER: u8 = 78;
const WATER_STILL: u8 = 9;
const WATER_FLOWING: u8 = 8;
/// Population freezes water and puts snow where the biome is this cold or colder.
const FREEZE_TEMPERATURE: f32 = 0.15;
/// The height of a Beta 1.7.3 chunk's columns.
const BETA_HEIGHT: usize = 128;
/// Blocks of filler under the top block of a level-2-and-up column.
const FILLER_DEPTH: i32 = 3;

/// What the sampler needs to know of a world: all of it `Send`, and all of it what the server sends the client in `GenInfo` (slice S3).
#[derive(Clone, Debug)]
pub struct SeedInfo {
    pub seed: i64,
    pub config: Arc<GenConfig>,
    pub bounds: WorldBounds,
}

impl SeedInfo {
    pub fn new(seed: i64, config: Arc<GenConfig>, bounds: WorldBounds) -> SeedInfo {
        SeedInfo { seed, config, bounds }
    }

    /// A world of a built-in worldgen preset (`more-mountains`, `grand-range`, ...; benches of the view).
    pub fn preset(seed: i64, id: &str) -> Option<SeedInfo> {
        mc_worldgen_config::presets::preset(id).map(|w| SeedInfo::new(seed, Arc::new(w.gen), WorldBounds::VANILLA))
    }

    /// The vanilla 1.6.4 default world of a seed (benches and tests of the view).
    pub fn vanilla(seed: i64) -> SeedInfo {
        SeedInfo::new(seed, Arc::new(GenConfig::vanilla(crate::biome_layer::WorldGeneratorType::Default)), WorldBounds::VANILLA)
    }

    /// The seed and the generator config of a single-player save: `level.dat`'s seed and generator type, and the active config and bounds of its `worldgen/`
    /// folder when it has one (else the vanilla config of the type). `None` for a superflat world or a save that cannot be read.
    pub fn from_save(save_dir: &Path) -> Option<SeedInfo> {
        use crate::biome_layer::WorldGeneratorType;
        let bytes = std::fs::read(save_dir.join("level.dat")).ok()?;
        let crate::level::LevelLoad::Loaded { data, .. } = crate::level::load_level(Some(&bytes), None) else { return None };
        let ty = match data.generator_key() {
            "flat" => return None,
            "largeBiomes" => WorldGeneratorType::LargeBiomes,
            "default_1_1" => WorldGeneratorType::Default11,
            _ => WorldGeneratorType::Default,
        };
        match mc_worldgen_config::WorldGenStore::open(save_dir) {
            Ok(Some(store)) => {
                let cfg = store.active_config().ok()?;
                let bounds = WorldBounds::load(save_dir).ok()?;
                Some(SeedInfo { seed: data.seed, config: Arc::new(cfg.gen), bounds })
            }
            Ok(None) => Some(SeedInfo { seed: data.seed, config: crate::gen_config::for_world(ty), bounds: WorldBounds::VANILLA }),
            Err(_) => None,
        }
    }

    /// What a server sends a client so that it can make the distant terrain itself (`mc_net::gen_channel`, L4): the seed, the bounds, the engine and sampler
    /// versions and the generator config (JSON, deflated). The config is the active version's: a world that was generated by older versions of its config
    /// shows its newer terrain in the far field (the same limit as a single-player save, see [`SeedInfo::from_save`]).
    pub fn to_wire(&self) -> Vec<u8> {
        use std::io::Write;
        let mut v = Vec::with_capacity(64 * 1024);
        v.extend_from_slice(&self.seed.to_be_bytes());
        v.extend_from_slice(&self.bounds.min_y.to_be_bytes());
        v.extend_from_slice(&self.bounds.max_y.to_be_bytes());
        v.extend_from_slice(&ENGINE_VERSION.to_be_bytes());
        v.extend_from_slice(&SAMPLER_VERSION.to_be_bytes());
        let json = serde_json::to_vec(&*self.config).unwrap_or_default();
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let _ = z.write_all(&json);
        v.extend_from_slice(&z.finish().unwrap_or_default());
        v
    }

    /// [`SeedInfo::to_wire`]'s inverse. `None` for bytes that do not decode, a world of another engine or sampler version (its terrain would not be the
    /// server's: the client then builds nothing from the seed), bounds that are not multiples of 16 or a config of more than [`MAX_WIRE_CONFIG`] bytes.
    pub fn from_wire(data: &[u8]) -> Option<SeedInfo> {
        use std::io::Read;
        if data.len() < 24 {
            return None;
        }
        let seed = i64::from_be_bytes(data[0..8].try_into().ok()?);
        let (min_y, max_y) = (i32::from_be_bytes(data[8..12].try_into().ok()?), i32::from_be_bytes(data[12..16].try_into().ok()?));
        let (engine, sampler) = (u32::from_be_bytes(data[16..20].try_into().ok()?), u32::from_be_bytes(data[20..24].try_into().ok()?));
        if engine != ENGINE_VERSION || sampler != SAMPLER_VERSION {
            return None;
        }
        if min_y % 16 != 0 || max_y % 16 != 0 || min_y >= max_y || !(-4096..=4096).contains(&min_y) || !(-4096..=4096).contains(&max_y) {
            return None;
        }
        let mut json = Vec::new();
        flate2::read::ZlibDecoder::new(&data[24..]).take(MAX_WIRE_CONFIG as u64 + 1).read_to_end(&mut json).ok()?;
        if json.len() > MAX_WIRE_CONFIG {
            return None;
        }
        let config: GenConfig = serde_json::from_slice(&json).ok()?;
        Some(SeedInfo { seed, config: Arc::new(config), bounds: WorldBounds { min_y, max_y } })
    }

    /// The `stamp` of every section made from this world: a hash of the config, the bounds, the engine and the sampler version (the seed is part of the
    /// config's cache folder, not of the stamp). A different value means the cached seed sections are stale ([`mc_lod::LodStore::purge_stale_seed`]).
    pub fn stamp(&self) -> u32 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        // COMPAT audit 1116 (2): the config goes in as the save file's hash text (default-stripped, canonical), not as its Debug text: a new config field
        // that holds its default changes the Debug text of every world, and every client's seed LOD would be purged and rebuilt for nothing.
        let config = WorldgenConfig::new("", BaseKind::VanillaDefault, (*self.config).clone()).hash_input();
        let text = format!("{config}|{}..{}|{ENGINE_VERSION}|{SAMPLER_VERSION}|{}", self.bounds.min_y, self.bounds.max_y, self.seed);
        for b in text.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        (h ^ (h >> 32)) as u32
    }

    /// Whether the sampler can make this world (the Beta 1.7.3 terrain and the Beta regions are slice S6).
    pub fn supported(&self) -> bool {
        Sampler::new(self).is_some()
    }
}

/// What a sampler did (the benchmarks and the debug line).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SamplerStats {
    /// Raw chunks generated (levels 0 and 1).
    pub chunks: u64,
    /// Density columns evaluated (level 2 and up).
    pub samples: u64,
}

pub struct Sampler {
    info: SeedInfo,
    gen: OverworldGenerator,
    /// L12: the Beta 1.7.3 generator of a world that is Beta's everywhere (`config.beta`); its chunks are 128 high and made without their caves.
    beta: Option<Arc<crate::beta::BetaGenerator>>,
    stamp: u32,
    /// Blocks in a raw column.
    height: usize,
    buf: Vec<u8>,
    pub stats: SamplerStats,
    /// Ice and snow by the population's rule (on; the tests switch it off to compare with the generator's stages alone).
    pub freeze: bool,
}

impl Sampler {
    /// Every overworld the server can generate: the 1.6.4 generator with any config (presets, layers, bands, formations, strata), a world with Beta
    /// 1.7.3 regions (L12: the chunks whose columns are Beta's come from the Beta generator, the edge bands from the generator's own blend) and a world
    /// that is Beta 1.7.3 everywhere (`config.beta`). (A superflat world has no seed terrain: it has no `SeedInfo`.)
    pub fn new(info: &SeedInfo) -> Option<Sampler> {
        let mut gen = OverworldGenerator::with_config(info.seed, info.config.clone());
        gen.set_top(info.bounds.max_y);
        let beta = info.config.beta.as_ref().map(|_| Arc::new(crate::beta::BetaGenerator::new(info.seed)));
        let height = if beta.is_some() { BETA_HEIGHT } else { gen.column_height() };
        Some(Sampler { info: info.clone(), gen, beta, stamp: info.stamp(), height, buf: Vec::new(), stats: SamplerStats::default(), freeze: true })
    }

    pub fn stamp(&self) -> u32 {
        self.stamp
    }

    pub fn info(&self) -> &SeedInfo {
        &self.info
    }

    /// The generator's raw chunk without caves and population: blocks `(x * 16 + z) * H + y`, the column biomes (`x | z << 4`) and the metadata plane.
    fn raw(&mut self, cx: i32, cz: i32) -> ([u8; 256], Option<Box<[u8]>>) {
        self.stats.chunks += 1;
        if let Some(b) = self.beta.as_ref() {
            // (a Beta world: `ChunkSource.getChunk`'s Beta branch without the caves; its climate biomes are the config's `beta_*` band biomes, ids 40..=50)
            let raw = b.generate_surface(cx, cz);
            self.buf.clear();
            self.buf.extend_from_slice(&raw.blocks);
            let mut ids = [0u8; 256];
            for x in 0..16 {
                for z in 0..16 {
                    ids[z << 4 | x] = 40 + raw.biomes[x * 16 + z] as u8;
                }
            }
            return (ids, None);
        }
        if self.gen.has_beta_regions() {
            if let Some(raw) = self.gen.beta_core_raw(cx, cz) {
                self.buf = raw.blocks;
                return (raw.biomes, None);
            }
        }
        self.buf.clear();
        self.buf.resize(256 * self.height, 0);
        let biomes = self.gen.generate_base(cx, cz, &mut self.buf, &mut |_, _| {});
        let _ = self.gen.take_band_cells();
        let mut ids = [0u8; 256];
        for (o, b) in ids.iter_mut().zip(biomes.iter()) {
            *o = *b as u8;
        }
        (ids, self.gen.take_meta())
    }

    /// The raw chunk as `lod_vox::voxelize` would see it after `populateHeightMap`, with or without the freeze of the population. Not public API of the
    /// service: the tests compare it with the voxelizer.
    pub fn column_with(&mut self, cx: i32, cz: i32, freeze: bool) -> ChunkColumn {
        let (biomes, mut meta) = self.raw(cx, cz);
        if freeze {
            self.freeze(&biomes, &mut meta);
        }
        let h = self.height;
        let b = self.info.bounds;
        let (min_sy, max_sy) = (b.min_y.div_euclid(SLAB_HEIGHT), (b.max_y - 1).div_euclid(SLAB_HEIGHT));
        let mut slabs: Vec<Option<Vec<Voxel>>> = Vec::new();
        // which 16-row halves hold a block (a half without one is open air, as in the voxelizer)
        let mut half_has = vec![false; h / 16 + 1];
        for (hy, slot) in half_has.iter_mut().enumerate().take(h / 16) {
            let (y0, y1) = (hy * 16, hy * 16 + 16);
            *slot = (0..256usize).any(|c| self.buf[c * h + y0..c * h + y1].iter().any(|&id| id != 0));
        }
        for sy in min_sy..=max_sy {
            let y0 = sy * SLAB_HEIGHT;
            let present = y0 >= 0 && (y0 as usize) < h && (half_has[(y0 / 16) as usize] || half_has.get((y0 / 16 + 1) as usize).copied().unwrap_or(false));
            slabs.push(present.then(|| (0..SLAB_VOLUME).map(|i| voxel::pack(0, biomes[i & 255], 0xF0)).collect()));
        }
        // (opacity per id, looked up when first met: the table panics for ids no block has)
        let mut opacity: [Option<u8>; 256] = [None; 256];
        for x in 0..16usize {
            for z in 0..16usize {
                let col = (x * 16 + z) * h;
                let biome = biomes[z << 4 | x];
                let mut light = 15i32;
                for y in (0..h).rev() {
                    let id = self.buf[col + y];
                    // (populateHeightMap: straight down from the top, the row 0 is never lit, an opaque block ends the light; air keeps the shade floor [`SEED_SHADE_SKY`])
                    let op = *opacity[id as usize].get_or_insert_with(|| block::opacity(id as i32).clamp(0, 255) as u8);
                    light = (light - op as i32).max(0);
                    let hy = y / 16;
                    if !half_has[hy] {
                        continue;
                    }
                    let sy = (y as i32).div_euclid(SLAB_HEIGHT);
                    let Some(Some(slab)) = slabs.get_mut((sy - min_sy) as usize) else { continue };
                    let sky = if y == 0 { 0 } else if id == 0 { (light as u8).max(SEED_SHADE_SKY) } else { light as u8 };
                    let state = if id == 0 {
                        0
                    } else {
                        let m = match &meta {
                            Some(p) if !matches!(id, 8..=11) => {
                                let i = col + y;
                                (p[i >> 1] >> ((i & 1) * 4)) & 15
                            }
                            _ => 0,
                        };
                        (id as u16) << 4 | m as u16
                    };
                    slab[(((y as i32) & 31) as usize) << 8 | z << 4 | x] = voxel::pack(state, biome, sky << 4);
                }
            }
        }
        ChunkColumn { dim: 0, cx, cz, stamp: self.stamp, min_sy, slabs: slabs.into_iter().map(|s| s.map(Vec::into_boxed_slice)).collect() }
    }

    /// The population's ice and snow: where the biome is cold, the water under the precipitation height freezes and a snow layer falls on the block
    /// that blocks movement there (no leaves or trees are made, so the precipitation height is the terrain's).
    fn freeze(&mut self, biomes: &[u8; 256], meta: &mut Option<Box<[u8]>>) {
        let h = self.height;
        let blocks = &mut self.buf;
        for x in 0..16usize {
            for z in 0..16usize {
                let biome = self.gen.biome_source.biome(biomes[z << 4 | x] as i32);
                if biome.temperature > FREEZE_TEMPERATURE {
                    continue;
                }
                let col = (x * 16 + z) * h;
                // getPrecipitationHeight: one above the highest block that blocks movement or is a liquid
                let Some(top) = (0..h).rev().find(|&y| blocks[col + y] != 0 && stops_precipitation(blocks[col + y])).map(|y| y + 1) else { continue };
                if top == 0 {
                    continue;
                }
                let mut below = blocks[col + top - 1];
                if below == WATER_STILL || below == WATER_FLOWING {
                    // (the metadata of a world's water is 0: a source)
                    blocks[col + top - 1] = ICE;
                    clear_meta(meta, col + top - 1);
                    below = ICE;
                }
                if top < h && blocks[col + top] == 0 && below != 0 && below != ICE && snow_stays_on(below) {
                    blocks[col + top] = SNOW_LAYER;
                    clear_meta(meta, col + top);
                }
            }
        }
    }

    /// The level-0 column of a chunk with the population's freeze: what the distant terrain shows of it.
    pub fn column(&mut self, cx: i32, cz: i32) -> ChunkColumn {
        self.column_with(cx, cz, self.freeze)
    }

    fn l0_node(&mut self, x: i32, z: i32) -> BTreeMap<i32, Section> {
        let mut dense: BTreeMap<i32, Vec<Voxel>> = BTreeMap::new();
        for (qx, qz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let c = self.column(x * 2 + qx, z * 2 + qz);
            for (si, slab) in c.slabs.iter().enumerate() {
                let Some(v) = slab else { continue };
                let sy = c.min_sy + si as i32;
                let d = dense.entry(sy).or_insert_with(|| vec![voxel::OPEN_AIR; mc_lod::SECTION_VOLUME]);
                let (ox, oz) = ((qx * 16) as usize, (qz * 16) as usize);
                for y in 0..32usize {
                    for zz in 0..16usize {
                        let dst = voxel::index(ox, y, oz + zz);
                        d[dst..dst + 16].copy_from_slice(&v[(y << 8) | (zz << 4)..][..16]);
                    }
                }
            }
        }
        let table = class_table();
        dense
            .into_iter()
            .filter_map(|(sy, d)| {
                let s = Section::from_voxels(SectionKey::new(0, 0, x, sy, z), Source::Seed, self.stamp, d, table);
                (!s.is_all_air()).then_some((sy, s))
            })
            .collect()
    }

    fn l1_node(&mut self, x: i32, z: i32) -> BTreeMap<i32, Section> {
        let kids: Vec<BTreeMap<i32, Section>> = (0..4).map(|i| self.l0_node(x * 2 + (i & 1), z * 2 + (i >> 1))).collect();
        let table = class_table();
        let mut out = BTreeMap::new();
        let rows: std::collections::BTreeSet<i32> = kids.iter().flat_map(|k| k.keys().map(|sy| sy.div_euclid(2))).collect();
        for sy1 in rows {
            let key = SectionKey::new(0, 1, x, sy1, z);
            let refs: [Option<&Section>; 8] = std::array::from_fn(|i| {
                let (dx, dz, dy) = (i & 1, (i >> 1) & 1, (i >> 2) & 1);
                kids[dz * 2 + dx].get(&(sy1 * 2 + dy as i32))
            });
            let s = downsample(key, &refs, table);
            if !s.is_all_air() {
                out.insert(sy1, s);
            }
        }
        out
    }

    /// The ground and surface heights (`corner_tops`' numbers) of the 32 x 32 voxel columns of a node of level 2 or more, index `vz * 32 + vx`, and the
    /// world block each was sampled at. A voxel column is sampled at its corner (level 2) or its middle (level 3 and up; the density grid's columns are 4 blocks apart).
    pub fn heights(&mut self, level: u8, x: i32, z: i32) -> Vec<(u16, u16)> {
        self.sample_cols(level, x, z).into_iter().map(|(g, s, _)| (g, s)).collect()
    }

    /// V2-2 (T7): the horizon field's tile of the level-4 node `(x, z)` (512 blocks, 32 x 32 chunk cells): conservative `lo` / `hi` of each cell from
    /// [`Sampler::heights`] (see [`mc_lod::horizon::Tile::from_heights`]). One call is the cost of one level-4 seed node's height pass (no sections made).
    pub fn horizon_tile(&mut self, x: i32, z: i32) -> mc_lod::horizon::Tile {
        let h = self.heights(4, x, z);
        mc_lod::horizon::Tile::from_heights(&h, self.info.config.terrain.sea_level)
    }

    /// [`Sampler::heights`] with the column's biome where it is not the 1.6.4 layers' (a Beta world, the Beta chunks of a region world: those chunks are made
    /// whole, a few ms each, and read at the column; every other chunk reads its density column as before).
    fn sample_cols(&mut self, level: u8, x: i32, z: i32) -> Vec<(u16, u16, Option<u8>)> {
        debug_assert!(level >= 2);
        let mut out = vec![(0u16, 0u16, None); 32 * 32];
        type Cols = Vec<(i32, i32, usize)>;
        let mut by_chunk: HashMap<(i32, i32), Cols> = HashMap::new();
        for vz in 0..32usize {
            for vx in 0..32usize {
                let (wx, wz) = sample_block(level, x, vx as i32, z, vz as i32);
                by_chunk.entry((wx >> 4, wz >> 4)).or_default().push(((wx & 15) / 4, (wz & 15) / 4, vz * 32 + vx));
            }
        }
        for ((cx, cz), cols) in by_chunk {
            self.stats.samples += cols.len() as u64;
            if self.beta.is_some() || self.gen.beta_touches(cx, cz) {
                let (ids, _) = self.raw(cx, cz);
                let h = self.height;
                for &(i, j, n) in &cols {
                    let (bx, bz) = ((i * 4) as usize, (j * 4) as usize);
                    let col = (bx * 16 + bz) * h;
                    let (mut ground, mut surface) = (0usize, None);
                    for y in (0..h).rev() {
                        let id = self.buf[col + y];
                        if id != 0 && surface.is_none() {
                            surface = Some(y);
                        }
                        if id == 1 {
                            ground = y;
                            break;
                        }
                    }
                    let surface = surface.unwrap_or(0).max(ground);
                    out[n] = (ground as u16, surface as u16, Some(ids[bz << 4 | bx]));
                }
                continue;
            }
            let ij: Vec<(i32, i32)> = cols.iter().map(|&(i, j, _)| (i, j)).collect();
            match self.gen.corner_tops_cols(cx, cz, &ij) {
                Some(v) => {
                    for (&(_, _, n), r) in cols.iter().zip(v) {
                        out[n] = (r.0, r.1, None);
                    }
                }
                None => {
                    let (ground, surface) = self.gen.corner_tops(cx, cz);
                    for &(i, j, n) in &cols {
                        out[n] = (ground[(i | j << 2) as usize], surface[(i | j << 2) as usize], None);
                    }
                }
            }
        }
        out
    }

    fn far_node(&mut self, level: u8, x: i32, z: i32) -> BTreeMap<i32, Section> {
        let hs = self.sample_cols(level, x, z);
        let size = 1i64 << level;
        let sea = self.info.config.terrain.sea_level;
        let top_cap = self.height as i32 - 1;
        let mut cols: Vec<FarCol> = Vec::with_capacity(1024);
        for vz in 0..32usize {
            for vx in 0..32usize {
                let (wx, wz) = sample_block(level, x, vx as i32, z, vz as i32);
                let (ground, surface, made) = hs[vz * 32 + vx];
                let b = match made {
                    Some(b) => i32::from(b),
                    None => self.gen.biome_source.get_biomes(wx, wz, 1, 1).first().copied().unwrap_or(1),
                };
                let biome = self.gen.biome_source.biome(b);
                let g = (ground as i32).min(top_cap);
                let s = (surface as i32).min(top_cap).max(g);
                cols.push(FarCol::new(g, s, sea, b as u8, biome.surface_block, biome.subsurface_block, biome.temperature <= FREEZE_TEMPERATURE));
            }
        }
        let table = class_table();
        let row_span = size * 32;
        let max_s = cols.iter().map(|c| c.s).max().unwrap_or(0) as i64;
        let mut out = BTreeMap::new();
        // (rows below y 0 are the Deep: not made)
        for sy in 0..=(max_s / row_span) as i32 {
            let mut dense = vec![voxel::OPEN_AIR; mc_lod::SECTION_VOLUME];
            for vz in 0..32usize {
                for vx in 0..32usize {
                    let c = &cols[vz * 32 + vx];
                    for vy in 0..32usize {
                        let lo = (sy as i64 * 32 + vy as i64) * size;
                        dense[voxel::index(vx, vy, vz)] = c.voxel(lo, size);
                    }
                }
            }
            let s = Section::from_voxels(SectionKey::new(0, level, x, sy, z), Source::Seed, self.stamp, dense, table);
            if !s.is_all_air() {
                out.insert(sy, s);
            }
        }
        out
    }

    /// The non-empty sections of column node `(level, x, z)` of the overworld, by row. The same node always gives the same sections.
    pub fn node(&mut self, level: u8, x: i32, z: i32) -> BTreeMap<i32, Section> {
        assert!(level <= MAX_LEVEL, "level {level}");
        let rows = column_y_range(level);
        let mut m = match level {
            0 => self.l0_node(x, z),
            1 => self.l1_node(x, z),
            _ => self.far_node(level, x, z),
        };
        m.retain(|sy, _| rows.contains(sy));
        m
    }
}

/// The world block a voxel column of a level-2-or-more node is sampled at.
fn sample_block(level: u8, x: i32, vx: i32, z: i32, vz: i32) -> (i32, i32) {
    let size = 1i64 << level;
    let off = if level >= 3 { size / 2 } else { 0 };
    (((x as i64 * 32 + vx as i64) * size + off) as i32, ((z as i64 * 32 + vz as i64) * size + off) as i32)
}

fn stops_precipitation(id: u8) -> bool {
    block::by_id(id as i32).is_some_and(|b| {
        let p = b.material.props();
        p.blocks_movement || p.liquid
    })
}

/// `SnowLayer.canPlaceBlockAt` over a block that is not a snow layer, and `canSnowFall`'s "blocks movement".
fn snow_stays_on(below: u8) -> bool {
    let Some(b) = block::by_id(below as i32) else { return false };
    (below == 18 || b.is_solid_render_fn) && b.material.props().blocks_movement
}

fn clear_meta(meta: &mut Option<Box<[u8]>>, idx: usize) {
    if let Some(p) = meta.as_mut() {
        p[idx >> 1] &= !(15 << ((idx & 1) * 4));
    }
}

/// One voxel column of a level-2-or-more node.
struct FarCol {
    /// Highest stone, and the highest block (the water surface over a sea).
    g: i32,
    s: i32,
    biome: u8,
    top: u8,
    filler: u8,
    cold: bool,
    sea: i32,
}

impl FarCol {
    fn new(g: i32, s: i32, sea: i32, biome: u8, surface: u8, subsurface: u8, cold: bool) -> FarCol {
        // (under water the floor is sand near the shore and the biome's filler deeper)
        let under = g < sea - 1;
        let (top, filler) = if under { (if g >= sea - 4 { 12 } else { subsurface }, subsurface) } else { (surface, subsurface) };
        FarCol { g, s, biome, top, filler, cold, sea, }
    }

    /// The voxel covering block rows `lo..lo + size`: the highest block of the range, seen from above.
    fn voxel(&self, lo: i64, size: i64) -> Voxel {
        let hi = lo + size;
        let yt = ((hi - 1).min(self.s as i64)) as i32;
        if (yt as i64) < lo {
            return voxel::pack(0, self.biome, 0xF0);
        }
        if yt > self.g {
            // water, down to the sea level
            let depth = self.s - yt;
            let sky = (15 - 3 * depth).max(0) as u8;
            if yt == self.s && self.cold {
                return voxel::pack((ICE as u16) << 4, self.biome, sky << 4);
            }
            let mut meta = 0u8;
            if yt == self.s {
                // the still surface stands 1/9 below the top of its block; the voxel keeps its fill height in 16ths
                let top = self.s as f32 + (1.0 - WATER_DROP);
                let fill = (((top - lo as f32) / size as f32) * 16.0).round().clamp(1.0, 16.0) as u8;
                meta = water_fill_meta(fill);
            }
            return voxel::pack((WATER_STILL as u16) << 4 | meta as u16, self.biome, sky << 4);
        }
        let exposed = yt == self.s;
        let id: u16 = if yt == self.g {
            if self.cold && self.g >= self.sea - 1 { SNOW_LAYER as u16 } else { self.top as u16 }
        } else if yt >= self.g - FILLER_DEPTH {
            self.filler as u16
        } else {
            1
        };
        voxel::pack(id << 4, self.biome, if exposed { 0xF0 } else { 0 })
    }
}

#[cfg(test)]
mod tests;
