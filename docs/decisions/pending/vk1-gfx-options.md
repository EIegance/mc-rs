## D-pending: VK1 - the graphics options file, and particle frustum culling (GL, pixel-identical)

**What.** (1) The options file of decision D6 of `docs/CLIENT_PERF_VULKAN.md`: `crates/client/src/gfx_options.rs`. The launcher writes `<game dir>/rust-graphics.txt`
(`key=value`) before each Rust launch and passes `--graphics <path>` (env `MC_GRAPHICS`); any key can be overridden by `MC_GFX_<KEY>`; a missing file / key takes the
default, an unknown key or an unusable value gets one stderr warning. Keys: `renderer=gl` (anything else warns and falls back to gl), `particle_culling=on`. The launcher
has `Settings.graphics: GraphicsSettings` (serde default, so an old launcher.json loads) and a "Graphics (Rust client)" checkbox; it removes the `MC_GFX_*` / `MC_GRAPHICS`
variables of its own environment for the child (the "always set, the launcher's environment never leaks" rule). (2) `ParticleManager.render` (layers 0-2) skips a particle
whose quad lies wholly outside the view frustum. (3) `MC_GFX_DIFF=<key>:N[:seed[:radius[:vradius]]]` and `MC_GFX_BENCH=<key>:N[:rounds]` generalise `MC_OCC_DIFF` / `MC_OCC_BENCH`
(the old names still work and print `[occ-diff]` / `[occ-bench]`); keys with a switch: `occlusion_culling`, `particle_culling`. The diff fails when nothing was skipped.

**Why exact.** Vanilla `ParticleManager.render` draws every particle (no frustum test); the original's output is clipped by GL anyway. The bound is the box of the four corners
`render_base` / `render_fragment` build (`Particle::corners`, now the one place that computes them) plus 1/16 block on every side; `Frustum::current()` (the CPU copy of the
camera's matrices, within 1e-7 of GL's) says "wholly behind one plane", which is GL's own clip volume. The margin covers the f32 rounding of the vertices.

**What a culled particle still does.** Its `size` is set (`kinds::prepare`: the sizes `render` computes per kind, the only state `render` changes), nothing else is skipped
(the item-sprite lookup, the GL calls, `begin` / `end` of the layer). It has no light lookup (pure) and no vertices. The Tesselator's flags (`colored`, `has_brightness`) are
set by any drawn particle, as before; a layer with every particle culled draws nothing (`vertex_count == 0` returns in `TessBuffer::draw`); the tesselator's stored colour /
brightness values after the layer are not read by the next batch (`begin` clears the flags).

**Kinds never culled** (not one billboard quad): `Footstep`, `LargeExplosion` (own batches in layer 3, other geometry), `HugeExplosion` and `Emitter` (draw nothing). Layer 3
(`render_lit`) is untouched. All other kinds (block / item fragments, sheet particles) are one quad of `0.1 * size` half-size along the camera vectors.

**Alternatives.** A bounding sphere (looser; the 4-corner box is as cheap). Culling in `kinds::render` (would hide the size mutation). Per-key env only (30 variables once the
Vulkan track has its settings). The typed per-call-site seam is parked (D1 of the doc).

**Evidence.** Unit tests: `gfx_options` (file, env, unknown key, bad value, duplicates, path, run-time switch: 10), `particles::cull_tests` (bound encloses the corners for 500
random views, the corners are pinned, the margin is exactly 1/16 and keeps a quad that misses by 0.1, non-billboard kinds never skipped, `prepare` sizes, a skipped particle keeps its size: 8), launcher (default, round trip, file text,
the Rust launch writes the file and clears the env: 3). `screens.py` on 48 scenes (every `part_*`, `rain`, every `ents_*`): 0.000 % with culling on and with
`MC_GFX_PARTICLE_CULLING=0`. `MC_GFX_DIFF=particle_culling:300`: part_storm 300/300 identical (203749 of 247800 particles skipped), part_explode 300/300 (996 of 1200), part_break
300/300 (125342 of 153600), part_storm radius 3 seed 7: 400/400. `rain` is identical too but has no particles (the scene never ticks them: 0 of 0, exit 1 by the diff's rule).
`MC_GFX_BENCH=particle_culling:200:7` (alternating rounds, median ms per frame, calls / to GPU idle; the user's own Minecraft was open on the same GPU, two runs agree): part_storm off 0.533 / 0.662, on 0.502 / 0.635 (656 of 826 particles skipped per frame; first run 0.553 / 0.685 vs 0.496 / 0.632); part_explode (4 particles) 0.310 / 0.520 vs 0.311 / 0.520. A gain of about 6-10 % of the frame on a dense scene: the rest is the world. Mutants (`tests/mutants/vk1.py`, parser, switch, bound, decision, sizes, launcher file): 42 of 42 killed; the GPU-only code (the render loop, the diff / bench harness) is covered by the screens and diff runs.

**Also.** `tools/screens/scenes/part_storm.txt` is a Rust-only scene (900 particles round the camera, the saved world of part_explode through `golden=part_explode`); `screens.py` knows
`rustonly=1`: left out of the default scene list, rendered when named, never compared. No crossroads: the culling changes no pixel.
