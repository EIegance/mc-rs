## D-pending: LOWEND-2 Render Scale on the Vulkan renderer (`render_scale`, `upscaler`)

**What.** With `render_scale` < 100 the 3D world (everything `Game::render_world` draws: sky, terrain, entities, particles, weather, the hand) is
drawn into an offscreen colour + depth target of that share of the window and stretched over the frame (Nearest / Bilinear); the GUI is drawn on
the frame afterwards at native size. Off (100, the default) records nothing. Vulkan only (GL ignores both keys until LOWEND-3).
- `crates/render-vk/src/emu/world_target.rs` + `shaders/upscale.wgsl`: `Emu::world_begin(percent)` / `world_end(upscaler)` are stream commands
  (`in_stream`, so `emu_thread` runs them in order). Begin swaps `FrameState.ctx` (views, images, extent) for the slot's world target and opens a
  CLEAR scope; end barriers the image to SHADER_READ_ONLY, restores the ctx and draws one full-screen triangle (colour DONT_CARE, depth CLEAR).
- Every pass that reads the frame targets (terrain, particles, entities, marks, clears) already read `frame.ctx`, so none changed. `apply_viewport`
  scales the game's viewport (x/y floor, w/h round, min 1); lines-as-quads take `viewport * s` and `width * s` (min 1) so the outline keeps its
  width on the frame; `glGet(VIEWPORT)` still answers in window pixels.
- Client: `render_scale.rs` (statics + parse), keys `render_scale` (25..100 step 5, "Off" at 100) and `upscaler` (nearest | bilinear) through
  `ext_options` (flag `--render-scale`, `--upscaler`; `MC_RENDER_SCALE`, `MC_UPSCALER`; live), the Extensions > Graphics rows, the launcher
  (Extensions tab, `rust-extensions.txt`, flags and variables). mc-settings was not on main yet: when INTEG-1 lands the two rows go on page
  Low-End, `.vk()`, hints from the rows below.

**Why / choices.** One target pair per frame slot (frame N's upscale may still read it while N+1 draws); a size change waits for the device
(`vkDeviceWaitIdle`, rare). No Hi-Z exists in the Vulkan path (the CPU entity occlusion does not read the depth image), so nothing to rebuild.
`glReadPixels` inside the world scope is not supported (only after `world_end`, as screenshots and F2 do). The GFX_DIFF / BENCH tool paths call
`render_world` directly and ignore the option. Hints were kept to the one-sentence hover of the existing rows.

**Evidence.**
- Off = old frame: VK renders of 9 scenes (forest hand_sword gui_hud_full ice fog_landscape ents_hostile gui_gamemenu leafcull_d1 ents_far),
  main `0adbf0f6` vs this branch: 9/9 `rust.png` byte-identical. GL `screens.py all` on 13 scenes: 0.000 % (SCREENS OK 13/13).
- On: `xlow_scale50_{nearest,bilinear,hand,hud}`, `xlow_scale75_bilinear` (Rust-only scenes); the HUD / hotbar text stay crisp, the world is blocky.
- `render-vk/tests/world_scale.rs` on lavapipe with validation (0 errors / warnings, leaks included), plain and on the render thread.
- Bench (RTX 4060 Ti, offscreen, `MC_GPU_TIMER` + `MC_GPU_PASS`, median over frames, 3 interleaved rounds, a second agent's clients ran
  at times; rounds agree within 2 %). GPU ms per frame (`#g_l_terrain` / `#g_l_upscale` in brackets):

| scene, size | 100 % | 75 % bilinear | 50 % bilinear | 50 % nearest |
|---|---|---|---|---|
| forest 1080p | 0.172 (0.101) | 0.146 (0.071 / 0.024) | 0.104 (0.048 / 0.023) | 0.105 |
| forest 4K | 0.538 (0.295) | 0.432 (0.181 / 0.095) | 0.280 (0.103 / 0.087) | 0.280 |
| sg_village 1080p | 0.160 (0.075) | 0.139 (0.054 / 0.024) | 0.101 (0.034 / 0.023) | 0.101 |
| sg_village 4K | 0.479 (0.206) | 0.403 (0.130 / 0.092) | 0.266 (0.075 / 0.087) | 0.266 |

  Terrain falls with the pixels (4K forest 0.295 -> 0.103 ms at 50 %); the upscale pass is a fixed 0.023 ms (1080p) / 0.09 ms (4K) and Nearest
  costs the same as Bilinear. Whole frame -39 % (1080p) / -48 % (4K) at 50 %. Main-thread CPU for the world stays 0.42-0.58 ms (unchanged within
  noise). Targets: 50 % at 4K = 1920x1080 x 8 B = 16.6 MB per frame slot (75 %: 37.3 MB). The 4060 Ti is too fast to show the spec's 20 -> 7 ms;
  the ratio is what carries to an iGPU (fill-bound terrain scales with the pixels, the upscale does not), not measured on one.

**Open.** FSR / sharpening (LOWEND-4), GL (LOWEND-3). Rows for `mc-settings` after INTEG-1. `docs/NOT_PORTED.md`: none.
