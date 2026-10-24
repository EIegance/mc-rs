## D-pending: SOD-17 - `vk_dry_entities_sink`: a hidden entity's GL calls are collected on the game thread, the emulator gets the net state change (default on)

**What.** `vk_dry_entities_sink=on|off` (file key / `MC_GFX_VK_DRY_ENTITIES_SINK`, default on; `MC_EMU_DRY_SINK=0|1` wins) is a real graphics key wired like `entity_indirect`: `gfx_options.rs` (field,
`VK_DRY_ENTITIES_SINK_DEFAULT`, `file_order` after `entity_indirect`, tests), in-game row "Cheap Hidden Entities" (Performance), launcher checkbox + `GRAPHICS_KEYS` (25), sample file, live apply
(`VkState::apply_options` -> `render_vk::emu::dry::set_request`). C1 draws an entity or block entity that is certainly behind terrain *dry*: the model code runs (shared pose side effects), only the parts' draws are
left out, but its other GL calls (17 601 a frame for 6 draws in `occl_caves`) still reached the emulator one by one. Now `entity_model::with_dry` opens `Emu::dry_begin` .. `dry_end`
(`render-vk/src/emu/dry.rs`): the calls of a list are collected in buffers only the game thread touches and ONE encoded command reaches the queue when the entity ends or a call outside the list needs the state
(next draw, `glLight`, `glGet`, `glMatrixMode`, a list ...). Vulkan only (the GL renderer's call stream is untouched); inside a sink `mx::region` is plain GL calls.

**Why exact.** The state after a run is the full stream's by construction (module comment): slots (capability, colour, normal, texture coordinates, blend / depth / mask / cull / alpha / shade) are independent, last value
wins; what depends on the active texture unit (`GL_TEXTURE_2D`, texgen, `glBindTexture`) is kept per unit *as the run names it* (the unit it began with, unknown to the game thread, or `GL_TEXTURE0 + n`) in stream order and
the unit is left where the run left it; a push / pop pair restores what it saved, so the pair and everything between vanish (not skipped when the stack could overflow, or with `GL_TEXTURE` as matrix mode: the whole
stream is replayed); `GL_COLOR_MATERIAL`, `glMatrixMode`, lists, pointers and results end the run. The epoch the native entity batches compare moves as the commands would have moved it.

**Evidence** (PC RTX 4060 Ti, offscreen 1280x720, modern tier; the user's game ran all the time, rounds interleaved).
- Frames byte for byte, sink off vs on (`MC_GFX_DIFF=vk_dry_entities_sink`, `tools/scripts/dry_sink_diff.py`): real occlusion, 2 000 random cameras, 14 scenes (occl_caves 5.4 M calls in 125 730 runs, n1_mobs, ep_shadows, occl_zoo / zoo2,
  n1_zoo2, ents_villagers, six wall scenes) identical; `--force-dry` (`MC_OCC_FORCE_DRY=1`: every judgeable entity dry, so everything drawn after sees the state they leave), 1 500 cameras, 15 scenes identical; baseline tier
  and `emu_thread=off` identical. (`ents_items`, `n3_items` are `view=` scenes: no C1 path.) Look gate (`vk_look.py`, 16 scenes): same table off and on. `live_gfx_check.py` (switched while running, with the Khronos layer): 0 pixels.
- GL traces: Vulkan + `gl-trace` hangs in the merge-base too; GL renderer, merge-base client vs this branch, 4 scenes: `GLTRACE OK 4/4`.
- `dry_tests.rs`: random streams (240 seeds x 4 lengths x threaded / not, cut in 1-3 runs, with lights, lists, `glGet`, colour material, texture matrices) leave the same `GlState` and a moved epoch when a draw's state changed; 60 pushes past
  the stack; every single call moves the epoch as the call alone. Mutants `tests/mutants/sod17.py`: 29 of 30 killed, the survivor (the early-out of the unit switch) is equivalent.
- Bench (`dry_sink_bench.py`, 11 interleaved rounds, rendered frames, medians), off -> on: occl_caves wall 0.994 -> 0.942 ms, render thread 0.338 -> 0.193, main entities span 0.563 -> 0.543, calls to the emulator a frame 17 976 -> 839
  (346 runs took 16 506 calls, ran 2 182 commands); occl_zoo2 0.821 -> 0.815 (render thread 0.670 -> 0.647, 8 418 -> 7 164 calls); n1_mobs 1.310 -> 1.277 (0.853 -> 0.799, 20 359 -> 14 821). Game thread per entity (micro, 25 calls): 307 ns
  queued vs 317 ns collected + encoded.

**Alternatives.** The draft's state tracker in the `render_gl` forwarders (the emulator's `c_*` are the only definition of a call, so the batch replays through them); a heap batch handed to the worker (cross-thread cache misses
cost +100 ns an entity; encoding into the queue's own block is sequential); skipping the calls in the client (hundreds of sites).

**Open.** The game thread costs the same (recording a call costs what queueing did); the gain is the render thread's. What the game thread spends on a hidden mob is now the occlusion test (about a third) and the model code (SOD-9).
No weak-CPU / iGPU measurement. The repeated `Normal3b` + `TexCoord2f` of every dry part (half of a mob's calls) could be dropped once their order against draws is proven.
