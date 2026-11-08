// Two-phase GPU occlusion culling of the opaque terrain, the compute half (docs/decisions/pending/gpu-occlusion.md; the boxes are
// `terrain_occlude_box.wgsl`, the host side `terrain/occlude.rs`).
//
// One frame of a pass:
//   cs_split   one invocation per section of the game's list. The same early tests as `terrain_cull.wgsl` (LOD, quads, frustum), then the section's
//              box (its vertex bounds grown by `occ.x` blocks) decides: a section that was seen last frame (`seen`) or whose box is too big or crosses the
//              near plane goes to list A (drawn first, phase 1); the others go to list B (the candidates) with their box. On a retest frame the
//              seen sections also keep a box for the retest raster and lose their flag (the raster sets it again when the section is still visible).
//   (phase 1)  `terrain_cull.wgsl` over list A, drawn.
//   (boxes)    the candidates' boxes are rasterised against phase 1's depth with a forced early depth test; a box with a passing fragment sets
//              `cand_vis[k]`.
//   cs_resolve one invocation per candidate: a visible one goes to list C and gets its `seen` flag.
//   (phase 2)  `terrain_cull.wgsl` over list C, drawn. Then, on a retest frame, the seen sections' boxes are rasterised against the final depth.
// A box that fails everywhere means every fragment of the section would fail the depth test: the picture is the one without the culling.
//
// ctl (words): 0..4 the retest boxes' DrawIndirect (vertex count 36, instance count = boxes in boxes_a, 0, 0), 4..8 the candidates' DrawIndirect (36, boxes in
// boxes_b, 0, 0), 8 sections in list A, 9 in list C, 10 / 11 / 12 the quads in A / B / C.

struct OccPass {
    // inward, normalised, camera-relative: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    eye: vec4<f32>,
    // list length, lod drawn, most quads the index buffer covers, layer (0 / 1)
    misc: vec4<u32>,
    // projection * model-view with reverse-Z depth, camera-relative (the terrain's watertight placement)
    clip: mat4x4<f32>,
    // box growth in blocks, the share of the screen above which a box counts as seen, 0, 0
    occ: vec4<f32>,
    // retest frame (1), the box set the raster reads (0 candidates, 1 seen sections), 0, 0
    flags: vec4<u32>,
}

struct Box {
    lo: vec3<f32>,
    flag: u32,
    hi: vec3<f32>,
    quads: u32,
}

@group(0) @binding(0) var<storage, read> cull_table: array<u32>;
@group(0) @binding(1) var<storage, read> list_in: array<u32>;
@group(0) @binding(2) var<storage, read_write> seen: array<u32>;
@group(0) @binding(3) var<storage, read_write> list_a: array<u32>;
@group(0) @binding(4) var<storage, read_write> list_b: array<u32>;
@group(0) @binding(5) var<storage, read_write> list_c: array<u32>;
@group(0) @binding(6) var<storage, read_write> boxes_a: array<Box>;
@group(0) @binding(7) var<storage, read_write> boxes_b: array<Box>;
@group(0) @binding(8) var<storage, read_write> ctl: array<atomic<u32>>;
@group(0) @binding(9) var<storage, read_write> cand_vis: array<u32>;
@group(0) @binding(10) var<uniform> u: OccPass;

const ENTRY_WORDS: u32 = 48u;
const LAYER_WORDS: u32 = 22u;
const MARGIN: f32 = 0.25;
const SECTION_SLACK: f32 = 0.01;

fn lo16(w: u32) -> f32 {
    return f32(bitcast<i32>(w << 16u) >> 16u);
}

fn hi16(w: u32) -> f32 {
    return f32(bitcast<i32>(w) >> 16u);
}

@compute @workgroup_size(64)
fn cs_split(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.misc.x) {
        return;
    }
    // (GP-4 T-1: `cam_frac.w` = 1 means `list_in` is a bitmap over the table slots, one invocation per slot)
    var slot = i;
    if (bitcast<u32>(u.cam_frac.w) == 0u) {
        slot = list_in[i];
    } else if (((list_in[i >> 5u] >> (i & 31u)) & 1u) == 0u) {
        return;
    }
    let head = slot * ENTRY_WORDS;
    if (slot >= 0x1000000u || head + ENTRY_WORDS > arrayLength(&cull_table)) {
        return;
    }
    if (cull_table[head + 3u] != u.misc.y) {
        return;
    }
    let l = head + 4u + u.misc.w * LAYER_WORDS;
    let b_first = u32(u.cam_floor.w) & 255u;
    let b_end = (u32(u.cam_floor.w) >> 8u) & 255u;
    var total = 0u;
    for (var b = b_first; b < b_end; b++) {
        total += cull_table[l + 9u + b];
    }
    if (total == 0u || total > u.misc.z) {
        return;
    }
    let origin = vec3<i32>(bitcast<i32>(cull_table[head]), bitcast<i32>(cull_table[head + 1u]), bitcast<i32>(cull_table[head + 2u]));
    let o = vec3<f32>(origin - u.cam_floor.xyz) - u.cam_frac.xyz;
    let w5 = cull_table[l + 5u];
    let w6 = cull_table[l + 6u];
    let w7 = cull_table[l + 7u];
    let w8 = cull_table[l + 8u];
    let lo = o + vec3<f32>(lo16(w5), hi16(w5), lo16(w6)) * (1.0 / 1024.0) - vec3<f32>(SECTION_SLACK);
    let hi = o + vec3<f32>(lo16(w7), hi16(w7), lo16(w8)) * (1.0 / 1024.0) + vec3<f32>(SECTION_SLACK);
    for (var p = 0u; p < 6u; p++) {
        let pn = u.planes[p].xyz;
        let far = vec3<f32>(select(lo.x, hi.x, pn.x >= 0.0), select(lo.y, hi.y, pn.y >= 0.0), select(lo.z, hi.z, pn.z >= 0.0));
        if (u.planes[p].w + pn.x * far.x + pn.y * far.y + pn.z * far.z < -MARGIN) {
            return;
        }
    }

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
        let h = max(min(mx.y, 1.0) - max(mn.y, -1.0), 0.0);
        if (w * h * 0.25 > u.occ.y) {
            forced = true;
        }
    }
    let known = slot < arrayLength(&seen);
    if (!known) {
        forced = true;
    }
    var is_seen = false;
    if (known) {
        is_seen = seen[slot] != 0u;
    }
    let retest = u.flags.x != 0u;
    if (forced || is_seen) {
        let pa = atomicAdd(&ctl[8], 1u);
        list_a[pa] = slot;
        _ = atomicAdd(&ctl[10], total);
        if (known) {
            // a section drawn first because its box is big keeps its flag; a seen one loses it on a retest frame, the raster of its box gives it back
            seen[slot] = 1u;
        }
        if (!forced && retest) {
            seen[slot] = 0u;
            let pr = atomicAdd(&ctl[1], 1u);
            boxes_a[pr] = Box(blo, slot, bhi, total);
        }
    } else {
        let pb = atomicAdd(&ctl[5], 1u);
        list_b[pb] = slot;
        boxes_b[pb] = Box(blo, pb, bhi, total);
        _ = atomicAdd(&ctl[11], total);
    }
}

@compute @workgroup_size(64)
fn cs_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= atomicLoad(&ctl[5])) {
        return;
    }
    if (cand_vis[i] != 0u) {
        let slot = list_b[i];
        let pc = atomicAdd(&ctl[9], 1u);
        list_c[pc] = slot;
        if (slot < arrayLength(&seen)) {
            seen[slot] = 1u;
        }
        _ = atomicAdd(&ctl[12], boxes_b[i].quads);
    }
}
