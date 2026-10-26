// LOWEND-2 Render Scale: the world target (drawn at a share of the window's size) stretched over the frame, one full-screen triangle.
// Positions are Vulkan clip space (y down); build.rs writes the SPIR-V without naga's y flip, so framebuffer row 0 is the image's row 0.
// mode 0 = Nearest (`textureLoad` at the source texel under the pixel centre), 1 = Bilinear (a linear-clamp sample at the pixel centre).
//
// LOWEND-4 adds the sharpening of FSR 1: mode 2 = Sharp Bilinear (RCAS over five bilinear samples: the output pixel and its four neighbours in
// output space), mode 3 = RCAS over five texels of an image of the output's size (the result of the EASU pass, `fsr_easu.wgsl`; a `con` of 0
// is a plain copy). `con` is RCAS' constant, 2^-stops (the CPU turns the Sharpness option into it).
//
// RCAS is the robust contrast adaptive sharpening of AMD FidelityFX Super Resolution 1 (`ffx_fsr1.h`), 32-bit float path, without the
// optional denoise: a negative lobe on the four neighbours, limited per pixel so that the result cannot leave the neighbourhood's range.
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to
// the following conditions: The above copyright notice and this permission notice shall be included in all copies or substantial portions of
// the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
// WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
// LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
// CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

struct Pc {
    src: vec2<f32>,
    dst: vec2<f32>,
    mode: u32,
    con: f32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

// FsrRcasF: `e` the centre, `b` above, `d` left, `f` right, `h` below.
fn rcas(b: vec3<f32>, d: vec3<f32>, e: vec3<f32>, f: vec3<f32>, h: vec3<f32>, con: f32) -> vec3<f32> {
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    // the limiters: how far the lobe may go before the result leaves [0, 1] or the neighbourhood's range
    let hit_min = min(mn4, e) / max(4.0 * mx4, vec3<f32>(1e-5));
    let hit_max = (vec3<f32>(1.0) - max(mx4, e)) / min(4.0 * mn4 - vec3<f32>(4.0), vec3<f32>(-1e-5));
    let lobe_rgb = max(-hit_min, hit_max);
    // (FSR_RCAS_LIMIT = 0.25 - 1/16)
    let lobe = max(-0.1875, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0)) * con;
    let rcp_l = 1.0 / (4.0 * lobe + 1.0);
    return clamp((lobe * (b + d + f + h) + e) * rcp_l, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    if pc.mode == 0u {
        let p = vec2<i32>(floor(frag.xy * pc.src / pc.dst));
        let c = clamp(p, vec2<i32>(0, 0), vec2<i32>(pc.src) - vec2<i32>(1, 1));
        return textureLoad(tex, c, 0);
    }
    if pc.mode == 2u {
        // Sharp Bilinear: the five taps are bilinear samples at the output pixel and at one output pixel up, left, right and down
        let uv = frag.xy / pc.dst;
        let step = 1.0 / pc.dst;
        let e = textureSampleLevel(tex, samp, uv, 0.0).rgb;
        let b = textureSampleLevel(tex, samp, uv + vec2<f32>(0.0, -step.y), 0.0).rgb;
        let d = textureSampleLevel(tex, samp, uv + vec2<f32>(-step.x, 0.0), 0.0).rgb;
        let f = textureSampleLevel(tex, samp, uv + vec2<f32>(step.x, 0.0), 0.0).rgb;
        let h = textureSampleLevel(tex, samp, uv + vec2<f32>(0.0, step.y), 0.0).rgb;
        return vec4<f32>(rcas(b, d, e, f, h, pc.con), 1.0);
    }
    if pc.mode == 3u {
        // RCAS of the EASU result: an image of the output's size, one texel to a pixel
        let p = vec2<i32>(frag.xy);
        let hi = vec2<i32>(pc.src) - vec2<i32>(1, 1);
        let e = textureLoad(tex, clamp(p, vec2<i32>(0, 0), hi), 0).rgb;
        if pc.con <= 0.0 {
            return vec4<f32>(e, 1.0);
        }
        let b = textureLoad(tex, clamp(p + vec2<i32>(0, -1), vec2<i32>(0, 0), hi), 0).rgb;
        let d = textureLoad(tex, clamp(p + vec2<i32>(-1, 0), vec2<i32>(0, 0), hi), 0).rgb;
        let f = textureLoad(tex, clamp(p + vec2<i32>(1, 0), vec2<i32>(0, 0), hi), 0).rgb;
        let h = textureLoad(tex, clamp(p + vec2<i32>(0, 1), vec2<i32>(0, 0), hi), 0).rgb;
        return vec4<f32>(rcas(b, d, e, f, h, pc.con), 1.0);
    }
    return textureSampleLevel(tex, samp, frag.xy / pc.dst, 0.0);
}
