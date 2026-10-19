## D-pending: FPS slider and smooth frame limiter (VK-F)

**What.** Three graphics-file keys (`gfx_options.rs`, launcher "Graphics (Rust client)" group): `fps_limit` (10..1000 or `unlimited`;
the launcher slider is 10..260 step 10 plus an Unlimited notch, and a "Max FPS from the game" checkbox that leaves the key out),
`frame_limiter` = `smooth` (default) | `vanilla`, `limiter_point` = `before_present` (default) | `before_input` | `after_present`.
`crates/client/src/frame_limiter.rs`: `Pacer` (pure deadline arithmetic in ns, fake-clock tested), `Limiter<W: Waiter>`,
`SysWaiter` (Windows: `CreateWaitableTimerExW(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)` for the bulk, spin for the last 0.5 ms; fallback
`timeBeginPeriod(1)` + `Sleep` with a 1.8 ms spin; other OS: `thread::sleep` + spin).

**Semantics.**
- Absent `fps_limit`: the target is vanilla's (`getTargetFrameRate` of the Performance option: Max none, Balanced 120, Power saver 35);
  present: it replaces it. The title screen keeps vanilla's 35 (lower limits still win). `--uncapped-fps` = unlimited. The background
  cap (`bg_fps`) still lowers the target. Screenshot / scene runs always use the vanilla limiter.
- Pacing: next deadline = last deadline + period; later than one period -> resync to now (no burst); a period change keeps the anchor;
  an unlimited frame drops it. Vsync on: a cap applies only if below the display's refresh rate (queried from the monitor every 240
  frames; unknown refresh -> the cap stays). The vanilla limiter keeps its old code (target from `fps_limit` if set), no vsync rule.
- `before_input` waits in `about_to_wait` (once per drawn frame) before winit pumps the queued input; `after_present` at the end of
  `frame()`; `before_present` just before `swap_buffers` (added beyond the brief, see below).

**Default `before_present` (deviates from the brief's `before_input`, CROSSROADS).** Measured at 60 / 120 / 144 caps
(docs/reports/vk-choices/frame-limiter/frame-limiter.md): `before_input` makes the frame *starts* flat (sd ~0.1 ms) but the swaps - what
RTSS / PresentMon / a frame-time graph show - follow the frame's draw time (sd 1.5-2.2 ms, same as vanilla). `before_present` (RTSS's
place) puts the swaps on the grid: sd 0.04-0.13 ms, 1 % low 118 fps at a 120 cap (vanilla 71). Price: input about one period older
(6.9 ms at 144). The user asked for a flat frame time, so it is the working default; `before_input` is one setting away. Suggested
next step: a Reflex-style wait at the start for the predicted draw time, to get both.

**Alternatives.** `windows` crate (not a dependency; the file uses `extern "system"` like `frame_log.rs`); a limiter thread (no gain);
adaptive spin margin (not needed: the timer is late by 0.1-0.3 ms).

**Evidence.** Unit tests in `frame_limiter.rs` / `gfx_options.rs` / launcher `game.rs`; measurement table and SVG charts in
`docs/reports/vk-choices/frame-limiter/`; `tools/scripts/limiter_bench.py` reproduces them. Frame log gained `#start_t_us` /
`#swap_t_us` (absolute microseconds) for this.
