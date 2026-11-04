// LOD slice L4: the GPU-driven selection of the distant terrain (lod/cull.rs describes the data; `reference_key` is this file's maths in Rust).
// Three dispatches a layer and frame:
//   cs_cull    one invocation per table slot: tests the section against the range and the frustum, counts it under key = arena * 64 + distance bin
//   cs_scan    one invocation: exclusive prefix of the counts inside each arena's segment of the command buffer, the arena totals (the draw counts)
//   cs_scatter one invocation per table slot: writes the section's VkDrawIndirectCommand at its place
// The table entry: [x, y, z, meta, solid_first, solid_count, water_first, water_count]; meta = level | solid arena << 4 | water arena << 8 | birth << 12.

struct CullU {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    // slots to test, layer (0 solid, 1 water), bins, arenas in use
    misc: vec4<u32>,
    // range squared, range
    range: vec4<f32>,
    // per arena: x = first command of its segment, y = the segment's room
    segs: array<vec4<u32>, 16>,
}

@group(0) @binding(0) var<storage, read> table: array<u32>;
@group(0) @binding(1) var<storage, read_write> binof: array<u32>;
@group(0) @binding(2) var<storage, read_write> ctl: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> cmds: array<u32>;
@group(0) @binding(4) var<uniform> u: CullU;

const NONE: u32 = 0xFFFFFFFFu;
const BINS: u32 = 64u;
const ARENAS: u32 = 16u;
const KEYS: u32 = 1024u;
const OFFSETS: u32 = 1024u;
const CURSORS: u32 = 2048u;
const TOTALS: u32 = 3072u;
const STATS: u32 = 3088u;
const MARGIN: f32 = 0.25;

@compute @workgroup_size(64)
fn cs_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    let h = i * 8u;
    let meta = table[h + 3u];
    var count = table[h + 5u];
    var arena = (meta >> 4u) & 15u;
    if (u.misc.y != 0u) {
        count = table[h + 7u];
        arena = (meta >> 8u) & 15u;
    }
    if (count == 0u) {
        binof[i] = NONE;
        return;
    }
    atomicAdd(&ctl[STATS], 1u);
    let size = f32(32u << (meta & 15u));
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
