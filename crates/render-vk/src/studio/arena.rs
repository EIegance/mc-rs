//! The bookkeeping of a vertex arena (ST-VK): a first-fit free list over a range of vertices. A chunk's mesh is one allocation; replacing a mesh allocates the
//! new range, uploads into it and frees the old one. Pure CPU code, tested without a device.

/// A free-list allocator over `0..capacity` (units are vertices).
#[derive(Debug, Clone)]
pub struct Arena {
    capacity: u32,
    /// Free ranges `(start, len)`, sorted by start, never adjacent (they are merged on `free`).
    free: Vec<(u32, u32)>,
    used: u32,
}

impl Arena {
    pub fn new(capacity: u32) -> Arena {
        Arena { capacity, free: if capacity > 0 { vec![(0, capacity)] } else { Vec::new() }, used: 0 }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    pub fn used(&self) -> u32 {
        self.used
    }

    /// The longest free range (what the biggest allocation that can still succeed is).
    pub fn largest_free(&self) -> u32 {
        self.free.iter().map(|f| f.1).max().unwrap_or(0)
    }

    /// The first free range that holds `n` vertices; `None` when none does (or `n` is 0).
    pub fn alloc(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return None;
        }
        let i = self.free.iter().position(|f| f.1 >= n)?;
        let (start, len) = self.free[i];
        if len == n {
            self.free.remove(i);
        } else {
            self.free[i] = (start + n, len - n);
        }
        self.used += n;
        Some(start)
    }

    /// Gives a range back, merging it with the free neighbours. A range that overlaps a free one or lies outside the arena is a bug and is ignored.
    pub fn free(&mut self, start: u32, n: u32) {
        if n == 0 || start.checked_add(n).is_none_or(|e| e > self.capacity) {
            return;
        }
        let at = self.free.partition_point(|f| f.0 < start);
        if at > 0 && self.free[at - 1].0 + self.free[at - 1].1 > start {
            return;
        }
        if at < self.free.len() && start + n > self.free[at].0 {
            return;
        }
        self.used = self.used.saturating_sub(n);
        let merge_prev = at > 0 && self.free[at - 1].0 + self.free[at - 1].1 == start;
        let merge_next = at < self.free.len() && start + n == self.free[at].0;
        match (merge_prev, merge_next) {
            (true, true) => {
                self.free[at - 1].1 += n + self.free[at].1;
                self.free.remove(at);
            }
            (true, false) => self.free[at - 1].1 += n,
            (false, true) => {
                self.free[at].0 = start;
                self.free[at].1 += n;
            }
            (false, false) => self.free.insert(at, (start, n)),
        }
    }
}

/// What [`SlabSet::alloc`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Placed at `first` of slab `slab`.
    At { slab: u32, first: u32 },
    /// No slab has room: make one (the caller adds the GPU buffer, then calls [`SlabSet::add_slab`] and allocates again).
    NewSlab,
    /// The mesh is bigger than one slab.
    TooBig,
    /// Every slab the set may have is full.
    Full,
}

/// The arenas of a heap of equally big slabs (each slab is one GPU buffer).
#[derive(Debug, Clone)]
pub struct SlabSet {
    arenas: Vec<Arena>,
    slab_verts: u32,
    max_slabs: usize,
}

impl SlabSet {
    pub fn new(slab_verts: u32, max_slabs: usize) -> SlabSet {
        SlabSet { arenas: Vec::new(), slab_verts, max_slabs }
    }

    pub fn slabs(&self) -> usize {
        self.arenas.len()
    }

    pub fn add_slab(&mut self) -> u32 {
        self.arenas.push(Arena::new(self.slab_verts));
        self.arenas.len() as u32 - 1
    }

    pub fn alloc(&mut self, n: u32) -> Place {
        if n > self.slab_verts {
            return Place::TooBig;
        }
        for (i, a) in self.arenas.iter_mut().enumerate() {
            if let Some(first) = a.alloc(n) {
                return Place::At { slab: i as u32, first };
            }
        }
        if self.arenas.len() >= self.max_slabs {
            Place::Full
        } else {
            Place::NewSlab
        }
    }

    pub fn free(&mut self, slab: u32, first: u32, n: u32) {
        if let Some(a) = self.arenas.get_mut(slab as usize) {
            a.free(first, n);
        }
    }

    pub fn used(&self) -> u64 {
        self.arenas.iter().map(|a| a.used() as u64).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heap_grows_by_slabs_until_its_limit() {
        let mut h = SlabSet::new(100, 2);
        assert_eq!(h.alloc(60), Place::NewSlab);
        assert_eq!(h.add_slab(), 0);
        assert_eq!(h.alloc(60), Place::At { slab: 0, first: 0 });
        // the next 60 do not fit slab 0: a second slab
        assert_eq!(h.alloc(60), Place::NewSlab);
        assert_eq!(h.add_slab(), 1);
        assert_eq!(h.alloc(60), Place::At { slab: 1, first: 0 });
        // a small one still fits slab 0's rest, then everything is full
        assert_eq!(h.alloc(40), Place::At { slab: 0, first: 60 });
        assert_eq!(h.alloc(50), Place::Full);
        assert_eq!(h.alloc(101), Place::TooBig);
        h.free(1, 0, 60);
        assert_eq!(h.alloc(50), Place::At { slab: 1, first: 0 });
        assert_eq!(h.used(), 60 + 40 + 50);
    }

    #[test]
    fn allocations_do_not_overlap_and_fill_the_arena() {
        let mut a = Arena::new(100);
        let x = a.alloc(30).unwrap();
        let y = a.alloc(30).unwrap();
        let z = a.alloc(40).unwrap();
        assert_eq!((x, y, z), (0, 30, 60));
        assert_eq!(a.used(), 100);
        assert_eq!(a.alloc(1), None);
        assert_eq!(a.largest_free(), 0);
    }

    #[test]
    fn a_freed_range_is_reused_and_neighbours_merge() {
        let mut a = Arena::new(100);
        let x = a.alloc(30).unwrap();
        let y = a.alloc(30).unwrap();
        let _z = a.alloc(40).unwrap();
        a.free(x, 30);
        a.free(y, 30);
        // the two merged into one range of 60
        assert_eq!(a.largest_free(), 60);
        assert_eq!(a.alloc(60), Some(0));
        a.free(0, 60);
        assert_eq!(a.used(), 40);
    }

    #[test]
    fn replacing_a_mesh_allocates_before_it_frees() {
        let mut a = Arena::new(64);
        let old = a.alloc(32).unwrap();
        let new = a.alloc(32).unwrap();
        assert_ne!(old, new);
        a.free(old, 32);
        // the freed half is the next one handed out
        assert_eq!(a.alloc(16), Some(old));
    }

    #[test]
    fn bad_frees_are_ignored_and_a_zero_size_is_refused() {
        let mut a = Arena::new(10);
        assert_eq!(a.alloc(0), None);
        let x = a.alloc(5).unwrap();
        a.free(x, 5);
        // freeing twice, or past the end, changes nothing
        a.free(x, 5);
        a.free(8, 5);
        assert_eq!(a.used(), 0);
        assert_eq!(a.largest_free(), 10);
        assert_eq!(Arena::new(0).alloc(1), None);
    }

    #[test]
    fn churn_keeps_the_books_straight() {
        let mut a = Arena::new(1000);
        let mut live: Vec<(u32, u32)> = Vec::new();
        let mut seed = 12345u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        };
        for _ in 0..2000 {
            if live.len() > 20 || (next() % 3 == 0 && !live.is_empty()) {
                let i = (next() as usize) % live.len();
                let (s, n) = live.swap_remove(i);
                a.free(s, n);
            } else {
                let n = next() % 40 + 1;
                if let Some(s) = a.alloc(n) {
                    live.push((s, n));
                }
            }
            let sum: u32 = live.iter().map(|l| l.1).sum();
            assert_eq!(sum, a.used());
        }
        for (s, n) in live {
            a.free(s, n);
        }
        assert_eq!(a.used(), 0);
        assert_eq!(a.largest_free(), 1000);
    }
}
