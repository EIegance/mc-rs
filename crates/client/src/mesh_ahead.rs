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
//!   copied section's presence and arrays).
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
use std::sync::Arc;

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
    /// The columns that are there, trimmed to the copied sections, height map and biomes.
    chunks: ChunkMap<Chunk>,
    /// The client relight's light of the same window (`None`: the option was off).
    light: Option<crate::client_light::LightMap>,
}

fn same_section(a: &Option<Box<Section>>, b: &Option<Box<Section>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.blocks == b.blocks && a.add == b.add && a.data == b.data && a.block_light == b.block_light && a.sky_light == b.sky_light,
        _ => false,
    }
}

impl MeshInput {
    /// The copy for section `key` of the world `live`.
    pub fn capture(live: &ChunkMap<Chunk>, key: Key) -> Self {
        let (cx, sy, cz) = key;
        let (lo, hi) = ((sy - 1).max(0), (sy + 1).min(15));
        let mut chunks = ChunkMap::default();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (x, z) = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                if let Some(c) = live.get(&(x, z)) {
                    let mut t = Chunk::empty(x, z);
                    for s in lo..=hi {
                        t.sections[s as usize] = c.sections[s as usize].clone();
                    }
                    t.height_map = c.height_map.clone();
                    t.biomes = c.biomes.clone();
                    chunks.insert((x, z), t);
                }
            }
        }
        Self { key, lo, hi, chunks, light: crate::client_light::window(cx, cz, lo, hi) }
    }

    /// Whether the copy still equals the world `live` (everything the mesh may read).
    pub fn matches(&self, live: &ChunkMap<Chunk>) -> bool {
        let (cx, _, cz) = self.key;
        if !crate::client_light::window_matches(&self.light, cx, cz, self.lo, self.hi) {
            return false;
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                let pos = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                match (self.chunks.get(&pos), live.get(&pos)) {
                    (None, None) => {}
                    (Some(t), Some(c)) => {
                        if t.height_map != c.height_map || t.biomes != c.biomes {
                            return false;
                        }
                        if !(self.lo..=self.hi).all(|s| same_section(&t.sections[s as usize], &c.sections[s as usize])) {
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

/// The workers and their results, keyed by section.
pub struct MeshAhead {
    pool: Pool<Key, Job, Done>,
    workers: usize,
    /// Counters for the frame log: meshes used, refused (changed / escaped / other settings), not done in time.
    pub used: u64,
    pub refused: u64,
    pub late: u64,
}

impl MeshAhead {
    pub fn new(workers: usize, jitter: Option<u64>) -> Self {
        let pool = Pool::new("mesh-ahead", workers, 4 * workers + 64, jitter, below_normal_priority, |_, key: Key, job: Job| {
            let bound = ViewBound { lo: job.input.lo, hi: job.input.hi, escaped: std::cell::Cell::new(false) };
            let e = &job.env;
            let mut mesh = render_world::compile_chunk_in(&job.input.chunks, &e.atlas, &e.colors, e.fancy, e.ao, e.has_sky, key, Some(&bound), job.input.light.as_ref());
            if let (Some(p), Some(m)) = (e.preparer.as_ref(), mesh.as_mut()) {
                m.prepared = p.prepare([m.layers[0].as_ref(), m.layers[1].as_ref()]);
            }
            Done { env: job.env, input: job.input, mesh: (!bound.escaped.get()).then_some(mesh) }
        });
        Self { pool, workers, used: 0, refused: 0, late: 0 }
    }

    /// The mesh of section `key` made ahead, if it is the one `compile_chunk` would make now from `live` with `env`
    /// (the module docs); None: mesh it inline. Forgets the key either way.
    pub fn take(&mut self, key: Key, live: &ChunkMap<Chunk>, env: &MeshEnv) -> Option<Option<CompiledChunk>> {
        if !self.pool.knows(&key) {
            return None;
        }
        // the main thread never waits for a worker (on a busy machine a worker may not get a core for a while): a job
        // that is not done yet is dropped and the section meshed inline
        if !self.pool.is_done(&key) {
            self.pool.discard(&key);
            self.late += 1;
            return None;
        }
        match self.pool.take_or_withdraw(&key) {
            Ok(d) => {
                if d.env.same(env) && d.input.matches(live) {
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

    /// Forgets what was made ahead for sections whose blocks or light changed since (the dirty marks): a hint only,
    /// the check in [`MeshAhead::take`] decides.
    pub fn forget(&mut self, keys: impl IntoIterator<Item = Key>) {
        for k in keys {
            if self.pool.knows(&k) {
                self.pool.discard(&k);
            }
        }
    }

    /// Queues the sections `MeshQueue` is likely to pick next (its order: visible first, then the nearer, then the
    /// lower id) while the workers have room.
    pub fn predict(&mut self, queue: &MeshQueue, cam: (f64, f64, f64), live: &ChunkMap<Chunk>, env: &MeshEnv) {
        let (queued, running, held) = self.pool.sizes();
        let busy = queued + running;
        let room = (4 * self.workers).saturating_sub(busy);
        if room == 0 || queue.is_empty() {
            return;
        }
        // results nobody took (sections that left the queue another way, or a guess that did not come true)
        if held > 2 * self.workers + 32 {
            self.pool.evict_to(self.workers + 16);
        }
        let mut n = 0;
        for key in queue.likely_next(cam, room + busy + held.min(4 * self.workers)) {
            if n == room {
                break;
            }
            if self.pool.knows(&key) || !(0..16).contains(&key.1) {
                continue;
            }
            // (a section that is not there draws nothing: no job)
            if live.get(&(key.0, key.2)).is_none_or(|c| c.sections[key.1 as usize].is_none()) {
                continue;
            }
            let job = Job { env: env.clone(), input: MeshInput::capture(live, key) };
            if self.pool.submit(key, job) {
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
        for (i, &(cx, cz)) in cols.iter().enumerate() {
            let (fancy, ao) = [(true, 2), (false, 0), (true, 1)][i % 3];
            for sy in 0..16 {
                let key = (cx, sy, cz);
                let inline = render_world::compile_chunk(&live, &atlas, &colors, fancy, ao, true, key);
                let input = MeshInput::capture(&live, key);
                assert!(input.matches(&live));
                let bound = ViewBound { lo: input.lo, hi: input.hi, escaped: std::cell::Cell::new(false) };
                let copy = render_world::compile_chunk_in(&input.chunks, &atlas, &colors, fancy, ao, true, key, Some(&bound), input.light.as_ref());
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
        let key = (sx, 3, sz);
        let input = MeshInput::capture(&live, key);
        let matches_after = |f: &dyn Fn(&mut ChunkMap<Chunk>)| {
            let mut w = live.clone();
            f(&mut w);
            input.matches(&w)
        };
        assert!(!matches_after(&|w| w.get_mut(&(sx + 1, sz)).unwrap().sections[4].as_mut().unwrap().blocks[17] ^= 1));
        assert!(!matches_after(&|w| w.get_mut(&(sx - 1, sz - 1)).unwrap().sections[2].as_mut().unwrap().block_light[100] ^= 0x10));
        assert!(!matches_after(&|w| w.get_mut(&(sx, sz)).unwrap().sections[3].as_mut().unwrap().data[3] ^= 1));
        assert!(!matches_after(&|w| w.get_mut(&(sx, sz + 1)).unwrap().height_map[9] += 1));
        assert!(!matches_after(&|w| w.get_mut(&(sx, sz + 1)).unwrap().biomes[9] ^= 1));
        assert!(!matches_after(&|w| {
            w.remove(&(sx + 1, sz + 1));
        }));
        assert!(!matches_after(&|w| w.get_mut(&(sx, sz)).unwrap().sections[4] = None));
        assert!(matches_after(&|w| {
            w.get_mut(&(sx, sz)).unwrap().sections[1].as_mut().unwrap().blocks[0] ^= 1;
        }));
        assert!(matches_after(&|w| w.get_mut(&(sx + 2, sz)).unwrap().sections[3].as_mut().unwrap().blocks[0] ^= 1));
    }
}
