// LOD-G1: the raster half of the occlusion test of the opaque LOD (the compute half and the idea are in lod_cull.wgsl). A section's box, 36 vertices, is
// drawn with the LOD pass' depth test (reverse-Z, GREATER_OR_EQUAL) and no depth or colour writes. The fragment shader asks for the early depth test, so it runs
// only for the fragments in front of (or at) what is already drawn; those set the section's flag.
//
// hiz.w = 0: the instances are the candidates (`boxes_b`), a passing fragment sets `cand_vis[box.flag]`; 1: the retest boxes (`boxes_a`) set `seen[box.flag]`.

// (a prefix of the cull block of lod_cull.wgsl `CullU`: 29 vectors of 16 bytes come first)
struct HizU {
    skip: array<vec4<u32>, 29>,
    hiz: vec4<u32>,
    clip: mat4x4<f32>,
}

struct Box {
    lo: vec3<f32>,
    flag: u32,
    hi: vec3<f32>,
    quads: u32,
}

@group(0) @binding(4) var<uniform> u: HizU;
@group(0) @binding(6) var<storage, read_write> seen: array<u32>;
@group(0) @binding(7) var<storage, read_write> cand_vis: array<u32>;
@group(0) @binding(8) var<storage, read> boxes_b: array<Box>;
@group(0) @binding(9) var<storage, read> boxes_a: array<Box>;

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
    if (u.hiz.w == 0u) {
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
    if (u.hiz.w == 0u) {
        cand_vis[frag.target_index] = 1u;
    } else {
        seen[frag.target_index] = 1u;
    }
    return vec4<f32>(0.0);
}
