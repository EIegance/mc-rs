## D-pending: Anti-aliasing of the Vulkan world: Off / FXAA / SMAA / MSAA 2x 4x 8x, one registry row (F2 + F3, not vanilla)

**What.** Registry key `antialiasing` = `off` (default) / `fxaa` / `smaa` / `msaa2` / `msaa4` / `msaa8` (`MC_GFX_ANTIALIASING`), Video page, Vulkan only, `Live`.
One row, not two: MSAA and the post filters do not combine (FXAA / SMAA on a multisampled world would filter an already resolved picture for nothing; TAA, the next slice,
replaces both), so a six-way choice is the honest control. Off draws the frames of main byte for byte (`tools/scripts/vk_aa_off_identity.py`).
- **Bracket.** The client brackets `Game.render_world` with `vk_backend::world_begin(percent, mode)` / `world_end` - the bracket Render Scale (LOWEND-2) already had - so the
  GUI is never anti-aliased and every mode composes with the scale. The targets are made lazily at `world_begin` (`Inner::msaa`, `Inner::post`, `WorldTargets`), so a change applies
  on the next frame. (F2's separate `Renderer::set_aa` / `FrameCtx.aa` / `world_done` were dropped in the merge.)
- **MSAA.** One shared multisampled colour + D32 target of the world target's size (the frame's size at 100 %; resolved into the world target, or straight into the frame at 100 %
  without a post filter). `PipelineKey.samples`, the terrain pipeline cache, `ParticlePass::record_samples` make the pipelines for the count; the device clamps it (`post::effective`).
- **Cut-outs: per-sample alpha test, not alpha-to-coverage.** F2's alpha-to-coverage (four taps -> a coverage value the hardware dithers) was replaced: `terrain.wgsl` `fs_ms` runs the alpha
  test at each sample's own place (Vulkan's standard sample positions, the pixel's uv moved by the screen-space gradients, every lookup through `atlas_color_g` so it stays inside its
  sprite like the anisotropic taps) and outputs the `sample_mask`; the rasteriser ANDs it with the triangle's coverage. No dither noise, no colour change, leaves keep their shape.
  naga writes `SampleMask` as a scalar, which Vulkan rejects (VUID-SampleMask-SampleMask-04359): `build.rs fix_sample_mask` rewrites the SPIR-V to `uint[1]`.
- **Centroid.** `@interpolate(perspective, centroid)` on the uv / colour / light / fog varyings of the terrain, emulator (incl. bindless) and particle shaders: a multisampled pixel's centre can
  lie outside the primitive, and the extrapolated uv read the neighbouring atlas sprite (the seam lines the user saw in F2). Single-sample: the centroid is the pixel centre, no change.
- **FXAA** 3.11 (F2) and **SMAA 1x** (F3): world target -> frame (below 100 % -> an intermediate image of the world's size that the upscale then reads: the filter works on drawn pixels).
  SMAA is a port of the reference `SMAA.hlsl` (MIT, `post/SMAA_LICENSE.txt`), luma edges, HIGH preset (0.1, 16 / 8 steps, corner 25), three passes (`smaa.wgsl`); the reference
  `AreaTex.h` / `SearchTex.h` are compiled in as `post/smaa_area.bin` / `smaa_search.bin` (179 200 / 1 024 bytes), uploaded once.
- Hooks for TAA / TAAU (next slice): the world target per slot already exists at any scale; a jitter would go in the projection matrix at `world_begin`, motion vectors need a second
  attachment. Not built.

**Not done.** Alpha test of the emulated draws (item sprites, entity cut-outs, particles) stays per pixel under MSAA (their polygon edges are smoothed). A pre-existing validation error of
main (`terrain_order.wgsl`: Workgroup array with `ArrayStride`, GPU translucent ordering) shows in every Vulkan picture with the layer on; not part of this slice.
