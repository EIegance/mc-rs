//! LOD slice L4: the data of the GPU-driven pass (`shaders/lod_cull.wgsl`) and its reference in Rust.
//!
//! **Section table.** One 8-word entry per resident section (the GPU copy is kept by CPU-staged copies in the frame's upload command buffer, never
//! written under a frame in flight): `[x, y, z, meta, solid_first, solid_count, water_first, water_count]` with the origin in blocks (`i32`) and
//! `meta` = level (bits 0..4) | solid arena (4..8) | water arena (8..12) | birth stamp (12..32). The quads of a layer live in the arenas of that layer;
//! `first` is the index of the section's first quad in its arena.
//!
//! **A pass** (one per layer a frame, compute, outside the rendering scope): `cs_cull` tests every table slot against the frustum and the range and
//! counts the survivors per key (`arena * BINS + distance bin`, the bin reversed for the water so it is drawn far to near); `cs_scan` turns the counts
//! into start offsets inside each arena's segment of the command buffer; `cs_scatter` writes one `VkDrawIndirectCommand` per survivor at its place.
//! A section is one command: 6 vertices, one instance per quad, `firstVertex = slot * 8` (the vertex shader finds the section's origin and level in
//! the table from it), `firstInstance = first`. The draw is one `vkCmdDrawIndirectCount` per arena over the arena's segment.
//!
//! The CPU's share of a frame is the dirty entries of the table (arrivals), the pass' uniform block, three dispatches and one draw per arena: it does not
//! grow with the number of sections.

/// Table slots: the most sections resident at once (a section beyond is not uploaded).
pub const MAX_SECTIONS: usize = 32768;
/// Words of a table entry.
pub const ENTRY_WORDS: usize = 8;
pub const ENTRY_BYTES: usize = ENTRY_WORDS * 4;
/// Distance bins of the ordering inside an arena (64 over the range: a bin is `range / 64` blocks, 20 at 80 chunks).
pub const BINS: u32 = 64;
/// Arenas of one layer the pass can address (4 bits in `meta`).
pub const MAX_LAYER_ARENAS: usize = 16;
pub const KEYS: usize = BINS as usize * MAX_LAYER_ARENAS;
/// Where the words of the control buffer start: the counts per key, the start offsets per key, the cursors per key, the total per arena, the stats.
pub const CTL_COUNTS: usize = 0;
pub const CTL_OFFSETS: usize = KEYS;
pub const CTL_CURSORS: usize = 2 * KEYS;
pub const CTL_TOTALS: usize = 3 * KEYS;
/// Stats: sections tested (non-empty in the layer), sections that passed, quads that passed.
pub const CTL_STATS: usize = CTL_TOTALS + MAX_LAYER_ARENAS;
pub const CTL_WORDS: usize = CTL_STATS + 16;
/// Bytes of a `VkDrawIndirectCommand`.
pub const CMD_BYTES: u64 = 16;
/// The bytes of the pass' uniform block (`CullU` of the shader) and the distance between two blocks.
pub const CULL_UNIFORM_BYTES: usize = 96 + 16 * 4 + 16 * MAX_LAYER_ARENAS;
pub const CULL_UNIFORM_STRIDE: u64 = 512;
const _: () = assert!(CULL_UNIFORM_BYTES as u64 <= CULL_UNIFORM_STRIDE);
/// Blocks beyond a plane before a box counts as outside (the CPU octree's margin).
pub const MARGIN: f32 = 0.25;
/// Marks a slot the pass dropped.
pub const NONE: u32 = u32::MAX;
/// The birth stamp's bits and unit (seconds): 20 bits of 1/16 s, 18 hours.
pub const BORN_BITS: u32 = 20;

/// One layer's part of an entry: the arena, the first quad, the quad count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub arena: u32,
    pub first: u32,
    pub count: u32,
}

/// The entry of a section.
pub fn pack_entry(origin: [i64; 3], level: u8, solid: Part, water: Part, born: u32) -> [u32; ENTRY_WORDS] {
    debug_assert!(level < 16 && solid.arena < 16 && water.arena < 16);
    let meta = level as u32 | (solid.arena & 15) << 4 | (water.arena & 15) << 8 | (born & ((1 << BORN_BITS) - 1)) << 12;
    [origin[0] as i32 as u32, origin[1] as i32 as u32, origin[2] as i32 as u32, meta, solid.first, solid.count, water.first, water.count]
}

/// The side of a section of `level` in blocks.
pub fn section_size(level: u32) -> f32 {
    (32u32 << level) as f32
}

/// What the pass reads about itself (`CullU`).
#[derive(Clone, Debug, PartialEq)]
pub struct CullPass {
    /// The frustum's planes, inward and normalised, relative to the camera (`Frustum::planes`).
    pub planes: [[f32; 4]; 6],
    pub cam_floor: [i32; 3],
    pub cam_frac: [f32; 3],
    /// Table slots to test (the highest used slot + 1).
    pub slots: u32,
    pub layer: u32,
    /// Arenas of the layer in use.
    pub arenas: u32,
    pub max_distance: f32,
    /// Per arena: the first command of its segment and the segment's room.
    pub segs: [[u32; 2]; MAX_LAYER_ARENAS],
}

impl CullPass {
    pub fn to_bytes(&self) -> [u8; CULL_UNIFORM_BYTES] {
        let mut b = [0u8; CULL_UNIFORM_BYTES];
        let mut at = 0;
        let mut put = |w: u32| {
            b[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        };
        for p in &self.planes {
            for v in p {
                put(v.to_bits());
            }
        }
        for v in self.cam_floor {
            put(v as u32);
        }
        put(0);
        for v in self.cam_frac {
            put(v.to_bits());
        }
        put(0);
        for v in [self.slots, self.layer, BINS, self.arenas] {
            put(v);
        }
        let r = self.max_distance.max(1.0);
        for v in [r * r, r, 0.0, 0.0] {
            put(v.to_bits());
        }
        for s in &self.segs {
            put(s[0]);
            put(s[1]);
            put(0);
            put(0);
        }
        debug_assert_eq!(at, CULL_UNIFORM_BYTES);
        b
    }
}

/// The key of a section the pass keeps (`arena * BINS + bin`), or `None`: what `cs_cull` does for one slot, in Rust (the device test compares them).
pub fn reference_key(e: &[u32; ENTRY_WORDS], p: &CullPass) -> Option<u32> {
    let (count, arena) = if p.layer == 0 { (e[5], (e[3] >> 4) & 15) } else { (e[7], (e[3] >> 8) & 15) };
    if count == 0 {
        return None;
    }
    let level = e[3] & 15;
    let size = section_size(level);
    let o = [e[0] as i32, e[1] as i32, e[2] as i32];
    let min = [(o[0] - p.cam_floor[0]) as f32 - p.cam_frac[0], (o[1] - p.cam_floor[1]) as f32 - p.cam_frac[1], (o[2] - p.cam_floor[2]) as f32 - p.cam_frac[2]];
    let max = [min[0] + size, min[1] + size, min[2] + size];
    // (the horizontal distance to the box: the range is a circle on the ground)
    let dx = min[0].max(-max[0]).max(0.0);
    let dz = min[2].max(-max[2]).max(0.0);
    let d2 = dx * dx + dz * dz;
    let r = p.max_distance.max(1.0);
    if d2 > r * r {
        return None;
    }
    for pl in &p.planes {
        let far = [if pl[0] >= 0.0 { max[0] } else { min[0] }, if pl[1] >= 0.0 { max[1] } else { min[1] }, if pl[2] >= 0.0 { max[2] } else { min[2] }];
        if pl[3] + pl[0] * far[0] + pl[1] * far[1] + pl[2] * far[2] < -MARGIN {
            return None;
        }
    }
    let mut bin = ((d2.sqrt() / r * BINS as f32) as u32).min(BINS - 1);
    if p.layer == 1 {
        bin = BINS - 1 - bin;
    }
    Some(arena.min(MAX_LAYER_ARENAS as u32 - 1) * BINS + bin)
}

/// What the three passes leave: per arena the commands in the order of the buffer (the bins ascending; inside a bin the order is the GPU's, here the
/// slot's), the survivors and their quads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub keys: Vec<Option<u32>>,
    pub counts: Vec<u32>,
    pub per_arena: Vec<Vec<[u32; 4]>>,
    pub tested: u32,
    pub visible: u32,
    pub quads: u32,
}

pub fn reference(table: &[[u32; ENTRY_WORDS]], p: &CullPass) -> Reference {
    let mut r = Reference { counts: vec![0; KEYS], per_arena: vec![Vec::new(); MAX_LAYER_ARENAS], ..Reference::default() };
    for (slot, e) in table.iter().enumerate().take(p.slots as usize) {
        let count = if p.layer == 0 { e[5] } else { e[7] };
        if count > 0 {
            r.tested += 1;
        }
        let k = reference_key(e, p);
        r.keys.push(k);
        if let Some(k) = k {
            r.counts[k as usize] += 1;
            r.visible += 1;
            r.quads += count;
            let first = if p.layer == 0 { e[4] } else { e[6] };
            let a = (k / BINS) as usize;
            r.per_arena[a].push([k, slot as u32, count, first]);
        }
    }
    for a in &mut r.per_arena {
        a.sort();
    }
    let _ = &r.per_arena;
    r
}

/// The commands of an arena as the buffer holds them (`[vertexCount, instanceCount, firstVertex, firstInstance]`), in the reference order.
pub fn reference_commands(r: &Reference, arena: usize) -> Vec<[u32; 4]> {
    r.per_arena[arena].iter().map(|&[_, slot, count, first]| [6, count, slot * 8, first]).collect()
}

/// The segments of a layer's arenas: the command buffer room of arena `i` is its live sections' count, one after another.
pub fn segments(live: &[u32]) -> [[u32; 2]; MAX_LAYER_ARENAS] {
    let mut segs = [[0u32; 2]; MAX_LAYER_ARENAS];
    let mut base = 0u32;
    for (i, &n) in live.iter().take(MAX_LAYER_ARENAS).enumerate() {
        segs[i] = [base, n];
        base += n;
    }
    segs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pass looking along +z from the origin, a 90 degree frustum (planes of |x| <= z, |y| <= z, 0.05 <= z <= far), range 1000.
    fn pass(layer: u32) -> CullPass {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let planes = [[s, 0.0, s, 0.0], [-s, 0.0, s, 0.0], [0.0, s, s, 0.0], [0.0, -s, s, 0.0], [0.0, 0.0, 1.0, -0.05], [0.0, 0.0, -1.0, 4000.0]];
        CullPass { planes, cam_floor: [0, 0, 0], cam_frac: [0.0; 3], slots: 0, layer, arenas: 2, max_distance: 1000.0, segs: [[0; 2]; MAX_LAYER_ARENAS] }
    }

    fn entry(x: i64, y: i64, z: i64, level: u8, solid: Part, water: Part) -> [u32; ENTRY_WORDS] {
        pack_entry([x, y, z], level, solid, water, 0)
    }

    const P: fn(u32, u32, u32) -> Part = |arena, first, count| Part { arena, first, count };

    #[test]
    fn an_entry_packs_level_arenas_and_birth() {
        let e = pack_entry([-64, 5, 96], 3, P(2, 10, 7), P(1, 20, 4), 123);
        assert_eq!(e[0] as i32, -64);
        assert_eq!(e[3] & 15, 3);
        assert_eq!((e[3] >> 4) & 15, 2);
        assert_eq!((e[3] >> 8) & 15, 1);
        assert_eq!(e[3] >> 12, 123);
        assert_eq!(&e[4..], &[10, 7, 20, 4]);
        // the stamp is cut to its bits
        assert_eq!(pack_entry([0; 3], 0, P(0, 0, 0), P(0, 0, 0), u32::MAX)[3] >> 12, (1 << BORN_BITS) - 1);
    }

    #[test]
    fn the_uniform_block_is_the_size_the_shader_declares() {
        let mut p = pass(0);
        p.slots = 9;
        p.arenas = 3;
        p.segs[1] = [5, 7];
        let b = p.to_bytes();
        assert_eq!(b.len(), 416);
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(f32::from_bits(w(0)), p.planes[0][0]);
        assert_eq!(w(32), 9, "misc.x = slots");
        assert_eq!(w(34), BINS);
        assert_eq!(w(35), 3);
        assert_eq!(f32::from_bits(w(36)), 1_000_000.0, "range squared");
        assert_eq!((w(40 + 4), w(40 + 5)), (5, 7), "the segment of arena 1");
    }

    #[test]
    fn empty_out_of_range_and_off_screen_sections_are_dropped() {
        let mut p = pass(0);
        let table = vec![
            entry(-16, 0, 100, 0, P(0, 0, 5), P(0, 0, 0)),     // in front
            entry(-16, 0, 100, 0, P(0, 0, 0), P(0, 0, 9)),     // water only: not in the solid layer
            entry(-16, 0, -200, 0, P(0, 0, 5), P(0, 0, 0)),    // behind
            entry(2000, 0, 100, 0, P(0, 0, 5), P(0, 0, 0)),    // far beside, out of the frustum
            entry(-16, 0, 1500, 0, P(0, 0, 5), P(0, 0, 0)),    // in the frustum but out of range
            entry(-16, 0, 900, 0, P(1, 100, 6), P(0, 0, 0)),   // in range at the edge, another arena
        ];
        p.slots = table.len() as u32;
        let r = reference(&table, &p);
        assert_eq!(r.keys.iter().filter(|k| k.is_some()).count(), 2);
        assert!(r.keys[0].is_some() && r.keys[5].is_some());
        assert_eq!((r.tested, r.visible, r.quads), (5, 2, 11));
        assert_eq!(r.keys[5].unwrap() / BINS, 1, "arena 1's key");
        // the water layer sees the second one only
        let mut w = pass(1);
        w.slots = p.slots;
        let rw = reference(&table, &w);
        assert_eq!((rw.tested, rw.visible, rw.quads), (1, 1, 9));
    }

    #[test]
    fn near_sections_come_first_for_the_solids_and_last_for_the_water() {
        let table = vec![
            entry(-16, 0, 800, 0, P(0, 0, 1), P(0, 0, 1)),
            entry(-16, 0, 40, 0, P(0, 0, 2), P(0, 0, 2)),
            entry(-16, 0, 400, 0, P(0, 0, 3), P(0, 0, 3)),
        ];
        let mut p = pass(0);
        p.slots = 3;
        let solid = reference_commands(&reference(&table, &p), 0);
        assert_eq!(solid.iter().map(|c| c[2] / 8).collect::<Vec<_>>(), vec![1, 2, 0], "near to far");
        let mut w = pass(1);
        w.slots = 3;
        let water = reference_commands(&reference(&table, &w), 0);
        assert_eq!(water.iter().map(|c| c[2] / 8).collect::<Vec<_>>(), vec![0, 2, 1], "far to near");
        assert_eq!(solid[0], [6, 2, 8, 0]);
    }

    #[test]
    fn a_big_section_is_tested_by_its_nearest_point_and_levels_scale_it() {
        let mut p = pass(0);
        p.slots = 2;
        // a level-3 section is 256 blocks wide: its far corner reaches past the range, its near edge does not
        let table = vec![entry(-128, 0, 900, 3, P(0, 0, 4), P(0, 0, 0)), entry(-128, 0, 1001, 3, P(0, 0, 4), P(0, 0, 0))];
        let r = reference(&table, &p);
        assert!(r.keys[0].is_some());
        assert!(r.keys[1].is_none(), "its nearest point is beyond the range");
    }

    #[test]
    fn segments_follow_the_live_counts() {
        let s = segments(&[3, 0, 5]);
        assert_eq!(s[0], [0, 3]);
        assert_eq!(s[1], [3, 0]);
        assert_eq!(s[2], [3, 5]);
        assert_eq!(s[3], [0, 0]);
    }

    #[test]
    fn the_camera_offset_is_exact_for_far_origins() {
        // the camera 1 000 000 blocks out, the section 10 blocks ahead: the difference is made in integers
        let mut p = pass(0);
        p.cam_floor = [1_000_000, 64, 3_000_000];
        p.cam_frac = [0.5, 0.25, 0.75];
        p.slots = 1;
        let table = vec![entry(1_000_000 - 16, 60, 3_000_000 + 10, 0, P(0, 0, 3), P(0, 0, 0))];
        assert!(reference(&table, &p).keys[0].is_some());
    }
}
