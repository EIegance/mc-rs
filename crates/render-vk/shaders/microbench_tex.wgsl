// The GPU micro-bench's texture test (plan 2.2): four fetches per pixel from a mipmapped 2048^2 RGBA8 image. Mode 0 maps the texels about 1:1 (a
// trilinear fetch between the first two mips: `tex`); mode 1 stretches the footprint 12:1 along a turned axis, a ground plane at a grazing angle, so
// that a 16x anisotropic sampler takes many taps where a trilinear one takes two (`aniso` is the ratio of the two times).

struct Pc {
    // 0: 1:1, 1: grazing
    mode: u32,
    // a different offset for every draw, so that no two draws read the same texels
    phase: f32,
    size: f32,
    _pad: f32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var img: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = 1.0 / pc.size;
    var base: vec2<f32>;
    if (pc.mode == 0u) {
        // 1.3 texels per pixel: lod 0.38, two mips are blended
        base = frag.xy * (1.3 * texel);
    } else {
        // 20 degrees off the axes; one pixel step along x is 1 texel, along y 12 texels
        let c = 0.9397;
        let s = 0.3420;
        let p = vec2<f32>(frag.x, frag.y * 12.0) * texel;
        base = vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
    }
    let du = vec2<f32>(0.37 * texel, 0.11 * texel);
    base = base + vec2<f32>(pc.phase, pc.phase * 0.618);
    var acc = textureSample(img, samp, base);
    acc = acc + textureSample(img, samp, base + du);
    acc = acc + textureSample(img, samp, base + du * 2.0);
    acc = acc + textureSample(img, samp, base + du * 3.0);
    return acc * 0.25;
}
