## D-pending: P18c the crouch camera in LIVE play is the original's, frame by frame (not reproduced; no code change to the camera)

**What.** The user is certain the original eases the first-person camera down on sneak and up on release and that the port snaps. P18b had
proved the ticks (frozen `sim=` scenes). P18c compares the LIVE render path: the real game loop, real timer, partial tick not pinned,
a flat world, the sneak key down for 20 ticks and let go, one line per drawn frame in both clients.

**How.** Original: `SceneShot` `simlive=1` (scene `sim_live_sneak`, `simkeys=10:s;30:`): the timer's partial tick is no longer pinned once the
live ticks run and `Hook.render` (every frame) logs `LIVEFRAME ms tick partial lastY y eye off sneak` (`eye = lastY + (y - lastY) * partial`,
what `GameRenderer.transformCamera` draws). Port: `MC_TRACE_CAM=1` (env-gated, in `render_world` and the remote body tick) logs
`[cam] frame ms age partial eye prev pos off` / `[cam] tick ms age y off sneak`; a scripted window run (`--open new:7:cheats --do`, the
integrated server; `sneak:on` / `sneak:off`, and `hold:42` = the real key path, and a `mc_serve` game via `--connect`) at 60 fps capped, ~100 fps
uncapped. `tools/scripts/check_crouch_live.py` runs both and diffs the two curves per vanilla frame (the eye is linear in the partial tick within
a tick, so the port's frames of the same tick are evaluated at the vanilla partial).

**Result (the two curves, eye relative to the standing eye, ticks after the edge tick + partial).** Before = after: no change was needed.

| x | 0.41 | 1.04 | 1.67 (down) | 0.30 | 0.94 | 1.60 | 2.85 | 4.14 (up) |
|---|---|---|---|---|---|---|---|---|
| vanilla | -0.03261 | -0.08000 | -0.08000 | -0.06542 | -0.03489 | -0.02058 | -0.00629 | -0.00188 |
| port | -0.03261 | -0.08000 | -0.08000 | -0.06542 | -0.03489 | -0.02057 | -0.00629 | -0.00188 |

Max |diff| over all frames of the window: 6.5e-9 going down (56 vanilla frames), <= 8e-6 coming up (57; two runs: 5.4e-6, 7.7e-6; the port's trace prints 5 decimals). Down is
one tick (5.62 -> 5.54: 0.08 over 50 ms), up is the decaying offset 0.048 / 0.019 / 0.008 ...; tick pace 50 ms in both (vanilla 52.2, port 49.9).
No `Teleport` / position correction arrives while sneaking or sneak-walking (integrated or `mc_serve`): `lastY` is never reset.

**Suspects ruled out.** `lastY = y` on the sneak toggle (no: `Entity.baseTick` only), the position packet / prediction (no packet 13 after
the first), the eye height outside the lerp (`transformCamera` adds `eyeHeight - 1.62` = 0), `bobView` (does not read the offset), a step-up
`ySize` smoothing (absent in this jar's `Entity.move`), the perf-layer (meshing / storage only), frame pacing (frames 8-16 ms apart uncapped).

**Regression.** `scene_sim::tests::the_live_crouch_curve_is_the_originals_frame_by_frame`: 24 (tick, partial, eye) triples copied from the
vanilla live log against the port's `WalkClient` ticks and the new free function `lerp_camera` (`Game::camera` calls it), tolerance 1e-6.
Mutants: `tests/mutants/p18c_crouch_camera.py` (13 killed; the two mutants of the one-line `Game::camera` wrapper survive headless -
it needs a window's `Game` - and are covered by `check_crouch_live.py`, so they are not in the file).

**Open.** If the user still sees a snap, it is not the camera state: the next suspects are the machine's actual frame rate during the
dip (3 frames at 60 fps, 1 at 20) and third person (not traced live; same lerp), or a server game with latency. A screen recording of the
port next to the original at the same frame rate would settle it.

**Alternatives.** Trusting the P18b tick scenes alone (rejected: the brief asked for the live frames). Smoothing the eye over more ticks
(rejected: the oracle does not).
