# gpu-cost-2: the lean terrain shader module (2026-11-20, lossless, no setting)

From GPU-COST-1's survey (`U:/mcwt/reports/gpu-cost-survey.md`): at 4K most of the opaque + cutout cost is pixels. Ablation first (one exe, shader switch in the pass uniform,
forest, 3840x2160, GPU ms of the terrain passes, `MC_GC2_ABL`): RD12 0.68 -> constant colour 0.52 (no atlas, lightmap, fog, ALU: 0.16 of it is shading; atlas fetch 0.10,
lightmap 0.01, fog 0.01); RD32 1.10 -> 0.78 (shading 0.32: atlas 0.14, lightmap 0.06, fog 0.02). So 2/3 to 3/4 of the terrain cost is geometry / raster / depth + colour
writes and cannot change without changing the picture; the fragment shading that is left is dominated by the nearest level-0 atlas fetch (the look) and the dependent lightmap fetch.

## What landed
`terrain.wgsl` is two modules now (`build.rs` `split_variant`, `//@full` / `//@lean` markers): FULL (as before) and LEAN (`terrain_lean.spv`), picked per pipeline by
`Terrain::lean_ok` while there is no chunk fade-in, no LOD seam light ramp, no SHINE glow and no mip levels (the default look). LEAN does not make, pass or interpolate the four
varyings those features need (fade, uv_px, ramp, light_flat: 6 of 15 floats) and has no fragment code that reads them; the other arithmetic is the same operations in the same
order (build.rs NoContraction as before), so the pixels are the same. MSAA (a2c) and every other state keep the FULL module.
A/B switch: `MC_CP3_OFF=lean` (the full module), `Terrain::set_lean(false)` in tests.

## Measured (same exe, `MC_CP3_OFF=lean` vs default, interleaved rounds, total GPU ms lean / full, RTX 4060 Ti)
4K (3 rounds): forest rd12 0.92/0.93, rd32 1.42/1.45; plains 0.79/0.85, 1.36/1.39; village 0.67/0.78, 1.09/1.40. 1440p (2 rounds): forest 0.54/0.62, 0.99/1.05; plains 0.48/0.51, 0.91/0.96;
village 0.19/0.26, 0.53/0.64. Better in every round of every scene, never worse (village gains most). Picture: gpucost_diff.py (A = `MC_CP3_OFF=lean`) 12 screens scenes at 1280x720
(forest, plains, night, leaves_big, leaves_jungle, ents_night, ents_nether, ctm_glass_window, occl_caves, gui_hud_1280, mv_lava0, glorder_outline_water): 0 pixels differ in all;
the A-vs-A noise floor is 0 as well. Test `render-vk/tests/terrain_lean.rs`: lean and full frames byte-equal in every fog mode, lean steps aside for glow / fade / seam.

## Not done (measured or judged not worth it)
- Fragment shading is at most 0.16 (RD12) / 0.32 (RD32) ms at 4K; the rest of the shading is the look (nearest atlas fetch, lightmap).
- Fancy clouds' two passes: the colour pass needs the depth pass (the cloud's faces overlap and blend once per pixel under GL_LEQUAL), so one pass is not the same picture.
  The depth pass could run without a fragment stage only where the alpha test is off (state dependent in the emulator); gain <= ~0.04 ms at 4K; left alone.
- Spec constants / per-fog-mode modules (fog is 0.02 ms), D24 depth (precision change), RGBA formats: not lossless or not worth it.
