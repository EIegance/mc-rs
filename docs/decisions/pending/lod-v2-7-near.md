# LOD-V2-7-NEAR: near seed land from the real population (branch lod-v2-7-near)

Audit finding 4 (`U:/mcwt/reports/lod-look-audit-1124.md`) + V2-PLAN D5 near part. Levels 0-1 of a seed node are now made from a scratch `World`
(`mc-core/src/lod_seed/populate.rs`) that generates and populates with the server's own code (`World::load_chunk` -> `populate_chunk_at` ->
`populate::populate_chunk`: structures, lakes, dungeons, ores, trees, plants, snow), voxelized by `lod_vox::voxelize` like a real chunk. Levels >= 2 keep
the statistical forests. `SAMPLER_VERSION` 7 -> 8 (old seed sections are purged by the stamp).

Decisions (closest to the spec):
- **Regions, deterministic.** Made 8 x 8 chunks at a time (aligned; 16 level-0 / 4 level-1 nodes): a new world loads the region + a 1-chunk ring row by row
  (then every population that writes into a region chunk has ran), big-oak state (D31) cleared per region. A first version kept one walking window per
  worker: its output depended on the worker's history (a level-1 node disagreed with its own level-0 child, tests caught it). Regions are shared by all
  workers (process cache, 8 regions ~64 MB, LRU) and the worker that made one puts its other listed nodes at once (`Sampler::take_extras`).
- **Setting `lod_seed_populate` "Accurate Near Trees"** (Distant Terrain in the game; in the launcher / Server Manager tree on a new sub-page
  Distant Terrain > Terrain From Seed with `lod_seed` and `lod_seed_threads`, the page held twelve; needs `lod_seed`, Live). **Default ON = coordinator default, user to confirm.**
  Added because the cost is over the plan's 2 ms a chunk line: OVH VM 2.3-2.6 ms a chunk (region 147-156 ms: ores 33, caves 25, terrain 21-24, surface 13,
  springs 12, light 11, height map 10). Off = today's statistical near land (test `the_setting_off_is_the_statistical_near_land`). Live: the near
  levels (0-1) of the other setting carry their own stamp (`stamp ^ NEAR_STATS_STAMP` when off), the source restarts and the view asks the answered
  near nodes again (`LodView::restale_up_to(1)`); what is drawn stays until replaced, the far levels are untouched (test
  `the_populate_setting_restamps_only_the_near_levels`). `MC_LOD_SEED_POPULATE=0` forces off (dev / bench A-B).
  Possible speed-up later: skip the ore block writes (draws kept) on the scratch world (-20 %), at the cost of exact cliff ore/dirt/gravel specks.
- **Structures assumed on** (`generate-structures` default): `SeedInfo` carries no `map_features`; a world with structures off may differ where a structure
  would touch (structure pieces draw from the population Random).
- **Light:** the scratch world's light with the seed land's shade floor (`SEED_SHADE_SKY` 12) on air, as before.
- **Seed worker stack 256 MB reserved** (the integrated server's size): population recurses; an overflow would abort the client.

Known, inherent differences from the player's world: populations overlapping a neighbour's features when the server ran them in another order (the
test measures it: >= 50 % of log columns kept against a world loaded in another order; exact against the same order), big-oak heights (D31), cascades.
