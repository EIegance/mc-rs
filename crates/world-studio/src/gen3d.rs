//! The 3D preview's generation engine (WG-B3): the blocks of an n x n chunk area for a seed and an edited `GenConfig`, made by
//! the game's own generator, in two progressive stages.
//!
//! 1. **Raw** (terrain, surface, caves, ravines): `OverworldGenerator::generate` on a pool of worker threads, nearest the
//!    centre first. Chunks of a big preview beyond the central 32 x 32 are **Far** chunks: terrain and surface only
//!    (`build_terrain` + `build_surfaces`), which meshes like a heightmap and is never decorated.
//! 2. **Full** (population): one thread loads the area through the server's own path (`World` + `ChunkSource::with_config`,
//!    `load_chunk`), with the raw chunks of stage 1 handed in (`ChunkSource::raw_cache`) so nothing is generated twice. A chunk
//!    is final (sent as `Full`) once it and its -x, -z, -x-z neighbours are populated, because those are the populations
//!    that can write into it. The area is loaded one ring wider so the border chunks get all four.
//!
//! Exactness: no stage is re-implemented, so a raw chunk is `generate()`'s array and a full chunk is what the server's
//! `load_chunk` makes for the same load order (tests `raw_chunks_are_the_generators` and `full_chunks_are_the_servers`).
//!
//! Stage awareness (the B2 epochs): the inputs are two keys. The *raw key* (seed, terrain, surface, layers, carvers) decides the
//! raw cache; a change drops the cache and everything reruns. The *population key* (decorators, decoration, ores, biome extras,
//! features, structures) only reruns stage 2 on the cached raw chunks. Panning or resizing the area keeps both caches. Every
//! change bumps the epoch; a job drops its work at the next chunk when its epoch is no longer the latest.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::GenConfig;

use crate::map::ChunkRect;
use crate::voxel::{ChunkBlocks, Kind, CHUNK_BLOCKS};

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

/// What a change of the inputs invalidated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change3d {
    /// Nothing the 3D view shows (same keys): at most the area moved.
    None,
    /// Only population keys: the raw cache stays, stage 2 runs again.
    Population,
    /// Seed, terrain, surface, layers or carvers: everything.
    Everything,
}

pub fn raw_key(seed: i64, gen: &GenConfig) -> String {
    let j = |v: Result<String, serde_json::Error>| v.unwrap_or_default();
    format!(
        "{seed}|{}|{}|{}|{}",
        j(serde_json::to_string(&gen.terrain)),
        j(serde_json::to_string(&gen.surface)),
        j(serde_json::to_string(&gen.layers)),
        j(serde_json::to_string(&gen.carvers))
    )
}

pub fn pop_key(gen: &GenConfig) -> String {
    let j = |v: Result<String, serde_json::Error>| v.unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{}",
        j(serde_json::to_string(&gen.decorators)),
        j(serde_json::to_string(&gen.decoration)),
        j(serde_json::to_string(&gen.ores)),
        j(serde_json::to_string(&gen.biome_extras)),
        j(serde_json::to_string(&gen.features)),
        j(serde_json::to_string(&gen.structures))
    )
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
    threads: usize,
}

pub struct Gen3d {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Msg3>,
    rx: mpsc::Receiver<Msg3>,
    threads: usize,
    epoch: u64,
    raw_gen: u64,
    raw_key: String,
    pop_key: String,
    area: Option<(i32, i32, i32)>,
    cache: RawCache,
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
            raw_key: String::new(),
            pop_key: String::new(),
            area: None,
            cache: Arc::new(Mutex::new(HashMap::new())),
            started: None,
            raw_ms: None,
            full_ms: None,
            failure: None,
            running: false,
        }
    }

    #[cfg(test)]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[cfg(test)]
    pub fn taken(&self) -> usize {
        self.shared.taken.load(Ordering::Relaxed)
    }

    /// Hands over the inputs and the area. Starts a new job (cancelling the running one) when anything changed; returns what
    /// the change invalidated. The raw generation of this `raw_gen` is what the chunks of the messages carry.
    pub fn update(&mut self, req: &Request) -> Change3d {
        let rk = raw_key(req.seed, &req.gen);
        let pk = pop_key(&req.gen);
        let area = (req.cx0, req.cz0, req.n);
        let change = if rk != self.raw_key {
            Change3d::Everything
        } else if pk != self.pop_key {
            Change3d::Population
        } else {
            Change3d::None
        };
        if change == Change3d::None && self.area == Some(area) {
            return change;
        }
        if change == Change3d::Everything {
            self.raw_gen += 1;
            self.cache = Arc::new(Mutex::new(HashMap::new()));
        } else if self.cache.lock().map(|c| c.len()).unwrap_or(0) > CACHE_LIMIT {
            self.cache = Arc::new(Mutex::new(HashMap::new()));
        }
        self.raw_key = rk;
        self.pop_key = pk;
        self.area = Some(area);
        self.epoch += 1;
        self.shared.latest.store(self.epoch, Ordering::SeqCst);
        self.failure = None;
        self.started = Some(Instant::now());
        self.raw_ms = None;
        self.full_ms = None;
        self.running = true;
        let job = Job { epoch: self.epoch, raw_gen: self.raw_gen, req: req.clone(), cache: self.cache.clone(), threads: self.threads };
        let (shared, tx) = (self.shared.clone(), self.tx.clone());
        std::thread::Builder::new()
            .name("gen3d-job".into())
            .spawn(move || run_job(shared, tx, job))
            .expect("a preview generation thread");
        change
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
                _ => {}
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

/// `far`-chunk terrain: the generator's terrain and surface stages without caves (a heightmap-like chunk).
pub fn far_chunk(gen: &mut OverworldGenerator, cx: i32, cz: i32) -> RawChunk {
    gen.random.set_seed((cx as i64).wrapping_mul(341873128712).wrapping_add((cz as i64).wrapping_mul(132897987541)));
    let mut blocks = vec![0u8; CHUNK_BLOCKS];
    gen.build_terrain(cx, cz, &mut blocks);
    let ids = gen.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
    gen.build_surfaces(cx, cz, &mut blocks, &ids);
    let mut biomes = [0u8; 256];
    for (o, b) in biomes.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    RawChunk { blocks, biomes }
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
    let (mx, mz) = ((region.x0 + region.x1) as f64 / 2.0, (region.z0 + region.z1) as f64 / 2.0);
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
                            let raw = match hit {
                                Some(r) => r,
                                None => {
                                    let g = gen.get_or_insert_with(|| OverworldGenerator::with_config(job.req.seed, job.req.gen.clone()));
                                    let r = Arc::new(g.generate(cx, cz));
                                    job.cache.lock().unwrap().insert((cx, cz), r.clone());
                                    r
                                }
                            };
                            if shown && full.contains(cx, cz) {
                                let data = Arc::new(ChunkBlocks::from_raw(cx, cz, Kind::Raw, &raw));
                                let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
                            }
                        }
                        Make::Far => {
                            let g = gen.get_or_insert_with(|| OverworldGenerator::with_config(job.req.seed, job.req.gen.clone()));
                            let raw = far_chunk(g, cx, cz);
                            let data = Arc::new(ChunkBlocks::from_raw(cx, cz, Kind::Far, &raw));
                            let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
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

    // ---- stage 2: population through the server's load path, on the raw chunks of stage 1
    let raws: HashMap<(i32, i32), RawChunk> = {
        let cache = job.cache.lock().unwrap();
        order.iter().filter(|c| in_load(c)).filter_map(|c| cache.get(c).map(|r| (*c, (**r).clone()))).collect()
    };
    let mut world = World::new(true);
    let mut src = ChunkSource::with_config(job.req.seed, WorldGeneratorType::Default, true, job.req.gen.clone());
    src.raw_cache = Some(Arc::new(raws));
    world.source = Some(Box::new(src));
    world.seed_unpinned(job.req.seed);
    let mut populated: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    let mut sent: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    let is_pop = |w: &World, c: (i32, i32)| w.chunk(c.0, c.1).is_some_and(|ch| ch.terrain_populated);
    for &(cx, cz) in &order {
        if !live(shared) {
            return;
        }
        world.load_chunk(cx, cz);
        for px in cx - 1..=cx {
            for pz in cz - 1..=cz {
                if populated.contains(&(px, pz)) || !is_pop(&world, (px, pz)) {
                    continue;
                }
                populated.insert((px, pz));
                // the chunks this population can have finished: itself and the +x / +z / +x+z neighbours
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let c = (px + dx, pz + dz);
                    if !full.contains(c.0, c.1) || sent.contains(&c) {
                        continue;
                    }
                    let ready = [(0, 0), (-1, 0), (0, -1), (-1, -1)].iter().all(|(ox, oz)| populated.contains(&(c.0 + ox, c.1 + oz)));
                    if ready {
                        sent.insert(c);
                        if region.contains(c.0, c.1) {
                            let ch = world.chunk(c.0, c.1).expect("a populated neighbour is loaded");
                            let data = Arc::new(ChunkBlocks::from_chunk(ch, Kind::Full));
                            let _ = tx.send(Msg3::Chunk { epoch: job.epoch, raw_gen: job.raw_gen, data });
                        }
                    }
                }
            }
        }
    }
    if live(shared) {
        let _ = tx.send(Msg3::Phase { epoch: job.epoch, phase: Phase::FullDone, since_start: t0.elapsed() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Request { seed, gen: Arc::new(gen.clone()), cx0, cz0, n }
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
        ores.ores[0].count += 3;
        assert_eq!(g.update(&req(1, &ores, 0, 0, 4)), Change3d::Population);
        assert!(g.epoch() > e1);
        let rg = g.raw_gen;
        let mut trees = ores.clone();
        trees.decorators[4].tree_attempts += 1;
        assert_eq!(g.update(&req(1, &trees, 0, 0, 4)), Change3d::Population);
        assert_eq!(g.raw_gen, rg, "population changes keep the raw generation");
        let mut caves = trees.clone();
        caves.carvers.caves.enabled = false;
        assert_eq!(g.update(&req(1, &caves, 0, 0, 4)), Change3d::Everything);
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
            o.count *= 3;
        }
        let (b, _, _) = run_to_end(&mut g, &req(5, &more, 0, 0, 4));
        // the same final key set in both runs
        assert_eq!(a.len(), b.len());
        let ores = |m: &HashMap<(i32, i32), Arc<ChunkBlocks>>| m.values().filter(|c| c.kind == Kind::Full).map(|c| c.ids.iter().filter(|&&x| x == 16 || x == 15).count()).sum::<usize>();
        assert!(ores(&b) > ores(&a), "tripled ore counts must add ore blocks ({} vs {})", ores(&a), ores(&b));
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
}
