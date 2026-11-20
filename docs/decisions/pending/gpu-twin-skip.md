# gpu-twin-skip: the sorted water's depth-only twin only where a later draw needs it (2026-11-19, code only, not compiled)

From GPU-COST-1 (`U:/mcwt/reports/gpu-cost-survey.md`, branch `gpu-cost-1`): with `translucent_sort` on (the default) the water layer is drawn twice per frame,
the colour pass far to near without depth writes, then a depth-only twin of the same sections (full `fs_main`, colour mask off). ~0.2 ms for both at RD32,
resolution independent (geometry bound), so the twin is roughly half of it, plus its CPU side (`prepare_visibility` + list + sink submit again).

## Who reads the twin's depth
Only what `Game::render_world` draws after `l_water` with a depth test:
- the block outline when the camera is not under water (`draw_outline`: depth test, no writes; under water it is drawn before the water),
- the mining cracks (`render_mining_progress`, this player's and others' within 32 blocks),
- rain / snow (`weather::render_snow_and_rain`: columns `floor(pos) +- 5|10`, y `floor(pos.y) +- r`),
- the clouds when `cam.y >= 128` (drawn after the weather; geometry at `cloud_height() + 0.33` and up),
- the light level overlay and F3+G chunk borders (opt-in; treated as unbounded),
- TAAU (motion vectors sample the world depth of every pixel; the only post pass that samples depth: SMAA/FXAA/upscale read colour).

Not consumers: the hand (clears depth first, `game/hand.rs:338`), the GUI (clears), particles / entities / block entities / LOD water (drawn before the water),
the opaque GPU occlusion (reads its own pass' depth; its `seen` flags never change the picture anyway), the next frame (cleared). Fancy graphics *without*
the sort keeps its vanilla depth pre-pass (the colour pass itself consumes it): untouched.

## Approach
A later fragment can only be hidden by water nearer than it, i.e. on the segment eye -> fragment, i.e. inside AABB(eye box, consumer box). Per frame
(`Game::water_depth_need` -> `twin_skip::plan`): each consumer gives a box (grown by `MARGIN` 1 block; eye box = camera and `camera_offset` (third person /
orbit) grown by `EYE_SLACK` 1 block; clouds = everything above min(eye, cloud height)); TAAU / light overlay / chunk borders / `MC_CP3_OFF=twinskip` ->
the whole twin; no consumer -> no twin at all. `WorldRenderer::set_twin_boxes` makes the sorted depth-only pass keep only the sections touching a box
(`twin_skip::section_needed`), in the colour pass' order; an empty result hands the sink no pass. Works for the GL sink, the native CPU path and both GPU
paths (`gpu_cull` depth-only and SOD-7 ordered): they all compact the game's list.
Typical play: looking at a block in clear weather -> 1-8 sections instead of the RD32 list; looking at the sky / far away -> no twin; rain -> ~2x2x2
sections round the player; above the clouds -> only sections at y >= 112.
Rejected: depth writes in the colour pass (quads are not sorted inside a section, a near quad drawn first would hide a farther one: not the same picture);
lean fragment shader (the cost is geometry, not pixels; could still be stacked later for the Full case).

## Files
`crates/client/src/twin_skip.rs` (new: plan, boxes, counters, 10 unit tests), `game.rs` (outline box and cracks read before the water, `water_depth_need`),
`render_world.rs` (`twin_boxes`, the cut in `render_pass`, test `the_twin_cut_down_to_boxes_keeps_the_touching_sections_in_order`), `cp3_switch.rs`
(`twinskip`, runtime `set_twinskip_off`), `main.rs` (`mod twin_skip`, `MC_GFX_DIFF=twinskip` toggle; counts = water frames, of them cut or skipped).

## Might not compile / check first
- `game.rs`: `late_outline` / `cracks` are now computed before the water block (borrows: `self.selection_box_at` and `self.remote` are `&self`, released
  before `terrain_pass`); `match need` with `Boxes(_)` must not move `need` (it does not bind). `env.rain` is `f32` (SkyEnv).
- `main.rs` gfx toggle closure uses `twin_skip::` and `Ordering` like its neighbours.
- `twin_skip.rs` test `each_crack_and_the_rain_add_a_box` hand-computes box corners; if it fails, recheck the arithmetic before the code.

## Builder commands (on a VM build, then on the PC GPU, one game at a time)
1. `python -I tools/scripts/remote.py --vm auto test --summary -- --profile release -p mc-client -k twin` (unit tests), then `preland.py --quick`.
2. Picture gate (exact, CPU lists): `python -I tools/scripts/front_to_back_diff.py --exe EXE --key twinskip --n 600 --gpu-culling off glorder_outline_water glorder_outline_dry rain perf_rain_snow mv_water0 mv_water5 crack_cake cloudsfar_up_vk`
   then `--gpu-culling on` (noise floor: same scenes with `--key particle_culling`). Must print `FRONT TO BACK DIFF OK` and a non-zero "cut down or left out".
   Add one scene above y 128 looking down at water with clouds on (none exists) if the clouds box should be proven.
3. GPU A/B (needs `gpu-cost-1` merged or checked out for the scripts; same exe both sides, A = the old twin):
   `python -I tools/scripts/gpucost_survey.py run --run A@EXE@env.MC_CP3_OFF=twinskip --run B@EXE@ --scenes forest,village,plains --views 12,32 --size 2560x1440 --rounds 3 --passes`;
   compare the water column and the total. Then `--size 3840x2160` once (the weak-GPU stand-in). The survey scenes are still cameras with no outline target
   (likely the Skip case); add a scene with `outline=` over water for the Boxes case.
   Screens gate: `gpucost_diff.py` hard-codes `MC_CP3_OFF=vigskip` (line ~40): change it to a `--switch` argument (default `vigskip`) and run
   `--switch twinskip --scenes glorder_outline_dry,rain,mv_water0,forest,plains`; expect 0 differing pixels (A-vs-A noise with `--noise`).

## Decisions (change freely)
- No settings row: lossless, follows the `cp3_switch` precedent (like `vigskip`).
- Margins (1 block each) are conservative; tightening them gains little (sections are 16 blocks).

## Built and measured (2026-11-20, builder)
Compiled first time, 12 twin tests pass. `screens.py` forces `translucent_sort` off, so `front_to_back_diff.py` alone never asks for the twin ("0 of 0 water frames");
`tools/scripts/twin_gate.py` runs it with the sort on (scenes `twin_crack_water`, `twin_rain_water`, `twin_clouds_water` added). `gpucost_diff.py --switch` added.
- Picture gate, CPU lists, 600 cameras: 11 scenes identical (the only differing camera, perf_rain_snow #6, also differs with the no-op `particle_culling` toggle: scene noise).
  GPU culling on: 6-7 differing cameras per rain scene, floor 7-8. Screens A/B (same exe, switch on/off, 1280x720): 0 differing pixels in glorder_outline_dry, twin_rain_water, twin_clouds_water, twin_crack_water, mv_water0, water, rain, perf_rain_snow.
- GPU ms, 2560x1440, 3 rounds interleaved, medians (A = `MC_CP3_OFF=twinskip`): RD32 river 0.810 -> 0.679 (-16 %), village 0.927 -> 0.699 (-25 %), forest 1.217 -> 1.091 (-10 %), plains 1.148 -> 1.000 (-13 %);
  RD12 river 0.551 -> 0.534, village 0.372 -> 0.339, forest 0.610 -> 0.594, plains 0.566 -> 0.527 (-3 to -9 %). Nothing worse. Water pass 0.21 -> 0.09 ms at RD32.
- Not measured: a real ocean coast (lod_spots.py needs `zstandard`, not installed); spinning camera without an outline target (the Skip case; the Boxes case draws 1-8 sections).
