//! PT22 L4 (LOD-PT22-KEEP; **not vanilla**, an extension of the distant terrain): the mesh disk cache. A section's mesh depends on the section, its six neighbours
//! and the mesher's options; `lod_render::mesh_job` already folds those into one content version. This cache keeps the finished meshes on disk under
//! `<lod cache folder>/meshes/`, keyed by (section key, that version, the option flags, [`MESHER_VERSION`]); a revisit reads the mesh instead of
//! making it again (the store still reads the section and its neighbours: the version needs them).
//!
//! **Format.** Append-only pack files `pack-<n>.msh` of at most [`PACK_MAX`] bytes: a record is a 56-byte header (magic, key, version, flags, mesher version, kind,
//! payload length, payload checksum, the seven content versions the version was made from) and the payload (a zstd frame of: quads, skirt counts, surface, run-length coded
//! occupancy and light plane; a kind-1 record is an *alias*: 16 bytes that point at the payload of an earlier record of the same mesh, so a section meshed again for another
//! neighbourhood into the same mesh costs 72 bytes, not a copy). The index (key -> its newest [`MAX_PER_KEY`] records, one per version) is built at open by reading the
//! headers only: a revisit finds the record of whichever state the section was in, not only the last one written. A torn tail ends the scan of its pack. **Budget**: when the
//! packs are over it, the oldest pack file goes (its keys leave the index). The budget is a share of `lod_cache_mb` (the store gets the rest,
//! `LodStore::reserve`). A hit never trusts the index alone: the payload checksum is checked, a bad record is a miss.
//!
//! `MC_LOD_MESH_CACHE=0` switches the cache off (A/B).

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use mc_lod::mesh::{SectionMesh, Surface, LIGHT_CELLS, OCC_WORDS};
use mc_lod::SectionKey;

/// Bump with every change of the mesher (`mc_lod::mesh`), of the quad layout or of what `lod_render::mesh_job` puts into a mesh: older records are then ignored.
pub const MESHER_VERSION: u8 = 2; // 2: F3 column meshes for levels >= 3 (an MC_LOD_COLUMNS=0 A/B needs a fresh cache folder)

/// zstd level of the payloads (written by the mesh workers: the fast level; quads, the light plane and the occupancy shrink to a third or less).
const ZSTD_LEVEL: i32 = 1;
/// The most an uncompressed payload can be (a section's quads cap plus its side data): a bigger frame is corrupt.
const MAX_RAW: usize = 64 << 20;

/// Open read handles kept (the oldest pack's goes past this; a handle is opened again on the next hit).
const MAX_READERS: usize = 64;

/// A pack file is closed at this size.
pub const PACK_MAX: u64 = 16 << 20;

const MAGIC: u32 = 0x4D53_4832;
const HEADER: usize = 56;
/// Records kept per section key (one per content version of its neighbourhood; the oldest goes).
pub const MAX_PER_KEY: usize = 4;
/// A record whose payload is the 16-byte pointer to the payload of an earlier record.
const KIND_ALIAS: u8 = 1;
const ALIAS_LEN: usize = 16;
/// The seven content versions a mesh was made from: the section's own, then its six neighbours' (0: absent).
pub type Parts = [u32; 7];

/// A checksum of everything in a mesh that reaches the renderer (quads, skirts, surface, occupancy, light plane): two meshes with the same sum are not sent twice.
pub fn mesh_sum(m: &SectionMesh) -> u32 {
    const P: u64 = 0x0000_0100_0000_01B3;
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    let mut put = |w: u64| h = (h ^ w).wrapping_mul(P);
    put(m.solid.len() as u64 | (m.water.len() as u64) << 32);
    put(u64::from(m.skirts[0]) | u64::from(m.skirts[1]) << 16 | u64::from(m.skirts[2]) << 32 | u64::from(m.skirts[3]) << 48);
    for q in m.solid.iter().chain(&m.water) {
        put(u64::from(q[0]) << 32 | u64::from(q[1]));
    }
    if let Some(s) = &m.surface {
        put(1);
        for c in s.biome.as_chunks::<8>().0 {
            put(u64::from_le_bytes(*c));
        }
        for w in s.mask {
            put(u64::from(w));
        }
    }
    if let Some(o) = &m.occupancy {
        put(2);
        for w in o.iter() {
            put(u64::from(*w));
        }
    }
    if let Some(l) = &m.light {
        put(3);
        let (words, rest) = l.as_chunks::<8>();
        for c in words {
            put(u64::from_le_bytes(*c));
        }
        for b in rest {
            put(u64::from(*b));
        }
    }
    (h ^ (h >> 32)) as u32
}

/// Whether the cache is on (`MC_LOD_MESH_CACHE=0` is off).
pub fn enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_MESH_CACHE").ok().as_deref() != Some("0"))
}

/// The share of the LOD cache budget (bytes) the mesh cache gets: a quarter.
pub fn share_of(total: u64) -> u64 {
    total / 4
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    version: u32,
    flags: u8,
    parts: Parts,
    pack: u32,
    /// Offset of the payload in the pack.
    off: u64,
    len: u32,
    sum: u32,
}

/// Reads `buf.len()` bytes at `off` without moving a file cursor (many workers read one handle).
fn read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(f, buf, off)
    }
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < buf.len() {
            let n = std::os::windows::fs::FileExt::seek_read(f, &mut buf[done..], off + done as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Inner {
    /// Open read handles of the packs (an open per hit costs more than the read: virus scanners look at every open on Windows).
    readers: HashMap<u32, Arc<File>>,
    index: HashMap<u64, Vec<Entry>>,
    /// Pack id -> its length in bytes.
    packs: BTreeMap<u32, u64>,
    cur: Option<(u32, File)>,
    total: u64,
    /// A write (or the creation of a pack) failed: nothing more is written this session (a full disk would otherwise leave one empty pack file per put).
    write_failed: bool,
}

/// Counters (debug line, tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshCacheStats {
    pub hits: u64,
    pub misses: u64,
    /// A record of the key was there, for another version or option set (or its payload was bad).
    pub stale: u64,
    /// Of the stale: the section's own content differed from the newest record of the key / only a neighbour's did / only the options did.
    pub stale_own: u64,
    pub stale_nb: u64,
    pub stale_flags: u64,
    pub puts: u64,
    /// Puts that wrote an alias (the same mesh as an earlier record of the key) or nothing at all (the record was there already).
    pub aliases: u64,
    pub bytes: u64,
    pub entries: u64,
}

pub struct MeshCache {
    dir: PathBuf,
    budget: AtomicU64,
    inner: Mutex<Inner>,
    hits: AtomicU64,
    misses: AtomicU64,
    stale: AtomicU64,
    stale_own: AtomicU64,
    stale_nb: AtomicU64,
    stale_flags: AtomicU64,
    puts: AtomicU64,
    aliases: AtomicU64,
    /// Tests: every pack write fails.
    #[cfg(test)]
    fail_writes: AtomicBool,
}

fn pack_path(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("pack-{id}.msh"))
}

fn fx(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in bytes {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h
}

impl MeshCache {
    /// Opens (creating) the cache in `dir` on the calling thread. `budget` 0 = nothing is kept (every `put` is dropped).
    #[cfg(test)]
    pub fn open_sync(dir: &Path, budget: u64) -> MeshCache {
        let c = MeshCache::empty(dir, budget);
        {
            let mut g = c.lock();
            c.scan(&mut g);
        }
        c
    }

    /// Opens it with the scan on a background thread: a `get` / `put` of a mesh worker waits for the scan (the frame thread never calls them).
    pub fn open(dir: &Path, budget: u64) -> Arc<MeshCache> {
        let c = Arc::new(MeshCache::empty(dir, budget));
        let (c2, (tx, rx)) = (c.clone(), std::sync::mpsc::channel::<()>());
        let spawned = std::thread::Builder::new().name("lod-mesh-cache".into()).spawn(move || {
            let mut g = c2.lock();
            let _ = tx.send(());
            c2.scan(&mut g);
        });
        if spawned.is_ok() {
            let _ = rx.recv(); // (the scan thread holds the lock before this returns: a later `get` waits for it)
        }
        c
    }

    fn empty(dir: &Path, budget: u64) -> MeshCache {
        MeshCache { dir: dir.to_path_buf(), budget: budget.into(), inner: Mutex::new(Inner::default()), hits: 0.into(), misses: 0.into(), stale: 0.into(), stale_own: 0.into(), stale_nb: 0.into(), stale_flags: 0.into(), puts: 0.into(), aliases: 0.into(), #[cfg(test)] fail_writes: AtomicBool::new(false) }
    }

    fn budget(&self) -> u64 {
        self.budget.load(Ordering::Relaxed)
    }

    /// A live change of the budget (the `lod_cache_mb` setting): the oldest packs go at once when the packs are over the new one.
    pub fn set_budget(&self, bytes: u64) {
        self.budget.store(bytes, Ordering::Relaxed);
        let mut g = self.lock();
        self.trim(&mut g);
    }

    fn write_rec(&self, f: &mut File, rec: &[u8]) -> io::Result<()> {
        #[cfg(test)]
        if self.fail_writes.load(Ordering::Relaxed) {
            return Err(io::Error::other("injected"));
        }
        f.write_all(rec)
    }

    /// Takes the records that point at the payload `(pack, off)` of `key` out of the index (the payload did not read, checksum or decode: the next `put` writes it again).
    fn forget(&self, key: SectionKey, pack: u32, off: u64) {
        let mut g = self.lock();
        if let Some(v) = g.index.get_mut(&key.raw()) {
            v.retain(|x| !(x.pack == pack && x.off == off));
            if v.is_empty() {
                g.index.remove(&key.raw());
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn scan(&self, g: &mut Inner) {
        let _ = fs::create_dir_all(&self.dir);
        let mut ids: Vec<u32> = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for f in rd.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if let Some(n) = name.strip_prefix("pack-").and_then(|s| s.strip_suffix(".msh")).and_then(|s| s.parse::<u32>().ok()) {
                    ids.push(n);
                } else if name.ends_with(".tmp") {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        ids.sort_unstable();
        for id in ids {
            let path = pack_path(&self.dir, id);
            let Ok(file) = File::open(&path) else { continue };
            let len = file.metadata().map_or(0, |m| m.len());
            let valid = scan_pack(file, len, id, &mut g.index, &g.packs);
            if valid == 0 {
                // (an empty pack: a failed write of an older session left it; nothing in it)
                let _ = fs::remove_file(&path);
                continue;
            }
            // (a pack with a torn tail is cut back to its valid records, so appending to it later keeps the file readable)
            if valid < len {
                if let Ok(f) = OpenOptions::new().write(true).open(&path) {
                    let _ = f.set_len(valid);
                }
            }
            g.packs.insert(id, valid);
            g.total += valid;
        }
        // (this session appends to the newest pack while it has room: one pack per join would pile up hundreds of small files)
        if let Some((&id, &len)) = g.packs.iter().next_back() {
            if len < PACK_MAX {
                if let Ok(f) = OpenOptions::new().append(true).open(pack_path(&self.dir, id)) {
                    g.cur = Some((id, f));
                }
            }
        }
        self.trim(g);
    }

    /// Deletes the oldest packs until the total is within the budget (the pack being written is kept).
    fn trim(&self, g: &mut Inner) {
        while g.total > self.budget() && g.packs.len() > 1 {
            let cur = g.cur.as_ref().map(|c| c.0);
            let Some((&oldest, &len)) = g.packs.iter().find(|(id, _)| Some(**id) != cur) else { break };
            g.readers.remove(&oldest);
            let _ = fs::remove_file(pack_path(&self.dir, oldest));
            g.packs.remove(&oldest);
            g.total = g.total.saturating_sub(len);
            g.index.retain(|_, v| {
                v.retain(|e| e.pack != oldest);
                !v.is_empty()
            });
        }
        if self.budget() == 0 {
            // (nothing may be kept: the last pack goes too)
            let ids: Vec<u32> = g.packs.keys().copied().collect();
            for id in ids {
                let _ = fs::remove_file(pack_path(&self.dir, id));
            }
            g.packs.clear();
            g.readers.clear();
            g.index.clear();
            g.cur = None;
            g.total = 0;
        }
    }

    /// [`MeshCache::get_with`] without the parts (tests).
    #[cfg(test)]
    pub fn get(&self, key: SectionKey, version: u32, flags: u8) -> Option<SectionMesh> {
        self.get_with(key, version, flags, &[version; 7])
    }

    /// [`MeshCache::put_with`] without the parts (tests).
    #[cfg(test)]
    pub fn put(&self, key: SectionKey, version: u32, flags: u8, mesh: &SectionMesh) {
        self.put_with(key, version, flags, [version; 7], mesh)
    }

    /// The mesh kept for `key` when it was made for exactly this `version` and option `flags` (any of the key's kept records); `None` otherwise (nothing kept, other
    /// versions only, a bad record). `parts` only tell the counters why a record of the key did not match.
    pub fn get_with(&self, key: SectionKey, version: u32, flags: u8, parts: &Parts) -> Option<SectionMesh> {
        let (e, file) = {
            let mut g = self.lock();
            let Some(list) = g.index.get(&key.raw()) else {
                self.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            };
            let Some(e) = list.iter().rev().find(|e| e.version == version && e.flags == flags && e.parts == *parts).copied() else {
                self.stale.fetch_add(1, Ordering::Relaxed);
                let newest = list.last().expect("a listed key has a record");
                let why = if newest.flags != flags && newest.parts == *parts {
                    &self.stale_flags
                } else if newest.parts[0] != parts[0] {
                    &self.stale_own
                } else {
                    &self.stale_nb
                };
                why.fetch_add(1, Ordering::Relaxed);
                return None;
            };
            let file = match g.readers.get(&e.pack) {
                Some(f) => Some(f.clone()),
                None => File::open(pack_path(&self.dir, e.pack)).ok().map(|f| {
                    let f = Arc::new(f);
                    g.readers.insert(e.pack, f.clone());
                    while g.readers.len() > MAX_READERS {
                        let Some(old) = g.readers.keys().copied().filter(|id| *id != e.pack).min() else { break };
                        g.readers.remove(&old);
                    }
                    f
                }),
            };
            (e, file)
        };
        let mesh = (|| -> Option<SectionMesh> {
            let f = file?;
            if e.len as usize > MAX_RAW {
                return None;
            }
            let mut buf = vec![0u8; e.len as usize];
            read_at(&f, &mut buf, e.off).ok()?;
            if fx(&buf) != e.sum {
                return None;
            }
            // (the frame header says how big the payload is: a buffer of that size, not MAX_RAW committed per hit; a frame without it, or a bigger one, is corrupt)
            let raw = usize::try_from(zstd::zstd_safe::get_frame_content_size(&buf).ok().flatten()?).ok().filter(|n| *n <= MAX_RAW)?;
            decode(&zstd::bulk::decompress(&buf, raw).ok()?)
        })();
        match mesh {
            Some(m) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(m)
            }
            None => {
                self.stale.fetch_add(1, Ordering::Relaxed);
                self.forget(key, e.pack, e.off);
                None
            }
        }
    }

    /// Keeps the mesh of `key` made for `version` and `flags`, next to the other kept versions of the key (the oldest of [`MAX_PER_KEY`] goes). A mesh equal to one the key
    /// has already (a neighbour changed where the mesh does not read) is not stored again: a 72-byte alias record points at the payload.
    pub fn put_with(&self, key: SectionKey, version: u32, flags: u8, parts: Parts, mesh: &SectionMesh) {
        if self.budget() == 0 {
            return;
        }
        let payload = match zstd::bulk::compress(&encode(mesh), ZSTD_LEVEL) {
            Ok(p) => p,
            Err(_) => return,
        };
        let sum = fx(&payload);
        let mut g = self.lock();
        if g.write_failed {
            return;
        }
        let same = g.index.get(&key.raw()).and_then(|v| v.iter().rev().find(|e| e.sum == sum && e.len as usize == payload.len()).copied());
        let alias = match same {
            Some(e) if e.version == version && e.flags == flags => {
                self.aliases.fetch_add(1, Ordering::Relaxed);
                return; // (the record is there)
            }
            other => other,
        };
        let mut rec = Vec::with_capacity(HEADER + payload.len());
        rec.extend_from_slice(&MAGIC.to_le_bytes());
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&version.to_le_bytes());
        rec.push(flags);
        rec.push(MESHER_VERSION);
        rec.push(if alias.is_some() { KIND_ALIAS } else { 0 });
        rec.push(0);
        let body_len = if alias.is_some() { ALIAS_LEN } else { payload.len() };
        rec.extend_from_slice(&(body_len as u32).to_le_bytes());
        rec.extend_from_slice(&sum.to_le_bytes());
        for p in parts {
            rec.extend_from_slice(&p.to_le_bytes());
        }
        match &alias {
            Some(t) => {
                rec.extend_from_slice(&t.pack.to_le_bytes());
                rec.extend_from_slice(&t.off.to_le_bytes());
                rec.extend_from_slice(&t.len.to_le_bytes());
            }
            None => rec.extend_from_slice(&payload),
        }
        let full = g.cur.as_ref().is_none_or(|(id, _)| g.packs.get(id).copied().unwrap_or(0) >= PACK_MAX);
        if full {
            let id = g.packs.keys().next_back().map_or(0, |n| n + 1);
            let Ok(f) = OpenOptions::new().create(true).append(true).open(pack_path(&self.dir, id)) else {
                g.write_failed = true;
                return;
            };
            g.packs.insert(id, 0);
            g.cur = Some((id, f));
        }
        let id = g.cur.as_ref().map(|c| c.0).expect("a pack is open");
        let wrote = {
            let f = &mut g.cur.as_mut().expect("a pack is open").1;
            self.write_rec(f, &rec).is_ok()
        };
        if !wrote {
            g.write_failed = true;
            g.cur = None; // (the handle closes before the file goes)
            if g.packs.get(&id).copied().unwrap_or(0) == 0 {
                g.packs.remove(&id);
                g.readers.remove(&id);
                let _ = fs::remove_file(pack_path(&self.dir, id));
            }
            return;
        }
        let start = g.packs.get(&id).copied().unwrap_or(0);
        g.packs.insert(id, start + rec.len() as u64);
        g.total += rec.len() as u64;
        let e = match alias {
            Some(t) => Entry { version, flags, parts, pack: t.pack, off: t.off, len: t.len, sum },
            None => Entry { version, flags, parts, pack: id, off: start + HEADER as u64, len: payload.len() as u32, sum },
        };
        add_entry(&mut g.index, key.raw(), e);
        if alias.is_some() {
            self.aliases.fetch_add(1, Ordering::Relaxed);
        }
        self.puts.fetch_add(1, Ordering::Relaxed);
        if g.total > self.budget() {
            self.trim(&mut g);
        }
    }

    /// Tests: stores `payload` as the (already compressed) record of `key` for `version`, flags 0.
    #[cfg(test)]
    fn put_raw_for_test(&self, key: SectionKey, version: u32, payload: &[u8]) {
        let mut g = self.lock();
        let mut rec = Vec::new();
        rec.extend_from_slice(&MAGIC.to_le_bytes());
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&version.to_le_bytes());
        rec.extend_from_slice(&[0, MESHER_VERSION, 0, 0]);
        rec.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        rec.extend_from_slice(&fx(payload).to_le_bytes());
        for _ in 0..7 {
            rec.extend_from_slice(&version.to_le_bytes());
        }
        rec.extend_from_slice(payload);
        let id = g.cur.as_ref().map(|c| c.0).unwrap_or_else(|| {
            let f = OpenOptions::new().create(true).append(true).open(pack_path(&self.dir, 0)).unwrap();
            g.cur = Some((0, f));
            g.packs.entry(0).or_insert(0);
            0
        });
        g.cur.as_mut().unwrap().1.write_all(&rec).unwrap();
        let start = g.packs.get(&id).copied().unwrap_or(0);
        g.packs.insert(id, start + rec.len() as u64);
        let e = Entry { version, flags: 0, parts: [version; 7], pack: id, off: start + HEADER as u64, len: payload.len() as u32, sum: fx(payload) };
        add_entry(&mut g.index, key.raw(), e);
    }

    pub fn stats(&self) -> MeshCacheStats {
        let g = self.lock();
        MeshCacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            stale: self.stale.load(Ordering::Relaxed),
            stale_own: self.stale_own.load(Ordering::Relaxed),
            stale_nb: self.stale_nb.load(Ordering::Relaxed),
            stale_flags: self.stale_flags.load(Ordering::Relaxed),
            puts: self.puts.load(Ordering::Relaxed),
            aliases: self.aliases.load(Ordering::Relaxed),
            bytes: g.total,
            entries: g.index.values().map(|v| v.len() as u64).sum(),
        }
    }
}

/// Adds a record to a key's list: the same version and options replace the older one, and the list keeps the newest [`MAX_PER_KEY`].
fn add_entry(index: &mut HashMap<u64, Vec<Entry>>, key: u64, e: Entry) {
    let v = index.entry(key).or_default();
    if let Some(p) = v.iter().position(|x| x.version == e.version && x.flags == e.flags) {
        v.remove(p);
    }
    v.push(e);
    if v.len() > MAX_PER_KEY {
        v.remove(0);
    }
}

/// Reads the headers of one pack into `index`; returns the length of the valid prefix. `packs`: the packs scanned before this one and their valid lengths (an alias
/// record is only believed when the payload it points at is in one of them or earlier in this one).
fn scan_pack(file: File, len: u64, id: u32, index: &mut HashMap<u64, Vec<Entry>>, packs: &BTreeMap<u32, u64>) -> u64 {
    let mut r = io::BufReader::with_capacity(64 << 10, file);
    let mut pos = 0u64;
    let mut h = [0u8; HEADER];
    while pos + HEADER as u64 <= len {
        if r.read_exact(&mut h).is_err() {
            break;
        }
        let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        if u32_at(&h, 0) != MAGIC {
            break;
        }
        let plen = u32_at(&h, 20);
        if pos + HEADER as u64 + u64::from(plen) > len {
            break;
        }
        let key = u64::from_le_bytes([h[4], h[5], h[6], h[7], h[8], h[9], h[10], h[11]]);
        let mut parts = [0u32; 7];
        for (i, p) in parts.iter_mut().enumerate() {
            *p = u32_at(&h, 28 + 4 * i);
        }
        let (version, flags, sum) = (u32_at(&h, 12), h[16], u32_at(&h, 24));
        let mut skipped = i64::from(plen);
        if h[17] == MESHER_VERSION {
            if h[18] == KIND_ALIAS {
                let mut b = [0u8; ALIAS_LEN];
                if plen as usize != ALIAS_LEN || r.read_exact(&mut b).is_err() {
                    break;
                }
                skipped = 0;
                let (tp, toff, tlen) = (u32_at(&b, 0), u64::from_le_bytes([b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11]]), u32_at(&b, 12));
                let target_valid = if tp == id { pos } else { packs.get(&tp).copied().unwrap_or(0) };
                if toff + u64::from(tlen) <= target_valid {
                    add_entry(index, key, Entry { version, flags, parts, pack: tp, off: toff, len: tlen, sum });
                }
            } else {
                add_entry(index, key, Entry { version, flags, parts, pack: id, off: pos + HEADER as u64, len: plen, sum });
            }
        }
        if r.seek_relative(skipped).is_err() {
            break;
        }
        pos += HEADER as u64 + u64::from(plen);
    }
    pos
}

fn put_rle(out: &mut Vec<u8>, data: &[u8]) {
    let mark = out.len();
    out.extend_from_slice(&[0; 4]);
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut n = 1;
        while i + n < data.len() && data[i + n] == b && n < 0xFFFF {
            n += 1;
        }
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.push(b);
        i += n;
    }
    let l = (out.len() - mark - 4) as u32;
    out[mark..mark + 4].copy_from_slice(&l.to_le_bytes());
}

fn get_rle(inp: &mut &[u8], expect: usize) -> Option<Vec<u8>> {
    let l = u32::from_le_bytes(inp.get(..4)?.try_into().ok()?) as usize;
    let body = inp.get(4..4 + l)?;
    let mut out = Vec::with_capacity(expect);
    let (runs, rest) = body.as_chunks::<3>();
    for c in runs {
        let n = u16::from_le_bytes([c[0], c[1]]) as usize;
        out.resize(out.len() + n, c[2]);
        if out.len() > expect {
            return None;
        }
    }
    if out.len() != expect || !rest.is_empty() {
        return None;
    }
    *inp = &inp[4 + l..];
    Some(out)
}

fn encode(m: &SectionMesh) -> Vec<u8> {
    let mut o = Vec::with_capacity((m.solid.len() + m.water.len()) * 8 + 64);
    o.extend_from_slice(&(m.solid.len() as u32).to_le_bytes());
    o.extend_from_slice(&(m.water.len() as u32).to_le_bytes());
    for s in m.skirts {
        o.extend_from_slice(&s.to_le_bytes());
    }
    for q in m.solid.iter().chain(&m.water) {
        o.extend_from_slice(&q[0].to_le_bytes());
        o.extend_from_slice(&q[1].to_le_bytes());
    }
    match &m.surface {
        Some(s) => {
            o.push(1);
            o.extend_from_slice(&s.biome);
            for w in s.mask {
                o.extend_from_slice(&w.to_le_bytes());
            }
        }
        None => o.push(0),
    }
    match &m.occupancy {
        Some(w) => {
            o.push(1);
            let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
            put_rle(&mut o, &bytes);
        }
        None => o.push(0),
    }
    match &m.light {
        Some(l) => {
            o.push(1);
            put_rle(&mut o, &l[..]);
        }
        None => o.push(0),
    }
    o
}

fn decode(mut b: &[u8]) -> Option<SectionMesh> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let s = b.get(..n)?;
        *b = &b[n..];
        Some(s)
    }
    let u32_of = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    let ns = u32_of(take(&mut b, 4)?) as usize;
    let nw = u32_of(take(&mut b, 4)?) as usize;
    let mut m = SectionMesh::default();
    for sk in m.skirts.iter_mut() {
        let s = take(&mut b, 2)?;
        *sk = u16::from_le_bytes([s[0], s[1]]);
    }
    if ns.checked_add(nw)?.checked_mul(8)? > b.len() {
        return None;
    }
    let quads = |n: usize, v: &mut Vec<[u32; 2]>, b: &mut &[u8]| -> Option<()> {
        v.reserve(n);
        for _ in 0..n {
            let s = take(b, 8)?;
            v.push([u32_of(&s[..4]), u32_of(&s[4..])]);
        }
        Some(())
    };
    quads(ns, &mut m.solid, &mut b)?;
    quads(nw, &mut m.water, &mut b)?;
    if take(&mut b, 1)?[0] == 1 {
        let mut s = Box::new(Surface { biome: [0; 1024], mask: [0; 32] });
        s.biome.copy_from_slice(take(&mut b, 1024)?);
        for w in s.mask.iter_mut() {
            *w = u32_of(take(&mut b, 4)?);
        }
        m.surface = Some(s);
    }
    if take(&mut b, 1)?[0] == 1 {
        let bytes = get_rle(&mut b, OCC_WORDS * 4)?;
        let mut w = Box::new([0u32; OCC_WORDS]);
        for (i, c) in bytes.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_le_bytes(*c);
        }
        m.occupancy = Some(w);
    }
    if take(&mut b, 1)?[0] == 1 {
        let bytes = get_rle(&mut b, LIGHT_CELLS)?;
        let mut l = Box::new([0u8; LIGHT_CELLS]);
        l.copy_from_slice(&bytes);
        m.light = Some(l);
    }
    if !b.is_empty() {
        return None;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: i32) -> SectionKey {
        SectionKey::new(0, 1, x, 2, -3)
    }

    fn mesh(n: u32) -> SectionMesh {
        let mut m = SectionMesh::default();
        for i in 0..n {
            m.solid.push([i * 7 + 1, i ^ 0x55AA]);
        }
        m.water.push([9, 8]);
        m.skirts = [1, 2, 3, 4];
        m
    }

    /// Quads zstd cannot shrink (a xorshift stream), for the budget test.
    fn noise(n: u32) -> SectionMesh {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut m = SectionMesh::default();
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            m.solid.push([x as u32, (x >> 32) as u32]);
        }
        m
    }

    fn full_mesh() -> SectionMesh {
        let mut m = mesh(40);
        let mut s = Box::new(Surface { biome: [0; 1024], mask: [0; 32] });
        s.biome[5] = 7;
        s.mask[3] = 0xF0F0;
        m.surface = Some(s);
        let mut occ = Box::new([0u32; OCC_WORDS]);
        occ[0] = 0xDEAD_BEEF;
        occ[OCC_WORDS - 1] = 1;
        m.occupancy = Some(occ);
        let mut light = Box::new([0xF0u8; LIGHT_CELLS]);
        light[17] = 3;
        light[LIGHT_CELLS - 1] = 0xFF;
        m.light = Some(light);
        m
    }

    #[test]
    fn a_cache_hit_returns_the_same_quads_and_side_data() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        let m = full_mesh();
        c.put(key(1), 77, 5, &m);
        assert_eq!(c.get(key(1), 77, 5), Some(m.clone()));
        // (an empty mesh is kept too: a revisit of an empty section is a hit)
        c.put(key(2), 1, 0, &SectionMesh::default());
        assert_eq!(c.get(key(2), 1, 0), Some(SectionMesh::default()));
        let s = c.stats();
        assert_eq!((s.hits, s.puts, s.entries), (2, 2, 2));
    }

    #[test]
    fn the_mesh_sum_follows_every_part_of_a_mesh() {
        let a = full_mesh();
        assert_eq!(mesh_sum(&a), mesh_sum(&a.clone()));
        let mut b = a.clone();
        b.solid[3][1] ^= 1;
        assert_ne!(mesh_sum(&a), mesh_sum(&b), "a quad");
        let mut b = a.clone();
        b.light.as_mut().unwrap()[LIGHT_CELLS - 1] = 0;
        assert_ne!(mesh_sum(&a), mesh_sum(&b), "the last light cell");
        let mut b = a.clone();
        b.occupancy = None;
        assert_ne!(mesh_sum(&a), mesh_sum(&b), "the occupancy");
        let mut b = a.clone();
        b.skirts[2] += 1;
        assert_ne!(mesh_sum(&a), mesh_sum(&b), "a skirt count");
        let mut b = a.clone();
        b.surface.as_mut().unwrap().biome[1023] = 9;
        assert_ne!(mesh_sum(&a), mesh_sum(&b), "the biome map");
        assert_ne!(mesh_sum(&SectionMesh::default()), mesh_sum(&a));
    }

    #[test]
    fn a_stale_version_or_other_options_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put(key(1), 77, 5, &mesh(3));
        assert_eq!(c.get(key(1), 78, 5), None, "another version");
        assert_eq!(c.get(key(1), 77, 4), None, "another option set");
        assert_eq!(c.get(key(9), 77, 5), None, "another key");
        assert_eq!(c.stats().stale, 2);
        // (a newer put of another version is kept beside the first: a revisit finds the state the section is in, not only the last one written)
        c.put(key(1), 78, 5, &mesh(4));
        assert_eq!(c.get(key(1), 78, 5).map(|m| m.solid.len()), Some(4));
        assert_eq!(c.get(key(1), 77, 5).map(|m| m.solid.len()), Some(3));
    }

    #[test]
    fn the_newest_versions_of_a_key_are_kept_and_an_equal_mesh_is_an_alias() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        let big = mesh(500);
        c.put(key(1), 1, 0, &big);
        let one = c.stats().bytes;
        // (the neighbourhood changed, the mesh did not: a 72-byte record, no copy; the same version again writes nothing)
        c.put(key(1), 2, 0, &big);
        c.put(key(1), 2, 0, &big);
        let s = c.stats();
        assert_eq!((s.puts, s.aliases, s.bytes), (2, 2, one + (HEADER + ALIAS_LEN) as u64));
        assert_eq!(c.get(key(1), 1, 0), Some(big.clone()));
        assert_eq!(c.get(key(1), 2, 0), Some(big.clone()));
        // (it all survives a reopen: the alias points into the pack it was scanned from)
        drop(c);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        assert_eq!(c.get(key(1), 2, 0), Some(big.clone()));
        assert_eq!(c.stats().entries, 2);
        // (the list of a key is capped: the oldest version goes)
        for v in 3..3 + MAX_PER_KEY as u32 {
            c.put(key(1), v, 0, &mesh(v));
        }
        assert_eq!(c.get(key(1), 1, 0), None);
        assert_eq!(c.get(key(1), 2, 0), None);
        assert!(c.get(key(1), 3 + MAX_PER_KEY as u32 - 1, 0).is_some());
        assert_eq!(c.stats().entries, MAX_PER_KEY as u64);
    }

    #[test]
    fn the_counters_say_why_a_record_did_not_match() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put_with(key(1), 10, 0, [1, 2, 3, 4, 5, 6, 7], &mesh(3));
        assert_eq!(c.get_with(key(1), 11, 0, &[9, 2, 3, 4, 5, 6, 7]), None, "own changed");
        assert_eq!(c.get_with(key(1), 12, 0, &[1, 2, 3, 4, 5, 6, 8]), None, "a neighbour changed");
        assert_eq!(c.get_with(key(1), 10, 1, &[1, 2, 3, 4, 5, 6, 7]), None, "options");
        let s = c.stats();
        assert_eq!((s.stale, s.stale_own, s.stale_nb, s.stale_flags), (3, 1, 1, 1));
    }

    #[test]
    fn a_key_whose_pack_went_is_stored_again() {
        let d = tempfile::tempdir().unwrap();
        let big = noise(200_000);
        let c = MeshCache::open_sync(d.path(), 2 * PACK_MAX);
        c.put(key(1), 1, 0, &big);
        for i in 10..30 {
            c.put(key(i), 1, 0, &big); // (fills packs; the first pack goes)
        }
        c.put(key(1), 2, 0, &big); // (key 1 is gone, so this is a full record, not an alias)
        drop(c);
        let c = MeshCache::open_sync(d.path(), 2 * PACK_MAX);
        assert_eq!(c.get(key(1), 2, 0), Some(big));
    }

    #[test]
    fn the_cache_survives_a_reopen_and_ignores_a_torn_tail() {
        let d = tempfile::tempdir().unwrap();
        {
            let c = MeshCache::open_sync(d.path(), 1 << 30);
            c.put(key(1), 1, 0, &mesh(10));
            c.put(key(2), 2, 0, &mesh(20));
        }
        // (a crash mid-write: half a record at the end)
        let p = pack_path(d.path(), 0);
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(&MAGIC.to_le_bytes()).unwrap();
        f.write_all(&[1, 2, 3, 4, 5]).unwrap();
        drop(f);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        assert_eq!(c.get(key(1), 1, 0).map(|m| m.solid.len()), Some(10));
        assert_eq!(c.get(key(2), 2, 0).map(|m| m.solid.len()), Some(20));
        // (and it can be appended to, the torn bytes are gone)
        c.put(key(3), 3, 0, &mesh(5));
        drop(c);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        assert_eq!(c.get(key(3), 3, 0).map(|m| m.solid.len()), Some(5));
        assert_eq!(c.stats().entries, 3);
    }

    #[test]
    fn a_corrupt_payload_is_a_miss() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put(key(1), 1, 0, &mesh(10));
        let p = pack_path(d.path(), 0);
        let mut bytes = fs::read(&p).unwrap();
        let n = bytes.len();
        bytes[n - 3] ^= 0xFF;
        fs::write(&p, bytes).unwrap();
        assert_eq!(c.get(key(1), 1, 0), None);
    }

    #[test]
    fn the_budget_deletes_the_oldest_packs_and_their_keys() {
        let d = tempfile::tempdir().unwrap();
        // (a pack closes at PACK_MAX: fill three packs with big meshes under a budget of two)
        let big = noise(200_000); // 1.6 MB of quads, incompressible
        let c = MeshCache::open_sync(d.path(), 2 * PACK_MAX);
        for i in 0..30 {
            c.put(key(i), 1, 0, &big);
        }
        let s = c.stats();
        assert!(s.bytes <= 2 * PACK_MAX + (2 << 20), "within the budget (plus the pack being written): {}", s.bytes);
        assert_eq!(c.get(key(0), 1, 0), None, "the oldest went");
        assert!(c.get(key(29), 1, 0).is_some(), "the newest stays");
        let on_disk: u64 = fs::read_dir(d.path()).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
        assert_eq!(on_disk, s.bytes);
    }

    #[test]
    fn a_zero_budget_keeps_nothing() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 0);
        c.put(key(1), 1, 0, &mesh(3));
        assert_eq!(c.get(key(1), 1, 0), None);
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_background_open_serves_the_same_entries() {
        let d = tempfile::tempdir().unwrap();
        MeshCache::open_sync(d.path(), 1 << 30).put(key(1), 1, 0, &mesh(3));
        let c = MeshCache::open(d.path(), 1 << 30);
        assert_eq!(c.get(key(1), 1, 0).map(|m| m.solid.len()), Some(3));
    }

    fn pack_files(d: &Path) -> usize {
        fs::read_dir(d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("pack-")).count()
    }

    #[test]
    fn a_failing_write_leaves_no_pile_of_empty_packs() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.fail_writes.store(true, Ordering::Relaxed);
        for i in 0..50 {
            c.put(key(i), 1, 0, &mesh(10));
        }
        assert!(pack_files(d.path()) <= 1, "{} pack files", pack_files(d.path()));
        assert_eq!(c.stats().puts, 0);
        assert_eq!(c.get(key(0), 1, 0), None);
        // (an empty pack an older session left is deleted by the next open)
        fs::write(pack_path(d.path(), 7), b"").unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        assert_eq!(pack_files(d.path()), 0);
        c.put(key(1), 1, 0, &mesh(3));
        assert!(c.get(key(1), 1, 0).is_some(), "writes work again in a new session");
    }

    #[test]
    fn a_damaged_record_is_replaced_by_the_next_put() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put(key(1), 1, 0, &mesh(10));
        let p = pack_path(d.path(), 0);
        let mut bytes = fs::read(&p).unwrap();
        let n = bytes.len();
        bytes[n - 3] ^= 0xFF;
        fs::write(&p, bytes).unwrap();
        assert_eq!(c.get(key(1), 1, 0), None);
        assert_eq!(c.stats().entries, 0, "the bad record left the index");
        c.put(key(1), 1, 0, &mesh(10));
        assert_eq!(c.get(key(1), 1, 0).map(|m| m.solid.len()), Some(10));
        // (and after a reopen the newer record wins over the damaged one)
        drop(c);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        assert_eq!(c.get(key(1), 1, 0).map(|m| m.solid.len()), Some(10));
    }

    #[test]
    fn reopening_appends_to_the_newest_pack() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..3 {
            let c = MeshCache::open_sync(d.path(), 1 << 30);
            c.put(key(i), 1, 0, &mesh(10));
        }
        assert_eq!(pack_files(d.path()), 1);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        for i in 0..3 {
            assert!(c.get(key(i), 1, 0).is_some());
        }
    }

    #[test]
    fn a_record_made_from_other_parts_is_a_miss_even_with_the_same_version() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put_with(key(1), 5, 0, [1, 2, 3, 4, 5, 6, 7], &mesh(10));
        assert!(c.get_with(key(1), 5, 0, &[1, 2, 3, 4, 5, 6, 7]).is_some());
        assert_eq!(c.get_with(key(1), 5, 0, &[1, 2, 3, 4, 5, 6, 8]), None);
    }

    #[test]
    fn a_smaller_budget_trims_at_once() {
        let d = tempfile::tempdir().unwrap();
        let big = noise(200_000);
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        for i in 0..30 {
            c.put(key(i), 1, 0, &big);
        }
        let before = c.stats().bytes;
        c.set_budget(2 * PACK_MAX);
        let s = c.stats();
        assert!(s.bytes < before && s.bytes <= 2 * PACK_MAX + (2 << 20), "{} -> {}", before, s.bytes);
        assert_eq!(c.get(key(0), 1, 0), None, "the oldest went");
        assert!(c.get(key(29), 1, 0).is_some());
        c.set_budget(0);
        assert_eq!(pack_files(d.path()), 0);
    }

    #[test]
    fn a_frame_without_a_size_or_a_huge_one_is_a_miss() {
        let d = tempfile::tempdir().unwrap();
        let c = MeshCache::open_sync(d.path(), 1 << 30);
        c.put(key(1), 1, 0, &mesh(10));
        assert_eq!(c.get(key(1), 1, 0).map(|m| m.solid.len()), Some(10));
        // (a streamed frame has no content size: a record of one is corrupt, however good its checksum)
        let mut enc = zstd::stream::write::Encoder::new(Vec::new(), 1).unwrap();
        enc.include_contentsize(false).unwrap();
        enc.write_all(&encode(&mesh(10))).unwrap();
        let frame = enc.finish().unwrap();
        assert_eq!(zstd::zstd_safe::get_frame_content_size(&frame).ok().flatten(), None);
        c.put_raw_for_test(key(2), 2, &frame);
        assert_eq!(c.get(key(2), 2, 0), None);
    }
}
