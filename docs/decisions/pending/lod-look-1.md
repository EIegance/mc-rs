# LOD look, slices LK-0 + LK-1 (2026-11-10)

Spec: `docs/extensions/lod/LOOK-PLAN.md`. Vulkan only; GL unchanged.

## User direction (2026-11-10, relayed by the coordinator)
"Just take a lot from how Voxy and DH does it. Heavy on the GPU like Voxy, seamless like DH, full textures on the nearby area like Voxy, and coloured noise
texture on far distant like DH." Then: "idk how it works exactly, it's up to you to make it look and perform great." So it is a guide, not a spec: I choose
the techniques and judge them by side-by-side real-vs-LOD shots and GPU ms. Ideas only: DH is LGPL-3.0, Voxy's licence is all rights reserved; no code copied.
Effect on this work: LK-0's metrics are banded 64-128 / 128-256 / 256-512 blocks so near and far rings are judged separately (near = real filtered textures, LK-2;
far = per-block average colour plus a subtle coloured noise instead of a flat tile colour, an LK-2 decision, std ratio 0.8-1.25 is its target); the dithered seam
(LK-7) is the "seamless like DH" part; the work stays on the GPU (shader-side AO, hashed alpha, tint clipmap), no CPU-side extra meshes.

## LK-0 (rig), decisions
- The debug views are **environment variables, not registry rows** (`MC_LOD_DEBUG=n`, `MC_LOD_DEBUG_LEVEL=k`; read once): a registry row would put two
  developer switches on the in-game Distant Terrain page and into `rust-extensions.txt`. Unset = the normal picture (value 0 in the uniform's spare word).
  Views: 1 level colour, 2 light only, 3 face id, 4 quad edges, 5 AO (white until LK-5), 6 distance, 8 water tops only, 9 water sides only (normal colours), 10 class
  x distance-band palette (the metrics' masks; leaves are not alpha-tested in it, so canopy silhouettes are whole).
- Depth / ID dumps are not separate dumps: view 10 encodes class and band in the colour, view 6 the distance; the metrics read the PNGs.
- The 6 biome cameras of the plan are NOT done: the bench world is what it is (4 compass cameras round the spawn, 100 blocks up, jungle / beach / hills /
  coast). Biome-picked cameras need a world survey; left for the next slice that needs one.
- Metrics are pure Python (no numpy on the PC): 8 x 8 block means (dE76), luminance std ratio, SSIM on the half-size luminance in 16 x 16 windows, canopy sky
  fraction ("sky-like" colour test: at the fog end leaves and sky are both blue-ish, so it is a ratio L/T, not an absolute), seam step, water streak runs, pan temporal.
  T and its rerun T2 give the noise floor; T / T2 pictures do not depend on the build and are kept in `lod-look/truth/`.
- `MC_LOD_DEBUG_LEVEL` is applied in the node walk (`select.rs walk`): the finest drawn level is raised to k. Not a setting; unset = the distance rule.

## LK-1 (water), decisions
- **Water alpha**: the pass multiplied the water's alpha by a constant 0.75 (`misc.z`). Vanilla's water is the texture's own alpha, mean 0.703 (water_still.png:
  170..223 of 255), so near LOD water was too clear (0.53) and far water too opaque (0.75 x 1.0). Now `misc.z` = 1.0 and the tile table keeps the real mean alpha
  of the sprite (`lod_tables::average`, colour still averaged over the opaque texels). Cut-out tiles still fade to alpha 1 in the shader (that is LK-3's).
- **Back faces culled in the water pass** (was NONE): the far wall of a water body or the underside of a surface no longer blends a second time. Looking at the
  surface from under water the LOD water top is gone (LOD sits beyond real chunks, the camera under water sees fog there anyway).
- **Absent neighbour section = water for water voxels' side and bottom faces**, never for the top (an absent section above is all air or not ingested and the
  top is the surface). The store cannot tell "all air" from "not ingested", so a water wall at a section edge facing an all-air section is also dropped: that is a
  waterfall over a cliff at a section border, rare, and it costs a sliver of wall, not a hole.
- **Surface top flag at every level**; the shader lowers by 1/9 block at level 0 always (was only with the ring on: no switch, the real chunks beside it are at 8/9
  whether the ring is on or not) and by `1 - fill/16` voxels at level >= 1, where the mip writes the fill into the water meta nibble (0 = full, n = n/16).
  Fill = height of the highest water child (a level-0 child 8/9, a coarser one its own fill) over the group size, rounded to 16ths: sea level 62.889 comes out
  62.875 / 63.0 / 63.0 / 63.0 at levels 1-4 (error <= 0.125 block; 16ths cost up to half a block at L5+, accepted). The 8-child shortcut for identical groups
  no longer applies to water (it would make every top 1/9 too high). Water groups of different flow level but the same block id count as one candidate.
- **Cache format 1 -> 2** (`mc_lod::codec::FORMAT`; mips of water changed): client caches and server LOD stores rebuild (a cache, the server's store empties itself
  on a codec change). `mc_update::COMPAT` 26 -> 27 (the server's LOD stream content changed). A game folder needs its own `--tag` per build in the shot rig.
- Level 5 rounds the sea to full (a 32-block voxel's 16ths are 2 blocks wide): top at 64.0 instead of 62.89, sub-pixel at that distance. Levels 1-4: <= 0.125.

## D7 (dark streaks on far water / beaches): the cause, measured (LK-0 diagnosis) and fixed here
Not the water. Evidence (bench world, scene E, `U:/mcwt/reports/lod-look/lk0-base/`): the streaks stay with water tops only (view 8) and with water sides only
(view 9) and the water-class streak count is 0; the light-only view (2) is black at the same places; 99 % of the dark LOD pixels are terrain faces (UP 40 %, WEST
28 %, NORTH 15 %). Views 11 / 12 (faces without sky light, on the chunk grid) show thin strips of faces with sky light 0 along the shore and at terraces; 25 % of the
level-1 pixels have sky 0 against 1.4 % of level 0. **Cause: air that is not stored is light 0.** `commit_l0` filled a chunk quarter without blocks in a section row
with 0, `voxelize_slab` left the half section without blocks at 0, `mip::downsample` left the octant of an absent child at 0: all "air, sky 0". The mesher lights a
face with the voxel in front of it, so a beach top at the edge of a row whose neighbour quarter held no block (typical at sea level beside a hill) and every face
beside an absent mip child came out black (shade x lightmap(0)). A section that is not there at all was already read as open sky (`mesh.rs` OPEN_LIGHT): the data
and the mesher disagreed. Fix: `voxel::OPEN_AIR` (air, sky 15) in those three places (light does not make a section non-empty). The shore streaks are gone in
the lk2 pictures; the dark bars inside terrain that remain are the world's own (they are in the real chunks too: unlit cells of the generated world).
This goes beyond "water fixes" but it is the confirmed cause of the reported streaks and three lines; cache format 2 (unshipped) covers it.

## Numbers (bench world, rd 32, ring N = 4, 1920x1080, warm 3000 ticks; `U:/mcwt/reports/lod-look/{lk0-base,lk1,lk2}/numbers.txt`)
- The noise floor (T against a rerun) is 0.0-0.7 dE: the rig is deterministic. The distant terrain streams in at ~1 column a tick, so at tick 3000 the LOD covers
  to ~300-450 blocks: bands 64-128 and 128-256 are full, 256-512 partial (block counts are in the tables). Pictures of one run share their coverage (`name@n.png`).
- Water dE (L vs T), base -> lk2: N 64-128 4.8 -> 1.0, S 64-128 5.6 -> 2.0, S 128-256 18.8 -> 16.1, W 64-128 7.5 -> 3.8, W 128-256 5.4 -> 2.6, E 64-128 7.7 -> 4.3,
  E 128-256 21.4 -> 18.3. Terrain dark runs (scene E) 15 -> 9 (the real chunks have 4), S 12 -> 10, E-forced-level-3 7 -> 0.
- Baseline texture detail (std L/T, target 0.8-1.25): terrain 0.43-0.85 at 64-256 blocks, foliage 0.68-0.88; canopy sky fraction 0.000 against 0.006-0.014 in
  the real chunks (solid canopies); seam step excess -0.4..-2.3 (no worse than the real chunks beside it); pan |dY| 26.8 (L) against 26.9 (T). These are LK-2 / LK-3's.
- Forced coarser levels (level sweep, scene E): water dE stays 35-90 at levels 1-3 and terrain dE grows 12 -> 29 (level 1 -> 3): the coarse water look is still off
  (the samples are a handful of blocks; the sea at L2+ is dark / its colour is not the tile's). Left for LK-2 (the tile array) and a look at the level-2 sea.
- GPU (RTX 4060 Ti, other agents' clients on the GPU at times, 3 rounds, medians, lod pass ms): 1080p base 0.58 -> lk2 0.54 (gpu p50 1.51 -> 1.49); proxy 4k
  0.67 -> 0.41 (the base side shared the GPU with another client in two rounds, so read it as "not heavier", not as a gain). Within the +0.1 ms budget.

## Left / next
- LK-2 onwards as in the plan; "voxel light of stored air in deep caves reads as open sky now" (an all-air cave section is bright in the distance; hidden inside terrain).
- The 6 biome cameras (needs a world survey); depth dumps as separate files (the metrics read views 6 / 10 instead).
- The coarse-level water colour (above); the real-chunk dark bars (the world's own lighting).
- `remote.py` / VM: disk and slots were short for hours (other agents); the first VM test run failed with "No space left on device" once.
