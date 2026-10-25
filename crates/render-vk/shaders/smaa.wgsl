// SMAA 1x (F3; Jorge Jimenez, Jose I. Echevarria, Belen Masia, Fernando Navarro, Diego Gutierrez; MIT licence, see post/SMAA_LICENSE.txt; not vanilla):
// morphological anti-aliasing of the world image in three full-screen passes, a port of the reference SMAA.hlsl with its HIGH preset (threshold 0.1,
// 16 search steps, 8 diagonal steps, corner rounding 25) and luma edge detection:
//   fs_edges    the world image  -> `edges`   (RG8: the edges to the left and at the top of each pixel)
//   fs_weights  `edges`          -> `blend`   (RGBA8: how much of the neighbours each pixel takes, from the area and search textures)
//   fs_blend    image + `blend`  -> the target (the neighbourhood blend)
// All three read through the bindings below; a pass uses the ones it needs. The texture coordinates are those of the image's pixel centres
// (row 0 at the top, like a Vulkan target), which is what the reference's DirectX conventions assume.

struct Pc {
    // 1 / width, 1 / height, width, height
    rt: vec4<f32>,
}

var<immediate> pc: Pc;

// edges pass: the world image (A). weights pass: the edges (A), the area texture (C), the search texture (D). blend pass: the world image (A), the blend weights (B).
@group(0) @binding(0) var tex_a: texture_2d<f32>;
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var tex_area: texture_2d<f32>;
@group(0) @binding(3) var tex_search: texture_2d<f32>;
@group(0) @binding(4) var samp_point: sampler;
@group(0) @binding(5) var samp_linear: sampler;

const THRESHOLD: f32 = 0.1;
const MAX_SEARCH_STEPS: f32 = 16.0;
const MAX_SEARCH_STEPS_DIAG: f32 = 8.0;
const CORNER_ROUNDING_NORM: f32 = 0.25;
const LOCAL_CONTRAST_ADAPTATION_FACTOR: f32 = 2.0;
const AREATEX_MAX_DISTANCE: f32 = 16.0;
const AREATEX_MAX_DISTANCE_DIAG: f32 = 20.0;
const AREATEX_PIXEL_SIZE: vec2<f32> = vec2<f32>(1.0 / 160.0, 1.0 / 560.0);
const AREATEX_SUBTEX_SIZE: f32 = 1.0 / 7.0;
const SEARCHTEX_SIZE: vec2<f32> = vec2<f32>(66.0, 33.0);
const SEARCHTEX_PACKED_SIZE: vec2<f32> = vec2<f32>(64.0, 16.0);

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VsOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

fn pt(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp_point, uv, 0.0);
}

fn lin(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp_linear, uv, 0.0);
}

// a whole-texel offset (the reference's `SMAASampleLevelZeroOffset`)
fn lin_off(t: texture_2d<f32>, uv: vec2<f32>, off: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, samp_linear, uv + off * pc.rt.xy, 0.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// ---- pass 1: luma edge detection ----

@fragment
fn fs_edges(in: VsOut) -> @location(0) vec4<f32> {
    let rt = pc.rt;
    let tc = in.pos.xy * rt.xy;
    let o0 = rt.xyxy * vec4<f32>(-1.0, 0.0, 0.0, -1.0) + tc.xyxy;
    let o1 = rt.xyxy * vec4<f32>(1.0, 0.0, 0.0, 1.0) + tc.xyxy;
    let o2 = rt.xyxy * vec4<f32>(-2.0, 0.0, 0.0, -2.0) + tc.xyxy;
    let threshold = vec2<f32>(THRESHOLD, THRESHOLD);
    let l = luma(pt(tex_a, tc).rgb);
    let l_left = luma(pt(tex_a, o0.xy).rgb);
    let l_top = luma(pt(tex_a, o0.zw).rgb);
    var delta = vec4<f32>(0.0);
    delta = vec4<f32>(abs(l - vec2<f32>(l_left, l_top)), delta.zw);
    var edges = step(threshold, delta.xy);
    // (no edge here: the pass writes zeros)
    if edges.x + edges.y == 0.0 {
        return vec4<f32>(0.0);
    }
    let l_right = luma(pt(tex_a, o1.xy).rgb);
    let l_bottom = luma(pt(tex_a, o1.zw).rgb);
    delta = vec4<f32>(delta.xy, abs(l - vec2<f32>(l_right, l_bottom)));
    var max_delta = max(delta.xy, delta.zw);
    let l_leftleft = luma(pt(tex_a, o2.xy).rgb);
    let l_toptop = luma(pt(tex_a, o2.zw).rgb);
    delta = vec4<f32>(delta.xy, abs(vec2<f32>(l_left, l_top) - vec2<f32>(l_leftleft, l_toptop)));
    max_delta = max(max_delta, delta.zw);
    let final_delta = max(max_delta.x, max_delta.y);
    edges = edges * step(vec2<f32>(final_delta), LOCAL_CONTRAST_ADAPTATION_FACTOR * delta.xy);
    return vec4<f32>(edges, 0.0, 0.0);
}

// ---- pass 2: blending weights ----

fn decode_diag2(e: vec2<f32>) -> vec2<f32> {
    return round(vec2<f32>(e.x * abs(5.0 * e.x - 5.0 * 0.75), e.y));
}

fn decode_diag4(e: vec4<f32>) -> vec4<f32> {
    let rb = e.xz * abs(5.0 * e.xz - vec2<f32>(5.0 * 0.75));
    return round(vec4<f32>(rb.x, e.y, rb.y, e.w));
}

// (the distance walked in z, the last edge value in w, the last edges in zw of the result) -> (z, w, e.r, e.g)
fn search_diag1(texcoord: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    let t = vec3<f32>(pc.rt.xy, 1.0);
    var e = vec2<f32>(0.0);
    while coord.z < MAX_SEARCH_STEPS_DIAG - 1.0 && coord.w > 0.9 {
        coord = vec4<f32>(t * vec3<f32>(dir, 1.0) + coord.xyz, coord.w);
        e = lin(tex_a, coord.xy).rg;
        coord.w = dot(e, vec2<f32>(0.5, 0.5));
    }
    return vec4<f32>(coord.zw, e);
}

fn search_diag2(texcoord: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    coord.x += 0.25 * pc.rt.x;
    let t = vec3<f32>(pc.rt.xy, 1.0);
    var e = vec2<f32>(0.0);
    while coord.z < MAX_SEARCH_STEPS_DIAG - 1.0 && coord.w > 0.9 {
        coord = vec4<f32>(t * vec3<f32>(dir, 1.0) + coord.xyz, coord.w);
        e = lin(tex_a, coord.xy).rg;
        e = decode_diag2(e);
        coord.w = dot(e, vec2<f32>(0.5, 0.5));
    }
    return vec4<f32>(coord.zw, e);
}

fn area_diag(dist: vec2<f32>, e: vec2<f32>, offset: f32) -> vec2<f32> {
    var tc = vec2<f32>(AREATEX_MAX_DISTANCE_DIAG) * e + dist;
    tc = AREATEX_PIXEL_SIZE * tc + 0.5 * AREATEX_PIXEL_SIZE;
    tc.x += 0.5;
    tc.y += AREATEX_SUBTEX_SIZE * offset;
    return lin(tex_area, tc).rg;
}

fn calculate_diag_weights(texcoord: vec2<f32>, e: vec2<f32>) -> vec2<f32> {
    let rt = pc.rt;
    var weights = vec2<f32>(0.0);
    var d = vec4<f32>(0.0);
    var end = vec2<f32>(0.0);
    if e.x > 0.0 {
        let r = search_diag1(texcoord, vec2<f32>(-1.0, 1.0));
        d.x = r.x;
        d.z = r.y;
        end = r.zw;
        d.x += select(0.0, 1.0, end.y > 0.9);
    }
    let r1 = search_diag1(texcoord, vec2<f32>(1.0, -1.0));
    d.y = r1.x;
    d.w = r1.y;
    if d.x + d.y > 2.0 {
        let coords = vec4<f32>(-d.x + 0.25, d.x, d.y, -d.y - 0.25) * rt.xyxy + texcoord.xyxy;
        var c = vec4<f32>(0.0);
        c = vec4<f32>(lin_off(tex_a, coords.xy, vec2<f32>(-1.0, 0.0)).rg, c.zw);
        c = vec4<f32>(c.xy, lin_off(tex_a, coords.zw, vec2<f32>(1.0, 0.0)).rg);
        let dec = decode_diag4(c);
        c = vec4<f32>(dec.y, dec.x, dec.w, dec.z);
        var cc = vec2<f32>(2.0) * c.xz + c.yw;
        cc = select(cc, vec2<f32>(0.0), step(vec2<f32>(0.9), d.zw) > vec2<f32>(0.5));
        weights += area_diag(d.xy, cc, 0.0);
    }
    let r2 = search_diag2(texcoord, vec2<f32>(-1.0, -1.0));
    d.x = r2.x;
    d.z = r2.y;
    if lin_off(tex_a, texcoord, vec2<f32>(1.0, 0.0)).r > 0.0 {
        let r3 = search_diag2(texcoord, vec2<f32>(1.0, 1.0));
        d.y = r3.x;
        d.w = r3.y;
        end = r3.zw;
        d.y += select(0.0, 1.0, end.y > 0.9);
    } else {
        d.y = 0.0;
        d.w = 0.0;
    }
    if d.x + d.y > 2.0 {
        let coords = vec4<f32>(-d.x, -d.x, d.y, d.y) * rt.xyxy + texcoord.xyxy;
        var c = vec4<f32>(0.0);
        c.x = lin_off(tex_a, coords.xy, vec2<f32>(-1.0, 0.0)).g;
        c.y = lin_off(tex_a, coords.xy, vec2<f32>(0.0, -1.0)).r;
        let zw = lin_off(tex_a, coords.zw, vec2<f32>(1.0, 0.0)).gr;
        c.z = zw.x;
        c.w = zw.y;
        var cc = vec2<f32>(2.0) * c.xz + c.yw;
        cc = select(cc, vec2<f32>(0.0), step(vec2<f32>(0.9), d.zw) > vec2<f32>(0.5));
        weights += area_diag(d.xy, cc, 0.0).yx;
    }
    return weights;
}

fn search_length(e: vec2<f32>, offset: f32) -> f32 {
    var scale = SEARCHTEX_SIZE * vec2<f32>(0.5, -1.0);
    var bias = SEARCHTEX_SIZE * vec2<f32>(offset, 1.0);
    scale += vec2<f32>(-1.0, 1.0);
    bias += vec2<f32>(0.5, -0.5);
    scale *= 1.0 / SEARCHTEX_PACKED_SIZE;
    bias *= 1.0 / SEARCHTEX_PACKED_SIZE;
    return lin(tex_search, scale * e + bias).r;
}

fn search_x_left(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(0.0, 1.0);
    while texcoord.x > end && e.y > 0.8281 && e.x == 0.0 {
        e = lin(tex_a, texcoord).rg;
        texcoord = -vec2<f32>(2.0, 0.0) * pc.rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.0) + 3.25;
    return pc.rt.x * offset + texcoord.x;
}

fn search_x_right(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(0.0, 1.0);
    while texcoord.x < end && e.y > 0.8281 && e.x == 0.0 {
        e = lin(tex_a, texcoord).rg;
        texcoord = vec2<f32>(2.0, 0.0) * pc.rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.5) + 3.25;
    return -pc.rt.x * offset + texcoord.x;
}

fn search_y_up(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(1.0, 0.0);
    while texcoord.y > end && e.x > 0.8281 && e.y == 0.0 {
        e = lin(tex_a, texcoord).rg;
        texcoord = -vec2<f32>(0.0, 2.0) * pc.rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.0) + 3.25;
    return pc.rt.y * offset + texcoord.y;
}

fn search_y_down(texcoord_in: vec2<f32>, end: f32) -> f32 {
    var texcoord = texcoord_in;
    var e = vec2<f32>(1.0, 0.0);
    while texcoord.y < end && e.x > 0.8281 && e.y == 0.0 {
        e = lin(tex_a, texcoord).rg;
        texcoord = vec2<f32>(0.0, 2.0) * pc.rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.5) + 3.25;
    return -pc.rt.y * offset + texcoord.y;
}

fn area(dist: vec2<f32>, e1: f32, e2: f32, offset: f32) -> vec2<f32> {
    var tc = vec2<f32>(AREATEX_MAX_DISTANCE) * round(4.0 * vec2<f32>(e1, e2)) + dist;
    tc = AREATEX_PIXEL_SIZE * tc + 0.5 * AREATEX_PIXEL_SIZE;
    tc.y = AREATEX_SUBTEX_SIZE * offset + tc.y;
    return lin(tex_area, tc).rg;
}

fn corner_horizontal(w: vec2<f32>, tcs: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2<f32>(1.0, 1.0);
    factor.x -= rounding.x * lin_off(tex_a, tcs.xy, vec2<f32>(0.0, 1.0)).r;
    factor.x -= rounding.y * lin_off(tex_a, tcs.zw, vec2<f32>(1.0, 1.0)).r;
    factor.y -= rounding.x * lin_off(tex_a, tcs.xy, vec2<f32>(0.0, -2.0)).r;
    factor.y -= rounding.y * lin_off(tex_a, tcs.zw, vec2<f32>(1.0, -2.0)).r;
    return w * clamp(factor, vec2<f32>(0.0), vec2<f32>(1.0));
}

fn corner_vertical(w: vec2<f32>, tcs: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2<f32>(1.0, 1.0);
    factor.x -= rounding.x * lin_off(tex_a, tcs.xy, vec2<f32>(1.0, 0.0)).g;
    factor.x -= rounding.y * lin_off(tex_a, tcs.zw, vec2<f32>(1.0, 1.0)).g;
    factor.y -= rounding.x * lin_off(tex_a, tcs.xy, vec2<f32>(-2.0, 0.0)).g;
    factor.y -= rounding.y * lin_off(tex_a, tcs.zw, vec2<f32>(-2.0, 1.0)).g;
    return w * clamp(factor, vec2<f32>(0.0), vec2<f32>(1.0));
}

@fragment
fn fs_weights(in: VsOut) -> @location(0) vec4<f32> {
    let rt = pc.rt;
    let tc = in.pos.xy * rt.xy;
    let pixcoord = tc * rt.zw;
    let off0 = rt.xyxy * vec4<f32>(-0.25, -0.125, 1.25, -0.125) + tc.xyxy;
    let off1 = rt.xyxy * vec4<f32>(-0.125, -0.25, -0.125, 1.25) + tc.xyxy;
    let off2 = rt.xxyy * (vec4<f32>(-2.0, 2.0, -2.0, 2.0) * MAX_SEARCH_STEPS) + vec4<f32>(off0.x, off0.z, off1.y, off1.w);
    var weights = vec4<f32>(0.0);
    var e = lin(tex_a, tc).rg;
    if e.y > 0.0 {
        let dw = calculate_diag_weights(tc, e);
        weights = vec4<f32>(dw, weights.zw);
        if weights.x == -weights.y {
            var coords = vec3<f32>(0.0);
            coords.x = search_x_left(off0.xy, off2.x);
            coords.y = off1.y;
            var d = vec2<f32>(coords.x, 0.0);
            let e1 = lin(tex_a, coords.xy).r;
            coords.z = search_x_right(off0.zw, off2.y);
            d.y = coords.z;
            d = abs(round(rt.zz * d - pixcoord.xx));
            let sqrt_d = sqrt(d);
            let e2 = lin_off(tex_a, coords.zy, vec2<f32>(1.0, 0.0)).r;
            var w2 = area(sqrt_d, e1, e2, 0.0);
            coords.y = tc.y;
            w2 = corner_horizontal(w2, vec4<f32>(coords.x, coords.y, coords.z, coords.y), d);
            weights = vec4<f32>(w2, weights.zw);
        } else {
            e.x = 0.0;
        }
    }
    if e.x > 0.0 {
        var coords = vec3<f32>(0.0);
        coords.y = search_y_up(off1.xy, off2.z);
        coords.x = off0.x;
        var d = vec2<f32>(coords.y, 0.0);
        let e1 = lin(tex_a, coords.xy).g;
        coords.z = search_y_down(off1.zw, off2.w);
        d.y = coords.z;
        d = abs(round(rt.ww * d - pixcoord.yy));
        let sqrt_d = sqrt(d);
        let e2 = lin_off(tex_a, coords.xz, vec2<f32>(0.0, 1.0)).g;
        var w2 = area(sqrt_d, e1, e2, 0.0);
        coords.x = tc.x;
        w2 = corner_vertical(w2, vec4<f32>(coords.x, coords.y, coords.x, coords.z), d);
        weights = vec4<f32>(weights.xy, w2);
    }
    return weights;
}

// ---- pass 3: neighbourhood blending ----

@fragment
fn fs_blend(in: VsOut) -> @location(0) vec4<f32> {
    let rt = pc.rt;
    let tc = in.pos.xy * rt.xy;
    let offset = rt.xyxy * vec4<f32>(1.0, 0.0, 0.0, 1.0) + tc.xyxy;
    var a = vec4<f32>(0.0);
    a.x = lin(tex_b, offset.xy).a;
    a.y = lin(tex_b, offset.zw).g;
    let wz = lin(tex_b, tc).xz;
    a.w = wz.x;
    a.z = wz.y;
    if dot(a, vec4<f32>(1.0, 1.0, 1.0, 1.0)) < 1e-5 {
        return lin(tex_a, tc);
    }
    let h = max(a.x, a.z) > max(a.y, a.w);
    var blending_offset = vec4<f32>(0.0, a.y, 0.0, a.w);
    var blending_weight = a.yw;
    if h {
        blending_offset = vec4<f32>(a.x, 0.0, a.z, 0.0);
        blending_weight = a.xz;
    }
    blending_weight = blending_weight / dot(blending_weight, vec2<f32>(1.0, 1.0));
    let blending_coord = blending_offset * vec4<f32>(rt.xy, -rt.xy) + tc.xyxy;
    var color = blending_weight.x * lin(tex_a, blending_coord.xy);
    color = color + blending_weight.y * lin(tex_a, blending_coord.zw);
    return color;
}
