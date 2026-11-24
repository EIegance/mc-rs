# LOD-V2-7-NEAR: near seed land from the real population (branch lod-v2-7-near)

Audit finding 4 (`U:/mcwt/reports/lod-look-audit-1124.md`) + V2-PLAN D5 near part. Levels 0-1 of a seed node are now the chunks of a scratch
`World` (`mc-core/src/lod_seed/populate.rs`, `PopWindow`) generated and populated by the server's own code (`World::load_chunk` ->
`populate_chunk_at` -> `populate::populate_chunk`: structures, lakes, dungeons, ores, trees, plants, snow), voxelized by `lod_vox::voxelize` like a
real chunk. Levels >= 2 keep the statistical forests. `SAMPLER_VERSION` 7 -> 8 (old seed sections are purged by the stamp).

Decisions (closest to the spec; no user question needed):
- **No new switch.** Follows `lod_seed` (V2-PLAN: a `lod_seed_populate` toggle only if > 2 ms a chunk on the bench PC class; see the numbers in the
  report). `Sampler::populate` is the code switch (off in mc-core's unit tests so the older generator-stage tests keep their meaning).
- **Window rule:** a chunk is read once its 3 x 3 neighbourhood is loaded (then every population that writes into it has run). The window keeps at
  most 576 chunks (~64 MB at vanilla height) and then starts again from nothing (the `ChunkSource`, with its structure starts, is kept). Dropping
  single chunks is not done: a dropped chunk would come back without the features its populated neighbours already wrote into it.
- **Structures assumed on** (`generate-structures` default): the seed info carries no `map_features` flag; a world with structures off may differ in
  the chunks a structure would touch (the structure pieces draw from the population Random).
- **Light:** the window's light (generator straight-down + the populations' own updates), with the seed land's shade floor (`SEED_SHADE_SKY` 12) on
  air as before, so seed and real near land keep the same brightness rule.
- **Seed worker stack 256 MB reserved** (the integrated server's own size): population recurses; a stack overflow would abort the client.

Known differences from the world the player meets (inherent, not fixable without the server's history): populations that overlap a neighbour's
features when the server ran them in another order (the second tree does not fit, the Random draws after it shift), big oak heights (vanilla keeps
the first height per biome per session, D31), and cascades the server ran differently.
