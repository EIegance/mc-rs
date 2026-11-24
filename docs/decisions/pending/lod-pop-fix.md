# LOD-POP-FIX: populated near seed land, review findings 1, 2, 4 (2026-11-24)

Review: `U:/mcwt/reports/review-lod-1124.md`. Code: `crates/mc-core/src/lod_seed/populate.rs`, `lod_seed.rs` (SeedInfo), `world.rs`
(`ChunkSource::reset_structures`), `mc-server/src/gen_net.rs`.

1. **Structure state per region.** `PopWindow::world` resets the source's structure features to a new source's
   (`ChunkSource::reset_structures`, the features `with_config` makes); `build` resets them after a region too, so starts never
   pile up. The generator is kept (no per-region state). Test: the old shared-source path differed in 2 of 16 nodes of the
   village region; now B alone == B after A == B on another worker.
2. **Region borders: ring of 2 on every side** (`RING_LOW = RING_HIGH = 2`). Measured (8 forest seeds, blocks differing
   within 4 blocks of the line between the two regions' worlds): ring 1: 35554, 2 low / 1 high: 29356, 2/2: 25374, 3/3:
   ~16-28k. Forests / taigas join (7919: 920 -> 5, 23757: 476 -> 0); jungles stay torn under any ring (dense overlapping
   populations: the region's whole history shows through). Cost: world 9.11 -> 13.10 ms/node (+0.60 voxelize), +41 %.
   Tried and dropped: per-population big-oak state (D31), no clear gain and a non-vanilla hook in `populate_chunk`.
   Not done: one region owning each border population (needs half-chunk merging of two worlds). Open idea: 16x16-chunk
   regions = half the lines and cheaper per node (20x20 loaded per 256 chunks), but 4x first-region latency and cache size.
3. **map_features.** `SeedInfo.map_features` (default true). Wire: marker `NST1` right after the deflated config, only when
   off; older clients ignore it, older servers never send it (= on, as before). SP: `level.dat` `MapFeatures`. The stamp gets
   `|no-structures` only when off: a world with structures keeps its stamp and cache.
- **No stamp bump for the ring change.** V2-7 landed after build 0.7.20, so no shipped cache holds populated nodes of the old
  order; dev caches keep old near nodes until re-asked (toggle `lod_seed_populate`).
- Screenshot not taken (needs a local client build; never on the PC).
