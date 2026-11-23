// The translucent terrain pass on the GPU in the game's order (SOD-7, docs/research/SODIUM_PLAN.md T12): an ordered compaction of the game's
// back-to-front list. VK11's compute pass (terrain_cull.wgsl) appends commands with an atomic counter, so their order is whatever the invocations
// reach; the blended layer's picture depends on the order, so here the commands come out in the order of the list, in three small dispatches:
//
//   cs_flag     one invocation per list entry: the section's frustum test (terrain_cull.wgsl's, line for line), the entry's command, and an
//               inclusive scan of the 0 / 1 "draws something" flags inside the workgroup. Writes (index count, rank in the group, first vertex)
//               per entry and the group's total.
//   cs_scan     one workgroup: the exclusive scan of the group totals, in place.
//   cs_scatter  one invocation per entry: its place in the whole list's compaction is the group's offset plus its rank. The list is cut into
//               *segments* (runs of entries in one vertex buffer: a region's arena, or the slab several regions' arenas share): the CPU gives each entry the list index its segment starts at. A
//               segment's commands are packed from that index on (so the CPU draws a segment with a fixed offset), and its last entry writes the
//               segment's count at the same index.
//
// A translucent layer makes at most one command per section (no facing buckets are left out: the pass does not cull faces), so the compaction
// counts sections, not runs. Nothing sorts quads: the section's own quad order is what the mesher made.
//
// The list holds three words per entry: the section's table slot, the list index its segment starts at, and the vertex its region's arena
// starts at in the segment's buffer (0 for an arena of its own): the command's first vertex is that plus the section's place in the arena.

struct CullPass {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    // unused here (the opaque layer's eye; w = 0)
    eye: vec4<f32>,
    // list length, lod drawn, most quads the index buffer covers, layer (1)
    misc: vec4<u32>,
}

@group(0) @binding(0) var<storage, read> cull_table: array<u32>;
@group(0) @binding(1) var<storage, read> list: array<u32>;
// four words per entry: index count (0 = draws nothing), rank inside its group, first vertex, unused
@group(0) @binding(2) var<storage, read_write> scratch: array<u32>;
// per group: its total, then (after cs_scan) the number of drawing entries before the group
@group(0) @binding(3) var<storage, read_write> sums: array<u32>;
@group(0) @binding(4) var<storage, read_write> cmds: array<u32>;
@group(0) @binding(5) var<storage, read_write> counts: array<u32>;
@group(0) @binding(6) var<uniform> pass_u: CullPass;

const ENTRY_WORDS: u32 = 48u;
const LAYER_WORDS: u32 = 22u;
const MARGIN: f32 = 0.25;
const SECTION_SLACK: f32 = 0.01;
const GROUP: u32 = 128u;
const SCAN_GROUP: u32 = 256u;

var<workgroup> flags: array<u32, 128>;
var<workgroup> chunk_sums: array<u32, 256>;

fn lo16(w: u32) -> f32 {
    return f32(bitcast<i32>(w << 16u) >> 16u);
}

fn hi16(w: u32) -> f32 {
    return f32(bitcast<i32>(w) >> 16u);
}

// The quads of the section's translucent layer when the section is drawn (its first vertex in `first`), else 0.
fn section_quads(slot: u32, base: u32, first: ptr<function, u32>) -> u32 {
    let head = slot * ENTRY_WORDS;
    if (slot >= 0x1000000u || head + ENTRY_WORDS > arrayLength(&cull_table)) {
        return 0u;
    }
    if (cull_table[head + 3u] != pass_u.misc.y) {
        return 0u;
    }
    let l = head + 4u + pass_u.misc.w * LAYER_WORDS;
    var total = 0u;
    for (var b = 0u; b < 7u; b++) {
        total += cull_table[l + 9u + b];
    }
    if (total == 0u || total > pass_u.misc.z) {
        return 0u;
    }
    let origin = vec3<i32>(bitcast<i32>(cull_table[head]), bitcast<i32>(cull_table[head + 1u]), bitcast<i32>(cull_table[head + 2u]));
    let o = vec3<f32>(origin - pass_u.cam_floor.xyz) - pass_u.cam_frac.xyz;
    let w5 = cull_table[l + 5u];
    let w6 = cull_table[l + 6u];
    let w7 = cull_table[l + 7u];
    let w8 = cull_table[l + 8u];
    let lo = o + vec3<f32>(lo16(w5), hi16(w5), lo16(w6)) * (1.0 / 1024.0) - vec3<f32>(SECTION_SLACK);
    let hi = o + vec3<f32>(lo16(w7), hi16(w7), lo16(w8)) * (1.0 / 1024.0) + vec3<f32>(SECTION_SLACK);
    for (var p = 0u; p < 6u; p++) {
        let pn = pass_u.planes[p].xyz;
        let far = vec3<f32>(select(lo.x, hi.x, pn.x >= 0.0), select(lo.y, hi.y, pn.y >= 0.0), select(lo.z, hi.z, pn.z >= 0.0));
        if (pass_u.planes[p].w + pn.x * far.x + pn.y * far.y + pn.z * far.z < -MARGIN) {
            return 0u;
        }
    }
    *first = cull_table[l] + base;
    return total;
}

@compute @workgroup_size(128)
fn cs_flag(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wg: vec3<u32>) {
    let i = gid.x;
    let n = pass_u.misc.x;
    var quads = 0u;
    var first = 0u;
    if (i < n) {
        quads = section_quads(list[i * 3u], list[i * 3u + 2u], &first);
    }
    let draws = select(0u, 1u, quads != 0u);
    flags[li] = draws;
    workgroupBarrier();
    // Hillis-Steele inclusive scan of the group's flags
    for (var d = 1u; d < GROUP; d = d << 1u) {
        var add = 0u;
        if (li >= d) {
            add = flags[li - d];
        }
        workgroupBarrier();
        flags[li] += add;
        workgroupBarrier();
    }
    if (i < n) {
        scratch[i * 4u] = quads * 6u;
        scratch[i * 4u + 1u] = flags[li] - draws;
        scratch[i * 4u + 2u] = first;
    }
    if (li == GROUP - 1u) {
        sums[wg.x] = flags[li];
    }
}

@compute @workgroup_size(256)
fn cs_scan(@builtin(local_invocation_index) li: u32) {
    let m = (pass_u.misc.x + GROUP - 1u) / GROUP;
    let per = (m + SCAN_GROUP - 1u) / SCAN_GROUP;
    let start = li * per;
    var total = 0u;
    for (var k = 0u; k < per; k++) {
        if (start + k < m) {
            total += sums[start + k];
        }
    }
    chunk_sums[li] = total;
    workgroupBarrier();
    for (var d = 1u; d < SCAN_GROUP; d = d << 1u) {
        var add = 0u;
        if (li >= d) {
            add = chunk_sums[li - d];
        }
        workgroupBarrier();
        chunk_sums[li] += add;
        workgroupBarrier();
    }
    var run = chunk_sums[li] - total;
    for (var k = 0u; k < per; k++) {
        if (start + k < m) {
            let v = sums[start + k];
            sums[start + k] = run;
            run += v;
        }
    }
}

@compute @workgroup_size(128)
fn cs_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = pass_u.misc.x;
    let i = gid.x;
    if (i >= n) {
        return;
    }
    let seg = list[i * 3u + 1u];
    let count = scratch[i * 4u];
    // the entry's place among the drawing entries of the whole list, and its segment's first
    let at = sums[i / GROUP] + scratch[i * 4u + 1u];
    let seg_at = sums[seg / GROUP] + scratch[seg * 4u + 1u];
    var draws = 0u;
    if (count != 0u) {
        draws = 1u;
        let w = (seg + at - seg_at) * 5u;
        cmds[w] = count;
        cmds[w + 1u] = 1u;
        cmds[w + 2u] = 0u;
        cmds[w + 3u] = scratch[i * 4u + 2u];
        cmds[w + 4u] = list[i * 3u];
    }
    // the segment's last entry writes its count
    if (i + 1u == n || list[(i + 1u) * 3u + 1u] != seg) {
        counts[seg] = at + draws - seg_at;
    }
}
