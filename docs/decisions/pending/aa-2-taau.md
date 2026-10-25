## D-pending: AA-2 TAAU, the temporal upscaler of Render Scale (`upscaler = taau`, `taau_sharpness`; not vanilla, Vulkan only, default off)

**What.** `upscaler` gains `taau` (Low-End page, next to Upscaler; `MC_UPSCALER=taau`, `--upscaler taau`, live); a new row `taau_sharpness` 0..100 % step 5 (default 70, `MC_TAAU_SHARPNESS`).
Works at any Render Scale 25..100; at 100 % it is plain TAA (the frame goes through the world target anyway). Default stays `bilinear`: off draws main's frames.
- **Jitter.** Halton(2, 3), `phase_count` = 8 at 100 %, 14 at 75 %, 32 at 50 % (`8 / scale^2`, max 32), in `render_vk::emu::taau`. Put in the projection by `glTranslatef(jitter) ; gluPerspective` in
  `Game::render_world` (`T * P`), so terrain, entities, particles (their sink gets `taau::project(proj)`), sky and weather follow from the GL stack. `cam_matrix` and the culling keep the
  unjittered matrices. The hand and the screen effects are NOT jittered and not in the world target: `render_world` keeps their numbers (`deferred_hand`) and `main` draws them after the
  resolve at the window's size (`render_deferred_hand`), then the GUI.
- **Motion.** Camera only: the world target's depth (D32 gets `SAMPLED` when TAAU is on; nearest of the 3x3, reverse-Z) and `P' MV' T(pos - pos') MV^-1 P^-1` in f64 (`reproject`; the game's model-view
  has no camera position, everything is drawn relative to the camera, so the position difference enters as a translation). Entities: **no per-object vectors** (the emulator draws them from GL
  matrices through the instanced / bindless / merged paths; a velocity attachment would touch every pipeline), instead **mover rectangles**: every entity drawn in the frame whose position
  differs between its last tick and this one gets its screen box (this, last and next tick position, +0.6 block) in a uniform block; the resolve does not use the history there and writes the
  new frame with the wide filter (about bilinear's width). Standing entities keep their history. Anything else that changes without the camera (animated water, portal, particles) is caught by the
  variance clip: a pixel whose history had to be clipped far (> 0.02..0.2 in YCoCg) is rejected the same way.
- **Resolve** (`shaders/taau_resolve.wgsl`): 3x3 gather of the jittered samples, Gaussian weights of the distance in *output* pixels (exponent 2.4, the same width at every scale), YCoCg mean / sigma,
  Catmull-Rom 5-tap history, variance clip (gamma 1.25), blend 0.1. History = two RGBA16F images of the output size (16.6 MB at 1080p) shared by the frames in flight (`post/taau.rs`).
  **Sharpen** (`taau_sharpen.wgsl`): RCAS (AMD FSR 1, MIT, notice in the shader) on the resolved image into the frame; strength maps to 2^-(2 (1 - s)) stops, 0 = copy.
- **Resets** (`History::advance`, unit tested): first TAAU frame, output resize, a gap in the frame serial (menu without world, option toggled, failed pass), the game's own request (dimension or F5 view
  changed: `taau::view_changed`), camera cut (moved > 8 blocks in a frame, or a focal jump > 1.5x).
- **MSAA / FXAA / SMAA:** TAAU replaces them. With `upscaler = taau` the client forces the anti-aliasing mode off (a filter on an already jittered picture would only blur; MSAA's samples would
  not be resolved before the history). The registry hints say so (Upscaler: "replaces Anti-Aliasing"; Anti-Aliasing: "TAAU replaces it"); the settings model cannot grey a choice by another choice (`needs` is
  for toggles), so it is stated, not greyed.
- **Failure paths:** no camera description for a frame, a failed resolve or a device without the formats: that frame is the plain bilinear upscale of the world target.

**Why / alternatives.** Bilinear at 50 % is blocky and shimmers on leaves; FSR 1 (LOWEND-4, not landed) is spatial only. Per-object velocity (expected route in the brief) costs a second attachment in
every draw path, rejected for this slice; the rectangle mask is a CPU-side box per moving entity, cheap and robust, at the price of bilinear quality inside the boxes of movers. Not done: motion of
particles and water surfaces, a stencil mask.

**Evidence.** (RTX 4060 Ti, 1080p scene `aa_trees_1080`, `fog_bench.py`, medians of 3 interleaved rounds, **noisy: the PC was in use**; the card is fast and the scene light, read the ratios; GPU ms)
native 0.130 | 75 % bilinear 0.114 | 75 % TAAU 0.278 | 50 % bilinear 0.102 | 50 % TAAU 0.264 | TAA 100 % 0.296; the resolve + sharpen pass (`l_upscale`) is a fixed 0.17 ms at 1080p
(bilinear's upscale 0.018). On a weak iGPU the world pass dominates (LOWEND-2: terrain falls with the pixels), the fixed TAAU pass does not scale with the render scale, so the ratio to read is 0.17 ms
against what 50 % saves.
- Off is byte-identical: `vk_aa_off_identity.py` base (AA-1 merge) vs this branch, 26 scenes: `OFF IDENTICAL 26/26`; GL `screens.py all` on 13 scenes 0.000 % (`SCREENS OK 13/13`).
- Quality, `tools/scripts/vk_taau_shots.py` (frame sequences with `MC_ANIM_RUN`, `MC_SCENE_PAN`, `MC_SCENE_MOVE`; `.gib/new-screens/taau/`, not in git), rms of the last frame against the native picture,
  64 frames, TAAU vs bilinear (lower is better): still trees 50 % 8.6 vs 10.7 (the leaves crop 16.3 vs 20.5), 75 % 7.5 vs 9.4; still mobs 6.1 vs 8.2 / 5.2 vs 6.9; still water 7.9 vs 10.4 / 6.7 vs 8.4;
  pan (0.5 degrees a frame) 8.7 vs 10.5, 6.2 vs 7.7, 8.4 vs 9.8 at 50 %; mover (every mob slides 0.06 blocks a frame): 7.45 vs 8.25 at 50 %, 6.93 vs 6.97 at 75 % (a tie there). Frame-to-frame change of a
  still picture (flicker, rms): 1.1 to 1.6 levels for TAAU, about 0.2 for bilinear. No ghost trails behind the sliding mobs (`xlow_taau_mobs_move_50.png`).
- `render-vk/tests/taau.rs` (lavapipe, validation layer 0 errors / 0 warnings, leaks included): still convergence, half scale closer than bilinear, a pan with the right camera is 3.6x closer to the still
  picture than with a wrong one, GUI native, fallback without camera, mover rectangle. Unit tests: Halton, jitter, phases, reprojection, cuts, history resets, rectangle block, projections of boxes.

**Open.** The quality of a mover inside its rectangle is bilinear's; per-object vectors would remove it. Hand / GUI are native by design. GL renderer ignores the option (no LOWEND-3 yet).
