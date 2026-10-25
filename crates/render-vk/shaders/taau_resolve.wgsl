// AA-2 TAAU resolve: reconstructs one output pixel from the jittered world target (the current frame, `src` pixels) and the history (`dst`
// pixels, the previous output). Positions are Vulkan clip space (y down) for the triangle; build.rs writes the SPIR-V without naga's y flip,
// so framebuffer row 0 is the image's row 0.
//
// Per output pixel:
//   1. Gather the 3x3 jittered samples around the pixel (the pixel's place in the source grid is `uv * src`, the picture is shifted by the
//      frame's jitter), weight each by a Gaussian of the distance of its true place to the output pixel's centre, and keep the YCoCg mean and
//      variance of the nine colours and the nearest depth (reverse-Z: the largest value).
//   2. Reproject with the camera only: the pixel's clip position with that depth times `reproj` is where it was in the previous frame.
//   3. Read the history there with a Catmull-Rom filter, clip it to mean +- gamma * sigma (variance clipping), and blend: 10 % of the new
//      colour, more where the clip had to move the history far (a mover the camera maths does not know, a disocclusion).
//   4. No usable history (a reset, off the screen): the output is the new colour alone.

struct Pc {
    // current unjittered GL clip -> previous unjittered GL clip (depth in [-1, 1])
    reproj: mat4x4<f32>,
    src: vec2<f32>,
    dst: vec2<f32>,
    // the picture of this frame is moved right / down by this much, in source pixels
    jitter: vec2<f32>,
    // x: 1 when the history may be used, y: the blend towards the new colour, z: the Gaussian's exponent, w: the clip's gamma
    params: vec4<f32>,
    // x: the wide Gaussian's exponent (the colour of a pixel whose history is rejected), y, z: the clip distances where the rejection starts and
    // is complete, w: the least share of the new colour in a pixel that moves with an entity
    reject: vec4<f32>,
}

var<immediate> pc: Pc;

// The entities that moved since the frame before, made by the client from the entities it drew (`Game::render_entities`): `area` is the screen
// rectangle (uv: x0, y0, x1, y1; y down) they cover, `motion` the clip-space vector (the previous frame's GL clip space) their pixels moved by,
// `depth` the range (x, y) of the target's depth values their pixels have and (z) 1 when the vector is known. Inside the rectangle the pixels
// whose depth is in the range reproject by the vector; the other pixels reproject by the camera as everywhere. Without a known vector the
// history is not used inside the rectangle.
struct Mover {
    area: vec4<f32>,
    motion: vec4<f32>,
    depth: vec4<f32>,
}

struct Dyn {
    count: vec4<u32>,
    rects: array<Mover, 64>,
}

@group(0) @binding(0) var cur_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var hist_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var<uniform> movers: Dyn;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.25 * c.r + 0.5 * c.g + 0.25 * c.b, 0.5 * c.r - 0.5 * c.b, -0.25 * c.r + 0.5 * c.g - 0.25 * c.b);
}

fn from_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// The history at `uv` with a Catmull-Rom filter in five bilinear taps (the corner taps of the 4x4 kernel are dropped and the rest renormalised).
fn history(uv: vec2<f32>) -> vec3<f32> {
    let pos = uv * pc.dst;
    let center = floor(pos - 0.5) + 0.5;
    let f = pos - center;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w3 = 0.5 * (f3 - f2);
    let w2 = 1.0 - w0 - w1 - w3;
    let w12 = w1 + w2;
    let tc0 = (center - 1.0) / pc.dst;
    let tc3 = (center + 2.0) / pc.dst;
    let tc12 = (center + w2 / w12) / pc.dst;
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    let a = w12.x * w0.y;
    sum += textureSampleLevel(hist_tex, samp, vec2<f32>(tc12.x, tc0.y), 0.0).rgb * a;
    wsum += a;
    let b = w0.x * w12.y;
    sum += textureSampleLevel(hist_tex, samp, vec2<f32>(tc0.x, tc12.y), 0.0).rgb * b;
    wsum += b;
    let c = w12.x * w12.y;
    sum += textureSampleLevel(hist_tex, samp, tc12, 0.0).rgb * c;
    wsum += c;
    let d = w3.x * w12.y;
    sum += textureSampleLevel(hist_tex, samp, vec2<f32>(tc3.x, tc12.y), 0.0).rgb * d;
    wsum += d;
    let e = w12.x * w3.y;
    sum += textureSampleLevel(hist_tex, samp, vec2<f32>(tc12.x, tc3.y), 0.0).rgb * e;
    wsum += e;
    return max(sum / wsum, vec3<f32>(0.0));
}

// `h` moved along the line to `ctr` until it is inside the box (centre `ctr`, half extent `ext`).
fn clip_box(ctr: vec3<f32>, ext: vec3<f32>, h: vec3<f32>) -> vec3<f32> {
    let v = h - ctr;
    let a = abs(v) / max(ext, vec3<f32>(1e-5));
    let m = max(a.x, max(a.y, a.z));
    if m > 1.0 {
        return ctr + v / m;
    }
    return h;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = frag.xy / pc.dst;
    let q = uv * pc.src;
    let i0 = vec2<i32>(floor(q + pc.jitter));
    let hi = vec2<i32>(pc.src) - vec2<i32>(1, 1);

    var csum = vec3<f32>(0.0);
    var wsum = 0.0;
    var csum_wide = vec3<f32>(0.0);
    var wsum_wide = 0.0;
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var nearest = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let idx = i0 + vec2<i32>(dx, dy);
            let p = clamp(idx, vec2<i32>(0, 0), hi);
            let c = textureLoad(cur_tex, p, 0).rgb;
            // where this sample really is, relative to the output pixel's centre, in source pixels
            let d = vec2<f32>(idx) + vec2<f32>(0.5) - pc.jitter - q;
            let w = exp(-pc.params.z * dot(d, d));
            csum += c * w;
            wsum += w;
            let w_wide = exp(-pc.reject.x * dot(d, d));
            csum_wide += c * w_wide;
            wsum_wide += w_wide;
            let y = to_ycocg(c);
            m1 += y;
            m2 += y * y;
            nearest = max(nearest, textureLoad(depth_tex, p, 0));
        }
    }
    let cur = csum / max(wsum, 1e-6);
    let cur_wide = csum_wide / max(wsum_wide, 1e-6);
    let mu = m1 / 9.0;
    let sigma = sqrt(max(m2 / 9.0 - mu * mu, vec3<f32>(0.0)));

    var out_rgb = cur;
    // inside the rectangle of an entity without a known motion: the new frame alone with the wide filter (3 output pixels of margin); of one with
    // a known motion: a pixel at the entity's depth moves with it
    var in_mover = false;
    var motion = vec4<f32>(0.0);
    var has_motion = false;
    let margin = 3.0 / pc.dst;
    for (var i = 0u; i < movers.count.x; i++) {
        let r = movers.rects[i];
        if uv.x >= r.area.x - margin.x && uv.x <= r.area.z + margin.x && uv.y >= r.area.y - margin.y && uv.y <= r.area.w + margin.y {
            if r.depth.z > 0.5 {
                // (the range is widened by half its width: the box is a bit smaller than the model's arms and the depth buffer is 3x3 dilated)
                let slack = 0.5 * (r.depth.y - r.depth.x) + 1e-6;
                if nearest >= r.depth.x - slack && nearest <= r.depth.y + slack {
                    motion = r.motion;
                    has_motion = true;
                }
            } else {
                in_mover = true;
            }
        }
    }
    if in_mover {
        out_rgb = cur_wide;
    } else if pc.params.x > 0.5 {
        // the pixel's clip position in the previous frame (GL clip: y up, depth -1 near .. 1 far; the target's depth is reverse-Z (1 - z) / 2)
        let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0 - 2.0 * nearest, 1.0);
        let prev_camera = pc.reproj * ndc;
        // the history of the camera's motion; at the depth of a mover also the history of the mover's motion, and the one that agrees better
        // with the new colour wins (a pixel of the ground at the depth of a mob's box is not the mob's)
        var found = false;
        var best_moved = 0.0;
        var best_miss = 0.0;
        var best_k = 0;
        var best_clipped = vec3<f32>(0.0);
        for (var k = 0; k < 2; k++) {
            if k == 1 && !has_motion {
                break;
            }
            let prev = select(prev_camera, prev_camera - motion, k == 1);
            if prev.w > 1e-6 {
                let pn = prev.xy / prev.w;
                let huv = vec2<f32>(pn.x * 0.5 + 0.5, 0.5 - pn.y * 0.5);
                if all(huv >= vec2<f32>(0.0)) && all(huv <= vec2<f32>(1.0)) {
                    let h = to_ycocg(history(huv));
                    let clipped = clip_box(mu, pc.params.w * sigma, h);
                    // how far the clip moved the history (YCoCg, luma 0..1): a large move is a pixel the motion does not explain
                    let moved = distance(h, clipped);
                    let miss = distance(h, to_ycocg(cur));
                    if !found || miss < best_miss {
                        best_miss = miss;
                        best_k = k;
                        found = true;
                        best_moved = moved;
                        best_clipped = clipped;
                    }
                }
            }
        }
        if found {
            // (a pixel the motion does not explain, a disocclusion, takes the new frame alone and with the wide filter: a sharp one would show
            // the aliasing of one sample)
            let t = smoothstep(pc.reject.y, pc.reject.z, best_moved);
            let base_alpha = select(pc.params.y, max(pc.params.y, pc.reject.w), best_k == 1);
            let alpha = mix(base_alpha, 1.0, t);
            out_rgb = mix(from_ycocg(best_clipped), mix(cur, cur_wide, t), alpha);
        }
    }
    return vec4<f32>(max(out_rgb, vec3<f32>(0.0)), 1.0);
}
