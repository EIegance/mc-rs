## D-pending: PT9-FOGCURVE and PT9-MSAA (user playtest 2026-10-26, Vulkan)

**PT9-MSAA (bug, fixed).** The native particle sink recorded the pass with `ParticlePass::record`, which always uses the 1-sample pipeline, into
the 4x / 8x attachments of the MSAA world target (the terrain pass already used `target.samples`). Undefined on the GPU: on the RTX 4060 Ti the flames and
smoke came out at half the screen coordinates (flames in the sky). Fix: `record_samples(.., nf.target.samples, ..)` in `client/src/particles/vk_sink.rs`
(the pipeline per sample count already existed in the pass). Off = the 1-sample pipeline as before (identical pictures).

**PT9-FOGCURVE (cost, reduced).** Cause: the per-fragment 15-segment loop (terrain, clouds/sky/entities via the emulator, particles), paid in
curve mode even for a flat curve. Vulkan, 4K offscreen, RTX 4060 Ti, `fog_bench.py` (surface, view 16, GPU ms/frame, medians of 2): before: vanilla 1.28,
nofog 1.26, curve default 4.08, flat 4.02, steep 4.02 (terrain pass 0.84 -> 3.19, clouds 0.17 -> 0.64); after the search: curve 1.57 vs vanilla 1.33
(noise on a shared GPU is +-0.15); after the clear-curve shortcut: vanilla 1.42, nofog 1.48, flat curve 1.53, default curve 1.47. Pictures
(fog_landscape 1280x720; vanilla, default, steep, flat, a 16-point zigzag): 0 differing pixels before vs after. Two changes, both picture-identical:
1. The shaders' per-fragment curve evaluation (`terrain.wgsl`, `particle.wgsl`, `emu.wgsl`, `fog_curve_amount`) walked 15 segments with two
   dynamic uniform loads each; it is now a 4-step binary search for the last point with `x <= d` and one lerp (same segment, same expression, so
   bit-identical to the old loop and to `Curve::amount`, including padding points and the flat ends). A LUT texture / uniform table was not
   used: it would need an extra descriptor or block and is inexact at corners.
2. A curve with 0 fog everywhere (every point y = 0: "the curve set to disable fog") plans as `FogPlan::Off` (`FogOptions::plan`), i.e. the
   same path as `fog_start=off`: no curve work at all, identical factor 1. GL is unchanged (curve = vanilla there).

**Open.** A curve flat at a non-zero amount still evaluates the search (cheap, 4 steps). `tools/scripts/fog_bench.py` variants may now separate
env pairs with `;` (values with commas, e.g. `MC_GFX_FOG_CURVE`).
