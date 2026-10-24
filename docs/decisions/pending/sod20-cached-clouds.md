## D-pending: SOD-20 - the fancy clouds from a cached mesh, the scroll added in the vertex shader (`vk_cached_clouds`, default on)

**What.** Vulkan renderer with `sky_path=native`, fancy graphics. `renderFancyClouds` built 64 cells (5 600 vertices a pass, written once per frame as one
tesselator batch since N5, uploaded twice) every frame. Now the cells are a mesh in a device buffer made at the first draw (`render-vk` `emu/cloud.rs`, four
variants: underside and top present or not, which `var12 > -5` / `var12 <= 5` decide), and a vertex stage `vs_cloud` (`shaders/emu.wgsl`) adds the scroll.
Option `vk_cached_clouds` (file key, `MC_GFX_VK_CACHED_CLOUDS`, `MC_EMU_CLOUD_CACHE=0|1` wins, in-game Performance row "Cached Clouds", launcher checkbox, live);
default **on**. GL and `sky_path=emulated` are untouched. The 64-batches-per-pass and the N5 single batch stay as the off paths.

**Exactness.** The CPU keeps every `f64` step of the original (cell, `floor`, the scroll `var22` / `var23` in [0, 1), the integer texture offset `var37` /
`var39`, the height `var12`, the colour). The shader only does the `f32` adds and subtracts the closure did, in its order: `x = ((corner - var22) + a)
[+ 1.0 - eps]`, `z` likewise, `y = var12 [+ 4.0 [- eps]]`, `u = u_static + var37`. There is **no product left in the shader**: `(corner + a) * 0.00390625` is made on the
CPU into the mesh, so no driver can fuse a multiplication into an addition (`NoContraction` has nothing to guard; the terrain's decoration is not needed) and
add/sub are correctly rounded in Vulkan. The scroll rides in the push constants (`normal.xyz`, `uv0`: both unused by a coloured, textured, unlit draw).
The colour is not converted in the shader: a second vertex stream of 4 bytes a vertex (colour runs per face group, written each frame, 22 KB) goes through
the same unorm vertex fetch as the batch's bytes. A state the stage does not do (lighting, texgen, flat shading, logic op, display-list compile) draws the
CPU twin `cloud::reference` as a tesselator batch.

**Evidence.**
- `sky_render::tests::the_cached_cloud_mesh_with_its_scroll_is_the_original_batch` (client, feature vulkan): `reference` = the bytes of the real `fancy_cell`
  tesselator batch (positions, uv, colour, normal; 600 random heights incl. the two switch edges, scrolls incl. 0 and 1-ulp, offsets, colours).
- `render-vk` test `the_cached_clouds_draw_what_the_tesselator_batch_draws`: 3 000 frames (320x240, validation off, RTX 4060 Ti) of `cloud_draw` vs `tess_draw(reference)`
  in the game's two passes, byte-identical; the lib tests pin the mesh sizes, variants and colours.
- `MC_GFX_DIFF=vk_cached_clouds` (`tools/scripts/cloud_cache_diff.py`), 8 scene variants (below / inside / above the clouds, the face-switch edge, fast graphics, rain, night, sunset),
  random cameras and a random time of the first million ticks: 854x480 600 cameras each, 1920x1080 800 each, emu_thread off + baseline tier 500 each: **all identical** (10 400 cameras).
  Needs `--gpu-culling off` (the script's default): with the terrain's GPU culling on, a NO-OP control run (both frames the same path) already shows 1 pixel
  in 1-2 % of cameras that see much terrain (the unordered atomic append; same finding as SOD-7's note).
- Bench (`cloud_cache_bench.py`, `vkd_clouds`, offscreen, 5 interleaved rounds, medians; 1-3 other `mc-client` processes were running: noisy): main thread clouds laps
  **0.060-0.067 -> 0.002 ms**, main cpu 0.305 -> 0.249 ms (1080p), 0.408 -> 0.359 ms (4K); render thread CPU 0.191 -> 0.135 / 0.143 -> 0.117 ms.
  **GPU unchanged**: frame 0.088 ms (1080p) / 0.336 ms (4K); the clouds are 0.221 ms of the 4K frame (0.115 with clouds off): fill / blend bandwidth, not vertices.

**Not done / alternatives.** The GPU cost of the clouds is the two full-screen passes the original makes (depth only, then blended); no exact way to skip one. A
plain-white fragment stage for the depth pass (no texture lookup, no fog) was tried: GPU time unchanged, reverted. Colour from a push-constant table
(`f32(r8) / 255` in the shader) was rejected: the vertex fetch's unorm conversion is the hardware's, a division is not promised to match.
