//! LOD slice L2, the client's side (`docs/extensions/lod/PLAN.md` sections 5 and 9; **not vanilla**, an extension; needs `lod` and the Vulkan
//! renderer): in a single-player world the chunks the client holds and the chunks the save holds become distant-terrain sections in
//! `<game dir>/lodcache/local/<world uid>/`. L3 draws that cache beyond the real chunks (`lod_draw`, `lod_render`, `render_vk::lod`).
//!
//! **The frame thread** only (1) notes which chunks arrived, changed or left, (2) once a tick copies at most [`SNAPSHOTS_PER_TICK`] chunks that have
//! been quiet for a while into plain snapshots (`mc_core::lod_vox::ChunkSnapshot`: a few memcpys, no block entities) and (3) hands them, and a
//! save-import request, to the worker threads of `mc_core::lod_ingest`. Voxelizing, mips, compression and every file access run there. With the
//! setting off, in the Nether, on a server or without Vulkan nothing is created and these hooks are no-ops.

use mc_core::chunk::Chunk;
use mc_core::lod_ingest::{ImportPlan, LodIngest};
use mc_core::lod_vox::ChunkSnapshot;
use mc_core::world::World;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A chunk that just arrived is voxelized after this much quiet (the client lights it as the neighbours arrive).
pub const LOAD_QUIET: Duration = Duration::from_secs(3);
/// A chunk with a block change is voxelized again after this much quiet (a build or a fight is not re-ingested block by block).
pub const EDIT_QUIET: Duration = Duration::from_secs(5);
/// GP-1 R1: with the full detail ring on, a chunk beyond N - 2 is voxelized again this soon after a block or light change (the distant terrain draws it
/// from there; the changes of the chunks inside stay at [`EDIT_QUIET`]).
pub const RING_EDIT_QUIET: Duration = Duration::from_millis(500);
/// Snapshots the frame thread may copy in one tick (about 10 microseconds each).
pub const SNAPSHOTS_PER_TICK: usize = 4;
/// The player moved this many chunks from where the save import was planned: plan it again.
pub const REPLAN_CHUNKS: i32 = 24;
/// The save import reaches this far past the LOD distance (chunks).
pub const IMPORT_MARGIN: i32 = 32;

/// Where a single-player world lives.
#[derive(Clone, Debug)]
pub struct LodSite {
    pub game_dir: PathBuf,
    /// The world's folder (`saves/<name>`).
    pub save_dir: PathBuf,
}

/// Chunks waiting to be ingested, each with the moment it is due; a later note moves the moment back.
#[derive(Default)]
pub struct Debounce {
    due: HashMap<(i32, i32), Instant>,
}

impl Debounce {
    pub fn touch(&mut self, key: (i32, i32), due: Instant) {
        self.due.insert(key, due);
    }

    pub fn forget(&mut self, key: (i32, i32)) {
        self.due.remove(&key);
    }

    pub fn len(&self) -> usize {
        self.due.len()
    }

    /// Up to `max` chunks whose moment has come, nearest to `center` first; they leave the set.
    pub fn take_due(&mut self, now: Instant, max: usize, center: (i32, i32)) -> Vec<(i32, i32)> {
        let mut ready: Vec<(i64, (i32, i32))> =
            self.due.iter().filter(|(_, &t)| t <= now).map(|(&k, _)| (dist2(k, center), k)).collect();
        if ready.is_empty() {
            return Vec::new();
        }
        ready.sort_unstable();
        ready.truncate(max);
        let keys: Vec<(i32, i32)> = ready.into_iter().map(|(_, k)| k).collect();
        for k in &keys {
            self.due.remove(k);
        }
        keys
    }
}

fn dist2(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dz) = ((a.0 - b.0) as i64, (a.1 - b.1) as i64);
    dx * dx + dz * dz
}

/// The folder of a world's cache: `<game dir>/lodcache/local/<folder>-<id>`. The id lives in the save (`lod-world-id.txt`: the folder name, then
/// 16 hex digits) so that a world deleted and made again under the same name starts with an empty cache, and a copied folder gets its own.
pub fn cache_root(site: &LodSite) -> PathBuf {
    let folder = site.save_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "world".into());
    let file = site.save_dir.join("lod-world-id.txt");
    let known = std::fs::read_to_string(&file).ok().and_then(|t| {
        let mut l = t.lines();
        let (name, id) = (l.next()?.trim().to_string(), l.next()?.trim().to_string());
        (name == folder && id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
    });
    let id = known.unwrap_or_else(|| {
        let id = format!("{:016x}", rand::random::<u64>());
        let _ = std::fs::write(&file, format!("{folder}\n{id}\n"));
        id
    });
    mc_lod::key::client_cache_dir(&site.game_dir, "local", &format!("{folder}-{id}"))
}

/// The region folder of a dimension in a save (`None`: LOD does not cover the dimension; the Nether has a ceiling and thick fog).
pub fn region_dir(save_dir: &Path, dimension: i32) -> Option<PathBuf> {
    match dimension {
        0 => Some(save_dir.join("region")),
        1 => Some(save_dir.join("DIM1").join("region")),
        _ => None,
    }
}

pub struct LodClient {
    ingest: Option<LodIngest>,
    dim: i32,
    has_sky: bool,
    region_dir: PathBuf,
    pending: Debounce,
    /// Where (and the LOD distance) the save import was last planned.
    planned: Option<(i32, i32)>,
    distance: i32,
    cache_mb: u32,
    /// GP-1 R1: N (chunks) of the full detail ring while it is on, and the player's chunk of the last tick.
    ring: Option<i32>,
    center: (i32, i32),
    /// Snapshots handed to the workers (the debug line).
    pub submitted: u64,
    /// L3: the drawing side (the view that picks and meshes sections, and the renderer's pass); None without the Vulkan terrain.
    #[cfg(feature = "vulkan")]
    draw: Option<crate::lod_draw::LodDraw>,
    /// The cache's change notes the drawing side has not seen.
    #[cfg(feature = "vulkan")]
    changed: Vec<mc_lod::SectionKey>,
    #[cfg(feature = "vulkan")]
    draw_wait: u32,
}

impl LodClient {
    /// Opens the cache of the world and starts the workers; `None` when the dimension is not covered or the cache cannot be opened (logged once).
    pub fn start(site: &LodSite, dimension: i32, has_sky: bool, distance_chunks: u32, cache_mb: u32) -> Option<LodClient> {
        let region_dir = region_dir(&site.save_dir, dimension)?;
        let root = cache_root(site);
        match LodIngest::open(&root, cache_mb as u64 * 1024 * 1024, mc_lod::DEFAULT_TOP_LEVEL) {
            Ok(ingest) => Some(LodClient {
                #[cfg(feature = "vulkan")]
                draw: crate::lod_draw::LodDraw::start(ingest.store_handle()),
                #[cfg(feature = "vulkan")]
                changed: Vec::new(),
                #[cfg(feature = "vulkan")]
                draw_wait: 0,
                ingest: Some(ingest),
                dim: dimension,
                has_sky,
                region_dir,
                pending: Debounce::default(),
                planned: None,
                distance: distance_chunks as i32,
                cache_mb,
                ring: None,
                center: (0, 0),
                submitted: 0,
            }),
            Err(e) => {
                eprintln!("[lod] the terrain cache {} could not be opened: {e}", root.display());
                None
            }
        }
    }

    pub fn dimension(&self) -> i32 {
        self.dim
    }

    /// The numbers the settings can change while playing.
    pub fn apply_settings(&mut self, distance_chunks: u32, cache_mb: u32) {
        if distance_chunks as i32 != self.distance {
            self.distance = distance_chunks as i32;
            self.planned = None; // plan the import again for the new reach
        }
        if cache_mb != self.cache_mb {
            self.cache_mb = cache_mb;
            if let Some(i) = &self.ingest {
                i.store().set_budget(cache_mb as u64 * 1024 * 1024);
            }
        }
    }

    /// GP-1 R1: the full detail ring's N (`None`: off). Changes of the chunks beyond N - 2 are voxelized again within [`RING_EDIT_QUIET`].
    pub fn set_ring(&mut self, n: Option<i32>) {
        self.ring = n;
    }

    /// How long a change in chunk (cx, cz) waits before its snapshot.
    fn edit_quiet(&self, cx: i32, cz: i32) -> Duration {
        match self.ring {
            Some(n) if (cx - self.center.0).abs().max((cz - self.center.1).abs()) > n - 2 => RING_EDIT_QUIET,
            _ => EDIT_QUIET,
        }
    }

    /// The light of a block's neighbourhood changed (with the ring on, the chunk's distant terrain follows; without it light changes are not noted).
    pub fn light_changed(&mut self, x: i32, z: i32, now: Instant) {
        if self.ring.is_some() {
            self.chunk_changed(x >> 4, z >> 4, now);
        }
    }

    /// A chunk packet put chunk (cx, cz) in the world.
    pub fn chunk_loaded(&mut self, cx: i32, cz: i32, now: Instant) {
        if let Some(i) = &self.ingest {
            i.mark_live(cx, cz);
        }
        self.pending.touch((cx, cz), now + LOAD_QUIET);
    }

    /// Part of a loaded chunk changed (a partial chunk packet, a band, a block).
    pub fn chunk_changed(&mut self, cx: i32, cz: i32, now: Instant) {
        let quiet = self.edit_quiet(cx, cz);
        self.pending.touch((cx, cz), now + quiet);
    }

    /// A block change at block column (x, z).
    pub fn block_changed(&mut self, x: i32, z: i32, now: Instant) {
        self.chunk_changed(x >> 4, z >> 4, now);
    }

    pub fn chunk_unloaded(&mut self, cx: i32, cz: i32) {
        if let Some(i) = &self.ingest {
            i.unmark_live(cx, cz);
        }
        self.pending.forget((cx, cz));
    }

    /// Notes every chunk the world holds as just loaded (the cache was opened with chunks already there).
    pub fn adopt_world(&mut self, world: &World, now: Instant) {
        let keys: Vec<(i32, i32)> = world.chunk_map().keys().copied().collect();
        for (cx, cz) in keys {
            self.chunk_loaded(cx, cz, now);
        }
    }

    /// Once a tick: snapshots of the chunks that are due go to the workers, the mip rebuild is checked, and the save import is planned when the
    /// player has moved. `center` is the player's chunk.
    pub fn tick(&mut self, world: &World, center: (i32, i32), now: Instant) {
        self.center = center;
        let Some(ingest) = self.ingest.as_ref() else { return };
        ingest.tick_flush();
        // (the drawing side reads the notes; without it they must not pile up)
        #[cfg(feature = "vulkan")]
        {
            let notes = ingest.take_changed();
            if self.draw.is_some() {
                self.changed.extend(notes);
            }
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = ingest.take_changed();
        for chunk_key in self.pending.take_due(now, SNAPSHOTS_PER_TICK, center) {
            let Some(chunk) = world.chunk(chunk_key.0, chunk_key.1) else { continue };
            let snap = snapshot(chunk);
            let prio = dist2(chunk_key, center) as u64;
            ingest.submit_chunks(self.dim as i8, self.has_sky, prio, vec![snap]);
            self.submitted += 1;
        }
        let moved = self.planned.is_none_or(|p| (p.0 - center.0).abs().max((p.1 - center.1).abs()) >= REPLAN_CHUNKS);
        if moved {
            self.planned = Some(center);
            ingest.plan_import(ImportPlan {
                region_dir: self.region_dir.clone(),
                dim: self.dim as i8,
                has_sky: self.has_sky,
                center,
                radius: self.distance + IMPORT_MARGIN,
            });
        }
    }

    /// L3, once a tick after [`LodClient::tick`]: the drawing side picks, meshes and uploads sections.
    #[cfg(feature = "vulkan")]
    pub fn draw_tick(&mut self, args: crate::lod_draw::DrawArgs<'_>) {
        let changed = std::mem::take(&mut self.changed);
        // (the terrain may not exist yet when the cache opens, a world that starts straight away: the drawing side is asked for again once a second)
        self.draw_wait = self.draw_wait.wrapping_add(1);
        if self.draw.is_none() && self.draw_wait.is_multiple_of(20) {
            if let Some(i) = self.ingest.as_ref() {
                self.draw = crate::lod_draw::LodDraw::start(i.store_handle());
            }
        }
        if let Some(d) = self.draw.as_mut() {
            d.tick(&args, &changed);
        }
    }

    /// The debug line of the drawing side.
    #[cfg(feature = "vulkan")]
    pub fn draw_line(&self) -> Option<String> {
        let d = self.draw.as_ref()?;
        let (v, r) = (d.stats(), d.renderer_stats());
        Some(format!(
            "view {:?} | pass {} sections {} quads {} arenas, {} dropped | {} columns meshed",
            v, r.resident, r.resident_quads, r.arenas, r.dropped_uploads, d.meshed_columns
        ))
    }

    /// Chunks waiting for their quiet time.
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// What the workers did (the debug line).
    pub fn stats(&self) -> Option<mc_core::lod_ingest::IngestStats> {
        self.ingest.as_ref().map(|i| i.stats())
    }

}

impl Drop for LodClient {
    /// Ends the workers on a thread of their own: the service waits for the job that runs and rebuilds the mips, which must not hold a frame.
    fn drop(&mut self) {
        if let Some(ingest) = self.ingest.take() {
            let _ = std::thread::Builder::new().name("lod-close".into()).spawn(move || drop(ingest));
        }
    }
}

fn snapshot(chunk: &Chunk) -> ChunkSnapshot {
    ChunkSnapshot::take(chunk)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn a_chunk_is_due_after_its_quiet_time_and_an_edit_moves_it_back() {
        let mut d = Debounce::default();
        let now = t0();
        d.touch((1, 1), now + LOAD_QUIET);
        assert!(d.take_due(now, 10, (0, 0)).is_empty());
        assert!(d.take_due(now + Duration::from_secs(2), 10, (0, 0)).is_empty());
        // an edit at +2 s: due at +7 s
        d.touch((1, 1), now + Duration::from_secs(2) + EDIT_QUIET);
        assert!(d.take_due(now + Duration::from_secs(4), 10, (0, 0)).is_empty());
        assert_eq!(d.take_due(now + Duration::from_secs(8), 10, (0, 0)), vec![(1, 1)]);
        assert_eq!(d.len(), 0, "taken");
    }

    #[test]
    fn the_nearest_chunks_go_first_and_at_most_max_a_tick() {
        let mut d = Debounce::default();
        let now = t0();
        for k in [(9, 9), (1, 0), (0, 3), (-5, 5), (0, 1)] {
            d.touch(k, now);
        }
        assert_eq!(d.take_due(now, 2, (0, 0)), vec![(0, 1), (1, 0)]);
        assert_eq!(d.len(), 3);
        assert_eq!(d.take_due(now, 10, (0, 0)), vec![(0, 3), (-5, 5), (9, 9)]);
    }

    #[test]
    fn an_unloaded_chunk_is_forgotten() {
        let mut d = Debounce::default();
        d.touch((2, 2), t0());
        d.forget((2, 2));
        d.forget((7, 7));
        assert!(d.take_due(t0() + Duration::from_secs(60), 10, (0, 0)).is_empty());
    }

    #[test]
    fn with_the_ring_a_far_change_is_voxelized_within_half_a_second_and_a_near_one_waits() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let world = world_with(&[(0, 0), (20, 0)]);
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let now = t0();
        lod.tick(&world, (0, 0), now);
        // without the ring both wait EDIT_QUIET
        lod.block_changed(20 * 16, 0, now);
        assert!(lod.pending.take_due(now + Duration::from_millis(600), 10, (0, 0)).is_empty());
        lod.pending.forget((20, 0));
        // with it (N 8: chunks past 6 count as far): the far one is due at 0.5 s, the near one still waits 5 s
        lod.set_ring(Some(8));
        lod.block_changed(20 * 16, 0, now);
        lod.light_changed(0, 0, now);
        lod.light_changed(3 * 16, 0, now);
        assert_eq!(lod.pending.take_due(now + Duration::from_millis(600), 10, (0, 0)), vec![(20, 0)]);
        assert!(lod.pending.take_due(now + Duration::from_secs(4), 10, (0, 0)).is_empty(), "inside N - 2 the quiet time is the old one");
        assert_eq!(lod.pending.take_due(now + Duration::from_secs(6), 10, (0, 0)).len(), 2);
        // a light change without the ring is not noted at all
        lod.set_ring(None);
        lod.light_changed(20 * 16, 0, now);
        assert_eq!(lod.waiting(), 0);
    }

    #[test]
    fn only_the_overworld_and_the_end_are_covered() {
        let s = Path::new("saves/w");
        assert_eq!(region_dir(s, 0), Some(s.join("region")));
        assert_eq!(region_dir(s, 1), Some(s.join("DIM1").join("region")));
        assert_eq!(region_dir(s, -1), None, "the Nether has a ceiling");
        assert_eq!(region_dir(s, 7), None);
    }

    #[test]
    fn the_cache_folder_belongs_to_the_world_not_to_its_name() {
        let game = tempfile::tempdir().unwrap();
        let saves = tempfile::tempdir().unwrap();
        let save = saves.path().join("New World");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save.clone() };
        let a = cache_root(&site);
        assert_eq!(cache_root(&site), a, "stable across calls and sessions");
        assert!(a.starts_with(game.path().join("lodcache").join("local")));
        // deleted and created again under the same name: a new id
        std::fs::remove_file(save.join("lod-world-id.txt")).unwrap();
        assert_ne!(cache_root(&site), a);
        // a copied folder (the id file names the old folder) does not share the cache
        let copy = saves.path().join("Copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(save.join("lod-world-id.txt"), copy.join("lod-world-id.txt")).unwrap();
        let c = cache_root(&LodSite { game_dir: game.path().to_path_buf(), save_dir: copy });
        assert_ne!(c, cache_root(&site));
    }

    /// A world with some stone chunks.
    fn world_with(chunks: &[(i32, i32)]) -> World {
        let mut w = World::new(true);
        for &(cx, cz) in chunks {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..20 {
                        c.set_block(x, y, z, 1, 0, true);
                    }
                }
            }
            w.insert_chunk(c);
        }
        w
    }

    #[test]
    fn loaded_chunks_reach_the_cache_after_their_quiet_time_and_unloaded_ones_do_not() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let world = world_with(&[(0, 0), (1, 0), (5, 5)]);
        let mut lod = LodClient::start(&site, 0, true, 80, 256).expect("the cache opens");
        let now = t0();
        for (cx, cz) in [(0, 0), (1, 0), (5, 5)] {
            lod.chunk_loaded(cx, cz, now);
        }
        lod.chunk_unloaded(5, 5);
        lod.tick(&world, (0, 0), now);
        assert_eq!(lod.submitted, 0, "not quiet yet");
        lod.tick(&world, (0, 0), now + LOAD_QUIET);
        assert_eq!(lod.submitted, 2);
        // the workers do the rest (the tick also finds the mip rebuild due once the writes were quiet)
        let t = Instant::now();
        loop {
            lod.tick(&world, (0, 0), now + LOAD_QUIET);
            let s = lod.ingest.as_ref().unwrap().store();
            if s.get(mc_lod::SectionKey::new(0, 0, 0, 0, 0)).unwrap().is_some() && s.get(mc_lod::SectionKey::new(0, 3, 0, 0, 0)).unwrap().is_some() {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "the cache is written in the background");
            std::thread::sleep(Duration::from_millis(20));
        }
        let store = lod.ingest.as_ref().unwrap().store();
        let s = store.get(mc_lod::SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(mc_lod::voxel::block_id(s.get(1, 1, 1)), 1);
        assert!(store.get(mc_lod::SectionKey::new(0, 0, 2, 0, 2)).unwrap().is_none(), "chunk (5,5) was unloaded before it was due");
        drop(lod.ingest.take()); // (here, before the folder goes)
    }

    #[test]
    fn a_chunk_missing_from_the_world_when_due_is_skipped_and_a_second_dimension_is_not_covered() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        assert!(LodClient::start(&site, -1, false, 80, 256).is_none());
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let now = t0();
        lod.chunk_loaded(3, 3, now);
        lod.tick(&World::new(true), (0, 0), now + LOAD_QUIET);
        assert_eq!(lod.submitted, 0);
        assert_eq!(lod.waiting(), 0);
    }

    #[test]
    fn the_import_is_planned_once_and_again_after_the_player_moved_far() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let w = World::new(true);
        lod.tick(&w, (0, 0), t0());
        assert_eq!(lod.planned, Some((0, 0)));
        lod.tick(&w, (REPLAN_CHUNKS - 1, 0), t0());
        assert_eq!(lod.planned, Some((0, 0)), "close: kept");
        lod.tick(&w, (REPLAN_CHUNKS, 0), t0());
        assert_eq!(lod.planned, Some((REPLAN_CHUNKS, 0)));
        lod.apply_settings(120, 512);
        assert_eq!(lod.planned, None, "a new reach plans again");
    }
}
