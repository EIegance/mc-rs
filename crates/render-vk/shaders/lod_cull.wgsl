// LOD slice L4: the GPU-driven selection of the distant terrain (lod/cull.rs describes the data; `reference_key` is this file's maths in Rust).
// Three dispatches a layer and frame:
//   cs_cull    one invocation per table slot: tests the section against the range and the frustum, picks the faces that can face the camera (LOD-G6),
//              counts its commands under key = arena * 64 + distance bin
//   cs_scan    one invocation: exclusive prefix of the counts inside each arena's segment of the command buffer, the arena totals (the draw counts)
//   cs_scatter one invocation per table slot: writes the section's VkDrawIndirectCommands (one per run of visible faces, up to three) at their place
// The table entry (17 words): [x, y, z, mw, solid_first, solid_count, water_first, water_count, f1, f2, f3, f4, f5, side, cards, skirts01, skirts23]; mw = level | solid arena << 4 |
// water arena << 8 | birth << 12; f1..f5 = where the faces 1..5 (+Y, -Z, +Z, -X, +X) start in the solid quads (sorted by face; -Y starts at 0); side = the side data
// offset (lod.wgsl); cards (LK-6) = where the plant cards start (= the end of the faces when none), they end where the skirts begin: drawn as one more run, when the
// section is within `u.range.z` blocks (Chebyshev, the plants' band; 0 = no cards).
// V2-1: words 15 and 16 hold the skirt counts (16 bits a side: -Z, +Z in word 15, -X, +X in word 16; LOD-SEAL: full-depth walls), the last quads of the solid part (after the faces and the cards, which end at count - the skirts).
// binof[slot] = NONE, or key (10 bits) | run mask << 10 (bits 0..5 the faces, 6 the cards, 7..10 the skirt sides) | role word << 21 (cull.rs `pack_role`: the V2 dither role,
// LOD-FIX-D the section's own and its children's birth codes).
// V2 thin dither (docs/extensions/lod/MORPH.md, "Thin dither"; cull.rs `draw_role` is this file's rule in Rust): u.sel.z = the band's start (0 = off). A node that
// refines but lies in its children's band is drawn as well (ROLE_FADE), its drawn children carry ROLE_CHILD; lod.wgsl splits the band's pixels between them. The
// role travels in `firstVertex` = slot * 32 + role * 8 (the corner in bits 0..2).
//
// LOD-G1 (occlusion, opaque layer, `u.hiz.x` = the phase; 0 = off: the dispatches above, once). The pass is run twice on two sets of buffers:
//   phase 1  cs_cull as before, but a section that passes every test and was not seen last time (`seen`) is a candidate: its box (grown by `occ.x` blocks) goes to
//            `boxes_b` and it is not binned. A section whose box crosses the near plane or covers over `occ.y` of the screen (the raster cannot judge it), and every
//            section on a cut frame, is drawn first. The sections drawn first are drawn (scan, scatter, draw) ...
//   (boxes)  ... then the candidates' boxes are rastered against the depth in the frame with a forced early depth test (lod_hiz.wgsl): a box with a passing fragment
//            sets `cand_vis[slot]`.
//   phase 2  cs_cull again on the second set: only the slots with `cand_vis` pass (the same tests again), they get their `seen` flag and are binned, scanned,
//            scattered and drawn.
//   On a retest frame the sections drawn first (but not the forced ones) lose their flag and their boxes go to `boxes_a`; after phase 2 they are rastered
//   against the final depth, which gives the flag back to those still visible.
// ctl: STATS+4 / +8 hold the two box draws' VkDrawIndirectCommand (36, instances, 0, 0); the instance counts are counted here.

struct CullU {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    // slots to test, layer (0 solid, 1 water), bins, arenas in use
    misc: vec4<u32>,
    // range squared, range, z: the plant cards' Chebyshev range in blocks (slice 5; 0 = the cards are not drawn)
    range: vec4<f32>,
    // the level selection: x = quality / focal, y = the plan's range, z = the thin dither's start (a fraction of the switch distance; 0 = off), w = quality / the load-in test's focal
    sel: vec4<f32>,
    // x = selection enabled, y = top level, z = the plan has a cover, w = face culling (LOD-G6)
    selu: vec4<u32>,
    // the plan's cover, blocks x0 z0 x1 z1
    cover: vec4<i32>,
    // per arena: x = first command of its segment, y = the segment's room
    segs: array<vec4<u32>, 16>,
    // LOD-G1: x = phase (0 off, 1, 2), y = retest frame, z = cut, w = the retest boxes are drawn (lod_hiz.wgsl)
    hiz: vec4<u32>,
    // projection * model-view with the reverse-Z depth, camera-relative
    clip: mat4x4<f32>,
    // box growth in blocks, the share of the screen above which a box counts as unjudgeable
    occ: vec4<f32>,
}

struct Box {
    lo: vec3<f32>,
    flag: u32,
    hi: vec3<f32>,
    quads: u32,
}

@group(0) @binding(0) var<storage, read> table: array<u32>;
@group(0) @binding(1) var<storage, read_write> binof: array<u32>;
@group(0) @binding(2) var<storage, read_write> ctl: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> cmds: array<u32>;
@group(0) @binding(4) var<uniform> u: CullU;
// the ready-node hash (lod/cull.rs NodeSet): three words a cell (x, z | level | flags, the birth time in ms: LOD-FIX-D)
@group(0) @binding(5) var<storage, read> nodes: array<u32>;
// LOD-G1: the flags of the slots drawn last time, the candidates the boxes lit, the candidates' boxes and the retest boxes
@group(0) @binding(6) var<storage, read_write> seen: array<u32>;
@group(0) @binding(7) var<storage, read_write> cand_vis: array<u32>;
@group(0) @binding(8) var<storage, read_write> boxes_b: array<Box>;
@group(0) @binding(9) var<storage, read_write> boxes_a: array<Box>;

const NONE: u32 = 0xFFFFFFFFu;
const BINS: u32 = 64u;
const ARENAS: u32 = 16u;
const KEYS: u32 = 1024u;
const OFFSETS: u32 = 1024u;
const CURSORS: u32 = 2048u;
const TOTALS: u32 = 3072u;
const STATS: u32 = 3088u;
const CAND: u32 = 3092u;
const RETEST: u32 = 3096u;
const MARGIN: f32 = 0.25;
const NODE_MASK: u32 = 65535u;
const MAX_PROBES: u32 = 512u;
const ENTRY: u32 = 17u;
const SKIRT_WORD: u32 = 15u;
// V2 thin dither: the roles (cull.rs ROLE_CHILD, ROLE_FADE) and the vertex indices a slot spans (cull.rs SLOT_VERTICES)
const ROLE_CHILD: u32 = 1u;
const ROLE_FADE: u32 = 2u;
// LOD-FIX-D: a newcomer with no stand-in (cull.rs ROLE_BIRTH), the places of the two birth codes in the role word and the slot's span of vertex indices
const ROLE_BIRTH: u32 = 4u;
const ROLE_CODE_C: u32 = 3u;
// user 2026-11-25: a group crossfades over its stand-in only when the stand-in was ready SWAP_MIN_MS before the group's youngest child (cull.rs SWAP_MIN_MS): a node drawn
// for the first time never fades in (no ROLE_BIRTH is emitted any more)
const SWAP_MIN_MS: u32 = 300u;

fn swap_old_enough(parent_born: u32, group_born: u32) -> bool {
    return group_born >= parent_born + SWAP_MIN_MS;
}
const ROLE_CODE_F: u32 = 7u;
const SLOT_VERTICES: u32 = 16384u;

// LOD-FIX-D: the birth fade's length and the clock (ms), in the pad words of the first arena's segment (cull.rs `to_bytes`); 0 = no birth fade
fn birth_ms() -> u32 {
    return u.segs[0].z;
}

// cull.rs `birth_code`: ceil(15 * (1 - age / fade)) of a group born at `born`, 0 when it has grown in
fn birth_code(born: u32) -> u32 {
    let fade = birth_ms();
    if (fade == 0u) {
        return 0u;
    }
    let now = u.segs[0].w;
    var age = 0u;
    if (now > born) {
        age = now - born;
    }
    if (age >= fade) {
        return 0u;
    }
    return (15u * (fade - age) + fade - 1u) / fade;
}

// the swap crossfade (cull.rs `swap_role`): bit 31 of the entry's meta word marks the ghost (the old mesh of a key whose new mesh was just set), bit 30 the new mesh; bits 12..30
// are the swap's clock in ms modulo 2^18. The ghost is the stand-in (ROLE_FADE), the new mesh keeps the other pixels (ROLE_BIRTH): the same code, complementary pixel sets.
fn swap_code(mw: u32) -> u32 {
    let fade = birth_ms();
    if (fade == 0u) {
        return 0u;
    }
    let age = (u.segs[0].w - (mw >> 12u)) & 0x3FFFFu;
    if (age >= fade) {
        return 0u;
    }
    return (15u * (fade - age) + fade - 1u) / fade;
}

// the birth time (ms) of the node the last successful `node_has` found
var<private> probe_born: u32;

fn node_hash(level: u32, x: i32, z: i32) -> u32 {
    var h = (bitcast<u32>(x) * 0x9E3779B1u) ^ (bitcast<u32>(z) * 0x85EBCA77u) ^ (level * 0xC2B2AE3Du);
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 13u);
    return h & NODE_MASK;
}

fn node_has(level: u32, x: i32, z: i32) -> bool {
    let k0 = bitcast<u32>(x);
    let k1 = (bitcast<u32>(z) & 0xFFFFFFu) | (level << 24u) | 0x80000000u;
    var i = node_hash(level, x, z);
    var found = false;
    for (var n = 0u; n < MAX_PROBES; n++) {
        let c1 = nodes[i * 3u + 1u];
        if (c1 == k1 && nodes[i * 3u] == k0) {
            found = true;
            probe_born = nodes[i * 3u + 2u];
            break;
        }
        if (c1 == 0u) {
            break;
        }
        i = (i + 1u) & NODE_MASK;
    }
    return found;
}

// level hysteresis (cull.rs `CullPass::walk_off`, LOD-FIX-C): the walk measures distances from the camera plus this x / z offset (the camera trailing by up to
// 3 blocks), carried in the padding words of cam_floor (bits of an f32) and cam_frac. The frustum, the range and the boxes keep the real camera.
fn walk_off() -> vec2<f32> {
    return vec2<f32>(bitcast<f32>(u.cam_floor.w), u.cam_frac.w);
}

// the horizontal distance from the camera to the column node's square
fn node_dist(level: u32, nx: i32, nz: i32) -> f32 {
    let size = f32(32u << level);
    let lx = f32((nx << (5u + level)) - u.cam_floor.x) - u.cam_frac.x - walk_off().x;
    let lz = f32((nz << (5u + level)) - u.cam_floor.z) - u.cam_frac.z - walk_off().y;
    let dx = max(max(lx, -(lx + size)), 0.0);
    let dz = max(max(lz, -(lz + size)), 0.0);
    return sqrt(dx * dx + dz * dz);
}

// seam fix (mc-lod select.rs SEAM_L0): the Chebyshev distance from the column node's square to the plan's cover, 1e30 without one
fn cover_gap(level: u32, nx: i32, nz: i32) -> f32 {
    if (u.selu.z == 0u) {
        return 1e30;
    }
    let size = i32(32u << level);
    let x0 = nx << (5u + level);
    let z0 = nz << (5u + level);
    let dx = max(max(u.cover.x - (x0 + size), x0 - u.cover.z), 0);
    let dz = max(max(u.cover.y - (z0 + size), z0 - u.cover.w), 0);
    return f32(max(dx, dz));
}

// level 0 always; a coarser node when its voxels are small enough for the distance and it lies farther than 32 * 2^(level - 1) blocks from the cover
fn accepted(level: u32, nx: i32, nz: i32) -> bool {
    if (level == 0u) {
        return true;
    }
    return f32(1u << level) <= u.sel.x * node_dist(level, nx, nz) && cover_gap(level, nx, nz) > 32.0 * f32(1u << (level - 1u));
}

// V2 thin dither: the horizontal distance from the camera to the column node's farthest corner (cull.rs `node_far`)
fn node_far(level: u32, nx: i32, nz: i32) -> f32 {
    let size = f32(32u << level);
    let lx = f32((nx << (5u + level)) - u.cam_floor.x) - u.cam_frac.x - walk_off().x;
    let lz = f32((nz << (5u + level)) - u.cam_floor.z) - u.cam_frac.z - walk_off().y;
    let dx = max(abs(lx), abs(lx + size));
    let dz = max(abs(lz), abs(lz + size));
    return sqrt(dx * dx + dz * dz);
}

// V2 thin dither: the node (level >= 1) lies in its children's band: its far corner beyond u.sel.z of the distance it would be accepted at (2^level / sel, the
// children's switch distance), and the seam rule does not hold it back (cull.rs `fade_band`; the caller has excluded the water layer)
fn fade_band(level: u32, nx: i32, nz: i32) -> bool {
    if (u.sel.z <= 0.0 || level == 0u || level > u.selu.y) {
        return false;
    }
    return node_far(level, nx, nz) > u.sel.z * f32(1u << level) / u.sel.x && cover_gap(level, nx, nz) > 32.0 * f32(1u << (level - 1u));
}

// LOD load-in (cull.rs `too_coarse`): a node that is not fine enough for its distance is hidden instead of standing in for children that are not ready, unless it
// is the right size for the ground: at most one level coarser than the distance allows (the level below it is accepted at its nearest point) and level 3 or more.
// u.sel.w = quality / the focal of the plan's zoom factor (not the frame's: a zoom press keeps what the plan keeps); the distance and the cover gap get a slack
// for the plan's age (cull.rs COARSE_SLACK).
const COARSE_SLACK: f32 = 32.0;
const NEAR_CAP_LEVELS: u32 = 2u;

fn too_coarse(level: u32, nx: i32, nz: i32) -> bool {
    // (user 2026-11-25, "never a gap": u.sel.w < 0 = the rule is off, a node with unready children stands in at any level; cull.rs `Selection::hide_coarse`)
    if (level == 0u || u.sel.w < 0.0) {
        return false;
    }
    let d = node_dist(level, nx, nz) + COARSE_SLACK;
    let gap = cover_gap(level, nx, nz) + COARSE_SLACK;
    if (f32(1u << level) <= u.sel.w * d && gap > 32.0 * f32(1u << (level - 1u))) {
        return false;
    }
    // near stand-in cap (cull.rs `near_capped`; u.range.w = its reach in blocks, 0 = the old rule below): within the reach a node more than NEAR_CAP_LEVELS above the finest fine level never stands in
    if (u.range.w > 0.0) {
        if (level <= NEAR_CAP_LEVELS || d - COARSE_SLACK > u.range.w) {
            return false;
        }
        let lc = level - NEAR_CAP_LEVELS;
        return !(f32(1u << lc) <= u.sel.w * d && gap > 32.0 * f32(1u << (lc - 1u)));
    }
    if (level < 3u) {
        return true;
    }
    let l1 = level - 1u;
    return !(f32(1u << l1) <= u.sel.w * d && gap > 32.0 * f32(1u << (l1 - 1u)));
}

// a node that needs no drawing: wholly under the real chunks of the plan, or out of its range
fn exempt(level: u32, nx: i32, nz: i32) -> bool {
    if (u.selu.z != 0u) {
        let size = i32(32u << level);
        let x0 = nx << (5u + level);
        let z0 = nz << (5u + level);
        if (x0 >= u.cover.x && z0 >= u.cover.y && x0 + size <= u.cover.z && z0 + size <= u.cover.w) {
            return true;
        }
    }
    return node_dist(level, nx, nz) > u.sel.y;
}

// The node is the one drawn over its ground: ready, not refined, and every ancestor refined (cull.rs `keeps_node`). A node refines when a voxel is too big
// for the quality at its nearest point and its four children are ready or not needed. Written as one loop with one probe of the hash per step (the
// section itself, then the four children of the section, then of each ancestor) so the shader holds a single copy of the probe loop.
// Returns 1 for a kept node, 2 for a node that is ready and refines while every ancestor refines (V2 thin dither: a fade candidate), 0 otherwise.
// LOD-FIX-D (cull.rs `children_code`): the youngest birth time among the node's own children (g_kids_*, when it refines) and among its siblings, the group of
// the node itself (g_sib_*; g_sib_all: every sibling is ready or not needed), for the birth codes.
var<private> g_kids_born: u32;
var<private> g_kids_any: bool;
var<private> g_sib_born: u32;
var<private> g_sib_any: bool;
var<private> g_sib_all: bool;
var<private> g_own_born: u32;

fn node_state(level: u32, nx: i32, nz: i32) -> u32 {
    var ok = true;
    var split0 = false;
    let birth = birth_ms() > 0u;
    g_kids_born = 0u;
    g_kids_any = false;
    g_sib_born = 0u;
    g_sib_any = false;
    g_sib_all = true;
    g_own_born = 0u;
    var l = level;
    var x = nx;
    var z = nz;
    for (var m = 0u; m < 6u; m++) {
        if (m > 0u) {
            l += 1u;
            x = x >> 1u;
            z = z >> 1u;
        }
        // (a node above the top level is not there; m = 0 is the section's own node)
        let here = ok && (m == 0u || l <= u.selu.y);
        // the node splits on its own account: it has children and its voxels are too big
        var splits = l != 0u && !accepted(l, x, z);
        // (LOD load-in: a node that would never stand in splits without asking for its children, cull.rs `refines`)
        var tc = false;
        if (here && splits) {
            tc = too_coarse(l, x, z);
        }
        var own = true;
        // (the siblings' group is probed on the load-in path too: their readiness decides whether the parent can stand in)
        let sib = here && m == 1u && tc && splits;
        for (var q = 0u; q < 5u; q++) {
            if (here && ((q < 4u && splits && (!tc || m == 0u || sib)) || (q == 4u && m == 0u))) {
                var ql = l - 1u;
                var qx = x * 2 + i32(q & 1u);
                var qz = z * 2 + i32(q >> 1u);
                if (q == 4u) {
                    ql = l;
                    qx = x;
                    qz = z;
                }
                let have = node_has(ql, qx, qz);
                if (q == 4u) {
                    own = have;
                    g_own_born = probe_born;
                } else {
                    if (have && m == 0u) {
                        g_kids_born = select(max(g_kids_born, probe_born), probe_born, !g_kids_any);
                        g_kids_any = true;
                    }
                    if (have && m == 1u) {
                        g_sib_born = select(max(g_sib_born, probe_born), probe_born, !g_sib_any);
                        g_sib_any = true;
                    }
                    let ready = have || exempt(ql, qx, qz);
                    if (m == 1u) {
                        g_sib_all = g_sib_all && ready;
                    }
                    if (!sib) {
                        splits = ready;
                    }
                }
            }
        }
        if (here) {
            if (m == 0u) {
                // (a node that stands in for children that are not ready, and is too coarse for its distance, draws nothing)
                ok = own && (splits || !tc);
                split0 = splits;
                // (a refined node is drawn only as a thin-dither fade candidate: with the dither off the ancestors need no walk, the node is dropped either way)
                if (splits && u.sel.z <= 0.0 && !birth) {
                    return 0u;
                }
                // (lod-order-2, the cull's cost: a refined node that cannot be drawn as a fade candidate (not in its children's band, no group of children that is fading in) is
                // dropped here, before the walk up its ancestors: most rows of a scene are such nodes. The test is the one `cs_cull` makes of the result)
                if (splits) {
                    var fp = u.misc.y == 0u && u.sel.z > 0.0 && fade_band(l, x, z);
                    if (!fp && birth && g_kids_any && !tc && swap_old_enough(g_own_born, g_kids_born) && birth_code(g_kids_born) > 0u) {
                        fp = true;
                    }
                    if (!fp) {
                        return 0u;
                    }
                }
            } else {
                ok = splits || tc;
            }
        }
    }
    if (!ok) {
        return 0u;
    }
    return select(1u, 2u, split0);
}

// Bit f is set when the faces of direction f (0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X) can face the camera (cull.rs `face_mask`).
fn face_mask(lo: vec3<f32>, hi: vec3<f32>) -> u32 {
    var m = 0u;
    if (hi.y > 0.0) { m |= 1u; }
    if (lo.y < 0.0) { m |= 2u; }
    if (hi.z > 0.0) { m |= 4u; }
    if (lo.z < 0.0) { m |= 8u; }
    if (hi.x > 0.0) { m |= 16u; }
    if (lo.x < 0.0) { m |= 32u; }
    return m;
}

// Where the face f of the entry at word h starts in its solid quads (f = 6: the end).
fn face_start(h: u32, f: u32, count: u32) -> u32 {
    if (f == 0u) {
        return 0u;
    }
    if (f >= 6u) {
        return min(table[h + 14u], count);
    }
    return table[h + 7u + f];
}

struct Runs {
    // runs of memory-contiguous visible faces (cull.rs `face_runs`), the quads they draw, and the run `want`'s first quad and length
    n: u32,
    total: u32,
    start: u32,
    len: u32,
}

fn skirt_count(h: u32, side: u32) -> u32 {
    return (table[h + SKIRT_WORD + (side >> 1u)] >> (16u * (side & 1u))) & 65535u;
}

// V2-1: the neighbour of the node on `side` (-Z, +Z, -X, +X) is not drawn at this level: not ready, coarser (its parent is fine enough: drawn instead) or
// refined (finer children are drawn). cull.rs `skirt_sides`. With the selection off the CPU picks the levels: every side is open.
fn skirt_open(level: u32, nx: i32, nz: i32, side: u32) -> bool {
    if (u.selu.x == 0u) {
        return true;
    }
    var bx = nx;
    var bz = nz;
    if (side == 0u) { bz -= 1; }
    if (side == 1u) { bz += 1; }
    if (side == 2u) { bx -= 1; }
    if (side == 3u) { bx += 1; }
    let coarser = level < u.selu.y && accepted(level + 1u, bx >> 1u, bz >> 1u);
    let finer = !accepted(level, bx, bz);
    return !node_has(level, bx, bz) || coarser || finer;
}

// bits 7..10 of the run mask: the skirt sides drawn (cull.rs `skirt_mask`)
fn skirt_bits(h: u32, level: u32, nx: i32, nz: i32, faces: u32) -> u32 {
    var m = 0u;
    if ((table[h + SKIRT_WORD] | table[h + SKIRT_WORD + 1u]) == 0u) {
        return 0u;
    }
    for (var s = 0u; s < 4u; s++) {
        if (skirt_count(h, s) > 0u && ((faces >> (2u + s)) & 1u) == 1u && skirt_open(level, nx, nz, s)) {
            m |= 1u << (7u + s);
        }
    }
    return m;
}

// The runs of memory-contiguous visible parts: the six faces, the plant cards (ending at count minus the skirts), then the four skirt sides (cull.rs `face_runs`).
fn runs_of(h: u32, mask: u32, count: u32, want: u32) -> Runs {
    var r = Runs(0u, 0u, 0u, 0u);
    var rs = 0u;
    var re = 0u;
    let main = count - skirt_count(h, 0u) - skirt_count(h, 1u) - skirt_count(h, 2u) - skirt_count(h, 3u);
    var sk = main;
    for (var f = 0u; f < 11u; f++) {
        var a = 0u;
        var b = 0u;
        if (f < 6u) {
            a = face_start(h, f, main);
            b = face_start(h, f + 1u, main);
        } else if (f == 6u) {
            // (the plant cards: from where the faces end up to the skirts)
            a = face_start(h, 6u, main);
            b = main;
        } else {
            a = sk;
            b = sk + skirt_count(h, f - 7u);
            sk = b;
        }
        if (((mask >> f) & 1u) == 0u || b <= a) {
            continue;
        }
        if (r.n > 0u && re == a) {
            re = b;
        } else {
            r.n += 1u;
            rs = a;
            re = b;
        }
        r.total += b - a;
        if (r.n - 1u == want) {
            r.start = rs;
            r.len = re - rs;
        }
    }
    return r;
}

@compute @workgroup_size(64)
fn cs_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    let phase = u.hiz.x;
    if (phase == 2u && cand_vis[i] == 0u) {
        binof[i] = NONE;
        return;
    }
    let h = i * ENTRY;
    let mw = table[h + 3u];
    var count = table[h + 5u];
    var arena = (mw >> 4u) & 15u;
    if (u.misc.y != 0u) {
        count = table[h + 7u];
        arena = (mw >> 8u) & 15u;
    }
    if (count == 0u) {
        binof[i] = NONE;
        return;
    }
    if (phase != 2u) {
        atomicAdd(&ctl[STATS], 1u);
    }
    let size = f32(32u << (mw & 15u));
    let origin = vec3<i32>(bitcast<i32>(table[h]), bitcast<i32>(table[h + 1u]), bitcast<i32>(table[h + 2u]));
    let lo = vec3<f32>(origin - u.cam_floor.xyz) - u.cam_frac.xyz;
    let hi = lo + vec3<f32>(size);
    // the horizontal distance to the box: the range is a circle on the ground
    let dx = max(max(lo.x, -hi.x), 0.0);
    let dz = max(max(lo.z, -hi.z), 0.0);
    let d2 = dx * dx + dz * dz;
    if (d2 > u.range.x) {
        binof[i] = NONE;
        return;
    }
    for (var p = 0u; p < 6u; p++) {
        let pl = u.planes[p];
        let far = vec3<f32>(select(lo.x, hi.x, pl.x >= 0.0), select(lo.y, hi.y, pl.y >= 0.0), select(lo.z, hi.z, pl.z >= 0.0));
        if (pl.w + pl.x * far.x + pl.y * far.y + pl.z * far.z < -MARGIN) {
            binof[i] = NONE;
            return;
        }
    }
    // the faces that can face the camera (the water is drawn two-sided: one range)
    var mask = 63u;
    var runs = Runs(1u, count, 0u, count);
    if (u.misc.y == 0u) {
        if (u.selu.w != 0u) {
            mask = face_mask(lo, hi);
        }
        let lv = mw & 15u;
        mask |= skirt_bits(h, lv, origin.x >> (5u + lv), origin.z >> (5u + lv), mask);
        if (u.range.z > 0.0 && max(dx, dz) <= u.range.z) {
            mask |= 64u;
        }
        runs = runs_of(h, mask, count, 0u);
        if (runs.n == 0u) {
            binof[i] = NONE;
            return;
        }
    }
    // the hierarchy walk; V2 thin dither: a refining node in its children's band is drawn in the fade role, the children of such a node in the child role
    var role = 0u;
    if (u.selu.x != 0u) {
        let lv = mw & 15u;
        let nx = origin.x >> (5u + lv);
        let nz = origin.z >> (5u + lv);
        let st = node_state(lv, nx, nz);
        let dither = u.misc.y == 0u && u.sel.z > 0.0;
        // LOD-FIX-D: the birth codes: the share of the pixels the node's children (code_f) and the node itself (code_c, a newcomer) are still to take over
        let birth = u.misc.y == 0u && birth_ms() > 0u;
        var code_f = 0u;
        if (birth && st == 2u && g_kids_any && !too_coarse(lv, nx, nz) && swap_old_enough(g_own_born, g_kids_born)) {
            code_f = birth_code(g_kids_born);
        }
        if (st == 2u && ((dither && fade_band(lv, nx, nz)) || code_f > 0u)) {
            role = ROLE_FADE;
        } else if (st != 1u) {
            binof[i] = NONE;
            return;
        }
        // (the parent refines and so do its ancestors: the node itself is kept or a fade candidate)
        // (the parent stands in while the group of the node and its siblings fades in: the node takes the group's code; with no stand-in (the parent is not ready, hides
        // as too coarse, lacks a sibling of the group, or there is none: the top level) the node fades in from the background by its own age)
        var code_c = 0u;
        var code_g = 0u;
        var par_has = false;
        var par_born = 0u;
        // (the parent is probed only when its readiness can matter: the group of the node is complete and the parent's band or a fade of the group could show it)
        if (lv < u.selu.y && g_sib_all && ((birth && g_sib_any) || (dither && fade_band(lv + 1u, nx >> 1u, nz >> 1u)))) {
            par_has = node_has(lv + 1u, nx >> 1u, nz >> 1u);
            par_born = probe_born;
        }
        if (birth && par_has && g_sib_any && !too_coarse(lv + 1u, nx >> 1u, nz >> 1u) && swap_old_enough(par_born, g_sib_born)) {
            code_g = birth_code(g_sib_born);
        }
        if (lv < u.selu.y && g_sib_all && (code_g > 0u || (dither && fade_band(lv + 1u, nx >> 1u, nz >> 1u))) && par_has) {
            role |= ROLE_CHILD;
            code_c = code_g;
        }
        role |= (code_c << ROLE_CODE_C) | (code_f << ROLE_CODE_F);
        // (the swap crossfade, cull.rs `swap_role`: the ghost is hidden on the water layer, once faded, and where the walk draws the node as a fade candidate)
        let mark = mw >> 30u;
        if (mark != 0u) {
            let wet = u.misc.y != 0u;
            var sc = 0u;
            if (!wet) {
                sc = swap_code(mw);
            }
            if ((mark & 2u) != 0u) {
                if (sc == 0u || (role & ROLE_FADE) != 0u) {
                    binof[i] = NONE;
                    return;
                }
                role = ROLE_FADE | (sc << ROLE_CODE_F);
            } else if (sc > 0u && (role & ROLE_FADE) == 0u) {
                let cc = max((role >> ROLE_CODE_C) & 15u, sc);
                role = (role & ~(15u << ROLE_CODE_C)) | ROLE_BIRTH | (cc << ROLE_CODE_C);
            }
        }
    }
    if (phase == 1u) {
        // the box and its projection
        let e = u.occ.x;
        let blo = lo - vec3<f32>(e);
        let bhi = hi + vec3<f32>(e);
        var forced = false;
        var mn = vec2<f32>(1.0e30);
        var mx = vec2<f32>(-1.0e30);
        for (var c = 0u; c < 8u; c++) {
            let p = vec3<f32>(select(blo.x, bhi.x, (c & 1u) != 0u), select(blo.y, bhi.y, (c & 2u) != 0u), select(blo.z, bhi.z, (c & 4u) != 0u));
            let q = u.clip * vec4<f32>(p, 1.0);
            // behind the eye, or across the near plane (reverse-Z: z' > w): the raster would miss the part in front of it
            if (q.w < 0.001 || q.z > q.w * 0.999) {
                forced = true;
            } else {
                let n = q.xy / q.w;
                mn = min(mn, n);
                mx = max(mx, n);
            }
        }
        if (!forced) {
            let w = max(min(mx.x, 1.0) - max(mn.x, -1.0), 0.0);
            let hh = max(min(mx.y, 1.0) - max(mn.y, -1.0), 0.0);
            if (w * hh * 0.25 > u.occ.y) {
                forced = true;
            }
        }
        let cut = u.hiz.z != 0u;
        let was_seen = seen[i] != 0u;
        if (!(forced || cut || was_seen)) {
            let pb = atomicAdd(&ctl[CAND + 1u], 1u);
            boxes_b[pb] = Box(blo, i, bhi, count);
            binof[i] = NONE;
            return;
        }
        if (forced) {
            seen[i] = 1u;
        } else if (u.hiz.y != 0u) {
            seen[i] = 0u;
            let pr = atomicAdd(&ctl[RETEST + 1u], 1u);
            boxes_a[pr] = Box(blo, i, bhi, count);
        }
    } else if (phase == 2u) {
        seen[i] = 1u;
    }
    var bin = min(u32(sqrt(d2) / u.range.y * f32(BINS)), BINS - 1u);
    if (u.misc.y != 0u) {
        bin = BINS - 1u - bin;
    }
    let key = min(arena, ARENAS - 1u) * BINS + bin;
    binof[i] = key | (mask << 10u) | (role << 21u);
    atomicAdd(&ctl[key], runs.n);
    atomicAdd(&ctl[STATS + 1u], 1u);
    atomicAdd(&ctl[STATS + 2u], runs.total);
    atomicAdd(&ctl[STATS + 3u], count);
}

@compute @workgroup_size(1)
fn cs_scan() {
    for (var a = 0u; a < u.misc.w; a++) {
        var run = 0u;
        for (var b = 0u; b < BINS; b++) {
            let k = a * BINS + b;
            atomicStore(&ctl[OFFSETS + k], u.segs[a].x + run);
            run += atomicLoad(&ctl[k]);
        }
        atomicStore(&ctl[TOTALS + a], run);
    }
}

// LOD-GPU-COST: the same scan with a workgroup of 64 threads for each arena (one thread per bin, a Hillis-Steele scan in workgroup memory), dispatched once with one group per arena
// slot (`gpu.rs`; the groups beyond `u.misc.w` do nothing): `cs_scan`'s single thread walked 64 bins x the arenas one atomic load after the other, twice a frame (the second time
// between the halves of the opaque pass, where the GPU waits for it). The offsets and totals are the same numbers.
var<workgroup> scan_tmp: array<u32, 64>;

@compute @workgroup_size(64)
fn cs_scan_par(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let a = wg.x;
    let live = a < u.misc.w;
    var v = 0u;
    if (live) {
        v = atomicLoad(&ctl[a * BINS + li]);
    }
    scan_tmp[li] = v;
    workgroupBarrier();
    for (var off = 1u; off < BINS; off = off << 1u) {
        var add = 0u;
        if (li >= off) {
            add = scan_tmp[li - off];
        }
        workgroupBarrier();
        scan_tmp[li] = scan_tmp[li] + add;
        workgroupBarrier();
    }
    if (live) {
        let incl = scan_tmp[li];
        atomicStore(&ctl[OFFSETS + a * BINS + li], u.segs[a].x + incl - v);
        if (li == BINS - 1u) {
            atomicStore(&ctl[TOTALS + a], incl);
        }
    }
}

@compute @workgroup_size(64)
fn cs_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    let raw = binof[i];
    if (raw == NONE) {
        return;
    }
    let key = raw & 0x3FFu;
    let mask = (raw >> 10u) & 0x7FFu;
    let role = raw >> 21u;
    let a = key / BINS;
    let h = i * ENTRY;
    var first = table[h + 4u];
    var count = table[h + 5u];
    if (u.misc.y != 0u) {
        first = table[h + 6u];
        count = table[h + 7u];
    }
    if (u.misc.y != 0u) {
        // (the water: the one range, whatever the table's face words hold)
        let local = atomicAdd(&ctl[CURSORS + key], 1u);
        let pos = atomicLoad(&ctl[OFFSETS + key]) + local;
        if (pos < u.segs[a].x + u.segs[a].y) {
            let w = pos * 4u;
            cmds[w] = 6u;
            cmds[w + 1u] = count;
            cmds[w + 2u] = i * SLOT_VERTICES;
            cmds[w + 3u] = first;
        }
        return;
    }
    let n = runs_of(h, mask, count, 0u).n;
    let local = atomicAdd(&ctl[CURSORS + key], n);
    let pos0 = atomicLoad(&ctl[OFFSETS + key]) + local;
    for (var k = 0u; k < 6u; k++) {
        let r = runs_of(h, mask, count, k);
        let pos = pos0 + k;
        if (k < r.n && pos < u.segs[a].x + u.segs[a].y) {
            let w = pos * 4u;
            cmds[w] = 6u;
            cmds[w + 1u] = r.len;
            cmds[w + 2u] = i * SLOT_VERTICES + role * 8u;
            cmds[w + 3u] = first + r.start;
        }
    }
}
