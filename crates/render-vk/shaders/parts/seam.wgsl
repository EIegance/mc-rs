// The real / distant terrain seam (LOD seamless slice 4): the pieces `terrain.wgsl` (the exact renderer) and `lod.wgsl` (the distant terrain) share, so the two
// meet on the same numbers. Included by both (`//#include`, build.rs). `render-vk/src/terrain/pass.rs` keeps a Rust twin of each (`seam_weight`, `water_rgba`) that
// the tests pin to this text.
//
// The light ramp: in the last SEAM_RAMP_BLOCKS blocks of real terrain (measured inward from the outer edge of the chunk columns the exact renderer draws) a face's
// smooth vertex light is mixed toward the flat light the distant terrain gives that face (one value a quad), by the weight 1 at the edge down to 0.
const SEAM_RAMP_BLOCKS: f32 = 16.0;

// `d`: blocks from the outer edge of the real terrain, inward (negative = outside).
fn seam_weight(d: f32) -> f32 {
    return clamp(1.0 - d / SEAM_RAMP_BLOCKS, 0.0, 1.0);
}

// LOD-SEAM-WATER (user's T6, an 8-block complementary alpha blend): across the last SEAM_WATER_BAND blocks of real terrain the distant terrain's water top is kept (it is drawn
// first) with its alpha scaled by the weight `seam_water_weight(d)` (1 at the edge, 0 a band in), and the real water over it takes the alpha that leaves ONE layer of water
// in all: (1 - a w) (1 - a_r) = 1 - a. The two waters have the same colour formula (`water_rgba`), so the colour is continuous over the seam, and a mismatch of the two
// tints fades over the band instead of stepping.
const SEAM_WATER_BAND: f32 = 8.0;

// `d`: blocks from the outer edge of the real terrain, inward (negative = outside); the distant water's share.
fn seam_water_weight(d: f32) -> f32 {
    return 1.0 - smoothstep(0.0, SEAM_WATER_BAND, d);
}

// The real water's alpha `a` (the layer under it carries `a * w`): a (1 - w) / (1 - a w).
fn seam_real_alpha(a: f32, w: f32) -> f32 {
    return a * (1.0 - w) / max(1.0 - a * w, 1.0e-4);
}

// The water (any translucent) colour of both renderers: the texel x the tint x the face shade x the lightmap colour, the alpha the texel's x `alpha_k` x the
// lightmap's. The exact renderer passes its vertex colour as tint / alpha_k (the face shade is already in it: 1.0); the distant terrain its tint clipmap colour, the
// face's vanilla shade and `frame.misc.z`. The products are left to right, so a shade of 1.0 and a lightmap alpha of 1.0 change nothing.
fn water_rgba(texel: vec4<f32>, tint: vec3<f32>, shade: f32, lm: vec4<f32>, alpha_k: f32) -> vec4<f32> {
    return vec4<f32>(texel.rgb * tint * shade * lm.rgb, texel.a * alpha_k * lm.a);
}
