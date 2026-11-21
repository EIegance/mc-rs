// The World Studio's 3D view (ST-VK): the preview terrain drawn from the meshes of the studio's mesher (16-byte vertices read from a storage buffer, one
// chunk per record), culled on the GPU (`cs_cull` appends the draw of every chunk inside the frustum), the sky and the ghost layer of the ore / x-ray view.
// The maths of the fragment shader is the GL viewer's (gl3d.rs, ST-2) line for line; the clip space is Vulkan's (the host converts the camera's matrix).

struct Globals {
    mvp: mat4x4<f32>,
    inv_mvp: mat4x4<f32>,
    // inward frustum planes in render space: inside when dot(n, p) + d >= 0
    planes: array<vec4<f32>, 6>,
    eye: vec4<f32>,
    // start, end, strength, on
    fog: vec4<f32>,
    fog_color: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    // sun, cue, -, -
    misc: vec4<f32>,
    // width, height, -, -
    screen: vec4<f32>,
    // chunk records, -, -, -
    counts: vec4<u32>,
}

// One chunk's draw: its box in render space and its range of the vertex buffer (vertices).
struct Rec {
    bmin: vec3<f32>,
    first: u32,
    bmax: vec3<f32>,
    count: u32,
}

struct Cmd {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas: texture_2d_array<f32>;
@group(0) @binding(2) var samp: sampler;

@group(1) @binding(0) var<storage, read> verts: array<vec4<u32>>;
@group(1) @binding(1) var<storage, read> recs: array<Rec>;
@group(1) @binding(2) var<storage, read_write> cmds: array<Cmd>;
@group(1) @binding(3) var<storage, read_write> counter: atomic<u32>;

struct Pc {
    // the draw passes: 0 opaque, 1 see-through, 2 ghost depth pre-pass, 3 ghost colour; the culling pass: the number of chunk records
    pass_id: u32,
}

var<immediate> pc: Pc;

@compute @workgroup_size(64)
fn cs_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= pc.pass_id) {
        return;
    }
    let r = recs[i];
    if (r.count == 0u) {
        return;
    }
    for (var p = 0u; p < 6u; p++) {
        let pl = g.planes[p];
        let far_corner = select(r.bmin, r.bmax, pl.xyz > vec3<f32>(0.0));
        if (dot(pl.xyz, far_corner) + pl.w < 0.0) {
            return;
        }
    }
    let k = atomicAdd(&counter, 1u);
    cmds[k] = Cmd(r.count, 1u, r.first, i);
}

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) tile: i32,
    @location(2) shade: f32,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) tint: vec3<f32>,
    @location(5) alpha: f32,
    @location(6) view: vec3<f32>,
    @location(7) depth: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let r = recs[ii];
    let w = verts[vi];
    let px = f32(w.x & 0xffffu);
    let py = f32(w.x >> 16u);
    let pz = f32(w.y & 0xffffu);
    let tile = (w.y >> 16u) & 0xffu;
    let u = (w.y >> 24u) & 0xffu;
    let v = w.z & 0xffu;
    let shade = (w.z >> 8u) & 0xffu;
    let flags = (w.z >> 16u) & 0xffu;
    let t0 = (w.z >> 24u) & 0xffu;
    let t1 = w.w & 0xffu;
    let t2 = (w.w >> 8u) & 0xffu;
    let a = (w.w >> 16u) & 0xffu;
    let dep = (w.w >> 24u) & 0xffu;
    let wp = vec3<f32>(r.bmin.x, 0.0, r.bmin.z) + vec3<f32>(px, py, pz) / 16.0;
    var o: VOut;
    o.pos = g.mvp * vec4<f32>(wp, 1.0);
    o.view = wp - g.eye.xyz;
    o.uv = vec2<f32>(f32(u), f32(v));
    o.tile = i32(tile);
    o.shade = f32(shade) / 255.0;
    o.flags = flags;
    o.tint = vec3<f32>(f32(t0), f32(t1), f32(t2)) / 255.0;
    o.alpha = f32(a) / 255.0;
    o.depth = f32(dep);
    return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    // (derivatives and samples first: they need uniform control flow)
    let n = normalize(cross(dpdx(in.view), dpdy(in.view)));
    let uv = clamp(in.uv, vec2<f32>(0.0), vec2<f32>(16.0)) / 16.0;
    let layers = i32(textureNumLayers(atlas));
    let base = textureSample(atlas, samp, uv, min(in.tile, layers - 1));
    let ov = textureSample(atlas, samp, uv, min(in.tile + 1, layers - 1));
    if (base.a < 0.5) {
        discard;
    }
    if (pc.pass_id == 2u) {
        return vec4<f32>(0.0);
    }
    var rgb: vec3<f32>;
    if ((in.flags & 1u) != 0u) {
        rgb = mix(base.rgb, ov.rgb * in.tint, ov.a);
    } else if ((in.flags & 4u) != 0u) {
        rgb = mix(base.rgb, in.tint, 0.6);
    } else {
        rgb = base.rgb * in.tint;
    }
    var shade = in.shade;
    if ((in.flags & 2u) != 0u) {
        shade = 1.0;
    }
    rgb = rgb * shade;
    if (g.misc.x > 0.5 && (in.flags & 2u) == 0u) {
        let sd = dot(n, normalize(vec3<f32>(0.45, 0.8, 0.35)));
        rgb = rgb * mix(vec3<f32>(0.95, 0.98, 1.05), vec3<f32>(1.05, 1.02, 0.95), sd * 0.5 + 0.5);
    }
    if ((in.flags & 8u) != 0u) {
        rgb = rgb * 1.35 + vec3<f32>(0.08, 0.07, 0.02);
    }
    if (g.misc.y > 0.5 && pc.pass_id == 0u) {
        rgb = rgb * mix(0.35, 1.0, exp(-in.depth / 32.0));
    }
    var alpha = in.alpha;
    if (pc.pass_id == 3u) {
        let fr = 1.0 - abs(dot(n, normalize(-in.view)));
        alpha = clamp(in.alpha * (1.3 + 3.0 * fr * fr), 0.0, 0.75);
    }
    // ATM-5: the time of day (misc.z = 0 is the day: the multiplier is exactly 1)
    rgb = rgb * mix(vec3<f32>(1.0), vec3<f32>(0.2, 0.22, 0.34), g.misc.z);
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (g.fog.w > 0.5) {
        let f = smoothstep(g.fog.x, g.fog.y, length(in.view)) * g.fog.z;
        rgb = mix(rgb, g.fog_color.rgb, f);
    }
    return vec4<f32>(rgb, alpha);
}

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: SkyOut;
    o.pos = vec4<f32>(p[i], 1.0, 1.0);
    return o;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let up = 1.0 - clamp(in.pos.y / max(g.screen.y, 1.0), 0.0, 1.0);
    let t = smoothstep(0.0, 1.0, up);
    return vec4<f32>(mix(g.sky_horizon.rgb, g.sky_top.rgb, t), 1.0);
}
