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

// The water (any translucent) colour of both renderers: the texel x the tint x the face shade x the lightmap colour, the alpha the texel's x `alpha_k` x the
// lightmap's. The exact renderer passes its vertex colour as tint / alpha_k (the face shade is already in it: 1.0); the distant terrain its tint clipmap colour, the
// face's vanilla shade and `frame.misc.z`. The products are left to right, so a shade of 1.0 and a lightmap alpha of 1.0 change nothing.
fn water_rgba(texel: vec4<f32>, tint: vec3<f32>, shade: f32, lm: vec4<f32>, alpha_k: f32) -> vec4<f32> {
    return vec4<f32>(texel.rgb * tint * shade * lm.rgb, texel.a * alpha_k * lm.a);
}
