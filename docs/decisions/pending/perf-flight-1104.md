# PERF-FLIGHT-1104: where the 15-20 ms frames of the user's flight record go

Status: instrumentation landed; cause NOT found (needs the user's PC, see "Measure on the PC").

## What the old record measured
`flight::frame_end` was called in `frame()` BEFORE the limiter wait, the buffer swap (with `emu_thread`: queueing the frame's end and waiting for
the frame before it to be presented) and `sync_frame_rate`. So the "frames of work" were ticks + chunk pump + world + GUI of the main thread,
INCLUDING the main thread's waits for the emulator worker at sync points (`Emu::lock` / `drain`), which are GPU-bound waits when the worker sits in
`vkWaitForFences` / `vkAcquireNextImageKHR`. With `fps_limit` None the Smooth limiter does not sleep (`pace(None)` returns 0), so the limiter is not
in the old figure. The swap/present wait was not in it either.

## What the record has now (decision: always on, same switch as the recorder)
`== frame stages ==` section per capture: per frame `work` (frame start to after the swap, limiter sleeps taken out), `total`, `gap` (frame start to
frame start), and the stages ticks / net / pump / world / cull / terrain / entities / particles / gui / swap / limiter / emu_wait / emu_syncs /
rt_busy / rt_fence / rt_acquire / rt_submit / rt_present / gpu / body / n_ticks; avg / median / p99 / max, frames with ticks vs without, a
"waits inside the work" line, the last 120 frames in full.
- Cost: ~20 spans -> one `Instant` pair each (only the ~10 named in `flight::stage_of`), a dozen relaxed atomics, 8 clock reads in render-vk
  (`frame_times`), one `take_emu_stats` per frame. Measured no change in the headless run.
- GPU timestamps (2 queries per frame, `gpu_timer`) are now requested whenever the recorder is on and the window is not offscreen.
- `MC_FLIGHT_SAVE_AT_EXIT=1` writes the record at normal exit (headless runs). `tools/scripts/flight_repro.sh` is the Azure repro / soak.

## Azure findings (lavapipe, loaded VM: spans are meaningful, GPU numbers are not)
- Dedicated server on 127.0.0.1, client RD 16 (soak1: 60 teleports over 6 spots, 12.7k frames): per-bucket means of ticks, net tick, world,
  terrain, entities, particles, gui, cull show NO growth over the run; client RSS flat (~540 MB over 190 teleports).
- A tick frame costs ~3.5 ms more than a frame without a tick (net tick 1.2 ms of it at RD16 with fresh terrain): the 15/15/18-19 cadence of the
  user's record is "every third frame has a tick" (50 ms / 16 ms), the 15 ms base is therefore a per-frame cost, not a per-tick one.
- No per-frame cost scaling with remote-server state found in the main-thread spans.

## Hypotheses left (need the real GPU / Windows)
1. The 15 ms base is a wait for the emulator worker (sync points) on a GPU-bound frame: `emu_wait` and `rt_fence` in the new table say so.
2. A timed wait that rounds to the 15.6 ms Windows timer tick: the game only raises the timer resolution when the high-resolution waitable timer is
   missing (`frame_limiter.rs`); `Condvar::wait_timeout(2 ms)` in `emu/thread.rs::wait_until` would then sleep 15.6 ms on a lost wake (the protocol
   looks sound, the window is tiny).
3. v0.6.30 vs v0.6.31 differ (PERF-GEN-3 etc.), so session length is confounded with the version.
