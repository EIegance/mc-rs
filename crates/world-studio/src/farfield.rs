//! The far field's tiles (ST-REGEN, the data side of `farfeed.rs`): the terrain heights of the land around the camera, made cheaply.
//!
//! A clipmap texel sits at a world block that is a multiple of 8, so it always lies on a *corner column* of its chunk's density grid (the 5 x 17 x 5
//! grid has a column every 4 blocks). [`OverworldGenerator::corner_tops`] reads those columns' heights from the grid alone: exact at the corners
//! (the same numbers `build_terrain` leaves, tested against the 2D map's pass), no block array filled, no surface, no caves, and the gaps between the
//! corners are not computed at all (the GPU interpolates between texels). A tile holds the corner columns a clipmap level samples: the 4 columns 8 blocks
//! apart for the finest level, only the chunk's first column for a coarser one, each evaluated as one density column of its own
//! ([`OverworldGenerator::corner_tops_cols`]) instead of the grid's 25.
//!
//! The engine keeps tiles for chunks only where a clipmap level samples them (the coarse levels skip every other chunk: [`needed`]), makes the nearest
//! the camera first on a pool of worker threads, drops queued work the moment the wanted area moves or the inputs change (epochs), and keeps the old
//! tile on screen until its replacement arrives (an edit does not blank the far field).

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Condvar, Mutex};

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::GenConfig;
use render_vk::studio::proj::{self, ClipLevel};

use crate::map::{palette_color, palette_of, Custom, Spec};

/// The heights and biomes of a chunk's 4 x 4 corner columns (index `i | j << 2`: column `(4 i, 4 j)` of the chunk).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The highest stone block.
    pub ground: [u16; 16],
    /// The highest non-air block (the water surface over a sea).
    pub surface: [u16; 16],
    pub biome: [u8; 16],
    /// Bit `i | j << 2` set: that corner column was made (the others hold 0).
    pub have: u16,
}

impl Tile {
    /// Whether the 4 columns 8 blocks apart are all there (a finer level's tile).
    pub fn fine(&self) -> bool {
        self.have.count_ones() > 1
    }

    pub fn has(&self, index: usize) -> bool {
        self.have >> index & 1 == 1
    }

    /// The corner column at chunk-relative `(x, z)` (0..16): the exact one for a multiple of 4, else the nearest corner at or below it.
    pub fn index(x: i32, z: i32) -> usize {
        ((x.rem_euclid(16) >> 2) | (z.rem_euclid(16) >> 2) << 2) as usize
    }
}

/// The tile of chunk `(cx, cz)` from `gen`: with `fine` the 4 corner columns at 0 and 8 blocks (a level of spacing 8 samples those), else the first
/// column only (a coarser level: its texels are multiples of 16).
pub fn tile_of(gen: &mut OverworldGenerator, cx: i32, cz: i32, fine: bool) -> Tile {
    let cols: &[(i32, i32)] = if fine { &[(0, 0), (2, 0), (0, 2), (2, 2)] } else { &[(0, 0)] };
    let mut t = Tile { ground: [0; 16], surface: [0; 16], biome: [0; 16], have: 0 };
    match gen.corner_tops_cols(cx, cz, cols) {
        Some(tops) => {
            for (&(i, j), (g, s)) in cols.iter().zip(tops) {
                let n = (i | j << 2) as usize;
                (t.ground[n], t.surface[n]) = (g, s);
                t.have |= 1 << n;
            }
        }
        None => {
            // (this config's terrain reads more than the column: the whole grid)
            (t.ground, t.surface) = gen.corner_tops(cx, cz);
            t.have = 0xFFFF;
        }
    }
    let w: i32 = if t.have == 0xFFFF { 13 } else if fine { 9 } else { 1 };
    let ids = gen.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), w, w);
    for n in 0..16usize {
        let (i, j) = ((n & 3) as i32, (n >> 2) as i32);
        if t.has(n) && 4 * i < w && 4 * j < w {
            t.biome[n] = ids[(4 * i + 4 * j * w) as usize] as u8;
        }
    }
    t
}

/// Whether a clipmap level in `levels` samples chunk `(cx, cz)` outside the area a finer level covers (with a margin of one texel less than the
/// GPU's, so a texel the GPU draws is never missing): `Some(fine)`, `fine` when a level of spacing 8 does (it samples 4 columns of the chunk). A level of
/// spacing 8 samples every chunk; one of spacing `16 k` every `k`-th chunk in x and z.
#[cfg(test)]
pub fn needed(levels: &[ClipLevel], cx: i32, cz: i32) -> Option<bool> {
    let holes = proj::holes(levels, None, 1);
    need(levels, &holes, cx, cz)
}

fn need(levels: &[ClipLevel], holes: &[[i32; 4]], cx: i32, cz: i32) -> Option<bool> {
    let (x, z) = (cx * 16, cz * 16);
    let mut any = false;
    let mut fine = false;
    for (i, (l, h)) in levels.iter().zip(holes).enumerate() {
        let r = l.rect();
        let every = (l.spacing as i32 / 16).max(1);
        if x + 15 < r[0] || z + 15 < r[1] || x > r[2] || z > r[3] || cx % every != 0 || cz % every != 0 {
            continue;
        }
        // (inside the finer level's area: not drawn from this one; level 0 has no finer level)
        if i == 0 || !(x >= h[0] && z >= h[1] && x + 15 <= h[2] && z + 15 <= h[3]) {
            any = true;
            fine |= l.spacing < 16;
        }
    }
    any.then_some(fine)
}

/// Every chunk `levels` need (and whether the fine columns), nearest `focus` (world x, z blocks) first... in the order the workers pop: nearest last.
pub fn needed_chunks(levels: &[ClipLevel], focus: [f32; 2]) -> Vec<(i32, i32, bool)> {
    let Some(outer) = levels.last() else { return Vec::new() };
    let r = outer.rect();
    let holes = proj::holes(levels, None, 1);
    let mut v: Vec<(i32, i32, bool)> = Vec::new();
    for cz in r[1].div_euclid(16)..=r[3].div_euclid(16) {
        for cx in r[0].div_euclid(16)..=r[2].div_euclid(16) {
            if let Some(fine) = need(levels, &holes, cx, cz) {
                v.push((cx, cz, fine));
            }
        }
    }
    let (fx, fz) = (focus[0] / 16.0 - 0.5, focus[1] / 16.0 - 0.5);
    v.sort_by(|a, b| {
        let d = |c: &(i32, i32, bool)| (c.0 as f32 - fx).powi(2) + (c.1 as f32 - fz).powi(2);
        d(b).total_cmp(&d(a))
    });
    // (farthest first: the workers pop from the end)
    v
}

/// A delivered tile, or the epoch and text of a generator that panicked.
type Delivered = Result<(u64, i32, i32, Tile), (u64, String)>;

/// The seed that makes the test generator panic (a test seam only).
#[cfg(test)]
pub const PANIC_SEED: i64 = -0x05ee_dbad;

struct Queue {
    /// Chunks to make, farthest first (a worker pops the nearest from the end).
    items: Vec<(i32, i32, bool)>,
    epoch: u64,
    spec: Option<Arc<Spec>>,
    stop: bool,
    /// Chunks a worker took and has not delivered.
    in_flight: usize,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
}

/// The far field's tile pool.
pub struct FarEngine {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<Delivered>,
    /// The text of the last generator panic of the current epoch (see [`FarEngine::error`]).
    error: Option<String>,
    workers: Vec<std::thread::JoinHandle<()>>,
    epoch: u64,
    spec_id: u64,
    /// Tiles with the epoch they were made in; an older epoch is shown until its replacement arrives.
    tiles: HashMap<(i32, i32), (u64, Tile)>,
    palette: Vec<Custom>,
    /// What was last asked for: the wanted levels' signature and the epoch.
    asked: Option<(Vec<ClipLevel>, u64)>,
    /// Bumped when a tile arrives (the feed rebuilds its levels when it changed).
    pub revision: u64,
}

impl FarEngine {
    pub fn new(threads: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared { q: Mutex::new(Queue { items: Vec::new(), epoch: 0, spec: None, stop: false, in_flight: 0 }), cv: Condvar::new() });
        let workers = (0..threads.max(1))
            .map(|n| {
                let (shared, tx) = (shared.clone(), tx.clone());
                std::thread::Builder::new().name(format!("far-tiles-{n}")).spawn(move || worker(shared, tx)).expect("a far tile thread")
            })
            .collect();
        Self { shared, rx, workers, error: None, epoch: 0, spec_id: 0, tiles: HashMap::new(), palette: Vec::new(), asked: None, revision: 0 }
    }

    /// Half the cores (the preview's own generation gets the rest), at least one.
    pub fn default_threads() -> usize {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).div_ceil(2).clamp(1, 8)
    }

    /// New generator inputs: queued work is dropped and every tile is stale (shown until its replacement arrives).
    pub fn set_inputs(&mut self, seed: i64, gen: &GenConfig) {
        self.epoch += 1;
        self.spec_id += 1;
        self.palette = palette_of(gen);
        self.asked = None;
        self.error = None;
        let spec = Arc::new(Spec { id: self.spec_id, seed, gen: Arc::new(gen.clone()) });
        let mut q = self.shared.q.lock().unwrap();
        q.items.clear();
        q.epoch = self.epoch;
        q.spec = Some(spec);
    }

    /// Asks for the chunks `levels` need around `focus` that are not made yet in this epoch (nearest first). Cheap to call every frame: a repeat of the
    /// same levels does nothing.
    pub fn want(&mut self, levels: &[ClipLevel], focus: [f32; 2]) {
        if self.asked.as_ref().is_some_and(|(l, e)| l == levels && *e == self.epoch) {
            return;
        }
        self.asked = Some((levels.to_vec(), self.epoch));
        let mut items = needed_chunks(levels, focus);
        items.retain(|&(cx, cz, fine)| self.tiles.get(&(cx, cz)).is_none_or(|(e, t)| *e != self.epoch || (fine && !t.fine())));
        // (a repeat of what is queued or in flight is harmless: a tile that arrives twice is stored twice)
        let mut q = self.shared.q.lock().unwrap();
        q.items = items;
        drop(q);
        self.shared.cv.notify_all();
        // keep memory bounded: tiles far outside what is wanted go
        if self.tiles.len() > 400_000 {
            let keep: std::collections::HashSet<(i32, i32)> = needed_chunks(levels, focus).into_iter().map(|c| (c.0, c.1)).collect();
            self.tiles.retain(|c, _| keep.contains(c));
        }
    }

    /// Takes delivered tiles. Returns how many were stored (of the current epoch).
    pub fn poll(&mut self) -> usize {
        let mut n = 0;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Ok((e, cx, cz, t)) => {
                    if e == self.epoch {
                        self.tiles.insert((cx, cz), (e, t));
                        n += 1;
                    }
                }
                Err((e, text)) => {
                    if e == self.epoch {
                        self.error = Some(text);
                    }
                }
            }
        }
        if n > 0 {
            self.revision += 1;
        }
        n
    }

    /// The generator's panic of the current inputs, if one happened (the tiles it failed on are simply missing).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Chunks still queued or being made.
    pub fn pending(&self) -> usize {
        let q = self.shared.q.lock().unwrap();
        q.items.len() + q.in_flight
    }

    /// The tile of a chunk (current or stale), if there is one.
    pub fn tile(&self, cx: i32, cz: i32) -> Option<&Tile> {
        self.tiles.get(&(cx, cz)).map(|(_, t)| t)
    }

    /// The map colour of a biome id of the inputs last given.
    pub fn color(&self, id: u8) -> [u8; 3] {
        palette_color(&self.palette, id)
    }

    /// Tiles of the current epoch.
    pub fn fresh(&self) -> usize {
        self.tiles.values().filter(|(e, _)| *e == self.epoch).count()
    }

}

fn worker(shared: Arc<Shared>, tx: mpsc::Sender<Delivered>) {
    let mut gen: Option<(u64, OverworldGenerator)> = None;
    loop {
        let (epoch, spec, cx, cz, fine) = {
            let mut q = shared.q.lock().unwrap();
            loop {
                if q.stop {
                    return;
                }
                if q.spec.is_some() {
                    if let Some(c) = q.items.pop() {
                        q.in_flight += 1;
                        break (q.epoch, q.spec.clone().unwrap(), c.0, c.1, c.2);
                    }
                }
                q = shared.cv.wait(q).unwrap();
            }
        };
        // a panicking generator is caught: its chunk is reported as an error and the worker lives on (an uncaught one would
        // leave the chunk in flight for good, so `pending()` never reached 0)
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(test)]
            if spec.seed == PANIC_SEED {
                panic!("the test generator panicked");
            }
            if gen.as_ref().is_none_or(|(id, _)| *id != spec.id) {
                gen = Some((spec.id, crate::map::new_generator(&spec)));
            }
            tile_of(&mut gen.as_mut().unwrap().1, cx, cz, fine)
        }));
        let msg = match made {
            Ok(t) => Ok((epoch, cx, cz, t)),
            Err(e) => {
                gen = None;
                let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()));
                Err((epoch, text.unwrap_or_else(|| "the generator panicked".into())))
            }
        };
        // (delivered first, then no longer in flight: `pending() == 0` means every tile is in the channel)
        let _ = tx.send(msg);
        let mut q = shared.q.lock().unwrap();
        q.in_flight = q.in_flight.saturating_sub(1);
    }
}

impl Drop for FarEngine {
    fn drop(&mut self) {
        self.shared.q.lock().unwrap().stop = true;
        self.shared.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{sample_heights, Spec};
    use std::time::{Duration, Instant};

    fn spec(seed: i64, gen: GenConfig) -> Spec {
        Spec { id: 1, seed, gen: Arc::new(gen) }
    }

    /// A tile's heights equal the 2D map's terrain pass (`build_terrain` filled, then the column tops) at every one of the 16 corner columns.
    fn assert_tiles_match_the_filled_terrain(sp: &Spec, chunks: &[(i32, i32)]) {
        let mut a = crate::map::new_generator(sp);
        let mut b = crate::map::new_generator(sp);
        let mut scratch = Vec::new();
        for &(cx, cz) in chunks {
            let cols = sample_heights(&mut b, cx, cz, &mut scratch);
            let ids = crate::map::sample_biomes(&mut b, cx, cz);
            // (a fine tile: the 4 columns 8 blocks apart; a coarse one: the first; both are the filled terrain's numbers there)
            for fine in [true, false] {
                let t = tile_of(&mut a, cx, cz, fine);
                assert_eq!(t.fine(), fine);
                let mut checked = 0;
                for j in 0..4 {
                    for i in 0..4 {
                        if !t.has(i | j << 2) {
                            continue;
                        }
                        let col = (i * 4) | (j * 4) << 4;
                        assert_eq!((t.ground[i | j << 2], t.surface[i | j << 2]), (cols.ground[col], cols.surface[col]), "chunk {cx},{cz} corner {i},{j} fine {fine}");
                        assert_eq!(t.biome[i | j << 2], ids[col], "biome of chunk {cx},{cz} corner {i},{j}");
                        checked += 1;
                    }
                }
                assert_eq!(checked, if t.have == 0xFFFF { 16 } else if fine { 4 } else { 1 });
            }
        }
    }

    #[test]
    fn corner_heights_equal_the_filled_terrain_of_the_vanilla_generator() {
        let chunks: Vec<(i32, i32)> = (-6..6).flat_map(|z| (-6..6).map(move |x| (x * 7, z * 5 - 3))).collect();
        assert_tiles_match_the_filled_terrain(&spec(4242, GenConfig::default()), &chunks);
        assert_tiles_match_the_filled_terrain(&spec(-99, GenConfig::default()), &chunks[..40]);
    }

    #[test]
    fn corner_heights_equal_the_filled_terrain_of_a_tall_world() {
        // (a 512-high world with a 480 mountain: the early-out rows, the water fill, the heights above y 128)
        let chunks: Vec<(i32, i32)> = (0..6).flat_map(|z| (0..6).map(move |x| (x, z))).collect();
        assert_tiles_match_the_filled_terrain(&spec(7, crate::gen3d::mountain(480, 512)), &chunks);
    }

    #[test]
    fn corner_heights_equal_the_filled_terrain_of_a_shaped_biome() {
        // (a biome with terraces and a ridged term inside a forced disc: the column's own biome blend, the shaping terms)
        let chunks: Vec<(i32, i32)> = (0..8).flat_map(|z| (0..8).map(move |x| (x, z))).collect();
        assert_tiles_match_the_filled_terrain(&spec(12, crate::regen_bench::disc_config(8, 40)), &chunks);
    }

    #[test]
    fn corner_heights_follow_a_changed_sea_level() {
        let mut gen = GenConfig::default();
        gen.terrain.sea_level = 90;
        assert_tiles_match_the_filled_terrain(&spec(5, gen), &[(0, 0), (3, -2), (-9, 4), (20, 20)]);
    }

    #[test]
    fn a_coarse_level_needs_every_other_chunk_and_not_the_area_a_finer_level_covers() {
        let lv = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 2);
        // level 1 (spacing 16) reaches 1024 blocks each way from the middle: a chunk 45 chunks out is only in it; level 0 spans +-512
        assert!(needed(&lv, 45, 0).is_some() && needed(&lv, 45, 3).is_some());
        assert_eq!(needed(&lv, 45, 0), Some(false), "level 1 (spacing 16) needs the first column only");
        assert_eq!(needed(&lv, 3, 5), Some(true), "level 0 samples every chunk of its rectangle: 4 columns");
        let one = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 3);
        // level 2 has spacing 32: an odd chunk beyond level 1's rectangle is never sampled
        assert!(needed(&one, 101, 100).is_none(), "odd chunks are skipped by the coarsest level");
        assert!(needed(&one, 100, 100).is_some());
        let all = needed_chunks(&one, [0.0, 0.0]);
        assert!(all.len() < 65_000, "{}", all.len());
        // nearest the focus last in the list (the workers pop from the end)
        let last = *all.last().unwrap();
        assert!(last.0.abs() <= 1 && last.1.abs() <= 1 && last.2, "{last:?}");
    }

    #[test]
    fn a_generator_that_panics_ends_its_tiles_and_shows_the_error() {
        let mut e = FarEngine::new(2);
        let gen = GenConfig::default();
        e.set_inputs(PANIC_SEED, &gen);
        let lv = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 1);
        e.want(&lv, [0.0, 0.0]);
        let t0 = Instant::now();
        while (e.pending() > 0 || e.error().is_none()) && t0.elapsed() < Duration::from_secs(60) {
            e.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        e.poll();
        assert_eq!(e.pending(), 0, "every chunk is answered, even the failed ones");
        assert_eq!(e.error(), Some("the test generator panicked"));
        assert_eq!(e.fresh(), 0);
        // new inputs clear the error
        e.set_inputs(11, &gen);
        assert!(e.error().is_none());
    }

    #[test]
    fn the_engine_makes_the_wanted_tiles_nearest_first_and_a_new_input_keeps_the_old_ones_visible() {
        let mut e = FarEngine::new(3);
        let gen = GenConfig::default();
        e.set_inputs(11, &gen);
        let lv = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 1);
        e.want(&lv, [0.0, 0.0]);
        let t0 = Instant::now();
        while e.pending() > 0 && t0.elapsed() < Duration::from_secs(60) {
            e.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        e.poll();
        assert_eq!(e.pending(), 0);
        let n = needed_chunks(&lv, [0.0, 0.0]).len();
        assert_eq!(e.fresh(), n);
        // new inputs: queued work gone, tiles stale but still there
        let before = *e.tile(0, 0).unwrap();
        let mut gen2 = gen.clone();
        gen2.terrain.sea_level = 70;
        e.set_inputs(11, &gen2);
        assert_eq!(e.fresh(), 0);
        assert_eq!(e.tile(0, 0), Some(&before), "the old tile is still shown");
        e.want(&lv, [0.0, 0.0]);
        let t0 = Instant::now();
        while e.fresh() < n && t0.elapsed() < Duration::from_secs(60) {
            e.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(e.fresh(), n);
        // sea level 70 puts water over what was ground 62..69
        let t = e.tile(0, 0).unwrap();
        assert!((0..16).filter(|&n| t.has(n)).all(|n| t.surface[n] >= 69));
    }
}
