// The bindless entry points of the entity batches (N1c, modern tier). build.rs appends this file to `emu.wgsl` and writes the result as the
// module `emu_bindless`: it uses descriptor-indexing capabilities, so a device without them must never be given it (the baseline pipelines
// are made from `emu.spv`).
//
// One batch holds the model parts of many entities, each with its own texture. The texture is the instance's: `Inst::uv1.z` is the index in
// set 4's image array and `Inst::uv1.w` the index in its sampler array (unsigned integers stored as float bits; the tables are made per
// frame, see `bindless.rs`). The lightmap (unit 1) is the batch's, as before.
// The array sizes are `BINDLESS_IMAGES` and `BINDLESS_SAMPLERS` of `bindless.rs` (a test compares).
@group(4) @binding(0) var bl_tex: binding_array<texture_2d<f32>, 256>;
@group(4) @binding(1) var bl_smp: binding_array<sampler, 64>;

struct VsOutB {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(1) @interpolate(perspective, centroid) uv0: vec4<f32>,
    @location(2) @interpolate(perspective, centroid) uv1: vec4<f32>,
    @location(3) @interpolate(perspective, centroid) fog_dist: f32,
    // (image index, sampler index) of the instance
    @location(4) @interpolate(flat) tx: vec2<u32>,
}

@vertex
fn vs_inst_b(
    @builtin(instance_index) ii: u32,
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(3) normal: vec4<f32>,
) -> VsOutB {
    let o = inst_vertex(ii, pos, uv, normal);
    let t = insts[ii].uv1;
    return VsOutB(o.pos, o.color, o.uv0, o.uv1, o.fog_dist, vec2<u32>(bitcast<u32>(t.z), bitcast<u32>(t.w)));
}

@fragment
fn fs_inst_b(in: VsOutB) -> @location(0) vec4<f32> {
    if (pc.flags & FLAG_SOLID) != 0u {
        return vec4<f32>(1.0);
    }
    var c = in.color;
    c = c * textureSampleLevel(bl_tex[in.tx.x], bl_smp[in.tx.y], project(in.uv0), 0.0);
    early_alpha(c.a);
    c = c * textureSampleLevel(t1, s1, project(in.uv1), 0.0);
    return finish(c, in.fog_dist);
}
