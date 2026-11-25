//! The 2D seed map engine (world generation project, WG-B2): biome and terrain-height samples of a seed under an edited
//! `GenConfig`, made by the game's own generator on a worker pool.
//!
//! Exactness: the samples come from `OverworldGenerator::with_config(seed, config)`, the constructor the server uses, through
//! its public stages (`BiomeSource::get_biomes` for the biome ids, `build_terrain` for the density-grid terrain). Nothing is
//! re-implemented here, so a sample is the server's value by construction (`samples_equal_the_server_generator`).
//!
//! Epochs: every change of the generation inputs bumps an epoch. Workers drop jobs of an older epoch at the next chunk and
//! results carry the epoch of their job, so a stale result never reaches the cache. Stage awareness: a change of `layers`
//! (or of the seed) invalidates everything; a change of `terrain` keeps the biome ids and re-runs the heights only; any other
//! key (ores, decoration, structures, ...) does not touch the map at all. Carvers can open a column's top (rarely): the map
//! shows the terrain before caves.
//!
//! Progressive: biome ids (cheap, ~0.07 ms/chunk) are requested before heights (~0.4 ms/chunk), both ordered by distance from
//! the view centre, so the colours of a view appear first and the shading fills in from the middle.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use mc_core::biome::{block, Biome};
use mc_core::biome_source::BiomeSource;
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::GenConfig;

/// `Biome.baseColor` of the 23 biomes (the colours of the original's biome map), 0xRRGGBB.
const BASE_COLORS: [u32; 23] = [
    112, 9286496, 16421912, 6316128, 353825, 747097, 522674, 255, 16711680, 8421631, 9474208, 10526975, 16777215, 10526880,
    16711935, 10486015, 16440917, 13786898, 2250012, 1456435, 7501978, 5470985, 2900485,
];

pub fn biome_color(id: u8) -> [u8; 3] {
    let c = BASE_COLORS.get(id as usize).copied().unwrap_or(0x808080);
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

pub fn biome_name(id: u8) -> &'static str {
    Biome::by_id(id as i32).map(|b| b.name).unwrap_or("?")
}

/// A custom surface biome (WG-F1) as the map shows it: its id, its map colour (its grass colour, as the band biomes of WG-E3) and its title.
#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    pub id: u8,
    pub color: [u8; 3],
    pub title: String,
}

/// The custom biomes of a config as the map draws them.
pub fn palette_of(gen: &GenConfig) -> Vec<Custom> {
    gen.band_biomes
        .iter()
        .filter(|b| (0..=254).contains(&b.id))
        .map(|b| Custom { id: b.id as u8, color: [(b.colors.grass >> 16) as u8, (b.colors.grass >> 8) as u8, b.colors.grass as u8], title: b.title.clone() })
        .collect()
}

/// [`biome_color`] with the custom biomes of `pal`.
pub fn palette_color(pal: &[Custom], id: u8) -> [u8; 3] {
    pal.iter().find(|c| c.id == id).map_or_else(|| biome_color(id), |c| c.color)
}

/// [`biome_name`] with the custom biomes of `pal`.
pub fn palette_name(pal: &[Custom], id: u8) -> String {
    pal.iter().find(|c| c.id == id).map_or_else(|| biome_name(id).to_string(), |c| c.title.clone())
}

/// What the terrain stage reads of the custom biomes: their heights, shaping and surface rules (the key of the map's height pass).
fn shape_key(gen: &GenConfig) -> String {
    gen.band_biomes.iter().map(|b| format!("{}:{:?}:{:?}:{:?}:{:?}:{:?}:{};{:?}:{:?};", b.id, b.base_height, b.height_variation, b.shaping, b.surface_rules, b.strata, b.graph.as_ref().map(|g| g.key()).unwrap_or_default(), b.layers, b.stamps)).collect()
}


/// The generator inputs of one map: a seed and the config.
pub struct Spec {
    pub id: u64,
    pub seed: i64,
    pub gen: Arc<GenConfig>,
}

/// Per column (index `x | z << 4`): the highest stone block and the highest non-air block (the water surface over an
/// ocean) of the terrain stage.
pub struct Columns {
    pub ground: [u16; 256],
    pub surface: [u16; 256],
}

pub fn new_generator(spec: &Spec) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(spec.seed, spec.gen.clone());
    // (WG-TALL-320: a tall config's terrain stage is as tall as the config makes it, like the 3D preview's; a vanilla one stays 128 high)
    g.set_top(crate::gen3d::preview_top(&spec.gen));
    g
}

/// Biome ids of chunk (cx, cz), index `x | z << 4` (what `OverworldGenerator::generate` stores).
pub fn sample_biomes(gen: &mut OverworldGenerator, cx: i32, cz: i32) -> [u8; 256] {
    let ids = gen.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
    let mut out = [0u8; 256];
    for (o, b) in out.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    out
}

/// Terrain heights of chunk (cx, cz): `build_terrain` into `scratch` (32768 bytes, more for a tall config), then the top of every column.
pub fn sample_heights(gen: &mut OverworldGenerator, cx: i32, cz: i32, scratch: &mut Vec<u8>) -> Columns {
    scratch.clear();
    scratch.resize(256 * gen.column_height(), 0);
    gen.build_terrain(cx, cz, scratch);
    columns_of(scratch)
}

/// The column tops of a block array laid out `(x * 16 + z) * H + y` (`H` = its length / 256: 128 for a vanilla terrain stage).
pub fn columns_of(blocks: &[u8]) -> Columns {
    let mut cols = Columns { ground: [0; 256], surface: [0; 256] };
    let h = blocks.len() / 256;
    for x in 0..16usize {
        for z in 0..16usize {
            let col = &blocks[(x * 16 + z) * h..][..h];
            let i = x | z << 4;
            let mut y = h - 1;
            while y > 0 && col[y] == block::AIR {
                y -= 1;
            }
            cols.surface[i] = y as u16;
            while y > 0 && col[y] != block::STONE {
                y -= 1;
            }
            cols.ground[i] = y as u16;
        }
    }
    cols
}

// ---------------------------------------------------------------- chunk store

#[derive(Default)]
pub struct ChunkData {
    pub biomes: Option<Box<[u8; 256]>>,
    pub heights: Option<Box<Columns>>,
}

/// An inclusive rectangle of chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRect {
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
}

impl ChunkRect {
    pub fn contains(&self, x: i32, z: i32) -> bool {
        x >= self.x0 && x <= self.x1 && z >= self.z0 && z <= self.z1
    }
    pub fn count(&self) -> usize {
        ((self.x1 - self.x0 + 1).max(0) as usize) * ((self.z1 - self.z0 + 1).max(0) as usize)
    }
    fn centre(&self) -> (f64, f64) {
        ((self.x0 + self.x1) as f64 / 2.0, (self.z0 + self.z1) as f64 / 2.0)
    }
}

/// What a change of the inputs invalidated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Nothing the map shows.
    None,
    /// Only the terrain numbers: the biome ids stay, the heights are made again.
    Heights,
    /// Seed or biome layers: everything.
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Biomes,
    Heights,
}

struct Job {
    epoch: u64,
    kind: Kind,
    spec: Arc<Spec>,
    chunks: Vec<(i32, i32)>,
    next: AtomicUsize,
}

enum Msg {
    Biomes { epoch: u64, cx: i32, cz: i32, data: Box<[u8; 256]> },
    Heights { epoch: u64, cx: i32, cz: i32, cols: Box<Columns> },
    /// Chunk left out because it is no longer in view (so it can be asked for again).
    Skipped { epoch: u64, kind: Kind, cx: i32, cz: i32 },
    Failed { epoch: u64, text: String },
}

struct Shared {
    latest: AtomicU64,
    /// The chunk rectangle in view (x0, z0, x1, z1): chunks outside are skipped.
    view: [AtomicI32; 4],
    queue: Mutex<VecDeque<Arc<Job>>>,
    cv: Condvar,
    quit: AtomicBool,
    /// Chunks the workers took (done or skipped), for the cancel test and the statistics.
    taken: AtomicUsize,
}

impl Shared {
    fn in_view(&self, cx: i32, cz: i32) -> bool {
        let v = |i: usize| self.view[i].load(Ordering::Relaxed);
        cx >= v(0) && cz >= v(1) && cx <= v(2) && cz <= v(3)
    }
}

fn worker(shared: Arc<Shared>, tx: mpsc::Sender<Msg>) {
    let mut gen: Option<(u64, OverworldGenerator)> = None;
    let mut scratch: Vec<u8> = Vec::new();
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap();
            loop {
                if shared.quit.load(Ordering::Relaxed) {
                    return;
                }
                let latest = shared.latest.load(Ordering::Relaxed);
                while let Some(j) = q.front() {
                    if j.epoch != latest || j.next.load(Ordering::Relaxed) >= j.chunks.len() {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                if let Some(j) = q.front() {
                    break j.clone();
                }
                q = shared.cv.wait(q).unwrap();
            }
        };
        loop {
            let i = job.next.fetch_add(1, Ordering::Relaxed);
            if i >= job.chunks.len() || job.epoch != shared.latest.load(Ordering::Relaxed) {
                break;
            }
            shared.taken.fetch_add(1, Ordering::Relaxed);
            let (cx, cz) = job.chunks[i];
            if !shared.in_view(cx, cz) {
                let _ = tx.send(Msg::Skipped { epoch: job.epoch, kind: job.kind, cx, cz });
                continue;
            }
            let g = match &mut gen {
                Some((id, g)) if *id == job.spec.id => g,
                slot => {
                    *slot = Some((job.spec.id, new_generator(&job.spec)));
                    &mut slot.as_mut().unwrap().1
                }
            };
            let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match job.kind {
                Kind::Biomes => Msg::Biomes { epoch: job.epoch, cx, cz, data: Box::new(sample_biomes(g, cx, cz)) },
                Kind::Heights => Msg::Heights { epoch: job.epoch, cx, cz, cols: Box::new(sample_heights(g, cx, cz, &mut scratch)) },
            }));
            match work {
                Ok(m) => {
                    let _ = tx.send(m);
                }
                Err(e) => {
                    let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    gen = None;
                    let _ = tx.send(Msg::Failed { epoch: job.epoch, text });
                }
            }
        }
    }
}

/// Timings of the current epoch, for the status line and the budget check.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timing {
    pub started: Option<Instant>,
    pub biomes_done: Option<Duration>,
    pub heights_done: Option<Duration>,
}

pub struct MapEngine {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<Msg>,
    threads: Vec<std::thread::JoinHandle<()>>,
    spec: Option<Arc<Spec>>,
    seed: i64,
    layers_key: String,
    terrain_key: String,
    /// The custom biomes' colours and titles (WG-F1): changing one only redraws.
    palette: Vec<Custom>,
    epoch: u64,
    next_spec_id: u64,
    chunks: HashMap<(i32, i32), ChunkData>,
    b_req: HashSet<(i32, i32)>,
    h_req: HashSet<(i32, i32)>,
    b_out: usize,
    h_out: usize,
    /// The view (and epoch) `want` last asked everything of: asking again for the same one finds nothing missing, so it is skipped
    /// (the walk over every chunk of the view and two set lookups per chunk, on every frame, was most of an idle frame).
    want_done: Option<(ChunkRect, u64)>,
    /// Bumped whenever the cache changed (the picture must be made again).
    pub revision: u64,
    pub timing: Timing,
    pub failure: Option<String>,
}

impl MapEngine {
    /// A pool of `threads` workers (at least 1).
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared {
            latest: AtomicU64::new(0),
            view: [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(-1), AtomicI32::new(-1)],
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            quit: AtomicBool::new(false),
            taken: AtomicUsize::new(0),
        });
        let (tx, rx) = mpsc::channel();
        let threads = (0..threads.max(1))
            .map(|n| {
                let (s, t) = (shared.clone(), tx.clone());
                std::thread::Builder::new().name(format!("map-worker-{n}")).spawn(move || worker(s, t)).expect("a map worker thread")
            })
            .collect();
        Self {
            shared,
            rx,
            threads,
            spec: None,
            seed: 0,
            layers_key: String::new(),
            terrain_key: String::new(),
            palette: Vec::new(),
            epoch: 0,
            next_spec_id: 1,
            chunks: HashMap::new(),
            b_req: HashSet::new(),
            h_req: HashSet::new(),
            b_out: 0,
            h_out: 0,
            want_done: None,
            revision: 0,
            timing: Timing::default(),
            failure: None,
        }
    }

    /// The default pool size: all cores but one (the window thread), at most 8.
    pub fn default_threads() -> usize {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).saturating_sub(1).clamp(1, 8)
    }

    #[cfg(test)]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Gives the engine the seed and config. Bumps the epoch (cancelling the stale work) only when something the map shows
    /// changed; see the module docs for what that is.
    pub fn set_inputs(&mut self, seed: i64, gen: &GenConfig) -> Change {
        let palette = palette_of(gen);
        if palette != self.palette {
            self.palette = palette;
            self.revision += 1;
        }
        let layers_key = serde_json::to_string(&gen.layers).unwrap_or_default();
        let terrain_key = serde_json::to_string(&gen.terrain).unwrap_or_default() + &shape_key(gen) + &serde_json::to_string(&gen.formations).unwrap_or_default();
        let change = if self.spec.is_none() || seed != self.seed || layers_key != self.layers_key {
            Change::All
        } else if terrain_key != self.terrain_key {
            Change::Heights
        } else {
            Change::None
        };
        if change == Change::None {
            return change;
        }
        self.epoch += 1;
        self.shared.latest.store(self.epoch, Ordering::SeqCst);
        self.seed = seed;
        self.layers_key = layers_key;
        self.terrain_key = terrain_key;
        self.spec = Some(Arc::new(Spec { id: self.next_spec_id, seed, gen: Arc::new(gen.clone()) }));
        self.next_spec_id += 1;
        self.failure = None;
        self.h_req.clear();
        self.h_out = 0;
        self.b_out = 0;
        match change {
            Change::All => {
                self.chunks.clear();
                self.b_req.clear();
            }
            _ => {
                for d in self.chunks.values_mut() {
                    d.heights = None;
                }
                self.chunks.retain(|_, d| d.biomes.is_some());
                self.b_req = self.chunks.keys().copied().collect();
            }
        }
        self.timing = Timing::default();
        self.revision += 1;
        change
    }

    /// The map colour of a biome id of the config last given (custom biomes included).
    pub fn color(&self, id: u8) -> [u8; 3] {
        palette_color(&self.palette, id)
    }

    /// The name of a biome id of the config last given.
    pub fn name(&self, id: u8) -> String {
        palette_name(&self.palette, id)
    }

    pub fn has_spec(&self) -> bool {
        self.spec.is_some()
    }

    /// Asks for everything in `rect` that is not there yet (nearest to the middle first).
    pub fn want(&mut self, rect: ChunkRect) {
        let Some(spec) = self.spec.clone() else { return };
        for (i, v) in [rect.x0, rect.z0, rect.x1, rect.z1].into_iter().enumerate() {
            self.shared.view[i].store(v, Ordering::Relaxed);
        }
        if self.want_done == Some((rect, self.epoch)) {
            return;
        }
        let (mx, mz) = rect.centre();
        let by_distance = |a: &(i32, i32), b: &(i32, i32)| {
            let d = |c: &(i32, i32)| (c.0 as f64 - mx).powi(2) + (c.1 as f64 - mz).powi(2);
            d(a).total_cmp(&d(b))
        };
        let mut missing_b = Vec::new();
        let mut missing_h = Vec::new();
        for cz in rect.z0..=rect.z1 {
            for cx in rect.x0..=rect.x1 {
                if !self.b_req.contains(&(cx, cz)) {
                    missing_b.push((cx, cz));
                }
                if !self.h_req.contains(&(cx, cz)) {
                    missing_h.push((cx, cz));
                }
            }
        }
        self.want_done = Some((rect, self.epoch));
        if missing_b.is_empty() && missing_h.is_empty() {
            return;
        }
        if self.timing.started.is_none() || (self.pending() == 0) {
            self.timing.started = Some(Instant::now());
            self.timing.biomes_done = None;
            self.timing.heights_done = None;
        }
        missing_b.sort_by(by_distance);
        missing_h.sort_by(by_distance);
        let mut q = self.shared.queue.lock().unwrap();
        if !missing_b.is_empty() {
            self.b_req.extend(missing_b.iter().copied());
            self.b_out += missing_b.len();
            // biomes go in front of any heights still waiting
            q.push_front(Arc::new(Job { epoch: self.epoch, kind: Kind::Biomes, spec: spec.clone(), chunks: missing_b, next: AtomicUsize::new(0) }));
        }
        if !missing_h.is_empty() {
            self.h_req.extend(missing_h.iter().copied());
            self.h_out += missing_h.len();
            q.push_back(Arc::new(Job { epoch: self.epoch, kind: Kind::Heights, spec, chunks: missing_h, next: AtomicUsize::new(0) }));
        }
        drop(q);
        self.shared.cv.notify_all();
    }

    /// Chunks asked for and not answered yet.
    pub fn pending(&self) -> usize {
        self.b_out + self.h_out
    }

    #[cfg(test)]
    pub fn biomes_pending(&self) -> usize {
        self.b_out
    }

    #[cfg(test)]
    pub fn heights_pending(&self) -> usize {
        self.h_out
    }

    /// Takes the finished results of the current epoch into the cache; returns how many chunks changed.
    pub fn poll(&mut self) -> usize {
        let mut n = 0;
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Biomes { epoch, cx, cz, data } if epoch == self.epoch => {
                    self.chunks.entry((cx, cz)).or_default().biomes = Some(data);
                    self.b_out = self.b_out.saturating_sub(1);
                    n += 1;
                }
                Msg::Heights { epoch, cx, cz, cols } if epoch == self.epoch => {
                    self.chunks.entry((cx, cz)).or_default().heights = Some(cols);
                    self.h_out = self.h_out.saturating_sub(1);
                    n += 1;
                }
                Msg::Skipped { epoch, kind, cx, cz } if epoch == self.epoch => {
                    self.want_done = None;
                    match kind {
                    Kind::Biomes => {
                        self.b_req.remove(&(cx, cz));
                        self.b_out = self.b_out.saturating_sub(1);
                    }
                    Kind::Heights => {
                        self.h_req.remove(&(cx, cz));
                        self.h_out = self.h_out.saturating_sub(1);
                    }
                    }
                }
                Msg::Failed { epoch, text } if epoch == self.epoch => {
                    self.failure = Some(text);
                }
                _ => {}
            }
        }
        if let Some(t0) = self.timing.started {
            if self.b_out == 0 && self.timing.biomes_done.is_none() && !self.b_req.is_empty() {
                self.timing.biomes_done = Some(t0.elapsed());
            }
            if self.h_out == 0 && self.timing.heights_done.is_none() && !self.h_req.is_empty() {
                self.timing.heights_done = Some(t0.elapsed());
            }
        }
        if n > 0 {
            self.revision += 1;
        }
        n
    }

    pub fn chunk(&self, cx: i32, cz: i32) -> Option<&ChunkData> {
        self.chunks.get(&(cx, cz))
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Drops cached chunks far outside `keep` (the cache is bounded; far chunks are made again when the view returns).
    pub fn evict(&mut self, keep: ChunkRect, limit: usize) {
        if self.chunks.len() <= limit {
            return;
        }
        let wide = ChunkRect { x0: keep.x0 - 32, z0: keep.z0 - 32, x1: keep.x1 + 32, z1: keep.z1 + 32 };
        self.want_done = None;
        self.chunks.retain(|&(x, z), _| wide.contains(x, z));
        self.b_req.retain(|&(x, z)| wide.contains(x, z));
        self.h_req.retain(|&(x, z)| wide.contains(x, z));
        self.revision += 1;
    }

    /// Block-coordinate sample.
    pub fn sample(&self, bx: i32, bz: i32) -> Option<Sample> {
        let d = self.chunks.get(&(bx >> 4, bz >> 4))?;
        let i = ((bx & 15) | (bz & 15) << 4) as usize;
        Some(Sample {
            biome: d.biomes.as_ref().map(|b| b[i]),
            ground: d.heights.as_ref().map(|h| h.ground[i]),
            surface: d.heights.as_ref().map(|h| h.surface[i]),
        })
    }

    /// Per-biome column counts over the loaded chunks of `rect`: (counts by biome id, columns counted).
    pub fn biome_counts(&self, rect: ChunkRect) -> ([u64; 256], u64) {
        let mut counts = [0u64; 256];
        let mut total = 0;
        for cz in rect.z0..=rect.z1 {
            for cx in rect.x0..=rect.x1 {
                if let Some(b) = self.chunks.get(&(cx, cz)).and_then(|d| d.biomes.as_ref()) {
                    for &id in b.iter() {
                        counts[id as usize] += 1;
                    }
                    total += 256;
                }
            }
        }
        (counts, total)
    }

    /// Chunks of `rect` that have their biome ids / heights.
    pub fn loaded(&self, rect: ChunkRect) -> (usize, usize) {
        let (mut b, mut h) = (0, 0);
        for cz in rect.z0..=rect.z1 {
            for cx in rect.x0..=rect.x1 {
                if let Some(d) = self.chunks.get(&(cx, cz)) {
                    b += d.biomes.is_some() as usize;
                    h += d.heights.is_some() as usize;
                }
            }
        }
        (b, h)
    }

    #[cfg(test)]
    /// Chunks the workers took since the engine started.
    pub fn taken(&self) -> usize {
        self.shared.taken.load(Ordering::Relaxed)
    }
}

impl Drop for MapEngine {
    fn drop(&mut self) {
        // quit is set with the queue lock held: a worker is either before its check (sees it) or already waiting (is woken)
        {
            let _q = self.shared.queue.lock().unwrap();
            self.shared.quit.store(true, Ordering::SeqCst);
            self.shared.latest.store(u64::MAX, Ordering::SeqCst);
        }
        self.shared.cv.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub biome: Option<u8>,
    pub ground: Option<u16>,
    pub surface: Option<u16>,
}

// ---------------------------------------------------------------- picture

/// The map's window on the world: block coordinates under the middle of the picture and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub centre_x: f64,
    pub centre_z: f64,
    pub blocks_per_px: f64,
}

impl View {
    /// The chunks a `w` x `h` picture covers.
    pub fn chunk_rect(&self, w: usize, h: usize) -> ChunkRect {
        let half_x = w as f64 * self.blocks_per_px / 2.0;
        let half_z = h as f64 * self.blocks_per_px / 2.0;
        let f = |v: f64| (v.floor() as i64 >> 4) as i32;
        ChunkRect { x0: f(self.centre_x - half_x), z0: f(self.centre_z - half_z), x1: f(self.centre_x + half_x), z1: f(self.centre_z + half_z) }
    }

    /// The block under pixel (px, py) of a `w` x `h` picture.
    pub fn block_at(&self, px: f64, py: f64, w: usize, h: usize) -> (i32, i32) {
        let bx = self.centre_x + (px - w as f64 / 2.0) * self.blocks_per_px;
        let bz = self.centre_z + (py - h as f64 / 2.0) * self.blocks_per_px;
        (bx.floor() as i32, bz.floor() as i32)
    }
}

/// Direct (hash-free) access to the chunks of a rectangle, for the picture's many per-pixel lookups.
struct Lookup<'a> {
    rect: ChunkRect,
    width: usize,
    grid: Vec<Option<&'a ChunkData>>,
}

impl<'a> Lookup<'a> {
    fn new(engine: &'a MapEngine, rect: ChunkRect) -> Self {
        let width = (rect.x1 - rect.x0 + 1).max(0) as usize;
        let mut grid = Vec::with_capacity(rect.count());
        for cz in rect.z0..=rect.z1 {
            for cx in rect.x0..=rect.x1 {
                grid.push(engine.chunk(cx, cz));
            }
        }
        Self { rect, width, grid }
    }

    fn sample(&self, bx: i32, bz: i32) -> Option<Sample> {
        let (cx, cz) = (bx >> 4, bz >> 4);
        if !self.rect.contains(cx, cz) {
            return None;
        }
        let d = self.grid[(cz - self.rect.z0) as usize * self.width + (cx - self.rect.x0) as usize]?;
        let i = ((bx & 15) | (bz & 15) << 4) as usize;
        Some(Sample {
            biome: d.biomes.as_ref().map(|b| b[i]),
            ground: d.heights.as_ref().map(|h| h.ground[i]),
            surface: d.heights.as_ref().map(|h| h.surface[i]),
        })
    }
}

/// RGBA8 of the picture. Biome colour, darkened/lightened by the slope (light from the north-west) and the altitude, water
/// tinted by its depth. Columns without data yet are a dark checker.
pub fn render(engine: &MapEngine, view: &View, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![255u8; w * h * 4];
    let stride = view.blocks_per_px.round().max(1.0) as i32;
    let r = view.chunk_rect(w, h);
    let lookup = Lookup::new(engine, ChunkRect { x0: r.x0 - 1, z0: r.z0 - 1, x1: r.x1 + 1, z1: r.z1 + 1 });
    for py in 0..h {
        for px in 0..w {
            let (bx, bz) = view.block_at(px as f64 + 0.5, py as f64 + 0.5, w, h);
            let rgb = match lookup.sample(bx, bz) {
                Some(Sample { biome: Some(b), ground, surface }) => {
                    let mut c = engine.color(b).map(|v| v as f32);
                    if let (Some(g), Some(s)) = (ground, surface) {
                        let hg = |dx: i32, dz: i32| lookup.sample(bx + dx, bz + dz).and_then(|s| s.ground).unwrap_or(g) as f32;
                        let slope = hg(-stride, -stride) - hg(stride, stride) + 0.5 * (hg(-stride, 0) - hg(stride, 0) + hg(0, -stride) - hg(0, stride));
                        let shade = (1.0 + slope * 0.05 / (stride as f32).sqrt()).clamp(0.55, 1.5);
                        let alt = (0.88 + (g as f32 - 60.0) * 0.004).clamp(0.8, 1.15);
                        for v in &mut c {
                            *v *= shade * alt;
                        }
                        if s > g {
                            // water over the terrain: darker and bluer the deeper it is
                            let depth = (s - g) as f32;
                            let t = (0.35 + depth * 0.03).min(0.8);
                            let water = [28.0, 62.0, 150.0];
                            for (v, wv) in c.iter_mut().zip(water) {
                                *v = *v * (1.0 - t) + wv * t * shade.min(1.15);
                            }
                        }
                    }
                    [c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8]
                }
                _ => {
                    if (px / 8 + py / 8) % 2 == 0 {
                        [22, 24, 28]
                    } else {
                        [30, 32, 38]
                    }
                }
            };
            let o = (py * w + px) * 4;
            out[o..o + 3].copy_from_slice(&rgb);
        }
    }
    out
}

// ---------------------------------------------------------------- seed text

/// The game's seed rule (the create-world screen and `server.properties`), character for character: a whole number is the seed, any other text
/// (spaces included: no trimming) is its Java `String.hashCode()`; empty is none, and so is `0` (the game makes a random seed of it, which a
/// preview cannot show).
pub fn parse_seed(text: &str) -> Option<i64> {
    let t = text;
    if t.is_empty() {
        return None;
    }
    if let Ok(n) = t.parse::<i64>() {
        return (n != 0).then_some(n);
    }
    let mut h: i32 = 0;
    for u in t.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(u as i32);
    }
    Some(h as i64)
}

/// A fresh seed from the clock (the button; nothing needs it to be unguessable).
pub fn random_seed() -> i64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    let mut x = n ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    (x as i64) >> 12 // a 52-bit seed: short enough to read and type
}

// ---------------------------------------------------------------- rarity simulator

#[derive(Clone, Debug, PartialEq)]
pub struct RarityRow {
    pub biome: u8,
    pub cells: u64,
    /// Share of the area, 0..1.
    pub share: f64,
    pub regions: u64,
    /// Mean area of one connected region, in blocks squared.
    pub mean_region_area: f64,
    /// sqrt(area / regions): the typical distance from one region of this biome to the next, in blocks.
    pub spacing: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rarity {
    pub side_blocks: i32,
    pub rows: Vec<RarityRow>,
}

/// Biome regions over a square of `side_blocks` around (centre_x, centre_z), sampled at the noise-biome resolution (one
/// cell = 4 x 4 blocks, the grid the terrain's biome weights read) on `threads` threads. Regions are 4-connected cells of one
/// biome; regions cut by the border count whole. `None` when `cancel` was set.
pub fn simulate_rarity(spec: &Spec, centre_x: i32, centre_z: i32, side_blocks: i32, threads: usize, cancel: &AtomicBool, progress: &AtomicUsize) -> Option<Rarity> {
    let side = (side_blocks / 4).max(1) as usize;
    let x0 = centre_x.wrapping_sub(side_blocks / 2) >> 2;
    let z0 = centre_z.wrapping_sub(side_blocks / 2) >> 2;
    const STRIP: usize = 64;
    let strips = side.div_ceil(STRIP);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Vec<i32>)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                let mut src = BiomeSource::with_gen_config(spec.seed, &spec.gen);
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= strips || cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let rows = STRIP.min(side - i * STRIP);
                    let cells = src.get_noise_biomes(x0, z0 + (i * STRIP) as i32, side as i32, rows as i32);
                    results.lock().unwrap().push((i, cells));
                    progress.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let mut parts = results.into_inner().unwrap();
    parts.sort_by_key(|p| p.0);
    let mut grid: Vec<u16> = Vec::with_capacity(side * side);
    for (_, p) in parts {
        grid.extend(p.into_iter().map(|b| b as u16));
    }
    Some(analyse_grid(&mut grid, side, side_blocks))
}

/// Share and regions of a `side` x `side` grid of biome ids (ids below 256, custom ones included; the grid is used as scratch).
pub fn analyse_grid(grid: &mut [u16], side: usize, side_blocks: i32) -> Rarity {
    const SEEN: u16 = 0x8000;
    let mut cells = [0u64; 256];
    let mut regions = [0u64; 256];
    let mut stack: Vec<u32> = Vec::new();
    for start in 0..grid.len() {
        let id = grid[start];
        if id & SEEN != 0 {
            continue;
        }
        regions[id as usize & 0xFF] += 1;
        grid[start] |= SEEN;
        stack.push(start as u32);
        while let Some(c) = stack.pop() {
            let c = c as usize;
            cells[id as usize & 0xFF] += 1;
            let (x, z) = (c % side, c / side);
            let mut visit = |n: usize| {
                if grid[n] == id {
                    grid[n] |= SEEN;
                    stack.push(n as u32);
                }
            };
            if x > 0 {
                visit(c - 1);
            }
            if x + 1 < side {
                visit(c + 1);
            }
            if z > 0 {
                visit(c - side);
            }
            if z + 1 < side {
                visit(c + side);
            }
        }
    }
    let total: u64 = cells.iter().sum();
    let area = total as f64 * 16.0;
    let mut rows: Vec<RarityRow> = (0..=255u8)
        .filter(|&b| cells[b as usize] > 0)
        .map(|b| {
            let (c, r) = (cells[b as usize], regions[b as usize]);
            RarityRow { biome: b, cells: c, share: c as f64 / total as f64, regions: r, mean_region_area: c as f64 * 16.0 / r as f64, spacing: (area / r as f64).sqrt() }
        })
        .collect();
    rows.sort_by(|a, b| b.cells.cmp(&a.cells).then(a.biome.cmp(&b.biome)));
    Rarity { side_blocks, rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::biome_layer::WorldGeneratorType;
    use std::sync::Arc;

    fn wait_idle(e: &mut MapEngine) {
        let t0 = Instant::now();
        while e.pending() > 0 && t0.elapsed() < Duration::from_secs(60) {
            e.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        e.poll();
        assert_eq!(e.pending(), 0, "the pool finished");
    }

    fn spec(seed: i64, gen: GenConfig) -> Spec {
        Spec { id: 1, seed, gen: Arc::new(gen) }
    }

    /// A cheap deterministic generator of test numbers.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % (hi - lo + 1) as u64) as i32
        }
    }

    /// Edits the biome and terrain numbers of a config at random, within what the validator accepts.
    fn random_config(r: &mut Lcg) -> GenConfig {
        let mut c = GenConfig::vanilla(WorldGeneratorType::Default);
        c.layers.zoom_count = r.range(2, 6);
        c.layers.biome_zooms = r.range(1, 3);
        c.layers.island_chance = r.range(3, 14) as f64;
        c.layers.snowy_chance = r.range(2, 8) as f64;
        c.layers.mushroom_chance = r.range(20, 200) as f64;
        c.layers.hills_chance = r.range(2, 6) as f64;
        for (_, w) in c.layers.biome_table.iter_mut() {
            *w = r.range(0, 6) as f64;
        }
        if c.layers.biome_table.iter().all(|e| e.1 == 0.0) {
            c.layers.biome_table[0].1 = 1.0;
        }
        c.terrain.sea_level = r.range(50, 80);
        c.terrain.horizontal_scale *= 0.7 + r.range(0, 60) as f64 / 100.0;
        c.terrain.vertical_scale *= 0.7 + r.range(0, 60) as f64 / 100.0;
        c.carvers.caves.enabled = false;
        c.carvers.ravines.enabled = false;
        c
    }

    /// The samples equal the server generator's own output for random configs: the biome bytes of `generate`, and the column
    /// tops of its terrain stage and (with caves off) of the finished chunk.
    #[test]
    fn samples_equal_the_server_generator() {
        let mut r = Lcg(7);
        for round in 0..6 {
            let cfg = random_config(&mut r);
            assert!(mc_worldgen_config::WorldgenConfig::new("t", mc_worldgen_config::BaseKind::VanillaDefault, cfg.clone()).validate().is_empty(), "round {round}: the random config is valid");
            let seed = r.next() as i64 - 1_000_000;
            let sp = spec(seed, cfg.clone());
            let mut map_gen = new_generator(&sp);
            let mut scratch = Vec::new();
            for _ in 0..3 {
                let (cx, cz) = (r.range(-40, 40), r.range(-40, 40));
                // the server's generator: a fresh one, full `generate`
                let mut server = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
                let full = server.generate(cx, cz);
                assert_eq!(sample_biomes(&mut map_gen, cx, cz), full.biomes, "round {round} chunk {cx},{cz} biomes");
                let cols = sample_heights(&mut map_gen, cx, cz, &mut scratch);
                // the terrain stage of the server generator
                let mut server2 = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
                let mut stage0 = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
                let mut at0 = None;
                server2.generate_stages(cx, cz, &mut stage0, &mut |s, b| {
                    if s == 0 {
                        at0 = Some(columns_of(b));
                    }
                });
                let at0 = at0.unwrap();
                assert_eq!(cols.ground, at0.ground, "round {round} chunk {cx},{cz} ground");
                assert_eq!(cols.surface, at0.surface, "round {round} chunk {cx},{cz} surface");
                // With caves and ravines off, the finished chunk's top solid block is the terrain's, or one lower where the
                // surface stage turned the top stone block into air / water (surface noise <= 0, or the block at sea level - 1).
                for i in 0..256usize {
                    let (x, z) = (i & 15, i >> 4);
                    let col = &full.blocks[(x << 11) | (z << 7)..][..128];
                    let top = (1..128).rev().find(|&y| !matches!(col[y], block::AIR | block::WATER | block::ICE));
                    let g = cols.ground[i] as usize;
                    let top = top.unwrap_or(0);
                    let replaced = matches!(col[g], block::AIR | block::WATER | block::ICE);
                    let ok = if replaced { top + 1 == g } else { top == g };
                    assert!(ok, "round {round} chunk {cx},{cz} column {i}: finished top {top}, terrain ground {g}");
                }
            }
        }
    }

    /// WG-TALL-320: the map's heights of a config with a 320 mountain are the server generator's own terrain stage, not cut at y 127.
    #[test]
    fn the_map_sees_a_tall_biome_as_the_server_does() {
        let cfg = crate::gen3d::mountain(480, 512);
        let sp = spec(77, cfg.clone());
        let mut map_gen = new_generator(&sp);
        let mut scratch = Vec::new();
        let mut best = 0u16;
        for (cx, cz) in [(0, 0), (1, 0), (0, 1), (-3, 2), (4, 4), (-5, -5)] {
            let cols = sample_heights(&mut map_gen, cx, cz, &mut scratch);
            let mut server = OverworldGenerator::with_config(77, Arc::new(cfg.clone()));
            server.set_top(512);
            let mut stage0 = vec![0u8; 256 * server.column_height()];
            let mut at0 = None;
            server.generate_stages(cx, cz, &mut stage0, &mut |s, b| {
                if s == 0 {
                    at0 = Some(columns_of(b));
                }
            });
            let at0 = at0.unwrap();
            assert_eq!(cols.ground, at0.ground, "chunk {cx},{cz} ground");
            assert_eq!(cols.surface, at0.surface, "chunk {cx},{cz} surface");
            best = best.max(*cols.ground.iter().max().unwrap());
        }
        assert!(best >= 320, "the highest ground on the map is y {best}");
        // a vanilla-height config keeps the 128 high stage
        let mut vanilla = new_generator(&spec(5, GenConfig::default()));
        let cols = sample_heights(&mut vanilla, 0, 0, &mut scratch);
        assert_eq!(scratch.len(), mc_core::overworld::CHUNK_BLOCKS);
        assert!(cols.surface.iter().all(|&y| y <= 127));
    }

    #[test]
    fn column_tops_find_stone_and_water() {
        let mut blocks = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
        // column (0,0): stone to 40, water to 62; column (1,0): stone to 90; column (0,1): air
        blocks[..=40].fill(block::STONE);
        blocks[41..=62].fill(block::WATER);
        for y in 0..=90 {
            blocks[(1 << 11) | y] = block::STONE;
        }
        let c = columns_of(&blocks);
        assert_eq!((c.ground[0], c.surface[0]), (40, 62));
        assert_eq!((c.ground[1], c.surface[1]), (90, 90));
        assert_eq!((c.ground[16], c.surface[16]), (0, 0));
    }

    #[test]
    fn asking_for_the_same_view_again_queues_nothing_and_a_new_view_or_epoch_asks_again() {
        let mut e = MapEngine::new(1);
        let base = GenConfig::default();
        // (no spec yet: nothing to ask)
        e.want(ChunkRect { x0: 0, z0: 0, x1: 1, z1: 1 });
        assert_eq!(e.pending(), 0);
        e.set_inputs(1, &base);
        let view = ChunkRect { x0: 0, z0: 0, x1: 3, z1: 3 };
        e.want(view);
        let first = e.pending();
        assert_eq!(first, 32, "16 chunks, colours and heights");
        e.want(view);
        assert_eq!(e.pending(), first, "the same view again asks for nothing");
        // a wider view asks for the new chunks only
        e.want(ChunkRect { x0: 0, z0: 0, x1: 4, z1: 3 });
        assert_eq!(e.pending(), first + 8);
        // a new epoch (the cache was emptied) asks for everything again
        let mut l = base.clone();
        l.layers.zoom_count = 6;
        assert_eq!(e.set_inputs(1, &l), Change::All);
        e.want(ChunkRect { x0: 0, z0: 0, x1: 4, z1: 3 });
        assert_eq!(e.pending(), 40);
        // an empty view does not crash
        e.want(ChunkRect { x0: 5, z0: 5, x1: 4, z1: 4 });
        assert_eq!(e.pending(), 40);
    }

    #[test]
    fn the_epoch_only_moves_for_what_the_map_shows() {
        let mut e = MapEngine::new(1);
        let base = GenConfig::default();
        assert_eq!(e.set_inputs(1, &base), Change::All);
        let ep = e.epoch();
        assert_eq!(e.set_inputs(1, &base), Change::None);
        assert_eq!(e.epoch(), ep);
        // ores, decoration, structures, caves: not on the map
        let mut other = base.clone();
        other.ores[0].count += 3.0;
        other.structures = base.structures.clone();
        other.carvers.caves.enabled = false;
        other.surface.noise_scale *= 2.0;
        assert_eq!(e.set_inputs(1, &other), Change::None);
        assert_eq!(e.epoch(), ep);
        // terrain: heights only
        let mut t = base.clone();
        t.terrain.sea_level = 70;
        assert_eq!(e.set_inputs(1, &t), Change::Heights);
        assert_eq!(e.epoch(), ep + 1);
        // layers, then the seed: everything
        let mut l = t.clone();
        l.layers.zoom_count = 6;
        assert_eq!(e.set_inputs(1, &l), Change::All);
        assert_eq!(e.set_inputs(2, &l), Change::All);
        assert_eq!(e.epoch(), ep + 3);
    }

    #[test]
    fn a_terrain_change_keeps_the_biomes_and_remakes_the_heights() {
        let mut e = MapEngine::new(2);
        let base = GenConfig::default();
        e.set_inputs(12345, &base);
        let rect = ChunkRect { x0: -2, z0: -2, x1: 2, z1: 2 };
        e.want(rect);
        wait_idle(&mut e);
        assert_eq!(e.loaded(rect), (25, 25));
        let before: Vec<_> = (0..32).map(|i| e.sample(i - 16, 2 * i - 30).unwrap().biome).collect();
        let mut t = base.clone();
        t.terrain.sea_level = 90;
        assert_eq!(e.set_inputs(12345, &t), Change::Heights);
        assert_eq!(e.loaded(rect), (25, 0), "biomes kept, heights dropped");
        e.want(rect);
        assert_eq!(e.biomes_pending(), 0, "no biome is asked for again");
        assert_eq!(e.heights_pending(), 25);
        wait_idle(&mut e);
        let after: Vec<_> = (0..32).map(|i| e.sample(i - 16, 2 * i - 30).unwrap()).collect();
        assert_eq!(before, after.iter().map(|s| s.biome).collect::<Vec<_>>());
        assert!(after.iter().all(|s| s.surface.unwrap() >= 89), "sea level 90 raised the water");
    }

    #[test]
    fn stale_results_never_reach_the_cache() {
        let mut e = MapEngine::new(2);
        let base = GenConfig::default();
        e.set_inputs(1, &base);
        let rect = ChunkRect { x0: 0, z0: 0, x1: 5, z1: 5 };
        e.want(rect);
        // a result of an older epoch arrives after the bump
        let mut other = base.clone();
        other.layers.zoom_count = 6;
        e.set_inputs(1, &other);
        let old = e.epoch() - 1;
        e.shared.latest.store(e.epoch(), Ordering::SeqCst);
        // (feed through the engine's own channel the way a worker would)
        let (tx, rx) = mpsc::channel();
        tx.send(Msg::Biomes { epoch: old, cx: 99, cz: 99, data: Box::new([1; 256]) }).unwrap();
        tx.send(Msg::Heights { epoch: old, cx: 98, cz: 98, cols: Box::new(Columns { ground: [1; 256], surface: [1; 256] }) }).unwrap();
        e.rx = rx;
        e.poll();
        assert!(e.chunk(99, 99).is_none() && e.chunk(98, 98).is_none());
    }

    #[test]
    fn a_new_epoch_cancels_the_running_work() {
        let mut e = MapEngine::new(2);
        let base = GenConfig::default();
        e.set_inputs(1, &base);
        let big = ChunkRect { x0: -150, z0: -150, x1: 149, z1: 149 }; // 90 000 chunks: far more than 100 ms of work
        e.want(big);
        std::thread::sleep(Duration::from_millis(60));
        assert!(e.taken() > 0, "the workers started");
        let mut other = base.clone();
        other.layers.zoom_count = 5;
        e.set_inputs(1, &other);
        std::thread::sleep(Duration::from_millis(100)); // a chunk in flight finishes
        let t1 = e.taken();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(e.taken(), t1, "no worker takes a chunk of the stale job");
        assert!(t1 < 90_000 * 2);
        // and the new epoch works
        e.want(ChunkRect { x0: 0, z0: 0, x1: 3, z1: 3 });
        wait_idle(&mut e);
        assert_eq!(e.loaded(ChunkRect { x0: 0, z0: 0, x1: 3, z1: 3 }), (16, 16));
    }

    #[test]
    fn chunks_out_of_view_are_skipped_and_asked_for_again() {
        let mut e = MapEngine::new(1);
        e.set_inputs(3, &GenConfig::default());
        let a = ChunkRect { x0: 0, z0: 0, x1: 40, z1: 40 };
        e.want(a);
        // the view moves away before the workers got far
        let b = ChunkRect { x0: 1000, z0: 1000, x1: 1003, z1: 1003 };
        e.want(b);
        wait_idle(&mut e);
        assert_eq!(e.loaded(b), (16, 16));
        assert!(e.loaded(a).0 < 41 * 41, "the old view was dropped on the way");
        // coming back asks for what is missing
        e.want(a);
        wait_idle(&mut e);
        assert_eq!(e.loaded(a), (41 * 41, 41 * 41));
    }

    #[test]
    fn a_bad_config_reports_instead_of_killing_the_pool() {
        let mut e = MapEngine::new(1);
        let mut bad = GenConfig::default();
        bad.layers.biome_table.clear();
        e.set_inputs(1, &bad);
        e.want(ChunkRect { x0: 0, z0: 0, x1: 0, z1: 0 });
        let t0 = Instant::now();
        while e.failure.is_none() && t0.elapsed() < Duration::from_secs(20) {
            e.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(e.failure.is_some(), "the panic was caught and reported");
        // the pool still serves a good config
        e.set_inputs(1, &GenConfig::default());
        let r = ChunkRect { x0: 0, z0: 0, x1: 1, z1: 1 };
        e.want(r);
        wait_idle(&mut e);
        assert_eq!(e.loaded(r), (4, 4));
    }

    #[test]
    fn view_maths_and_empty_columns() {
        let v = View { centre_x: 0.0, centre_z: 0.0, blocks_per_px: 2.0 };
        let r = v.chunk_rect(64, 64); // 128 blocks across: -64..64
        assert_eq!((r.x0, r.z0, r.x1, r.z1), (-4, -4, 4, 4));
        assert_eq!(v.block_at(32.0, 32.0, 64, 64), (0, 0));
        assert_eq!(v.block_at(0.0, 0.0, 64, 64), (-64, -64));
        let e = MapEngine::new(1);
        // nothing loaded: a picture still comes out
        let img = render(&e, &v, 16, 16);
        assert_eq!(img.len(), 16 * 16 * 4);
    }

    #[test]
    fn seeds_follow_the_original_rule() {
        assert_eq!(parse_seed("12345"), Some(12345));
        assert_eq!(parse_seed("-7"), Some(-7));
        // S7: the game does not trim, and makes a random seed of 0: so does the preview's rule
        assert_eq!(parse_seed(" -7 "), Some(" -7 ".encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c))) as i64));
        assert_ne!(parse_seed(" hills"), parse_seed("hills"));
        assert_eq!(parse_seed("0"), None);
        assert_eq!(parse_seed(""), None);
        assert_eq!(parse_seed("hello"), Some(99162322)); // "hello".hashCode()
        assert_eq!(parse_seed("glacier"), Some(108_181_935));
    }

    #[test]
    fn rarity_counts_regions_and_shares() {
        // 4x4: left half biome 1, right half biome 2, one island of 1 in the right half
        #[rustfmt::skip]
        let mut g: Vec<u16> = vec![
            1, 1, 2, 2,
            1, 1, 2, 1,
            1, 1, 2, 2,
            1, 1, 2, 2,
        ];
        let r = analyse_grid(&mut g, 4, 16);
        let one = r.rows.iter().find(|x| x.biome == 1).unwrap();
        let two = r.rows.iter().find(|x| x.biome == 2).unwrap();
        assert_eq!((one.cells, one.regions), (9, 2));
        assert_eq!((two.cells, two.regions), (7, 1));
        assert!((one.share + two.share - 1.0).abs() < 1e-12);
        assert!((two.mean_region_area - 7.0 * 16.0).abs() < 1e-9);
        assert!((one.spacing - (16.0f64 * 16.0 / 2.0).sqrt()).abs() < 1e-9);
    }

    #[test]
    fn rarity_equals_a_direct_biome_scan_and_is_deterministic() {
        let sp = spec(777, GenConfig::default());
        let (cancel, prog) = (AtomicBool::new(false), AtomicUsize::new(0));
        let a = simulate_rarity(&sp, 100, -200, 1024, 3, &cancel, &prog).unwrap();
        let b = simulate_rarity(&sp, 100, -200, 1024, 1, &cancel, &prog).unwrap();
        assert_eq!(a, b, "thread count does not matter");
        let side = 256usize;
        let (x0, z0) = ((100 - 512) >> 2, (-200 - 512) >> 2);
        let mut src = BiomeSource::with_config(777, &sp.gen.layers);
        let direct = src.get_noise_biomes(x0, z0, side as i32, side as i32);
        let mut counts = HashMap::new();
        for b in direct {
            *counts.entry(b as u8).or_insert(0u64) += 1;
        }
        for row in &a.rows {
            assert_eq!(counts[&row.biome], row.cells);
        }
        assert_eq!(a.rows.len(), counts.len());
        assert_eq!(a.rows.iter().map(|r| r.cells).sum::<u64>(), (side * side) as u64);
        // a cancelled run gives nothing
        let stop = AtomicBool::new(true);
        assert!(simulate_rarity(&sp, 0, 0, 1024, 2, &stop, &prog).is_none());
    }

    /// More weight for a biome gives it a bigger share (the tweak the map exists to show).
    #[test]
    fn a_heavier_biome_covers_more() {
        let base = GenConfig::default();
        let mut heavy = base.clone();
        for (id, w) in heavy.layers.biome_table.iter_mut() {
            if *id == 3 {
                *w = 4.0;
            }
        }
        let (cancel, prog) = (AtomicBool::new(false), AtomicUsize::new(0));
        let share = |g: GenConfig| {
            let r = simulate_rarity(&spec(5, g), 0, 0, 4096, 2, &cancel, &prog).unwrap();
            r.rows.iter().find(|x| x.biome == 3).map(|x| x.share).unwrap_or(0.0)
        };
        assert!(share(heavy) > share(base) * 1.5);
    }

    /// Dropping an engine whose workers have only just started must not hang (a lost wake-up once did, on a loaded VM).
    #[test]
    fn an_engine_drops_at_once() {
        for _ in 0..300 {
            drop(MapEngine::new(4));
        }
    }

    /// A config with custom surface biomes (WG-F1): one picked beside the vanilla rows, one rare variant, one sub-biome rule.
    fn custom_config() -> GenConfig {
        use mc_worldgen_config::{BandBiome, BiomePlacement, Climate, RareVariant, SubBiomeRule};
        let mut c = GenConfig::default();
        let mut crystal = BandBiome::frozen_peaks();
        crystal.name = "crystal_forest".into();
        crystal.title = "Crystal Forest".into();
        crystal.id = 40;
        crystal.decorator.biome = 40;
        crystal.base_height = Some(0.5);
        crystal.height_variation = Some(0.9);
        crystal.colors.grass = 0x33CC99;
        let mut isle = crystal.clone();
        isle.name = "isle".into();
        isle.title = "Isle".into();
        isle.id = 41;
        isle.decorator.biome = 41;
        isle.colors.grass = 0xFF8800;
        let mut meadow = crystal.clone();
        meadow.name = "meadow".into();
        meadow.title = "Meadow".into();
        meadow.id = 42;
        meadow.decorator.biome = 42;
        meadow.colors.grass = 0x88FF00;
        c.band_biomes = vec![crystal, isle, meadow];
        c.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 6.0 }];
        c.layers.rare_variants = vec![RareVariant { biome: 41, odds: 8.0, parents: vec![0], neighbours: vec![], min_size: 1, shore: None }];
        c.layers.sub_biomes = vec![SubBiomeRule { parent: 1, biome: 42, odds: 2.0 }];
        c
    }

    /// Writes the custom config as a pack for the screenshots (`MC_F1_PACK_OUT=<file> cargo test ... -- --ignored write_the_f1_pack`).
    #[test]
    #[ignore]
    fn write_the_f1_pack() {
        let out = std::env::var("MC_F1_PACK_OUT").expect("MC_F1_PACK_OUT");
        let mut c = mc_worldgen_config::WorldgenConfig::vanilla();
        c.name = "Surface biomes".into();
        c.gen = custom_config();
        crate::model::save_pack(std::path::Path::new(&out), &c).unwrap();
    }

    /// WG-F2: a terraced, cliffy highland biome with a wide blend radius, placed among the vanilla biomes (the screenshots of the shaping toolkit).
    fn shaped_config() -> GenConfig {
        use mc_worldgen_config::*;
        let mut c = GenConfig::default();
        c.terrain.max_height = 256;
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
        b.colors.grass = 0x6FA85C;
        b.base_height = Some(0.9);
        b.height_variation = Some(0.7);
        b.shaping = Some(BiomeShaping {
            ridged: Some(NoiseTerm::new(170.0, 70.0, 3)),
            terraces: Some(Terraces { step: 10.0, smoothness: 0.0 }),
            cliffs: Some(Cliffs { scale: 110.0, height: 30.0, threshold: 0.55, sharpness: 1.0 }),
            peak_height: Some(190),
            blend_radius: Some(64),
            ..Default::default()
        });
        let mut high = SurfaceRule::new(1, 1);
        high.min_y = Some(120);
        let mut steep = SurfaceRule::new(13, 3);
        steep.min_slope = Some(1.6);
        b.surface_rules = vec![high, steep];
        c.band_biomes = vec![b];
        c.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 2.5 }];
        c
    }

    /// Writes the shaped config as a pack and prints a spot where its biome meets plains (`MC_F2_PACK_OUT=<file> cargo test ... -- --ignored write_the_f2_pack --nocapture`).
    #[test]
    #[ignore]
    fn write_the_f2_pack() {
        let out = std::env::var("MC_F2_PACK_OUT").expect("MC_F2_PACK_OUT");
        let mut c = mc_worldgen_config::WorldgenConfig::vanilla();
        c.name = "Terraced highlands".into();
        c.gen = shaped_config();
        assert!(c.validate().is_empty(), "{:?}", c.validate());
        crate::model::save_pack(std::path::Path::new(&out), &c).unwrap();
        let want: Option<i64> = std::env::var("MC_F2_SEED").ok().and_then(|v| v.parse().ok());
        let cfg = c.gen.clone();
        let (seed, spot) = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                for seed in want.map_or(1..200, |s| s..s + 1) {
                    let mut src = mc_core::biome_source::BiomeSource::with_gen_config(seed, &cfg);
                    let (w, h, x0, z0) = (400, 400, -200, -200);
                    let ids = src.get_noise_biomes(x0, z0, w, h);
                    let land = |i: i32| ![0, 7, 10, 11, 14, 15, 16, 24, 40].contains(&i);
                    for z in (30..h - 30).step_by(3) {
                        for x in 40..w - 40 {
                            let rows = (-4..=4).step_by(4).all(|dz| (x - 16..x).all(|i| land(ids[(i + (z + dz) * w) as usize])) && (x..x + 16).all(|i| ids[(i + (z + dz) * w) as usize] == 40));
                            if rows {
                                return (seed, Some(((x0 + x) * 4, (z0 + z) * 4)));
                            }
                        }
                    }
                }
                (0, None)
            })
            .unwrap()
            .join()
            .unwrap();
        println!("F2_SPOT seed {seed} {spot:?}");
    }

    /// WG-F1: the 2D map of a config with custom biomes shows exactly what the server's `World::get_biome` answers, names and colours included.
    #[test]
    fn the_map_of_a_custom_config_is_the_servers_biome_at() {
        use mc_core::world::{ChunkSource, World};
        let cfg = custom_config();
        assert!(cfg.band_biomes.len() == 3 && mc_worldgen_config::validate(&cfg).is_empty(), "{:?}", mc_worldgen_config::validate(&cfg));
        let seed = 31337;
        let mut e = MapEngine::new(2);
        e.set_inputs(seed, &cfg);
        let rect = ChunkRect { x0: -30, z0: -30, x1: 29, z1: 29 };
        e.want(rect);
        wait_idle(&mut e);
        let cfg2 = cfg.clone();
        let server = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                let mut w = World::new(true);
                w.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(cfg2))));
                w.seed_unpinned(seed);
                // the server's answer for a column of every chunk of a coarse grid, from the chunk it generates
                let mut out = Vec::new();
                for cx in (-30..30).step_by(5) {
                    for cz in (-30..30).step_by(5) {
                        w.load_chunk(cx, cz);
                        for (dx, dz) in [(0, 0), (7, 3), (15, 15)] {
                            let (bx, bz) = (cx * 16 + dx, cz * 16 + dz);
                            let b = w.get_biome(bx, bz);
                            out.push((bx, bz, b.id, b.name.to_string()));
                        }
                    }
                }
                out
            })
            .unwrap()
            .join()
            .unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for (bx, bz, id, name) in server {
            let s = e.sample(bx, bz).expect("a sampled column");
            assert_eq!(s.biome, Some(id as u8), "map and server disagree at {bx},{bz}");
            if id >= 40 {
                seen.insert(id);
                assert_eq!(e.name(id as u8), name, "the title the server's biome has");
            }
        }
        assert!(seen.contains(&40), "the weighted biome is on the map: {seen:?}");
        // the legend colours of the custom biomes are their grass colours; vanilla ones are unchanged
        assert_eq!(e.color(40), [0x33, 0xCC, 0x99]);
        assert_eq!(e.color(41), [0xFF, 0x88, 0x00]);
        assert_eq!(e.color(3), biome_color(3));
        assert_eq!(e.name(3), "Extreme Hills");
        // a colour or a title edit only repaints; a placement or a terrain shape edit remakes
        let mut c = cfg.clone();
        c.band_biomes[0].colors.grass = 0x112233;
        let r0 = e.revision;
        assert_eq!(e.set_inputs(seed, &c), Change::None);
        assert!(e.revision > r0, "the palette changed: the picture is redrawn");
        assert_eq!(e.color(40), [0x11, 0x22, 0x33]);
        c.band_biomes[0].base_height = Some(1.2);
        assert_eq!(e.set_inputs(seed, &c), Change::Heights);
        c.layers.placements[0].weight = 3.0;
        assert_eq!(e.set_inputs(seed, &c), Change::All);
    }

    /// Time to the first full 64 x 64 chunk map (prints; asserts a loose bound only).
    #[test]
    fn time_to_a_full_64_chunk_map() {
        let threads = MapEngine::default_threads();
        let mut e = MapEngine::new(threads);
        e.set_inputs(12345, &GenConfig::default());
        let rect = ChunkRect { x0: -32, z0: -32, x1: 31, z1: 31 };
        let t0 = Instant::now();
        e.want(rect);
        let mut tb = None;
        while e.pending() > 0 {
            e.poll();
            if tb.is_none() && e.biomes_pending() == 0 {
                tb = Some(t0.elapsed());
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        e.poll();
        let full = t0.elapsed();
        println!("MAP64 threads={threads} biomes={:?} full={:?}", tb, full);
        assert!(full < Duration::from_secs(30));
    }

    /// STUDIO-REGION-BIOME: one Beta region of radius 600 in the lattice cell (0, 0) (round, 128-block blend band).
    fn beta_config() -> GenConfig {
        use mc_worldgen_config::{BandBiome, RegionDef, RegionInterior, RiverMode};
        let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
        let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
        d.spacing = 4096;
        d.chance = 1.0;
        d.radius = [600.0, 600.0];
        d.wobble.amount = 0.0;
        d.edge = 128;
        d.rivers = RiverMode::Avoid;
        c.layers.regions.push(d);
        assert!(mc_worldgen_config::validate(&c).is_empty());
        c
    }

    fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
    }

    /// The map over a Beta region is the server's: the biome ids of every chunk across the region's border equal `generate`'s, inside the region they are
    /// all `beta_*` (no ocean / swamp / other vanilla biome) while the same place of the vanilla map has other biomes, and the heights of the core are
    /// Beta's ground (they differ from the vanilla map's and equal the finished chunk's surface where no cave opened the top).
    #[test]
    fn the_map_over_a_beta_region_is_the_servers_and_differs_from_the_vanilla_map() {
        on_big_stack(|| {
            let seed = 20261102;
            let cfg = beta_config();
            let sv = mc_core::overworld::survey_regions(&cfg.layers, seed, 0.0, 0.0, 4096.0);
            let (rx, rz) = sv[0].nearest_to_origin.unwrap();
            let (cx0, cz0) = ((rx / 16) as i32, (rz / 16) as i32);
            let mut map_gen = new_generator(&spec(seed, cfg.clone()));
            let mut vanilla_gen = new_generator(&spec(seed, GenConfig::default()));
            let mut server = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
            let mut scratch = Vec::new();
            // the row across the west border
            for cx in cx0 - 50..=cx0 - 30 {
                let full = server.generate(cx, cz0);
                assert_eq!(sample_biomes(&mut map_gen, cx, cz0), full.biomes, "border chunk {cx},{cz0}");
            }
            // the core tiles
            let pal = palette_of(&cfg);
            let (mut differ, mut same_top, mut n) = (0, 0, 0);
            for (dx, dz) in [(0, 0), (3, -2), (-4, 5), (8, 8)] {
                let (cx, cz) = (cx0 + dx, cz0 + dz);
                let b = sample_biomes(&mut map_gen, cx, cz);
                let v = sample_biomes(&mut vanilla_gen, cx, cz);
                assert!(b.iter().all(|&id| (40..=50).contains(&id)), "core chunk {cx},{cz}: only beta_* biomes");
                assert!(v.iter().any(|&id| !(40..=50).contains(&id)));
                let colours: Vec<_> = b.iter().map(|&id| palette_color(&pal, id)).collect();
                let vcolours: Vec<_> = v.iter().map(|&id| palette_color(&pal, id)).collect();
                assert_ne!(colours, vcolours, "the region's tile is not the vanilla tile");
                let h = sample_heights(&mut map_gen, cx, cz, &mut scratch);
                let hv = sample_heights(&mut vanilla_gen, cx, cz, &mut scratch);
                differ += (0..256).filter(|&i| h.ground[i] != hv.ground[i]).count();
                let full = server.generate(cx, cz);
                let top = columns_of(&full.blocks);
                same_top += (0..256).filter(|&i| top.surface[i] == h.surface[i]).count();
                n += 256;
            }
            assert!(differ > n / 2, "the heights of the region differ from the vanilla map's ({differ} of {n} columns)");
            assert!(same_top > n * 9 / 10, "the map's surface is the generated chunk's ({same_top} of {n} columns)");
        });
    }

    /// The picture the Studio draws over the region differs from the vanilla picture at the same place, and a view across the border shows both sides.
    #[test]
    fn the_rendered_view_over_a_beta_region_differs_from_the_vanilla_view() {
        on_big_stack(|| {
            let seed = 20261102;
            let cfg = beta_config();
            let sv = mc_core::overworld::survey_regions(&cfg.layers, seed, 0.0, 0.0, 4096.0);
            let (rx, rz) = sv[0].nearest_to_origin.unwrap();
            // 160 blocks across the west border (the footprint's edge is at rx - 600)
            let view = View { centre_x: (rx - 600) as f64, centre_z: rz as f64, blocks_per_px: 1.0 };
            let draw = |gen: GenConfig| {
                let mut e = MapEngine::new(2);
                e.set_inputs(seed, &gen);
                e.want(view.chunk_rect(160, 160));
                wait_idle(&mut e);
                render(&e, &view, 160, 160)
            };
            let (with, plain) = (draw(cfg), draw(GenConfig::default()));
            assert_ne!(with, plain);
            // (the outer half of the band and everything outside the footprint is the vanilla picture: the left part of the view is identical)
            let same_left = (0..160).all(|py| (0..40).all(|px| with[(py * 160 + px) * 4..][..4] == plain[(py * 160 + px) * 4..][..4]));
            assert!(same_left, "outside the region the picture is the vanilla one");
            let differ_right = (0..160).filter(|&py| (120..160).any(|px| with[(py * 160 + px) * 4..][..4] != plain[(py * 160 + px) * 4..][..4])).count();
            assert!(differ_right > 120, "the region's side differs ({differ_right} rows)");
        });
    }
}
