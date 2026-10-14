//! `World.chunks` with a direct-mapped cache of chunk addresses in front of the hash map (PERF.md, round 3).
//!
//! After the position hasher (round 2), generation still spent about 20 % of its time in chunk lookups: `getBlock`,
//! `getLight`, `isChunkLoaded` and `isAreaLoaded` ask for the same few neighbouring chunks again and again, and every
//! ask hashed the position and probed the table. [`ChunkLookup`] remembers the address of the last chunk seen in each
//! of 64 slots (`cx & 7`, `cz & 7`; the 8 x 8 chunk window around the current work), so a repeat is one compare.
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

use crate::chunk::Chunk;
use crate::pos_hash::ChunkMap;
use std::cell::Cell;
use std::ops::Deref;

const SLOTS: usize = 64;

#[derive(Clone, Copy)]
struct Slot {
    x: i32,
    z: i32,
    /// Null = empty.
    chunk: *mut Chunk,
    /// The address came from `HashMap::get_mut` (write provenance): only then may `get_mut` reuse it. A slot filled by
    /// a shared lookup serves `get` only, so no `&mut` is ever derived from a shared borrow.
    writable: bool,
}

const EMPTY: Slot = Slot { x: 0, z: 0, chunk: std::ptr::null_mut(), writable: false };

#[derive(Default)]
pub struct ChunkLookup {
    map: ChunkMap<Chunk>,
    cache: Slots,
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
        (((cx & 7) << 3) | (cz & 7)) as usize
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

    #[cold]
    #[inline(never)]
    fn fill(&self, cx: i32, cz: i32) -> Option<*const Chunk> {
        let c = self.map.get(&(cx, cz))? as *const Chunk;
        self.cache.0[Self::slot(cx, cz)].set(Slot { x: cx, z: cz, chunk: c as *mut Chunk, writable: false });
        Some(c)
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
            None => self.fill(k.0, k.1)?,
        };
        // SAFETY: see the module docs: `p` is the address of the chunk with this key in `self.map`, valid for the
        // borrow of `self`.
        Some(unsafe { &*p })
    }

    /// `HashMap::contains_key`.
    #[inline(always)]
    pub fn contains_key(&self, k: &(i32, i32)) -> bool {
        self.cached(k.0, k.1).is_some() || self.fill(k.0, k.1).is_some()
    }

    /// `HashMap::get_mut`.
    #[inline(always)]
    pub fn get_mut(&mut self, k: &(i32, i32)) -> Option<&mut Chunk> {
        let p = match self.cached_slot(k.0, k.1) {
            Some(s) if s.writable => s.chunk,
            _ => {
                let c = self.map.get_mut(k)? as *mut Chunk;
                self.cache.0[Self::slot(k.0, k.1)].set(Slot { x: k.0, z: k.1, chunk: c, writable: true });
                c
            }
        };
        // SAFETY: `p` came from `HashMap::get_mut` (write provenance) and is the chunk with this key in `self.map`
        // (module docs); `&mut self` makes this the only access to the chunk while the reference lives.
        Some(unsafe { &mut *p })
    }

    /// `HashMap::insert` (clears the cache: the table may move its elements).
    pub fn insert(&mut self, k: (i32, i32), c: Chunk) -> Option<Chunk> {
        self.clear();
        self.map.insert(k, c)
    }

    /// `HashMap::remove` (clears the cache).
    pub fn remove(&mut self, k: &(i32, i32)) -> Option<Chunk> {
        self.clear();
        self.map.remove(k)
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

    /// A long random sequence of inserts, removals, reads and writes (positions colliding in the 8 x 8 slot window
    /// and far apart): every answer equals a plain `HashMap`'s.
    #[test]
    fn behaves_like_the_map_it_wraps() {
        let base = Chunk::empty(0, 0).lowest_height;
        let r = JavaRandom::new(77);
        let mut l = ChunkLookup::default();
        let mut model: HashMap<(i32, i32), i32> = HashMap::new();
        for step in 0..200_000 {
            let k = (r.next_int_bounded(40) - 20, r.next_int_bounded(40) - 20);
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
}
