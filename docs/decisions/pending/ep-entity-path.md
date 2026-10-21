## D-pending: entity path after N2/N3 (EP): what is left, cheaper state switches, no reordering

**What.** Profiled what entity drawing still costs in the Vulkan emulator (`MC_EMU_PROFILE`, the `perf-probe` sampler) and made the
generic switch path cheaper, all byte-identical by construction:
- `glEnable` / `glDisable` of a capability already in that state (not `GL_COLOR_MATERIAL`, which copies the colour each time), the same
  `glBlendFunc` / `glDepthFunc` / `glAlphaFunc` (clamped reference) / `glDepthMask`, and `glActiveTexture` keep the emulator's epoch
  (`Emu::call_set`, `Inner::enable_is_noop`); inside a display list every command still counts. Test `setting_what_is_set_already_...`.
- `FrameState::bind_uniform` keeps the block before the last one: parts / shadow / name tag alternation re-binds it instead of writing a copy.
- The last instance and uniform descriptor sets are kept; `ubo_sets` / `inst_sets` are `FxMap`; an instance is one 128-byte copy; merged
  quads expand without allocating the index vector.
- Profile: tags `shadows` and `name_tags`, the number of part-state builds per frame. Rust-only bench scene `ep_shadows` (64 mobs, 32 items
  in shadow range, `golden=occl_open`).
**Why / what was learnt.** occl_open (500 mobs): 3242 of 3248 entity draws are already instanced parts; the cost is per part (~150 ns:
instance, normal matrix, batch) and per state switch (~1.5-2.5 us: Prep / uniform build, binds). Shadows, spider eyes, name tags and sign
text each end a batch because their state differs; merging them would reorder blended draws (a later translucent fragment over a shadow,
8-bit rounding of additive eyes, a board between a sign's text and its board): not byte-identical, not done.
**Alternatives tried and dropped (measured).** Indirect draws by default for batches of 4+ runs: emulator recording 0.28 -> 0.17 ms/frame,
frame CPU unchanged (occl_open 7 interleaved rounds: direct 1.524, indirect 1.511, base 1.531 ms) -> kept off. A cache of the normal
matrix by the 3x3 bits: 56 % hits but 23 ns per lookup vs 12 ns to compute (micro-bench) -> removed.
**Evidence.** Look gate (PC RTX 4060 Ti, main build vs this, Vulkan defaults, PNG bytes): 115 / 116 entity / GUI / block-entity / view
scenes identical; `book_gui_tip` differs by itself (time-driven glint, as in N2). Frame CPU ms (MC_FRAME_LOG, 5 interleaved rounds, idle
PC, GL / main / this): occl_open 1.226 / 1.825 / 1.808; n1_mobs 1.059 / 1.535 / 1.418; ep_shadows 0.711 / 0.879 / 0.942; sign_rows_a
0.595 / 0.738 / 0.731 -> within run-to-run noise (+-0.06). Tests (aws, lavapipe): render-vk + render-gl + client + launcher (vulkan) 1454
passed. clippy OK.
**Open.** The remaining gap to GL (~0.5 ms for 500 mobs) is the emulator doing its work on the main thread under one mutex: recording on a
worker thread (the main thread only queues the GL calls; calls with results synchronise) is the lever left. N4 has no share of its own
(block entities are N1 parts and N2 glyphs). `NOT_PORTED`: none.

## D-pending: emu_thread (EP2): the GL emulator's work on a worker thread, option off by default

**What.** `emu_thread=on|off` (rust-graphics.txt, launcher Advanced (Vulkan), in-game row; `MC_EMU_THREAD=0|1` wins; Vulkan only, GL
untouched). The GL thread no longer runs an emulator command: it writes a closure over copies of the arguments into 16 KiB blocks
(`render-vk/src/emu/thread.rs`; entry `[thunk][closure]` or `[thunk][len, closure][payload]`), a full block goes to the worker through a
mutex-guarded deque, the worker runs the blocks in order under the emulator's lock. **Order and determinism:** one producer, one FIFO, one
consumer: the worker sees the very command stream the main thread would have run, in the same order, on the same `Inner`; nothing is
reordered, merged or skipped, so the picture is the same bytes. **Stays synchronous** (a sync point: hand over the open block, wait until
the worker has run everything, run the call under the lock on the GL thread): every call whose result the caller reads (`glGet*`,
`glIsEnabled`, `glGen*`, `glGenLists`, a mesh's handle), every call that reads caller memory later or whose length is GL state
(`glDrawArrays` client arrays, `glTexImage2D` / `glTexSubImage2D`, `glReadPixels`), the native passes (terrain, particles: they record into
the frame's command buffers on the GL thread), the frame's begin / end / shutdown (the renderer submits right after). Copied instead of
synced: `glMultMatrixf` (16 floats), `glCallLists` / `glDeleteTextures` / `glFogfv` (owned), the tesselator batch (`tess_draw`: the
vertices into the queue), glyph / slot quads. The native matrix regions (N1b) move to the worker (`RegionOp`: begin / end / push / pop /
translate / rotate / scale / draw; the worker decides "taken or GL calls" exactly as `region_begin` did), so a mob costs no sync. The flight
recorder's GL state of an entity draw (13 queries x 64 entities = 836 syncs/frame before) is read on the worker. A worker panic is raised
again at the next sync point. Frame log: `#emu_worker_us`, `#emu_wait_us`, `#emu_syncs`; `MC_EMU_SYNC_TRACE=1` prints sync points by place.
**Evidence.** Look gate (`n2_look.py --off MC_EMU_THREAD=0 --on MC_EMU_THREAD=1`, PC RTX 4060 Ti): 283 / 284 golden scenes + 17 / 19
rust-only scenes byte-identical; `book_gui_tip`, `alloc_f3`, `part_storm` differ off-vs-off too (time-driven). Tests (aws, lavapipe):
render-vk 477 passed with `MC_EMU_THREAD=0` and `=1` (the device tests run threaded), client + launcher + render-gl (vulkan) 1004 passed.
CPU ms/frame (`tools/scripts/emu_thread_bench.py`, 5 interleaved rounds, main thread; worker in brackets), GL / off / on:
occl_open 3.615 / 2.374 / 1.723 (1.275); n1_mobs 3.860 / 2.232 / 1.733 (0.725); occl_chests 0.598 / 0.512 / 0.498 (0.075); alloc_f3 (F3)
0.129 / 0.654 / 0.720 (0.137); inv_creative_tab 0.697 / 0.537 / 0.537 (0.135). With `MC_FLIGHT_RECORDER=0`: occl_open 1.215 / 1.739 /
1.338 (0.964), n1_mobs 1.339 / 1.609 / 1.308 (0.541). Bench path (`perf_ab.py`, 5 rounds, median fps): spin GL 1008 / off 1900 / on 1826
(-3.9 %), fly 729 / 1476 / 1414 (-4.2 %).
**Default: off.** Main-thread CPU falls 0.5-0.65 ms in mob scenes (level with GL), but the frame still ends by waiting for the worker's tail
(0.03-0.2 ms) and costs 25-35 % more CPU in all; unlimited fps loses 4 %. Not a clear win.
**Alternatives tried.** Per-entity sync for the region base matrix (500 syncs/frame: serialised); 3-word headers and a tag per command
(main entity time +20 %); block size 256 words and a 1 ms worker spin (no change).
**Next steps.** (1) A render thread: the worker also runs the renderer's end (submit, present) and the next begin, so the main thread starts
the next frame (ticks, input, culling) while the worker records the GUI tail; needs the frame-client calls on the worker without re-locking,
the swapchain recreate off the main thread, the limiter's point rethought. (2) Fewer sync points: queue the native terrain / particle passes
with copied parameters; the GUI item's `glGetFloatv(GL_CURRENT_NORMAL)` save / restore as a worker-side pair (6.6/frame in an inventory);
texture uploads with the pixels copied. (3) Queue writes are ~18 % of the main thread's entity time (cache lines going to the worker): a
denser op stream for the region ops. **Found on the way (not this slice):** the flight recorder's per-entity GL queries cost the GL
renderer 1.7 ms/frame in occl_open (2.9 vs 1.22 ms with `MC_FLIGHT_RECORDER=0`) and Vulkan-off 0.65 ms. `NOT_PORTED`: none.
