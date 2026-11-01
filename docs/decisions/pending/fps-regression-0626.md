# fps regression v0.6.24 -> v0.6.26 and smoother loading (2026-11-01)

User report: a 5600X + RTX 3050 fell from ~600 to under 300 fps between v0.6.24 and v0.6.26.

## Cause (measured on the PC, Vulkan, render distance 12, standing, Max FPS unlimited, 854x480, 300 ticks)
The terrain audit's book scan (RENDER-AUDIT, 7c1fc52e2 made it a step of 1/64 of the book in EVERY frame) cost the emulator worker
thread (`emu_worker_cpu`, the thread that records the terrain passes, which paces the frame) 0.41 ms a frame:
v0.6.24 1750-1830 fps (worker 0.27 ms), v0.6.26 1170-1200 fps (worker 0.71 ms). A bisect with switches (listed-id judge, book scan,
graph audit, descriptor writes + table flush): only the book scan mattered (off: 1887 fps); the other parts each cost under 0.03 ms.
Fix: the scan takes 16 slots every 4th frame (`audit::STEP_SLOTS`, `STEP_FRAMES`): a pass over a 6000-slot book is 1500 frames. Back at
v0.6.24 level (worker 0.29-0.33 ms, wall p50 0.46 vs 0.45 ms, interleaved A/B on a loaded PC).

## Loading new terrain (flying 0.6 blocks/tick into ungenerated land, 800 ticks)
The fill budget of 6 ms a frame (chunk-load-speed, 2339c9651) made 1300 frames of 800 longer than 5 ms (11.6 s of the 40 s): fps 902, p99 7.6 ms.
Now: budget = 40 % of the smoothed frame length, 1.5 to 6 ms (`fill_budget::budget_ms`); once a `compileChunks` call took no section in view, the
rest of the frame gets a third of the budget (`INVISIBLE_SHARE`): the sections in view come first (they already sorted first in `take_next`),
out-of-view ones only fill what is left. Result: 164 frames over 5 ms (1.2 s), fps 1466, p99 3.3 ms; the shares of sections meshed at second 4/23/27 of the join fill are unchanged
(50 % at 4.7 s vs 4.4 s, 90 % 23.3 s, 100 % 27.4 s: arrival-bound). v0.6.24: 121 frames, p99 3.0 ms.

## Render distance table (PC, Vulkan, 854x480, Max FPS unlimited, vsync off, background window; one run per cell, other agents' load on the PC)
old = v0.6.24 (be115346a), v26 = before the fix (f5f5af73f build), fix = this branch. Standing = the 200 ticks before the flight (fill done or nearly: at 24 and 32 the world is still
filling at the end of the warm-up); flying = 600 ticks at 0.6 blocks/tick into ungenerated land. fps / frame ms p50 / p99.

| render distance | state | old | v26 | fix |
|---|---|---|---|---|
| 12 | standing | 2793 / 0.31 / 1.97 | 1383 / 0.69 / 1.93 | 2714 / 0.33 / 1.55 |
| 12 | flying | 2311 / 0.38 / 1.95 | 1163 / 0.68 / 6.64 | 2132 / 0.34 / 2.15 |
| 16 | standing | 1392 / 0.57 / 2.83 | 836 / 0.87 / 8.50 | 1361 / 0.47 / 3.77 |
| 16 | flying | 1599 / 0.54 / 2.34 | 862 / 0.84 / 7.31 | 1372 / 0.52 / 2.75 |
| 24 | standing | 1014 / 0.83 / 3.03 | 565 / 1.70 / 3.27 | 960 / 0.96 / 2.92 |
| 24 | flying | 799 / 1.09 / 4.33 | 326 / 1.69 / 13.57 | 556 / 1.44 / 7.22 |
| 32 | standing | 450 / 2.05 / 4.43 | 52 / 18.96 / 25.17 | 476 / 1.95 / 4.46 |
| 32 | flying | 527 / 1.68 / 5.01 | 38 / 25.05 / 42.33 | 312 / 2.62 / 18.23 |

Reading it: v26 loses 40-50 % standing at 12-24 and collapses at 32 (52 fps: the audit scanned 1/64 of a much larger book every frame); the fix is back at v0.6.24 level
standing. Flying at 24 and 32 the fix is below v0.6.24 for a reason that is not a cost: v0.6.24 meshes one section a frame (1.0) and has fewer sections loaded
(1330 drawn at 24 against 1737), the fix meshes 7 a frame and fills the view faster, so it draws more terrain and pays the meshing; its p99 (7 ms at 24, 18 ms at 32) is the
hitch of that, against 13.6 and 42 ms before the fix. One more pass on the fill (a lower floor than 1.5 ms, or fewer inline meshes) would narrow it; not done.

## Decisions
- No setting (user 2026-11-01): the audit stays always on, its cost is now a few microseconds a frame.
- Tuning numbers (1.5 ms / 6 ms / 0.4 / 0.35) come from a 5-point sweep (6/6, 6/1, 3/1, 2/0.5, 1.5/0.5 ms): frames over 5 ms 1326, 966, 244, 200, 116.

## Open
- During a flight v0.6.24 meshed about 60k sections in 800 ticks, v0.6.26 about 111k (`#sections`, picks incl. empty ones): not looked into
  (ring rule / chunk send rate suspects); the frames are fine now.
- The graph audit (every 3rd frame, up to 2 sections x 48 rays) is under 0.03 ms a frame on the main thread here; left as it is.
