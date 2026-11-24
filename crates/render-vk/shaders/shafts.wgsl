// ATM-7 light shafts (not vanilla; off by default): screen-space "god rays" of the sun or the moon, two passes on the finished world image.
//
//   fs_blur    at a quarter of the world target's size: from each pixel, march toward the light's screen position and add up the pixels on the way
//              that show the sky (the depth is still the cleared value) weighted by a glow around the light (the glow is what makes the rays
//              start at the light and not at the whole sky). Reads the depth only.
//   fs_compose at the world target's size: the quarter-size result is added to the world's colour (additive blend), weighted by how much air
//              lies between the camera and the pixel (the depth gives the distance): a trunk close by gets almost none, the sky and the far
//              land all of it.
//
// The depth is reverse-Z: cleared to 0, near 1; for the game's projections (near plane 0.05) it is about `near / distance` far from the plane's end.
// Positions are Vulkan clip space (y down) for the triangle; build.rs writes the SPIR-V without naga's y flip, so framebuffer row 0 is the image's row 0.

struct Pc {
    // xy: the light's place in the picture (uv, y down); z: the glow's radius (uv units of the picture's height); w: width / height
    light: vec4<f32>,
    // rgb: the colour times the strength; a: the share of the way to the light that is marched
    color: vec4<f32>,
    // xy: the world target's size in pixels; zw: the quarter-size image's size
    size: vec4<f32>,
    // x: 1 / the air distance (blocks) in which a pixel takes 63 % of the shafts
    air: vec4<f32>,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var depth_tex: texture_depth_2d;
@group(0) @binding(1) var shaft_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

const TAPS: i32 = 40;
// the depth below which a pixel counts as sky (about 0.75 of the far plane and beyond, which the fog has taken anyway)
const SKY_DEPTH: f32 = 0.00003;
const NEAR: f32 = 0.05;
// each step toward the light counts a bit less than the one before
const DECAY: f32 = 0.985;
// the sum of the taps (up to about TAPS for a ray that stays in the glow) times this is the shaft's strength: ~0.5 right beside the light, fading with the distance
const EXPOSURE: f32 = 0.014;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

fn depth_at(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(pc.size.xy);
    let px = clamp(vec2<i32>(uv * pc.size.xy), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return textureLoad(depth_tex, px, 0);
}

@fragment
fn fs_blur(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / pc.size.zw;
    let stride = (pc.light.xy - uv) * pc.color.a / f32(TAPS);
    // (interleaved gradient noise moves the first tap by up to one step: no banding along the rays)
    let jitter = fract(52.9829189 * fract(dot(pos.xy, vec2<f32>(0.06711056, 0.00583715))));
    var p = uv + stride * jitter;
    var acc = 0.0;
    var w = 1.0;
    for (var i = 0; i < TAPS; i = i + 1) {
        p = p + stride;
        let inside = p.x >= 0.0 && p.x <= 1.0 && p.y >= 0.0 && p.y <= 1.0;
        if inside && depth_at(p) < SKY_DEPTH {
            let d = (p - pc.light.xy) * vec2<f32>(pc.light.w, 1.0);
            let g = clamp(1.0 - length(d) / pc.light.z, 0.0, 1.0);
            acc = acc + g * g * w;
        }
        w = w * DECAY;
    }
    return vec4<f32>(pc.color.rgb * (acc * EXPOSURE), 1.0);
}

@fragment
fn fs_compose(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / pc.size.xy;
    let d = depth_at(uv);
    // the distance of the pixel in blocks: near / depth (the sky has none: all the air)
    let dist = NEAR / max(d, 0.000001);
    let air = 1.0 - exp(-dist * pc.air.x);
    let s = textureSampleLevel(shaft_tex, samp, uv, 0.0).rgb;
    return vec4<f32>(s * air, 0.0);
}
