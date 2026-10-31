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

pub struct ChunkLookup {
    map: ChunkMap<Chunk>,
    cache: Slots,
    /// Bumped by every change of the loaded set; starts at 1 (an entry with generation 0 is empty).
    generation: u64,
    areas: Areas,
}

impl Default for ChunkLookup {
    fn default() -> Self {
        ChunkLookup { map: Default::default(), cache: Default::default(), generation: 1, areas: Default::default() }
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
        self.map.insert(k, c)
    }

    /// `HashMap::remove` (clears the cache; bumps the area generation).
    pub fn remove(&mut self, k: &(i32, i32)) -> Option<Chunk> {
        self.clear();
        self.generation += 1;
        self.map.remove(k)
    }

    /// Forgets every remembered area answer: the loaded set the callers see changed outside the map (`assumed`).
    pub fn invalidate_area_memo(&mut self) {
        self.generation += 1;
    }

    /// Whether every chunk `cx0..=cx1` x `cz0..=cz1` is in the map or in `assumed` (the scan of `isAreaLoaded`, in its
    /// order: x outer, z inner, stopping at the first miss), answered from the memo when the range was asked in this
    /// generation.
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
        let loaded = self.scan_area(cx0, cz0, cx1, cz1, assumed);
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
}
