# THREADS-AUDIT (bug-class audit, read-only, 2026-11-11)

Scope: client main thread, render-vk emu worker, entity-par, mesh-ahead, chunk/net decode, LOD pools, voice + mic, audio, flight
watchdog, integrated server + its IO/watchdog threads. Static reading only (no cargo, no runs). Ranked by likely user impact.

## Findings
1. **HANG, high.** `client/src/integrated_start.rs:45` `h.join()` on the main thread, no timeout, from Save and Quit, leave_world and window
   close (`main.rs:1349`, `:1422`, `:5023`). Once `request_stop()` is set, the server watchdog is muted (`mc-server/src/crash_watch.rs:323`
   `if last == 0 || stopping() { continue }`). Scenario: a server tick that never ends (DEEP-BEACON-HANG class, DEEP-TNT-FREEZE) + the player
   presses Save and Quit or closes the window: the client freezes for good (no frames, and no crash because no helper panicked, `flight.rs:1185`).
   This is a likely answer to the beacon note's open question. Even without a hang, a big world's shutdown save (plus `LodIngest::drop`, up to
   10 s, `mc-core/src/lod_ingest.rs:476`) blocks frames ("Not Responding", 20 s stall reports). Fix: a "Saving world" screen that polls
   `pipe.is_finished()` each frame; keep the watchdog armed while stopping (a longer limit, e.g. 120 s), then `game_crashed` without the join.
2. **FREEZE up to 10 s, medium-high.** `voice/mod.rs:276-279` drops the `Engine` while holding `HOST`. `Engine::drop` joins the voice thread
   (`voice/engine.rs:186`), which can be inside `MicInput::open` (`engine.rs:317`), waiting up to 10 s (`voice/mic.rs:181`), or dropping a cpal
   stream. Trigger: leaving a voice server, turning voice or the mic test off. Fix: `host.take()`, then drop it on a detached `voice-close`
   thread (or set `stop` and don't join).
3. **LEAK, medium.** `voice/mic.rs:187-189`: on a timeout the opener thread is left running (not joined) and `engine.rs:313` tries again every
   2 s, so a stuck device (Bluetooth headset, driver) adds one thread plus one half-open device every 2 s. Fix: one opener at a time, and an
   exponential backoff.
4. **HANG at startup, medium.** `client/src/sound_mixer.rs:685` `rx.recv()` with no timeout while cpal opens the output device: a WASAPI or driver
   hang means no first frame. Also no reopen after the device is lost (only `out_errors` counts it). Fix: `recv_timeout(10 s)`, then
   `NullOutput` (as the mic does), and reopen when the device changes.
5. **Silent stop + 10 s exit wait, medium.** `mc-lod/src/pool.rs:120`: `(job.work)()` runs without `catch_unwind`. A panicking job kills the
   worker and leaves `running` incremented (`:114`/`:121`), so `busy()` stays above 0. The single-thread pools (`lod-live`, `lod-import`,
   `lod-plan`) then stop for good with no log, `LodIngest::drop` spins its full 10 s at every world exit, and `lod_idle` (`mc-server/src/lod_service.rs:366`)
   never holds. Fix: `catch_unwind`, decrement in a guard, `flight::event`.
6. **Data race on disk, medium-low.** `client/src/lod_client.rs:474`: the detached `lod-close` thread keeps writing mips while (a) a quick
   rejoin of the same world opens a second `LodStore` on the same files (`mc-lod/src/store.rs:83`, opened read/write in place, no lock), or
   (b) quitting the game right after leaving ends the process during the write. Fix: a registry of the roots being closed; opening the same
   root waits for (joins) that close; at exit, join with a timeout.
7. **STARVATION, low-medium (to be measured).** `client/src/main_priority.rs:13`: the frame thread and the emu worker run ABOVE_NORMAL whenever
   there are 2+ cores. The integrated "Server thread" (`mc-server/src/integrated.rs:871`) stays at normal. On a 2-4 thread iGPU laptop with
   uncapped fps the two raised threads take the cores, single-player TPS drops, and Windows' anti-starvation boost needs about 4 s. Fix: raise
   only at 4+ cores, or raise the server thread too.
8. **CPU pile-up, low-medium.** `client/src/custom_painting.rs:309` `changed()` starts one full render thread per change. Earlier renders are
   not cancelled (`Working` is not checked), so dragging an option slider runs N renders at once beside the frame. Fix: the `again` flag of
   `view_changed` (`:330`).
9. **STUTTER + crash on poison, low.** `sound_mixer.rs:524`: the cpal callback holds `state` for the whole mix. The main thread takes the
   same lock 10-30 times a frame (`:744-917`) and waits up to one callback; `reload()` under the lock can make the callback underrun. Every
   site uses `.lock().unwrap()`, so one panic in the callback poisons the lock and the next sound call crashes the game. Fix: a lock-free command
   queue (or `try_lock` in the callback), and `unwrap_or_else(into_inner)`.
10. **Main-thread file IO, low.** `sound_mixer.rs:759`: the first play of each SFX reads and decodes the OGG on the frame thread (a hitch at the
   first explosion or door). `:783`/`:835` spawn one unjoined thread per music or record start. Fix: preload, or decode on a worker and play when ready.
11. **Exit hang, low.** `mc-core/src/perf/pool.rs:287`: `Drop` sets `shutdown` only `if let Ok(..)`. With a poisoned lock the workers are never
   woken and the `join` at `:294` hangs. Fix: `unwrap_or_else(into_inner)`.
12. **Watchdog self-deadlock, low.** `client/src/stall_stack.rs:274-301` suspends the main thread, then calls
   `RtlLookupFunctionEntry`/`RtlVirtualUnwind`. If the main thread was suspended inside a panic unwind, or while it held the dynamic
   function-table lock (drivers register JIT tables), the watchdog hangs and no stack report is written (the recorder save before it still
   runs). Fix: copy the context and stack bytes, `ResumeThread`, then unwind the copy.
13. **Frame spike, low.** `client/src/net_client/conn.rs:314`: the TCP `fill` reads until `WouldBlock` with no byte cap. While a fast server
   (localhost/LAN chunk flood) keeps the socket full, the frame thread stays in it. Fix: cap each call (e.g. 1 MiB).
14. **Vulkan external sync, low (not verified).** `render-vk/src/lod/mod.rs:1183`: `Inner::drop` calls `vkDeviceWaitIdle`, which needs every
   queue to be externally synchronised. If the last `Arc<LodRenderer>` (`client/src/lod_draw.rs:62`) is dropped on the main thread while the emu
   worker submits (`render-vk/src/frame.rs:969`), this is a spec violation (a rare crash or device loss at a world switch). Fix: drop it inside `emu.run`.

## Checked and clean
- No cross-thread lock-order inversion found. Two nested pairs are taken on one thread only, and nothing takes them the other way:
  `voice/engine.rs:140` (places then names) and `lod_ingest.rs:642` (ready then region_seen). Storage takes core then disk everywhere
  (`world/storage.rs:130`, `:210`).
- `render-vk/src/emu/thread.rs`: the parked wait has a 2 ms timeout, worker panics are re-raised at the next sync, and `Drop` drains and joins.
  `chunk_decode.rs` (steal policy, `catch_unwind`); `entity_par/pool.rs` (no world reads, a `catch_unwind` per job, off after 3 panics);
  `mesh_ahead.rs:398` never waits for its below-normal workers; the storage IO thread wakes its waiters on a failure; the flight
  watchdog and save use `try_lock`.
- Condvar waits with no timeout (`perf/pool.rs:226`, `storage.rs:625`, `mc-lod/pool.rs:117`, `chunk_decode.rs:125`, the SYNC tests only) are
  all bounded by a job that is guaranteed to finish, or by a failure flag. Only finding 5 breaks that guarantee.
