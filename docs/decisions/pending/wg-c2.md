# WG-C2: density blending (decisions)

- Code: `mc-core/src/overworld/blend_gen.rs` (plan, weights, dither, sea), `overworld.rs` (`density_grid` / `fill_terrain` split out of
  `build_terrain`, `build_surfaces_ext`, `set_blend`, `last_blended`), `world.rs` (`ChunkSource::set_blend`, flag on the chunk),
  `perf/terrain.rs` (workers get the link), `blend.rs` (`old_config`, loader), `mc-worldgen-config` `ConfigLoader`. No new setting:
  blending runs only when the world has a frontier (extension `worldgen`); everything else is the plain generator (tests: far chunks
  byte-identical, frozen goldens and all oracle tests unchanged).
- Exact continuation: the old chunk's stamp -> its config (`versions/` by hash; unstamped = vanilla of the level type) -> a second
  `OverworldGenerator` (cached per stamp per generator thread) gives the old density grid, biomes and sea level for the same chunk.
  Used per grid point from the NEAREST frontier chunk. Proxy when that chunk is itself blended (`Chunk.gen_blended`, saved as
  `MCRS.Gen.Blended`, in the summary, side-file format 2), has an engine other than 1, or its version file is missing.
- Weight `w = smootherstep(1 - max(d-1,0)/W)`: the `-1` makes the grid line next to an old chunk exactly the old density (test: first
  new column == old generator's column, water included). `W = blend_width(|H_old-H_new|, 0.5, 8 if biomes differ else 0)`, 16..96.
  Constants `MAX_SLOPE` 0.5 and `BIOME_TERM` 8 are mine; tune in C4.
- No max-filter/blur of W along the border (plan): W must be a pure function of the grid point so two new chunks agree on their shared
  edge without seeing each other; the heights it is built from are smooth, so W is too. A smoother needs a wider grid window (C4 if wanted).
- Proxy density `(H+0.5-y) * slope`, slope = the new column's own at its surface (0.3..8), top-blend applied: the mixed surface then moves
  about linearly with `w`.
- Sea level is mixed with the same weight per grid point, bilinear per column, rounded: a stepped (terraced) water ramp between two
  sea levels (20 levels over ~25-60 blocks looks like terraces). A real shoreline barrier was not built.
- Biome dither: old biome where `w > 0.5 + 0.2 * noise(x,z)` (hash value noise, 8 and 3 block features, no Random draws). The new
  chunk's stored biomes are the dithered ones (grass colour, surface, decoration follow them).
- Beaches: in the zone (`w > 0` at the column) a ground within 2 of the local sea level is sand over sand (extra `nextInt(4)` draws
  for the sandstone layer happen only there). Not done: old river mask continuation (C3 with carvers), cold-biome beach variants.
- Caves/ravines are NOT blended (C3): they run with the new config. Structures untouched.
- Summaries: an unreadable chunk is no longer cached as "none" (a read caught during a save would silently disable blending).
  `Host` write_world flushes `BlendContext` (every save, incl. autosave).
- Cost (`cargo run --release -p mc-core --example blend_demo`): zone chunk 0.925 ms vs 0.544 ms plain (1.70x, plan budget <= 2x); chunks
  beyond reach 1.00x. The example also writes `docs/extensions/worldgen/img/seam_before.png` / `seam_after.png`.
