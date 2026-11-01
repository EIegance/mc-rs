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

## Decisions
- No setting (user 2026-11-01): the audit stays always on, its cost is now a few microseconds a frame.
- Tuning numbers (1.5 ms / 6 ms / 0.4 / 0.35) come from a 5-point sweep (6/6, 6/1, 3/1, 2/0.5, 1.5/0.5 ms): frames over 5 ms 1326, 966, 244, 200, 116.

## Open
- During a flight v0.6.24 meshed about 60k sections in 800 ticks, v0.6.26 about 111k (`#sections`, picks incl. empty ones): not looked into
  (ring rule / chunk send rate suspects); the frames are fine now.
- The graph audit (every 3rd frame, up to 2 sections x 48 rays) is under 0.03 ms a frame on the main thread here; left as it is.
