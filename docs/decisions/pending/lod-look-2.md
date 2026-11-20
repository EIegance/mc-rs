# lod-look-2 (LOD look survey items 2, 4, 5; shader only, `crates/render-vk/shaders/lod.wgsl`)

No registry row, no packet, no cache format change (no COMPAT bump): the changes are fragment-shader looks of the Vulkan LOD pass, as every look fix of the LOD
(user 2026-11-10, answer 7: no switches). Sources: `U:/mcwt/reports/lod-look-survey-1119.md`, user answers in `docs/extensions/lod/LOOK-PLAN.md`.

- **Item 2, far snowy forest.** Compared with the real chunks at the same camera (`jungle-rd48-y120-truth48.png`): the real snowy canopy is DARK green with thin white
  flecks (snow lies on the top faces only), not a white mass. The old shader whitened the sides too (0.8) with `SNOW_COLOR * (0.8 + 0.5 * leaf luminance)`: grey blocks
  with white streaks. Now a TOP goes to a flat clean white (cap 0.65, no texture / luminance term) once the voxel is under ~5 pixels, near it keeps a frost over the leaf
  texture; a SIDE keeps the leaf's own dark green (only 0.8 x + a hint of snowy tint, whatever the distance), so tiers read as white tops over dark sides like the real trees.
  Decision: this is the real look, less "white" than the user's 2026-11-18 wording; tune `SNOW_CAP`.
- **Item 4, black dashes at the ring.** Cause: the real water at the outer edge of the loaded chunks sits up to 0.19 block under the LOD water (its corner heights count the
  missing chunk's air); a ray passing over that low edge enters the cut LOD water volume and shows the LOD sea floor (black) at each chunk corner. Fix: the LOD water TOP is not
  cut over the last stretch of covered columns beside an uncovered one, `WATER_STEP / tan(ray elevation)` blocks deep (<= 8): about 0.25 block of height on screen at any
  distance. Cost: those pixels blend the two waters (a fraction of a pixel, faint lighter dashes instead of black ones).
- **Item 5** (forest gaps / trunks): NOT done here. A shader-only per-block mottling was tried and reverted (not visibly better; at the survey camera level 0 covers most of 192..400 blocks). The real fix is in the mip rule / mesher (`mc-lod/mip.rs` rule 8, sparse leaf groups, trunk preference) and needs a `SAMPLER_VERSION` bump in `lod_seed.rs`: a later slice.
- Open: item 3 (snow where the real chunks have none) is `lod_seed.rs` (lod-loadin). The look A/B shots are in `U:/mcwt/reports/lod-look2-shots/`.
- **User decision 2026-11-19:** the user likes the new "real" far snow look (leaf-coloured sides, white-flecked tops; supersedes "full white far"); lod-look-2 ships as it is (item 2 sides + top cap 0.65, item 4 water-seam fix). Item 5 mottling stays reverted. Recorded in `docs/extensions/lod/LOOK-PLAN.md`.
