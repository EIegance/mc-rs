## D-pending: VKDIFF - the native Vulkan terrain draws where and as the original does

**What.** With every optional graphics option off the native Vulkan terrain differed from the original by 0.1-2 % of the pixels of the terrain scenes
(slabfix_* 0.14-0.30 %, blocks1a-j 0.10-0.36 %, forest 0.58 %); the GL renderer is 0.000 %. Causes, found by tallying the differing pixels (single pixels at
texel edges: the Vulkan pixel equals the original's left / right neighbour in 70 % of them), comparing against the emulated terrain path (the GL emulator draws the
display lists and scores 0.01-0.09 %) and dumping the emulator's matrices:
1. **Vertex format.** uv were `u16` in 1/65536 of the atlas, positions `i16` in 1/1024 block. Sprite coordinates are not dyadic (`0.125019535`), plants and
   fences have positions like 6.1333 (9 % of the vertices of overhang_b): 0.004 texel of error moves texel edges. Now 28 bytes: position `f32` x3, light u8 x2 + 2
   spare, uv `f32` x2, colour u8 x4 (was 16). The bounds / planes of the culling stay `i16`.
2. **Matrix chain.** The original draws `MV * T(group - camera) * T(section & 1023) * T(-8) * S(1.000001) * T(8)` in `f32` (ChunkRenderer, RenderChunk), then
   `P * (M * v)`. The shader now replays those sums in that order (`terrain.wgsl`; the per-group `MV * T(...)` translations come from the CPU in `f64 -> f32`, 5 x 5 render
   origins around the camera, farther sections are summed in the shader); `build.rs` writes `NoContraction` on every add / mul of the terrain module (no fused
   multiply-add; 54 px more without it in overhang_b). `P` is the GL projection, `z' = (w - z) / 2` after the product as the emulator does.
3. **The model-view the pass gets.** `cam_matrix::matrices()` accumulates in `f64` (and rounds once): 1 ulp apart from the GL stack's `f32` rows. `set_terrain_view` now
   reads the pipeline's matrices (`cam_matrix::read_gl()`; the emulator's own state here, no GPU wait). The GL renderer does not call it (`wants_view`).
4. **Fog.** The fog distance (`|z|` or the radial length) is made per vertex and interpolated, the linear scale is `1 / (end - start)` multiplied (as the
   fixed function / the emulator), not divided. (A single 60 x 60 quad now has an interpolated radial fog: the test uses a wall of 5 x 5 quads.)
5. Index order of a quad is (0 1 2)(0 2 3) as in the emulator (no pixel changed; kept for equality with the emulator).

**Alternatives.** Keeping 16-byte vertices (u16 uv with a per-tile origin, i16 positions): not exact for plants and sprites. Per-section `t5` on the CPU every frame
(exact by construction): ~1-2 ms for 20 k sections, rejected for the GPU replay (`NoContraction`). Making `cam_matrix` `f32` for both renderers: would change the
GL renderer's culling inputs, rejected.

**Evidence.** 57 terrain scenes (Vulkan, default options) old -> new mismatch %: slabfix_ceiling 0.218 -> 0.008, _ceiling_wall 0.143 -> 0.001, _floor 0.175 -> 0.081, _floor_room
0.296 -> 0.042, _stairs 0.228 -> 0.020, blocks1a 0.334 -> 0.006, forest 0.576 -> 0.089, plains 0.473 -> 0.040, leaves_big 0.642 -> 0.033, mean 0.647 -> 0.395, no scene worse. The
native pass now equals the emulated terrain path to within 2-13 pixels in slabfix_*, 0 in occl_open / blocks1l. GL: slabfix_ceiling, _floor, forest, overhang_b, blocks1k 0.000 %.
Frame time of the bench scenes (explore, forest, `MC_GFX_BENCH=clouds`): 0.20 / 0.15 ms before and after (noise); vertex memory 16 -> 28 bytes (+75 %, about +8 MB per 700 k vertices).

**Left (not terrain, identical with every `*_path=emulated`).** The rest of the Vulkan differences are the GL emulator's own: a 1-pixel horizon line and the sky gradient
(slabfix_floor 0.081 %, blocks1k top band, d = 1), block entities (signs, chests, beds: blocks1l 1.9 %), occl_open 5.7 %, view_water 3.8 %, p712_* 1-1.6 %. Next: classify those
per scene (sky colour interpolation is probably the fixed function's reduced colour precision). Mutation run of the new tests not done.
