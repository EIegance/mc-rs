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
//! - **Level 2 and up**: heights only, at the voxel spacing, from the density columns (`corner_tops_cols`, one column per voxel; the whole grid only for a chunk-blended
//!   or Beta-region config); the biome's top and filler blocks, water to the sea level, snow and ice in cold biomes. An approximation of what the mips of
//!   the real chunks would show; a level-L node is made at level L and never pays for level 0.
//!
//! **Forests** (LOD v2, `docs/extensions/lod/FORESTS.md`, [`forest`]): the biome's trees stand on the seed land of every level: logs and leaves in the raw
//! chunk at levels 0 and 1, the same trees rasterized into leaf voxels at levels 2 and 3, canopy statistics from level 4 up ([`Sampler::forests`]).
//!
//! **Populated near land** (LOD v2 V2-7, D5 near part; [`populate`], [`Sampler::populate`], on in play): levels 0 and 1 are instead the chunks of a scratch
//! world generated and populated by the server's own code (caves, ores, lakes, trees, plants, snow, structures: the 1.6.4 populate order and Random draws), so a
//! tree of the near LOD stands where the real tree will grow. Levels 2 and up keep the statistics above.
//!
//! The sampler holds a generator (`!Send`): make one per worker thread from the [`SeedInfo`], which is `Send`.

use crate::block;
use crate::overworld::{LodJob, OverworldGenerator};
use crate::lod_vox::{class_table, ChunkColumn, SLAB_HEIGHT, SLAB_VOLUME};
use mc_lod::mesh::{water_fill_meta, WATER_DROP};
use mc_lod::mip::{downsample, leaf_fill_code};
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
pub const SAMPLER_VERSION: u32 = 9;

/// The sampler version the stamp is made from: [`SAMPLER_VERSION`], plus the number in `MC_LOD_SAMPLER_BUMP` when set (a test hook: it makes a build act like one with a
/// newer sampler, to measure how a cache of the old stamp is replaced; unset in play).
fn stamp_sampler_version() -> u32 {
    static BUMP: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    SAMPLER_VERSION + *BUMP.get_or_init(|| std::env::var("MC_LOD_SAMPLER_BUMP").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// V2-7: `MC_LOD_SEED_POPULATE=0` makes the near seed land the statistical one whatever the setting says (a dev / A-B knob; unset or anything else: the setting).
pub fn populate_env() -> bool {
    std::env::var("MC_LOD_SEED_POPULATE").map_or(true, |v| v.trim() != "0")
}

/// V2-7: what the stamp of the near levels (0 and 1) is XORed with when the setting `lod_seed_populate` is off: the cache then tells the statistical near land from
/// the populated one (a switch re-makes the near nodes, never the far ones, whose stamp is the plain one).
pub const NEAR_STATS_STAMP: u32 = 0x5EED_0FF1;

/// The stamp of the sections of level `level` a sampler of `stamp` makes with the near population `populate` (see [`NEAR_STATS_STAMP`]).
pub fn level_stamp(stamp: u32, level: u8, populate: bool) -> u32 {
    if level <= 1 && !populate {
        stamp ^ NEAR_STATS_STAMP
    } else {
        stamp
    }
}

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
/// The first level whose forests are statistics (a voxel column is a chunk or more); below it the far levels rasterize the level-0 trees.
pub const FOREST_STATS_LEVEL: u8 = 4;

pub mod columns;
pub mod forest;
pub mod populate;

/// What the sampler needs to know of a world: all of it `Send`, and all of it what the server sends the client in `GenInfo` (slice S3).
#[derive(Clone, Debug)]
pub struct SeedInfo {
    pub seed: i64,
    pub config: Arc<GenConfig>,
    pub bounds: WorldBounds,
    /// The identity of the world's folder on its server ([`read_or_create_world_id`]; LOD world id): a world reset with the same seed and config has another one, so a
    /// client does not show the old world's builds in the distance. `None`: a server that sends none (an older one), a world with no folder.
    pub world_id: Option<u64>,
    /// The level's `MapFeatures` (`generate-structures`): the populated near land ([`populate`]) places villages, temples, mineshafts and strongholds only
    /// when it is on (LOD-POP-FIX). `true` for a server that does not send it (an older one: what the land was made with before).
    pub map_features: bool,
}

/// The file in a world's folder that holds its identity (16 hex digits).
pub const WORLD_ID_FILE: &str = "mcrs-world-id.txt";
/// The marker before the world id at the end of the wire form (an older client ignores the bytes after the deflated config).
const WIRE_WORLD_ID: &[u8; 4] = b"WID1";
/// The marker right after the deflated config of a world with structures off ([`SeedInfo::map_features`], LOD-POP-FIX): an older client ignores it with the
/// rest after the deflated config; a wire form without it is a world with structures (as every older server's).
const WIRE_NO_STRUCTURES: &[u8; 4] = b"NST1";
/// The marker that ends the stamp section of the wire form (WORLDGEN-FIX-A): `[u32 len][stamp bytes]` for each stamp the config refers to, then the
/// section's length (u32) and this marker, between the deflated config and the world id. An older client ignores everything after the deflated config.
const WIRE_STAMPS: &[u8; 4] = b"STP1";
/// The most stamp bytes of one wire form (the whole message is at most `MAX_FRAGMENTS` fragments of 30000 bytes; the deflated config is far below the rest).
pub const MAX_WIRE_STAMPS: usize = 6 << 20;

/// The identity stamp of the world in `dir`, `None` when it has none yet.
pub fn read_world_id(dir: &Path) -> Option<u64> {
    std::fs::read_to_string(dir.join(WORLD_ID_FILE)).ok().and_then(|t| u64::from_str_radix(t.trim(), 16).ok()).filter(|v| *v != 0)
}

/// The identity stamp of the world in `dir`: a random one saved there the first time (a deleted or reset world folder gets another). `None` when it cannot be saved.
pub fn read_or_create_world_id(dir: &Path) -> Option<u64> {
    if let Some(v) = read_world_id(dir) {
        return Some(v);
    }
    // (no rand crate in this one: the std hasher's keys come from the OS, the clock and the process add to them)
    let v: u64 = {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.write_u32(std::process::id());
        h.finish() | 1
    };
    std::fs::write(dir.join(WORLD_ID_FILE), format!("{v:016x}\n")).ok()?;
    Some(v)
}

impl SeedInfo {
    pub fn new(seed: i64, config: Arc<GenConfig>, bounds: WorldBounds) -> SeedInfo {
        SeedInfo { seed, config, bounds, world_id: None, map_features: true }
    }

    /// The same world with the level's `generate-structures` flag ([`SeedInfo::map_features`]).
    pub fn with_map_features(mut self, on: bool) -> SeedInfo {
        self.map_features = on;
        self
    }

    /// The same world with the identity stamp of its folder.
    pub fn with_world_id(mut self, world_id: Option<u64>) -> SeedInfo {
        self.world_id = world_id;
        self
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
                Some(SeedInfo { seed: data.seed, config: Arc::new(cfg.gen), bounds, world_id: read_world_id(save_dir), map_features: data.map_features })
            }
            Ok(None) => Some(SeedInfo {
                seed: data.seed,
                config: crate::gen_config::for_world(ty),
                bounds: WorldBounds::VANILLA,
                world_id: read_world_id(save_dir),
                map_features: data.map_features,
            }),
            Err(_) => None,
        }
    }

    /// The stamps the generator config refers to that this process does not have (neither from the pack nor from the server's wire form): the sampler
    /// refuses to run while any is missing, since its terrain would lack the sculpted peaks the server's chunks have, and the sections would be stored under
    /// the stamp of the complete world for good (WORLDGEN-FIX-A).
    pub fn missing_stamps(&self) -> Vec<mc_worldgen_config::stamps::StampRef> {
        mc_worldgen_config::stamps::referenced(&self.config).into_iter().filter(|r| mc_worldgen_config::stamps::lookup(&r.sha).is_none()).collect()
    }

    /// What a server sends a client so that it can make the distant terrain itself (`mc_net::gen_channel`, L4): the seed, the bounds, the engine and sampler
    /// versions and the generator config (JSON, deflated), then the bytes of the stamps it refers to (the library of the sending process; a client has them
    /// only when the pack brought them) and the world identity. The config is the active version's: a world that was generated by older versions of its config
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
        if !self.map_features {
            v.extend_from_slice(WIRE_NO_STRUCTURES);
        }
        // (stamps the config refers to, in the order they are met, as many as fit: the rest stay missing and the client builds nothing from the seed)
        let mut section: Vec<u8> = Vec::new();
        for r in mc_worldgen_config::stamps::referenced(&self.config) {
            let Some(bytes) = mc_worldgen_config::stamps::raw(&r.sha) else { continue };
            if section.len() + 4 + bytes.len() > MAX_WIRE_STAMPS {
                continue;
            }
            section.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            section.extend_from_slice(&bytes);
        }
        if !section.is_empty() {
            v.extend_from_slice(&section);
            v.extend_from_slice(&(section.len() as u32).to_be_bytes());
            v.extend_from_slice(WIRE_STAMPS);
        }
        if let Some(id) = self.world_id {
            v.extend_from_slice(WIRE_WORLD_ID);
            v.extend_from_slice(&id.to_be_bytes());
        }
        v
    }

    /// [`SeedInfo::to_wire`]'s inverse. `None` for bytes that do not decode, a world of another engine version (its terrain would not be the
    /// server's: the client then builds nothing from the seed; the sampler version on the wire is informational: the sampler runs on the client, a look change
    /// of a newer or older sampler needs no agreement with the server, and the local stamp uses the client's own), bounds that are not multiples of 16 or a config of more than [`MAX_WIRE_CONFIG`] bytes.
    pub fn from_wire(data: &[u8]) -> Option<SeedInfo> {
        use std::io::Read;
        if data.len() < 24 {
            return None;
        }
        let seed = i64::from_be_bytes(data[0..8].try_into().ok()?);
        let (min_y, max_y) = (i32::from_be_bytes(data[8..12].try_into().ok()?), i32::from_be_bytes(data[12..16].try_into().ok()?));
        let engine = u32::from_be_bytes(data[16..20].try_into().ok()?);
        if engine != ENGINE_VERSION {
            return None;
        }
        if min_y % 16 != 0 || max_y % 16 != 0 || min_y >= max_y || !(-4096..=4096).contains(&min_y) || !(-4096..=4096).contains(&max_y) {
            return None;
        }
        let (body, world_id) = match data.len().checked_sub(12) {
            Some(at) if at >= 24 && &data[at..at + 4] == WIRE_WORLD_ID => (&data[24..at], Some(u64::from_be_bytes(data[at + 4..].try_into().ok()?)).filter(|v| *v != 0)),
            _ => (&data[24..], None),
        };
        // (the stamp section, when there is one: cut off the body first; a damaged one is none)
        let (body, stamps) = match body.len().checked_sub(8) {
            Some(at) if &body[at + 4..] == WIRE_STAMPS => {
                let len = u32::from_be_bytes(body[at..at + 4].try_into().ok()?) as usize;
                match at.checked_sub(len) {
                    Some(start) if len <= MAX_WIRE_STAMPS => (&body[..start], &body[start..at]),
                    _ => (body, &body[..0]),
                }
            }
            _ => (body, &body[..0]),
        };
        // (LOD-POP-FIX: a world with structures off; none from an older server)
        let (body, map_features) = match body.strip_suffix(WIRE_NO_STRUCTURES.as_slice()) {
            Some(b) => (b, false),
            None => (body, true),
        };
        let mut json = Vec::new();
        flate2::read::ZlibDecoder::new(body).take(MAX_WIRE_CONFIG as u64 + 1).read_to_end(&mut json).ok()?;
        if json.len() > MAX_WIRE_CONFIG {
            return None;
        }
        let config: GenConfig = serde_json::from_slice(&json).ok()?;
        // the same rule as a local config (`store.rs`): a config the generator would not accept (octave counts, zero divisors, empty tables)
        // builds no seed terrain, instead of allocating what it asks for
        if !mc_worldgen_config::validate(&config).is_empty() {
            return None;
        }
        // the stamps go into the process's library (by the sha of their bytes: a stamp cannot pretend to be another); one that is not usable is skipped
        let mut rest = stamps;
        while rest.len() >= 4 {
            let len = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            if len > mc_worldgen_config::stamps::MAX_STAMP_BYTES || rest.len() < 4 + len {
                break;
            }
            let _ = mc_worldgen_config::stamps::register(&rest[4..4 + len]);
            rest = &rest[4 + len..];
        }
        Some(SeedInfo { seed, config: Arc::new(config), bounds: WorldBounds { min_y, max_y }, world_id, map_features })
    }

    /// The `stamp` of every section made from this world: a hash of the config, the bounds, the engine and the sampler version (the seed is part of the
    /// config's cache folder, not of the stamp). A different value means the cached seed sections are stale ([`mc_lod::LodStore::purge_stale_seed`]).
    pub fn stamp(&self) -> u32 {
        // COMPAT audit 1116 (2): the config goes in as the save file's hash text (default-stripped, canonical), not as its Debug text: a new config field
        // that holds its default changes the Debug text of every world, and every client's seed LOD would be purged and rebuilt for nothing.
        let config = WorldgenConfig::new("", BaseKind::VanillaDefault, (*self.config).clone()).hash_input();
        // (LOD load-in: from sampler 5 on, a world with band biomes freezes by the cell's climate: its seed sections are another version; a vanilla world's are unchanged;
        // LOD-PT0718-A: +2 since its voxels carry the cell's band id, the tint of the real chunks)
        // (WORLDGEN-FIX-A: +4 when the config has stamps: sections an older client made of such a world without them were wrong under the same stamp)
        let has_stamps = !mc_worldgen_config::stamps::referenced(&self.config).is_empty();
        let sampler = stamp_sampler_version() + if self.config.bands.is_empty() { 0 } else { 2 } + if has_stamps { 4 } else { 0 };
        let mut text = format!("{config}|{}..{}|{ENGINE_VERSION}|{sampler}|{}", self.bounds.min_y, self.bounds.max_y, self.seed);
        // (LOD-POP-FIX: the populated near land of a world with structures off has no villages: its own stamp; a world with structures keeps its stamp)
        if !self.map_features {
            text.push_str("|no-structures");
        }
        let h = fnv64(&text);
        (h ^ (h >> 32)) as u32
    }

    /// The world this info describes, without the engine and sampler versions: the same lineage with another [`SeedInfo::stamp`] is the same terrain made by
    /// another version of the sampler (LOD keep-cache: the cached seed sections are then stale, not wrong, and stay drawn until the sampler replaces them),
    /// another lineage is another world (its cached seed sections are dropped). 64 bits: the folder name of a client-built cache is made from it.
    pub fn lineage64(&self) -> u64 {
        let config = WorldgenConfig::new("", BaseKind::VanillaDefault, (*self.config).clone()).hash_input();
        fnv64(&format!("{config}|{}..{}|{}", self.bounds.min_y, self.bounds.max_y, self.seed))
    }

    /// The seed, the bounds and the world's identity stamp when the server sent one: what names a server's client-built cache folder (a changed generator config of the same world wipes the seed-made sections inside
    /// the folder, [`SeedInfo::lineage`]; the real ones are kept).
    pub fn world64(&self) -> u64 {
        match self.world_id {
            // (LOD world id: a world the server made anew has another stamp, so another folder; none: the key of a server that sends none)
            Some(id) => fnv64(&format!("{}..{}|{}|{id:016x}", self.bounds.min_y, self.bounds.max_y, self.seed)),
            None => fnv64(&format!("{}..{}|{}", self.bounds.min_y, self.bounds.max_y, self.seed)),
        }
    }

    /// [`SeedInfo::lineage64`] folded to 32 bits (the marker file of a cache).
    pub fn lineage(&self) -> u32 {
        let h = self.lineage64();
        (h ^ (h >> 32)) as u32
    }

    /// Whether the sampler can make this world (the Beta 1.7.3 terrain and the Beta regions are slice S6).
    pub fn supported(&self) -> bool {
        Sampler::new(self).is_some()
    }
}

#[doc(hidden)]
/// Test support (the client's tests use it too; not part of the game): a world whose config scatters a sculpted height stamp, registered in the library. `salt` makes the stamp's bytes (so its sha) this test's own: the stamp library is
/// shared by every test of the process.
pub fn stamped_world_for_tests(seed: i64, salt: i16) -> (SeedInfo, String) {
    use mc_worldgen_config::stamps::{self, Shape, Stamp, StampRef, StampScatter};
    use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate};
    let side = 32usize;
    let m = (side - 1) as f64 / 2.0;
    let mut samples = vec![0i16; side * side];
    for z in 0..side {
        for x in 0..side {
            let d = (((x as f64 - m).powi(2) + (z as f64 - m).powi(2)).sqrt() / m).min(1.0);
            samples[z * side + x] = (((1.0 - d) * (1.0 - d)) * 300.0) as i16 + salt;
        }
    }
    let bytes = Stamp::new(Shape::Height { w: side, h: side, cell: 4, unit: 8, samples }).encode();
    let sha = stamps::register(&bytes).unwrap();
    let id = 41;
    let mut b = BandBiome::frozen_peaks();
    b.name = "hills_fixa".into();
    b.id = id;
    b.title = "hills fixa".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.2);
    b.stamps = vec![StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(StampRef { name: "cone".into(), sha: sha.clone() }) }];
    let mut c = GenConfig::default();
    c.terrain.max_height = 256;
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: id, climate: Climate::Any, weight: 8.0 });
    assert!(mc_worldgen_config::validate(&c).is_empty());
    (SeedInfo::new(seed, Arc::new(c), WorldBounds::VANILLA), sha)
}

fn fnv64(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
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
    /// The biome's trees on the seed land ([`forest`]; on, off in this crate's unit tests, whose older cases compare the sampler with the generator's stages alone).
    pub forests: bool,
    /// LOD F2: the column planes of the far nodes (level >= 3, [`columns`]): written beside the voxels from the surface sample (on in play; off: the voxels alone, as before).
    pub columns: bool,
    /// F2: far columns of the fine levels (<= 4) read their noise-biome windows from tiles shared by the columns round them instead of one window each (the ids are the
    /// layers' either way; on in play, the bench turns it off for the A/B).
    pub tile_biomes: bool,
    /// V2-7: levels 0 and 1 from the populated chunks of a scratch world ([`populate::PopWindow`]; on, off in this crate's unit tests, whose older cases
    /// compare the sampler with the generator's stages alone; [`Sampler::near_statistics`] in play). Off: the raw chunk with [`Sampler::forests`]' trees and grass, as before.
    pub populate: bool,
    /// The scratch world of [`Sampler::populate`], made at the first populated chunk.
    pop: Option<populate::PopWindow>,
    /// V2-7: the setting `lod_seed_populate` is off ([`Sampler::near_statistics`]): the near levels are the statistical land under their own stamp.
    near_stats: bool,
    /// The forest biome (the biome of the middle column) of the chunks the trees of a neighbour reach, by chunk.
    forest_biomes: HashMap<(i32, i32), u8>,
    /// LOD load-in: the 3D biome cells (band biomes, WG-E1) of the chunk `raw` made last, for the freeze: the population asks `biome_at(x, y, z)`, so a cold band
    /// (a snowy peak) freezes at its height and a warm one under a cold column does not. `None` for a chunk without cells (every vanilla chunk) and for Beta land.
    cells: Option<Box<crate::band_cells::BiomeCells>>,
    /// Tests: walk every row of every column in `column_with`, as before WG-PERF-C (the rows above a column's highest block are open air at full light, and
    /// the slabs were filled with exactly that).
    #[doc(hidden)]
    pub scan_all_rows: bool,
}

impl Sampler {
    /// Every overworld the server can generate: the 1.6.4 generator with any config (presets, layers, bands, formations, strata), a world with Beta
    /// 1.7.3 regions (L12: the chunks whose columns are Beta's come from the Beta generator, the edge bands from the generator's own blend) and a world
    /// that is Beta 1.7.3 everywhere (`config.beta`). (A superflat world has no seed terrain: it has no `SeedInfo`.)
    pub fn new(info: &SeedInfo) -> Option<Sampler> {
        // (WORLDGEN-FIX-A: never a sampler that would leave out the stamps of the config: `None` until they are all in the library; callers retry)
        if !info.missing_stamps().is_empty() {
            return None;
        }
        let mut gen = OverworldGenerator::with_config(info.seed, info.config.clone());
        gen.set_top(info.bounds.max_y);
        let beta = info.config.beta.as_ref().map(|_| Arc::new(crate::beta::BetaGenerator::new(info.seed)));
        let height = if beta.is_some() { BETA_HEIGHT } else { gen.column_height() };
        Some(Sampler { info: info.clone(), gen, beta, stamp: info.stamp(), height, buf: Vec::new(), stats: SamplerStats::default(), freeze: true, forests: !cfg!(test), columns: !cfg!(test), tile_biomes: true, populate: !cfg!(test), near_stats: false, pop: None, forest_biomes: HashMap::new(), cells: None, scan_all_rows: false })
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
        self.cells = None;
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
        self.cells = self.gen.take_band_cells();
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
        if self.forests {
            // (before the freeze, as the population does: the snow falls on the canopies)
            self.plant_trees(cx, cz, &mut meta);
            // (LOD-PT0718-B, L-d: the tall grass of the decorator, on the grass the trees left)
            self.plant_grass(cx, cz, &biomes, &mut meta);
        }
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
        // (LOD-PT0718-A L-b / L-c: a voxel carries the band cell's id where the chunk has a cell there and the world's config defines the id: the tint colours the real chunks'
        // blocks have; `band_known` is the config's answer per id, asked once)
        let mut band_known: [Option<bool>; 256] = [None; 256];
        let cells = self.cells.as_deref();
        for x in 0..16usize {
            for z in 0..16usize {
                let col = (x * 16 + z) * h;
                let biome = biomes[z << 4 | x];
                let mut light = 15i32;
                // (WG-PERF-C: above the column's highest block every row is air at full light, which is what the slab was filled with; unless a band cell can
                // give such a row another biome, start at that block. A column of air keeps row 0, the one row that is never lit.)
                let top = if self.scan_all_rows || cells.is_some() { h - 1 } else { self.buf[col..col + h].iter().rposition(|&id| id != 0).unwrap_or(0) };
                for y in (0..=top).rev() {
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
                    let voxel_biome = match cells.and_then(|c| c.get(x as i32, y as i32, z as i32)) {
                        Some(id) if *band_known[id as usize].get_or_insert_with(|| self.info.config.band_biome(i32::from(id)).is_some()) => id,
                        _ => biome,
                    };
                    slab[(((y as i32) & 31) as usize) << 8 | z << 4 | x] = voxel::pack(state, voxel_biome, sky << 4);
                }
            }
        }
        ChunkColumn { dim: 0, cx, cz, stamp: self.stamp, min_sy, slabs: slabs.into_iter().map(|s| s.map(Vec::into_boxed_slice)).collect() }
    }

    /// The forest biome of chunk `(cx, cz)` (the biome source's biome of its middle column): the one biome every level and every neighbour plants the chunk's
    /// trees by, so a canopy that crosses a chunk edge is the same from both sides (lod-fix3 M4). A chunk that is Beta's, wholly or in part (and every chunk of a
    /// Beta world), has none (255: the Beta biomes grow no seed forest); the rest of a world with Beta regions keeps its forests.
    fn forest_biome(&mut self, cx: i32, cz: i32) -> u8 {
        if let Some(&b) = self.forest_biomes.get(&(cx, cz)) {
            return b;
        }
        let b = if self.beta.is_some() || self.gen.beta_touches(cx, cz) {
            255
        } else {
            self.gen.biome_source.get_biomes(cx * 16 + 8, cz * 16 + 8, 1, 1).first().map_or(255, |&b| b as u8)
        };
        if self.forest_biomes.len() >= 1 << 16 {
            self.forest_biomes.clear();
        }
        self.forest_biomes.insert((cx, cz), b);
        b
    }

    /// LOD-PT0718-B (L-d): the tall grass (and ferns) of `BiomeDecorator`'s grass attempts on the grass of a level-0 chunk, the cards the near LOD draws (the seed land had no plants:
    /// bare grass beside the real chunks' tufts). Each attempt scatters up to 128 tries round a random column (`WorldGenTallGrass`: +-8 in x and z, +-3 in y round the first free block
    /// of the start column; a try lands where that cell is the free block over a grass block), a cold biome (the snow's) and a biome without attempts none. Ferns where the biome has
    /// them (taiga 4 in 5, jungle 1 in 4). The tries are a hash of the seed and the chunk (every level and every run agree), the ones that would leave the chunk come back in on the
    /// other side (the neighbours' own spill makes up for it). Not the exact plants of the real world, whose Random is the population's: the same density and clumping.
    fn plant_grass(&mut self, cx: i32, cz: i32, biomes: &[u8; 256], meta: &mut Option<Box<[u8]>>) {
        let h = self.height;
        let centre = biomes[8 << 4 | 8] as i32;
        let attempts = crate::decorator_table::DECORATORS.iter().find(|d| d.biome == centre).map_or(10, |d| d.grass_attempts.max(0));
        if attempts == 0 || self.gen.biome_source.biome(centre).temperature <= FREEZE_TEMPERATURE {
            return;
        }
        // (ferns: `rng.below(den) < num`)
        let (fern_den, fern_num) = match centre {
            5 | 19 => (5, 4),
            21 | 22 => (4, 1),
            _ => (0, 0),
        };
        // (the highest block that is not air or a tree, per column: the ground the first try of an attempt reads)
        let ground: Vec<Option<usize>> = (0..256usize)
            .map(|c| {
                let col = c * h;
                (0..h).rev().find(|&y| !matches!(self.buf[col + y], 0 | forest::LOG | forest::LEAVES))
            })
            .collect();
        let mut rng = SplitMix(self.info.seed as u64 ^ (cx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cz as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ 0x7A11_6A55);
        for _ in 0..attempts {
            let (ax, az) = (rng.below(16), rng.below(16));
            let Some(g0) = ground[(ax * 16 + az) as usize] else { continue };
            for _ in 0..128 {
                let dx = rng.below(8) - rng.below(8);
                let dz = rng.below(8) - rng.below(8);
                let dy = rng.below(4) - rng.below(4);
                let (x, z) = ((ax + dx).rem_euclid(16), (az + dz).rem_euclid(16));
                let c = (x * 16 + z) as usize;
                let Some(g) = ground[c] else { continue };
                // (the try's cell is the free block over the ground: air over grass)
                if g as i32 != g0 as i32 + dy || g + 1 >= h || self.buf[c * h + g] != 2 || self.buf[c * h + g + 1] != 0 {
                    continue;
                }
                let i = c * h + g + 1;
                self.buf[i] = 31;
                set_meta(meta, i, if fern_den > 0 && rng.below(fern_den) < fern_num { 2 } else { 1 }, 256 * h);
            }
        }
    }

    /// The trees that reach chunk `(cx, cz)` ([`forest::trees_near`]; `own` is the chunk's own forest biome) as logs and leaves in the raw chunk: each on the
    /// highest block of its column when that is grass or dirt (`WorldGenTrees`' soil; a tree whose trunk is in a neighbour stands on the nearest column of
    /// this chunk), leaves in air only, the trunk through its own canopy. A tree that would leave the top of the world is not made.
    fn plant_trees(&mut self, cx: i32, cz: i32, meta: &mut Option<Box<[u8]>>) {
        let h = self.height;
        let seed = self.info.seed;
        // (every chunk's trees by its `forest_biome`, the chunk's own too: the biome the neighbours read, so the two sides of a canopy that crosses an edge agree)
        let near = forest::trees_near(seed, cx, cz, |a, b| self.forest_biome(a, b));
        let blocks = &mut self.buf;
        let inside = |v: i32| (0..16).contains(&v);
        for (x, z, t) in near {
            let (gx, gz) = (x.clamp(0, 15), z.clamp(0, 15));
            let col = (gx as usize * 16 + gz as usize) * h;
            // (the ground under the trees already made: the list never puts a trunk under an earlier canopy, a cut corner aside)
            let Some(gy) = (0..h).rev().find(|&y| !matches!(blocks[col + y], 0 | forest::LOG | forest::LEAVES)) else { continue };
            if !matches!(blocks[col + gy], 2 | 3) {
                continue;
            }
            let base = gy as i32 + 1;
            if base + t.top().max(t.height) + 1 >= h as i32 {
                continue;
            }
            t.for_each_leaf(|dx, dy, dz| {
                let (lx, lz) = (x + dx, z + dz);
                if !inside(lx) || !inside(lz) {
                    return;
                }
                let i = (lx as usize * 16 + lz as usize) * h + (base + dy) as usize;
                if blocks[i] == 0 {
                    blocks[i] = forest::LEAVES;
                    set_meta(meta, i, t.leaf, 256 * h);
                }
            });
            for &(tx, tz) in t.trunk() {
                let (lx, lz) = (x + tx, z + tz);
                if !inside(lx) || !inside(lz) {
                    continue;
                }
                for dy in 0..t.height {
                    let i = (lx as usize * 16 + lz as usize) * h + (base + dy) as usize;
                    if matches!(blocks[i], 0 | forest::LEAVES) {
                        blocks[i] = forest::LOG;
                        set_meta(meta, i, t.wood, 256 * h);
                    }
                }
            }
        }
    }

    /// The leaves of a node of level 2 or more ([`forest::Canopy`]) over its columns `cols`. Levels 2 and 3: the trees of the chunks the node covers, each
    /// on the ground of the voxel column its trunk stands in, counted block by block into the voxels. Level [`FOREST_STATS_LEVEL`] and up: a column holds a
    /// tree with the probability `1 - exp(-n)` of its `n` expected trees (a hash of the seed and the column's block), and then the leaf blocks that keep
    /// the biome's mean, in the voxel over its ground's own.
    fn far_canopy(&mut self, level: u8, x: i32, z: i32, cols: &[FarCol]) -> Option<forest::Canopy> {
        let size = 1i64 << level;
        let top_cap = self.height as i64 - 1;
        let (min_g, max_g) = cols.iter().filter(|c| c.plantable()).fold((i64::MAX, i64::MIN), |(lo, hi), c| (lo.min(c.g as i64), hi.max(c.g as i64)));
        if min_g > max_g {
            return None;
        }
        let vy0 = min_g.div_euclid(size);
        let ny = ((max_g + 2 + forest::MAX_TOP as i64).div_euclid(size) - vy0 + 2) as usize;
        let mut can = forest::Canopy::new(vy0, ny);
        let seed = self.info.seed;
        if level < FOREST_STATS_LEVEL {
            let chunks = 32 * size / 16;
            let (cx0, cz0) = (x as i64 * chunks, z as i64 * chunks);
            let span = 32 * size;
            // (one ring of chunks round the node: their canopies reach in)
            for cz in -1..=chunks {
                for cx in -1..=chunks {
                    let (bx, bz) = (cx * 16, cz * 16);
                    // (the chunk's `forest_biome` on every side, the inner chunks too: the one biome level 0 plants the chunk's trees by)
                    let biome = self.forest_biome((cx0 + cx) as i32, (cz0 + cz) as i32);
                    for t in forest::trees_of_chunk(seed, (cx0 + cx) as i32, (cz0 + cz) as i32, biome) {
                        let (tx, tz) = (bx + t.x as i64, bz + t.z as i64);
                        let reach = t.reach() as i64;
                        if tx + reach < 0 || tx - reach >= span || tz + reach < 0 || tz - reach >= span {
                            continue;
                        }
                        // (the ground of the trunk's voxel column, or of the nearest one of the node)
                        let c = &cols[(tz.clamp(0, span - 1) / size) as usize * 32 + (tx.clamp(0, span - 1) / size) as usize];
                        let base = c.g as i64 + 1;
                        if !c.plantable() || base + t.top().max(t.height) as i64 >= top_cap {
                            continue;
                        }
                        t.for_each_leaf(|dx, dy, dz| {
                            let (lx, ly, lz) = (tx + dx as i64, base + dy as i64, tz + dz as i64);
                            if (0..span).contains(&lx) && (0..span).contains(&lz) {
                                can.add((lx / size) as usize, ly.div_euclid(size), (lz / size) as usize, 1.0, t.leaf);
                                can.note_span((lx / size) as usize, (lz / size) as usize, ly, ly + 1);
                            }
                        });
                    }
                }
            }
        } else {
            // (a voxel column is a chunk or more: it holds the canopy with the chance of the biome's cover, as tall as a column of the list's canopy, a draw from
            // its quantiles: stacked leaf voxels up to the row of the top, or the ground voxel's own top when the canopy lies inside it)
            for vz in 0..32usize {
                for vx in 0..32usize {
                    let c = &cols[vz * 32 + vx];
                    if !c.plantable() || c.g as i64 + size >= top_cap {
                        continue;
                    }
                    let Some(st) = forest::stats(c.biome) else { continue };
                    let (wx, wz) = sample_block(level, x, vx as i32, z, vz as i32);
                    let h = forest::mix(seed, wx, wz, 0xCA90_0000 | level as u32);
                    // (the canopy of a column is never denser than 0.9: the leaf voxels are whole)
                    if forest::u01(h) >= (st.cover / 0.9).min(1.0) {
                        continue;
                    }
                    let top = c.g as i64 + st.tops[((h >> 8) % 32) as usize] as i64;
                    let (vg, vc) = ((c.g as i64).div_euclid(size), top.div_euclid(size));
                    let full = (size * size * size) as f32;
                    can.note_span(vx, vz, c.g as i64 + 1, top + 1);
                    if vc > vg {
                        for vy in vg + 1..=vc {
                            can.add(vx, vy, vz, full, st.leaf);
                        }
                    } else {
                        can.add(vx, vg, vz, full, st.leaf);
                        can.ground[vz * 32 + vx] = true;
                    }
                }
            }
        }
        (can.top_vy >= can.vy0).then_some(can)
    }

    /// The temperature the population reads at block (x, y, z) of the chunk: the band biome of the cell holding it (`World::biome_at`), else the column's.
    fn temperature_at(&self, column: f32, x: usize, y: usize, z: usize) -> f32 {
        if let Some(id) = self.cells.as_ref().and_then(|c| c.get(x as i32, y as i32, z as i32)) {
            if let Some(def) = self.info.config.band_biome(i32::from(id)) {
                return crate::biome::Biome::custom(def).temperature;
            }
        }
        column
    }

    /// The population's ice and snow: where the biome is cold, the water under the precipitation height freezes and a snow layer falls on the block
    /// that blocks movement there (no leaves or trees are made, so the precipitation height is the terrain's). The cold is the temperature of the biome at the
    /// block (`biome_at`: a band biome's cell where there is one, else the column biome; 1.6.4 has no other height rule), as in `populate::snow_and_ice`.
    fn freeze(&mut self, biomes: &[u8; 256], meta: &mut Option<Box<[u8]>>) {
        let h = self.height;
        for x in 0..16usize {
            for z in 0..16usize {
                let column_temp = self.gen.biome_source.biome(biomes[z << 4 | x] as i32).temperature;
                // (without cells a warm column stays bare, as before)
                if column_temp > FREEZE_TEMPERATURE && self.cells.is_none() {
                    continue;
                }
                let col = (x * 16 + z) * h;
                // getPrecipitationHeight: one above the highest block that blocks movement or is a liquid
                let Some(top) = (0..h).rev().find(|&y| self.buf[col + y] != 0 && stops_precipitation(self.buf[col + y])).map(|y| y + 1) else { continue };
                if top == 0 {
                    continue;
                }
                let mut below = self.buf[col + top - 1];
                if below == WATER_STILL || below == WATER_FLOWING {
                    // (the metadata of a world's water is 0: a source; `canFreeze` reads the biome at the water block)
                    if self.temperature_at(column_temp, x, top - 1, z) <= FREEZE_TEMPERATURE {
                        self.buf[col + top - 1] = ICE;
                        clear_meta(meta, col + top - 1);
                        below = ICE;
                    }
                }
                // (`canSnowFall` reads the biome at the block the layer would fill)
                if top < h && self.buf[col + top] == 0 && below != 0 && below != ICE && snow_stays_on(below) && self.temperature_at(column_temp, x, top, z) <= FREEZE_TEMPERATURE {
                    self.buf[col + top] = SNOW_LAYER;
                    clear_meta(meta, col + top);
                }
            }
        }
    }

    /// The level-0 column of a chunk with the population's freeze: what the distant terrain shows of it when [`Sampler::populate`] is off (the raw chunk with the
    /// seed forests).
    pub fn column(&mut self, cx: i32, cz: i32) -> ChunkColumn {
        self.column_with(cx, cz, self.freeze)
    }

    /// V2-7: the setting `lod_seed_populate` is off: the near levels are the statistical land ([`Sampler::populate`] off), stamped apart ([`NEAR_STATS_STAMP`]).
    pub fn near_statistics(&mut self) {
        self.populate = false;
        self.near_stats = true;
    }

    /// LOD-ORDER: switches the near levels between the quick statistical land (`quick`: [`Sampler::near_statistics`]) and the populated one, node by node (a source
    /// that makes both: the quick land first, the populated version after).
    pub fn set_near_quick(&mut self, quick: bool) {
        self.populate = !quick && !cfg!(test);
        self.near_stats = quick;
    }

    /// The stamp of the sections of `level` this sampler makes ([`level_stamp`]).
    pub fn level_stamp(&self, level: u8) -> u32 {
        level_stamp(self.stamp, level, !self.near_stats)
    }

    /// The populated-region maker of [`Sampler::populate`] (`None` before the first populated node).
    pub fn pop_window(&self) -> Option<&populate::PopWindow> {
        self.pop.as_ref()
    }

    fn l0_node(&mut self, x: i32, z: i32) -> BTreeMap<i32, Section> {
        if self.populate {
            self.stats.chunks += 4;
            let stamp = self.stamp;
            return self.pop.get_or_insert_with(|| populate::PopWindow::new(&self.info)).l0_node(x, z, stamp);
        }
        let cols = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(qx, qz)| self.column(x * 2 + qx, z * 2 + qz));
        l0_from_columns(x, z, self.level_stamp(0), &cols)
    }
}

/// Level-1 node `(x, z)` from its four level-0 children (index `dz * 2 + dx`) by the mip rule.
fn l1_from_kids(x: i32, z: i32, kids: &[BTreeMap<i32, Section>]) -> BTreeMap<i32, Section> {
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

/// The level-0 node `(x, z)` (2 x 2 chunks) from the level-0 columns of its chunks: the sections of its rows that hold a block.
pub(crate) fn l0_from_columns(x: i32, z: i32, stamp: u32, cols: &[ChunkColumn]) -> BTreeMap<i32, Section> {
    let mut dense: BTreeMap<i32, Vec<Voxel>> = BTreeMap::new();
    for c in cols {
        for (si, slab) in c.slabs.iter().enumerate() {
            let Some(v) = slab else { continue };
            let sy = c.min_sy + si as i32;
            let d = dense.entry(sy).or_insert_with(|| vec![voxel::OPEN_AIR; mc_lod::SECTION_VOLUME]);
            let (ox, oz) = (((c.cx - x * 2) * 16) as usize, ((c.cz - z * 2) * 16) as usize);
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
            let s = Section::from_voxels(SectionKey::new(0, 0, x, sy, z), Source::Seed, stamp, d, table);
            (!s.is_all_air()).then_some((sy, s))
        })
        .collect()
}

impl Sampler {
    fn l1_node(&mut self, x: i32, z: i32) -> BTreeMap<i32, Section> {
        self.l1_with_children(x, z).0
    }

    /// A level-1 node and the four level-0 nodes it was reduced from (the children of `(x, z)`: `(2x + (i & 1), 2z + (i >> 1))`, rows as the nodes of
    /// level 0 have them): the children cost the full chunks, so a caller that is about to ask for them keeps these instead of making them again.
    fn l1_with_children(&mut self, x: i32, z: i32) -> (BTreeMap<i32, Section>, Vec<BTreeMap<i32, Section>>) {
        let kids: Vec<BTreeMap<i32, Section>> = (0..4).map(|i| self.l0_node(x * 2 + (i & 1), z * 2 + (i >> 1))).collect();
        (l1_from_kids(x, z, &kids), kids)
    }

    /// V2-7: the other nodes of the populated regions this sampler made since the last call, by level (0: the region's 16 level-0 nodes, 1: its 4 level-1
    /// nodes; rows as [`Sampler::node`] keeps them): a region is made whole, so a seed worker puts the ones the view lists too instead of asking the region
    /// again. The asked node is among them (its second put finds it covered). Empty with [`Sampler::populate`] off.
    #[allow(clippy::type_complexity)]
    pub fn take_extras(&mut self) -> Vec<(u8, Vec<(i32, i32, BTreeMap<i32, Section>)>)> {
        let Some(p) = self.pop.as_mut() else { return Vec::new() };
        let n = populate::REGION / 2;
        let (rows0, rows1) = (column_y_range(0), column_y_range(1));
        let (mut l0, mut l1) = (Vec::new(), Vec::new());
        for (rx, rz, region) in p.take_fresh() {
            let at = |x: i32, z: i32| &region[((z - rz * n) * n + (x - rx * n)) as usize];
            for i in 0..n * n {
                let (x, z) = (rx * n + i % n, rz * n + i / n);
                let mut m = at(x, z).clone();
                m.retain(|sy, _| rows0.contains(sy));
                l0.push((x, z, m));
            }
            for j in 0..(n / 2) * (n / 2) {
                let (x1, z1) = (rx * n / 2 + j % (n / 2), rz * n / 2 + j / (n / 2));
                let kids: Vec<BTreeMap<i32, Section>> = (0..4).map(|i| at(x1 * 2 + (i & 1), z1 * 2 + (i >> 1)).clone()).collect();
                let mut m = l1_from_kids(x1, z1, &kids);
                m.retain(|sy, _| rows1.contains(sy));
                l1.push((x1, z1, m));
            }
        }
        [(1u8, l1), (0u8, l0)].into_iter().filter(|(_, v)| !v.is_empty()).collect()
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

    /// [`Sampler::heights`] with the column's biome: the 1.6.4 layers' block biome (read from the noise-biome window of the density column when the generator
    /// can, else `None` and the caller asks the layers), or, for a Beta world and the Beta chunks of a region world, the column's own (those chunks are
    /// made whole, a few ms each, and read at the column; every other chunk reads its density column).
    fn sample_cols(&mut self, level: u8, x: i32, z: i32) -> Vec<(u16, u16, Option<i32>)> {
        debug_assert!(level >= 2);
        let mut out = vec![(0u16, 0u16, None); 32 * 32];
        type Cols = Vec<(i32, i32, usize)>;
        // (visited in a spatially coherent order, not hash order: the generator keeps a few tiles of biome windows (4 x 4 chunks) and of distance fields
        // (32 x 32 chunks), which are built once per tile when the chunks of a tile follow each other and again and again when they do not. The key: the
        // distance tile, the biome tile, then the chunk, row by row. The sampled numbers do not depend on the order)
        type Key = (i32, i32, i32, i32, i32, i32);
        let mut by_chunk: BTreeMap<Key, Cols> = BTreeMap::new();
        for vz in 0..32usize {
            for vx in 0..32usize {
                let (wx, wz) = sample_block(level, x, vx as i32, z, vz as i32);
                let (cx, cz) = (wx >> 4, wz >> 4);
                by_chunk.entry((cz >> 5, cx >> 5, cz >> 2, cx >> 2, cz, cx)).or_default().push(((wx & 15) / 4, (wz & 15) / 4, vz * 32 + vx));
            }
        }
        // (the chunks the density columns answer, in order: they are evaluated together, four to a SIMD lane group)
        let mut pending: Vec<(i32, i32, Cols)> = Vec::new();
        for ((_, _, _, _, cz, cx), cols) in by_chunk {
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
                    out[n] = (ground as u16, surface as u16, Some(i32::from(ids[bz << 4 | bx])));
                }
                continue;
            }
            pending.push((cx, cz, cols));
        }
        self.gen.lod_tiles = self.tile_biomes && level <= LOD_TILE_MAX_LEVEL;
        let jobs: Vec<LodJob> = pending
            .iter()
            .flat_map(|(cx, cz, cols)| {
                cols.iter().map(move |&(i, j, n)| {
                    let (wx, wz) = sample_block(level, x, (n % 32) as i32, z, (n / 32) as i32);
                    LodJob { chunk_x: *cx, chunk_z: *cz, i, j, x: wx, z: wz }
                })
            })
            .collect();
        match self.gen.lod_columns(&jobs, true) {
            Some(v) => {
                let slots = pending.iter().flat_map(|(_, _, cols)| cols.iter().map(|&(_, _, n)| n));
                for (n, c) in slots.zip(v) {
                    out[n] = (c.ground, c.surface, c.biome);
                }
            }
            // (chunk blending or a Beta region: the whole density grid of each chunk)
            None => {
                for (cx, cz, cols) in &pending {
                    let (ground, surface) = self.gen.corner_tops(*cx, *cz);
                    for &(i, j, n) in cols {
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
                    Some(b) => b,
                    None => self.gen.biome_source.get_biomes(wx, wz, 1, 1).first().copied().unwrap_or(1),
                };
                let biome = self.gen.biome_source.biome(b);
                let g = (ground as i32).min(top_cap);
                let s = (surface as i32).min(top_cap).max(g);
                cols.push(FarCol::new(g, s, sea, b as u8, biome.surface_block, biome.subsurface_block, biome.temperature <= FREEZE_TEMPERATURE));
            }
        }
        let canopy = if self.forests { self.far_canopy(level, x, z, &cols) } else { None };
        let leaves = (self.columns && level >= mc_lod::colplane::COLUMN_MIN_LEVEL).then(|| columns::leaves_of(canopy.as_ref(), level));
        let table = class_table();
        let row_span = size * 32;
        let mut max_s = cols.iter().map(|c| c.s).max().unwrap_or(0) as i64;
        if let Some(cn) = &canopy {
            max_s = max_s.max((cn.top_vy + 1) * size - 1);
        }
        let mut out = BTreeMap::new();
        // (rows below y 0 are the Deep: not made)
        for sy in 0..=(max_s / row_span) as i32 {
            let mut dense = vec![voxel::OPEN_AIR; mc_lod::SECTION_VOLUME];
            // (V2-4: the fill plane: the part of each voxel that is ground, `g` the highest stone block, so the coarse top stands where the ground is)
            let mut fill = vec![0u8; mc_lod::SECTION_VOLUME];
            for vz in 0..32usize {
                for vx in 0..32usize {
                    let c = &cols[vz * 32 + vx];
                    for vy in 0..32usize {
                        let lo = (sy as i64 * 32 + vy as i64) * size;
                        fill[voxel::index(vx, vy, vz)] = ground_fill(c.g, lo, size);
                        let mut v = c.voxel(lo, size);
                        // (the leaves over the ground; at levels 4 and up where the canopy lies inside the ground voxel, they are the row that holds the ground's top)
                        let swap = canopy.as_ref().is_some_and(|cn| cn.ground[vz * 32 + vx]) && lo <= c.s as i64 && (c.s as i64) < lo + size;
                        if lo > c.s as i64 || swap {
                            if let Some((blocks, leaf)) = canopy.as_ref().and_then(|cn| cn.get(vx, sy as i64 * 32 + vy as i64, vz)) {
                                // (a leaf voxel of a mip: the type in meta bits 0..1, the LK-3 fill quartile in bits 2..3; open sky over a canopy)
                                let fill = (blocks / (size * size * size) as f32).min(1.0);
                                let state = (forest::LEAVES as u16) << 4 | (leaf_fill_code(fill) as u16) << 2 | (leaf & 3) as u16;
                                v = voxel::pack(state, c.biome, 0xF0);
                            }
                        }
                        dense[voxel::index(vx, vy, vz)] = v;
                    }
                }
            }
            let mut s = Section::from_voxels_fill(SectionKey::new(0, level, x, sy, z), Source::Seed, self.stamp, dense, fill, table);
            if let Some(leaves) = &leaves {
                s = s.with_seed_columns(columns::row_plane(level, sy, &cols, leaves));
            }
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

    /// [`Sampler::node`], and for a node of level 1 also its four children of level 0 `(x, z, sections)`, exactly what `node(0, x, z)` gives (the level-1
    /// node is made from them: a source that is asked for the children too puts these instead of generating each chunk a second time). Empty for any other level.
    #[allow(clippy::type_complexity)]
    pub fn node_with_children(&mut self, level: u8, x: i32, z: i32) -> (BTreeMap<i32, Section>, Vec<(i32, i32, BTreeMap<i32, Section>)>) {
        if level != 1 {
            return (self.node(level, x, z), Vec::new());
        }
        let (mut m, kids) = self.l1_with_children(x, z);
        let rows = column_y_range(1);
        m.retain(|sy, _| rows.contains(sy));
        let kid_rows = column_y_range(0);
        let kids = kids
            .into_iter()
            .enumerate()
            .map(|(i, mut k)| {
                k.retain(|sy, _| kid_rows.contains(sy));
                (x * 2 + (i as i32 & 1), z * 2 + (i as i32 >> 1), k)
            })
            .collect();
        (m, kids)
    }
}

/// V2-4: the fill byte of the voxel covering block rows `lo..lo + size` over a column whose highest stone block is `g`: the part of the voxel that lies at or below
/// the ground (255 = all of it, 0 = none).
fn ground_fill(g: i32, lo: i64, size: i64) -> u8 {
    let part = (g as i64 + 1 - lo).clamp(0, size);
    ((part * 255 + size / 2) / size) as u8
}

/// The finest levels whose columns lie close enough (<= 4 cells apart) for a tile of noise-biome cells to be cheaper than a window each ([`Sampler::tile_biomes`]).
const LOD_TILE_MAX_LEVEL: u8 = 4;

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

/// SplitMix64: the chunk-local random of [`Sampler::plant_grass`].
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0..n.
    fn below(&mut self, n: i32) -> i32 {
        ((self.next() >> 33) % n as u64) as i32
    }
}

fn clear_meta(meta: &mut Option<Box<[u8]>>, idx: usize) {
    if let Some(p) = meta.as_mut() {
        p[idx >> 1] &= !(15 << ((idx & 1) * 4));
    }
}

fn set_meta(meta: &mut Option<Box<[u8]>>, idx: usize, v: u8, blocks: usize) {
    let p = meta.get_or_insert_with(|| vec![0u8; blocks.div_ceil(2)].into_boxed_slice());
    let sh = (idx & 1) * 4;
    p[idx >> 1] = (p[idx >> 1] & !(15 << sh)) | (v & 15) << sh;
}

/// One voxel column of a level-2-or-more node.
#[derive(Clone, Copy)]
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

    /// A tree can stand here: dry land whose top block is grass or dirt (the snow of a cold biome lies on it; `WorldGenTrees`' soil).
    fn plantable(&self) -> bool {
        self.s == self.g && matches!(self.top, 2 | 3)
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
