## D-pending: AA-2 TAAU, the temporal upscaler of Render Scale (`upscaler = taau`, `taau_sharpness`; not vanilla, Vulkan only, default off)

**What.** `upscaler` gains `taau` (Low-End page, next to Upscaler; `MC_UPSCALER=taau`, `--upscaler taau`, live); a new row `taau_sharpness` 0..100 % step 5 (default 70, `MC_TAAU_SHARPNESS`).
Works at any Render Scale 25..100; at 100 % it is plain TAA (the frame goes through the world target anyway). Default stays `bilinear`: off draws main's frames.
- **Jitter.** Halton(2, 3), `phase_count` = 8 at 100 %, 14 at 75 %, 32 at 50 % (`8 / scale^2`, max 32), in `render_vk::emu::taau`. Put in the projection by `glTranslatef(jitter) ; gluPerspective` in
  `Game::render_world` (`T * P`), so terrain, entities, particles (their sink gets `taau::project(proj)`), sky and weather follow from the GL stack. `cam_matrix` and the culling keep the
  unjittered matrices. The hand and the screen effects are NOT jittered and not in the world target: `render_world` keeps their numbers (`deferred_hand`) and `main` draws them after the
  resolve at the window's size (`render_deferred_hand`), then the GUI.
- **Motion.** Camera only: the world target's depth (D32 gets `SAMPLED` when TAAU is on; nearest of the 3x3, reverse-Z) and `P' MV' T(pos - pos') MV^-1 P^-1` in f64 (`reproject`; the game's model-view
  has no camera position, everything is drawn relative to the camera, so the position difference enters as a translation). Entities: **no velocity attachment** (the emulator draws them from GL
  matrices through the instanced / bindless / merged paths; it would touch every pipeline), instead **movers** (`client::taau::note_entity`, `post::taau::Mover`, 48 bytes each in a uniform block, 64 at most):
  every entity drawn in the frame whose position differs between its last tick and this one gets its screen box (this, last and next tick position, +0.6 block), the **vector** its pixels moved by since
  the frame before (its interpolated position now minus the one it was drawn at the frame before, kept by entity id, through the *previous* camera's `P' R'`, over its clip `w`: the resolve works on NDC) and the
  **range of target depths** its tight box has (+0.15 block). In the resolve a pixel inside a box whose (3x3 nearest) depth is in the range (widened by half its width) has two candidate histories, the camera's and
  the entity's; the one closer to the new colour wins (ground at the depth of a mob's box keeps the camera's), and an entity pixel takes at least 50 % of the new colour (`MOVER_BLEND`: its history is resampled by a
  fraction of a pixel every frame, a 10 % blend would blur it more with every frame). An entity with no position from the frame before (first frame, a teleport > 4 blocks) has no vector: no history inside its box
  (new frame, wide filter, the earlier mover-rectangle behaviour). Standing entities keep their history. Anything else that changes without the camera (animated water, portal, particles, a limb swing) is caught by the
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

**Why / alternatives.** Bilinear at 50 % is blocky and shimmers on leaves; FSR 1 (LOWEND-4, not landed) is spatial only. Per-object velocity *attachment* costs a second target in
every draw path, rejected: a CPU-side vector and depth range per moving entity is cheap and needs no pipeline change; its mask is the box and the depth range, so a pixel of another surface in the box at the
same depth is told apart only by the colour test of the two candidates (the first try, rejecting history inside the boxes, was only a tie with bilinear at 75 %; the motion version beats it at 50 and 75 %).
Not done: motion of particles and water surfaces, a stencil mask, limb motion (only the body's slide; the swing is the variance clip's).

**Evidence.** (RTX 4060 Ti, 1080p scene `aa_trees_1080`, `fog_bench.py`, medians of 3 interleaved rounds, **noisy: the PC was in use**; the card is fast and the scene light, read the ratios; GPU ms)
first run (the resolve pass `l_upscale` alone, 3 rounds): native 0.130 | 75 % bilinear 0.114 | 75 % TAAU 0.278 | 50 % bilinear 0.102 | 50 % TAAU 0.264 | TAA 100 % 0.296; the resolve + sharpen pass is a fixed
0.17 ms at 1080p (bilinear's upscale 0.018). Second run with the motion vectors (`aa_trees_1080` frame GPU ms: native 0.417 | 75 % bilinear 0.393 | 75 % TAAU 0.401 | 50 % bilinear 0.445 | 50 % TAAU 0.395;
mobs scene 0.204 | 0.200 | 0.202 | 0.200 | 0.215; **noisy: another client was running and the frames are 0.2 to 0.4 ms, within the run-to-run spread**, the table has no `l_upscale` lap in this build; the movers add one
history tap only on entity pixels). On a weak iGPU the world pass dominates (LOWEND-2: terrain falls with the pixels), the fixed TAAU pass does not scale with the render scale, so the ratio to read is 0.17 ms
against what 50 % saves.
- Off is byte-identical: `vk_aa_off_identity.py` against **main** (db072697, built in a scratch worktree), 26 scenes: `OFF IDENTICAL 26/26`, and 6 scenes with `MC_RENDER_SCALE=50` (bilinear): 6/6; GL `screens.py all`
  on 13 scenes 0.000 % (`SCREENS OK 13/13`).
- Quality, `tools/scripts/vk_taau_shots.py` (frame sequences with `MC_ANIM_RUN`, `MC_SCENE_PAN`, `MC_SCENE_MOVE`; `.gib/new-screens/taau/`, not in git), rms against the native picture, **mean of the last 8 of 64
  frames** (one frame depends on the animation phase), TAAU vs bilinear (lower is better): still trees 50 % 8.58 vs 10.64 (the leaves crop 14.7 vs 18.6), 75 % 7.54 vs 9.38; still mobs 6.15 vs 8.22 / 5.24 vs 6.92;
  still water 7.91 vs 10.29 / 6.66 vs 8.33; pan (0.5 degrees a frame) trees 8.75 vs 10.59, mobs 6.19 vs 7.73, water 8.08 vs 9.61 at 50 % (75 %: 8.16 vs 9.43, 5.62 vs 6.39, 7.29 vs 8.00); **mover** (every mob
  slides 0.06 blocks a frame, 12 mobs, animated): **7.95 vs 8.22 at 50 %, 6.70 vs 6.95 at 75 %** (the first version, history rejected inside the boxes: 8.03 vs 8.25 and a tie at 75 %; the first motion version
  with the 10 % blend: 9.1, worse than bilinear; blend floor 0.3 / 0.5 / 0.65 / 0.8: 8.23 / 7.99 / 8.05 / 8.21). The mover gain is small: the picture inside a moving mob is mostly the single frame's, as it
  is in bilinear, but sharp (`xlow_taau_mobs_move_50_mobs.png`: no ghost trail, edges sharper than bilinear). Flicker of a still picture (rms between the last two frames): 1.1 to 1.6 levels for TAAU, about 0.2
  for bilinear. A panning picture is softer than the still one (the history is resampled every frame); the rms still beats bilinear.
- `render-vk/tests/taau.rs` (lavapipe, validation layer 0 errors / 0 warnings, leaks included): still convergence, half scale closer than bilinear, a pan with the right camera is 3.6x closer to the still
  picture than with a wrong one, GUI native, fallback without camera, mover rectangle, a told entity motion (rms from the native picture: no information 18.5, told 13.2, history rejected 15.1; asserted 0.85x / 0.95x). Unit tests: Halton,
  jitter, phases, reprojection, cuts, history resets, mover block, projections of boxes, the motion vector (equals the clip difference over `w`), the depth range.

**Open.** A mover is only a little better than bilinear (limb swing and the fraction-of-a-pixel resampling); a real velocity target would also give particles and water vectors. Hand / GUI are native by design. GL renderer ignores the option (no LOWEND-3 yet).
