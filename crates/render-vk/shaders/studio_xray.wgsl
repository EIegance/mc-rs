// The World Studio's cave x-ray (ST-VK): a sparse brick volume of 8-bit classes (carved cave air, water, lava, ore kinds) ray-marched in a fragment shader,
// instead of meshing every cave face. One full-screen pass over the scene: every pixel's ray is stepped through the volume with a one-level DDA that moves
// a whole 16-block brick at a time through empty bricks and a block at a time through the others, and the cells are composited front to back.
// The volume's terrain is see-through by construction: only the classes below are drawn. The result is premultiplied and blended over the scene.
//
// The brick table holds, per brick, EMPTY or the slot of its 4096 classes in the pool (packed four to a word, x fastest, then z, then y).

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

struct Vol {
    // render-space minimum corner
    origin: vec4<f32>,
    // bricks along x, y, z
    dims: vec4<i32>,
    // distance fade per block, density of the cave air, density of fluids, strength of the ores
    tune: vec4<f32>,
}

@group(0) @binding(0) var<uniform> g: Globals;

@group(1) @binding(0) var<storage, read> table: array<u32>;
@group(1) @binding(1) var<storage, read> pool: array<u32>;
var<immediate> vol: Vol;

const EMPTY: u32 = 0xffffffffu;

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

fn ore_color(c: u32) -> vec3<f32> {
    // 4 coal, 5 iron, 6 gold, 7 redstone, 8 diamond, 9 lapis, 10 emerald, 11 other
    var cols = array<vec3<f32>, 12>(
        vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0),
        vec3<f32>(0.18, 0.18, 0.2),
        vec3<f32>(0.92, 0.7, 0.55),
        vec3<f32>(1.0, 0.85, 0.15),
        vec3<f32>(1.0, 0.1, 0.1),
        vec3<f32>(0.3, 0.95, 0.95),
        vec3<f32>(0.15, 0.3, 1.0),
        vec3<f32>(0.15, 1.0, 0.3),
        vec3<f32>(0.85, 0.5, 1.0),
    );
    return cols[min(c, 11u)];
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ndc = vec2<f32>(in.pos.x / g.screen.x * 2.0 - 1.0, in.pos.y / g.screen.y * 2.0 - 1.0);
    let n4 = g.inv_mvp * vec4<f32>(ndc, 0.0, 1.0);
    let f4 = g.inv_mvp * vec4<f32>(ndc, 1.0, 1.0);
    let ro = n4.xyz / n4.w;
    let rd = normalize(f4.xyz / f4.w - ro);
    let dims = vol.dims.xyz;
    let size = vec3<f32>(dims * 16);
    let safe = select(rd, vec3<f32>(1e-8), abs(rd) < vec3<f32>(1e-8));
    let inv = vec3<f32>(1.0) / safe;
    // the ray against the volume's box
    let t0v = (vol.origin.xyz - ro) * inv;
    let t1v = (vol.origin.xyz + size - ro) * inv;
    let tmin = min(t0v, t1v);
    let tmax = max(t0v, t1v);
    let t_enter = max(max(tmin.x, tmin.y), max(tmin.z, 0.0));
    let t_exit = min(tmax.x, min(tmax.y, tmax.z));
    var acc = vec4<f32>(0.0);
    if (t_exit <= t_enter) {
        return acc;
    }
    var t = t_enter + 1e-3;
    let hi = dims * 16 - vec3<i32>(1);
    for (var it = 0; it < 700; it++) {
        if (t >= t_exit || acc.a > 0.97) {
            break;
        }
        let p = ro + rd * t;
        let rel = p - vol.origin.xyz;
        let cell = clamp(vec3<i32>(floor(rel)), vec3<i32>(0), hi);
        let b = cell / vec3<i32>(16);
        let slot = table[u32((b.z * dims.x + b.x) * dims.y + b.y)];
        let empty = slot == EMPTY;
        var step_size = 1.0;
        if (empty) {
            step_size = 16.0;
        }
        let base = floor(rel / step_size) * step_size;
        let bound = base + select(vec3<f32>(0.0), vec3<f32>(step_size), rd > vec3<f32>(0.0));
        let tb = (vol.origin.xyz + bound - ro) * inv;
        let t_next = min(tb.x, min(tb.y, tb.z));
        if (!empty) {
            let l = cell - b * vec3<i32>(16);
            let idx = u32(l.x + l.z * 16 + l.y * 256);
            let word = pool[slot * 1024u + (idx >> 2u)];
            let cls = (word >> ((idx & 3u) * 8u)) & 255u;
            let len = clamp(t_next - t, 0.05, 2.0);
            let fade = exp(-t * vol.tune.x);
            var col = vec3<f32>(0.0);
            var a = 0.0;
            if (cls == 1u) {
                // carved air: a pale blue haze, brighter higher up
                a = (1.0 - exp(-len * vol.tune.y)) * fade;
                col = vec3<f32>(0.62, 0.8, 1.0) * (0.45 + 0.55 * clamp(p.y / 96.0, 0.0, 1.0));
            } else if (cls == 2u) {
                a = (1.0 - exp(-len * vol.tune.z)) * fade;
                col = vec3<f32>(0.15, 0.35, 0.95);
            } else if (cls == 3u) {
                a = (1.0 - exp(-len * vol.tune.z * 2.0)) * fade;
                col = vec3<f32>(1.0, 0.42, 0.08);
            } else if (cls >= 4u) {
                a = clamp(0.85 * vol.tune.w, 0.0, 0.95) * mix(1.0, fade, 0.5);
                col = ore_color(cls);
            }
            // (front to back, premultiplied)
            acc = acc + (1.0 - acc.a) * vec4<f32>(col * a, a);
        }
        t = max(t_next, t) + 1e-3;
    }
    return acc;
}
