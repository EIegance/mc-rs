## D-pending: SOD-17 - `vk_dry_entities_sink`: a hidden entity's GL calls are collected on the game thread, the emulator gets the net state change (default on)

**What.** `vk_dry_entities_sink=on|off` (file key / `MC_GFX_VK_DRY_ENTITIES_SINK`, default on; `MC_EMU_DRY_SINK=0|1` wins, the bench tools' variable) is a real graphics key, wired like
`entity_indirect`: `gfx_options.rs` (field, `VK_DRY_ENTITIES_SINK_DEFAULT`, known key, `file_order` after `entity_indirect`, `entries`, tests), in-game row "Cheap Hidden Entities" (`gfx_rows.rs`),
launcher checkbox under "Advanced (Vulkan)" and `GRAPHICS_KEYS` (25), `rust-graphics-sample.txt`, live apply (`VkState::apply_options` -> `render_vk::emu::dry::set_request`).
C1 (`occlusion.rs`) draws an entity or block entity that is certainly behind terrain *dry*: the model code runs (the shared pose side effects of bats and the `ModelBase` fields), the parts' draws
are left out. Their other GL calls (matrix push/pop/translate/rotate/scale, colour, enables, binds ...: 17 601 a frame for 6 draws in `occl_caves`) still went to the emulator one by one.
Now `entity_model::with_dry` opens `Emu::dry_begin` .. `dry_end` (`render-vk/src/emu/dry.rs`): while it is open, the calls of that list are collected in a buffer only the game's thread touches, and the
net result is encoded into the emulator's queue as ONE command when the entity ends or a call outside the list needs the emulator's state (the next draw, `glLight`, `glGet`, `glMatrixMode`, a list).
Only the Vulkan renderer has a sink (the GL renderer's call stream is untouched, `vk_backend` stubs without the feature). Inside a sink the native matrix regions (`mx::region`) are plain GL calls.

**Why exact.** The collected list is chosen so that the state after is the state of the full stream, by construction (the module comment has the argument; `dry_tests.rs` runs 240 seeds x 4 lengths x
threaded/unthreaded random streams of the sink's calls mixed with the calls that end a run, and compares the whole `GlState`, plus the epoch rule):
- slots (capability, colour, normal, texture coordinate, blend / depth / colour mask / cull / alpha / shade): independent, last value wins;
- per texture unit things (`GL_TEXTURE_2D`, texgen, `glBindTexture`) are kept per unit *as the run names it* (the unit it began with, unknown to the game thread, or `GL_TEXTURE0 + n`), in stream order, with
  the unit switched only where needed and left where the run left it;
- a push / pop pair restores exactly what it saved, so the pair and every matrix command inside vanish; not skipped when the stack could overflow on the way, or the matrix mode is `GL_TEXTURE` (then the stack
  depends on the unit): the whole stream is replayed;
- `GL_COLOR_MATERIAL` (the colour feeds the material), `glMatrixMode`, display lists, everything with a pointer or a result end the run and go the usual way.
The native entity batches' epoch moves as the commands would have moved it, per surviving command.

**Evidence.** (PC RTX 4060 Ti, offscreen 1280x720, Vulkan modern tier; **noisy: the user's game was running all the time**, rounds interleaved)
- `MC_GFX_DIFF=vk_dry_entities_sink:N:7` (`tools/scripts/dry_sink_diff.py`, sink off vs on, frames byte for byte). Real occlusion, 2 000 cameras each: occl_caves, occl_open, n1_mobs, ep_shadows, occl_zoo,
  occl_zoo2, n1_zoo2, ents_villagers, occl_window / names / shadow / chests / corner / glass: 14 of 14 identical (the open scenes hide nothing: the sink took 0 calls there; occl_caves 5.4 M calls in 125 730 runs).
  `--force-dry` (`MC_OCC_FORCE_DRY=1`: every entity and block entity the culling can judge is dry, hidden or not, so the state they leave reaches everything drawn after them), 1 500 cameras each: occl_caves,
  occl_open, n1_mobs, ep_shadows, occl_zoo, occl_zoo2, ents_villagers / passive / hostile and the six wall scenes: 15 of 15 identical (e.g. n1_mobs 3.5 M calls in 93 013 runs). Baseline tier and `emu_thread=off`: 500 cameras x 5 scenes forced + 3 real, identical.
  (`ents_items`, `n3_items` are `view=` scenes: no world, no C1 path, the sink never runs there.)
- Look gate (`vk_look.py`, 16 entity scenes): the table with the key off and with it on is the same to the digit.
- Live (`live_gfx_check.py --cases vk_dry_entities_sink`, switched while the game runs, also with the Khronos layer): 0 pixels differ in 8 + 4 runs.
- GL trace: Vulkan + `gl-trace` hangs in the merge-base too (not this slice); the GL renderer's traces (`gltrace.py`, merge-base client vs this branch's, occl_zoo2, occl_chests, occl_names, ents_hostile) are `GLTRACE OK 4/4`
  identical: the GL call stream is untouched, the sink exists only behind the Vulkan `GlApi`.
- Unit tests (`render-vk/src/emu/dry_tests.rs`, `cargo test -p render-vk --features gl-stub dry`): 240 seeds x 4 stream lengths x threaded / unthreaded of random calls (sink calls mixed with the calls that end a run,
  display lists, `glGet`, lights, `GL_COLOR_MATERIAL`, texture matrix mode), cut in 1-3 runs: the whole `GlState` equals the full stream's, the epoch moved whenever what a draw sees changed; 60 pushes past the
  stack; every single call moves the epoch exactly as the call alone does (34 calls x 7 start states); the net work of 50 entities. `tests/mutants/sod17.py` (30 mutants, Oracle VM): 28 killed; the 2 survivors
  are equivalent: dropping the `now == to` early-out of the unit switch only repeats `glActiveTexture`; and `dry_end` without the flush leaves the run to the next call's flush (cannot be seen from the state, the
  test now checks nothing stays behind).
- Bench (`tools/scripts/dry_sink_bench.py`, 11 interleaved rounds, the busier half of the frames, medians; `MC_EMU_PROFILE` once per variant):
  | scene | wall ms off -> on | main `entities` ms | render thread ms | calls to the emulator / frame |
  |---|---|---|---|---|
  | occl_caves (480 mobs, all hidden) | 0.994 -> 0.942 | 0.563 -> 0.543 | 0.338 -> 0.193 | 17 976 -> 839 (profile: entities span 0.592 -> 0.040 ms in the emulator) |
  | occl_zoo2 (95, a few hidden) | 0.821 -> 0.815 | 0.256 -> 0.257 | 0.670 -> 0.647 | 8 418 -> 7 164 |
  | n1_mobs (272, 124 runs a frame hidden) | 1.310 -> 1.277 | 0.755 -> 0.742 | 0.853 -> 0.799 | 20 359 -> 14 821 |
  The game thread costs the same (a micro timing, `dry_cost`: 25 calls an entity, 307 ns queued one by one, 317 ns collected and encoded); the render thread runs 20 times fewer commands. On this desktop the
  render thread is cheap (0.34 ms for the cave), the gain on a weak CPU scales with the commands it no longer runs.

**Alternatives.** The doc's first form (a state tracker in the dispatch layer, `render_gl`): the emulator's own state functions (`c_*`) are the only definition of what each call does, so the batch replays through
them. A client-side skip of the calls (no GL call at all in dry): the model code makes them in hundreds of places; the sink makes it one place. Handing the emulator a heap batch: cross-thread cache misses cost
more than the queue entries (measured: +100 ns an entity on the game thread; encoding into the queue's own block is sequential and costs less than the entries it replaces).

**Open.** The game thread's cost is about the same as before (recording a call is about as cheap as queueing it); the gain is the render thread's. The occlusion test itself (`Query::hides_entity`, about a
third of the entities span for hidden mobs in `occl_caves`) and the model code are now what the game thread spends on a hidden mob: a cheaper test is the next lever (SOD-9). No measurement on a weak CPU or an
iGPU (none at hand). A fast path that drops the repeated `Normal3b` + `TexCoord2f` of every dry part (about half of a mob's 37 calls) was not done: it needs the order against draws proven.
