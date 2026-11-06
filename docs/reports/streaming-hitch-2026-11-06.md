# Streaming hitches, 0.6.33 vs main (2026-11-06)

Where do the frame-time dips while chunks stream in come from now, after the client perf work C2-C5 and C7?
Measured with `tools/scripts/load_hitch_bench.py` on the user's PC (RTX 4060 Ti), single-player, Vulkan, unlimited fps.

## Setup

- A = build 0.6.33 (`5a4b6369`), B = main (`a8cd69506`: C2-C5, C7 incl. the toroidal window, default on).
- Both built `cargo build --profile dist -p client --features client/perf-layer,client/vulkan,client/mimalloc` (the player-build profile and
  features of `package_personal.py`), in `target/hitch-A` and `target/hitch-B`.
- World: the shared bench world (seed 4242, view 32 round the spawn), a fresh copy per run. Window: 600 warm ticks, then 300 ticks (15 s) flying
  1 block/tick along +x; stats are over the frames of the flight (`#bt` in the flight). The test window is started by `bgproc` (no focus, `MC_NO_FOCUS=1`).
- Order interleaved A/B (the first of each pair alternates). Rounds: RD 12 and 24 seven, RD 16 and 32 four. `tp`: RD 16 and 32, two runs per build,
  three 1000-block teleports into ungenerated terrain plus the return (400 ticks settle).
- Load: no other `mc-client` ran during any run (the bench waits for idle); the GPU read 1 % before each run; other agents' `rustc` (0-3 processes)
  was running at times (not logged for rounds 0-1).
- `tp` needed a bench fix: the bench world has cheats off, so `/tp` answered "no permission" and the old `tp` mode only measured the join.
  `allow_commands()` in `load_hitch_bench.py` now sets `allowCommands` in the copy.

## Flight, pooled over all rounds (ms per frame, flight window)

| RD | build | runs | frames | avg | p50 | p99 | p99.9 | max | >16.7 | >25 | >33 |
|---:|:--|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 12 | A | 7 | 219849 | 0.479 | 0.44 | 1.24 | 2.55 | 35.5 | 1 | 1 | 1 |
| 12 | B | 7 | 208847 | 0.504 | 0.46 | 1.46 | 4.07 | 37.8 | 14 | 4 | 1 |
| 16 | A | 4 | 109401 | 0.550 | 0.51 | 1.45 | 2.91 | 37.4 | 2 | 2 | 2 |
| 16 | B | 4 | 107853 | 0.558 | 0.51 | 1.51 | 3.13 | 10.9 | 0 | 0 | 0 |
| 24 | A | 7 | 130748 | 0.806 | 0.71 | 2.43 | 4.60 | 26.0 | 1 | 1 | 0 |
| 24 | B | 7 | 114221 | 0.922 | 0.71 | 3.95 | 23.0 | 137.7 | 202 | 97 | 52 |
| 32 | A | 4 | 52316 | 1.151 | 1.00 | 3.47 | 6.43 | 42.9 | 5 | 1 | 1 |
| 32 | B | 4 | 52132 | 1.155 | 1.00 | 3.75 | 6.47 | 22.9 | 4 | 0 | 0 |

Per-run medians (the typical run) are the same for both builds: avg 0.48 / 0.55 / 0.78-0.81 / 1.13-1.14 ms at RD 12 / 16 / 24 / 32, p99 1.2 / 1.4 /
2.0-2.5 / 3.4-3.5 ms, 0 frames over 16.7 ms at RD 12-24 and 1 at RD 32 (the path-end frame, see cause 3).

B's bad rows come from three runs (`B-sp-12-1`: 13 frames >16.7; `B-sp-24-0`: 192, max 138 ms; `B-sp-24-4`: 8, max 49 ms). Without those three runs:

| RD | build | frames | avg | p50 | p99 | p99.9 | max | >16.7 | >25 | >33 |
|---:|:--|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 12 | B | 189842 | 0.476 | 0.44 | 1.22 | 2.53 | 37.8 | 1 | 1 | 1 |
| 24 | B | 97243 | 0.774 | 0.70 | 2.06 | 4.03 | 43.3 | 2 | 2 | 2 |

So B = A within noise for the typical run; in 3 of 22 B runs against 0 of 22 A runs a long stall appeared (A had one bad `tp` run, below).
22 runs per build is too few to call that a regression, but it needs a rerun with the extra spans below.

## What carries the frames over 25 ms (B, flight, all 22 runs: 101 frames)

| class (by the frame's own columns) | frames | wall ms | where |
|:--|--:|--:|:--|
| blocked in swap / present (`#swap_us` and `#emu_wait_us` >= half the frame; CPU ~1 ms) | 47 | 1982 | the render thread (emulator worker) took 20-115 ms |
| blocked in the frame outside swap and outside any CPU span (CPU < half the frame) | 33 | 1694 | un-named wait of 30-60 ms inside `runGameLoop` |
| main-thread CPU | 17 | 593 | per frame: `mesh_inline` 12.1 ms, `integrate` 8.9, `mesh_upload` 8.2, `rp_sink` 5.7 (`updatechunks` 21 as the parent) |
| between frames (event loop / OS, `#in_frame_us` < 30 % of wall) | 4 | 169 | outside the game loop |

The first three rows are entirely in the three suspect runs; the clean B runs have only 3 "between frames" frames over 25 ms. A: 4 frames over 25 ms in 22
runs, all "between frames", plus one 26 ms `terrain` / `sort_chunks` frame (cause 3).

Frames over 10 ms in the clean runs (flight, no suspect run): A 13 CPU-bound frames (all `terrain` 7-20 ms with `sort_chunks` 7-19 inside), B 10 + 1
(`ticks`). Nearly all of them are the **last frame of the path (bt 900)** at RD 24 and 32, and they are the same size in A and B (RD 24: 10.0-10.5 ms of
`sort_chunks` in both; RD 32: 13.1-14.8 ms in both). The flight itself (bt 600-899) has only 2-3 CPU frames of 9-10 ms per build (`ticks` 3-6 ms + `terrain` + `net_tick`), none over 10 ms.

## Teleport (`tp`), RD 16 and 32, two runs per build

The join fill (first window; 700 chunks at RD 16, 4225 at RD 32): 1 frame of 31-34 ms at RD 16, 2-3 frames of 55-58 ms at RD 32, identical in A and B, in
every run. All with CPU < 4 ms and `#in_frame_us` = wall: the main thread sits ~30-55 ms inside the frame outside any span, right at the first chunks. The
join frame itself costs 62-66 ms of CPU at RD 32 in both builds (`ticks` 31.7, `world` 29, `terrain` 27.6, `sort_chunks` 23.9, `rp_slot` 10.8).

Jumps (3 teleports + return, 4 windows each, frames in the windows of chunk arrival):

| RD | run | frames | avg | p50 | p99 | max | >16.7 | >25 | >33 |
|---:|:--|--:|--:|--:|--:|--:|--:|--:|--:|
| 16 | A | 49001 | 0.407 | 0.35 | 1.45 | 7.5 | 0 | 0 | 0 |
| 16 | A2 | 43697 | 0.421 | 0.36 | 1.40 | 14.3 | 0 | 0 | 0 |
| 16 | B | 52150 | 0.403 | 0.35 | 1.31 | 12.9 | 0 | 0 | 0 |
| 16 | B2 | 51906 | 0.418 | 0.35 | 1.52 | 44.2 | 1 | 1 | 1 |
| 32 | A | 29342 | 1.080 | 0.74 | 4.56 | 50.5 | 25 | 13 | 4 |
| 32 | A2 | 28548 | 0.913 | 0.69 | 3.17 | 37.7 | 1 | 1 | 1 |
| 32 | B | 14371 | 1.880 | 0.92 | 15.6 | 372.3 | 129 | 63 | 40 |
| 32 | B2 | 25959 | 0.959 | 0.72 | 3.32 | 17.4 | 1 | 0 | 0 |

One bad run at RD 32 in each build (A: 18 of 25 frames blocked in swap, 6 CPU; B: 52 swap, 53 un-spanned wait, 24 CPU), the other run of each is clean.
The big frames of a clean jump are CPU: the first jump at RD 16 has one frame with 250-312 chunks applied (`ticks` 7.5-10.4 ms, `net_tick` 2-5,
`remesh` 1.2-2.6; 12.9-14.3 ms wall); at RD 32 the first jump has `ahead_start` 9.3 + `updatechunks` 9.7 = 16.5-21 ms (B, B2) against `updatechunks` 5.6
+ emulator 5.2 = 16.4 ms (A). Fill times (time to 50 / 90 % of the sections meshed): RD 32 jumps 4.5-6.2 / 6.7-9.4 s in B, B2 against 4.3-7.4 / 6.0-9.5 s in A, A2
(no difference); RD 16: 1.7-5.7 / 4.8-9.4 s both.

## The three causes of the hitches now

1. **The main thread waits, not works** (about 3.7 s of the 4.4 s of >25 ms frames in B; 18 swap-blocked frames in A's bad tp run; every join fill).
   Swap / present waits of 20-115 ms (render thread) and 30-60 ms un-named waits inside the frame with CPU < 3 ms. It is intermittent (3 of 22 B flight runs, 1 of
   2 B and 1 of 2 A runs at RD 32 tp), in both builds. The frame log cannot say what it waits on (GPU queue, buffer growth, a lock, the OS); it may be
   machine noise on a shared PC, it is the biggest share of the bad frames either way.
   Fix idea: add `frame_log` spans around the Vulkan acquire / submit / fence / buffer-growth calls and around the main thread's lock and channel waits, then pre-size the
   terrain pools at the join and on a view change.
2. **Main-thread meshing fallback** when the mesh workers lag: `mesh_inline` 12 ms + `integrate` 9 + `mesh_upload` 8 + `rp_sink` 6 per bad frame, 17 frames of
   26-138 ms in `B-sp-24-0`, and `updatechunks` up to 29 ms (`defer_rush` / `Step::Inline` in `integrate_deferred`); a milder form (4-9 ms) in `B-sp-12-1`.
   Seen only in B (2 of 22 runs); the A runs never did it. A weak or busy CPU will look like this run.
   Fix idea: give the inline meshing a hard per-frame time budget (about 2 ms, nearest sections first) and let the rest wait for the workers.
3. **A full `sort_chunks` + `terrain` re-sort on a large camera jump**: 10-11 ms at RD 24, 13-15 ms at RD 32 (the path-end frame), 24 ms of `sort_chunks`
   in the 62-66 ms join frame at RD 32, plus the chunk-burst frame (`ticks` 7-10 ms with 250-312 chunks, `ahead_start` 9 ms) after a teleport. Same size in A and B:
   the toroidal window (C7) removed the per-step cost, not the jump cost (the flight itself shows no `sort_chunks` spike in either build).
   Fix idea: run the jump re-sort on the async sort worker (or spread it over a few frames) and apply at most N chunks of a bulk packet per frame.

## Reading

On this PC the streaming flight does not reproduce "800 -> 60 fps": the typical frame stays under 4 ms (p99) up to RD 32, and A and B are equal. The 16.7 ms frames
that remain are the join, a teleport or a long stall (waits, or mesh fallback under load). The bench world is pregenerated and the fast CPU hides worker lag;
a weaker CPU or a busy one (as in `B-sp-24-0`) is the likelier source of the user's dips, so cause 2 and the waits of cause 1 are the ones to chase.

Raw data: `U:/mcwt/agent-af50b28abcd6c9abe-bench/results/*.frames` (A- and B- prefixes; `tp` as A, A2, B, B2).
Tools: `python -I tools/scripts/load_hitch_bench.py spans B-sp-24-0` (set `MC_CI_DIR=U:/mcwt/agent-af50b28abcd6c9abe-bench`).

---

# After: the three fixes (2026-11-06, branch `worktree-agent-a64f01164eeed25af`)

A = main `d5dd9e466`-equivalent code (build `hitch2-A`), B = this branch (`hitch2-B`), both `--profile dist --features client/perf-layer,client/vulkan,client/mimalloc`.
Same bench world and driver as above, interleaved A/B, no other `mc-client` running, GPU 1 % before each run; the Shine agent's GPU load was not seen (`nvidia-smi` read 1 %),
other agents' `rustc` ran at times during the earlier diagnosis builds, not during the final runs. Raw data: `U:/mcwt/agent-a64f01164eeed25af-bench/results/` (A-, B- prefixes).

## Cause 1, named: the wait is the render thread being scheduled late, not Vulkan, not a lock, not a buffer

New frame-log columns (`MC_FRAME_LOG`): `#rt_fence/acquire/submit/present_us` (the renderer's blocking calls), `#emu_wait_max_us` + a `[hitch]` line with the file:line of any
sync wait of 5 ms or more, `#emu_pickup_us` (a block handed to the render thread until it takes it), `#emu_lock_us` (its wait for the emulator lock), `#emu_sleep_us`,
`#emu_park_to`, and `#off!<span>` (wall minus CPU of each span). Findings (B0 diagnostic build, 8 flights RD 24/32 + 2 tp, then the same with 24 busy processes):

- Idle machine, 8 flights: no stall in the flight; the only waits of 11-211 ms are in the first frames of the world join (`emu/mod.rs:817`, the frame's end wait, and
  `emu/api.rs:376` GenTextures at startup): the render thread running its first big blocks. One-time, same in A and B.
- With every core busy (24 spinners, the stand-in for another agent's `rustc`): 13-20 frames over 25 ms per 15 s flight at RD 24, and 85 % of their time is the main
  thread waiting at the swap for the previous frame's end. In those frames the render thread's work is 1-3 ms, `rt_fence/acquire/submit/present` are 0, the lock wait is 0,
  but `#emu_pickup_us` is 20-50 ms and equals the swap wait: the render thread slept on its condition variable and took 20-50 ms to run again after the wake-up
  (the frame thread's parks end by their 2 ms timeout 10-20 times). It is the OS giving a woken thread a core, not a fence, an image or a buffer growth.
  Per-span `#off!` shows the rest is the same thing on the frame thread (`net_tick`, `chunk_pump`, `terrain` descheduled mid-span).
- What was done: the render thread now runs at the frame thread's priority (`main_priority.rs`, one step above normal; `MC_MAIN_PRIO=0` turns both off). In the bench
  (bgproc starts the game at BelowNormal, which also decides the spinners' class) the load runs were bimodal with or without it (3-4 or 13-19 frames over 25 ms), so
  the priority is unproven here; it is kept because it costs nothing. No fix that removes the wake-up latency without spinning a core was found.

## Cause 2: inline meshing cap (`mesh_inline_cap`, default on, `MC_MESH_INLINE_CAP`)

`integrate_deferred` meshes at most 2 ms (`mesh_defer::INLINE_CAP`) of waiting sections per frame in pick order (visible first, nearest next); past that a section keeps
waiting, a section with no job gets one again, nothing is withdrawn from a worker. Edits stay inline. The cause-2 run of the first report (`B-sp-24-0`) did not
reappear in the 22 clean runs of this round, so there is no before/after of the 12 ms frames; the cap is tested as a rule (`the_inline_cap_stops_...`) and the
loaded runs show `#defer_capped` in the frame log. Not measured as a gain.

## Cause 3: jumps

- `sort_chunks` of a jump (the slot re-target, not the distance sort, which already ran on the async sort worker): every recycled slot ran the full `replace(key, None)`
  (9 hash operations); a slot whose new key has no mesh now takes `blank_slot`, the same state by construction and by `a_blanked_slot_is_what_the_full_replace_leaves`.
  Path-end frame of the flight (18 720 slots moved at RD 32): `sort_chunks` 14.0 / 13.4 ms -> 1.3 / 1.5 ms, frame 19.0 / 20.0 -> 6.2 / 7.1 ms. RD 24: 10.0 -> 4.8 ms frame.
  Join frame at RD 32: `sort_chunks` 51-54 ms -> 4.6 / 3.7 ms.
- Chunk burst (`chunk_apply_cap`, default on, `MC_CHUNK_APPLY_CAP`): at most 64 columns a frame go into the world (the time budget only covered the insert, 3 us a column, not
  the events after it, 8 us more). First teleport at RD 16: 312 / 273 chunks in one frame (11.2 / 12.5 ms wall) -> 64 a frame (4-6 ms); RD 32: 192 -> 64 (14.5 -> 10 ms).
  Same chunks, same order (`the_apply_cap_spreads_a_burst_over_frames_and_the_world_is_the_same`).

## Flight, pooled (idle machine, 4 interleaved rounds per RD, flight window, ms per frame)

| RD | build | runs | frames | avg | p50 | p99 | p99.9 | max | >16.7 | >25 | >33 |
|---:|:--|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 24 | A | 4 | 78701 | 0.765 | 0.69 | 2.03 | 4.22 | 38.7 | 1 | 1 | 1 |
| 24 | B | 4 | 78273 | 0.769 | 0.69 | 2.06 | 3.94 | 6.6 | 0 | 0 | 0 |
| 32 | A | 4 | 53937 | 1.116 | 0.97 | 3.46 | 6.25 | 36.5 | 6 | 2 | 2 |
| 32 | B | 4 | 53853 | 1.118 | 0.98 | 3.38 | 5.42 | 10.5 | 0 | 0 | 0 |

(A's 36-39 ms frames are the OS "between frames" kind and the 20 ms path-end `sort_chunks` frames; B's maxima are 5.6-10.5 ms in all 8 runs.) Average and p50 are equal.

## Teleport (`tp`), 2 runs per build

Jumps (3 teleports + return): RD 16 A 0 / 1 frame over 25 ms (max 12.5, 41.9), B 0 / 1 (max 5.4, 45.6); RD 32 A 1 / 1 (36.5, 44.4), B 1 / 1 (40.3, 38.0). The remaining >25 ms frame
of every run is "between frames" (outside the game loop, `#in_frame_us` < 30 % of the wall) in both builds. Join: identical (31-32 ms RD 16, 53-58 ms RD 32, the render thread's first blocks).

## Loaded machine (24 busy processes, RD 24, 3 interleaved rounds)

A: 9 / 14 / 15 frames over 25 ms, max 38.8 / 53.7 / 38.7. B: 12 / 3 / 10, max 58.5 / 32.2 / 52.0. Pooled p99 10.4 -> 8.3 ms, >25 ms 38 -> 25 frames, but the spread inside each build
is larger than the difference: not a measured gain. With every core taken the render thread's wake-up decides the frame, see cause 1.

## Not fixed

The one-time render-thread blocks of the first world frames (37-211 ms at the join) and the wake-up latency of a sleeping render thread on a saturated machine.
