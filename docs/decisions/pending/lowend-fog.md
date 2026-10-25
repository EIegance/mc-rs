## D-pending: LOWEND-FOG - fog costs nothing on the GPU; `fog_cull` (default `exact`) leaves out terrain past the fog where the picture cannot change

**What.** Key `fog_cull = off | exact | on` (registry row "Fog Culling", Low-End page, Vulkan only, Live, `MC_GFX_FOG_CULL`), default **exact**.
`WorldRenderer::render_pass` marks a section a *ghost* (SOD-6's `SectionDraw::ghost`: no draw, keeps its place in the order) when every point of its
cell, grown by 4 blocks, is at least `end + 4` from the camera, for the fixed-function linear radial fog (factor exactly 0 there). `fog_cull.rs`
(`Plan`, tests); `game.rs` makes the plan once a frame after `set_terrain_view`. GL keeps vanilla's display-list trace (no plan without the native
Vulkan terrain). `exact` = only where nothing is drawn behind the terrain, so the fog colour (= the clear colour, `setupClearColor`) is what was there:
the Nether (`renderSky` returns) and the Short / Tiny render distances (`renderSky` is not called). `on` = every dimension (look option).

**Measured (the 4K offscreen stand-in, `tools/scripts/fog_bench.py`, interleaved rounds, `MC_DEBUG_NO_FOG=1` = fog off in every pass; 2 other game clients
ran, noise about +-4 %).** Fog on vs fog off, whole-frame GPU ms: surface view 16 1.161 / 1.158 (-0.3 %), mountain view 16 1.001 / 1.000, forest 0.594 /
0.596, `sg_mountain` 0.702 / 0.655 (noise: the same scene's `cull` run is +3.9 % with nothing culled), `fog_landscape` 0.349 / 0.355, underwater
`view_water` (exp fog) 0.363 / 0.369. The fog is one `sub`, `mul`, `clamp`, `mix` per fragment after the texture fetches (the distance is already
interpolated per vertex: the fixed function's fog coordinate), exp is one `exp`. **Nothing to win: no per-vertex fog factor (a), no cheaper exp (c)
were built.** Lava is the same branch as water (density 2 instead of 0.1).
Culling: in the Nether (`fog_far_nether`, the bench world drawn with the Nether's thick fog, ends at 96 blocks) `exact` takes 780 -> 192 sections and the
frame GPU 1.034 -> 0.600 ms (-42 %; the first scene on `explore`: 0.251 -> 0.118, -53 %, terrain pass -71 %). In the overworld `on` leaves out 10 % of
the sections at view 16 (surface 832 -> 746, mountain 987 -> 888) for -3.5 % GPU / -2.4 % wall (surface) and -0.5 % (mountain): far sections cover few
pixels. View 32 runs were not comparable (the world loaded differently between runs).

**Why `exact` only there.** What the pixel shows behind a left-out section is the sky pass's, and the sky pass fogs its own dome to 0.8 x the distance:
the dome (plane 16 above the eye), the deep-blue plane at sea level (`glSkyList2` at `-(eye - horizon)`, drawn at any height), the sunrise glow, sun, moon,
stars (not fogged) and the black disc under the horizon all show. A rule that follows them (an elevation window between the dome and the plane, away from
the sun and moon, day only, eye above 63) was built and tested; random cameras found its first hole at once (the sea-level plane: 6 pixels, camera 65)
and it left out 0.06 % of the sections in the jungle bench world: removed, not worth the rule.

**Look cost of `on`** (`MC_GFX_DIFF_LOOK=1 MC_GFX_DIFF=fog_cull_on:400:1:30:20`, `fog_far`, 854x480): 399 of 400 random cameras identical, the worst camera
43 of 409 920 pixels (0.010 %, max channel difference 8: sky behind a hill past the fog); `fog_far_edge` is that camera.

**Proof of the default.** `MC_GFX_DIFF=fog_cull:N:seed` (front_to_back_diff.py `--key fog_cull --gpu-culling off`), random cameras up to 40 blocks and 40 up
or down: `fog_far_nether` 300/300 + 300/300 identical (78 000 - 87 000 sections left out of 580 000), `fog_far_short` 300/300 (3461 of 88036), `fog_far_tiny`
300/300 (2217 of 26703); `fog_far`, `forest` 300/300 (nothing left out: the sky draws). With GPU culling on (VK11's atomic append order has its own tie
noise, as SOD-15 notes): `fog_far_nether` 399/400, `fog_far_tiny` 400/400; the one frame (3 pixels, looking straight down) differs in 1 of 3 repeats of the same
camera. Not covered: a real Nether world (no scene has one: `MC_SCENE_DIMENSION=-1` draws the bench world as a Nether, so entities, particles and the
Nether's blocks are untested; their fog is fully saturated there too, so they stay fog colour).

**Test hooks.** `MC_SCENE_DIMENSION`, `MC_SCENE_DAY_TIME` (world_load: tests of the sky on a saved world), `MC_GFX_DIFF_LOOK=1` (a look key is measured, not gated),
`tools/scripts/fog_world.py` (builds the `fog_far` golden dir from the perf bench world: 31 x 31 chunks), scenes `fog_far`, `fog_far_nether`, `fog_far_short`,
`fog_far_tiny`, `fog_far_edge` (Rust-only).

**Alternatives.** The SOD-11 cheap pipeline for sections past the fog (depth + fog colour): the cull is the same without the draw. Culling by the sky-aware
window: above. `on` by default: it changes pixels.
**Open.** A real Nether session in the diff harness; the same cull for the GL sink (breaks vanilla's `glCallLists` trace; a launcher choice).
