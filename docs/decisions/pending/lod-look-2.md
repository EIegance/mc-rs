# lod-look-2 (LOD look survey items 2, 4, 5; shader only, `crates/render-vk/shaders/lod.wgsl`)

No registry row, no packet, no cache format change (no COMPAT bump): the changes are fragment-shader looks of the Vulkan LOD pass, as every look fix of the LOD
(user 2026-11-10, answer 7: no switches). Sources: `U:/mcwt/reports/lod-look-survey-1119.md`, user answers in `docs/extensions/lod/LOOK-PLAN.md`.

- **Item 2, far snowy forest.** The cause was the snow colour `SNOW_COLOR * (0.8 + 0.5 * luminance of the leaf)`: a dark leaf made a mid-grey white, and the sides were
  whitened to 0.8 the same way, so grey sides and white thin tops (one-pixel slivers at a grazing angle) read as salt-and-pepper with horizontal streaks. Now a TOP is a flat
  clean white once the voxel is under ~5 pixels (the frost over the leaf texture stays near); a SIDE keeps the leaf's dark green lightened a little toward a snowy
  green near (190 blocks), comes up to a light snowy green by ~700 blocks (a dark side against a one-pixel white top is the streak), and the upper part of a 2/4-block voxel's side goes
  white, so a thin top is a band of white over a dark tier: the spruce tiers read at mid distance, the far mass is one clean light tone. Decision: the far white is flat
  (the 5 % per-voxel variation is overwritten on the white tops, as "clean white tops" asks). Thin one-pixel white tops at a grazing angle remain as faint light dashes.
- **Item 4, black dashes at the ring.** Cause: the real water at the outer edge of the loaded chunks sits up to 0.19 block under the LOD water (its corner heights count the
  missing chunk's air); a ray passing over that low edge enters the cut LOD water volume and shows the LOD sea floor (black) at each chunk corner. Fix: the LOD water TOP is not
  cut over the last stretch of covered columns beside an uncovered one, `WATER_STEP / tan(ray elevation)` blocks deep (<= 8): about 0.25 block of height on screen at any
  distance. Cost: those pixels blend the two waters (a fraction of a pixel, faint lighter dashes instead of black ones).
- **Item 5, forests.** Shader only: a far leaf face gets a luminance step per BLOCK (+-18 %, a little brighter mean) and dark "gap" cells by the voxel's fill quartile (16 % a
  quartile, shade 0.5), fading out under ~1 px a block and weighted by 1 / sqrt(footprint aspect) on grazing faces. This is more than the 5 % of answer 2 on purpose: the survey
  asked for light/dark variety and gaps at levels 1-3; the user may tune `LEAF_CELL_VAR`. NOT done: keeping trunk columns / dropping sparse leaf groups in the mip rule
  (`mc-lod/mip.rs` rule 8) or the mesher. That changes stored sections and needs a `SAMPLER_VERSION` bump in `lod_seed.rs` (the lod-loadin builder's file): left for them.
- Open: item 3 (snow where the real chunks have none) is `lod_seed.rs` (lod-loadin). The look A/B shots are in `U:/mcwt/reports/lod-look2-shots/`.
