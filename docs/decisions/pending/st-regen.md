# ST-REGEN (slice 14): fast preview regeneration - decisions

- Preview detail flags are honoured by `gen3d::apply_detail` (config with the pass switched off: ores / patches, trees + foliage + vines + band-biome
  decoration, structure starts + desert wells, lakes / dungeons / springs) and by `preview_base_chunk` (surface off = filled terrain only, terrain shape
  off = a flat plate at sea level with the real biomes, caves off = skip the carve step). All seven on = the real generator, untouched (exactness tests).
- Terrain shape off is a flat plate (grass / dirt / stone, bedrock under it), not "no terrain": the other passes need something to run on. The far field
  is hidden with it.
- When ores, trees, structures AND population are all off the job ends after stage 1: the raw chunks are sent as Full. The vanilla population pass also
  places snow / ice and animals, so a "Terrain only" preview has no snow cover. Chosen because it turns 380 ms into 66 ms at 32 x 32.
- Dirty regions (`gen3d::dirty_chunks`): an edit that only changes band biomes' terrain / surface definitions (same area, same layers / terrain / surface
  / bands) remakes the cached chunks within 1 chunk of a column of a changed biome (more with a wide blend kernel of any biome) and keeps the rest of the
  base and carved caches. Anything that can reach further (terrain graph reading ocean / regions / interior distance, interior rise, stamps, surface
  rules by distance, formations, vertical bands, a changed `kind`) falls back to the whole area. The result equals a fresh preview (test).
- Stage 2 (decoration) is NOT limited to the dirty chunks: a population reads blocks earlier populations wrote, so a changed chunk can change the trees
  of the chunks after it in the load order; a partial run would not equal the server path. It stays the whole area, one thread (about 1.1 s at 32 x 32,
  0.27 s at 16 x 16). The next step for "edit to final picture" would be to run it on a dirty bounding box and accept a documented non-exactness; open.
- Scheduler: stage 1 orders chunks by distance to the camera target (`Request.focus`), epochs cancel stale jobs (existed), generation uses every core.
- Far field: tiles from the density columns (`OverworldGenerator::corner_tops_cols`: one noise column per texel column; falls back to the whole 5 x 5 grid
  for interior / river / region / wide-kernel configs), only the chunks a clipmap level samples (coarse levels skip chunks), nearest the camera first, an
  edit that leaves the terrain alone keeps the tiles, a terrain edit keeps the old tiles on screen. The far field is now ON by default (`ViewLook.far` = 2,
  about 1 km); the dock's own look storage still overrides it.
- Fixed on the way: a cave-only re-run with cached base chunks made no volcano cavity anchors (the worker's generator did not exist); it does now.
- Bench: `mc-world-studio --regen-bench <file>` (headless) driven by `tools/scripts/studio_bench.py`; sizes are the area side in chunks. The numbers in the
  report are from the Azure VM (the user was playing); the PC run needs `package_personal.py --no-bump --fast` in a checkout under U:/mcwt/.
- No packet / block / item change, so no COMPAT bump.
