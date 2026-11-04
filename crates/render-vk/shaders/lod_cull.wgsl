// LOD slice L4: the GPU-driven selection of the distant terrain (lod/cull.rs describes the data; `reference_key` is this file's maths in Rust).
// Three dispatches a layer and frame:
//   cs_cull    one invocation per table slot: tests the section against the range and the frustum, counts it under key = arena * 64 + distance bin
//   cs_scan    one invocation: exclusive prefix of the counts inside each arena's segment of the command buffer, the arena totals (the draw counts)
//   cs_scatter one invocation per table slot: writes the section's VkDrawIndirectCommand at its place
// The table entry: [x, y, z, mw, solid_first, solid_count, water_first, water_count]; mw = level | solid arena << 4 | water arena << 8 | birth << 12.

struct CullU {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    // slots to test, layer (0 solid, 1 water), bins, arenas in use
    misc: vec4<u32>,
    // range squared, range
    range: vec4<f32>,
    // the level selection: x = quality / focal, y = the plan's range
    sel: vec4<f32>,
    // x = selection enabled, y = top level, z = the plan has a cover
    selu: vec4<u32>,
    // the plan's cover, blocks x0 z0 x1 z1
    cover: vec4<i32>,
    // per arena: x = first command of its segment, y = the segment's room
    segs: array<vec4<u32>, 16>,
}

@group(0) @binding(0) var<storage, read> table: array<u32>;
@group(0) @binding(1) var<storage, read_write> binof: array<u32>;
@group(0) @binding(2) var<storage, read_write> ctl: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> cmds: array<u32>;
@group(0) @binding(4) var<uniform> u: CullU;
// the ready-node hash (lod/cull.rs NodeSet): two words a cell
@group(0) @binding(5) var<storage, read> nodes: array<u32>;

const NONE: u32 = 0xFFFFFFFFu;
const BINS: u32 = 64u;
const ARENAS: u32 = 16u;
const KEYS: u32 = 1024u;
const OFFSETS: u32 = 1024u;
const CURSORS: u32 = 2048u;
const TOTALS: u32 = 3072u;
const STATS: u32 = 3088u;
const MARGIN: f32 = 0.25;
const NODE_MASK: u32 = 32767u;
const MAX_PROBES: u32 = 512u;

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
        let c1 = nodes[i * 2u + 1u];
        if (c1 == k1 && nodes[i * 2u] == k0) {
            found = true;
            break;
        }
        if (c1 == 0u) {
            break;
        }
        i = (i + 1u) & NODE_MASK;
    }
    return found;
}

// the horizontal distance from the camera to the column node's square
fn node_dist(level: u32, nx: i32, nz: i32) -> f32 {
    let size = f32(32u << level);
    let lx = f32((nx << (5u + level)) - u.cam_floor.x) - u.cam_frac.x;
    let lz = f32((nz << (5u + level)) - u.cam_floor.z) - u.cam_frac.z;
    let dx = max(max(lx, -(lx + size)), 0.0);
    let dz = max(max(lz, -(lz + size)), 0.0);
    return sqrt(dx * dx + dz * dz);
}

fn accepted(level: u32, d: f32) -> bool {
    return level == 0u || f32(1u << level) <= u.sel.x * d;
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
fn keeps_node(level: u32, nx: i32, nz: i32) -> bool {
    var ok = true;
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
        var splits = l != 0u && !accepted(l, node_dist(l, x, z));
        var own = true;
        for (var q = 0u; q < 5u; q++) {
            if (here && ((q < 4u && splits) || (q == 4u && m == 0u))) {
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
                } else if (splits) {
                    splits = have || exempt(ql, qx, qz);
                }
            }
        }
        if (here) {
            if (m == 0u) {
                ok = own && !splits;
            } else {
                ok = splits;
            }
        }
    }
    return ok;
}

@compute @workgroup_size(64)
fn cs_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    let h = i * 8u;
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
    atomicAdd(&ctl[STATS], 1u);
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
    if (u.selu.x != 0u && !keeps_node(mw & 15u, origin.x >> (5u + (mw & 15u)), origin.z >> (5u + (mw & 15u)))) {
        binof[i] = NONE;
        return;
    }
    var bin = min(u32(sqrt(d2) / u.range.y * f32(BINS)), BINS - 1u);
    if (u.misc.y != 0u) {
        bin = BINS - 1u - bin;
    }
    let key = min(arena, ARENAS - 1u) * BINS + bin;
    binof[i] = key;
    atomicAdd(&ctl[key], 1u);
    atomicAdd(&ctl[STATS + 1u], 1u);
    atomicAdd(&ctl[STATS + 2u], count);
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

@compute @workgroup_size(64)
fn cs_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    let key = binof[i];
    if (key == NONE) {
        return;
    }
    let a = key / BINS;
    let local = atomicAdd(&ctl[CURSORS + key], 1u);
    let pos = atomicLoad(&ctl[OFFSETS + key]) + local;
    if (pos >= u.segs[a].x + u.segs[a].y) {
        return;
    }
    let h = i * 8u;
    var first = table[h + 4u];
    var count = table[h + 5u];
    if (u.misc.y != 0u) {
        first = table[h + 6u];
        count = table[h + 7u];
    }
    let w = pos * 4u;
    cmds[w] = 6u;
    cmds[w + 1u] = count;
    cmds[w + 2u] = i * 8u;
    cmds[w + 3u] = first;
}
