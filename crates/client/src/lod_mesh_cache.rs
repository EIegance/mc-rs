//! PT22 L4 (LOD-PT22-KEEP; **not vanilla**, an extension of the distant terrain): the mesh disk cache. A section's mesh depends on the section, its six neighbours
//! and the mesher's options; `lod_render::mesh_job` already folds those into one content version. This cache keeps the finished meshes on disk under
//! `<lod cache folder>/meshes/`, keyed by (section key, that version, the option flags, [`MESHER_VERSION`]); a revisit reads the mesh instead of
//! making it again (the store still reads the section and its neighbours: the version needs them).
//!
//! **Format.** Append-only pack files `pack-<n>.msh` of at most [`PACK_MAX`] bytes: a record is a 28-byte header (magic, key, version, flags, mesher version,
//! compressed payload length, payload checksum) and the payload (a zstd frame of: quads, skirt counts, surface, run-length coded occupancy and light plane). The index (key -> newest record)
//! is built at open by reading the headers only; a later record of a key replaces an earlier one. A torn tail ends the scan of its pack. **Budget**: when the
//! packs are over it, the oldest pack file goes (its keys leave the index). The budget is a share of `lod_cache_mb` (the store gets the rest,
//! `LodStore::reserve`). A hit never trusts the index alone: the payload checksum is checked, a bad record is a miss.
//!
//! `MC_LOD_MESH_CACHE=0` switches the cache off (A/B).

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mc_lod::mesh::{SectionMesh, Surface, LIGHT_CELLS, OCC_WORDS};
use mc_lod::SectionKey;

/// Bump with every change of the mesher (`mc_lod::mesh`), of the quad layout or of what `lod_render::mesh_job` puts into a mesh: older records are then ignored.
pub const MESHER_VERSION: u8 = 1;

/// zstd level of the payloads (written by the mesh workers: the fast level; quads, the light plane and the occupancy shrink to a third or less).
const ZSTD_LEVEL: i32 = 1;
/// The most an uncompressed payload can be (a section's quads cap plus its side data): a bigger frame is corrupt.
const MAX_RAW: usize = 64 << 20;

/// A pack file is closed at this size.
pub const PACK_MAX: u64 = 16 << 20;

const MAGIC: u32 = 0x4D53_4831;
const HEADER: usize = 28;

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
        for c in s.biome.chunks_exact(8) {
            put(u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]));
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
    index: HashMap<u64, Entry>,
    /// Pack id -> its length in bytes.
    packs: BTreeMap<u32, u64>,
    cur: Option<(u32, File)>,
    total: u64,
}

/// Counters (debug line, tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshCacheStats {
    pub hits: u64,
    pub misses: u64,
    /// A record of the key was there, for another version or option set (or its payload was bad).
    pub stale: u64,
    pub puts: u64,
    pub bytes: u64,
    pub entries: u64,
}

pub struct MeshCache {
    dir: PathBuf,
    budget: u64,
    inner: Mutex<Inner>,
    hits: AtomicU64,
    misses: AtomicU64,
    stale: AtomicU64,
    puts: AtomicU64,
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
        MeshCache { dir: dir.to_path_buf(), budget, inner: Mutex::new(Inner::default()), hits: 0.into(), misses: 0.into(), stale: 0.into(), puts: 0.into() }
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
            let valid = scan_pack(file, len, id, &mut g.index);
            // (a pack with a torn tail is cut back to its valid records, so appending to it later keeps the file readable)
            if valid < len {
                if let Ok(f) = OpenOptions::new().write(true).open(&path) {
                    let _ = f.set_len(valid);
                }
            }
            g.packs.insert(id, valid);
            g.total += valid;
        }
        self.trim(g);
    }

    /// Deletes the oldest packs until the total is within the budget (the pack being written is kept).
    fn trim(&self, g: &mut Inner) {
        while g.total > self.budget && g.packs.len() > 1 {
            let cur = g.cur.as_ref().map(|c| c.0);
            let Some((&oldest, &len)) = g.packs.iter().find(|(id, _)| Some(**id) != cur) else { break };
            g.readers.remove(&oldest);
            let _ = fs::remove_file(pack_path(&self.dir, oldest));
            g.packs.remove(&oldest);
            g.total = g.total.saturating_sub(len);
            g.index.retain(|_, e| e.pack != oldest);
        }
        if self.budget == 0 {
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

    /// The mesh kept for `key` when it was made for exactly this `version` and option `flags`; `None` otherwise (nothing kept, another version, a bad record).
    pub fn get(&self, key: SectionKey, version: u32, flags: u8) -> Option<SectionMesh> {
        let (e, file) = {
            let mut g = self.lock();
            let Some(e) = g.index.get(&key.raw()).copied() else {
                self.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            };
            if e.version != version || e.flags != flags {
                self.stale.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            let file = match g.readers.get(&e.pack) {
                Some(f) => Some(f.clone()),
                None => File::open(pack_path(&self.dir, e.pack)).ok().map(|f| {
                    let f = Arc::new(f);
                    g.readers.insert(e.pack, f.clone());
                    f
                }),
            };
            (e, file)
        };
        let mesh = (|| -> Option<SectionMesh> {
            let f = file?;
            let mut buf = vec![0u8; e.len as usize];
            read_at(&f, &mut buf, e.off).ok()?;
            if fx(&buf) != e.sum {
                return None;
            }
            decode(&zstd::bulk::decompress(&buf, MAX_RAW).ok()?)
        })();
        match mesh {
            Some(m) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(m)
            }
            None => {
                self.stale.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Keeps the mesh of `key` made for `version` and `flags` (replaces the older record of the key).
    pub fn put(&self, key: SectionKey, version: u32, flags: u8, mesh: &SectionMesh) {
        if self.budget == 0 {
            return;
        }
        let payload = match zstd::bulk::compress(&encode(mesh), ZSTD_LEVEL) {
            Ok(p) => p,
            Err(_) => return,
        };
        let sum = fx(&payload);
        let mut rec = Vec::with_capacity(HEADER + payload.len());
        rec.extend_from_slice(&MAGIC.to_le_bytes());
        rec.extend_from_slice(&key.raw().to_le_bytes());
        rec.extend_from_slice(&version.to_le_bytes());
        rec.push(flags);
        rec.push(MESHER_VERSION);
        rec.extend_from_slice(&[0, 0]);
        rec.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        rec.extend_from_slice(&sum.to_le_bytes());
        rec.extend_from_slice(&payload);
        let mut g = self.lock();
        let full = g.cur.as_ref().is_none_or(|(id, _)| g.packs.get(id).copied().unwrap_or(0) >= PACK_MAX);
        if full {
            let id = g.packs.keys().next_back().map_or(0, |n| n + 1);
            let Ok(f) = OpenOptions::new().create(true).append(true).open(pack_path(&self.dir, id)) else { return };
            g.packs.insert(id, 0);
            g.cur = Some((id, f));
        }
        let id = {
            let (id, f) = g.cur.as_mut().expect("a pack is open");
            let id = *id;
            if f.write_all(&rec).is_err() {
                g.cur = None;
                return;
            }
            id
        };
        let start = g.packs.get(&id).copied().unwrap_or(0);
        g.packs.insert(id, start + rec.len() as u64);
        g.total += rec.len() as u64;
        g.index.insert(key.raw(), Entry { version, flags, pack: id, off: start + HEADER as u64, len: payload.len() as u32, sum });
        self.puts.fetch_add(1, Ordering::Relaxed);
        if g.total > self.budget {
            self.trim(&mut g);
        }
    }

    pub fn stats(&self) -> MeshCacheStats {
        let g = self.lock();
        MeshCacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            stale: self.stale.load(Ordering::Relaxed),
            puts: self.puts.load(Ordering::Relaxed),
            bytes: g.total,
            entries: g.index.len() as u64,
        }
    }
}

/// Reads the headers of one pack into `index`; returns the length of the valid prefix.
fn scan_pack(file: File, len: u64, id: u32, index: &mut HashMap<u64, Entry>) -> u64 {
    let mut r = io::BufReader::with_capacity(64 << 10, file);
    let mut pos = 0u64;
    let mut h = [0u8; HEADER];
    while pos + HEADER as u64 <= len {
        if r.read_exact(&mut h).is_err() {
            break;
        }
        let u32_at = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        if u32_at(0) != MAGIC {
            break;
        }
        let plen = u32_at(20);
        if pos + HEADER as u64 + u64::from(plen) > len {
            break;
        }
        let key = u64::from_le_bytes([h[4], h[5], h[6], h[7], h[8], h[9], h[10], h[11]]);
        if h[17] == MESHER_VERSION {
            index.insert(key, Entry { version: u32_at(12), flags: h[16], pack: id, off: pos + HEADER as u64, len: plen, sum: u32_at(24) });
        } else {
            index.remove(&key); // (a record of an older mesher: the older ones of the key are of no use either)
        }
        if r.seek_relative(i64::from(plen)).is_err() {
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
        // (the newer put replaces the record)
        c.put(key(1), 78, 5, &mesh(4));
        assert_eq!(c.get(key(1), 78, 5).map(|m| m.solid.len()), Some(4));
        assert_eq!(c.get(key(1), 77, 5), None);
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
}
