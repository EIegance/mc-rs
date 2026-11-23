// VK12 native particles: one instanced draw per texture run, six vertices per particle (two triangles over the quad's four corners).
// The vertex shader builds the camera-facing quad from the instance (vanilla's Particle.render corners), the lightmap colour (the 16 x 16
// lightmap, bilinear like the fixed-function unit-1 lookup, one lookup per particle) and the fog coordinate. The fragment shader is the
// fixed-function pipeline of the particle pass: texture * vertex colour * lightmap, alpha test GREATER 1/255, fog, SRC_ALPHA blending.
// Matrices are OpenGL's (column major, clip z in -w..w); the clip z is turned into the pass' reverse-Z depth (1 near, 0 far), and the
// pipeline's negative viewport height flips y. Layout of `Frame` = `FrameState::uniform_bytes` in src/particles/data.rs.

struct Frame {
    modelview: mat4x4<f32>,
    projection: mat4x4<f32>,
    fog_color: vec4<f32>,
    // mode (0 off, 1 linear, 2 exp, 3 exp2, 4 curve: the amount at coordinate / end from `curve`), start, end, density
    fog: vec4<f32>,
    // dx, dy, dz, forwards
    view_a: vec4<f32>,
    // sideways
    view_b: vec4<f32>,
    // x: radial fog, y: the lightmap coordinate of a particle without its own
    misc: vec4<u32>,
    // the lightmap, ARGB, index = sky * 16 + block
    lightmap: array<vec4<u32>, 64>,
    // the custom fog curve's 16 points (x, y, x, y per vec4), used with fog mode 4
    curve: array<vec4<f32>, 8>,
    // ATM-4 (the biome atmosphere's Full fog, `parts/atmos.wgsl`): the haze block; zeros (density 0) = the shader's output is exactly what it was without it
    atm: Atmos,
}

//#include "parts/atmos.wgsl"

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Inst {
    @location(0) pos: vec3<f32>,
    @location(1) size: f32,
    // uA, uB, vA, vB
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) light: u32,
    @location(5) flags: u32,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    // (centroid, F2: the sprite's uv stays inside the sprite in a multisampled target)
    @location(0) @interpolate(perspective, centroid) uv: vec2<f32>,
    @location(1) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(2) @interpolate(perspective, centroid) fog_coord: f32,
    // ATM-2: 1 for an additive instance (flags bit 3): its fog fades it out instead of mixing in the fog colour
    @location(3) @interpolate(flat) additive: u32,
    // ATM-4: the camera-relative position in world axes (the haze's ray); zero while the haze is off, where nothing reads it
    @location(4) atm_rel: vec3<f32>,
}

fn lm_texel(x: u32, y: u32) -> vec3<f32> {
    let idx = y * 16u + x;
    let px = frame.lightmap[idx / 4u][idx % 4u];
    return vec3<f32>(f32((px >> 16u) & 255u), f32((px >> 8u) & 255u), f32(px & 255u)) / 255.0;
}

// The fixed-function lookup: coordinate (block, sky) -> texture matrix (c + 8) / 256 -> texel units (c / 16), linear filtering, clamped.
fn lightmap_color(light: u32) -> vec3<f32> {
    let fx = clamp(f32(light & 65535u) / 16.0, 0.0, 15.0);
    let fy = clamp(f32(light >> 16u) / 16.0, 0.0, 15.0);
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, 15u);
    let y1 = min(y0 + 1u, 15u);
    let tx = fx - floor(fx);
    let ty = fy - floor(fy);
    let top = mix(lm_texel(x0, y0), lm_texel(x1, y0), tx);
    let bottom = mix(lm_texel(x0, y1), lm_texel(x1, y1), tx);
    return mix(top, bottom, ty);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Inst) -> VsOut {
    var corner_of = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let i = corner_of[vi];
    let h = inst.size;
    var world: vec3<f32>;
    var uv: vec2<f32>;
    if ((inst.flags & 1u) == 0u) {
        // a billboard: vanilla's four corners, (-dx - fw, -dy, -dz - sw) (-dx + fw, +dy, -dz + sw) (+dx + fw, +dy, +dz + sw) (+dx - fw, -dy, +dz - sw)
        var s = array<f32, 4>(-1.0, -1.0, 1.0, 1.0);
        var t = array<f32, 4>(-1.0, 1.0, 1.0, -1.0);
        let dx = frame.view_a.x;
        let dy = frame.view_a.y;
        let dz = frame.view_a.z;
        let fw = frame.view_a.w;
        let sw = frame.view_b.x;
        var sv = s[i];
        var tv = t[i];
        if ((inst.flags & 4u) != 0u) {
            // ATM-2: turned in the billboard plane by the angle of flags bits 16..31 (65536 steps of a full turn); vanilla particles never set the bit
            let ang = f32(inst.flags >> 16u) * (6.283185307179586 / 65536.0);
            let cs = cos(ang);
            let sn = sin(ang);
            let s2 = sv * cs - tv * sn;
            tv = sv * sn + tv * cs;
            sv = s2;
        }
        world = vec3<f32>(
            inst.pos.x + sv * dx * h + tv * fw * h,
            inst.pos.y + tv * dy * h,
            inst.pos.z + sv * dz * h + tv * sw * h,
        );
        var us = array<f32, 4>(inst.uv.x, inst.uv.x, inst.uv.y, inst.uv.y);
        var vs = array<f32, 4>(inst.uv.w, inst.uv.z, inst.uv.z, inst.uv.w);
        uv = vec2<f32>(us[i], vs[i]);
    } else {
        // the flat footprint: (x - h, z + h) (x + h, z + h) (x + h, z - h) (x - h, z - h)
        var gx = array<f32, 4>(-1.0, 1.0, 1.0, -1.0);
        var gz = array<f32, 4>(1.0, 1.0, -1.0, -1.0);
        world = vec3<f32>(inst.pos.x + gx[i] * h, inst.pos.y, inst.pos.z + gz[i] * h);
        var us = array<f32, 4>(inst.uv.x, inst.uv.y, inst.uv.y, inst.uv.x);
        var vs = array<f32, 4>(inst.uv.w, inst.uv.w, inst.uv.z, inst.uv.z);
        uv = vec2<f32>(us[i], vs[i]);
    }
    let eye = frame.modelview * vec4<f32>(world, 1.0);
    let c = frame.projection * eye;
    var light = frame.misc.y;
    if ((inst.flags & 2u) != 0u) {
        light = inst.light;
    }
    var out: VsOut;
    // OpenGL clip space -> reverse-Z: depth = (1 - ndc_z) / 2. ATM-5: the World Studio's buffer is forward-Z (flag misc.z): depth = (1 + ndc_z) / 2
    var cz = reverse_z_depth(frame.projection, eye, c);
    if (frame.misc.z != 0u) {
        cz = (c.z + c.w) * 0.5;
    }
    out.clip = vec4<f32>(c.x, c.y, cz, c.w);
    out.uv = uv;
    out.color = vec4<f32>(inst.color.rgb * lightmap_color(light), inst.color.a);
    out.additive = (inst.flags >> 3u) & 1u;
    if (frame.atm.haze.w > 0.0) {
        out.atm_rel = atmos_rel(frame.atm, eye.xyz);
    }
    if (frame.misc.x != 0u) {
        out.fog_coord = length(eye.xyz);
    } else {
        out.fog_coord = abs(eye.z);
    }
    return out;
}


// The custom fog curve (VK-FOG, not vanilla; render-vk/src/fog_curve.rs `Curve::amount` is this loop): the fog amount at x = distance / far,
// piecewise linear through the 16 packed points (x, y), the last real point repeated after the real ones.
fn curve_pt(i: u32) -> vec2<f32> {
    let v = frame.curve[i / 2u];
    return select(v.xy, v.zw, (i & 1u) == 1u);
}

fn fog_curve_amount(x: f32) -> f32 {
    // binary search over the 16 points (4 steps instead of a walk over 15 segments): the last point whose x is <= `x`, the same segment the
    // old loop ended on (the points after the real ones repeat the last, so the search may stop on a padding point: then both ends are the last point)
    var lo = 0u;
    if curve_pt(8u).x <= x { lo = 8u; }
    if curve_pt(lo + 4u).x <= x { lo = lo + 4u; }
    if curve_pt(lo + 2u).x <= x { lo = lo + 2u; }
    if curve_pt(lo + 1u).x <= x { lo = lo + 1u; }
    let a = curve_pt(lo);
    if x < a.x || lo == 15u {
        return a.y;
    }
    let b = curve_pt(lo + 1u);
    if b.x > a.x {
        let t = clamp((x - a.x) / (b.x - a.x), 0.0, 1.0);
        return a.y * (1.0 - t) + b.y * t;
    }
    return a.y;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let t = textureSampleLevel(tex, samp, in.uv, 0.0);
    var col = t * in.color;
    // glAlphaFunc(GL_GREATER, 0.003921569)
    if (col.a <= 0.003921569) {
        discard;
    }
    // ATM-4: the haze before the game's own fog. An additive sprite adds light, so the haze only dims it (it must not add the haze colour); every other
    // particle blends toward the haze colour like terrain does. The Deep's dust is fogged like any particle.
    if (frame.atm.haze.w > 0.0) {
        if (in.additive != 0u) {
            col = vec4<f32>(col.rgb * atmos_t(frame.atm, in.atm_rel), col.a);
        } else {
            col = vec4<f32>(atmos_apply(frame.atm, in.atm_rel, in.clip.xy, col.rgb), col.a);
        }
    }
    let mode = u32(frame.fog.x + 0.5);
    var f = 1.0;
    if (mode == 1u) {
        f = clamp((frame.fog.z - in.fog_coord) / (frame.fog.z - frame.fog.y), 0.0, 1.0);
    } else if (mode == 2u) {
        f = clamp(exp(-frame.fog.w * in.fog_coord), 0.0, 1.0);
    } else if (mode == 3u) {
        let d = frame.fog.w * in.fog_coord;
        f = clamp(exp(-d * d), 0.0, 1.0);
    } else if (mode == 4u) {
        f = clamp(1.0 - fog_curve_amount(in.fog_coord / frame.fog.z), 0.0, 1.0);
    }
    if (in.additive != 0u) {
        return vec4<f32>(col.rgb * f, col.a);
    }
    return vec4<f32>(mix(frame.fog_color.rgb, col.rgb, f), col.a);
}
