# LOD-PT22-SHADE (slice 2 of PT22-PLAN.md): far brightness and shimmer

Files: `crates/render-vk/shaders/lod.wgsl`, `crates/render-vk/src/lod/look.rs` (mirrors + tests).

- Bright ground (sand, snow, snow layers) is never dimmed any more (user answer 11-26). The 0.7.22 thin-top dim measured the voxel, not the
  drawn surface, and took far deserts to ~55 %. The rule now exists only on a leaf canopy's white snow cap, and measures the thickness on the
  merged quad (`top_ext` = the quad's extent toward the camera; `look::top_extent_toward`). The cap's own `thick` (thin-keep / side-lend rules)
  stays the per-voxel measure (those rules were tuned on it and the metric is about tier shapes, not quads).
- Point sampling (`near_point`, the match with the real terrain's point filter up to the plants' band end) holds only while a pixel spans
  <= 1 texel (`TEXEL_RATE_MAX`). The general tier-A limit (`MC_LOD_TIER_A` = 2 texels) stays for non-foliage faces (decision: not changed, it is
  the A/B knob of lod-look-2); a foliage face is capped at 1.
- Open leaves (levels 0-2, not cards): holes are cut only while a texel >= 1 px; beyond it the opaque coverage-shaded far-leaf path. This makes
  LOD level-0 trees solid beyond ~40-50 blocks (the real trees keep holes): the user's shimmer note outweighs the match. Cards keep their holes.
- No new setting (bug fix, per PT22-PLAN section 3).
