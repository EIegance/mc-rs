// GPU-driven culling of the native terrain (VK11, docs/CLIENT_PERF_VULKAN.md D4 / 6.1b): one invocation per section of the game's list (GP-4 T-1: or per table slot, the list being a bitmap).
// It tests the section's vertex bounds against the pass' frustum (the planes the CPU octree uses, margin 0.25 block), drops the facing
// buckets that face away from the eye (the opaque layer, margin 0.05 block), and appends the VkDrawIndexedIndirectCommands of what is left to
// its region's segment of the command buffer. The count of a region is its counter; the draw is vkCmdDrawIndexedIndirectCount over the segment.
//
// The maths is terrain/gpucull.rs `reference_section`, line for line (the unit tests compare them on a device and on the CPU).
// The cull table (CPU-written when a section is uploaded): per section 48 words, a header (origin x y z, lod) and two layers of 22 words:
//   0 first vertex in the region's arena, 1 region slot, 2..5 the six plane bounds (i16 pairs), 5..7 bounds min (x|y, z), 7..9 bounds max,
//   9..22 quads per bucket: the cut-out ones (+X +Z rest +Y -Z -X -Y), then the solid ones (the same order without "rest"; SOD-10). A pass draws a range of the
//   buckets (`cam_floor.w`: first | end << 8): the cut-out ones, the solid ones, or all; a solid bucket shares its facing's plane bound.

struct CullPass {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    // the eye in the camera-relative space; w = 1 when the back-facing test applies (the opaque layer)
    eye: vec4<f32>,
    // list length, lod drawn, most quads the index buffer covers, layer (0 / 1)
    misc: vec4<u32>,
}

struct RegionInfo {
    base: u32,
    cap: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<storage, read> cull_table: array<u32>;
@group(0) @binding(1) var<storage, read> list: array<u32>;
@group(0) @binding(2) var<storage, read> regions: array<RegionInfo>;
@group(0) @binding(3) var<storage, read_write> counters: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> cmds: array<u32>;
@group(0) @binding(5) var<uniform> pass_u: CullPass;

const ENTRY_WORDS: u32 = 48u;
const LAYER_WORDS: u32 = 22u;
// the facing at each position of the seven cut-out buckets and of the six solid ones, four bits each (vertex.rs BUCKET_FACING_PACKED, SOLID_FACING_PACKED; a test keeps them equal)
const BUCKET_FACINGS: u32 = 0x4351620u;
const SOLID_FACINGS: u32 = 0x435120u;
const MARGIN: f32 = 0.25;
const BACK_MARGIN: f32 = 0.05;
const SECTION_SLACK: f32 = 0.01;
const SECTION_SCALE: f32 = 1.000001;

fn lo16(w: u32) -> f32 {
    return f32(bitcast<i32>(w << 16u) >> 16u);
}

fn hi16(w: u32) -> f32 {
    return f32(bitcast<i32>(w) >> 16u);
}

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= pass_u.misc.x) {
        return;
    }
    // (GP-4 T-1: `cam_frac.w` = 1 means `list` is a bitmap over the table slots, one invocation per slot: bit i of word i / 32)
    var slot = i;
    if (bitcast<u32>(pass_u.cam_frac.w) == 0u) {
        slot = list[i];
    } else if (((list[i >> 5u] >> (i & 31u)) & 1u) == 0u) {
        return;
    }
    let head = slot * ENTRY_WORDS;
    if (slot >= 0x1000000u || head + ENTRY_WORDS > arrayLength(&cull_table)) {
        return;
    }
    // (LOD 0 only today: a section of another level is not drawn by this pass)
    if (cull_table[head + 3u] != pass_u.misc.y) {
        return;
    }
    let l = head + 4u + pass_u.misc.w * LAYER_WORDS;
    let b_first = u32(pass_u.cam_floor.w) & 255u;
    let b_end = (u32(pass_u.cam_floor.w) >> 8u) & 255u;
    var total = 0u;
    var before = 0u;
    for (var b = 0u; b < 13u; b++) {
        let c = cull_table[l + 9u + b];
        if (b < b_first) {
            before += c;
        } else if (b < b_end) {
            total += c;
        }
    }
    if (total == 0u || total > pass_u.misc.z) {
        return;
    }
    let region = cull_table[l + 1u];
    if (region >= arrayLength(&regions)) {
        return;
    }
    // the section's origin relative to the camera, as the vertex shader forms it: an exact integer difference minus the camera's fraction
    let origin = vec3<i32>(bitcast<i32>(cull_table[head]), bitcast<i32>(cull_table[head + 1u]), bitcast<i32>(cull_table[head + 2u]));
    let o = vec3<f32>(origin - pass_u.cam_floor.xyz) - pass_u.cam_frac.xyz;

    // the frustum: out when every vertex of the layer is beyond one plane
    let w5 = cull_table[l + 5u];
    let w6 = cull_table[l + 6u];
    let w7 = cull_table[l + 7u];
    let w8 = cull_table[l + 8u];
    let lo = o + vec3<f32>(lo16(w5), hi16(w5), lo16(w6)) * (1.0 / 1024.0) - vec3<f32>(SECTION_SLACK);
    let hi = o + vec3<f32>(lo16(w7), hi16(w7), lo16(w8)) * (1.0 / 1024.0) + vec3<f32>(SECTION_SLACK);
    var outside = false;
    for (var p = 0u; p < 6u; p++) {
        let pn = pass_u.planes[p].xyz;
        let far = vec3<f32>(select(lo.x, hi.x, pn.x >= 0.0), select(lo.y, hi.y, pn.y >= 0.0), select(lo.z, hi.z, pn.z >= 0.0));
        if (pass_u.planes[p].w + pn.x * far.x + pn.y * far.y + pn.z * far.z < -MARGIN) {
            outside = true;
        }
    }
    if (outside) {
        return;
    }

    // the runs of facing buckets that can be seen (adjacent drawn buckets, empty ones between them included, are one command)
    let use_eye = pass_u.eye.w > 0.5;
    let eye = pass_u.eye.xyz - o;
    var starts: array<u32, 8>;
    var lens: array<u32, 8>;
    var n = 0u;
    var run_start = 0u;
    var run_len = 0u;
    var at = before;
    for (var b = b_first; b < b_end; b++) {
        let c = cull_table[l + 9u + b];
        if (c == 0u) {
            continue;
        }
        var drawn = true;
        // (the facing of the bucket: the solid buckets follow the seven cut-out ones; the order of the facings is vertex.rs BUCKET_FACING, HZ-5)
        var f = (BUCKET_FACINGS >> (4u * b)) & 15u;
        if (b >= 7u) {
            f = (SOLID_FACINGS >> (4u * (b - 7u))) & 15u;
        }
        if (use_eye && f < 6u) {
            let a = f % 3u;
            let word = cull_table[l + 2u + f / 2u];
            var raw = lo16(word);
            if ((f & 1u) == 1u) {
                raw = hi16(word);
            }
            let plane = (raw * (1.0 / 1024.0) - 8.0) * SECTION_SCALE + 8.0;
            if (f < 3u) {
                drawn = eye[a] >= plane - BACK_MARGIN;
            } else {
                drawn = eye[a] <= plane + BACK_MARGIN;
            }
        }
        if (drawn) {
            if (run_len > 0u) {
                run_len += c;
            } else {
                run_start = at;
                run_len = c;
            }
        } else if (run_len > 0u) {
            starts[n] = run_start;
            lens[n] = run_len;
            n += 1u;
            run_len = 0u;
        }
        at += c;
    }
    if (run_len > 0u) {
        starts[n] = run_start;
        lens[n] = run_len;
        n += 1u;
    }
    if (n == 0u) {
        return;
    }

    let first = cull_table[l];
    let info = regions[region];
    let put = atomicAdd(&counters[region], n);
    for (var k = 0u; k < n; k++) {
        let c = put + k;
        if (c < info.cap) {
            let w = (info.base + c) * 5u;
            cmds[w] = lens[k] * 6u;
            cmds[w + 1u] = 1u;
            cmds[w + 2u] = 0u;
            cmds[w + 3u] = first + starts[k] * 4u;
            cmds[w + 4u] = slot;
        }
    }
}
