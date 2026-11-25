# integ-lod2 (2026-11-17): lod-hairline + compat-a + lod-forest + origin/main

- Merge order as briefed; the only conflict was `lod_seed/tests.rs` (forest tests vs main's wire-config test): both kept. lod-forest merged a second time for the
  pre-compile review fixes (913e9f87). COMPAT stays 40 (compat-a / forests change no packet or id; the seed sections restamp through SAMPLER_VERSION 3).
- `lod_seed_bench` now prints forests off / on per level, the slowest of 40 spread nodes per level (on vs off) and a forced-jungle tree list (50 tries a chunk):
  the cost of the forests is measured in one process, same node, same machine state.
- `render-vk/tests/lod.rs` PINNED: 7 of 8 pose hashes re-pinned (every pose but 4 has tier C pixels; the grain is now real tile texels). Pictures looked at.
- Look verdict and gaps (density lower than real, far canopy darker, 2 of 5 rig spots never settled in C or F): `U:/mcwt/reports/lodint-shots.md` Part 5.
  Not fixed here: needs the user's call or a follow-up on forest.rs (tree count / big jungle trees) and the level 4+ leaf shade.
- The LOD view plan churns (mesh_jobs 515k per 100 s, waiting stuck at 320-980) at two spots of the bench world in C as well: not a forest problem, open.
- Flake seen once under load 76 on gcp: `mc-lod pool::tests::a_limit_keeps_the_other_workers_idle_and_lifting_it_gives_them_back` (timed out at 20 s waiting for 6 results).
