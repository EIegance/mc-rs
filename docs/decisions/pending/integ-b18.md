# integ-b18 (2026-11-17/18): lod-batch2 + feature-library, look check on the PC GPU

Merge: `lod-batch2` (morph, dither, zoom) then `feature-library` (conflicts only in `custom_feature_tests.rs` and `FEATURE-BUILDER.md`: both sides kept).

1. **Plant cards vs the morph: the band is squeezed.** `look::band_under_morph`: the plants' band `(full, end)` keeps its radius and ends at the level-0 morph start
   (`morph_start(sel) * 2 / sel` blocks, Chebyshev) but never closer than 16 blocks to the real chunks. Cards are never lifted. Only with the morph on
   (`MC_LOD_MORPH=0` keeps the old band). Not done: carrying the rise in the card byte (format change).
2. **Thin dither SHELVED (off by default).** Look check (RTX 4060 Ti, 1080p, creative bench world): at the normal view D vs `MC_LOD_DITHER=0` differ by almost nothing
   (LB scene: 12k of 2M pixels, all far silhouettes), at a 4x zoom it draws a visible 1 px stipple on cliff and canopy silhouettes where the hard switch is a clean edge.
   Not visibly better, so `lod_draw::selection_of` sets `dither` only when `MC_LOD_DITHER` is set to something but `0` (`1` or a cell size). Renderer, cull roles and tests unchanged.
3. **Morph kept.** Normal view: terraces and ridges before the level line are as orderly as the next level's; without it they are bumpier / muddled (pairs below). Under a zoom
   (`MC_LOD_ZOOM=0`, line magnified) level-0 land near the line takes the parent's 2-block slabs: chunkier for the last ~100-200 blocks, by design. A pop in motion was not measured
   (stills only; a 6 block shift proxy was dominated by parallax).
4. **Zoom detail kept**: far land at 4x zoom is level 0 (palms, dunes, snow trees all readable), off it is a level-1/2 blur.
5. Open (not done): risen tops vs cull boxes, zoom replans every 2 degrees of yaw (plan note items 2, 3).
Pictures: `U:/mcwt/reports/lodint-shots/G/` (LB-* normal view, ZH-* zoom 4x; D default, NM no morph, ND no dither, NB neither, NZ zoom off, OLD all off, DBG level colours).
