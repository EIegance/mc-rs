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
//! **Level selection on the GPU (the hierarchy).** The client keeps a pyramid resident (a node's ancestors up to the top level stay while the node is wanted)
//! and tells the renderer which column nodes are *ready* (all their sections resident): [`NodeSet`], a hash set the GPU probes. `cs_cull` then walks the
//! quadtree for every section, per frame, with the camera of the frame: a section is drawn when its node is ready, does not itself refine, and every ancestor
//! does (`refine(A)` = a voxel of A is bigger than the quality allows at A's nearest point, and all four children are ready or need no drawing: wholly under the
//! real chunks or out of range). `accept(N)` is the CPU selection's rule (`mc_lod::select`): `level == 0 || 2^level <= quality * d / focal`. Where a finer node
//! is not ready the ancestor stays drawn, so there is no hole while the camera moves, and no overlap.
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
pub const CULL_UNIFORM_BYTES: usize = 96 + 16 * 4 + 16 * 3 + 16 * MAX_LAYER_ARENAS;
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
    /// The level selection (disabled: every resident section in range and view is a candidate).
    pub select: Selection,
    /// Per arena: the first command of its segment and the segment's room.
    pub segs: [[u32; 2]; MAX_LAYER_ARENAS],
}

/// What the hierarchy walk needs besides the camera (the view sets it with each plan).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub enabled: bool,
    /// Pixels a voxel may be (`lod_quality`) and the focal length in pixels (`SelectParams::focal_px`).
    pub quality_px: f32,
    pub focal_px: f32,
    /// The coarsest level.
    pub top_level: u32,
    /// The square the real chunks cover at the plan, blocks `(x0, z0, x1, z1)`, end exclusive: nodes wholly inside it are never loaded.
    pub cover: Option<[i32; 4]>,
    /// The plan's range: nodes beyond are never loaded.
    pub max_distance: f32,
}

impl Default for Selection {
    fn default() -> Selection {
        Selection { enabled: false, quality_px: 2.0, focal_px: 771.0, top_level: 5, cover: None, max_distance: 1280.0 }
    }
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
        let sel = &self.select;
        for v in [sel.quality_px / sel.focal_px.max(1.0), sel.max_distance, 0.0, 0.0] {
            put(v.to_bits());
        }
        for v in [u32::from(sel.enabled), sel.top_level, u32::from(sel.cover.is_some()), std::env::var("MC_LOD_DBG").ok().and_then(|v| v.parse().ok()).unwrap_or(0)] {
            put(v);
        }
        for v in sel.cover.unwrap_or([0; 4]) {
            put(v as u32);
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


/// Cells of the ready-node hash (a power of two; at most half are used).
pub const NODE_CAP: usize = 1 << 15;
const OCC: u32 = 1 << 31;
const TOMB: u32 = 1 << 30;
/// Probes the GPU makes before it gives up (the CPU refuses an insert that would need more).
pub const MAX_PROBES: usize = 512;

/// The cell where the probe for a node starts (`node_hash` of the shader).
pub fn node_hash(level: u32, x: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77) ^ level.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    h & (NODE_CAP as u32 - 1)
}

fn node_key(level: u32, x: i32, z: i32) -> [u32; 2] {
    [x as u32, (z as u32 & 0xFF_FFFF) | level << 24 | OCC]
}

/// The set of column nodes whose sections are all resident ("ready"), as an open-addressing hash the GPU reads (two words a cell: `x`, then `z` (24 bits) |
/// `level` << 24 | occupied; a removed cell keeps probes going). The changes since the last copy are tracked as dirty cells.
#[derive(Clone, Debug)]
pub struct NodeSet {
    cells: Vec<[u32; 2]>,
    live: usize,
    tombs: usize,
    dirty: Vec<u32>,
    is_dirty: Vec<bool>,
}

impl Default for NodeSet {
    fn default() -> NodeSet {
        NodeSet { cells: vec![[0; 2]; NODE_CAP], live: 0, tombs: 0, dirty: Vec::new(), is_dirty: vec![false; NODE_CAP] }
    }
}

impl NodeSet {
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    fn touch(&mut self, i: usize) {
        if !self.is_dirty[i] {
            self.is_dirty[i] = true;
            self.dirty.push(i as u32);
        }
    }

    fn find(&self, level: u32, x: i32, z: i32) -> Option<usize> {
        let key = node_key(level, x, z);
        let mut i = node_hash(level, x, z) as usize;
        for _ in 0..MAX_PROBES {
            let c = self.cells[i];
            if c == key {
                return Some(i);
            }
            if c[1] == 0 {
                return None;
            }
            i = (i + 1) & (NODE_CAP - 1);
        }
        None
    }

    pub fn contains(&self, level: u32, x: i32, z: i32) -> bool {
        self.find(level, x, z).is_some()
    }

    /// False when the set is full (the node is not added; the section stays out of the hierarchy).
    pub fn insert(&mut self, level: u32, x: i32, z: i32) -> bool {
        if self.contains(level, x, z) {
            return true;
        }
        if self.tombs > NODE_CAP / 8 {
            self.rebuild();
        }
        if (self.live + 1) * 2 > NODE_CAP {
            return false;
        }
        let mut i = node_hash(level, x, z) as usize;
        for _ in 0..MAX_PROBES {
            let c = self.cells[i];
            if c[1] & OCC == 0 {
                if c[1] & TOMB != 0 {
                    self.tombs -= 1;
                }
                self.cells[i] = node_key(level, x, z);
                self.live += 1;
                self.touch(i);
                return true;
            }
            i = (i + 1) & (NODE_CAP - 1);
        }
        false
    }

    pub fn remove(&mut self, level: u32, x: i32, z: i32) {
        if let Some(i) = self.find(level, x, z) {
            self.cells[i] = [0, TOMB];
            self.live -= 1;
            self.tombs += 1;
            self.touch(i);
        }
    }

    pub fn clear(&mut self) {
        for i in 0..NODE_CAP {
            if self.cells[i] != [0, 0] {
                self.cells[i] = [0, 0];
                self.touch(i);
            }
        }
        self.live = 0;
        self.tombs = 0;
    }

    /// Re-inserts the live nodes into clean cells (the removed cells are gone); every cell is dirty afterwards.
    fn rebuild(&mut self) {
        let old = std::mem::replace(&mut self.cells, vec![[0; 2]; NODE_CAP]);
        self.live = 0;
        self.tombs = 0;
        for c in old.iter().filter(|c| c[1] & OCC != 0) {
            let (x, z, level) = (c[0] as i32, (((c[1] & 0xFF_FFFF) << 8) as i32) >> 8, (c[1] >> 24) & 7);
            let mut i = node_hash(level, x, z) as usize;
            while self.cells[i][1] != 0 {
                i = (i + 1) & (NODE_CAP - 1);
            }
            self.cells[i] = *c;
            self.live += 1;
        }
        for i in 0..NODE_CAP {
            self.touch(i);
        }
    }

    /// The cells changed since the last call (sorted), with their contents; they are clean afterwards.
    pub fn take_dirty(&mut self) -> Vec<(u32, [u32; 2])> {
        let mut d = std::mem::take(&mut self.dirty);
        d.sort_unstable();
        d.into_iter()
            .map(|i| {
                self.is_dirty[i as usize] = false;
                (i, self.cells[i as usize])
            })
            .collect()
    }
}

/// The horizontal distance from the camera to the column node's square (blocks).
pub fn node_dist(level: u32, nx: i32, nz: i32, cam_floor: [i32; 3], cam_frac: [f32; 3]) -> f32 {
    let size = (32i32 << level) as f32;
    let (x0, z0) = (nx.wrapping_shl(5 + level), nz.wrapping_shl(5 + level));
    let lx = x0.wrapping_sub(cam_floor[0]) as f32 - cam_frac[0];
    let lz = z0.wrapping_sub(cam_floor[2]) as f32 - cam_frac[2];
    let dx = lx.max(-(lx + size)).max(0.0);
    let dz = lz.max(-(lz + size)).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

impl CullPass {
    fn accepted(&self, level: u32, d: f32) -> bool {
        level == 0 || (1u32 << level) as f32 <= self.select.quality_px / self.select.focal_px.max(1.0) * d
    }

    /// A node needs no drawing: wholly under the real chunks, or out of the range (the view never loads it).
    fn exempt(&self, level: u32, nx: i32, nz: i32) -> bool {
        if let Some(c) = self.select.cover {
            let size = 32i32 << level;
            let (x0, z0) = (nx.wrapping_shl(5 + level), nz.wrapping_shl(5 + level));
            if x0 >= c[0] && z0 >= c[1] && x0 + size <= c[2] && z0 + size <= c[3] {
                return true;
            }
        }
        node_dist(level, nx, nz, self.cam_floor, self.cam_frac) > self.select.max_distance
    }

    /// The node splits into its children: a voxel is bigger than the quality allows at its nearest point, and every child is ready or not needed.
    pub fn refines(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        if level == 0 || self.accepted(level, node_dist(level, nx, nz, self.cam_floor, self.cam_frac)) {
            return false;
        }
        (0..4).all(|c| {
            let (cx, cz) = (nx * 2 + (c & 1), nz * 2 + (c >> 1));
            nodes.contains(level - 1, cx, cz) || self.exempt(level - 1, cx, cz)
        })
    }

    /// Whether the node of level `level` at (nx, nz) is the one drawn over its ground: ready, not refined, and every ancestor refined.
    pub fn keeps_node(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        if !nodes.contains(level, nx, nz) || self.refines(nodes, level, nx, nz) {
            return false;
        }
        let (mut l, mut x, mut z) = (level, nx, nz);
        while l < self.select.top_level {
            l += 1;
            x >>= 1;
            z >>= 1;
            if !self.refines(nodes, l, x, z) {
                return false;
            }
        }
        true
    }
}

/// The key of a section the pass keeps (`arena * BINS + bin`), or `None`: what `cs_cull` does for one slot, in Rust (the device test compares them).
pub fn reference_key(e: &[u32; ENTRY_WORDS], p: &CullPass, nodes: &NodeSet) -> Option<u32> {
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
    if p.select.enabled && !p.keeps_node(nodes, level, o[0] >> (5 + level), o[2] >> (5 + level)) {
        return None;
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

pub fn reference(table: &[[u32; ENTRY_WORDS]], p: &CullPass, nodes: &NodeSet) -> Reference {
    let mut r = Reference { counts: vec![0; KEYS], per_arena: vec![Vec::new(); MAX_LAYER_ARENAS], ..Reference::default() };
    for (slot, e) in table.iter().enumerate().take(p.slots as usize) {
        let count = if p.layer == 0 { e[5] } else { e[7] };
        if count > 0 {
            r.tested += 1;
        }
        let k = reference_key(e, p, nodes);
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
        CullPass { planes, cam_floor: [0, 0, 0], cam_frac: [0.0; 3], slots: 0, layer, arenas: 2, max_distance: 1000.0, select: Selection::default(), segs: [[0; 2]; MAX_LAYER_ARENAS] }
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
        assert_eq!(b.len(), 464);
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(f32::from_bits(w(0)), p.planes[0][0]);
        assert_eq!(w(32), 9, "misc.x = slots");
        assert_eq!(w(34), BINS);
        assert_eq!(w(35), 3);
        assert_eq!(f32::from_bits(w(36)), 1_000_000.0, "range squared");
        assert_eq!((w(52 + 4), w(52 + 5)), (5, 7), "the segment of arena 1");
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
        let r = reference(&table, &p, &NodeSet::default());
        assert_eq!(r.keys.iter().filter(|k| k.is_some()).count(), 2);
        assert!(r.keys[0].is_some() && r.keys[5].is_some());
        assert_eq!((r.tested, r.visible, r.quads), (5, 2, 11));
        assert_eq!(r.keys[5].unwrap() / BINS, 1, "arena 1's key");
        // the water layer sees the second one only
        let mut w = pass(1);
        w.slots = p.slots;
        let rw = reference(&table, &w, &NodeSet::default());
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
        let solid = reference_commands(&reference(&table, &p, &NodeSet::default()), 0);
        assert_eq!(solid.iter().map(|c| c[2] / 8).collect::<Vec<_>>(), vec![1, 2, 0], "near to far");
        let mut w = pass(1);
        w.slots = 3;
        let water = reference_commands(&reference(&table, &w, &NodeSet::default()), 0);
        assert_eq!(water.iter().map(|c| c[2] / 8).collect::<Vec<_>>(), vec![0, 2, 1], "far to near");
        assert_eq!(solid[0], [6, 2, 8, 0]);
    }

    #[test]
    fn a_big_section_is_tested_by_its_nearest_point_and_levels_scale_it() {
        let mut p = pass(0);
        p.slots = 2;
        // a level-3 section is 256 blocks wide: its far corner reaches past the range, its near edge does not
        let table = vec![entry(-128, 0, 900, 3, P(0, 0, 4), P(0, 0, 0)), entry(-128, 0, 1001, 3, P(0, 0, 4), P(0, 0, 0))];
        let r = reference(&table, &p, &NodeSet::default());
        assert!(r.keys[0].is_some());
        assert!(r.keys[1].is_none(), "its nearest point is beyond the range");
    }


    #[test]
    fn the_node_set_finds_what_it_holds_and_a_removal_does_not_break_a_probe_chain() {
        // four nodes whose probes start in the same cell
        let home = node_hash(0, 0, 0);
        let mut same = vec![(0, 0)];
        let mut x = 1;
        while same.len() < 4 {
            if node_hash(0, x, 0) == home {
                same.push((x, 0));
            }
            x += 1;
        }
        let mut set = NodeSet::default();
        for &(x, z) in &same {
            assert!(set.insert(0, x, z));
        }
        assert_eq!(set.len(), 4);
        set.remove(0, same[1].0, same[1].1);
        assert!(!set.contains(0, same[1].0, same[1].1));
        for &i in &[0usize, 2, 3] {
            assert!(set.contains(0, same[i].0, same[i].1), "{:?} is behind the removed one in the chain", same[i]);
        }
        // the removed cell is reused by the next node of the chain
        assert!(set.insert(0, same[1].0, same[1].1));
        assert_eq!(set.len(), 4);
        // the level is part of the key, and so are negative coordinates
        assert!(!set.contains(1, same[0].0, same[0].1));
        assert!(set.insert(2, -5, -7));
        assert!(set.contains(2, -5, -7) && !set.contains(2, -5, 7) && !set.contains(2, 5, -7));
        set.clear();
        assert!(set.is_empty() && !set.contains(2, -5, -7));
    }

    #[test]
    fn many_inserts_and_removals_rebuild_the_cells_and_lose_nothing() {
        let mut set = NodeSet::default();
        for i in 0..12000 {
            assert!(set.insert((i % 6) as u32, i / 6 - 1000, i % 97));
        }
        for i in 0..11000 {
            set.remove((i % 6) as u32, i / 6 - 1000, i % 97);
        }
        // (the tombs pass an eighth of the cells: the next insert rebuilds)
        for i in 20000..24000 {
            assert!(set.insert((i % 6) as u32, i / 6 - 1000, i % 97));
        }
        for i in 11000..12000 {
            assert!(set.contains((i % 6) as u32, i / 6 - 1000, i % 97), "{i}");
        }
        for i in 0..11000 {
            assert!(!set.contains((i % 6) as u32, i / 6 - 1000, i % 97));
        }
        assert_eq!(set.len(), 5000);
        // never past half full
        let mut full = NodeSet::default();
        let mut n = 0;
        while full.insert(0, n, 0) {
            n += 1;
        }
        assert_eq!(n as usize, NODE_CAP / 2);
    }

    #[test]
    fn changed_cells_are_reported_once_and_sorted() {
        let mut set = NodeSet::default();
        set.insert(0, 1, 1);
        set.insert(0, 2, 1);
        set.insert(0, 3, 1);
        let d = set.take_dirty();
        assert_eq!(d.len(), 3);
        assert!(d.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(set.take_dirty().is_empty());
        set.remove(0, 2, 1);
        let d = set.take_dirty();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].1, [0, TOMB], "a removed cell keeps the probe going");
    }

    /// A pass with an open frustum and range, looking at nothing in particular: only the hierarchy walk decides.
    fn walk_pass(cam: [f32; 2], quality: f32, max: f32, cover: Option<[i32; 4]>) -> CullPass {
        let (cf, fr) = ([cam[0].floor() as i32, 0, cam[1].floor() as i32], [cam[0].fract(), 0.0, cam[1].fract()]);
        CullPass {
            planes: [[0.0, 0.0, 0.0, 1.0]; 6],
            cam_floor: cf,
            cam_frac: fr,
            slots: 0,
            layer: 0,
            arenas: 1,
            max_distance: 1e9,
            select: Selection { enabled: true, quality_px: quality, focal_px: 771.0, top_level: 5, cover, max_distance: max },
            segs: [[0; 2]; MAX_LAYER_ARENAS],
        }
    }

    /// The tree below one top-level node, to a fixed depth, as ready nodes.
    fn all_nodes(top_x: i32, top_z: i32, depth: u32) -> Vec<(u32, i32, i32)> {
        let mut out = vec![(5u32, top_x, top_z)];
        let mut layer = out.clone();
        for _ in 0..depth {
            let mut next = Vec::new();
            for (l, x, z) in layer {
                for c in 0..4 {
                    next.push((l - 1, x * 2 + (c & 1), z * 2 + (c >> 1)));
                }
            }
            out.extend(next.iter().copied());
            layer = next;
        }
        out
    }

    fn kept(p: &CullPass, set: &NodeSet, nodes: &[(u32, i32, i32)]) -> Vec<(u32, i32, i32)> {
        nodes.iter().copied().filter(|&(l, x, z)| p.keeps_node(set, l, x, z)).collect()
    }

    #[test]
    fn the_walk_splits_nodes_near_the_camera_and_keeps_coarse_ones_far_away() {
        let nodes = all_nodes(0, 0, 5);
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        // the camera in the corner of the top node: quality 2 px, a voxel of level L is fine from 385 * 2^L blocks
        let p = walk_pass([5.5, 5.5], 2.0, 4000.0, None);
        let k = kept(&p, &set, &nodes);
        // the tree reaches level 0, so the nearest ground is level 0 and the farthest corner of the top node is coarser
        assert!(k.iter().any(|n| n.0 == 0 && n.1 == 0 && n.2 == 0), "the node under the camera is level 0");
        let far = k.iter().filter(|n| n.0 >= 1).count();
        assert!(far > 0);
        // exactly one kept node over every sampled point of the top node (1024 x 1024 blocks)
        for z in (0..1024).step_by(37) {
            for x in (0..1024).step_by(41) {
                let over = k.iter().filter(|&&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz).count();
                assert_eq!(over, 1, "({x}, {z}): {over} kept nodes");
            }
        }
        // a node is only kept where its level fits: never finer or coarser than the rule says
        for &(l, nx, nz) in &k {
            let d = node_dist(l, nx, nz, p.cam_floor, p.cam_frac);
            assert!(l == 0 || p.accepted(l, d), "{l} {nx} {nz} at {d}");
        }
        // camera at the middle of the world far away: only the top level is kept
        let far_cam = walk_pass([1_000_000.0, 1_000_000.0], 2.0, 4000.0, None);
        let k = kept(&far_cam, &set, &nodes);
        assert_eq!(k, vec![(5, 0, 0)], "far away the top node alone");
    }

    #[test]
    fn an_unready_child_keeps_the_parent_and_there_is_never_a_hole_or_an_overlap() {
        let nodes = all_nodes(0, 0, 5);
        let p = walk_pass([300.5, 400.5], 2.0, 4000.0, None);
        // every third level-0..2 node is not ready (the ancestors up the chain are): whatever is missing, the parent draws
        for modulus in [2usize, 3, 7] {
            let mut set = NodeSet::default();
            for (i, &(l, x, z)) in nodes.iter().enumerate() {
                if l >= 3 || i % modulus != 0 {
                    set.insert(l, x, z);
                }
            }
            let k = kept(&p, &set, &nodes);
            for z in (0..1024).step_by(29) {
                for x in (0..1024).step_by(31) {
                    let over = k.iter().filter(|&&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz).count();
                    // (a point whose own chain has an unready node all the way to a ready ancestor is covered by that ancestor; points where the
                    // finest ready node's parent chain is complete are covered once)
                    assert!(over <= 1, "overlap at ({x}, {z}) with 1 in {modulus} unready");
                }
            }
            // with every ancestor ready down to level 3 there is always something at level 3 or finer: no point is bare
            for z in (0..1024).step_by(29) {
                for x in (0..1024).step_by(31) {
                    assert!(k.iter().any(|&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz), "hole at ({x}, {z}) with 1 in {modulus} unready");
                }
            }
        }
        // nothing ready: nothing drawn
        assert!(kept(&p, &NodeSet::default(), &nodes).is_empty());
    }

    #[test]
    fn nodes_under_the_real_chunks_or_out_of_range_need_no_children_to_split_their_parent() {
        // the top node splits when its voxels are too big: near the camera that needs all four children; the one wholly under the cover is never loaded
        let mut nodes = all_nodes(0, 0, 1);
        // the cover takes the (0, 0) child of level 4 (blocks 0..512)
        let cover = Some([0, 0, 512, 512]);
        nodes.retain(|&(l, x, z)| !(l == 4 && x == 0 && z == 0));
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        // far away and fast (8 px): level 5 voxels (32 blocks) are fine from 32 * 771 / 8 = 3084 blocks; the camera is 1000 blocks away so it splits
        let p = walk_pass([1500.5, 700.5], 8.0, 4000.0, cover);
        assert!(p.refines(&set, 5, 0, 0), "three children ready, the fourth under the cover");
        let mut without_cover = p.clone();
        without_cover.select.cover = None;
        assert!(!without_cover.refines(&set, 5, 0, 0), "without the cover the missing child holds the parent back");
        // out of range counts too
        let mut short = p.clone();
        short.select.cover = None;
        short.select.max_distance = 100.0;
        assert!(short.refines(&set, 5, 0, 0), "the missing child (blocks 0..512) is beyond a range of 100 from the camera");
    }

    #[test]
    fn selection_disabled_keeps_every_candidate_and_enabled_needs_the_chain_ready() {
        let table = vec![entry(-256, 0, 0, 3, P(0, 0, 5), P(0, 0, 0))];
        let mut p = walk_pass([100.5, 100.5], 2.0, 4000.0, None);
        p.slots = 1;
        p.select.enabled = false;
        assert!(reference(&table, &p, &NodeSet::default()).keys[0].is_some());
        p.select.enabled = true;
        assert!(reference(&table, &p, &NodeSet::default()).keys[0].is_none(), "enabled and the node is not ready: not drawn");
        let mut set = NodeSet::default();
        set.insert(3, -1, 0);
        // (ready alone is not enough: its ancestors must split, and they are not there)
        assert!(reference(&table, &p, &set).keys[0].is_none());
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
        assert!(reference(&table, &p, &NodeSet::default()).keys[0].is_some());
    }
}
