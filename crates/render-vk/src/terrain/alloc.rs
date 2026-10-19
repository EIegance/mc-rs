//! The sub-allocator of a region arena (`docs/CLIENT_PERF_VULKAN.md` D4, VulkanMod's `AreaBuffer`): ranges of vertices in one big
//! buffer, best fit, neighbouring free ranges merged, and frees **deferred** until the frames that may still read the range are
//! done. Pure bookkeeping (offsets and lengths, no Vulkan), so it is unit-tested without a device.
//!
//! Units are whatever the caller counts in (the terrain counts 16-byte vertices). A free carries a `tag` (the number of frames
//! submitted when it was made); [`RangeAlloc::release_upto`] hands back every deferred range whose tag is at or below the given one.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Deferred {
    tag: u64,
    start: u32,
    len: u32,
}

#[derive(Debug, Clone)]
pub struct RangeAlloc {
    capacity: u32,
    /// Free ranges by start.
    by_start: BTreeMap<u32, u32>,
    /// The same ranges by (length, start), for the best fit.
    by_size: BTreeSet<(u32, u32)>,
    /// Freed but possibly still read by a frame in flight, in the order they were freed (tags never decrease).
    deferred: VecDeque<Deferred>,
    /// Units handed out and not yet freed.
    live: u32,
}

impl RangeAlloc {
    pub fn new(capacity: u32) -> RangeAlloc {
        let mut a = RangeAlloc { capacity: 0, by_start: BTreeMap::new(), by_size: BTreeSet::new(), deferred: VecDeque::new(), live: 0 };
        a.grow(capacity);
        a
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// Units handed out and not freed.
    pub fn live(&self) -> u32 {
        self.live
    }

    /// Units freed but still held back.
    pub fn deferred_units(&self) -> u32 {
        self.deferred.iter().map(|d| d.len).sum()
    }

    pub fn free_units(&self) -> u32 {
        self.by_start.values().sum()
    }

    pub fn largest_free(&self) -> u32 {
        self.by_size.iter().next_back().map_or(0, |&(len, _)| len)
    }

    /// The number of separate free ranges (a fragmentation measure).
    pub fn fragments(&self) -> usize {
        self.by_start.len()
    }

    /// Nothing live and nothing held back: the arena can be dropped.
    pub fn is_idle(&self) -> bool {
        self.live == 0 && self.deferred.is_empty()
    }

    fn insert_free(&mut self, start: u32, len: u32) {
        debug_assert!(len > 0);
        let (mut start, mut len) = (start, len);
        // merge with the free range just before
        if let Some((&ps, &pl)) = self.by_start.range(..start).next_back() {
            if ps + pl == start {
                self.by_start.remove(&ps);
                self.by_size.remove(&(pl, ps));
                start = ps;
                len += pl;
            }
        }
        // and with the one just after
        if let Some(&nl) = self.by_start.get(&(start + len)) {
            self.by_start.remove(&(start + len));
            self.by_size.remove(&(nl, start + len));
            len += nl;
        }
        self.by_start.insert(start, len);
        self.by_size.insert((len, start));
    }

    /// The offset of `len` free units (the smallest free range that fits, the lowest among equals), or None: grow the arena.
    pub fn alloc(&mut self, len: u32) -> Option<u32> {
        if len == 0 {
            return None;
        }
        let &(rl, rs) = self.by_size.range((len, 0)..).next()?;
        self.by_size.remove(&(rl, rs));
        self.by_start.remove(&rs);
        if rl > len {
            self.by_start.insert(rs + len, rl - len);
            self.by_size.insert((rl - len, rs + len));
        }
        self.live += len;
        Some(rs)
    }

    /// Adds free space up to `new_capacity` at the end (the buffer behind it is made bigger and the old contents copied: offsets keep
    /// their meaning). A smaller or equal capacity does nothing.
    pub fn grow(&mut self, new_capacity: u32) {
        if new_capacity <= self.capacity {
            return;
        }
        let (start, len) = (self.capacity, new_capacity - self.capacity);
        self.capacity = new_capacity;
        self.insert_free(start, len);
    }

    /// Frees a range now: only for a range no frame can have read (it was never drawn).
    pub fn free_now(&mut self, start: u32, len: u32) {
        debug_assert!(start + len <= self.capacity && self.live >= len);
        self.live -= len;
        self.insert_free(start, len);
    }

    /// Frees a range once the frames up to `tag` are done.
    pub fn free_after(&mut self, start: u32, len: u32, tag: u64) {
        debug_assert!(start + len <= self.capacity && self.live >= len);
        debug_assert!(self.deferred.back().is_none_or(|d| d.tag <= tag), "tags never decrease");
        self.live -= len;
        self.deferred.push_back(Deferred { tag, start, len });
    }

    /// Returns every held-back range whose tag is at most `tag` to the free list; the count of units released.
    pub fn release_upto(&mut self, tag: u64) -> u32 {
        let mut n = 0;
        while let Some(d) = self.deferred.front().copied() {
            if d.tag > tag {
                break;
            }
            self.deferred.pop_front();
            self.insert_free(d.start, d.len);
            n += d.len;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocations_do_not_overlap_and_fill_the_arena_exactly() {
        let mut a = RangeAlloc::new(100);
        let x = a.alloc(30).unwrap();
        let y = a.alloc(30).unwrap();
        let z = a.alloc(40).unwrap();
        assert_eq!((x, y, z), (0, 30, 60));
        assert_eq!(a.alloc(1), None, "full");
        assert_eq!((a.live(), a.free_units()), (100, 0));
        assert_eq!(a.alloc(0), None, "nothing to give");
    }

    #[test]
    fn best_fit_takes_the_smallest_range_that_fits_and_the_lowest_among_equals() {
        let mut a = RangeAlloc::new(100);
        let offs: Vec<u32> = (0..10).map(|_| a.alloc(10).unwrap()).collect();
        // free 20..30 (10), 40..60 (20), 70..80 (10)
        a.free_now(offs[2], 10);
        a.free_now(offs[4], 10);
        a.free_now(offs[5], 10);
        a.free_now(offs[7], 10);
        assert_eq!(a.fragments(), 3);
        // 10 units: two ranges of 10, the lower one wins
        assert_eq!(a.alloc(10), Some(20));
        // 15 units: only the 20-range fits, the remainder 5 stays free at 55
        assert_eq!(a.alloc(15), Some(40));
        assert_eq!(a.alloc(5), Some(55), "the remainder of the split range");
        assert_eq!(a.alloc(10), Some(70));
        assert_eq!(a.free_units(), 0);
    }

    #[test]
    fn freeing_merges_with_both_neighbours() {
        let mut a = RangeAlloc::new(90);
        let (x, y, z) = (a.alloc(30).unwrap(), a.alloc(30).unwrap(), a.alloc(30).unwrap());
        a.free_now(x, 30);
        a.free_now(z, 30);
        assert_eq!(a.fragments(), 2);
        a.free_now(y, 30);
        assert_eq!(a.fragments(), 1, "one range again");
        assert_eq!(a.largest_free(), 90);
        assert_eq!(a.alloc(90), Some(0));
    }

    #[test]
    fn fragmentation_blocks_a_big_allocation_until_the_neighbours_are_freed() {
        let mut a = RangeAlloc::new(64);
        let offs: Vec<u32> = (0..8).map(|_| a.alloc(8).unwrap()).collect();
        for &o in offs.iter().step_by(2) {
            a.free_now(o, 8);
        }
        assert_eq!(a.free_units(), 32);
        assert_eq!(a.largest_free(), 8);
        assert_eq!(a.alloc(16), None, "32 units free, but none 16 long");
        a.free_now(offs[1], 8);
        assert_eq!(a.alloc(16), Some(0), "0..24 is one range now");
        assert_eq!(a.largest_free(), 8);
    }

    #[test]
    fn a_deferred_free_is_held_back_until_its_tag_is_released() {
        let mut a = RangeAlloc::new(20);
        let x = a.alloc(20).unwrap();
        a.free_after(x, 20, 5);
        assert_eq!((a.live(), a.deferred_units(), a.free_units()), (0, 20, 0));
        assert_eq!(a.alloc(1), None, "still in use by a frame in flight");
        assert_eq!(a.release_upto(4), 0, "frame 5 is not done");
        assert!(!a.is_idle());
        assert_eq!(a.release_upto(5), 20);
        assert!(a.is_idle());
        assert_eq!(a.alloc(20), Some(0));
    }

    #[test]
    fn release_goes_in_order_and_stops_at_the_first_tag_too_new() {
        let mut a = RangeAlloc::new(30);
        let offs: Vec<u32> = (0..3).map(|_| a.alloc(10).unwrap()).collect();
        a.free_after(offs[0], 10, 1);
        a.free_after(offs[1], 10, 2);
        a.free_after(offs[2], 10, 3);
        assert_eq!(a.release_upto(2), 20);
        assert_eq!(a.deferred_units(), 10);
        assert_eq!(a.free_units(), 20);
        assert_eq!(a.alloc(20), Some(0), "the two released ranges merged");
        assert_eq!(a.release_upto(9), 10);
    }

    #[test]
    fn growing_adds_space_at_the_end_and_merges_with_a_free_tail() {
        let mut a = RangeAlloc::new(10);
        let x = a.alloc(10).unwrap();
        assert_eq!(a.alloc(5), None);
        a.grow(30);
        assert_eq!(a.capacity(), 30);
        assert_eq!(a.alloc(5), Some(10));
        a.free_now(x, 10);
        a.free_now(10, 5);
        a.grow(40);
        assert_eq!(a.fragments(), 1);
        assert_eq!(a.largest_free(), 40);
        a.grow(20);
        assert_eq!(a.capacity(), 40, "a smaller capacity changes nothing");
    }

    #[test]
    fn growing_to_the_capacity_it_has_adds_no_empty_range() {
        let mut a = RangeAlloc::new(10);
        a.alloc(10).unwrap();
        a.grow(10);
        assert_eq!((a.fragments(), a.free_units(), a.capacity()), (0, 0, 10), "a zero-length range would be a free range");
        assert_eq!(a.alloc(1), None);
    }

    #[test]
    fn a_random_workload_keeps_every_unit_accounted_for_and_ranges_disjoint() {
        // a tiny LCG: the test needs no rand crate
        let mut s = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: u32| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((s >> 33) as u32) % n
        };
        let mut a = RangeAlloc::new(4096);
        let mut held: Vec<(u32, u32)> = Vec::new();
        let mut tag = 0u64;
        for step in 0..4000 {
            match next(3) {
                0 | 1 => {
                    let len = 1 + next(200);
                    if let Some(o) = a.alloc(len) {
                        held.push((o, len));
                    } else {
                        a.grow(a.capacity() + 512);
                    }
                }
                _ => {
                    if !held.is_empty() {
                        let (o, l) = held.swap_remove(next(held.len() as u32) as usize);
                        if next(2) == 0 {
                            a.free_now(o, l);
                        } else {
                            a.free_after(o, l, tag);
                        }
                    }
                }
            }
            if step % 50 == 0 {
                tag += 1;
            }
            if step % 130 == 0 {
                a.release_upto(tag.saturating_sub(1));
            }
            assert_eq!(a.live() + a.free_units() + a.deferred_units(), a.capacity(), "step {step}");
            // no two live ranges overlap
            let mut sorted = held.clone();
            sorted.sort();
            for w in sorted.windows(2) {
                assert!(w[0].0 + w[0].1 <= w[1].0, "step {step}: {:?} overlaps {:?}", w[0], w[1]);
            }
        }
        for (o, l) in held.drain(..) {
            a.free_now(o, l);
        }
        a.release_upto(u64::MAX);
        assert!(a.is_idle());
        assert_eq!(a.fragments(), 1, "everything merged back");
        assert_eq!(a.largest_free(), a.capacity());
    }
}
