// LOWEND-4 FSR 1, the upscaling pass: the world target (drawn at a share of the window's size) into an image of the window's size.
//
// This is EASU, the edge adaptive spatial upsampling of AMD FidelityFX Super Resolution 1 (`ffx_fsr1.h`, `FsrEasuF`, 32-bit float path):
// 12 taps around the output pixel, a Lanczos-2-like kernel stretched and rotated by the local edge direction and length, and a clamp to the
// four nearest texels' range (the deringing). The constants are made on the CPU as `FsrEasuCon` makes them (`emu::fsr::easu_constants`).
// The sharpening pass (RCAS) follows in `upscale.wgsl`, mode 3. Positions are Vulkan clip space (y down), as there.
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
    con0: vec4<f32>,
    con1: vec4<f32>,
    con2: vec4<f32>,
    con3: vec4<f32>,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

// APrxLoRcpF1, APrxLoRsqF1: the reference's integer-trick approximations of 1/x and 1/sqrt(x)
fn prx_lo_rcp(a: f32) -> f32 {
    return bitcast<f32>(0x7ef07ebbu - bitcast<u32>(a));
}

fn prx_lo_rsq(a: f32) -> f32 {
    return bitcast<f32>(0x5f347d74u - (bitcast<u32>(a) >> 1u));
}

// FsrEasuTapF: one tap's weighted colour into the accumulator (xyz) and the weight (w)
fn easu_tap(acc: vec4<f32>, off: vec2<f32>, dir: vec2<f32>, len: vec2<f32>, lob: f32, clp: f32, c: vec3<f32>) -> vec4<f32> {
    // rotate the offset by the direction
    var v = vec2<f32>(off.x * dir.x + off.y * dir.y, off.x * (-dir.y) + off.y * dir.x);
    // anisotropy
    v = v * len;
    // distance^2, limited to the window (at a corner two taps can easily be outside)
    let d2 = min(v.x * v.x + v.y * v.y, clp);
    // an approximation of lanczos2 without sin(), rcp() or sqrt():
    // (25/16 * (2/5 * x^2 - 1)^2 - (25/16 - 1)) * (1/4 * x^2 - 1)^2
    var wb = 2.0 / 5.0 * d2 - 1.0;
    var wa = lob * d2 - 1.0;
    wb = wb * wb;
    wa = wa * wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    let w = wb * wa;
    return vec4<f32>(acc.xyz + c * w, acc.w + w);
}

// FsrEasuSetF: accumulate the direction (xy) and the length (z) of one of the four bilinear corners, weighted by `w`
//    a
//  b c d
//    e
fn easu_set(acc: vec3<f32>, w: f32, la: f32, lb: f32, lc: f32, ld: f32, le: f32) -> vec3<f32> {
    var dir = acc.xy;
    var len = acc.z;
    // the direction is the '+' difference, the length converts a gradient reversal to 0, smoothly to non-reversal at 1, shaped
    var len_x = max(abs(ld - lc), abs(lc - lb));
    let dir_x = ld - lb;
    dir.x = dir.x + dir_x * w;
    len_x = clamp(abs(dir_x) * prx_lo_rcp(len_x), 0.0, 1.0);
    len_x = len_x * len_x;
    len = len + len_x * w;
    var len_y = max(abs(le - lc), abs(lc - la));
    let dir_y = le - la;
    dir.y = dir.y + dir_y * w;
    len_y = clamp(abs(dir_y) * prx_lo_rcp(len_y), 0.0, 1.0);
    len_y = len_y * len_y;
    len = len + len_y * w;
    return vec3<f32>(dir, len);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // the position of 'f'
    var pp = floor(frag.xy) * pc.con0.xy + pc.con0.zw;
    let fp = floor(pp);
    pp = pp - fp;
    // the 12-tap kernel
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    // gathered as four quads (x = bottom left, y = bottom right, z = top right, w = top left; the unused ones are the 'z's)
    let p0 = fp * pc.con1.xy + pc.con1.zw;
    let p1 = p0 + pc.con2.xy;
    let p2 = p0 + pc.con2.zw;
    let p3 = p0 + pc.con3.xy;
    let bczz_r = textureGather(0, tex, samp, p0);
    let bczz_g = textureGather(1, tex, samp, p0);
    let bczz_b = textureGather(2, tex, samp, p0);
    let ijfe_r = textureGather(0, tex, samp, p1);
    let ijfe_g = textureGather(1, tex, samp, p1);
    let ijfe_b = textureGather(2, tex, samp, p1);
    let klhg_r = textureGather(0, tex, samp, p2);
    let klhg_g = textureGather(1, tex, samp, p2);
    let klhg_b = textureGather(2, tex, samp, p2);
    let zzon_r = textureGather(0, tex, samp, p3);
    let zzon_g = textureGather(1, tex, samp, p3);
    let zzon_b = textureGather(2, tex, samp, p3);
    // the simplest multi-channel approximate luma possible (luma times 2)
    let bczz_l = bczz_b * 0.5 + (bczz_r * 0.5 + bczz_g);
    let ijfe_l = ijfe_b * 0.5 + (ijfe_r * 0.5 + ijfe_g);
    let klhg_l = klhg_b * 0.5 + (klhg_r * 0.5 + klhg_g);
    let zzon_l = zzon_b * 0.5 + (zzon_r * 0.5 + zzon_g);
    let b_l = bczz_l.x;
    let c_l = bczz_l.y;
    let i_l = ijfe_l.x;
    let j_l = ijfe_l.y;
    let f_l = ijfe_l.z;
    let e_l = ijfe_l.w;
    let k_l = klhg_l.x;
    let l_l = klhg_l.y;
    let h_l = klhg_l.z;
    let g_l = klhg_l.w;
    let o_l = zzon_l.z;
    let n_l = zzon_l.w;
    // accumulate for bilinear interpolation
    var dl = vec3<f32>(0.0);
    dl = easu_set(dl, (1.0 - pp.x) * (1.0 - pp.y), b_l, e_l, f_l, g_l, j_l);
    dl = easu_set(dl, pp.x * (1.0 - pp.y), c_l, f_l, g_l, h_l, k_l);
    dl = easu_set(dl, (1.0 - pp.x) * pp.y, f_l, i_l, j_l, k_l, n_l);
    dl = easu_set(dl, pp.x * pp.y, g_l, j_l, k_l, l_l, o_l);
    var dir = dl.xy;
    var len = dl.z;
    // normalize with approximation, and clean up close to zero
    let dir2 = dir * dir;
    var dir_r = dir2.x + dir2.y;
    let zro = dir_r < 1.0 / 32768.0;
    dir_r = prx_lo_rsq(dir_r);
    if zro {
        dir_r = 1.0;
        dir.x = 1.0;
    }
    dir = dir * dir_r;
    // from {0 to 2} to {0 to 1}, and shaped with a square
    len = len * 0.5;
    len = len * len;
    // stretch the kernel {1.0 vertical or horizontal, to sqrt(2.0) on a diagonal}
    let stretch = (dir.x * dir.x + dir.y * dir.y) * prx_lo_rcp(max(abs(dir.x), abs(dir.y)));
    // the anisotropic length after the rotation: x from 1.0 to 'stretch' on edges, y from 1.0 to 2x on edges
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    // the window shifts from +/-{sqrt(2.0) to slightly beyond 2.0} with the amount of 'edge'
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len;
    // the distance^2 clipping point is the end of the adjustable window
    let clp = prx_lo_rcp(lob);
    // accumulation mixed with the min and max of the four nearest (f, g, j, k)
    let f_c = vec3<f32>(ijfe_r.z, ijfe_g.z, ijfe_b.z);
    let g_c = vec3<f32>(klhg_r.w, klhg_g.w, klhg_b.w);
    let j_c = vec3<f32>(ijfe_r.y, ijfe_g.y, ijfe_b.y);
    let k_c = vec3<f32>(klhg_r.x, klhg_g.x, klhg_b.x);
    let min4 = min(min(min(f_c, g_c), j_c), k_c);
    let max4 = max(max(max(f_c, g_c), j_c), k_c);
    var acc = vec4<f32>(0.0);
    acc = easu_tap(acc, vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, vec3<f32>(bczz_r.x, bczz_g.x, bczz_b.x)); // b
    acc = easu_tap(acc, vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, vec3<f32>(bczz_r.y, bczz_g.y, bczz_b.y)); // c
    acc = easu_tap(acc, vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfe_r.x, ijfe_g.x, ijfe_b.x)); // i
    acc = easu_tap(acc, vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfe_r.y, ijfe_g.y, ijfe_b.y)); // j
    acc = easu_tap(acc, vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfe_r.z, ijfe_g.z, ijfe_b.z)); // f
    acc = easu_tap(acc, vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfe_r.w, ijfe_g.w, ijfe_b.w)); // e
    acc = easu_tap(acc, vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(klhg_r.x, klhg_g.x, klhg_b.x)); // k
    acc = easu_tap(acc, vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(klhg_r.y, klhg_g.y, klhg_b.y)); // l
    acc = easu_tap(acc, vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(klhg_r.z, klhg_g.z, klhg_b.z)); // h
    acc = easu_tap(acc, vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(klhg_r.w, klhg_g.w, klhg_b.w)); // g
    acc = easu_tap(acc, vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, vec3<f32>(zzon_r.z, zzon_g.z, zzon_b.z)); // o
    acc = easu_tap(acc, vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, vec3<f32>(zzon_r.w, zzon_g.w, zzon_b.w)); // n
    // normalize and dering
    let pix = min(max4, max(min4, acc.xyz * (1.0 / acc.w)));
    return vec4<f32>(pix, 1.0);
}
