// The World Studio's far field (ST-VK): a clipmap heightfield drawn from two texture arrays (one layer per level: heights and top colours, uploaded
// by the CPU, which stays exact). Nothing is meshed: a level is a (size-1)^2 grid of quads made in the vertex shader from the vertex index. The hillshade
// comes from the height gradient in the fragment shader, the haze from the same fog colour as the near terrain. A level skips what the finer level (or the
// near terrain) already draws: its fragments inside that rectangle are discarded.

struct Globals {
    mvp: mat4x4<f32>,
    inv_mvp: mat4x4<f32>,
    planes: array<vec4<f32>, 6>,
    eye: vec4<f32>,
    fog: vec4<f32>,
    fog_color: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    misc: vec4<f32>,
    screen: vec4<f32>,
    counts: vec4<u32>,
}

struct Level {
    // render-space x, z of texel (0, 0); texel spacing in blocks; texels per side
    origin: vec4<f32>,
    // the rectangle the finer data covers (x0, z0, x1, z1) in render space: not drawn here
    hole: vec4<f32>,
}

struct FarU {
    levels: array<Level, 4>,
    // haze: start, end, strength, sun
    fog: vec4<f32>,
}

@group(0) @binding(0) var<uniform> g: Globals;

@group(1) @binding(0) var heights: texture_2d_array<f32>;
@group(1) @binding(1) var colors: texture_2d_array<f32>;
@group(1) @binding(2) var<uniform> far: FarU;

struct Pc {
    level: u32,
}

var<immediate> pc: Pc;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) texel: vec2<i32>,
}

const NO_DATA: f32 = -1000.0;

fn h_at(t: vec2<i32>, size: i32) -> f32 {
    let c = clamp(t, vec2<i32>(0), vec2<i32>(size - 1));
    return textureLoad(heights, c, i32(pc.level), 0).r;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    let lv = far.levels[pc.level];
    let size = i32(lv.origin.w);
    let quads = size - 1;
    let q = i32(vi / 6u);
    let c = vi % 6u;
    // two triangles per quad: (0,0) (1,0) (0,1) / (1,0) (1,1) (0,1)
    var dx = array<i32, 6>(0, 1, 0, 1, 1, 0);
    var dz = array<i32, 6>(0, 0, 1, 0, 1, 1);
    let qx = q % quads;
    let qz = q / quads;
    let t = vec2<i32>(qx + dx[c], qz + dz[c]);
    var o: VOut;
    let h00 = h_at(vec2<i32>(qx, qz), size);
    let h10 = h_at(vec2<i32>(qx + 1, qz), size);
    let h01 = h_at(vec2<i32>(qx, qz + 1), size);
    let h11 = h_at(vec2<i32>(qx + 1, qz + 1), size);
    if (h00 < NO_DATA + 1.0 || h10 < NO_DATA + 1.0 || h01 < NO_DATA + 1.0 || h11 < NO_DATA + 1.0) {
        // a quad with a missing corner collapses to a point
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        o.world = vec3<f32>(0.0);
        o.texel = vec2<i32>(0);
        return o;
    }
    let spacing = lv.origin.z;
    // (a coarse level sits a little under the finer one where they overlap)
    let drop = f32(pc.level) * 0.35;
    let h = h_at(t, size) - drop;
    let wp = vec3<f32>(lv.origin.x + f32(t.x) * spacing, h, lv.origin.y + f32(t.y) * spacing);
    o.pos = g.mvp * vec4<f32>(wp, 1.0);
    o.world = wp;
    o.texel = t;
    return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let lv = far.levels[pc.level];
    if (in.world.x >= lv.hole.x && in.world.x < lv.hole.z && in.world.z >= lv.hole.y && in.world.z < lv.hole.w) {
        discard;
    }
    let size = i32(lv.origin.w);
    let spacing = lv.origin.z;
    let t = in.texel;
    let hl = h_at(t + vec2<i32>(-1, 0), size);
    let hr = h_at(t + vec2<i32>(1, 0), size);
    let hd = h_at(t + vec2<i32>(0, -1), size);
    let hu = h_at(t + vec2<i32>(0, 1), size);
    let n = normalize(vec3<f32>(hl - hr, 2.0 * spacing, hd - hu));
    let sun = normalize(vec3<f32>(0.45, 0.8, 0.35));
    let lit = 0.55 + 0.45 * max(dot(n, sun), 0.0);
    var rgb = textureLoad(colors, t, i32(pc.level), 0).rgb * lit;
    // ATM-5: the time of day (misc.z = 0 is the day: the multiplier is exactly 1)
    rgb = rgb * mix(vec3<f32>(1.0), vec3<f32>(0.2, 0.22, 0.34), g.misc.z);
    let d = length(in.world - g.eye.xyz);
    let f = smoothstep(far.fog.x, far.fog.y, d) * far.fog.z;
    rgb = mix(rgb, g.fog_color.rgb, f);
    return vec4<f32>(rgb, 1.0);
}
