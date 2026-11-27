//! The on-disk store (server `lod/` and client `lodcache/`): `d<dim>/r.<x>.<z>.lod`, one append-only log a region.
//!
//! A file is `MAGIC`, then records `key u64 | len u32 | payload` (payload = [`codec::encode`]); `len == u32::MAX` is a tombstone. The last
//! record of a key wins. Opening a region scans the 12-byte record headers and the 11-byte section headers into an in-memory index
//! (no voxel is decoded); a torn tail is cut off. Garbage (replaced / removed records) is compacted away when a file is more than half
//! dead. The total size of all files is capped by a byte budget: over it, the least recently used *files* are deleted (the data is a cache
//! and can be rebuilt; the plan's "LRU budget"). The files around the player and the coarse (level 5+) files over the player go last.
//!
//! All methods take `&self`. The index and the file handles sit behind one mutex, but it is never held across the slow file work (LOD memory
//! audit M1): a region's index is scanned outside it (and checked against the file's version before it is installed), a compaction copies
//! the live records into a temp file outside it (the records appended meanwhile are copied under it, then the file is swapped), and the
//! budget only renames the victim files under it (the delete runs after). The state the tick threads read ([`LodStore::take_evicted`],
//! [`LodStore::protect_around`], [`LodStore::is_protected`], the eviction counters) sits behind a second, tiny mutex that is never held
//! across I/O, so a tick never waits on the disk. Lock order: the big one, then the small one. Encode and decode run outside the locks.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::codec;
use crate::key::{RegionId, SectionKey};
use crate::section::{Section, SectionMeta, Source};

const MAGIC: &[u8; 8] = b"MCLOD\x01\0\0";
const REC_HEADER: u64 = 12;
const TOMBSTONE: u32 = u32::MAX;
/// Region files kept open (file handle and section index in memory) at most; the least recently used one is closed past that (its
/// `FileInfo` stays: it is read again on the next access). Memory-growth audit 2026-11-11: every region ever touched used to stay loaded.
pub const MAX_OPEN_REGIONS: usize = 256;
/// Dead bytes a file may carry before compaction is considered.
const COMPACT_SLACK: u64 = 64 * 1024;
/// The first level whose sections are the coarse fallbacks of the finer ones: a level-5+ section lives in the region file of its minimum corner
/// ([`SectionKey::region`]), usually not the player's own file.
const COARSE_FIRST_LEVEL: u8 = 5;
/// Evicted ids the view has not taken are cut to the newest half past this many (nobody may read the feed: a server).
const EVICTED_VIEW_CAP: usize = 1 << 16;

#[derive(Clone, Copy)]
struct Entry {
    /// Offset of the payload.
    off: u64,
    len: u32,
    meta: SectionMeta,
}

struct Region {
    file: File,
    index: HashMap<u64, Entry>,
    /// Valid length of the file.
    len: u64,
    /// Bytes of live records (header included).
    live: u64,
    /// `Inner::open_clock` at the last access, for closing the least recently used region.
    last: u64,
}

struct FileInfo {
    len: u64,
    used: u64,
    /// Identity of this file (a deleted and re-created one gets a new epoch): work done outside the lock is dropped when it changed.
    epoch: u64,
    /// Bumped by every change of the file (append, compaction, cut): an index scanned outside the lock is only installed when it did not move.
    ver: u64,
}

struct Inner {
    root: PathBuf,
    regions: HashMap<RegionId, Region>,
    files: HashMap<RegionId, FileInfo>,
    total: u64,
    budget: u64,
    /// PT22 KEEP: bytes of the budget another cache in the folder uses (the client's mesh cache); the region files get the rest.
    reserved: u64,
    clock: u64,
    open_clock: u64,
    max_open: usize,
    epoch_clock: u64,
    /// Regions whose compaction runs now (outside the lock): one at a time each.
    compacting: HashSet<RegionId>,
    /// Region files appended to since the last [`LodStore::sync_all`].
    dirty: HashSet<RegionId>,
}

/// What the tick threads touch: never held across I/O (see the module docs).
#[derive(Default)]
struct Small {
    /// Region files deleted by the budget since the last [`LodStore::take_evicted`] (the ingest forgets that their save regions were imported).
    evicted_ids: Vec<RegionId>,
    /// The same events for the view ([`LodStore::take_evicted_view`]): the nodes in those files must be asked for again.
    evicted_view: Vec<RegionId>,
    evicted_files: u64,
    /// Compactions that swapped a file in.
    compactions: u64,
    /// Region files the budget deletes late (the ones around the player: their fine levels are what the player sees first; see [`LodStore::protect_around`]).
    protected: HashSet<RegionId>,
    /// Region files the budget deletes last: the ones that hold the coarse (level 5+) ancestors of the protected square, the fallback that is drawn
    /// while the finer nodes are not ready.
    protected_coarse: HashSet<RegionId>,
}

pub struct LodStore {
    inner: Mutex<Inner>,
    small: Mutex<Small>,
    root: PathBuf,
    /// Files made durable by [`LodStore::sync_all`] so far.
    synced: std::sync::atomic::AtomicU64,
}

/// A compaction planned under the lock: the live records as they were, in file order.
struct CompactJob {
    id: RegionId,
    epoch: u64,
    path: PathBuf,
    entries: Vec<(u64, Entry)>,
    /// The valid length of the file at the plan: what was appended after it is copied at the swap.
    len0: u64,
}

/// The result of reading a region file outside the lock.
struct Scan {
    file: File,
    index: HashMap<u64, Entry>,
    file_len: u64,
    pos: u64,
    magic_ok: bool,
}

/// Opens a region file and reads the record headers into an index (no lock needed: nothing writes an unloaded file).
fn scan_file(path: &Path) -> io::Result<Scan> {
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    let file_len = file.metadata()?.len();
    let mut index: HashMap<u64, Entry> = HashMap::new();
    let mut pos = MAGIC.len() as u64;
    let mut magic_ok = false;
    {
        let mut rd = BufReader::new(file.try_clone()?);
        rd.seek(SeekFrom::Start(0))?;
        let mut m = [0u8; 8];
        if file_len >= 8 && rd.read_exact(&mut m).is_ok() && &m == MAGIC {
            magic_ok = true;
            loop {
                let mut h = [0u8; 12];
                if rd.read_exact(&mut h).is_err() {
                    break;
                }
                let key = u64::from_le_bytes(h[0..8].try_into().unwrap());
                let len = u32::from_le_bytes(h[8..12].try_into().unwrap());
                if len == TOMBSTONE {
                    index.remove(&key);
                    pos += REC_HEADER;
                    continue;
                }
                if pos + REC_HEADER + len as u64 > file_len || (len as usize) < codec::HEADER_LEN {
                    break;
                }
                let mut hd = [0u8; codec::HEADER_LEN];
                if rd.read_exact(&mut hd).is_err() {
                    break;
                }
                let Ok(meta) = codec::decode_meta(&hd) else { break };
                if rd.seek_relative(len as i64 - codec::HEADER_LEN as i64).is_err() {
                    break;
                }
                index.insert(key, Entry { off: pos + REC_HEADER, len, meta });
                pos += REC_HEADER + len as u64;
            }
        }
    }
    Ok(Scan { file, index, file_len, pos, magic_ok })
}

/// Copies the live records of a compaction job into `tmp` (a new file) outside the lock. Reads the old file through its own handle (no shared offset
/// with the one the store appends through).
fn compact_copy(job: &CompactJob, tmp: &Path) -> io::Result<(File, HashMap<u64, Entry>, u64)> {
    let mut src = File::open(&job.path)?;
    let mut w = BufWriter::new(File::create(tmp)?);
    w.write_all(MAGIC)?;
    let mut index = HashMap::with_capacity(job.entries.len());
    let mut pos = MAGIC.len() as u64;
    let mut buf = Vec::new();
    for (k, e) in &job.entries {
        buf.resize(e.len as usize, 0);
        src.seek(SeekFrom::Start(e.off))?;
        src.read_exact(&mut buf)?;
        w.write_all(&k.to_le_bytes())?;
        w.write_all(&e.len.to_le_bytes())?;
        w.write_all(&buf)?;
        index.insert(*k, Entry { off: pos + REC_HEADER, len: e.len, meta: e.meta });
        pos += REC_HEADER + e.len as u64;
    }
    let file = w.into_inner().map_err(|e| e.into_error())?;
    // (the copy is durable before the rename makes it the file: a crash must not leave a short file in place of a long one)
    file.sync_data()?;
    Ok((file, index, pos))
}

/// Copies the records appended to `old` in `from..to` to the end of `out` (the compacted file) and applies them to `index`. `Ok(false)` when the bytes
/// are not whole records (the compaction is given up).
fn copy_tail(old: &mut File, from: u64, to: u64, out: &mut File, index: &mut HashMap<u64, Entry>, pos: &mut u64) -> io::Result<bool> {
    let mut tail = vec![0u8; (to - from) as usize];
    old.seek(SeekFrom::Start(from))?;
    old.read_exact(&mut tail)?;
    let mut p = 0usize;
    let mut base = *pos;
    while p < tail.len() {
        if p + REC_HEADER as usize > tail.len() {
            return Ok(false);
        }
        let key = u64::from_le_bytes(tail[p..p + 8].try_into().unwrap());
        let len = u32::from_le_bytes(tail[p + 8..p + 12].try_into().unwrap());
        if len == TOMBSTONE {
            index.remove(&key);
            p += REC_HEADER as usize;
            base += REC_HEADER;
            continue;
        }
        let end = p + REC_HEADER as usize + len as usize;
        if end > tail.len() || (len as usize) < codec::HEADER_LEN {
            return Ok(false);
        }
        let Ok(meta) = codec::decode_meta(&tail[p + REC_HEADER as usize..p + REC_HEADER as usize + codec::HEADER_LEN]) else { return Ok(false) };
        index.insert(key, Entry { off: base + REC_HEADER, len, meta });
        base += REC_HEADER + len as u64;
        p = end;
    }
    out.write_all(&tail)?;
    *pos = base;
    Ok(true)
}

impl Inner {
    fn path(&self, id: RegionId) -> PathBuf {
        self.root.join(id.rel_path())
    }
    fn touch(&mut self, id: RegionId) {
        self.clock += 1;
        if let Some(f) = self.files.get_mut(&id) {
            f.used = self.clock;
        }
    }
    fn next_epoch(&mut self) -> u64 {
        self.epoch_clock += 1;
        self.epoch_clock
    }

    /// Marks a loaded region as just used; false when it is not loaded.
    fn touch_loaded(&mut self, id: RegionId) -> bool {
        if self.regions.contains_key(&id) {
            self.open_clock += 1;
            let now = self.open_clock;
            if let Some(r) = self.regions.get_mut(&id) {
                r.last = now;
            }
            return true;
        }
        false
    }

    /// Installs an index scanned outside the lock (the caller checked that the file did not change meanwhile). False for a file that is not ours (deleted).
    fn install_scan(&mut self, id: RegionId, sc: Scan, small: &Mutex<Small>) -> io::Result<bool> {
        let Scan { file, index, file_len, pos, magic_ok } = sc;
        if !magic_ok {
            // not ours / empty file: a cache, start over
            drop(file);
            let _ = fs::remove_file(self.path(id));
            if let Some(f) = self.files.remove(&id) {
                self.total -= f.len;
            }
            note_lost(small, id);
            return Ok(false);
        }
        if pos < file_len {
            file.set_len(pos)?;
            note_lost(small, id);
            if let Some(f) = self.files.get_mut(&id) {
                self.total = self.total - f.len + pos;
                f.len = pos;
                f.ver += 1;
            }
        }
        let live = index.values().map(|e| e.len as u64 + REC_HEADER).sum();
        self.open_clock += 1;
        self.regions.insert(id, Region { file, index, len: pos, live, last: self.open_clock });
        self.trim_open(id);
        Ok(true)
    }

    /// Closes the least recently used regions (never `keep`) while more than `max_open` are loaded.
    fn trim_open(&mut self, keep: RegionId) {
        while self.regions.len() > self.max_open.max(1) {
            let victim = self.regions.iter().filter(|(id, _)| **id != keep).min_by_key(|(_, r)| r.last).map(|(id, _)| *id);
            match victim {
                Some(id) => {
                    self.regions.remove(&id);
                }
                None => break,
            }
        }
    }

    /// Registers and loads a file that was just created (the magic is written).
    fn register_new(&mut self, id: RegionId, file: File) {
        self.clock += 1;
        let epoch = self.next_epoch();
        let used = self.clock;
        self.files.insert(id, FileInfo { len: MAGIC.len() as u64, used, epoch, ver: 0 });
        self.dirty.insert(id);
        self.total += MAGIC.len() as u64;
        self.open_clock += 1;
        let last = self.open_clock;
        self.regions.insert(id, Region { file, index: HashMap::new(), len: MAGIC.len() as u64, live: 0, last });
        self.trim_open(id);
    }

    fn append(&mut self, id: RegionId, rec: &[u8]) -> io::Result<u64> {
        let r = self.regions.get_mut(&id).expect("region loaded");
        r.file.seek(SeekFrom::Start(r.len))?;
        r.file.write_all(rec)?;
        let at = r.len;
        r.len += rec.len() as u64;
        self.dirty.insert(id);
        if let Some(f) = self.files.get_mut(&id) {
            self.total += rec.len() as u64;
            f.len = r.len;
            f.ver += 1;
        }
        Ok(at)
    }

    /// Plans the compaction of a region that is more than half dead (the copy runs outside the lock: [`LodStore::run_compact`]).
    fn plan_compact(&mut self, id: RegionId) -> Option<CompactJob> {
        if self.compacting.contains(&id) {
            return None;
        }
        let r = self.regions.get(&id)?;
        if r.len <= r.live * 2 + COMPACT_SLACK {
            return None;
        }
        let epoch = self.files.get(&id)?.epoch;
        let mut entries: Vec<(u64, Entry)> = r.index.iter().map(|(k, e)| (*k, *e)).collect();
        entries.sort_by_key(|(_, e)| e.off);
        let len0 = r.len;
        let path = self.path(id);
        self.compacting.insert(id);
        Some(CompactJob { id, epoch, path, entries, len0 })
    }

    /// The swap of a compaction, under the lock: the records appended since the plan are copied to the new file, then it replaces the old one. A region that
    /// was closed, deleted or re-created meanwhile gives the compaction up (the garbage is compacted by a later write).
    fn finish_compact(&mut self, job: &CompactJob, tmp: &Path, copied: (File, HashMap<u64, Entry>, u64)) -> io::Result<bool> {
        let id = job.id;
        let (mut file, mut index, mut pos) = copied;
        let same = self.files.get(&id).is_some_and(|f| f.epoch == job.epoch);
        if !same || !self.regions.contains_key(&id) {
            drop(file);
            let _ = fs::remove_file(tmp);
            return Ok(false);
        }
        let cur_len = self.regions[&id].len;
        if cur_len > job.len0 {
            let r = self.regions.get_mut(&id).unwrap();
            let ok = copy_tail(&mut r.file, job.len0, cur_len, &mut file, &mut index, &mut pos);
            if !matches!(ok, Ok(true)) {
                drop(file);
                let _ = fs::remove_file(tmp);
                return ok.map(|_| false);
            }
        }
        drop(file);
        let Some(old) = self.regions.remove(&id) else { return Ok(false) };
        let Region { file: old_file, index: old_index, len: old_len, live: old_live, last } = old;
        drop(old_file);
        let path = self.path(id);
        if let Err(e) = fs::rename(tmp, &path) {
            let _ = fs::remove_file(tmp);
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(&path) {
                self.regions.insert(id, Region { file: f, index: old_index, len: old_len, live: old_live, last });
            }
            return Err(e);
        }
        if let Some(f) = self.files.get_mut(&id) {
            self.total = self.total - f.len + pos;
            f.len = pos;
            f.ver += 1;
        }
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        let live = index.values().map(|e| e.len as u64 + REC_HEADER).sum();
        self.open_clock += 1;
        self.regions.insert(id, Region { file, index, len: pos, live, last: self.open_clock });
        Ok(true)
    }

    /// Picks the least recently used files (never `keep`) until the total is within the budget, takes them out of the store and renames them out of the
    /// way; the caller deletes the returned paths after it let go of the lock (the rename is metadata only, the delete of a big file is not).
    /// The bytes the region files may take: the budget less the reserved share (never under half of it).
    fn limit(&self) -> u64 {
        self.budget.saturating_sub(self.reserved).max(self.budget / 2)
    }

    fn enforce_budget(&mut self, small: &Mutex<Small>, keep: Option<RegionId>) -> Vec<PathBuf> {
        let mut doomed = Vec::new();
        let limit = self.limit();
        if self.budget == 0 || self.total <= limit {
            return doomed;
        }
        let mut sm = small.lock().unwrap_or_else(|e| e.into_inner());
        while self.total > limit {
            // (the files around the player go late, the coarse ancestors over the player last: only when nothing else is left does the least
            // recently used of the next tier go)
            let rank = |id: RegionId| -> u8 {
                if sm.protected_coarse.contains(&id) {
                    2
                } else if sm.protected.contains(&id) {
                    1
                } else {
                    0
                }
            };
            let victim = self.files.iter().filter(|(id, _)| Some(**id) != keep).min_by_key(|(id, f)| (rank(**id), f.used)).map(|(id, _)| *id);
            let Some(id) = victim else { break };
            self.regions.remove(&id);
            let path = self.path(id);
            let n = self.next_epoch();
            let away = path.with_extension(format!("lod.{n}.tmp"));
            match fs::rename(&path, &away) {
                Ok(()) => doomed.push(away),
                Err(_) => {
                    let _ = fs::remove_file(&path);
                }
            }
            if let Some(f) = self.files.remove(&id) {
                self.total -= f.len;
            }
            sm.evicted_files += 1;
            push_evicted(&mut sm, id);
        }
        doomed
    }
}

/// Puts a region on both eviction feeds (each cut to its newest half past [`EVICTED_VIEW_CAP`]).
fn push_evicted(sm: &mut Small, id: RegionId) {
    sm.evicted_ids.push(id);
    sm.evicted_view.push(id);
    if sm.evicted_view.len() > EVICTED_VIEW_CAP {
        let cut = sm.evicted_view.len() / 2;
        sm.evicted_view.drain(..cut);
    }
    if sm.evicted_ids.len() > EVICTED_VIEW_CAP {
        let cut = sm.evicted_ids.len() / 2;
        sm.evicted_ids.drain(..cut);
    }
}

/// A region file that came back damaged (a torn tail cut off, or not ours and dropped): its sections are gone like an evicted file's, so it is reported on the
/// same feeds (the ingest forgets that its save region was imported, the view asks for the nodes again). Not counted as a budget eviction.
fn note_lost(small: &Mutex<Small>, id: RegionId) {
    push_evicted(&mut small.lock().unwrap_or_else(|e| e.into_inner()), id);
}

fn delete_all(paths: Vec<PathBuf>) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

impl LodStore {
    /// Opens (creating) the store under `root`. `budget_bytes == 0` means no limit.
    pub fn open(root: &Path, budget_bytes: u64) -> io::Result<LodStore> {
        fs::create_dir_all(root)?;
        let mut found: Vec<(RegionId, u64, std::time::SystemTime)> = Vec::new();
        for d in fs::read_dir(root)? {
            let d = d?;
            if !d.file_type()?.is_dir() {
                continue;
            }
            let dname = d.file_name().to_string_lossy().into_owned();
            if !dname.starts_with('d') {
                continue;
            }
            for f in fs::read_dir(d.path())? {
                let f = f?;
                let fname = f.file_name().to_string_lossy().into_owned();
                if let Some(id) = RegionId::parse(&dname, &fname) {
                    let md = f.metadata()?;
                    found.push((id, md.len(), md.modified().unwrap_or(std::time::UNIX_EPOCH)));
                } else if fname.ends_with(".tmp") {
                    let _ = fs::remove_file(f.path()); // a compaction cut short, or an evicted file not deleted yet
                }
            }
        }
        found.sort_by_key(|(_, _, t)| *t);
        let mut inner = Inner { root: root.to_path_buf(), regions: HashMap::new(), files: HashMap::new(), total: 0, budget: budget_bytes, reserved: 0, clock: 0, open_clock: 0, max_open: MAX_OPEN_REGIONS, epoch_clock: 0, compacting: HashSet::new(), dirty: HashSet::new() };
        for (id, len, _) in found {
            inner.clock += 1;
            inner.total += len;
            let (used, epoch) = (inner.clock, inner.next_epoch());
            inner.files.insert(id, FileInfo { len, used, epoch, ver: 0 });
        }
        let small = Mutex::new(Small::default());
        delete_all(inner.enforce_budget(&small, None));
        Ok(LodStore { inner: Mutex::new(inner), small, root: root.to_path_buf(), synced: std::sync::atomic::AtomicU64::new(0) })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn small(&self) -> MutexGuard<'_, Small> {
        self.small.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Locks the store with the region's index loaded; `None` when there is no such file. The index of a region that is not loaded is scanned with the lock
    /// let go; it is installed only when the file did not change meanwhile (else the scan is done again).
    fn load(&self, id: RegionId) -> io::Result<Option<MutexGuard<'_, Inner>>> {
        loop {
            let mut g = self.lock();
            if g.touch_loaded(id) {
                return Ok(Some(g));
            }
            let Some(fi) = g.files.get(&id) else { return Ok(None) };
            let (epoch, ver) = (fi.epoch, fi.ver);
            let path = g.path(id);
            drop(g);
            let scanned = scan_file(&path);
            let mut g = self.lock();
            if g.regions.contains_key(&id) {
                continue; // another thread loaded it meanwhile
            }
            match g.files.get(&id) {
                None => return Ok(None),
                Some(fi) if fi.epoch != epoch || fi.ver != ver => continue,
                Some(_) => {}
            }
            let sc = scanned?;
            return Ok(if g.install_scan(id, sc, &self.small)? { Some(g) } else { None });
        }
    }

    /// Like [`LodStore::load`], creating the file when there is none.
    fn load_or_create(&self, id: RegionId) -> io::Result<MutexGuard<'_, Inner>> {
        loop {
            if let Some(g) = self.load(id)? {
                return Ok(g);
            }
            let mut g = self.lock();
            if g.files.contains_key(&id) {
                continue; // created meanwhile: load it
            }
            let path = g.path(id);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
            file.write_all(MAGIC)?;
            g.register_new(id, file);
            return Ok(g);
        }
    }

    /// Runs a planned compaction: the copy without any lock, the swap under the big one. A failure is not fatal (the log stays valid; a later write retries).
    fn run_compact(&self, job: Option<CompactJob>) -> io::Result<()> {
        let Some(job) = job else { return Ok(()) };
        let tmp = job.path.with_extension("lod.tmp");
        let copied = compact_copy(&job, &tmp);
        let mut g = self.lock();
        g.compacting.remove(&job.id);
        match copied {
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
            Ok(c) => {
                if g.finish_compact(&job, &tmp, c)? {
                    self.small().compactions += 1;
                }
                Ok(())
            }
        }
    }

    /// The budget the store was given (0 = none).
    pub fn budget(&self) -> u64 {
        self.lock().budget
    }

    /// PT22 KEEP: `bytes` of the budget belong to another cache in the folder (the mesh cache); the region files are held to the rest (at least half the budget).
    pub fn reserve(&self, bytes: u64) {
        let doomed = {
            let mut g = self.lock();
            g.reserved = bytes;
            g.enforce_budget(&self.small, None)
        };
        delete_all(doomed);
    }

    pub fn set_budget(&self, bytes: u64) {
        let doomed = {
            let mut g = self.lock();
            g.budget = bytes;
            g.enforce_budget(&self.small, None)
        };
        delete_all(doomed);
    }

    /// The budget deletes the region files within `radius` regions of `(dim, rx, rz)` late (a square of `(2 * radius + 1)^2` files, `radius` 0 clears the
    /// protection): the fine levels around the player stay on disk while far files go first. The files that hold the level 5+ ancestors of those regions
    /// (the coarse fallback the view draws while finer nodes are not ready) go last of all.
    pub fn protect_around(&self, dim: i8, rx: i32, rz: i32, radius: i32) {
        let mut sm = self.small();
        sm.protected.clear();
        sm.protected_coarse.clear();
        if radius > 0 {
            for x in rx - radius..=rx + radius {
                for z in rz - radius..=rz + radius {
                    sm.protected.insert(RegionId { dim, x, z });
                    for level in COARSE_FIRST_LEVEL..=crate::MAX_LEVEL {
                        // (a level-L section is in the file of its minimum corner: the region with the low L - 4 bits cleared)
                        let s = (level - 4) as u32;
                        sm.protected_coarse.insert(RegionId { dim, x: (x >> s) << s, z: (z >> s) << s });
                    }
                }
            }
        }
    }

    /// Whether the budget deletes this region file late (see [`LodStore::protect_around`]): it is in the square around the player or holds a coarse
    /// ancestor of it.
    pub fn is_protected(&self, id: RegionId) -> bool {
        let sm = self.small();
        sm.protected.contains(&id) || sm.protected_coarse.contains(&id)
    }

    /// Regions loaded now (a file handle and the section index each).
    pub fn open_region_count(&self) -> usize {
        self.lock().regions.len()
    }

    /// Caps the loaded regions (at least 1; default [`MAX_OPEN_REGIONS`]): the least recently used ones are closed at once and again as others load.
    pub fn set_max_open_regions(&self, n: usize) {
        let mut g = self.lock();
        g.max_open = n.max(1);
        let keep = g.regions.iter().max_by_key(|(_, r)| r.last).map(|(id, _)| *id);
        if let Some(k) = keep {
            g.trim_open(k);
        }
    }

    /// Bytes on disk over all region files.
    pub fn total_bytes(&self) -> u64 {
        self.lock().total
    }
    pub fn file_count(&self) -> usize {
        self.lock().files.len()
    }

    /// The region files the budget deleted since the last call (LOD data audit M4): their sections are gone, so what was imported into them is not.
    /// Only the tiny state lock: never waits on a compaction or a scan.
    pub fn take_evicted(&self) -> Vec<RegionId> {
        std::mem::take(&mut self.small().evicted_ids)
    }

    /// The same eviction events as [`LodStore::take_evicted`] as a second feed for the view (LOD memory audit M2): the nodes whose sections lived in
    /// these region files ([`SectionKey::region`]) are gone from disk and must be asked for again. Each feed is drained on its own.
    pub fn take_evicted_view(&self) -> Vec<RegionId> {
        std::mem::take(&mut self.small().evicted_view)
    }

    /// The folder the store lives in.
    pub fn root(&self) -> PathBuf {
        self.root.clone()
    }

    /// Compactions that replaced a region file since the store was opened.
    pub fn compactions(&self) -> u64 {
        self.small().compactions
    }

    /// Files deleted by the budget since the store was opened.
    pub fn evicted_files(&self) -> u64 {
        self.small().evicted_files
    }

    /// Header data of a stored section without reading its voxels (the client's "have version" list).
    pub fn meta(&self, key: SectionKey) -> Option<SectionMeta> {
        let id = key.region();
        let g = self.load(id).ok()??;
        let m = g.regions[&id].index.get(&key.raw()).map(|e| e.meta);
        m
    }

    pub fn contains(&self, key: SectionKey) -> bool {
        self.meta(key).is_some()
    }

    /// The stored section, or `None` when absent. A record that no longer decodes is dropped (the store heals itself), reads as absent and its region is
    /// reported on the eviction feeds (the section is imported again, never served).
    pub fn get(&self, key: SectionKey) -> io::Result<Option<Section>> {
        let bytes = {
            let id = key.region();
            let Some(mut g) = self.load(id)? else { return Ok(None) };
            let Some(e) = g.regions[&id].index.get(&key.raw()).copied() else { return Ok(None) };
            let mut buf = vec![0u8; e.len as usize];
            let r = g.regions.get_mut(&id).unwrap();
            r.file.seek(SeekFrom::Start(e.off))?;
            r.file.read_exact(&mut buf)?;
            g.touch(id);
            buf
        };
        match codec::decode(key, &bytes) {
            Ok(s) => Ok(Some(s)),
            Err(_) => {
                let _ = self.remove(key);
                // (audit lodsvc-2: the section is gone, so whoever imported / received it must get it again: the region goes on the eviction feeds like a
                // damaged file, the ingest forgets it was imported and a client view asks for the nodes again)
                note_lost(&self.small, key.region());
                Ok(None)
            }
        }
    }

    /// The stored payload of a section as it is on disk (the codec's bytes, deflated when that was smaller): what the server puts on the wire. `None` when
    /// absent. Nothing is decoded.
    pub fn get_bytes(&self, key: SectionKey) -> io::Result<Option<Vec<u8>>> {
        let id = key.region();
        let Some(mut g) = self.load(id)? else { return Ok(None) };
        let Some(e) = g.regions[&id].index.get(&key.raw()).copied() else { return Ok(None) };
        let mut buf = vec![0u8; e.len as usize];
        let r = g.regions.get_mut(&id).unwrap();
        r.file.seek(SeekFrom::Start(e.off))?;
        r.file.read_exact(&mut buf)?;
        g.touch(id);
        Ok(Some(buf))
    }

    /// Stores a section (replacing any older one). A section that holds no data ([`Section::is_no_data`]) is removed instead (empty sections do not exist; one of
    /// known real air is kept). Returns false when
    /// nothing was written because the stored copy has the same version, source and stamp.
    pub fn put(&self, s: &Section) -> io::Result<bool> {
        let key = s.key;
        if s.is_no_data() {
            return self.remove(key);
        }
        if self.meta(key) == Some(s.meta()) {
            return Ok(false);
        }
        self.put_payload(key, codec::encode(s), s.meta())
    }

    /// Stores a section's encoded payload as it came (a server's section on the wire is the codec's bytes): only its header is read, so a client does not decode and
    /// deflate again what it was sent. A payload that does not decode later is dropped by [`LodStore::get`]. Returns false when the stored copy has the same
    /// meta; an error for a header that is not a section's.
    pub fn put_encoded(&self, key: SectionKey, payload: Vec<u8>) -> io::Result<bool> {
        let meta = codec::decode_meta(&payload).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{e:?}")))?;
        if self.meta(key) == Some(meta) {
            return Ok(false);
        }
        self.put_payload(key, payload, meta)
    }

    fn put_payload(&self, key: SectionKey, payload: Vec<u8>, meta: SectionMeta) -> io::Result<bool> {
        let mut rec = Vec::with_capacity(12 + payload.len());
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        rec.extend_from_slice(&payload);
        let id = key.region();
        let mut g = self.load_or_create(id)?;
        let at = g.append(id, &rec)?;
        let r = g.regions.get_mut(&id).unwrap();
        if let Some(old) = r.index.insert(key.raw(), Entry { off: at + REC_HEADER, len: payload.len() as u32, meta }) {
            r.live -= old.len as u64 + REC_HEADER;
        }
        r.live += rec.len() as u64;
        g.touch(id);
        let job = g.plan_compact(id);
        let doomed = g.enforce_budget(&self.small, Some(id));
        drop(g);
        delete_all(doomed);
        let _ = self.run_compact(job);
        Ok(true)
    }

    pub fn remove(&self, key: SectionKey) -> io::Result<bool> {
        let id = key.region();
        let Some(mut g) = self.load(id)? else { return Ok(false) };
        if !g.regions[&id].index.contains_key(&key.raw()) {
            return Ok(false);
        }
        let mut rec = Vec::with_capacity(12);
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&TOMBSTONE.to_le_bytes());
        g.append(id, &rec)?;
        let r = g.regions.get_mut(&id).unwrap();
        if let Some(e) = r.index.remove(&key.raw()) {
            r.live -= e.len as u64 + REC_HEADER;
        }
        g.touch(id);
        let job = g.plan_compact(id);
        drop(g);
        let _ = self.run_compact(job);
        Ok(true)
    }

    /// All stored keys of one region file.
    pub fn region_keys(&self, id: RegionId) -> Vec<SectionKey> {
        match self.load(id) {
            Ok(Some(g)) => {
                let mut v: Vec<SectionKey> = g.regions[&id].index.keys().map(|&k| SectionKey::from_raw(k)).collect();
                v.sort();
                v
            }
            _ => Vec::new(),
        }
    }

    /// Makes what was appended since the last call durable. Returns the number of files synced.
    pub fn sync_all(&self) -> io::Result<usize> {
        let mut files: Vec<File> = Vec::new();
        {
            let mut g = self.lock();
            let ids: Vec<RegionId> = g.dirty.drain().collect();
            for id in ids {
                let f = match g.regions.get(&id) {
                    Some(r) => r.file.try_clone(),
                    None => OpenOptions::new().write(true).open(g.path(id)),
                };
                match f {
                    Ok(f) => files.push(f),
                    // (deleted by the budget or replaced meanwhile: nothing to make durable)
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => {
                        g.dirty.insert(id);
                        return Err(e);
                    }
                }
            }
        }
        let n = files.len();
        for f in files {
            f.sync_data()?;
        }
        self.synced.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(n)
    }

    /// Files synced by [`LodStore::sync_all`] so far.
    pub fn synced_files(&self) -> u64 {
        self.synced.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Every region file that exists.
    pub fn region_ids(&self) -> Vec<RegionId> {
        let mut v: Vec<RegionId> = self.lock().files.keys().copied().collect();
        v.sort();
        v
    }

    /// Number of stored sections (loads every index).
    pub fn section_count(&self) -> usize {
        self.region_ids().into_iter().map(|id| self.region_keys(id).len()).sum()
    }

    /// Worldgen config change (PLAN section 6): removes every `Seed` section whose stamp differs from `current` and returns their keys, so
    /// the caller can regenerate them and rebuild the mips above (`Mixed` sections are left; the pyramid update replaces them).
    pub fn purge_stale_seed(&self, current: u32) -> io::Result<Vec<SectionKey>> {
        let mut gone = Vec::new();
        for id in self.region_ids() {
            for k in self.region_keys(id) {
                if let Some(m) = self.meta(k) {
                    if m.source == Source::Seed && m.stamp != current && self.remove(k)? {
                        gone.push(k);
                    }
                }
            }
        }
        Ok(gone)
    }

    /// Removes every `Mixed` section (LOD data audit H2): a section that mixes real voxels with the seed terrain of a worldgen config that is not the current
    /// one cannot be told apart voxel by voxel, so it goes; the caller imports the real part again and rebuilds the mips. Returns the keys.
    pub fn purge_mixed(&self) -> io::Result<Vec<SectionKey>> {
        let mut gone = Vec::new();
        for id in self.region_ids() {
            for k in self.region_keys(id) {
                if self.meta(k).is_some_and(|m| m.source == Source::Mixed) && self.remove(k)? {
                    gone.push(k);
                }
            }
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{table, v, STONE};
    use crate::voxel::ClassTable;

    fn sect(key: SectionKey, fill: u16, x: usize, t: &ClassTable) -> Section {
        let mut s = Section::empty(key, Source::Real, 100);
        for i in 0..8 {
            s.set((x + i) % 32, i, 3, v(fill));
        }
        s.set(0, 31, 0, v(STONE));
        s.refresh(t);
        s
    }

    #[test]
    fn put_get_round_trip_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let a = sect(SectionKey::new(0, 0, 1, 2, 3), 2, 0, &t);
        let b = sect(SectionKey::new(0, 1, -20, 0, 40), 1, 5, &t);
        let c = sect(SectionKey::new(-1, 0, 0, 0, 0), 1, 9, &t);
        {
            let st = LodStore::open(dir.path(), 0).unwrap();
            assert!(st.get(a.key).unwrap().is_none());
            assert!(st.put(&a).unwrap() && st.put(&b).unwrap() && st.put(&c).unwrap());
            assert!(st.get(a.key).unwrap().unwrap().same_content(&a));
            assert_eq!(st.meta(b.key), Some(b.meta()));
            assert_eq!(st.section_count(), 3);
        }
        // a new process: the same data
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert_eq!(st.file_count(), 3);
        for s in [&a, &b, &c] {
            let g = st.get(s.key).unwrap().expect("persisted");
            assert!(g.same_content(s));
            assert_eq!((g.version(), g.edges()), (s.version(), s.edges()));
        }
    }

    #[test]
    fn the_stored_bytes_decode_to_the_section() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let s = sect(SectionKey::new(0, 0, 4, 0, 4), 1, 0, &t);
        assert!(st.get_bytes(s.key).unwrap().is_none());
        st.put(&s).unwrap();
        let bytes = st.get_bytes(s.key).unwrap().expect("stored");
        assert!(codec::decode(s.key, &bytes).unwrap().same_content(&s));
    }

    #[test]
    fn an_encoded_payload_is_stored_as_it_came_and_a_bad_header_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let a = LodStore::open(dir.path(), 0).unwrap();
        let s = sect(SectionKey::new(0, 0, 4, 0, 4), 1, 0, &t);
        a.put(&s).unwrap();
        let bytes = a.get_bytes(s.key).unwrap().unwrap();
        let other = tempfile::tempdir().unwrap();
        let b = LodStore::open(other.path(), 0).unwrap();
        assert!(b.put_encoded(s.key, bytes.clone()).unwrap());
        assert!(!b.put_encoded(s.key, bytes.clone()).unwrap(), "the same meta: nothing written");
        assert_eq!(b.get_bytes(s.key).unwrap().unwrap(), bytes, "byte for byte");
        assert!(b.get(s.key).unwrap().unwrap().same_content(&s));
        assert!(b.put_encoded(s.key, vec![1, 2, 3]).is_err());
        // a payload with a good header and a broken body heals away on the first read
        let mut broken = bytes;
        broken.truncate(codec::HEADER_LEN + 2);
        broken[6] ^= 0xFF; // (another version, so it is written)
        assert!(b.put_encoded(s.key, broken).unwrap());
        assert!(b.get(s.key).unwrap().is_none());
        assert!(!b.contains(s.key));
    }

    #[test]
    fn block_change_replaces_the_section_and_changes_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut s = sect(SectionKey::new(0, 0, 4, 0, 4), 1, 0, &t);
        st.put(&s).unwrap();
        let v0 = st.meta(s.key).unwrap().version;
        assert!(!st.put(&s).unwrap(), "same content: no write");
        let bytes = st.total_bytes();
        s.set(10, 10, 10, v(2));
        s.refresh(&t);
        assert!(st.put(&s).unwrap());
        let v1 = st.meta(s.key).unwrap().version;
        assert_ne!(v0, v1);
        assert_eq!(st.get(s.key).unwrap().unwrap().get(10, 10, 10), v(2));
        assert!(st.total_bytes() > bytes);
        // survives a reopen with the new content
        drop(st);
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert_eq!(st.meta(s.key).unwrap().version, v1);
        assert_eq!(st.section_count(), 1);
    }

    #[test]
    fn all_air_put_removes() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let s = sect(SectionKey::new(0, 0, 0, 0, 0), 1, 0, &t);
        st.put(&s).unwrap();
        assert!(st.contains(s.key));
        let e = Section::empty(s.key, Source::Real, 1);
        assert!(st.put(&e).unwrap());
        assert!(!st.contains(s.key));
        assert!(st.get(s.key).unwrap().is_none());
        drop(st);
        assert!(!LodStore::open(dir.path(), 0).unwrap().contains(s.key), "the tombstone persists");
    }

    #[test]
    fn torn_tail_is_cut_and_garbage_is_compacted() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut s = sect(k, 1, 0, &t);
        let other = sect(SectionKey::new(0, 0, 1, 0, 0), 2, 0, &t);
        st.put(&other).unwrap();
        // rewrite one key many times: the file must not grow without bound
        let mut max = 0;
        for i in 0..600u32 {
            s.set((i % 32) as usize, (i / 32 % 32) as usize, 7, v(1 + (i % 2) as u16));
            s.refresh(&t);
            st.put(&s).unwrap();
            max = max.max(st.total_bytes());
        }
        let live = codec::encode(&s).len() as u64 + codec::encode(&other).len() as u64 + 40;
        assert!(st.total_bytes() < live * 2 + COMPACT_SLACK + 4096, "compaction keeps the file near its live size ({} vs {live})", st.total_bytes());
        assert!(max < 20 * live + COMPACT_SLACK, "growth stayed bounded ({max})");
        assert!(st.get(k).unwrap().unwrap().same_content(&s));
        assert!(st.get(other.key).unwrap().unwrap().same_content(&other));
        drop(st);
        // cut the file in the middle of the last record
        let path = dir.path().join(k.region().rel_path());
        let len = fs::metadata(&path).unwrap().len();
        let f = OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(len - 5).unwrap();
        drop(f);
        let st = LodStore::open(dir.path(), 0).unwrap();
        // the torn record is gone (an older copy of the key may win), nothing panics, the file was cut at a record boundary, and it is writable
        let n = st.section_count();
        assert!((1..=2).contains(&n), "got {n} sections");
        assert!(fs::metadata(&path).unwrap().len() < len - 5);
        st.put(&s).unwrap();
        assert!(st.get(k).unwrap().unwrap().same_content(&s));
    }

    /// Audit S4: `sync_all` makes the files written since the last call durable, once.
    #[test]
    fn sync_all_syncs_the_files_written_since_the_last_call() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert_eq!(st.sync_all().unwrap(), 0, "nothing written");
        st.put(&sect(SectionKey::new(0, 0, 0, 0, 0), 1, 0, &t)).unwrap();
        st.put(&sect(SectionKey::new(0, 0, 40, 0, 0), 1, 0, &t)).unwrap();
        assert_eq!(st.sync_all().unwrap(), 2, "two region files");
        assert_eq!(st.sync_all().unwrap(), 0, "once");
        assert_eq!(st.synced_files(), 2);
        // a file that was closed meanwhile (its handle gone) is synced by path
        st.set_max_open_regions(1);
        st.put(&sect(SectionKey::new(0, 0, 0, 0, 0), 2, 1, &t)).unwrap();
        st.put(&sect(SectionKey::new(0, 0, 40, 0, 0), 2, 1, &t)).unwrap();
        assert_eq!(st.sync_all().unwrap(), 2);
    }

    /// Audit S4: a torn tail or a file that is not ours is reported like an eviction, so the ingest forgets that its save region was imported.
    #[test]
    fn a_cut_tail_and_a_dropped_file_are_reported_as_lost() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let (a, b) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 40, 0, 0));
        let st = LodStore::open(dir.path(), 0).unwrap();
        st.put(&sect(a, 1, 0, &t)).unwrap();
        st.put(&sect(b, 1, 0, &t)).unwrap();
        drop(st);
        let (pa, pb) = (dir.path().join(a.region().rel_path()), dir.path().join(b.region().rel_path()));
        let len = fs::metadata(&pa).unwrap().len();
        OpenOptions::new().write(true).open(&pa).unwrap().set_len(len - 5).unwrap();
        fs::write(&pb, b"not a store file at all").unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert!(st.take_evicted().is_empty(), "nothing is known before the files are read");
        let _ = st.region_keys(a.region());
        let _ = st.region_keys(b.region());
        let mut lost = st.take_evicted();
        lost.sort();
        assert_eq!(lost, vec![a.region(), b.region()]);
        assert_eq!(st.evicted_files(), 0, "they are not budget evictions");
        let mut view = st.take_evicted_view();
        view.sort();
        assert_eq!(view, vec![a.region(), b.region()], "the view asks for those nodes again");
        // a clean file is not reported
        st.put(&sect(a, 3, 2, &t)).unwrap();
        drop(st);
        let st = LodStore::open(dir.path(), 0).unwrap();
        let _ = st.region_keys(a.region());
        assert!(st.take_evicted().is_empty());
    }

    #[test]
    fn corrupt_record_heals() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let s = sect(SectionKey::new(0, 0, 0, 0, 0), 1, 0, &t);
        let st = LodStore::open(dir.path(), 0).unwrap();
        st.put(&s).unwrap();
        drop(st);
        // flip bytes in the payload (after the 11-byte header) of the only record
        let path = dir.path().join(s.key.region().rel_path());
        let mut data = fs::read(&path).unwrap();
        let n = data.len();
        for b in &mut data[8 + 12 + codec::HEADER_LEN..n] {
            *b ^= 0xFF;
        }
        fs::write(&path, &data).unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert!(st.contains(s.key), "the header is intact, the index lists it");
        assert!(st.get(s.key).unwrap().is_none(), "but it does not decode");
        assert!(!st.contains(s.key), "and the bad record is dropped");
        assert_eq!(st.take_evicted(), vec![s.key.region()], "the region is reported so the section is imported again");
        assert_eq!(st.take_evicted_view(), vec![s.key.region()]);
    }

    /// V2-4: a store written by an older codec format (the records say format 5) reads as empty and takes new sections: the mips and seeds are made again (the lazy
    /// regeneration of the client and the server).
    #[test]
    fn a_store_of_the_old_codec_format_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let k = SectionKey::new(0, 1, 0, 0, 0);
        let s = sect(k, 1, 0, &t);
        let st = LodStore::open(dir.path(), 0).unwrap();
        st.put(&s).unwrap();
        drop(st);
        let path = dir.path().join(k.region().rel_path());
        let mut data = fs::read(&path).unwrap();
        // (magic 8, record header 12, then the section's format byte)
        assert_eq!(data[8 + 12], codec::FORMAT);
        data[8 + 12] = codec::FORMAT - 1;
        fs::write(&path, &data).unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert!(!st.contains(k), "the record of the old format is not listed");
        assert!(st.get(k).unwrap().is_none());
        st.put(&s).unwrap();
        assert!(st.get(k).unwrap().unwrap().same_content(&s), "the section is made again under the new format");
    }

    #[test]
    fn foreign_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let path = dir.path().join(k.region().rel_path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not a lod file at all").unwrap();
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert!(st.get(k).unwrap().is_none());
        let s = sect(k, 1, 0, &t);
        st.put(&s).unwrap();
        assert!(st.get(k).unwrap().unwrap().same_content(&s));
    }

    #[test]
    fn lru_budget_deletes_the_oldest_files() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        // four sections in four regions (L4 sections are one a region)
        let keys: Vec<SectionKey> = (0..4).map(|i| SectionKey::new(0, 4, i, 0, 0)).collect();
        let secs: Vec<Section> = keys.iter().map(|&k| sect(k, 1, k.x() as usize, &t)).collect();
        let one = (codec::encode(&secs[0]).len() + 12 + 8) as u64;
        let st = LodStore::open(dir.path(), one * 3 + one / 2).unwrap();
        for s in &secs[..3] {
            st.put(s).unwrap();
        }
        assert_eq!(st.file_count(), 3);
        // touch region 0 so region 1 is the oldest
        assert!(st.get(keys[0]).unwrap().is_some());
        st.put(&secs[3]).unwrap();
        assert_eq!(st.file_count(), 3);
        assert_eq!(st.evicted_files(), 1);
        assert_eq!(st.take_evicted(), vec![keys[1].region()], "the evicted file's id is reported once");
        assert!(st.take_evicted().is_empty());
        assert!(st.contains(keys[0]) && st.contains(keys[2]) && st.contains(keys[3]));
        assert!(!st.contains(keys[1]), "the least recently used file went");
        assert!(st.total_bytes() <= one * 3 + one / 2);
        // shrinking the budget evicts more, but the data on disk is consistent after a reopen
        st.set_budget(one + one / 2);
        assert_eq!(st.file_count(), 1);
        drop(st);
        assert_eq!(LodStore::open(dir.path(), 0).unwrap().file_count(), 1);
    }

    /// PT22 KEEP: a reserved share (the client's mesh cache) shrinks what the region files may take, never under half of the budget.
    #[test]
    fn a_reserved_share_lowers_the_limit_of_the_region_files() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let keys: Vec<SectionKey> = (0..4).map(|i| SectionKey::new(0, 4, i, 0, 0)).collect();
        let secs: Vec<Section> = keys.iter().map(|&k| sect(k, 1, k.x() as usize, &t)).collect();
        let one = (codec::encode(&secs[0]).len() + 12 + 8) as u64;
        let st = LodStore::open(dir.path(), one * 4 + one / 2).unwrap();
        for s in &secs {
            st.put(s).unwrap();
        }
        assert_eq!((st.file_count(), st.budget()), (4, one * 4 + one / 2));
        st.reserve(one * 2);
        assert_eq!(st.file_count(), 2, "4.5 less 2 files of budget: two files stay");
        st.reserve(one * 100);
        assert!(st.file_count() >= 2, "never under half of the budget");
        st.reserve(0);
        st.put(&secs[0]).unwrap();
        st.put(&secs[1]).unwrap();
        assert_eq!(st.file_count(), 4, "released: the budget holds four again");
    }

    /// LOD keep-cache: the files around the player go last, however old they are; with nothing else left the oldest protected one goes.
    #[test]
    fn the_budget_deletes_the_files_around_the_player_last() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let keys: Vec<SectionKey> = (0..4).map(|i| SectionKey::new(0, 4, i, 0, 0)).collect();
        let secs: Vec<Section> = keys.iter().map(|&k| sect(k, 1, k.x() as usize, &t)).collect();
        let one = (codec::encode(&secs[0]).len() + 12 + 8) as u64;
        let st = LodStore::open(dir.path(), one * 3 + one / 2).unwrap();
        // the player stands in region 0: regions -1..=1 are protected, region 0 is the least recently used file
        st.protect_around(0, 0, 0, 1);
        for s in &secs[..3] {
            st.put(s).unwrap();
        }
        st.put(&secs[3]).unwrap();
        assert_eq!(st.take_evicted(), vec![keys[2].region()], "the oldest file outside the protected square went");
        assert!(st.contains(keys[0]) && st.contains(keys[1]) && st.contains(keys[3]));
        // everything left is protected or kept: the protected ones go by their tier, then by age. Region (0, 0) also holds the coarse ancestors of the
        // square (the last tier): it stays, the fine files go (the oldest first)
        st.protect_around(0, 0, 0, 5);
        st.set_budget(one + one / 2);
        assert_eq!(st.file_count(), 1);
        assert!(st.contains(keys[0]), "the file with the coarse ancestors stays");
        // no protection: plain LRU again
        st.protect_around(0, 0, 0, 0);
    }

    #[test]
    fn open_regions_are_capped_and_come_back_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        st.set_max_open_regions(4);
        let keys: Vec<SectionKey> = (0..40).map(|i| SectionKey::new(0, 4, i, 0, 0)).collect();
        for &k in &keys {
            st.put(&sect(k, 1, k.x() as usize, &t)).unwrap();
            assert!(st.open_region_count() <= 4);
        }
        assert_eq!(st.file_count(), 40, "closing a region keeps its file");
        // every section is still there: an unloaded region is read again from its file
        for &k in &keys {
            assert!(st.get(k).unwrap().is_some(), "{k:?}");
            assert!(st.open_region_count() <= 4);
        }
        assert_eq!(st.section_count(), 40);
        assert!(st.open_region_count() <= 4);
        // a write into a region that was closed appends to the right place (the index is rebuilt from the file first)
        let again = sect(keys[0], 2, 7, &t);
        assert!(st.remove(keys[0]).unwrap());
        assert!(st.put(&again).unwrap());
        assert_eq!(st.meta(keys[0]), Some(again.meta()));
        assert!(st.remove(keys[1]).unwrap());
        assert!(!st.contains(keys[1]) && st.contains(keys[2]));
        // the least recently used goes first: two regions in use stay while others cycle through
        st.set_max_open_regions(3);
        for round in 0..6 {
            st.get(keys[10]).unwrap();
            st.get(keys[11]).unwrap();
            st.get(keys[20 + round]).unwrap();
        }
        assert_eq!(st.open_region_count(), 3);
        drop(st);
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert_eq!(st.section_count(), 39);
    }

    #[test]
    fn purge_stale_seed_returns_the_keys() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut seed_old = sect(SectionKey::new(0, 0, 0, 0, 0), 1, 0, &t);
        seed_old.source = Source::Seed;
        seed_old.stamp = 5;
        let mut seed_new = sect(SectionKey::new(0, 0, 1, 0, 0), 1, 1, &t);
        seed_new.source = Source::Seed;
        seed_new.stamp = 6;
        let mut real = sect(SectionKey::new(0, 0, 2, 0, 0), 1, 2, &t);
        real.stamp = 1;
        for s in [&seed_old, &seed_new, &real] {
            st.put(s).unwrap();
        }
        let gone = st.purge_stale_seed(6).unwrap();
        assert_eq!(gone, vec![seed_old.key]);
        assert!(!st.contains(seed_old.key) && st.contains(seed_new.key) && st.contains(real.key));
    }

    #[test]
    fn purge_mixed_removes_only_mixed_sections() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let mut mixed = sect(SectionKey::new(0, 0, 0, 0, 0), 1, 0, &t);
        mixed.source = Source::Mixed;
        let real = sect(SectionKey::new(0, 0, 1, 0, 0), 1, 1, &t);
        let mut seed = sect(SectionKey::new(0, 1, 0, 0, 0), 1, 2, &t);
        seed.source = Source::Seed;
        for s in [&mixed, &real, &seed] {
            st.put(s).unwrap();
        }
        assert_eq!(st.purge_mixed().unwrap(), vec![mixed.key]);
        assert!(!st.contains(mixed.key) && st.contains(real.key) && st.contains(seed.key));
    }

    /// LOD data audit H1: an all-air section of real air is kept (the mips above need to know), one of no data is not.
    #[test]
    fn a_section_of_known_air_is_stored_and_one_of_no_data_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        let st = LodStore::open(dir.path(), 0).unwrap();
        let k = SectionKey::new(0, 0, 0, 3, 0);
        let mut known = Section::empty(k, Source::Real, 4);
        known.set(0, 0, 0, crate::voxel::KNOWN_AIR);
        known.refresh(&t);
        assert!(st.put(&known).unwrap());
        assert!(st.contains(k));
        assert!(st.get(k).unwrap().unwrap().same_content(&known));
        let nothing = Section::empty(k, Source::Real, 5);
        st.put(&nothing).unwrap();
        assert!(!st.contains(k), "no data: removed");
    }

    #[test]
    fn concurrent_use_from_workers() {
        let dir = tempfile::tempdir().unwrap();
        let t = std::sync::Arc::new(table());
        let st = std::sync::Arc::new(LodStore::open(dir.path(), 0).unwrap());
        let hs: Vec<_> = (0..4)
            .map(|w| {
                let (st, t) = (st.clone(), t.clone());
                std::thread::spawn(move || {
                    for i in 0..20 {
                        let s = sect(SectionKey::new(0, 0, w * 3 + i % 3, 0, i / 3), 1, i as usize, &t);
                        st.put(&s).unwrap();
                        assert!(st.get(s.key).unwrap().unwrap().same_content(&s));
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        assert!(st.section_count() > 0);
    }

    /// LOD memory audit M1: a compaction runs while other threads read and write the same region; nothing is lost, readers never see a hole, and
    /// the records appended during the copy survive the swap.
    #[test]
    fn a_compaction_runs_while_others_read_and_write() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let t = Arc::new(table());
        let st = Arc::new(LodStore::open(dir.path(), 0).unwrap());
        // every key is in region (0, 0): level 0, x and z below 16
        let hot = SectionKey::new(0, 0, 0, 0, 0);
        let stable = sect(SectionKey::new(0, 0, 1, 0, 1), 2, 3, &t);
        st.put(&stable).unwrap();
        let mut base = Section::empty(hot, Source::Real, 100);
        let mut r = 12345u32;
        for _ in 0..3000 {
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            base.set((r >> 8) as usize % 32, (r >> 13) as usize % 32, (r >> 18) as usize % 32, v(1 + ((r >> 3) & 1) as u16));
        }
        base.refresh(&t);
        let stop = Arc::new(AtomicBool::new(false));
        let readers: Vec<_> = (0..2)
            .map(|_| {
                let (st, stop, stable) = (st.clone(), stop.clone(), stable.clone());
                std::thread::spawn(move || {
                    let mut n = 0u32;
                    while !stop.load(Ordering::Acquire) || n < 50 {
                        assert!(st.get(stable.key).unwrap().expect("never a hole").same_content(&stable));
                        let _ = st.meta(hot);
                        n += 1;
                    }
                })
            })
            .collect();
        // writer B appends other keys of the region while A rewrites the hot key
        let others: Vec<Section> = (0..40).map(|i| sect(SectionKey::new(0, 0, 2 + i % 10, 0, 3 + i / 10), 1, i as usize, &t)).collect();
        let b = {
            let (st, others) = (st.clone(), others.clone());
            std::thread::spawn(move || {
                for s in &others {
                    st.put(s).unwrap();
                    std::thread::yield_now();
                }
            })
        };
        let a = {
            let (st, t) = (st.clone(), t.clone());
            std::thread::spawn(move || {
                let mut s = base;
                for i in 0..800u32 {
                    s.set((i % 32) as usize, (i / 32 % 32) as usize, 9, v(1 + (i % 2) as u16));
                    s.refresh(&t);
                    st.put(&s).unwrap();
                }
                s
            })
        };
        let last = a.join().unwrap();
        b.join().unwrap();
        stop.store(true, Ordering::Release);
        for h in readers {
            h.join().unwrap();
        }
        assert!(st.compactions() > 0, "the rewrites passed the garbage limit and a compaction replaced the file");
        assert!(st.get(hot).unwrap().unwrap().same_content(&last));
        assert!(st.get(stable.key).unwrap().unwrap().same_content(&stable));
        for s in &others {
            assert!(st.get(s.key).unwrap().expect("appended during a compaction").same_content(s), "{:?}", s.key);
        }
        assert_eq!(st.section_count(), 42);
        let one = codec::encode(&last).len() as u64;
        assert!(st.total_bytes() < 800 * one / 2, "the log was compacted ({} bytes)", st.total_bytes());
        drop(st);
        // the file on disk is a valid log with the same content, and no temp file is left
        let st = LodStore::open(dir.path(), 0).unwrap();
        assert_eq!(st.section_count(), 42);
        assert!(st.get(hot).unwrap().unwrap().same_content(&last));
        for s in &others {
            assert!(st.get(s.key).unwrap().unwrap().same_content(s));
        }
        let leftovers = fs::read_dir(dir.path().join("d0")).unwrap().filter_map(|f| f.ok()).filter(|f| f.file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(leftovers, 0);
    }

    /// LOD memory audit M1: region indexes are scanned outside the lock; with one region open at a time every access reloads, and writers racing
    /// the scans never lose a record (the version check retries a stale scan).
    #[test]
    fn index_scans_race_with_appends_and_closes() {
        let dir = tempfile::tempdir().unwrap();
        let t = std::sync::Arc::new(table());
        let st = std::sync::Arc::new(LodStore::open(dir.path(), 0).unwrap());
        st.set_max_open_regions(1);
        let hs: Vec<_> = (0..4i32)
            .map(|w| {
                let (st, t) = (st.clone(), t.clone());
                std::thread::spawn(move || {
                    for i in 0..30i32 {
                        let s = sect(SectionKey::new(0, 0, (i % 3) * 16 + w, 0, i / 3), 1, (i + w) as usize, &t);
                        st.put(&s).unwrap();
                        assert!(st.get(s.key).unwrap().expect("just stored").same_content(&s));
                        assert!(st.open_region_count() <= 1);
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(st.file_count(), 3);
        assert_eq!(st.section_count(), 120);
        drop(st);
        assert_eq!(LodStore::open(dir.path(), 0).unwrap().section_count(), 120);
    }

    /// LOD memory audit M2: under a small budget the files that hold the coarse ancestors of the player's area go last (however old), and every
    /// deletion is reported once on each of the two feeds.
    #[test]
    fn a_small_budget_keeps_the_coarse_ancestors_and_reports_the_evictions() {
        let dir = tempfile::tempdir().unwrap();
        let t = table();
        // the player is in region (5, 5): its level-5 ancestor is in the file of region (4, 4), its level-7 one in region (0, 0)
        let a7 = SectionKey::new(0, 7, 0, 0, 0);
        let a5 = SectionKey::new(0, 5, 2, 0, 2);
        let fine = SectionKey::new(0, 4, 5, 0, 5);
        let far: Vec<SectionKey> = (0..3).map(|i| SectionKey::new(0, 4, 20 + i, 0, 20)).collect();
        let one = (codec::encode(&sect(a7, 1, 0, &t)).len() + 12 + 8) as u64;
        let st = LodStore::open(dir.path(), one * 4 + one / 2).unwrap();
        st.protect_around(0, 5, 5, 1);
        let rid = |x, z| RegionId { dim: 0, x, z };
        assert!(st.is_protected(rid(0, 0)) && st.is_protected(rid(4, 4)) && st.is_protected(rid(5, 5)));
        assert!(!st.is_protected(rid(20, 20)) && !st.is_protected(rid(8, 8)));
        // the ancestors are the oldest files, then the fine one, then three far ones (the newest)
        for k in [a7, a5, fine].into_iter().chain(far.iter().copied()) {
            st.put(&sect(k, 1, 0, &t)).unwrap();
        }
        assert_eq!(st.take_evicted(), vec![far[0].region(), far[1].region()], "the oldest unprotected files went, the older protected ones stayed");
        assert_eq!(st.take_evicted_view(), vec![far[0].region(), far[1].region()], "the view's feed has the same events");
        assert!(st.take_evicted().is_empty() && st.take_evicted_view().is_empty(), "each feed is drained once");
        assert!(st.contains(a7) && st.contains(a5) && st.contains(fine) && st.contains(far[2]));
        // a smaller budget: the far file, then the fine file of the square; the coarse ancestors stay
        st.set_budget(one * 2 + one / 2);
        assert!(st.contains(a7) && st.contains(a5), "the coarse fallbacks survive");
        assert!(!st.contains(fine) && !st.contains(far[2]));
        assert_eq!(st.evicted_files(), 4);
        // the feeds are independent: draining one leaves the other
        assert_eq!(st.take_evicted_view(), vec![far[2].region(), fine.region()]);
        assert_eq!(st.take_evicted(), vec![far[2].region(), fine.region()]);
        // no protection: plain least recently used again
        st.protect_around(0, 0, 0, 0);
        assert!(!st.is_protected(rid(0, 0)));
    }
}
