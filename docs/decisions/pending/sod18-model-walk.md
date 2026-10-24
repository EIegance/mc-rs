## D-pending: SOD-18 - `vk_native_model_walk`: the model code's region ops reach the render thread as one command per batch (default on)

**What.** `vk_native_model_walk=on|off` (file key / `MC_GFX_VK_NATIVE_MODEL_WALK`, default on; `MC_EMU_MODEL_WALK=0|1` wins) is wired like `vk_dry_entities_sink`: `gfx_options.rs` (field,
`VK_NATIVE_MODEL_WALK_DEFAULT`, `file_order` after the sink, tests), in-game row "Batched Model Walk" (Performance), launcher checkbox + `GRAPHICS_KEYS` (27), sample file, live apply
(`VkState::apply_options` -> `render_vk::entities::walk::set_request`, read at the next outermost region), `MC_GFX_DIFF=vk_native_model_walk`, `live_gfx_check.py`. With `emu_thread` the ops of a
model's N1b regions (begin, push, translate, rotate, scale, a part drawn, pop, end: 25 166 of the 39 001 calls a frame in `occl_open`, 63 %) were queued one by one. Now `Emu::region` appends them to a
buffer of the game thread (`entities/walk.rs`, 4 096 words) and the buffer is ONE queue command (`post_with_unchecked`) when the next command that is not a region op arrives (every route into the
queue starts with `Emu::dry_flush`, now an inline two-read fast path) or the profile tag changes; the worker loops over it (`Inner::region_batch`) through `Inner::region_op`, the function a queued op ran.
The regions a model opens inside its own (every `Part::render` inside `Quadruped::render` ...) are only counted by the worker's region, so the pair is left out (the client keeps the depth and asks the
emulator once, `Emu::region` returns whether the outermost region is batched). `DEPTH` in `vk_entity_sink.rs` is read and written, not added to (one writer): two atomic read-modify-writes less per region.

**Why exact.** The worker receives the same ops in the same order with the same arguments; nothing can run between a buffered op and the command that flushes it (the single choke point also covers sync
points, `finish`, the dry sink's own flush, which runs the walk's ops first). `walk_tests.rs`: random scripts (nested regions, tag changes, ops of several lengths) with commands between them leave the
same modelview / colour / epoch with the key on and off, count exactly the ops and batches expected, flush before a sync read, keep the mode a region began with, split a walk longer than the buffer.
Mutants `tests/mutants/sod18.py` (see Evidence).

**Why not the draft.** SODIUM_GAPS SOD-18 assumed GL calls replayed per part. N1b (`mstack.rs`) had already made the part matrices a native stack and N1 the parts instances, so the GL path the draft
removes was gone; with `emu_thread` (default) the stack lives on the worker and the cost is the queue traffic, which this removes. Moving the matrix math to the game thread (the draft's
"native stack, append the instance record") would need the emulator's modelview there (a mirror of every matrix call or a sync once per frame) and was measured not to pay: main is the frame's limit
(1.1-1.3 ms of 1.2-1.4) and would take the math the worker does now. A game-thread shadow of the colour / capabilities / depth mask / active unit that skips the calls that set what is set (about 3 400
of the 14 000 state calls a frame, sound by construction, state-equal over 600 random streams) cost the main thread more than the queue entries it saved (main +0.065 ms, wall +4 %): dropped, not in the code.

**Evidence** (PC RTX 4060 Ti, offscreen 1280x720, modern tier; the user's game ran all the time, 11 interleaved rounds, medians of the per-frame medians, `tools/scripts/walk_bench.py`). See the
numbers in the commit message / report; picture gates: `tools/scripts/walk_diff.py`.

**Open.** The visible entity's other 14 000 GL calls a frame (colour 3 900, enable / disable 3 700, active texture 1 900 ...) are still one queue entry each; a visible-entity form of the dry sink
(state collected, applied at the first part draw, coalescing across mobs) is the next step and needs the sink to take region ops and draws in order. `Ctx::bind` hashes the texture path with SipHash
at every bind (about 5 % of a mob's render); an FNV map would change `drain` order on a pack reload only. The occlusion test is 26 % of `render_entities` in `occl_open` (nothing hidden).
