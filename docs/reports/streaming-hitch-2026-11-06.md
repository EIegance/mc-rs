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
