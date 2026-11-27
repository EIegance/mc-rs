//! A world directory on disk: Anvil region files (`region/r.X.Z.mca`, through [`crate::region::RegionFile`]) and
//! `level.dat`. Chunks are read when the world loads one it does not have and written when it unloads or saves one;
//! region files are kept in memory and written back by [`RegionStorage::flush`].
//!
//! Two modes (`RegionStorage::set_async_io`):
//! - **inline** (the default of `RegionStorage::new`): a write compresses the chunk and puts it into the region file in
//!   memory on the calling thread; `flush` writes the changed files.
//! - **queued** (the servers): the vanilla mechanism of `AnvilChunkStorage`. The chunk's NBT is built on the tick thread (at
//!   the moment vanilla builds it: the state is captured there) and `write_owned` queues the tree (`chunkSaveQueue` /
//!   `queuedChunks`: a chunk queued twice keeps its place in the queue and gets the newer data); one "File IO Thread"
//!   takes them in order, encodes them (`NbtIo.write`), compresses them and puts them into the region file, and drops
//!   the tree. `read` looks into the queue first (`loadChunk`), so a chunk
//!   saved and loaded again before it was written comes back from the queue. `flush` (`ChunkIo.waitUntilFinished` +
//!   `RegionIo.flush`) waits until the queue is empty and the changed region files are on disk; `flush_async` only asks
//!   the IO thread to write them once the queue is empty (the 900-tick autosave).

use super::*;
use crate::nbt::{Nbt, NbtList};
use crate::pending_ticks::OrderedTick;
use crate::region::{MemFile, RegionFile};
use mc_jvm::JString;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// The pending ticks each chunk's save writes, by chunk position, in the ordered set's order ([`World::tick_index`]).
pub(super) type TickIndex = crate::pos_hash::ChunkMap<Vec<crate::chunk::TickEntry>>;
/// Ticks with |x| or |z| below this cannot make `x + 2` wrap.
const TICK_INDEX_BLOCK_LIMIT: i32 = 1 << 30;
/// Chunks with |cx| and |cz| below this have `cx * 16 - 2 .. cx * 16 + 16` without wrapping.
const TICK_INDEX_CHUNK_LIMIT: i32 = 1 << 26;
/// `RegionIo.getRegionFile`: with this many files open, all are closed.
const MAX_OPEN_REGIONS: usize = 256;
/// SERVER-LONGRUN P2: clean regions beyond this many open ...
const MAX_CLEAN_OPEN: usize = 32;
/// ... or beyond this many bytes held are closed, least recently used first.
const MAX_CLEAN_BYTES: usize = 256 << 20;
/// SAVE-FIX F8: a clean region file unused for this long leaves memory.
const IDLE_REGION: std::time::Duration = std::time::Duration::from_secs(300);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_secs() -> i32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i32).unwrap_or(0)
}

/// What `MC_REGION_IO` asks for: `async` / `sync` (anything else: no preference).
fn io_mode_from_env() -> Option<bool> {
    match std::env::var("MC_REGION_IO").ok().as_deref() {
        Some("async") => Some(true),
        Some("sync") => Some(false),
        _ => None,
    }
}

/// The region files held in memory (the `RegionFileCache`): behind a mutex because the IO thread writes into them while
/// the tick thread reads from them (vanilla's `RegionFile` methods are `synchronized` for the same reason).
struct Core {
    dir: PathBuf,
    regions: crate::pos_hash::ChunkMap<RegionFile<MemFile>>,
    /// The regions whose memory differs from the disk, with the generation of their last change (a flush that wrote an
    /// older state leaves the region changed).
    dirty: crate::pos_hash::PosMap<(i32, i32), u64>,
    generation: u64,
    /// Writes applied per region (a read-ahead of an older state is not used).
    epochs: crate::pos_hash::PosMap<(i32, i32), u64>,
    /// Held while a region file is written to disk (and by a close that writes changed regions): a region leaves memory
    /// only after the write of its file ended, so a reopen reads the newest file.
    disk: Arc<Mutex<()>>,
    /// Side files of chunks that became normal-size again: the stub in the region file is replaced in memory, but the side file is the only copy
    /// on disk until the region file is written, so it goes only after that write succeeded (a crash in between keeps the chunk).
    stale_side: Vec<((i32, i32), PathBuf)>,
    /// SAVE-FIX F8: when each held region was last used, and how long a clean one may stay idle in memory.
    last_used: crate::pos_hash::PosMap<(i32, i32), std::time::Instant>,
    idle_limit: std::time::Duration,
    /// SAVE-FIX F2: the chunks whose undecodable bytes were copied to `region/corrupt/` this session (once each).
    backed_up: std::collections::HashSet<(i32, i32)>,
}

impl Core {
    /// The stale side files of a region, to delete once the region file with its new state is on disk.
    fn take_stale(&mut self, key: (i32, i32)) -> Vec<PathBuf> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stale_side).into_iter().partition(|(k, _)| *k == key);
        self.stale_side = rest;
        mine.into_iter().map(|(_, p)| p).collect()
    }

    fn path(&self, rx: i32, rz: i32) -> PathBuf {
        self.dir.join("region").join(format!("r.{rx}.{rz}.mca"))
    }

    /// SAVE-AUDIT 4: where a chunk too big for the region file's sector count is kept (zlib bytes).
    fn side_path(&self, cx: i32, cz: i32) -> PathBuf {
        self.dir.join("region").join(format!("c.{cx}.{cz}.mcc"))
    }

    /// The chunk (cx, cz) as stored: the region file's stream, or the side file's when the region file holds the oversize stub.
    ///
    /// SAVE-FIX F1: a side file that cannot be read for another reason than not existing (a scanner, a permission error, a placeholder) is
    /// NOT an absent chunk: the chunk would be generated anew and its save would delete the side file. It panics like an unreadable region
    /// file does (the server stops with the reason, the file is untouched). A side file that reads but does not decode is moved aside as
    /// `.corrupt`. SAVE-FIX F2: bytes in the region file that do not decode (vanilla: the chunk is generated again over them) are copied to
    /// `region/corrupt/` first.
    fn read_chunk(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        let side = self.side_path(cx, cz);
        let r = self.region(cx, cz)?;
        let (lx, lz) = (cx & 31, cz & 31);
        let located = r.location(lx, lz).unwrap_or(0) != 0;
        if let Some(s) = r.chunk_stream(lx, lz) {
            return match s.read_nbt() {
                Ok(n) => Some(n.compound),
                Err(_) => {
                    self.backup_raw_chunk(cx, cz, "its data does not decode");
                    None
                }
            };
        }
        if r.is_oversize_stub(lx, lz) {
            let data = match crate::atomic_io::read_existing(&side) {
                Ok(Some(data)) => data,
                Ok(None) => {
                    eprintln!("the chunk {cx},{cz} is stored in {} which is missing; the chunk is generated again", side.display());
                    return None;
                }
                Err(e) => panic!(
                    "the chunk {cx},{cz} is stored in {} which cannot be read: {e}. Not treating it as an absent chunk (the next save would delete the file); \
                     close what holds the file (backup, antivirus, sync tool) and start again",
                    side.display()
                ),
            };
            let s = crate::region::ChunkStream { compression: if crate::compression::is_zstd(&data) { crate::region::COMPRESSION_ZSTD } else { 2 }, data };
            return match s.read_nbt() {
                Ok(n) => Some(n.compound),
                Err(_) => {
                    match quarantine_region_file(&side) {
                        Ok(kept) => eprintln!("the side file {} of chunk {cx},{cz} does not decode; it is kept as {} and the chunk is generated again", side.display(), kept.display()),
                        Err(e) => eprintln!("the side file {} of chunk {cx},{cz} does not decode (it could not be moved aside: {e}); the chunk is generated again", side.display()),
                    }
                    None
                }
            };
        }
        if located {
            self.backup_raw_chunk(cx, cz, "its sector entry is not readable");
        }
        None
    }

    /// SAVE-FIX F2: copies the chunk's raw sectors to `region/corrupt/c.X.Z-<time>.bin` (once per chunk and session) before the chunk is
    /// generated again and the sectors are reused.
    fn backup_raw_chunk(&mut self, cx: i32, cz: i32, why: &str) {
        if !self.backed_up.insert((cx, cz)) {
            return;
        }
        let key = (cx >> 5, cz >> 5);
        let Some(r) = self.regions.get_mut(&key) else { return };
        let loc = r.location(cx & 31, cz & 31).unwrap_or(0);
        let data = &r.file().data;
        let start = (((loc >> 8) as usize) * 4096).min(data.len());
        let end = (start + ((loc & 0xFF) as usize) * 4096).min(data.len());
        let raw = data[start..end].to_vec();
        let dir = self.dir.join("region").join("corrupt");
        let path = dir.join(format!("c.{cx}.{cz}-{}.bin", now_secs()));
        let result = crate::session_lock::guard_file(&path).and_then(|()| std::fs::create_dir_all(&dir)).and_then(|()| crate::atomic_io::write_atomic(&path, &raw));
        match result {
            Ok(()) => eprintln!("the chunk {cx},{cz} cannot be read ({why}); its {} bytes are kept in {} and the chunk is generated again", raw.len(), path.display()),
            Err(e) => {
                self.backed_up.remove(&(cx, cz));
                eprintln!("the chunk {cx},{cz} cannot be read ({why}) and its bytes could not be kept in {}: {e}", path.display());
            }
        }
    }

    /// SAVE-FIX F8: drops the clean regions that were not used for `idle_limit` (they are on disk as they are; a reopen reads them again).
    fn evict_idle(&mut self) {
        let now = std::time::Instant::now();
        let limit = self.idle_limit;
        let (dirty, last) = (&self.dirty, &self.last_used);
        self.regions.retain(|k, _| dirty.contains_key(k) || last.get(k).is_none_or(|t| now.duration_since(*t) < limit));
        let regions = &self.regions;
        self.last_used.retain(|k, _| regions.contains_key(k));
    }

    fn mark_dirty(&mut self, key: (i32, i32)) {
        self.generation += 1;
        self.dirty.insert(key, self.generation);
    }

    #[cfg(feature = "perf-layer")]
    fn epoch(&self, key: (i32, i32)) -> u64 {
        self.epochs.get(&key).copied().unwrap_or(0)
    }

    /// The region file of chunk (cx, cz), opened (from disk, in memory) on first use; `None` when the file is damaged the way
    /// `new RegionFile(file)` throws a runtime exception for (a sector table pointing outside the file, ...). The original
    /// does not cache a file whose constructor threw: `ServerChunkCache.loadChunkFromStorage` catches the exception, prints
    /// it and generates the chunk; a save of a chunk of that region fails with the same exception, is printed and drops
    /// the chunk. The file on disk is never touched (it is not in the map, so nothing flushes it).
    ///
    /// A file that cannot be read for another reason than not existing (a sharing violation by a backup tool or an
    /// antivirus, a permission error) is NOT an empty region: the next flush would overwrite the real file with a new one.
    /// The original's `RandomAccessFile` either opens the file or the write throws; this panics (the server stops, with the
    /// reason) instead of losing the region.
    ///
    /// `RegionIo.getRegionFile`: with 256 files open, they are all closed (here: written when changed, then dropped).
    fn region(&mut self, cx: i32, cz: i32) -> Option<&mut RegionFile<MemFile>> {
        let key = (cx >> 5, cz >> 5);
        if !self.regions.contains_key(&key) {
            self.evict_idle();
            if self.regions.len() >= MAX_OPEN_REGIONS {
                self.close_all_regions();
            }
            let path = self.path(key.0, key.1);
            // (SAVE-LOAD-FIX S1: a sharing violation of a scanner / backup tool is retried briefly before the panic)
            let bytes = match crate::atomic_io::read_existing(&path).map(Option::unwrap_or_default) {
                Ok(b) => b,
                Err(e) => panic!(
                    "cannot read the region file {}: {e}. Not treating it as an empty region (the next save would overwrite it); \
                     close what holds the file (backup, antivirus, sync tool) and start again",
                    path.display()
                ),
            };
            match RegionFile::open(MemFile::new(bytes), Box::new(now_secs)) {
                Ok(r) => {
                    self.regions.insert(key, r);
                }
                Err(e) => {
                    // (SAVE-LOAD-FIX S2: the original leaves such a file for ever, so everything built in its 32x32 chunks is dropped at each
                    // save. The file is moved aside whole, as `<file>.corrupt` (nothing is overwritten or deleted), and the region starts anew)
                    match quarantine_region_file(&path) {
                        Ok(kept) => {
                            eprintln!(
                                "java.lang.{}: the region file {} is damaged; it is kept as {} and a new region file is started there (its chunks are generated again)",
                                e.java_class(),
                                path.display(),
                                kept.display()
                            );
                            match RegionFile::open(MemFile::new(Vec::new()), Box::new(now_secs)) {
                                Ok(r) => {
                                    self.regions.insert(key, r);
                                }
                                Err(_) => return None,
                            }
                        }
                        Err(why) => {
                            eprintln!(
                                "java.lang.{}: the region file {} is damaged (its chunks are not loaded and nothing is written to it; it could not be moved aside: {why})",
                                e.java_class(),
                                path.display()
                            );
                            return None;
                        }
                    }
                }
            }
            self.evict_over_budget(key);
        }
        // (after the open: the eviction above prunes the clock of regions that are not held)
        self.last_used.insert(key, std::time::Instant::now());
        self.regions.get_mut(&key)
    }

    /// SERVER-LONGRUN P2: after a region was opened, the least recently used CLEAN regions are closed while more than `MAX_CLEAN_OPEN` are held or
    /// they hold more than `MAX_CLEAN_BYTES` (a server that roams for weeks would otherwise climb to 256 whole region files per dimension).
    /// A changed region is only closed by a flush; `keep` (the one just opened) stays.
    fn evict_over_budget(&mut self, keep: (i32, i32)) {
        let mut bytes: usize = self.regions.values().map(|r| r.file().data.len()).sum();
        while self.regions.len() > MAX_CLEAN_OPEN || bytes > MAX_CLEAN_BYTES {
            let victim = self.regions.keys().filter(|k| **k != keep && !self.dirty.contains_key(*k)).min_by_key(|k| self.last_used.get(*k).copied()).copied();
            let Some(v) = victim else { break };
            if let Some(r) = self.regions.remove(&v) {
                bytes = bytes.saturating_sub(r.file().data.len());
            }
            self.last_used.remove(&v);
        }
    }

    /// `RegionIo.flush()`: every region file closed. Ours are in memory, so the changed ones are written first (and stay open
    /// when that fails); reopening one reads the file just written, the same bytes the original's `RandomAccessFile` holds.
    fn close_all_regions(&mut self) {
        let _ = std::fs::create_dir_all(self.dir.join("region"));
        // (the IO thread may be writing a region file: its write ends before any region is dropped)
        let disk = self.disk.clone();
        let _disk = lock(&disk);
        // (a key that is changed but not open - its write is just being made or queued - stays changed)
        for key in self.dirty.keys().copied().filter(|k| self.regions.contains_key(k)).collect::<Vec<_>>() {
            let stale = self.take_stale(key);
            match self.write_region(key) {
                Ok(()) => {
                    self.dirty.remove(&key);
                    crate::save_health::ok(&self.path(key.0, key.1).display().to_string());
                    for p in stale {
                        let _ = std::fs::remove_file(p);
                    }
                }
                Err(e) => {
                    self.stale_side.extend(stale.into_iter().map(|p| (key, p)));
                    let path = self.path(key.0, key.1);
                    crate::save_health::failed(&path.display().to_string(), &e.to_string());
                    eprintln!("Saving the region file {} failed: {e}", path.display());
                }
            }
        }
        let dirty = &self.dirty;
        self.regions.retain(|k, _| dirty.contains_key(k));
    }

    /// Writes one region file: to `<file>.tmp` first, then renamed over the original, so a crash or a full disk in the middle of
    /// the write leaves the old file whole (the bytes are the same as a direct write).
    fn write_region(&self, key: (i32, i32)) -> std::io::Result<()> {
        let Some(r) = self.regions.get(&key) else { return Ok(()) };
        write_file_atomically(&self.path(key.0, key.1), &r.file().data)
    }

    /// Puts a compressed chunk into its region file (`RegionFile.write`), marking the region changed. Returns the sectors
    /// the chunk had and has, or `None` when the region file is damaged (the chunk is not saved).
    fn apply_write(&mut self, cx: i32, cz: i32, compressed: &[u8]) -> Option<((i32, i32), (i32, i32))> {
        let key = (cx >> 5, cz >> 5);
        // (the region may have been closed since the write was queued: it is written again)
        self.mark_dirty(key);
        let Some(r) = self.region(cx, cz) else {
            eprintln!("the chunk {cx},{cz} is not saved: its region file is damaged");
            return None;
        };
        let old = r.location(cx & 31, cz & 31).unwrap_or(0);
        let was_stub = r.is_oversize_stub(cx & 31, cz & 31);
        // SAVE-AUDIT 4: 256 sectors or more do not fit the sector count (vanilla drops the write and keeps the old copy, silently): the
        // chunk's bytes go to the side file `region/c.X.Z.mcc` and the region file gets a stub
        let oversize = (compressed.len() as i64 + 5) / 4096 + 1 >= 256;
        if oversize {
            let side = self.side_path(cx, cz);
            // (a world that was never flushed has no region folder yet)
            let _ = std::fs::create_dir_all(self.dir.join("region"));
            // (a stale side file of this chunk that is waiting for its delete is live again)
            self.stale_side.retain(|(_, p)| *p != side);
            if let Err(e) = write_file_atomically(&side, compressed) {
                crate::save_health::failed(&side.display().to_string(), &e.to_string());
                eprintln!("the chunk {cx},{cz} is too big for a region file ({} bytes compressed) and its side file {} could not be written: {e}; the old copy stays", compressed.len(), side.display());
                return None;
            }
            crate::save_health::ok(&side.display().to_string());
            eprintln!("the chunk {cx},{cz} is too big for a region file ({} bytes compressed): stored in {}", compressed.len(), side.display());
        }
        let r = self.regions.get_mut(&key)?;
        // (SAVE-FIX F3: a region file that refuses the chunk skips this chunk, as vanilla's catch of `saveChunk` does; it no longer ends the IO thread)
        let put = if oversize { r.write_oversize_stub(cx & 31, cz & 31) } else { r.write_chunk(cx & 31, cz & 31, compressed) };
        if let Err(e) = put {
            eprintln!("java.lang.{}: the chunk {cx},{cz} is not saved: its region file does not take it", e.java_class());
            return None;
        }
        if !oversize && was_stub {
            // (deleted after the region file without the stub is on disk, see `stale_side`)
            let side = self.side_path(cx, cz);
            if !self.stale_side.iter().any(|(_, p)| *p == side) {
                self.stale_side.push((key, side));
            }
        }
        let r = self.regions.get_mut(&key)?;
        let new = r.location(cx & 31, cz & 31).unwrap_or(0);
        *self.epochs.entry(key).or_insert(0) += 1;
        Some(((old >> 8, old & 0xFF), (new >> 8, new & 0xFF)))
    }
}

/// SAVE-LOAD-FIX S2: moves a damaged region file to `<file>.corrupt` (`.corrupt.1`, ... when that name is taken: an earlier damaged copy is never
/// replaced). Refused, with the file untouched, when a newer process owns the world (`session.lock`).
fn quarantine_region_file(path: &std::path::Path) -> std::io::Result<PathBuf> {
    crate::session_lock::guard_file(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 0..1000 {
        let kept = path.with_file_name(if n == 0 { format!("{name}.corrupt") } else { format!("{name}.corrupt.{n}") });
        if !kept.exists() {
            std::fs::rename(path, &kept)?;
            return Ok(kept);
        }
    }
    Err(std::io::Error::other("too many .corrupt copies of the region file"))
}

fn write_file_atomically(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    // SAVE-AUDIT 3: a newer process owns the world (`session.lock`): this one writes no region file (it stays changed, nothing is lost here)
    crate::session_lock::guard_file(path)?;
    crate::atomic_io::write_atomic(path, data)
}

/// Writes the changed region files to disk, one at a time (each through a temporary file, see [`write_file_atomically`]; the
/// memory of a region is copied under the lock, the file is written without it). Every file is tried; the ones that failed
/// stay changed, and the first error is returned.
fn flush_dirty(shared: &Shared) -> std::io::Result<()> {
    let (dir, disk, keys) = {
        let core = lock(&shared.core);
        (core.dir.clone(), core.disk.clone(), core.dirty.keys().copied().collect::<Vec<_>>())
    };
    if keys.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("region"))?;
    let mut first_error = None;
    let total = keys.len();
    for (done, key) in keys.into_iter().enumerate() {
        crate::save_health::progress(done, total);
        let mut core = lock(&shared.core);
        let Some(&generation) = core.dirty.get(&key) else { continue };
        let Some(r) = core.regions.get(&key) else {
            // changed but not open (its write was dropped: the region file is damaged): nothing to write
            core.dirty.remove(&key);
            continue;
        };
        let data = r.file().data.clone();
        let path = core.path(key.0, key.1);
        let stale = core.take_stale(key);
        let held = lock(&disk);
        drop(core);
        let result = write_file_atomically(&path, &data);
        drop(held);
        let what = path.display().to_string();
        match result {
            Ok(()) => {
                crate::save_health::ok(&what);
                let mut core = lock(&shared.core);
                if core.dirty.get(&key) == Some(&generation) {
                    core.dirty.remove(&key);
                }
                drop(core);
                // (the region file without the stub is on disk: the side files it no longer names can go)
                for p in stale {
                    let _ = std::fs::remove_file(p);
                }
            }
            Err(e) => {
                crate::save_health::failed(&what, &e.to_string());
                lock(&shared.core).stale_side.extend(stale.into_iter().map(|p| (key, p)));
                first_error.get_or_insert(e);
            }
        }
    }
    crate::save_health::progress(total, total);
    {
        let mut core = lock(&shared.core);
        core.evict_idle();
        // (SERVER-LONGRUN P2: what the flush just made clean may go past the budget)
        core.evict_over_budget((i32::MIN, i32::MIN));
    }
    first_error.map_or(Ok(()), Err)
}

type QueuedChunk = Arc<Mutex<NbtCompound>>;

/// `AnvilChunkStorage.chunkSaveQueue` + `queuedChunks`, and the IO thread's requests.
#[derive(Default)]
struct IoQueue {
    /// The queued chunks, oldest first (each once).
    order: VecDeque<(i32, i32)>,
    /// The NBT of each queued chunk (behind a mutex: a list's tag type is a `Cell`, and the tick thread may read the tree while
    /// the IO thread encodes it). A chunk leaves the map after its data is in the region file.
    pending: HashMap<(i32, i32), QueuedChunk>,
    flush_requested: u64,
    flush_done: u64,
    flush_error: Option<(std::io::ErrorKind, String)>,
    /// The IO thread died of a panic (a region file that cannot be read, ...): the tick thread panics with this.
    failed: Option<String>,
    shutdown: bool,
    /// Tests: the IO thread takes no job while this is set.
    #[cfg(test)]
    paused: bool,
}

struct Shared {
    core: Mutex<Core>,
    queue: Mutex<IoQueue>,
    /// The IO thread waits here for chunks, a flush request or the end.
    wake: Condvar,
    /// The tick thread waits here for the queue to drain.
    idle: Condvar,
}

/// The "File IO Thread" (`ChunkIo.run`, without its 10 ms pause between chunks): takes the oldest queued chunk, compresses it
/// without any lock, puts it into its region file, and drops it from the queue unless it was queued again meanwhile; with an
/// empty queue it writes the changed region files when asked to.
fn io_thread(shared: Arc<Shared>) {
    enum Job {
        Write((i32, i32), QueuedChunk),
        Flush(u64),
    }
    let body = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loop {
        let job = {
            let mut q = lock(&shared.queue);
            loop {
                if q.shutdown {
                    return;
                }
                #[cfg(test)]
                if q.paused {
                    q = shared.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
                    continue;
                }
                if let Some(&key) = q.order.front() {
                    break Job::Write(key, q.pending[&key].clone());
                }
                if q.flush_requested > q.flush_done {
                    break Job::Flush(q.flush_requested);
                }
                q = shared.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
        };
        match job {
            Job::Write(key, data) => {
                // (SAVE-FIX F3: a tree that does not encode is skipped and logged, as vanilla's `saveChunk` catch does; it no longer ends the thread)
                match crate::nbt::write_ref(&JString::new(), &lock(&data)) {
                    Ok(encoded) => {
                        let compressed = crate::compression::compress_chunk(&encoded);
                        drop(encoded);
                        lock(&shared.core).apply_write(key.0, key.1, &compressed);
                    }
                    Err(e) => eprintln!("the chunk {},{} is not saved: its data does not encode: {e:?}", key.0, key.1),
                }
                let mut q = lock(&shared.queue);
                // (the tree is dropped here, off the tick thread, unless the chunk was queued again)
                let done = if q.pending.get(&key).is_some_and(|now| Arc::ptr_eq(now, &data)) {
                    q.order.pop_front();
                    q.pending.remove(&key)
                } else {
                    None
                };
                if q.pending.is_empty() {
                    shared.idle.notify_all();
                }
                drop(q);
                drop(done);
                drop(data);
            }
            Job::Flush(n) => {
                // (SERVER-LONGRUN P2: the error goes back to the world through `take_async_flush_error`, which the host logs)
                let result = flush_dirty(&shared);
                let mut q = lock(&shared.queue);
                q.flush_done = n;
                q.flush_error = result.err().map(|e| (e.kind(), e.to_string()));
                shared.idle.notify_all();
            }
        }
    }));
    if let Err(p) = body {
        let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into());
        lock(&shared.queue).failed = Some(msg);
        shared.idle.notify_all();
    }
}

/// The region files of one dimension's directory.
pub struct RegionStorage {
    pub dir: PathBuf,
    shared: Arc<Shared>,
    /// Queued mode (see the module docs).
    async_io: bool,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The performance layer's read-ahead and write-behind compression (made on the first write or read-ahead when
    /// the layer is on). Queued mode uses its read-ahead only.
    #[cfg(feature = "perf-layer")]
    io: Option<crate::perf::region_io::RegionIo>,
    /// Queued mode: the region's write count when a read-ahead was made.
    #[cfg(feature = "perf-layer")]
    read_epochs: crate::pos_hash::ChunkMap<u64>,
}

impl RegionStorage {
    /// Inline mode, unless `MC_REGION_IO=async`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let core = Core {
            dir: dir.clone(),
            regions: Default::default(),
            dirty: Default::default(),
            stale_side: Vec::new(),
            generation: 0,
            epochs: Default::default(),
            disk: Arc::new(Mutex::new(())),
            last_used: Default::default(),
            idle_limit: IDLE_REGION,
            backed_up: Default::default(),
        };
        let shared = Arc::new(Shared { core: Mutex::new(core), queue: Mutex::new(IoQueue::default()), wake: Condvar::new(), idle: Condvar::new() });
        Self {
            dir,
            shared,
            async_io: io_mode_from_env() == Some(true),
            thread: None,
            #[cfg(feature = "perf-layer")]
            io: None,
            #[cfg(feature = "perf-layer")]
            read_epochs: Default::default(),
        }
    }

    /// A server's storage: queued mode, unless `MC_REGION_IO=sync`.
    pub fn new_server(dir: impl Into<PathBuf>) -> Self {
        let mut s = Self::new(dir);
        s.set_async_io(io_mode_from_env() != Some(false));
        s
    }

    /// Switches the mode; going back to inline waits for the queue first.
    pub fn set_async_io(&mut self, on: bool) {
        if !on && self.async_io {
            let _ = self.flush();
            self.stop_thread();
        }
        self.async_io = on;
    }

    pub fn is_async_io(&self) -> bool {
        self.async_io
    }

    fn stop_thread(&mut self) {
        if let Some(t) = self.thread.take() {
            lock(&self.shared.queue).shutdown = true;
            self.shared.wake.notify_all();
            let _ = t.join();
            lock(&self.shared.queue).shutdown = false;
        }
    }

    fn ensure_thread(&mut self) {
        if self.thread.is_none() {
            let shared = self.shared.clone();
            self.thread = Some(std::thread::Builder::new().name("File IO Thread".into()).spawn(move || io_thread(shared)).expect("the File IO Thread starts"));
        }
    }

    /// A panic of the IO thread (an unreadable region file, a chunk the region cannot take) stops the tick thread, as the
    /// same failure does in inline mode.
    fn check_io(&self) {
        if let Some(msg) = lock(&self.shared.queue).failed.clone() {
            panic!("the File IO Thread failed: {msg}");
        }
    }

    /// The queued NBT of the chunk, if it is waiting to be written (`loadChunk`'s look into `chunkSaveQueue`).
    fn queued(&self, cx: i32, cz: i32) -> Option<QueuedChunk> {
        lock(&self.shared.queue).pending.get(&(cx, cz)).cloned()
    }

    /// Chunks waiting for the IO thread.
    pub fn queued_chunks(&self) -> usize {
        lock(&self.shared.queue).pending.len()
    }

    /// Slice M1: the region files held in memory and their bytes (the leak hunt's counters).
    pub fn mem_stats(&self) -> (usize, usize) {
        let core = lock(&self.shared.core);
        (core.regions.len(), core.regions.values().map(|r| r.file().data.len()).sum())
    }

    /// The chunk's root compound (`{Level: ...}`), if the region file has it.
    pub fn read(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        if self.async_io {
            self.check_io();
            // `AnvilChunkStorage.loadChunk`: a chunk still in the save queue is read from there
            if let Some(tree) = self.queued(cx, cz) {
                // (what a read of the written file gives: the tree through its bytes)
                let bytes = crate::nbt::write_ref(&JString::new(), &lock(&tree)).expect("chunk NBT encodes");
                return crate::nbt::read(&bytes).ok().map(|n| n.compound);
            }
            #[cfg(feature = "perf-layer")]
            if let Some(epoch) = self.read_epochs.remove(&(cx, cz)) {
                let key = (cx >> 5, cz >> 5);
                // (used only while no write reached the region since: else the bytes may have changed)
                if lock(&self.shared.core).epoch(key) == epoch {
                    // (an unparseable read-ahead falls through to `read_chunk`, which keeps a copy of the bytes)
                    if let Some(Some(c)) = self.io.as_mut().and_then(|io| io.take_read(cx, cz)) {
                        return Some(c);
                    }
                } else if let Some(io) = self.io.as_mut() {
                    io.invalidate(cx, cz, key, &[]);
                }
            }
        }
        #[cfg(feature = "perf-layer")]
        if !self.async_io {
            // every queued write of the region first (a read sees the writes before it); then a read-ahead of the
            // bytes as they are now, if one was made
            self.apply_pending(Some((cx >> 5, cz >> 5)));
            if let Some(Some(c)) = self.io.as_mut().and_then(|io| io.take_read(cx, cz)) {
                return Some(c);
            }
        }
        lock(&self.shared.core).read_chunk(cx, cz)
    }

    /// Whether the region file has the chunk (opens the region in memory, as a read would; nothing is written) or it is queued.
    pub fn has_chunk(&mut self, cx: i32, cz: i32) -> bool {
        if self.async_io && self.queued(cx, cz).is_some() {
            return true;
        }
        lock(&self.shared.core).region(cx, cz).is_some_and(|r| r.has_chunk(cx & 31, cz & 31).unwrap_or(false))
    }

    /// [`RegionStorage::write_owned`] for a compound the caller keeps (copied in queued mode).
    pub fn write(&mut self, cx: i32, cz: i32, root: &NbtCompound) {
        if self.async_io {
            self.write_owned(cx, cz, root.clone());
        } else {
            self.write_inline(cx, cz, root);
        }
    }

    /// Writes the chunk's root compound: handed to the IO thread (queued mode: `AnvilChunkStorage.saveChunk`'s
    /// `queueChunkSave`; the thread encodes, compresses and drops it) or (inline) encoded, compressed and put into the region
    /// file here.
    pub fn write_owned(&mut self, cx: i32, cz: i32, root: NbtCompound) {
        if !self.async_io {
            self.write_inline(cx, cz, &root);
            return;
        }
        self.check_io();
        self.ensure_thread();
        let mut q = lock(&self.shared.queue);
        // a chunk queued again keeps its place and gets the newer data
        let replaced = q.pending.insert((cx, cz), Arc::new(Mutex::new(root)));
        if replaced.is_none() {
            q.order.push_back((cx, cz));
        }
        drop(q);
        // (the tree it replaced is dropped here, as vanilla's list entry would be collected)
        drop(replaced);
        self.shared.wake.notify_one();
    }

    fn write_inline(&mut self, cx: i32, cz: i32, root: &NbtCompound) {
        // (SAVE-FIX F3: a tree that does not encode is logged and skipped, as vanilla's `saveChunk` catch does)
        let bytes = match crate::nbt::write_ref(&JString::new(), root) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("the chunk {cx},{cz} is not saved: its data does not encode: {e:?}");
                return;
            }
        };
        lock(&self.shared.core).mark_dirty((cx >> 5, cz >> 5));
        #[cfg(feature = "perf-layer")]
        if let Some(io) = self.layer_io() {
            // compressed by a worker; written in order (as soon as it is ready, at the latest before the region is
            // read, written synchronously or flushed)
            io.queue_write(cx, cz, bytes);
            while self.io.as_ref().is_some_and(|io| io.front_ready()) {
                self.apply_front();
            }
            return;
        }
        // (the region may be damaged: `apply_write` says so and drops the chunk)
        lock(&self.shared.core).apply_write(cx, cz, &crate::compression::compress_chunk(&bytes));
    }

    /// The layer's region IO, made on first use (None: the layer is off).
    #[cfg(feature = "perf-layer")]
    fn layer_io(&mut self) -> Option<&mut crate::perf::region_io::RegionIo> {
        let cfg = crate::perf::config();
        if self.io.is_none() && cfg.enabled {
            self.io = Some(crate::perf::region_io::RegionIo::new(cfg));
        }
        self.io.as_mut()
    }

    /// Applies the oldest queued write: its compressed bytes into the region file (`write_chunk_nbt`'s
    /// `write_chunk`), and drops the read-aheads of the sectors it replaced.
    #[cfg(feature = "perf-layer")]
    fn apply_front(&mut self) {
        let Some(io) = self.io.as_mut() else { return };
        let Some((seq, cx, cz)) = io.pending.pop_front() else { return };
        let data = io.take_write(seq);
        self.apply_write(cx, cz, &data);
    }

    #[cfg(feature = "perf-layer")]
    fn apply_write(&mut self, cx: i32, cz: i32, compressed: &[u8]) {
        let key = (cx >> 5, cz >> 5);
        let Some((old, new)) = lock(&self.shared.core).apply_write(cx, cz, compressed) else { return };
        if let Some(io) = self.io.as_mut() {
            io.invalidate(cx, cz, key, &[old, new]);
        }
    }

    /// Applies the queued writes of one region (all regions: `None`), in their order.
    #[cfg(feature = "perf-layer")]
    fn apply_pending(&mut self, region: Option<(i32, i32)>) {
        let Some(io) = self.io.as_mut() else { return };
        if io.pending.is_empty() {
            return;
        }
        let (mine, rest): (std::collections::VecDeque<_>, std::collections::VecDeque<_>) =
            std::mem::take(&mut io.pending).into_iter().partition(|&(_, cx, cz)| region.is_none_or(|k| (cx >> 5, cz >> 5) == k));
        io.pending = rest;
        for (seq, cx, cz) in mine {
            let data = self.io.as_mut().unwrap().take_write(seq);
            self.apply_write(cx, cz, &data);
        }
    }

    /// The performance layer: parse the stored chunk on a worker before it is read (nothing if the region does not
    /// have it, or a read-ahead exists).
    #[cfg(feature = "perf-layer")]
    pub fn read_ahead(&mut self, cx: i32, cz: i32) {
        if self.layer_io().is_none_or(|io| io.has_read_ahead(cx, cz)) {
            return;
        }
        if self.async_io {
            // (a queued chunk is read from the queue)
            if self.queued(cx, cz).is_some() {
                return;
            }
        } else {
            self.apply_pending(Some((cx >> 5, cz >> 5)));
        }
        let key = (cx >> 5, cz >> 5);
        let (loc, stream, epoch) = {
            let mut core = lock(&self.shared.core);
            let epoch = core.epoch(key);
            let Some(r) = core.region(cx, cz) else { return };
            let loc = r.location(cx & 31, cz & 31).unwrap_or(0);
            if loc == 0 {
                return;
            }
            let Some(stream) = r.chunk_stream(cx & 31, cz & 31) else { return };
            (loc, stream, epoch)
        };
        let span = crate::perf::region_io::Span { region: key, start: loc >> 8, count: loc & 0xFF };
        if self.io.as_mut().unwrap().read_ahead(cx, cz, span, stream) && self.async_io {
            self.read_epochs.insert((cx, cz), epoch);
        }
    }

    /// The layer's counters: (reads, writes).
    #[cfg(feature = "perf-layer")]
    pub fn io_stats(&self) -> Option<(crate::perf::pool::PoolStats, crate::perf::pool::PoolStats)> {
        self.io.as_ref().map(|io| io.stats())
    }

    /// Queued mode: asks the IO thread to write the changed region files once the queue is empty (returns at once).
    pub fn flush_async(&mut self) {
        if !self.async_io {
            let _ = self.flush();
            return;
        }
        self.check_io();
        self.ensure_thread();
        lock(&self.shared.queue).flush_requested += 1;
        self.shared.wake.notify_one();
    }

    /// SERVER-LONGRUN P2: the error of the last region-file flush the IO thread made on its own (an autosave's), once.
    pub fn take_async_flush_error(&mut self) -> Option<std::io::Error> {
        lock(&self.shared.queue).flush_error.take().map(|(kind, msg)| std::io::Error::new(kind, msg))
    }

    /// `ChunkIo.waitUntilFinished`: waits until every queued chunk is in its region file and every asked flush is done.
    pub fn wait_for_finish(&self) {
        let mut q = lock(&self.shared.queue);
        while !(q.pending.is_empty() && q.flush_done >= q.flush_requested) && q.failed.is_none() {
            q = self.shared.idle.wait(q).unwrap_or_else(PoisonError::into_inner);
        }
        drop(q);
        self.check_io();
    }

    /// Writes the changed region files to disk (each through a temporary file, see `write_file_atomically`), after the queue
    /// has been written (`waitUntilFinished` + `RegionIo.flush`). Every file is tried; the ones that failed stay changed, and
    /// the first error is returned.
    pub fn flush(&mut self) -> std::io::Result<()> {
        let salvaged = self.salvage_failed_io();
        let result = self.flush_inner();
        match (result, salvaged) {
            (Ok(()), Some(msg)) => Err(std::io::Error::other(format!("the File IO Thread failed: {msg}"))),
            (r, _) => r,
        }
    }

    /// SAVE-FIX F3: after the File IO Thread died of a panic, the changes still queued and every changed region file are written on the
    /// caller's thread (the crash save would otherwise stop at the first `check_io`). The chunk that killed the thread is logged and skipped.
    /// The storage is inline afterwards. Returns the thread's failure message (`None`: the thread was fine, nothing was done).
    pub fn salvage_failed_io(&mut self) -> Option<String> {
        let msg = lock(&self.shared.queue).failed.clone()?;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        loop {
            let (key, data) = {
                let mut q = lock(&self.shared.queue);
                let Some(key) = q.order.pop_front() else { break };
                (key, q.pending.remove(&key))
            };
            let Some(data) = data else { continue };
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match crate::nbt::write_ref(&JString::new(), &lock(&data)) {
                Ok(encoded) => {
                    lock(&self.shared.core).apply_write(key.0, key.1, &crate::compression::compress_chunk(&encoded));
                    true
                }
                Err(_) => false,
            }));
            if !matches!(done, Ok(true)) {
                eprintln!("the chunk {},{} is not saved (after the File IO Thread failed: {msg})", key.0, key.1);
                crate::save_health::failed(&format!("chunk {},{} of {}", key.0, key.1, self.dir.display()), &msg);
            }
        }
        {
            let mut q = lock(&self.shared.queue);
            q.failed = None;
            q.flush_done = q.flush_requested;
            q.flush_error = None;
            q.shutdown = false;
        }
        self.shared.idle.notify_all();
        self.async_io = false;
        Some(msg)
    }

    fn flush_inner(&mut self) -> std::io::Result<()> {
        if self.async_io && self.thread.is_some() {
            self.flush_async();
            self.wait_for_finish();
            return match lock(&self.shared.queue).flush_error.take() {
                Some((kind, msg)) => Err(std::io::Error::new(kind, msg)),
                None => Ok(()),
            };
        }
        #[cfg(feature = "perf-layer")]
        self.apply_pending(None);
        flush_dirty(&self.shared)
    }

    #[cfg(test)]
    fn close_all_regions(&mut self) {
        lock(&self.shared.core).close_all_regions();
    }

    #[cfg(test)]
    fn region_bytes(&self, key: (i32, i32)) -> Option<Vec<u8>> {
        lock(&self.shared.core).regions.get(&key).map(|r| r.file().data.clone())
    }

    #[cfg(test)]
    fn held_regions(&self) -> usize {
        lock(&self.shared.core).regions.len()
    }
}

impl Drop for RegionStorage {
    /// The IO thread ends (what is still queued is dropped, as the memory of an inline storage is).
    fn drop(&mut self) {
        self.stop_thread();
    }
}

impl World {
    /// A chunk from storage, as the world reads it: its entities go to the saved-entity list (made when the chunk is
    /// loaded), the rest to [`World::reload_saved_chunk`].
    pub(super) fn chunk_from_storage(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        let mut root = self.storage.as_mut()?.read(cx, cz)?;
        // the root is dropped: its Level is moved out, not copied
        let mut level = match root.take("Level")? {
            Nbt::Compound(c) => c,
            _ => return None,
        };
        let entities: Vec<NbtCompound> = level
            .get_list_mut("Entities")
            .map(|l| std::mem::take(&mut l.elements).into_iter().filter_map(|e| if let Nbt::Compound(c) = e { Some(c) } else { None }).collect())
            .unwrap_or_default();
        // put on the existing key: replaced in place, so the compound's iteration order is unchanged
        level.put("Entities", Nbt::List(NbtList::new()));
        // the stored list is the chunk's whole truth: the kept entities are read again from it
        self.foreign_entities.remove(&(cx, cz));
        self.saved_entities.insert((cx, cz), entities);
        Some(level)
    }

    /// The pending ticks [`Chunk::write_nbt`] writes for chunk (cx, cz) - x in `[cx*16 - 2, cx*16 + 16)`, the same for
    /// z, with its wrapping arithmetic - in the order of the world's ordered set: the same subsequence `write_nbt`
    /// would pick from all of them (it filters again and keeps every one), without copying the whole set per chunk.
    /// With an index ([`World::tick_index`]) and a chunk where no arithmetic wraps, the index's bucket.
    pub(super) fn chunk_ticks(&self, cx: i32, cz: i32, index: Option<&TickIndex>) -> Vec<crate::chunk::TickEntry> {
        if let Some(ix) = index {
            if cx.abs() < TICK_INDEX_CHUNK_LIMIT && cz.abs() < TICK_INDEX_CHUNK_LIMIT {
                return ix.get(&(cx, cz)).cloned().unwrap_or_default();
            }
        }
        let x0 = (cx << 4).wrapping_sub(2);
        let x1 = x0.wrapping_add(16 + 2);
        let z0 = (cz << 4).wrapping_sub(2);
        let z1 = z0.wrapping_add(16 + 2);
        let wanted = |t: &crate::chunk::TickEntry| t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1;
        if self.tick_buckets_usable(cx, cz) {
            // x in [cx*16 - 2, cx*16 + 16): the ticks of chunk cx and the last two columns of chunk cx - 1 (the same for
            // z), sorted back into the set's order (a total order while no priority is wild)
            let mut v: Vec<OrderedTick> = Vec::new();
            for k in [(cx - 1, cz - 1), (cx, cz - 1), (cx - 1, cz), (cx, cz)] {
                v.extend(self.ticks.chunk_list(k).filter(|o| wanted(&o.0)));
            }
            v.sort();
            let out: Vec<crate::chunk::TickEntry> = v.into_iter().map(|o| o.0).collect();
            debug_assert_eq!(out, self.scheduled_ticks().filter(|t| wanted(t)).copied().collect::<Vec<_>>(), "chunk {cx},{cz}'s tick buckets");
            return out;
        }
        self.scheduled_ticks().filter(|t| wanted(t)).copied().collect()
    }

    /// Whether [`World::chunk_ticks`] can take chunk (cx, cz)'s ticks from the chunk buckets: no wild priority, and no
    /// wrapping arithmetic for the chunk.
    pub(super) fn tick_buckets_usable(&self, cx: i32, cz: i32) -> bool {
        !self.ticks.wild_priority() && cx.abs() < TICK_INDEX_CHUNK_LIMIT && cz.abs() < TICK_INDEX_CHUNK_LIMIT
    }

    /// The pending ticks by the chunks whose saves write them (see [`World::chunk_ticks`]), in one pass over the ordered
    /// set: a tick at x belongs to chunks x >> 4 ..= (x + 2) >> 4 (and the same for z). None when a tick is so far out
    /// that `x + 2` could wrap (then every chunk filters the whole set). Valid until the tick set changes.
    pub(super) fn tick_index(&self) -> Option<TickIndex> {
        let mut ix: TickIndex = TickIndex::default();
        for t in self.scheduled_ticks() {
            if t.x.abs() >= TICK_INDEX_BLOCK_LIMIT || t.z.abs() >= TICK_INDEX_BLOCK_LIMIT {
                return None;
            }
            for cx in (t.x >> 4)..=((t.x + 2) >> 4) {
                for cz in (t.z >> 4)..=((t.z + 2) >> 4) {
                    ix.entry((cx, cz)).or_default().push(*t);
                }
            }
        }
        Some(ix)
    }

    /// A fingerprint of the tick set, to check that it did not change while an index of it was in use.
    pub(super) fn tick_set_stamp(&self) -> (usize, u64) {
        (self.ticks.len(), self.next_tick_id)
    }

    /// The chunk and its entities as the chunk storage writes them (`{Level: {..., Entities: [...]}}`); its pending
    /// ticks from an index of the current tick set when one is given. For a chunk that may have bands (WG-D4) the pending ticks of its
    /// bands and `band_entities` (the saved entities standing in the deep / high band, `Band::index`) go into the bands' blobs instead of the
    /// vanilla-shaped lists.
    #[cfg(test)]
    pub(super) fn chunk_root_indexed(&self, cx: i32, cz: i32, entities: &[NbtCompound], index: Option<&TickIndex>) -> NbtCompound {
        self.chunk_root_banded(cx, cz, entities, Default::default(), index)
    }

    pub(super) fn chunk_root_banded(
        &self,
        cx: i32,
        cz: i32,
        entities: &[NbtCompound],
        band_entities: [Vec<NbtCompound>; 2],
        index: Option<&TickIndex>,
    ) -> NbtCompound {
        let mut ticks = self.chunk_ticks(cx, cz, index);
        let chunk = &self.chunks[&(cx, cz)];
        let mut level = if chunk.ext.is_some() {
            let live = self.live_bands(cx, cz, band_entities);
            ticks.retain(|t| (0..256).contains(&t.y));
            chunk.write_nbt_banded(self.time, self.has_sky_light, &ticks, &live)
        } else {
            chunk.write_nbt(self.time, self.has_sky_light, &ticks)
        };
        let mut list = NbtList::new();
        for e in entities {
            list.elements.push(Nbt::Compound(e.clone()));
        }
        // the kept entities of the port's unknown kinds, after the port's own, unchanged
        for e in self.foreign_entities.get(&(cx, cz)).into_iter().flatten() {
            list.elements.push(Nbt::Compound(e.clone()));
        }
        level.put("Entities", Nbt::List(list));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    /// The saved entities of a loaded chunk (`saveEntities`: section by section, in list order); the ones standing in a band of a world with
    /// bands are split off (deep, high).
    fn chunk_entities_nbt(&self, cx: i32, cz: i32) -> (Vec<NbtCompound>, [Vec<NbtCompound>; 2]) {
        let mut out = Vec::new();
        let mut banded: [Vec<NbtCompound>; 2] = Default::default();
        if let Some(s) = self.entity_sections.get(&(cx, cz)) {
            for list in s.iter() {
                for en in list {
                    // VOX threats: a siege mob is not saved (it would come back as a plain vanilla mob: a sapper as an ordinary creeper whose blast
                    // nobody records, a ramper with dirt in hand); the horde of a night that was saved and quit is lost, it does not refill
                    if self.vox.as_ref().is_some_and(|v| v.rt.threat.mobs.contains_key(&en.id)) {
                        continue;
                    }
                    if let Some(e) = self.entity_map.get(&en.id) {
                        if !e.base().removed {
                            if let Some(n) = crate::entity_nbt::write_entity_for_chunk(self, e) {
                                match self.entity_band(e) {
                                    Some(b) => banded[b.index()].push(n),
                                    None => out.push(n),
                                }
                            }
                        }
                    }
                }
            }
        }
        (out, banded)
    }

    /// The chunk (cx, cz) and its entities as a save writes them (`{Level: {..., Entities: [...]}}`), for tests that compare
    /// the saved bytes with the original's.
    pub fn saved_chunk_root(&self, cx: i32, cz: i32) -> NbtCompound {
        let (ents, banded) = self.chunk_entities_nbt(cx, cz);
        self.chunk_root_banded(cx, cz, &ents, banded, None)
    }

    /// `ServerChunkCache.save(true, listener)`: the loaded chunks that `WorldChunk.shouldSave(true)` picks (dirty, or with entities at their
    /// last save and the time moved on) and their entities to storage, then the files to disk. With the queued storage (the servers) this
    /// waits for the IO thread (`ChunkIo.waitUntilFinished`, `RegionIo.flush`).
    pub fn save_all_chunks(&mut self) -> std::io::Result<()> {
        // (VOX AI-7: no gate a villager opened stays open in the saved chunks)
        self.vox_gates_close_for_save(true);
        // (SAVE-FIX F3: a dead File IO Thread must not stop this save; what it left queued is written here)
        let salvaged = self.storage.as_mut().and_then(|s| s.salvage_failed_io());
        let later = salvaged.map(|msg| std::io::Error::other(format!("the File IO Thread failed: {msg}")));
        if !self.queue_all_chunks() {
            return later.map_or(Ok(()), Err);
        }
        let result = self.storage.as_mut().unwrap().flush();
        match (result, later) {
            (Ok(()), Some(e)) => Err(e),
            (r, _) => r,
        }
    }

    /// The 900-tick autosave: the same chunk saves as [`World::save_all_chunks`] (the NBT of each chunk picked is built and encoded here,
    /// now), but with the queued storage the IO thread writes them and the region files after this returns, as vanilla's does.
    /// (The `MinecraftServer.saveWorlds` of the 900-tick autosave and of the shutdown both call `ServerWorld.save(true, null)`: one rule.)
    ///
    /// Returns the error of the previous autosave's region-file flush (written by the IO thread after that call returned), if it failed.
    pub fn autosave_chunks(&mut self) -> Option<std::io::Error> {
        let previous = self.storage.as_mut().and_then(|s| s.take_async_flush_error());
        self.vox_gates_close_for_save(false);
        if !self.queue_all_chunks() {
            return previous;
        }
        self.storage.as_mut().unwrap().flush_async();
        previous
    }

    /// `ChunkIo.waitUntilFinished` for this world's storage: every queued chunk is in its region file.
    pub fn wait_chunk_io(&self) {
        if let Some(s) = self.storage.as_ref() {
            s.wait_for_finish();
        }
    }

    /// The loaded chunks `ServerChunkCache.save(true)` writes (`WorldChunk.shouldSave(true)`), sorted by position.
    fn chunks_to_save(&self) -> Vec<(i32, i32)> {
        let time = self.time;
        let mut keys: Vec<(i32, i32)> = self.chunks.iter().filter(|(_, c)| c.should_save(time)).map(|(k, _)| *k).collect();
        keys.sort();
        keys
    }

    /// The chunk flags an autosave leaves (`ServerChunkCache.saveChunk`: `lastSaveTime`, `lastSaveHadEntities`, `dirty = false`) for a
    /// world without storage: what the oracle tests of a server that does not write its chunks compare. Returns the chunks it picked.
    pub fn autosave_flags_only(&mut self) -> Vec<(i32, i32)> {
        let time = self.time;
        let keys = self.chunks_to_save();
        for &(cx, cz) in &keys {
            let (ents, banded) = self.chunk_entities_nbt(cx, cz);
            let wrote = !ents.is_empty() || banded.iter().any(|b| !b.is_empty());
            if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
                c.saved(time, wrote);
            }
        }
        keys
    }

    /// Hands the chunks `shouldSave(true)` picks to the storage (false: there is none): `ServerChunkCache.save`'s loop, `saveChunk` (the
    /// chunk's `lastSaveTime` is now, `lastSaveHadEntities` is whether the save wrote an entity) then `dirty = false`. Vanilla's cap of
    /// 24 chunks a call is for `save(false)`, which nothing calls.
    fn queue_all_chunks(&mut self) -> bool {
        self.touch_saved_tags();
        if self.storage.is_none() {
            return false;
        }
        let time = self.time;
        let keys = self.chunks_to_save();
        // (nothing below changes the pending ticks: one index serves every chunk)
        // (the chunk buckets serve every chunk unless a priority is wild: then one index of the set)
        let index = if self.ticks.wild_priority() { self.tick_index() } else { None };
        let stamp = self.tick_set_stamp();
        for (cx, cz) in keys {
            let (ents, banded) = self.chunk_entities_nbt(cx, cz);
            // (`writeChunkToNbt`: `lastSaveHadEntities` is true when `writeNbtIfNotMount` wrote one, in a band too)
            let wrote = !ents.is_empty() || banded.iter().any(|b| !b.is_empty());
            let root = self.chunk_root_banded(cx, cz, &ents, banded, index.as_ref());
            self.storage.as_mut().unwrap().write_owned(cx, cz, root);
            if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
                c.saved(time, wrote);
            }
        }
        debug_assert_eq!(stamp, self.tick_set_stamp(), "the pending ticks changed while saving");
        true
    }

    /// level.dat for the running world (`WorldData.writeNbt`, no player data): the new-world fields with the world's
    /// time and weather.
    pub fn level_dat(&self, level: &crate::level::NewLevel) -> Vec<u8> {
        self.level_dat_with_player(level, None)
    }

    /// [`World::level_dat`] with the single-player data (`WorldData.writeNbt(nbt, playerData)`: a `Player` compound after the
    /// game rules, when the integrated server's player manager has one).
    pub fn level_dat_with_player(&self, level: &crate::level::NewLevel, player: Option<&NbtCompound>) -> Vec<u8> {
        self.level_dat_stamped(level, player, None)
    }

    /// [`World::level_dat_with_player`] with the build stamp (WORLD-STAMP: the `(version, commit)` of the saving build as two extra
    /// tags in `Data`); None writes the vanilla file.
    pub fn level_dat_stamped(&self, level: &crate::level::NewLevel, player: Option<&NbtCompound>, stamp: Option<(&str, &str)>) -> Vec<u8> {
        let mut root = level.to_nbt();
        let mut d = root.get_compound("Data").cloned().unwrap_or_default();
        d.put("SpawnX", Nbt::Int(self.spawn_point.0));
        d.put("SpawnY", Nbt::Int(self.spawn_point.1));
        d.put("SpawnZ", Nbt::Int(self.spawn_point.2));
        d.put("Time", Nbt::Long(self.time));
        d.put("DayTime", Nbt::Long(self.day_time));
        d.put("rainTime", Nbt::Int(self.weather.rain_time));
        d.put("raining", Nbt::Byte(self.weather.raining as i8));
        d.put("thunderTime", Nbt::Int(self.weather.thunder_time));
        d.put("thundering", Nbt::Byte(self.weather.thundering as i8));
        // (the rules, a TreeMap: key order)
        let mut rules = NbtCompound::new();
        for (k, v) in self.game_rules.iter() {
            rules.put(k.as_str(), Nbt::String(JString::from(v.as_str())));
        }
        d.put("GameRules", Nbt::Compound(rules));
        if let Some(p) = player {
            d.put("Player", Nbt::Compound(p.clone()));
        }
        if let Some((version, commit)) = stamp {
            crate::level::put_build_stamp(&mut d, version, commit);
        }
        root.put("Data", Nbt::Compound(d));
        let raw = crate::nbt::write(&crate::nbt::NamedCompound { name: JString::new(), compound: root }).expect("level.dat");
        crate::compression::gzip_compress(&raw)
    }
}

#[cfg(test)]
mod tests {
    //! Entities and block entities the port cannot read are kept verbatim through load and save (D144): the port's own
    //! pig is made and saved by the port, the others come back byte-identical, after the port's entities, in order.
    use super::*;
    use crate::chunk::Chunk;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn doubles(v: &[f64]) -> Nbt {
        let mut l = NbtList::new();
        for x in v {
            l.add(Nbt::Double(*x));
        }
        Nbt::List(l)
    }

    fn floats(v: &[f32]) -> Nbt {
        let mut l = NbtList::new();
        for x in v {
            l.add(Nbt::Float(*x));
        }
        Nbt::List(l)
    }

    /// An entity as the original writes it: the `Entity.writeNbt` fields, then the kind's own.
    fn entity(id: &str, x: f64, y: f64, z: f64) -> NbtCompound {
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from(id)));
        n.put("Pos", doubles(&[x, y, z]));
        n.put("Motion", doubles(&[0.0, 0.0, 0.0]));
        n.put("Rotation", floats(&[90.0, 0.0]));
        n.put("FallDistance", Nbt::Float(0.0));
        n.put("Fire", Nbt::Short(-1));
        n.put("Air", Nbt::Short(300));
        n.put("OnGround", Nbt::Byte(1));
        n.put("Dimension", Nbt::Int(0));
        n.put("Invulnerable", Nbt::Byte(0));
        n.put("PortalCooldown", Nbt::Int(0));
        n.put("UUIDMost", Nbt::Long(7));
        n.put("UUIDLeast", Nbt::Long(9));
        n
    }

    fn leash_knot(x: i32, y: i32, z: i32) -> NbtCompound {
        let mut n = entity("LeashKnot", x as f64, y as f64, z as f64);
        n.put("TileX", Nbt::Int(x));
        n.put("TileY", Nbt::Int(y));
        n.put("TileZ", Nbt::Int(z));
        n
    }

    /// A block entity of an id the port does not read (no 1.6.4 id: `TileEntity` registers 19 others).
    fn unknown_tile(x: i32, y: i32, z: i32) -> NbtCompound {
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from("ExampleMod:Thing")));
        n.put("x", Nbt::Int(x));
        n.put("y", Nbt::Int(y));
        n.put("z", Nbt::Int(z));
        n.put("Charge", Nbt::Int(12));
        n
    }

    /// A chunk root as the original saves it: the chunk's own fields (no entities), then the given lists.
    fn chunk_root(cx: i32, cz: i32, entities: Vec<NbtCompound>, tiles: Vec<NbtCompound>) -> NbtCompound {
        let mut level = Chunk::empty(cx, cz).write_nbt(0, true, &[]);
        let mut el = NbtList::new();
        for e in entities {
            el.add(Nbt::Compound(e));
        }
        level.put("Entities", Nbt::List(el));
        let mut tl = NbtList::new();
        for t in tiles {
            tl.add(Nbt::Compound(t));
        }
        level.put("TileEntities", Nbt::List(tl));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn bytes(n: &NbtCompound) -> Vec<u8> {
        crate::nbt::write_ref(&JString::new(), n).expect("compound encodes")
    }

    fn list_of(root: &NbtCompound, key: &str) -> Vec<NbtCompound> {
        let level = root.get_compound("Level").expect("a Level");
        level
            .get_list(key)
            .map(|l| l.elements.iter().filter_map(|e| if let Nbt::Compound(c) = e { Some(c.clone()) } else { None }).collect())
            .unwrap_or_default()
    }

    fn id_of(n: &NbtCompound) -> String {
        match n.get("id") {
            Some(Nbt::String(s)) => s.to_string(),
            _ => panic!("no id"),
        }
    }

    fn assert_same(got: &[NbtCompound], want: &[NbtCompound]) {
        assert_eq!(got.len(), want.len(), "count");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(bytes(g), bytes(w), "{} changed", id_of(w));
        }
    }

    /// Chunk (cx, 0) with blocks' positions inside it: a pig (the port's) and four entities of unported kinds, and one
    /// unported block entity. Returns the root, the four unported entities and the block entity.
    fn sample(cx: i32) -> (NbtCompound, Vec<NbtCompound>, NbtCompound) {
        let (ox, bx) = ((cx * 16) as f64, cx * 16);
        let pig = entity("Pig", ox + 1.5, 64.0, 1.5);
        // (a villager is the port's own now)
        let boat = entity("ExampleMod:Ghost", ox + 3.5, 64.0, 3.5);
        let bottle = entity("ExampleMod:Ghost", ox + 2.0, 65.0, 2.0);
        let minecart = entity("ExampleMod:Ghost", ox + 4.5, 64.0, 4.5);
        let foreign = vec![boat, bottle, leash_knot(bx + 6, 64, 6), minecart];
        let tile = unknown_tile(bx + 5, 64, 7);
        let mut entities = vec![pig];
        entities.extend(foreign.iter().cloned());
        (chunk_root(cx, 0, entities, vec![tile.clone()]), foreign, tile)
    }

    #[test]
    fn unported_entities_and_block_entities_come_back_byte_identical() {
        let dir = scratch("save");
        let (root, foreign, tile) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        assert!(w.has_chunk(0, 0));
        assert_eq!(w.foreign_entities[&(0, 0)].len(), 4, "the four unported entities are kept, the pig is the port's");
        assert_eq!(w.chunks[&(0, 0)].kept_block_entities.len(), 1);
        w.save_all_chunks().unwrap();

        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        let entities = list_of(&back, "Entities");
        assert_eq!(entities.len(), 5);
        assert_eq!(id_of(&entities[0]), "Pig", "the port's entity comes first");
        assert_same(&entities[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kept_block_entity_leaves_with_its_block() {
        let dir = scratch("block");
        let (root, foreign, _) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        // a chest is placed on the kept block entity's position, then removed: BlockWithBlockEntity.onRemoved
        // removes the block entity there, kept or not
        assert!(w.set_block_with_metadata(5, 64, 7, 54, 0, 3));
        assert!(w.set_block_with_metadata(5, 64, 7, 0, 0, 3));
        assert!(w.chunks[&(0, 0)].kept_block_entities.is_empty());
        w.save_all_chunks().unwrap();

        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        assert!(list_of(&back, "TileEntities").is_empty());
        assert_same(&list_of(&back, "Entities")[1..], &foreign);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_entities_survive_an_unload_and_a_reload() {
        let dir = scratch("unload");
        // the sample's entities and block entity, in chunk (100, 0) (far from the spawn point, so it unloads)
        let (root, foreign, tile) = sample(100);
        let mut storage = RegionStorage::new(&dir);
        storage.write(100, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(100, 0);
        w.queue_chunk_unload(100, 0);
        w.chunk_cache_tick();
        assert!(!w.has_chunk(100, 0), "the chunk unloaded");
        w.load_chunk(100, 0);
        assert_eq!(w.foreign_entities[&(100, 0)].len(), 4, "not doubled by the reload");
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(100, 0).expect("the chunk is saved");
        assert_same(&list_of(&back, "Entities")[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_entities_survive_an_in_memory_unload() {
        // without a world directory the unloaded chunk waits in memory (saved_entities / saved_chunks)
        let dir = scratch("memory");
        let (root, foreign, tile) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        w.storage = None;
        w.spawn_point = (1000, 64, 1000);
        w.queue_chunk_unload(0, 0);
        w.chunk_cache_tick();
        assert!(!w.has_chunk(0, 0));
        w.load_chunk(0, 0);
        assert_eq!(w.foreign_entities[&(0, 0)].len(), 4);
        assert_eq!(w.chunks[&(0, 0)].kept_block_entities.len(), 1);
        // back on disk: the same as the stored chunk
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        let entities = list_of(&back, "Entities");
        assert_eq!(id_of(&entities[0]), "Pig");
        assert_same(&entities[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_player_in_a_chunk_is_not_written_into_it() {
        // EntityPlayerMP sits in its chunk's entity list but has no registry key: writeToNBTOptional is false, so the chunk
        // is saved without it (the player's own file, players/<name>.dat, holds it). Saving with a player online must not panic.
        let dir = scratch("player");
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &chunk_root(0, 0, Vec::new(), Vec::new()));
        storage.flush().unwrap();
        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        let p = w.new_server_player("Steve", (8, 64, 8), 0, 0);
        assert!(w.add_entity_id(crate::entity::Entity::Player(Box::new(p))).is_some(), "the player is added");
        assert!(w.chunk_entities_nbt(0, 0).0.is_empty(), "the player is not an entity record");
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        assert!(list_of(&back, "Entities").is_empty(), "the chunk holds no player");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tick_index_picks_what_write_nbt_picks() {
        // ticks around chunk borders (both signs, the -2 / +16 margins) and far out (the wrapping fallbacks): every
        // chunk's save from the index (and from the per-chunk filter) equals the save from the whole ordered set
        let mut w = World::new(true);
        let chunks: Vec<(i32, i32)> =
            (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))).chain([((1 << 26) + 5, 0), (-(1 << 27), 3), (0, i32::MAX >> 4)]).collect();
        for &(cx, cz) in &chunks {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
        let rnd = mc_jvm::JavaRandom::new(42);
        let add = |w: &mut World, x: i32, z: i32| {
            let t = crate::chunk::TickEntry {
                block: 8 + rnd.next_int_bounded(4),
                x,
                y: rnd.next_int_bounded(256),
                z,
                time: rnd.next_int_bounded(50) as i64,
                priority: rnd.next_int_bounded(3) - 1,
            };
            w.restore_scheduled_tick(t);
        };
        for _ in 0..3000 {
            add(&mut w, rnd.next_int_bounded(120) - 60, rnd.next_int_bounded(120) - 60);
        }
        for x in [-50, -49, -48, -47, -34, -33, -32, -31, -18, -17, -16, -15, -2, -1, 0, 1, 14, 15, 16, 17, 18, 30, 31, 32, 33, 34, 46, 47, 48, 49, 50] {
            add(&mut w, x, x);
            add(&mut w, x, -x);
            add(&mut w, x, 7);
        }
        let all: Vec<crate::chunk::TickEntry> = w.scheduled_ticks().copied().collect();
        let check = |w: &World, index: Option<&TickIndex>| {
            for &(cx, cz) in &chunks {
                let want = bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &all));
                let ticks = w.chunk_ticks(cx, cz, index);
                assert_eq!(bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &ticks)), want, "chunk {cx},{cz}");
                assert_eq!(bytes(&w.chunk_root_indexed(cx, cz, &[], index)), bytes(&w.chunk_root_indexed(cx, cz, &[], None)), "chunk {cx},{cz}");
            }
        };
        let index = w.tick_index().expect("no tick is far out");
        assert!(index.values().map(|v| v.len()).sum::<usize>() > all.len(), "border ticks belong to several chunks");
        check(&w, Some(&index));
        check(&w, None);
        // ticks far out: no index; the far chunks' wrapping selection still matches
        add(&mut w, i32::MAX - 1, 5);
        add(&mut w, i32::MIN + 3, 20);
        add(&mut w, 7, i32::MAX - 3);
        assert!(w.tick_index().is_none());
        let check_all = |w: &World| {
            let all: Vec<crate::chunk::TickEntry> = w.scheduled_ticks().copied().collect();
            for &(cx, cz) in &chunks {
                let want = bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &all));
                assert_eq!(bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &w.chunk_ticks(cx, cz, None))), want, "chunk {cx},{cz}");
            }
        };
        check_all(&w);
        // the chunk buckets follow the ticks leaving the set (doScheduledTicks takes the first ones)
        for _ in 0..1500 {
            w.ticks.pop_first();
        }
        assert!(w.tick_buckets_usable(0, 0));
        check_all(&w);
        // a wild priority (`priority - other.priority` can wrap): the buckets are not used, the set is filtered
        let t = crate::chunk::TickEntry { block: 8, x: 3, y: 4, z: 5, time: 10, priority: i32::MAX };
        w.restore_scheduled_tick(t);
        w.restore_scheduled_tick(crate::chunk::TickEntry { priority: i32::MIN, ..t });
        assert!(!w.tick_buckets_usable(0, 0));
        check_all(&w);
    }
}

#[cfg(test)]
mod region_safety {
    //! Region files on disk: unreadable and damaged files are never treated as empty ones that a save then overwrites,
    //! a write goes through a temporary file, and at most `MAX_OPEN_REGIONS` files are held (`RegionIo`).
    use super::*;
    use crate::chunk::Chunk;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-regions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn root(cx: i32, cz: i32) -> NbtCompound {
        let level = Chunk::empty(cx, cz).write_nbt(0, true, &[]);
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn xpos(root: &NbtCompound) -> i32 {
        match root.get_compound("Level").and_then(|l| l.get("xPos")) {
            Some(Nbt::Int(v)) => *v,
            other => panic!("xPos: {other:?}"),
        }
    }

    #[test]
    fn a_missing_region_file_is_an_empty_region() {
        let dir = scratch("missing");
        let mut s = RegionStorage::new(&dir);
        assert!(s.read(3, 4).is_none());
        assert!(!s.has_chunk(3, 4));
        // nothing was written by looking
        assert!(!dir.join("region").exists());
    }

    #[test]
    #[should_panic(expected = "cannot read the region file")]
    fn an_unreadable_region_file_stops_instead_of_becoming_an_empty_region() {
        let dir = scratch("unreadable");
        // a directory where the file should be: reading it fails with something other than "not found"
        std::fs::create_dir_all(dir.join("region").join("r.0.0.mca")).unwrap();
        let mut s = RegionStorage::new(&dir);
        let _ = s.read(0, 0);
    }

    #[test]
    fn a_flush_goes_through_a_temporary_file_and_keeps_the_old_file_when_it_fails() {
        let dir = scratch("atomic");
        let mut s = RegionStorage::new(&dir);
        s.write(1, 2, &root(1, 2));
        s.flush().unwrap();
        let file = dir.join("region").join("r.0.0.mca");
        let first = std::fs::read(&file).unwrap();
        assert_eq!(first, s.region_bytes((0, 0)).unwrap(), "the file is the region's bytes");
        assert!(!dir.join("region").join("r.0.0.mca.tmp").exists(), "no temporary file is left");
        // the temporary name is taken by a directory: the write fails, the real file is not touched, the region stays changed
        std::fs::create_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.write(5, 6, &root(5, 6));
        assert!(s.flush().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), first);
        std::fs::remove_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.flush().unwrap();
        let second = std::fs::read(&file).unwrap();
        assert_ne!(second, first);
        // a new storage reads both chunks back
        let mut again = RegionStorage::new(&dir);
        assert_eq!(xpos(&again.read(1, 2).unwrap()), 1);
        assert_eq!(xpos(&again.read(5, 6).unwrap()), 5);
    }

    #[test]
    fn a_damaged_region_file_is_kept_aside_and_the_region_starts_anew() {
        let dir = scratch("damaged");
        std::fs::create_dir_all(dir.join("region")).unwrap();
        // a sector table whose first entry points at sector -1: `ArrayIndexOutOfBoundsException` in `new RegionFile`
        let mut bytes = vec![0u8; 8192];
        bytes[..4].copy_from_slice(&0xFFFF_FF01u32.to_be_bytes());
        let file = dir.join("region").join("r.0.0.mca");
        let kept = dir.join("region").join("r.0.0.mca.corrupt");
        std::fs::write(&file, &bytes).unwrap();
        let mut s = RegionStorage::new(&dir);
        assert!(s.read(0, 0).is_none());
        assert!(!s.has_chunk(0, 0));
        // (SAVE-LOAD-FIX S2) the damaged bytes are kept whole as .corrupt; a chunk saved in that region is now written and read back
        assert_eq!(std::fs::read(&kept).unwrap(), bytes);
        s.write(1, 1, &root(1, 1));
        s.flush().unwrap();
        assert_eq!(xpos(&s.read(1, 1).unwrap()), 1, "the new region holds what is built there");
        let mut again = RegionStorage::new(&dir);
        assert_eq!(xpos(&again.read(1, 1).unwrap()), 1, "and it is on disk");
        assert_eq!(std::fs::read(&kept).unwrap(), bytes, "the damaged copy is untouched");
        // a second damaged file of the same region does not replace the first copy
        std::fs::write(&file, &bytes).unwrap();
        let mut third = RegionStorage::new(&dir);
        assert!(third.read(0, 0).is_none());
        assert!(dir.join("region").join("r.0.0.mca.corrupt.1").exists());
        assert_eq!(std::fs::read(&kept).unwrap(), bytes);
        // the other regions work
        s.write(40, 0, &root(40, 0));
        s.flush().unwrap();
        assert_eq!(xpos(&s.read(40, 0).unwrap()), 40);
    }

    #[test]
    fn at_most_256_regions_are_held_and_nothing_changed_is_lost() {
        let dir = scratch("evict");
        let mut s = RegionStorage::new(&dir);
        // 300 regions, written but not flushed: the 257th open file closes them all (writing the changed ones)
        for i in 0..300 {
            s.write(i * 32, 0, &root(i * 32, 0));
            assert!(s.held_regions() <= MAX_OPEN_REGIONS, "{} regions held", s.held_regions());
        }
        for i in 0..300 {
            let r = s.read(i * 32, 0).unwrap_or_else(|| panic!("region {i} lost its chunk"));
            assert_eq!(xpos(&r), i * 32);
            assert!(s.held_regions() <= MAX_OPEN_REGIONS);
        }
        s.flush().unwrap();
        let files = std::fs::read_dir(dir.join("region")).unwrap().count();
        assert_eq!(files, 300, "one file per region, no temporary files");
        let mut again = RegionStorage::new(&dir);
        for i in 0..300 {
            assert_eq!(xpos(&again.read(i * 32, 0).unwrap()), i * 32);
        }
    }

    /// SAVE-FIX F2: bytes that do not decode are copied to `region/corrupt/` before the chunk is generated again.
    #[test]
    fn an_undecodable_chunk_is_backed_up_once_before_it_is_replaced() {
        let dir = scratch("undecodable");
        let mut s = RegionStorage::new(&dir);
        s.write(3, 4, &root(3, 4));
        s.write(5, 6, &root(5, 6));
        s.flush().unwrap();
        let file = dir.join("region").join("r.0.0.mca");
        let mut bytes = std::fs::read(&file).unwrap();
        let entry = i32::from_be_bytes(bytes[4 * (3 + 4 * 32)..4 * (3 + 4 * 32) + 4].try_into().unwrap());
        let at = ((entry >> 8) as usize) * 4096;
        let len = i32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        for b in &mut bytes[at + 5..at + 4 + len] {
            *b = 0xAB;
        }
        std::fs::write(&file, &bytes).unwrap();
        let mut again = RegionStorage::new(&dir);
        assert!(again.read(3, 4).is_none(), "vanilla: generated again");
        assert!(again.read(3, 4).is_none());
        assert_eq!(xpos(&again.read(5, 6).unwrap()), 5, "the neighbour is fine");
        let kept: Vec<_> = std::fs::read_dir(dir.join("region").join("corrupt")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(kept.len(), 1, "one copy for the chunk: {kept:?}");
        let raw = std::fs::read(&kept[0]).unwrap();
        assert!(raw.len() >= len + 4 && raw[5..len + 4].iter().all(|&b| b == 0xAB), "the copy holds the damaged sectors");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SAVE-FIX F3: a chunk whose NBT cannot be encoded is skipped, the rest of the save goes on.
    #[test]
    fn a_chunk_that_does_not_encode_is_skipped_and_the_rest_is_saved() {
        let dir = scratch("noencode");
        let mut s = RegionStorage::new(&dir);
        let mut bad = root(0, 0);
        bad.put("Huge", Nbt::String(JString::from("x".repeat(70_000).as_str())));
        s.write(0, 0, &bad);
        s.write(1, 0, &root(1, 0));
        s.flush().unwrap();
        let mut again = RegionStorage::new(&dir);
        assert!(again.read(0, 0).is_none());
        assert_eq!(xpos(&again.read(1, 0).unwrap()), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SAVE-FIX F8: a clean region idle for the limit leaves memory, a changed one stays.
    #[test]
    fn a_clean_idle_region_is_dropped_and_a_changed_one_kept() {
        let dir = scratch("idle");
        let mut s = RegionStorage::new(&dir);
        s.write(0, 0, &root(0, 0));
        s.write(32, 0, &root(32, 0));
        s.write(64, 0, &root(64, 0));
        s.flush().unwrap();
        s.write(64, 0, &root(64, 0));
        assert_eq!(s.held_regions(), 3);
        {
            let mut core = lock(&s.shared.core);
            core.idle_limit = std::time::Duration::ZERO;
            core.evict_idle();
        }
        {
            let core = lock(&s.shared.core);
            assert_eq!(core.regions.len(), 1, "only the changed region stays; dirty {:?}, last_used {:?}", core.dirty, core.last_used.keys().collect::<Vec<_>>());
        }
        assert_eq!(xpos(&s.read(0, 0).unwrap()), 0, "a dropped region is read from disk again");
        assert_eq!(xpos(&s.read(64, 0).unwrap()), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SERVER-LONGRUN P2: clean regions beyond 32 open are closed, least recently used first, and read back from disk identical.
    #[test]
    fn clean_regions_past_the_budget_are_closed_and_read_back_identical() {
        let dir = scratch("budget");
        let mut s = RegionStorage::new(&dir);
        for i in 0..40 {
            s.write(i * 32, 0, &root(i * 32, 0));
        }
        s.flush().unwrap();
        for round in 0..2 {
            for i in 0..40 {
                assert_eq!(xpos(&s.read(i * 32, 0).unwrap_or_else(|| panic!("round {round}: region {i} lost its chunk"))), i * 32);
                assert!(s.held_regions() <= MAX_CLEAN_OPEN, "{} regions held", s.held_regions());
            }
        }
    }

    #[test]
    fn a_dirty_region_is_never_dropped_before_its_flush() {
        let dir = scratch("dirtykept");
        let mut s = RegionStorage::new(&dir);
        for i in 0..40 {
            s.write(i * 32, 0, &root(i * 32, 0));
        }
        assert_eq!(s.held_regions(), 40, "nothing changed was closed");
        for i in 0..40 {
            assert_eq!(xpos(&s.read(i * 32, 0).unwrap()), i * 32);
        }
        assert_eq!(s.held_regions(), 40);
        s.flush().unwrap();
        assert!(s.read(41 * 32, 0).is_none());
        assert!(s.held_regions() <= MAX_CLEAN_OPEN, "after the flush the clean ones go: {}", s.held_regions());
        for i in 0..40 {
            assert_eq!(xpos(&s.read(i * 32, 0).unwrap()), i * 32);
        }
    }

    #[test]
    fn closing_and_reopening_a_region_gives_the_same_bytes() {
        // the same writes with and without a close in between: identical files
        let write_all = |dir: &PathBuf, close_between: bool| {
            let mut s = RegionStorage::new(dir);
            for (i, (cx, cz)) in [(0, 0), (1, 0), (0, 1), (31, 31), (1, 0), (2, 2)].into_iter().enumerate() {
                s.write(cx, cz, &root(cx, cz));
                if close_between && i % 2 == 1 {
                    s.close_all_regions();
                }
            }
            s.flush().unwrap();
            std::fs::read(dir.join("region").join("r.0.0.mca")).unwrap()
        };
        let (a, b) = (scratch("same-a"), scratch("same-b"));
        let (ra, rb) = (write_all(&a, false), write_all(&b, true));
        // (the save times come from the clock: compare the sector table and the sectors, not the times)
        assert_eq!(ra.len(), rb.len());
        assert_eq!(ra[..4096], rb[..4096]);
        assert_eq!(ra[8192..], rb[8192..]);
    }
}

#[cfg(test)]
mod queued_io {
    //! The queued mode (`AnvilChunkStorage`'s save queue and the File IO Thread): a chunk saved and read again before it is
    //! written comes back from the queue, the files written are the inline ones, the failures of the thread reach the tick thread.
    use super::*;
    use crate::chunk::Chunk;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-qio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn root(cx: i32, cz: i32, time: i64) -> NbtCompound {
        let level = Chunk::empty(cx, cz).write_nbt(time, true, &[]);
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn last_update(root: &NbtCompound) -> i64 {
        match root.get_compound("Level").and_then(|l| l.get("LastUpdate")) {
            Some(Nbt::Long(v)) => *v,
            other => panic!("LastUpdate: {other:?}"),
        }
    }

    fn pause(s: &RegionStorage, on: bool) {
        lock(&s.shared.queue).paused = on;
        s.shared.wake.notify_all();
    }

    fn queued() -> RegionStorage {
        let mut s = RegionStorage::new(scratch("unused"));
        s.set_async_io(true);
        s
    }

    #[test]
    fn a_chunk_saved_and_read_again_before_it_is_written_comes_back_from_the_queue() {
        let dir = scratch("pending");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        // one write goes through so the thread exists; then it is parked
        s.write(9, 9, &root(9, 9, 1));
        s.wait_for_finish();
        pause(&s, true);
        s.write(1, 2, &root(1, 2, 100));
        assert_eq!(s.queued_chunks(), 1);
        assert!(s.has_chunk(1, 2), "a queued chunk exists");
        assert_eq!(last_update(&s.read(1, 2).expect("the queued data")), 100);
        // saved again while it waits: the newer data, the same place in the queue
        s.write(3, 3, &root(3, 3, 5));
        s.write(1, 2, &root(1, 2, 200));
        assert_eq!(s.queued_chunks(), 2);
        assert_eq!(last_update(&s.read(1, 2).unwrap()), 200);
        assert_eq!(lock(&s.shared.queue).order.iter().copied().collect::<Vec<_>>(), vec![(1, 2), (3, 3)]);
        // nothing of it is in the region file yet
        assert!(lock(&s.shared.core).region(1, 2).is_some_and(|r| !r.has_chunk(1, 2).unwrap()));
        pause(&s, false);
        s.flush().unwrap();
        assert_eq!(s.queued_chunks(), 0);
        assert_eq!(last_update(&s.read(1, 2).unwrap()), 200);
        // and it is on disk
        let mut again = RegionStorage::new(&dir);
        assert_eq!(last_update(&again.read(1, 2).unwrap()), 200);
        assert_eq!(last_update(&again.read(3, 3).unwrap()), 5);
        assert_eq!(last_update(&again.read(9, 9).unwrap()), 1);
    }

    #[test]
    fn the_queued_files_are_the_inline_ones() {
        // (a chunk queued twice before the thread took it is written once - vanilla's `queuedChunks` - so a chunk written
        // again comes after a flush)
        let first = [(0, 0, 1), (1, 0, 2), (0, 1, 3), (31, 31, 4), (2, 2, 6), (40, 3, 7), (70, 70, 9)];
        let second = [(1, 0, 5), (0, 0, 8), (31, 31, 9), (3, 3, 3)];
        let run = |name: &str, queued: bool| {
            let dir = scratch(name);
            let mut s = RegionStorage::new(&dir);
            s.set_async_io(queued);
            for writes in [&first[..], &second[..]] {
                for &(cx, cz, t) in writes {
                    s.write(cx, cz, &root(cx, cz, t));
                }
                s.flush().unwrap();
            }
            drop(s);
            let mut files = Vec::new();
            for (rx, rz) in [(0, 0), (1, 0), (2, 2)] {
                files.push(std::fs::read(dir.join("region").join(format!("r.{rx}.{rz}.mca"))).unwrap());
            }
            files
        };
        let (a, b) = (run("inline", false), run("queued", true));
        for (fa, fb) in a.iter().zip(&b) {
            // (the save times come from the clock: the sector table and the sectors are compared)
            assert_eq!(fa.len(), fb.len());
            assert!(fa[..4096] == fb[..4096], "the sector tables differ");
            assert!(fa[8192..] == fb[8192..], "the sectors differ");
        }
    }

    #[test]
    fn a_flush_error_of_the_thread_reaches_the_caller_and_the_region_stays_changed() {
        let dir = scratch("flusherr");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        s.write(1, 2, &root(1, 2, 1));
        s.flush().unwrap();
        let file = dir.join("region").join("r.0.0.mca");
        let first = std::fs::read(&file).unwrap();
        std::fs::create_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.write(5, 6, &root(5, 6, 2));
        assert!(s.flush().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), first);
        std::fs::remove_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.flush().unwrap();
        assert_ne!(std::fs::read(&file).unwrap(), first);
    }

    /// SERVER-LONGRUN P2: the IO thread's own flush error is kept for the world to return (and log), once.
    #[test]
    fn an_async_flush_error_is_handed_back_once() {
        let dir = scratch("asyncerr");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        s.write(1, 2, &root(1, 2, 1));
        s.flush().unwrap();
        std::fs::create_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.write(5, 6, &root(5, 6, 2));
        s.flush_async();
        s.wait_for_finish();
        assert!(s.take_async_flush_error().is_some());
        assert!(s.take_async_flush_error().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[should_panic(expected = "File IO Thread failed")]
    fn an_unreadable_region_file_stops_the_tick_thread_through_the_io_thread() {
        let dir = scratch("unreadable");
        std::fs::create_dir_all(dir.join("region").join("r.0.0.mca")).unwrap();
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        s.write(0, 0, &root(0, 0, 1));
        s.wait_for_finish();
    }

    /// SAVE-FIX F3: the thread died on region (0,0); the chunk queued behind it and the dirty region (1,0) are still written, and the
    /// flush says what happened.
    #[test]
    fn after_the_io_thread_died_a_flush_still_writes_the_other_regions() {
        let dir = scratch("salvage");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        s.write(32, 0, &root(32, 0, 1));
        s.flush().unwrap();
        std::fs::create_dir_all(dir.join("region").join("r.0.0.mca")).unwrap();
        pause(&s, true);
        s.write(0, 0, &root(0, 0, 2));
        s.write(33, 0, &root(33, 0, 2));
        s.write(70, 0, &root(70, 0, 2));
        pause(&s, false);
        let waited = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.wait_for_finish()));
        assert!(waited.is_err(), "the thread died");
        let err = s.flush().expect_err("the flush reports the dead thread");
        assert!(err.to_string().contains("File IO Thread failed"), "{err}");
        let mut again = RegionStorage::new(&dir);
        assert_eq!(xpos(&again.read(32, 0).unwrap()), 32);
        assert_eq!(xpos(&again.read(33, 0).unwrap()), 33, "queued behind the failing chunk or before it: written either way");
        assert_eq!(xpos(&again.read(70, 0).unwrap()), 70);
        // the storage works inline afterwards
        s.write(34, 0, &root(34, 0, 3));
        s.flush().unwrap();
        assert_eq!(xpos(&RegionStorage::new(&dir).read(34, 0).unwrap()), 34);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn xpos(root: &NbtCompound) -> i32 {
        match root.get_compound("Level").and_then(|l| l.get("xPos")) {
            Some(Nbt::Int(v)) => *v,
            other => panic!("xPos: {other:?}"),
        }
    }

    #[test]
    fn at_most_256_regions_are_held_with_the_thread_writing() {
        let dir = scratch("evict");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        for i in 0..300 {
            s.write(i * 32, 0, &root(i * 32, 0, i as i64));
            assert!(s.held_regions() <= MAX_OPEN_REGIONS);
        }
        for i in 0..300 {
            let r = s.read(i * 32, 0).unwrap_or_else(|| panic!("region {i} lost its chunk"));
            assert_eq!(last_update(&r), i as i64);
            assert!(s.held_regions() <= MAX_OPEN_REGIONS);
        }
        s.flush().unwrap();
        assert_eq!(std::fs::read_dir(dir.join("region")).unwrap().count(), 300, "one file per region, no temporary files");
        let mut again = RegionStorage::new(&dir);
        for i in 0..300 {
            assert_eq!(last_update(&again.read(i * 32, 0).unwrap()), i as i64);
        }
    }

    #[test]
    fn an_async_flush_writes_the_files_after_the_queue_without_the_caller_waiting() {
        let dir = scratch("autosave");
        let mut s = RegionStorage::new(&dir);
        s.set_async_io(true);
        pause(&s, true);
        s.write(1, 2, &root(1, 2, 7));
        s.flush_async();
        // parked thread: the caller was not held up, and nothing is on disk
        assert!(!dir.join("region").exists());
        pause(&s, false);
        s.wait_for_finish();
        assert!(dir.join("region").join("r.0.0.mca").exists());
        let mut again = RegionStorage::new(&dir);
        assert_eq!(last_update(&again.read(1, 2).unwrap()), 7);
    }

    #[test]
    fn dropping_a_storage_with_a_parked_thread_ends_the_thread() {
        let mut s = queued();
        pause(&s, true);
        s.write(1, 2, &root(1, 2, 7));
        drop(s);
    }
}

#[cfg(test)]
mod chunk_tick_tests {
    //! `World::chunk_ticks` takes a chunk's pending ticks from the per-chunk buckets: the same subsequence of the ordered set the
    //! plain filter would pick (D239: the bucket path was only cross-checked by a debug assertion).
    use super::*;
    use crate::chunk::{Chunk, StoredTick, TickEntry};

    fn world_with_ticks() -> World {
        let mut w = World::new(false);
        let mut n = 0;
        // positions around the borders of chunks (0, 0), (1, 0), (0, 1), (1, 1), (-1, -1): the ticks at x or z in the last two
        // columns of a chunk belong to the save of the neighbour at its low side too
        for &x in &[-3, -2, -1, 0, 1, 13, 14, 15, 16, 17, 18, 30, 31, 32] {
            for &z in &[-2, 0, 14, 15, 16, 17, 31, 32] {
                n += 1;
                let t = StoredTick { block: 1 + (n % 5), x, y: 64 + (n % 3), z, delay: 1 + (n % 7), priority: n % 4 - 2 };
                w.load_scheduled_tick(&t);
            }
        }
        w
    }

    /// LOD-FLY-LEAK (`drop-unloaded-ticks`): a flight of 2 000 chunks over land whose every chunk gets 50 pending ticks it never reaches. Vanilla (off) keeps
    /// every unloaded chunk's ticks in the set (they are not due for an hour); on, the set holds only the loaded chunks' and a chunk that loads again gets
    /// its ticks back from its save.
    #[test]
    fn unloaded_chunks_take_their_pending_ticks_along_when_the_extension_is_on() {
        for on in [false, true] {
            let mut w = World::new(false);
            w.drop_unloaded_ticks = on;
            w.spawn_point = (1 << 20, 64, 1 << 20);
            // (populated already: no chunk source here)
            let empty = |cx: i32, cz: i32| {
                let mut c = Chunk::empty(cx, cz);
                c.terrain_populated = true;
                c.write_nbt(0, true, &[])
            };
            let (len, width) = (400i32, 5i32);
            for step in 0..len {
                for cz in 0..width {
                    w.saved_chunks.insert((step, cz), empty(step, cz));
                    w.load_chunk(step, cz);
                    for i in 0..50 {
                        w.add_scheduled_tick(TickEntry { block: 8, x: step * 16 + i % 16, y: 40 + i / 16, z: cz * 16 + i % 13, time: 72_000, priority: 0 });
                    }
                }
                // a window of 8 chunks: the column 8 behind goes
                for cz in 0..width {
                    if step >= 8 {
                        w.queue_chunk_unload(step - 8, cz);
                    }
                }
                w.chunk_cache_tick();
                if on {
                    assert!(w.ticks.len() <= (9 * width * 50) as usize, "step {step}: {} pending ticks", w.ticks.len());
                }
            }
            if on {
                assert_eq!(w.ticks.len(), (8 * width * 50) as usize, "the loaded chunks' ticks only");
                // a chunk that comes back brings its ticks from its save
                w.load_chunk(3, 2);
                assert_eq!(w.chunk_ticks(3, 2, None).iter().filter(|t| t.x >> 4 == 3 && t.z >> 4 == 2).count(), 50);
            } else {
                assert_eq!(w.ticks.len(), (len * width * 50) as usize, "vanilla: every tick stays until it is due");
            }
        }
    }

    #[test]
    fn chunk_ticks_from_the_buckets_equal_the_filter() {
        let w = world_with_ticks();
        let mut some = 0;
        for cx in -1..=2 {
            for cz in -1..=2 {
                let (x0, z0) = ((cx << 4) - 2, (cz << 4) - 2);
                let want: Vec<crate::chunk::TickEntry> =
                    w.scheduled_ticks().filter(|t| t.x >= x0 && t.x < x0 + 18 && t.z >= z0 && t.z < z0 + 18).copied().collect();
                assert!(w.tick_buckets_usable(cx, cz));
                let got = w.chunk_ticks(cx, cz, None);
                assert_eq!(got, want, "chunk ({cx}, {cz}) from the buckets");
                if !want.is_empty() {
                    some += 1;
                }
                if let Some(ix) = w.tick_index() {
                    assert_eq!(w.chunk_ticks(cx, cz, Some(&ix)), want, "chunk ({cx}, {cz}) from the index");
                }
            }
        }
        assert_eq!(some, 16);
    }
}

#[cfg(test)]
mod oversize_tests {
    //! SAVE-AUDIT 3 / 4: a chunk that compresses to a megabyte or more is stored in a side file instead of being dropped; a region file
    //! is not written once a newer process owns the world.
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrs-oversize-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A chunk compound whose zlib stream is about `bytes` long (incompressible filler).
    fn chunk(bytes: usize, seed: u32) -> NbtCompound {
        let mut x = seed.wrapping_mul(2654435761).wrapping_add(1);
        let filler: Vec<u8> = (0..bytes)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 8) as u8
            })
            .collect();
        let mut level = NbtCompound::new();
        level.put("Filler", Nbt::ByteArray(filler));
        level.put("xPos", Nbt::Int(3));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn filler_len(c: &NbtCompound) -> usize {
        match c.get("Level") {
            Some(Nbt::Compound(l)) => match l.get("Filler") {
                Some(Nbt::ByteArray(b)) => b.len(),
                _ => 0,
            },
            _ => 0,
        }
    }

    fn sync_storage(dir: &std::path::Path) -> RegionStorage {
        let mut s = RegionStorage::new_server(dir);
        s.set_async_io(false);
        s
    }

    #[test]
    fn a_chunk_over_a_megabyte_is_stored_in_a_side_file_and_read_back_after_a_reopen() {
        let dir = scratch("side");
        let side = dir.join("region").join("c.3.5.mcc");
        let mut s = sync_storage(&dir);
        s.write(1, 1, &chunk(2000, 1));
        s.write(3, 5, &chunk(1_300_000, 2));
        s.flush().unwrap();
        assert!(side.exists(), "the oversize chunk's bytes are in the side file");
        assert_eq!(filler_len(&s.read(3, 5).unwrap()), 1_300_000);
        assert_eq!(filler_len(&s.read(1, 1).unwrap()), 2000, "the neighbours are not disturbed");
        // a new process: the region file holds the stub, the side file the chunk
        let mut again = sync_storage(&dir);
        assert!(again.has_chunk(3, 5));
        assert_eq!(filler_len(&again.read(3, 5).unwrap()), 1_300_000);
        assert_eq!(filler_len(&again.read(1, 1).unwrap()), 2000);
        // a normal-size chunk over it replaces the stub and removes the side file
        again.write(3, 5, &chunk(500, 3));
        again.flush().unwrap();
        assert!(!side.exists());
        let mut third = sync_storage(&dir);
        assert_eq!(filler_len(&third.read(3, 5).unwrap()), 500);
        // an oversize chunk over a normal one
        third.write(1, 1, &chunk(1_100_000, 4));
        third.flush().unwrap();
        assert_eq!(filler_len(&sync_storage(&dir).read(1, 1).unwrap()), 1_100_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SAVE-FIX F1: a side file that cannot be read is an error, not an absent chunk; the file stays and the chunk comes back once it can be read.
    #[test]
    fn an_unreadable_side_file_is_never_treated_as_an_absent_chunk() {
        let dir = scratch("unreadable-side");
        let side = dir.join("region").join("c.3.5.mcc");
        let mut s = sync_storage(&dir);
        s.write(3, 5, &chunk(1_300_000, 2));
        s.flush().unwrap();
        let bytes = std::fs::read(&side).unwrap();
        std::fs::remove_file(&side).unwrap();
        std::fs::create_dir(&side).unwrap();
        let mut again = sync_storage(&dir);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| again.read(3, 5)));
        assert!(r.is_err(), "the read stops with the reason instead of returning an absent chunk");
        assert!(side.is_dir(), "the side file's place is untouched");
        std::fs::remove_dir(&side).unwrap();
        std::fs::write(&side, &bytes).unwrap();
        let mut third = sync_storage(&dir);
        assert_eq!(filler_len(&third.read(3, 5).unwrap()), 1_300_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A side file that reads but does not decode is kept aside as `.corrupt`, never deleted as a stale one.
    #[test]
    fn an_undecodable_side_file_is_kept_as_corrupt() {
        let dir = scratch("corrupt-side");
        let side = dir.join("region").join("c.3.5.mcc");
        let mut s = sync_storage(&dir);
        s.write(3, 5, &chunk(1_300_000, 2));
        s.flush().unwrap();
        std::fs::write(&side, vec![0xABu8; 5000]).unwrap();
        let mut again = sync_storage(&dir);
        assert!(again.read(3, 5).is_none());
        assert!(dir.join("region").join("c.3.5.mcc.corrupt").exists());
        assert!(!side.exists());
        again.write(3, 5, &chunk(500, 3));
        again.flush().unwrap();
        assert!(dir.join("region").join("c.3.5.mcc.corrupt").exists(), "the damaged copy stays");
        assert_eq!(filler_len(&sync_storage(&dir).read(3, 5).unwrap()), 500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_side_file_goes_only_after_the_region_file_without_its_stub_is_on_disk() {
        let dir = scratch("stale");
        let side = dir.join("region").join("c.3.5.mcc");
        let mut s = sync_storage(&dir);
        s.write(3, 5, &chunk(1_300_000, 2));
        s.flush().unwrap();
        assert!(side.exists());
        // a normal chunk over the stub, not flushed yet: the side file is still the chunk's only copy on disk
        s.write(3, 5, &chunk(500, 3));
        assert!(side.exists(), "kept until the region file is written");
        assert_eq!(filler_len(&sync_storage(&dir).read(3, 5).unwrap()), 1_300_000, "a crash here loses nothing");
        // an oversize chunk again before the flush: the side file is live and stays
        s.write(3, 5, &chunk(1_200_000, 4));
        s.flush().unwrap();
        assert!(side.exists());
        assert_eq!(filler_len(&sync_storage(&dir).read(3, 5).unwrap()), 1_200_000);
        s.write(3, 5, &chunk(500, 5));
        s.flush().unwrap();
        assert!(!side.exists(), "gone after the flush");
        assert_eq!(filler_len(&sync_storage(&dir).read(3, 5).unwrap()), 500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_world_taken_by_a_newer_process_gets_no_region_file_from_the_old_one() {
        let dir = scratch("lock");
        std::fs::create_dir_all(&dir).unwrap();
        crate::session_lock::acquire(&dir);
        let mut s = sync_storage(&dir);
        s.write(0, 0, &chunk(100, 1));
        s.flush().unwrap();
        let region = dir.join("region").join("r.0.0.mca");
        let before = std::fs::read(&region).unwrap();
        // another process opens the world later
        let mine = crate::session_lock::read_token(&dir).unwrap();
        std::fs::write(dir.join("session.lock"), (mine + 9).to_be_bytes()).unwrap();
        s.write(0, 1, &chunk(100, 2));
        assert!(s.flush().is_err(), "the write is refused, the region stays changed");
        assert_eq!(std::fs::read(&region).unwrap(), before, "the other process's file is not rewritten");
        crate::session_lock::release(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
