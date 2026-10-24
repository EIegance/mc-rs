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

**Evidence** (PC RTX 4060 Ti, offscreen 1280x720, modern tier; the user's game ran at times, 15 interleaved rounds, medians of the per-frame medians, `tools/scripts/walk_bench.py`), off -> on:
`occl_open` wall 1.171 -> 1.060 ms (-9.5 %), main CPU 1.159 -> 1.043, entities span 0.885 -> 0.740, render thread CPU 1.037 -> 0.899; calls to the emulator a frame 39 001 -> 14 248 (+568 batch
commands carrying 16 844 ops; the 25 166 region ops were Begin / End 4 610 each, Push / Pop 1 441, Draw 4 098, Translate 5 955, Rotate 2 598, measured by the new per-site table of `MC_EMU_PROFILE`).
`n1_mobs` wall 1.215 -> 1.151 (-5.3 %), main 1.204 -> 1.140, render thread CPU 0.937 -> 0.881; calls 14 673 -> 6 144 (+206 batches). Not the draft's 4.7 -> 2.5 ms: that was an estimate for the
GL replay that no longer exists; here main (1.0-1.2 ms) and the worker (0.9-1.0 ms) are about equal and each lost ~10 %.
- Frames byte for byte, key off vs on (`MC_GFX_DIFF=vk_native_model_walk`, `tools/scripts/walk_diff.py`, real occlusion, random cameras): 2 000 cameras on n1_mobs, occl_open, ep_shadows, n1_zoo2,
  occl_zoo2; 600 on 28 scenes (occl_zoo, ents_villagers / passive / hostile / players / horses / glint / riding / stuck / wolves / hurt / states / names / skulls / items / invisible / lead / misc / end /
  nether, n3_items, occl_chests / names / shadow / window / caves / corner / glass); 1 000 on 10 scenes again with the final code, 500 on 5 after the last edit; baseline tier 400 on 3; all identical.
  `--force-dry` (every judgeable entity dry, no regions open): 500 cameras identical on 6 scenes (the gate reports "FAILED" there only because no op is batched). `emu_thread=off`: identical, nothing batched.
- Look gate (`vk_look.py`, 16 entity scenes): the same table off and on. `live_gfx_check.py --cases vk_native_model_walk` (switched while running, 4 scenes, both ways): 0 pixels.
- GL renderer: nothing in this slice runs with `renderer=gl` (the client's changes are option parsing, Vulkan-only `vk_entity_sink` / `vk_backend` code, tools); no trace was re-recorded.
- Tests: `entities/walk_tests.rs` (random region scripts with nested regions, tag changes and commands between them: modelview / colour / epoch equal with the key on and off, exact op and batch counts, flush
  before a sync read, the mode a region keeps, a walk longer than the buffer), `gfx_options` / launcher key tests. Mutants `tests/mutants/sod18.py`: 17 of 17 killed (an equivalent clause, `|| !b.buffered`, was removed from the code).

**Open.** The visible entity's other 14 000 GL calls a frame (colour 3 900, enable / disable 3 700, active texture 1 900 ...) are still one queue entry each; a visible-entity form of the dry sink
(state collected, applied at the first part draw, coalescing across mobs) is the next step and needs the sink to take region ops and draws in order. `Ctx::bind` hashes the texture path with SipHash
at every bind (about 5 % of a mob's render); an FNV map would change `drain` order on a pack reload only. The occlusion test is 26 % of `render_entities` in `occl_open` (nothing hidden).
