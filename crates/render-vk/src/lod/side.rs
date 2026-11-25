//! LOD-SIDEBUF: the bookkeeping of the side-data buffer (binding 9 of `lod.wgsl`): two regions of fixed-size slots, so a section with its light plane (11k words)
//! and a section with the occupancy alone (1.2k words) never fragment each other, and the plane slots cannot be eaten by the occupancy of far sections. Pure
//! bookkeeping (offsets, no Vulkan), unit-tested without a device.

use super::{SIDE_LIGHT_SECTION_WORDS, SIDE_SECTION_WORDS};
use crate::terrain::alloc::RangeAlloc;

/// How many sections the side buffer holds: occupancy-only slots (sections of the AO levels, `mc_lod::mesh::AO_MAX_LEVEL`) and light-plane slots (level-0 sections near the
/// real chunks, `client::lod_render` decides which). A plane section takes a plane slot and no occupancy slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideBudget {
    pub occ_slots: u32,
    pub plane_slots: u32,
}

impl SideBudget {
    /// A discrete GPU: 19k occupancy sections (the 0.7.21 buffer held ~19k) and 768 planes, 123 MiB, below the 128 MiB every device's storage binding allows.
    pub const BIG: SideBudget = SideBudget { occ_slots: 19_000, plane_slots: 768 };
    /// An integrated GPU or a software device: the memory is the system's, so less (12k occupancy sections and 512 planes, 83 MiB).
    pub const SMALL: SideBudget = SideBudget { occ_slots: 12_288, plane_slots: 512 };

    pub fn for_device(discrete: bool) -> SideBudget {
        if discrete {
            Self::BIG
        } else {
            Self::SMALL
        }
    }

    /// Words of the whole buffer.
    pub fn words(self) -> u32 {
        self.occ_slots * SIDE_SECTION_WORDS + self.plane_slots * SIDE_LIGHT_SECTION_WORDS
    }
}

/// The two regions: the occupancy slots first, the plane slots after them. Offsets are absolute (words of the buffer).
pub struct SideAlloc {
    occ: RangeAlloc,
    plane: RangeAlloc,
    plane_base: u32,
    words: u32,
}

impl SideAlloc {
    pub fn new(b: SideBudget) -> SideAlloc {
        let plane_base = b.occ_slots * SIDE_SECTION_WORDS;
        SideAlloc { occ: RangeAlloc::new(plane_base), plane: RangeAlloc::new(b.plane_slots * SIDE_LIGHT_SECTION_WORDS), plane_base, words: b.words() }
    }

    pub fn words(&self) -> u32 {
        self.words
    }

    /// A slot for a section with the occupancy alone.
    pub fn alloc_occ(&mut self) -> Option<u32> {
        self.occ.alloc(SIDE_SECTION_WORDS)
    }

    /// A slot for a section with its light plane.
    pub fn alloc_plane(&mut self) -> Option<u32> {
        self.plane.alloc(SIDE_LIGHT_SECTION_WORDS).map(|f| f + self.plane_base)
    }

    /// Whether [`SideAlloc::alloc_plane`] would succeed now.
    pub fn plane_free(&self) -> bool {
        self.plane.largest_free() >= SIDE_LIGHT_SECTION_WORDS
    }

    /// Words in use in both regions.
    pub fn live(&self) -> u32 {
        self.occ.live() + self.plane.live()
    }

    /// Plane slots in use.
    pub fn planes_live(&self) -> u32 {
        self.plane.live() / SIDE_LIGHT_SECTION_WORDS
    }

    fn region(&mut self, first: u32, len: u32) -> (&mut RangeAlloc, u32) {
        if len == SIDE_LIGHT_SECTION_WORDS {
            (&mut self.plane, first - self.plane_base)
        } else {
            (&mut self.occ, first)
        }
    }

    pub fn free_now(&mut self, first: u32, len: u32) {
        let (r, f) = self.region(first, len);
        r.free_now(f, len);
    }

    pub fn free_after(&mut self, first: u32, len: u32, tag: u64) {
        let (r, f) = self.region(first, len);
        r.free_after(f, len, tag);
    }

    pub fn release_upto(&mut self, tag: u64) {
        self.occ.release_upto(tag);
        self.plane.release_upto(tag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LOD-SIDEBUF: the rig of the diagnosis (0.7.21 on the PC) ended with 6.8k sections drawing without AO and 3.5k evicted at 4k-9k resident sections, because every
    /// level-0/1 section took an 11k-word plane. Now the occupancy of every resident section of the rig has a slot and the planes have a region of their own.
    #[test]
    fn the_buffer_holds_the_rigs_resident_sections_without_an_eviction_on_both_tiers() {
        for b in [SideBudget::BIG, SideBudget::SMALL] {
            let mut a = SideAlloc::new(b);
            for i in 0..9_000 {
                assert!(a.alloc_occ().is_some(), "occupancy slot {i} of 9000 ({b:?})");
            }
            // (and the near sections' planes on top: they do not compete with the occupancy)
            for i in 0..400 {
                assert!(a.alloc_plane().is_some(), "plane slot {i} of 400 ({b:?})");
            }
            assert!(a.words() as u64 * 4 <= 128 << 20, "within the guaranteed storage binding range: {} MiB", (a.words() as u64 * 4) >> 20);
        }
    }

    #[test]
    fn the_regions_are_separate_and_a_free_returns_to_its_own() {
        let mut a = SideAlloc::new(SideBudget { occ_slots: 2, plane_slots: 1 });
        let (o0, o1) = (a.alloc_occ().unwrap(), a.alloc_occ().unwrap());
        assert_eq!(a.alloc_occ(), None, "the occupancy region is full");
        let p = a.alloc_plane().expect("the plane region is not touched by it");
        assert!(p >= 2 * SIDE_SECTION_WORDS, "planes live after the occupancy slots");
        assert_eq!(a.alloc_plane(), None);
        assert!(!a.plane_free());
        assert_eq!(a.live(), 2 * SIDE_SECTION_WORDS + SIDE_LIGHT_SECTION_WORDS);
        a.free_after(p, SIDE_LIGHT_SECTION_WORDS, 5);
        assert!(!a.plane_free(), "held back for the frames in flight");
        a.release_upto(5);
        assert!(a.plane_free());
        assert_eq!(a.alloc_plane(), Some(p));
        a.free_now(o1, SIDE_SECTION_WORDS);
        assert_eq!(a.alloc_occ(), Some(o1));
        assert_ne!(o0, o1);
        assert_eq!(a.planes_live(), 1);
    }
}
