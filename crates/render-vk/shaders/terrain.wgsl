// The terrain pass (VK9, docs/CLIENT_PERF_VULKAN.md D4): section-relative compact vertices, one section-table entry per draw (the
// instance index), the blocks atlas through the lightmap, the alpha test and the fixed-function fog of the GL look.
//
// Clip space is Vulkan's with reverse-Z depth (the CPU builds the matrix, terrain/pass.rs); the viewport has a negative height, so
// y is GL's. build.rs writes the SPIR-V without naga's y flip.

struct SectionEntry {
    ox: i32,
    oy: i32,
    oz: i32,
    lod: u32,
    first_drawn: f32,
    facing: u32,
    pad0: u32,
    pad1: u32,
}

struct Pass {
    mvp: mat4x4<f32>,
    mv0: vec4<f32>,
    mv1: vec4<f32>,
    mv2: vec4<f32>,
    cam_floor: vec4<i32>,
    cam_frac: vec4<f32>,
    fog_color: vec4<f32>,
    // start, end, density, mode (0 off, 1 linear, 2 exp, 3 exp2, 4 curve: the amount at dist / end from `curve`)
    fog: vec4<f32>,
    // alpha reference, radial fog, the atlas' tile edge in texels (0 = no clamp), the atlas image's mip levels (0 = level 0 only, as vanilla)
    misc: vec4<f32>,
    // the custom fog curve's 16 points (x, y, x, y per vec4), used with fog mode 4
    curve: array<vec4<f32>, 8>,
    // the atlas' sprites bigger than its tile: x, y, edge in texels (edge 0 = unused), see atlas_color
    big: array<vec4<f32>, 8>,
    // x = 1: the pass draws into multisampled targets and its fragments output alpha-to-coverage instead of discarding (F2, MSAA)
    aa: vec4<f32>,
}

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
@group(0) @binding(2) var light_tex: texture_2d<f32>;
@group(0) @binding(3) var light_sampler: sampler;
@group(0) @binding(4) var<storage, read> table: array<SectionEntry>;
@group(0) @binding(5) var<uniform> pass_u: Pass;

struct VertexIn {
    @builtin(instance_index) section: u32,
    // x, y, z in 1/1024 block (the fourth lane is the light bytes, unused here)
    @location(0) pos: vec4<i32>,
    // block light, sky light
    @location(1) light: vec2<u32>,
    // u, v in 1/65536 of the atlas
    @location(2) uv: vec2<u32>,
    @location(3) color: vec4<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) light: vec2<f32>,
    @location(3) eye: vec3<f32>,
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    let e = table[v.section];
    let origin = vec3<i32>(e.ox, e.oy, e.oz);
    let local = vec3<f32>(v.pos.xyz) * (1.0 / 1024.0);
    // the section's display list scaled by 1.000001 about its centre (RenderChunk.glTranslate)
    let scaled = (local - vec3<f32>(8.0)) * 1.000001 + vec3<f32>(8.0);
    // origin - camera: an exact integer difference minus the camera's fraction
    let rel = vec3<f32>(origin - pass_u.cam_floor.xyz) - pass_u.cam_frac.xyz + scaled;
    let p = vec4<f32>(rel, 1.0);
    var out: VertexOut;
    out.clip = pass_u.mvp * p;
    out.uv = vec2<f32>(v.uv) * (1.0 / 65536.0);
    out.color = v.color;
    out.light = vec2<f32>(v.light);
    out.eye = vec3<f32>(dot(pass_u.mv0, p), dot(pass_u.mv1, p), dot(pass_u.mv2, p));
    return out;
}


// The custom fog curve (VK-FOG, not vanilla; render-vk/src/fog_curve.rs `Curve::amount` is this loop): the fog amount at x = distance / far,
// piecewise linear through the 16 packed points (x, y), the last real point repeated after the real ones.
fn curve_pt(i: u32) -> vec2<f32> {
    let v = pass_u.curve[i / 2u];
    return select(v.xy, v.zw, (i & 1u) == 1u);
}

fn fog_curve_amount(x: f32) -> f32 {
    var y = curve_pt(0u).y;
    for (var i = 0u; i < 15u; i = i + 1u) {
        let a = curve_pt(i);
        let b = curve_pt(i + 1u);
        if x >= a.x && b.x > a.x {
            let t = clamp((x - a.x) / (b.x - a.x), 0.0, 1.0);
            y = a.y * (1.0 - t) + b.y * t;
        }
    }
    return y;
}

// The atlas colour. Without mip levels (`misc.w` = 0, the default and vanilla) it is level 0 under the nearest sampler, as always. With them
// (F5, `mipmap_levels`) the sampler picks the level from the screen-space gradient of the uv, and the lookup is first moved into its tile far
// enough that the filter's footprint at the level in use (a texel of level l is 2^l atlas texels) never reads the neighbouring tile: at the
// tile's edge the colour is the edge texel's own, as if the tile were padded by replication. The tiles are a grid of `misc.z` texels from the
// atlas' origin, except the few bigger sprites the uniform lists. The gradients are those of the unclamped uv.
fn atlas_color_g(uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    let levels = pass_u.misc.w;
    if levels < 0.5 {
        return textureSampleLevel(atlas, atlas_sampler, uv, 0.0);
    }
    var at = uv;
    let tile = pass_u.misc.z;
    if tile > 0.5 {
        let size = vec2<f32>(textureDimensions(atlas, 0));
        let px = uv * size;
        let rho = max(length(gx * size), length(gy * size));
        let l = clamp(ceil(log2(max(rho, 1.0))), 0.0, levels - 1.0);
        let m = 0.5 * exp2(l);
        var origin = floor(px / tile) * tile;
        var edge = tile;
        for (var i = 0u; i < 8u; i = i + 1u) {
            let b = pass_u.big[i];
            if b.z > 0.5 && all(px >= b.xy) && all(px < b.xy + vec2<f32>(b.z)) {
                origin = b.xy;
                edge = b.z;
            }
        }
        at = clamp(px, origin + vec2<f32>(m), origin + vec2<f32>(edge - m)) / size;
    }
    return textureSampleGrad(atlas, atlas_sampler, at, gx, gy);
}

@fragment
fn fs_main(f: VertexOut) -> @location(0) vec4<f32> {
    // (the gradients are taken here, where every fragment of the quad is still running: the lookups below may be in a branch)
    let gx = dpdx(f.uv);
    let gy = dpdy(f.uv);
    let t = atlas_color_g(f.uv, gx, gy);
    // the lightmap: the texture matrix of GameRenderer.enableLightMap, (coordinate + 8) / 256
    let lm = textureSampleLevel(light_tex, light_sampler, (f.light + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0);
    var c = t * f.color * lm;
    if pass_u.aa.x > 0.5 {
        let flat_alpha = abs(dpdx(c.a)) + abs(dpdy(c.a));
        // Alpha-to-coverage (F2): the alpha test is run at four places inside the pixel (a rotated grid) and the share that passes is the
        // fragment's alpha, which the multisampled target turns into a share of its samples. A cut-out's texel edges (leaves, grass, panes)
        // so get the soft edge a polygon edge gets; a quad whose alpha is 1 all over (most terrain) skips the extra lookups. The colour is
        // the pixel centre's where that passes, else that of the first tap that does, so the colour of a transparent texel never shows.
        let ref_a = pass_u.misc.x;
        var cov = 1.0;
        var pick = c;
        if !(c.a > 0.999 && flat_alpha < 0.001) {
            var offs = array<vec2<f32>, 4>(vec2<f32>(-0.375, -0.125), vec2<f32>(0.125, -0.375), vec2<f32>(0.375, 0.125), vec2<f32>(-0.125, 0.375));
            var passed = c.a > ref_a;
            var count = 0.0;
            for (var i = 0u; i < 4u; i = i + 1u) {
                let o = offs[i];
                let ti = atlas_color_g(f.uv + gx * o.x + gy * o.y, gx, gy) * f.color * lm;
                if ti.a > ref_a {
                    count = count + 1.0;
                    if !passed {
                        pick = ti;
                        passed = true;
                    }
                }
            }
            cov = count * 0.25;
        }
        if cov <= 0.0 {
            discard;
        }
        c = vec4<f32>(pick.rgb, cov);
    } else if (c.a <= pass_u.misc.x) {
        discard;
    }
    let mode = pass_u.fog.w;
    var dist = abs(f.eye.z);
    if (pass_u.misc.y > 0.5) {
        dist = length(f.eye);
    }
    var k = 1.0;
    if (mode > 3.5) {
        k = 1.0 - fog_curve_amount(dist / pass_u.fog.y);
    } else if (mode > 2.5) {
        let x = pass_u.fog.z * dist;
        k = exp(-(x * x));
    } else if (mode > 1.5) {
        k = exp(-pass_u.fog.z * dist);
    } else if (mode > 0.5) {
        k = (pass_u.fog.y - dist) / (pass_u.fog.y - pass_u.fog.x);
    }
    k = clamp(k, 0.0, 1.0);
    if (mode < 0.5) {
        k = 1.0;
    }
    return vec4<f32>(mix(pass_u.fog_color.rgb, c.rgb, k), c.a);
}
