//! `World.chunks` with a direct-mapped cache of chunk addresses in front of the hash map (PERF.md, round 3).
//!
//! After the position hasher (round 2), generation still spent about 20 % of its time in chunk lookups: `getBlock`,
//! `getLight`, `isChunkLoaded` and `isAreaLoaded` ask for the same few neighbouring chunks again and again, and every
//! ask hashed the position and probed the table. [`ChunkLookup`] remembers the address of the last chunk seen in each
//! of 256 slots (`cx & 15`, `cz & 15`; a 16 x 16 chunk window; SP10, it was 8 x 8), so a repeat is one compare. A slot
//! also remembers that a chunk is **absent** (a lookup of an unloaded chunk, which the callers repeat: light and block
//! reads near the loaded edge): valid exactly as long as a present slot, since `insert` and `remove` clear every slot.
//!
//! **Lookups only**: the map itself is not touched. Iteration order, insertion and removal are the map's own, so
//! nothing observable (a `Random` draw, the tick order, a packet) can change; a lookup returns exactly what the map
//! would return.
//!
//! **The invariant.** A slot holds the address of the chunk with the slot's key inside the map's storage. A
//! `hashbrown` table moves its elements only when it is resized, and an insert or a remove is the only structural
//! change. So every `insert` and `remove` (the only methods here that change the table's structure) clears all slots,
//! and there is no other way to change the table (`Deref` gives `&HashMap` only). A removed chunk's slot is gone with
//! the removal. `get_mut` returns a `&mut Chunk`: the borrow of `&mut self` keeps it exclusive for as long as it is
//! used, so a cached address is never read while it is written. Debug builds (the `checked` test profile) verify every
//! cache hit against the map.
//!
//! **The area memo** (SERVER_PERF SP2; Phosphor's chunk cache, Lithium `util.chunk_access`). `isAreaLoaded` asks for up
//! to 25 chunks of a range, from `update_light` (radius 17) and every entity tick (a +-32 box); the 64 slots miss when
//! the callers jump between distant chunks, and a miss on an unloaded chunk is never cached. The answer is a pure
//! function of the chunk range and the loaded set, so [`ChunkLookup::area_loaded`] remembers it per range together with
//! a generation counter that `insert`, `remove` and [`ChunkLookup::invalidate_area_memo`] (the world's assumed-loaded
//! set) bump: an entry is valid only for the generation it was computed in. Debug builds recompute every hit.
//!
//! **The loaded bitmap** (SRV-BUSY-HOTSPOT). With thousands of entities each asking for its own 5 x 5 range every tick, the
//! memo above misses (one entry per entity chunk, a generation bump whenever a chunk loads or unloads) and every miss is
//! 25 hash probes. `insert` and `remove` also keep one bit per chunk of a 512 x 512 window around the origin, so a range of up
//! to 64 chunks in z inside the window is answered by one masked word read per column of it. All bits set means loaded (the
//! scan's answer); a clear bit with an empty assumed-loaded set means not loaded; anything else (a range outside the window,
//! assumed chunks) takes the memo / scan path as before. Debug builds recompute every answer.

use crate::chunk::Chunk;
use crate::pos_hash::ChunkMap;
use std::cell::Cell;
use std::ops::Deref;

const SLOTS: usize = 256;

/// HZ-1: the next chunk epoch (the high half of `Chunk::rev`); process-wide, so a chunk of another world or of an earlier load of the same position never shares one.
static NEXT_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Copy)]
struct Slot {
    x: i32,
    z: i32,
    /// Null = empty.
    chunk: *mut Chunk,
    /// The address came from `HashMap::get_mut` (write provenance): only then may `get_mut` reuse it. A slot filled by
    /// a shared lookup serves `get` only, so no `&mut` is ever derived from a shared borrow.
    writable: bool,
    /// `chunk` is null and the key is known to be absent from the map (SP10; cleared with the slots by every insert and
    /// remove).
    absent: bool,
}

const EMPTY: Slot = Slot { x: 0, z: 0, chunk: std::ptr::null_mut(), writable: false, absent: false };

/// One remembered `isAreaLoaded` answer: the chunk range, the generation it holds for (0 = empty) and the answer.
#[derive(Clone, Copy)]
struct AreaEntry {
    range: [i32; 4],
    generation: u64,
    loaded: bool,
}

const AREA_ENTRIES: usize = 512;
const NO_AREA: AreaEntry = AreaEntry { range: [0; 4], generation: 0, loaded: false };

/// The window of the loaded bitmap: chunks `-WIN_HALF..WIN_HALF` on each axis (8 km around the origin), one row of `WIN_WORDS` words per x.
const WIN_HALF: i32 = 256;
const WIN: usize = 2 * WIN_HALF as usize;
const WIN_WORDS: usize = WIN / 64;

pub struct ChunkLookup {
    map: ChunkMap<Chunk>,
    /// One bit per chunk of the window that is in `map` (empty until the first chunk of the window is inserted).
    loaded_bits: Vec<u64>,
    cache: Slots,
    /// Bumped by every change of the loaded set; starts at 1 (an entry with generation 0 is empty).
    generation: u64,
    areas: Areas,
    /// RD80-1: how many chunks `remove` took out (the client prunes its render state only after one left).
    removals: u64,
}

/// RD80-1: the next lookup's first generation (the high half): two worlds never share a generation, so a signature made of one (the client's cull memo, the block-entity
/// lists) cannot match the other's.
static NEXT_LOOKUP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Default for ChunkLookup {
    fn default() -> Self {
        let first = (NEXT_LOOKUP.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32) | 1;
        ChunkLookup { map: Default::default(), loaded_bits: Vec::new(), cache: Default::default(), generation: first, areas: Default::default(), removals: 0 }
    }
}

struct Areas([Cell<AreaEntry>; AREA_ENTRIES]);

impl Default for Areas {
    fn default() -> Self {
        Areas([const { Cell::new(NO_AREA) }; AREA_ENTRIES])
    }
}

struct Slots([Cell<Slot>; SLOTS]);

impl Default for Slots {
    fn default() -> Self {
        Slots([const { Cell::new(EMPTY) }; SLOTS])
    }
}

// SAFETY: the addresses in the slots point into the heap allocation of `map`, which moves with the value (a move of
// the `HashMap` does not move its table). The cells make the type `!Sync`, so no other thread can read them.
unsafe impl Send for ChunkLookup {}

impl Deref for ChunkLookup {
    type Target = ChunkMap<Chunk>;

    fn deref(&self) -> &ChunkMap<Chunk> {
        &self.map
    }
}

impl ChunkLookup {
    #[inline(always)]
    fn slot(cx: i32, cz: i32) -> usize {
        (((cx & 15) << 4) | (cz & 15)) as usize
    }

    #[inline(always)]
    fn cached_slot(&self, cx: i32, cz: i32) -> Option<Slot> {
        let s = self.cache.0[Self::slot(cx, cz)].get();
        if s.x == cx && s.z == cz && !s.chunk.is_null() {
            #[cfg(debug_assertions)]
            debug_assert!(std::ptr::eq(s.chunk, self.map.get(&(cx, cz)).expect("a stale chunk slot")), "chunk slot {cx},{cz}");
            Some(s)
        } else {
            None
        }
    }

    #[inline(always)]
    fn cached(&self, cx: i32, cz: i32) -> Option<*const Chunk> {
        self.cached_slot(cx, cz).map(|s| s.chunk as *const Chunk)
    }

    /// Whether the slot of this key says the chunk is absent.
    #[inline(always)]
    fn known_absent(&self, cx: i32, cz: i32) -> bool {
        let s = self.cache.0[Self::slot(cx, cz)].get();
        let absent = s.absent && s.x == cx && s.z == cz;
        #[cfg(debug_assertions)]
        debug_assert!(!absent || !self.map.contains_key(&(cx, cz)), "an absent slot {cx},{cz} holds a chunk");
        absent
    }

    #[cold]
    #[inline(never)]
    fn fill(&self, cx: i32, cz: i32) -> Option<*const Chunk> {
        match self.map.get(&(cx, cz)) {
            Some(c) => {
                let c = c as *const Chunk;
                self.cache.0[Self::slot(cx, cz)].set(Slot { x: cx, z: cz, chunk: c as *mut Chunk, writable: false, absent: false });
                Some(c)
            }
            None => {
                self.cache.0[Self::slot(cx, cz)].set(Slot { x: cx, z: cz, chunk: std::ptr::null_mut(), writable: false, absent: true });
                None
            }
        }
    }

    fn clear(&mut self) {
        for s in self.cache.0.iter() {
            s.set(EMPTY);
        }
    }

    /// `HashMap::get`.
    #[inline(always)]
    pub fn get(&self, k: &(i32, i32)) -> Option<&Chunk> {
        let p = match self.cached(k.0, k.1) {
            Some(p) => p,
            None if self.known_absent(k.0, k.1) => return None,
            None => self.fill(k.0, k.1)?,
        };
        // SAFETY: see the module docs: `p` is the address of the chunk with this key in `self.map`, valid for the
        // borrow of `self`.
        Some(unsafe { &*p })
    }

    /// `HashMap::get` for a chunk the slot cache already holds (no table probe, nothing cached on a miss): `None` means
    /// "ask `get`", not "absent".
    #[inline(always)]
    pub fn get_cached(&self, k: &(i32, i32)) -> Option<&Chunk> {
        // SAFETY: as in `get`.
        self.cached(k.0, k.1).map(|p| unsafe { &*p })
    }

    /// `HashMap::contains_key`.
    #[inline(always)]
    pub fn contains_key(&self, k: &(i32, i32)) -> bool {
        self.cached(k.0, k.1).is_some() || (!self.known_absent(k.0, k.1) && self.fill(k.0, k.1).is_some())
    }

    /// `HashMap::get_mut`.
    #[inline(always)]
    pub fn get_mut(&mut self, k: &(i32, i32)) -> Option<&mut Chunk> {
        let p = match self.cached_slot(k.0, k.1) {
            Some(s) if s.writable => s.chunk,
            _ if self.known_absent(k.0, k.1) => return None,
            _ => {
                let c = match self.map.get_mut(k) {
                    Some(c) => c as *mut Chunk,
                    None => {
                        self.cache.0[Self::slot(k.0, k.1)].set(Slot { x: k.0, z: k.1, chunk: std::ptr::null_mut(), writable: false, absent: true });
                        return None;
                    }
                };
                self.cache.0[Self::slot(k.0, k.1)].set(Slot { x: k.0, z: k.1, chunk: c, writable: true, absent: false });
                c
            }
        };
        // SAFETY: `p` came from `HashMap::get_mut` (write provenance) and is the chunk with this key in `self.map`
        // (module docs); `&mut self` makes this the only access to the chunk while the reference lives.
        let c = unsafe { &mut *p };
        // HZ-1: a `&mut Chunk` is the only way to write a chunk in the map, so every one counts as a write (see `Chunk::rev`)
        c.rev = c.rev.wrapping_add(1);
        Some(c)
    }

    /// `HashMap::insert` (clears the cache: the table may move its elements; bumps the area generation).
    pub fn insert(&mut self, k: (i32, i32), mut c: Chunk) -> Option<Chunk> {
        self.clear();
        self.generation += 1;
        // HZ-1: a number no chunk of any map has had (the low 32 bits count the writes), whatever the chunk was before (a clone of one that is
        // still around, a chunk of another world)
        c.rev = NEXT_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32;
        self.set_loaded_bit(k, true);
        self.map.insert(k, c)
    }

    /// `HashMap::remove` (clears the cache; bumps the area generation).
    pub fn remove(&mut self, k: &(i32, i32)) -> Option<Chunk> {
        self.clear();
        self.generation += 1;
        self.set_loaded_bit(*k, false);
        let old = self.map.remove(k);
        self.removals += u64::from(old.is_some());
        old
    }

    /// The position of a chunk in the loaded bitmap: (word, bit), `None` outside the window.
    #[inline(always)]
    fn bit_of(cx: i32, cz: i32) -> Option<(usize, u32)> {
        let (x, z) = (cx.wrapping_add(WIN_HALF) as u32, cz.wrapping_add(WIN_HALF) as u32);
        if x >= WIN as u32 || z >= WIN as u32 {
            return None;
        }
        Some((x as usize * WIN_WORDS + (z >> 6) as usize, z & 63))
    }

    fn set_loaded_bit(&mut self, k: (i32, i32), on: bool) {
        let Some((w, b)) = Self::bit_of(k.0, k.1) else { return };
        if self.loaded_bits.is_empty() {
            if !on {
                return;
            }
            self.loaded_bits = vec![0; WIN * WIN_WORDS];
        }
        if on {
            self.loaded_bits[w] |= 1u64 << b;
        } else {
            self.loaded_bits[w] &= !(1u64 << b);
        }
    }

    /// The bitmap's answer for a range: `Some(true)` all chunks are in the map, `Some(false)` one is not (the caller still has to
    /// ask the assumed-loaded set), `None` the bitmap does not cover the range.
    #[inline(always)]
    fn bits_all_loaded(&self, cx0: i32, cz0: i32, cx1: i32, cz1: i32) -> Option<bool> {
        let (Some((w0, b0)), Some(_)) = (Self::bit_of(cx0, cz0), Self::bit_of(cx1, cz1)) else { return None };
        let width = cz1.wrapping_sub(cz0).wrapping_add(1);
        if cx1 < cx0 || !(1..=64).contains(&width) || self.loaded_bits.is_empty() {
            return None;
        }
        let mask = if width == 64 { !0u64 } else { (1u64 << width) - 1 };
        let spans = b0 as i32 + width > 64;
        let mut w = w0;
        for _ in cx0..=cx1 {
            let mut v = self.loaded_bits[w] >> b0;
            if spans {
                v |= self.loaded_bits[w + 1] << (64 - b0);
            }
            if v & mask != mask {
                return Some(false);
            }
            w += WIN_WORDS;
        }
        Some(true)
    }

    /// Forgets every remembered area answer: the loaded set the callers see changed outside the map (`assumed`).
    pub fn invalidate_area_memo(&mut self) {
        self.generation += 1;
    }

    /// Whether every chunk `cx0..=cx1` x `cz0..=cz1` is in the map or in `assumed` (the scan of `isAreaLoaded`, in its
    /// order: x outer, z inner, stopping at the first miss), answered from the memo when the range was asked in this
    /// generation, else from the loaded bitmap.
    pub fn area_loaded(&self, cx0: i32, cz0: i32, cx1: i32, cz1: i32, assumed: &crate::pos_hash::PosSet<(i32, i32)>) -> bool {
        let range = [cx0, cz0, cx1, cz1];
        let h = (cx0.wrapping_mul(31) ^ cz0.wrapping_mul(17) ^ cx1.wrapping_mul(7) ^ cz1) as u32 as usize;
        let cell = &self.areas.0[(h ^ (h >> 4)) % AREA_ENTRIES];
        let e = cell.get();
        if e.generation == self.generation && e.range == range {
            #[cfg(debug_assertions)]
            debug_assert_eq!(e.loaded, self.scan_area(cx0, cz0, cx1, cz1, assumed), "area memo {range:?}");
            return e.loaded;
        }
        // (a miss: the bitmap answers without a hash probe per chunk; a range it does not cover, or a miss with assumed chunks to ask, is scanned)
        let loaded = match self.bits_all_loaded(cx0, cz0, cx1, cz1) {
            Some(true) => true,
            Some(false) if assumed.is_empty() => false,
            _ => self.scan_area(cx0, cz0, cx1, cz1, assumed),
        };
        #[cfg(debug_assertions)]
        debug_assert_eq!(loaded, self.scan_area(cx0, cz0, cx1, cz1, assumed), "loaded bitmap {range:?}");
        cell.set(AreaEntry { range, generation: self.generation, loaded });
        loaded
    }

    fn scan_area(&self, cx0: i32, cz0: i32, cx1: i32, cz1: i32, assumed: &crate::pos_hash::PosSet<(i32, i32)>) -> bool {
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                if !(self.contains_key(&(cx, cz)) || assumed.contains(&(cx, cz))) {
                    return false;
                }
            }
        }
        true
    }

    /// The map itself (the client reads it).
    pub fn map(&self) -> &ChunkMap<Chunk> {
        &self.map
    }

    /// RD80-1: `contains_key` for a whole-window scan: the loaded bitmap answers (one bit, no probe of the table, whose buckets hold a whole chunk each: 1.4 KB, so
    /// 26 000 probes of an RD 80 client touch 26 000 cache lines), a column outside the bitmap's window asks the map. Debug builds check the bit.
    #[inline]
    pub fn column_loaded(&self, cx: i32, cz: i32) -> bool {
        match Self::bit_of(cx, cz) {
            Some((w, b)) => {
                let on = self.loaded_bits.get(w).is_some_and(|v| v >> b & 1 != 0);
                #[cfg(debug_assertions)]
                debug_assert_eq!(on, self.map.contains_key(&(cx, cz)), "loaded bit {cx},{cz}");
                on
            }
            None => self.map.contains_key(&(cx, cz)),
        }
    }

    /// RD80-1: a number that changes with every insert and remove (and an `invalidate_area_memo`), never repeats between two worlds: equal numbers mean the same set of
    /// chunks (and the same chunk values, since `insert` replaces them).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// RD80-1: the chunks `remove` has taken out of the map so far.
    pub fn removals(&self) -> u64 {
        self.removals
    }

    /// RD80-1: room for `chunks` chunks in all (a no-op when the table already has it), so that the table does not grow (move 20 MB, allocate 46 MB at RD 80: one 20-40 ms
    /// frame) while a window fills.
    pub fn reserve_total(&mut self, chunks: usize) {
        let want = chunks.saturating_sub(self.map.len());
        if self.map.capacity() >= self.map.len() + want {
            return;
        }
        // (a resize moves the elements: every remembered address is stale)
        self.clear();
        self.map.reserve(want);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_jvm::JavaRandom;
    use std::collections::HashMap;

    /// A long random sequence of inserts, removals, reads and writes (positions colliding in the 16 x 16 slot window
    /// and far apart): every answer equals a plain `HashMap`'s.
    #[test]
    fn behaves_like_the_map_it_wraps() {
        let base = Chunk::empty(0, 0).lowest_height;
        let r = JavaRandom::new(77);
        let mut l = ChunkLookup::default();
        let mut model: HashMap<(i32, i32), i32> = HashMap::new();
        for step in 0..200_000 {
            // (a few keys 32 chunks apart share a slot: the 16 x 16 window)
            let k = (r.next_int_bounded(40) - 20 + 32 * (r.next_int_bounded(3) - 1), r.next_int_bounded(40) - 20 + 32 * (r.next_int_bounded(3) - 1));
            match r.next_int_bounded(10) {
                0 => {
                    let old = l.insert(k, Chunk::empty(k.0, k.1)).is_some();
                    assert_eq!(old, model.insert(k, 0).is_some(), "insert {k:?} at {step}");
                }
                1 => assert_eq!(l.remove(&k).is_some(), model.remove(&k).is_some(), "remove {k:?} at {step}"),
                2 => {
                    let got = l.get_mut(&k).map(|c| {
                        c.lowest_height += 1;
                        c.lowest_height - base
                    });
                    let want = model.get_mut(&k).map(|v| {
                        *v += 1;
                        *v
                    });
                    assert_eq!(got, want, "get_mut {k:?} at {step}");
                }
                3 | 4 => assert_eq!(l.contains_key(&k), model.contains_key(&k), "contains {k:?} at {step}"),
                _ => {
                    let got = l.get(&k).map(|c| (c.x, c.z, c.lowest_height - base));
                    assert_eq!(got, model.get(&k).map(|v| (k.0, k.1, *v)), "get {k:?} at {step}");
                }
            }
        }
        assert_eq!(l.len(), model.len());
        assert!(l.map().keys().all(|k| model.contains_key(k)));
    }

    /// Random inserts, removals, assumed-loaded additions and area queries (a few ranges repeated, so the memo hits,
    /// while their chunks become loaded and unloaded in between): every answer equals the scan over a plain set.
    #[test]
    fn area_memo_equals_the_scan() {
        let r = JavaRandom::new(5);
        let mut l = ChunkLookup::default();
        let mut model: std::collections::HashSet<(i32, i32)> = Default::default();
        let mut assumed: crate::pos_hash::PosSet<(i32, i32)> = Default::default();
        let mut ranges: Vec<[i32; 4]> = Vec::new();
        for step in 0..100_000 {
            let k = (r.next_int_bounded(8) - 4, r.next_int_bounded(8) - 4);
            match r.next_int_bounded(12) {
                0 => {
                    l.insert(k, Chunk::empty(k.0, k.1));
                    model.insert(k);
                }
                1 => {
                    l.remove(&k);
                    // (a chunk both removed and assumed stays loaded for the callers)
                    if !assumed.contains(&k) {
                        model.remove(&k);
                    }
                }
                2 if r.next_int_bounded(8) == 0 => {
                    assumed.insert(k);
                    l.invalidate_area_memo();
                    model.insert(k);
                }
                _ => {
                    if ranges.len() < 12 || r.next_int_bounded(4) == 0 {
                        let (x, z) = (r.next_int_bounded(8) - 4, r.next_int_bounded(8) - 4);
                        ranges.push([x, z, x + r.next_int_bounded(3) - 1, z + r.next_int_bounded(3)]);
                    }
                    let g = ranges[r.next_int_bounded(ranges.len() as i32) as usize];
                    let want = (g[0]..=g[2]).all(|x| (g[1]..=g[3]).all(|z| model.contains(&(x, z))));
                    assert_eq!(l.area_loaded(g[0], g[1], g[2], g[3], &assumed), want, "area {g:?} at {step}");
                }
            }
        }
    }

    /// SRV-BUSY-HOTSPOT: the loaded bitmap answers every range like the scan over a plain set, at the window's edges (+-256), across word
    /// boundaries (z 63 / 64 ...), with ranges of 1 to 70 chunks in z, with and without assumed chunks.
    #[test]
    fn loaded_bitmap_equals_the_scan() {
        let r = JavaRandom::new(11);
        let mut l = ChunkLookup::default();
        let mut model: std::collections::HashSet<(i32, i32)> = Default::default();
        let mut assumed: crate::pos_hash::PosSet<(i32, i32)> = Default::default();
        let spots = [-258, -257, -256, -255, -193, -192, -191, -1, 0, 1, 62, 63, 64, 65, 127, 128, 254, 255, 256, 257];
        let pick = |r: &JavaRandom| spots[r.next_int_bounded(spots.len() as i32) as usize] + r.next_int_bounded(3) - 1;
        for step in 0..60_000 {
            match r.next_int_bounded(10) {
                0 | 1 => {
                    // (a block of chunks, so that whole ranges become loaded)
                    let (x, z) = (pick(&r), pick(&r));
                    for dx in 0..r.next_int_bounded(4) {
                        for dz in 0..r.next_int_bounded(80) {
                            l.insert((x + dx, z + dz), Chunk::empty(x + dx, z + dz));
                            model.insert((x + dx, z + dz));
                        }
                    }
                }
                2 => {
                    let k = (pick(&r), pick(&r));
                    l.remove(&k);
                    if !assumed.contains(&k) {
                        model.remove(&k);
                    }
                }
                3 if r.next_int_bounded(40) == 0 => {
                    let k = (pick(&r), pick(&r));
                    assumed.insert(k);
                    l.invalidate_area_memo();
                    model.insert(k);
                }
                _ => {
                    let (x, z) = (pick(&r), pick(&r));
                    let g = [x, z, x + r.next_int_bounded(6) - 1, z + r.next_int_bounded(72) - 1];
                    let want = (g[0]..=g[2]).all(|x| (g[1]..=g[3]).all(|z| model.contains(&(x, z))));
                    assert_eq!(l.area_loaded(g[0], g[1], g[2], g[3], &assumed), want, "area {g:?} at {step}");
                }
            }
        }
        // (the window was used: some ranges inside it answered true)
        assert!(!l.loaded_bits.is_empty());
    }

    /// HZ-1: a write access moves a chunk's revision, a read does not, and a chunk entering the map gets one nobody had.
    #[test]
    fn revisions_follow_write_access() {
        let mut l = ChunkLookup::default();
        l.insert((0, 0), Chunk::empty(0, 0));
        l.insert((1, 0), Chunk::empty(1, 0));
        let (a, b) = (l.get(&(0, 0)).unwrap().rev, l.get(&(1, 0)).unwrap().rev);
        assert_ne!(a >> 32, b >> 32, "an epoch each");
        assert_eq!(l.get(&(0, 0)).unwrap().rev, a);
        assert!(l.get_cached(&(0, 0)).is_some_and(|c| c.rev == a));
        l.get_mut(&(0, 0)).unwrap();
        l.get_mut(&(0, 0)).unwrap();
        assert_eq!(l.get(&(0, 0)).unwrap().rev, a + 2);
        assert_eq!(l.get(&(1, 0)).unwrap().rev, b, "the other chunk is untouched");
        // the same chunk put in again (or a clone of it) is a new chunk
        let c = l.remove(&(0, 0)).unwrap();
        l.insert((0, 0), c.clone());
        let again = l.get(&(0, 0)).unwrap().rev;
        assert!(again != a + 2 && again >> 32 != a >> 32);
        assert_ne!(c.rev, again);
    }

    /// RD80-1: the bitmap answer of `column_loaded` equals the map's, inside and outside the bitmap's window, through random inserts and removals; the generation moves with every
    /// change (and is another one in another lookup), `removals` counts the removed chunks only.
    #[test]
    fn column_loaded_equals_contains_key_and_the_generation_follows_changes() {
        let r = JavaRandom::new(11);
        let mut l = ChunkLookup::default();
        let other = ChunkLookup::default();
        assert_ne!(l.generation(), other.generation(), "two lookups never share a generation");
        assert!(!l.column_loaded(3, 4), "nothing inserted yet");
        let mut removed = 0;
        for step in 0..20_000 {
            // (some columns far outside the 512 x 512 window)
            let far = if r.next_int_bounded(6) == 0 { 4000 } else { 0 };
            let k = (r.next_int_bounded(30) - 15 + far, r.next_int_bounded(30) - 15 - far);
            let g = l.generation();
            if r.next_int_bounded(2) == 0 {
                l.insert(k, Chunk::empty(k.0, k.1));
                assert_ne!(l.generation(), g, "insert at {step}");
            } else {
                let had = l.remove(&k).is_some();
                removed += u64::from(had);
                assert_ne!(l.generation(), g, "remove at {step}");
            }
            let probe = (r.next_int_bounded(30) - 15 + far, r.next_int_bounded(30) - 15 - far);
            assert_eq!(l.column_loaded(probe.0, probe.1), l.contains_key(&probe), "column {probe:?} at {step}");
        }
        assert_eq!(l.removals(), removed);
        let g = l.generation();
        l.reserve_total(10_000);
        assert_eq!(l.generation(), g, "a reserve changes no chunk");
        assert!(l.map().capacity() >= 10_000);
    }
}
