# lod-far-look (slice S3 of the look + cache diagnosis, user answers 2026-11-18 in docs/extensions/lod/LOOK-PLAN.md)

- Removed the tier-C grain (`noise_delta`, NOISE_P0/P1/CELL_PX) from `lod.wgsl` entirely: level 0 has none (user), far levels get the stretched texture + variation instead.
- Far = voxel scale > 1.5 blocks (level >= 1). UV = block-unit UV / voxel size, gradients scaled the same: the tile repeats once per VOXEL of a merged quad, mip by the
  voxel's screen size. Point tier (mips off) stays by texels-per-pixel; the "near point" band stays level 0 only.
- Variation: per voxel face (hash of the world block >> level, face, level), 4 steps (-1, -1/3, 1/3, 1) x 5 %, luminance only, weight = smoothstep(1, 4) of the voxel's
  size in pixels (the fade "with distance" is by screen size: it is also the anti-shimmer rule). Not on water, not on cards. `frame.look.y` now carries the 5 %
  (was the noise intensity 1.0); env `MC_LOD_VARIATION` replaces `MC_LOD_NOISE`. No setting (user: no new setting).
- Far leaves: opaque, filtered colour x mix(eased cam.w, 1, coverage) x (1 - 0.05 x fill quartile); the hole shade is eased halfway to 1 (first cut with the full 0.6 shade made the far taiga band too dark). No hashed holes / alpha-to-coverage at levels >= 1; level 0 foliage
  unchanged. Snow cap on far canopies unchanged.
- Not touched: lod_render readiness / queue, lod_cull.wgsl (the lod-keep-detail builder owns them), no COMPAT bump (client-only look).
