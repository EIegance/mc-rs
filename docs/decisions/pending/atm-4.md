# ATM-4 - Fog Full, Vulkan (CODE-ONLY, not compiled; decisions 2026-11-22)

Spec: `BIOME-ATMOSPHERE-PLAN.md` ATM-4, `VOLUMETRICS-RESEARCH.md` 4.1 / 9.1, `ATM-IMPL.md` 6. Written without cargo (VMs saturated); the compile builder fixes what rustc / naga find.

**What it is.** `parts/atmos.wgsl` (struct `Atmos` = 8 vec4, `atmos_tau` closed-form height-fog integral, `atmos_noise`, `atmos_t`, `atmos_apply` = mix(haze, c, T) + IGN dither) is
included by terrain, particle, LOD and emu (baseline + bindless; build.rs now expands includes for the bindless text too). Composition: texture x colour x light -> haze -> the pass' own fog. CPU mirror:
`mc_content::atmos::fog::{optical_depth, noise, transmittance, full_tint}`. Block: `render_vk::atmos::{Haze, View, AtmosUniform::build}`; the client sets it once a frame in the emu command stream
(`vk_backend::set_atmos` -> `emu::in_stream` -> `atmos::set_current`), passes copy it into their own uniforms when they record (`put_current`). Off = zeros = `haze.w == 0` = each shader skips the part.

**Decisions (differences from the plan text).**
1. **No 3D noise texture and no blue-noise texture**: `atmos_noise` is three warped sine lattices (6 `sin`, periodic 2 pi, CPU wraps the camera in f64) and the dither is interleaved gradient noise. Reason: zero descriptor / pipeline-layout /
   image-upload changes in four pipelines (a Vulkan binding mistake cannot be caught without running), nothing for the LOD builder to conflict with. Cost when `noise.amount` > 0: ~25 ALU, none when 0. If GPU ms says a texture is cheaper, swap `atmos_noise` only.
2. **No sun / moon lobe, no `scatter` format group** (the research 9.1 lobe): needs a `FogDef` format bump + Studio; the block keeps a `reserved` vec4 so adding it changes no layout. Left for ATM-4c.
3. **Per-pass uniforms grow, no new bindings**: terrain `Pass` +128 B (stride 2048 -> 2304), LOD `Frame` +128 B (stride 9728 -> 10240), particle `Frame` +128 B (fits the 1536 stride), emu `Ub` 720 -> 848 B
   (written only while GL_FOG is on; the interface keeps zeros). The ray is a varying `atm_rel` (camera-relative, world axes; terrain paths 2/3 and LOD already have it, others `e2w * eye`), set only when the haze is on.
4. **No sky role**: the sky planes are real geometry drawn with fog on (mode -1), so the true ray length gives the horizon haze and zenith clarity; the sun / moon / stars are drawn with fog off.
5. Additive particles are dimmed (`c * T`), never mixed toward the haze colour; the Deep's dust is fogged like any particle.
6. **Setting**: `atmos_fog` gets `full`. `auto` = Full on Vulkan with a discrete / integrated GPU, Simple on CPU rasterisers / unknown / OpenGL (device-type stub until the micro-bench, ATM-4b); `full` on GL = Simple.
   Default stays `auto`, and the master `biome_atmosphere` stays off, so nothing changes until the user turns it on (user 2026-11-10 decision 8). Cost badge left "No cost" (a Low badge would change the settings screens).
7. With Full running, `simple_fog()` returns `full_tint` (haze share at the game's fog end along a level ray): the fog colour and sky take the tint (no ring where the terrain ends), the fog end is **not** shortened.
8. Noise drift is integrated per tick on the CPU (speed along +x plus the shared wind x `noise.wind`) and interpolated by the partial tick. Direction of `speed` is not in the spec: +x.
9. Off for liquid / Blindness (the game's own fog); in third person the camera offset is added. Exponent clamp 30 (not 80) so no f32 infinity can occur; tau capped at 1000.
10. The shader mixes toward a fixed colour, so `Game::atmos_full_frame` lights it first: `SkyEnv::fog_color` with the whole fog taken by the haze (time of day, rain, storm), then `depth_fog::darken` (the Deep's depth term). So the haze is dark at night and black at the Deep's floor like the fog; no sky-light term inside caves (the game's fog has none either).
11. `docs/ref/SETTINGS.md` edited by hand: `gen_settings_doc.py` fails on `.ext()` rows (already broken before this slice).

**Compile builder: check.** (a) naga: all modules (`terrain`, `terrain_lean`, `particle`, `lod`, `emu`, `emu_bindless`); struct `Atmos` is used before its declaration in terrain / particle / lod / emu (out-of-order types; move the `//#include` above the user
struct if naga objects). (b) tests: `-p mc-content atmos::fog`, `-p render-vk atmos`, `terrain::pass`, `particles::data`, `lod::tests` uniform test, `emu::draw`, `-p client atmos_client`, `-p mc-settings`. (c) **screens gate: no pack / master off = byte-identical** (terrain still
carries 3 more varying floats and the uniform is 128 B larger; the output is the same). (d) GPU ms A/B on RTX at RD 12/16/24/32, haze off vs a pack with fog (density 0.02, falloff 0.25, noise 0.4) and the `lean` terrain module (varying cost with the haze off).
Expected: RTX < 0.05 ms, UHD 620 class 0.3-0.5 ms (plan); terrain is built with NoContraction (strict float), so its haze part runs unfused. (e) shots: swamp valley from a hill (layer visible from above), flat uniform haze, dusk, Deep with a Deep profile, particles + water in haze, hand / entities in haze.
**LOD merge**: `lod.wgsl` has 3 small hunks (include after `seam.wgsl`; `atm: Atmos` last in `Frame`; the last 2 lines of `frag`), `lod/mod.rs` has `ATMOS_BYTES`, `UNIFORM_STRIDE`, one `extend_from_slice` and the size test. Not done: headless GPU quad test per pass (plan test 2), `atmos_bench.py`, the iGPU bench package.
