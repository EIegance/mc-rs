// The Full tier of the biome atmosphere's fog (ATM-4, not vanilla). Included by `terrain.wgsl`, `particle.wgsl`, `lod.wgsl` and `emu.wgsl` (the line
// `//#include "parts/atmos.wgsl"`, build.rs) and by the emulator's bindless module. The block `Atmos` is `render-vk/src/atmos.rs` `AtmosUniform` (eight vec4,
// lane order = member order; a test reads this struct); each shader keeps it in its own uniform block (`atm`) and passes it in, so the part owns no binding.
//
// The haze is an exponential height fog: density(y) = d0 * exp(-falloff * (y - base_y)). The optical depth of the straight ray from the eye to the fragment
// is closed (`atmos_tau`), the transmittance is exp(-tau) scaled by one sample of a cheap noise at the ray's middle, never below `1 - max_opacity`, and the
// fragment becomes mix(haze, colour, T). No extra pass, no depth read, no texture: the part is about 40 ALU per fragment and skipped whole while the
// density `haze.w` is 0, so a world without a haze draws exactly what the shaders drew before. Composition (fixed): texture x colour x light, then this,
// then the pass' own fog (the game's linear fog, the preset or the curve), unchanged. The CPU mirror of the maths is `mc_content::atmos::fog`
// (`optical_depth`, `noise`, `transmittance`): keep the two the same, line by line.

struct Atmos {
    // rgb: the haze colour; w: the optical density per block at base_y (0 = off: the shaders skip the part)
    haze: vec4<f32>,
    // x: base_y; y: falloff per block (0 = uniform haze); z: blocks of clear air before the haze; w: the floor of the transmittance, 1 - max_opacity
    shape: vec4<f32>,
    // x: the noise amount 0..1; y: noise units per block; z: unused; w: flags (bit 0: dither)
    noise: vec4<f32>,
    // xyz: the camera in noise units (wrapped to 2 pi on the CPU, so the sines keep their precision); w: the camera's height in blocks
    cam: vec4<f32>,
    // the rows of the rotation from eye space to world axes (xyz); w unused
    e2w0: vec4<f32>,
    e2w1: vec4<f32>,
    e2w2: vec4<f32>,
    // reserved for the sun / moon lobe of a later slice
    reserved: vec4<f32>,
}

// The exponent clamp and the cap of the optical depth: a layer far below the camera saturates instead of overflowing (e^30 squared times a few hundred
// blocks is under the f32 maximum, so no operation below can make an infinity).
const ATMOS_EXP_CLAMP: f32 = 30.0;
const ATMOS_TAU_MAX: f32 = 1000.0;

// The camera-relative position of an eye-space point, in world axes (the haze is a function of the world's height, so the ray has to be in world axes).
fn atmos_rel(a: Atmos, eye: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(a.e2w0.xyz, eye), dot(a.e2w1.xyz, eye), dot(a.e2w2.xyz, eye));
}

// The optical depth from the eye along `rel` (camera-relative, world axes): d0 * exp(-f * (ya - b)) * L * (1 - e^-x) / x with x = f * dy * L, L the length
// past the clear start, ya the height where the haze begins, dy the ray's vertical slope. Near x = 0 the quotient is its series (continuous at the switch).
fn atmos_tau(a: Atmos, rel: vec3<f32>) -> f32 {
    let len = length(rel);
    let s0 = min(a.shape.z, len);
    let l = len - s0;
    if (l <= 0.0) {
        return 0.0;
    }
    let dy = rel.y / max(len, 1e-4);
    let ya = a.cam.w + dy * s0;
    let ea = exp(clamp(-a.shape.y * (ya - a.shape.x), -ATMOS_EXP_CLAMP, ATMOS_EXP_CLAMP));
    let x = a.shape.y * dy * l;
    var g = 1.0 - 0.5 * x + x * x * (1.0 / 6.0);
    if (abs(x) > 0.01) {
        g = (1.0 - exp(clamp(-x, -ATMOS_EXP_CLAMP, ATMOS_EXP_CLAMP))) / x;
    }
    return clamp(a.haze.w * l * ea * g, 0.0, ATMOS_TAU_MAX);
}

// A smooth field in 0..1: three warped sine lattices (no table, no hash), periodic with 2 pi in every axis.
fn atmos_noise(p: vec3<f32>) -> f32 {
    let a = sin(p.x * 2.0 + 1.4 * sin(p.y + 0.5));
    let b = sin(p.y * 2.0 + 1.4 * sin(p.z + 2.1));
    let c = sin(p.z * 2.0 + 1.4 * sin(p.x + 4.2));
    return clamp(0.5 + (a + b + c) * 0.3, 0.0, 1.0);
}

// The share of the colour that is left along `rel`: exp(-tau), the depth scaled by the noise at the ray's middle, never below the floor.
fn atmos_t(a: Atmos, rel: vec3<f32>) -> f32 {
    var tau = atmos_tau(a, rel);
    if (a.noise.x > 0.0 && tau > 0.0) {
        let n = atmos_noise(a.cam.xyz + rel * (0.5 * a.noise.y));
        tau = tau * max(1.0 + a.noise.x * (2.0 * n - 1.0), 0.0);
    }
    return max(exp(-tau), a.shape.w);
}

// Interleaved gradient noise of the pixel, in -0.5 .. 0.5: a fixed pattern (no time input), so the same frame twice is the same bytes.
fn atmos_dither(px: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
}

// The fragment colour `c` seen through the haze. `px` is the pixel (the fragment position's xy). The dither (+-0.5 / 255) is added only where the haze takes
// part of the colour: smooth haze gradients band on an 8-bit target otherwise.
fn atmos_apply(a: Atmos, rel: vec3<f32>, px: vec2<f32>, c: vec3<f32>) -> vec3<f32> {
    let t = atmos_t(a, rel);
    var o = mix(a.haze.rgb, c, t);
    if (t < 0.999 && (u32(a.noise.w + 0.5) & 1u) != 0u) {
        o = o + vec3<f32>(atmos_dither(px) * (1.0 / 255.0));
    }
    return o;
}
