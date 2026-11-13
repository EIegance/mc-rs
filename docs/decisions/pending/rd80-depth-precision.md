# Depth precision at render distance over 32 chunks (RD-80 review, MED)

Finding: the review said "no reversed-Z found in render-vk". It is there (depth cleared to 0, GREATER / GREATER_OR_EQUAL, `(w - z) / 2`, D32_SFLOAT, in
every pass). The real loss was the vertex shaders' `(clip.w - clip.z) * 0.5`: `w` and `z` are both about the distance, so the small depth is lost in
f32 rounding (about 3 blocks at 1280, measured in the `depth.rs` tests). Terrain's non-vanilla-chain modes and the HiZ / occlusion matrices already
built the row in f64 and were fine.

Fix (`crates/render-vk/shaders/parts/depth.wgsl`, `src/depth.rs`): when the projection's far plane is over 1040 blocks the shader takes `row3 - row2` of
the matrix and dots it with the eye position (no cancellation). Up to 1040 (render distance 32 is 1024) the old expression runs: bit-identical.
Used by the emulator (entities, block entities, sky, clouds, outlines, water), terrain (vanilla-chain path), LOD and particles.

Decisions:
- The gate reads the projection (far = b / (a + 1) > 1040), not the setting: it covers "RD over 32" and "LOD / clouds far plane over 1040" with no
  plumbing, and applies live (no pipeline or clear value changes: the compare ops and clear were already reverse-Z). Side effect: CLOUDS-FAR or LOD at a
  render distance of 32 or less also takes the new path once the far plane passes 1040.
- Not touched: the GL path (render-gl), the World Studio shaders, the GL-only ReadPixels depth probes, TAAU's depth-to-ndc (still sound: depth
  precision is only better).
