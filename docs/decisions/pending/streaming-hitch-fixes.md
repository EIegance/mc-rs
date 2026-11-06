# Streaming-hitch fixes (2026-11-06, branch worktree-agent-a64f01164eeed25af)

Report: `docs/reports/streaming-hitch-2026-11-06.md` (the "After" section). Decisions taken without the user:

- **Two new rows, default on, Live**, Optimisations page of the launcher and Performance > Chunk Loading in the game:
  `mesh_inline_cap` (`MC_MESH_INLINE_CAP`) and `chunk_apply_cap` (`MC_CHUNK_APPLY_CAP`). Off = the code path of main.
- Inline cap = 2 ms of the frame thread's own meshing of *waiting* sections per frame (`mesh_defer::INLINE_CAP`); the section that crosses it is finished.
  Edit sections (not fill picks) stay meshed in their frame as vanilla does. A capped section with no job gets one again (`rush`), nothing is withdrawn.
  Nearest-first is the pick order of `take_next` (visible first, then nearer), which the deferred list keeps.
- Chunk apply cap = 64 columns per frame (`CHUNK_APPLY_CAP`, `game/remote.rs`) on top of the 1 ms time budget; not while the download screen is up.
  The time budget only covers the insert itself (3 us a column), not the events after it (about 8 us more), which is what a 300-column frame cost.
- The slot re-target of a camera jump (`sort_chunks`) cannot move to the sort worker (it changes the renderer's maps); its per-slot `replace(key, None)`
  is replaced by `blank_slot` when no mesh exists for the key (same state, proven by `a_blanked_slot_is_what_the_full_replace_leaves`). No setting: it is
  an exact shortcut, not a behaviour. The distance re-sort of a jump already ran on the async sort worker.
- The Vulkan render thread (emulator worker) gets the frame thread's priority (`main_priority.rs`, `MC_MAIN_PRIO=0` turns both off). Measured: no
  difference in the (EcoQoS/BelowNormal) bench process; kept because the frame thread waits for it at every swap. Revert if a user build shows a problem.
- New flight/frame-log columns (only with `MC_FRAME_LOG`): `#rt_*_us`, `#emu_wait_max_us` (+ a `[hitch]` stderr line with the file:line of any wait of
  5 ms or more), `#emu_pickup_us`, `#emu_lock_us`, `#emu_sleep_us`, `#emu_park_to`, `#off!<span>` (wall minus CPU of a span, 1 ms and up).
  `MC_EMU_SYNC_TRACE=1` now also prints the waits by place.
- Not done: the one-time 37-211 ms render-thread blocks of the first world frames (join), and the OS wake-up latency of a sleeping render thread on a
  saturated machine (see the report): no safe cure found without spinning a core.
