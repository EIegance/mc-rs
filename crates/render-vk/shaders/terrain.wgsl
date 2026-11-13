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
    // the palette vertex's palette (SOD-5): per layer the word offset in `palette`, with bit 31 set for a layer in the raw form; 0 in the 28-byte vertex mode
    pal0: u32,
    pal1: u32,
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
    // FADE-IN (`chunk_fade_in`, not vanilla): y = the fade time in seconds (0 = off, the shader's output is then exactly what it was without it), z = the
    // terrain clock now (the clock `SectionEntry.first_drawn` is on), w = 1 for the blended (translucent) colour pass, whose alpha is scaled by the fade;
    // 0 for every other pass, whose fragments are dithered away in proportion to the fade (see `fade_cut`)
    aa: vec4<f32>,
    // the render origins' block x and z of the lowest one (VKDIFF, see `vs_main`), then per render origin the translation of model-view * T(origin - camera)
    grp: vec4<i32>,
    t1: array<vec4<f32>, 25>,
    // GFXFIX-3 (dynamic lights, not vanilla): the number of lights (x; 0 = none, the shader's output is then exactly what it was without them) and the lights,
    // camera-relative xyz and the level in w (the lightmap's 0..15 units; a light reaches `level` blocks)
    dyn_count: vec4<u32>,
    dyn_lights: array<vec4<f32>, 32>,
    // LIGHT-HELMET: per light its cone, the unit axis in xyz and the reach in w (w = 0: a point light, the loop below is then what it was)
    dyn_cones: array<vec4<f32>, 32>,
}

// LIGHT-HELMET (render-vk/src/terrain/dynlight.rs `cone_level` is this): the cone's peak level and the cosines where its angular falloff ends (32 degrees) and
// is full (11 degrees)
const CONE_PEAK: f32 = 15.0;
const CONE_COS_OUTER: f32 = 0.8480481;
const CONE_COS_INNER: f32 = 0.9816272;

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
@group(0) @binding(2) var light_tex: texture_2d<f32>;
@group(0) @binding(3) var light_sampler: sampler;
@group(0) @binding(4) var<storage, read> table: array<SectionEntry>;
@group(0) @binding(5) var<uniform> pass_u: Pass;
// SOD-5: the distinct f32 values of the sections' layers (x, y, z, u, v of the palette vertex), bit-exact the mesher's own
@group(0) @binding(6) var<storage, read> palette: array<f32>;
// GFXFIX-3: per section-table slot the lights whose sphere touches the section (bit i = light i); read only when `dyn_count.x` is not 0
@group(0) @binding(7) var<storage, read> dyn_mask: array<u32>;
// SHINE: the atlas' emissive mask, one byte per texel with its mip levels: the texels that stay bright in the dark. Read only while `pass_u.dyn_count.y` (the glow in
// per cent) is not 0; the shader's output is then exactly what it was without it.
@group(0) @binding(8) var emis_tex: texture_2d<f32>;
@group(0) @binding(9) var emis_sampler: sampler;

struct VertexIn {
    @builtin(instance_index) section: u32,
    // x, y, z in blocks relative to the section's origin
    @location(0) pos: vec3<f32>,
    // block light, sky light
    @location(1) light: vec2<u32>,
    // u, v of the atlas, the mesher's own floats
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    // (centroid, F2: in a multisampled target the pixel centre can lie outside the triangle, and an extrapolated uv would read the neighbouring
    // sprite of the atlas (a seam line along the edges of a face); the centroid of the covered samples is always inside. With one sample per
    // pixel the centroid is the pixel centre: no change)
    @location(0) @interpolate(perspective, centroid) uv: vec2<f32>,
    @location(1) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(2) @interpolate(perspective, centroid) light: vec2<f32>,
    // the fog distance: |z| of the eye position, or its length with radial fog, made per vertex and interpolated (the fixed function's fog coordinate)
    @location(3) @interpolate(perspective, centroid) fog_dist: f32,
    // FADE-IN: the section's opacity, 0 = see-through, 1 = shown (flat: the section's); 1 while the fade is off
    @location(4) @interpolate(flat) fade: f32,
    // the uv at the pixel centre (not the centroid): the screen-space gradients of the atlas lookups come from it. In a multisampled target the centroid
    // uv of a pixel that is only partly covered jumps to the covered samples, and its derivatives with it (a different level and footprint along the edges of a face).
    @location(5) @interpolate(perspective) uv_px: vec2<f32>,
}

// ILLUM-EDGES: what the vertex shader of the LIT pipeline variants hands over, the outputs of `VertexOut` (the same locations) and, for the light worked out per
// pixel (`dyn_light`), the fragment's position relative to the camera and the dynamic lights that touch its section (bit i = light i; flat; 0 = none). The plain
// variants (no light in the frame: the common case) have neither, so nobody pays for the extra interpolants.
struct VertexOutL {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(perspective, centroid) uv: vec2<f32>,
    @location(1) @interpolate(perspective, centroid) color: vec4<f32>,
    @location(2) @interpolate(perspective, centroid) light: vec2<f32>,
    @location(3) @interpolate(perspective, centroid) fog_dist: f32,
    @location(4) @interpolate(flat) fade: f32,
    @location(5) @interpolate(perspective, centroid) rel: vec3<f32>,
    @location(6) @interpolate(flat) dyn_mask: u32,
    // the uv at the pixel centre, for the gradients (see `VertexOut`)
    @location(7) @interpolate(perspective) uv_px: vec2<f32>,
}

// row . t + w, summed left to right as the original's matrix product does (`s += a * b`); build.rs decorates the sums and products
// `NoContraction`, so the driver does not fuse them
fn fold(r: vec4<f32>, t: vec3<f32>) -> f32 {
    return (r.x * t.x) + (r.y * t.y) + (r.z * t.z) + r.w;
}

// The palette vertex (SOD-5): five u16 indices into the layer's palette instead of the five floats, the rest as in `VertexIn`.
struct PaletteIn {
    @builtin(instance_index) section: u32,
    // the palette indices of x, y, z, u
    @location(0) xyzu: vec4<u32>,
    // the palette index of v
    @location(1) v: u32,
    @location(2) light: vec2<u32>,
    @location(3) color: vec4<f32>,
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    return place(v.section, v.pos, v.uv, v.color, v.light);
}

struct Decoded {
    pos: vec3<f32>,
    uv: vec2<f32>,
}

fn pal_decode(v: PaletteIn) -> Decoded {
    let e = table[v.section];
    // the layer of the pass (`grp.z`, set by the CPU): its palette
    var base = e.pal0;
    if pass_u.grp.z == 1 {
        base = e.pal1;
    }
    var d: Decoded;
    if (base & 0x80000000u) == 0u {
        d.pos = vec3<f32>(palette[base + v.xyzu.x], palette[base + v.xyzu.y], palette[base + v.xyzu.z]);
        d.uv = vec2<f32>(palette[base + v.xyzu.w], palette[base + v.v]);
    } else {
        // the raw form: the vertex's number is in the first two slots, its five values are in the palette unshared
        let at = (base & 0x7fffffffu) + (v.xyzu.x | (v.xyzu.y << 16u)) * 5u;
        d.pos = vec3<f32>(palette[at], palette[at + 1u], palette[at + 2u]);
        d.uv = vec2<f32>(palette[at + 3u], palette[at + 4u]);
    }
    return d;
}

@vertex
fn vs_pal(v: PaletteIn) -> VertexOut {
    let d = pal_decode(v);
    return place(v.section, d.pos, d.uv, v.color, v.light);
}

// ILLUM-EDGES: the lit variant of a vertex shader: its position relative to the camera and the section's light mask on top of the plain output.
fn lit_out(o: VertexOut, section: u32, local: vec3<f32>) -> VertexOutL {
    let e = table[section];
    let origin = vec3<i32>(e.ox, e.oy, e.oz);
    let m = dyn_mask[section];
    var rel = vec3<f32>(0.0);
    if m != 0u {
        rel = (vec3<f32>(origin - pass_u.cam_floor.xyz) + local) - pass_u.cam_frac.xyz;
    }
    return VertexOutL(o.clip, o.uv, o.color, o.light, o.fog_dist, o.fade, rel, m, o.uv_px);
}

@vertex
fn vs_main_l(v: VertexIn) -> VertexOutL {
    return lit_out(place(v.section, v.pos, v.uv, v.color, v.light), v.section, v.pos);
}

@vertex
fn vs_pal_l(v: PaletteIn) -> VertexOutL {
    let d = pal_decode(v);
    return lit_out(place(v.section, d.pos, d.uv, v.color, v.light), v.section, d.pos);
}

fn place(section: u32, local_in: vec3<f32>, uv: vec2<f32>, color: vec4<f32>, light: vec2<u32>) -> VertexOut {
    let e = table[section];
    let origin = vec3<i32>(e.ox, e.oy, e.oz);
    var out: VertexOut;
    var local = local_in;
    out.fade = 1.0;
    if pass_u.aa.y > 0.0 {
        // FADE-IN: a smoothstep of the time since the section was first made drawable; the slide lowers the section by what is left of it
        var p = clamp((pass_u.aa.z - e.first_drawn) / pass_u.aa.y, 0.0, 1.0);
        if pass_u.aa.z <= -1.0 {
            // (a test hook, `Terrain::set_fade_hold`: every section is held at the progress -1 - z, for the screenshots of a mid-fade)
            p = clamp(-1.0 - pass_u.aa.z, 0.0, 1.0);
        }
        out.fade = p * p * (3.0 - 2.0 * p);
    }
    if pass_u.cam_floor.w == 1 {
        // The original's chain of f32 operations (VKDIFF), the same sums in the same order as the GL matrix stack: the render origin's translation
        // (ChunkRenderer.render), the section's (RenderChunk.glTranslate: origin & 1023), the display list's scale by 1.000001 about the centre
        // (T(-8) S T(8)); then eye = M * v and clip = P * eye with the depth turned around for reverse-Z.
        let r0 = vec4<f32>(pass_u.mv0.xyz, 0.0);
        let r1 = vec4<f32>(pass_u.mv1.xyz, 0.0);
        let r2 = vec4<f32>(pass_u.mv2.xyz, 0.0);
        let cell = vec2<i32>(((origin.x & -1024) - pass_u.grp.x) >> 10u, ((origin.z & -1024) - pass_u.grp.y) >> 10u);
        var t1 = vec3<f32>(0.0);
        if all(cell >= vec2<i32>(0)) && all(cell < vec2<i32>(5)) {
            t1 = pass_u.t1[u32(cell.y * 5 + cell.x)].xyz;
        } else {
            // beyond the table (a render distance over 1000 blocks): the group translation from the camera in f32
            let tg = vec3<f32>(f32(origin.x & -1024) - f32(pass_u.cam_floor.x) - pass_u.cam_frac.x, -(f32(pass_u.cam_floor.y) + pass_u.cam_frac.y), f32(origin.z & -1024) - f32(pass_u.cam_floor.z) - pass_u.cam_frac.z);
            t1 = vec3<f32>(fold(pass_u.mv0, tg), fold(pass_u.mv1, tg), fold(pass_u.mv2, tg));
        }
        let ts = vec3<f32>(f32(origin.x & 1023), f32(origin.y), f32(origin.z & 1023));
        let t2 = vec3<f32>(fold(vec4<f32>(r0.xyz, t1.x), ts), fold(vec4<f32>(r1.xyz, t1.y), ts), fold(vec4<f32>(r2.xyz, t1.z), ts));
        let m8 = vec3<f32>(-8.0);
        let t3 = vec3<f32>(fold(vec4<f32>(r0.xyz, t2.x), m8), fold(vec4<f32>(r1.xyz, t2.y), m8), fold(vec4<f32>(r2.xyz, t2.z), m8));
        let s = 1.000001;
        let q0 = r0.xyz * s;
        let q1 = r1.xyz * s;
        let q2 = r2.xyz * s;
        let p8 = vec3<f32>(8.0);
        let t5 = vec3<f32>(fold(vec4<f32>(q0, t3.x), p8), fold(vec4<f32>(q1, t3.y), p8), fold(vec4<f32>(q2, t3.z), p8));
        let m = mat4x4<f32>(
            vec4<f32>(q0.x, q1.x, q2.x, 0.0),
            vec4<f32>(q0.y, q1.y, q2.y, 0.0),
            vec4<f32>(q0.z, q1.z, q2.z, 0.0),
            vec4<f32>(t5, 1.0));
        let eye4 = m * vec4<f32>(local, 1.0);
        var clip = pass_u.mvp * eye4;
        clip.z = reverse_z_depth(pass_u.mvp, eye4, clip);
        out.clip = clip;
        out.fog_dist = select(abs(eye4.z), length(eye4.xyz), pass_u.misc.y > 0.5);
    } else if pass_u.cam_floor.w == 2 {
        // Watertight seams (`vk_watertight_seams`, not vanilla): the position relative to the camera depends only on the vertex's absolute place.
        // `origin - cam_floor` and the section-local integer corners are exact in f32 and so is their sum, so two sections' vertices at the same
        // corner are bit-identical and the rasteriser leaves no crack between them (the original's per-section matrices, and the 1.000001 scale
        // that overlaps neighbours, are left out). The combined projection * model-view is in `mvp`.
        let rel = (vec3<f32>(origin - pass_u.cam_floor.xyz) + local) - pass_u.cam_frac.xyz;
        let p = vec4<f32>(rel, 1.0);
        out.clip = pass_u.mvp * p;
        let eye = vec3<f32>(dot(pass_u.mv0, p), dot(pass_u.mv1, p), dot(pass_u.mv2, p));
        out.fog_dist = select(abs(eye.z), length(eye), pass_u.misc.y > 0.5);
    } else {
        // the section's display list scaled by 1.000001 about its centre (RenderChunk.glTranslate)
        let scaled = (local - vec3<f32>(8.0)) * 1.000001 + vec3<f32>(8.0);
        // origin - camera: an exact integer difference minus the camera's fraction
        let rel = vec3<f32>(origin - pass_u.cam_floor.xyz) - pass_u.cam_frac.xyz + scaled;
        let p = vec4<f32>(rel, 1.0);
        out.clip = pass_u.mvp * p;
        let eye = vec3<f32>(dot(pass_u.mv0, p), dot(pass_u.mv1, p), dot(pass_u.mv2, p));
        out.fog_dist = select(abs(eye.z), length(eye), pass_u.misc.y > 0.5);
    }
    out.uv = uv;
    out.uv_px = uv;
    out.color = color;
    out.light = vec2<f32>(light);
    return out;
}

// GFXFIX-3 (render-vk/src/terrain/dynlight.rs `shader_level` is this loop), ILLUM-EDGES: the fragment's block light raised to `(level - distance) * 16` of the
// nearest-brightest light of its section's mask, in the lightmap's 0..240 units, so a dynamic light never darkens anything. The distance is measured at the
// pixel (the position `rel` is interpolated perspective-correct, camera-relative), euclidean, with no occlusion. No derivatives: the caller may be in a branch.
fn dyn_light(f: VertexOutL) -> vec2<f32> {
    let m = f.dyn_mask;
    if m == 0u {
        return f.light;
    }
    var d = 0.0;
    // (the set bits only: bit i = light i, and only lights of this frame have a bit)
    var bits = m;
    while bits != 0u {
        let i = firstTrailingBit(bits);
        bits = bits & (bits - 1u);
        {
            let l = pass_u.dyn_lights[i];
            let v = f.rel - l.xyz;
            // (squared distances first: the root is taken only where a light or its cone can reach, which most pixels of a touched section are out of)
            let d2 = dot(v, v);
            if d2 < l.w * l.w {
                d = max(d, l.w - sqrt(d2));
            }
            let c = pass_u.dyn_cones[i];
            if c.w > 0.0 && d2 < c.w * c.w {
                // inside the cone's 32 degrees: cos > COS_OUTER, i.e. dot > 0 and dot^2 > COS_OUTER^2 * d2 (smoothstep is 0 outside it)
                let dt = dot(v, c.xyz);
                if dt > 0.0 && dt * dt > CONE_COS_OUTER * CONE_COS_OUTER * d2 {
                    let dist = sqrt(d2);
                    let t = dist / c.w;
                    d = max(d, CONE_PEAK * (1.0 - t * t) * smoothstep(CONE_COS_OUTER, CONE_COS_INNER, dt / dist));
                }
            }
        }
    }
    return vec2<f32>(max(f.light.x, d * 16.0), f.light.y);
}

// FADE-IN: the 8x8 ordered-dither threshold of a pixel, in (0, 1) (the Bayer matrix: the lowest bit of each coordinate gives the most significant bits).
fn bayer8(p: vec2<u32>) -> f32 {
    var v = 0u;
    for (var i = 0u; i < 3u; i = i + 1u) {
        let xb = (p.x >> i) & 1u;
        let yb = (p.y >> i) & 1u;
        v = (v << 2u) | (((xb ^ yb) << 1u) | yb);
    }
    return (f32(v) + 0.5) * (1.0 / 64.0);
}

// FADE-IN: true when the fragment of a fading section is dithered away. The section is as opaque as `fade` says: the share of the pixels kept is the
// fade, the rest show whatever is behind (nothing is blended, so the order the sections are drawn in does not matter and the colours are untouched).
// The blended pass (aa.w = 1) is not cut: its alpha is scaled instead.
fn fade_cut(fade: f32, frag: vec2<f32>) -> bool {
    if pass_u.aa.y <= 0.0 || pass_u.aa.w > 0.5 || fade >= 1.0 {
        return false;
    }
    return fade <= bayer8(vec2<u32>(frag));
}

// The custom fog curve (VK-FOG, not vanilla; render-vk/src/fog_curve.rs `Curve::amount` is this loop): the fog amount at x = distance / far,
// piecewise linear through the 16 packed points (x, y), the last real point repeated after the real ones.
fn curve_pt(i: u32) -> vec2<f32> {
    let v = pass_u.curve[i / 2u];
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

// The atlas colour. Without mip levels (`misc.w` = 0, the default and vanilla) it is level 0 under the nearest sampler, as always. With them
// (F5, `mipmap_levels`) the sampler picks the level from the screen-space gradient of the uv, and the lookup is first moved into its tile far
// enough that the filter's footprint at the level in use (a texel of level l is 2^l atlas texels) never reads the neighbouring tile: at the
// tile's edge the colour is the edge texel's own, as if the tile were padded by replication. The tiles are a grid of `misc.z` texels from the
// atlas' origin, except the few bigger sprites the uniform lists. The gradients are those of the unclamped uv.
//
// Anisotropic filtering (`anisotropic`, `cam_frac.w` = the most taps, 0 or 1 = off) is done here and not by the sampler: the hardware spreads
// its taps along the long axis of the pixel's footprint by as much as the footprint is long, far beyond the margin one clamp of the centre can
// keep inside the tile, so the neighbouring sprite showed as a line along the edges of planks, water and the like (worse the higher the level).
// Here every tap is kept inside the tile on its own (wrapped round into the sprite when it is beyond it, then clamped to the margin), so the
// neighbouring sprite is never read. The taps follow the
// GL_EXT_texture_filter_anisotropic rules: N = min(ceil(Pmax / Pmin), max) equal taps spread along the long axis, each read at level
// log2(Pmax / N) (trilinear; magnification stays nearest).
fn tile_clamp(px: vec2<f32>, origin: vec2<f32>, edge: f32, m: f32) -> vec2<f32> {
    // (a margin of half the tile or more pins the lookup to the middle)
    let k = min(m, 0.5 * edge);
    return clamp(px, origin + vec2<f32>(k), origin + vec2<f32>(edge - k));
}

// `cutout` (the alpha-tested passes, `fs_main`): the taps average the colours of the texels that are there (weighted by their alpha) but the alpha, which the
// alpha test cuts the shape with, is the plain mip chain's, exactly what `anisotropic` off would have drawn. Averaged along the long axis, the alpha of a cut-out
// (the glints of a glass pane, the blades of grass, a torch's stick) passes the test (> 0.1) at a tenth of the taps and smears the sprite into lines and halos
// (and, at a seam between connected glass blocks, a dotted line of black pixels). The pass does not blend, so the shape is the test's, not the average's.
fn atlas_color_g(uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>, cutout: bool) -> vec4<f32> {
    let levels = pass_u.misc.w;
    if levels < 0.5 {
        return textureSampleLevel(atlas, atlas_sampler, uv, 0.0);
    }
    let tile = pass_u.misc.z;
    let max_taps = min(pass_u.cam_frac.w, 16.0);
    if tile < 0.5 && max_taps < 1.5 {
        return textureSampleGrad(atlas, atlas_sampler, uv, gx, gy);
    }
    let size = vec2<f32>(textureDimensions(atlas, 0));
    let px = uv * size;
    let ax = gx * size;
    let ay = gy * size;
    // the plain chain's lookup (taps = 1, the level of the longer edge vector)
    let plain_lod = clamp(log2(max(max(length(ax), length(ay)), 1.0e-6)), 0.0, levels - 1.0);
    // the footprint of the pixel in atlas texels is the parallelogram of `ax` and `ay`: its long and short axes are the singular values of [ax ay] (the
    // lengths of the two vectors alone would take a sliver, both vectors long and nearly parallel, for a square and blur it)
    var major = ax;
    var pmax = max(length(ax), length(ay));
    var pmin = min(length(ax), length(ay));
    var taps = 1.0;
    if max_taps > 1.5 {
        let kxx = ax.x * ax.x + ay.x * ay.x;
        let kyy = ax.y * ax.y + ay.y * ay.y;
        let kxy = ax.x * ax.y + ay.x * ay.y;
        let half = 0.5 * (kxx + kyy);
        let disc = sqrt(0.25 * (kxx - kyy) * (kxx - kyy) + kxy * kxy);
        let l1 = half + disc;
        let c1 = vec2<f32>(l1 - kyy, kxy);
        let c2 = vec2<f32>(kxy, l1 - kxx);
        var dir = vec2<f32>(1.0, 0.0);
        if dot(c1, c1) >= dot(c2, c2) && dot(c1, c1) > 0.0 {
            dir = normalize(c1);
        } else if dot(c2, c2) > 0.0 {
            dir = normalize(c2);
        }
        pmax = sqrt(l1);
        pmin = sqrt(max(half - disc, 0.0));
        major = dir * pmax;
        // (the ratio rounded up, but a footprint that is square to within 15 % takes one tap: two taps for a ratio of 1.01 cost twice the reads for nothing)
        taps = clamp(ceil(pmax / max(pmin, 1.0e-6) - 0.15), 1.0, max_taps);
    }
    var origin = vec2<f32>(0.0);
    var edge = 0.0;
    if tile > 0.5 {
        origin = floor(px / tile) * tile;
        edge = tile;
        for (var i = 0u; i < 8u; i = i + 1u) {
            let b = pass_u.big[i];
            if b.z > 0.5 && all(px >= b.xy) && all(px < b.xy + vec2<f32>(b.z)) {
                origin = b.xy;
                edge = b.z;
            }
        }
    }
    if cutout && max_taps > 1.5 {
        // the cut-out's shape (and, where the footprint is not elongated, all of its colour) is the plain chain's
        let plain = read_taps(px, ax, 1.0, plain_lod, size, tile, origin, edge, false);
        if taps < 1.5 {
            return plain;
        }
        let lod = clamp(log2(max(max(pmax / taps, pmin), 1.0e-6)), 0.0, levels - 1.0);
        let rgb = read_taps(px, major, taps, lod, size, tile, origin, edge, true);
        return vec4<f32>(rgb.rgb, plain.a);
    }
    // the level read (the plain chain's log2 of the long axis, lower with taps; never below the short axis: with `taps` rounded up the long axis over the taps
    // can fall under it (a ratio of 1.01 gives two taps) and the short axis would be read at half its size, aliasing into lines that crawl in motion)
    let lod = clamp(log2(max(max(pmax / taps, pmin), 1.0e-6)), 0.0, levels - 1.0);
    return read_taps(px, major, taps, lod, size, tile, origin, edge, false);
}

// `taps` equal lookups along `major` (atlas texels) round `px`, each kept inside its sprite, at level `lod`: their mean, or with `by_alpha` the mean of the
// colours weighted by the alpha of each (the alpha channel is then the mean alpha).
//
// Between two levels (a fractional `lod`) the two levels are read apart, each with the margin of its OWN texel size, and mixed here (what the sampler's
// trilinear filter does, the same eight texels). One lookup for both levels had to keep the coarser level's margin, and the finer level was then read
// that far inside the sprite: at the border of a sprite the colour of the first texels was replaced by one from further in (a band of one flat colour
// along every block edge that changed with the distance: a thin line on a wall in motion), and a cut-out's transparent border row (the cactus' top and
// bottom, a pane's edge) read as the opaque texel inside it, so the rim of the sprite showed where the original discards it.
fn tap_level(at: vec2<f32>, size: vec2<f32>, tile: f32, origin: vec2<f32>, edge: f32, level: f32, minified: bool) -> vec4<f32> {
    var p = at;
    if tile > 0.5 {
        // (the half footprint of the bilinear filter at this level, in atlas texels)
        p = tile_clamp(at, origin, edge, 0.5 * exp2(level));
    }
    // (an explicit level 0 is read magnified, nearest; between levels 0 and 1 the minification filter, linear, is meant: a lod a hair above 0)
    return textureSampleLevel(atlas, atlas_sampler, p / size, select(level, max(level, 0.001), minified));
}

fn read_taps(px: vec2<f32>, major: vec2<f32>, taps: f32, lod: f32, size: vec2<f32>, tile: f32, origin: vec2<f32>, edge: f32, by_alpha: bool) -> vec4<f32> {
    let fine = floor(lod);
    let mixed = lod - fine;
    var sum = vec4<f32>(0.0);
    var weighted = vec3<f32>(0.0);
    let n = u32(taps);
    for (var i = 0u; i < n; i = i + 1u) {
        var at = px + major * ((f32(i) + 0.5) / taps - 0.5);
        if tile > 0.5 {
            // (a tap beyond the sprite wraps round into it, as the next block of the same sprite would show, then keeps the margin; only a footprint
            // longer than the sprite gets there, and clamping those taps to its edge texels instead would weigh the edge columns by the overshoot)
            let rel = at - origin;
            at = origin + rel - edge * floor(rel / edge);
        }
        var c: vec4<f32>;
        let coarse = select(fine, fine + 1.0, mixed > 0.004);
        if tile > 0.5 && any(tile_clamp(at, origin, edge, 0.5 * exp2(coarse)) != at) {
            // the coarser level's margin moves the point: the levels are read apart (the finer one is moved less)
            c = tap_level(at, size, tile, origin, edge, fine, mixed > 0.0);
            if mixed > 0.004 {
                c = mix(c, tap_level(at, size, tile, origin, edge, fine + 1.0, true), mixed);
            }
        } else {
            // inside both margins nothing is moved: the sampler's own trilinear read is the same result in one instruction
            c = textureSampleLevel(atlas, atlas_sampler, at / size, lod);
        }
        sum = sum + c;
        weighted = weighted + c.rgb * c.a;
    }
    if by_alpha && sum.a > 1.0e-4 {
        return vec4<f32>(weighted / sum.a, sum.a / taps);
    }
    return sum / taps;
}

// The atlas colour with the gradients taken here (the caller is in uniform control flow).
fn atlas_color(uv: vec2<f32>, uv_px: vec2<f32>, cutout: bool) -> vec4<f32> {
    return atlas_color_g(uv, dpdx(uv_px), dpdy(uv_px), cutout);
}

// SHINE: the lightmap colour with the emissive texels raised towards full light: `lm` blended to white by the mask at the texel, scaled by the glow. The mask's level
// follows the screen size of the texel (the same footprint the atlas is read at), so a speck of glow does not flicker at a distance. The caller is in uniform
// control flow (the glow is a pass constant).
fn glowed(lm: vec4<f32>, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(emis_tex, 0));
    let foot = max(length(gx * size), length(gy * size));
    let top = f32(max(pass_u.dyn_count.z, 1u) - 1u);
    let lod = clamp(log2(max(foot, 1.0)), 0.0, min(top, 3.0));
    let m = textureSampleLevel(emis_tex, emis_sampler, uv, lod).r * (f32(pass_u.dyn_count.y) * 0.01);
    return vec4<f32>(mix(lm.rgb, vec3<f32>(1.0), m), lm.a);
}

fn main_frag(f: VertexOut, light: vec2<f32>) -> vec4<f32> {
    let t = atlas_color(f.uv, f.uv_px, true);
    // the lightmap: the texture matrix of GameRenderer.enableLightMap, (coordinate + 8) / 256
    var lm = textureSampleLevel(light_tex, light_sampler, (light + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0);
    if pass_u.dyn_count.y != 0u {
        lm = glowed(lm, f.uv, dpdx(f.uv_px), dpdy(f.uv_px));
    }
    let c = t * f.color * lm;
    if (c.a <= pass_u.misc.x) {
        discard;
    }
    if fade_cut(f.fade, f.clip.xy) {
        discard;
    }
    return shade(f, c);
}

struct MsOut {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) mask: u32,
}

// The standard sample locations of Vulkan (the table of "Multisampling" in the spec, the origin at the pixel's upper left, in 1/16 pixel),
// as offsets from the pixel centre. The sample with index i of a pixel is at SAMPLE_POS[n][i], n = 2, 4, 8 samples.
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

// The cut-out layer drawn into a multisampled target (F2, MSAA): the alpha test is run once per SAMPLE, not once per pixel. The texture is read at the
// place of each sample (the pixel centre's uv moved by the screen-space gradients, so every lookup goes through `atlas_color_g` and stays inside its
// sprite like the anisotropic taps do) and the samples that pass form the `sample_mask`, which the rasteriser ANDs with the triangle's coverage: a
// texel edge (a leaf's, a pane's, a flower's) gets the same partial pixels a polygon edge gets, with no dithering and no change of the colours. The
// pixel's colour is the centre's where it passes, else that of the first sample that does, so the colour of a transparent texel never shows. A quad
// whose alpha is 1 all over (most terrain) skips the extra lookups. `aa.x` is the sample count (2, 4 or 8).
fn ms_frag(f: VertexOut, light: vec2<f32>) -> MsOut {
    // (the gradients are taken here, where every fragment of the quad is still running: the lookups below are in a branch)
    let gx = dpdx(f.uv_px);
    let gy = dpdy(f.uv_px);
    let t = atlas_color_g(f.uv, gx, gy, true);
    var lm = textureSampleLevel(light_tex, light_sampler, (light + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0);
    if pass_u.dyn_count.y != 0u {
        lm = glowed(lm, f.uv, gx, gy);
    }
    let c = t * f.color * lm;
    let flat_alpha = abs(dpdx(c.a)) + abs(dpdy(c.a));
    let ref_a = pass_u.misc.x;
    let n = u32(pass_u.aa.x + 0.5);
    var mask = 0xFFFFFFFFu;
    var pick = c;
    if !(c.a > 0.999 && flat_alpha < 0.001) {
        mask = 0u;
        var passed = c.a > ref_a;
        for (var i = 0u; i < n; i = i + 1u) {
            let o = sample_offset(n, i);
            let ti = atlas_color_g(f.uv + gx * o.x + gy * o.y, gx, gy, true) * f.color * lm;
            if ti.a > ref_a {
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
    if pass_u.aa.y > 0.0 && pass_u.aa.w < 0.5 && f.fade < 1.0 {
        // FADE-IN: the samples kept are the fade's share, which ones depends on the pixel (stratified thresholds, the pixel's dither offset)
        let d = bayer8(vec2<u32>(f.clip.xy));
        var keep = 0u;
        for (var i = 0u; i < n; i = i + 1u) {
            if f.fade > fract(d + (f32(i) + 0.5) / f32(n)) {
                keep = keep | (1u << i);
            }
        }
        mask = mask & keep;
        if mask == 0u {
            discard;
        }
    }
    return MsOut(shade(f, pick), mask);
}

// The same without the alpha test (SOD-10): the solid quads' pass. The meshing workers only send a quad here when its texels, its vertex colours and
// the lightmap make `c.a` 1.0 at every sample (terrain/solid.rs), so `discard` could never run; without it a GPU may test and write depth before
// the shader (early-Z).
fn solid_frag(f: VertexOut, light: vec2<f32>) -> vec4<f32> {
    let t = atlas_color(f.uv, f.uv_px, false);
    var lm = textureSampleLevel(light_tex, light_sampler, (light + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0);
    if pass_u.dyn_count.y != 0u {
        lm = glowed(lm, f.uv, dpdx(f.uv_px), dpdy(f.uv_px));
    }
    return shade(f, t * f.color * lm);
}

// The solid quads' pass while a section fades (FADE-IN): the same with the dither's `discard`, a separate entry point so the pass without the fade keeps
// the early-Z of `fs_solid`.
fn solid_fade_frag(f: VertexOut, light: vec2<f32>) -> vec4<f32> {
    let t = atlas_color(f.uv, f.uv_px, false);
    var lm = textureSampleLevel(light_tex, light_sampler, (light + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0);
    if pass_u.dyn_count.y != 0u {
        lm = glowed(lm, f.uv, dpdx(f.uv_px), dpdy(f.uv_px));
    }
    if fade_cut(f.fade, f.clip.xy) {
        discard;
    }
    return shade(f, t * f.color * lm);
}

// The fragment entry points: the plain ones (the block light the vertices carry) and the lit ones (`_l`, the light worked out per pixel).
fn plain(l: VertexOutL) -> VertexOut {
    return VertexOut(l.clip, l.uv, l.color, l.light, l.fog_dist, l.fade, l.uv_px);
}

@fragment
fn fs_main(f: VertexOut) -> @location(0) vec4<f32> {
    return main_frag(f, f.light);
}

@fragment
fn fs_main_l(l: VertexOutL) -> @location(0) vec4<f32> {
    return main_frag(plain(l), dyn_light(l));
}

@fragment
fn fs_ms(f: VertexOut) -> MsOut {
    return ms_frag(f, f.light);
}

@fragment
fn fs_ms_l(l: VertexOutL) -> MsOut {
    return ms_frag(plain(l), dyn_light(l));
}

@fragment
fn fs_solid(f: VertexOut) -> @location(0) vec4<f32> {
    return solid_frag(f, f.light);
}

@fragment
fn fs_solid_l(l: VertexOutL) -> @location(0) vec4<f32> {
    return solid_frag(plain(l), dyn_light(l));
}

@fragment
fn fs_solid_fade(f: VertexOut) -> @location(0) vec4<f32> {
    return solid_fade_frag(f, f.light);
}

@fragment
fn fs_solid_fade_l(l: VertexOutL) -> @location(0) vec4<f32> {
    return solid_fade_frag(plain(l), dyn_light(l));
}

fn shade(f: VertexOut, c: vec4<f32>) -> vec4<f32> {
    let mode = pass_u.fog.w;
    let dist = f.fog_dist;
    var k = 1.0;
    if (mode > 3.5) {
        k = 1.0 - fog_curve_amount(dist / pass_u.fog.y);
    } else if (mode > 2.5) {
        let x = pass_u.fog.z * dist;
        k = exp(-(x * x));
    } else if (mode > 1.5) {
        k = exp(-pass_u.fog.z * dist);
    } else if (mode > 0.5) {
        k = (pass_u.fog.y - dist) * pass_u.fog_color.w;
    }
    k = clamp(k, 0.0, 1.0);
    if (mode < 0.5) {
        k = 1.0;
    }
    if pass_u.aa.y > 0.0 && pass_u.aa.w > 0.5 {
        // FADE-IN: the blended pass: the new section is as see-through as its fade says (the colour is untouched)
        return vec4<f32>(mix(pass_u.fog_color.rgb, c.rgb, k), c.a * f.fade);
    }
    return vec4<f32>(mix(pass_u.fog_color.rgb, c.rgb, k), c.a);
}
