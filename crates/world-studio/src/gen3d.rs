//! The 3D preview's generation engine (WG-B3): the blocks of an n x n chunk area for a seed and an edited `GenConfig`, made by
//! the game's own generator, in two progressive stages.
//!
//! 1. **Raw** (terrain, surface, caves, ravines): `OverworldGenerator::generate` on a pool of worker threads, nearest the
//!    centre first. Chunks of a big preview beyond the central 32 x 32 are **Far** chunks: terrain and surface only
//!    (`build_terrain` + `build_surfaces`), which meshes like a heightmap and is never decorated.
//! 2. **Full** (population): one thread loads the area through the server's own path (`World` + `ChunkSource::with_config`,
//!    `load_chunk`), with the raw chunks of stage 1 handed in (`ChunkSource::raw_cache`) so nothing is generated twice. A chunk
//!    is final (sent as `Full`) once it and its -x, -z, -x-z neighbours are populated, because those are the populations
//!    that can write into it. The area is loaded one ring wider so the border chunks get all four. A cascade of a later
//!    population (water from a spring flowing on) can still change a chunk that was sent: at the end every chunk is compared
//!    with what was sent and the changed ones are sent again, so the end state equals the server path's world.
//!
//! Exactness: no stage is re-implemented, so a raw chunk is `generate()`'s array and a full chunk is what the server's
//! `load_chunk` makes for the same load order (tests `raw_chunks_are_the_generators` and `full_chunks_are_the_servers`).
//!
//! Stage awareness (the B2 epochs): the inputs are three keys. The *base key* (seed, terrain, surface, layers) decides the
//! base cache (chunks before the carvers); a change drops both caches and everything reruns. The *carve key* (carvers) only
//! reruns the caves and ravines on the cached base chunks, then the population. The *population key* (decorators,
//! decoration, ores, biome extras, features, structures) only reruns stage 2 on the cached raw chunks. Panning or resizing
//! the area keeps all caches. Every change bumps the epoch; a job drops its work at the next chunk when its epoch is no longer
//! the latest.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{carve_amounts_key, carve_chunk_amounts, CarveAmounts, OverworldGenerator, RawChunk};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::GenConfig;

use crate::dock::Detail;
use crate::map::ChunkRect;
use crate::voxel::{ChunkBlocks, Kind};

/// Largest side (chunks) that is decorated; the rest of a bigger preview is Far chunks.
pub const MAX_FULL: i32 = 32;
pub const MIN_N: i32 = 4;
pub const MAX_N: i32 = 48;
/// Raw chunks kept for panning (about 33 KB each).
const CACHE_LIMIT: usize = 3_000;

/// What the app asks for.
#[derive(Clone)]
pub struct Request {
    pub seed: i64,
    pub gen: Arc<GenConfig>,
    /// The area: chunks `cx0 .. cx0 + n`, `cz0 .. cz0 + n`.
    pub cx0: i32,
    pub cz0: i32,
    pub n: i32,
    /// Show the deep band (WG-D8): every chunk gets the 128 rows below the bedrock layer under its own (`ChunkBlocks::with_deep`), made by the
    /// deep generator, which is what the server's world holds there until a block is changed.
    pub deep: bool,
    /// ST-4: the custom structures (with the Studio's test bed) the area is made with; `None` = the document's world as it is.
    pub custom: Option<Arc<mc_core::structure::custom::CustomStructures>>,
    /// ST-REGEN: the passes the preview runs (View > Preview detail); [`Detail::FULL`] = the real generator, exactly.
    pub detail: Detail,
    /// ST-REGEN: where the camera looks, in chunk coordinates: the chunks nearest it are made first (`None` = the middle of the area).
    pub focus: Option<(f64, f64)>,
}

impl Request {
    pub fn rect(&self) -> ChunkRect {
        ChunkRect { x0: self.cx0, z0: self.cz0, x1: self.cx0 + self.n - 1, z1: self.cz0 + self.n - 1 }
    }

    /// The decorated part: the central `min(n, 32)` square.
    pub fn full_rect(&self) -> ChunkRect {
        let f = self.n.min(MAX_FULL);
        let o = (self.n - f) / 2;
        ChunkRect { x0: self.cx0 + o, z0: self.cz0 + o, x1: self.cx0 + o + f - 1, z1: self.cz0 + o + f - 1 }
    }
}

/// The order the population stage loads chunks in: the full square plus a ring, nearest the middle first. Public for the
/// exactness test, which loads the same order through the plain server path.
pub fn load_order(full: ChunkRect) -> Vec<(i32, i32)> {
    let (mx, mz) = ((full.x0 + full.x1) as f64 / 2.0, (full.z0 + full.z1) as f64 / 2.0);
    let mut v = Vec::new();
    for cz in full.z0 - 1..=full.z1 + 1 {
        for cx in full.x0 - 1..=full.x1 + 1 {
            v.push((cx, cz));
        }
    }
    v.sort_by(|a, b| {
        let d = |c: &(i32, i32)| (c.0 as f64 - mx).powi(2) + (c.1 as f64 - mz).powi(2);
        d(a).total_cmp(&d(b)).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0))
    });
    v
}

/// What the terrain and surface stages read of the band biomes (WG-E1): the class, temperature (sea-level ice) and surface blocks.
/// Colours, titles, spawns and decoration counts are not part of it.
pub fn band_surface_key(gen: &GenConfig) -> String {
    gen.band_biomes.iter().map(band_key_one).collect::<Vec<_>>().join(";")
}

/// [`band_surface_key`] of one band biome.
fn band_key_one(b: &mc_worldgen_config::BandBiome) -> String {
    format!(
        "{}:{}:{:?}:{}:{}:{}:{:?}:{:?}:{:?}:{:?}:{}:{:?}:{:?}:{:?}",
        b.name,
        b.id,
        b.kind,
        b.temperature.to_bits(),
        b.top_block,
        b.filler_block,
        b.base_height.map(f32::to_bits),
        b.height_variation.map(f32::to_bits),
        // (WG-F2) the shaping toolkit and the surface rules: `{:?}` of a float prints every bit that matters
        b.shaping,
        b.surface_rules,
        // (WG-T2) the node graph, without its editor positions
        b.graph.as_ref().map(|g| g.key()).unwrap_or_default(),
        // (the layers, the sculpted stamps and the rock strata shape the ground and its stone: an edit of one remakes the terrain)
        b.layers,
        b.stamps,
        b.strata
    )
}

/// What a change of the inputs invalidated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change3d {
    /// Nothing the 3D view shows (same keys): at most the area moved.
    None,
    /// Only population keys: the raw cache stays, stage 2 runs again.
    Population,
    /// Only the carvers: the base chunks stay, caves and ravines run again, then stage 2.
    Carvers,
    /// Only the `deep` section (or the deep layer was switched on / off): every cache stays; the chunks are sent again with a new deep band.
    Deep,
    /// Seed, terrain, surface or layers: everything.
    Everything,
}

impl Change3d {
    /// Short words for the progress line ("Remaking ...").
    pub fn what(self) -> &'static str {
        match self {
            Change3d::None => "the view",
            Change3d::Population => "the decoration",
            Change3d::Carvers => "the caves and the decoration",
            Change3d::Deep => "the deep layer",
            Change3d::Everything => "the terrain, caves and decoration",
        }
    }
}

/// The three cache keys of a seed and a config.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub base: String,
    pub carve: String,
    pub pop: String,
    /// The `deep` section (WG-D8).
    pub deep: String,
    /// ST-REGEN: the base key without the band biomes, and the band biomes one by one (name:id, what the terrain and surface read of it): an edit of
    /// the second list alone can be limited to the chunks round that biome ([`dirty_chunks`]).
    pub base_global: String,
    pub biomes: Vec<(String, String)>,
}

impl Keys {
    pub fn of(seed: i64, gen: &GenConfig) -> Self {
        let j = |v: Result<String, serde_json::Error>| v.unwrap_or_default();
        Self {
            base_global: format!(
                "{seed}|{}|{}|{}|{}|{:?}|{}",
                j(serde_json::to_string(&gen.terrain)),
                j(serde_json::to_string(&gen.surface)),
                j(serde_json::to_string(&gen.layers)),
                j(serde_json::to_string(&gen.bands)),
                gen.layers.test_bed,
                j(serde_json::to_string(&gen.formations))
            ),
            biomes: gen.band_biomes.iter().map(|b| (format!("{}:{}", b.name, b.id), band_key_one(b))).collect(),
            // (the vertical biomes, WG-E1, decide surface blocks; WG-E3: only what generation reads of a band biome, so a colour or a
            // spawn list edit remakes nothing)
            base: format!(
                "{seed}|{}|{}|{}|{}|{}|{:?}|{}",
                j(serde_json::to_string(&gen.terrain)),
                j(serde_json::to_string(&gen.surface)),
                j(serde_json::to_string(&gen.layers)),
                j(serde_json::to_string(&gen.bands)),
                band_surface_key(gen),
                // (WG-F3) the builder's forced biome is not serialised with the layers, so it is part of the key by itself
                gen.layers.test_bed,
                // (the top-level rock formations)
                j(serde_json::to_string(&gen.formations))
            ),
            // (Studio audit C: the per-biome cave and ravine amounts carve too)
            carve: format!("{}|{}", j(serde_json::to_string(&gen.carvers)), carve_amounts_key(gen)),
            pop: format!(
                "{}|{}|{}|{}|{}|{}|{}",
                j(serde_json::to_string(&gen.decorators)),
                j(serde_json::to_string(&gen.decoration)),
                j(serde_json::to_string(&gen.ores)),
                j(serde_json::to_string(&gen.biome_extras)),
                j(serde_json::to_string(&gen.features)),
                j(serde_json::to_string(&gen.structures)),
                j(serde_json::to_string(&gen.band_biomes.iter().map(|b| (&b.decorator, b.snowy, b.rainy, b.rainfall, &b.decoration, b.structures)).collect::<Vec<_>>()))
            ),
            deep: j(serde_json::to_string(&gen.deep)),
        }
    }

    /// What going from `old` to `self` invalidates.
    pub fn change_from(&self, old: &Keys) -> Change3d {
        if self.base != old.base {
            Change3d::Everything
        } else if self.carve != old.carve {
            Change3d::Carvers
        } else if self.pop != old.pop {
            Change3d::Population
        } else if self.deep != old.deep {
            Change3d::Deep
        } else {
            Change3d::None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Every raw / far chunk of the area was sent.
    RawDone,
    /// Every decorated chunk was sent.
    FullDone,
}

pub enum Msg3 {
    Chunk { epoch: u64, raw_gen: u64, data: Arc<ChunkBlocks> },
    Phase { epoch: u64, phase: Phase, since_start: Duration },
    Failed { epoch: u64, text: String },
}

type RawCache = Arc<Mutex<HashMap<(i32, i32), Arc<RawChunk>>>>;

struct Shared {
    latest: AtomicU64,
    /// Chunks the raw workers took (for the cancel test).
    taken: AtomicUsize,
}

struct Job {
    epoch: u64,
    raw_gen: u64,
    req: Request,
    cache: RawCache,
    /// Chunks before the carvers (terrain + surface), kept across cave edits.
    base: RawCache,
    threads: usize,
    /// ST-REGEN: when the edit is limited to some chunks, the ones whose stage-1 result is sent again (the other cached chunks are left as they are on screen).
    only: Option<Arc<HashSet<(i32, i32)>>>,
}

/// How far the running job is, for the "regenerating" line.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub what: &'static str,
    pub stage: &'static str,
    pub done: usize,
    pub total: usize,
}

pub struct Gen3d {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Msg3>,
    rx: mpsc::Receiver<Msg3>,
    threads: usize,
    epoch: u64,
    raw_gen: u64,
    keys: Keys,
    area: Option<(i32, i32, i32)>,
    cache: RawCache,
    base: RawCache,
    /// ST-REGEN: the config of the last update (what [`dirty_chunks`] compares with), the chunks the running job remakes when it is limited to some
    /// (an edit of band biomes), and the switch back to the whole-area behaviour of before (the bench's "before").
    prev: Option<Arc<GenConfig>>,
    dirty: Option<Arc<HashSet<(i32, i32)>>>,
    legacy: bool,
    /// What the last `update` invalidated, and how many chunks of the running job arrived.
    last_change: Change3d,
    raw_seen: usize,
    full_seen: usize,
    raw_total: usize,
    full_total: usize,
    /// When the running job started; `None` once its last phase came.
    pub started: Option<Instant>,
    /// Time of the last job to the end of its raw stage and of its population stage.
    pub raw_ms: Option<u128>,
    pub full_ms: Option<u128>,
    pub failure: Option<String>,
    pub running: bool,
}

impl Gen3d {
    pub fn new(threads: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            shared: Arc::new(Shared { latest: AtomicU64::new(0), taken: AtomicUsize::new(0) }),
            tx,
            rx,
            threads: threads.max(1),
            epoch: 0,
            raw_gen: 0,
            keys: Keys::default(),
            area: None,
            cache: Arc::new(Mutex::new(HashMap::new())),
            base: Arc::new(Mutex::new(HashMap::new())),
            prev: None,
            dirty: None,
            legacy: false,
            last_change: Change3d::Everything,
            raw_seen: 0,
            full_seen: 0,
            raw_total: 0,
            full_total: 0,
            started: None,
            raw_ms: None,
            full_ms: None,
            failure: None,
            running: false,
        }
    }

    /// The behaviour of before ST-REGEN (the bench's "before"): every edit of the terrain remakes the whole area, nearest the middle first.
    pub fn set_legacy(&mut self, on: bool) {
        self.legacy = on;
    }

    /// How many chunks the running (or last) job limited its remaking to, if it was limited (an edit of band biomes only).
    #[cfg(test)]
    pub fn dirty_count(&self) -> Option<usize> {
        self.dirty.as_ref().map(|d| d.len())
    }

    #[cfg(test)]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[cfg(test)]
    pub fn raw_generation(&self) -> u64 {
        self.raw_gen
    }

    #[cfg(test)]
    pub fn taken(&self) -> usize {
        self.shared.taken.load(Ordering::Relaxed)
    }

    /// Hands over the inputs and the area. Starts a new job (cancelling the running one) when anything changed; returns what
    /// the change invalidated. The raw generation of this `raw_gen` is what the chunks of the messages carry.
    pub fn update(&mut self, req: &Request) -> Change3d {
        // (ST-REGEN: with a pass off the generator gets the config with that pass switched off; with all on, the document's own)
        let eff;
        let req = if req.detail.is_full() {
            req
        } else {
            eff = Request { gen: Arc::new(apply_detail(&req.gen, req.detail)), custom: if req.detail.has(Detail::STRUCTURES) { req.custom.clone() } else { None }, ..req.clone() };
            &eff
        };
        let mut keys = Keys::of(req.seed, &req.gen);
        let (shape, caves) = (req.detail.0 & (Detail::TERRAIN | Detail::SURFACE), req.detail.0 & Detail::CAVES);
        keys.base.push_str(&format!("|d{shape}"));
        keys.base_global.push_str(&format!("|d{shape}"));
        keys.carve.push_str(&format!("|d{caves}"));
        if let Some(c) = &req.custom {
            // (structures are placed by the population stage: a change of them remakes that stage only)
            keys.pop.push_str(&c.fingerprint());
        }
        if !req.deep {
            // (no deep band shown: its numbers change nothing on screen)
            keys.deep.clear();
        }
        let area = (req.cx0, req.cz0, req.n);
        let change = keys.change_from(&self.keys);
        if change == Change3d::None && self.area == Some(area) {
            return change;
        }
        self.dirty = None;
        match change {
            Change3d::Everything => {
                self.raw_gen += 1;
                // (an edit of some band biomes only, in the same area: only the chunks round them are remade, the rest of both caches is kept)
                let dirty = match (&self.prev, self.legacy || self.area != Some(area)) {
                    (Some(old), false) => dirty_chunks(old, &req.gen, &self.keys, &keys, &self.base.lock().unwrap(), req.seed),
                    _ => None,
                };
                match dirty {
                    Some(set) => {
                        let without = |m: &RawCache| -> RawCache { Arc::new(Mutex::new(m.lock().unwrap().iter().filter(|(c, _)| !set.contains(c)).map(|(c, v)| (*c, v.clone())).collect())) };
                        self.cache = without(&self.cache);
                        self.base = without(&self.base);
                        self.dirty = Some(Arc::new(set));
                    }
                    None => {
                        self.cache = Arc::new(Mutex::new(HashMap::new()));
                        self.base = Arc::new(Mutex::new(HashMap::new()));
                    }
                }
            }
            Change3d::Carvers => {
                self.raw_gen += 1;
                self.cache = Arc::new(Mutex::new(HashMap::new()));
            }
            _ => {
                if self.cache.lock().map(|c| c.len()).unwrap_or(0) > CACHE_LIMIT {
                    self.cache = Arc::new(Mutex::new(HashMap::new()));
                }
                if self.base.lock().map(|c| c.len()).unwrap_or(0) > CACHE_LIMIT {
                    self.base = Arc::new(Mutex::new(HashMap::new()));
                }
            }
        }
        self.prev = Some(req.gen.clone());
        self.keys = keys;
        self.area = Some(area);
        self.last_change = change;
        self.raw_seen = 0;
        self.full_seen = 0;
        self.raw_total = self.dirty.as_ref().map_or((req.n * req.n) as usize, |d| d.len().max(1));
        self.full_total = req.full_rect().count();
        self.epoch += 1;
        self.shared.latest.store(self.epoch, Ordering::SeqCst);
        self.failure = None;
        self.started = Some(Instant::now());
        self.raw_ms = None;
        self.full_ms = None;
        self.running = true;
        let mut job_req = req.clone();
        if self.legacy {
            job_req.focus = None;
        }
        let job = Job { epoch: self.epoch, raw_gen: self.raw_gen, req: job_req, cache: self.cache.clone(), base: self.base.clone(), threads: self.threads, only: self.dirty.clone() };
        let (shared, tx) = (self.shared.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("gen3d-job".into())
            .spawn(move || run_job(shared, tx, job))
            .expect("a preview generation thread");
        change
    }

    /// The running job's progress (`None` when idle).
    pub fn progress(&self) -> Option<Progress> {
        if !self.running {
            return None;
        }
        let what = self.last_change.what();
        Some(if self.raw_ms.is_none() {
            Progress { what, stage: if self.last_change == Change3d::Carvers { "caves" } else { "terrain and caves" }, done: self.raw_seen.min(self.raw_total), total: self.raw_total }
        } else {
            Progress { what, stage: "decoration", done: self.full_seen.min(self.full_total), total: self.full_total }
        })
    }

    /// The messages of the current epoch that arrived (older epochs are dropped).
    pub fn poll(&mut self) -> Vec<Msg3> {
        let mut out = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            let e = match &m {
                Msg3::Chunk { epoch, .. } | Msg3::Phase { epoch, .. } | Msg3::Failed { epoch, .. } => *epoch,
            };
            if e != self.epoch {
                continue;
            }
            match &m {
                Msg3::Chunk { data, .. } => match data.kind {
                    Kind::Full => self.full_seen += 1,
                    _ => self.raw_seen += 1,
                },
                Msg3::Phase { phase, since_start, .. } => {
                    match phase {
                        Phase::RawDone => self.raw_ms = Some(since_start.as_millis()),
                        Phase::FullDone => {
                            self.full_ms = Some(since_start.as_millis());
                            self.running = false;
                        }
                    }
                }
                Msg3::Failed { text, .. } => {
                    self.failure = Some(text.clone());
                    self.running = false;
                }
            }
            out.push(m);
        }
        out
    }
}

impl Drop for Gen3d {
    fn drop(&mut self) {
        // a job notices the epoch no longer matches at its next chunk
        self.shared.latest.store(u64::MAX, Ordering::SeqCst);
    }
}

/// ST-REGEN: the config the preview generates with for a set of passes (View > Preview detail). A pass that is off is switched off in the config the
/// generator and the server's population path read (no tree attempts, no ore veins, no structure starts, no lakes ...); nothing else in the pipeline
/// changes, so with every pass on this is not called and the preview is the real generator's. Terrain, surface and caves are not config: see
/// [`preview_base_chunk`] and the carve step of the job.
pub fn apply_detail(gen: &GenConfig, d: Detail) -> GenConfig {
    let mut g = gen.clone();
    // (a count below zero draws nothing; a "1 in N" chance with N this large never hits)
    const NONE: f64 = -999.0;
    const NEVER: f64 = 2.0e9;
    let (ores, trees, structures, population) = (!d.has(Detail::ORES), !d.has(Detail::TREES), !d.has(Detail::STRUCTURES), !d.has(Detail::POPULATION));
    if ores {
        g.ores.clear();
        g.biome_extras.emerald_base = NONE;
        g.biome_extras.silverfish_count = NONE;
    }
    if trees {
        g.biome_extras.jungle_vines = NONE;
        for b in g.band_biomes.iter_mut() {
            b.decoration = None;
        }
    }
    if structures {
        g.structures.mineshaft = false;
        g.structures.village = false;
        g.structures.stronghold = false;
        g.structures.temple = false;
        g.biome_extras.desert_well_chance = NEVER;
    }
    if population {
        g.features.water_lake_chance = NEVER;
        g.features.lava_lake_chance = NEVER;
        for dec in g.decorators.iter_mut().chain(g.band_biomes.iter_mut().map(|b| &mut b.decorator)) {
            dec.water_lake_chance = Some(NEVER);
            dec.lava_lake_chance = Some(NEVER);
        }
        g.features.dungeon_attempts = NONE;
        g.features.water_spring.count = NONE;
        g.features.lava_spring.count = NONE;
    }
    if ores || trees {
        for dec in g.decorators.iter_mut().chain(g.band_biomes.iter_mut().map(|b| &mut b.decorator)) {
            if ores {
                dec.gravel_patch_attempts = NONE;
                dec.sand_patch_attempts = NONE;
                dec.clay_patch_attempts = NONE;
            }
            if trees {
                dec.tree_attempts = NONE;
                dec.flower_attempts = NONE;
                dec.grass_attempts = NONE;
                dec.dead_bush_attempts = NONE;
                dec.mushroom_attempts = NONE;
                dec.sugarcane_attempts = NONE;
                dec.cactus_attempts = NONE;
                dec.lily_pad_attempts = NONE;
                dec.huge_mushroom_attempts = NONE;
            }
        }
    }
    g
}

/// ST-REGEN: the chunk before the carvers for the passes in `d`. All of terrain and surface = [`far_chunk`] (the real generator's stages). Without the
/// surface: the filled terrain only (stone, water, air: no top layers, no bedrock, no strata). Without the terrain shape: a flat plate at sea level `sea`
/// (grass over dirt over stone, bedrock under it when the surface is on) in the chunk's real biomes.
pub fn preview_base_chunk(gen: &mut OverworldGenerator, d: Detail, sea: i32, cx: i32, cz: i32) -> RawChunk {
    let (terrain, surface) = (d.has(Detail::TERRAIN), d.has(Detail::SURFACE));
    if terrain && surface {
        return far_chunk(gen, cx, cz);
    }
    let h = gen.column_height();
    let mut blocks = vec![0u8; 256 * h];
    if terrain {
        gen.build_terrain(cx, cz, &mut blocks);
    } else {
        flat_plate(&mut blocks, h, sea, surface);
    }
    let ids = gen.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
    let mut biomes = [0u8; 256];
    for (o, b) in biomes.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    RawChunk { blocks, biomes, random_after: Some(gen.random.state()), bands: None, meta: None }
}

/// The flat plate of a preview without the terrain shape: the top block at `sea`.
fn flat_plate(blocks: &mut [u8], h: usize, sea: i32, surface: bool) {
    use mc_core::biome::block;
    let top = (sea.max(8) as usize).min(h - 1);
    for col in 0..256 {
        let c = &mut blocks[col * h..(col + 1) * h];
        for (y, b) in c.iter_mut().enumerate().take(top + 1) {
            *b = if !surface {
                block::STONE
            } else if y == 0 {
                block::BEDROCK
            } else if y + 4 <= top {
                block::STONE
            } else if y < top {
                block::DIRT
            } else {
                block::GRASS
            };
        }
    }
}

/// Blocks beyond a band biome's own columns that a change of its definition can move the terrain or the surface at (the vanilla blend kernel reaches 8);
/// `None` when it can reach anywhere (a terrain graph that reads the ocean, regions or the interior distance, a stamp scatter, surface rules by distance).
fn local_reach(b: &mc_worldgen_config::BandBiome) -> Option<i32> {
    if let Some(g) = b.terrain_graph() {
        if g.interior_cap().is_some() || g.ocean_cap().is_some() || g.reads_regions() {
            return None;
        }
    }
    if !b.stamps.is_empty() || b.shaping.as_ref().is_some_and(|s| s.interior_rise.is_some()) {
        return None;
    }
    if b.surface_rules.iter().any(|r| r.ocean_distance.is_some() || r.distance.is_some()) {
        return None;
    }
    Some(8)
}

/// ST-REGEN, dirty regions: the cached chunks (`base`: the chunks before the carvers) that an edit from `old` to `new` can change, or `None` when it can
/// reach anywhere or is not an edit of band biomes alone (then everything is remade). Only an edit of the terrain / surface definition of some band biomes
/// (heights, shaping, graph, surface rules, blocks) is limited: those are read where the biome's own columns lie plus the blend kernel's reach, so the
/// chunks within `radius` chunks of a column of a changed biome are dirty. The biome map itself does not change (the layers are the same), so the
/// answer is read off the cached biome ids; chunks next to the cache that are not cached are sampled.
pub fn dirty_chunks(old: &GenConfig, new: &GenConfig, ok: &Keys, nk: &Keys, base: &HashMap<(i32, i32), Arc<RawChunk>>, seed: i64) -> Option<HashSet<(i32, i32)>> {
    if ok.base_global != nk.base_global || ok.biomes.len() != nk.biomes.len() || ok.biomes.iter().zip(&nk.biomes).any(|(a, b)| a.0 != b.0) {
        return None;
    }
    if !old.formations.is_empty() || !new.formations.is_empty() || !old.custom_features.is_empty() || !new.custom_features.is_empty() || !old.bands.is_empty() || !new.bands.is_empty() || old.band_biomes.len() != new.band_biomes.len() {
        return None;
    }
    // (a wide blend kernel of ANY biome reads its neighbours' heights, a changed one included)
    let mut reach = 8;
    for b in old.band_biomes.iter().chain(new.band_biomes.iter()) {
        if let Some(r) = b.shaping.as_ref().and_then(|s| s.blend_radius) {
            reach = reach.max(r + 4);
        }
    }
    let mut ids: HashSet<u8> = HashSet::new();
    for (i, (a, b)) in ok.biomes.iter().zip(&nk.biomes).enumerate() {
        if a.1 == b.1 {
            continue;
        }
        let (o, n) = (&old.band_biomes[i], &new.band_biomes[i]);
        if o.kind != n.kind || !(0..=254).contains(&n.id) {
            return None;
        }
        reach = reach.max(local_reach(o)?).max(local_reach(n)?);
        ids.insert(n.id as u8);
    }
    if ids.is_empty() {
        return None;
    }
    let radius = 1 + (reach - 8).max(0).saturating_add(15) / 16;
    let (mut x0, mut z0, mut x1, mut z1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(cx, cz) in base.keys() {
        x0 = x0.min(cx);
        z0 = z0.min(cz);
        x1 = x1.max(cx);
        z1 = z1.max(cz);
    }
    if base.is_empty() {
        return Some(HashSet::new());
    }
    let (x0, z0, x1, z1) = (x0 - radius, z0 - radius, x1 + radius, z1 + radius);
    if (x1 - x0 + 1) as i64 * (z1 - z0 + 1) as i64 > 6000 {
        return None;
    }
    let mut sampler: Option<OverworldGenerator> = None;
    let mut dirty: HashSet<(i32, i32)> = HashSet::new();
    for cz in z0..=z1 {
        for cx in x0..=x1 {
            let has = match base.get(&(cx, cz)) {
                Some(c) => c.biomes.iter().any(|b| ids.contains(b)),
                None => {
                    let g = sampler.get_or_insert_with(|| crate::map::new_generator(&crate::map::Spec { id: 0, seed, gen: Arc::new(new.clone()) }));
                    crate::map::sample_biomes(g, cx, cz).iter().any(|b| ids.contains(b))
                }
            };
            if !has {
                continue;
            }
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    let c = (cx + dx, cz + dz);
                    if base.contains_key(&c) {
                        dirty.insert(c);
                    }
                }
            }
        }
    }
    Some(dirty)
}

/// The top of the world the preview generates for (WG-D7): the config's `terrain.max_height` when it asks for more than the vanilla 256
/// (the preview is a world as tall as the config makes it, up to 512), else the vanilla bounds.
pub fn preview_top(gen: &GenConfig) -> i32 {
    gen.terrain.max_height.clamp(256, 512)
}

/// `far`-chunk terrain: the generator's terrain and surface stages without caves (a heightmap-like chunk).
pub fn far_chunk(gen: &mut OverworldGenerator, cx: i32, cz: i32) -> RawChunk {
    let mut blocks = vec![0u8; 256 * gen.column_height()];
    let ids = gen.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
    let mut biomes = [0u8; 256];
    for (o, b) in biomes.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    RawChunk { blocks, biomes, random_after: Some(gen.random.state()), bands: gen.take_band_cells(), meta: gen.take_meta() }
}

/// The chunk before the carvers, from the cache or made (and kept).
fn base_of(job: &Job, gen: &mut Option<OverworldGenerator>, cx: i32, cz: i32) -> Arc<RawChunk> {
    if let Some(hit) = job.base.lock().unwrap().get(&(cx, cz)).cloned() {
        return hit;
    }
    let g = gen_of(job, gen);
    let b = Arc::new(preview_base_chunk(g, job.req.detail, job.req.gen.terrain.sea_level, cx, cz));
    job.base.lock().unwrap().insert((cx, cz), b.clone());
    b
}

/// The worker's generator, made on first use.
fn gen_of<'a>(job: &Job, gen: &'a mut Option<OverworldGenerator>) -> &'a mut OverworldGenerator {
    gen.get_or_insert_with(|| {
        let mut g = OverworldGenerator::with_config(job.req.seed, job.req.gen.clone());
        g.set_top(preview_top(&job.req.gen));
        g
    })
}

fn run_job(shared: Arc<Shared>, tx: mpsc::Sender<Msg3>, job: Job) {
    let epoch = job.epoch;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job_body(&shared, &tx, &job)));
    if let Err(e) = r {
        let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let _ = tx.send(Msg3::Failed { epoch, text });
    }
}

fn job_body(shared: &Arc<Shared>, tx: &mpsc::Sender<Msg3>, job: &Job) {
    let t0 = Instant::now();
    let live = |s: &Shared| s.latest.load(Ordering::Relaxed) == job.epoch;
    let region = job.req.rect();
    let full = job.req.full_rect();
    let order = load_order(full);
    let in_load = |c: &(i32, i32)| c.0 >= full.x0 - 1 && c.0 <= full.x1 + 1 && c.1 >= full.z0 - 1 && c.1 <= full.z1 + 1;

    // ---- stage 1: raw (full square + ring) and far chunks, nearest the middle first
    #[derive(Clone, Copy, PartialEq)]
    enum Make {
        Raw,
        Far,
    }
    let (mx, mz) = job.req.focus.unwrap_or(((region.x0 + region.x1) as f64 / 2.0, (region.z0 + region.z1) as f64 / 2.0));
    let mut work: Vec<((i32, i32), Make)> = Vec::new();
    for cz in region.z0..=region.z1 {
        for cx in region.x0..=region.x1 {
            work.push(((cx, cz), if full.contains(cx, cz) { Make::Raw } else { Make::Far }));
        }
    }
    for c in &order {
        if !region.contains(c.0, c.1) || !full.contains(c.0, c.1) {
            // the ring (and the ring chunks that are in the area as Far): raw too, for the population, not shown as Raw
            work.push((*c, Make::Raw));
        }
    }
    // a ring chunk inside the area appears twice (Far for the display, Raw for the population): fine
    work.sort_by(|a, b| {
        let d = |c: &(i32, i32)| (c.0 as f64 - mx).powi(2) + (c.1 as f64 - mz).powi(2);
        d(&a.0).total_cmp(&d(&b.0))
    });
    let deep_gen = job.req.deep.then(|| mc_core::deep_gen::DeepGenerator::new(job.req.seed, &job.req.gen.deep, mc_core::deep_gen::BOTTOM));
    let with_deep = |c: ChunkBlocks| match &deep_gen {
        Some(g) => c.with_deep(&g.column(c.cx, c.cz)),
        None => c,
    };
    let next = AtomicUsize::new(0);
    let workers = job.threads.min(work.len()).max(1);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut gen: Option<OverworldGenerator> = None;
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= work.len() || !live(shared) {
                        return;
                    }
                    shared.taken.fetch_add(1, Ordering::Relaxed);
                    let ((cx, cz), make) = work[i];
                    let shown = region.contains(cx, cz);
                    match make {
                        Make::Raw => {
                            let hit = job.cache.lock().unwrap().get(&(cx, cz)).cloned();
                            let was_cached = hit.is_some();
                            let raw = match hit {
                                Some(r) => r,
                                None => {
                                    let base = base_of(job, &mut gen, cx, cz);
                                    let r = if job.req.detail.has(Detail::CAVES) {
                                        let mut blocks = base.blocks.clone();
                                        let ids: Vec<i32> = base.biomes.iter().map(|&b| b as i32).collect();
                                        // (the volcano hollows stand in the regions near the chunk)
                                        let anchors = gen_of(job, &mut gen).cavity_anchors(cx, cz);
                                        // (Studio audit C: with the per-biome cave and ravine amounts, as the game carves)
                                        let amounts = CarveAmounts::of(&job.req.gen);
                                        let _ = carve_chunk_amounts(job.req.seed, &job.req.gen.carvers, amounts.as_ref(), &anchors, cx, cz, &mut blocks, &ids, &mc_core::biome::CustomBiomes::from_config(&job.req.gen), &mut |_, _| {});
                                        Arc::new(RawChunk { blocks, biomes: base.biomes, random_after: base.random_after, bands: base.bands.clone(), meta: base.meta.clone() })
                                    } else {
                                        // (the caves pass is off: the chunk is the one before the carvers)
                                        base
                                    };
                                    job.cache.lock().unwrap().insert((cx, cz), r.clone());
                                    r
                                }
                            };
                            if shown && full.contains(cx, cz) && job.only.as_ref().is_none_or(|o| o.contains(&(cx, cz)) || !was_cached) {
                                let data = Arc::new(with_deep(ChunkBlocks::from_raw(cx, cz, Kind::Raw, &raw)));
                                let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
                            }
                        }
                        Make::Far => {
                            let was_cached = job.base.lock().unwrap().contains_key(&(cx, cz));
                            let raw = base_of(job, &mut gen, cx, cz);
                            if job.only.as_ref().is_none_or(|o| o.contains(&(cx, cz)) || !was_cached) {
                                let data = Arc::new(with_deep(ChunkBlocks::from_raw(cx, cz, Kind::Far, &raw)));
                                let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
                            }
                        }
                    }
                }
            });
        }
    });
    if !live(shared) {
        return;
    }
    let _ = tx.send(Msg3::Phase { epoch: job.epoch, phase: Phase::RawDone, since_start: t0.elapsed() });

    // ---- ST-REGEN: every decorating pass is off in the preview detail (terrain-only views): there is nothing for stage 2 to do, so the finished chunks are
    // the raw ones (sent as Full, which replaces a decorated chunk of before) and the job ends here, in the time of stage 1.
    if job.req.detail.0 & (Detail::ORES | Detail::TREES | Detail::STRUCTURES | Detail::POPULATION) == 0 {
        for cz in full.z0..=full.z1 {
            for cx in full.x0..=full.x1 {
                if !region.contains(cx, cz) {
                    continue;
                }
                if !live(shared) {
                    return;
                }
                let raw = job.cache.lock().unwrap().get(&(cx, cz)).cloned();
                if let Some(raw) = raw {
                    let data = Arc::new(with_deep(ChunkBlocks::from_raw(cx, cz, Kind::Full, &raw)));
                    let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
                }
            }
        }
        let _ = tx.send(Msg3::Phase { epoch: job.epoch, phase: Phase::FullDone, since_start: t0.elapsed() });
        return;
    }

    // ---- stage 2: population through the server's load path, on the raw chunks of stage 1
    let raws: HashMap<(i32, i32), RawChunk> = {
        let cache = job.cache.lock().unwrap();
        order.iter().filter(|c| in_load(c)).filter_map(|c| cache.get(c).map(|r| (*c, (**r).clone()))).collect()
    };
    let mut world = World::new(true);
    let mut src = ChunkSource::with_config(job.req.seed, WorldGeneratorType::Default, true, job.req.gen.clone());
    src.raw_cache = Some(Arc::new(raws));
    src.set_custom_structures(job.req.custom.clone());
    world.source = Some(Box::new(src));
    world.seed_unpinned(job.req.seed);
    let top = preview_top(&job.req.gen);
    if top > 256 {
        world.set_bounds(mc_worldgen_config::WorldBounds { min_y: 0, max_y: top });
    }
    let finished = populate_area(&mut world, &order, full, region, &|| live(shared), &mut |data, _| {
        let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data: Arc::new(with_deep(data)) });
    });
    if finished {
        let _ = tx.send(Msg3::Phase { epoch: job.epoch, phase: Phase::FullDone, since_start: t0.elapsed() });
    }
}

/// Stage 2 of a preview, shared with the blend preview (WG-C5): loads `order` through the world's own path (`load_chunk`) and
/// hands each chunk of `full` to `send` the moment it is final (itself and its -x, -z, -x-z neighbours populated), when it lies
/// in `region`. A cascade of a later population (water from a spring flowing on) can still change a chunk that was sent: at the
/// end every chunk is compared with what was sent and the changed ones are sent again, so the end state equals the server path's
/// world. `send` also gets the world's chunk (generation flags). Returns false when `live` went false (the job was cancelled).
pub fn populate_area(world: &mut World, order: &[(i32, i32)], full: ChunkRect, region: ChunkRect, live: &dyn Fn() -> bool, send: &mut dyn FnMut(ChunkBlocks, &mc_core::chunk::Chunk)) -> bool {
    let mut populated: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    // (chunk -> hash of the blocks as sent: a later population can still change a finished chunk)
    let mut sent: HashMap<(i32, i32), u64> = HashMap::new();
    let is_pop = |w: &World, c: (i32, i32)| w.chunk(c.0, c.1).is_some_and(|ch| ch.terrain_populated);
    for &(cx, cz) in order {
        if !live() {
            return false;
        }
        world.load_chunk(cx, cz);
        for px in cx - 1..=cx {
            for pz in cz - 1..=cz {
                if populated.contains(&(px, pz)) || !is_pop(world, (px, pz)) {
                    continue;
                }
                populated.insert((px, pz));
                // the chunks this population can have finished: itself and the +x / +z / +x+z neighbours
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let c = (px + dx, pz + dz);
                    if !full.contains(c.0, c.1) || sent.contains_key(&c) {
                        continue;
                    }
                    let ready = [(0, 0), (-1, 0), (0, -1), (-1, -1)].iter().all(|(ox, oz)| populated.contains(&(c.0 + ox, c.1 + oz)));
                    if ready {
                        let ch = world.chunk(c.0, c.1).expect("a populated neighbour is loaded");
                        let data = ChunkBlocks::from_chunk(ch, Kind::Full);
                        sent.insert(c, blocks_hash(&data));
                        if region.contains(c.0, c.1) {
                            send(data, ch);
                        }
                    }
                }
            }
        }
    }
    // Fluids and other cascades of a population can reach a chunk after it was sent (water poured into a cave by a spring of
    // a ring chunk's population). The server's world is final only now: send the chunks that changed.
    let mut late: Vec<(i32, i32)> = sent.keys().copied().filter(|c| region.contains(c.0, c.1)).collect();
    late.sort_unstable();
    for c in late {
        if !live() {
            return false;
        }
        let ch = world.chunk(c.0, c.1).expect("a sent chunk is loaded");
        let data = ChunkBlocks::from_chunk(ch, Kind::Full);
        if blocks_hash(&data) != sent[&c] {
            send(data, ch);
        }
    }
    true
}

fn blocks_hash(c: &ChunkBlocks) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.ids.hash(&mut h);
    c.meta.hash(&mut h);
    h.finish()
}

/// WG-TALL-320: a mountain biome (id 40, crests at `peak` y) forced over the whole area, in a world whose terrain reaches `max_height`: the test
/// config the map, the side view and the 3D view are checked against the server with. (Peak 480 in a 512 world: even a 6 x 6 chunk area holds
/// ground above y 320; a 320 peak needs about 16 x 16 chunks for its highest crest, see `tests/wg_tall_320.rs`.)
#[cfg(test)]
pub(crate) fn mountain(peak: i32, max_height: i32) -> GenConfig {
    use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomeShaping, ForceBiome};
    let mut c = GenConfig::default();
    c.terrain.max_height = max_height;
    let mut b = BandBiome::frozen_peaks();
    b.name = "mountain".into();
    b.id = 40;
    b.title = "Mountain".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = 40;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.6);
    b.height_variation = Some(0.6);
    b.shaping = Some(BiomeShaping { peak_height: Some(peak), ..Default::default() });
    c.band_biomes.push(b);
    c.layers.test_bed = Some(ForceBiome { biome: 40, cx: 0, cz: 0, radius: 1 << 24 });
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::Region;

    fn run_to_end(g: &mut Gen3d, req: &Request) -> (HashMap<(i32, i32), Arc<ChunkBlocks>>, u128, u128) {
        g.update(req);
        let mut out: HashMap<(i32, i32), Arc<ChunkBlocks>> = HashMap::new();
        let t = Instant::now();
        while g.running {
            assert!(t.elapsed() < Duration::from_secs(120), "the preview job did not finish");
            for m in g.poll() {
                if let Msg3::Chunk { data, .. } = m {
                    out.insert((data.cx, data.cz), data);
                }
            }
            if let Some(f) = &g.failure {
                panic!("job failed: {f}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (out, g.raw_ms.unwrap_or(0), g.full_ms.unwrap_or(0))
    }

    fn req(seed: i64, gen: &GenConfig, cx0: i32, cz0: i32, n: i32) -> Request {
        Request { seed, gen: Arc::new(gen.clone()), cx0, cz0, n, deep: false, custom: None, detail: Detail::FULL, focus: None }
    }

    /// Raw chunks are exactly the generator's: the array `OverworldGenerator::generate` makes, which is what the server's
    /// `load_chunk` starts from.
    #[test]
    fn raw_chunks_are_the_generators() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(3);
        let mut seen_raw = HashMap::new();
        let r = req(4242, &gen, -2, -1, 4);
        g.update(&r);
        let t = Instant::now();
        while g.running && t.elapsed() < Duration::from_secs(120) {
            for m in g.poll() {
                if let Msg3::Chunk { data, .. } = m {
                    if data.kind == Kind::Raw {
                        seen_raw.insert((data.cx, data.cz), data);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!seen_raw.is_empty());
        let mut reference = OverworldGenerator::with_config(4242, Arc::new(gen));
        for (&(cx, cz), c) in &seen_raw {
            let want = reference.generate(cx, cz);
            assert!(c.ids == want.blocks, "raw chunk {cx},{cz} differs from the generator");
            assert_eq!(c.biomes, want.biomes);
        }
    }

    /// Full chunks are exactly what the server's load path makes in the same order, with and without the raw cache.
    #[test]
    fn full_chunks_are_the_servers() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(3);
        let r = req(777, &gen, 0, 0, 4);
        let (chunks, _, _) = run_to_end(&mut g, &r);
        let full: Vec<_> = chunks.values().filter(|c| c.kind == Kind::Full).collect();
        assert_eq!(full.len(), 16, "every chunk of a 4 x 4 area ends Full");
        // the plain server path, same order, no cache
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(777, WorldGeneratorType::Default, true, Arc::new(gen.clone()))));
        world.seed_unpinned(777);
        for (cx, cz) in load_order(r.full_rect()) {
            world.load_chunk(cx, cz);
        }
        for c in full {
            let want = ChunkBlocks::from_chunk(world.chunk(c.cx, c.cz).unwrap(), Kind::Full);
            assert!(c.ids == want.ids, "full chunk {},{} differs in block ids from the server path", c.cx, c.cz);
            assert!(c.meta == want.meta, "full chunk {},{} differs in metadata", c.cx, c.cz);
        }
        // and the population did something: some chunk has a block the raw stage never makes (a log, leaves or an ore)
        let decorated = chunks.values().any(|c| c.kind == Kind::Full && c.ids.iter().any(|&b| b == 17 || b == 18 || b == 16));
        assert!(decorated, "population left no trees or ores in 16 chunks");
    }

    /// ST-4: a standalone structure forced into the preview is exactly what the server path builds for the same seed, config and structures.
    #[test]
    fn custom_structures_in_the_preview_are_the_servers() {
        use mc_content::structures::{Air, Kind as StKind, StructureDef};
        use mc_core::schematic::Schematic;
        use mc_core::structure::custom::{CustomStructures, TestBed};
        let mut gen = GenConfig::default();
        gen.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 1, cx: 40, cz: 40, radius: 1 << 24 });
        let def = StructureDef { kind: StKind::Standalone, air: Air::Keep, ..StructureDef::default() };
        let mut s = Schematic::new(5, 3, 5);
        for z in 0..5 {
            for x in 0..5 {
                s.set(x, 0, z, 98, 0);
                s.set(x, 1, z, 98, 0);
            }
        }
        let (cs, problems) = CustomStructures::build([("t:stone", &def, &s)]);
        assert!(problems.is_empty(), "{problems:?}");
        let cs = Arc::new(cs.with_test_bed(TestBed { village_chunk: None, force_piece: None, standalone_at: Some(("t:stone".into(), (2, 2))) }));
        let r = Request { custom: Some(cs.clone()), ..req(321, &gen, 0, 0, 4) };
        let mut g = Gen3d::new(3);
        let (chunks, _, _) = run_to_end(&mut g, &r);
        let mut world = World::new(true);
        let mut src = ChunkSource::with_config(321, WorldGeneratorType::Default, true, Arc::new(gen.clone()));
        src.set_custom_structures(Some(cs));
        world.source = Some(Box::new(src));
        world.seed_unpinned(321);
        for (cx, cz) in load_order(r.full_rect()) {
            world.load_chunk(cx, cz);
        }
        let mut bricks = 0;
        for c in chunks.values().filter(|c| c.kind == Kind::Full) {
            let want = ChunkBlocks::from_chunk(world.chunk(c.cx, c.cz).unwrap(), Kind::Full);
            assert!(c.ids == want.ids && c.meta == want.meta, "chunk {},{} differs from the server path", c.cx, c.cz);
            bricks += c.ids.iter().filter(|&&b| b == 98).count();
        }
        assert!(bricks >= 40, "the structure's 5 x 5 x 2 blocks are in the preview: {bricks}");
        // without it there are none
        let (plain, _, _) = run_to_end(&mut Gen3d::new(3), &Request { custom: None, ..r.clone() });
        assert_eq!(plain.values().map(|c| c.ids.iter().filter(|&&b| b == 98).count()).sum::<usize>(), 0);
    }

    /// The plain server path for a config: the area loaded in the preview's order, no cache.
    fn server_chunks(seed: i64, gen: &GenConfig, r: &Request) -> World {
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(gen.clone()))));
        world.seed_unpinned(seed);
        for (cx, cz) in load_order(r.full_rect()) {
            world.load_chunk(cx, cz);
        }
        world
    }

    fn assert_matches_server(what: &str, chunks: &HashMap<(i32, i32), Arc<ChunkBlocks>>, world: &World) {
        let full: Vec<_> = chunks.values().filter(|c| c.kind == Kind::Full).collect();
        assert_eq!(full.len(), 16, "{what}: every chunk of a 4 x 4 area ends Full");
        for c in full {
            let want = ChunkBlocks::from_chunk(world.chunk(c.cx, c.cz).unwrap(), Kind::Full);
            assert!(c.ids == want.ids, "{what}: chunk {},{} differs in block ids from the server path", c.cx, c.cz);
            assert!(c.meta == want.meta, "{what}: chunk {},{} differs in metadata", c.cx, c.cz);
        }
    }

    /// The edits the pages make, a few per page (WG-B4): every one gives the server's chunks, made from scratch and made as
    /// an edit of the default config (the stage-aware path: cached base / raw chunks reused).
    #[test]
    fn tweaked_configs_match_the_server() {
        let seed = 31337;
        let base = GenConfig::default();
        let ore = |c: &GenConfig, block: i64| c.ores.iter().position(|o| o.block as i64 == block).expect("a vanilla ore");
        let mut cases: Vec<(&str, GenConfig)> = Vec::new();
        let mut c = base.clone();
        c.layers.zoom_count = 5;
        c.layers.biome_table.retain(|e| e.0 != 2);
        cases.push(("biomes: larger regions, no desert", c));
        let mut c = base.clone();
        c.terrain.sea_level = 70;
        c.terrain.horizontal_scale = 760.0;
        cases.push(("terrain: sea level 70, scale 760", c));
        let mut c = base.clone();
        c.carvers.caves.rarity = 3.0;
        c.carvers.caves.count_max = 20;
        c.carvers.lava_level = 20;
        c.carvers.ravines.rarity = 10.0;
        cases.push(("caves: frequent caves and ravines", c));
        let mut c = base.clone();
        let i = ore(&c, 56);
        c.ores[i].count *= 5.0;
        c.ores[i].max_y = 64;
        let g = ore(&c, 13);
        c.ores[g].min_y = 60;
        c.ores[g].max_y = 128;
        cases.push(("ores: diamonds x5, gravel above 60", c));
        // WG-G1: a curve and air-exposure multipliers on the surface ores
        let mut c = base.clone();
        let i = ore(&c, 56);
        c.ores[i].count = 4.0;
        c.ores[i].curve = Some(vec![
            mc_worldgen_config::OreCurvePoint { y: 0, weight: 0.2 },
            mc_worldgen_config::OreCurvePoint { y: 11, weight: 2.0 },
            mc_worldgen_config::OreCurvePoint { y: 15, weight: 0.0 },
        ]);
        c.ores[i].exposure = Some(mc_worldgen_config::OreExposure { exposed: 3.0, hidden: 0.5, liquids_count: true });
        let k = ore(&c, 16);
        c.ores[k].exposure = Some(mc_worldgen_config::OreExposure { exposed: 0.5, hidden: 1.5, liquids_count: false });
        cases.push(("ores: G1 curve and exposure", c));
        let mut c = base.clone();
        let forest = c.decorators.iter().position(|d| d.biome == 4).unwrap();
        c.decorators[forest].tree_attempts += 2.0;
        c.decoration.sand_size = 9;
        c.decoration.flower_y.min = 60;
        cases.push(("decoration: more trees, bigger sand, flower heights", c));
        let mut c = base.clone();
        c.features.water_lake_chance = 1.0;
        c.features.dungeon_attempts = 30.0;
        c.features.lava_spring.count = 60.0;
        cases.push(("lakes: water lakes everywhere, dungeons, springs", c));
        let mut c = base.clone();
        c.structures.mineshaft_chance = 0.2;
        c.structures.village_distance = 12;
        c.structures.village_gap = 3;
        cases.push(("structures: mineshafts and villages", c));

        let r = req(seed, &base, 0, 0, 4);
        let mut incremental = Gen3d::new(3);
        run_to_end(&mut incremental, &r);
        for (what, cfg) in &cases {
            let r = req(seed, cfg, 0, 0, 4);
            let world = server_chunks(seed, cfg, &r);
            let mut fresh = Gen3d::new(3);
            let (chunks, _, _) = run_to_end(&mut fresh, &r);
            assert_matches_server(&format!("{what} (from scratch)"), &chunks, &world);
            let (chunks, _, _) = run_to_end(&mut incremental, &r);
            assert_matches_server(&format!("{what} (as an edit)"), &chunks, &world);
            // back to the default for the next edit
            run_to_end(&mut incremental, &req(seed, &base, 0, 0, 4));
        }
    }

    /// A cave edit starts from the cached base chunks: the base cache survives, the raw cache and its generation do not, and the
    /// raw chunks that come out are the generator's.
    #[test]
    fn a_cave_edit_reuses_the_base_chunks() {
        let base = GenConfig::default();
        let mut g = Gen3d::new(2);
        run_to_end(&mut g, &req(8, &base, 0, 0, 4));
        let cached = g.base.lock().unwrap().len();
        assert!(cached >= 16, "the base chunks are kept ({cached})");
        let mut caves = base.clone();
        caves.carvers.caves.rarity = 2.0;
        caves.carvers.ravines.rarity = 5.0;
        g.update(&req(8, &caves, 0, 0, 4));
        let t = Instant::now();
        let mut raw = HashMap::new();
        while g.running && t.elapsed() < Duration::from_secs(120) {
            for m in g.poll() {
                if let Msg3::Chunk { data, .. } = m {
                    if data.kind == Kind::Raw {
                        raw.insert((data.cx, data.cz), data);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(g.base.lock().unwrap().len() >= cached, "the base cache was not dropped");
        let mut reference = OverworldGenerator::with_config(8, Arc::new(caves));
        assert_eq!(raw.len(), 16);
        for (&(cx, cz), c) in &raw {
            let want = reference.generate(cx, cz);
            assert!(c.ids == want.blocks, "raw chunk {cx},{cz} after a cave edit differs from the generator");
        }
    }

    /// The progress line follows the job: the stage it is in, how many chunks of how many.
    #[test]
    fn progress_counts_chunks_and_names_the_remade_part() {
        let base = GenConfig::default();
        let mut g = Gen3d::new(2);
        assert!(g.progress().is_none());
        g.update(&req(2, &base, 0, 0, 4));
        let p = g.progress().expect("running");
        assert_eq!((p.total, p.stage, p.what), (16, "terrain and caves", "the terrain, caves and decoration"));
        let t = Instant::now();
        while g.running && t.elapsed() < Duration::from_secs(120) {
            g.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(g.progress().is_none(), "idle once the decoration is done");
        let mut ores = base.clone();
        ores.ores[0].count += 1.0;
        g.update(&req(2, &ores, 0, 0, 4));
        let p = g.progress().expect("running again");
        assert_eq!(p.what, "the decoration");
        while g.running && t.elapsed() < Duration::from_secs(120) {
            g.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// An ore change reruns population only (the raw cache and its generation are kept); a terrain change reruns everything.
    #[test]
    fn stage_aware_invalidation() {
        let base = GenConfig::default();
        let mut g = Gen3d::new(2);
        assert_eq!(g.update(&req(1, &base, 0, 0, 4)), Change3d::Everything);
        let e1 = g.epoch();
        assert_eq!(g.update(&req(1, &base, 0, 0, 4)), Change3d::None);
        assert_eq!(g.epoch(), e1, "same inputs and area start no job");
        let mut ores = base.clone();
        ores.ores[0].count += 3.0;
        assert_eq!(g.update(&req(1, &ores, 0, 0, 4)), Change3d::Population);
        assert!(g.epoch() > e1);
        let rg = g.raw_gen;
        let mut trees = ores.clone();
        trees.decorators[4].tree_attempts += 1.0;
        assert_eq!(g.update(&req(1, &trees, 0, 0, 4)), Change3d::Population);
        assert_eq!(g.raw_gen, rg, "population changes keep the raw generation");
        let mut caves = trees.clone();
        caves.carvers.caves.enabled = false;
        assert_eq!(g.update(&req(1, &caves, 0, 0, 4)), Change3d::Carvers, "caves keep the base chunks");
        assert_eq!(g.raw_gen, rg + 1);
        let mut terrain = caves.clone();
        terrain.terrain.sea_level = 70;
        assert_eq!(g.update(&req(1, &terrain, 0, 0, 4)), Change3d::Everything);
        assert_eq!(g.update(&req(2, &terrain, 0, 0, 4)), Change3d::Everything, "a new seed is everything");
        // moving the area alone keeps both keys
        assert_eq!(g.update(&req(2, &terrain, 3, 0, 4)), Change3d::None);
    }

    /// An ore edit leaves the raw chunks as they were (reused from the cache) and changes only the finished ones.
    #[test]
    fn an_ore_change_reuses_the_raw_stage() {
        let base = GenConfig::default();
        let mut g = Gen3d::new(2);
        let (a, _, _) = run_to_end(&mut g, &req(5, &base, 0, 0, 4));
        let mut more = base.clone();
        for o in more.ores.iter_mut() {
            o.count *= 3.0;
        }
        let (b, _, _) = run_to_end(&mut g, &req(5, &more, 0, 0, 4));
        // the same final key set in both runs
        assert_eq!(a.len(), b.len());
        let ores = |m: &HashMap<(i32, i32), Arc<ChunkBlocks>>| m.values().filter(|c| c.kind == Kind::Full).map(|c| c.ids.iter().filter(|&&x| x == 16 || x == 15).count()).sum::<usize>();
        assert!(ores(&b) > ores(&a), "tripled ore counts must add ore blocks ({} vs {})", ores(&a), ores(&b));
    }

    /// A tall config (WG-D7) previews its peaks above y 255: the raw chunks are the generator's tall arrays, the finished ones are what a
    /// world with a high band makes, and the viewer's column grows to hold them.
    #[test]
    fn a_tall_config_previews_its_peaks_like_a_tall_world() {
        let gen = mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen;
        let seed = 43;
        // (the chunk (-8, 5) is the first of this seed's area with a peak above 300)
        let r = req(seed, &gen, -10, 4, 4);
        let mut g = Gen3d::new(3);
        let (chunks, _, _) = run_to_end(&mut g, &r);
        let mut reference = OverworldGenerator::with_config(seed, Arc::new(gen.clone()));
        reference.set_top(512);
        let mut tall = 0;
        for c in chunks.values().filter(|c| c.kind == Kind::Raw) {
            let want = reference.generate(c.cx, c.cz);
            assert!(c.ids == want.blocks, "raw chunk {},{} differs from the generator", c.cx, c.cz);
            assert_eq!(c.height(), 512);
        }
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(gen.clone()))));
        world.set_bounds(mc_worldgen_config::WorldBounds { min_y: 0, max_y: 512 });
        world.seed_unpinned(seed);
        for (cx, cz) in load_order(r.full_rect()) {
            world.load_chunk(cx, cz);
        }
        for c in chunks.values().filter(|c| c.kind == Kind::Full) {
            let want = ChunkBlocks::from_chunk(world.chunk(c.cx, c.cz).unwrap(), Kind::Full);
            assert!(c.ids == want.ids, "full chunk {},{} differs in block ids from the tall server path", c.cx, c.cz);
            assert!(c.meta == want.meta);
            if c.height() > 256 && (256..c.height()).any(|y| (0..16).any(|x| (0..16).any(|z| c.id(x, y, z) != 0))) {
                tall += 1;
            }
        }
        assert!(tall > 0, "no finished chunk has blocks above 255");
        // the mesher's region sees the tall column
        let mut region = Region::new(r.cx0, r.cz0, r.n);
        for c in chunks.values() {
            region.set(c.clone());
        }
        assert!(region.height() >= 320, "{}", region.height());
    }

    /// WG-TALL-320: a custom biome with peaks at y 320 previews blocks up to y 320 and above, and the preview is the server's: the raw
    /// chunks are the generator's, the finished ones what a tall world loads, and both have the same highest block.
    #[test]
    fn a_320_mountain_previews_like_the_server() {
        let gen = mountain(480, 512);
        assert!(mc_worldgen_config::validate(&gen).is_empty(), "{:?}", mc_worldgen_config::validate(&gen));
        let seed = 77;
        let r = req(seed, &gen, 0, 0, 6);
        let mut g = Gen3d::new(3);
        let (chunks, _, _) = run_to_end(&mut g, &r);
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(gen.clone()))));
        world.set_bounds(mc_worldgen_config::WorldBounds { min_y: 0, max_y: 512 });
        world.seed_unpinned(seed);
        for (cx, cz) in load_order(r.full_rect()) {
            world.load_chunk(cx, cz);
        }
        let top_of = |c: &ChunkBlocks| (0..c.height()).rev().find(|&y| (0..16).any(|x| (0..16).any(|z| !matches!(c.id(x, y, z), 0 | 8 | 9)))).unwrap_or(0);
        let (mut studio, mut server) = (0, 0);
        for c in chunks.values().filter(|c| c.kind == Kind::Full) {
            let want = ChunkBlocks::from_chunk(world.chunk(c.cx, c.cz).unwrap(), Kind::Full);
            assert!(c.ids == want.ids, "full chunk {},{} differs from the server", c.cx, c.cz);
            studio = studio.max(top_of(c));
            server = server.max(top_of(&want));
        }
        assert_eq!(studio, server);
        assert!(studio >= 320, "the highest block of the preview is y {studio}");
        assert!(studio < 512, "the terrain stays under the height limit (y {studio})");
    }

    /// A job superseded by a newer epoch stops at its next chunk instead of making the whole area.
    #[test]
    fn a_stale_job_is_cancelled() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(1);
        g.update(&req(9, &gen, 0, 0, 24));
        std::thread::sleep(Duration::from_millis(20));
        let mut other = gen.clone();
        other.terrain.sea_level = 62;
        g.update(&req(9, &other, 100, 100, 4));
        let t = Instant::now();
        while g.running && t.elapsed() < Duration::from_secs(60) {
            g.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        // 24 x 24 raw + ring = 676 chunks, 1 worker: far fewer than all of them were taken by the stale job + the 4 x 4 job
        assert!(g.taken() < 676 + 36, "the stale job kept going: {} chunks taken", g.taken());
    }

    /// The time to a first picture of 16 x 16 chunks: the raw stage, then the mesh of the whole area (printed with --nocapture).
    #[test]
    fn time_to_first_view_of_16_chunks() {
        use crate::atlas3d;
        use crate::look::Table;
        use crate::mesh::{MeshMsg, MeshOptions, Mesher};
        use crate::voxel::Region;
        let gen = GenConfig::default();
        let t0 = Instant::now();
        let a = atlas3d::load(atlas3d::find_jar().as_deref());
        let t_assets = t0.elapsed();
        let table = Arc::new(Table::new(&a.names));
        let cm = Arc::new(atlas3d::Colormaps { grass: a.colormaps.grass.clone(), foliage: a.colormaps.foliage.clone() });
        let mut g = Gen3d::new(7);
        let r = req(12345, &gen, -8, -8, 16);
        let t = Instant::now();
        g.update(&r);
        let mut region = Region::new(-8, -8, 16);
        let mut raw_at = None;
        while region.loaded() < 256 {
            assert!(t.elapsed() < Duration::from_secs(60));
            for m in g.poll() {
                if let Msg3::Chunk { data, .. } = m {
                    region.set(data);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        raw_at.get_or_insert(t.elapsed());
        let mut mesher = Mesher::new(7, table, cm);
        mesher.request(region.clone(), MeshOptions::default());
        let mut got = 0;
        while mesher.busy {
            assert!(t.elapsed() < Duration::from_secs(60));
            for m in mesher.poll() {
                if matches!(m, MeshMsg::Chunk { .. }) {
                    got += 1;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let first = t.elapsed();
        eprintln!("first view of 16x16: assets {} ms (jar read once), raw {} ms, + mesh = {} ms total ({} chunk meshes)", t_assets.as_millis(), raw_at.unwrap().as_millis(), first.as_millis(), got);
        assert_eq!(got, 256);
        assert!(first < Duration::from_millis(2500), "first view took {first:?}");
    }

    /// Far chunks of a big area are terrain only (no caves, no decoration) and the area still ends complete.
    #[test]
    fn far_chunks_are_terrain_only() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(4);
        let r = req(31, &gen, 0, 0, 34);
        let full = r.full_rect();
        assert_eq!((full.x0, full.x1), (1, 32));
        let (chunks, _, _) = run_to_end(&mut g, &r);
        assert_eq!(chunks.len(), 34 * 34);
        let far = chunks.get(&(0, 0)).unwrap();
        assert_eq!(far.kind, Kind::Far);
        let mut reference = OverworldGenerator::with_config(31, Arc::new(gen));
        let want = far_chunk(&mut reference, 0, 0);
        assert!(far.ids == want.blocks);
        assert_eq!(chunks.get(&(10, 10)).unwrap().kind, Kind::Full);
    }

    /// The deep layer (WG-D8): with `deep` on every chunk has the 128 rows of the deep generator under its own rows, which are the same as
    /// without; the rows are what a server world with a deeper bottom holds there; switching it on or off keeps every cache.
    #[test]
    fn the_deep_layer_sits_under_the_world_and_is_the_servers() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(3);
        let plain = req(777, &gen, 0, 0, 4);
        let (a, _, _) = run_to_end(&mut g, &plain);
        let raw_gen = g.raw_generation();
        let deep = Request { deep: true, ..plain.clone() };
        let (b, _, _) = run_to_end(&mut g, &deep);
        assert_eq!(g.raw_generation(), raw_gen, "the deep layer does not remake the terrain");
        assert_eq!(b.len(), a.len());
        let dg = mc_core::deep_gen::DeepGenerator::new(777, &gen.deep, -128);
        for (key, with) in &b {
            let without = &a[key];
            assert_eq!((with.kind, with.height()), (without.kind, without.height() + 128));
            let col = dg.column(with.cx, with.cz);
            for c in 0..256 {
                let nh = with.height();
                assert_eq!(with.ids[c * nh..c * nh + 128], col[c * 128..(c + 1) * 128], "chunk {key:?} column {c}: the deep rows");
                assert_eq!(with.ids[c * nh + 128..(c + 1) * nh], without.ids[c * without.height()..(c + 1) * without.height()], "the world rows");
            }
        }
        // the server: a world whose bottom is -128 holds the same blocks (read at world y)
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(777, WorldGeneratorType::Default, true, Arc::new(gen.clone()))));
        world.seed_unpinned(777);
        world.set_bounds(mc_worldgen_config::WorldBounds { min_y: -128, max_y: 256 });
        world.enable_deep_generation();
        for (cx, cz) in load_order(deep.full_rect()) {
            world.load_chunk(cx, cz);
        }
        let c = &b[&(1, 2)];
        for (x, y, z) in [(0, -128, 0), (3, -100, 9), (15, -60, 15), (7, -5, 2), (8, -1, 8), (4, 0, 4), (9, 63, 9)] {
            assert_eq!(c.ids[c.at(x, (y + 128) as usize, z)] as i32, world.get_block(16 + x as i32, y, 32 + z as i32), "block {x},{y},{z}");
        }
        // WG-G1: the balanced deep ores (exposure multipliers) and a curve are the server world's too, all 128 rows of a chunk
        let mut gen2 = gen.clone();
        gen2.deep.ores = mc_worldgen_config::DeepConfig::balanced_ores();
        let diamond = gen2.deep.ores.iter().position(|o| o.block == 56).unwrap();
        gen2.deep.ores[diamond].curve = Some(vec![
            mc_worldgen_config::OreCurvePoint { y: -128, weight: 0.0 },
            mc_worldgen_config::OreCurvePoint { y: -90, weight: 3.0 },
            mc_worldgen_config::OreCurvePoint { y: -40, weight: 0.0 },
        ]);
        let deep2 = Request { gen: Arc::new(gen2.clone()), ..deep.clone() };
        let (b2, _, _) = run_to_end(&mut g, &deep2);
        let mut world2 = World::new(true);
        world2.source = Some(Box::new(ChunkSource::with_config(777, WorldGeneratorType::Default, true, Arc::new(gen2.clone()))));
        world2.seed_unpinned(777);
        world2.set_bounds(mc_worldgen_config::WorldBounds { min_y: -128, max_y: 256 });
        world2.enable_deep_generation();
        for (cx, cz) in load_order(deep2.full_rect()) {
            world2.load_chunk(cx, cz);
        }
        let c2 = &b2[&(1, 2)];
        let mut ores_seen = 0;
        for x in 0..16usize {
            for z in 0..16usize {
                for y in -128..0i32 {
                    let want = world2.get_block(16 + x as i32, y, 32 + z as i32);
                    assert_eq!(c2.ids[c2.at(x, (y + 128) as usize, z)] as i32, want, "G1 block {x},{y},{z}");
                    ores_seen += i32::from(want == 56);
                }
            }
        }
        assert!(ores_seen > 0, "the chunk holds deep diamonds");
        // switching it off again is a change of the deep key only
        let (back, _, _) = run_to_end(&mut g, &plain);
        assert_eq!(back[&(1, 2)].height(), a[&(1, 2)].height());
        assert_eq!(g.raw_generation(), raw_gen);
    }

    /// An edit of the deep numbers remakes the deep layer only when it is shown.
    #[test]
    fn deep_edits_are_a_deep_change_only_while_the_layer_is_shown() {
        let mut g = Gen3d::new(1);
        let base = GenConfig::default();
        let mut edited = base.clone();
        edited.deep.ceiling_depth = 3;
        let r = |gen: &GenConfig, deep: bool| Request { deep, ..req(5, gen, 0, 0, 4) };
        assert_eq!(g.update(&r(&base, false)), Change3d::Everything);
        assert_eq!(g.update(&r(&edited, false)), Change3d::None, "not shown: nothing to remake");
        assert_eq!(g.update(&r(&edited, true)), Change3d::Deep, "switched on");
        assert_eq!(g.update(&r(&base, true)), Change3d::Deep, "edited while shown");
        assert_eq!(g.update(&r(&base, false)), Change3d::Deep, "switched off");
    }
    /// A shaped surface biome (id 40) placed in the layers: what the builder previews.
    fn shaped_config() -> GenConfig {
        use mc_worldgen_config::*;
        let mut c = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.name = "terraced_highlands".into();
        b.title = "Terraced Highlands".into();
        b.id = 40;
        b.decorator.biome = 40;
        b.kind = BiomeKind::ExtremeHills;
        b.snowy = false;
        b.temperature = 0.4;
        b.top_block = 2;
        b.filler_block = 3;
        b.base_height = Some(0.9);
        b.height_variation = Some(0.7);
        b.shaping = Some(BiomeShaping { terraces: Some(Terraces { step: 10.0, smoothness: 0.0 }), ridged: Some(NoiseTerm::new(170.0, 40.0, 3)), ..Default::default() });
        c.band_biomes = vec![b];
        c.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 });
        c
    }

    /// WG-F3: the builder's test bed. With no forced biome the preview is the server's, byte for byte. With a forced disc the terrain, caves and
    /// biomes of every chunk beyond the disc and the blend margin are the plain ones, and so is everything (decoration too) upstream of the disc in
    /// the population order: a population writes into the +x / +z neighbours, so a changed chunk can change the trees of the chunks after it,
    /// exactly as it does on the server (the preview shows one valid order; question 12).
    #[test]
    fn a_test_bed_is_the_servers_outside_the_disc() {
        let seed = 20261028;
        let mut gen = shaped_config();
        // (villages and temples ask the biome they stand in, so a forced disc can remove one and the chunks round it change)
        gen.structures.village = false;
        gen.structures.temple = false;
        // (raw chunks: terrain + caves, the first message of each chunk; full chunks: the end state)
        let area = |g: &GenConfig| {
            let mut gen3 = Gen3d::new(3);
            gen3.update(&req(seed, g, -6, -6, 13));
            let (mut raw, mut full) = (HashMap::new(), HashMap::new());
            let t = Instant::now();
            while gen3.running {
                assert!(t.elapsed() < Duration::from_secs(120));
                for m in gen3.poll() {
                    if let Msg3::Chunk { data, .. } = m {
                        let map = if data.kind == Kind::Full { &mut full } else { &mut raw };
                        map.insert((data.cx, data.cz), data);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            (raw, full)
        };
        let (plain_raw, plain) = area(&gen);
        assert_eq!((plain.len(), plain_raw.len()), (169, 169));
        let mut bed = gen.clone();
        // (1) a test bed that forces nothing is the plain preview
        bed.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 40, cx: 8, cz: 8, radius: 0 });
        let (none_raw, none) = area(&bed);
        for (k, c) in &plain {
            assert!(c.ids == none[k].ids && c.meta == none[k].meta && c.biomes == none[k].biomes, "chunk {k:?} differs with no forced biome");
            assert!(plain_raw[k].ids == none_raw[k].ids, "raw chunk {k:?} differs with no forced biome");
        }
        // (2) a forced disc
        let force = mc_worldgen_config::ForceBiome { biome: 40, cx: 8, cz: 8, radius: 24 };
        bed.layers.test_bed = Some(force);
        let (forced_raw, forced) = area(&bed);
        let margin = (force.radius + 56) as f64;
        let (mut raw_same, mut full_same, mut differ) = (0, 0, 0);
        for &(cx, cz) in forced.keys() {
            let (dx, dz) = ((cx * 16 + 8 - force.cx) as f64, (cz * 16 + 8 - force.cz) as f64);
            let (c, p) = (&forced[&(cx, cz)], &plain[&(cx, cz)]);
            if (dx * dx + dz * dz).sqrt() >= margin {
                assert!(forced_raw[&(cx, cz)].ids == plain_raw[&(cx, cz)].ids && c.biomes == p.biomes, "terrain of chunk {cx},{cz} outside the test bed differs from the server");
                raw_same += 1;
                // (the decoration of the chunks that come before the disc in the +x / +z chain)
                if dx <= -margin || dz <= -margin {
                    assert!(c.ids == p.ids && c.meta == p.meta, "chunk {cx},{cz} upstream of the test bed differs from the server");
                    full_same += 1;
                }
            } else if c.ids != p.ids {
                differ += 1;
            }
        }
        assert!(raw_same >= 80 && full_same >= 20 && differ >= 1, "{raw_same} terrain chunks / {full_same} decorated chunks checked outside, {differ} changed inside");
        let mid = &forced[&(0, 0)];
        assert!(mid.biomes.iter().all(|&b| b == 40), "the middle chunk is the forced biome");
        assert!(!plain[&(0, 0)].biomes.iter().all(|&b| b == 40));
    }

    /// The forced disc is part of the base key (it is not serialised with the layers), so moving it remakes everything and keeping it remakes nothing.
    #[test]
    fn the_forced_disc_is_part_of_the_base_key() {
        let gen = shaped_config();
        let mut a = gen.clone();
        a.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 40, cx: 0, cz: 0, radius: 48 });
        let mut b = a.clone();
        b.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 40, cx: 0, cz: 0, radius: 64 });
        assert_eq!(Keys::of(1, &a).change_from(&Keys::of(1, &gen)), Change3d::Everything);
        assert_eq!(Keys::of(1, &b).change_from(&Keys::of(1, &a)), Change3d::Everything);
        assert_eq!(Keys::of(1, &b).change_from(&Keys::of(1, &b.clone())), Change3d::None);
    }

    /// WG-F4: a tree mix, a feature rule or a structure switch remakes the decoration only (the test bed and the slice show it live); the colours (fog
    /// too), the spawn lists and the title remake nothing.
    #[test]
    fn decoration_edits_remake_the_decoration_and_colour_edits_nothing() {
        use mc_worldgen_config::{DecorationExt, FeatureKind, FeatureRule, TreeKind, TreeWeight};
        let gen = shaped_config();
        let base = Keys::of(1, &gen);
        let mut mix = gen.clone();
        mix.band_biomes[0].decoration = Some(DecorationExt { trees: vec![TreeWeight { tree: TreeKind::Birch, weight: 2 }], features: vec![], ..DecorationExt::default() });
        assert_eq!(Keys::of(1, &mix).change_from(&base), Change3d::Population);
        let mut rule = mix.clone();
        rule.band_biomes[0].decoration.as_mut().unwrap().features.push(FeatureRule::new(FeatureKind::Cactus, 2.0));
        assert_eq!(Keys::of(1, &rule).change_from(&Keys::of(1, &mix)), Change3d::Population);
        let mut village = gen.clone();
        village.band_biomes[0].structures.villages = true;
        assert_eq!(Keys::of(1, &village).change_from(&base), Change3d::Population);
        let mut looks = rule.clone();
        looks.band_biomes[0].colors.fog = Some(0x123456);
        looks.band_biomes[0].colors.sky = 0x654321;
        looks.band_biomes[0].title = "Another".into();
        looks.band_biomes[0].spawns.water.push(mc_worldgen_config::SpawnEntry::new("Squid", 5, 1, 2));
        assert_eq!(Keys::of(1, &looks).change_from(&Keys::of(1, &rule)), Change3d::None);
    }

    // ---------------------------------------------------------------- ST-REGEN

    /// Every message of a run: the stage-1 chunks (Raw / Far) and the final Full chunks.
    #[allow(clippy::type_complexity)]
    fn run_split(g: &mut Gen3d, r: &Request) -> (HashMap<(i32, i32), Arc<ChunkBlocks>>, HashMap<(i32, i32), Arc<ChunkBlocks>>, Vec<(i32, i32)>) {
        g.update(r);
        let (mut raw, mut full, mut order) = (HashMap::new(), HashMap::new(), Vec::new());
        let t = Instant::now();
        while g.running {
            assert!(t.elapsed() < Duration::from_secs(120), "the preview job did not finish");
            for m in g.poll() {
                if let Msg3::Chunk { data, .. } = m {
                    if data.kind == Kind::Full {
                        full.insert((data.cx, data.cz), data);
                    } else {
                        order.push((data.cx, data.cz));
                        raw.insert((data.cx, data.cz), data);
                    }
                }
            }
            assert!(g.failure.is_none(), "{:?}", g.failure);
            std::thread::sleep(Duration::from_millis(2));
        }
        (raw, full, order)
    }

    fn count(chunks: &HashMap<(i32, i32), Arc<ChunkBlocks>>, ids: &[u8]) -> usize {
        chunks.values().map(|c| c.ids.iter().filter(|b| ids.contains(b)).count()).sum()
    }

    /// The preview detail flags: a pass that is off is missing from the preview, the others are the generator's.
    #[test]
    fn preview_detail_flags_skip_their_passes() {
        let seed = 777;
        let gen = GenConfig::default();
        let at = |d: Detail| Request { detail: d, ..req(seed, &gen, 0, 0, 4) };
        let without = |bits: u8| Detail(Detail::FULL.0 & !bits);
        let mut g = Gen3d::new(3);
        let (_, full, _) = run_split(&mut g, &at(Detail::FULL));
        let ores = [16u8, 15, 14, 21, 56, 73, 129];
        let plants = [17u8, 18, 31, 37, 38, 81, 86];
        assert!(count(&full, &ores) > 0 && count(&full, &plants) > 0, "the control has ores and plants");
        // ores off: no veins; trees & foliage off: no logs, leaves, grass, flowers
        let (_, no_ores, _) = run_split(&mut Gen3d::new(3), &at(without(Detail::ORES)));
        assert_eq!(count(&no_ores, &ores), 0, "no ore vein");
        assert!(count(&no_ores, &plants) > 0, "the plants stay");
        let (_, no_trees, _) = run_split(&mut Gen3d::new(3), &at(without(Detail::TREES)));
        assert_eq!(count(&no_trees, &plants), 0, "no plant");
        assert!(count(&no_trees, &ores) > 0, "the ores stay");
        // and what is left is the server's population of the switched-off config
        let d = without(Detail::ORES | Detail::TREES | Detail::STRUCTURES);
        let (_, mixed, _) = run_split(&mut Gen3d::new(3), &at(d));
        let world = server_chunks(seed, &apply_detail(&gen, d), &req(seed, &gen, 0, 0, 4));
        assert_matches_server("detail", &mixed, &world);
        // surface off: the filled terrain only (no grass, no bedrock), caves still cut
        let (raw, _, _) = run_split(&mut Gen3d::new(3), &at(without(Detail::SURFACE)));
        assert_eq!(count(&raw, &[2, 7]), 0, "no top layer and no bedrock");
        // caves off: the chunk before the carvers, exactly
        let (raw, _, _) = run_split(&mut Gen3d::new(3), &at(without(Detail::CAVES)));
        let mut reference = OverworldGenerator::with_config(seed, Arc::new(gen.clone()));
        for ((cx, cz), c) in raw.iter().filter(|(_, c)| c.kind == Kind::Raw) {
            assert!(c.ids == far_chunk(&mut reference, *cx, *cz).blocks, "chunk {cx},{cz} is not the terrain + surface stage");
        }
        // terrain shape off (and caves off): a flat plate, one grass block and one bedrock block per column
        let (raw, _, _) = run_split(&mut Gen3d::new(3), &at(without(Detail::TERRAIN | Detail::CAVES)));
        let raws: Vec<_> = raw.values().filter(|c| c.kind == Kind::Raw).collect();
        assert!(!raws.is_empty());
        for c in raws {
            assert_eq!((c.ids.iter().filter(|&&b| b == 2).count(), c.ids.iter().filter(|&&b| b == 7).count()), (256, 256), "chunk {},{}", c.cx, c.cz);
        }
    }

    /// A terrain-only preview has nothing to decorate: its job ends after stage 1 and every chunk ends Full, equal to the raw chunk.
    #[test]
    fn a_preview_without_decoration_ends_with_the_raw_chunks() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(3);
        let r = Request { detail: Detail::TERRAIN_CAVES, ..req(4, &gen, 0, 0, 4) };
        let (raw, full, _) = run_split(&mut g, &r);
        assert_eq!(full.len(), 16);
        assert!(g.full_ms.is_some() && !g.running);
        for (k, c) in &raw {
            if c.kind == Kind::Raw {
                assert!(c.ids == full[k].ids, "chunk {k:?}");
            }
        }
        // switching a decorating pass back on decorates again (the same raw generation: the Full chunks replace the raw-equal ones)
        let (_, full2, _) = run_split(&mut g, &req(4, &gen, 0, 0, 4));
        assert_eq!(full2.len(), 16);
        assert!(full2.values().any(|c| c.ids != full[&(c.cx, c.cz)].ids), "trees and ores appear");
    }

    /// With all passes on the preview is the real generator's: the same chunks as the plain server path (the existing exactness tests run with
    /// `Detail::FULL`, which is what the Studio starts with), and a request with passes off never changes the document's own config.
    #[test]
    fn full_detail_hands_the_document_config_over_untouched() {
        let gen = GenConfig::default();
        let off = apply_detail(&gen, Detail::FULL);
        assert_eq!(serde_json::to_string(&off).unwrap(), serde_json::to_string(&gen).unwrap());
        let d = Detail(Detail::FULL.0 & !Detail::STRUCTURES);
        let g = apply_detail(&gen, d);
        assert!(!g.structures.village && !g.structures.mineshaft && !g.structures.stronghold && !g.structures.temple);
        assert!(gen.structures.village, "the document is not edited");
        // each pass keys the stage it belongs to
        let keys = |d: Detail| {
            let mut k = Keys::of(1, &apply_detail(&gen, d));
            k.base.push_str(&format!("|d{}", d.0 & (Detail::TERRAIN | Detail::SURFACE)));
            k.carve.push_str(&format!("|d{}", d.0 & Detail::CAVES));
            k
        };
        let full = keys(Detail::FULL);
        assert_eq!(keys(Detail(Detail::FULL.0 & !Detail::SURFACE)).change_from(&full), Change3d::Everything);
        assert_eq!(keys(Detail(Detail::FULL.0 & !Detail::CAVES)).change_from(&full), Change3d::Carvers);
        assert_eq!(keys(Detail(Detail::FULL.0 & !Detail::TREES)).change_from(&full), Change3d::Population);
        assert_eq!(keys(Detail(Detail::FULL.0 & !Detail::ORES)).change_from(&full), Change3d::Population);
    }

    /// A surface biome (id 40) only inside a forced disc at chunk (3, 3): an edit of its height has a small footprint.
    fn disc_config() -> GenConfig {
        let mut c = shaped_config();
        c.layers.placements.clear();
        c.structures.village = false;
        c.structures.temple = false;
        c.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 40, cx: 56, cz: 56, radius: 20 });
        c
    }

    /// ST-REGEN: an edit of one biome's terrain remakes only the chunks round that biome, and the preview afterwards is exactly the one made from scratch.
    #[test]
    fn a_biome_edit_remakes_only_the_chunks_round_it_and_matches_a_fresh_preview() {
        let seed = 9001;
        let base = disc_config();
        let mut edited = base.clone();
        edited.band_biomes[0].base_height = Some(1.4);
        edited.band_biomes[0].shaping.as_mut().unwrap().terraces = None;
        let r = |g: &GenConfig| req(seed, g, 0, 0, 10);
        let mut inc = Gen3d::new(4);
        run_split(&mut inc, &r(&base));
        assert_eq!(inc.dirty_count(), None, "the first run is not an edit");
        let (raw_sent, full_inc, order) = run_split(&mut inc, &r(&edited));
        let dirty = inc.dirty_count().expect("a biome edit is limited");
        assert!(dirty > 0 && dirty < 60, "the disc and its neighbours, not the area: {dirty}");
        assert_eq!(order.len(), raw_sent.len());
        assert!(order.len() <= dirty, "stage 1 sent {} chunks for {dirty} dirty ones", order.len());
        assert!(raw_sent.contains_key(&(3, 3)) && !raw_sent.contains_key(&(9, 9)), "the disc is remade, the far corner is not");
        // from scratch
        let (raw_fresh, full_fresh, _) = run_split(&mut Gen3d::new(4), &r(&edited));
        for (k, c) in &raw_sent {
            assert!(c.ids == raw_fresh[k].ids, "raw chunk {k:?} differs from a fresh preview");
        }
        assert_eq!(full_inc.len(), 100);
        for (k, c) in &full_fresh {
            assert!(c.ids == full_inc[k].ids && c.meta == full_inc[k].meta, "decorated chunk {k:?} differs from a fresh preview");
        }
        // the edit changed the disc and left a far chunk alone
        let (_, full_old, _) = run_split(&mut Gen3d::new(4), &r(&base));
        assert!(full_old[&(3, 3)].ids != full_fresh[&(3, 3)].ids);
        assert!(full_old[&(9, 9)].ids == full_fresh[&(9, 9)].ids);
    }

    /// The same edit under `set_legacy` remakes the whole area (the "before" of the bench), and edits that can reach anywhere are never limited.
    #[test]
    fn edits_that_reach_anywhere_and_the_legacy_mode_remake_everything() {
        let seed = 9002;
        let base = disc_config();
        let mut edited = base.clone();
        edited.band_biomes[0].base_height = Some(1.4);
        let r = |g: &GenConfig| req(seed, g, 0, 0, 6);
        let mut old = Gen3d::new(3);
        old.set_legacy(true);
        run_split(&mut old, &r(&base));
        let (raw, _, _) = run_split(&mut old, &r(&edited));
        assert_eq!(old.dirty_count(), None);
        assert_eq!(raw.len(), 36, "the legacy mode sends the whole area again");
        // a change of the biome's kind, of the terrain section or of the layers is not an edit of one biome's definition
        let mut g = Gen3d::new(3);
        run_split(&mut g, &r(&base));
        let mut kind = edited.clone();
        kind.band_biomes[0].kind = mc_worldgen_config::BiomeKind::Forest;
        g.update(&r(&kind));
        assert_eq!(g.dirty_count(), None, "a kind change moves the distance fields");
        let mut scale = base.clone();
        scale.terrain.horizontal_scale *= 1.1;
        g.update(&r(&scale));
        assert_eq!(g.dirty_count(), None);
        // a wider blend radius of any biome widens the footprint
        let mut wide = base.clone();
        wide.band_biomes[0].shaping.as_mut().unwrap().blend_radius = Some(48);
        let mut w2 = wide.clone();
        w2.band_biomes[0].base_height = Some(1.4);
        let (ka, kb) = (Keys::of(seed, &wide), Keys::of(seed, &w2));
        let cached: HashMap<(i32, i32), Arc<RawChunk>> = (0..10).flat_map(|z| (0..10).map(move |x| ((x, z), ()))).map(|(c, _)| (c, Arc::new(far_chunk_for_test(seed, &wide, c)))).collect();
        let narrow = dirty_chunks(&base, &edited, &Keys::of(seed, &base), &Keys::of(seed, &edited), &cached, seed).unwrap();
        let widened = dirty_chunks(&wide, &w2, &ka, &kb, &cached, seed).unwrap();
        assert!(widened.len() > narrow.len(), "{} vs {}", widened.len(), narrow.len());
    }

    fn far_chunk_for_test(seed: i64, gen: &GenConfig, c: (i32, i32)) -> RawChunk {
        let mut g = OverworldGenerator::with_config(seed, Arc::new(gen.clone()));
        far_chunk(&mut g, c.0, c.1)
    }

    /// The scheduler makes the chunks nearest the camera first (one worker: the order is the sort).
    #[test]
    fn the_chunks_nearest_the_focus_come_first() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(1);
        let r = Request { focus: Some((5.0, 0.0)), ..req(3, &gen, 0, 0, 6) };
        let (_, _, order) = run_split(&mut g, &r);
        assert_eq!(order.first(), Some(&(5, 0)));
        let d = |c: &(i32, i32)| ((c.0 as f64 - 5.0).powi(2) + (c.1 as f64).powi(2)).sqrt();
        assert!(order.windows(2).all(|w| d(&w[0]) <= d(&w[1]) + 1e-9), "nearest first: {order:?}");
    }

    /// A new edit while a job runs drops the old job's work: it takes fewer chunks than its whole area.
    #[test]
    fn a_new_edit_cancels_the_stale_job() {
        let gen = GenConfig::default();
        let mut g = Gen3d::new(1);
        let mut other = gen.clone();
        other.terrain.sea_level = 70;
        // (the first job has 144 + 52 chunks to make; the second, 16 + 20)
        g.update(&req(1, &gen, 0, 0, 12));
        g.update(&req(1, &other, 0, 0, 4));
        let t = Instant::now();
        while g.running && t.elapsed() < Duration::from_secs(120) {
            g.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(g.taken() >= 36, "the new job ran its whole area: {}", g.taken());
        assert!(g.taken() < 100, "the stale job stopped early: {}", g.taken());
    }
}
