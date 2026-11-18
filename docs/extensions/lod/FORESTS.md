# LOD v2: forests on seed-built land, far grain (branch `lod-forest`, on `lod-hairline`)

User answers (V2-PLAN rounds 1-2): "real vanilla population near, statistical forests far", "Distant Plants ON", "grain below 3 px,
histogram-true". Written 2026-11-17 as code only: **nothing here was compiled or run.**

## What changes on screen
Seed-built land (everything the server has not sent: most of the view on a server, all of it past the explored area) had bare hills: no tree
at any level. Now every forest, taiga, swamp and jungle carries its trees to the horizon; the default biomes get the decorator's odd tree.
- Levels 0-1 (to ~770 blocks): tree-shaped trees (trunk, vanilla canopy shapes, wood types), lit by the voxelizer, snow on taiga canopies.
- Levels 2-3: the *same* trees rasterized into 4- and 8-block leaf voxels with the LK-3 fill quartile: the canopy line does not move at 1 -> 2.
- Levels 4+: one thin leaf voxel over the ground of a column, by the probability that a tree stands in it (dense forests: a closed canopy).
- Far grain: tier C draws real texels of the tile (level 0) instead of its 4 x 4 mip: the far field keeps the tile's palette and variance.

## Design (`crates/mc-core/src/lod_seed/forest.rs`, hooks in `lod_seed.rs`)
- `trees_of_chunk(seed, cx, cz, biome)`: the one list. SplitMix64 hashes of (seed, chunk, index), no `Random`, no state. Count =
  `treesPerChunk` (+ the one-in-ten extra tree) as *tries*; a try under an earlier canopy grows nothing (vanilla: the height map lands on leaves).
  Kinds by the biome's `getRandomWorldGenForTrees` odds; shapes `Round{r}` (WorldGenTrees), `Cone{bare}` (taiga), `Shrub`.
- A tree never leaves its chunk (trunk keeps the canopy radius from the edge): no neighbour chunk is generated, far nodes walk only their chunks.
- Level 0: `Sampler::plant_trees` writes logs / leaves into the raw chunk before the freeze, on grass or dirt only. Level 1 = the mip (rule 8).
- Levels 2-3: `Sampler::far_canopy` counts each leaf block into `forest::Canopy`; a voxel over the surface with leaves becomes
  `leaves | type | leaf_fill_code(blocks / size^3) << 2`. Trunks are not made (leaves win in the mips anyway).
- Levels >= `FOREST_STATS_LEVEL` (4): `forest::stats(biome)` (means of the list over a fixed sample); a column holds a canopy when
  `u01(mix(seed, wx, wz)) < 1 - exp(-n)`, filled with `n * leaf_blocks / p`: the expected leaf volume is the list's.
- Switch: `Sampler::forests` (on; **off in mc-core's own unit tests** via `cfg!(test)`, whose older cases compare with the bare generator).
  No registry row (V2-PLAN "no new switch for the look work"); it is part of `lod`.

## Format
- `SAMPLER_VERSION` 2 -> 3 (seed sections' stamp: cached seed sections are remade). No section format, packet or COMPAT change.
- No new voxel bits: far leaves use the existing mip encoding (meta 0..1 type, 2..3 fill code).

## Not done (builder)
1. Compile, clippy, run `-k forest` and `-k lod_seed` (mc-core), fix what the first build shows.
2. `render-vk/tests/lod.rs` (~line 1336): the tier C picture hashes change with the grain; re-pin after looking at the pictures. Tiles whose
   edge is not the atlas layer's (`lg` from `textureDimensions`) need the `& e` mask checked; the leaf-alpha retry is untested.
3. T4's rest: attenuation below 1 px (`a = clamp(px, 0, 1)`), the px test before `textureSampleGrad`.
4. Real population near (V2-7): replaces `plant_trees` at levels 0-1 with `populate_chunk` in a scratch world; keep this list for 2+.
   Until then the trees near are "the right forest, not the same trees": they change when the real chunk arrives.
5. Look gaps known from reading: cold forests are green from above at levels 2+ (level 0 has snow on the leaves); the ground under far
   canopies keeps full sky light; T5's grazing-angle cover for canopies is not in the shader; Beta biomes (ids 40-50) and custom-config
   biome ids have no table row; big oak / swamp oak / huge jungle are wide round canopies; level 7 canopy voxels are 128 blocks high.
6. Cost: measure `lod_seed_bench` before / after (levels 0, 2, 3, 5); jungle level 3 is the worst case (~256 chunks x 50 tries).

## Verify with seam-framed screenshots
`shots --slice <build> --tag F --v2 --settle 4` (the rig of `U:/mcwt/reports/lodint-shots.md`), scenes **FS** (forest / plains, slope 30 up:
level borders visible), **ZF** (FS at zoom 4), **S/E/N/W** with the ring line in frame, against `B` of that report and `truth`.
- The real / LOD seam in frame: canopy height and green fraction left and right of the line (truth: real chunks at that distance).
- Each level border (1 -> 2, 3 -> 4): no step in canopy height or density; count green pixels in a 64 px band each side, ratio 0.8-1.25.
- Far band (block < 3 px): std of the grass / leaf pixels against the near band's (grain: ratio ~1, was lower with the 4 x 4 mip), pan shimmer.
- A cold taiga and a jungle scene; a server world with real data to 128 blocks only (every hill is seed data).

## Tuning pass (branch `lod-forest2`, 2026-11-18)
Measured against vanilla's own population (`crates/mc-core/tests/forest_truth.rs`, `FOREST_TRUTH=1`; seed 4242, 5 x 5 chunk areas of one biome):
| biome | cover real / list | mean height real / list | tall (>= 14) real / list | logs a chunk real / list |
|---|---|---|---|---|
| jungle | 0.891 / 0.899 | 8.4 / 11.7 | 0.21 / 0.27 | 86 / 112 |
| forest | 0.499 / 0.537 | 6.2 / 5.8 | 0.003 / 0.001 | 34 / 34 |
| taiga | 0.381 / 0.349 | 6.4 / 7.3 | 0.002 / 0.001 | 32 / 35 |
| swamp | 0.139 / 0.161 | 6.3 / 6.2 | 0 / 0 | 5 / 6 |
(before: jungle cover 0.69 / mean height 9.1; the margin at the chunk edge left the edge columns bare.)
What changed: trees reach over chunk edges (`trees_near`); the huge jungle tree (2 x 2 trunk, parasol, branch discs) and the big oak (ball); jungle heights
4 + rand(7) + rand(3); clear-space rules as statistics (vines, conifer trunks, slopes); levels 4+: cover and canopy-top quantiles of the list, whole leaf voxels
(`SAMPLER_VERSION` 4); snow: tops of far leaf voxels in cold biomes are whitened in the shader (frost near, white far) and the mips drop a snow layer that
stands on leaves (no snow cube on canopies). Known: ground snow is still a full cube from level 1; vines are not drawn; jungle mean height is 3 over truth.
