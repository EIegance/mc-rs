// AA-2 TAAU sharpen: the resolved picture (the history image just written) into the frame, with an RCAS-like contrast adaptive sharpen.
//
// The sharpen is the robust contrast adaptive sharpening of AMD FidelityFX Super Resolution 1 (RCAS, `ffx_fsr1.h`), 32-bit float path:
// a negative lobe on the four neighbours, limited per pixel so that the result cannot leave the neighbourhood's range.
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
    // x: RCAS' con = 2^-stops (0 = a plain copy)
    params: vec4<f32>,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(frag.xy);
    let hi = vec2<i32>(textureDimensions(tex)) - vec2<i32>(1, 1);
    let e = textureLoad(tex, clamp(p, vec2<i32>(0, 0), hi), 0).rgb;
    if pc.params.x <= 0.0 {
        return vec4<f32>(e, 1.0);
    }
    let b = textureLoad(tex, clamp(p + vec2<i32>(0, -1), vec2<i32>(0, 0), hi), 0).rgb;
    let d = textureLoad(tex, clamp(p + vec2<i32>(-1, 0), vec2<i32>(0, 0), hi), 0).rgb;
    let f = textureLoad(tex, clamp(p + vec2<i32>(1, 0), vec2<i32>(0, 0), hi), 0).rgb;
    let h = textureLoad(tex, clamp(p + vec2<i32>(0, 1), vec2<i32>(0, 0), hi), 0).rgb;
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    // the limiters: how far the lobe may go before the result leaves [0, 1] or the neighbourhood's range
    let hit_min = min(mn4, e) / max(4.0 * mx4, vec3<f32>(1e-5));
    let hit_max = (vec3<f32>(1.0) - max(mx4, e)) / min(4.0 * mn4 - vec3<f32>(4.0), vec3<f32>(-1e-5));
    let lobe_rgb = max(-hit_min, hit_max);
    let lobe = max(-0.1875, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0)) * pc.params.x;
    let rcp_l = 1.0 / (4.0 * lobe + 1.0);
    let o = (lobe * (b + d + f + h) + e) * rcp_l;
    return vec4<f32>(clamp(o, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
