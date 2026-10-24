## D-pending: SOD-15 - opaque terrain regions drawn nearest first (`vk_opaque_front_to_back`, default on)

**What.** Vulkan native terrain. The opaque pass (layer 0) draws its regions nearest first, by the squared distance from the eye to the region's box
(x, z: the region's 128 blocks; y: 0..256), the region slot breaking ties, so the depth test rejects hidden fragments early (Sodium's sorted region lists, at region
granularity). Two places, both only a reorder: the GPU-made pass (`cull_pass`: `plan.regions` is sorted after it is built; the commands inside a region keep the
game's near-to-far list order) and the CPU grouped pass (`draw_pass`: the groups are sorted, stable, before they are emitted). Not touched: the translucent passes and
the depth-only pass of layer 1 (SOD-7 draws them in the game's order; a tie there is decided by the order). Option `vk_opaque_front_to_back` (file key after
`vk_gpu_translucent`, `MC_GFX_VK_OPAQUE_FRONT_TO_BACK`, in-game row "Near-to-Far Terrain" on the Performance page, launcher checkbox, applies live,
`MC_VK_TERRAIN_FRONT_TO_BACK=1` for the render-vk bench tools), default **on**. Launcher `GRAPHICS_KEYS` 25 -> 26.

**Why exact.** Opaque draws with a depth test and depth write: the pixel is the nearest fragment whatever the order, except where two fragments have *equal* depth (the later
draw wins). Only coplanar / crease ties between different regions can change.

**Evidence.**
- `MC_GFX_DIFF=vk_opaque_front_to_back:2000:<seed>` (`tools/scripts/front_to_back_diff.py`), RTX 4060 Ti, 10 scenes (forest, sg_village, sg_cave, sg_mountain, explore, occl_caves,
  water, view_water, ice, mv_water0), seeds 1 and 2, random cameras. **Deterministic gate, CPU lists (`--gpu-culling off`)**: 39 999 of 40 000 cameras byte-identical
  (the one: sg_village seed 2, camera 619, 2 pixels, a cross-region depth tie). **Default path (GPU culling on)**: VK11's opaque pass orders the commands inside a region by an
  atomic counter, so it has its own noise on main already (a no-op toggle, `--key particle_culling`, at the same cameras: forest 2 / 4, sg_village 6 / 4, explore 38 / 45, ice 3 / 4 of
  2 000 cameras differ by 1-3 pixels, seeds 1 / 2). With the sort: forest 2 / 4, sg_village 20 / 12, explore 28 / 56, ice 7 / 9, sg_mountain 1 / 1, water 1 / 0, the others 0 (sg_cave, occl_caves,
  view_water, mv_water0). So the sort adds a few more 1-3 pixel tie flips (sg_village, ice: about 0.5 % of cameras) on top of the noise; no frame differs by more than 3 pixels.
- Look gate (`vk_look.py`, 9 scenes: forest, sg_village, sg_cave, sg_mountain, explore, occl_caves, water, ice, view_water), key off and on: the table is identical to the digit.
- `render-vk` tests (RTX 4060 Ti, and the AWS VM): `the_gpu_culling_never_changes_the_picture` has three more variants (CPU all + sort, GPU + sort, GPU + sort without culling) over 24 random
  poses, and checks that some regions were sorted and some were not; unit tests for the box distance and the stable nearest-first order.
- Bench (`tools/scripts/front_to_back_bench.py`, offscreen, 4 interleaved rounds A/B then B/A, 500 frames per run, `#g_l_terrain` = GPU ms of the opaque pass; **the user's game
  was running on the PC, so noise**), median over rounds of the run means, 1080p / 4K: sg_mountain 0.171 -> 0.112 (-34 %) / 0.701 -> 0.515 (-27 %); occl_caves 0.048 -> 0.042 (-12 %) / 0.173 -> 0.150
  (-13 %); sg_village 0.074 -> 0.063 (-15 %) / 0.260 -> 0.249 (-4 %); forest 0.098 -> 0.100 (+2 %) / 0.620 -> 0.568 (-8 %, medians -1 %); explore +9 % (median 0) / -1 %; sg_cave +4 / +1.5 %
  (0.025 ms, nothing to reject). This card is not fill-bound at 1080p; the gain is where terrain hides behind terrain (mountains, caves, villages).

**Alternatives.** Sorting by the nearest section instead of the region box (a better early-Z order, needs a per-region nearest-section pass): later. Sorting inside a region
(the game's list is already near to far). Sorting the layer-1 passes: no, ties there decide the picture.
**Open.** No jungle scene exists in the golden set; foliage is `forest` / `explore`. iGPU numbers are an estimate (fill-bound: the 4K column is the stand-in).
