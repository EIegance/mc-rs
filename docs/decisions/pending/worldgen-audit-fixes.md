# worldgen-audit-fixes (audit 1125: M1-M3, S1)

- M1 `BlendContext::summary`: a frontier chunk that cannot be read is retried (1 ms doubling to 100 ms) for a 4 s budget
  (`with_read_budget`) before it counts as gone; "gone" is remembered for the run (budget paid once per chunk), never saved to the
  side file. A real defer/redo was not possible (the generator has no "not ready" result); the wait is on the generator thread.
  A persistently unreadable (corrupt) chunk is treated as absent, as vanilla treats a corrupt chunk (it regenerates it).
- M2 `BiomeSource::beta_skips_structures(cx, cz)` = the chunk is populated by Beta in a region with `structures: false`
  (same rule as `beta_populator`). `place_start`: no start of any kind there. Stronghold ring points within 8 chunks of such
  a chunk move outward along their direction in 4-chunk steps (max 1024 chunks), then the biome search runs again; none found:
  that stronghold is skipped. Eyes of ender (`find_nearest_position`) skip such starts/positions (also old ghost starts).
  Villages starting just outside the core and reaching into it are NOT handled (still cut at the core edge).
- M3 stronghold positions are pinned for worlds with a version store (`switch_config` -> `set_pin_positions`): found once,
  saved as `Positions` (int array) in `data/Stronghold.dat` next to `Features`, read back whatever the active config.
  Worlds without a store: unchanged (no extra tag). Legacy worlds: positions are recomputed once with the active config, then pinned.
- S1 formations and custom features (surface/cave verdict) are not placed within reach + 96 blocks (square) of a foreign frontier
  chunk (`BlendContext::foreign_within`); far ones are the plain generator's.
- Worldgen version: no ENGINE_VERSION bump (output changes only for worlds with Beta structure-less regions, or a blend frontier
  with formations/custom features; vanilla unchanged). A bump would trigger S4 (engine-1 stamps lose their config).
- Not done: S2/S3 (seed LOD: feature work), S4 (needs a design choice before the first bump), S5 (needs a new stamp salt or
  refusing presets at vanilla height; not safe to guess).
