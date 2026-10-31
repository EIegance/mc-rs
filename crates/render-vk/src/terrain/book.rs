//! The terrain's bookkeeping without Vulkan: which section lives in which region arena at which offset, and which entry of the GPU
//! section table it owns. A region is 8 x 8 chunk columns x 16 sections (D4); each has one arena per layer (0 opaque and cut-out, 1
//! translucent). Removing a section defers the free of its ranges and of its table slot by the frames in flight (the `tag` is the
//! number of frames submitted when it was removed).

use std::collections::{HashMap, VecDeque};

use super::alloc::RangeAlloc;
use super::vertex::{CompactLayer, BUCKETS, SOLID_FIRST};

/// Section coordinates (chunk x, section y, chunk z).
pub type SectionKey = (i32, i32, i32);
/// A region: chunk x >> 3, chunk z >> 3 (all 16 sections of the column group).
pub type RegionKey = (i32, i32);

/// WG-D6: the vertical range of the world being drawn, in blocks (`min_y`, `max_y`; vanilla 0 and 256). A region's box in the draw culling spans it, and
/// a column of a world with bands has sections below 0 and from 16 on. Process-wide like the atlas' solid map: one world is drawn at a time; the game
/// sets it when the world's bounds are known (`TerrainSink::set_section_range`).
static WORLD_Y: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(256 << 32);

pub fn set_world_y(min_y: i32, max_y: i32) {
    WORLD_Y.store(((max_y as u32 as u64) << 32) | min_y as u32 as u64, std::sync::atomic::Ordering::Relaxed);
}

/// The vertical range set by [`set_world_y`] (default `0..256`).
pub fn world_y() -> (i32, i32) {
    let v = WORLD_Y.load(std::sync::atomic::Ordering::Relaxed);
    (v as u32 as i32, (v >> 32) as u32 as i32)
}

pub const LAYERS: usize = 2;
/// The first capacity of an arena: 64 Ki vertices = 1 MiB.
pub const INITIAL_ARENA_VERTICES: u32 = 1 << 16;
/// The first capacity of the palette buffer: 64 Ki words = 256 KiB.
pub const INITIAL_PALETTE_WORDS: u32 = 1 << 16;

pub fn region_of(key: SectionKey) -> RegionKey {
    (key.0 >> 3, key.2 >> 3)
}

/// Where a layer's vertices are in its region arena (counted in vertices).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub first: u32,
    pub count: u32,
}

/// What the draw path needs to know about one layer of a section besides where its vertices are (VK10): the quads per facing bucket, the
/// plane bounds of the buckets (the back-face test) and the bounds of the vertices (the frustum test). See `vertex::CompactLayer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LayerShape {
    pub facing_mask: u8,
    pub bucket_quads: [u32; BUCKETS],
    pub planes: [i16; 6],
    pub bounds_min: [i16; 3],
    pub bounds_max: [i16; 3],
}

impl LayerShape {
    pub fn of(l: &CompactLayer) -> LayerShape {
        LayerShape { facing_mask: l.facing_mask, bucket_quads: l.bucket_quads, planes: l.planes, bounds_min: l.bounds_min, bounds_max: l.bounds_max }
    }

    /// Quads in all buckets.
    pub fn quads(&self) -> u32 {
        self.bucket_quads.iter().sum()
    }

    /// Quads in the solid buckets (SOD-10).
    pub fn solid_quads(&self) -> u32 {
        self.bucket_quads[SOLID_FIRST..].iter().sum()
    }
}

impl SectionRec {
    /// Quads in the solid buckets of the section's opaque layer.
    pub fn solid_quads(&self) -> u64 {
        u64::from(self.shapes[0].solid_quads())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectionRec {
    pub key: SectionKey,
    pub lod: u8,
    pub region: RegionKey,
    pub places: [Option<Place>; LAYERS],
    /// Where each layer's palette is in the palette buffer (SOD-5; counted in `u32` words; `None` in the 28-byte vertex mode).
    pub pal: [Option<Place>; LAYERS],
    pub shapes: [LayerShape; LAYERS],
    pub facing_mask: [u8; LAYERS],
    /// Seconds since the terrain was made, when the section was made drawable (the fade of VK-F1 reads it).
    pub first_drawn: f32,
}

#[derive(Debug)]
pub struct Region {
    pub arenas: [RangeAlloc; LAYERS],
    pub sections: u32,
    /// The region's number in the GPU culling's tables (`Book::region_slots`): dense, reused once the region is gone (VK11).
    pub slot: u32,
    /// Sections that have a layer, per layer (the room the GPU culling gives the region's commands).
    pub layer_sections: [u32; LAYERS],
}

impl Region {
    fn new(slot: u32) -> Region {
        Region { arenas: [RangeAlloc::new(INITIAL_ARENA_VERTICES), RangeAlloc::new(INITIAL_ARENA_VERTICES)], sections: 0, slot, layer_sections: [0; LAYERS] }
    }
}

/// What `insert` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inserted {
    /// The section's table slot.
    pub slot: u32,
    pub region: RegionKey,
    /// The region's slot in the GPU culling's tables.
    pub region_slot: u32,
}

pub struct Book {
    slots: Vec<Option<SectionRec>>,
    /// Slots ready for reuse.
    free_slots: Vec<u32>,
    /// Freed slots that a frame in flight may still read: (tag, slot).
    held_slots: VecDeque<(u64, u32)>,
    by_key: HashMap<SectionKey, u32>,
    regions: HashMap<RegionKey, Region>,
    /// The region of each region slot (VK11): the number of slots is the length, free ones are `None`.
    region_slots: Vec<Option<RegionKey>>,
    free_region_slots: Vec<u32>,
    /// Per table slot, bit `l` set while the section has layer `l` (the GPU culling's list filter; a read of one byte).
    layer_masks: Vec<u8>,
    /// Per table slot, the region slot of the section (SOD-7: the translucent list is cut into runs of one region without a look at the record).
    region_slot_of: Vec<u32>,
    /// Per table slot, the section's key (SOD-7: the ordered translucent pass boxes the runs of its list without a look at the record).
    key_of: Vec<SectionKey>,
    /// Per layer and table slot, the vertex bounds of the layer (min xyz, max xyz; 1/1024 block, section-relative; zeros while the layer is absent).
    bounds_of: [Vec<[i16; 6]>; LAYERS],
    /// The palettes of the sections (SOD-5), one buffer for all regions: counted in `u32` words.
    palette: RangeAlloc,
    /// Quads in the solid buckets of the opaque layers of the live sections (SOD-10).
    solid_quads: u64,
}

impl Default for Book {
    fn default() -> Book {
        Book {
            slots: Vec::new(),
            free_slots: Vec::new(),
            held_slots: VecDeque::new(),
            by_key: HashMap::new(),
            regions: HashMap::new(),
            region_slots: Vec::new(),
            free_region_slots: Vec::new(),
            layer_masks: Vec::new(),
            region_slot_of: Vec::new(),
            key_of: Vec::new(),
            bounds_of: Default::default(),
            palette: RangeAlloc::new(INITIAL_PALETTE_WORDS),
            solid_quads: 0,
        }
    }
}

/// The new capacity of an arena that cannot hold `need` more vertices: at least half as much again.
pub fn grown_capacity(capacity: u32, need: u32) -> u32 {
    capacity.saturating_add(need.max(capacity / 2)).max(INITIAL_ARENA_VERTICES)
}

impl Book {
    pub fn new() -> Book {
        Book::default()
    }

    /// The number of table slots ever made (the table's length).
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn section_count(&self) -> usize {
        self.by_key.len()
    }

    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// The layers (bit `l` = layer `l`) the section in table slot `slot` has; 0 for a free slot.
    pub fn layer_mask(&self, slot: u32) -> u8 {
        self.layer_masks.get(slot as usize).copied().unwrap_or(0)
    }

    /// The region slot (`Region::slot`) of the section in table slot `slot`; meaningful while the slot is in use.
    pub fn region_slot_of(&self, slot: u32) -> u32 {
        self.region_slot_of.get(slot as usize).copied().unwrap_or(u32::MAX)
    }

    /// The key of the section in table slot `slot`; meaningful while the slot is in use.
    pub fn key_of(&self, slot: u32) -> SectionKey {
        self.key_of.get(slot as usize).copied().unwrap_or_default()
    }

    /// The vertex bounds of layer `layer` of the section in table slot `slot` (`LayerShape::bounds_min` then `bounds_max`).
    pub fn bounds_of(&self, slot: u32, layer: usize) -> [i16; 6] {
        self.bounds_of[layer].get(slot as usize).copied().unwrap_or_default()
    }

    /// The number of region slots ever made (the length of the GPU culling's per-region tables).
    pub fn region_slot_count(&self) -> usize {
        self.region_slots.len()
    }

    /// The region in a region slot, if the slot is in use.
    pub fn region_in_slot(&self, slot: u32) -> Option<RegionKey> {
        self.region_slots.get(slot as usize).copied().flatten()
    }

    pub fn slot_of(&self, key: SectionKey) -> Option<u32> {
        self.by_key.get(&key).copied()
    }

    pub fn section(&self, slot: u32) -> Option<&SectionRec> {
        self.slots.get(slot as usize).and_then(Option::as_ref)
    }

    /// The live sections with their table slots.
    pub fn live_sections(&self) -> impl Iterator<Item = (u32, &SectionRec)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|r| (i as u32, r)))
    }

    /// The table slots there are (live or free): the audit walks them in steps.
    pub fn slot_count(&self) -> u32 {
        self.slots.len().min(u32::MAX as usize) as u32
    }

    /// The live sections among the table slots `from..to`, with their slots.
    pub fn live_sections_in(&self, from: u32, to: u32) -> impl Iterator<Item = (u32, &SectionRec)> {
        let (from, to) = (from as usize, (to as usize).min(self.slots.len()));
        let from = from.min(to);
        self.slots[from..to].iter().enumerate().filter_map(move |(i, s)| s.as_ref().map(|r| ((from + i) as u32, r)))
    }

    pub fn region(&self, key: RegionKey) -> Option<&Region> {
        self.regions.get(&key)
    }

    /// Quads in the solid buckets of the live sections' opaque layers (SOD-10): nonzero while some section was meshed with the split.
    pub fn solid_quads(&self) -> u64 {
        self.solid_quads
    }

    pub fn regions(&self) -> impl Iterator<Item = (&RegionKey, &Region)> {
        self.regions.iter()
    }

    /// The time `key` is to carry in its table entry when it is made drawable at `now` (FADE-IN): the one it already has when the section is there (a
    /// rebuild after a block change keeps its place in the fade), else `now`.
    pub fn first_drawn_for(&self, key: SectionKey, now: f32) -> f32 {
        self.by_key.get(&key).and_then(|&s| self.slots.get(s as usize)).and_then(Option::as_ref).map_or(now, |r| r.first_drawn)
    }

    /// Makes `key` drawable with `counts` vertices per layer (None: the layer draws nothing). A section already there is removed first.
    /// Arenas that are full grow (the caller makes the buffer behind them match: `Region::arenas[l].capacity()`).
    pub fn insert(&mut self, key: SectionKey, lod: u8, counts: [Option<u32>; LAYERS], shapes: [LayerShape; LAYERS], first_drawn: f32, tag: u64) -> Inserted {
        if let Some(old) = self.by_key.get(&key).copied() {
            self.remove(old, tag);
        }
        let region_key = region_of(key);
        if !self.regions.contains_key(&region_key) {
            let rs = match self.free_region_slots.pop() {
                Some(s) => {
                    self.region_slots[s as usize] = Some(region_key);
                    s
                }
                None => {
                    self.region_slots.push(Some(region_key));
                    (self.region_slots.len() - 1) as u32
                }
            };
            self.regions.insert(region_key, Region::new(rs));
        }
        let region = self.regions.get_mut(&region_key).expect("the region was just made");
        let mut places = [None; LAYERS];
        for (l, count) in counts.iter().enumerate() {
            let Some(count) = *count else { continue };
            let arena = &mut region.arenas[l];
            let first = match arena.alloc(count) {
                Some(f) => f,
                None => {
                    let grown = grown_capacity(arena.capacity(), count);
                    arena.grow(grown);
                    arena.alloc(count).expect("a grown arena has room for the allocation that made it grow")
                }
            };
            places[l] = Some(Place { first, count });
            region.layer_sections[l] += 1;
        }
        region.sections += 1;
        let region_slot = region.slot;
        let mask = places.iter().enumerate().fold(0u8, |m, (l, p)| m | u8::from(p.is_some()) << l);
        let facing_mask = shapes.map(|s| s.facing_mask);
        let rec = SectionRec { key, lod, region: region_key, places, pal: [None; LAYERS], shapes, facing_mask, first_drawn };
        self.solid_quads += rec.solid_quads();
        let slot = match self.free_slots.pop() {
            Some(s) => {
                self.slots[s as usize] = Some(rec);
                s
            }
            None => {
                self.slots.push(Some(rec));
                self.layer_masks.push(0);
                self.region_slot_of.push(0);
                self.key_of.push(key);
                for b in &mut self.bounds_of {
                    b.push([0; 6]);
                }
                (self.slots.len() - 1) as u32
            }
        };
        self.layer_masks[slot as usize] = mask;
        self.region_slot_of[slot as usize] = region_slot;
        self.key_of[slot as usize] = key;
        for (l, b) in self.bounds_of.iter_mut().enumerate() {
            let s = &shapes[l];
            b[slot as usize] = if places[l].is_some() { [s.bounds_min[0], s.bounds_min[1], s.bounds_min[2], s.bounds_max[0], s.bounds_max[1], s.bounds_max[2]] } else { [0; 6] };
        }
        self.by_key.insert(key, slot);
        Inserted { slot, region: region_key, region_slot }
    }

    /// The palette buffer's logical capacity in words.
    pub fn palette_capacity(&self) -> u32 {
        self.palette.capacity()
    }

    /// Words of palettes in use by live sections.
    pub fn palette_live_words(&self) -> u32 {
        self.palette.live()
    }

    /// Reserves `words` words of the palette buffer for layer `layer` of the section in `slot` (SOD-5), growing the logical buffer when it is full (the
    /// caller makes the buffer behind it match: [`Book::palette_capacity`]). A palette the layer already had is freed first. `None` for a slot with no section.
    pub fn set_palette(&mut self, slot: u32, layer: usize, words: u32, tag: u64) -> Option<Place> {
        let old = self.slots.get_mut(slot as usize)?.as_mut()?.pal[layer].take();
        if let Some(p) = old {
            self.palette.free_after(p.first, p.count, tag);
        }
        let first = match self.palette.alloc(words) {
            Some(f) => f,
            None => {
                let grown = grown_capacity(self.palette.capacity(), words);
                self.palette.grow(grown);
                self.palette.alloc(words).expect("a grown palette buffer has room for the allocation that made it grow")
            }
        };
        let place = Place { first, count: words };
        self.slots.get_mut(slot as usize)?.as_mut()?.pal[layer] = Some(place);
        Some(place)
    }

    /// Removes the section in `slot`: its ranges and its slot come back once the frames up to `tag` are done. Returns the record.
    pub fn remove(&mut self, slot: u32, tag: u64) -> Option<SectionRec> {
        let rec = self.slots.get_mut(slot as usize)?.take()?;
        self.solid_quads -= rec.solid_quads();
        self.layer_masks[slot as usize] = 0;
        self.by_key.remove(&rec.key);
        if let Some(region) = self.regions.get_mut(&rec.region) {
            region.sections -= 1;
            for (l, place) in rec.places.iter().enumerate() {
                if let Some(p) = place {
                    region.arenas[l].free_after(p.first, p.count, tag);
                    region.layer_sections[l] -= 1;
                }
            }
        }
        for p in rec.pal.iter().flatten() {
            self.palette.free_after(p.first, p.count, tag);
        }
        self.held_slots.push_back((tag, slot));
        Some(rec)
    }

    /// Hands back the ranges and slots freed at `tag` or before. A region with no section and nothing held back is dropped; its key is
    /// returned so that the buffers behind it can go.
    pub fn release_upto(&mut self, tag: u64) -> Vec<RegionKey> {
        while let Some(&(t, slot)) = self.held_slots.front() {
            if t > tag {
                break;
            }
            self.held_slots.pop_front();
            self.free_slots.push(slot);
        }
        self.palette.release_upto(tag);
        let mut gone = Vec::new();
        for (key, region) in self.regions.iter_mut() {
            for a in &mut region.arenas {
                a.release_upto(tag);
            }
            if region.sections == 0 && region.arenas.iter().all(RangeAlloc::is_idle) {
                gone.push(*key);
            }
        }
        for k in &gone {
            if let Some(r) = self.regions.remove(k) {
                self.region_slots[r.slot as usize] = None;
                self.free_region_slots.push(r.slot);
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(book: &mut Book, key: SectionKey, n0: Option<u32>, n1: Option<u32>, tag: u64) -> Inserted {
        book.insert(key, 0, [n0, n1], [LayerShape::default(); LAYERS], 0.0, tag)
    }

    /// What the renderer's `upload_section` does with the time (FADE-IN): `first_drawn_for`, then `insert` with it.
    fn upload(book: &mut Book, key: SectionKey, now: f32, tag: u64) -> Inserted {
        let first_drawn = book.first_drawn_for(key, now);
        book.insert(key, 0, [Some(8), None], [LayerShape::default(); LAYERS], first_drawn, tag)
    }

    #[test]
    fn a_rebuild_keeps_the_time_the_section_was_first_drawn_so_it_does_not_fade_again() {
        let mut b = Book::new();
        let first = upload(&mut b, (3, 4, 5), 10.0, 0);
        assert_eq!(b.section(first.slot).unwrap().first_drawn, 10.0);
        // a block change: the section is meshed again 30 seconds later, in the same place or another slot
        let again = upload(&mut b, (3, 4, 5), 40.0, 1);
        assert_eq!(b.section(again.slot).unwrap().first_drawn, 10.0, "the fade does not restart");
        let third = upload(&mut b, (3, 4, 5), 99.0, 2);
        assert_eq!(b.section(third.slot).unwrap().first_drawn, 10.0);
    }

    #[test]
    fn sections_loaded_at_the_same_time_fade_together_and_a_reload_fades_anew() {
        let mut b = Book::new();
        let slots: Vec<u32> = (0..4).map(|i| upload(&mut b, (i, 0, 0), 5.5, 0).slot).collect();
        assert!(slots.iter().all(|&s| b.section(s).unwrap().first_drawn == 5.5));
        // an unrelated section made later has its own time
        let late = upload(&mut b, (9, 0, 0), 7.0, 0);
        assert_eq!(b.section(late.slot).unwrap().first_drawn, 7.0);
        // the chunk is unloaded and comes back: a new section, a new fade
        b.remove(slots[0], 0);
        let back = upload(&mut b, (0, 0, 0), 20.0, 1);
        assert_eq!(b.section(back.slot).unwrap().first_drawn, 20.0);
        // an empty book (no section, a key never seen) takes the time it is given
        assert_eq!(Book::new().first_drawn_for((1, 2, 3), 3.25), 3.25);
    }

    #[test]
    fn a_region_is_eight_by_eight_columns_and_all_sixteen_sections() {
        assert_eq!(region_of((0, 0, 0)), (0, 0));
        assert_eq!(region_of((7, 15, 7)), (0, 0));
        assert_eq!(region_of((8, 0, 7)), (1, 0));
        assert_eq!(region_of((7, 3, 8)), (0, 1));
        assert_eq!(region_of((-1, 9, -1)), (-1, -1), "arithmetic shift: columns below zero are in region -1");
        assert_eq!(region_of((-8, 0, -9)), (-1, -2));
        assert_eq!(region_of((3, 0, 3)), region_of((3, 15, 3)), "the height does not split a region");
    }

    #[test]
    fn sections_of_a_region_share_its_arenas_and_do_not_overlap() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(100), Some(40), 0);
        let c = one(&mut b, (1, 0, 0), Some(60), None, 0);
        assert_eq!((a.region, c.region), ((0, 0), (0, 0)));
        assert_eq!((b.region_count(), b.section_count()), (1, 2));
        let (ra, rc) = (b.section(a.slot).unwrap(), b.section(c.slot).unwrap());
        assert_eq!(ra.places[0], Some(Place { first: 0, count: 100 }));
        assert_eq!(rc.places[0], Some(Place { first: 100, count: 60 }));
        assert_eq!(ra.places[1], Some(Place { first: 0, count: 40 }));
        assert_eq!(rc.places[1], None, "a layer that draws nothing has no range");
        // a section of another region starts its own arena
        let d = one(&mut b, (8, 2, 0), Some(10), None, 0);
        assert_eq!(b.section(d.slot).unwrap().places[0], Some(Place { first: 0, count: 10 }));
        assert_eq!(b.region_count(), 2);
    }

    #[test]
    fn table_slots_are_distinct_and_lookup_by_key_works() {
        let mut b = Book::new();
        let s: Vec<u32> = (0..5).map(|i| one(&mut b, (i, 0, 0), Some(4), None, 0).slot).collect();
        assert_eq!(s, vec![0, 1, 2, 3, 4]);
        assert_eq!(b.slot_count(), 5);
        assert_eq!(b.slot_of((3, 0, 0)), Some(3));
        assert_eq!(b.slot_of((9, 0, 0)), None);
        assert_eq!(b.section(3).unwrap().key, (3, 0, 0));
    }

    #[test]
    fn a_removed_sections_slot_and_ranges_are_held_back_until_the_frames_are_done() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(100), None, 0);
        let _keep = one(&mut b, (1, 0, 0), Some(100), None, 0);
        // removed with 3 frames submitted: frames up to 3 may read it
        let rec = b.remove(a.slot, 3).unwrap();
        assert_eq!(rec.key, (0, 0, 0));
        assert_eq!(b.section(a.slot), None);
        assert_eq!(b.slot_of((0, 0, 0)), None);
        // a new section does not get the slot or the range yet
        let n = one(&mut b, (2, 0, 0), Some(100), None, 3);
        assert_eq!(n.slot, 2);
        assert_eq!(b.section(n.slot).unwrap().places[0], Some(Place { first: 200, count: 100 }));
        assert!(b.release_upto(2).is_empty());
        let n2 = one(&mut b, (3, 0, 0), Some(100), None, 3);
        assert_eq!(n2.slot, 3, "frame 3 is not done");
        // frame 3 is done: the old slot and the old range are back
        b.release_upto(3);
        let n3 = one(&mut b, (4, 0, 0), Some(50), None, 4);
        assert_eq!(n3.slot, 0);
        assert_eq!(b.section(n3.slot).unwrap().places[0], Some(Place { first: 0, count: 50 }), "the best fit is the freed hole");
    }

    #[test]
    fn a_palette_is_held_back_with_its_section_and_the_buffer_grows_when_it_is_full() {
        let mut b = Book::new();
        let cap = b.palette_capacity();
        let a = one(&mut b, (0, 0, 0), Some(10), Some(10), 0);
        let p0 = b.set_palette(a.slot, 0, 300, 0).unwrap();
        let p1 = b.set_palette(a.slot, 1, 40, 0).unwrap();
        assert_eq!((p0.first, p1.first, b.palette_live_words()), (0, 300, 340));
        assert_eq!(b.section(a.slot).unwrap().pal, [Some(p0), Some(p1)]);
        // a second palette for the same layer frees the first (held back to frame 1)
        let p0b = b.set_palette(a.slot, 0, 100, 1).unwrap();
        assert_eq!(p0b.first, 340, "the old range is not reused before frame 1 is done");
        b.remove(a.slot, 2);
        b.release_upto(1);
        let c = one(&mut b, (1, 0, 0), Some(10), None, 3);
        assert_eq!(b.set_palette(c.slot, 0, 300, 3).unwrap().first, 0, "the first palette's range came back with frame 1");
        b.release_upto(2);
        assert_eq!(b.palette_live_words(), 300);
        // a palette bigger than what is left grows the buffer by at least half
        let big = b.set_palette(c.slot, 1, cap, 3).unwrap();
        assert!(b.palette_capacity() >= cap + cap / 2 && big.count == cap, "{} -> {}", cap, b.palette_capacity());
        assert_eq!(b.set_palette(99, 0, 4, 3), None, "no such section");
    }

    #[test]
    fn replacing_a_key_removes_the_old_section_first() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(100), Some(10), 0);
        let again = b.insert((0, 0, 0), 0, [Some(30), None], [LayerShape::default(); LAYERS], 0.0, 1);
        assert_ne!(again.slot, a.slot, "the old slot is held back");
        assert_eq!(b.section_count(), 1);
        assert_eq!(b.section(a.slot), None);
        let r = b.section(again.slot).unwrap();
        assert_eq!((r.places[0].unwrap().first, r.places[1]), (100, None));
        assert_eq!(b.region((0, 0)).unwrap().sections, 1);
    }

    #[test]
    fn a_full_arena_grows_by_at_least_half_and_keeps_the_offsets() {
        let mut b = Book::new();
        let big = INITIAL_ARENA_VERTICES - 8;
        let a = one(&mut b, (0, 0, 0), Some(big), None, 0);
        assert_eq!(b.region((0, 0)).unwrap().arenas[0].capacity(), INITIAL_ARENA_VERTICES);
        let c = one(&mut b, (1, 0, 0), Some(100), None, 0);
        let cap = b.region((0, 0)).unwrap().arenas[0].capacity();
        assert_eq!(cap, INITIAL_ARENA_VERTICES + INITIAL_ARENA_VERTICES / 2);
        assert_eq!(b.section(a.slot).unwrap().places[0].unwrap().first, 0, "the first section did not move");
        assert_eq!(b.section(c.slot).unwrap().places[0].unwrap().first, big, "the new one took the old tail and the grown space");
        // one allocation bigger than the growth step: the arena grows by what it needs
        let huge = one(&mut b, (2, 0, 0), Some(3 * INITIAL_ARENA_VERTICES), None, 0);
        assert!(b.region((0, 0)).unwrap().arenas[0].capacity() >= cap + 3 * INITIAL_ARENA_VERTICES - 100);
        assert_eq!(b.section(huge.slot).unwrap().places[0].unwrap().count, 3 * INITIAL_ARENA_VERTICES);
    }

    #[test]
    fn the_growth_rule() {
        assert_eq!(grown_capacity(INITIAL_ARENA_VERTICES, 10), INITIAL_ARENA_VERTICES + INITIAL_ARENA_VERTICES / 2);
        assert_eq!(grown_capacity(INITIAL_ARENA_VERTICES, 1 << 20), INITIAL_ARENA_VERTICES + (1 << 20));
        assert_eq!(grown_capacity(0, 5), INITIAL_ARENA_VERTICES, "never below the first size");
        assert_eq!(grown_capacity(u32::MAX - 1, 10), u32::MAX, "no wrap");
    }

    #[test]
    fn an_empty_region_goes_once_everything_it_held_is_released() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(10), Some(10), 0);
        let c = one(&mut b, (9, 0, 9), Some(10), None, 0);
        assert_eq!(b.region_count(), 2);
        b.remove(a.slot, 5);
        assert!(b.release_upto(4).is_empty(), "the frames that may read it are not done");
        assert_eq!(b.region_count(), 2);
        assert_eq!(b.release_upto(5), vec![(0, 0)]);
        assert_eq!(b.region_count(), 1);
        assert!(b.region((1, 1)).is_some() && b.section(c.slot).is_some());
        // the key can be inserted again in a fresh region
        let n = one(&mut b, (0, 0, 0), Some(7), None, 6);
        assert_eq!(b.section(n.slot).unwrap().places[0], Some(Place { first: 0, count: 7 }));
    }

    #[test]
    fn regions_get_dense_slots_and_a_gone_regions_slot_is_reused() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(10), None, 0);
        let c = one(&mut b, (8, 0, 0), Some(10), None, 0);
        let d = one(&mut b, (0, 0, 8), Some(10), None, 0);
        assert_eq!((a.region_slot, c.region_slot, d.region_slot), (0, 1, 2));
        assert_eq!(b.region_slot_count(), 3);
        // a second section of a region keeps the region's slot
        assert_eq!(one(&mut b, (1, 0, 1), Some(10), None, 0).region_slot, 0);
        assert_eq!((b.region_in_slot(1), b.region_in_slot(5)), (Some((1, 0)), None));
        // region 1 empties: its slot is free once the frames that may read it are done, then the next new region takes it
        b.remove(c.slot, 4);
        assert_eq!(b.region_in_slot(1), Some((1, 0)), "still held for the frames in flight");
        b.release_upto(4);
        assert_eq!(b.region_in_slot(1), None);
        assert_eq!(b.region_slot_count(), 3, "the length does not shrink");
        let e = one(&mut b, (16, 0, 0), Some(10), None, 5);
        assert_eq!(e.region_slot, 1);
        assert_eq!(b.region_in_slot(1), Some((2, 0)));
        assert_eq!(b.region((2, 0)).unwrap().slot, 1);
    }

    #[test]
    fn the_layer_mask_and_the_layer_counts_follow_the_sections() {
        let mut b = Book::new();
        let a = one(&mut b, (0, 0, 0), Some(10), Some(4), 0);
        let c = one(&mut b, (1, 0, 0), None, Some(4), 0);
        let d = one(&mut b, (2, 0, 0), Some(10), None, 0);
        assert_eq!((b.layer_mask(a.slot), b.layer_mask(c.slot), b.layer_mask(d.slot)), (0b11, 0b10, 0b01));
        assert_eq!(b.layer_mask(99), 0, "a slot that was never made has no layer");
        assert_eq!(b.region((0, 0)).unwrap().layer_sections, [2, 2]);
        b.remove(c.slot, 1);
        assert_eq!(b.layer_mask(c.slot), 0, "a removed section has no layer, whatever the frames in flight hold");
        assert_eq!(b.region((0, 0)).unwrap().layer_sections, [2, 1]);
        // a replaced key: the new slot has the new layers, the old one none
        let again = b.insert((0, 0, 0), 0, [None, Some(5)], [LayerShape::default(); LAYERS], 0.0, 2);
        assert_eq!((b.layer_mask(a.slot), b.layer_mask(again.slot)), (0, 0b10));
        assert_eq!(b.region((0, 0)).unwrap().layer_sections, [1, 1]);
        // a reused slot gets its mask afresh
        b.release_upto(2);
        let n = one(&mut b, (3, 0, 0), Some(1), None, 3);
        assert_eq!(b.layer_mask(n.slot), 0b01);
    }

    /// A small deterministic generator (xorshift64*).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn int(&mut self, lo: u64, hi: u64) -> u64 {
            lo + self.next() % (hi - lo + 1)
        }
    }

    /// P8-4: a long random churn of sections over a few regions (inserted, replaced, removed, frames beginning with their releases) against a model of
    /// what a frame in flight may still read: a new range never overlaps a live one or one that is held back, a new slot is never one that is held
    /// back, live ranges stay disjoint, and every live section's region exists with the slot the tables name.
    #[test]
    fn a_random_churn_never_hands_out_what_a_frame_in_flight_may_still_read() {
        const FRAMES_IN_FLIGHT: u64 = 2;
        let mut rng = Rng(0xC0FF_EE15_BEEF);
        let mut b = Book::new();
        let mut submitted = 0u64;
        // (tag, region, layer, first, count, slot) of what was removed and may still be read
        let mut held: Vec<(u64, RegionKey, usize, u32, u32, u32)> = Vec::new();
        // in the game a frame's frees come after the frees made before it began, so tags never decrease (alloc.rs asserts it)
        let mut in_frame = false;
        for step in 0..6000 {
            if rng.int(0, 3) == 0 {
                // a frame begins: the frames up to `threshold` are done
                let threshold = (submitted + 1).saturating_sub(FRAMES_IN_FLIGHT);
                b.release_upto(threshold);
                held.retain(|h| h.0 > threshold);
                submitted += 1;
                in_frame = false;
            }
            // a free made between frames has the tag of the last submitted frame, one made while a frame is in progress that frame's;
            // once the frame has started recording, later frees in this step range keep its tag
            in_frame |= rng.int(0, 1) == 1;
            let tag = submitted + u64::from(in_frame);
            let key: SectionKey = (rng.int(0, 15) as i32 - 4, rng.int(0, 2) as i32, rng.int(0, 15) as i32 - 4);
            let hold = |held: &mut Vec<_>, b: &Book, slot: u32, tag: u64| {
                if let Some(r) = b.section(slot) {
                    for (l, p) in r.places.iter().enumerate() {
                        if let Some(p) = p {
                            held.push((tag, r.region, l, p.first, p.count, slot));
                        }
                    }
                    if r.places.iter().all(Option::is_none) {
                        held.push((tag, r.region, 0, 0, 0, slot));
                    }
                }
            };
            match rng.int(0, 9) {
                0..=6 => {
                    let n0 = (rng.int(0, 5) != 0).then(|| rng.int(1, 3000) as u32 * 4);
                    let n1 = (rng.int(0, 3) == 0).then(|| rng.int(1, 200) as u32 * 4);
                    if n0.is_none() && n1.is_none() {
                        continue;
                    }
                    if let Some(old) = b.slot_of(key) {
                        hold(&mut held, &b, old, tag);
                    }
                    let ins = b.insert(key, 0, [n0, n1], [LayerShape::default(); LAYERS], 0.0, tag);
                    assert!(!held.iter().any(|h| h.5 == ins.slot), "step {step}: slot {} is held back", ins.slot);
                    let rec = b.section(ins.slot).unwrap().clone();
                    for (l, p) in rec.places.iter().enumerate() {
                        let Some(p) = p else { continue };
                        let cap = b.region(rec.region).unwrap().arenas[l].capacity();
                        assert!(p.first + p.count <= cap, "step {step}: range outside the arena");
                        for h in held.iter().filter(|h| h.1 == rec.region && h.2 == l && h.4 > 0) {
                            assert!(p.first + p.count <= h.3 || h.3 + h.4 <= p.first, "step {step}: {p:?} overlaps the held range {}+{} (tag {})", h.3, h.4, h.0);
                        }
                    }
                }
                _ => {
                    if let Some(slot) = b.slot_of(key) {
                        hold(&mut held, &b, slot, tag);
                        assert!(b.remove(slot, tag).is_some());
                    }
                }
            }
            // the live sections: disjoint ranges per arena, their regions exist with consistent slots
            let mut by_arena: std::collections::HashMap<(RegionKey, usize), Vec<(u32, u32)>> = std::collections::HashMap::new();
            for (slot, rec) in b.live_sections() {
                assert_eq!(b.slot_of(rec.key), Some(slot), "step {step}");
                let region = b.region(rec.region).unwrap_or_else(|| panic!("step {step}: the region of a live section is gone"));
                assert_eq!(b.region_in_slot(region.slot), Some(rec.region), "step {step}");
                for (l, p) in rec.places.iter().enumerate() {
                    if let Some(p) = p {
                        by_arena.entry((rec.region, l)).or_default().push((p.first, p.count));
                    }
                }
            }
            for (arena, mut ranges) in by_arena {
                ranges.sort_unstable();
                for w in ranges.windows(2) {
                    assert!(w[0].0 + w[0].1 <= w[1].0, "step {step}: live ranges {:?} and {:?} of {arena:?} overlap", w[0], w[1]);
                }
            }
        }
        // everything removed and every frame done: nothing is held, the regions are gone
        let live: Vec<u32> = b.live_sections().map(|(s, _)| s).collect();
        for s in live {
            b.remove(s, submitted + 1);
        }
        b.release_upto(submitted + 1);
        assert_eq!((b.section_count(), b.region_count()), (0, 0));
    }

    #[test]
    fn removing_an_unknown_slot_does_nothing() {
        let mut b = Book::new();
        assert_eq!(b.remove(7, 0), None);
        let a = one(&mut b, (0, 0, 0), Some(1), None, 0);
        assert!(b.remove(a.slot, 0).is_some());
        assert_eq!(b.remove(a.slot, 0), None, "twice");
        assert_eq!(b.region((0, 0)).unwrap().sections, 0);
    }
}
