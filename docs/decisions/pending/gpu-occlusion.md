# GPU occlusion culling (`vk_gpu_occlusion`, horizon-deep-dive row 8)

Branch worktree-agent-a5dd1e971636eccd5. Code: `render-vk/src/terrain/occlude.rs`, `shaders/terrain_occlude*.wgsl`, `NativeFrame::end_scope/resume_scope`
(`emu/mod.rs`), `GpuCull::prepare/dispatch` (`gpucull.rs`). Setting `vk_gpu_occlusion`, Graphics/Performance > Vulkan Optimisations, Live, **default on** (user 2026-11-01, "yes": the occasional 3-pixel depth tie is accepted).

## What it does
Two phases on the opaque colour pass, Vulkan only, in the emulator's frame, needs `gpu_culling`:
split (compute) -> phase 1 draws last time's seen sections -> candidates' boxes rasterised against that depth (forced early depth test, fragment writes a flag)
-> scope broken, resolve (compute) -> phase 2 draws the visible candidates -> every 8 frames the seen sections are retested against the final depth.
Exact by construction: a box (vertex bounds + 1 block) that passes nowhere lies behind drawn depth. Boxes over 25 % of the screen or reaching the near plane count as seen.
Self-disables under 10 % of the listed quads hidden (average of 4-8 results, read 2-3 frames late from a host buffer); probes again after 64 frames.

## Decisions (the spec did not settle)
- Exact approach = phase 1 / box raster / phase 2 with a flag per table slot (the previous frame's depth with reprojection was not needed). The scope break between the box
  raster and phase 2 is needed because compute cannot run inside dynamic rendering; it costs a pipeline drain, so the culling must hide enough to pay for it.
- `solid_split` passes are left alone (only the non-solid layer-0 pass is served); the WorldPass flow (tests, non-emulator frames) has no scope control, so it is not served.
- A plain `vkCmdDrawIndirect` after the terrain's count draws draws nothing on lavapipe (the fault `emit` already notes); the boxes use `vkCmdDrawIndirectCount` with count 1.
- Needs the device feature `fragmentStoresAndAtomics` (now enabled when present); without it the culling is off.
- Picture: identical on `sg_mountain`, `sg_village` at RD 16 in most runs. `forest` differed by 3 pixels in some runs (same 3 pixels, one row at a section seam): two overlapping
  coplanar faces of different sections tie in depth and the later draw wins; phase 2 changes the draw order. This cannot be made exact; the user accepted it and decided the default is ON (2026-11-01). The screens harness sets `MC_OPT_VK_GPU_OCCLUSION=off` (VANILLA_LOOK_ENV) so scenes stay deterministic.
- COMPAT not bumped: no block/item/packet/world change.

## Measurements (PC, RTX 4060 Ti, 1280x720, ground level, `occlusion_bench.py`, off against Auto; GPU ms of the whole frame)
| place | RD 12 | RD 16 | RD 24 | RD 32 | sections hidden / tested (RD 32) | quads hidden |
|---|---|---|---|---|---|---|
| hilltop (seed 25) | 0.377 -> 0.156 | 0.452 -> 0.170 | 0.571 -> 0.247 | 0.804 -> 0.375 | 2728 / 2729 | 94 % |
| village (seed 60) | 0.113 -> 0.115 | 0.188 -> 0.165 | 0.454 -> 0.339 | 0.740 -> 0.510 | 3787 / 3792 | 57 % |
Wall-clock frame and p99 do not move (the PC is CPU-bound, 0.4-1.8 ms frames); two rounds at the hilltop RD 32: GPU 0.894 -> 0.376 ms, wall 2.03 -> 1.81 ms. The target is a weak
iGPU, where GPU ms is the frame. Picture: `occlusion_diff.py` (off against `always`) identical on sg_mountain, sg_village, forest, fog_landscape at RD 12 and 32 and on the first two at 16;
forest at RD 16 differed by 3 pixels in 3 of 8 runs (the tie above). User decision 2026-11-01: default ON.
