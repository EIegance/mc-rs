//! The side (X-Y) view's engine (WG-E3): a vertical cut through the terrain along the X axis at one block row `z`, from the deep
//! band's bottom (y -128) to the top of the preview world, every block coloured by the biome the SERVER reads there
//! (`World::biome_at`: the band biome of the 4x4x4 cell if a band rule put one there, else the column biome).
//!
//! Exactness: nothing is re-implemented. A chunk of the row is `OverworldGenerator::generate_stages` (terrain, surface, caves,
//! ravines) plus the deep band's `DeepGenerator::column`; the cells are `band_cells::evaluate` on the column biomes and the
//! terrain-stage surface heights the generator itself used (captured from its stage-0 callback), which is what `generate_base`
//! does. The test `the_side_view_reads_the_servers_biome_at` compares every block of a slice with `World::biome_at` of a world
//! loaded through the server's own path.
//!
//! Stage awareness: the chunks of the row are kept (blocks, column biomes, terrain surface) under a *shape key* (seed, terrain,
//! surface, layers, carvers, deep, and what the surface stage reads of a band biome). An edit of the rules, the parents or a band
//! biome's colours, spawns or decoration changes none of it: the cells are evaluated again from the kept columns (milliseconds).
//! Moving the cut or the window keeps the chunks that are still in it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use mc_core::band_cells::{self, NO_CELL};
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::GenConfig;

use crate::gen3d::{band_surface_key, preview_top};

/// The lowest row shown: the bottom of the deepest world.
pub const Y_MIN: i32 = band_cells::LOWEST_Y;
pub const MIN_N: i32 = 4;
pub const MAX_N: i32 = 48;

/// What a block of the cut is made of.
pub const AIR: u8 = 0;
pub const SOLID: u8 = 1;
pub const WATER: u8 = 2;

/// What the app asks for.
#[derive(Clone)]
pub struct Request {
    pub seed: i64,
    pub gen: Arc<GenConfig>,
    /// The cut: the block row z, and the window of `n` chunks starting at the chunk holding block x `x0`.
    pub z: i32,
    pub x0: i32,
    pub n: i32,
}

impl Request {
    pub fn cx0(&self) -> i32 {
        self.x0.div_euclid(16)
    }
    pub fn cz(&self) -> i32 {
        self.z.div_euclid(16)
    }
}

/// The finished cut. Layout: index `xi * height + (y - y_min)`.
pub struct Slice {
    pub x0: i32,
    pub z: i32,
    pub width: usize,
    pub y_min: i32,
    pub height: usize,
    /// `AIR` / `SOLID` / `WATER`.
    pub mat: Vec<u8>,
    /// The column biome of the block's column.
    pub column: Vec<u8>,
    /// The band biome id of the block's 4x4x4 cell, `NO_CELL` (255) when it has none.
    pub band: Vec<u8>,
}

impl Slice {
    #[inline]
    pub fn idx(&self, xi: usize, y: i32) -> usize {
        xi * self.height + (y - self.y_min) as usize
    }

    pub fn y_max(&self) -> i32 {
        self.y_min + self.height as i32
    }

    /// `World::biome_at(x, y, z)`'s id for a block of the cut.
    pub fn biome_at(&self, x: i32, y: i32) -> Option<u8> {
        let xi = usize::try_from(x - self.x0).ok().filter(|&i| i < self.width)?;
        if y < self.y_min || y >= self.y_max() {
            return None;
        }
        let i = self.idx(xi, y);
        Some(if self.band[i] != NO_CELL { self.band[i] } else { self.column[i] })
    }
}

/// One generated chunk of the row, kept for the next request.
struct Col {
    /// The raw block array (`(x * 16 + z) * H + y`).
    blocks: Vec<u8>,
    /// The deep band's rows (`(x * 16 + z) * 128 + y + 128`).
    deep: Vec<u8>,
    columns: [u8; 256],
    /// The terrain stage's surface heights (what the band rules judge).
    surf: [i32; 256],
    top: i32,
}

/// What changed between two requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideChange {
    /// The same request.
    None,
    /// Only the cut or the window moved (or the band rules/biomes changed): the kept chunks are reused, only missing ones are made.
    Reuse,
    /// The terrain, surface, layers, caves, deep layer or what the surface stage reads of a band biome changed.
    Everything,
}

pub enum Msg {
    Slice { epoch: u64, slice: Arc<Slice>, ms: u128 },
    Failed { epoch: u64, text: String },
}

struct Cache {
    key: String,
    chunks: HashMap<(i32, i32), Arc<Col>>,
}

struct Shared {
    latest: AtomicU64,
    cache: Mutex<Cache>,
    /// Chunks made (not taken from the cache) in all jobs: the stage-awareness tests read it.
    made: AtomicUsize,
    done: AtomicUsize,
    total: AtomicUsize,
}

pub struct SideEngine {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    threads: usize,
    epoch: u64,
    last: Option<(String, String)>,
    last_req: Option<(i64, i32, i32, i32)>,
    pub busy: bool,
    pub last_ms: Option<u128>,
}

/// The shape key: everything a kept chunk depends on.
pub fn shape_key(seed: i64, gen: &GenConfig) -> String {
    let j = |v: Result<String, serde_json::Error>| v.unwrap_or_default();
    format!(
        "{seed}|{}|{}|{}|{}|{}|{}|{}|{}",
        j(serde_json::to_string(&gen.terrain)),
        j(serde_json::to_string(&gen.surface)),
        j(serde_json::to_string(&gen.layers)),
        j(serde_json::to_string(&gen.carvers)),
        // (Studio audit C: the per-biome cave and ravine amounts)
        mc_core::overworld::carve_amounts_key(gen),
        j(serde_json::to_string(&gen.deep)),
        band_surface_key(gen),
        j(serde_json::to_string(&gen.formations))
    )
}

/// The cells key: the rules and the ids they use (cheap to remake, no chunk depends on it).
fn cells_key(gen: &GenConfig) -> String {
    format!("{}|{}", serde_json::to_string(&gen.bands).unwrap_or_default(), gen.band_biomes.iter().map(|b| format!("{}={}", b.name, b.id)).collect::<Vec<_>>().join(","))
}

impl SideEngine {
    pub fn new(threads: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            shared: Arc::new(Shared {
                latest: AtomicU64::new(0),
                cache: Mutex::new(Cache { key: String::new(), chunks: HashMap::new() }),
                made: AtomicUsize::new(0),
                done: AtomicUsize::new(0),
                total: AtomicUsize::new(0),
            }),
            tx,
            rx,
            threads: threads.max(1),
            epoch: 0,
            last: None,
            last_req: None,
            busy: false,
            last_ms: None,
        }
    }

    /// Chunks generated so far (cache hits do not count).
    #[cfg(test)]
    pub fn made(&self) -> usize {
        self.shared.made.load(Ordering::Relaxed)
    }

    /// Starts (or restarts) the cut and says what the request invalidated.
    pub fn update(&mut self, req: &Request) -> SideChange {
        let keys = (shape_key(req.seed, &req.gen), cells_key(&req.gen));
        let area = (req.seed, req.z, req.cx0(), req.n);
        let change = match (&self.last, self.last_req) {
            (Some(l), Some(a)) if *l == keys && a == area => SideChange::None,
            (Some(l), _) if l.0 == keys.0 => SideChange::Reuse,
            _ => SideChange::Everything,
        };
        if change == SideChange::None {
            return change;
        }
        self.last = Some(keys.clone());
        self.last_req = Some(area);
        self.epoch += 1;
        self.shared.latest.store(self.epoch, Ordering::SeqCst);
        self.busy = true;
        let (epoch, shared, tx, threads) = (self.epoch, self.shared.clone(), self.tx.clone(), self.threads);
        let req = req.clone();
        std::thread::Builder::new()
            .name("side-job".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&shared, &tx, &req, epoch, threads, &keys.0)));
                if let Err(e) = r {
                    let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    let _ = tx.send(Msg::Failed { epoch, text });
                }
            })
            .expect("a side-view thread");
        change
    }

    /// (done, total) chunks of the running job.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.busy.then(|| (self.shared.done.load(Ordering::Relaxed), self.shared.total.load(Ordering::Relaxed)))
    }

    /// The messages of the latest request (older ones are dropped).
    pub fn poll(&mut self) -> Vec<Msg> {
        let mut out = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            let e = match &m {
                Msg::Slice { epoch, .. } | Msg::Failed { epoch, .. } => *epoch,
            };
            if e != self.epoch {
                continue;
            }
            self.busy = false;
            if let Msg::Slice { ms, .. } = &m {
                self.last_ms = Some(*ms);
            }
            out.push(m);
        }
        out
    }
}

impl Drop for SideEngine {
    fn drop(&mut self) {
        self.shared.latest.store(u64::MAX, Ordering::SeqCst);
    }
}

/// One chunk of the row, made by the generator the server uses.
fn make_col(gen_cfg: &Arc<GenConfig>, seed: i64, gen: &mut Option<OverworldGenerator>, deep: &mc_core::deep_gen::DeepGenerator, cx: i32, cz: i32) -> Col {
    let g = gen.get_or_insert_with(|| {
        let mut g = OverworldGenerator::with_config(seed, gen_cfg.clone());
        g.set_top(preview_top(gen_cfg));
        g
    });
    let mut blocks = vec![0u8; 256 * g.column_height()];
    let mut surf = [0i32; 256];
    let ids = g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
        if stage == 0 {
            surf = band_cells::surface_heights(b);
        }
    });
    // (the cells of this call are not used: they are evaluated below from the same inputs, so a rules edit needs no regeneration)
    let _ = g.take_band_cells();
    let mut columns = [0u8; 256];
    for (o, b) in columns.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    Col { blocks, deep: deep.column(cx, cz), columns, surf, top: g.top().max(g.column_height() as i32) }
}

fn job(shared: &Arc<Shared>, tx: &mpsc::Sender<Msg>, req: &Request, epoch: u64, threads: usize, shape: &str) {
    let t0 = Instant::now();
    let live = || shared.latest.load(Ordering::Relaxed) == epoch;
    let (cx0, cz) = (req.cx0(), req.cz());
    {
        let mut c = shared.cache.lock().unwrap();
        if c.key != shape {
            c.key = shape.to_string();
            c.chunks.clear();
        }
        if c.chunks.len() > 400 {
            c.chunks.clear();
        }
    }
    let mut order: Vec<i32> = (cx0..cx0 + req.n).collect();
    let mid = cx0 as f64 + (req.n as f64 - 1.0) / 2.0;
    order.sort_by(|a, b| (*a as f64 - mid).abs().total_cmp(&(*b as f64 - mid).abs()));
    shared.done.store(0, Ordering::Relaxed);
    shared.total.store(order.len(), Ordering::Relaxed);
    let deep = mc_core::deep_gen::DeepGenerator::new(req.seed, &req.gen.deep, mc_core::deep_gen::BOTTOM);
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.min(order.len()).max(1) {
            s.spawn(|| {
                let mut gen: Option<OverworldGenerator> = None;
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= order.len() || !live() {
                        return;
                    }
                    let cx = order[i];
                    let hit = shared.cache.lock().unwrap().chunks.get(&(cx, cz)).cloned();
                    if hit.is_none() {
                        let col = Arc::new(make_col(&req.gen, req.seed, &mut gen, &deep, cx, cz));
                        shared.made.fetch_add(1, Ordering::Relaxed);
                        if live() {
                            shared.cache.lock().unwrap().chunks.insert((cx, cz), col);
                        }
                    }
                    shared.done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    if !live() {
        return;
    }
    let cols: Vec<Option<Arc<Col>>> = {
        let c = shared.cache.lock().unwrap();
        (cx0..cx0 + req.n).map(|cx| c.chunks.get(&(cx, cz)).cloned()).collect()
    };
    if cols.iter().any(Option::is_none) {
        return;
    }
    let slice = assemble(req, &cols.into_iter().flatten().collect::<Vec<_>>());
    let _ = tx.send(Msg::Slice { epoch, slice: Arc::new(slice), ms: t0.elapsed().as_millis() });
}

/// The cut from the kept chunks: materials from the blocks, the cells from `band_cells::evaluate` under the request's rules.
fn assemble(req: &Request, cols: &[Arc<Col>]) -> Slice {
    let top = preview_top(&req.gen);
    let height = (top - Y_MIN) as usize;
    let width = req.n as usize * 16;
    let lz = req.z.rem_euclid(16) as usize;
    let mut s = Slice {
        x0: req.cx0() * 16,
        z: req.z,
        width,
        y_min: Y_MIN,
        height,
        mat: vec![AIR; width * height],
        column: vec![0; width * height],
        band: vec![NO_CELL; width * height],
    };
    for (ci, col) in cols.iter().enumerate() {
        let cells = band_cells::evaluate(&req.gen, &col.columns, &col.surf, col.top);
        let h = col.blocks.len() / 256;
        for lx in 0..16usize {
            let xi = ci * 16 + lx;
            let c = (lx << 4) | lz;
            let biome = col.columns[lx | lz << 4];
            for y in Y_MIN..top {
                let i = s.idx(xi, y);
                let id = if y < 0 {
                    col.deep[c * mc_core::deep_gen::ROWS + (y - Y_MIN) as usize]
                } else if (y as usize) < h {
                    col.blocks[c * h + y as usize]
                } else {
                    0
                };
                s.mat[i] = match id {
                    0 => AIR,
                    8 | 9 => WATER,
                    _ => SOLID,
                };
                s.column[i] = biome;
                if let Some(cells) = &cells {
                    if let Some(b) = cells.get(lx as i32, y, lz as i32) {
                        s.band[i] = b;
                    }
                }
            }
        }
    }
    s
}

#[cfg(test)]
fn test_cols(req: &Request) -> Vec<Arc<Col>> {
    let deep = mc_core::deep_gen::DeepGenerator::new(req.seed, &req.gen.deep, mc_core::deep_gen::BOTTOM);
    let mut gen = None;
    (req.cx0()..req.cx0() + req.n).map(|cx| Arc::new(make_col(&req.gen, req.seed, &mut gen, &deep, cx, req.cz()))).collect()
}

/// Blocks the engine waits for in tests: runs a request to its slice.
#[cfg(test)]
fn run(e: &mut SideEngine, req: &Request) -> (Arc<Slice>, SideChange) {
    let change = e.update(req);
    let t = Instant::now();
    loop {
        if let Some(m) = e.poll().into_iter().next() {
            match m {
                Msg::Slice { slice, .. } => return (slice, change),
                Msg::Failed { text, .. } => panic!("the side view failed: {text}"),
            }
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(300), "the side view took too long");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::world::{ChunkSource, World};
    use mc_worldgen_config::{BandBiome, BandRule, WorldBounds};

    /// Tall hills with a band under y 0 and one from y 90 where the ground is at or over 70, plus a second rule that only parents
    /// match: plenty of cells of both kinds on any seed.
    fn banded() -> GenConfig {
        let mut c = GenConfig::default();
        c.terrain.max_height = 256;
        c.band_biomes = vec![BandBiome::deep_caverns(), BandBiome::frozen_peaks()];
        c.bands = vec![
            BandRule::deep_caverns(),
            BandRule { biome: "frozen_peaks".into(), below: None, above: Some(90), where_surface_above: Some(70), parents: Vec::new() },
        ];
        c
    }

    fn req(gen: &GenConfig, z: i32, x0: i32, n: i32) -> Request {
        Request { seed: 4242, gen: Arc::new(gen.clone()), z, x0, n }
    }

    #[test]
    fn the_side_view_reads_the_servers_biome_at() {
        let gen = banded();
        let r = req(&gen, 37, -32, 4);
        let mut e = SideEngine::new(2);
        let (slice, _) = run(&mut e, &r);
        assert_eq!((slice.width, slice.y_min), (64, -128));
        // the server: its own load path, a world that reaches down to -128
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(r.seed, WorldGeneratorType::Default, true, r.gen.clone())));
        world.seed_unpinned(r.seed);
        world.set_bounds(WorldBounds { min_y: -128, max_y: slice.y_max() });
        for cx in -2..2 {
            world.load_chunk(cx, 2);
        }
        let (mut bands, mut checked) = (0, 0);
        for x in slice.x0..slice.x0 + slice.width as i32 {
            for y in slice.y_min..slice.y_max() {
                let want = world.biome_at(x, y, 37).id;
                let got = i32::from(slice.biome_at(x, y).unwrap());
                assert_eq!(got, want, "biome at {x},{y}");
                bands += usize::from(want >= 40);
                checked += 1;
            }
        }
        assert_eq!(checked, 64 * 384);
        assert!(bands > 3000, "the config makes band cells ({bands})");
        // both band biomes are in the cut
        let ids: std::collections::BTreeSet<u8> = slice.band.iter().copied().filter(|&b| b != NO_CELL).collect();
        assert_eq!(ids, [40u8, 41].into_iter().collect());
    }

    /// WG-TALL-320: the cut through a 320 mountain holds solid blocks up to y 320 and above, column for column what the server generator makes.
    #[test]
    fn the_cut_shows_a_320_mountain_like_the_server() {
        let gen = crate::gen3d::mountain(480, 512);
        let r = req(&gen, 37, 0, 4);
        let mut e = SideEngine::new(2);
        let (slice, _) = run(&mut e, &r);
        assert_eq!(slice.y_max(), 512);
        let mut server = OverworldGenerator::with_config(r.seed, r.gen.clone());
        server.set_top(512);
        let mut best = 0;
        for ci in 0..4 {
            let raw = server.generate(ci, r.cz());
            let h = raw.blocks.len() / 256;
            for lx in 0..16usize {
                let col = &raw.blocks[(lx * 16 + r.z.rem_euclid(16) as usize) * h..][..h];
                let want = col.iter().rposition(|&b| !matches!(b, 0 | 8 | 9)).map_or(-1, |p| p as i32);
                let xi = ci as usize * 16 + lx;
                let got = (0..slice.y_max()).rev().find(|&y| slice.mat[slice.idx(xi, y)] == SOLID).unwrap_or(-1);
                assert_eq!(got, want, "column {xi}");
                best = best.max(got);
            }
        }
        assert!(best >= 320, "the highest solid block of the cut is y {best}");
    }

    #[test]
    fn the_cells_of_the_cut_are_the_generators_own() {
        // the same chunk through `generate()`: its band cells equal the ones the cut evaluates from the kept inputs
        let gen = banded();
        let r = req(&gen, 5, 0, 4);
        let cols = test_cols(&r);
        let mut g = OverworldGenerator::with_config(r.seed, r.gen.clone());
        g.set_top(preview_top(&r.gen));
        for (i, col) in cols.iter().enumerate() {
            let raw = g.generate(i as i32, r.cz());
            let mine = band_cells::evaluate(&r.gen, &col.columns, &col.surf, col.top);
            assert_eq!(raw.bands.as_deref().cloned(), mine, "chunk {i}");
            assert_eq!(raw.biomes, col.columns);
        }
    }

    #[test]
    fn rule_edits_reuse_the_chunks_and_a_terrain_edit_remakes_them() {
        let gen = banded();
        let mut e = SideEngine::new(2);
        let (a, c) = run(&mut e, &req(&gen, 5, 0, 4));
        assert_eq!(c, SideChange::Everything);
        assert_eq!(e.made(), 4);
        // the same request again: nothing to do
        assert_eq!(e.update(&req(&gen, 5, 0, 4)), SideChange::None);
        // a rule edit: the rows of the old rule vanish, nothing is generated
        let mut g2 = gen.clone();
        g2.bands[1].above = Some(150);
        let (b, c) = run(&mut e, &req(&g2, 5, 0, 4));
        assert_eq!(c, SideChange::Reuse);
        assert_eq!(e.made(), 4, "no chunk was made again");
        assert_eq!(a.mat, b.mat);
        let count = |s: &Slice, id: u8| s.band.iter().filter(|&&x| x == id).count();
        assert!(count(&b, 41) < count(&a, 41), "{} -> {}", count(&a, 41), count(&b, 41));
        assert_eq!(count(&a, 40), count(&b, 40));
        // a colour / spawn / title / decoration edit of a band biome changes nothing the cut holds: no job at all (the picture is
        // coloured from the document when it is drawn)
        let mut g3 = g2.clone();
        g3.band_biomes[1].colors.grass = 0x123456;
        g3.band_biomes[1].spawns.monsters.clear();
        g3.band_biomes[1].decorator.tree_attempts = 3.0;
        assert_eq!(e.update(&req(&g3, 5, 0, 4)), SideChange::None);
        assert!(!e.busy);
        assert_eq!(e.made(), 4);
        // moving the window by one chunk makes one chunk
        let (_, c) = run(&mut e, &req(&g3, 5, 16, 4));
        assert_eq!(c, SideChange::Reuse);
        assert_eq!(e.made(), 5);
        // a terrain edit remakes everything
        let mut g4 = g3.clone();
        g4.terrain.sea_level = 70;
        let (_, c) = run(&mut e, &req(&g4, 5, 16, 4));
        assert_eq!(c, SideChange::Everything);
        assert_eq!(e.made(), 9);
        // so does a band biome's surface block (the surface stage reads it)
        let mut g5 = g4.clone();
        g5.band_biomes[0].top_block = 3;
        let (_, c) = run(&mut e, &req(&g5, 5, 16, 4));
        assert_eq!(c, SideChange::Everything);
    }

    #[test]
    fn a_config_without_bands_has_no_cells_and_the_cut_is_the_column_biomes() {
        let gen = GenConfig::default();
        let mut e = SideEngine::new(2);
        let (s, _) = run(&mut e, &req(&gen, -3, -16, 4));
        assert!(s.band.iter().all(|&b| b == NO_CELL));
        // the deep band is air with the deep layer off? no: it is made from the seed (solid somewhere), the top is air
        assert!(s.mat.contains(&SOLID));
        assert_eq!(s.mat[s.idx(0, s.y_max() - 1)], AIR);
        // the cut's z is a negative row: its chunk is -1
        assert_eq!(req(&gen, -3, -16, 4).cz(), -1);
    }
}
