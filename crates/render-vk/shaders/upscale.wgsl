// LOWEND-2 Render Scale: the world target (drawn at a share of the window's size) stretched over the frame, one full-screen triangle.
// Positions are Vulkan clip space (y down); build.rs writes the SPIR-V without naga's y flip, so framebuffer row 0 is the image's row 0.
// mode 0 = Nearest (`textureLoad` at the source texel under the pixel centre), 1 = Bilinear (a linear-clamp sample at the pixel centre).

struct Pc {
    src: vec2<f32>,
    dst: vec2<f32>,
    mode: u32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    if pc.mode == 0u {
        let p = vec2<i32>(floor(frag.xy * pc.src / pc.dst));
        let c = clamp(p, vec2<i32>(0, 0), vec2<i32>(pc.src) - vec2<i32>(1, 1));
        return textureLoad(tex, c, 0);
    }
    return textureSampleLevel(tex, samp, frag.xy / pc.dst, 0.0);
}
