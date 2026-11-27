//! LOD slice L2 (`docs/extensions/lod/PLAN.md` section 9): the ingest service. It turns chunks into LOD sections **on worker threads** and keeps the
//! store's mips current; the frame / tick thread only hands over chunk snapshots ([`LodIngest::submit_chunks`]), tells which chunks it holds
//! ([`LodIngest::mark_live`]), asks for a save import ([`LodIngest::plan_import`]) and calls [`LodIngest::tick_flush`] once a tick (a timer check,
//! at most one queued job). Nothing here touches a `World`; a chunk is a clone the caller made, or is read from the region files like the far ring
//! does ([`crate::far_read`]: read-only, never generated, never entering a world).
//!
//! Two pools of one thread each: **live** (snapshots of chunks the game holds; nearest first) and **import** (the save's region files of explored
//! land that is not loaded now; one long job, cancelled by an epoch when the player has moved on or the service is dropped). Level-0 writes are
//! immediate; the mips above are rebuilt in batches ([`LodIngest::tick_flush`]: after the writes were quiet for 400 ms, at the latest 3 s after the
//! first, or at 128 pending sections), because sixteen neighbouring chunks share their parents. Commits are serialized by one lock.
//!
//! The store is a cache: an I/O error is counted and remembered ([`IngestStats::errors`], [`LodIngest::last_error`]), never panics, never stops the
//! game. A crash can lose the mips of the last few seconds (the L0 sections are durable); they are rebuilt when those sections change again.

use crate::far_read::{FarRead, FarReader};
use crate::lod_vox::{self, ChunkColumn, ChunkSnapshot};
use mc_lod::mip::update_pyramid_reach;
use mc_lod::{voxel, JobPool, LodStore, Section, SectionKey, Source};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The write burst is over: rebuild the mips after this much quiet.
const IDLE_FLUSH: Duration = Duration::from_millis(400);
/// ... but never later than this after the first pending write.
const MAX_LAG: Duration = Duration::from_secs(3);
/// ... or when this many level-0 sections wait.
const BIG_BATCH: usize = 128;
/// Chunks voxelized between two level-0 commits of an import.
const IMPORT_BATCH: usize = 32;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_secs() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

/// What the service counted since it was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IngestStats {
    /// Chunk snapshots voxelized (live).
    pub live_chunks: u64,
    /// Chunks read from the save and voxelized.
    pub imported_chunks: u64,
    pub imported_regions: u64,
    /// Level-0 sections written or removed.
    pub l0_written: u64,
    /// Mip rebuilds run.
    pub pyramid_flushes: u64,
    pub errors: u64,
    /// Wall nanoseconds the worker jobs ran (the work is CPU bound; the measurements of LOD-SERVER-CACHE compare them): live snapshots (voxelize + commit), the
    /// save import and refresh, the mip rebuilds, and the sections a server sent (decode + put).
    pub live_ns: u64,
    pub import_ns: u64,
    pub mips_ns: u64,
    pub remote_ns: u64,
    /// SEEDGEN-LOD: column nodes the seed source put in the store, and the wall nanoseconds of the puts (the generating itself is counted by the source).
    pub seed_nodes: u64,
    pub seed_put_ns: u64,
}

#[derive(Default)]
struct Counters {
    seed_nodes: AtomicU64,
    seed_put_ns: AtomicU64,
    live_chunks: AtomicU64,
    imported_chunks: AtomicU64,
    imported_regions: AtomicU64,
    l0_written: AtomicU64,
    pyramid_flushes: AtomicU64,
    errors: AtomicU64,
    live_ns: AtomicU64,
    import_ns: AtomicU64,
    mips_ns: AtomicU64,
    remote_ns: AtomicU64,
    /// Sleeps of an import or refresh that waits for the server's brake (tests: the job is inside a region).
    pause_waits: AtomicU64,
}

/// The mips waiting to be rebuilt: the level-0 keys written since the last rebuild.
struct Pyr {
    keys: BTreeSet<SectionKey>,
    first: Option<Instant>,
    last: Instant,
}

/// The size and time (seconds) of a region file.
type RegionStamp = (u64, u64);

struct Core {
    store: LodStore,
    top_level: u8,
    /// Serializes every read-modify-write of sections (commits and mip rebuilds).
    commit: Mutex<()>,
    pyr: Mutex<Pyr>,
    /// Keys written since the last [`LodIngest::take_changed`] (the renderer's feed, L3), each with the neighbours its change can reach (`mc_lod::mesh::neighbor_reach`,
    /// bit per face; the notes of one key add up).
    changed: Mutex<BTreeMap<SectionKey, u8>>,
    /// Chunks the game holds right now: the import leaves them to the live path (the save lags the loaded chunk).
    live: Mutex<HashSet<(i32, i32)>>,
    stats: Counters,
    epoch: AtomicU64,
    /// Set when the ingest is dropped: the import stops inside its region (a new plan lets the region under way finish: audit S6).
    closing: AtomicBool,
    last_error: Mutex<Option<String>>,
    /// Names of the threads that did any work (tests: nothing ran on the caller's thread).
    workers: Mutex<BTreeSet<String>>,
    /// LOD-SERVER-CACHE: the import waits while this is set (the server's tick brake).
    paused: AtomicBool,
    /// LOD-SERVER-CACHE: regions whose chunks are all in the store (imported this run, or found current): what a server may answer from.
    ready: Mutex<HashSet<(i8, i32, i32)>>,
    /// LOD-SERVER-CACHE (`ImportPlan::track_saves`): the save time of each chunk as last voxelized, so a refresh redoes only the chunks that were saved since.
    chunk_saved: Mutex<HashMap<(i8, i32, i32), i32>>,
    /// The size and time of each region file the last time the refresh looked.
    region_seen: Mutex<HashMap<(i8, i32, i32), RegionStamp>>,
    /// The client's side: column nodes (dim, level, x, z) whose server answer is in the store (`RemoteItem::ColumnEnd` / `Same` done).
    remote_done: Mutex<Vec<(i8, u8, i32, i32)>>,
    /// The store's folder (the import state files and the seed stamp marker live there).
    root: PathBuf,
    /// Counts the seed purges that dropped real data's `Mixed` sections (LOD data audit H2): an import that started before one stops, a new one is planned.
    purge_gen: AtomicU64,
    /// Set by such a purge: the next tick plans the import of the last plan again (the import state files are gone).
    reimport: AtomicBool,
    /// The cache has a save to import from (single player): the real part of a mixed section can be rebuilt from it, so a new sampler version drops them (see [`SeedSink::purge_stale`]).
    has_save: AtomicBool,
    /// The plan of the last [`LodIngest::plan_import`].
    last_plan: Mutex<Option<ImportPlan>>,
    /// Serializes the read-modify-write of the `import-d<dim>.txt` files.
    state_lock: Mutex<()>,
    /// Tests: every commit fails (a full disk).
    #[cfg(test)]
    fail_commits: AtomicBool,
    /// LOD cache fix M3: the lock on the store's folder (`lod_cache_admin::LOCK_FILE`), held until the last handle on the store is gone: no other process appends to
    /// the same region files, and the launcher does not delete them under it. `None` when the file system would not give one. Last: dropped after the store.
    _dir_lock: Option<std::fs::File>,
}

impl Core {
    /// The import state file of a dimension.
    fn state_path(&self, dim: i8) -> PathBuf {
        self.root.join(format!("import-d{dim}.txt"))
    }

    /// Records a region as imported (load, change, save under the state lock).
    fn record_imported(&self, dim: i8, rx: i32, rz: i32, stamp: RegionStamp) {
        let _g = lock(&self.state_lock);
        let path = self.state_path(dim);
        let mut st = ImportState::load(&path);
        st.0.insert((rx, rz), stamp);
        st.save(&path);
    }

    /// LOD data audit M4: the budget deleted these region files, so the save regions behind them are not imported any more: out of the import state files, the
    /// ready set, the refresh bookkeeping and the session set (the next import or refresh reads them again).
    fn forget_regions(&self, ids: &[mc_lod::RegionId], session: &Mutex<HashSet<(i8, i32, i32)>>) {
        if ids.is_empty() {
            return;
        }
        {
            let _g = lock(&self.state_lock);
            let mut dims: Vec<i8> = ids.iter().map(|r| r.dim).collect();
            dims.sort_unstable();
            dims.dedup();
            for dim in dims {
                let path = self.state_path(dim);
                let mut st = ImportState::load(&path);
                let before = st.0.len();
                for r in ids.iter().filter(|r| r.dim == dim) {
                    st.0.remove(&(r.x, r.z));
                }
                if st.0.len() != before {
                    st.save(&path);
                }
            }
        }
        let gone = |dim: i8, rx: i32, rz: i32| ids.iter().any(|r| r.dim == dim && r.x == rx && r.z == rz);
        lock(session).retain(|&(d, rx, rz)| !gone(d, rx, rz));
        lock(&self.ready).retain(|&(d, rx, rz)| !gone(d, rx, rz));
        lock(&self.region_seen).retain(|&(d, rx, rz), _| !gone(d, rx, rz));
        lock(&self.chunk_saved).retain(|&(d, cx, cz), _| !gone(d, cx >> 5, cz >> 5));
    }

    /// Queues sections for the next mip rebuild whose own content was removed (not changed): a level-0 key (its parents are rebuilt) or a higher one (rebuilt from
    /// its children: they go into the batch, whose parents it is).
    fn queue_removed(&self, keys: &[SectionKey]) {
        if keys.is_empty() {
            return;
        }
        let mut p = lock(&self.pyr);
        let now = Instant::now();
        p.first.get_or_insert(now);
        p.last = now;
        for k in keys {
            if k.level() == 0 {
                p.keys.insert(*k);
            } else {
                p.keys.extend((0..8).map(|i| k.child(i)));
            }
        }
    }

    fn fail(&self, what: &str, e: &dyn std::fmt::Display) {
        self.stats.errors.fetch_add(1, Ordering::Relaxed);
        *lock(&self.last_error) = Some(format!("{what}: {e}"));
    }

    /// Notes written keys whose change reaches every neighbour (the mips, removals, what a server or the seed sent).
    fn note_all(&self, keys: impl IntoIterator<Item = SectionKey>) {
        let mut c = lock(&self.changed);
        for k in keys {
            *c.entry(k).or_insert(0) |= mc_lod::mesh::ALL_FACES;
        }
    }

    fn note_worker(&self) {
        if let Some(n) = std::thread::current().name() {
            lock(&self.workers).insert(n.to_string());
        }
    }

    /// Writes the columns' level-0 sections. False when the store refused them (a full disk): the caller must not count what it read as imported.
    fn commit(&self, cols: &[ChunkColumn]) -> bool {
        let _g = lock(&self.commit);
        #[cfg(test)]
        if self.fail_commits.load(Ordering::Relaxed) {
            self.fail("commit", &"injected");
            return false;
        }
        match lod_vox::commit_l0(&self.store, cols, lod_vox::class_table()) {
            Ok(c) => {
                self.stats.l0_written.fetch_add(c.l0.len() as u64, Ordering::Relaxed);
                {
                    let mut ch = lock(&self.changed);
                    for &(k, faces) in &c.reach {
                        *ch.entry(k).or_insert(0) |= faces;
                    }
                }
                let mut p = lock(&self.pyr);
                let now = Instant::now();
                p.first.get_or_insert(now);
                p.last = now;
                p.keys.extend(c.l0);
                true
            }
            Err(e) => {
                self.fail("commit", &e);
                false
            }
        }
    }

    fn pyramid_due(&self) -> bool {
        let p = lock(&self.pyr);
        !p.keys.is_empty() && (p.last.elapsed() >= IDLE_FLUSH || p.first.is_some_and(|f| f.elapsed() >= MAX_LAG) || p.keys.len() >= BIG_BATCH)
    }

    /// Rebuilds the mips above the pending level-0 sections (`force`: whatever the timers say). False when the rebuild failed (the keys stay queued).
    fn flush_pyramid(&self, force: bool) -> bool {
        if !force && !self.pyramid_due() {
            return true;
        }
        // (the lock first, then the keys: a flush that finds the keys gone must find their mips built. Taking the keys first let a forced flush of the
        // import return at once while the live worker, which had the keys, still waited for the lock: the region was marked ready before its mips existed)
        let _g = lock(&self.commit);
        let keys: Vec<SectionKey> = {
            let mut p = lock(&self.pyr);
            p.first = None;
            std::mem::take(&mut p.keys).into_iter().collect()
        };
        if keys.is_empty() {
            return true;
        }
        let t0 = Instant::now();
        let r = update_pyramid_reach(&self.store, &keys, lod_vox::class_table(), self.top_level);
        self.stats.mips_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        match r {
            Ok(touched) => {
                self.stats.pyramid_flushes.fetch_add(1, Ordering::Relaxed);
                // (LOD-MEM-D: each mip names the neighbours its rewrite can reach, as the level-0 commit does)
                let mut ch = lock(&self.changed);
                for (k, faces) in touched {
                    *ch.entry(k).or_insert(0) |= faces;
                }
                true
            }
            Err(e) => {
                self.fail("mips", &e);
                // (try again with the next batch)
                lock(&self.pyr).keys.extend(keys);
                false
            }
        }
    }
}

/// What a worker job reports (drained by [`LodIngest::tick_flush`]; the numbers are in the counters already).
enum Outcome {
    Done,
}

/// A save import: which region files to read and where the player is.
#[derive(Clone, Debug)]
pub struct ImportPlan {
    /// `<world>/region` (the dimension's folder).
    pub region_dir: PathBuf,
    pub dim: i8,
    pub has_sky: bool,
    /// The player's chunk.
    pub center: (i32, i32),
    /// Chunks; regions farther than this from `center` are left for later.
    pub radius: i32,
    /// LOD-SERVER-CACHE: more centres (the server's other players); a region within `radius` of any centre is imported.
    pub more: Vec<(i32, i32)>,
    /// LOD-SERVER-CACHE: remember each chunk's save time (for [`LodIngest::plan_refresh`]) and mark finished regions ready.
    pub track_saves: bool,
}

/// LOD-SERVER-CACHE: look again at region files that changed since they were imported, and voxelize only the chunks whose save time moved.
#[derive(Clone, Debug)]
pub struct RefreshPlan {
    pub region_dir: PathBuf,
    pub dim: i8,
    pub has_sky: bool,
    /// Region coordinates (rx, rz) to look at.
    pub regions: Vec<(i32, i32)>,
}

/// LOD-SERVER-CACHE: what a client sent for the cache (decoded on the live worker, never on the caller's thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteItem {
    /// One section's stored bytes (`mc_lod::codec`).
    Section { key: SectionKey, bytes: Vec<u8> },
    /// A column node is complete: it holds exactly these rows; any other section of it is dropped.
    ColumnEnd { dim: i8, level: u8, x: i32, z: i32, rows: Vec<i16> },
    /// The node is as the cache has it.
    Same { dim: i8, level: u8, x: i32, z: i32 },
}

/// How much of a column node the store already holds (see [`SeedSink::coverage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Nothing, or seed sections of another stamp: make the node.
    Missing,
    /// Real data over part of the node: make the node, its open air is filled from the seed.
    Partial,
    /// The node is made (from the seed with this stamp) or real all over: nothing to do.
    Full,
}

/// SEEDGEN-LOD (slice S4): where the seed source's workers put what the sampler made. Every call runs on the caller's (worker) thread under the ingest's commit
/// lock, like a commit of chunks; real data always wins: a seed section never replaces voxels that real chunks wrote, it only fills the open air of a section
/// that has real data over part of it (which becomes `Mixed`).
#[derive(Clone)]
pub struct SeedSink(Arc<Core>);

impl SeedSink {
    /// The cache has a save to import from (single player): the real part of a mixed section can then be rebuilt from it.
    pub fn set_has_save(&self, has_save: bool) {
        self.0.has_save.store(has_save, Ordering::Release);
    }

    /// The cache meets the seed source of `current` stamp for a world of `lineage` (`SeedInfo::lineage`: seed, bounds and generator config, without the engine and
    /// sampler versions).
    /// - Another lineage (a changed config, a content pack, a seed; user 2026-11-18: "cache of purely seed-generated chunks should be wiped when a server makes any
    ///   world gen changes"): every seed section of another stamp is removed and the keys returned, so the view asks for them again. Real sections are kept. The mixed
    ///   ones (real voxels with the old seed fill) are dropped only when the cache has a save to import from (the import rebuilds their real part with the new fill);
    ///   a server's client-built cache keeps them: that real data cannot be rebuilt.
    /// - The same lineage made by another sampler or engine version (LOD keep-cache, "regenerate only what is stale"): the older seed sections keep their stamp, stay
    ///   drawn, and the workers replace each one when its node is asked for ([`SeedSink::coverage`] says `Missing` for a stamp that is not the current one). Mixed
    ///   sections are dropped and re-imported only with a save, as above.
    ///
    /// A cache from before the lineage marker is taken as the same lineage.
    pub fn purge_stale(&self, current: u32, lineage: u32) -> Vec<SectionKey> {
        let core = &self.0;
        let _g = lock(&core.commit);
        let stamp_marker = core.root.join("seed-stamp.txt");
        let lineage_marker = core.root.join("seed-lineage.txt");
        let (want, want_lineage) = (current.to_string(), lineage.to_string());
        let have_lineage = std::fs::read_to_string(&lineage_marker).unwrap_or_default();
        let have_lineage = have_lineage.trim();
        let other_world = !have_lineage.is_empty() && have_lineage != want_lineage;
        let has_save = core.has_save.load(Ordering::Acquire);
        let stamp_changed = std::fs::read_to_string(&stamp_marker).is_ok_and(|t| t.trim() != want);
        if !other_world && !(stamp_changed && has_save) {
            if std::fs::read_to_string(&stamp_marker).unwrap_or_default().trim() != want {
                let _ = std::fs::write(&stamp_marker, format!("{want}\n"));
            }
            if have_lineage != want_lineage {
                let _ = std::fs::write(&lineage_marker, format!("{want_lineage}\n"));
            }
            return Vec::new();
        }
        let mut keys = match if other_world { core.store.purge_stale_seed(current) } else { Ok(Vec::new()) } {
            Ok(keys) => keys,
            Err(e) => {
                core.fail("seed purge", &e);
                Vec::new()
            }
        };
        // LOD data audit H2: the sections that mix real voxels with seed terrain carry the stamp of the real data, so the store keeps the stamp its seed terrain is
        // from; they are dropped, the import brings the real part back and the pyramid is rebuilt (with a save only: see above)
        match if has_save { core.store.purge_mixed() } else { Ok(Vec::new()) } {
            Ok(mixed) => {
                if !mixed.is_empty() {
                    {
                        let _s = lock(&core.state_lock);
                        if let Ok(rd) = std::fs::read_dir(&core.root) {
                            for e in rd.flatten() {
                                if e.file_name().to_string_lossy().starts_with("import-d") {
                                    let _ = std::fs::remove_file(e.path());
                                }
                            }
                        }
                    }
                    core.purge_gen.fetch_add(1, Ordering::AcqRel);
                    core.reimport.store(true, Ordering::Release);
                    lock(&core.ready).clear();
                    lock(&core.region_seen).clear();
                    lock(&core.chunk_saved).clear();
                    keys.extend(mixed);
                }
                let _ = std::fs::write(&stamp_marker, format!("{want}\n"));
                let _ = std::fs::write(&lineage_marker, format!("{want_lineage}\n"));
            }
            Err(e) => core.fail("seed purge", &e),
        }
        core.queue_removed(&keys);
        core.note_all(keys.iter().copied());
        keys
    }

    /// What the store holds of node `(level, x, z)` of the overworld, judged by its lowest row (every column has bedrock there): a seed section of this
    /// `stamp` is `Full`; real sections are `Full` when the lowest layer of the voxels has no open air, `Partial` otherwise.
    pub fn coverage(&self, level: u8, x: i32, z: i32, stamp: u32) -> Coverage {
        let key = SectionKey::new(0, level, x, 0, z);
        let Some(m) = self.0.store.meta(key) else { return Coverage::Missing };
        // (LOD cache fix L5: a row above the bottom one that still holds seed terrain of another stamp makes the column stale whatever its bottom row is: the workers
        // make it again, and `put_node` drops the rows the new sampler no longer makes)
        let stale_row = |s: &Self| {
            mc_lod::select::column_y_range(level).any(|y| s.0.store.meta(SectionKey::new(0, level, x, y, z)).is_some_and(|m| m.source == Source::Seed && m.stamp != stamp))
        };
        if m.source == Source::Seed {
            return if m.stamp != stamp {
                Coverage::Missing
            } else if stale_row(self) {
                Coverage::Partial
            } else {
                Coverage::Full
            };
        }
        match self.0.store.get(key) {
            Ok(Some(s)) => {
                if stale_row(self) {
                    Coverage::Partial
                } else if (0..32).all(|z| (0..32).all(|x| !voxel::is_air(s.get(x, 0, z)))) {
                    Coverage::Full
                } else {
                    Coverage::Partial
                }
            }
            _ => Coverage::Missing,
        }
    }

    /// Puts the node's sections (by row) in the store and reports the node as answered (`take_remote_done`). With `prune` (the whole node was made) rows the
    /// store holds as seed that the node no longer has are removed; without it only the seed rows of another stamp than `stamp` (a sampler the new one replaced:
    /// LOD cache fix L5); real rows are never removed.
    pub fn put_node(&self, level: u8, x: i32, z: i32, stamp: u32, sections: std::collections::BTreeMap<i32, Section>, prune: bool) {
        let core = &self.0;
        let t0 = Instant::now();
        let _g = lock(&core.commit);
        let mut changed: Vec<SectionKey> = Vec::new();
        for s in sections.values() {
            let key = s.key;
            let put = match core.store.meta(key) {
                Some(m) if m.source == Source::Seed && m.stamp == stamp && m.version == s.version() => None,
                Some(m) if m.source != Source::Seed => match core.store.get(key) {
                    Ok(Some(old)) => {
                        let table = crate::lod_vox::class_table();
                        let mut dense = old.to_dense();
                        // (V2-4: the fill plane follows the voxels it takes)
                        let mut fill = old.fill_dense(table);
                        let mut took = false;
                        for (i, v) in dense.iter_mut().enumerate() {
                            if *v == voxel::OPEN_AIR {
                                let sv = s.get_index(i);
                                if voxel::block_id(sv) != 0 {
                                    *v = sv;
                                    fill[i] = s.fill_at(i, table);
                                    took = true;
                                }
                            }
                        }
                        took.then(|| Section::from_voxels_fill(key, Source::Mixed, old.stamp, dense, fill, table))
                    }
                    _ => None,
                },
                _ => Some(s.clone()),
            };
            if let Some(p) = put {
                match core.store.put(&p) {
                    Ok(true) => changed.push(key),
                    Ok(false) => {}
                    Err(e) => core.fail("seed section", &e),
                }
            }
        }
        for y in mc_lod::select::column_y_range(level) {
            let key = SectionKey::new(0, level, x, y, z);
            if !sections.contains_key(&y) && core.store.meta(key).is_some_and(|m| m.source == Source::Seed && (prune || m.stamp != stamp)) {
                match core.store.remove(key) {
                    Ok(true) => changed.push(key),
                    Ok(false) => {}
                    Err(e) => core.fail("seed remove", &e),
                }
            }
        }
        core.stats.seed_nodes.fetch_add(1, Ordering::Relaxed);
        core.note_all(changed);
        lock(&core.remote_done).push((0, level, x, z));
        core.stats.seed_put_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// A shared handle on the ingest's store, for the renderer's mesh workers (L3): reads only; it keeps the store open while a job holds it.
#[derive(Clone)]
pub struct StoreHandle(Arc<Core>);

impl std::ops::Deref for StoreHandle {
    type Target = LodStore;
    fn deref(&self) -> &LodStore {
        &self.0.store
    }
}

pub struct LodIngest {
    core: Arc<Core>,
    live: JobPool<Outcome>,
    import: JobPool<Outcome>,
    root: PathBuf,
    flush_queued: Arc<AtomicBool>,
    /// Regions imported (or found current) in this run: a server autosave touching a file does not queue it again.
    session_done: Arc<Mutex<HashSet<(i8, i32, i32)>>>,
    /// LOD-FLY-LEAK: the chunk snapshots handed to [`LodIngest::submit_chunks`] whose job has not started (each holds a whole chunk's sections, ~100-300 KB):
    /// the caller keeps this under its cap ([`LodIngest::live_waiting`]), so a live worker slower than the chunks arriving cannot pile them up.
    live_waiting: Arc<AtomicUsize>,
}

/// Counts a live job's snapshots out of [`LodIngest::live_waiting`] when the job starts, or when it is dropped unrun (the pool shut down).
struct Waiting(Arc<AtomicUsize>, usize);

impl Waiting {
    fn new(counter: &Arc<AtomicUsize>, n: usize) -> Waiting {
        counter.fetch_add(n, Ordering::AcqRel);
        Waiting(counter.clone(), n)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::AcqRel);
    }
}

/// THREADS-AUDIT 6: the store roots whose [`LodIngest`] is being closed on its background thread (the mips are written to the files in place). A
/// second ingest on the same root must not open the files while that goes on.
static CLOSING: (Mutex<BTreeSet<PathBuf>>, std::sync::Condvar) = (Mutex::new(BTreeSet::new()), std::sync::Condvar::new());

/// How many other folders `<root>-2` ... a second game on the same cache may use (M3).
const FALLBACK_SLOTS: u32 = 3;
/// How long an open waits for a locked folder before it takes the next slot: the close of this process's own previous ingest may still hold it.
const LOCK_GRACE: Duration = Duration::from_secs(2);

/// The folder of slot `n` of `root`: the root itself, then `<root>-2`, `<root>-3` ...
fn slot_root(root: &Path, n: u32) -> PathBuf {
    if n == 0 {
        return root.to_path_buf();
    }
    let mut name = root.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(format!("-{}", n + 1));
    root.with_file_name(name)
}

/// Waits (at most `limit`) until no background close of `root` is running, then marks the root busy (the caller removes the mark).
fn claim_root(root: &Path, limit: Duration) {
    let t0 = Instant::now();
    let mut g = lock(&CLOSING.0);
    while g.contains(root) {
        let Some(left) = limit.checked_sub(t0.elapsed()) else { break };
        g = CLOSING.1.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    g.insert(root.to_path_buf());
}

/// Waits (at most `limit`) until no background close of `root` is running.
fn wait_closed(root: &Path, limit: Duration) {
    let t0 = Instant::now();
    let mut g = lock(&CLOSING.0);
    while g.contains(root) {
        let Some(left) = limit.checked_sub(t0.elapsed()) else { return };
        g = CLOSING.1.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

impl LodIngest {
    /// Closes the ingest on a thread of its own (its drop waits for the running job and rebuilds the mips, which must not hold a frame). The
    /// root counts as closing from this call on, so [`LodIngest::open`] of the same root waits for the end of it.
    pub fn close_in_background(self) {
        self.close_in_background_after(|| {});
    }

    /// [`LodIngest::close_in_background`], running `first` on the closing thread before the ingest is dropped (the seed workers hold the cache open: they end first).
    pub fn close_in_background_after(self, first: impl FnOnce() + Send + 'static) {
        let root = self.root.clone();
        lock(&CLOSING.0).insert(root.clone());
        let slot = Arc::new(Mutex::new(Some(self)));
        let s2 = slot.clone();
        let r2 = root.clone();
        let first = Arc::new(Mutex::new(Some(first)));
        let f2 = first.clone();
        let started = std::thread::Builder::new().name("lod-close".into()).spawn(move || {
            if let Some(f) = lock(&f2).take() {
                f();
            }
            let ingest = lock(&s2).take();
            drop(ingest);
            lock(&CLOSING.0).remove(&r2);
            CLOSING.1.notify_all();
        });
        if started.is_err() {
            // (no thread: close here)
            if let Some(f) = lock(&first).take() {
                f();
            }
            drop(lock(&slot).take());
            lock(&CLOSING.0).remove(&root);
            CLOSING.1.notify_all();
        }
    }

    /// Opens the store under `root` (`<game dir>/lodcache/<server>/<world>`; `budget_bytes` 0 = unlimited) and starts the two worker threads.
    /// `ErrorKind::WouldBlock` when another process holds the folder (M3).
    pub fn open(root: &Path, budget_bytes: u64, top_level: u8) -> std::io::Result<LodIngest> {
        wait_closed(root, Duration::from_secs(20));
        Self::open_unwaited(root, budget_bytes, top_level, false)
    }

    /// SESSION-AUDIT 1115: [`LodIngest::open`] on a thread of its own, for the game thread, which must not wait for the close of the previous ingest of the
    /// same root (up to 20 s) nor scan a cache of thousands of files. The thread waits for that close, deletes the root first when `wipe` (a cache of one
    /// connection's chunks that a new connection starts empty; done here so it cannot race the old close), opens the store and sends it. The root counts as
    /// busy meanwhile, so a second call for the same root queues behind this one. A receiver that is gone by then ends the ingest here. `None`: no thread.
    pub fn open_in_background(root: PathBuf, budget_bytes: u64, top_level: u8, wipe: bool) -> Option<std::sync::mpsc::Receiver<std::io::Result<LodIngest>>> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("lod-open".into())
            .spawn(move || {
                // (M3: a folder another process holds is left alone: the next slot `<root>-2`, `-3`, `-4` is opened instead, empty the first time and kept after that)
                let mut claimed: Vec<PathBuf> = Vec::new();
                let mut r = Err(std::io::Error::other("no cache folder"));
                for slot in 0..=FALLBACK_SLOTS {
                    let cand = slot_root(&root, slot);
                    claim_root(&cand, Duration::from_secs(if slot == 0 { 60 } else { 20 }));
                    claimed.push(cand.clone());
                    r = Self::open_retrying(&cand, budget_bytes, top_level, wipe, LOCK_GRACE);
                    if !r.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock) {
                        if slot > 0 && r.is_ok() {
                            eprintln!("[lod] the terrain cache {} is in use by another game: using {}", root.display(), cand.display());
                        }
                        break;
                    }
                }
                // (nobody wants it any more: it ends here, with the root still claimed)
                if let Err(std::sync::mpsc::SendError(r)) = tx.send(r) {
                    drop(r);
                }
                let mut g = lock(&CLOSING.0);
                for c in &claimed {
                    g.remove(c);
                }
                drop(g);
                CLOSING.1.notify_all();
            })
            .ok()?;
        Some(rx)
    }

    /// [`LodIngest::open_unwaited`], trying again for `grace` while the folder is locked: the previous ingest of this very process may still be closing its last
    /// handle on the store (the renderer's mesh jobs); only a lock that stays is another process's.
    fn open_retrying(root: &Path, budget_bytes: u64, top_level: u8, wipe: bool, grace: Duration) -> std::io::Result<LodIngest> {
        let t0 = Instant::now();
        loop {
            match Self::open_unwaited(root, budget_bytes, top_level, wipe) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && t0.elapsed() < grace => std::thread::sleep(Duration::from_millis(50)),
                r => return r,
            }
        }
    }

    /// `wipe`: empties the folder first, under the lock (a folder another process holds is never wiped).
    fn open_unwaited(root: &Path, budget_bytes: u64, top_level: u8, wipe: bool) -> std::io::Result<LodIngest> {
        let dir_lock = match crate::lod_cache_admin::try_lock_dir(root) {
            Ok(f) => Some(f),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Err(e),
            Err(_) => None,
        };
        if wipe {
            if let Ok(rd) = std::fs::read_dir(root) {
                for e in rd.flatten() {
                    if e.file_name() == crate::lod_cache_admin::LOCK_FILE {
                        continue;
                    }
                    let p = e.path();
                    let _ = if e.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                }
            }
        }
        // (a store of another codec format reads as empty: what the import state files say was imported is not in it any more)
        let want = format!("{}
", mc_lod::codec::FORMAT);
        let codec_file = root.join("codec.txt");
        if std::fs::read_to_string(&codec_file).unwrap_or_default() != want {
            if let Ok(rd) = std::fs::read_dir(root) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with("import-d") || name == "seed-stamp.txt" {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            let _ = std::fs::create_dir_all(root);
            let _ = std::fs::write(&codec_file, want);
        }
        let store = LodStore::open(root, budget_bytes)?;
        let core = Core {
            store,
            top_level,
            commit: Mutex::new(()),
            pyr: Mutex::new(Pyr { keys: BTreeSet::new(), first: None, last: Instant::now() }),
            changed: Mutex::new(BTreeMap::new()),
            live: Mutex::new(HashSet::new()),
            stats: Counters::default(),
            epoch: AtomicU64::new(1),
            closing: AtomicBool::new(false),
            last_error: Mutex::new(None),
            workers: Mutex::new(BTreeSet::new()),
            paused: AtomicBool::new(false),
            ready: Mutex::new(HashSet::new()),
            chunk_saved: Mutex::new(HashMap::new()),
            region_seen: Mutex::new(HashMap::new()),
            remote_done: Mutex::new(Vec::new()),
            root: root.to_path_buf(),
            purge_gen: AtomicU64::new(0),
            reimport: AtomicBool::new(false),
            has_save: AtomicBool::new(false),
            last_plan: Mutex::new(None),
            state_lock: Mutex::new(()),
            #[cfg(test)]
            fail_commits: AtomicBool::new(false),
            _dir_lock: dir_lock,
        };
        Ok(LodIngest {
            core: Arc::new(core),
            live: JobPool::new("lod-live", 1),
            import: JobPool::new("lod-import", 1),
            root: root.to_path_buf(),
            flush_queued: Arc::new(AtomicBool::new(false)),
            session_done: Arc::new(Mutex::new(HashSet::new())),
            live_waiting: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// The store (read by the renderer's mesher in L3, by tests).
    pub fn store(&self) -> &LodStore {
        &self.core.store
    }

    /// A handle the mesh workers read the store through.
    pub fn store_handle(&self) -> StoreHandle {
        StoreHandle(self.core.clone())
    }

    pub fn stats(&self) -> IngestStats {
        let c = &self.core.stats;
        IngestStats {
            live_chunks: c.live_chunks.load(Ordering::Relaxed),
            imported_chunks: c.imported_chunks.load(Ordering::Relaxed),
            imported_regions: c.imported_regions.load(Ordering::Relaxed),
            l0_written: c.l0_written.load(Ordering::Relaxed),
            pyramid_flushes: c.pyramid_flushes.load(Ordering::Relaxed),
            errors: c.errors.load(Ordering::Relaxed),
            live_ns: c.live_ns.load(Ordering::Relaxed),
            import_ns: c.import_ns.load(Ordering::Relaxed),
            mips_ns: c.mips_ns.load(Ordering::Relaxed),
            remote_ns: c.remote_ns.load(Ordering::Relaxed),
            seed_nodes: c.seed_nodes.load(Ordering::Relaxed),
            seed_put_ns: c.seed_put_ns.load(Ordering::Relaxed),
        }
    }

    pub fn last_error(&self) -> Option<String> {
        lock(&self.core.last_error).clone()
    }

    /// The sections written or removed (every level) since the last call.
    pub fn take_changed(&self) -> Vec<SectionKey> {
        std::mem::take(&mut *lock(&self.core.changed)).into_keys().collect()
    }

    /// [`LodIngest::take_changed`] with, for each key, the neighbours (bit per face, `mc_lod::mesh::ALL_FACES` = all) whose mesh its change can alter: the renderer
    /// meshes the key again and only those neighbours.
    pub fn take_changed_reach(&self) -> Vec<(SectionKey, u8)> {
        std::mem::take(&mut *lock(&self.core.changed)).into_iter().collect()
    }

    /// The game holds chunk (cx, cz) now (loaded) / no longer.
    pub fn mark_live(&self, cx: i32, cz: i32) {
        lock(&self.core.live).insert((cx, cz));
    }
    pub fn unmark_live(&self, cx: i32, cz: i32) {
        lock(&self.core.live).remove(&(cx, cz));
    }

    /// Queues the snapshots ([`ChunkSnapshot::take`], made by the caller) for voxelizing and committing on the live worker; returns at once. Lower `prio` first (use the
    /// distance to the player).
    pub fn submit_chunks(&self, dim: i8, has_sky: bool, prio: u64, chunks: Vec<ChunkSnapshot>) {
        if chunks.is_empty() {
            return;
        }
        let core = self.core.clone();
        let stamp = now_secs();
        let waiting = Waiting::new(&self.live_waiting, chunks.len());
        self.live.submit(prio, move || {
            drop(waiting);
            core.note_worker();
            let t0 = Instant::now();
            let cols: Vec<ChunkColumn> = chunks.iter().map(|c| lod_vox::voxelize(c, dim, has_sky, stamp)).collect();
            core.stats.live_chunks.fetch_add(cols.len() as u64, Ordering::Relaxed);
            core.commit(&cols);
            core.stats.live_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
            Outcome::Done
        });
    }

    /// LOD-FLY-LEAK: the snapshots handed to [`LodIngest::submit_chunks`] that wait for the live worker (not started yet).
    pub fn live_waiting(&self) -> usize {
        self.live_waiting.load(Ordering::Acquire)
    }

    /// Tests (a live worker slower than the chunks arriving): while `paused` the live worker starts no job.
    #[doc(hidden)]
    pub fn set_live_paused(&self, paused: bool) {
        self.live.set_paused(paused);
    }

    /// Once a tick: runs the mip rebuild when it is due (as a job on the live worker) and drops finished job reports. A timer check and at most
    /// one queued job; no I/O here.
    pub fn tick_flush(&self) {
        while self.live.poll().is_some() {}
        while self.import.poll().is_some() {}
        // (LOD data audit M4: the region files the budget deleted)
        let evicted = self.core.store.take_evicted();
        if !evicted.is_empty() {
            let (core, session) = (self.core.clone(), self.session_done.clone());
            self.live.submit(0, move || {
                core.note_worker();
                core.forget_regions(&evicted, &session);
                Outcome::Done
            });
        }
        // (LOD data audit H2: a seed purge dropped the files that say which regions are imported)
        if self.core.reimport.swap(false, Ordering::AcqRel) {
            lock(&self.session_done).clear();
            let plan = lock(&self.core.last_plan).clone();
            if let Some(plan) = plan {
                self.plan_import(plan);
            }
        }
        if self.core.pyramid_due() && !self.flush_queued.swap(true, Ordering::AcqRel) {
            let (core, flag) = (self.core.clone(), self.flush_queued.clone());
            self.live.submit(0, move || {
                core.note_worker();
                flag.store(false, Ordering::Release);
                core.flush_pyramid(false);
                Outcome::Done
            });
        }
    }

    /// Queues (replacing an older plan) the import of the save's explored regions near the player; returns at once.
    pub fn plan_import(&self, plan: ImportPlan) {
        let my = self.core.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.import.cancel_queued();
        let (core, session) = (self.core.clone(), self.session_done.clone());
        *lock(&core.last_plan) = Some(plan.clone());
        self.import.submit(0, move || {
            core.note_worker();
            let t0 = Instant::now();
            run_import(&core, my, &plan, &session);
            core.stats.import_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
            Outcome::Done
        });
    }

    /// How many times an import or refresh slept because the server's brake paused it (tests: it is inside a region when this moves).
    pub fn paused_waits(&self) -> u64 {
        self.core.stats.pause_waits.load(Ordering::Relaxed)
    }

    /// LOD-SERVER-CACHE: the import (and the refresh) wait while `paused` (a server whose ticks run long).
    pub fn set_paused(&self, paused: bool) {
        self.core.paused.store(paused, Ordering::Relaxed);
    }

    /// LOD-SERVER-CACHE: all chunks of region (rx, rz) of `dim` are in the store (imported in this run or found current). Only plans with `track_saves` mark.
    pub fn region_ready(&self, dim: i8, rx: i32, rz: i32) -> bool {
        lock(&self.core.ready).contains(&(dim, rx, rz))
    }

    /// LOD-SERVER-CACHE: no import or refresh is queued or running.
    pub fn import_idle(&self) -> bool {
        self.import.pending() == 0
    }

    /// LOD-SERVER-CACHE: looks at the given region files again (after the import, on the import worker, never cancelling it) and voxelizes the chunks whose
    /// save time moved since they were last read; returns at once. Only meaningful after a plan with `track_saves`.
    pub fn plan_refresh(&self, plan: RefreshPlan) {
        let (core, session) = (self.core.clone(), self.session_done.clone());
        let my = core.epoch.load(Ordering::Acquire);
        self.import.submit(1, move || {
            core.note_worker();
            let t0 = Instant::now();
            run_refresh(&core, my, &plan, &session);
            core.stats.import_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
            Outcome::Done
        });
    }

    /// LOD-SERVER-CACHE (the client's side): sections a server sent go into the store on the live worker (decoded there), with the column ends pruning what the
    /// server no longer has. Returns at once; the changes show in [`LodIngest::take_changed`].
    pub fn submit_remote(&self, items: Vec<RemoteItem>) {
        if items.is_empty() {
            return;
        }
        let core = self.core.clone();
        self.live.submit(0, move || {
            core.note_worker();
            let t0 = Instant::now();
            let _g = lock(&core.commit);
            let mut changed: Vec<SectionKey> = Vec::new();
            let mut landed: Vec<(i8, u8, i32, i32)> = Vec::new();
            for it in items {
                match it {
                    RemoteItem::Section { key, bytes } => match core.store.put_encoded(key, bytes) {
                        Ok(true) => changed.push(key),
                        Ok(false) => {}
                        Err(e) => core.fail("remote section", &e),
                    },
                    RemoteItem::Same { dim, level, x, z } => landed.push((dim, level, x, z)),
                    RemoteItem::ColumnEnd { dim, level, x, z, rows } => {
                        landed.push((dim, level, x, z));
                        for y in mc_lod::select::column_y_range(level) {
                            let key = SectionKey::new(dim, level, x, y, z);
                            if !rows.contains(&(y as i16)) && core.store.contains(key) {
                                match core.store.remove(key) {
                                    Ok(true) => changed.push(key),
                                    Ok(false) => {}
                                    Err(e) => core.fail("remote remove", &e),
                                }
                            }
                        }
                    }
                }
            }
            core.stats.l0_written.fetch_add(changed.len() as u64, Ordering::Relaxed);
            core.note_all(changed);
            lock(&core.remote_done).extend(landed);
            core.stats.remote_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
            Outcome::Done
        });
    }

    /// SEEDGEN-LOD: a handle the seed source's workers put distant terrain made from the seed through (see [`SeedSink`]).
    pub fn seed_sink(&self) -> SeedSink {
        SeedSink(self.core.clone())
    }

    /// The column nodes the server answered for whose answer is in the store now (since the last call).
    pub fn take_remote_done(&self) -> Vec<(i8, u8, i32, i32)> {
        std::mem::take(&mut *lock(&self.core.remote_done))
    }

    /// Jobs queued or running.
    pub fn busy(&self) -> usize {
        self.live.pending() + self.import.pending()
    }

    /// Waits (up to `timeout`) until no job is queued or running, then rebuilds the mips on the calling thread. Tests and shutdown; the game
    /// never calls it.
    pub fn finish(&self, timeout: Duration) -> bool {
        let t0 = Instant::now();
        while self.busy() > 0 {
            if t0.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.core.flush_pyramid(true);
        true
    }

    /// Names of the threads that did work.
    pub fn worker_threads(&self) -> Vec<String> {
        lock(&self.core.workers).iter().cloned().collect()
    }
}

impl Drop for LodIngest {
    fn drop(&mut self) {
        // cancel the import (it checks the epoch for every region and `closing` for every chunk); the live snapshots already handed over are short jobs and are finished, so a
        // world left right after a build keeps it; then keep the mips current
        self.core.closing.store(true, Ordering::Release);
        self.core.epoch.fetch_add(1, Ordering::AcqRel);
        self.import.cancel_queued();
        let t0 = Instant::now();
        while self.busy() > 0 && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.core.flush_pyramid(true);
    }
}

// ---- the save import ----

/// The regions imported so far, with the size and time of the file at the time: `<root>/import-d<dim>.txt`, one `rx rz len mtime` per line.
#[derive(Default)]
struct ImportState(HashMap<(i32, i32), (u64, u64)>);

impl ImportState {
    fn load(path: &Path) -> ImportState {
        let mut m = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let v: Vec<&str> = line.split_whitespace().collect();
                if let [rx, rz, len, mtime] = v[..] {
                    if let (Ok(rx), Ok(rz), Ok(len), Ok(mtime)) = (rx.parse(), rz.parse(), len.parse(), mtime.parse()) {
                        m.insert((rx, rz), (len, mtime));
                    }
                }
            }
        }
        ImportState(m)
    }
    fn save(&self, path: &Path) {
        let mut rows: Vec<_> = self.0.iter().collect();
        rows.sort();
        let text: String = rows.iter().map(|((rx, rz), (len, mt))| format!("{rx} {rz} {len} {mt}\n")).collect();
        // (a file written whole under another name and renamed: a crash leaves the old state or the new one, never half a file)
        let tmp = path.with_extension("txt.tmp");
        if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, path).is_ok() {
            return;
        }
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::write(path, text);
    }
}

/// One region file of a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionFileInfo {
    pub rx: i32,
    pub rz: i32,
    pub len: u64,
    pub mtime: u64,
}

/// The `r.X.Z.mca` files of a region folder (empty when it does not exist).
pub fn list_regions(dir: &Path) -> Vec<RegionFileInfo> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let mut it = name.split('.');
        let (Some("r"), Some(x), Some(z), Some("mca"), None) = (it.next(), it.next(), it.next(), it.next(), it.next()) else { continue };
        let (Ok(rx), Ok(rz)) = (x.parse::<i32>(), z.parse::<i32>()) else { continue };
        let Ok(md) = e.metadata() else { continue };
        if md.len() < 8192 {
            continue; // under its two header sectors: not a region
        }
        // (LOD data audit L7: nanoseconds, so a write in the same second as the listing changes it)
        let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
        v.push(RegionFileInfo { rx, rz, len: md.len(), mtime });
    }
    v.sort_by_key(|r| (r.rx, r.rz));
    v
}

/// Chessboard distance in chunks from `center` to the nearest chunk of region (rx, rz).
fn region_distance(rx: i32, rz: i32, center: (i32, i32)) -> i32 {
    let d = |r: i32, c: i32| (r * 32 - c).max(c - (r * 32 + 31)).max(0);
    d(rx, center.0).max(d(rz, center.1))
}

/// The distance to the nearest of the plan's centres.
fn plan_distance(rx: i32, rz: i32, plan: &ImportPlan) -> i32 {
    plan.more.iter().map(|&c| region_distance(rx, rz, c)).fold(region_distance(rx, rz, plan.center), i32::min)
}

fn run_import(core: &Arc<Core>, my: u64, plan: &ImportPlan, session: &Mutex<HashSet<(i8, i32, i32)>>) {
    // (read before the state: a seed purge that drops the state files bumps it, and this run then stops; the tick plans the import again)
    let gen = core.purge_gen.load(Ordering::Acquire);
    let state = ImportState::load(&core.state_path(plan.dim));
    let in_range: Vec<RegionFileInfo> = list_regions(&plan.region_dir).into_iter().filter(|r| plan_distance(r.rx, r.rz, plan) <= plan.radius).collect();
    if plan.track_saves {
        // (a region found current needs no work: a server may answer from it at once)
        for r in &in_range {
            if state.0.get(&(r.rx, r.rz)) == Some(&(r.len, r.mtime)) {
                lock(&core.ready).insert((plan.dim, r.rx, r.rz));
                lock(&core.region_seen).insert((plan.dim, r.rx, r.rz), (r.len, r.mtime));
            }
        }
    }
    let mut todo: Vec<RegionFileInfo> = in_range
        .into_iter()
        .filter(|r| !lock(session).contains(&(plan.dim, r.rx, r.rz)) && state.0.get(&(r.rx, r.rz)) != Some(&(r.len, r.mtime)))
        .collect();
    todo.sort_by_key(|r| (plan_distance(r.rx, r.rz, plan), r.rx, r.rz));
    for r in todo {
        if core.closing.load(Ordering::Acquire) || core.epoch.load(Ordering::Acquire) != my || core.purge_gen.load(Ordering::Acquire) != gen {
            return;
        }
        match import_region(core, plan, r.rx, r.rz) {
            RegionRead::Done => {
                // (audit S3 S4: a region counts as imported only when its sections and mips are in the store and on disk; else it is read again by the next
                // plan or refresh)
                let mips = core.flush_pyramid(true);
                let synced = mips
                    && match core.store.sync_all() {
                        Ok(_) => true,
                        Err(e) => {
                            core.fail("sync", &e);
                            false
                        }
                    };
                if !synced {
                    forget_chunk_times(core, plan.dim, r.rx, r.rz);
                    return;
                }
                core.stats.imported_regions.fetch_add(1, Ordering::Relaxed);
                if core.purge_gen.load(Ordering::Acquire) != gen {
                    return;
                }
                lock(session).insert((plan.dim, r.rx, r.rz));
                core.record_imported(plan.dim, r.rx, r.rz, (r.len, r.mtime));
                if plan.track_saves {
                    lock(&core.ready).insert((plan.dim, r.rx, r.rz));
                    lock(&core.region_seen).insert((plan.dim, r.rx, r.rz), (r.len, r.mtime));
                }
            }
            RegionRead::Failed => {
                // the store refused sections (a full disk): the region is neither ready nor recorded; the level-0 sections that did go in get their mips,
                // and the next plan or refresh tries again (the rest would fail the same way now)
                core.flush_pyramid(true);
                forget_chunk_times(core, plan.dim, r.rx, r.rz);
                return;
            }
            RegionRead::Cancelled => {
                // the level-0 sections written so far are fine, the mips follow
                core.flush_pyramid(true);
                return;
            }
        }
    }
}

/// How the read of one region ended.
enum RegionRead {
    Done,
    /// The ingest is closing.
    Cancelled,
    /// A commit failed.
    Failed,
}

/// The save times recorded for a region's chunks go: its chunks were not (all) stored, so the refresh must not take them for read.
fn forget_chunk_times(core: &Core, dim: i8, rx: i32, rz: i32) {
    lock(&core.chunk_saved).retain(|&(d, cx, cz), _| !(d == dim && cx >> 5 == rx && cz >> 5 == rz));
}

/// Reads the region's chunks from the save and commits them. A new plan does not stop it (audit S6: a region cancelled by every replan was read again from
/// the start and never became ready for a player who kept moving); only closing the ingest does.
fn import_region(core: &Arc<Core>, plan: &ImportPlan, rx: i32, rz: i32) -> RegionRead {
    let mut reader = FarReader::new(plan.region_dir.clone());
    let mut batch: Vec<ChunkColumn> = Vec::new();
    for lz in 0..32 {
        for lx in 0..32 {
            if !import_go(core) {
                core.commit(&batch);
                return RegionRead::Cancelled;
            }
            let (cx, cz) = (rx * 32 + lx, rz * 32 + lz);
            if lock(&core.live).contains(&(cx, cz)) {
                continue;
            }
            if let FarRead::Chunk { mut chunk, saved } = reader.read(cx, cz, plan.has_sky) {
                batch.push(lod_vox::voxelize_chunk(&mut chunk, plan.dim, plan.has_sky, saved.max(0) as u32));
                if plan.track_saves {
                    lock(&core.chunk_saved).insert((plan.dim, cx, cz), saved);
                }
                core.stats.imported_chunks.fetch_add(1, Ordering::Relaxed);
                if batch.len() >= IMPORT_BATCH {
                    if !core.commit(&batch) {
                        return RegionRead::Failed;
                    }
                    batch.clear();
                }
            }
        }
    }
    if core.commit(&batch) {
        RegionRead::Done
    } else {
        RegionRead::Failed
    }
}

/// False when the ingest is closing; otherwise waits out a pause (the server's brake) and returns true.
fn import_go(core: &Core) -> bool {
    while core.paused.load(Ordering::Relaxed) {
        if core.closing.load(Ordering::Acquire) {
            return false;
        }
        core.stats.pause_waits.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(25));
    }
    !core.closing.load(Ordering::Acquire)
}

/// False when the job was cancelled (the epoch moved); otherwise waits out a pause (the server's brake) and returns true.
fn wait_while_paused(core: &Core, my: u64) -> bool {
    while core.paused.load(Ordering::Relaxed) {
        if core.epoch.load(Ordering::Acquire) != my {
            return false;
        }
        core.stats.pause_waits.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(25));
    }
    core.epoch.load(Ordering::Acquire) == my
}

/// The refresh: region files whose size or time changed since the last look are compared chunk by chunk with the save times recorded at the last read;
/// only the chunks that were saved since are read and voxelized again. A commit or mip rebuild that fails (a full disk) leaves the region not ready and
/// forgotten (its save times, the stamp, the state row, the session mark): the next 30 s look finds it not ready and imports it again.
fn run_refresh(core: &Arc<Core>, my: u64, plan: &RefreshPlan, session: &Mutex<HashSet<(i8, i32, i32)>>) {
    let files = list_regions(&plan.region_dir);
    let mut reader = FarReader::new(plan.region_dir.clone());
    for &(rx, rz) in &plan.regions {
        let Some(f) = files.iter().find(|f| f.rx == rx && f.rz == rz) else { continue };
        let region = (plan.dim, rx, rz);
        // (a region that was never imported is the import's: its first read records the times)
        if !lock(&core.ready).contains(&region) || lock(&core.region_seen).get(&region) == Some(&(f.len, f.mtime)) {
            continue;
        }
        let failed = |core: &Core| {
            forget_chunk_times(core, plan.dim, rx, rz);
            core.forget_regions(&[mc_lod::RegionId { dim: plan.dim, x: rx, z: rz }], session);
        };
        let mut batch: Vec<ChunkColumn> = Vec::new();
        for (cx, cz, saved) in reader.saved_in_region(rx, rz) {
            if !wait_while_paused(core, my) {
                let ok = core.commit(&batch);
                let mips = core.flush_pyramid(true);
                if !(ok && mips) {
                    failed(core);
                }
                return;
            }
            if lock(&core.chunk_saved).get(&(plan.dim, cx, cz)) == Some(&saved) {
                continue;
            }
            if let FarRead::Chunk { mut chunk, saved } = reader.read(cx, cz, plan.has_sky) {
                batch.push(lod_vox::voxelize_chunk(&mut chunk, plan.dim, plan.has_sky, saved.max(0) as u32));
                lock(&core.chunk_saved).insert((plan.dim, cx, cz), saved);
                core.stats.imported_chunks.fetch_add(1, Ordering::Relaxed);
                if batch.len() >= IMPORT_BATCH {
                    if !core.commit(&batch) {
                        core.flush_pyramid(true);
                        failed(core);
                        return;
                    }
                    batch.clear();
                }
            }
        }
        let ok = core.commit(&batch);
        let mips = core.flush_pyramid(true);
        if !(ok && mips) {
            // (the rest would fail the same way now)
            failed(core);
            return;
        }
        lock(&core.region_seen).insert(region, (f.len, f.mtime));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;
    use crate::world::storage::RegionStorage;
    use crate::world::{ChunkSource, World};
    use mc_lod::{voxel, Source, DEFAULT_TOP_LEVEL};
    use std::sync::mpsc::channel;

    const SEED: i64 = 7;

    /// A saved flat world with chunks -1..=1 on disk (their populate ring too); returns the world folder.
    fn saved_world(dir: &Path) {
        let mut world = World::new(true);
        world.generator_flat = true;
        world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
        world.storage = Some(RegionStorage::new(dir.to_path_buf()));
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        for dx in -1..=1 {
            for dz in -1..=1 {
                world.load_chunk(dx, dz);
            }
        }
        world.save_all_chunks().expect("the world saves");
    }

    fn floor(cx: i32, cz: i32) -> Chunk {
        let mut c = Chunk::empty(cx, cz);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..40 {
                    c.set_block(x, y, z, 1, 0, true);
                }
            }
        }
        c
    }

    fn snap(c: &Chunk) -> ChunkSnapshot {
        ChunkSnapshot::take(c)
    }

    fn open(dir: &Path) -> LodIngest {
        LodIngest::open(dir, 0, DEFAULT_TOP_LEVEL).unwrap()
    }

    #[test]
    fn a_second_open_of_a_folder_in_use_is_refused_and_falls_back_to_another_slot() {
        // LOD cache fix M3: two processes on one folder would overwrite each other's records
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("client-built-ab12");
        let first = LodIngest::open(&root, 0, DEFAULT_TOP_LEVEL).unwrap();
        assert!(crate::lod_cache_admin::is_locked(&root));
        assert_eq!(LodIngest::open(&root, 0, DEFAULT_TOP_LEVEL).err().unwrap().kind(), std::io::ErrorKind::WouldBlock);
        // (the wipe of the second does not touch the files of the first)
        std::fs::write(root.join("marker.txt"), b"x").unwrap();
        assert!(LodIngest::open_retrying(&root, 0, DEFAULT_TOP_LEVEL, true, Duration::ZERO).is_err());
        assert!(root.join("marker.txt").is_file());
        // the background open takes the next slot (`LOCK_GRACE` is the wait of a real one: the test waits it out)
        let rx = LodIngest::open_in_background(root.clone(), 0, DEFAULT_TOP_LEVEL, false).unwrap();
        let second = rx.recv().unwrap().expect("a fallback folder");
        assert_eq!(second.root, d.path().join("client-built-ab12-2"));
        assert!(second.root.is_dir());
        // a third one goes to the slot after it; with the primary free again it is the primary
        drop(second);
        drop(first);
        let again = LodIngest::open(&root, 0, DEFAULT_TOP_LEVEL).unwrap();
        assert_eq!(again.root, root);
        assert_eq!(slot_root(&root, 2), d.path().join("client-built-ab12-3"));
    }

    /// LOD-FLY-LEAK: the snapshots that wait for the live worker are counted until their job starts, and a job dropped unrun (the ingest closed) counts out.
    #[test]
    fn the_snapshots_waiting_for_the_live_worker_are_counted() {
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        ing.set_live_paused(true);
        ing.submit_chunks(0, true, 1, vec![snap(&floor(0, 0)), snap(&floor(1, 1))]);
        ing.submit_chunks(0, true, 2, vec![snap(&floor(2, 2))]);
        assert_eq!(ing.live_waiting(), 3);
        ing.set_live_paused(false);
        let t = Instant::now();
        while ing.live_waiting() > 0 && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(ing.live_waiting(), 0, "the jobs started");
        // (a queued job the pool drops unrun gives its count back too)
        ing.set_live_paused(true);
        ing.submit_chunks(0, true, 1, vec![snap(&floor(3, 3))]);
        assert_eq!(ing.live.cancel_queued(), 1);
        assert_eq!(ing.live_waiting(), 0);
    }

    #[test]
    fn the_work_runs_on_the_workers_not_on_the_caller() {
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        // occupy the live worker, then hand over chunks: the call returns with nothing done
        let (go, wait) = channel::<()>();
        ing.live.submit(0, move || {
            let _ = wait.recv();
            Outcome::Done
        });
        ing.submit_chunks(0, true, 1, vec![snap(&floor(0, 0)), snap(&floor(1, 1))]);
        assert_eq!(ing.stats().live_chunks, 0);
        assert_eq!(ing.store().section_count(), 0, "nothing was voxelized on the calling thread");
        go.send(()).unwrap();
        assert!(ing.finish(Duration::from_secs(20)));
        assert_eq!(ing.stats().live_chunks, 2);
        assert!(ing.store().get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().is_some());
        let me = std::thread::current().name().map(str::to_string);
        let names = ing.worker_threads();
        assert!(!names.is_empty() && names.iter().all(|n| n.starts_with("lod-") && Some(n) != me.as_ref()), "{names:?}");
    }

    #[test]
    fn snapshots_from_several_calls_share_one_mip_rebuild() {
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        let (go, wait) = channel::<()>();
        ing.live.submit(0, move || {
            let _ = wait.recv();
            Outcome::Done
        });
        ing.submit_chunks(0, true, 900, vec![snap(&floor(10, 10))]);
        ing.submit_chunks(0, true, 1, vec![snap(&floor(0, 0))]);
        go.send(()).unwrap();
        assert!(ing.finish(Duration::from_secs(20)));
        let order: Vec<SectionKey> = ing.take_changed();
        assert!(order.iter().any(|k| k.level() == 5), "mips reach the top: {order:?}");
        assert!(ing.take_changed().is_empty(), "the feed is drained");
        // one batch rebuild served both
        assert_eq!(ing.stats().pyramid_flushes, 1);
    }

    #[test]
    fn the_feed_says_which_neighbours_a_change_reaches() {
        use mc_lod::mesh::{ALL_FACES, FACE_EAST};
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        let mut c = floor(0, 0);
        let mut e = floor(1, 0);
        ing.submit_chunks(0, true, 1, vec![snap(&c), snap(&e)]);
        assert!(ing.finish(Duration::from_secs(20)));
        let first = ing.take_changed_reach();
        assert!(first.iter().any(|e| e.0.level() == 0) && first.iter().all(|e| e.1 == ALL_FACES), "new sections and mips reach every neighbour: {first:?}");
        // a block deep inside the section: its own L0 note reaches no neighbour; the mips above are not told
        c.set_block(8, 20, 8, 20, 0, true);
        ing.submit_chunks(0, true, 2, vec![snap(&c)]);
        assert!(ing.finish(Duration::from_secs(20)));
        let deep = ing.take_changed_reach();
        let l0: Vec<_> = deep.iter().filter(|e| e.0.level() == 0).collect();
        assert!(l0.len() == 1 && l0[0].1 == 0, "{deep:?}");
        // (LOD-MEM-D: a mip rewrite names only the neighbours it can reach: a voxel this deep reaches fewer than all six at every level)
        assert!(deep.iter().filter(|e| e.0.level() > 0).all(|e| e.1 != ALL_FACES), "{deep:?}");
        // the east half of the section (chunk 1) edited at the section's east border
        e.set_block(15, 20, 8, 20, 0, true);
        ing.submit_chunks(0, true, 3, vec![snap(&e)]);
        assert!(ing.finish(Duration::from_secs(20)));
        let edge = ing.take_changed_reach();
        let l0: Vec<_> = edge.iter().filter(|e| e.0.level() == 0).collect();
        assert!(l0.len() == 1 && l0[0].1 == 1 << FACE_EAST, "{edge:?}");
    }

    /// LOD-MEM-D: the mesh jobs a flush's notes queue (the renderer meshes each key and each reached neighbour): before, every mip note was `ALL_FACES` (7 jobs).
    #[test]
    fn a_deep_edit_queues_fewer_mesh_jobs_than_the_seven_per_mip_of_before() {
        use mc_lod::mesh::ALL_FACES;
        let jobs = |notes: &[(SectionKey, u8)]| notes.iter().map(|e| 1 + e.1.count_ones() as usize).sum::<usize>();
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        let mut c = floor(0, 0);
        ing.submit_chunks(0, true, 1, vec![snap(&c)]);
        assert!(ing.finish(Duration::from_secs(20)));
        let first = ing.take_changed_reach();
        let mips = first.iter().filter(|e| e.0.level() > 0).count();
        assert!(mips >= 5, "the pyramid reaches the top: {first:?}");
        assert_eq!(jobs(&first), 7 * first.len(), "a fresh world reaches everything, as before");
        // a block deep inside the section
        c.set_block(8, 20, 8, 20, 0, true);
        ing.submit_chunks(0, true, 2, vec![snap(&c)]);
        assert!(ing.finish(Duration::from_secs(20)));
        let deep = ing.take_changed_reach();
        let old_path = deep.iter().map(|e| if e.0.level() == 0 { 1 + e.1.count_ones() as usize } else { 1 + ALL_FACES.count_ones() as usize }).sum::<usize>();
        assert!(deep.iter().any(|e| e.0.level() > 0));
        eprintln!("[lod-mem-d] mesh jobs for one deep edit flush: {} now, {old_path} before", jobs(&deep));
        assert!(jobs(&deep) < old_path, "mesh jobs per flush: {} now, {old_path} before: {deep:?}", jobs(&deep));
    }

    #[test]
    fn a_forced_flush_waits_for_the_one_in_progress_and_returns_after_the_mips_exist() {
        // (audit M4: the live worker's rebuild had taken the keys and waited for the commit lock; the import's forced flush found no keys and returned, and the
        // region was marked ready with its mips missing)
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        ing.submit_chunks(0, true, 1, vec![snap(&floor(0, 0))]);
        let t0 = Instant::now();
        while ing.stats().l0_written == 0 && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(ing.stats().l0_written, 8);
        let core = ing.core.clone();
        let guard = lock(&core.commit);
        let c1 = core.clone();
        let live = std::thread::spawn(move || c1.flush_pyramid(true));
        std::thread::sleep(Duration::from_millis(150));
        let c2 = core.clone();
        let import = std::thread::spawn(move || c2.flush_pyramid(true));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!import.is_finished(), "the second flush returned while the first one had not built the mips");
        assert!(ing.store().get(SectionKey::new(0, 5, 0, 0, 0)).unwrap().is_none());
        drop(guard);
        live.join().unwrap();
        import.join().unwrap();
        assert_eq!(ing.stats().pyramid_flushes, 1, "the mips were built once");
        assert!(ing.store().get(SectionKey::new(0, 5, 0, 0, 0)).unwrap().is_some());
    }

    #[test]
    fn mips_are_deferred_until_tick_flush_finds_them_due() {
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        ing.submit_chunks(0, true, 1, vec![snap(&floor(0, 0))]);
        let t0 = Instant::now();
        while ing.stats().l0_written == 0 && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(ing.stats().l0_written, 8, "rows 0 and 1 hold blocks, the six above known air");
        assert_eq!(ing.stats().pyramid_flushes, 0);
        assert!(ing.store().get(SectionKey::new(0, 1, 0, 0, 0)).unwrap().is_none(), "L1 is not built before it is due");
        // quiet for IDLE_FLUSH: the tick queues the rebuild
        let t0 = Instant::now();
        while ing.stats().pyramid_flushes == 0 && t0.elapsed() < Duration::from_secs(20) {
            ing.tick_flush();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(ing.stats().pyramid_flushes, 1);
        assert!(ing.store().get(SectionKey::new(0, 5, 0, 0, 0)).unwrap().is_some());
    }

    #[test]
    fn persistence_round_trip_through_the_service() {
        let d = tempfile::tempdir().unwrap();
        {
            let ing = open(d.path());
            ing.submit_chunks(0, true, 1, vec![snap(&floor(2, 3))]);
            assert!(ing.finish(Duration::from_secs(20)));
        } // (drop flushes)
        let ing = open(d.path());
        let k = SectionKey::new(0, 0, 1, 0, 1);
        let s = ing.store().get(k).unwrap().expect("the L0 section survived");
        assert_eq!(voxel::block_id(s.get(0, 0, 16)), 1, "chunk (2,3) is the low-x, high-z quarter of section (1,1)");
        assert_eq!(s.source, Source::Real);
        assert!(ing.store().get(SectionKey::new(0, 3, 0, 0, 0)).unwrap().is_some(), "and the mips");
    }

    #[test]
    fn dropping_the_service_with_work_queued_does_not_hang_or_lose_the_mips() {
        let d = tempfile::tempdir().unwrap();
        let ing = open(d.path());
        for i in 0..6 {
            ing.submit_chunks(0, true, i, vec![snap(&floor(i as i32, 0))]);
        }
        drop(ing);
        // whatever was done is consistent: every stored L1 is the mip of its stored children
        let ing = open(d.path());
        let t = lod_vox::class_table();
        for id in ing.store().region_ids() {
            for k in ing.store().region_keys(id) {
                if k.level() == 1 {
                    let kids: Vec<_> = (0..8).map(|i| ing.store().get(k.child(i)).unwrap()).collect();
                    let refs: [Option<&mc_lod::Section>; 8] = std::array::from_fn(|i| kids[i].as_ref());
                    assert!(mc_lod::mip::downsample(k, &refs, t).to_dense() == ing.store().get(k).unwrap().unwrap().to_dense());
                }
            }
        }
    }

    #[test]
    fn a_save_is_imported_and_matches_voxelizing_the_chunks_directly() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let region_dir = world.path().join("region");
        assert!(!list_regions(&region_dir).is_empty());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.plan_import(ImportPlan { region_dir: region_dir.clone(), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false });
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().imported_chunks >= 9, "{:?}", ing.stats());
        assert_eq!(ing.stats().imported_regions, list_regions(&region_dir).len() as u64, "every region file of the save");
    }

    #[test]
    fn the_import_equals_voxelizing_the_loaded_chunks() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let region_dir = world.path().join("region");
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.plan_import(ImportPlan { region_dir: region_dir.clone(), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false });
        assert!(ing.finish(Duration::from_secs(60)));
        // the same chunks read one by one and committed to a second store
        let other = tempfile::tempdir().unwrap();
        let st = LodStore::open(other.path(), 0).unwrap();
        let mut reader = FarReader::new(region_dir);
        let mut cols = Vec::new();
        for cx in -3..=3 {
            for cz in -3..=3 {
                if let FarRead::Chunk { mut chunk, saved } = reader.read(cx, cz, true) {
                    cols.push(lod_vox::voxelize_chunk(&mut chunk, 0, true, saved as u32));
                }
            }
        }
        assert!(cols.len() >= 9);
        lod_vox::commit_columns(&st, &cols, DEFAULT_TOP_LEVEL).unwrap();
        let (a, b) = (ing.store(), &st);
        let mut n = 0;
        for id in b.region_ids() {
            for k in b.region_keys(id) {
                let (x, y) = (a.get(k).unwrap().expect("imported"), b.get(k).unwrap().unwrap());
                assert!(x.to_dense() == y.to_dense(), "{k:?}");
                n += 1;
            }
        }
        assert!(n >= 6, "{n} sections compared (L0 and mips)");
        assert_eq!(a.section_count(), b.section_count());
        // flat land: bedrock at y = 0, a surface further up, and the sky above it
        let s = a.get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(voxel::block_id(s.get(4, 0, 4)), 7, "bedrock");
    }

    #[test]
    fn a_second_run_skips_regions_that_are_current_and_a_changed_file_is_read_again() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let region_dir = world.path().join("region");
        let cache = tempfile::tempdir().unwrap();
        let plan = ImportPlan { region_dir: region_dir.clone(), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false };
        {
            let ing = open(cache.path());
            ing.plan_import(plan.clone());
            assert!(ing.finish(Duration::from_secs(60)));
            let regions = ing.stats().imported_regions;
            assert!(regions >= 1);
            // the same run asks again: nothing
            ing.plan_import(plan.clone());
            assert!(ing.finish(Duration::from_secs(60)));
            assert_eq!(ing.stats().imported_regions, regions, "done this session");
        }
        let ing = open(cache.path());
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert_eq!(ing.stats().imported_regions, 0, "recorded in import-d0.txt: the files did not change");
        // a region far outside the radius is left alone
        let far_cache = tempfile::tempdir().unwrap();
        let far = open(far_cache.path());
        far.plan_import(ImportPlan { center: (5000, 5000), radius: 10, ..plan });
        assert!(far.finish(Duration::from_secs(60)));
        assert_eq!(far.stats().imported_regions, 0);
    }

    #[test]
    fn chunks_the_game_holds_are_left_to_the_live_path() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.mark_live(0, 0);
        ing.plan_import(ImportPlan { region_dir: world.path().join("region"), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false });
        assert!(ing.finish(Duration::from_secs(60)));
        let s = ing.store().get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert!(voxel::is_air(s.get(4, 0, 4)), "chunk (0,0) is live: its quarter was not read from the save");
        assert_eq!(voxel::block_id(s.get(16 + 4, 0, 16 + 4)), 7, "chunk (1,1) was");
        ing.unmark_live(0, 0);
    }

    #[test]
    fn a_missing_or_broken_save_is_not_an_error() {
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.plan_import(ImportPlan { region_dir: PathBuf::from("no/such/folder"), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false });
        assert!(ing.finish(Duration::from_secs(20)));
        // a file that is not a region
        let world = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(world.path().join("region")).unwrap();
        std::fs::write(world.path().join("region").join("r.0.0.mca"), vec![0u8; 20000]).unwrap();
        std::fs::write(world.path().join("region").join("r.1.1.mca"), b"junk").unwrap();
        std::fs::write(world.path().join("region").join("notes.txt"), b"x").unwrap();
        ing.plan_import(ImportPlan { region_dir: world.path().join("region"), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false });
        assert!(ing.finish(Duration::from_secs(20)));
        assert_eq!(ing.stats().errors, 0);
        assert_eq!(ing.store().section_count(), 0);
    }

    #[test]
    fn a_new_plan_cancels_the_import_that_runs() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = ImportPlan { region_dir: world.path().join("region"), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false };
        ing.plan_import(plan.clone());
        // replaced at once by a plan with nothing in reach
        ing.plan_import(ImportPlan { center: (9000, 9000), radius: 5, ..plan });
        assert!(ing.finish(Duration::from_secs(60)));
        // (either the first job was dropped from the queue or it stopped at the epoch check: it never finishes a region it was not allowed to)
        assert!(ing.stats().imported_regions <= 4);
    }

    fn state_rows(cache: &Path) -> usize {
        ImportState::load(&cache.join("import-d0.txt")).0.len()
    }

    /// Audit S3: a commit that fails (a full disk) leaves the region neither ready nor recorded as imported, and the next plan reads it again.
    #[test]
    fn a_failed_commit_leaves_the_region_not_ready_and_not_recorded() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = tracked(world.path());
        let files = list_regions(&plan.region_dir);
        assert!(!files.is_empty());
        ing.core.fail_commits.store(true, Ordering::Relaxed);
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().errors > 0, "the failure was counted");
        for r in &files {
            assert!(!ing.region_ready(0, r.rx, r.rz), "region {} {} is not ready after a failed commit", r.rx, r.rz);
        }
        assert_eq!(state_rows(cache.path()), 0, "nothing is recorded as imported");
        assert_eq!(ing.stats().imported_regions, 0);
        // the disk has room again: the next plan reads the regions
        ing.core.fail_commits.store(false, Ordering::Relaxed);
        ing.plan_import(plan);
        assert!(ing.finish(Duration::from_secs(60)));
        for r in &files {
            assert!(ing.region_ready(0, r.rx, r.rz), "region {} {} is ready now", r.rx, r.rz);
        }
        assert_eq!(state_rows(cache.path()), files.len());
        assert!(ing.store().contains(SectionKey::new(0, 0, 0, 0, 0)));
    }

    /// Audit S4: what the import recorded as imported is on disk (synced) before the state file says so.
    #[test]
    fn the_store_is_synced_before_a_region_is_recorded() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.plan_import(tracked(world.path()));
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().imported_regions > 0);
        assert!(ing.store().synced_files() > 0, "the store files were synced");
    }

    /// Audit S4: a store file that came back shorter after a crash (a torn tail) takes its save region out of the import state, so the region is read again.
    #[test]
    fn a_torn_store_file_makes_its_region_be_imported_again() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let plan = tracked(world.path());
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let ing = open(cache.path());
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, 0, 0));
        drop(ing);
        // the power went: the file lost the end of its last record, the state file survived
        let path = cache.path().join(k.region().rel_path());
        let len = std::fs::metadata(&path).unwrap().len();
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(len - 5).unwrap();
        let ing = open(cache.path());
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, 0, 0), "the state file says it is current");
        // the first use of the file finds the torn tail
        let _ = ing.store().region_keys(k.region());
        ing.tick_flush();
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(!ing.region_ready(0, 0, 0), "the region is not ready any more");
        assert!(!ImportState::load(&cache.path().join("import-d0.txt")).0.contains_key(&(0, 0)), "and is not recorded as imported");
        // the next plan reads it again and the sections are back
        ing.plan_import(plan);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, 0, 0));
        assert!(ing.store().contains(k));
        assert!(ing.stats().imported_regions >= 1);
    }

    /// Audit S6: a new plan lets the region that is being read finish (it was cancelled and read again from the start by every replan, so a player who kept
    /// replanning never got a region ready).
    #[test]
    fn a_new_plan_lets_the_region_under_way_finish() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = tracked(world.path());
        ing.set_paused(true);
        ing.plan_import(plan.clone());
        let t0 = Instant::now();
        while ing.paused_waits() == 0 && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(ing.paused_waits() > 0, "the import is inside its first region");
        // the player teleported: nothing of the old plan is in reach of the new one
        ing.plan_import(ImportPlan { center: (9000, 9000), radius: 5, ..plan });
        ing.set_paused(false);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, 0, 0), "the region under way was finished");
    }

    #[test]
    fn list_regions_reads_names_and_ignores_the_rest() {
        let d = tempfile::tempdir().unwrap();
        for n in ["r.0.0.mca", "r.-3.2.mca", "r.1.2.mca.tmp", "r.a.b.mca", "level.dat"] {
            std::fs::write(d.path().join(n), vec![0u8; 9000]).unwrap();
        }
        std::fs::write(d.path().join("r.9.9.mca"), b"tiny").unwrap();
        let v = list_regions(d.path());
        assert_eq!(v.iter().map(|r| (r.rx, r.rz)).collect::<Vec<_>>(), vec![(-3, 2), (0, 0)]);
        assert_eq!(region_distance(0, 0, (5, 5)), 0);
        assert_eq!(region_distance(1, 0, (0, 0)), 32);
        assert_eq!(region_distance(-1, -1, (0, 0)), 1);
    }

    fn tracked(world: &Path) -> ImportPlan {
        ImportPlan { region_dir: world.join("region"), dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: true }
    }

    #[test]
    fn a_tracked_import_marks_regions_ready_and_a_refresh_redoes_only_what_was_saved() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = tracked(world.path());
        assert!(!ing.region_ready(0, 0, 0));
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.import_idle());
        for r in list_regions(&plan.region_dir) {
            assert!(ing.region_ready(0, r.rx, r.rz), "region {} {} is ready", r.rx, r.rz);
        }
        assert!(!ing.region_ready(1, 0, 0), "another dimension is not");
        let imported = ing.stats().imported_chunks;
        let regions: Vec<(i32, i32)> = list_regions(&plan.region_dir).iter().map(|r| (r.rx, r.rz)).collect();
        let refresh = RefreshPlan { region_dir: plan.region_dir.clone(), dim: 0, has_sky: true, regions };
        // nothing was saved since: nothing is read again
        ing.plan_refresh(refresh.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        assert_eq!(ing.stats().imported_chunks, imported);
        // the world saves a changed chunk (the file's time moves on by a second)
        std::thread::sleep(Duration::from_millis(1100));
        let mut w = World::new(true);
        w.generator_flat = true;
        w.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
        w.storage = Some(RegionStorage::new(world.path().to_path_buf()));
        w.spawn_animals = false;
        w.do_mob_spawning = false;
        w.load_chunk(0, 0);
        w.set_block_with_metadata(3, 2, 3, 41, 0, 3);
        w.save_all_chunks().expect("saved");
        drop(w);
        ing.plan_refresh(refresh.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        let after = ing.stats().imported_chunks;
        assert!(after > imported && after < imported + 30, "only the saved chunks were read again ({imported} -> {after})");
        let sec = ing.store().get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(voxel::block_id(sec.get(3, 2, 3)), 41, "the change is in the store");
        assert!(ing.take_changed().contains(&SectionKey::new(0, 0, 0, 0, 0)));
        // and once is enough
        ing.plan_refresh(refresh);
        assert!(ing.finish(Duration::from_secs(60)));
        assert_eq!(ing.stats().imported_chunks, after);
    }

    /// Audit lodsvc-2: a refresh whose commit fails (a full disk) leaves the region not ready (so the server's next look imports it again), and the
    /// chunks it did read are read again instead of counted as stored.
    #[test]
    fn a_failed_commit_in_a_refresh_leaves_the_region_not_ready_and_it_is_retried() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = tracked(world.path());
        ing.plan_import(plan.clone());
        assert!(ing.finish(Duration::from_secs(60)));
        let files = list_regions(&plan.region_dir);
        assert!(files.iter().all(|r| ing.region_ready(0, r.rx, r.rz)));
        let refresh = RefreshPlan { region_dir: plan.region_dir.clone(), dim: 0, has_sky: true, regions: files.iter().map(|r| (r.rx, r.rz)).collect() };
        std::thread::sleep(Duration::from_millis(1100));
        let mut w = World::new(true);
        w.generator_flat = true;
        w.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
        w.storage = Some(RegionStorage::new(world.path().to_path_buf()));
        w.spawn_animals = false;
        w.do_mob_spawning = false;
        w.load_chunk(0, 0);
        w.set_block_with_metadata(3, 2, 3, 41, 0, 3);
        w.save_all_chunks().expect("saved");
        drop(w);
        ing.core.fail_commits.store(true, Ordering::Relaxed);
        ing.plan_refresh(refresh);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().errors > 0, "the failure was counted");
        assert!(!ing.region_ready(0, 0, 0), "the region whose refresh failed is not ready");
        assert!(!lock(&ing.core.chunk_saved).keys().any(|&(_, cx, cz)| cx >> 5 == 0 && cz >> 5 == 0), "its save times are dropped");
        assert_eq!(state_rows(cache.path()), files.len() - 1, "it is no longer recorded as imported");
        // the disk has room again: the next plan imports it and the change is in the store
        ing.core.fail_commits.store(false, Ordering::Relaxed);
        ing.plan_import(plan);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, 0, 0));
        let sec = ing.store().get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(voxel::block_id(sec.get(3, 2, 3)), 41, "the change is in the store after the retry");
    }

    #[test]
    fn the_import_waits_while_paused_and_goes_on_after() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        ing.set_paused(true);
        ing.plan_import(tracked(world.path()));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(ing.stats().imported_chunks, 0, "paused: nothing read");
        assert!(!ing.import_idle());
        ing.set_paused(false);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().imported_chunks >= 9);
    }

    #[test]
    fn several_centres_import_what_is_near_any_of_them() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        // the save has the four regions round the origin; the first centre is far from all of them, the second is inside (-1, -1) and 5 chunks from the others
        let plan = ImportPlan { center: (9000, 9000), radius: 3, more: vec![(-5, -5)], ..tracked(world.path()) };
        ing.plan_import(plan);
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.region_ready(0, -1, -1));
        assert!(!ing.region_ready(0, 0, 0) && !ing.region_ready(0, 0, -1) && !ing.region_ready(0, -1, 0));
    }

    #[test]
    fn what_a_server_sent_goes_into_the_store_on_the_worker_and_a_column_end_prunes() {
        let server = tempfile::tempdir().unwrap();
        let src = open(server.path());
        src.submit_chunks(0, true, 0, vec![snap(&floor(0, 0))]);
        assert!(src.finish(Duration::from_secs(20)));
        let key = SectionKey::new(0, 0, 0, 0, 0);
        let bytes = src.store().get_bytes(key).unwrap().expect("stored");
        let client = tempfile::tempdir().unwrap();
        let ing = open(client.path());
        ing.submit_remote(vec![
            RemoteItem::Section { key, bytes: bytes.clone() },
            RemoteItem::ColumnEnd { dim: 0, level: 0, x: 0, z: 0, rows: vec![0] },
            RemoteItem::Same { dim: 0, level: 3, x: 5, z: 5 },
        ]);
        assert!(ing.finish(Duration::from_secs(20)));
        assert!(ing.store().get(key).unwrap().unwrap().same_content(&src.store().get(key).unwrap().unwrap()));
        let mut done = ing.take_remote_done();
        done.sort();
        assert_eq!(done, vec![(0, 0, 0, 0), (0, 3, 5, 5)]);
        assert!(ing.take_changed().contains(&key));
        assert!(ing.take_remote_done().is_empty(), "taken once");
        assert!(ing.worker_threads().iter().all(|n| n.starts_with("lod-")), "decoded on a worker: {:?}", ing.worker_threads());
        // a column end that does not list the row drops the section
        ing.submit_remote(vec![RemoteItem::ColumnEnd { dim: 0, level: 0, x: 0, z: 0, rows: vec![] }]);
        assert!(ing.finish(Duration::from_secs(20)));
        assert!(!ing.store().contains(key));
        // a section that does not decode is counted, not a panic; the rest of the batch still lands
        let mut bad = bytes.clone();
        bad.truncate(5);
        ing.submit_remote(vec![RemoteItem::Section { key, bytes: bad }, RemoteItem::Section { key, bytes }]);
        assert!(ing.finish(Duration::from_secs(20)));
        assert_eq!(ing.stats().errors, 1);
        assert!(ing.store().contains(key));
    }

    #[test]
    fn open_in_background_does_not_block_the_caller_waits_for_the_close_and_wipes_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("old.bin"), b"old").unwrap();
        // the previous ingest of this root is still closing
        lock(&CLOSING.0).insert(root.clone());
        let t = Instant::now();
        let rx = LodIngest::open_in_background(root.clone(), 0, 5, true).unwrap();
        assert!(t.elapsed() < Duration::from_secs(1), "the caller never waits for the close");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "nothing opens while the close runs");
        assert!(root.join("old.bin").exists(), "the cache is not deleted under a close that still writes");
        lock(&CLOSING.0).remove(&root);
        CLOSING.1.notify_all();
        let ing = rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
        assert!(!root.join("old.bin").exists(), "wiped once the close was over");
        drop(ing);
        // without a wipe the cache stays; a receiver that is gone leaves no root marked busy
        std::fs::write(root.join("keep.bin"), b"k").unwrap();
        let rx = LodIngest::open_in_background(root.clone(), 0, 5, false).unwrap();
        drop(rx);
        let t = Instant::now();
        while lock(&CLOSING.0).contains(&root) {
            assert!(t.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(root.join("keep.bin").exists());
        // two opens of one root queue (the second opens after the first one's ingest is gone)
        let a = LodIngest::open_in_background(root.clone(), 0, 5, false).unwrap().recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
        drop(a);
        LodIngest::open_in_background(root, 0, 5, false).unwrap().recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    }

    #[test]
    fn opening_a_root_waits_for_its_background_close_and_not_for_other_roots() {
        let busy = PathBuf::from("lod-close-test-busy-root");
        let other = PathBuf::from("lod-close-test-other-root");
        lock(&CLOSING.0).insert(busy.clone());
        // another root is not held up
        let t = Instant::now();
        wait_closed(&other, Duration::from_secs(5));
        assert!(t.elapsed() < Duration::from_secs(1));
        // the busy one waits for the close's end ...
        let b2 = busy.clone();
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            lock(&CLOSING.0).remove(&b2);
            CLOSING.1.notify_all();
        });
        let t = Instant::now();
        wait_closed(&busy, Duration::from_secs(20));
        assert!(t.elapsed() >= Duration::from_millis(100) && t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        closer.join().unwrap();
        // ... but only up to the limit when the close never ends
        lock(&CLOSING.0).insert(busy.clone());
        let t = Instant::now();
        wait_closed(&busy, Duration::from_millis(100));
        assert!(t.elapsed() < Duration::from_secs(10));
        lock(&CLOSING.0).remove(&busy);
    }

    /// LOD data audit H2: a worldgen pack swap (another seed stamp) drops the sections that mix real and seed voxels, the import state, and the import runs again.
    #[test]
    fn a_pack_swap_drops_mixed_sections_and_imports_again() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let region_dir = world.path().join("region");
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let plan = ImportPlan { region_dir, dim: 0, has_sky: true, center: (0, 0), radius: 80, more: Vec::new(), track_saves: false };
        ing.plan_import(plan);
        assert!(ing.finish(Duration::from_secs(60)));
        let first = ing.stats().imported_regions;
        assert!(first >= 1);
        let sink = ing.seed_sink();
        sink.set_has_save(true);
        assert!(sink.purge_stale(1, 10).is_empty(), "the first purge only records the stamp");
        assert!(cache.path().join("import-d0.txt").exists());
        // a section of real voxels with the seed terrain of the old pack in it, far from the real chunks
        let mixed = SectionKey::new(0, 0, 40, 2, 40);
        let mut s = Section::empty(mixed, Source::Mixed, 5);
        s.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
        s.refresh(lod_vox::class_table());
        ing.store().put(&s).unwrap();
        let real = SectionKey::new(0, 0, 0, 0, 0);
        assert!(ing.store().contains(real));
        // the same stamp again: nothing happens
        assert!(sink.purge_stale(1, 10).is_empty() && ing.store().contains(mixed));
        // the pack changes
        let gone = sink.purge_stale(2, 11);
        assert!(gone.contains(&mixed) && !ing.store().contains(mixed));
        assert!(ing.store().contains(real), "pure real sections stay");
        assert!(!cache.path().join("import-d0.txt").exists(), "the import state is dropped");
        ing.tick_flush();
        assert!(ing.finish(Duration::from_secs(60)));
        assert!(ing.stats().imported_regions > first, "the regions are imported again");
        assert!(ing.take_changed().contains(&mixed));
        assert!(ing.store().get(real).unwrap().is_some());
    }

    /// LOD cache fix L5: a column whose bottom row is real (or mixed) but whose upper rows are old seed terrain is stale after a sampler bump: `coverage` says
    /// `Partial` and the regeneration (without `prune`) removes the old seed rows the new sampler no longer makes, and only those.
    #[test]
    fn a_sampler_bump_replaces_old_seed_rows_above_a_real_bottom_row() {
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let sink = ing.seed_sink();
        let t = lod_vox::class_table();
        let (level, x, z) = (3u8, 4, 5);
        assert!(mc_lod::select::column_y_range(level).contains(&1), "a row above the bottom one");
        let put = |y: i32, source: Source, stamp: u32| {
            let key = SectionKey::new(0, level, x, y, z);
            let mut sec = Section::empty(key, source, stamp);
            sec.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
            sec.refresh(t);
            ing.store().put(&sec).unwrap();
            key
        };
        let bottom = put(0, Source::Real, 7);
        let old_row = put(1, Source::Seed, 1);
        assert_eq!(sink.coverage(level, x, z, 1), Coverage::Partial, "the real bottom row with air (one voxel): partial as before");
        assert_eq!(sink.coverage(level, x, z, 2), Coverage::Partial);
        // the new sampler makes no row at all here: the old seed row goes, the real bottom row stays
        sink.put_node(level, x, z, 2, std::collections::BTreeMap::new(), false);
        assert!(!ing.store().contains(old_row), "the old seed row is removed even without prune");
        assert!(ing.store().contains(bottom), "the real row is never removed");
        // a seed row of the current stamp stays without prune
        let fresh = put(1, Source::Seed, 2);
        sink.put_node(level, x, z, 2, std::collections::BTreeMap::new(), false);
        assert!(ing.store().contains(fresh));
        // a pure seed column of the current stamp with a stale upper row is not Full
        let seed_bottom_key = SectionKey::new(0, level, x + 1, 0, z);
        let mut sb = Section::empty(seed_bottom_key, Source::Seed, 2);
        sb.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
        sb.refresh(t);
        ing.store().put(&sb).unwrap();
        assert_eq!(sink.coverage(level, x + 1, z, 2), Coverage::Full);
        let mut su = Section::empty(SectionKey::new(0, level, x + 1, 1, z), Source::Seed, 1);
        su.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
        su.refresh(t);
        ing.store().put(&su).unwrap();
        assert_eq!(sink.coverage(level, x + 1, z, 2), Coverage::Partial);
    }

    /// LOD keep-cache: a new sampler version (same world, another stamp) removes nothing: the old seed sections and the mixed ones stay readable, the
    /// workers replace them node by node (`coverage` says `Missing` for them until then); another world still drops them.
    #[test]
    fn a_sampler_bump_keeps_the_seed_sections_and_replaces_them_lazily() {
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let sink = ing.seed_sink();
        assert!(sink.purge_stale(1, 10).is_empty());
        let t = lod_vox::class_table();
        let seed_key = SectionKey::new(0, 3, 4, 0, 5);
        let mut seed = Section::empty(seed_key, Source::Seed, 1);
        seed.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
        seed.refresh(t);
        ing.store().put(&seed).unwrap();
        let mixed = SectionKey::new(0, 0, 40, 2, 40);
        let mut m = Section::empty(mixed, Source::Mixed, 5);
        m.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
        m.refresh(t);
        ing.store().put(&m).unwrap();
        assert_eq!(sink.coverage(3, 4, 5, 1), Coverage::Full);
        // the sampler changes (stamp 2, the same world): nothing is removed, the node is stale, and a replacement lands in place
        assert!(sink.purge_stale(2, 10).is_empty());
        assert!(ing.store().contains(seed_key) && ing.store().contains(mixed), "the old sections stay readable");
        assert!(ing.store().get(seed_key).unwrap().is_some());
        assert_eq!(sink.coverage(3, 4, 5, 2), Coverage::Missing, "the workers make the node again");
        let mut fresh = Section::empty(seed_key, Source::Seed, 2);
        fresh.set(2, 2, 2, voxel::pack(17, 1, 0xF0));
        fresh.refresh(t);
        sink.put_node(3, 4, 5, 2, std::collections::BTreeMap::from([(0, fresh)]), true);
        assert_eq!(sink.coverage(3, 4, 5, 2), Coverage::Full);
        assert_eq!(ing.store().meta(seed_key).unwrap().stamp, 2);
        // the markers follow: the same stamp again does nothing, a different world drops what is not of its stamp
        assert!(sink.purge_stale(2, 10).is_empty() && ing.store().contains(mixed));
        // another world (a changed config: a content pack): the seed sections go, the real ones and (no save to rebuild them from) the mixed ones stay
        let real = SectionKey::new(0, 0, 41, 2, 41);
        let mut r = Section::empty(real, Source::Real, 7);
        r.set(2, 2, 2, voxel::pack(16, 1, 0xF0));
        r.refresh(t);
        ing.store().put(&r).unwrap();
        let gone = sink.purge_stale(3, 99);
        assert!(gone.contains(&seed_key) && !ing.store().contains(seed_key), "the seed-made section is wiped");
        assert!(ing.store().contains(real) && ing.store().contains(mixed), "real data is kept");
        assert_eq!(std::fs::read_to_string(cache.path().join("seed-lineage.txt")).unwrap().trim(), "99");
    }

    /// LOD keep-cache: a cache with a save to import from (single player) still drops the mixed sections on a sampler bump (the import rebuilds their real part with the
    /// new seed fill), and still keeps the older seed sections drawn; a cache without a save keeps the mixed ones.
    #[test]
    fn a_sampler_bump_with_a_save_drops_the_mixed_sections_and_reimports_but_keeps_the_seed_ones() {
        for has_save in [true, false] {
            let cache = tempfile::tempdir().unwrap();
            let ing = open(cache.path());
            let sink = ing.seed_sink();
            sink.set_has_save(has_save);
            assert!(sink.purge_stale(1, 10).is_empty());
            let t = lod_vox::class_table();
            let seed_key = SectionKey::new(0, 3, 4, 0, 5);
            let mut seed = Section::empty(seed_key, Source::Seed, 1);
            seed.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
            seed.refresh(t);
            ing.store().put(&seed).unwrap();
            let mixed = SectionKey::new(0, 0, 40, 2, 40);
            let mut m = Section::empty(mixed, Source::Mixed, 5);
            m.set(1, 1, 1, voxel::pack(16, 1, 0xF0));
            m.refresh(t);
            ing.store().put(&m).unwrap();
            let gone = sink.purge_stale(2, 10);
            assert!(ing.store().contains(seed_key), "the older seed section stays drawn (has_save {has_save})");
            assert_eq!(!ing.store().contains(mixed), has_save, "has_save {has_save}");
            assert_eq!(gone.contains(&mixed), has_save);
            assert_eq!(ing.core.reimport.load(Ordering::Acquire), has_save);
            assert_eq!(std::fs::read_to_string(cache.path().join("seed-stamp.txt")).unwrap().trim(), "2");
        }
    }

    /// LOD data audit M4: a region file the budget deleted is no longer "imported".
    #[test]
    fn an_evicted_region_is_forgotten_by_the_import_state() {
        let cache = tempfile::tempdir().unwrap();
        let ing = open(cache.path());
        let core = &ing.core;
        core.record_imported(0, 0, 0, (10, 20));
        core.record_imported(0, 3, 4, (11, 21));
        lock(&core.ready).insert((0, 3, 4));
        lock(&ing.session_done).insert((0, 3, 4));
        core.forget_regions(&[mc_lod::RegionId { dim: 0, x: 3, z: 4 }], &ing.session_done);
        let st = ImportState::load(&cache.path().join("import-d0.txt"));
        assert_eq!(st.0.get(&(0, 0)), Some(&(10, 20)));
        assert!(!st.0.contains_key(&(3, 4)));
        assert!(!ing.region_ready(0, 3, 4) && !lock(&ing.session_done).contains(&(0, 3, 4)));
    }

    /// LOD data audit L7: the listing keeps the file time to the nanosecond.
    #[test]
    fn region_times_are_finer_than_a_second() {
        let world = tempfile::tempdir().unwrap();
        saved_world(world.path());
        let r = list_regions(&world.path().join("region"));
        assert!(!r.is_empty());
        let md = std::fs::metadata(world.path().join("region").join(format!("r.{}.{}.mca", r[0].rx, r[0].rz))).unwrap();
        let ns = md.modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
        assert_eq!(r[0].mtime, ns);
    }
}
