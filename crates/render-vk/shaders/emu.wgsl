// The uber shader of the fixed-function emulator (VK6): vertex colour (or the current colour) x texture unit 0 x texture unit 1 (the lightmap),
// alpha test, fog linear / exp / exp2 (distance along the view axis, or radial from the eye). One pipeline layout for every draw:
//   set 0: the uniform block (dynamic offset) - projection, modelview, the two texture matrices, fog parameters
//   set 1: texture unit 0 (image + sampler; a 1x1 white texture when GL_TEXTURE_2D is off)
//   set 2: texture unit 1 (the same)
// push constants: the current colour and texture coordinates, the flag word, the alpha reference.
// Positions leave the vertex stage in GL clip space with z remapped to reverse-Z ((w - z) / 2: a nearer fragment is larger); the
// viewport has a negative height, which flips y back to GL's orientation (build.rs writes the SPIR-V without naga's y flip).

struct Ub {
    proj: mat4x4<f32>,
    mv: mat4x4<f32>,
    tex0: mat4x4<f32>,
    tex1: mat4x4<f32>,
    fog_color: vec4<f32>,
    // start, end, density, 1 / (end - start)
    fog: vec4<f32>,
}

struct Pc {
    color: vec4<f32>,
    uv0: vec2<f32>,
    uv1: vec2<f32>,
    flags: u32,
    alpha_ref: f32,
}

@group(0) @binding(0) var<uniform> ub: Ub;
var<immediate> pc: Pc;
@group(1) @binding(0) var t0: texture_2d<f32>;
@group(1) @binding(1) var s0: sampler;
@group(2) @binding(0) var t1: texture_2d<f32>;
@group(2) @binding(1) var s1: sampler;

// flag word (draw.rs / state.rs keep the same values)
const FLAG_RADIAL: u32 = 4u;
const FLAG_VERTEX_COLOR: u32 = 64u;
const FLAG_VERTEX_UV0: u32 = 128u;
const FLAG_VERTEX_UV1: u32 = 256u;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv0: vec2<f32>,
    @location(2) uv1: vec2<f32>,
    @location(3) fog_dist: f32,
}

fn project_uv(m: mat4x4<f32>, uv: vec2<f32>) -> vec2<f32> {
    let t = m * vec4<f32>(uv, 0.0, 1.0);
    let w = select(1.0, t.w, t.w != 0.0);
    return t.xy / w;
}

@vertex
fn vs_main(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) normal: vec4<f32>,
    @location(4) light: vec2<i32>,
) -> VsOut {
    var o: VsOut;
    let eye = ub.mv * vec4<f32>(pos, 1.0);
    var clip = ub.proj * eye;
    clip.z = (clip.w - clip.z) * 0.5;
    o.pos = clip;
    // (the normal is read so that the attribute is part of the interface; lighting is VK7)
    o.color = select(pc.color, color, (pc.flags & FLAG_VERTEX_COLOR) != 0u) + normal * 0.0;
    o.uv0 = project_uv(ub.tex0, select(pc.uv0, uv, (pc.flags & FLAG_VERTEX_UV0) != 0u));
    o.uv1 = project_uv(ub.tex1, select(pc.uv1, vec2<f32>(light), (pc.flags & FLAG_VERTEX_UV1) != 0u));
    o.fog_dist = select(abs(eye.z), length(eye.xyz), (pc.flags & FLAG_RADIAL) != 0u);
    return o;
}

fn fog_factor(mode: u32, d: f32) -> f32 {
    var f = 1.0;
    if mode == 1u {
        f = (ub.fog.y - d) * ub.fog.w;
    } else if mode == 2u {
        f = exp(-ub.fog.z * d);
    } else if mode == 3u {
        let x = ub.fog.z * d;
        f = exp(-(x * x));
    }
    return clamp(f, 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var c = in.color;
    c = c * textureSampleLevel(t0, s0, in.uv0, 0.0);
    c = c * textureSampleLevel(t1, s1, in.uv1, 0.0);
    // alpha test (0: off or GL_ALWAYS)
    let af = (pc.flags >> 3u) & 7u;
    var keep = true;
    if af == 1u {
        keep = false;
    } else if af == 2u {
        keep = c.a < pc.alpha_ref;
    } else if af == 3u {
        keep = c.a == pc.alpha_ref;
    } else if af == 4u {
        keep = c.a <= pc.alpha_ref;
    } else if af == 5u {
        keep = c.a > pc.alpha_ref;
    } else if af == 6u {
        keep = c.a != pc.alpha_ref;
    } else if af == 7u {
        keep = c.a >= pc.alpha_ref;
    }
    if !keep {
        discard;
    }
    let f = fog_factor(pc.flags & 3u, in.fog_dist);
    return vec4<f32>(mix(ub.fog_color.rgb, c.rgb, f), c.a);
}
