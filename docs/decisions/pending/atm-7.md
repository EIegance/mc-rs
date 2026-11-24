# ATM-7 - light shafts (screen space, Vulkan only)

Spec: `BIOME-ATMOSPHERE-PLAN.md` ATM-7 (+ `VOLUMETRICS-RESEARCH.md` E). Setting `light_shafts` (Graphics > Atmosphere, **off**, Live, Vulkan only).

**What it is.** `render_vk::post::shafts` + `shaders/shafts.wgsl`: at the end of the world scope (before any FXAA / SMAA / the upscale) a radial blur at a quarter of the world target (RGBA8, 40 taps, ~0.42 picture
heights of glow around the light, only sky pixels count: reverse-Z depth below 3e-5) and an additive composite at full size weighted by the air in front of the pixel (`1 - exp(-near/depth / 48)`:
trunks close by get little, sky and far land all). The client (`shafts.rs`, `Game::shafts_frame`) picks the light: the sun above the horizon (orange when low, whitish at noon), else the moon (35 %, blue),
x (1 - rain), none outside the Overworld, under liquid, with Blindness, or with the sky / sun-and-moon detail off. A profile's haze colour (`AtmosClient::shaft_tint`, hue only) is mixed in at 50 %.

**Decisions (the spec did not settle).**
1. **Option placement**: Atmosphere page, not behind `biome_atmosphere` (shafts work in a plain world; the profile only tints).
2. **Off = nothing**: no pipeline, no image, no world target. With the option on, the world is brought into the world target (even at 100 % with no AA) only while the **previous frame** had the light in view
   (`Game::shafts_seen`); the frame the light enters the view starts the shafts one frame late. A scope with the target on but the light out of view only copies the world 1:1 (nearest) into the frame.
3. **No MSAA**: with `msaa2/4/8` the world's depth is not in the world target, so no shafts (the client does not ask, the renderer also refuses). FXAA, SMAA, TAAU, render scale all compose (shafts go first).
4. **Edge fade**: a light up to 1.7 NDC outside the picture still throws rays in (faded from 1.0); behind the camera or beyond: no pass recorded at all.
5. Sky test is a fixed depth threshold, not the true far plane: terrain past ~75 % of the far plane counts as sky (the fog has taken it).
6. No COMPAT bump (no packet / block / world change).
