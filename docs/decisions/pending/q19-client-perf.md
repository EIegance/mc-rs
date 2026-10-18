## D-pending: Q19 part 1 - why the Rust client is slower than vanilla (WIP: harness, measurements, unscreened fixes)

**Status (resumed 2026-10-18).** Done: harness, the four fixes of PERF.md 16.2 (visible-only drawing, CPU copy of the camera matrices instead of two
`glGetFloat` stalls per frame, lightmap upload only when changed, per-slot list cache). Proof: screens 235/235 at 0.000 % default and perf layer,
164 client tests + clippy on the VM. Same-round medians (original / Rust): spin 610 / 800 fps, fly 492 / 638 fps. The model-view copy is NOT
bit-exact against the driver (<= 1.2e-7 per entry; only boxes within ~1e-5 blocks of a plane could change flag): `MC_GL_FRUSTUM=1` restores the read-back,
`MC_FRUSTUM_CHECK=1` measures the difference. Open: view 8 / 15 tables, meshing / entities / clouds, exact driver rounding.

**Harness (committed).** `tools/perf/PerfBench.java` (the original client, a Minecraft subclass: scripted flight pinned after every tick, frame
hook = toast render, CSV per frame with wall ms and main-thread CPU ms), `crates/client/src/bench.rs` (`MC_BENCH_SPEC`: the same path in the
Rust client), `tools/scripts/perf_bench.py` (gen / run / table / spans), `perf_ab.py` (interleaved rounds, medians), `perf_threads.py`,
`perf_rips.py` (which DLL a busy thread sits in), `frame_log.rs` laps (`lap`, `cpu_total`), `gpu_timer.rs` (`MC_GPU_TIMER`, GL_TIME_ELAPSED).
Same world (seed 4242, generated once by the original client to radius 15 round the path), integrated server in both, options: fancy, smooth
lighting, clouds, fpsLimit 0 ("Max FPS" = max), no vsync, 1280x720. Path: stand 700-1500 ticks (terrain fills), 360 degree look-around 100-200
ticks, fly 200 blocks east in 400 ticks. NOTE: the original's integrated server fixes the view distance at 10 (set via reflection here for
other values; the server maximum is 15, so 12 and 16 chunks are not reachable: 8 / 10 / 15 are the comparable values).

**Measured** (PC, RTX 4060 Ti, shared machine: +-15 % between rounds, so only same-round comparisons count; render Far, server view 10):

| | spin (look-around) avg fps | fly avg fps |
|---|---|---|
| original, first run | 681 | 583 |
| Rust, before anything | 372 | 334 |
| Rust + sections drawn only when `visible` (cull flag) | 526 | 396 |
| Rust + that + lightmap upload only when changed + slot-array walks | 466-566 | 457-515 |
| interleaved 3 rounds (late, loaded machine): original / Rust | 516-558 / 395-399 | 438-467 / 390-400 |
| same rounds, Rust with `glGetFloat` of the frustum skipped 29 of 30 frames (experiment, wrong culling) | 748 | 607 |
View 15: original fly 443 / spin 504, Rust (before fixes except culling) 352 / 465.

**Top costs found (ranked).**
1. `WorldRenderer::render_pass` drew every section of the window, ignoring `RenderChunk.visible` (vanilla `renderChunks`: `!layerEmpty &&
   visible`). The port already computes the flag exactly as `cullChunks` (incl. the 1/16 re-test). Fix: draw only visible ones (patch).
   Spin 372 -> 526 fps. Pure vanilla fidelity; GPU is not the limit (GL_TIME_ELAPSED: 0.64 ms of a 1.9 ms frame; 640x360 no faster).
2. The main thread is CPU/driver bound, and the first synchronising call of the frame - `Frustum::from_gl` (`glGetFloatv` of the matrices,
   vanilla does the same) - waits **0.8 ms of a 2.1 ms frame** (`#glget_us`). With the default glutin context the NVIDIA driver runs a second
   busy worker thread (570-700 ms/s, 46 % nvoglv64) and the main thread spends 60 % in ntdll (lock hand-over); the original (LWJGL
   `wglCreateContext`, java.exe) has one thread. A legacy `wglCreateContext` context removes the worker but was not faster (382 vs 399 fps), so
   the wait is real GPU/driver latency at that call, not the lock. Skipping the readback (experiment) gives +50-90 % fps. Candidate fix: the
   frustum from the Rust-side matrices (needs bit-exact emulation of GL's matrix products, or a proof the visibility flags cannot change) -
   NOT done; parity risk to be judged.
3. `TexSubImage2D` of the unchanged 16x16 lightmap every frame (vanilla uploads when dirty, once a tick): 0.28 ms. Fix keeps the bind and
   parameter calls and skips only the identical data (patch). The wait then moves to the next sync point (cost 2 hides under cost 2).
4. Per-frame hashing over the window: `chunk_counts` (F3 counts, computed every frame), 3 x `render_pass`, `MeshQueue::cull` (10.8k slots at
   Far, 17k at 15). Fix: display lists cached per slot (patch) - `count` 0.10 -> 0.05 ms, `water` 0.19 -> 0.05, terrain 0.12 -> 0.07.
5. Remaining (laps, fly, mean ms/frame): meshing on the main thread 0.67 (0.42 with the perf layer), entities 0.31 (0.5 at view 15),
   fancy clouds 0.2, block entities 0.04.

**Unfinished.** Screens (`screens.py all`, both builds) for the patch; view 8 / 15 tables; the sync-point fix (2); perf-layer measurements;
PERF.md section 16; clippy on the committed files (run on the VM).
