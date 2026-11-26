// The uber shader of the fixed-function emulator (VK6, completed in VK7): vertex colour (or the current colour), lit by the fixed-function
// lighting model when GL_LIGHTING is on, x texture unit 0 (with its texture matrix and, for the end portal, glTexGen) x texture unit 1 (the
// lightmap, through its texture matrix), alpha test, fog linear / exp / exp2 (distance along the view axis, or radial from the eye).
// One pipeline layout for every draw:
//   set 0: the uniform block (dynamic offset) - projection, modelview, the two texture matrices, fog, lighting, texgen planes
//   set 1: texture unit 0 (image + sampler; a 1x1 white texture when GL_TEXTURE_2D is off)
//   set 2: texture unit 1 (the same)
//   set 3: the entity instances (a storage buffer; only `vs_inst` reads it, at `instance_index`)
//   set 4: (modern tier only, `emu_bindless.wgsl`) the bindless texture and sampler arrays of the entity batches
// push constants: the current colour, texture coordinates and normal, the flag word, the alpha reference.
// Positions leave the vertex stage in GL clip space with z remapped to reverse-Z ((w - z) / 2: a nearer fragment is larger); the
// viewport has a negative height, which flips y back to GL's orientation (build.rs writes the SPIR-V without naga's y flip).
// The lighting and texgen code repeats `emu/lighting.rs` (`shade`, `TexGen`) line by line.

struct Ub {
    proj: mat4x4<f32>,
    mv: mat4x4<f32>,
    tex0: mat4x4<f32>,
    tex1: mat4x4<f32>,
    fog_color: vec4<f32>,
    // start, end, density, 1 / (end - start)
    fog: vec4<f32>,
    // the rows of the inverse of the modelview's 3x3 (the normal matrix); nrm0.w is the GL_RESCALE_NORMAL factor
    nrm0: vec4<f32>,
    nrm1: vec4<f32>,
    nrm2: vec4<f32>,
    // model ambient + the ambient of the lights that are on
    lit_amb: vec4<f32>,
    mat_amb: vec4<f32>,
    mat_dif: vec4<f32>,
    mat_emis: vec4<f32>,
    // eye-space position (w = 0: a direction) and diffuse colour of lights 0 and 1 (diffuse zero when the light is off)
    light0_pos: vec4<f32>,
    light0_dif: vec4<f32>,
    light1_pos: vec4<f32>,
    light1_dif: vec4<f32>,
    tg_obj: array<vec4<f32>, 4>,
    tg_eye: array<vec4<f32>, 4>,
    // the custom fog curve's 16 points (x, y, x, y per vec4), used with FLAG_FOG_CURVE (VK-FOG)
    fog_curve: array<vec4<f32>, 8>,
    // ATM-4 (the biome atmosphere's Full fog, `parts/atmos.wgsl`): the haze block, written only while GL_FOG is on; zeros (density 0) = the output is what it was without it
    atm: Atmos,
}

//#include "parts/atmos.wgsl"

struct Pc {
    color: vec4<f32>,
    uv0: vec2<f32>,
    uv1: vec2<f32>,
    normal: vec4<f32>,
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
const FLAG_VERTEX_NORMAL: u32 = 512u;
const FLAG_LIGHTING: u32 = 1024u;
const FLAG_CM_AMBIENT: u32 = 2048u;
const FLAG_CM_DIFFUSE: u32 = 4096u;
const FLAG_CM_EMISSION: u32 = 8192u;
const FLAG_NORMALIZE: u32 = 16384u;
const FLAG_RESCALE: u32 = 32768u;
// bits 16..19: texgen on for S, T, R, Q; bits 20..23: eye-linear (else object-linear)
const FLAG_TEXGEN: u32 = 65536u;
const FLAG_TEXGEN_EYE: u32 = 1048576u;
const FLAG_SOLID: u32 = 16777216u;
// bit 25: with fog mode 1 (linear), the fog amount is the custom curve's at distance / end (VK-FOG)
const FLAG_FOG_CURVE: u32 = 33554432u;

// bit 26: the fragment stage tests colour x texture 0 alpha before it samples the lightmap (PERF-RAIN; set only with the alpha test GREATER / GEQUAL)
const FLAG_EARLY_ALPHA: u32 = 67108864u;
// bit 31: HDR (docs/extensions/hdr/PLAN.md): a light source's draw in the RGBA16F frame: its colour (clamped to 0..1) times HDR_EMISSIVE, above
// paper white. Never set while the frame is the 8-bit one (the client sets it only with the HDR frame).
const FLAG_HDR_EMISSIVE: u32 = 2147483648u;
const HDR_EMISSIVE: f32 = 2.0;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    // (centroid, F2: a multisampled pixel's centre can lie outside the primitive, and the extrapolated coordinate would read the neighbouring
    // sprite of an atlas; with one sample per pixel the centroid is the pixel centre: no change)
    @location(0) @interpolate(perspective, centroid) color: vec4<f32>,
    // (s, t, r, q) after the texture matrix: divided by q per fragment
    @location(1) @interpolate(perspective, centroid) uv0: vec4<f32>,
    @location(2) @interpolate(perspective, centroid) uv1: vec4<f32>,
    @location(3) @interpolate(perspective, centroid) fog_dist: f32,
    // ATM-4: the camera-relative position in world axes (the haze's ray); zero while the haze is off, where nothing reads it
    @location(4) @interpolate(perspective) atm_rel: vec3<f32>,
}

// the unit vector from the vertex to a light (a direction when w = 0)
fn light_dir(pos: vec4<f32>, eye: vec4<f32>) -> vec3<f32> {
    var v = pos.xyz;
    if pos.w != 0.0 {
        v = pos.xyz - eye.xyz;
    }
    let l = length(v);
    if l > 0.0 {
        v = v / l;
    }
    return v;
}

// fixed-function lighting of one vertex: emission + model ambient x ambient + the lights' ambient and diffuse; one side, no specular
fn lit(base: vec4<f32>, n_obj: vec3<f32>, eye: vec4<f32>, nrm0: vec4<f32>, nrm1: vec4<f32>, nrm2: vec4<f32>) -> vec4<f32> {
    var n = nrm0.xyz * n_obj.x + nrm1.xyz * n_obj.y + nrm2.xyz * n_obj.z;
    if (pc.flags & FLAG_NORMALIZE) != 0u {
        let l = length(n);
        if l > 0.0 {
            n = n / l;
        }
    } else if (pc.flags & FLAG_RESCALE) != 0u {
        n = n * nrm0.w;
    }
    var amb = ub.mat_amb;
    if (pc.flags & FLAG_CM_AMBIENT) != 0u {
        amb = base;
    }
    var dif = ub.mat_dif;
    if (pc.flags & FLAG_CM_DIFFUSE) != 0u {
        dif = base;
    }
    var emis = ub.mat_emis;
    if (pc.flags & FLAG_CM_EMISSION) != 0u {
        emis = base;
    }
    var c = emis.rgb + ub.lit_amb.rgb * amb.rgb;
    c = c + max(dot(n, light_dir(ub.light0_pos, eye)), 0.0) * ub.light0_dif.rgb * dif.rgb;
    c = c + max(dot(n, light_dir(ub.light1_pos, eye)), 0.0) * ub.light1_dif.rgb * dif.rgb;
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(dif.a, 0.0, 1.0));
}

// glTexGen of unit 0: the coordinates that are generated come from a plane dotted with the object or the eye coordinates
fn texgen(tc: vec4<f32>, obj: vec4<f32>, eye: vec4<f32>) -> vec4<f32> {
    var r = tc;
    for (var i = 0u; i < 4u; i = i + 1u) {
        if (pc.flags & (FLAG_TEXGEN << i)) != 0u {
            if (pc.flags & (FLAG_TEXGEN_EYE << i)) != 0u {
                r[i] = dot(ub.tg_eye[i], eye);
            } else {
                r[i] = dot(ub.tg_obj[i], obj);
            }
        }
    }
    return r;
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
    let obj = vec4<f32>(pos, 1.0);
    let eye = ub.mv * obj;
    var clip = ub.proj * eye;
    clip.z = reverse_z_depth(ub.proj, eye, clip);
    o.pos = clip;
    var base = pc.color;
    if (pc.flags & FLAG_VERTEX_COLOR) != 0u {
        base = color;
    }
    if (pc.flags & FLAG_LIGHTING) != 0u {
        var n = pc.normal.xyz;
        if (pc.flags & FLAG_VERTEX_NORMAL) != 0u {
            n = normal.xyz;
        }
        base = lit(base, n, eye, ub.nrm0, ub.nrm1, ub.nrm2);
    }
    o.color = base;
    var st = pc.uv0;
    if (pc.flags & FLAG_VERTEX_UV0) != 0u {
        st = uv;
    }
    o.uv0 = ub.tex0 * texgen(vec4<f32>(st, 0.0, 1.0), obj, eye);
    var lm = pc.uv1;
    if (pc.flags & FLAG_VERTEX_UV1) != 0u {
        lm = vec2<f32>(light);
    }
    o.uv1 = ub.tex1 * vec4<f32>(lm, 0.0, 1.0);
    o.fog_dist = select(abs(eye.z), length(eye.xyz), (pc.flags & FLAG_RADIAL) != 0u);
    if (ub.atm.haze.w > 0.0) {
        o.atm_rel = atmos_rel(ub.atm, eye.xyz);
    }
    return o;
}

// The cached fancy clouds (SOD-20, `emu/cloud.rs`). The mesh is the clouds' 64 cells with the scroll left out; the vertex stage adds it with the
// float operations of `renderFancyClouds`, in its order (an add or a subtract per step, so there is no product for the driver to fuse into a sum):
//   position  x = ((cell - scroll x) + offset) [+ 1.0 - eps], z likewise, y = camera height [+ 4.0 [- eps]]
//   texture   u = (cell + offset) * 0.00390625 [made on the CPU, in the mesh] + the integer part of the scroll
// The vertex carries: pos.x / pos.z the cell's corner, pos.y the kind (y kind + 3 * x kind + 6 * z kind), light the offsets inside the cell, uv the
// products. The draw's constants (push.rs of the emulator, `cloud::push`) are the scroll: normal.xyz = (scroll x, scroll z, camera height),
// uv0 = the integer part of the scroll. The colour is the second stream (bound at location 2 by the pipeline). The rest of the stage is `vs_main`'s.
const CLOUD_EPS: f32 = 0.0009765625;

@vertex
fn vs_cloud(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) normal: vec4<f32>,
    @location(4) light: vec2<i32>,
) -> VsOut {
    let code = u32(pos.y);
    let yk = code % 3u;
    let xk = (code / 3u) % 2u;
    let zk = code / 6u;
    var x = (pos.x - pc.normal.x) + f32(light.x);
    if xk == 1u {
        x = (x + 1.0) - CLOUD_EPS;
    }
    var z = (pos.z - pc.normal.y) + f32(light.y);
    if zk == 1u {
        z = (z + 1.0) - CLOUD_EPS;
    }
    var y = pc.normal.z;
    if yk >= 1u {
        y = y + 4.0;
    }
    if yk == 2u {
        y = y - CLOUD_EPS;
    }
    var o: VsOut;
    let obj = vec4<f32>(x, y, z, 1.0);
    let eye = ub.mv * obj;
    var clip = ub.proj * eye;
    clip.z = reverse_z_depth(ub.proj, eye, clip);
    o.pos = clip;
    var base = pc.color;
    if (pc.flags & FLAG_VERTEX_COLOR) != 0u {
        base = color;
    }
    o.color = base;
    let st = vec2<f32>(uv.x + pc.uv0.x, uv.y + pc.uv0.y);
    o.uv0 = ub.tex0 * texgen(vec4<f32>(st, 0.0, 1.0), obj, eye);
    o.uv1 = ub.tex1 * vec4<f32>(pc.uv1, 0.0, 1.0);
    o.fog_dist = select(abs(eye.z), length(eye.xyz), (pc.flags & FLAG_RADIAL) != 0u);
    if (ub.atm.haze.w > 0.0) {
        o.atm_rel = atmos_rel(ub.atm, eye.xyz);
    }
    return o;
}

// One model part of an entity (N1): the part's mesh (tesselator vertices: position, texture coordinates, normal), drawn once per instance.
// The instance carries what changes from part to part under the same state: the modelview (3 rows; the game's modelview is affine), the
// normal matrix (rows of the inverse of its 3x3, the GL_RESCALE_NORMAL factor in n0.w), the current colour and the lightmap coordinate.
// Everything else (projection, texture matrices, fog, lights, flags) is the batch's: the same block and push constants as `vs_main`.
struct Inst {
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
    n0: vec4<f32>,
    n1: vec4<f32>,
    n2: vec4<f32>,
    color: vec4<f32>,
    uv1: vec4<f32>,
}

@group(3) @binding(0) var<storage, read> insts: array<Inst>;

@vertex
fn vs_inst(
    @builtin(instance_index) ii: u32,
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(3) normal: vec4<f32>,
) -> VsOut {
    return inst_vertex(ii, pos, uv, normal);
}

fn inst_vertex(ii: u32, pos: vec3<f32>, uv: vec2<f32>, normal: vec4<f32>) -> VsOut {
    let inst = insts[ii];
    var o: VsOut;
    let obj = vec4<f32>(pos, 1.0);
    let eye = vec4<f32>(dot(inst.m0, obj), dot(inst.m1, obj), dot(inst.m2, obj), 1.0);
    var clip = ub.proj * eye;
    clip.z = reverse_z_depth(ub.proj, eye, clip);
    o.pos = clip;
    var base = inst.color;
    if (pc.flags & FLAG_LIGHTING) != 0u {
        var n = pc.normal.xyz;
        if (pc.flags & FLAG_VERTEX_NORMAL) != 0u {
            n = normal.xyz;
        }
        base = lit(base, n, eye, inst.n0, inst.n1, inst.n2);
    }
    o.color = base;
    var st = pc.uv0;
    if (pc.flags & FLAG_VERTEX_UV0) != 0u {
        st = uv;
    }
    o.uv0 = ub.tex0 * texgen(vec4<f32>(st, 0.0, 1.0), obj, eye);
    o.uv1 = ub.tex1 * vec4<f32>(inst.uv1.xy, 0.0, 1.0);
    o.fog_dist = select(abs(eye.z), length(eye.xyz), (pc.flags & FLAG_RADIAL) != 0u);
    if (ub.atm.haze.w > 0.0) {
        o.atm_rel = atmos_rel(ub.atm, eye.xyz);
    }
    return o;
}

// The custom fog curve (VK-FOG, not vanilla; render-vk/src/fog_curve.rs `Curve::amount` is this loop): the fog amount at x = distance / far,
// piecewise linear through the 16 packed points (x, y), the last real point repeated after the real ones.
fn fog_curve_pt(i: u32) -> vec2<f32> {
    let v = ub.fog_curve[i / 2u];
    return select(v.xy, v.zw, (i & 1u) == 1u);
}

fn fog_curve_amount(x: f32) -> f32 {
    // binary search over the 16 points (4 steps instead of a walk over 15 segments): the last point whose x is <= `x`, the same segment the
    // old loop ended on (the points after the real ones repeat the last, so the search may stop on a padding point: then both ends are the last point)
    var lo = 0u;
    if fog_curve_pt(8u).x <= x { lo = 8u; }
    if fog_curve_pt(lo + 4u).x <= x { lo = lo + 4u; }
    if fog_curve_pt(lo + 2u).x <= x { lo = lo + 2u; }
    if fog_curve_pt(lo + 1u).x <= x { lo = lo + 1u; }
    let a = fog_curve_pt(lo);
    if x < a.x || lo == 15u {
        return a.y;
    }
    let b = fog_curve_pt(lo + 1u);
    if b.x > a.x {
        let t = clamp((x - a.x) / (b.x - a.x), 0.0, 1.0);
        return a.y * (1.0 - t) + b.y * t;
    }
    return a.y;
}

fn fog_factor(mode: u32, d: f32) -> f32 {
    var f = 1.0;
    if mode == 1u && (pc.flags & FLAG_FOG_CURVE) != 0u {
        f = 1.0 - fog_curve_amount(d / ub.fog.y);
    } else if mode == 1u {
        f = (ub.fog.y - d) * ub.fog.w;
    } else if mode == 2u {
        f = exp(-ub.fog.z * d);
    } else if mode == 3u {
        let x = ub.fog.z * d;
        f = exp(-(x * x));
    }
    return clamp(f, 0.0, 1.0);
}

fn project(t: vec4<f32>) -> vec2<f32> {
    return t.xy / select(1.0, t.w, t.w != 0.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // the logic-op passes: plain white, written through the colour mask and blend of the pass
    if (pc.flags & FLAG_SOLID) != 0u {
        return vec4<f32>(1.0);
    }
    var c = in.color;
    c = c * textureSampleLevel(t0, s0, project(in.uv0), 0.0);
    early_alpha(c.a);
    c = c * textureSampleLevel(t1, s1, project(in.uv1), 0.0);
    return finish(c, in.fog_dist, in.atm_rel, in.pos.xy);
}

// The alpha test GREATER / GEQUAL keeps the larger alphas, and the lightmap's alpha is in [0, 1] (an unorm texel, filtered), so the final alpha
// (c.a times it) never exceeds `a0` by more than rounding: a fragment whose `a0` is below the reference by more than that margin fails the test
// whatever the lightmap holds, and its lookup can be skipped. (`a0 >= 0` keeps the product from rising: a negative alpha times [0, 1] is larger.)
fn early_alpha(a0: f32) {
    if (pc.flags & FLAG_EARLY_ALPHA) != 0u && a0 >= 0.0 && a0 < pc.alpha_ref - abs(pc.alpha_ref) * 0.001 {
        discard;
    }
}

// what follows the texture lookups: alpha test, then fog (shared by the bindless entry point of `emu_bindless.wgsl`)
// (ATM-4: `atm_rel` and `px` are the haze's ray and the pixel: the biome atmosphere is applied first, then the game's fog)
fn finish(c: vec4<f32>, fog_dist: f32, atm_rel: vec3<f32>, px: vec2<f32>) -> vec4<f32> {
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
    var rgb = c.rgb;
    if (pc.flags & FLAG_HDR_EMISSIVE) != 0u {
        rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * HDR_EMISSIVE;
    }
    if (ub.atm.haze.w > 0.0) {
        rgb = atmos_apply(ub.atm, atm_rel, px, rgb);
    }
    let f = fog_factor(pc.flags & 3u, fog_dist);
    return vec4<f32>(mix(ub.fog_color.rgb, rgb, f), c.a);
}

// ---- MSAA (F2b; not vanilla, only a pipeline drawn into a multisampled target uses these entry points) ----
// The alpha test of a cut-out texture (an item's sprite, a pane, a tool in the hand) is run once per SAMPLE, as `fs_ms` of terrain.wgsl does for the
// terrain: the texture is read at the place of each sample, the samples that pass form the `sample_mask` (the rasteriser ANDs it with the triangle's
// coverage), so a texel edge gets the partial pixels a polygon edge gets. The sample count comes in bits 27..30 of the flag word (0 = no per-sample
// test: the draw is the single-sample draw with a full mask), set by `FrameState::bind_push`; the test applies to the alpha test GREATER / GEQUAL only.
struct MsOut {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) mask: u32,
}

// The standard sample locations of Vulkan as offsets from the pixel centre (see terrain.wgsl).
fn sample_offset(n: u32, i: u32) -> vec2<f32> {
    var p = vec2<f32>(0.0);
    if n == 2u {
        var t = array<vec2<f32>, 2>(vec2<f32>(4.0, 4.0), vec2<f32>(12.0, 12.0));
        p = t[i];
    } else if n == 4u {
        var t = array<vec2<f32>, 4>(vec2<f32>(6.0, 2.0), vec2<f32>(14.0, 6.0), vec2<f32>(2.0, 10.0), vec2<f32>(10.0, 14.0));
        p = t[i];
    } else {
        var t = array<vec2<f32>, 8>(
            vec2<f32>(9.0, 5.0), vec2<f32>(7.0, 11.0), vec2<f32>(13.0, 9.0), vec2<f32>(5.0, 3.0),
            vec2<f32>(3.0, 13.0), vec2<f32>(1.0, 7.0), vec2<f32>(11.0, 15.0), vec2<f32>(15.0, 1.0),
        );
        p = t[i];
    }
    return (p - vec2<f32>(8.0)) * (1.0 / 16.0);
}

// The sample count of the per-sample alpha test of this draw, 0 when the draw has none.
fn ms_count() -> u32 {
    let af = (pc.flags >> 3u) & 7u;
    let n = (pc.flags >> 27u) & 15u;
    if n >= 2u && (af == 5u || af == 7u) {
        return n;
    }
    return 0u;
}

// Whether the alpha test GREATER / GEQUAL of the draw keeps `a`.
fn ms_keeps(a: f32) -> bool {
    if ((pc.flags >> 3u) & 7u) == 7u {
        return a >= pc.alpha_ref;
    }
    return a > pc.alpha_ref;
}

// A quad whose alpha is 1 all over needs no extra lookups (the gradients of `c.a` are taken where every fragment of the quad still runs).
fn ms_flat(a: f32) -> bool {
    return a > 0.999 && abs(dpdx(a)) + abs(dpdy(a)) < 0.001;
}

@fragment
fn fs_main_ms(in: VsOut) -> MsOut {
    if (pc.flags & FLAG_SOLID) != 0u {
        return MsOut(vec4<f32>(1.0), 0xFFFFFFFFu);
    }
    let p = project(in.uv0);
    let gx = dpdx(p);
    let gy = dpdy(p);
    let lm = textureSampleLevel(t1, s1, project(in.uv1), 0.0);
    let c = in.color * textureSampleLevel(t0, s0, p, 0.0) * lm;
    let flat_a = ms_flat(c.a);
    var mask = 0xFFFFFFFFu;
    var pick = c;
    let n = ms_count();
    if n != 0u && !flat_a {
        mask = 0u;
        var passed = ms_keeps(c.a);
        for (var i = 0u; i < n; i = i + 1u) {
            let o = sample_offset(n, i);
            let ti = in.color * textureSampleLevel(t0, s0, p + gx * o.x + gy * o.y, 0.0) * lm;
            if ms_keeps(ti.a) {
                mask = mask | (1u << i);
                if !passed {
                    pick = ti;
                    passed = true;
                }
            }
        }
        if mask == 0u {
            discard;
        }
    }
    return MsOut(finish(pick, in.fog_dist, in.atm_rel, in.pos.xy), mask);
}
