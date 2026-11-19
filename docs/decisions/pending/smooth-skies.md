# smooth-skies (branch `smooth-skies`)

User 2026-11-18: Smooth Skies must also work without LOD ("high render distances alone cause unsmooth skies").

## What was wrong
`smooth_skies` was a registry row (`needs("lod")`, Distant Terrain) that nothing read. The hard edge at a high render distance is vanilla's:
the sky planes (`SkyRenderer::new`: 384 blocks wide, 16 above / below the eye) never grow, but the sky fog ends at 80 % of the render
distance (`setupFog(-1)`). From about 29 chunks the planes' edge lies inside the fog, so a ring of unfogged sky colour ends in a hard line
just above the horizon (25 % unfogged at 40 chunks, 50 % at 64). Screenshots: `U:/mcwt/reports/smooth-skies-shots/` (rd64 before / after).

## What it does now (`client/src/smooth_sky.rs`, Vulkan only; GL ignores it)
- Sky planes are scaled (x, z) so their edge is at 1.05 x the sky fog end (`sky_scale`; 1 up to ~28 chunks: vanilla geometry).
- The render-distance fog (with or without the distant terrain, from its own start) keeps vanilla's linear ramp for 65 % of its length, then
  eases (Hermite, slope 0 at the end) to full fog at 95 %: no corner at the far edge of the loaded chunks / the LOD. Uses the existing curve fog mode
  (`render_vk::fog_curve`), so no shader change; the user's own `fog_mode=curve` keeps its curve (restored when it is chosen).
- Row `smooth_skies`: `needs("lod")` removed, key and default (on) kept, hint reworded, Live. In the game it sits under Graphics > Fog (`.at`); in the launcher it stays on the Distant Terrain page because the Fog, Sky & Clouds page is at the 12-control limit.
- Off: sky planes and fog are vanilla's (no extra GL calls).

## Decisions for the user
1. **Default**: on for everyone (as the 2026-11-04 answer says; with it on the look changes only at the far edge and only above ~28 chunks for the sky,
   above 65 % of the fog's length for the terrain) or on only with LOD? Chosen: on for everyone.
2. The 2026-11 PLAN's sub-options (`smooth_skies_void`, `smooth_skies_clear`) are not built.
3. `lod_cfg::Params::smooth_skies` stays (unused).
