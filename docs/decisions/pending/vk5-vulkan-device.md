## D-pending: `renderer=vulkan` in the client (VK5): device, swapchain, frame loop, GL stub

**What.** `renderer=vulkan` (options file key of VK1, `MC_GFX_RENDERER`; the launcher's Graphics group has a Renderer combo) makes the client open a Vulkan device instead of
the GL context. Needs the cargo feature `vulkan` (client: `render-gl/vulkan`, `dep:render-vk`, `render-vk/gl-stub`); without it the key warns and means `gl`. A missing loader, a device
below the baseline (`present::fallback_reason`: Vulkan 1.2, dynamic rendering, extended dynamic state, D32 + B8G8R8A8 formats), no presentable queue or no swapchain logs `[client] the
Vulkan renderer cannot start (<reason>); using OpenGL` and starts GL (`gfx_options::fall_back_to_gl` puts back the GL defaults of keys that follow the renderer: `rod_fix`).
- `render-vk`: `device.rs` (`Device`: graphics+present queue, dynamic rendering core or KHR, swapchain ext, gpu-allocator; `Arc`, shared by what VK6 adds), `frame.rs` (`Renderer`:
  window = surface + swapchain with 2 frames in flight, per-image present semaphores, per-slot depth (D32, reverse-Z, cleared 0); or one offscreen B8G8R8A8 target with 1 slot;
  `begin_frame` -> `Ok(false)` when minimised / no image in 500 ms; `end_frame` clears, submits, presents; `read_frame` = the frame so far, copied back (a screenshot, mid-frame);
  GPU timestamps per slot -> `take_gpu_us`), `present.rs` (pure: present mode, image count, extent, format, composite alpha, fallback reason, timestamp maths, GL row order),
  `gl_stub.rs` (feature `gl-stub`: `StubApi`, the `GlApi` the client registers; weak ref to the renderer; 79 commands are generated no-ops, `gl_stub_null.rs` by `tools/scripts/gen_vk_stub.py`).
- Present modes (`PresentWant::from_flags(vsync, uncapped)`): vsync on = FIFO, off = MAILBOX else IMMEDIATE, `--uncapped-fps` = IMMEDIATE else MAILBOX; a change rebuilds the swapchain.
  The background cap / `Display.sync` are the client's own sleeps (renderer-independent); a minimised window (0 x 0, from the client or the surface) skips frames and the loop sleeps 16 ms.
- Stub semantics: `glClearColor` + `glClear(COLOR)` fix the frame's clear colour (the world clears with the fog colour, then sets black: the frame keeps the fog colour); `glGen*`
  names unique; matrices read as identity; `glIsEnabled` follows enable/disable; `glReadPixels` reads the renderer's frame (F2 and `--screenshot` work); everything else is ignored. VK6 replaces it.
- Screenshot runs (`--screenshot`, `MC_SCENE_FBO`) draw into the offscreen target of exactly `--width x --height` (`MC_VK_WINDOW=1` keeps the swapchain). Env: `MC_VK_VALIDATION=1`
  (layer on, `[render-vk] validation: N errors, M warnings` at exit, read after the instance is destroyed so leaks count), `MC_GPU_TIMER` (`#gpu_us` from timestamps), `MC_VK_DEVICE`.

**Evidence** (GCP, Xvfb + lavapipe, `VK_LAYER_KHRONOS_validation`; PC: RTX 4060 Ti, the layer from conda-forge `vulkan-validation-layers` 1.4.357 via `VK_LAYER_PATH`, nothing installed):
- GL path: `gltrace.py diff` base (HEAD, `gl-trace`) vs this build (`gl-trace,vulkan`, GL selected), 40 scenes: first run 38 identical, `ents_end` and `occl_open` differed (wall clock: 122 vs 134
  frames, an animation upload one frame earlier); re-recorded together twice: identical both times (base vs base and mine vs mine too); with those two re-recorded `GLTRACE OK 40/40`.
- `examples/vk_window.rs` (windowed: read back, resize x4, vsync -> off -> uncapped -> vsync -> off, simulated minimise, restore): lavapipe `VK_WINDOW OK`, 9 swapchains, 5 skipped frames,
  0 errors 0 warnings (twice); PC `VK_WINDOW OK`, 10 swapchains, FIFO / MAILBOX, 0 / 0. The real client on the PC, `MC_VK_WINDOW=1 --screenshot`: 119 frames, 0 / 0.
- Scene runs `renderer=vulkan MC_VK_VALIDATION=1` (offscreen, lavapipe): hud_hotbar, plains, night, sunset, rain, water, inv_creative_tab: one colour each (plains (175,204,255) = the
  fog colour, night (9,10,17)), 0 / 0 each; windowed `plains` (swapchain readback) the same.
- Tests (GCP, `testpar` release): `-p render-vk -p client -p render-gl -p launcher` with `render-vk/gl-stub` + `client/vulkan`: 787 passed; default features: 774 passed (render-vk: 44 unit +
  6 `tests/frame.rs` on lavapipe with validation + 5 headless). `remote.py clippy` `CLIPPY OK`; `-D warnings` clean for client/render-vk/render-gl with `vulkan` (and `gl-trace`), render-vk alone, launcher.
- Mutants (`tests/mutants/vk5.py` 25 in render-vk, `vk5_client.py` 5; picked from `mutgen.py HEAD --max 600` by hand: product lines the offscreen / unit tests reach; the Oracle VM got
  `mesa-vulkan-drivers vulkan-validationlayers` for it): 30 of 30 killed (first run: 23 killed, 1 compile error in a bad deletion, 1 survivor `gpu_timer && ..` -> `||`, fixed by a test and a
  better mutant). Windowed-only code (acquire, present, swapchain rebuild) is gated by `examples/vk_window.rs` on lavapipe and the PC, not by mutants.
**Alternatives.** The swapchain as the only target + a copy for screenshots: no (VK6 draws the same way in both modes). One depth image for all slots: hazards across frames in flight.
`ReadPixels` stubbed out and `save_screenshot` branched: no (F2 and the harness go through the dispatch anyway). A hand-written 94-method stub: generated no-ops stay in step with the trait.
**Not covered / open.** Nothing is drawn (VK6/VK7); the player build needs `--features vulkan` (package scripts untouched); the launcher writes `rod_fix` explicitly (the combo moves it with the
renderer unless it was set on purpose); MC_GFX_DIFF / BENCH under Vulkan read nothing useful; windowed `read_frame` needs `TRANSFER_SRC` swapchain images (else `Err`). Hot-plugging the GPU
(device lost) exits with a message.
