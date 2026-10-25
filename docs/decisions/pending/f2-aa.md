## D-pending: F2 anti-aliasing of the Vulkan world: MSAA with alpha-to-coverage, FXAA (not vanilla)

**What.** Key `antialiasing` = `off` (default) / `msaa2` / `msaa4` / `msaa8` / `fxaa` (open list: F3 SMAA, F4 TAA), launcher field (Details group), a row on the in-game
Rust Graphics Renderer page (restart needed, Vulkan only). Off: Vulkan frames byte-identical to main's. The client brackets `Game.render_world` with
`render_vk::emu::world_begin()` / `world_done()` (no-ops with the mode off); `FrameState` has a `Phase` (Gui / World). Everything the world draws goes into the
anti-aliasing targets, the GUI after `world_done` into the frame's own image as before (pixel-exact).
- MSAA: `Renderer::set_aa(mode)` makes one shared multisampled colour + D32 depth target (`post::AaTargets`, barriers at `world_begin` order the frames in flight; count =
  `post::clamp_samples` against `framebufferColor & DepthSampleCounts`, else the next larger supported, else off). Each world scope draws into them with `resolve_mode AVERAGE` into the
  frame's image (every scope end resolves, so a scope break for an upload / read-back loses nothing). `PipelineKey.samples` (emulator, entities), the terrain pipeline cache and
  `ParticlePass::record_samples` make the pipelines for the count. Reverse-Z depth is unchanged.
- Alpha-to-coverage (terrain opaque / cut-out variant only): `terrain.wgsl` with `aa.x = 1` replaces the discard by four alpha tests on a rotated grid (the share passing = alpha =
  coverage; colour = the centre texel's, else the first passing tap's; a quad whose alpha is 1 all over skips the taps). Texels are not blurred.
- FXAA: the world is drawn single-sampled into `AaTargets::scene`, then `post::fxaa::Fxaa` (`shaders/fxaa.wgsl`, FXAA 3.11 quality algorithm, preset 29 step table 1 1.5 2 2 2 2 4 8, sub-pixel
  0.75, thresholds 0.166 / 0.0833) writes it into the frame's image.

**Why / alternatives.** The brief: GUI not multisampled, pixel-exact. A frame-wide MSAA target would multisample the GUI (its fractional-offset sprites and 3D item icons change), so the world
is bracketed explicitly instead of guessed from GL calls (an ortho projection or a depth clear is not a reliable signal). Rejected: per-slot MSAA images (about 1 GB per slot at 4K 8x; one shared set with a barrier
is enough on one queue); `vkCmdResolveImage` at the end of the world (it would skip the resolve for scope breaks and need a transfer layout round trip); alpha-to-coverage straight from the sampled alpha
(with nearest sampling it is 0 or 1: no gain at all) or the bilinear / sharp-bilinear alpha (rounds the pixel-art corners, colour fringes from transparent texels); A2C for the emulator's uber shader
and the particle shader (the cut-outs there are sprites and entities; deferred, they stay hard-tested but multisampled).

**Known limits.** `glReadPixels` / `glCopyTexSubImage2D` between the brackets see the resolved picture so far (MSAA) or the unfiltered scene (FXAA); the client makes none (screenshots are after the GUI).
Lavapipe has 4 samples only (2 and 8 give 4). A top face seen exactly edge-on shows as a faint line under MSAA (real coverage).

**Evidence.** GL: `gltrace.py diff` base vs branch (`gl-trace,vulkan` both), 40 scenes: `GLTRACE OK 40/40`; 17 GL scenes `screens.py` 0.000 %. Vulkan `off`: 24 scenes (plains forest rain sunset
water ice leaves_big view_water fog_landscape occl_open anim_blocks7 occl_glass night hand_sword ents_hostile ents_passive ents_players part_explode hud_hotbar inv_items_atlas inv_creative_tab ench_gui_15
chest_open sign_edit) byte-identical (`filecmp`) between main's exe and this branch's; `antialiasing=off` spelled out = default (aa_cross, aa_trees). Validation 0 errors / 0 warnings in all Vulkan pictures
(`vk_aa_shots.py --validation`, RTX 4060 Ti, layer 1.4.357) and in the 13 `render-vk/aa::` tests on lavapipe (msaa 2 / 4 / 8 asked, fxaa, GUI hard edges, scope breaks, mid-world read, never-closed
world, doubled begin, empty world, resize, A2C partial pixel and opaque-quad exactness, translucent layer not dithered, shared depth with emulated draws). Unit tests: `post::` (clamp, parse, effective), `aa_options`, `gfx_options`
/ `gfx_rows` / launcher key tests, `pass::` uniform lane. Crossroads `vk-aa`: `docs/reports/vk-choices/f2-aa.md`; FPS (5 interleaved rounds, spin / fly): GL 698 / 609, off 809 / 720, msaa2 769 / 684,
msaa4 702 / 663, msaa8 533 / 573, fxaa 835 / 723. Clippy: `remote.py clippy --vm gcp` CLIPPY OK; the vulkan-feature pass only main's `screen.rs` large-enum warning. Mutants (`tests/mutants/f2.py`, 30 hand-picked, Oracle VM, `-n 1`): 22 killed, 8 survived; tests added for 5 (`f2b.py`: 5 killed). Survivors explained: `world_done()` in `end_frame` (an unclosed world: MSAA resolves when the scope ends anyway, an FXAA one is not observable offscreen after `end_frame`); `cov <= 0` vs `< 0` (a zero coverage writes no sample either way); `rebuild_aa` in the swapchain path (windowed only, the offscreen path is killed).
