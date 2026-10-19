## D-pending: Allocation audit of the client (VK-A): a counting allocator, and the per-frame allocations of the hot paths gone

**What.** (1) `crates/client/src/alloc_count.rs`, behind the cargo feature `alloc-count` (not in default builds: no allocator wrapper, empty hooks) and `MC_ALLOC_COUNT=1`:
a `#[global_allocator]` counts allocations, frees, bytes and reallocations per frame on the render thread (and all threads' allocations), reports the mean / median / p90 / max at
exit (`frame_log::finish`) or every `MC_ALLOC_EVERY` frames, and the top call sites from backtrace sampling (every 61st main-thread allocation, symbolized at exit; thins itself at 3000 samples; `MC_ALLOC_OTHER=1`
samples the server and worker threads too; `MC_ALLOC_BT=from:to` selects a bench phase). The frame log's own bookkeeping is not counted. Symbols need `mc_client.pdb` next to the exe.
Driver: `tools/scripts/alloc_audit.py EXE TAG` (bench `stand` / `spin` / `fly` with the integrated server, scenes `part_storm`, `ench_gui_0`, `chest_open`, `inv_effects`, `alloc_f3` (new, F3 lines), `ents_*`).
(2) The allocations found, removed without changing a draw call: group-by-render-origin of every terrain pass (`terrain_sink::GroupBuf`); a vertex-buffer pool for chunk compiles and for the sky / cloud / rain tesselators
(`buf_pool.rs`, `Tesselator::set_buffer`, `CompiledChunk` gives its buffers back on drop); block-entity list, culling column list and `count_render` list kept / not built; chest and enchanting-book models kept
(vanilla keeps one; `render` sets every field it changes); `Part::geometry_key` looked up as a slice in a kept buffer; text: one char buffer for draw / wrap, `insert_line_breaks` as a loop, `width` without a vector; the
tutorial toast's text cached by (language id, achievement, key); name-tag `NameInfo` reused, `Formatting.strip` compared without building; armour texture names from a table; `std::env::var_os` per frame (`MC_NORMAL_TEST`);
hotbar copied to arrays; `java_fixed` (F3) in one allocation; `ShapeMap` / collision list / tracker value list with a capacity; perf layer: `FaceMasks::scan` (two vectors per quad), `fill_gate::scan` lists.
**Result** (main-thread allocations per frame, base -> after; medians are the frame itself, means include the 20 Hz ticks; bench = 1280x720 uncapped, integrated server):
| scenario | median | mean | bytes / frame (mean) | all threads (mean) |
|---|---|---|---|---|
| stand | 141 -> 4 | 152 -> 28 | 300 k -> 17 k | 255 -> 144 |
| spin | 144 -> 4 | 163 -> 30 | 319 k -> 16 k | 278 -> 136 |
| fly | 137 -> 3 | 155 -> 23 | 256 k -> 27 k | 296 -> 158 |
| part_storm | 32 -> 2 | 34 -> 3.7 | 22 k -> 0.8 k | 34 -> 3.7 |
| ench_gui_0 / chest_open | 68 -> 16 / 191 -> 8 | 70 -> 18 / 192 -> 10 | 41 k -> 0.4 k / 162 k -> 1.6 k | |
| inv_effects / F3 | 101 -> 26 / 183 -> 23 | 113 -> 38 / 182 -> 24 | 68 k -> 46 k / 40 k -> 4 k | |
| ents_passive / hostile | 57 / 74 -> 2 | 59 / 76 -> 3.7 | 22 k -> 0.8 k | |
| stand / fly, perf-layer build | 1495 -> 13 / 301 -> 15 | 2495 -> 697 / 1146 -> 140 | 1.8 M -> 1.3 M / 0.4 M -> 0.3 M | |
**Evidence.** `screens.py all`: `SCREENS OK 254/254` (0.000 %). GL trace on GCP (llvmpipe, 40 scenes, `gltrace.py`): main vs main `GLTRACE OK 40/40`, main vs this build `OK 40/40` (main2 vs mine2, main2 vs mine3); the runs that
involve the first (cold) recording of main differ in `plains` (5 frames of tail slack vs the allowed 4) and one pair in `ents_end` (an atlas animation upload at a tick edge; the same two builds' own pair mine vs mine3 differs there too):
wall-clock noise of the recording, not of the code. Tests: `testpar` client + mc-server + mc-core `1518 passed, 0 failed`; with `--features client/alloc-count` the counter test too (all oracle tests identical; two capacity hints are the only server-side edits). Frame time, three interleaved
rounds base / after on the bench path (default builds): no change beyond noise (fly p50 1.00 / 1.01 ms, spin 0.99 / 0.97, cpu ms per frame in fly 1.16 / 1.10; the first base round was cold). Unit tests: pool, `GroupBuf`, counter, call-site parsing,
`java_fixed` against the digit-vector version (4000 random values), `stripped_eq`, `Lang::id`.
**Mutants** (32 of the counter / pool / grouping code, `remote.py`-style on the Oracle VM, `mutate.py --testpar` with `--features client/alloc-count`): 29 killed, 3 survive and stay: `ALL_BYTES` (the all-threads byte total of the exit line, not asserted: other threads add to it), and the two lines of `init()` that read the environment (`ON`, the sample stride; `init` needs `MC_ALLOC_COUNT`). The mutants file is deleted.
**Alternatives.** `SmallVec` / arenas: not needed, kept buffers did it (no new dependency). A shared tesselator for the sky: its state would leak between draws, so a fresh one with a pooled buffer. Caching the toast layout per frame: the
tutorial toast stays up until E is pressed, so its text is cached; the rest of the text stays per call. Not touched (VK-P / VK-F / VK5 files): `particles/{mod,events}.rs`, `gfx_options.rs`, the frame loop in `main.rs`, `render-vk`.
**Open** (left on purpose): `MeshInput::capture` (perf layer: copies 27 sections per queued job, ~540 allocations per frame while terrain streams; needs shared sections in mc-core); the server's entity clones per tick (`Server thread`
`Entity::clone` + tracker, ~60 per frame-equivalent); `Lang::translate` returns `String` (a clone per label per frame in menus); `App::frame` clones the screenshot path each frame in scene mode (main.rs, VK-F's file); the inventory screen
clones the player entity each frame (`inv_effects`); network packet decode per tick. Files: client `{alloc_count,buf_pool,terrain_sink,render_world,block_entity_render,entity_model,entity_render,equipment_render,font,game,mesh_queue,sky_render,weather,client_stats,lang,debug_info,block_renderer,occlusion,fill_gate,frame_log,main}.rs`,
`container_screens/enchanting_table.rs`, `Cargo.toml`; `render-gl/src/lib.rs` (`set_buffer`); `mc-core/.../entities.rs`, `mc-server/.../tracker.rs` (capacity); `tools/scripts/alloc_audit.py`, scene `alloc_f3`.
