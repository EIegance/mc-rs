//! The far field's tiles (ST-REGEN, the data side of `farfeed.rs`): the terrain heights of the land around the camera, made cheaply.
//!
//! A clipmap texel sits at a world block that is a multiple of 8, so it always lies on a *corner column* of its chunk's density grid (the 5 x 17 x 5
//! grid has a column every 4 blocks). [`OverworldGenerator::corner_tops`] reads those columns' heights from the grid alone: exact at the corners
//! (the same numbers `build_terrain` leaves, tested against the 2D map's pass), no block array filled, no surface, no caves, and the gaps between the
//! corners are not computed at all (the GPU interpolates between texels). A tile is 16 columns of heights plus their 16 biome ids.
//!
//! The engine keeps tiles for chunks only where a clipmap level samples them (the coarse levels skip every other chunk: [`needed`]), makes the nearest
//! the camera first on a pool of worker threads, drops queued work the moment the wanted area moves or the inputs change (epochs), and keeps the old
//! tile on screen until its replacement arrives (an edit does not blank the far field).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::GenConfig;
use render_vk::studio::proj::{self, ClipLevel};

use crate::map::{palette_color, palette_of, ChunkRect, Custom, Spec};

/// The heights and biomes of a chunk's 4 x 4 corner columns (index `i | j << 2`: column `(4 i, 4 j)` of the chunk).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The highest stone block.
    pub ground: [u16; 16],
    /// The highest non-air block (the water surface over a sea).
    pub surface: [u16; 16],
    pub biome: [u8; 16],
}

impl Tile {
    /// The corner column at chunk-relative `(x, z)` (0..16): the exact one for a multiple of 4, else the nearest corner at or below it.
    pub fn index(x: i32, z: i32) -> usize {
        ((x.rem_euclid(16) >> 2) | (z.rem_euclid(16) >> 2) << 2) as usize
    }
}

/// The tile of chunk `(cx, cz)` from `gen`.
pub fn tile_of(gen: &mut OverworldGenerator, cx: i32, cz: i32) -> Tile {
    let (ground, surface) = gen.corner_tops(cx, cz);
    let ids = gen.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
    let mut biome = [0u8; 16];
    for j in 0..4usize {
        for i in 0..4usize {
            biome[i | j << 2] = ids[(i * 4) | (j * 4) << 4] as u8;
        }
    }
    Tile { ground, surface, biome }
}

/// Whether a clipmap level in `levels` samples chunk `(cx, cz)` outside the area a finer level covers (with a margin of one texel less than the
/// GPU's, so a texel the GPU draws is never missing). A level of spacing 8 samples every chunk; one of spacing `16 k` every `k`-th chunk in x and z.
pub fn needed(levels: &[ClipLevel], cx: i32, cz: i32) -> bool {
    let holes = proj::holes(levels, None, 1);
    needed_with(levels, &holes, cx, cz)
}

fn needed_with(levels: &[ClipLevel], holes: &[[i32; 4]], cx: i32, cz: i32) -> bool {
    let (x, z) = (cx * 16, cz * 16);
    levels.iter().zip(holes).enumerate().any(|(i, (l, h))| {
        let r = l.rect();
        let every = (l.spacing as i32 / 16).max(1);
        if x + 15 < r[0] || z + 15 < r[1] || x > r[2] || z > r[3] || cx % every != 0 || cz % every != 0 {
            return false;
        }
        // (inside the finer level's area: not drawn from this one; level 0 has no finer level)
        i == 0 || !(x >= h[0] && z >= h[1] && x + 15 <= h[2] && z + 15 <= h[3])
    })
}

/// Every chunk `levels` need, nearest `focus` (world x, z blocks) first.
pub fn needed_chunks(levels: &[ClipLevel], focus: [f32; 2]) -> Vec<(i32, i32)> {
    let Some(outer) = levels.last() else { return Vec::new() };
    let r = outer.rect();
    let holes = proj::holes(levels, None, 1);
    let mut v: Vec<(i32, i32)> = Vec::new();
    for cz in r[1].div_euclid(16)..=r[3].div_euclid(16) {
        for cx in r[0].div_euclid(16)..=r[2].div_euclid(16) {
            if needed_with(levels, &holes, cx, cz) {
                v.push((cx, cz));
            }
        }
    }
    let (fx, fz) = (focus[0] / 16.0 - 0.5, focus[1] / 16.0 - 0.5);
    v.sort_by(|a, b| {
        let d = |c: &(i32, i32)| (c.0 as f32 - fx).powi(2) + (c.1 as f32 - fz).powi(2);
        d(b).total_cmp(&d(a))
    });
    // (farthest first: the workers pop from the end)
    v
}

struct Queue {
    /// Chunks to make, farthest first (a worker pops the nearest from the end).
    items: Vec<(i32, i32)>,
    epoch: u64,
    spec: Option<Arc<Spec>>,
    stop: bool,
    /// Chunks a worker took and has not delivered.
    in_flight: usize,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    /// Tiles made (all epochs), for the tests and the bench.
    made: AtomicU64,
}

/// The far field's tile pool.
pub struct FarEngine {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<(u64, i32, i32, Tile)>,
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
        let shared = Arc::new(Shared { q: Mutex::new(Queue { items: Vec::new(), epoch: 0, spec: None, stop: false, in_flight: 0 }), cv: Condvar::new(), made: AtomicU64::new(0) });
        let workers = (0..threads.max(1))
            .map(|n| {
                let (shared, tx) = (shared.clone(), tx.clone());
                std::thread::Builder::new().name(format!("far-tiles-{n}")).spawn(move || worker(shared, tx)).expect("a far tile thread")
            })
            .collect();
        Self { shared, rx, workers, epoch: 0, spec_id: 0, tiles: HashMap::new(), palette: Vec::new(), asked: None, revision: 0 }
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
        items.retain(|c| self.tiles.get(c).is_none_or(|(e, _)| *e != self.epoch));
        // (a repeat of what is queued or in flight is harmless: a tile that arrives twice is stored twice)
        let mut q = self.shared.q.lock().unwrap();
        q.items = items;
        drop(q);
        self.shared.cv.notify_all();
        // keep memory bounded: tiles far outside what is wanted go
        if self.tiles.len() > 400_000 {
            let keep: std::collections::HashSet<(i32, i32)> = needed_chunks(levels, focus).into_iter().collect();
            self.tiles.retain(|c, _| keep.contains(c));
        }
    }

    /// Takes delivered tiles. Returns how many were stored (of the current epoch).
    pub fn poll(&mut self) -> usize {
        let mut n = 0;
        while let Ok((e, cx, cz, t)) = self.rx.try_recv() {
            if e == self.epoch {
                self.tiles.insert((cx, cz), (e, t));
                n += 1;
            }
        }
        if n > 0 {
            self.revision += 1;
        }
        n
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

    pub fn tiles_made(&self) -> u64 {
        self.shared.made.load(Ordering::Relaxed)
    }

    /// The chunk rectangle a level spans.
    pub fn level_rect(l: &ClipLevel) -> ChunkRect {
        let r = l.rect();
        ChunkRect { x0: r[0].div_euclid(16), z0: r[1].div_euclid(16), x1: r[2].div_euclid(16), z1: r[3].div_euclid(16) }
    }
}

fn worker(shared: Arc<Shared>, tx: mpsc::Sender<(u64, i32, i32, Tile)>) {
    let mut gen: Option<(u64, OverworldGenerator)> = None;
    loop {
        let (epoch, spec, cx, cz) = {
            let mut q = shared.q.lock().unwrap();
            loop {
                if q.stop {
                    return;
                }
                if q.spec.is_some() {
                    if let Some(c) = q.items.pop() {
                        q.in_flight += 1;
                        break (q.epoch, q.spec.clone().unwrap(), c.0, c.1);
                    }
                }
                q = shared.cv.wait(q).unwrap();
            }
        };
        if gen.as_ref().is_none_or(|(id, _)| *id != spec.id) {
            gen = Some((spec.id, crate::map::new_generator(&spec)));
        }
        let t = tile_of(&mut gen.as_mut().unwrap().1, cx, cz);
        shared.made.fetch_add(1, Ordering::Relaxed);
        // (delivered first, then no longer in flight: `pending() == 0` means every tile is in the channel)
        let _ = tx.send((epoch, cx, cz, t));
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
            let t = tile_of(&mut a, cx, cz);
            let cols = sample_heights(&mut b, cx, cz, &mut scratch);
            for j in 0..4 {
                for i in 0..4 {
                    let col = (i * 4) | (j * 4) << 4;
                    assert_eq!((t.ground[i | j << 2], t.surface[i | j << 2]), (cols.ground[col], cols.surface[col]), "chunk {cx},{cz} corner {i},{j}");
                }
            }
            let ids = crate::map::sample_biomes(&mut b, cx, cz);
            for j in 0..4 {
                for i in 0..4 {
                    assert_eq!(t.biome[i | j << 2], ids[(i * 4) | (j * 4) << 4]);
                }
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
    fn corner_heights_follow_a_changed_sea_level() {
        let mut gen = GenConfig::default();
        gen.terrain.sea_level = 90;
        assert_tiles_match_the_filled_terrain(&spec(5, gen), &[(0, 0), (3, -2), (-9, 4), (20, 20)]);
    }

    #[test]
    fn a_coarse_level_needs_every_other_chunk_and_not_the_area_a_finer_level_covers() {
        let lv = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 2);
        // level 1 (spacing 16) reaches 1024 blocks each way from the middle: a chunk 45 chunks out is only in it; level 0 spans +-512
        assert!(needed(&lv, 45, 0) && needed(&lv, 45, 3));
        assert!(needed(&lv, 3, 5), "level 0 samples every chunk of its rectangle");
        let one = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, 3);
        // level 2 has spacing 32: an odd chunk beyond level 1's rectangle is never sampled
        assert!(!needed(&one, 101, 100), "odd chunks are skipped by the coarsest level");
        assert!(needed(&one, 100, 100));
        let all = needed_chunks(&one, [0.0, 0.0]);
        assert!(all.len() < 65_000, "{}", all.len());
        // nearest the focus last in the list (the workers pop from the end)
        let last = *all.last().unwrap();
        assert!(last.0.abs() <= 1 && last.1.abs() <= 1, "{last:?}");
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
        assert!(e.tile(0, 0).unwrap().surface.iter().all(|&s| s >= 69));
    }
}
