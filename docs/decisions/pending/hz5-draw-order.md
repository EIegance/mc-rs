# HZ-5: terrain facing-bucket order (pending notes)

Idea from `docs/research/horizon-deep-dive.md` (ranked row 6). No setting: the change is a draw order between buckets of different facings.

- Order of the seven buckets of a set (cut-out 0..7, solid 7..13): `+X +Z other +Y -Z -X -Y` (was `+X +Y +Z -X -Y -Z other`).
  One table, `render-vk/src/terrain/vertex.rs` `BUCKET_FACING`; the cull shader has it packed (`BUCKET_FACINGS`, a test keeps them equal).
  `UNDEFINED_BUCKET` is now 2, not 6; code and tests use `bucket_of` / `bucket_pos` / `bucket_facing`.
- I brute-forced all 5040 orders. Over the 8 eye octants (uniform) the old order makes 2.25 runs a section, Horizon's 2.0 (the optimum);
  with the tops seen more often (70 % `+Y`, a camera above the terrain) 1.8 vs 2.25 (-20 %), at 85 % `+Y` 1.65 (-27 %), and Horizon's order is
  an optimum there too. The "30 %" of the deep dive holds only for a camera far above the terrain.
- The solid-quad split (`solid.rs`) decides per quad from the draw order of the buckets; it uses the new positions, so the pairs that could tie
  keep their order (the picture is the same).
- Translucent layer: not bucketed, one bucket, its order is the mesher's (unchanged).
- Tooling touched: `#terrain_cmds` in the frame log (CPU draw path only), `tools/scripts/hz5_bench.py` (A/B of two builds),
  `remote.py` bundle exclusions via stdin (a VM with thousands of refs overflowed the Windows command line).

## Measured (RTX 4060 Ti, 1280x720, village world seed 60, camera 100 m up, `tools/scripts/hz5_bench.py`, 2 rounds A/B, perf-layer + vulkan builds)
Draw commands per frame (CPU draw path, `gpu_culling=off`, all passes) and the best of two rounds of the main thread's frame ms (the GPU is far below the
CPU time, so fps is CPU bound and unchanged; the frame's GPU ms is the same to 0.002 ms; an integrated GPU could not be measured here):

| RD | commands old | new | change | frame ms old / new | GPU ms old / new |
|---|---|---|---|---|---|
| 12 | 593 | 424 | -28 % | 0.693 / 0.693 | 0.119 / 0.118 |
| 16 | 1132 | 836 | -26 % | 0.857 / 0.807 | 0.181 / 0.180 |
| 24 | 2858 | 2122 | -26 % | 1.806 / 1.801 | 0.452 / 0.451 |
| 32 | 5227 | 3971 | -24 % | 3.108 / 3.107 | 0.752 / 0.754 |

Pictures: 12 scenes (sg_village, sg_mountain, sg_cave, leaves_big, water, fog_landscape, ctm_glass_window, slabfix_ceiling, mv_water3, sod9_village,
p86_pillar_stairs, outline_fence) rendered with the Vulkan renderer by the old and the new order: the PNGs are byte-identical.
`g_l_terrain` stays 0 in the frame log with the native terrain (no GPU mark for it): not usable for this A/B.
