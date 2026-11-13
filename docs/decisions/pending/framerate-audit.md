# Frame-rate dependence audit (client, 2026-11-11)

Read-only static audit, no cargo/VM. Target: 800 fps (user) vs 30-60 fps (weak iGPU). Confidence = that the cited code behaves as described.
Paths are under `crates/client/src` unless noted.

## Extension / port code that depends on frame rate (ranked)

1. **Chunk apply budget is per frame** (high). `game/remote.rs:1535-1542` (`begin_remote_frame`: 1 ms budget, `CHUNK_APPLY_CAP = 64` columns, line 26),
   `net_client/mod.rs:1099-1155` (`over_budget`: one column minimum, then 1 ms or 64 per frame; same budget in `tick` and `pump_chunks`).
   30 fps: <= 30 ms/s and <= 1920 columns/s of ingest. 800 fps: up to 800 ms/s (the main thread is saturated while a burst lasts) and 51k columns/s.
   Joining or teleporting on a weak iGPU is 25x slower than on the user's PC; the user's PC pays frame-time instead.
   Fix: budget = clamp(share x smoothed frame, 0.5, 6 ms) like `fill_budget`, and spread the cap per second (token bucket), not per frame.
   Extension (`chunk_apply_cap`); the 1 ms budget is port-specific, vanilla applies every packet in the tick.
2. **Voice push-to-talk, settings and TCP fallback run at frame rate** (medium-high). `voice/mod.rs:242-304`: key state read once per frame, then
   `Settings::current()`, roster lock, `set_places`, `sync_state` every frame; `game/remote.rs:1555` + `net_client/mod.rs:740-757` (`voice_pump`) sends the
   TCP-fallback voice frames only from the frame loop. 15-30 fps: PTT opens up to 33-66 ms late (clipped first syllable), fallback audio leaves in bursts (jitter).
   800 fps: the same lookups, clones and mutexes 800 times a second. Fix: set the PTT atomic from the winit key event, publish settings/places on change or per
   tick, pump the fallback from the voice thread or the tick. Extension (voice).
3. **Terrain meshing budget** (medium-low). `game.rs:94-198` (`fill_budget`): meshing time per frame = clamp(2/3 x frame, 0.5, 6 ms). 800 fps: 0.5 ms x 800 = 40 %
   of the main thread; 30 fps: 6 ms x 30 = 18 %; so about 2x fewer sections per second at 30 fps than the frame has room for (a 33 ms frame could take 10 ms).
   Fix: raise MAX_BUDGET_MS when the frame is > 25 ms, or budget per second. Also `game.rs:2072-2077`: `fps_limit == 0` is vanilla's one `compileChunks` call per frame
   (parity, overridden only while a fill runs). Extension (perf layer).
4. **TAAU history blend and jitter phase advance per frame** (medium-low). `render-vk/src/post/taau.rs:24` (`BLEND = 0.1`, ~19 frames of memory),
   `render-vk/src/emu/taau.rs:47-50` (jitter index = frame). 800 fps: history is ~24 ms deep (no ghosting, one 64-phase cycle in 80 ms). 30 fps: ~630 ms deep,
   trails on movers and a 2 s jitter cycle: weak-iGPU users (the TAAU audience, render scale < 100) get the most ghosting and the slowest convergence.
   Fix: nothing simple (TAA wants per-frame samples); consider raising BLEND below ~45 fps and rely on the clip box. Extension (AA-2).
5. **Occlusion controller counts frames** (low, perf only). `render-vk/src/terrain/occlude.rs:46-48`: `RETEST_SEEN_EVERY = 8`, `PROBE_EVERY = 64` frames =
   10 ms / 80 ms at 800 fps, 270 ms / 2.1 s at 30 fps. Comments say a stale `seen` flag costs a draw, never a missing section. Fix: count milliseconds. Extension.
6. **Per-frame job caps** (low). `render_world.rs:80` (`SORT_JOBS_PER_FRAME = 96`, translucent re-sorts: 2880/s at 30 fps vs 76800/s), `occlusion.rs:896-1031`
   (`EXACT_PER_FRAME` exact proofs), `render-vk .../renderer.rs:65` (`UPLOAD_BUDGET` 64 MB per frame, fine). After a fast move at 30 fps the sort backlog drains
   ~25x slower (water/glass sorted late for a few seconds). Fix: scale by frame dt. Extension.
7. **Chunk fade stamps the queue time** (low-medium, unverified). `render-vk/src/terrain/renderer.rs:1429`: `first_drawn` = clock at upload queueing, not at the first
   frame that draws the section. A hitch (or `UPLOAD_BUDGET` deferral) at low fps eats the start of the smoothstep and the section pops. Fix: stamp at first draw.
8. **Map texture re-uploaded every draw** (low, perf only). `map_render.rs:55-79`: 128x128 upload per map per frame: 800 uploads/s per visible map. Vanilla does the same
   (parity); fix when wanted: upload on data change only.

## Vanilla frame-dependent behaviour (parity, keep; note only)
- `GameGui.renderVignette`: `game.rs:4726`, `b += (v - b) * 0.01` per rendered frame: e-fold 125 ms at 800 fps, 3.3 s at 30 fps (vanilla at 60 fps: 1.7 s).
  The user sees the vignette snap; the target audience sees it linger. If wanted: an extension switch with a dt-based 60 fps-equivalent rate.
- `Timer` (`timer.rs:38-75`): millisecond clock, so `partial_tick` moves in 0.02 steps (1 ms); at 800 fps frames alternate 1 and 2 ms steps (mild motion judder).
  Nanosecond clock = extension candidate (the timer already divides ms by 1000 into a double). Also the 10-tick cap per frame (`timer.rs:71`): time dilation under ~2 fps.
- `compileChunks` one call per frame (`game.rs:2051-2077`), enderman random shake drawn per frame (`entity_render.rs:445`, jitter rate scales with fps, amplitude does not).
- Mouse look is applied per input event (`game.rs:1148`), the previous-tick angles move with it: fps independent. Fine.

## Checked and fine (real time or 20 Hz tick + partial tick)
Zoom easing (`zoom.rs:121`, `game.rs:1139`, exactly composable, tested); orbit camera springs (`orbit_cam.rs:138`, dt clamp 0.1 s in `game/orbit.rs:71`); depth/void fog ease
(`game.rs:3787-3789`); LOD fog ease (`lod_draw.rs:35,244`, ticked, dt-based); chunk fade clock (`renderer.rs:2883`, seconds); HUD fade (ticks + partial, `hud_fade.rs:223`);
particles (tick + `tick_delta`, `particles/fx.rs:339-420`); rain/snow (`weather.rs:150`); compass/clock sprites (`special_sprites.rs`, ticked from `main.rs:2036`);
dynamic lights (interpolated by `partial`, `dyn_lights.rs:284-360`); boats and vehicles (tick lerp, `net_client/entities.rs:125-129`, `vehicle_render.rs`); sound (tick events,
listener per frame, `game/audio.rs:99,203`); credits, death screen, sleep (ticks). Atmosphere particles (`mc-content/src/atmos/sim.rs`) are tick based but not wired into the client yet.
Not found in the code: ragdoll physics, smooth/cinematic camera.
