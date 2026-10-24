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

**Evidence.** (numbers: see the report of the slice and `docs/research/SODIUM_GAPS.md` SOD-17)
- `MC_GFX_DIFF=vk_dry_entities_sink:N:7` (`tools/scripts/dry_sink_diff.py`, sink off vs on, random cameras): see GAPS. `--force-dry` (`MC_OCC_FORCE_DRY=1`: every entity and block entity the culling can
  judge is dry) makes scenes with nothing hidden a test of the state the sink leaves for everything that is drawn after it.
- Unit tests: `cargo test -p render-vk --features gl-stub dry` (random streams, 1 timing `dry_cost` is `#[ignore]`).
- Mutants `tests/mutants/sod17.py`.

**Alternatives.** The doc's first form (a state tracker in the dispatch layer, `render_gl`): the emulator's own state functions (`c_*`) are the only definition of what each call does, so the batch replays through
them. A client-side skip of the calls (no GL call at all in dry): the model code makes them in hundreds of places; the sink makes it one place. Handing the emulator a heap batch: cross-thread cache misses cost
more than the queue entries (measured: +100 ns an entity on the game thread; encoding into the queue's own block is sequential and costs less than the entries it replaces).

**Open.** The game thread's cost is about the same as before (recording a call is about as cheap as queueing it); the gain is the render thread's (the commands it runs fall from 17 400 to 350 + 350 runs). The
occlusion test itself (`Query::hides_entity`) is now the largest part of the entities span for hidden mobs. Scenes drawn as `view=` (no world) do not take the C1 path, so they never use the sink.
