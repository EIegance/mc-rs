//! LOD slice L4: the data of the GPU-driven pass (`shaders/lod_cull.wgsl`) and its reference in Rust.
//!
//! **Section table.** One 16-word entry per resident section (the GPU copy is kept by CPU-staged copies in the frame's upload command buffer, never
//! written under a frame in flight): `[x, y, z, meta, solid_first, solid_count, water_first, water_count, f1, f2, f3, f4, f5, side, cards, 0]` with the origin in
//! blocks (`i32`) and `meta` = level (bits 0..4) | solid arena (4..8) | water arena (8..12) | stamp (12..30) | swap flags (30, 31). The quads of a layer live in the arenas
//! of that layer; `first` is the index of the section's first quad in its arena. **LOD-G6:** the solid quads of a section are stored sorted by face (the mesher
//! emits them that way; `upload` checks and sorts otherwise) and `f1..f5` are the offsets (from `solid_first`) where the faces 1..5 (+Y, -Z, +Z, -X, +X) start
//! (face 0, -Y, starts at 0). **LK-6:** the plant cards (faces 6 and 7 of `mc_lod::mesh`, level 0) follow the six faces: `cards` (word 14) is where they
//! start (= where the faces end when there are none), face 5 ends there, and the cards are one more run, drawn when the section is within the cards' range ([`CullPass::card_range`]).
//! **V2-1:** the skirts (word 15, counts) are the last quads, after the cards. Run mask bits: 0..5 faces, 6 cards, 7..10 the skirt sides.
//! The water layer is drawn two-sided and stays one range.
//!
//! **A pass** (one per layer a frame, compute, outside the rendering scope): `cs_cull` tests every table slot against the frustum and the range and
//! counts the survivors per key (`arena * BINS + distance bin`, the bin reversed for the water so it is drawn far to near); `cs_scan` turns the counts
//! into start offsets inside each arena's segment of the command buffer; `cs_scatter` writes one `VkDrawIndirectCommand` per survivor at its place.
//! A section is one command: 6 vertices, one instance per quad, `firstVertex = slot * 8` (the vertex shader finds the section's origin and level in
//! the table from it), `firstInstance = first`. The draw is one `vkCmdDrawIndirectCount` per arena over the arena's segment.
//!
//! **Face culling (LOD-G6).** The opaque pass is back-face culled by the hardware, so a face direction whose plane the camera is behind can never show. `cs_cull`
//! keeps only the faces that can face the camera ([`face_mask`]: the face towards +axis when the camera is beyond the section's min plane of that axis, towards
//! -axis when it is before the max plane; inside the slab both) and a section becomes one command per run of memory-contiguous visible faces ([`face_runs`], at most
//! three: `firstVertex = slot * 16`, `instanceCount` = the run's quads, `firstInstance = first + run start`). The picture does not change; the vertex shader runs for
//! about half the quads. A section whose visible faces are all empty is dropped. So `firstVertex` is `slot * 16` now (16 words an entry) and an arena's segment of the
//! command buffer has room for three commands a section. **V2 thin dither:** `firstVertex` is [`first_vertex`]`(slot, role)` = `slot * 32 + role * 8`: the corner in
//! bits 0..2 of the vertex index, the section's dither role ([`ROLE_CHILD`], [`ROLE_FADE`]) in bits 3..4, the slot above.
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
//!
//! **V2 thin dither (docs/extensions/lod/MORPH.md, "Thin dither").** A refined node that lies in its children's band ([`CullPass::fade_band`]: its far corner beyond
//! [`DITHER_START`] of the children's switch distance) is drawn as well, in the *fade* role, and its drawn children in the *child* role: per fragment the child keeps
//! the pixels whose ordered-dither threshold is at least the weight `w` (0 at `DITHER_START * ds`, 1 at `ds`, the distance where the parent replaces them), the parent
//! the others (`lod.wgsl` `dither_keep`, the CPU mirror `look::dither_keep`). Opaque layer only; the water keeps the hard switch.

/// Table slots: the most sections resident at once (a section beyond is not uploaded).
pub const MAX_SECTIONS: usize = 32768;
/// Words of a table entry.
pub const ENTRY_WORDS: usize = 17;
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
/// Stats: sections tested (non-empty in the layer), sections that passed, quads drawn (after the face culling), quads of the passed sections (before it).
pub const CTL_STATS: usize = CTL_TOTALS + MAX_LAYER_ARENAS;
/// LOD-G1: the `VkDrawIndirectCommand` of the candidates' boxes (36 vertices, the instance count is counted by `cs_cull`) and the one of the retest boxes.
pub const CTL_CAND_BOXES: usize = CTL_STATS + 4;
pub const CTL_RETEST_BOXES: usize = CTL_STATS + 8;
/// The draw count of both box draws (always 1; see `Gpu::record_boxes`).
pub const CTL_BOX_COUNT: usize = CTL_STATS + 14;
pub const CTL_WORDS: usize = CTL_STATS + 16;
/// Bytes of a `VkDrawIndirectCommand`.
pub const CMD_BYTES: u64 = 16;

/// LOD-GPU-COST (lossless, not vanilla): `MC_CP3_OFF=<name>` (a comma list, the switch of the A/B rig) puts one of the GPU savings back.
pub fn switch_off(name: &str) -> bool {
    static LIST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LIST.get_or_init(|| std::env::var("MC_CP3_OFF").unwrap_or_default()).split(',').any(|t| t.trim() == name)
}

/// LOD-GPU-COST: the entry point of the bin scan and the groups of its dispatch: one workgroup an arena (`cs_scan_par`), not one thread for all of them (`cs_scan`;
/// `MC_CP3_OFF=lodscan` runs it as before).
pub fn scan_entry() -> (&'static std::ffi::CStr, u32) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| !switch_off("lodscan")) {
        (c"cs_scan_par", MAX_LAYER_ARENAS as u32)
    } else {
        (c"cs_scan", 1)
    }
}
/// V2 thin dither: the section's parent is drawn in the fade role over it: the section keeps a fragment when its dither threshold is at least the weight of its
/// own level's band (`lod.wgsl` `dither_keep`).
pub const ROLE_CHILD: u32 = 1;
/// V2 thin dither: the section refines (its children are drawn) but lies in their band: drawn as well, it keeps a fragment when the threshold is below the weight of
/// the children's band, so the two levels share every pixel of the band and the parent has all of it where it takes over.
pub const ROLE_FADE: u32 = 2;
/// V2 thin dither: where the band starts, a fraction of the switch distance `ds` (the children's level hands over to the parent's at `ds`, Euclidean: [`CullPass::accepted`]).
/// V2-6 (level crossfade, on by default): the band is the parent's error `e = ds / d` in `[1, DITHER_E_MAX]`, the parent's share `1 - smoothstep(1, DITHER_E_MAX, e)`
/// (`look::dither_band`, `lod.wgsl` `dither_weight`); the start is `1 / DITHER_E_MAX` of `ds`.
pub const DITHER_START: f32 = 1.0 / DITHER_E_MAX;
/// V2-6: the band's far end in parent error (see [`DITHER_START`]).
pub const DITHER_E_MAX: f32 = 1.1;

/// `MC_LOD_BAND`'s value as the band's start: an `e` in (1, 4] gives `1 / e`, anything else [`DITHER_START`].
pub fn band_start_of(v: Option<&str>) -> f32 {
    match v.and_then(|v| v.trim().parse::<f32>().ok()) {
        Some(e) if e > 1.0 && e <= 4.0 => 1.0 / e,
        _ => DITHER_START,
    }
}
/// LOD-FIX-D (birth fade): the section has no stand-in to complement it, so it only shows the share of its pixels `1 - w` ([`birth_code`]): it keeps a fragment
/// whose threshold is at least `w`, like a child, but without the distance band's weight (nothing is drawn in the other pixels: the node fades in from the
/// background). Only with a nonzero child code; a section drawn in [`ROLE_CHILD`] carries the same code.
pub const ROLE_BIRTH: u32 = 4;
/// LOD-FIX-D: the role word is the role bits (0..2), the section's own birth code (bits 3..6, the share it is still hidden as a newcomer) and the birth code of its children
/// (bits 7..10, the share the section still covers as the stand-in of children that fade in). 11 bits.
pub const ROLE_CODE_C: u32 = 3;
pub const ROLE_CODE_F: u32 = 7;
pub const ROLE_BITS: u32 = 11;
pub const ROLE_MASK: u32 = (1 << ROLE_BITS) - 1;
/// LOD-FIX-D: steps of a birth code (0 = grown in, 15 = just born).
pub const BIRTH_STEPS: u32 = 15;
/// LOD-FIX-D: how long a node group takes to fade in (ms), unless `MC_LOD_BIRTH=<ms>` says otherwise (0 = off).
pub const BIRTH_MS: u32 = 400;
/// User 2026-11-25 ("dithering is only for transitioning existing chunks into different levels of detail, not for when they render in the first time"): a node group
/// crossfades over its stand-in only when the stand-in was ready (drawn) at least this long (ms) before the group's youngest child arrived. A stand-in and its
/// children that become ready together (a cold fill) appear at once; a node drawn for the first time never fades in.
pub const SWAP_MIN_MS: u32 = 300;

/// The role word of [`ROLE_CHILD`] / [`ROLE_FADE`] / [`ROLE_BIRTH`] bits and the two birth codes.
pub const fn pack_role(bits: u32, code_c: u32, code_f: u32) -> u32 {
    (bits & 7) | (code_c & 15) << ROLE_CODE_C | (code_f & 15) << ROLE_CODE_F
}

/// LOD-FIX-D: the birth code of a node group born at `born` (ms) at `now`: `ceil(15 * (1 - age / fade_ms))`, 0 once the fade is over (or with it off). The group's
/// share of the pixels that still belong to the stand-in is `code / 15`.
pub const fn birth_code(fade_ms: u32, now: u32, born: u32) -> u32 {
    if fade_ms == 0 {
        return 0;
    }
    let age = now.saturating_sub(born);
    if age >= fade_ms {
        return 0;
    }
    (BIRTH_STEPS * (fade_ms - age)).div_ceil(fade_ms)
}

/// Vertex indices a table slot spans in `firstVertex` (see [`first_vertex`]): 3 bits of corner, [`ROLE_BITS`] of role word.
pub const SLOT_VERTICES: u32 = 8 << ROLE_BITS;

/// The `firstVertex` of a section's command: `lod.wgsl` `vs_indirect` reads the slot from bits 14.., the role word from bits 3..13 and the corner from bits 0..2.
pub const fn first_vertex(slot: u32, role: u32) -> u32 {
    slot * SLOT_VERTICES + (role & ROLE_MASK) * 8
}
/// Commands a section can need: runs of contiguous visible parts among eleven (six faces, the plant cards LK-6, four skirt sides V2-1) are at most six.
pub const CMDS_PER_SECTION: usize = 6;
/// Commands the command buffer holds.
pub const MAX_COMMANDS: usize = MAX_SECTIONS * CMDS_PER_SECTION;
/// The first table word of the face offsets (faces 1..5).
pub const FACE_WORD: usize = 8;
/// LK-5: the table word of the section's side-data offset (words into the side buffer, binding 9 of `lod.wgsl`), [`NO_SIDE`] when it has none.
pub const SIDE_WORD: usize = 13;
/// V2-1: the table words of the skirt counts: the quads of the solid part that are skirts, 16 bits per side (LOD-SEAL: a full-depth side can hold more than 255 quads),
/// -Z and +Z in [`SKIRT_WORD`], -X and +X in [`SKIRT_WORD2`]; stored after the faces and the cards (LK-7 (c)).
pub const SKIRT_WORD: usize = 15;
pub const SKIRT_WORD2: usize = 16;
/// The most skirt quads a side counts (16 bits).
pub const SKIRT_SIDE_MAX: u32 = 65535;
/// LK-6: the table word where the plant cards start inside the solid part (= where the faces end when there are none); they end where the skirts begin.
pub const CARD_WORD: usize = 14;
/// LK-6: bit of the run mask of [`face_runs`] that asks for the plant cards.
pub const CARD_MASK: u32 = 64;
/// LK-5: "no side data" in [`SIDE_WORD`].
pub const NO_SIDE: u32 = u32::MAX;
/// The bytes of the pass' uniform block (`CullU` of the shader) and the distance between two blocks.
pub const CULL_UNIFORM_BYTES: usize = 96 + 16 * 4 + 16 * 3 + 16 * MAX_LAYER_ARENAS + 16 + 64 + 16;
pub const CULL_UNIFORM_STRIDE: u64 = 1024;
/// Blocks a candidate's box is grown by on every side, so the box raster (another matrix chain than the draws') never decides on a rounding (LOD-G1).
pub const HIZ_EXPAND: f32 = 1.0;
/// The share of the screen above which a box is not rastered but its section drawn first (LOD-G1). The raster's cost is the boxes' area, so this is small: on the
/// generated hilly world at 80 chunks and 1080p (RTX 4060 Ti) the opaque pass took 1.00 / 0.68 / 0.54 ms at 0.25 / 0.05 / 0.01 against about 0.75 ms without the
/// test; below 0.004 too many sections are drawn first to hide much. `MC_LOD_HIZ_SHARE` overrides it.
pub const HIZ_SCREEN_SHARE: f32 = 0.01;
/// Frames between two retests of the sections drawn first (they lose their flag; the raster of their boxes against the final depth gives it back).
pub const HIZ_RETEST_EVERY: u64 = 8;
/// A camera that moved this far (blocks) between two passes counts as a cut: the frame is drawn without the occlusion test.
pub const HIZ_CUT_BLOCKS: f64 = 48.0;
const _: () = assert!(CULL_UNIFORM_BYTES as u64 <= CULL_UNIFORM_STRIDE);
/// Blocks beyond a plane before a box counts as outside (the CPU octree's margin).
pub const MARGIN: f32 = 0.25;
/// Marks a slot the pass dropped.
pub const NONE: u32 = u32::MAX;
/// The stamp's bits in `meta` (12..30): the clock of the swap fade in ms, modulo 2^18 (a swap lasts under a second, so the difference of two stamps is exact).
pub const BORN_BITS: u32 = 18;
/// Swap crossfade (user 2026-11-25: dithering only where terrain already on screen changes): the section's entry is a GHOST, the old mesh of a key whose new mesh
/// was just set. It stays drawn for `birth_ms` in the stand-in's role ([`ROLE_FADE`], the code of its age) and the new entry carries [`SWAP_NEW`]
/// ([`ROLE_BIRTH`] with the same code): complementary pixel sets, so the old mesh crossfades into the new one. Bits 31 / 30 of `meta`, the stamp below them.
pub const SWAP_GHOST: u32 = 1 << 31;
pub const SWAP_NEW: u32 = 1 << 30;
/// The meta word's flags, the stamp's mask.
pub const SWAP_FLAGS: u32 = SWAP_GHOST | SWAP_NEW;
pub const SWAP_STAMP_MASK: u32 = (1 << BORN_BITS) - 1;

/// `meta` with the swap flag (`SWAP_GHOST` or `SWAP_NEW`) and the stamp (ms) of the swap set.
pub const fn swap_mark(meta: u32, flag: u32, now_ms: u32) -> u32 {
    (meta & !(SWAP_FLAGS | SWAP_STAMP_MASK << 12)) | flag | (now_ms & SWAP_STAMP_MASK) << 12
}

/// The birth code of a swap stamped in `meta` ([`birth_code`] of the age, modulo the stamp's range).
pub const fn swap_code(meta: u32, fade_ms: u32, now_ms: u32) -> u32 {
    let age = now_ms.wrapping_sub(meta >> 12) & SWAP_STAMP_MASK;
    birth_code(fade_ms, age, 0)
}

/// The role of a section whose entry's `meta` carries a swap mark, from the role the walk gave its node (`base`; the ghost and the new entry have the same node):
/// the ghost is the stand-in ([`ROLE_FADE`] with the swap's code, nothing once it has faded, never on the water layer), the new entry keeps the other pixels
/// ([`ROLE_BIRTH`], its child code raised to the swap's). A node the walk draws as a fade candidate keeps its role and drops the ghost (no second partner).
pub fn swap_role(base: Option<u32>, meta: u32, fade_ms: u32, now_ms: u32, water: bool) -> Option<u32> {
    if meta & SWAP_FLAGS == 0 {
        return base;
    }
    let code = if water { 0 } else { swap_code(meta, fade_ms, now_ms) };
    let r = base?;
    if meta & SWAP_GHOST != 0 {
        return (code > 0 && r & ROLE_FADE == 0).then(|| pack_role(ROLE_FADE, 0, code));
    }
    if code == 0 || r & ROLE_FADE != 0 {
        return Some(r);
    }
    let cc = ((r >> ROLE_CODE_C) & 15).max(code);
    Some((r & !(15 << ROLE_CODE_C)) | ROLE_BIRTH | cc << ROLE_CODE_C)
}

/// One layer's part of an entry: the arena, the first quad, the quad count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub arena: u32,
    pub first: u32,
    pub count: u32,
}

/// The entry of a section; `faces` are the offsets of the faces 1..5 inside the solid part and, last, where the plant cards start ([`face_layout`]).
pub fn pack_entry(origin: [i64; 3], level: u8, solid: Part, water: Part, born: u32, faces: [u32; 6]) -> [u32; ENTRY_WORDS] {
    debug_assert!(level < 16 && solid.arena < 16 && water.arena < 16);
    let meta = level as u32 | (solid.arena & 15) << 4 | (water.arena & 15) << 8 | (born & SWAP_STAMP_MASK) << 12;
    let mut e = [0u32; ENTRY_WORDS];
    e[..8].copy_from_slice(&[origin[0] as i32 as u32, origin[1] as i32 as u32, origin[2] as i32 as u32, meta, solid.first, solid.count, water.first, water.count]);
    e[FACE_WORD..FACE_WORD + 5].copy_from_slice(&faces[..5]);
    e[SIDE_WORD] = NO_SIDE;
    e[CARD_WORD] = faces[5];
    e
}

/// V2-1: `e` with the skirt counts of the solid part's tail (per side -Z, +Z, -X, +X, at most [`SKIRT_SIDE_MAX`] each) in [`SKIRT_WORD`] and [`SKIRT_WORD2`].
pub fn with_skirts(mut e: [u32; ENTRY_WORDS], skirts: [u32; 4]) -> [u32; ENTRY_WORDS] {
    let c = skirts.map(|c| c.min(SKIRT_SIDE_MAX));
    e[SKIRT_WORD] = c[0] | c[1] << 16;
    e[SKIRT_WORD2] = c[2] | c[3] << 16;
    e
}

/// The skirt counts of an entry (see [`with_skirts`]).
pub fn skirts_of(e: &[u32; ENTRY_WORDS]) -> [u32; 4] {
    std::array::from_fn(|i| (e[SKIRT_WORD + i / 2] >> (16 * (i % 2))) & SKIRT_SIDE_MAX)
}

/// V2-1: a quad is a skirt (`mc_lod::mesh::is_skirt`: the biome byte of word 1).
pub fn quad_is_skirt(q: [u32; 2]) -> bool {
    mc_lod::mesh::is_skirt(&q)
}

/// The face of a packed quad (`mc_lod::mesh`: bits 25..28 of word 0).
pub fn quad_face(q: [u32; 2]) -> usize {
    ((q[0] >> 25) & 7) as usize
}

/// Faces of a section's solid quads sorted (a stable sort when they are not already), the offsets where the faces 1..5 start, then where the plant cards (the faces 6
/// and 7) start, and (V2-1) the counts of the skirts (the quads marked `FLAG_SKIRT`, sorted by side -Z, +Z, -X, +X after the faces and cards; at most [`SKIRT_SIDE_MAX`] a side, the
/// rest are dropped: a 32 x 32 border has no more).
pub fn face_layout(quads: &[[u32; 2]]) -> (std::borrow::Cow<'_, [[u32; 2]]>, [u32; 6], [u32; 4]) {
    let n_skirt = quads.iter().filter(|&&q| quad_is_skirt(q)).count();
    let (main, tail) = quads.split_at(quads.len() - n_skirt);
    let sorted = |v: &[[u32; 2]]| v.windows(2).all(|w| quad_face(w[0]) <= quad_face(w[1]));
    let mut counts = [0u32; 4];
    for q in tail.iter().filter(|&&q| matches!(quad_face(q), 2..=5)) {
        counts[quad_face(*q) - 2] += 1;
    }
    let ordered = !main.iter().any(|&q| quad_is_skirt(q)) && sorted(main) && sorted(tail) && tail.iter().all(|&q| matches!(quad_face(q), 2..=5)) && counts.iter().all(|&c| c <= SKIRT_SIDE_MAX);
    let quads: std::borrow::Cow<'_, [[u32; 2]]> = if ordered {
        std::borrow::Cow::Borrowed(quads)
    } else {
        let mut main: Vec<[u32; 2]> = quads.iter().copied().filter(|&q| !quad_is_skirt(q)).collect();
        main.sort_by_key(|&q| quad_face(q));
        let mut tail: Vec<[u32; 2]> = quads.iter().copied().filter(|&q| quad_is_skirt(q) && matches!(quad_face(q), 2..=5)).collect();
        tail.sort_by_key(|&q| quad_face(q));
        counts = [0; 4];
        let mut kept = Vec::with_capacity(tail.len());
        for q in tail {
            let side = quad_face(q) - 2;
            if counts[side] < SKIRT_SIDE_MAX {
                counts[side] += 1;
                kept.push(q);
            }
        }
        main.extend(kept);
        std::borrow::Cow::Owned(main)
    };
    let main_len = quads.len() - counts.iter().sum::<u32>() as usize;
    let mut starts = [0u32; 6];
    // (face f + 1 starts after the quads of the faces up to f)
    for (f, st) in starts.iter_mut().enumerate() {
        *st = quads[..main_len].partition_point(|&q| quad_face(q) <= f) as u32;
    }
    (quads, starts, counts)
}

/// Bit `f` is set when the faces of direction `f` (0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X) of a section can face the camera. `min` / `max` are the section's corners
/// relative to the camera. The face towards +axis lies on a plane at or beyond the min plane (the first voxel's far side), so it shows only when the camera is
/// beyond the min plane; the face towards -axis lies at or before the max plane, so it shows only when the camera is before it. Inside the slab both can show.
pub fn face_mask(min: [f32; 3], max: [f32; 3]) -> u32 {
    u32::from(max[1] > 0.0) | u32::from(min[1] < 0.0) << 1 | u32::from(max[2] > 0.0) << 2 | u32::from(min[2] < 0.0) << 3 | u32::from(max[0] > 0.0) << 4 | u32::from(min[0] < 0.0) << 5
}

/// The `(start, length)` ranges of quads (inside the section's solid part) to draw for the parts of `mask`: bits 0..5 the faces (as [`face_mask`]), bit 6 ([`CARD_MASK`])
/// the plant cards (the quads from `starts[5]` to the skirts), bits 7..10 (V2-1) the skirt sides -Z, +Z, -X, +X ([`skirt_mask`]). `count` is the part's quads, the last
/// `skirts.sum()` of them skirts. Empty parts are skipped and parts whose ranges touch are one range. At most [`CMDS_PER_SECTION`] (no more than six runs fit among
/// eleven parts); also the number of ranges.
pub fn face_runs(starts: &[u32; 6], count: u32, skirts: [u32; 4], mask: u32) -> ([[u32; 2]; CMDS_PER_SECTION], usize) {
    let main = count - skirts.iter().sum::<u32>().min(count);
    let mut out = [[0u32; 2]; CMDS_PER_SECTION];
    let mut n = 0;
    for f in 0..11usize {
        let (a, b) = if f < 6 {
            (if f == 0 { 0 } else { starts[f - 1].min(main) }, if f == 5 { starts[5].min(main) } else { starts[f].min(main) })
        } else if f == 6 {
            (starts[5].min(main), main)
        } else {
            let a = main + skirts[..f - 7].iter().sum::<u32>();
            (a, a + skirts[f - 7])
        };
        if (mask >> f) & 1 == 0 || b <= a {
            continue;
        }
        if n > 0 && out[n - 1][0] + out[n - 1][1] == a {
            out[n - 1][1] += b - a;
        } else {
            out[n] = [a, b - a];
            n += 1;
        }
    }
    (out, n)
}

/// V2-1: the skirt sides (bits 7..10 of the run mask) a section draws: a side with skirts whose face can face the camera (`faces`, [`face_mask`]) and whose
/// neighbouring node is not drawn at this level (`open`, [`CullPass::skirt_sides`]).
pub fn skirt_mask(skirts: [u32; 4], faces: u32, open: u32) -> u32 {
    (0..4).filter(|&s| skirts[s] > 0 && (faces >> (2 + s)) & 1 == 1 && (open >> s) & 1 == 1).fold(0, |m, s| m | 1 << (7 + s))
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
    /// Draw only the faces that can face the camera (LOD-G6); off: every face of a visible section (the picture is the same, only slower).
    pub face_cull: bool,
    /// The occlusion test of the opaque layer (LOD-G1); `phase` 0 is off.
    pub hiz: HizPass,
    /// Slice 5: the plant cards of a section are drawn when its Chebyshev distance (the nearest point of its box, x and z) is within this many blocks; 0 = no cards.
    pub card_range: f32,
    /// Level hysteresis (LOD-FIX-C): the walk's camera is this far (blocks, x then z) from the real one ([`leash_step`]): the quality rule, the seam rule and the
    /// dither band measure the distance from the leashed camera, so a camera that wobbles across a switch distance does not flip the level every frame. The frustum,
    /// the range and the occlusion test keep the real camera. Zero = no hysteresis. Travels in the padding words of `cam_floor` / `cam_frac` (`lod_cull.wgsl` `walk_off`).
    pub walk_off: [f32; 2],
}

/// Level hysteresis: how far (blocks) the walk's camera may trail the real one before it is dragged along. A node at its switch distance flips only after the camera
/// has moved this far, in either direction, instead of at every frame's wobble (walking bob, jitter, a strafing step).
pub const WALK_LEASH: f64 = 3.0;
/// A camera that jumped farther than this (a teleport, a dimension change, a respawn) takes the walk's camera with it at once.
pub const WALK_SNAP: f64 = 64.0;

/// One frame of the leash: the walk camera `prev` (x, z; None the first time) follows `cam` only as far as it must to stay within [`WALK_LEASH`] of it; a jump over
/// [`WALK_SNAP`] snaps. Idempotent for one `cam` (the opaque and the water pass of a frame get the same answer).
pub fn leash_step(prev: Option<[f64; 2]>, cam: [f64; 2]) -> [f64; 2] {
    let Some(p) = prev else { return cam };
    let (dx, dz) = (p[0] - cam[0], p[1] - cam[1]);
    let d = (dx * dx + dz * dz).sqrt();
    if !d.is_finite() || d >= WALK_SNAP {
        cam
    } else if d <= WALK_LEASH {
        p
    } else {
        let k = WALK_LEASH / d;
        [cam[0] + dx * k, cam[1] + dz * k]
    }
}

/// LOD-G1: what `cs_cull` and the box raster need for the two-phase occlusion test. Phase 1 draws the sections seen last time (and those whose box the raster
/// cannot judge) and lists the others as candidates; the candidates' boxes are rastered against the depth that is then in the frame (the real terrain and
/// phase 1's sections); phase 2 draws the candidates with a passing fragment. Whatever the flags say, the picture is the one without the test: a box that
/// fails everywhere lies wholly behind drawn surfaces, so every fragment of its section would fail the depth test.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HizPass {
    /// 0 off, 1 the first phase, 2 the second.
    pub phase: u32,
    /// A retest frame: the sections drawn first lose their flag and their boxes are rastered against the final depth.
    pub retest: bool,
    /// A cut: every section is drawn first (the frame is the one without the test, and a retest).
    pub cut: bool,
    /// The box raster draws the retest boxes (the uniform block of the second phase serves it).
    pub retest_boxes: bool,
    /// The share of the screen above which a box is not rastered but its section drawn first.
    pub share: f32,
    /// Projection * model-view with the reverse-Z depth (`lod.wgsl` `place`), camera-relative, column major.
    pub clip: [f32; 16],
}

/// `lod.wgsl`'s clip space from the GL matrices: `proj * model_view` with the depth row `(w - z) / 2`.
pub fn reverse_z_clip(proj: &[f32; 16], mv: &[f32; 16]) -> [f32; 16] {
    let mut m = [0f64; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| proj[k * 4 + r] as f64 * mv[c * 4 + k] as f64).sum();
        }
    }
    for c in 0..4 {
        m[c * 4 + 2] = 0.5 * (m[c * 4 + 3] - m[c * 4 + 2]);
    }
    m.map(|v| v as f32)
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
    /// V2 thin dither: the level hand-over cross-fades over [`Selection::band_start`]..1 of the switch distance (opaque layer). The renderer clears it for
    /// `MC_LOD_DITHER=0` and a Level Blend of 0.
    pub dither: bool,
    /// V2-6: where the band starts, a fraction of the switch distance (`1 / e`, the `lod_fade_band` slider: `LodRenderer::set_level_blend`); [`DITHER_START`] by default.
    pub band_start: f32,
    /// The zoom factor the applied plan was selected with (1: no view cone). Informational since LOD-FIX-C: the load-in `too_coarse` test no longer reads it (it
    /// judges with the base plan's focal, see [`Selection::zoomed`]).
    pub plan_factor: f32,
    /// The focal length the `too_coarse` test runs with (0 = `focal_px`). Set by [`Selection::zoomed`] to the base plan's focal (LOD-FIX-C / P19-8).
    pub too_coarse_focal_px: f32,
    /// The 2026-11-19 load-in rule ([`CullPass::too_coarse`]): a node too coarse for its distance is hidden instead of standing in for children that are not ready.
    /// **Off** since the user's decision of 2026-11-25 ("never a gap"): a node with unready children draws its finest ready ancestor at any level, with the birth
    /// dither. On with `MC_LOD_HIDE_COARSE=1` (the A/B of the old look).
    pub hide_coarse: bool,
    /// User 2026-11-25 (near stand-ins): within this many blocks of the camera (nearest point of the node, 0 = off everywhere) a node that is more than
    /// [`NEAR_CAP_LEVELS`] levels coarser than its distance allows never stands in for children that are not ready: it draws nothing (the seal walls show a cliff, or the
    /// quick land of the finer levels does), so no giant block sits beside the camera while the near ground loads. Used while [`Selection::hide_coarse`] is off.
    pub near_cap_blocks: f32,
    /// LOD-FIX-D: the birth fade of a node group in ms (0 = off) and the clock (ms) the nodes' birth stamps ([`NodeSet::insert_at`]) are read against.
    pub birth_ms: u32,
    pub now_ms: u32,
}

impl Selection {
    /// The focal length `too_coarse` judges with: the frame's own when the frame selection did not set one.
    pub fn coarse_focal(&self) -> f32 {
        if self.too_coarse_focal_px > 0.0 {
            self.too_coarse_focal_px
        } else {
            self.focal_px
        }
    }
}

impl Selection {
    /// LOD-FIX-C / P19-8: this (base plan) selection for a frame zoomed by `f` (> 1, a narrowed field of view): the frame's focal grows by `f` (the quality rule, the
    /// morph and the dither follow the zoom), but the load-in `too_coarse` test keeps judging with the base plan's focal. A zoom only ever refines where the finer
    /// children are ready ([`CullPass::refines`]); it never hides a node of the base plan. Before, the test judged by the plan's own zoom factor: a zoomed plan hid every
    /// base leaf of its view cone that was 2 or more levels too coarse for the zoom (levels 1 and 2 never stand in, level 3 and up only one level coarser), and the far
    /// land vanished until the cone's finer nodes arrived (2 000+ blocks away: slowly, or never when the node or server budget cut them).
    pub fn zoomed(mut self, f: f64) -> Selection {
        let base = f64::from(self.focal_px);
        self.focal_px = (base * f) as f32;
        self.too_coarse_focal_px = base as f32;
        self
    }
}

impl Default for Selection {
    fn default() -> Selection {
        Selection { enabled: false, quality_px: 2.0, focal_px: 771.0, top_level: 5, cover: None, max_distance: 1280.0, dither: true, band_start: DITHER_START, plan_factor: 1.0, too_coarse_focal_px: 0.0, hide_coarse: false, near_cap_blocks: 0.0, birth_ms: 0, now_ms: 0 }
    }
}

/// LOD cache fix M1: the slack (blocks) the `too_coarse` test gives the distance and the cover gap: the plan is made at the player's position of up to
/// 2 x `REPLAN_BLOCKS` ago (the client replans every 16 blocks; one more for a late plan), so a node the player just walked into the switch distance of is still
/// the plan's leaf. Mirrored by `COARSE_SLACK` in `lod_cull.wgsl`.
pub const COARSE_SLACK: f32 = 32.0;
/// Near stand-in cap ([`Selection::near_cap_blocks`]): how many levels coarser than the distance allows a stand-in may be (user 2026-11-25: "at most 1-2 levels"). Mirrored by
/// `lod_cull.wgsl` `too_coarse`.
pub const NEAR_CAP_LEVELS: u32 = 2;
/// The default reach of the cap (blocks): about the first rings of the ring order.
pub const NEAR_STANDIN_BLOCKS: f32 = 256.0;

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
        // (the pad words carry the walk's camera offset: `lod_cull.wgsl` `walk_off`)
        put(self.walk_off[0].to_bits());
        for v in self.cam_frac {
            put(v.to_bits());
        }
        put(self.walk_off[1].to_bits());
        for v in [self.slots, self.layer, BINS, self.arenas] {
            put(v);
        }
        let r = self.max_distance.max(1.0);
        // (w: the reach of the near stand-in cap, 0 = the old rule's mode or none: `lod_cull.wgsl` `too_coarse`)
        let near_cap = if self.select.hide_coarse { 0.0 } else { self.select.near_cap_blocks.max(0.0) };
        for v in [r * r, r, self.card_range, near_cap] {
            put(v.to_bits());
        }
        let sel = &self.select;
        // (z: the thin dither's start, 0 = off; the water layer never dithers)
        let dither = if sel.dither && self.layer == 0 { sel.band_start } else { 0.0 };
        // (w: the quality / focal ratio the load-in `too_coarse` test judges with: the plan's zoom factor, not the frame's; negative: the rule is off, no node is hidden)
        let hide = if sel.hide_coarse || sel.near_cap_blocks > 0.0 { sel.quality_px / sel.coarse_focal().max(1.0) } else { -1.0 };
        for v in [sel.quality_px / sel.focal_px.max(1.0), sel.max_distance, dither, hide] {
            put(v.to_bits());
        }
        for v in [u32::from(sel.enabled), sel.top_level, u32::from(sel.cover.is_some()), u32::from(self.face_cull)] {
            put(v);
        }
        for v in sel.cover.unwrap_or([0; 4]) {
            put(v as u32);
        }
        // (the pad words of the first arena's segment carry the birth fade's length and the clock, in ms: `lod_cull.wgsl` `birth_ms`, `now_ms`; the water layer has none)
        let birth = if self.layer == 0 { sel.birth_ms } else { 0 };
        for (i, s) in self.segs.iter().enumerate() {
            put(s[0]);
            put(s[1]);
            put(if i == 0 { birth } else { 0 });
            put(if i == 0 { sel.now_ms } else { 0 });
        }
        let h = &self.hiz;
        for v in [h.phase, u32::from(h.retest), u32::from(h.cut), u32::from(h.retest_boxes)] {
            put(v);
        }
        for v in h.clip {
            put(v.to_bits());
        }
        for v in [HIZ_EXPAND, h.share, 0.0, 0.0] {
            put(v.to_bits());
        }
        debug_assert_eq!(at, CULL_UNIFORM_BYTES);
        b
    }
}


/// Cells of the ready-node hash (a power of two; at most half are used: 32 768 nodes, one for each slot of the section table at the most). LOD-NODE-TABLE: was
/// 1 << 15 (16 384 nodes): Fine at RD 32 / LOD 256 wants about 20 000, and the ~3 500 nodes past the cap never became ready. `lod_cull.wgsl` `NODE_MASK` is this
/// minus one.
pub const NODE_CAP: usize = 1 << 16;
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
    cells: Vec<[u32; 3]>,
    live: usize,
    tombs: usize,
    dirty: Vec<u32>,
    is_dirty: Vec<bool>,
}

impl Default for NodeSet {
    fn default() -> NodeSet {
        NodeSet { cells: vec![[0; 3]; NODE_CAP], live: 0, tombs: 0, dirty: Vec::new(), is_dirty: vec![false; NODE_CAP] }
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
            if c[0] == key[0] && c[1] == key[1] {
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

    /// The time (ms) the node was added (LOD-FIX-D, the birth fade's clock).
    pub fn born(&self, level: u32, x: i32, z: i32) -> Option<u32> {
        self.find(level, x, z).map(|i| self.cells[i][2])
    }

    /// False when the set is full (the node is not added; the section stays out of the hierarchy). Born at 0 (long ago for a clock that has run).
    pub fn insert(&mut self, level: u32, x: i32, z: i32) -> bool {
        self.insert_at(level, x, z, 0)
    }

    /// [`NodeSet::insert`] with the node's birth time (ms); a node that is in the set keeps its stamp.
    pub fn insert_at(&mut self, level: u32, x: i32, z: i32, born: u32) -> bool {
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
                let k = node_key(level, x, z);
                self.cells[i] = [k[0], k[1], born];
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
            self.cells[i] = [0, TOMB, 0];
            self.live -= 1;
            self.tombs += 1;
            self.touch(i);
        }
    }

    pub fn clear(&mut self) {
        for i in 0..NODE_CAP {
            if self.cells[i] != [0, 0, 0] {
                self.cells[i] = [0, 0, 0];
                self.touch(i);
            }
        }
        self.live = 0;
        self.tombs = 0;
    }

    /// Re-inserts the live nodes into clean cells (the removed cells are gone); every cell is dirty afterwards.
    fn rebuild(&mut self) {
        let old = std::mem::replace(&mut self.cells, vec![[0; 3]; NODE_CAP]);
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
    pub fn take_dirty(&mut self) -> Vec<(u32, [u32; 3])> {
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

/// V2 thin dither: the horizontal distance from the camera to the column node's farthest corner (blocks; `lod_cull.wgsl` `node_far`).
pub fn node_far(level: u32, nx: i32, nz: i32, cam_floor: [i32; 3], cam_frac: [f32; 3]) -> f32 {
    let size = (32i32 << level) as f32;
    let (x0, z0) = (nx.wrapping_shl(5 + level), nz.wrapping_shl(5 + level));
    let lx = x0.wrapping_sub(cam_floor[0]) as f32 - cam_frac[0];
    let lz = z0.wrapping_sub(cam_floor[2]) as f32 - cam_frac[2];
    let dx = lx.abs().max((lx + size).abs());
    let dz = lz.abs().max((lz + size).abs());
    (dx * dx + dz * dz).sqrt()
}

/// Seam fix (mc-lod `select::SEAM_L0`): a node nearer than this (Chebyshev, blocks) to the plan's cover is level 0, the limit doubling with each level.
pub const SEAM_L0: f32 = 32.0;

impl CullPass {
    /// The Chebyshev distance from the column node's square to the plan's cover (huge without one).
    fn cover_gap(&self, level: u32, nx: i32, nz: i32) -> f32 {
        let Some(c) = self.select.cover else { return f32::MAX };
        let size = 32i64 << level;
        let (x0, z0) = ((nx as i64) << (5 + level), (nz as i64) << (5 + level));
        let dx = (c[0] as i64 - (x0 + size)).max(x0 - c[2] as i64).max(0);
        let dz = (c[1] as i64 - (z0 + size)).max(z0 - c[3] as i64).max(0);
        dx.max(dz) as f32
    }

    /// The fraction lanes of the camera the walk measures distances from: the real camera plus the leash's offset ([`CullPass::walk_off`]).
    fn walk_frac(&self) -> [f32; 3] {
        [self.cam_frac[0] + self.walk_off[0], self.cam_frac[1], self.cam_frac[2] + self.walk_off[1]]
    }

    /// Whether the node's level is fine for its distance (the quality rule) and for its distance to the cover (the seam rule).
    pub fn accepted(&self, level: u32, nx: i32, nz: i32) -> bool {
        if level == 0 {
            return true;
        }
        let d = node_dist(level, nx, nz, self.cam_floor, self.walk_frac());
        (1u32 << level) as f32 <= self.select.quality_px / self.select.focal_px.max(1.0) * d && self.cover_gap(level, nx, nz) > SEAM_L0 * (1u32 << (level - 1)) as f32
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
        node_dist(level, nx, nz, self.cam_floor, self.walk_frac()) > self.select.max_distance
    }

    /// The node splits into its children: a voxel is bigger than the quality allows at its nearest point, and every child is ready or not needed.
    pub fn refines(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        if level == 0 || self.accepted(level, nx, nz) {
            return false;
        }
        // (LOD load-in: a node that would never stand in (`too_coarse`) splits whether its children are ready or not: the children that are ready draw at once,
        // the others draw nothing yet. Before, a near leaf waited for every sibling of every ancestor up to the top node: the whole 1024-block tile)
        if self.too_coarse(level, nx, nz) {
            return true;
        }
        self.children_ready(nodes, level, nx, nz)
    }

    /// Every child of the node is ready or not needed (the node is not accepted and has level >= 1).
    fn children_ready(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        (0..4).all(|c| {
            let (cx, cz) = (nx * 2 + (c & 1), nz * 2 + (c >> 1));
            nodes.contains(level - 1, cx, cz) || self.exempt(level - 1, cx, cz)
        })
    }

    /// LOD load-in (user rule 2026-11-19: "nearby LODs invisible until they are resolved to more detail than the big blocks; the big blocks are for further away"):
    /// whether a node that is not fine enough for its distance (not [`CullPass::accepted`]) is hidden instead of standing in for children that are not ready. A
    /// stand-in is allowed only where it is the right size for the ground: at most one level coarser than the distance allows (the level below it is accepted at
    /// its nearest point) and itself level 3 or more (a voxel of 8 blocks or more: the levels 0 to 2 of the near range never stand in, whatever the quality).
    /// Mirrored by `lod_cull.wgsl` `too_coarse`; an accepted node, and level 0, is never hidden.
    pub fn too_coarse(&self, level: u32, nx: i32, nz: i32) -> bool {
        if level == 0 {
            return false;
        }
        // (user 2026-11-25, "never a gap": the old rule is off unless `Selection::hide_coarse`; the rest of the walk then needs the children of a node to split it, so a
        // node with unready children is drawn at any level, except within the near stand-in cap)
        if !self.select.hide_coarse {
            return self.near_capped(level, nx, nz);
        }
        // (the plan's own zoom factor and a slack for the plan's age: LOD cache fix H1 / M1; a node the frame accepts is accepted here too, the focal is smaller)
        let ratio = self.select.quality_px / self.select.coarse_focal().max(1.0);
        let d = node_dist(level, nx, nz, self.cam_floor, self.walk_frac()) + COARSE_SLACK;
        let gap = self.cover_gap(level, nx, nz) + COARSE_SLACK;
        let fine = |l: u32| (1u32 << l) as f32 <= ratio * d && gap > SEAM_L0 * (1u32 << (l - 1)) as f32;
        if fine(level) {
            return false;
        }
        if level < 3 {
            return true;
        }
        !fine(level - 1)
    }

    /// Near stand-in cap ([`Selection::near_cap_blocks`]): the node is within the cap's reach, is not fine enough for its distance, and is more than [`NEAR_CAP_LEVELS`]
    /// levels above the finest level that would be (nodes of those levels, and any node beyond the reach, may stand in as before). Mirrored by `lod_cull.wgsl` `too_coarse`.
    fn near_capped(&self, level: u32, nx: i32, nz: i32) -> bool {
        let reach = self.select.near_cap_blocks;
        if reach <= 0.0 || level <= NEAR_CAP_LEVELS {
            return false;
        }
        let near = node_dist(level, nx, nz, self.cam_floor, self.walk_frac());
        if near > reach {
            return false;
        }
        let ratio = self.select.quality_px / self.select.coarse_focal().max(1.0);
        let d = near + COARSE_SLACK;
        let gap = self.cover_gap(level, nx, nz) + COARSE_SLACK;
        let fine = |l: u32| (1u32 << l) as f32 <= ratio * d && gap > SEAM_L0 * (1u32 << (l - 1)) as f32;
        !fine(level) && !fine(level - NEAR_CAP_LEVELS)
    }

    /// Whether the node of level `level` at (nx, nz) is the one drawn over its ground: ready, not refined, and every ancestor refined.
    pub fn keeps_node(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        if !nodes.contains(level, nx, nz) || self.refines(nodes, level, nx, nz) || self.too_coarse(level, nx, nz) {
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

    /// V2 thin dither: the node of level `level` (>= 1) lies in its children's band: its farthest point is beyond [`DITHER_START`] of the distance where it would be
    /// accepted (`ds = 2^level / sel`, the children's switch distance), and the seam rule does not hold it back (the cover-gap clause of [`CullPass::accepted`]
    /// holds, so near the real chunks nothing changes). Off without [`Selection::dither`] and on the water layer.
    pub fn fade_band(&self, level: u32, nx: i32, nz: i32) -> bool {
        if !self.select.dither || self.layer != 0 || level == 0 || level > self.select.top_level {
            return false;
        }
        let sel = self.select.quality_px / self.select.focal_px.max(1.0);
        node_far(level, nx, nz, self.cam_floor, self.walk_frac()) > self.select.band_start * (1u32 << level) as f32 / sel
            && self.cover_gap(level, nx, nz) > SEAM_L0 * (1u32 << (level - 1)) as f32
    }

    /// LOD-FIX-D: the birth code of the group of the four children of the node (`level`, `nx`, `nz`; the group's age is its youngest child's, so the four fade in
    /// together, whenever the last one arrived). 0 without the fade, on the water layer, for level 0, a group of no ready child, and for a node that was never
    /// visible as a stand-in ([`CullPass::too_coarse`]: the near ring's "hidden until detailed" rule is unchanged: nothing appears for the fade).
    pub fn children_code(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> u32 {
        if self.select.birth_ms == 0 || self.layer != 0 || level == 0 || level > self.select.top_level || self.too_coarse(level, nx, nz) {
            return 0;
        }
        let youngest = (0..4).filter_map(|c| nodes.born(level - 1, nx * 2 + (c & 1), nz * 2 + (c >> 1))).max();
        // (only a swap of an area that was drawn already: the stand-in is the node itself)
        match (youngest, nodes.born(level, nx, nz)) {
            (Some(b), Some(own)) if b >= own.saturating_add(SWAP_MIN_MS) => birth_code(self.select.birth_ms, self.select.now_ms, b),
            _ => 0,
        }
    }

    /// V2 thin dither: the node is drawn in the fade role: ready, refined (its children are drawn), every ancestor refined, and in its children's band, or its
    /// children are still fading in (LOD-FIX-D: the stand-in stays until they have).
    pub fn fades_node(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> bool {
        // (the fade partner needs its children really drawn: the children's readiness, not the `too_coarse` shortcut of `refines`)
        if !nodes.contains(level, nx, nz) || self.accepted(level, nx, nz) || !self.children_ready(nodes, level, nx, nz) {
            return false;
        }
        if !self.fade_band(level, nx, nz) && self.children_code(nodes, level, nx, nz) == 0 {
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

    /// The role a section of the node is drawn in ([`ROLE_CHILD`] | [`ROLE_FADE`]), `None` when it is not drawn (the selection on: `cs_cull`'s decision).
    pub fn draw_role(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> Option<u32> {
        let mut role = if self.keeps_node(nodes, level, nx, nz) {
            0
        } else if self.fades_node(nodes, level, nx, nz) {
            ROLE_FADE
        } else {
            return None;
        };
        let mut code_f = 0;
        if role & ROLE_FADE != 0 {
            code_f = self.children_code(nodes, level, nx, nz);
        }
        // (the parent stands in while the group of the node and its siblings crossfades in: the node takes the group's code. With no stand-in (the parent is not ready,
        // lacks a sibling of the group, or there is none: the top level), or a stand-in that was drawn for less than SWAP_MIN_MS, the node appears at once: since the
        // user's decision of 2026-11-25 a node drawn for the first time never fades in, so there is no ROLE_BIRTH any more)
        let mut code_c = 0;
        if level < self.select.top_level && self.fades_node(nodes, level + 1, nx >> 1, nz >> 1) {
            role |= ROLE_CHILD;
            code_c = self.children_code(nodes, level + 1, nx >> 1, nz >> 1);
        }
        Some(pack_role(role, code_c, code_f))
    }
}

impl CullPass {
    /// V2-1: bit `s` (sides -Z, +Z, -X, +X) is set when the node's neighbour on that side is **not** drawn at this level: it is not ready, or its parent is fine
    /// enough to be drawn instead (it is coarser), or it refines (finer children are drawn). The skirts of that side then close the slit between the two grounds.
    /// With the selection off (the CPU decides the levels) every side is open: a skirt is hidden inside the ground where it is not needed.
    pub fn skirt_sides(&self, nodes: &NodeSet, level: u32, nx: i32, nz: i32) -> u32 {
        if !self.select.enabled {
            return 15;
        }
        let mut m = 0;
        for (s, (dx, dz)) in [(0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().enumerate() {
            let (bx, bz) = (nx + dx, nz + dz);
            let coarser = level < self.select.top_level && self.accepted(level + 1, bx >> 1, bz >> 1);
            let finer = !self.accepted(level, bx, bz);
            if !nodes.contains(level, bx, bz) || coarser || finer {
                m |= 1 << s;
            }
        }
        m
    }
}

/// What `cs_cull` keeps of one slot: the key, the ranges of quads to draw (one command each) and the quads of the whole layer part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keep {
    pub key: u32,
    pub runs: Vec<[u32; 2]>,
    pub all_quads: u32,
    /// V2 thin dither: [`ROLE_CHILD`] | [`ROLE_FADE`] (0 without the selection or the dither).
    pub role: u32,
}

/// The key of a section the pass keeps (`arena * BINS + bin`), or `None`: what `cs_cull` does for one slot, in Rust (the device test compares them).
pub fn reference_key(e: &[u32; ENTRY_WORDS], p: &CullPass, nodes: &NodeSet) -> Option<u32> {
    reference_slot(e, p, nodes).map(|k| k.key)
}

pub fn reference_slot(e: &[u32; ENTRY_WORDS], p: &CullPass, nodes: &NodeSet) -> Option<Keep> {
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
    // (the water is drawn two-sided and stays one range)
    let runs: Vec<[u32; 2]> = if p.layer == 0 {
        let faces = if p.face_cull { face_mask(min, max) } else { 63 };
        let sk = skirts_of(e);
        let cards = if p.card_range > 0.0 && dx.max(dz) <= p.card_range { CARD_MASK } else { 0 };
        let mask = faces | cards | if sk == [0; 4] { 0 } else { skirt_mask(sk, faces, p.skirt_sides(nodes, level, o[0] >> (5 + level), o[2] >> (5 + level))) };
        let (r, n) = face_runs(&[e[8], e[9], e[10], e[11], e[12], e[CARD_WORD]], count, sk, mask);
        r[..n].to_vec()
    } else {
        vec![[0, count]]
    };
    if runs.is_empty() {
        return None;
    }
    let role = if p.select.enabled {
        swap_role(p.draw_role(nodes, level, o[0] >> (5 + level), o[2] >> (5 + level)), e[3], if p.layer == 0 { p.select.birth_ms } else { 0 }, p.select.now_ms, p.layer == 1)?
    } else {
        0
    };
    let mut bin = ((d2.sqrt() / r * BINS as f32) as u32).min(BINS - 1);
    if p.layer == 1 {
        bin = BINS - 1 - bin;
    }
    Some(Keep { key: arena.min(MAX_LAYER_ARENAS as u32 - 1) * BINS + bin, runs, all_quads: count, role })
}

/// A reference survivor: (key, slot, first quad, runs, dither role).
pub type RefSection = (u32, u32, u32, Vec<[u32; 2]>, u32);

/// What the three passes leave: per arena the commands in the order of the buffer (the bins ascending; inside a bin the order is the GPU's, here the
/// slot's), the survivors and their quads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub keys: Vec<Option<u32>>,
    /// Commands per key (a section with several runs counts each).
    pub counts: Vec<u32>,
    /// Per arena: (key, slot, first quad, runs, role), sorted.
    pub per_arena: Vec<Vec<RefSection>>,
    pub tested: u32,
    pub visible: u32,
    /// Quads drawn (after the face culling) and quads of the sections that passed (before it).
    pub quads: u32,
    pub all_quads: u32,
}

pub fn reference(table: &[[u32; ENTRY_WORDS]], p: &CullPass, nodes: &NodeSet) -> Reference {
    let mut r = Reference { counts: vec![0; KEYS], per_arena: vec![Vec::new(); MAX_LAYER_ARENAS], ..Reference::default() };
    for (slot, e) in table.iter().enumerate().take(p.slots as usize) {
        let count = if p.layer == 0 { e[5] } else { e[7] };
        if count > 0 {
            r.tested += 1;
        }
        let keep = reference_slot(e, p, nodes);
        r.keys.push(keep.as_ref().map(|k| k.key));
        if let Some(k) = keep {
            r.counts[k.key as usize] += k.runs.len() as u32;
            r.visible += 1;
            r.quads += k.runs.iter().map(|x| x[1]).sum::<u32>();
            r.all_quads += k.all_quads;
            let first = if p.layer == 0 { e[4] } else { e[6] };
            r.per_arena[(k.key / BINS) as usize].push((k.key, slot as u32, first, k.runs, k.role));
        }
    }
    for a in &mut r.per_arena {
        a.sort();
    }
    r
}

/// The commands of an arena as the buffer holds them (`[vertexCount, instanceCount, firstVertex, firstInstance]`), in the reference order.
pub fn reference_commands(r: &Reference, arena: usize) -> Vec<[u32; 4]> {
    r.per_arena[arena].iter().flat_map(|(_, slot, first, runs, role)| runs.iter().map(move |run| [6, run[1], first_vertex(*slot, *role), first + run[0]])).collect()
}

/// The segments of a layer's arenas: the command buffer room of arena `i` is [`CMDS_PER_SECTION`] commands for each live section, one after another.
pub fn segments(live: &[u32]) -> [[u32; 2]; MAX_LAYER_ARENAS] {
    let mut segs = [[0u32; 2]; MAX_LAYER_ARENAS];
    let mut base = 0u32;
    for (i, &n) in live.iter().take(MAX_LAYER_ARENAS).enumerate() {
        segs[i] = [base, n * CMDS_PER_SECTION as u32];
        base += n * CMDS_PER_SECTION as u32;
    }
    segs
}

#[cfg(test)]
mod band_tests {
    use super::*;

    /// V2-6: `MC_LOD_BAND=<e>` sets the band's far end in parent error, anything else keeps the default.
    #[test]
    fn the_band_variable_sets_the_start_or_keeps_the_default() {
        assert_eq!(band_start_of(None), DITHER_START);
        assert_eq!(band_start_of(Some("1.4")), 1.0 / 1.4);
        assert_eq!(band_start_of(Some(" 2 ")), 0.5);
        for v in ["0", "1", "0.5", "9", "x", ""] {
            assert_eq!(band_start_of(Some(v)), DITHER_START, "{v}");
        }
        assert!(DITHER_START > 0.0 && DITHER_START < 1.0 && (DITHER_START * DITHER_E_MAX - 1.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pass looking along +z from the origin, a 90 degree frustum (planes of |x| <= z, |y| <= z, 0.05 <= z <= far), range 1000.
    fn pass(layer: u32) -> CullPass {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let planes = [[s, 0.0, s, 0.0], [-s, 0.0, s, 0.0], [0.0, s, s, 0.0], [0.0, -s, s, 0.0], [0.0, 0.0, 1.0, -0.05], [0.0, 0.0, -1.0, 4000.0]];
        CullPass { planes, cam_floor: [0, 0, 0], cam_frac: [0.0; 3], slots: 0, layer, arenas: 2, max_distance: 1000.0, select: Selection::default(), segs: [[0; 2]; MAX_LAYER_ARENAS], face_cull: true, hiz: HizPass::default(), card_range: 0.0, walk_off: [0.0; 2] }
    }

    fn entry(x: i64, y: i64, z: i64, level: u8, solid: Part, water: Part) -> [u32; ENTRY_WORDS] {
        pack_entry([x, y, z], level, solid, water, 0, [0, 0, solid.count, solid.count, solid.count, solid.count])
    }

    const P: fn(u32, u32, u32) -> Part = |arena, first, count| Part { arena, first, count };

    #[test]
    fn an_entry_packs_level_arenas_and_birth() {
        let e = pack_entry([-64, 5, 96], 3, P(2, 10, 7), P(1, 20, 4), 123, [1, 2, 3, 4, 5, 6]);
        assert_eq!(e[0] as i32, -64);
        assert_eq!(e[3] & 15, 3);
        assert_eq!((e[3] >> 4) & 15, 2);
        assert_eq!((e[3] >> 8) & 15, 1);
        assert_eq!(e[3] >> 12, 123);
        assert_eq!(&e[4..8], &[10, 7, 20, 4]);
        assert_eq!(&e[8..13], &[1, 2, 3, 4, 5], "the face offsets");
        assert_eq!(e[CARD_WORD], 6, "where the plant cards start");
        assert_eq!(e[SIDE_WORD], NO_SIDE, "no side data until the section has some");
        // the stamp is cut to its bits
        assert_eq!(pack_entry([0; 3], 0, P(0, 0, 0), P(0, 0, 0), u32::MAX, [0; 6])[3] >> 12, (1 << BORN_BITS) - 1);
    }

    #[test]
    fn the_clip_matrix_is_the_vertex_shaders_reverse_z_chain() {
        // GL projection (fov 70, aspect 4/3, near 0.05, far 4000) and a model-view that turns by 30 degrees about y
        let (n, f) = (0.05f32, 4000.0f32);
        let fl = 1.0 / (35f32.to_radians()).tan();
        let mut proj = [0f32; 16];
        proj[0] = fl / (4.0 / 3.0);
        proj[5] = fl;
        proj[10] = (f + n) / (n - f);
        proj[11] = -1.0;
        proj[14] = 2.0 * f * n / (n - f);
        let (sn, cs) = 30f32.to_radians().sin_cos();
        let mut mv = [0f32; 16];
        mv[0] = cs;
        mv[2] = -sn;
        mv[5] = 1.0;
        mv[8] = sn;
        mv[10] = cs;
        mv[15] = 1.0;
        let clip = reverse_z_clip(&proj, &mv);
        for p in [[0.0f32, 0.0, -10.0], [5.0, 2.0, -100.0], [-30.0, 7.0, -900.0]] {
            let apply = |m: &[f32; 16], v: [f32; 4]| -> [f32; 4] { std::array::from_fn(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum()) };
            // lod.wgsl `place`: eye = mv * rel, cl = proj * eye, z = (w - z) / 2
            let eye = apply(&mv, [p[0], p[1], p[2], 1.0]);
            let cl = apply(&proj, eye);
            let want = [cl[0], cl[1], (cl[3] - cl[2]) * 0.5, cl[3]];
            let got = apply(&clip, [p[0], p[1], p[2], 1.0]);
            for i in 0..4 {
                assert!((got[i] - want[i]).abs() <= 1e-3 * want[i].abs().max(1.0), "{p:?} component {i}: {} against {}", got[i], want[i]);
            }
            assert!(got[2] / got[3] > 0.0 && got[2] / got[3] < 1.0, "inside the reverse-Z range");
        }
    }

    #[test]
    fn the_uniform_block_is_the_size_the_shader_declares() {
        let mut p = pass(0);
        p.slots = 9;
        p.arenas = 3;
        p.segs[1] = [5, 7];
        p.hiz = HizPass { phase: 2, retest: true, cut: false, retest_boxes: true, share: 0.02, clip: std::array::from_fn(|i| i as f32) };
        let b = p.to_bytes();
        assert_eq!(b.len(), 560);
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        // LOD-G1: after the 29 vectors of the block above: hiz, the clip matrix, the box growth and share
        assert_eq!([w(116), w(117), w(118), w(119)], [2, 1, 0, 1]);
        assert_eq!(f32::from_bits(w(120 + 5)), 5.0);
        assert_eq!(f32::from_bits(w(136)), HIZ_EXPAND);
        assert_eq!(f32::from_bits(w(137)), 0.02);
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
        assert_eq!(solid.iter().map(|c| c[2] / SLOT_VERTICES).collect::<Vec<_>>(), vec![1, 2, 0], "near to far");
        let mut w = pass(1);
        w.slots = 3;
        let water = reference_commands(&reference(&table, &w, &NodeSet::default()), 0);
        assert_eq!(water.iter().map(|c| c[2] / SLOT_VERTICES).collect::<Vec<_>>(), vec![0, 2, 1], "far to near");
        assert_eq!(solid[0], [6, 2, first_vertex(1, 0), 0]);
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
        assert_eq!(d[0].1, [0, TOMB, 0], "a removed cell keeps the probe going");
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
            select: Selection { enabled: true, quality_px: quality, focal_px: 771.0, top_level: 5, cover, max_distance: max, dither: false, ..Selection::default() },
            segs: [[0; 2]; MAX_LAYER_ARENAS],
            face_cull: true,
            hiz: HizPass::default(),
            card_range: 0.0,
            walk_off: [0.0; 2],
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
            assert!(l == 0 || p.accepted(l, nx, nz), "{l} {nx} {nz}");
        }
        // camera at the middle of the world far away: only the top level is kept
        let far_cam = walk_pass([1_000_000.0, 1_000_000.0], 2.0, 4000.0, None);
        let k = kept(&far_cam, &set, &nodes);
        assert_eq!(k, vec![(5, 0, 0)], "far away the top node alone");
    }

    #[test]
    fn an_unready_child_keeps_the_parent_and_there_is_never_a_hole_or_an_overlap() {
        let nodes = all_nodes(0, 0, 5);
        // (user 2026-11-25, "never a gap": the stand-in at any level is the rule; `hide` is the 2026-11-19 rule, kept for the A/B)
        for hide in [false, true] {
        let mut p = walk_pass([300.5, 400.5], 2.0, 4000.0, None);
        p.select.hide_coarse = hide;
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
            // with every ancestor ready down to level 3 there is always something at level 3 or finer, except where that stand-in would be two or more
            // levels too coarse for its distance (load-in: such a node draws nothing, a hole reads better than a giant voxel)
            for z in (0..1024).step_by(29) {
                for x in (0..1024).step_by(31) {
                    let covered = k.iter().any(|&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz);
                    assert!(covered || p.too_coarse(3, x >> 8, z >> 8) || p.too_coarse(2, x >> 7, z >> 7) || p.too_coarse(1, x >> 6, z >> 6), "hole at ({x}, {z}) with 1 in {modulus} unready (hide {hide})");
                    assert!(covered || hide, "hole at ({x}, {z}) with 1 in {modulus} unready: a stand-in draws at any level");
                }
            }
            // and what is kept is never too coarse
            assert!(k.iter().all(|&(l, nx, nz)| !p.too_coarse(l, nx, nz)));
        }
        // nothing ready: nothing drawn
        assert!(kept(&p, &NodeSet::default(), &nodes).is_empty());
        }
    }

    #[test]
    fn a_stand_in_draws_only_where_it_is_the_right_size_for_its_ground() {
        // user rule 2026-11-19: nearby LODs are invisible until they are resolved to more detail than the big blocks. Quality 8 px: a voxel of level L is fine from
        // 96 * 2^L blocks, the camera in the corner of the top node
        let mut p = walk_pass([5.5, 5.5], 8.0, 4000.0, None);
        p.select.hide_coarse = true;
        // only levels 5..2 ready (the join: the coarse pyramid is in, the fine nodes are not)
        let nodes = all_nodes(0, 0, 3);
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        let k = kept(&p, &set, &nodes);
        assert!(!p.accepted(1, 0, 0) && p.too_coarse(2, 0, 0) && p.too_coarse(3, 0, 1));
        assert!(!k.iter().any(|&(l, nx, nz)| (10 >> (5 + l)) == nx && (10 >> (5 + l)) == nz), "no giant voxel over the camera: {k:?}");
        // far away the same nodes are accepted and drawn
        assert!(k.iter().any(|&(l, nx, nz)| (1000 >> (5 + l)) == nx && (1000 >> (5 + l)) == nz), "the far ground is still drawn: {k:?}");
        // nothing kept is hidden by the rule, an accepted node never is, and level 0 never is
        assert!(k.iter().all(|&(l, nx, nz)| !p.too_coarse(l, nx, nz)));
        for &(l, nx, nz) in &nodes {
            assert!(!p.accepted(l, nx, nz) || !p.too_coarse(l, nx, nz));
        }
        assert!(!p.too_coarse(0, 0, 0));
        // levels 0..2 never stand in: the level-1 nodes ready over the camera (level 0 missing) draw nothing
        let mut near = NodeSet::default();
        for &(l, x, z) in &all_nodes(0, 0, 4) {
            if l >= 1 {
                near.insert(l, x, z);
            }
        }
        let k1 = kept(&p, &near, &all_nodes(0, 0, 4));
        assert!(!k1.iter().any(|&(l, nx, nz)| l <= 2 && (10 >> (5 + l)) == nx && (10 >> (5 + l)) == nz), "no level 1 or 2 stand-in in the near range: {k1:?}");
        // a level-3 node one level coarser than its distance allows (the level below is accepted: 385 <= d < 771) stands in; one nearer than that does not
        let mut coarse = NodeSet::default();
        for &(l, x, z) in &all_nodes(0, 0, 2) {
            coarse.insert(l, x, z);
        }
        assert!(!p.accepted(3, 2, 2) && !p.too_coarse(3, 2, 2) && p.too_coarse(3, 0, 1));
        let k3 = kept(&p, &coarse, &all_nodes(0, 0, 2));
        assert!(k3.contains(&(3, 2, 2)), "one level too coarse stands in: {k3:?}");
        assert!(!k3.contains(&(3, 0, 1)), "{k3:?}");
        // the seam: level 2 touching the cover is hidden whatever the distance, level 1 touching the cover is not accepted either
        let mut q = walk_pass([5000.5, 5000.5], 8.0, 20000.0, Some([0, 0, 512, 512]));
        q.select.hide_coarse = true;
        assert!(q.too_coarse(2, 4, 0) && q.too_coarse(1, 8, 0) && !q.too_coarse(1, 9, 0));
    }

    #[test]
    fn a_node_with_unready_children_stands_in_at_any_level_over_the_camera() {
        // user 2026-11-25, "never a gap" (replaces the 2026-11-19 rule "nearby LODs invisible until detailed"): the same case as above, the pyramid down to level 2
        // ready and the fine nodes not, quality 8: before, nothing was drawn over the camera (levels 0..2 never stand in, level 3 only one level coarse)
        let p = walk_pass([5.5, 5.5], 8.0, 4000.0, None);
        assert!(!p.accepted(1, 0, 0), "level 1 is the node the distance asks for");
        let nodes = all_nodes(0, 0, 3);
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        let k = kept(&p, &set, &nodes);
        assert!(!p.too_coarse(2, 0, 0) && !p.too_coarse(3, 0, 1), "nothing is hidden by the old rule");
        let over = |x: i32, z: i32| k.iter().filter(|&&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz).count();
        assert!(k.iter().any(|&(l, nx, nz)| l == 2 && nx == 0 && nz == 0), "the finest ready ancestor draws over the camera: {k:?}");
        // every ground point of the tile is drawn once
        for z in (0..1024).step_by(23) {
            for x in (0..1024).step_by(29) {
                assert_eq!(over(x, z), 1, "({x}, {z})");
            }
        }
        // the level-1 nodes ready over the camera (level 0 missing) draw: level 1 is what the distance asks for
        let mut near = NodeSet::default();
        for &(l, x, z) in &all_nodes(0, 0, 4) {
            if l >= 1 {
                near.insert(l, x, z);
            }
        }
        let k1 = kept(&p, &near, &all_nodes(0, 0, 4));
        assert!(k1.iter().any(|&(l, nx, nz)| l == 1 && nx == 0 && nz == 0), "a level 1 stand-in over the camera: {k1:?}");
        // a stand-in that has fine children ready only in part does not split: one of four children is not enough
        let mut part = NodeSet::default();
        for &(l, x, z) in &all_nodes(0, 0, 2) {
            part.insert(l, x, z);
        }
        part.insert(2, 4, 4);
        assert!(!p.refines(&part, 3, 2, 2));
        // the uniform: the rule is off (a negative lane, `lod_cull.wgsl` reads it); on, it is the quality ratio
        assert!(word(&p, 43) < 0.0);
        let mut on = p.clone();
        on.select.hide_coarse = true;
        assert!((word(&on, 43) - 8.0 / 771.0).abs() < 1e-9);
    }

    #[test]
    fn with_the_coarse_base_ready_every_ground_point_is_drawn_once_whatever_else_is_missing() {
        // user 2026-11-25, "never a gap": a simulated partial cache: levels 4 and 5 (the load order's base) are all ready, below them a pseudo-random 40 % of the
        // nodes of every level. Whatever the camera, every sampled ground point has exactly one drawn node, at some level; with the old hide rule there were holes
        let nodes = all_nodes(0, 0, 5);
        let mut holes_with_the_old_rule = 0;
        for seed in 0..6u32 {
            for cam in [[5.5f32, 5.5], [300.5, 400.5], [900.5, 100.5]] {
                let mut set = NodeSet::default();
                for &(l, x, z) in &nodes {
                    let h = (x as u32).wrapping_mul(73_856_093) ^ (z as u32).wrapping_mul(19_349_663) ^ l.wrapping_mul(83_492_791) ^ seed.wrapping_mul(2_654_435_761);
                    if l >= 4 || (h >> 7) % 5 < 2 {
                        set.insert(l, x, z);
                    }
                }
                for hide in [false, true] {
                    let mut p = walk_pass(cam, 2.0, 4000.0, None);
                    p.select.hide_coarse = hide;
                    let k = kept(&p, &set, &nodes);
                    for z in (0..1024).step_by(19) {
                        for x in (0..1024).step_by(23) {
                            let over = k.iter().filter(|&&(l, nx, nz)| (x >> (5 + l)) == nx && (z >> (5 + l)) == nz).count();
                            assert!(over <= 1, "overlap at ({x}, {z})");
                            if hide {
                                holes_with_the_old_rule += usize::from(over == 0);
                            } else {
                                assert_eq!(over, 1, "gap at ({x}, {z}), seed {seed}, camera {cam:?}");
                            }
                        }
                    }
                }
            }
        }
        assert!(holes_with_the_old_rule > 0, "the old rule did leave holes in this cache (the test is meaningful)");
    }

    fn word(p: &CullPass, i: usize) -> f32 {
        f32::from_bits(u32::from_le_bytes(p.to_bytes()[4 * i..4 * (i + 1)].try_into().unwrap()))
    }

    #[test]
    fn a_zoomed_frame_keeps_the_leaves_of_the_plan_it_applies() {
        // LOD cache fix H1 (LOD-FIX-C: whatever the plan's zoom factor): zoom 4 on the frame. A level-2 leaf of the base plan (accepted from 1542 blocks) is not
        // accepted by the frame's focal, but it is the plan's leaf: it must stay drawn, not hide for the whole zoom.
        let mut p = walk_pass([5.5, 5.5], 2.0, 8000.0, None);
        p.select.hide_coarse = true;
        let nodes = all_nodes(1, 0, 3);
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        assert!(p.accepted(2, 13, 0) && !p.too_coarse(2, 13, 0), "not zoomed: accepted");
        for plan_factor in [1.0, 4.0] {
            p.select = Selection { plan_factor, ..Selection { focal_px: 771.0, too_coarse_focal_px: 0.0, ..p.select } }.zoomed(4.0);
            assert!(!p.accepted(2, 13, 0), "the frame's focal does not accept it");
            assert!(!p.too_coarse(2, 13, 0), "the hide rule judges with the base plan, even for a plan zoomed to {plan_factor}");
            assert!(kept(&p, &set, &nodes).iter().any(|&(l, x, z)| (l, x, z) == (2, 13, 0)), "the plan's leaf stays drawn under the zoom (plan factor {plan_factor})");
        }
        // the lanes the shader reads: sel.x the frame's ratio, sel.w the base plan's
        assert!((word(&p, 40) - 2.0 / (771.0 * 4.0)).abs() < 1e-9 && (word(&p, 43) - 2.0 / 771.0).abs() < 1e-9, "sel.w = quality / the base plan's focal");
        // not zoomed: both lanes agree
        p.select = Selection { focal_px: 771.0, too_coarse_focal_px: 0.0, ..p.select };
        assert!((word(&p, 40) - word(&p, 43)).abs() < 1e-9);
    }

    #[test]
    fn a_zoomed_plan_whose_cone_leaves_are_absent_keeps_its_base_leaves_drawn() {
        // LOD-FIX-C / P19-8: the base plan's nodes are resident (levels 5..2 of one top node), the zoomed plan's finer cone nodes are not (absent: the server or the
        // seed sampler has not delivered them). Every ground point the unzoomed frame draws once, the zoomed frame draws once too: the far land does not vanish.
        let nodes = all_nodes(1, 0, 3);
        let mut set = NodeSet::default();
        for &(l, x, z) in &nodes {
            set.insert(l, x, z);
        }
        let base = walk_pass([5.5, 5.5], 2.0, 8000.0, None);
        let mut zoomed = walk_pass([5.5, 5.5], 2.0, 8000.0, None);
        zoomed.select = Selection { plan_factor: 4.0, ..zoomed.select }.zoomed(4.0);
        let (kb, kz) = (kept(&base, &set, &nodes), kept(&zoomed, &set, &nodes));
        let over = |k: &[(u32, i32, i32)], x: i32, z: i32| k.iter().filter(|&&(l, nx, nz)| ((x >> (5 + l)) == nx) && ((z >> (5 + l)) == nz)).count();
        let mut far_drawn = 0;
        for z in (0..1024).step_by(37) {
            for x in (1024..2048).step_by(41) {
                let b = over(&kb, x, z);
                assert!(b <= 1 && over(&kz, x, z) <= 1, "no overlap at ({x}, {z})");
                if b == 1 {
                    assert_eq!(over(&kz, x, z), 1, "the zoom hid what the base plan draws at ({x}, {z})");
                    if x >= 1700 {
                        far_drawn += 1;
                    }
                }
            }
        }
        assert!(far_drawn > 50, "the far part of the tile is drawn at all ({far_drawn} samples)");
    }

    #[test]
    fn the_leash_drags_the_walk_camera_only_when_the_camera_leaves_it() {
        assert_eq!(leash_step(None, [10.0, 20.0]), [10.0, 20.0], "the first frame: the camera");
        // inside the leash: unchanged (any direction), and the same answer again
        let p = [100.0, 100.0];
        for cam in [[101.0, 100.0], [100.0, 98.0], [102.0, 102.0], [100.0, 100.0]] {
            assert_eq!(leash_step(Some(p), cam), p);
        }
        // beyond it: dragged to exactly the leash length from the camera, on the line to the old walk camera
        let w = leash_step(Some(p), [110.0, 100.0]);
        assert!((w[0] - (110.0 - WALK_LEASH)).abs() < 1e-9 && (w[1] - 100.0).abs() < 1e-9, "{w:?}");
        assert_eq!(leash_step(Some(w), [110.0, 100.0]), w, "idempotent for one camera (both layers of a frame)");
        let w = leash_step(Some(p), [100.0, 90.0]);
        assert!((w[0] - 100.0).abs() < 1e-9 && (w[1] - (90.0 + WALK_LEASH)).abs() < 1e-9, "{w:?}");
        // a steady walk: the walk camera trails by the leash, never farther
        let mut w = Some([0.0, 0.0]);
        for i in 1..200 {
            let cam = [i as f64 * 0.2, 0.0];
            let n = leash_step(w, cam);
            assert!(((n[0] - cam[0]).powi(2) + (n[1] - cam[1]).powi(2)).sqrt() <= WALK_LEASH + 1e-9);
            w = Some(n);
        }
        // a jump (teleport, dimension change): the camera at once; a bad number too
        assert_eq!(leash_step(Some(p), [5000.0, -300.0]), [5000.0, -300.0]);
        assert_eq!(leash_step(Some(p), [100.0 + WALK_SNAP, 100.0]), [100.0 + WALK_SNAP, 100.0]);
        assert_eq!(leash_step(Some([f64::NAN, 0.0]), [1.0, 2.0]), [1.0, 2.0]);
    }

    #[test]
    fn a_camera_wobbling_across_a_switch_distance_does_not_flip_the_level_with_the_leash() {
        // LOD-FIX-C (P19-7 (1)): the level-1 node at x 832 is accepted from 771 blocks (quality 2, focal 771): the camera at x 61 is exactly there. A camera that
        // wobbles between 60 and 62 blocks flips the level every frame without the leash, and never with it.
        let flips = |leash: bool, first: f64| {
            let (mut prev, mut last, mut n) = (None, None, 0);
            for i in 0..40 {
                let cam_x = if (i % 2 == 0) == (first == 60.0) { 60.0 } else { 62.0 };
                let w = if leash { leash_step(prev, [cam_x, 5.5]) } else { [cam_x, 5.5] };
                prev = Some(w);
                let mut p = walk_pass([cam_x as f32, 5.5], 2.0, 8000.0, None);
                p.walk_off = [(w[0] - cam_x) as f32, (w[1] - 5.5) as f32];
                let a = p.accepted(1, 13, 0);
                if last.is_some_and(|l| l != a) {
                    n += 1;
                }
                last = Some(a);
            }
            n
        };
        assert_eq!(flips(false, 60.0), 39, "without the leash: a flip every frame");
        assert_eq!(flips(true, 60.0), 0, "with it, starting accepted: never");
        assert_eq!(flips(true, 62.0), 0, "with it, starting not accepted: never");
        // and a real walk across the distance still switches, once, a few blocks late (the walk camera trails by the leash): the camera crosses x 61 (771 blocks)
        // at x 61.5 and the level changes at 64.5
        let (mut prev, mut last, mut flips) = (None, None, Vec::new());
        for i in 0..60 {
            let cam_x = 40.5 + i as f64;
            let w = leash_step(prev, [cam_x, 5.5]);
            prev = Some(w);
            let mut p = walk_pass([cam_x as f32, 5.5], 2.0, 8000.0, None);
            p.walk_off = [(w[0] - cam_x) as f32, 0.0];
            let a = p.accepted(1, 13, 0);
            if last.is_some_and(|l| l != a) {
                flips.push(cam_x);
            }
            last = Some(a);
        }
        assert_eq!(flips, vec![64.5], "one switch, {} blocks after the real distance", WALK_LEASH);
    }

    #[test]
    fn the_walk_offset_travels_in_the_pad_words_and_nothing_else_moves() {
        let mut p = walk_pass([5.5, 5.5], 2.0, 8000.0, None);
        let plain = p.to_bytes();
        assert_eq!((word(&p, 27), word(&p, 31)), (0.0, 0.0));
        p.walk_off = [1.5, -2.0];
        assert_eq!((word(&p, 27), word(&p, 31)), (1.5, -2.0));
        let moved = p.to_bytes();
        let diff: Vec<usize> = (0..moved.len() / 4).filter(|&i| moved[4 * i..4 * i + 4] != plain[4 * i..4 * i + 4]).collect();
        assert_eq!(diff, vec![27, 31], "only the two pad words differ");
    }

    #[test]
    fn a_node_just_inside_its_switch_distance_stays_drawn_until_the_replan() {
        // LOD cache fix M1: the level-1 switch at quality 2 / focal 771 is 771 blocks. A leaf at 762 blocks (the player walked 9 blocks since the plan) is still
        // the plan's leaf; one 130 blocks inside the switch is not (the replan would have refined it long ago)
        let mut p = walk_pass([5.5, 5.5], 2.0, 4000.0, None);
        p.select.hide_coarse = true;
        assert!(!p.accepted(1, 12, 0), "768 - 5.5: inside the switch");
        assert!(!p.too_coarse(1, 12, 0), "within the slack");
        assert!(p.too_coarse(1, 10, 0), "634 blocks: refined by any recent plan");
        // the level-2 switch (1542) the same way
        assert!(!p.too_coarse(2, 12, 0) && p.too_coarse(2, 9, 0));
    }

    #[test]
    fn a_ready_near_leaf_draws_at_once_without_its_siblings_or_the_rest_of_the_tile() {
        // load-in: the chain of one level-0 node is ready (the node and its ancestors), none of its siblings: it draws. Before, every ancestor waited for all four
        // children, so the first near ground appeared only when the whole 1024-block tile was in, and the cut-away of the real chunks showed through the hole
        let mut p = walk_pass([5.5, 5.5], 2.0, 4000.0, None);
        p.select.hide_coarse = true;
        let all = all_nodes(0, 0, 5);
        let mut set = NodeSet::default();
        for lv in 0..=5u32 {
            set.insert(lv, 0, 0);
        }
        let k = kept(&p, &set, &all);
        assert_eq!(k, vec![(0, 0, 0)], "only the ready leaf draws, nothing stands in over its neighbours");
        // a stand-in that is allowed (level 3, one level coarse) still waits for its children
        let mut q = walk_pass([5.5, 5.5], 8.0, 4000.0, None);
        q.select.hide_coarse = true;
        let mut coarse = NodeSet::default();
        for &(l, x, z) in &all_nodes(0, 0, 2) {
            coarse.insert(l, x, z);
        }
        coarse.insert(2, 4, 4);
        assert!(!q.too_coarse(3, 2, 2) && !q.refines(&coarse, 3, 2, 2), "the allowed stand-in decides by its children: one of four is not enough");
    }

    #[test]
    fn the_seam_rule_keeps_level_zero_beside_the_cover_and_the_staircase_up_to_the_distance_rule() {
        // a camera far away, so the distance rule accepts every level: only the cover rule is left
        let p = walk_pass([5000.5, 5000.5], 8.0, 20000.0, Some([0, 0, 512, 512]));
        assert!(p.accepted(0, 8, 0));
        assert!(!p.accepted(1, 8, 0), "L1 touching the cover");
        assert!(p.accepted(1, 9, 0), "L1 64 blocks from the cover (limit 32)");
        assert!(!p.accepted(2, 4, 0), "L2 touching the cover");
        assert!(p.accepted(2, 5, 0), "L2 128 blocks away (limit 64)");
        assert!(!p.accepted(3, 2, 0) && p.accepted(3, 3, 0), "L3: touching no, 256 away (limit 128) yes");
        // without a cover the rule is off
        let mut q = p.clone();
        q.select.cover = None;
        assert!(q.accepted(1, 8, 0) && q.accepted(3, 2, 0));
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
        let p = walk_pass([1500.5, 700.5], 30.0, 4000.0, cover);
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
        // (room for CMDS_PER_SECTION commands a section)
        let c = CMDS_PER_SECTION as u32;
        assert_eq!(s[0], [0, 3 * c]);
        assert_eq!(s[1], [3 * c, 0]);
        assert_eq!(s[2], [3 * c, 5 * c]);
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

    /// A packed quad of face `f` (the other fields are the caller's `tag`).
    fn quad(f: u32, tag: u32) -> [u32; 2] {
        [tag & 0x1FF_FFFF | f << 25, tag]
    }

    #[test]
    fn the_quads_are_split_into_face_ranges_and_sorted_when_they_are_not() {
        // already sorted: borrowed as they are, offsets of the faces 1..5 (face 0: 2 quads, face 1: none, face 2: 1, face 3: 3, face 4: none, face 5: 1)
        let q: Vec<[u32; 2]> = [0, 0, 2, 3, 3, 3, 5].iter().enumerate().map(|(i, &f)| quad(f, i as u32)).collect();
        let (out, starts, sk) = face_layout(&q);
        assert_eq!(sk, [0; 4]);
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)));
        assert_eq!(starts, [2, 2, 3, 6, 6, 7], "the cards start after the last quad when there are none");
        // shuffled: stable by face
        let mut mixed = q.clone();
        mixed.reverse();
        let (out, s2, _) = face_layout(&mixed);
        assert_eq!(s2, starts);
        assert!(out.windows(2).all(|w| quad_face(w[0]) <= quad_face(w[1])));
        let tags_of = |f: usize| out.iter().filter(|&&x| quad_face(x) == f).map(|x| x[1]).collect::<Vec<_>>();
        assert_eq!(tags_of(3), vec![5, 4, 3], "the stable sort keeps the order inside a face");
        // nothing, and a single face
        assert_eq!(face_layout(&[]).1, [0; 6]);
        assert_eq!(face_layout(&[quad(5, 0), quad(5, 1)]).1, [0, 0, 0, 0, 0, 2]);
        assert_eq!(face_layout(&[quad(0, 0), quad(0, 1)]).1, [2, 2, 2, 2, 2, 2]);
        // LK-6: the cards (faces 6, 7) come last and start where the +X quads end; mixed order sorts them after the faces
        let with_cards: Vec<[u32; 2]> = [7, 0, 6, 2, 6, 7].iter().enumerate().map(|(i, &f)| quad(f, i as u32)).collect();
        let (out, st, _) = face_layout(&with_cards);
        assert_eq!(st, [1, 1, 2, 2, 2, 2]);
        assert_eq!(out.iter().map(|&x| quad_face(x)).collect::<Vec<_>>(), vec![0, 2, 6, 6, 7, 7]);
    }

    /// A skirt quad of side face `f` (2..=5).
    fn skirt(f: u32, tag: u32) -> [u32; 2] {
        let mut q = quad(f, tag);
        q[1] |= (mc_lod::mesh::SKIRT_BIOME as u32) << 24;
        q
    }

    #[test]
    fn the_skirts_are_the_tail_of_the_solid_part_counted_per_side_and_capped() {
        // faces: 0, 2, 5; skirts: -Z (face 2) twice, +X (face 5) once, after the faces: the mesher's order, borrowed as it is
        let q = [quad(0, 0), quad(2, 1), quad(5, 2), skirt(2, 3), skirt(2, 4), skirt(5, 5)];
        let (out, starts, sk) = face_layout(&q);
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)));
        assert_eq!(sk, [2, 0, 0, 1]);
        assert_eq!(starts, [1, 1, 2, 2, 2, 3], "the offsets of the faces count the faces only (the cards start where they end)");
        // shuffled: the faces first (sorted), then the skirts by side, stable
        let mut mixed = q.to_vec();
        mixed.reverse();
        let (out, s2, sk2) = face_layout(&mixed);
        assert_eq!((s2, sk2), (starts, sk));
        assert!(out[..3].iter().all(|&x| !quad_is_skirt(x)) && out[3..].iter().all(|&x| quad_is_skirt(x)));
        assert_eq!(out[3..].iter().map(|x| x[1] & 0xFF_FFFF).collect::<Vec<_>>(), vec![4, 3, 5]);
        // LOD-SEAL: more than 255 on a side are kept (a full-depth side has up to 1024)
        let many: Vec<[u32; 2]> = (0..1024).map(|i| skirt(3, i)).collect();
        let (out, _, sk3) = face_layout(&many);
        assert_eq!((sk3, out.len()), ([0, 1024, 0, 0], 1024));
        // the entry holds the counts in 16 bits a side, two sides a word
        let e = with_skirts(pack_entry([0; 3], 0, Part::default(), Part::default(), 0, [0; 6]), [2, 1024, 7, 255]);
        assert_eq!(skirts_of(&e), [2, 1024, 7, 255]);
        assert_eq!((e[SKIRT_WORD], e[SKIRT_WORD2]), (2 | 1024 << 16, 7 | 255 << 16));
        assert_eq!(skirts_of(&with_skirts(e, [70000, 0, 0, 0])), [65535, 0, 0, 0]);
    }

    #[test]
    fn a_skirt_side_is_one_more_run_and_joins_the_part_before_it() {
        // faces: -Y 4, +Y 0, -Z 2, +Z 3, -X 0, +X 5 (14 quads), then the skirts -Z 2, +Z 0, -X 1, +X 3 (6): 20 quads
        let starts = [4, 4, 6, 9, 9, 14];
        let sk = [2, 0, 1, 3];
        let r = |mask: u32| {
            let (v, n) = face_runs(&starts, 20, sk, mask);
            v[..n].to_vec()
        };
        assert_eq!(r(63), vec![[0, 14]], "no skirt side asked: the faces only");
        assert_eq!(r(1 << 7), vec![[14, 2]], "the -Z skirts alone");
        assert_eq!(r(32 | 1 << 7), vec![[9, 7]], "the +X face runs into the first skirts");
        assert_eq!(r(1 << 7 | 1 << 9 | 1 << 10), vec![[14, 6]], "-Z, then -X (the empty +Z is skipped), then +X: one run");
        // the most separated sets: never more than the room
        for mask in 0..2048u32 {
            let (v, n) = face_runs(&[1, 2, 3, 4, 5, 6], 10, [1, 1, 1, 1], mask);
            assert!(n <= CMDS_PER_SECTION, "mask {mask:011b}: {n} runs");
            let drawn: u32 = v[..n].iter().map(|x| x[1]).sum();
            assert_eq!(drawn, (mask & !CARD_MASK).count_ones(), "one quad per part (the cards are empty), mask {mask:011b}");
        }
    }

    #[test]
    fn the_plant_cards_sit_between_the_faces_and_the_skirts() {
        // faces: -Y 1, +Y 0, -Z 1, +Z 1, -X 0, +X 1 (4 quads), then 2 plant cards, then the skirts -Z 1 and +X 1: 8 quads
        let starts = [1, 1, 2, 3, 3, 4];
        let sk = [1, 0, 0, 1];
        let r = |mask: u32| {
            let (v, n) = face_runs(&starts, 8, sk, mask);
            v[..n].to_vec()
        };
        assert_eq!(r(CARD_MASK), vec![[4, 2]], "the cards alone");
        assert_eq!(r(1 << 7), vec![[6, 1]], "the -Z skirt alone");
        assert_eq!(r(32), vec![[3, 1]], "the +X face alone");
        assert_eq!(r(32 | CARD_MASK | 1 << 7 | 1 << 10), vec![[3, 5]], "the +X face, the cards and both skirts run on");
        assert_eq!(r(63 | CARD_MASK | 0b111_1000_0000), vec![[0, 8]], "everything is one range");
        // the most separated sets still fit the room
        for mask in 0..2048u32 {
            let (v, n) = face_runs(&[1, 2, 3, 4, 5, 6], 12, [1, 1, 1, 1], mask);
            assert!(n <= CMDS_PER_SECTION, "mask {mask:011b}: {n} runs");
            assert_eq!(v[..n].iter().map(|x| x[1]).sum::<u32>(), (mask & !CARD_MASK).count_ones() + if mask & CARD_MASK != 0 { 2 } else { 0 });
        }
    }

    #[test]
    fn a_skirt_side_is_drawn_when_its_face_can_be_seen_and_its_neighbour_is_not_drawn_at_this_level() {
        // the -Z and +X sides have skirts; the camera sees the -Z face only; the neighbours of both are open
        assert_eq!(skirt_mask([3, 0, 0, 2], 0b000100, 0b1111), 1 << 7);
        assert_eq!(skirt_mask([3, 0, 0, 2], 0b100100, 0b1111), 1 << 7 | 1 << 10);
        assert_eq!(skirt_mask([3, 0, 0, 2], 0b100100, 0b0001), 1 << 7, "the +X neighbour is drawn at this level: no skirt");
        assert_eq!(skirt_mask([0; 4], 63, 15), 0);
    }

    #[test]
    fn the_neighbour_rule_opens_a_side_for_a_missing_coarser_or_finer_neighbour_only() {
        // a camera at the origin, quality 2 px at focal 771: accepted(l, d) = 2^l <= d / 385.5 (level 1 from 771 blocks, level 2 from 1542)
        let mut p = pass(0);
        p.select = Selection { enabled: true, quality_px: 2.0, focal_px: 771.0, top_level: 3, cover: None, max_distance: 100_000.0, dither: false, ..Selection::default() };
        let mut nodes = NodeSet::default();
        for x in 12..=16 {
            for z in -1..=1 {
                nodes.insert(1, x, z);
            }
        }
        // the node (14, 0) at 896 blocks: its four neighbours are ready, accepted at level 1 (>= 771), and their parents are not (< 1542): all drawn at level 1
        assert_eq!(p.skirt_sides(&nodes, 1, 14, 0), 0, "same-level neighbours on every side: no skirt");
        // the neighbour (12, 0) lies at 768 blocks: a level 1 voxel is too big there, it refines (finer children are drawn): the -X side opens
        assert_eq!(p.skirt_sides(&nodes, 1, 13, 0), 0b0100);
        // a neighbour that is not ready opens its side
        nodes.remove(1, 15, 0);
        assert_eq!(p.skirt_sides(&nodes, 1, 14, 0), 0b1000);
        // far away the parent of a neighbour is fine enough (2560 blocks: level 2 accepted): the coarser level is drawn there, every side opens
        for x in 39..=41 {
            for z in -1..=1 {
                nodes.insert(1, x, z);
            }
        }
        assert_eq!(p.skirt_sides(&nodes, 1, 40, 0), 0b1111);
        // the selection off (the CPU picks the levels): every side
        assert_eq!(pass(0).skirt_sides(&nodes, 1, 14, 0), 0b1111);
    }

    #[test]
    fn a_face_shows_only_when_the_camera_is_on_its_side_of_the_section() {
        // the section is the box 10..42 on every axis, the camera relative: min = box - cam
        let bx = |cam: [f32; 3]| face_mask([10.0 - cam[0], 10.0 - cam[1], 10.0 - cam[2]], [42.0 - cam[0], 42.0 - cam[1], 42.0 - cam[2]]);
        const DOWN: u32 = 1;
        const UP: u32 = 2;
        const NORTH: u32 = 4;
        const SOUTH: u32 = 8;
        const WEST: u32 = 16;
        const EAST: u32 = 32;
        // outside on every axis: three faces
        assert_eq!(bx([0.0, 0.0, 0.0]), DOWN | NORTH | WEST, "before the box on all axes: the -Y, -Z and -X faces");
        assert_eq!(bx([100.0, 100.0, 100.0]), UP | SOUTH | EAST, "beyond the box: +Y, +Z, +X");
        // each axis alone
        assert_eq!(bx([0.0, 20.0, 20.0]) & (WEST | EAST), WEST);
        assert_eq!(bx([100.0, 20.0, 20.0]) & (WEST | EAST), EAST);
        assert_eq!(bx([20.0, 0.0, 20.0]) & (DOWN | UP), DOWN);
        assert_eq!(bx([20.0, 100.0, 20.0]) & (DOWN | UP), UP);
        assert_eq!(bx([20.0, 20.0, 0.0]) & (NORTH | SOUTH), NORTH);
        assert_eq!(bx([20.0, 20.0, 100.0]) & (NORTH | SOUTH), SOUTH);
        // inside the slab of an axis: both faces of it
        assert_eq!(bx([20.0, 0.0, 0.0]) & (WEST | EAST), WEST | EAST);
        assert_eq!(bx([0.0, 20.0, 0.0]) & (DOWN | UP), DOWN | UP);
        assert_eq!(bx([0.0, 0.0, 20.0]) & (NORTH | SOUTH), NORTH | SOUTH);
        // inside the box: all six
        assert_eq!(bx([20.0, 20.0, 20.0]), 63);
        // on a plane: the + faces need the camera strictly beyond the min plane, the - faces strictly before the max plane
        assert_eq!(bx([10.0, 100.0, 100.0]) & (WEST | EAST), WEST);
        assert_eq!(bx([42.0, 100.0, 100.0]) & (WEST | EAST), EAST);
    }

    #[test]
    fn contiguous_visible_faces_are_one_range_empty_faces_are_skipped_and_there_are_at_most_three() {
        // faces: -Y 4 quads, +Y 0, -Z 2, +Z 3, -X 0, +X 5 (offsets of the faces 1..5: 4, 4, 6, 9, 9; no cards: they start at 14)
        let starts = [4, 4, 6, 9, 9, 14];
        let count = 14;
        let r = |mask: u32| {
            let (v, n) = face_runs(&starts, count, [0; 4], mask);
            v[..n].to_vec()
        };
        assert_eq!(r(0), Vec::<[u32; 2]>::new());
        assert_eq!(r(63), vec![[0, 14]], "everything is one range");
        assert_eq!(r(1), vec![[0, 4]]);
        assert_eq!(r(2), Vec::<[u32; 2]>::new(), "+Y is empty");
        assert_eq!(r(1 | 4), vec![[0, 6]], "-Y and -Z touch because +Y between them is empty");
        assert_eq!(r(1 | 8), vec![[0, 4], [6, 3]]);
        assert_eq!(r(1 | 8 | 32), vec![[0, 4], [6, 8]], "-X is empty, so +Z and +X touch");
        assert_eq!(r(8 | 16 | 32), vec![[6, 8]]);
        assert_eq!(r(1 | 4 | 32), vec![[0, 6], [9, 5]], "-Y/-Z touch, +X apart");
        // the most separated sets
        let dense = [1, 2, 3, 4, 5, 6];
        for mask in 0..64u32 {
            let (v, n) = face_runs(&dense, 6, [0; 4], mask);
            assert!(n <= CMDS_PER_SECTION, "mask {mask:06b}: {n} runs");
            let drawn: u32 = v[..n].iter().map(|x| x[1]).sum();
            assert_eq!(drawn, mask.count_ones(), "one quad per face, mask {mask:06b}");
            // the cards' bit with no card quads changes nothing
            assert_eq!(face_runs(&dense, 6, [0; 4], mask | CARD_MASK), face_runs(&dense, 6, [0; 4], mask));
        }
        // LK-6: two card quads after the six faces: a fourth run, or part of the +X run when that face is drawn too
        let with_cards = [1, 2, 3, 4, 5, 6];
        for mask in 0..64u32 {
            let (v, n) = face_runs(&with_cards, 8, [0; 4], mask | CARD_MASK);
            assert!(n <= CMDS_PER_SECTION, "mask {mask:06b}: {n} runs");
            let drawn: u32 = v[..n].iter().map(|x| x[1]).sum();
            assert_eq!(drawn, mask.count_ones() + 2, "faces and both cards, mask {mask:06b}");
            let (w, m) = face_runs(&with_cards, 8, [0; 4], mask);
            assert_eq!(w[..m].iter().map(|x| x[1]).sum::<u32>(), mask.count_ones(), "no cards without the bit");
        }
        // -Y, -Z, -X and the cards: four runs
        let (v, n) = face_runs(&with_cards, 8, [0; 4], 1 | 4 | 16 | CARD_MASK);
        assert_eq!((n, v[..n].to_vec()), (4, vec![[0, 1], [2, 1], [4, 1], [6, 2]]));
        // +X and the cards are one run
        let (v, n) = face_runs(&with_cards, 8, [0; 4], 32 | CARD_MASK);
        assert_eq!((n, v[0]), (1, [5, 3]));
    }

    #[test]
    fn the_reference_draws_only_the_faces_that_face_the_camera_and_drops_a_section_with_none() {
        // 6 faces of 10 quads each; the camera at the origin looks along +z at a box 100 ahead
        let quads = 60;
        let e = pack_entry([-16, -16, 100], 0, P(0, 40, quads), P(0, 0, 0), 0, [10, 20, 30, 40, 50, 60]);
        let mut p = pass(0);
        p.slots = 1;
        // (the camera is inside the box's x and y slabs: -Y/+Y/-X/+X all show; z: before the box -> -Z only, +Z is hidden)
        let k = reference_slot(&e, &p, &NodeSet::default()).expect("drawn");
        // faces -Y +Y -Z are quads [0,30), -X +X are [40,60); the +Z face [30,40) is hidden
        assert_eq!(k.runs, vec![[0, 30], [40, 20]]);
        assert_eq!(k.all_quads, 60);
        let r = reference(&[e], &p, &NodeSet::default());
        assert_eq!((r.quads, r.all_quads, r.visible), (50, 60, 1));
        assert_eq!(r.counts.iter().sum::<u32>(), 2, "two commands");
        let cmds = reference_commands(&r, 0);
        assert_eq!(cmds, vec![[6, 30, 0, 40], [6, 20, 0, 80]], "(firstInstance = the part's first quad + the range's start)");
        // a section with only +Z quads seen from the front: nothing visible, not kept
        let back = pack_entry([-16, 0, 100], 0, P(0, 0, 6), P(0, 0, 0), 0, [0, 0, 0, 6, 6, 6]);
        assert!(reference_slot(&back, &p, &NodeSet::default()).is_none(), "its only face looks away");
        // the water is one range whatever the camera sees
        let water = pack_entry([-16, 0, 100], 0, P(0, 0, 0), P(0, 5, 9), 0, [0; 6]);
        let mut w = pass(1);
        w.slots = 1;
        assert_eq!(reference_slot(&water, &w, &NodeSet::default()).unwrap().runs, vec![[0, 9]]);
    }

    /// V2 thin dither: the share of the ground at world (x, z) each level draws, from the pass' roles: a section keeps the pixels whose threshold lies in
    /// `[w(own band), w(children's band))` (`look::dither_keep`; `w` = 0 without the role), so with thresholds spread evenly its share is the length of that range.
    fn shares(p: &CullPass, set: &NodeSet, x: f32, z: f32) -> [f32; 6] {
        let sel = p.select.quality_px / p.select.focal_px.max(1.0);
        let cam = [p.cam_floor[0] as f32 + p.cam_frac[0], p.cam_floor[2] as f32 + p.cam_frac[2]];
        let d = ((x - cam[0]).powi(2) + (z - cam[1]).powi(2)).sqrt();
        // (the hand-over from level l to l + 1 is at 2^(l + 1) / sel: the parent's `accepted`)
        let w = |l: u32| super::super::look::dither_band(d, (1u32 << (l + 1)) as f32 / sel, DITHER_START);
        let mut s = [0.0f32; 6];
        for l in 0..=5u32 {
            let (nx, nz) = ((x.floor() as i32) >> (5 + l), (z.floor() as i32) >> (5 + l));
            if let Some(r) = p.draw_role(set, l, nx, nz) {
                let lower = if r & ROLE_CHILD != 0 { w(l) } else { 0.0 };
                let upper = if r & ROLE_FADE != 0 { w(l - 1) } else { 1.0 };
                s[l as usize] = (upper - lower).max(0.0);
            }
        }
        s
    }

    fn ready(nodes: &[(u32, i32, i32)]) -> NodeSet {
        let mut set = NodeSet::default();
        for &(l, x, z) in nodes {
            set.insert(l, x, z);
        }
        set
    }

    #[test]
    fn the_dither_shares_every_point_between_the_levels_and_the_switch_never_jumps() {
        let set = ready(&all_nodes(0, 0, 5));
        // quality 4 at focal 771: level 0 hands over at 385.5 blocks (its band from 335), level 1 at 771 (from 671): both inside the 1024-block tree
        let samples: Vec<(f32, f32)> = (0..128).map(|i| (4.0 + 8.0 * i as f32, 300.5)).chain((0..64).map(|i| (12.0 * i as f32 + 0.5, 1000.0 - 15.0 * i as f32))).collect();
        for dither in [true, false] {
            let (mut last, mut jump, mut mixed): (Vec<[f32; 6]>, f32, usize) = (Vec::new(), 0.0, 0);
            for step in 0..120 {
                let mut p = walk_pass([60.25 + 2.0 * step as f32, 290.75], 4.0, 1e9, None);
                p.select.dither = dither;
                let now: Vec<[f32; 6]> = samples.iter().map(|&(x, z)| shares(&p, &set, x, z)).collect();
                for (i, s) in now.iter().enumerate() {
                    let sum: f32 = s.iter().sum();
                    assert!((sum - 1.0).abs() < 1e-5, "dither {dither} step {step}: {:?} has the shares {s:?}", samples[i]);
                    mixed += usize::from(s.iter().any(|&v| v > 0.0 && v < 1.0));
                    if let Some(prev) = last.get(i) {
                        jump = s.iter().zip(prev.iter()).map(|(a, b)| (a - b).abs()).fold(jump, f32::max);
                    }
                }
                last = now;
            }
            if dither {
                assert!(mixed > 100, "the path crosses the bands: {mixed} mixed samples");
                // (2 blocks a step through a band 0.09 * 385.5 = 35 blocks deep, smoothstep in e: at most about 0.09; a pop is 1)
                assert!(jump <= 0.1, "a level's share jumps by {jump} in one step");
            } else {
                assert_eq!(mixed, 0);
                assert_eq!(jump, 1.0, "without the dither the levels switch at once");
            }
        }
    }

    #[test]
    fn a_fade_copy_and_its_children_pair_up_and_without_the_dither_the_walk_is_unchanged() {
        let nodes = all_nodes(0, 0, 5);
        let set = ready(&nodes);
        let mut fades = 0;
        for cam in [[60.25f32, 290.75], [500.5, 500.5], [10.0, 1000.0], [333.3, 77.7]] {
            let off = walk_pass(cam, 4.0, 1e9, None);
            let mut p = off.clone();
            p.select.dither = true;
            for &(l, x, z) in &nodes {
                let role = p.draw_role(&set, l, x, z);
                let kept = off.keeps_node(&set, l, x, z);
                assert_eq!(off.draw_role(&set, l, x, z), kept.then_some(0), "dither off: the old walk");
                // the dither only adds fade copies: a kept node stays kept
                assert_eq!(role.is_some_and(|r| r & ROLE_FADE == 0), kept);
                if role.is_some_and(|r| r & ROLE_FADE != 0) {
                    fades += 1;
                    assert!(p.refines(&set, l, x, z) && p.fade_band(l, x, z));
                    for c in 0..4 {
                        let r = p.draw_role(&set, l - 1, x * 2 + (c & 1), z * 2 + (c >> 1));
                        assert!(r.is_some_and(|r| r & ROLE_CHILD != 0), "node {l} {x} {z}: child {c} is drawn as a child: {r:?}");
                    }
                }
                if role.is_some_and(|r| r & ROLE_CHILD != 0) {
                    assert!(p.draw_role(&set, l + 1, x >> 1, z >> 1).is_some_and(|r| r & ROLE_FADE != 0), "the parent of {l} {x} {z} fades");
                }
            }
        }
        assert!(fades > 4, "{fades} fade copies");
        // the water layer never dithers
        let mut w = walk_pass([60.25, 290.75], 4.0, 1e9, None);
        (w.select.dither, w.layer) = (true, 1);
        assert!(nodes.iter().all(|&(l, x, z)| w.draw_role(&set, l, x, z) == w.keeps_node(&set, l, x, z).then_some(0)));
        assert_eq!(f32::from_bits(u32::from_le_bytes(w.to_bytes()[4 * 42..4 * 43].try_into().unwrap())), 0.0, "sel.z = 0 on the water layer");
        w.layer = 0;
        assert_eq!(f32::from_bits(u32::from_le_bytes(w.to_bytes()[4 * 42..4 * 43].try_into().unwrap())), DITHER_START, "sel.z = the band's start");
    }

    #[test]
    fn the_dither_changes_no_node_within_32_blocks_of_the_real_chunks() {
        let mut nodes = Vec::new();
        for (tx, tz) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
            nodes.extend(all_nodes(tx, tz, 5));
        }
        let set = ready(&nodes);
        // quality 5: level 0 hands over at 308 blocks (band from 268) just outside the real chunks' 256; level 1 at 617 (band from 536)
        let cover = Some([-256, -256, 256, 256]);
        let mut changed = 0;
        for cam in [[0.5f32, 0.5], [40.25, -17.75], [-100.0, 90.0]] {
            let off = walk_pass(cam, 5.0, 1e9, cover);
            let mut p = off.clone();
            p.select.dither = true;
            for &(l, x, z) in &nodes {
                let (a, b) = (p.draw_role(&set, l, x, z), off.draw_role(&set, l, x, z));
                if p.cover_gap(l, x, z) <= 32.0 {
                    assert_eq!(a, b, "node {l} {x} {z} beside the real chunks");
                } else {
                    changed += usize::from(a != b);
                }
            }
        }
        assert!(changed > 0, "the dither does change nodes further out");
    }


    // ---- LOD-FIX-D: the birth fade of node groups

    const FADE: u32 = 400;

    fn set_born(nodes: &[(u32, i32, i32)], born: impl Fn(u32, i32, i32) -> u32) -> NodeSet {
        let mut set = NodeSet::default();
        for &(l, x, z) in nodes {
            assert!(set.insert_at(l, x, z, born(l, x, z)));
        }
        set
    }

    /// The share of the ground at world (x, z) the levels draw together with the birth codes, the distance band off: a newcomer keeps the pixels whose threshold is
    /// at least `code_c / 15`, a stand-in those below `code_f / 15` (`lod.wgsl` `dither_keep`), so with thresholds spread evenly a node's share is the length of that range.
    fn birth_total(p: &CullPass, set: &NodeSet, x: f32, z: f32) -> f32 {
        (0..=5u32)
            .filter_map(|l| {
                let r = p.draw_role(set, l, (x.floor() as i32) >> (5 + l), (z.floor() as i32) >> (5 + l))?;
                let lower = if r & (ROLE_CHILD | ROLE_BIRTH) != 0 { ((r >> ROLE_CODE_C) & 15) as f32 / 15.0 } else { 0.0 };
                let upper = if r & ROLE_FADE != 0 { ((r >> ROLE_CODE_F) & 15) as f32 / 15.0 } else { 1.0 };
                Some((upper - lower).max(0.0))
            })
            .sum()
    }

    fn birth_pass(cam: [f32; 2], quality: f32, now: u32) -> CullPass {
        let mut p = walk_pass(cam, quality, 1e9, None);
        p.select.birth_ms = FADE;
        p.select.now_ms = now;
        p
    }

    /// The world position a few blocks inside a node's square.
    fn inside(n: (u32, i32, i32)) -> (f32, f32) {
        (((n.1 << 5) << n.0) as f32 + 3.0, ((n.2 << 5) << n.0) as f32 + 3.0)
    }

    #[test]
    fn the_birth_code_runs_from_fifteen_to_zero_over_the_fade_and_is_off_without_it() {
        assert_eq!(birth_code(FADE, 1000, 1000), 15, "just born");
        assert_eq!(birth_code(FADE, 1001, 1000), 15, "the code rounds up: a group never shows early");
        assert_eq!(birth_code(FADE, 1000 + FADE - 1, 1000), 1);
        assert_eq!(birth_code(FADE, 1000 + FADE, 1000), 0, "grown in");
        assert_eq!(birth_code(FADE, 5_000_000, 1000), 0);
        assert_eq!(birth_code(FADE, 900, 1000), 15, "a stamp from the future (a clock step) counts as just born");
        assert_eq!(birth_code(0, 1000, 1000), 0, "off");
        let codes: Vec<u32> = (0..=FADE + 50).map(|age| birth_code(FADE, 1000 + age, 1000)).collect();
        assert!(codes.windows(2).all(|w| w[1] <= w[0]), "never grows back");
        assert_eq!(codes.iter().filter(|&&c| c > 0).count() as u32, FADE);
        assert_eq!(pack_role(ROLE_FADE | ROLE_CHILD, 9, 14) & 7, 3);
        assert_eq!((pack_role(ROLE_BIRTH, 9, 14) >> ROLE_CODE_C) & 15, 9);
        assert_eq!((pack_role(ROLE_BIRTH, 9, 14) >> ROLE_CODE_F) & 15, 14);
    }

    #[test]
    fn the_node_set_keeps_the_stamp_of_a_node_that_is_in_it_and_the_stamp_travels_with_the_cell() {
        let mut set = NodeSet::default();
        assert!(set.insert_at(3, -4, 9, 1234));
        assert!(set.insert_at(3, -4, 9, 9999), "again: still in");
        assert_eq!(set.born(3, -4, 9), Some(1234));
        assert_eq!(set.born(3, -4, 10), None);
        let d = set.take_dirty();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].1[2], 1234, "the third word of the cell");
        set.remove(3, -4, 9);
        assert_eq!(set.born(3, -4, 9), None);
        // a rebuild (after many removals) keeps the stamps
        for i in 0..6000 {
            set.insert_at(1, i, 0, i as u32);
        }
        for i in 0..5000 {
            set.remove(1, i, 0);
        }
        set.insert_at(2, 1, 1, 77);
        assert_eq!(set.born(1, 5500, 0), Some(5500));
        assert_eq!(set.born(2, 1, 1), Some(77));
    }

    /// Finds a level 3 or 4 node P that stands in (kept) while its four children are not ready, and the same camera's set with the children ready (they are then kept).
    type StandingIn = (CullPass, Vec<(u32, i32, i32)>, (u32, i32, i32), Vec<(u32, i32, i32)>);

    fn standing_in() -> StandingIn {
        let nodes = all_nodes(0, 0, 5);
        for cam in [[60.25f32, 290.75], [500.5, 500.5], [10.0, 1000.0], [333.3, 77.7], [700.5, 40.5]] {
            let p = birth_pass(cam, 4.0, 0);
            let full = ready(&nodes);
            for &(l, x, z) in nodes.iter().filter(|n| n.0 == 3 || n.0 == 4) {
                let kids: Vec<(u32, i32, i32)> = (0..4).map(|c| (l - 1, x * 2 + (c & 1), z * 2 + (c >> 1))).collect();
                if p.keeps_node(&full, l, x, z) || !kids.iter().all(|&(kl, kx, kz)| p.keeps_node(&full, kl, kx, kz)) {
                    continue;
                }
                let without: Vec<(u32, i32, i32)> = nodes.iter().copied().filter(|n| !kids.contains(n)).collect();
                if p.keeps_node(&ready(&without), l, x, z) {
                    return (p, nodes, (l, x, z), kids);
                }
            }
        }
        panic!("no node stands in for ready children in the sample cameras");
    }

    #[test]
    fn a_group_that_becomes_ready_fades_in_over_its_stand_in_and_the_stand_in_stays_until_the_group_has_grown_in() {
        let (p0, nodes, (pl, px, pz), kids) = standing_in();
        let t0 = 10_000;
        let (mut last_parent, mut last_child) = (1.0f32, 0.0f32);
        let mut saw_fade = 0;
        for age in (0..=FADE + 100).step_by(5) {
            let mut p = p0.clone();
            p.select.now_ms = t0 + age;
            let set = set_born(&nodes, |l, x, z| if kids.contains(&(l, x, z)) { t0 } else { 0 });
            let parent = p.draw_role(&set, pl, px, pz);
            let child_roles: Vec<Option<u32>> = kids.iter().map(|&(l, x, z)| p.draw_role(&set, l, x, z)).collect();
            let code = birth_code(FADE, t0 + age, t0);
            let (parent_share, child_share) = if age < FADE {
                saw_fade += 1;
                let r = parent.unwrap_or_else(|| panic!("age {age}: the stand-in is gone while the group is still fading in"));
                assert!(r & ROLE_FADE != 0 && (r >> ROLE_CODE_F) & 15 == code, "age {age}: the stand-in draws the share the group has not taken: {r:#x}");
                for c in &child_roles {
                    let c = c.unwrap_or_else(|| panic!("age {age}: a child is not drawn"));
                    assert!(c & ROLE_CHILD != 0 && (c >> ROLE_CODE_C) & 15 == code, "age {age}: the child carries the group's code: {c:#x}");
                }
                (code as f32 / 15.0, 1.0 - code as f32 / 15.0)
            } else {
                assert_eq!(parent, None, "age {age}: the stand-in is dropped once the group has grown in");
                assert!(child_roles.iter().all(|r| *r == Some(0)), "age {age}: grown in: plain nodes");
                (0.0, 1.0)
            };
            // (the two together always make the whole ground: neither side is ever hidden alone)
            assert!((parent_share + child_share - 1.0).abs() < 1e-6);
            let (cx, cz) = inside(kids[0]);
            assert!((birth_total(&p, &set, cx, cz) - 1.0).abs() < 1e-5, "age {age}: the ground over the group is covered exactly once");
            assert!(parent_share <= last_parent + 1e-6 && child_share >= last_child - 1e-6, "age {age}: the shares move one way");
            (last_parent, last_child) = (parent_share, child_share);
        }
        assert!(saw_fade > 50);
        assert_eq!((last_parent, last_child), (0.0, 1.0));
    }

    #[test]
    fn a_node_drawn_for_the_first_time_appears_at_once_whatever_its_age() {
        // user 2026-11-25: "dithering is only for transitioning existing chunks into different levels of detail, not for when they render in the first time": a node with
        // no stand-in under it (the missing parent here) has no dither state at all, however young it is
        let (p0, nodes, (pl, px, pz), kids) = standing_in();
        // the stand-in is not there at all (a plan that never made it ready): the children appear on their own
        let t0 = 5_000;
        let mut last = -1.0f32;
        let without: Vec<(u32, i32, i32)> = nodes.iter().copied().filter(|&n| n != (pl, px, pz)).collect();
        for age in (0..=FADE + 20).step_by(10) {
            let mut p = p0.clone();
            // (the 2026-11-19 hide rule: with it a missing parent does not hold its children back; the new default draws the grandparent instead, a stand-in, never a gap)
            p.select.hide_coarse = true;
            p.select.now_ms = t0 + age;
            let set = set_born(&without, |l, x, z| if kids.contains(&(l, x, z)) { t0 } else { 0 });
            assert_eq!(p.draw_role(&set, pl, px, pz), None, "the missing stand-in is not drawn");
            let code = birth_code(FADE, t0 + age, t0);
            let _ = code;
            for &(l, x, z) in &kids {
                let r = p.draw_role(&set, l, x, z).expect("a child draws");
                assert_eq!(r, 0, "age {age}: no dither state, the node is there whole");
            }
            let (cx, cz) = inside(kids[0]);
            let share = birth_total(&p, &set, cx, cz);
            assert!((share - 1.0).abs() < 1e-5, "age {age}: share {share}");
            assert!(share >= last, "it only grows");
            last = share;
        }
        assert_eq!(last, 1.0);
    }

    #[test]
    fn a_cold_fill_shows_no_dithered_nodes_and_a_swap_over_a_stand_in_that_was_just_drawn_does_not_either() {
        // user 2026-11-25: every node of the pyramid becomes ready in the same moment (a cold horizon fill): whatever the camera, every drawn node is whole
        let nodes = all_nodes(0, 0, 5);
        let set = set_born(&nodes, |_, _, _| 9_999);
        for cam in [[60.25f32, 290.75], [500.5, 500.5], [10.0, 1000.0], [333.3, 77.7]] {
            let p = birth_pass(cam, 4.0, 10_000);
            let mut drawn = 0;
            for &(l, x, z) in &nodes {
                if let Some(r) = p.draw_role(&set, l, x, z) {
                    drawn += 1;
                    assert_eq!(r, 0, "node {l} {x} {z} is dithered in a cold fill");
                }
            }
            assert!(drawn > 0);
        }
        // a stand-in that has been drawn for less than SWAP_MIN_MS is not crossfaded either; one that has been there long is
        let (p0, nodes, (pl, px, pz), kids) = standing_in();
        let mut p = p0;
        p.select.now_ms = 10_000;
        let young_parent = set_born(&nodes, |l, x, z| if kids.contains(&(l, x, z)) { 9_999 } else if (l, x, z) == (pl, px, pz) { 9_999 - (SWAP_MIN_MS - 1) } else { 0 });
        assert_eq!(p.children_code(&young_parent, pl, px, pz), 0, "the stand-in was there for {} ms", SWAP_MIN_MS - 1);
        let old_parent = set_born(&nodes, |l, x, z| if kids.contains(&(l, x, z)) { 9_999 } else if (l, x, z) == (pl, px, pz) { 9_999 - SWAP_MIN_MS } else { 0 });
        assert!(p.children_code(&old_parent, pl, px, pz) > 0, "a swap of an area that was drawn crossfades");
    }

    #[test]
    fn a_node_that_is_old_is_not_dimmed_by_a_young_sibling_when_nothing_stands_in_for_the_group() {
        let (p0, nodes, (pl, px, pz), kids) = standing_in();
        let young = kids[2];
        let without: Vec<(u32, i32, i32)> = nodes.iter().copied().filter(|&n| n != (pl, px, pz)).collect();
        let set = set_born(&without, |l, x, z| if (l, x, z) == young { 9_900 } else { 0 });
        let mut p = p0;
        p.select.hide_coarse = true;
        p.select.now_ms = 10_000;
        for &k in &kids {
            let r = p.draw_role(&set, k.0, k.1, k.2).expect("a child draws");
            assert_eq!(r, 0, "{k:?}: nobody dithers (the newcomer appears at once, the old sibling keeps all its pixels): {r:#x}");
        }
    }

    #[test]
    fn nothing_that_was_drawn_before_a_birth_is_covered_less_while_the_births_fade_in_for_random_cameras_and_ages() {
        let nodes: Vec<(u32, i32, i32)> = all_nodes(0, 0, 5).into_iter().chain(all_nodes(1, 0, 5)).chain(all_nodes(0, 1, 5)).collect();
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let now = 100_000u32;
        let mut compared = 0;
        for trial in 0..80 {
            let cam = [(next() % 2048) as f32 + 0.25, (next() % 1024) as f32 + 0.75];
            let quality = [2.0, 3.0, 4.0, 6.0][(next() % 4) as usize];
            // every node a random age: a half grown in (old), the rest 0 to 500 ms
            let borns: Vec<u32> = nodes.iter().map(|_| if next() % 2 == 0 { 0 } else { now - (next() % 500) as u32 }).collect();
            let at = |l: u32, x: i32, z: i32| borns[nodes.iter().position(|&n| n == (l, x, z)).unwrap()];
            let full = set_born(&nodes, at);
            let grown: Vec<(u32, i32, i32)> = nodes.iter().copied().filter(|&(l, x, z)| now.saturating_sub(at(l, x, z)) >= FADE).collect();
            let old = ready(&grown);
            let p = birth_pass(cam, quality, now);
            let mut p_old = p.clone();
            p_old.select.birth_ms = 0;
            for _ in 0..40 {
                let (x, z) = ((next() % 2048) as f32 + 0.5, (next() % 1024) as f32 + 0.5);
                let before = birth_total(&p_old, &old, x, z);
                let after = birth_total(&p, &full, x, z);
                if before > 0.0 {
                    compared += 1;
                    let dump = |p: &CullPass, set: &NodeSet| (0..=5u32).map(|l| { let (nx, nz) = ((x.floor() as i32) >> (5 + l), (z.floor() as i32) >> (5 + l)); (l, set.born(l, nx, nz).map(|b| now.saturating_sub(b)), p.draw_role(set, l, nx, nz)) }).collect::<Vec<_>>();
                    assert!(after >= before - 1e-5, "trial {trial} cam {cam:?} q {quality} at ({x}, {z}): {before} drawn before the births, {after} while they fade in; full {:?}; old {:?}", dump(&p, &full), dump(&p_old, &old));
                }
            }
        }
        assert!(compared > 300, "{compared} compared points");
    }

    #[test]
    fn the_birth_fade_is_off_without_a_length_and_on_the_water_layer_and_the_block_carries_the_length_and_the_clock() {
        let (p0, nodes, _, kids) = standing_in();
        // (the stand-in has been there long, its four children are just born: the swap crossfades)
        let set = set_born(&nodes, |l, x, z| if kids.contains(&(l, x, z)) { 9_999 } else { 0 });
        let mut p = p0.clone();
        p.select.now_ms = 10_000;
        let coded = |p: &CullPass| nodes.iter().filter(|&&(l, x, z)| p.draw_role(&set, l, x, z).is_some_and(|r| r >> ROLE_CODE_C != 0 || r & ROLE_BIRTH != 0)).count();
        assert!(coded(&p) > 0, "the swap of a stand-in to its new children has codes");
        let mut off = p.clone();
        off.select.birth_ms = 0;
        assert_eq!(coded(&off), 0, "no length: the old walk");
        let mut water = p.clone();
        water.layer = 1;
        assert_eq!(coded(&water), 0, "the water layer keeps the hard switch");
        // the uniform block carries the length and the clock in the pad words of the first arena's segment (`lod_cull.wgsl` `birth_ms`)
        let has = |c: &CullPass| {
            let b = c.to_bytes();
            let w = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
            (0..b.len() / 4 - 1).any(|i| w(i) == FADE && w(i + 1) == 10_000)
        };
        assert!(has(&p) && !has(&water) && !has(&off));
    }

    #[test]
    fn a_node_that_was_never_visible_as_a_stand_in_does_not_appear_for_the_fade() {
        // the near ring's rule (`too_coarse`: a node too coarse for its distance is hidden until its children are ready) stays: with every node just born nothing
        // that is hidden is drawn as the stand-in of its fading children
        let nodes = all_nodes(0, 0, 5);
        let set = set_born(&nodes, |_, _, _| 9_999);
        let mut hidden = 0;
        for cam in [[5.5f32, 5.5], [60.25, 290.75], [500.5, 500.5]] {
            let mut p = birth_pass(cam, 2.0, 10_000);
            p.select.cover = None;
            p.select.hide_coarse = true;
            for &(l, x, z) in &nodes {
                if p.too_coarse(l, x, z) {
                    hidden += 1;
                    assert!(p.draw_role(&set, l, x, z).is_none_or(|r| r & ROLE_FADE == 0), "hidden node {l} {x} {z} is drawn as a stand-in");
                    assert_eq!(p.children_code(&set, l, x, z), 0);
                }
            }
        }
        assert!(hidden > 50, "{hidden} hidden nodes");
    }

    /// A ghost (the old mesh) and the new mesh of the same top-level node, far from the camera so the node is kept.
    fn swap_table(stamp: u32) -> (Vec<[u32; ENTRY_WORDS]>, NodeSet) {
        let mut ghost = entry(0, 0, 0, 5, P(0, 0, 5), P(0, 0, 0));
        ghost[3] = swap_mark(ghost[3], SWAP_GHOST, stamp);
        let mut new = entry(0, 0, 0, 5, P(0, 5, 5), P(0, 0, 0));
        new[3] = swap_mark(new[3], SWAP_NEW, stamp);
        let mut set = NodeSet::default();
        set.insert(5, 0, 0);
        (vec![ghost, new], set)
    }

    fn swap_pass(now: u32) -> CullPass {
        let mut p = walk_pass([5000.5, -5000.5], 2.0, 1e9, None);
        p.slots = 2;
        p.select.birth_ms = FADE;
        p.select.now_ms = now;
        p
    }

    #[test]
    fn a_replaced_mesh_crossfades_with_its_ghost_and_only_the_new_one_remains_after_the_fade() {
        let (table, set) = swap_table(10_000);
        // a plain entry of the node (no swap mark): the node is kept and drawn in role 0
        let plain = [entry(0, 0, 0, 5, P(0, 0, 5), P(0, 0, 0))];
        assert_eq!(reference_slot(&plain[0], &swap_pass(10_000), &set).map(|k| k.role), Some(0), "the setup: the node is drawn");
        for age in [0, 1, 100, 250, FADE - 1] {
            let p = swap_pass(10_000 + age);
            let code = birth_code(FADE, 10_000 + age, 10_000);
            assert!(code > 0);
            let r = reference(&table, &p, &set);
            let g = reference_slot(&table[0], &p, &set).unwrap_or_else(|| panic!("the ghost is drawn at age {age}"));
            let n = reference_slot(&table[1], &p, &set).unwrap_or_else(|| panic!("the new mesh is drawn at age {age}"));
            assert_eq!(r.visible, 2);
            // the ghost keeps the pixels below code / 15, the new mesh those at or above it: the same threshold, so they split every pixel
            assert_eq!(g.role, pack_role(ROLE_FADE, 0, code), "age {age}");
            assert_eq!(n.role, pack_role(ROLE_BIRTH, code, 0), "age {age}");
            assert_eq!((g.role >> ROLE_CODE_F) & 15, (n.role >> ROLE_CODE_C) & 15);
        }
        let p = swap_pass(10_000 + FADE);
        assert!(reference_slot(&table[0], &p, &set).is_none(), "the faded ghost is not drawn");
        assert_eq!(reference_slot(&table[1], &p, &set).map(|k| k.role), Some(0), "the new mesh alone, in the plain role");
        // the stamp wraps with the clock: the age is the difference modulo 2^18
        let (t2, s2) = swap_table((1 << BORN_BITS) - 10);
        let r = reference(&t2, &swap_pass(20), &s2);
        assert_eq!(r.visible, 2, "30 ms after a stamp just below the wrap");
    }

    #[test]
    fn the_swap_fade_is_off_without_the_birth_fade_on_the_water_layer_and_for_fade_candidates() {
        let (table, set) = swap_table(10_000);
        let mut off = swap_pass(10_001);
        off.select.birth_ms = 0;
        assert!(reference_slot(&table[0], &off, &set).is_none(), "no fade: the ghost is gone at once");
        assert_eq!(reference_slot(&table[1], &off, &set).map(|k| k.role), Some(0), "the new mesh is plain");
        // the water layer never fades: the ghost's water is not drawn, the new water is
        let mut water = table.clone();
        water[0][7] = 3;
        water[1][7] = 3;
        let mut w = swap_pass(10_001);
        w.layer = 1;
        assert!(reference_slot(&water[0], &w, &set).is_none());
        assert_eq!(reference_slot(&water[1], &w, &set).map(|k| k.role), Some(0));
        // a node the walk draws in a fade role has no second partner: the ghost goes, the new mesh keeps the walk's role
        assert_eq!(swap_role(Some(ROLE_FADE | 3 << ROLE_CODE_F), table[0][3], FADE, 10_001, false), None);
        assert_eq!(swap_role(Some(ROLE_FADE), table[1][3], FADE, 10_001, false), Some(ROLE_FADE));
        // a node that is not drawn at all (not ready) draws neither
        assert_eq!(swap_role(None, table[1][3], FADE, 10_001, false), None);
        // the child code of a parent's crossfade is kept when it is the larger
        let r = swap_role(Some(ROLE_CHILD | 14 << ROLE_CODE_C), table[1][3], FADE, 10_000 + FADE / 2, false).unwrap();
        assert_eq!((r >> ROLE_CODE_C) & 15, 14);
        assert!(r & ROLE_BIRTH != 0 && r & ROLE_CHILD != 0);
    }

    #[test]
    fn the_swap_flags_leave_the_levels_and_arenas_of_the_meta_word_alone() {
        let e = pack_entry([0; 3], 4, P(3, 0, 1), P(2, 0, 1), 0, [0; 6]);
        let m = swap_mark(e[3], SWAP_GHOST, 123_456_789);
        assert_eq!((m & 15, (m >> 4) & 15, (m >> 8) & 15), (4, 3, 2));
        assert_eq!(m & SWAP_FLAGS, SWAP_GHOST);
        assert_eq!(swap_code(m, FADE, 123_456_789), 15);
        let n = swap_mark(m, SWAP_NEW, 5);
        assert_eq!(n & SWAP_FLAGS, SWAP_NEW, "the flags are replaced, not added");
        assert_eq!(n & !(SWAP_FLAGS | SWAP_STAMP_MASK << 12), e[3] & !(SWAP_STAMP_MASK << 12));
    }

    #[test]
    fn near_the_camera_a_stand_in_is_at_most_two_levels_coarser_than_the_distance_wants() {
        let nodes = all_nodes(0, 0, 5);
        let mut on = walk_pass([5.5, 5.5], 2.0, 1e9, None);
        on.select.near_cap_blocks = NEAR_STANDIN_BLOCKS;
        let off = walk_pass([5.5, 5.5], 2.0, 1e9, None);
        // beside the camera: levels 3 and up are hidden unless the distance wants them, levels 0..=2 and anything beyond the reach never
        assert!(on.too_coarse(4, 0, 0) && on.too_coarse(3, 0, 0) && on.too_coarse(5, 0, 0));
        assert!(!on.too_coarse(2, 0, 0) && !on.too_coarse(1, 0, 0) && !on.too_coarse(0, 0, 0));
        assert!(!on.too_coarse(4, 1, 0), "507 blocks away: beyond the reach");
        assert!(!off.too_coarse(4, 0, 0), "off by default: never a gap");
        // the cap never hides a node the walk draws for its own size, and hides some
        let mut hidden = 0;
        for cam in [[5.5f32, 5.5], [60.25, 290.75], [500.5, 500.5]] {
            let mut p = walk_pass(cam, 2.0, 1e9, None);
            p.select.near_cap_blocks = NEAR_STANDIN_BLOCKS;
            for &(l, x, z) in &nodes {
                if p.too_coarse(l, x, z) {
                    hidden += 1;
                    assert!(!p.accepted(l, x, z), "node {l} {x} {z} is accepted: never hidden");
                    assert!(l > NEAR_CAP_LEVELS);
                    assert!(node_dist(l, x, z, p.cam_floor, p.walk_frac()) <= NEAR_STANDIN_BLOCKS);
                    assert!(p.refines(&NodeSet::default(), l, x, z), "a hidden node splits without asking for its children");
                }
            }
        }
        assert!(hidden > 10, "{hidden} nodes hidden");
        // cold start: only the top two levels are ready: the far quadrants stand in, the quadrant over the camera is a gap (no giant block beside the camera)
        let mut set = NodeSet::default();
        for &(l, x, z) in nodes.iter().filter(|n| n.0 >= 4) {
            set.insert(l, x, z);
        }
        let k_on = kept(&on, &set, &nodes);
        let k_off = kept(&off, &set, &nodes);
        assert!(k_off.contains(&(4, 0, 0)), "without the cap the level-4 node stands in over the camera");
        assert!(!k_on.contains(&(4, 0, 0)), "with it nothing is drawn beside the camera");
        for far in [(4, 1, 0), (4, 0, 1), (4, 1, 1)] {
            assert!(k_on.contains(&far), "{far:?} is beyond the reach and still stands in");
        }
        // once the level-2 nodes under the camera are ready they draw at once (the ones that are ready; the others draw nothing yet)
        let mut set2 = set.clone();
        for &(l, x, z) in nodes.iter().filter(|n| n.0 == 3 || n.0 == 2) {
            set2.insert(l, x, z);
        }
        let k2 = kept(&on, &set2, &nodes);
        assert!(k2.iter().any(|&(l, x, z)| l == 2 && x == 0 && z == 0), "level 2 over the camera is drawn: {k2:?}");
        assert!(k2.iter().all(|&(l, x, z)| !on.too_coarse(l, x, z)));
    }

    #[test]
    fn the_near_cap_reaches_the_shader_through_the_uniform_block() {
        let mut p = walk_pass([5.5, 5.5], 2.0, 1e9, None);
        p.select.near_cap_blocks = 256.0;
        // (the range block is words 36..39: r * r, r, the card range, the cap's reach)
        assert_eq!(word(&p, 39), 256.0);
        assert!(word(&p, 43) > 0.0, "sel.w: the rule judges with the plan's ratio");
        p.select.hide_coarse = true;
        assert_eq!(word(&p, 39), 0.0, "the old rule's mode has no cap");
        p.select.hide_coarse = false;
        p.select.near_cap_blocks = 0.0;
        assert!(word(&p, 43) < 0.0, "both off: the rule is off");
        let src = include_str!("../../shaders/lod_cull.wgsl");
        assert!(src.contains(&format!("const NEAR_CAP_LEVELS: u32 = {NEAR_CAP_LEVELS}u;")));
    }

    #[test]
    fn the_shaders_node_mask_is_the_tables_size_minus_one() {
        let src = include_str!("../../shaders/lod_cull.wgsl");
        assert!(src.contains(&format!("const NODE_MASK: u32 = {}u;", NODE_CAP - 1)), "lod_cull.wgsl NODE_MASK must be {}", NODE_CAP - 1);
        const { assert!(NODE_CAP / 2 >= MAX_SECTIONS, "a node for every slot of the section table fits") };
    }
}
