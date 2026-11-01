// Two-phase GPU occlusion culling of the opaque terrain, the raster half (see `terrain_occlude.wgsl`): a section's box, 36 vertices, drawn with the
// terrain's depth test (reverse-Z, `GREATER_OR_EQUAL`) and no depth or colour writes. The fragment shader asks for the early depth test, so it runs only
// for the fragments in front of what is already drawn; those set the section's flag.
//
// flags.y = 0: the instance is a candidate (`boxes_b`) and sets `cand_vis[box.flag]`; 1: it is a seen section (`boxes_a`) and sets `seen[box.flag]`.

struct OccPass {
    planes: array<vec4<f32>, 6>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    eye: vec4<f32>,
    misc: vec4<u32>,
    clip: mat4x4<f32>,
    occ: vec4<f32>,
    flags: vec4<u32>,
}

struct Box {
    lo: vec3<f32>,
    flag: u32,
    hi: vec3<f32>,
    quads: u32,
}

@group(0) @binding(2) var<storage, read_write> seen: array<u32>;
@group(0) @binding(6) var<storage, read> boxes_a: array<Box>;
@group(0) @binding(7) var<storage, read> boxes_b: array<Box>;
@group(0) @binding(9) var<storage, read_write> cand_vis: array<u32>;
@group(0) @binding(10) var<uniform> u: OccPass;

// the corners are numbered by their bits: x = 1, y = 2, z = 4; two triangles a face (both windings are drawn: the pipeline culls nothing)
var<private> CORNER: array<u32, 36> = array<u32, 36>(
    0u, 2u, 6u, 0u, 6u, 4u,
    1u, 3u, 7u, 1u, 7u, 5u,
    0u, 1u, 5u, 0u, 5u, 4u,
    2u, 3u, 7u, 2u, 7u, 6u,
    0u, 1u, 3u, 0u, 3u, 2u,
    4u, 5u, 7u, 4u, 7u, 6u,
);

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) target_index: u32,
}

@vertex
fn vs_box(@builtin(vertex_index) vi: u32, @builtin(instance_index) inst: u32) -> VertexOut {
    var b: Box;
    if (u.flags.y == 0u) {
        b = boxes_b[inst];
    } else {
        b = boxes_a[inst];
    }
    let c = CORNER[vi];
    let p = vec3<f32>(select(b.lo.x, b.hi.x, (c & 1u) != 0u), select(b.lo.y, b.hi.y, (c & 2u) != 0u), select(b.lo.z, b.hi.z, (c & 4u) != 0u));
    var out: VertexOut;
    out.clip = u.clip * vec4<f32>(p, 1.0);
    out.target_index = b.flag;
    return out;
}

@fragment
@early_depth_test(force)
fn fs_box(frag: VertexOut) -> @location(0) vec4<f32> {
    if (u.flags.y == 0u) {
        cand_vis[frag.target_index] = 1u;
    } else {
        seen[frag.target_index] = 1u;
    }
    return vec4<f32>(0.0);
}
