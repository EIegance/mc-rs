# Frame limiter: vanilla `Display.sync` vs the smooth limiter (CROSSROADS frame-limiter)

**Question.** Which limiter, and where does the smooth one wait, so that the frame-time line is flat? The default (provisional) is
`frame_limiter=smooth`, `limiter_point=before_present`; one line in `gfx_options.rs` / the launcher flips it.

**Options** (all with the same cap; no pixel changes in any of them: the scenes stay at 0.000 %):
- `vanilla`: the original's sync (anchored to the end of the last frame, `Thread.sleep`).
- `smooth` + `before_input`: waits where the frame starts (before the queued input is read). The brief's first default.
- `smooth` + `after_present`: waits right after the buffer swap.
- `smooth` + `before_present`: waits right before the buffer swap (RTSS's and NVIDIA's place).

**Setup.** `tools/scripts/limiter_bench.py` (reproduces everything): the performance track's bench world (seed 4242, view distance 10,
far render distance, 1280x720, Max FPS in the game's options, no vsync), Rust release build with the performance layer, RTX 4060 Ti.
*Fixed* = the camera standing still (path ticks 100 to 600, terrain settled; about 9500 frames at 144); *moving* = the 360 degree
look-around and the 400-tick flight. Frame time = the interval between two buffer swaps (`#swap_t_us` of the frame log). The 1 % low is the
frame rate of the slowest 1 % of the frames. "start sd" = the standard deviation of the interval between frame *starts*. Other load on
the PC: the user's own Java Minecraft (javaw) was open and idle, no other agent ran a GPU job; the table is one run per cell
(two cells, smooth-60 and smooth-144 `before_input`, had a one-off stall in a first run and were run again).

| scene | case | limiter / point | cap | mean ms | fps | stddev ms | p99 ms | max ms | 1% low fps | start-interval sd ms |
|---|---|---|---|---|---|---|---|---|---|---|
| fixed | vanilla-60 | vanilla / - | 60 | 16.664 | 60.0 | 2.142 | 21.56 | 26.09 | 43.9 | 0.411 |
| fixed | vanilla-120 | vanilla / - | 120 | 8.333 | 120.0 | 1.699 | 13.26 | 16.36 | 71.0 | 0.227 |
| fixed | vanilla-144 | vanilla / - | 144 | 6.952 | 143.8 | 1.577 | 12.03 | 14.03 | 78.5 | 0.349 |
| fixed | smooth-60 | smooth / before_input | 60 | 16.666 | 60.0 | 2.016 | 21.63 | 24.49 | 44.4 | 0.020 |
| fixed | smooth-120 | smooth / before_input | 120 | 8.349 | 119.8 | 2.237 | 14.85 | 24.11 | 59.4 | 0.486 |
| fixed | smooth-144 | smooth / before_input | 144 | 6.943 | 144.0 | 1.655 | 12.09 | 14.81 | 77.8 | 0.151 |
| fixed | smooth-bp-60 | smooth / before_present | 60 | 16.667 | 60.0 | 0.128 | 17.08 | 17.38 | 58.3 | 0.218 |
| fixed | smooth-bp-120 | smooth / before_present | 120 | 8.333 | 120.0 | 0.039 | 8.41 | 9.61 | 117.7 | 0.069 |
| fixed | smooth-bp-144 | smooth / before_present | 144 | 6.944 | 144.0 | 0.052 | 7.04 | 8.29 | 139.3 | 0.069 |
| fixed | smooth-after-144 | smooth / after_present | 144 | 6.943 | 144.0 | 1.453 | 11.64 | 13.33 | 81.3 | 0.073 |
| fixed | unlimited | smooth / before_input | unlimited | 1.734 | 576.8 | 1.077 | 6.00 | 8.73 | 145.5 | 1.078 |
| moving | vanilla-60 | vanilla / - | 60 | 16.667 | 60.0 | 1.802 | 22.15 | 27.61 | 42.0 | 0.234 |
| moving | vanilla-120 | vanilla / - | 120 | 8.335 | 120.0 | 1.699 | 13.31 | 15.48 | 70.9 | 0.235 |
| moving | vanilla-144 | vanilla / - | 144 | 6.953 | 143.8 | 1.558 | 11.59 | 17.91 | 77.0 | 0.288 |
| moving | smooth-60 | smooth / before_input | 60 | 16.668 | 60.0 | 1.586 | 20.99 | 24.84 | 45.5 | 0.021 |
| moving | smooth-120 | smooth / before_input | 120 | 8.336 | 120.0 | 2.171 | 14.96 | 19.91 | 61.6 | 0.373 |
| moving | smooth-144 | smooth / before_input | 144 | 6.946 | 144.0 | 1.511 | 11.56 | 20.34 | 76.6 | 0.197 |
| moving | smooth-bp-60 | smooth / before_present | 60 | 16.667 | 60.0 | 0.072 | 16.96 | 17.28 | 58.6 | 0.118 |
| moving | smooth-bp-120 | smooth / before_present | 120 | 8.333 | 120.0 | 0.135 | 8.47 | 13.10 | 113.4 | 0.221 |
| moving | smooth-bp-144 | smooth / before_present | 144 | 6.944 | 144.0 | 0.114 | 7.03 | 10.05 | 134.3 | 0.125 |
| moving | smooth-after-144 | smooth / after_present | 144 | 6.945 | 144.0 | 1.508 | 11.73 | 17.96 | 77.7 | 0.170 |
| moving | unlimited | smooth / before_input | unlimited | 1.426 | 701.1 | 1.006 | 5.52 | 14.22 | 142.2 | 1.008 |

Charts (one line per case, frame times of 600 consecutive frames, same y axis, dashed = the target): `fixed-60.svg`, `fixed-120.svg`,
`fixed-144.svg`, `moving-60.svg`, `moving-120.svg`, `moving-144.svg` in this folder. Unlimited for reference: 577 fps fixed, 701 moving.

**What the numbers say.**
- The mean is exact with every limiter (60.0 / 120.0 / 144.0 fps), so the cap itself is not the problem.
- `before_present` is flat: standard deviation 0.04 to 0.13 ms against 1.5 to 2.2 ms for vanilla, p99 within 0.1 to 0.5 ms of the period
  (vanilla: 5 ms over), 1 % low 118 fps at a 120 cap (vanilla 71), 139 at 144 (vanilla 78), max 8.3 ms at 144 (vanilla 14 to 18).
- `before_input` makes the frame *starts* flat (start sd 0.02 to 0.5 ms against vanilla's 0.2 to 0.4) but the swaps are as uneven as
  vanilla's (sd 1.5 to 2.2 ms): they follow the time each frame takes to draw, which varies by several milliseconds (tick frames,
  chunk uploads). It is not worse than vanilla, but on a frame-time graph it is not flatter either. `after_present` is the same.
- Price of `before_present`: the input a frame uses is read when the frame starts, right after the previous swap, so it is about one
  period older when the frame is shown (6.9 ms at 144, 16.7 ms at 60) than with `before_input` (about the drawing time, 2 to 5 ms). That is
  the same trade RTSS's default makes; a limiter that waits at the start for the predicted drawing time (Reflex style) would get both
  and is a possible next step.

**Recommendation.** `smooth` + `before_present` as the default (what the user asked for: a flat line). `before_input` stays one choice
away for anyone who prefers the freshest input over the flat graph.
