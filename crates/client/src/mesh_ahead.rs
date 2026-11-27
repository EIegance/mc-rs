//! Chunk meshes made ahead on worker threads, used only when they are provably the mesh the main thread would make
//! (the performance layer, feature `perf-layer`; PERF.md round 6, D227).
//!
//! `RenderChunk.compile` of a section reads the blocks, metadata, light, height maps and biomes of its 3 x 3 columns,
//! within one section below and above it. A [`MeshInput`] is a copy of exactly that part of the world: the 9 columns
//! (present or not), their height maps and biomes, and their sections `sy - 1 ..= sy + 1`. A worker meshes the section
//! from the copy through the same code (`render_world::compile_chunk_in` over a bounded `ChunkMapView`); a read that
//! the copy cannot answer as the world would (another column, another section) is flagged and the result is thrown
//! away.
//!
//! When `MeshQueue::take_next` picks a section (vanilla's `compileChunks`, unchanged: the same sections in the same
//! order in the same frame), the main thread uses a worker's mesh only if
//! - it was made with the same settings (atlas, colour maps, fancy graphics, ambient occlusion, sky), and
//! - no read escaped the copy, and
//! - the copy equals the world now ([`MeshInput::matches`]: every column's presence, height map and biomes, every
//!   copied section's presence and arrays). HZ-1: a column whose revision (`Chunk::rev`, `LightChunk::rev`: bumped by every write the
//!   world's chunk map allows) is the one the copy was made at is equal without looking at its ~10 KB sections; only a column whose
//!   revision moved is compared as before, so a refusal is exactly what it was.
//!
//! The mesh is a pure function of what it read, and what it read equals the world now, so it is the mesh
//! `compile_chunk` would make now, byte for byte. Otherwise the section is meshed inline, as without the layer.
//! Which sections are made ahead (the next picks by `DirtyChunkSorter`'s order) is only a guess; a wrong guess costs
//! a worker's time and nothing else. Uploads (`glNewList`) stay on the main thread, in the picks' order.

use crate::atlas::Atlas;
use crate::block_renderer::ViewBound;
use crate::mesh_queue::{Key, MeshQueue};
use crate::render_world::{self, Colormaps, CompiledChunk};
use crate::terrain_sink::SectionPreparer;
use mc_core::chunk::{Chunk, Section};
use mc_core::perf::pool::Pool;
use mc_core::pos_hash::ChunkMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

// SOD-12 (docs/research/SODIUM_PLAN.md): how the guesses are made. None of it changes which section is meshed in which frame or what a mesh holds.
// The bench (`ahead_bench`) flips them to compare; they are on in the game.

/// The clone cache: the nine columns of a copy are snapshots shared with the copies of the neighbouring sections ([`ColumnCache`]), not cloned again for each.
static CLONE_CACHE: AtomicBool = AtomicBool::new(true);
/// The depth of the guesses follows the sections the last frames picked ([`MeshAhead::depth`]), not a fixed four per worker.
static ADAPTIVE_DEPTH: AtomicBool = AtomicBool::new(true);
/// The most jobs per worker that may be queued or running.
const MAX_DEPTH: usize = 16;

use crate::mesh_rev::{count_rev, cross_check, rev_agrees, use_rev};

#[cfg(test)]
pub fn set_options(clone_cache: bool, adaptive_depth: bool) {
    CLONE_CACHE.store(clone_cache, Ordering::Relaxed);
    ADAPTIVE_DEPTH.store(adaptive_depth, Ordering::Relaxed);
}

/// What a mesh depends on besides the world.
#[derive(Clone)]
pub struct MeshEnv {
    pub atlas: Arc<Atlas>,
    pub colors: Arc<Colormaps>,
    pub fancy: bool,
    pub ao: i32,
    pub has_sky: bool,
    /// The sink's converter (the native terrain's compact vertices), run on the worker that made the mesh.
    pub preparer: Option<Arc<dyn SectionPreparer>>,
    /// PERF-STREAM: the renderer's opaque-texel map (None: no occlusion culling): the worker makes the section's culling facts too
    /// (`render_world::PreCull`, used only where the renderer still has this map).
    pub opaque: Option<Arc<crate::occlusion::OpaqueMap>>,
}

impl MeshEnv {
    fn same(&self, o: &MeshEnv) -> bool {
        Arc::ptr_eq(&self.atlas, &o.atlas) && Arc::ptr_eq(&self.colors, &o.colors) && self.fancy == o.fancy && self.ao == o.ao && self.has_sky == o.has_sky
    }
}

/// The part of the world a section's mesh reads (see the module docs).
pub struct MeshInput {
    key: Key,
    lo: i32,
    hi: i32,
    /// The window's columns that are there (index `(dz + 1) * 3 + dx + 1`): snapshots holding at least the copied sections `lo..=hi`, the height
    /// map and the biomes (the cache's snapshots hold every section; the reads outside `lo..=hi` are flagged all the same).
    cols: [Option<Arc<Snap>>; 9],
    /// The client relight's light of the same window (`None`: the option was off).
    light: Option<crate::client_light::LightMap>,
}

/// A copy of a column, never changed after it is made; shared by the copies that need it.
pub struct Snap(Chunk);

// SAFETY: a `Chunk` is not `Sync` only because of `Cell`s inside the lists of its block entities (and the like); a snapshot is `Chunk::empty` plus
// clones of the sections, the height map and the biomes, so it holds none, and nothing changes it after `snapshot`: the threads only read its plain
// arrays (the mesher through `Chunk::get_block` / `has_sky_access_at`, the main thread in `MeshInput::matches`).
unsafe impl Sync for Snap {}

/// The columns copied for the nearby guesses, kept while the sections they hold may be asked for again (Sodium's clone cache; SOD-1 left it for this
/// slice). A section's copy reads 3 x 3 columns, so the copies of the sections beside it, above it and below it need nearly the same data: this
/// clones each column once (all its sections), not once for each copy. Least recently used out beyond [`ColumnCache::CAP`].
///
/// A snapshot is dropped when a section of its column is marked (`MeshAhead::forget`), so a column that changed is copied again. The check that
/// decides whether a mesh is used ([`MeshInput::matches`]) compares the copy with the world, so a stale snapshot could only cost a mesh.
pub struct ColumnCache {
    cols: ChunkMap<(Arc<Snap>, u64)>,
    clock: u64,
    /// Counters for the bench: columns copied, columns reused.
    pub copied: u64,
    pub reused: u64,
    /// P-1: the figures of the frame in progress (columns copied, sections they held, columns reused); [`MeshAhead::take_snap_figures`].
    frame: [u64; 3],
}

impl ColumnCache {
    /// Columns kept (about 150 KB each): the guesses lie within a few columns of each other, 9 of them per copy.
    const CAP: usize = 256;

    pub fn new() -> Self {
        Self { cols: ChunkMap::default(), clock: 0, copied: 0, reused: 0, frame: [0; 3] }
    }

    /// The snapshot of the live column `c` at `pos`: the cached one or a new one.
    fn column(&mut self, pos: (i32, i32), c: &Chunk) -> Arc<Snap> {
        self.clock += 1;
        // (DIMS-PANIC: a copy is reused only for the very column it was made from: another world's column at the same position has another revision)
        if let Some((a, used)) = self.cols.get_mut(&pos).filter(|(a, _)| a.0.rev == c.rev) {
            *used = self.clock;
            self.reused += 1;
            self.frame[2] += 1;
            return a.clone();
        }
        self.copied += 1;
        if self.cols.len() >= Self::CAP {
            if let Some(&old) = self.cols.iter().min_by_key(|(_, (_, used))| *used).map(|(k, _)| k) {
                self.cols.remove(&old);
            }
        }
        let b = c.bounds();
        let a = Arc::new(Snap(snapshot(c, b.min_section(), b.max_section() - 1)));
        self.frame[0] += 1;
        self.frame[1] += (b.min_section()..b.max_section()).filter(|s| c.section_at(s.wrapping_mul(16)).is_some()).count() as u64;
        self.cols.insert(pos, (a.clone(), self.clock));
        a
    }

    /// Forgets the snapshot of a column (its data changed).
    pub fn invalidate(&mut self, pos: (i32, i32)) {
        self.cols.remove(&pos);
    }

    pub fn clear(&mut self) {
        self.cols.clear();
    }

    /// Columns held now (the bench).
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.cols.len()
    }
}

/// The copy of a column `MeshInput` needs: the sections `lo..=hi`, the height map and the biomes (a `Chunk::empty` otherwise).
fn snapshot(c: &Chunk, lo: i32, hi: i32) -> Chunk {
    let mut t = Chunk::empty(c.x, c.z);
    // (WG-D6: a column of a world with bands has bands in its copy too)
    t.adopt_bounds(c.bounds());
    for s in lo..=hi {
        if (0..16).contains(&s) {
            t.sections[s as usize] = c.sections[s as usize].clone();
        } else if let (Some(sec), Some(ext)) = (c.section_at(s.wrapping_mul(16)), t.ext.as_mut()) {
            ext.insert_generated(s, sec.clone());
        }
    }
    t.height_map = c.height_map.clone();
    t.biomes = c.biomes.clone();
    // (WG-E2: the 3D biome cells the tints read)
    t.biome3d = c.biome3d.clone();
    // (`bp_dust_dots`: the cross dust the mesh draws)
    t.dust_cross = c.dust_cross.clone();
    // (HZ-1: the revision the copy shows)
    t.rev = c.rev;
    t
}

/// Whether the copy `t` of a column holds what the live column `c` holds, in everything a mesh reads (sections `lo..=hi`).
fn column_equal(t: &Chunk, c: &Chunk, lo: i32, hi: i32) -> bool {
    t.height_map == c.height_map && t.biomes == c.biomes && t.biome3d == c.biome3d && t.dust_cross == c.dust_cross && (lo..=hi).all(|s| same_section(t.section_at(s.wrapping_mul(16)), c.section_at(s.wrapping_mul(16))))
}

fn same_section(a: Option<&Section>, b: Option<&Section>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.blocks == b.blocks && a.add == b.add && a.data == b.data && a.block_light == b.block_light && a.sky_light == b.sky_light,
        _ => false,
    }
}

impl MeshInput {
    /// The copy for section `key` of the world `live`.
    pub fn capture(live: &ChunkMap<Chunk>, key: Key, cache: &mut ColumnCache) -> Self {
        let (cx, sy, cz) = key;
        // (WG-D6: the sections of the world's column, the centre chunk's bounds: 0..=15 for vanilla bounds)
        let b = live.get(&(cx, cz)).map_or(mc_core::worldgen_ext::WorldBounds::VANILLA, |c| c.bounds());
        let (lo, hi) = ((sy - 1).max(b.min_section()), (sy + 1).min(b.max_section() - 1));
        let shared = CLONE_CACHE.load(Ordering::Relaxed);
        let mut cols: [Option<Arc<Snap>>; 9] = Default::default();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let pos = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                if let Some(c) = live.get(&pos) {
                    cols[((dz + 1) * 3 + dx + 1) as usize] = Some(if shared { cache.column(pos, c) } else { Arc::new(Snap(snapshot(c, lo, hi))) });
                }
            }
        }
        Self { key, lo, hi, cols, light: crate::client_light::window(cx, cz, lo, hi) }
    }

    /// The window's columns as the mesher takes them.
    fn window(&self) -> [Option<&Chunk>; 9] {
        std::array::from_fn(|i| self.cols[i].as_ref().map(|s| &s.0))
    }

    /// Whether the copy still equals the world `live` (everything the mesh may read).
    pub fn matches(&self, live: &ChunkMap<Chunk>) -> bool {
        self.matches_with(live, cross_check())
    }

    /// [`MeshInput::matches`], with `check`: compare the columns of equal revision with the data too (a disagreement is a violation).
    pub fn matches_with(&self, live: &ChunkMap<Chunk>, check: bool) -> bool {
        let (cx, _, cz) = self.key;
        if !crate::client_light::window_matches(&self.light, cx, cz, self.lo, self.hi, check) {
            return false;
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                let pos = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                match (self.cols[((dz + 1) * 3 + dx + 1) as usize].as_deref().map(|s| &s.0), live.get(&pos)) {
                    (None, None) => {}
                    (Some(t), Some(c)) => {
                        // (HZ-1: the same revision is the same column; the cross-check compares it anyway)
                        let same = if use_rev() && t.rev == c.rev && !check {
                            count_rev(true);
                            true
                        } else {
                            let same = column_equal(t, c, self.lo, self.hi);
                            if use_rev() && t.rev == c.rev {
                                rev_agrees(same, "block");
                            } else {
                                count_rev(false);
                            }
                            same
                        };
                        if !same {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
        }
        true
    }
}

/// A worker yields to the main thread when the machine is busy: the main thread never waits for a worker, but it
/// competes with them for cores.
fn below_normal_priority() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(h: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        // THREAD_PRIORITY_BELOW_NORMAL
        unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    }
}

struct Job {
    env: MeshEnv,
    input: MeshInput,
}

struct Done {
    env: MeshEnv,
    input: MeshInput,
    /// Some(mesh) when no read escaped the copy.
    mesh: Option<Option<CompiledChunk>>,
}

/// Where a section's job is ([`MeshAhead::state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    /// No job (never guessed, taken, dropped or evicted).
    None,
    /// Queued or running.
    Busy,
    /// Its result is waiting.
    Done,
}

/// Frames of picks remembered for the depth of the guesses.
const HISTORY: usize = 8;

/// What the main thread did with the guesses in one frame (the `take` calls between two `predict` calls).
#[derive(Clone, Copy, Default)]
struct Frame {
    /// Sections picked.
    picks: u32,
    /// Of those, the ones with a job (made ahead, in flight or queued), and the jobs not done in time.
    jobs: u32,
    late: u32,
}

/// [`MeshAhead::depth`] for `workers` and the last frames.
fn depth_for(workers: usize, frames: &[Frame], adaptive: bool) -> usize {
    let base = 4 * workers;
    if !adaptive {
        return base;
    }
    // (workers that cannot keep up with the guesses they have: the machine is busy, or the frames are shorter than a compile; more would only be wasted)
    let (jobs, late) = frames.iter().fold((0, 0), |(j, l), f| (j + f.jobs, l + f.late));
    if late * 5 > jobs {
        return base;
    }
    let recent = frames.iter().map(|f| f.picks).max().unwrap_or(0) as usize;
    (recent + recent / 2).clamp(base, MAX_DEPTH * workers)
}

/// The workers and their results, keyed by section.
pub struct MeshAhead {
    pool: Pool<Key, Job, Done>,
    workers: usize,
    /// The clone cache of the copies (see [`ColumnCache`]).
    cache: ColumnCache,
    /// What the main thread did with the guesses in each of the last frames; `frame` is the current one.
    frames: [Frame; HISTORY],
    frame: usize,
    /// Counters for the frame log: meshes used, refused (changed / escaped / other settings), not done in time.
    pub used: u64,
    pub refused: u64,
    pub late: u64,
    /// Guesses dropped because the section was marked since (a hint), and sections not copied because they have no block.
    pub forgotten: u64,
    pub skipped_empty: u64,
    /// Seconds spent in `likely_next`, in copying and in submitting (the bench).
    #[cfg(test)]
    pub t: [f64; 3],
}

impl MeshAhead {
    pub fn new(workers: usize, jitter: Option<u64>) -> Self {
        // (for A/B runs: `MC_SOD12_CACHE=0` copies the 27 sections for each guess, `MC_SOD12_DEPTH=0` keeps the guesses four per worker,
        // `MC_SOD12_SCRATCH=0` allocates the mesher's caches anew for each compile)
        if std::env::var("MC_MESH_REV").is_ok_and(|v| v == "0") {
            crate::mesh_rev::set_use_rev(false);
        }
        if std::env::var("MC_MESH_REV_CHECK").is_ok_and(|v| v == "1") {
            crate::mesh_rev::set_cross_check(true);
        }
        if std::env::var("MC_SOD12_CACHE").is_ok_and(|v| v == "0") {
            CLONE_CACHE.store(false, Ordering::Relaxed);
        }
        if std::env::var("MC_SOD12_DEPTH").is_ok_and(|v| v == "0") {
            ADAPTIVE_DEPTH.store(false, Ordering::Relaxed);
        }
        if std::env::var("MC_SOD12_SCRATCH").is_ok_and(|v| v == "0") {
            crate::block_renderer::set_scratch(false);
        }
        let pool = Pool::new("mesh-ahead", workers, MAX_DEPTH * workers + 64, jitter, below_normal_priority, |_, key: Key, job: Job| {
            let bound = ViewBound { lo: job.input.lo, hi: job.input.hi, escaped: std::cell::Cell::new(false) };
            let e = &job.env;
            let mut mesh = render_world::compile_chunk_window(job.input.window(), &e.atlas, &e.colors, e.fancy, e.ao, e.has_sky, key, &bound, job.input.light.as_ref());
            if let (Some(p), Some(m)) = (e.preparer.as_ref(), mesh.as_mut()) {
                m.prepared = p.prepare([m.layers[0].as_ref(), m.layers[1].as_ref()]);
            }
            if let (Some(o), Some(m)) = (e.opaque.as_ref(), mesh.as_mut()) {
                m.pre = Some(Box::new(render_world::PreCull::make([m.layers[0].as_ref(), m.layers[1].as_ref()], o)));
            }
            Done { env: job.env, input: job.input, mesh: (!bound.escaped.get()).then_some(mesh) }
        });
        Self {
            pool,
            workers,
            cache: ColumnCache::new(),
            frames: [Frame::default(); HISTORY],
            frame: 0,
            used: 0,
            refused: 0,
            late: 0,
            forgotten: 0,
            skipped_empty: 0,
            #[cfg(test)]
            t: [0.0; 3],
        }
    }

    /// The mesh of section `key` made ahead, if it is the one `compile_chunk` would make now from `live` with `env`
    /// (the module docs); None: mesh it inline. Forgets the key either way.
    pub fn take(&mut self, key: Key, live: &ChunkMap<Chunk>, env: &MeshEnv) -> Option<Option<CompiledChunk>> {
        self.frames[self.frame].picks += 1;
        if !self.pool.knows(&key) {
            return None;
        }
        self.frames[self.frame].jobs += 1;
        // the main thread never waits for a worker (on a busy machine a worker may not get a core for a while): a job
        // that is not done yet is dropped and the section meshed inline
        if !self.pool.is_done(&key) {
            self.pool.discard(&key);
            self.late += 1;
            self.frames[self.frame].late += 1;
            return None;
        }
        match self.pool.take_or_withdraw(&key) {
            Ok(d) => {
                // (a mesh that read outside its copy is no use whatever the copy holds)
                if d.mesh.is_some() && d.env.same(env) && d.input.matches(live) {
                    if let Some(m) = d.mesh {
                        self.used += 1;
                        return Some(m);
                    }
                }
                self.refused += 1;
                None
            }
            Err(_) => None,
        }
    }

    /// Where the job of section `key` is (PERF-STREAM, `mesh_defer`): none, queued or running, or done.
    pub fn state(&self, key: Key) -> JobState {
        if self.pool.is_done(&key) {
            JobState::Done
        } else if self.pool.knows(&key) {
            JobState::Busy
        } else {
            JobState::None
        }
    }

    /// PERF-STREAM: a pick whose job is still queued or running is left to its worker (not meshed inline): counted as a pick not
    /// done in time, as [`MeshAhead::take`] counts the ones it drops.
    pub fn note_waiting(&mut self) {
        let f = &mut self.frames[self.frame];
        f.picks += 1;
        f.jobs += 1;
        f.late += 1;
    }

    /// PERF-STREAM: copies section `key` and queues its job ahead of the guesses (a pick the main thread will not mesh itself). False when
    /// it is not worth a worker (no column or no block there: the inline compile only scans it) or the pool is full; the caller meshes it inline.
    pub fn rush(&mut self, key: Key, live: &ChunkMap<Chunk>, env: &MeshEnv) -> bool {
        let Some(sec) = live.get(&(key.0, key.2)).and_then(|c| c.section_at(key.1.wrapping_mul(16))) else { return false };
        if sec.blocks.iter().all(|&b| b == 0) {
            return false;
        }
        let job = Job { env: env.clone(), input: MeshInput::capture(live, key, &mut self.cache) };
        let ok = self.pool.submit_front(key, job);
        if ok {
            let f = &mut self.frames[self.frame];
            f.picks += 1;
            f.jobs += 1;
        }
        ok
    }

    /// PERF-STREAM: drops the job of a section the main thread meshes itself after all.
    pub fn withdraw(&mut self, key: Key) {
        self.pool.discard(&key);
    }

    /// Forgets what was made ahead for sections whose blocks or light changed since (the dirty marks): a hint only,
    /// the check in [`MeshAhead::take`] decides.
    pub fn forget(&mut self, keys: impl IntoIterator<Item = Key>) {
        for k in keys {
            // (the section's column changed: its snapshot is copied again when a guess needs it)
            self.cache.invalidate((k.0, k.2));
            if self.pool.knows(&k) {
                self.pool.discard(&k);
                self.forgotten += 1;
            }
        }
    }

    /// P-1: the column snapshots of the frame so far, then reset: (columns copied, kilobytes of their sections, columns reused). A section is ~10 KB
    /// (blocks, data, both light arrays).
    pub fn take_snap_figures(&mut self) -> (u64, u64, u64) {
        let f = std::mem::take(&mut self.cache.frame);
        (f[0], f[1] * 10, f[2])
    }

    /// How many jobs may be queued or running: four per worker, and, when the last frames picked more sections than that, one and a half times
    /// the most they picked (up to [`MAX_DEPTH`] per worker). A frame whose picks outnumber the guesses meshes the rest inline on the main thread,
    /// however idle the workers are. Four per worker when more than a fifth of the guesses taken in the last frames were not done in time.
    fn depth(&self) -> usize {
        depth_for(self.workers, &self.frames, ADAPTIVE_DEPTH.load(Ordering::Relaxed))
    }

    /// Queues the sections `MeshQueue` is likely to pick next (its order: visible first, then the nearer, then the
    /// lower id) while the workers have room (see [`MeshAhead::depth`]). A section with no block is not copied: the compile
    /// scans it faster than a worker could be handed the copy.
    pub fn predict(&mut self, queue: &MeshQueue, cam: (f64, f64, f64), live: &ChunkMap<Chunk>, env: &MeshEnv) {
        let depth = self.depth();
        // (the next frame's picks are counted from here)
        self.frame = (self.frame + 1) % HISTORY;
        self.frames[self.frame] = Frame::default();
        let (queued, running, held) = self.pool.sizes();
        let busy = queued + running;
        let room = depth.saturating_sub(busy);
        if room == 0 || queue.is_empty() {
            return;
        }
        // results nobody took (sections that left the queue another way, or a guess that did not come true)
        let extra = depth - 4 * self.workers;
        if held > 2 * self.workers + 32 + extra {
            self.pool.evict_to(self.workers + 16 + extra / 2);
        }
        #[cfg(test)]
        let t0 = std::time::Instant::now();
        let guesses = queue.likely_next(cam, room + busy + held.min(depth));
        #[cfg(test)]
        {
            self.t[0] += t0.elapsed().as_secs_f64();
        }
        let mut n = 0;
        for key in guesses {
            if n == room {
                break;
            }
            if self.pool.knows(&key) {
                continue;
            }
            // (a section that is not there draws nothing: no job; WG-D6: it may be one of a band)
            let Some(sec) = live.get(&(key.0, key.2)).and_then(|c| c.section_at(key.1.wrapping_mul(16))) else { continue };
            // (a section without a block draws nothing either, and the compile only scans it)
            if sec.blocks.iter().all(|&b| b == 0) {
                self.skipped_empty += 1;
                continue;
            }
            #[cfg(test)]
            let t1 = std::time::Instant::now();
            let job = Job { env: env.clone(), input: MeshInput::capture(live, key, &mut self.cache) };
            #[cfg(test)]
            {
                self.t[1] += t1.elapsed().as_secs_f64();
            }
            #[cfg(test)]
            let t2 = std::time::Instant::now();
            let ok = self.pool.submit(key, job);
            #[cfg(test)]
            {
                self.t[2] += t2.elapsed().as_secs_f64();
            }
            if ok {
                n += 1;
            }
        }
    }

    /// Forgets everything (settings or the world changed).
    pub fn clear(&mut self) {
        let (_, _, held) = self.pool.sizes();
        if held > 0 {
            self.pool.evict_to(0);
        }
        self.cache.clear();
    }

    /// Counters of the clone cache for the bench: columns copied, reused, and held now.
    #[cfg(test)]
    pub fn cache_stats(&self) -> (u64, u64, usize) {
        (self.cache.copied, self.cache.reused, self.cache.held())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::biome_layer::WorldGeneratorType;

    fn same_mesh(a: &Option<CompiledChunk>, b: &Option<CompiledChunk>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.key == b.key
                    && a.layers.iter().zip(&b.layers).all(|(x, y)| match (x, y) {
                        (None, None) => true,
                        (Some(x), Some(y)) => {
                            x.data == y.data
                                && x.vertex_count == y.vertex_count
                                && x.mode == y.mode
                                && (x.textured, x.colored, x.has_brightness, x.has_normals) == (y.textured, y.colored, y.has_brightness, y.has_normals)
                        }
                        _ => false,
                    })
            }
            _ => false,
        }
    }

    /// WG-D6: the copy of a column of a world with bands holds its band sections: a mesh made from it is the mesh made from the world (the deep band's
    /// cave, the high band's pillar and slab, the core sections next to them), the copy matches the world until a section it holds changes, and a change
    /// of a band section it does not hold is not its business.
    #[test]
    fn a_copy_holds_the_bands() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let _g = crate::mesh_bench::MODES.lock().unwrap_or_else(|e| e.into_inner());
        crate::level_slice::set_mode(2);
        let mut live = crate::tall_tests::world(true);
        let mut cache = ColumnCache::new();
        let mut drawn = 0;
        for key in [(0, -8, 0), (0, -7, 0), (0, -6, 0), (0, -4, 0), (0, 0, 0), (0, 3, 0), (0, 16, 0), (0, 17, 0), (0, 18, 0), (0, 20, 0), (0, 21, 0)] {
            let input = MeshInput::capture(&live, key, &mut cache);
            assert!(input.matches(&live), "{key:?}: a fresh copy equals the world");
            let inline = render_world::compile_chunk(&live, &atlas, &colors, true, 2, true, key);
            let bound = ViewBound { lo: input.lo, hi: input.hi, escaped: std::cell::Cell::new(false) };
            let copy = render_world::compile_chunk_window(input.window(), &atlas, &colors, true, 2, true, key, &bound, input.light.as_ref());
            assert!(!bound.escaped.get(), "{key:?}: nothing is read outside the copy");
            let counts = |m: &Option<CompiledChunk>| m.as_ref().map(|m| m.layers.iter().map(|l| l.as_ref().map_or(0, |b| b.vertex_count)).collect::<Vec<_>>());
            assert!(same_mesh(&inline, &copy), "{key:?}: the copy meshes as the world does ({:?} against {:?})", counts(&inline), counts(&copy));
            drawn += usize::from(inline.is_some());
        }
        assert!(drawn >= 8, "{drawn} sections drawn");
        // a block of the cave's section changes: the copy for that section is stale; one for a section far from it is not
        let near = MeshInput::capture(&live, (0, -7, 0), &mut cache);
        let far = MeshInput::capture(&live, (0, 18, 0), &mut cache);
        { let c = live.get_mut(&(0, 0)).unwrap(); c.touch(); c }.set_block(6, -98, 6, 1, 0, true);
        assert!(!near.matches(&live) && far.matches(&live));
        // (the game forgets the snapshot of a column when one of its sections is marked)
        cache.invalidate((0, 0));
        // a block of a high section the first copy does not hold
        let near = MeshInput::capture(&live, (0, -7, 0), &mut cache);
        { let c = live.get_mut(&(0, 0)).unwrap(); c.touch(); c }.set_block(6, 310, 6, 1, 0, true);
        assert!(near.matches(&live));
        cache.invalidate((0, 0));
        // a band section that goes (the client's vertical window moved) is seen
        let high = MeshInput::capture(&live, (0, 18, 0), &mut cache);
        { let c = live.get_mut(&(0, 0)).unwrap(); c.touch(); c }.ext.as_mut().unwrap().remove_section(18);
        assert!(!high.matches(&live));
    }

    /// A mesh made from a copy equals the mesh made from the world, for every section of a generated and lit spawn area
    /// (the border columns, whose neighbours are missing, included), with each graphics setting; the copy matches the
    /// world until one of the cells it holds changes, and keeps matching a change outside them.
    #[test]
    fn a_copy_meshes_as_the_world_and_notices_changes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // (a worktree under .claude/worktrees reads the main tree's jar)
        let jar = [root.join("vendor-private/1.6.4/client.jar"), root.join("../../../vendor-private/1.6.4/client.jar")].into_iter().find(|j| j.exists()).unwrap_or_default();
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = Atlas::stitch(&mut res, 16384);
        let colors = Colormaps::load(&mut res);
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let live = started.world.chunk_map().clone();
        let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
        let mut cols: Vec<(i32, i32)> = live.keys().copied().filter(|&(x, z)| (x - sx).abs() >= 11 || ((x - sx).abs() <= 1 && (z - sz).abs() <= 1)).collect();
        cols.sort();
        let (mut checked, mut escaped, mut drawn) = (0, 0, 0);
        let mut cache = ColumnCache::new();
        for (i, &(cx, cz)) in cols.iter().enumerate() {
            let (fancy, ao) = [(true, 2), (false, 0), (true, 1)][i % 3];
            for sy in 0..16 {
                let key = (cx, sy, cz);
                let inline = render_world::compile_chunk(&live, &atlas, &colors, fancy, ao, true, key);
                // (the clone cache on for most sections, so the copies share their columns, and off for the rest)
                set_options(i % 4 != 3, i % 3 != 0);
                let input = MeshInput::capture(&live, key, &mut cache);
                assert!(input.matches(&live));
                let bound = ViewBound { lo: input.lo, hi: input.hi, escaped: std::cell::Cell::new(false) };
                let copy = render_world::compile_chunk_window(input.window(), &atlas, &colors, fancy, ao, true, key, &bound, input.light.as_ref());
                if bound.escaped.get() {
                    escaped += 1;
                    continue;
                }
                checked += 1;
                drawn += inline.is_some() as i32;
                assert!(same_mesh(&inline, &copy), "section {key:?} (fancy {fancy}, ao {ao}) meshes differently from its copy");
            }
        }
        eprintln!("{checked} sections equal ({drawn} drawn), {escaped} reads outside the copy");
        assert!(checked > 1000 && drawn > 300, "{checked} / {drawn}");
        assert!(escaped * 50 < checked, "too many escapes: {escaped}");

        // changes the copy holds: a block of the section above in a neighbour column, a light value of the section below,
        // metadata, a height map entry, a biome, a column that leaves, a section that leaves; and changes it does not
        // hold (two sections down, two columns away)
        set_options(true, true);
        assert!(cache.reused > cache.copied, "the copies share their columns: {} reused, {} copied", cache.reused, cache.copied);
        let key = (sx, 3, sz);
        let input = MeshInput::capture(&live, key, &mut cache);
        // (every raw write bumps the revision as the world's chunk map does; the answer by revisions is the answer by the data)
        fn edit(w: &mut ChunkMap<Chunk>, p: (i32, i32)) -> &mut Chunk {
            let c = w.get_mut(&p).unwrap();
            c.touch();
            c
        }
        let matches_after = |f: &dyn Fn(&mut ChunkMap<Chunk>)| {
            let mut w = live.clone();
            f(&mut w);
            let (fast, exact) = (input.matches_with(&w, false), input.matches_with(&w, true));
            assert_eq!(fast, exact);
            fast
        };
        assert!(!matches_after(&|w| edit(w, (sx + 1, sz)).sections[4].as_mut().unwrap().blocks[17] ^= 1));
        assert!(!matches_after(&|w| edit(w, (sx - 1, sz - 1)).sections[2].as_mut().unwrap().block_light[100] ^= 0x10));
        assert!(!matches_after(&|w| edit(w, (sx, sz)).sections[3].as_mut().unwrap().data[3] ^= 1));
        assert!(!matches_after(&|w| edit(w, (sx, sz + 1)).height_map[9] += 1));
        assert!(!matches_after(&|w| edit(w, (sx, sz + 1)).biomes[9] ^= 1));
        assert!(!matches_after(&|w| {
            w.remove(&(sx + 1, sz + 1));
        }));
        assert!(!matches_after(&|w| edit(w, (sx, sz)).sections[4] = None));
        assert!(matches_after(&|w| {
            edit(w, (sx, sz)).sections[1].as_mut().unwrap().blocks[0] ^= 1;
        }));
        assert!(matches_after(&|w| edit(w, (sx + 2, sz)).sections[3].as_mut().unwrap().blocks[0] ^= 1));

        // a cached snapshot goes stale when its column changes: since DIMS-PANIC the cache reuses a copy only for the revision it was made
        // from, so the next capture makes a fresh copy that holds the change; one made after `invalidate` (what `MeshAhead::forget` does
        // for a marked section) holds it too
        let mut changed = live.clone();
        edit(&mut changed, (sx, sz)).sections[3].as_mut().unwrap().blocks[5] ^= 1;
        assert!(MeshInput::capture(&changed, key, &mut cache).matches(&changed), "the stale snapshot is not reused");
        cache.invalidate((sx, sz));
        assert!(MeshInput::capture(&changed, key, &mut cache).matches(&changed), "the copy made after the invalidation matches");
        // (and the uncached copy of the unchanged world still matches the world)
        set_options(false, true);
        assert!(MeshInput::capture(&live, key, &mut cache).matches(&live));
        set_options(true, true);
    }

    #[test]
    fn the_depth_follows_the_picks() {
        let picked = |p: [u32; HISTORY]| p.map(|picks| Frame { picks, jobs: picks / 2, late: 0 });
        // four jobs per worker until the frames pick more than that, then one and a half times the most, up to sixteen per worker
        assert_eq!(depth_for(8, &picked([0; HISTORY]), true), 32);
        assert_eq!(depth_for(8, &picked([3, 0, 20, 0, 0, 0, 0, 0]), true), 32);
        assert_eq!(depth_for(8, &picked([3, 0, 40, 0, 0, 0, 0, 0]), true), 60);
        assert_eq!(depth_for(8, &picked([0, 0, 0, 0, 0, 0, 0, 500]), true), 128);
        assert_eq!(depth_for(2, &picked([12, 0, 0, 0, 0, 0, 0, 0]), true), 18);
        assert_eq!(depth_for(8, &picked([500; HISTORY]), false), 32);
        assert_eq!(depth_for(1, &picked([1; HISTORY]), true), 4);
        // ... unless the guesses already there were not done in time (more than a fifth of the jobs taken)
        let mut f = picked([3, 0, 40, 0, 0, 0, 0, 0]);
        f[2].jobs = 20;
        // (21 jobs taken in all: the first frame's one and these)
        f[2].late = 4;
        assert_eq!(depth_for(8, &f, true), 60, "4 of 21 jobs late: under a fifth");
        f[2].late = 5;
        assert_eq!(depth_for(8, &f, true), 32, "5 of 21 jobs late");
    }

    /// The whole pipeline of a storm, with the clone cache and the adaptive depth on: sections are predicted and meshed by the workers while the
    /// world is edited under them. A mesh `take` hands over equals the inline mesh of the same section at that moment, whether the edit was
    /// announced (`forget`, as the dirty marks do in the game) or not (the cache's snapshot is stale and the check must refuse the mesh).
    #[test]
    fn meshes_made_ahead_are_the_inline_meshes() {
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut live = started.world.chunk_map().clone();
        let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
        let (atlas, colors) = (Arc::new(atlas), Arc::new(colors));
        let env = MeshEnv { atlas: atlas.clone(), colors: colors.clone(), fancy: true, ao: 2, has_sky: true, opaque: None, preparer: None };
        set_options(true, true);
        let mut q = MeshQueue::new(33);
        for &(x, z) in live.keys() {
            for sy in 0..16 {
                q.mark_section((x, sy, z));
            }
        }
        let mut a = MeshAhead::new(4, None);
        let start = (sx as f64 * 16.0 + 8.0, 80.0, sz as f64 * 16.0 + 8.0);
        let mut cam = start;
        let (mut used, mut inline, mut edits) = (0, 0, 0);
        let mut order: Vec<Key> = Vec::new();
        for frame in 0..260 {
            let (take, _) = q.take_next(cam, false);
            order.extend(&take);
            // frames 40, 100 and 170 edit a section the guesses are about to take: announced, unannounced, announced
            if [40, 100, 170].contains(&frame) {
                let target = q.likely_next(cam, 24).into_iter().find(|k| live.get(&(k.0, k.2)).is_some_and(|c| c.sections[k.1 as usize].as_ref().is_some_and(|s| s.blocks.iter().any(|&b| b != 0))));
                if let Some(k) = target {
                    let c = live.get_mut(&(k.0, k.2)).unwrap();
                    c.touch();
                    let sec = c.sections[k.1 as usize].as_mut().unwrap();
                    let i = sec.blocks.iter().position(|&b| b != 0).unwrap();
                    sec.blocks[i] = if sec.blocks[i] == 20 { 1 } else { 20 };
                    if frame != 100 {
                        a.forget([k]);
                    }
                    edits += 1;
                }
            }
            for &k in &take {
                let want = render_world::compile_chunk(&live, &atlas, &colors, true, 2, true, k);
                match a.take(k, &live, &env) {
                    Some(got) => {
                        assert!(same_mesh(&want, &got), "frame {frame}: section {k:?} made ahead differs from the inline mesh");
                        used += 1;
                    }
                    None => inline += 1,
                }
            }
            a.predict(&q, cam, &live, &env);
            std::thread::sleep(std::time::Duration::from_millis(4));
            cam.0 += 0.5;
        }
        eprintln!("{used} meshes made ahead equal the inline ones, {inline} meshed inline, {edits} edits ({} refused, {} forgotten), {:?} columns copied / reused / held", a.refused, a.forgotten, a.cache_stats());
        assert!(used > 150 && edits == 3, "{used} used, {edits} edits");

        // the picks (what vanilla compiles in which call, and so the order of the uploads) are those of a queue that never saw a worker
        let mut q = MeshQueue::new(33);
        for &(x, z) in live.keys() {
            for sy in 0..16 {
                q.mark_section((x, sy, z));
            }
        }
        let mut cam = start;
        let mut plain: Vec<Key> = Vec::new();
        for _ in 0..260 {
            plain.extend(q.take_next(cam, false).0);
            cam.0 += 0.5;
        }
        assert!(order.len() > 260 && order == plain, "the picks differ ({} against {})", order.len(), plain.len());
    }

    /// `MC_AHEAD_BENCH=1` (with `--nocapture`): the main thread's cost of meshing in a chunk-load storm, with and without the workers. Every
    /// section of a generated area is dirty; each simulated frame picks a few sections with `take_next`, takes their meshes made ahead (or
    /// compiles them inline), then predicts the next picks while the rest of the frame (a sleep) lets the workers run. The camera flies on.
    /// Prints the main thread's milliseconds per picked section, split into predict / take / inline compile, and the workers' hit counts.
    #[test]
    fn ahead_bench() {
        if std::env::var("MC_AHEAD_BENCH").is_err() {
            return;
        }
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        // the world: the spawn area of seed 3, or a window round the first find of a biome (`MC_AHEAD_WORLD=jungle`, `ocean`, `forest`)
        let (live, (sx, sz)) = match std::env::var("MC_AHEAD_WORLD").as_deref() {
            Ok(name @ ("jungle" | "ocean" | "forest")) => {
                let biome = match name {
                    "jungle" => 21,
                    "ocean" => 0,
                    _ => 4,
                };
                let w = crate::mesh_bench::biome_world("bench", biome, 8);
                let mid = w.keys[w.keys.len() / 2];
                (w.chunks, (mid.0, mid.2))
            }
            _ => {
                let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
                (started.world.chunk_map().clone(), (started.spawn.0 >> 4, started.spawn.2 >> 4))
            }
        };
        let (atlas, colors) = (Arc::new(atlas), Arc::new(colors));
        let env = MeshEnv { atlas: atlas.clone(), colors: colors.clone(), fancy: true, ao: 2, has_sky: true, opaque: None, preparer: None };
        let workers: usize = std::env::var("MC_PERF_WORKERS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let frames: usize = std::env::var("MC_AHEAD_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
        let rounds: usize = std::env::var("MC_AHEAD_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
        let picks_per_frame: usize = std::env::var("MC_AHEAD_PICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
        let speed: f64 = std::env::var("MC_AHEAD_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0.25);
        let variants: Vec<String> = std::env::var("MC_AHEAD_VARIANTS").unwrap_or_else(|_| "inline,ahead".to_string()).split(',').map(str::to_string).collect();
        let mut table: Vec<(String, Vec<[f64; 9]>)> = variants.iter().map(|v| (v.clone(), Vec::new())).collect();
        for round in 0..rounds + 1 {
            for (name, rows) in table.iter_mut() {
                let mut q = MeshQueue::new(33);
                for &(x, z) in live.keys() {
                    for sy in 0..16 {
                        q.mark_section((x, sy, z));
                    }
                }
                let mut ahead = (name != "inline").then(|| {
                    apply_variant(name);
                    MeshAhead::new(workers, None)
                });
                let (mut t_predict, mut t_take, mut t_inline) = (0.0f64, 0.0f64, 0.0f64);
                let (mut picked, mut inline_n) = (0usize, 0usize);
                let mut cam = (sx as f64 * 16.0 + 8.0, 80.0, sz as f64 * 16.0 + 8.0);
                for _ in 0..frames {
                    // (each `take_next` call is a `compileChunks` call: its picks are taken together, as the game does)
                    let mut got = 0;
                    while got < picks_per_frame {
                        let (take, done) = q.take_next(cam, false);
                        let t = std::time::Instant::now();
                        let made: Vec<Option<Option<CompiledChunk>>> = match ahead.as_mut() {
                            Some(a) => take.iter().map(|&k| a.take(k, &live, &env)).collect(),
                            None => take.iter().map(|_| None).collect(),
                        };
                        t_take += t.elapsed().as_secs_f64();
                        for (&k, made) in take.iter().zip(made) {
                            if made.is_none() {
                                let t = std::time::Instant::now();
                                let m = render_world::compile_chunk(&live, &atlas, &colors, true, 2, true, k);
                                std::hint::black_box(&m);
                                t_inline += t.elapsed().as_secs_f64();
                                inline_n += 1;
                            }
                        }
                        got += take.len();
                        picked += take.len();
                        if done {
                            break;
                        }
                    }
                    if let Some(a) = ahead.as_mut() {
                        let t = std::time::Instant::now();
                        a.predict(&q, cam, &live, &env);
                        t_predict += t.elapsed().as_secs_f64();
                    }
                    cam.0 += speed;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                if round > 0 {
                    let per = |t: f64| t * 1000.0 / picked as f64;
                    let (used, refused, late) = ahead.as_ref().map_or((0, 0, 0), |a| (a.used, a.refused, a.late));
                    let submitted = ahead.as_ref().map_or(0, |a| a.pool.stats.submitted);
                    if let Some(a) = ahead.as_ref() {
                        eprintln!("[ahead_bench] {name} timers ms/section: likely_next {:.4} capture {:.4} submit {:.4}; cache {:?}", per(a.t[0]), per(a.t[1]), per(a.t[2]), a.cache_stats());
                    }
                    rows.push([per(t_predict + t_take + t_inline), per(t_predict), per(t_take), per(t_inline), used as f64, refused as f64, late as f64, inline_n as f64, submitted as f64]);
                }
            }
        }
        for (name, rows) in &table {
            let med = |i: usize| {
                let mut v: Vec<f64> = rows.iter().map(|r| r[i]).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v[v.len() / 2]
            };
            eprintln!(
                "[ahead_bench] {name:14} main ms/section {:.4} (predict {:.4}, take {:.4}, inline {:.4}); used {:.0} refused {:.0} late {:.0} inline {:.0} submitted {:.0}",
                med(0),
                med(1),
                med(2),
                med(3),
                med(4),
                med(5),
                med(6),
                med(7),
                med(8)
            );
        }
    }

    /// Sets the options a bench variant names: `base` (none of SOD-12: the 27 sections cloned for each copy, four jobs per worker), `cache` (the clone
    /// cache), `depth` (the depth that follows the picks), `all` (both).
    fn apply_variant(name: &str) {
        // (HZ-1: `norev` compares every column's data as before, `rev` takes the columns of an unchanged revision; both with the full SOD-12 options)
        crate::mesh_rev::set_use_rev(name != "norev");
        match name {
            "norev" | "rev" => set_options(true, true),
            "base" => set_options(false, false),
            "cache" => set_options(true, false),
            "depth" => set_options(false, true),
            "all" => set_options(true, true),
            other => panic!("no variant {other}"),
        }
    }

    // ---- HZ-1: the revision check, on a client world built the way the game builds it (chunks inserted into a `World`, written through
    // `net_client::chunks`, the overlay following)

    use mc_core::world::World;

    /// A client world of 5 x 5 chunks with a floor of stone at y 0..=62 and a few features, and its overlay (the relight option on, this thread's).
    fn rev_world() -> World {
        crate::client_light::set_option_here(Some(true));
        crate::client_light::reset(true);
        let mut w = World::new(true);
        w.empty_for_missing = true;
        w.is_multiplayer = true;
        w.track_dirty = true;
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut c = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            c.set_block(x, y, z, if y < 60 { 1 } else { 3 }, 0, true);
                        }
                    }
                }
                c.populate_height_map(true);
                w.insert_chunk(c);
                crate::client_light::on_chunk_loaded(&mut w, cx, cz);
            }
        }
        w
    }

    /// The answers by revision and by data, which must be the same one.
    fn answer(input: &MeshInput, w: &World) -> bool {
        let (fast, exact) = (input.matches_with(w.chunk_map(), false), input.matches_with(w.chunk_map(), true));
        assert_eq!(fast, exact, "the revisions and the data disagree");
        fast
    }

    #[test]
    fn a_copy_is_refused_when_the_world_it_holds_changes_and_taken_when_it_does_not() {
        use crate::net_client::chunks::{set_block, unload};
        let key = (0, 3, 0); // blocks y 48..=63 of the chunk at 0, 0 (the copy holds sections 2..=4 of the 3 x 3 chunks round it)
        let mut cache = ColumnCache::new();
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        assert!(answer(&input, &w), "nothing changed");
        // a block in the section
        assert!(set_block(&mut w, 5, 63, 5, 20, 0));
        assert!(!answer(&input, &w), "a block in the section");
        // ... and a different block, a different copy: each change is its own
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        assert!(set_block(&mut w, 5, 63, 5, 3, 7));
        assert!(!answer(&input, &w), "metadata in the section");
        // a block on the border cell of a neighbour (x 16, one column over), and one in a corner neighbour
        for (x, z) in [(16, 4), (-1, 4), (4, -1), (4, 16), (16, 16), (-1, -1)] {
            let mut w = rev_world();
            let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
            assert!(set_block(&mut w, x, 62, z, 20, 0));
            assert!(!answer(&input, &w), "a block in the border cell {x},{z}");
        }
        // light: a torch in the section changes the block light of the overlay, and so the mesh
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        assert!(set_block(&mut w, 8, 63, 8, 50, 5));
        assert!(!answer(&input, &w), "a torch's light");
        // light that comes from a neighbour's torch
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        assert!(set_block(&mut w, 17, 63, 8, 50, 5));
        assert!(!answer(&input, &w), "a torch in the neighbour chunk");
        // a chunk of the window unloads, and a chunk arrives that the copy did not hold
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        unload(&mut w, 1, 0);
        assert!(!answer(&input, &w), "a chunk unloaded");
        let mut w = rev_world();
        let edge = MeshInput::capture(w.chunk_map(), (2, 3, 0), &mut cache);
        w.insert_chunk(Chunk::empty(3, 0));
        assert!(!answer(&edge, &w), "a chunk that arrives beside the window");
        // unload and reload with other blocks: the new chunk is not the old one
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        let mut again = w.chunk(1, 0).unwrap().clone();
        unload(&mut w, 1, 0);
        again.set_block(1, 63, 1, 20, 0, true);
        w.insert_chunk(again);
        assert!(!answer(&input, &w), "a chunk reloaded with another block");
        // ... and with the very blocks it had: the data are the same, so the mesh is the same, so it is taken (the data decide, not the revision)
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        let again = w.chunk(1, 0).unwrap().clone();
        unload(&mut w, 1, 0);
        w.insert_chunk(again);
        crate::client_light::on_chunk_loaded(&mut w, 1, 0);
        assert!(answer(&input, &w), "a chunk reloaded as it was");
        // changes the copy does not hold: a chunk two away, a section far above in a chunk of the window, a light change far away
        let mut w = rev_world();
        let input = MeshInput::capture(w.chunk_map(), key, &mut cache);
        assert!(set_block(&mut w, 40, 63, 3, 20, 0));
        assert!(answer(&input, &w), "a block two chunks away");
        assert!(set_block(&mut w, 9, 200, 9, 20, 0));
        assert!(answer(&input, &w), "a block in a section the mesh does not read");
        // another dimension: the same positions, other blocks (a world of its own); the copy of the first is refused
        let other = rev_world();
        let input = MeshInput::capture(other.chunk_map(), key, &mut cache);
        let mut nether = World::new(true);
        nether.empty_for_missing = true;
        for cx in -2..=2 {
            for cz in -2..=2 {
                // (clones of the old chunks, raw-edited without a bump: only the new epoch tells them from the originals)
                let mut c = other.chunk(cx, cz).unwrap().clone();
                if (cx, cz) == (0, 0) {
                    c.sections[3].as_mut().unwrap().blocks[17] ^= 1;
                }
                nether.insert_chunk(c);
            }
        }
        assert!(!input.matches_with(nether.chunk_map(), false), "the copy of another dimension's chunks");
        assert!(!input.matches_with(nether.chunk_map(), true));
        crate::client_light::set_option_here(None);
    }

    #[test]
    fn the_world_bumps_a_chunks_revision_on_every_write_access() {
        let mut w = rev_world();
        let r0 = w.chunk(0, 0).unwrap().rev;
        assert_eq!(w.chunk(0, 0).unwrap().rev, r0, "a read does not count");
        w.chunk_mut(0, 0).unwrap();
        let r1 = w.chunk(0, 0).unwrap().rev;
        assert_ne!(r1, r0);
        crate::net_client::chunks::set_block(&mut w, 3, 64, 3, 20, 0);
        let r2 = w.chunk(0, 0).unwrap().rev;
        assert_ne!(r2, r1);
        // two chunks entering the map never share a revision, even clones of one another or of a chunk that left
        let a = w.chunk(0, 0).unwrap().clone();
        w.insert_chunk(a.clone());
        let r3 = w.chunk(0, 0).unwrap().rev;
        w.insert_chunk(a);
        assert_ne!(w.chunk(0, 0).unwrap().rev, r3);
        assert_ne!(w.chunk(0, 0).unwrap().rev, r2);
        let all: std::collections::HashSet<u64> = w.chunk_map().values().map(|c| c.rev >> 32).collect();
        assert_eq!(all.len(), w.chunk_map().len(), "one epoch per chunk");
    }

    /// `MC_AHEAD_BENCH=1` (with `--nocapture`): the cost of [`MeshInput::matches`] on an unchanged world, by data (before HZ-1) and by revision, and on a
    /// world where each copy's centre column has been written (one column of nine compared).
    #[test]
    fn rev_check_bench() {
        if std::env::var("MC_AHEAD_BENCH").is_err() {
            return;
        }
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let live = started.world.chunk_map().clone();
        let mut cache = ColumnCache::new();
        // (the sections a mesh is made for: those that have blocks)
        let mut keys: Vec<Key> = live.keys().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))).filter(|k| live[&(k.0, k.2)].sections[k.1 as usize].as_ref().is_some_and(|s| !s.is_empty())).collect();
        keys.sort();
        keys.truncate(400);
        let inputs: Vec<MeshInput> = keys.iter().map(|&k| MeshInput::capture(&live, k, &mut cache)).collect();
        for (name, on) in [("by data", false), ("by revision", true), ("by data", false), ("by revision", true)] {
            crate::mesh_rev::set_use_rev(on);
            let t = std::time::Instant::now();
            let mut n = 0;
            for _ in 0..20 {
                for i in &inputs {
                    assert!(std::hint::black_box(i.matches(&live)));
                    n += 1;
                }
            }
            eprintln!("[rev_bench] {name:12} {:.0} ns per check ({n} checks)", t.elapsed().as_nanos() as f64 / n as f64);
        }
        crate::mesh_rev::set_use_rev(true);
    }

    /// DIMS-PANIC: the column copies of one world are never handed to a job of another (a respawn into the overworld meshed Nether columns, which have
    /// no sky light, with the overworld's sky flag): a copy is reused only for the column of its revision, and `MeshAhead::clear` drops them all.
    #[test]
    fn a_column_copy_of_another_world_is_not_reused() {
        let mut cache = ColumnCache::new();
        let key = (0, 3, 0);
        // the Nether: the same positions, chunks made without sky light
        let mut nether = World::new(false);
        nether.empty_for_missing = true;
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut c = Chunk::empty(cx, cz);
                for y in 0..63 {
                    c.set_block(1, y, 1, 87, 0, false);
                }
                nether.insert_chunk(c);
            }
        }
        let hell = MeshInput::capture(nether.chunk_map(), key, &mut cache);
        assert!(hell.cols.iter().flatten().all(|s| s.0.section_at(48).is_none_or(|sec| sec.sky_light.is_none())));
        assert_eq!(cache.held(), 9);
        // the overworld in the same positions: the copies hold sky light, nothing of the Nether's is reused
        let over = rev_world();
        let input = MeshInput::capture(over.chunk_map(), key, &mut cache);
        for s in input.cols.iter().flatten() {
            assert!(s.0.section_at(48).unwrap().sky_light.is_some(), "a column copy of the Nether in the overworld's window");
        }
        assert!(input.matches(over.chunk_map()));
        // the same world again: the copies are reused
        let reused = cache.reused;
        let again = MeshInput::capture(over.chunk_map(), key, &mut cache);
        assert_eq!(cache.reused, reused + 9);
        assert!(again.matches(over.chunk_map()));
        // a dimension change drops the jobs and the copies
        let mut a = MeshAhead::new(1, None);
        let _ = MeshInput::capture(over.chunk_map(), key, &mut a.cache);
        assert!(a.cache.held() > 0);
        a.clear();
        assert_eq!(a.cache.held(), 0);
        crate::client_light::set_option_here(None);
    }
}
