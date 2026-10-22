## D-pending: EMU-RT2: the native terrain and particle passes go into the emulator's command stream (no per-frame sync point)

**What.** With `emu_thread` (render thread, default on) the main thread no longer waits for the worker every frame. Everything a native pass
reads or records is queued at its place in the GL command stream (`Emu::in_stream` / `in_stream_with`; without a worker it runs at once
under the lock, so the off path is the same code):
- Terrain (`vk_terrain.rs`): section uploads / removes, atlas images / rectangles / mip regions, and each pass (`Inner::native_pass` on the
  worker). The handles the world renderer keeps are **client ids** (`Terrain::new_id` / `free_id`, given out on the main thread; both layers
  of a section share one id, 0 where `Terrain::layer_draws` is false); the worker maps id -> table-slot handles when the upload runs
  (`upload_section_id`, `remove_section_id`, `draw_pass_ids_in_frame`). An id is reused at once: the upload that gets it again is queued after
  the removal that freed it. The old slot-handle API stays (tests, no emulator).
- `set_terrain_view`'s two `glGetFloatv` (projection, modelview) became `Emu::snapshot_camera` (a queued read into `Inner::camera`, the same
  `c_get` values as `f32`); the queued pass takes its matrices from there.
- Particles (`particles/vk_sink.rs`): the pass is recorded in the stream; `GL_CURRENT_TEXTURE_COORDS` of unit 1 is read on the worker
  (`st.texcoord[1]`; the two `glClientActiveTexture` calls stay, same epochs); texture uploads and the terrain-atlas binding of the blocks slot
  run in the stream (the game thread keeps what it handed over in `sent`, the worker what the pass has; a copy of the first frames goes along
  the first time in case the terrain's atlas is not drawn yet). Batches are recycled through a spare list.
- F3's "VK terrain" lines show the last frame the worker ended (`Terrain::ended_frame_stats`) while threaded.
- Cheap items: region ops are one closure per kind (Begin/End/Push/Pop 1 queue word, Draw 2, transforms 3, were 4); a wait (sync point or
  the frame before) spins 30 us (`MC_EMU_WAIT_SPIN_US`) then parks on a condvar the worker signals after each block (was: 20k spins, then
  `yield_now` forever). Frame log: `emu_worker_cpu` (the worker thread's cycles, spins included; `QueryThreadCycleTime`).
**Why.** The terrain pass needed the uploads / removes in the same order as the passes; handles could not come from the worker (the slot is
picked when the upload runs, with frame-dependent retire tags), hence client ids. Running every terrain call in stream order also makes the
worker's terrain see the same begin / upload / pass / end sequence as the GL-thread path (the old RT window where main-thread uploads raced
the worker's `end_frame` is gone).
**Evidence (PC, RTX 4060 Ti).** Syncs per frame (MC_EMU_SYNC_TRACE): world scenes 6 -> 0 (part_storm 8 -> 0); only start-up syncs remain
(glGenTextures, glTexImage2D, mesh registration). Look gate (346 scenes: golden + rust-only; main on, branch off, branch on with validation):
342 byte-identical, validation 0/0 everywhere; book_gui_tip, alloc_f3, part_storm (time-driven) and explore (differs main-vs-main run to run:
2 outcomes in 3 runs of each build) not. `live_gfx_check.py --validation`: 106 runs, 0 failed. Test
`terrain_calls_queued_in_the_stream_draw_what_the_gl_threads_calls_draw` (8 pipelined frames with section churn, id reuse, a moving camera,
an atlas write and a post-pass upload vs the GL-thread calls: same bytes, validation clean).
Bench, main vs this (both with the `emu_worker_cpu` measurement), interleaved, quiet PC checked before and after every run (no other
mc-client / java / cargo / screen script; none seen). Uncapped bench path, 7 rounds, medians: spin 1378 -> 1423 fps (1 % low 261 -> 267),
main CPU 0.710 -> 0.520 ms/frame, main + worker 1.107 -> 0.808; fly 1178 -> 1340 fps (+14 %; 1 % low 219 -> 233), main 0.830 -> 0.650,
total 1.238 -> 0.992. Scenes (120 fps limiter, 5 rounds; main / worker / total CPU ms per frame, main -> this): occl_open 1.612 / 1.310 /
2.923 -> 1.331 / 1.268 / 2.591; n1_mobs 1.525 / 1.162 / 2.687 -> 1.417 / 1.051 / 2.468; occl_chests 0.509 / 0.287 / 0.794 -> 0.391 / 0.276 /
0.664; alloc_f3 (F3) 0.177 / 0.266 / 0.417 -> 0.156 / 0.227 / 0.378; inv_creative_tab 0.544 / 0.384 / 0.928 -> 0.452 / 0.355 / 0.807. Main
thread waits 0.08-0.17 -> 0.000 ms/frame.
**Alternatives.** Allocating table slots on the main thread (needs the frame-dependent release thresholds there); a sync only when an
upload happened (still most frames while loading); per-frame stats with a sync for F3 (a read-back for a time-driven debug line).
**Not done.** `NOT_PORTED`: none.
