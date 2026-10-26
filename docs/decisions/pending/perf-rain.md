## D-pending: PERF-RAIN - the alpha test before the lightmap lookup (`vk_early_alpha`, default on)

**What.** Vulkan emulator, `emu.wgsl` (`fs_main`) and its bindless twin (`fs_inst_b`). A draw with the alpha test GREATER or GEQUAL carries `FLAG_EARLY_ALPHA` (bit 26,
set in `GlState::flags` from the option `vk_early_alpha`, Low-End page (the Vulkan page already holds the 12 rows a page may have), Live, env `MC_GFX_VK_EARLY_ALPHA`, `MC_EMU_EARLY_ALPHA=0|1` wins). Its fragment stage samples
texture 0, and when `a0 = colour.a * texel.a` is already below the reference (by a 0.1 % margin) it discards before it samples the lightmap (unit 1).
Rain and snow are 90 % transparent texels, so most of their fragments skip a texture lookup. The same applies to every other alpha-tested draw of the emulator (entities, GUI).

**Why it is exact.** The final alpha is `a0 * l` with the lightmap's `l` in [0, 1] (unorm texel, filtered), so it cannot exceed `a0` but by rounding; GREATER / GEQUAL keep
only larger alphas, so a fragment with `a0 < ref - |ref| * 0.001` (and `a0 >= 0`, a negative `a0` times `l` would rise) fails the test for every `l`. The margin covers a
filtered `l` one ulp over 1. The state's other alpha tests (LESS, EQUAL ...) never carry the flag. Unit tests: `state::tests::the_early_alpha_*` (2 M random cases of the rule).

**Not done.** CPU: the weather lap is 0.07-0.08 ms (1080p), of which `precipitation_height` and `light_color` are about 15 us each (instrumented; the rest is the
tesselator path of 441 x 4 vertices). A cached geometry with the scroll in a vertex shader (SOD-20 style) would save at most ~0.05 ms and needs a cache invalidation on every
block change; left out (the task's threshold: < 0.1 ms CPU at 1080p). GL keeps the driver's order (no equivalent). The depth test already rejects fragments behind terrain
(weather is drawn after the opaque pass with depth test on, `DepthMask` true as in vanilla), so a reordering would change the picture (the streaks write depth).

**Test hook.** `MC_SCENE_RAIN=0|1` (`world_load.rs`, like `MC_SCENE_DAY_TIME`): rain on a saved world whose `level.dat` is dry, so a Rust-only scene (`perf_rain_snow`: taiga snow
and the ocean's rain at the coast) can be made without an oracle capture. Off = the world's own flag.
