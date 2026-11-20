//! The on-disk store (server `lod/` and client `lodcache/`): `d<dim>/r.<x>.<z>.lod`, one append-only log a region.
//!
//! A file is `MAGIC`, then records `key u64 | len u32 | payload` (payload = [`codec::encode`]); `len == u32::MAX` is a tombstone. The last
//! record of a key wins. Opening a region scans the 12-byte record headers and the 11-byte section headers into an in-memory index
//! (no voxel is decoded); a torn tail is cut off. Garbage (replaced / removed records) is compacted away when a file is more than half
//! dead. The total size of all files is capped by a byte budget: over it, the least recently used *files* are deleted (the data is a cache
//! and can be rebuilt; the plan's "LRU budget").
//!
//! All methods take `&self` (one mutex); encode and decode run outside the lock, so workers can share one store.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
}

struct Inner {
    root: PathBuf,
    regions: HashMap<RegionId, Region>,
    files: HashMap<RegionId, FileInfo>,
    total: u64,
    budget: u64,
    clock: u64,
    evicted_files: u64,
    /// Region files deleted by the budget since the last [`LodStore::take_evicted`] (the ingest forgets that their save regions were imported).
    evicted_ids: Vec<RegionId>,
    open_clock: u64,
    max_open: usize,
    /// Region files the budget deletes last (the ones around the player: their fine levels are what the player sees first; see [`LodStore::protect_around`]).
    protected: HashSet<RegionId>,
}

pub struct LodStore {
    inner: Mutex<Inner>,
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

    /// Loads the index of an existing region file; false when there is no such file.
    fn ensure_loaded(&mut self, id: RegionId) -> io::Result<bool> {
        if self.regions.contains_key(&id) {
            self.open_clock += 1;
            let now = self.open_clock;
            if let Some(r) = self.regions.get_mut(&id) {
                r.last = now;
            }
            return Ok(true);
        }
        if !self.files.contains_key(&id) {
            return Ok(false);
        }
        let path = self.path(id);
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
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
        if !magic_ok {
            // not ours / empty file: a cache, start over
            drop(file);
            let _ = fs::remove_file(&path);
            if let Some(f) = self.files.remove(&id) {
                self.total -= f.len;
            }
            return Ok(false);
        }
        if pos < file_len {
            file.set_len(pos)?;
            if let Some(f) = self.files.get_mut(&id) {
                self.total = self.total - f.len + pos;
                f.len = pos;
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

    /// Loads or creates the region.
    fn ensure_region(&mut self, id: RegionId) -> io::Result<()> {
        if self.ensure_loaded(id)? {
            return Ok(());
        }
        let path = self.path(id);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.write_all(MAGIC)?;
        self.clock += 1;
        self.files.insert(id, FileInfo { len: MAGIC.len() as u64, used: self.clock });
        self.total += MAGIC.len() as u64;
        self.open_clock += 1;
        self.regions.insert(id, Region { file, index: HashMap::new(), len: MAGIC.len() as u64, live: 0, last: self.open_clock });
        self.trim_open(id);
        Ok(())
    }

    fn append(&mut self, id: RegionId, rec: &[u8]) -> io::Result<u64> {
        let r = self.regions.get_mut(&id).expect("region loaded");
        r.file.seek(SeekFrom::Start(r.len))?;
        r.file.write_all(rec)?;
        let at = r.len;
        r.len += rec.len() as u64;
        if let Some(f) = self.files.get_mut(&id) {
            self.total += rec.len() as u64;
            f.len = r.len;
        }
        Ok(at)
    }

    fn remove_key(&mut self, key: SectionKey) -> io::Result<bool> {
        let id = key.region();
        if !self.ensure_loaded(id)? {
            return Ok(false);
        }
        if !self.regions[&id].index.contains_key(&key.raw()) {
            return Ok(false);
        }
        let mut rec = Vec::with_capacity(12);
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&TOMBSTONE.to_le_bytes());
        self.append(id, &rec)?;
        let r = self.regions.get_mut(&id).unwrap();
        if let Some(e) = r.index.remove(&key.raw()) {
            r.live -= e.len as u64 + REC_HEADER;
        }
        self.touch(id);
        self.maybe_compact(id)?;
        Ok(true)
    }

    fn maybe_compact(&mut self, id: RegionId) -> io::Result<()> {
        let r = &self.regions[&id];
        if r.len > r.live * 2 + COMPACT_SLACK {
            self.compact(id)?;
        }
        Ok(())
    }

    fn compact(&mut self, id: RegionId) -> io::Result<()> {
        let Some(old) = self.regions.remove(&id) else { return Ok(()) };
        let path = self.path(id);
        let tmp = path.with_extension("lod.tmp");
        let Region { mut file, index, .. } = old;
        let mut entries: Vec<(u64, Entry)> = index.into_iter().collect();
        entries.sort_by_key(|(_, e)| e.off);
        let mut new_index = HashMap::with_capacity(entries.len());
        let mut pos = MAGIC.len() as u64;
        {
            let mut w = BufWriter::new(File::create(&tmp)?);
            w.write_all(MAGIC)?;
            let mut buf = Vec::new();
            for (k, e) in entries {
                buf.resize(e.len as usize, 0);
                file.seek(SeekFrom::Start(e.off))?;
                file.read_exact(&mut buf)?;
                w.write_all(&k.to_le_bytes())?;
                w.write_all(&e.len.to_le_bytes())?;
                w.write_all(&buf)?;
                new_index.insert(k, Entry { off: pos + REC_HEADER, len: e.len, meta: e.meta });
                pos += REC_HEADER + e.len as u64;
            }
            w.flush()?;
        }
        drop(file);
        fs::rename(&tmp, &path)?;
        let file = OpenOptions::new().read(true).write(true).open(&path)?;
        let live = new_index.values().map(|e| e.len as u64 + REC_HEADER).sum();
        if let Some(f) = self.files.get_mut(&id) {
            self.total = self.total - f.len + pos;
            f.len = pos;
        }
        self.open_clock += 1;
        self.regions.insert(id, Region { file, index: new_index, len: pos, live, last: self.open_clock });
        Ok(())
    }

    /// Deletes the least recently used files (never `keep`) until the total is within the budget.
    fn enforce_budget(&mut self, keep: Option<RegionId>) {
        while self.budget > 0 && self.total > self.budget {
            // (the files around the player go last: only when nothing else is left does the least recently used of them go)
            let pick = |protected: bool| self.files.iter().filter(|(id, _)| Some(**id) != keep && self.protected.contains(*id) == protected).min_by_key(|(_, f)| f.used).map(|(id, _)| *id);
            let victim = pick(false).or_else(|| pick(true));
            let Some(id) = victim else { break };
            self.regions.remove(&id);
            let _ = fs::remove_file(self.path(id));
            if let Some(f) = self.files.remove(&id) {
                self.total -= f.len;
            }
            self.evicted_files += 1;
            self.evicted_ids.push(id);
        }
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
                    let _ = fs::remove_file(f.path()); // a compaction cut short
                }
            }
        }
        found.sort_by_key(|(_, _, t)| *t);
        let mut inner = Inner { root: root.to_path_buf(), regions: HashMap::new(), files: HashMap::new(), total: 0, budget: budget_bytes, clock: 0, evicted_files: 0, evicted_ids: Vec::new(), open_clock: 0, max_open: MAX_OPEN_REGIONS, protected: HashSet::new() };
        for (id, len, _) in found {
            inner.clock += 1;
            inner.total += len;
            inner.files.insert(id, FileInfo { len, used: inner.clock });
        }
        inner.enforce_budget(None);
        Ok(LodStore { inner: Mutex::new(inner) })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_budget(&self, bytes: u64) {
        let mut g = self.lock();
        g.budget = bytes;
        g.enforce_budget(None);
    }

    /// The budget deletes the region files within `radius` regions of `(dim, rx, rz)` last (a square of `(2 * radius + 1)^2` files, `radius` 0 clears the
    /// protection): the fine levels around the player stay on disk while far files go first.
    pub fn protect_around(&self, dim: i8, rx: i32, rz: i32, radius: i32) {
        let mut g = self.lock();
        g.protected.clear();
        if radius > 0 {
            for x in rx - radius..=rx + radius {
                for z in rz - radius..=rz + radius {
                    g.protected.insert(RegionId { dim, x, z });
                }
            }
        }
    }

    /// Whether the budget deletes this region file last (see [`LodStore::protect_around`]).
    pub fn is_protected(&self, id: RegionId) -> bool {
        self.lock().protected.contains(&id)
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
    /// Files deleted by the budget since the store was opened.
    /// The region files the budget deleted since the last call (LOD data audit M4): their sections are gone, so what was imported into them is not.
    pub fn take_evicted(&self) -> Vec<RegionId> {
        std::mem::take(&mut self.lock().evicted_ids)
    }

    /// The folder the store lives in.
    pub fn root(&self) -> PathBuf {
        self.lock().root.clone()
    }

    pub fn evicted_files(&self) -> u64 {
        self.lock().evicted_files
    }

    /// Header data of a stored section without reading its voxels (the client's "have version" list).
    pub fn meta(&self, key: SectionKey) -> Option<SectionMeta> {
        let mut g = self.lock();
        let id = key.region();
        match g.ensure_loaded(id) {
            Ok(true) => g.regions[&id].index.get(&key.raw()).map(|e| e.meta),
            _ => None,
        }
    }

    pub fn contains(&self, key: SectionKey) -> bool {
        self.meta(key).is_some()
    }

    /// The stored section, or `None` when absent. A record that no longer decodes is dropped (the store heals itself) and reads as absent.
    pub fn get(&self, key: SectionKey) -> io::Result<Option<Section>> {
        let bytes = {
            let mut g = self.lock();
            let id = key.region();
            if !g.ensure_loaded(id)? {
                return Ok(None);
            }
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
                let _ = self.lock().remove_key(key);
                Ok(None)
            }
        }
    }

    /// The stored payload of a section as it is on disk (the codec's bytes, deflated when that was smaller): what the server puts on the wire. `None` when
    /// absent. Nothing is decoded.
    pub fn get_bytes(&self, key: SectionKey) -> io::Result<Option<Vec<u8>>> {
        let mut g = self.lock();
        let id = key.region();
        if !g.ensure_loaded(id)? {
            return Ok(None);
        }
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
        let mut g = self.lock();
        g.ensure_region(id)?;
        let at = g.append(id, &rec)?;
        let r = g.regions.get_mut(&id).unwrap();
        if let Some(old) = r.index.insert(key.raw(), Entry { off: at + REC_HEADER, len: payload.len() as u32, meta }) {
            r.live -= old.len as u64 + REC_HEADER;
        }
        r.live += rec.len() as u64;
        g.touch(id);
        g.maybe_compact(id)?;
        g.enforce_budget(Some(id));
        Ok(true)
    }

    pub fn remove(&self, key: SectionKey) -> io::Result<bool> {
        self.lock().remove_key(key)
    }

    /// All stored keys of one region file.
    pub fn region_keys(&self, id: RegionId) -> Vec<SectionKey> {
        let mut g = self.lock();
        match g.ensure_loaded(id) {
            Ok(true) => {
                let mut v: Vec<SectionKey> = g.regions[&id].index.keys().map(|&k| SectionKey::from_raw(k)).collect();
                v.sort();
                v
            }
            _ => Vec::new(),
        }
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
        // everything left is protected or kept: the oldest protected one goes
        st.protect_around(0, 0, 0, 5);
        st.set_budget(one + one / 2);
        assert_eq!(st.file_count(), 1);
        assert!(st.contains(keys[3]), "the most recently used file stays");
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
}
