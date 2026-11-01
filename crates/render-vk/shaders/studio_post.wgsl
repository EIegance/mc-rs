// The 3D view's finishing pass (ST-VK, port of the GL viewer's POST_FS): FXAA (the 5-tap edge search of FXAA 2.0 with 3.11's contrast early-out),
// the depth-edge outline, the colour grade and a light vignette. Reads the scene's colour and depth, writes the view's final image.

struct Post {
    // 1 / width, 1 / height, fxaa on, outline on
    a: vec4<f32>,
    // ortho, near, far, grade on
    b: vec4<f32>,
    // contrast, saturation, vignette, -
    c: vec4<f32>,
}

@group(0) @binding(0) var color: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var samp: sampler;
var<immediate> u: Post;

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

fn tap(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(color, samp, uv, 0.0).rgb;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn fxaa(uv: vec2<f32>) -> vec3<f32> {
    let texel = u.a.xy;
    let m = tap(uv);
    if (u.a.z < 0.5) {
        return m;
    }
    let nw = tap(uv + vec2<f32>(-1.0, -1.0) * texel);
    let ne = tap(uv + vec2<f32>(1.0, -1.0) * texel);
    let sw = tap(uv + vec2<f32>(-1.0, 1.0) * texel);
    let se = tap(uv + vec2<f32>(1.0, 1.0) * texel);
    let lm = luma(m);
    let lnw = luma(nw);
    let lne = luma(ne);
    let lsw = luma(sw);
    let lse = luma(se);
    let lmin = min(lm, min(min(lnw, lne), min(lsw, lse)));
    let lmax = max(lm, max(max(lnw, lne), max(lsw, lse)));
    if (lmax - lmin < max(0.0312, lmax * 0.125)) {
        return m;
    }
    var dir = vec2<f32>(-((lnw + lne) - (lsw + lse)), (lnw + lsw) - (lne + lse));
    let reduce = max((lnw + lne + lsw + lse) * (0.25 * 0.125), 1.0 / 128.0);
    let rcp = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * rcp, vec2<f32>(-8.0), vec2<f32>(8.0)) * texel;
    let a = 0.5 * (tap(uv + dir * (1.0 / 3.0 - 0.5)) + tap(uv + dir * (2.0 / 3.0 - 0.5)));
    let b = a * 0.5 + 0.25 * (tap(uv + dir * -0.5) + tap(uv + dir * 0.5));
    let lb = luma(b);
    if (lb < lmin || lb > lmax) {
        return a;
    }
    return b;
}

fn lin_depth(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(depth));
    let p = vec2<i32>(clamp(uv * dims, vec2<f32>(0.0), dims - vec2<f32>(1.0)));
    let d = textureLoad(depth, p, 0);
    let near = u.b.y;
    let far = u.b.z;
    if (u.b.x > 0.5) {
        return mix(near, far, d);
    }
    return near * far / (far - d * (far - near));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.pos.xy * u.a.xy;
    var rgb = fxaa(uv);
    let texel = u.a.xy;
    if (u.a.w > 0.5) {
        let c = lin_depth(uv);
        var thr = c * 0.06 + 0.4;
        if (u.b.x > 0.5) {
            thr = 3.0;
        }
        var e = 0.0;
        e = max(e, step(thr, lin_depth(uv + vec2<f32>(texel.x, 0.0)) - c));
        e = max(e, step(thr, lin_depth(uv - vec2<f32>(texel.x, 0.0)) - c));
        e = max(e, step(thr, lin_depth(uv + vec2<f32>(0.0, texel.y)) - c));
        e = max(e, step(thr, lin_depth(uv - vec2<f32>(0.0, texel.y)) - c));
        rgb = mix(rgb, rgb * 0.35, e);
    }
    if (u.b.w > 0.5) {
        rgb = (rgb - vec3<f32>(0.5)) * u.c.x + vec3<f32>(0.5);
        rgb = mix(vec3<f32>(luma(rgb)), rgb, u.c.y);
        let q = uv * 2.0 - vec2<f32>(1.0);
        rgb = rgb * (1.0 - u.c.z * dot(q, q) * 0.5);
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
