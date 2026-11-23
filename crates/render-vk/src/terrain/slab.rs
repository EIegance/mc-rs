//! CLI-WATER-DRAWS: slabs, the shared vertex buffers of the translucent layer's region arenas, without Vulkan (unit-tested).
//!
//! The blended pass draws sections back to front, so sections of many regions interleave, and a draw call is one vertex buffer: with an arena
//! buffer per region the list broke into one `vkCmdDrawIndexedIndirectCount` per run of one region (11k calls a frame at RD 80). The translucent
//! arenas are ranges of a few big buffers instead: consecutive sections in one slab are one draw (`gpuorder`'s segments are runs of one buffer).
//!
//! A slab holds vertices of one stride (the palette form changes it); the ranges are [`RangeAlloc`]'s (best fit, frees held back until the frames
//! that may read them are done). New slabs are as big as everything the stride holds already (so there are O(log) of them), between
//! [`MIN_SLAB_BYTES`] and [`MAX_SLAB_BYTES`]; a request bigger than that gets a slab of its own.

use super::alloc::RangeAlloc;

/// The smallest slab (a world with a little water holds one of these).
pub const MIN_SLAB_BYTES: u64 = 32 << 20;
/// The biggest slab made for a request that fits (below Vulkan's guaranteed `maxBufferSize` of 1 GiB).
pub const MAX_SLAB_BYTES: u64 = 256 << 20;

/// Where a range went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub slab: usize,
    /// The first vertex of the range in the slab.
    pub base: u32,
    /// The slab's size in vertices when this made it (the caller makes its buffer), else None.
    pub new_capacity: Option<u32>,
}

struct Meta {
    stride: u32,
    ranges: RangeAlloc,
}

#[derive(Default)]
pub struct SlabPlan {
    slabs: Vec<Option<Meta>>,
}

impl SlabPlan {
    /// A range of `n` vertices of `stride` bytes: in the first slab of that stride with room (the oldest slabs fill first), else in a new one.
    pub fn alloc(&mut self, stride: u32, n: u32) -> Placed {
        for (slab, m) in self.slabs.iter_mut().enumerate() {
            if let Some(m) = m.as_mut().filter(|m| m.stride == stride) {
                if let Some(base) = m.ranges.alloc(n) {
                    return Placed { slab, base, new_capacity: None };
                }
            }
        }
        let held: u64 = self.slabs.iter().flatten().filter(|m| m.stride == stride).map(|m| u64::from(m.ranges.capacity())).sum();
        let capacity = new_slab_capacity(stride, n, held);
        let mut ranges = RangeAlloc::new(capacity);
        let base = ranges.alloc(n).expect("a new slab holds the request");
        let meta = Some(Meta { stride, ranges });
        let slab = match self.slabs.iter().position(Option::is_none) {
            Some(i) => {
                self.slabs[i] = meta;
                i
            }
            None => {
                self.slabs.push(meta);
                self.slabs.len() - 1
            }
        };
        Placed { slab, base, new_capacity: Some(capacity) }
    }

    /// Takes a slab back that `alloc` made when its buffer could not be (the range was never used).
    pub fn forget(&mut self, slab: usize) {
        if let Some(m) = self.slabs.get_mut(slab) {
            *m = None;
        }
    }

    /// Frees a range once the frames up to `tag` are done.
    pub fn free_after(&mut self, slab: usize, base: u32, n: u32, tag: u64) {
        if let Some(m) = self.slabs.get_mut(slab).and_then(Option::as_mut) {
            m.ranges.free_after(base, n, tag);
        }
    }

    /// Frees a range now (nothing read it).
    pub fn free_now(&mut self, slab: usize, base: u32, n: u32) {
        if let Some(m) = self.slabs.get_mut(slab).and_then(Option::as_mut) {
            m.ranges.free_now(base, n);
        }
    }

    /// Hands back the ranges held until `tag` or earlier; the slabs left with nothing in them are dropped, and their numbers returned (the caller
    /// destroys the buffers).
    pub fn release_upto(&mut self, tag: u64) -> Vec<usize> {
        let mut gone = Vec::new();
        for (i, m) in self.slabs.iter_mut().enumerate() {
            if let Some(meta) = m.as_mut() {
                meta.ranges.release_upto(tag);
                if meta.ranges.is_idle() {
                    *m = None;
                    gone.push(i);
                }
            }
        }
        gone
    }

    /// Slabs alive.
    pub fn count(&self) -> usize {
        self.slabs.iter().flatten().count()
    }

    /// Vertices live in slab `slab` (tests).
    #[cfg(test)]
    fn live(&self, slab: usize) -> u32 {
        self.slabs[slab].as_ref().map_or(0, |m| m.ranges.live())
    }
}

/// The size in vertices of a new slab of `stride`-byte vertices for a request of `n`, when the slabs of that stride hold `held` vertices.
pub fn new_slab_capacity(stride: u32, n: u32, held: u64) -> u32 {
    let stride = u64::from(stride.max(1));
    let want = (held * stride).clamp(MIN_SLAB_BYTES, MAX_SLAB_BYTES) / stride;
    // (the vertex index of a draw is an i32)
    want.max(u64::from(n)).min(i32::MAX as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_request_makes_a_slab_of_the_minimum_size() {
        let mut p = SlabPlan::default();
        let a = p.alloc(28, 1000);
        assert_eq!((a.slab, a.base, a.new_capacity), (0, 0, Some((MIN_SLAB_BYTES / 28) as u32)));
        let b = p.alloc(28, 500);
        assert_eq!((b.slab, b.base, b.new_capacity), (0, 1000, None));
    }

    #[test]
    fn a_full_slab_makes_the_next_as_big_as_everything_held_up_to_the_maximum() {
        let mut p = SlabPlan::default();
        let cap = (MIN_SLAB_BYTES / 28) as u32;
        assert_eq!(p.alloc(28, cap).new_capacity, Some(cap));
        let b = p.alloc(28, 10);
        assert_eq!((b.slab, b.new_capacity), (1, Some(cap)));
        // 32 + 32 held: the next is 64 MiB, then 128, then 256, then 256 again
        let held = |slabs: &[u32]| slabs.iter().map(|&c| u64::from(c)).sum::<u64>();
        let c = new_slab_capacity(28, 1, held(&[cap, cap]));
        assert_eq!(u64::from(c), 2 * u64::from(cap));
        let d = new_slab_capacity(28, 1, held(&[cap, cap, c]));
        assert_eq!(u64::from(d), 4 * u64::from(cap));
        let e = new_slab_capacity(28, 1, held(&[cap, cap, c, d, d]));
        assert!(u64::from(e) * 28 <= MAX_SLAB_BYTES);
    }

    #[test]
    fn a_request_bigger_than_the_maximum_gets_a_slab_of_its_own_size() {
        let mut p = SlabPlan::default();
        let n = (MAX_SLAB_BYTES / 28) as u32 + 5;
        let a = p.alloc(28, n);
        assert_eq!(a.new_capacity, Some(n));
    }

    #[test]
    fn strides_do_not_share_a_slab() {
        let mut p = SlabPlan::default();
        let a = p.alloc(28, 10);
        let b = p.alloc(16, 10);
        assert_ne!(a.slab, b.slab);
        assert_eq!(b.base, 0);
    }

    #[test]
    fn a_freed_range_is_reused_after_its_tag_and_an_empty_slab_is_dropped() {
        let mut p = SlabPlan::default();
        let a = p.alloc(28, 100);
        let b = p.alloc(28, 100);
        p.free_after(a.slab, a.base, 100, 5);
        assert_eq!(p.live(0), 100);
        // held back: the next range does not take the freed one
        assert_eq!(p.alloc(28, 100).base, 200);
        assert!(p.release_upto(4).is_empty());
        assert!(p.release_upto(5).is_empty());
        assert_eq!(p.alloc(28, 100).base, 0);
        p.free_now(0, b.base, 100);
        p.free_now(0, 0, 100);
        p.free_now(0, 200, 100);
        assert_eq!(p.release_upto(9), vec![0]);
        assert_eq!(p.count(), 0);
        // the number is reused
        assert_eq!(p.alloc(28, 1).slab, 0);
    }

    #[test]
    fn a_forgotten_slab_is_gone() {
        let mut p = SlabPlan::default();
        let a = p.alloc(28, 10);
        p.forget(a.slab);
        assert_eq!(p.count(), 0);
    }
}
