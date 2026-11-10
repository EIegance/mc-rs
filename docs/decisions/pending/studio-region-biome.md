# STUDIO-REGION-BIOME: a Beta region's biomes win over the vanilla layers (QUEUE row 93)

Branch worktree-agent-a42b74a9cedf82cdd. Only configs with a region that has the Beta interior are touched; every other config takes the old code path
(no extra layer, no extra hash lookups).

## What it does
- One rule, `RegionSet::beta_biome_at` (`mc-core/src/overworld/regions.rs`): a block column whose region weight (`inside`) is at least 0.5 takes the
  `beta_*` biome (ids 40..=50) of Beta's own climate. It is the bound the chunk generator's `overlay_surface` already used, so the stored chunk biomes
  and the biome source now agree everywhere (before, the biome source still answered the vanilla ocean / swamp / forest there).
- Block level: a new layer `Kind::BetaBlock` wraps the Voronoi layer (`biome_layer.rs`), so `BiomeSource::get_biomes` / `get_biome` and every reader of
  them (generator, Studio map, 3D preview, rain / climate) see the Beta biomes.
- Cell level: the region layer (`RegionSet::apply`) puts the Beta biome into the noise-biome cells that are at least half inside, ocean / mushroom /
  river-flag cells included, so the terrain weights of the density grid no longer read a vanilla ocean there. Rivers stay out as before (`NO_RIVER`).
- Border: the outer half of the blend band (weight under 0.5) keeps the vanilla biomes, so the biome border sits about 64 blocks inside the footprint (edge
  128) and the terrain still blends smoothly (density mix by weight, unchanged).
- The Studio 2D map: `OverworldGenerator::build_terrain` now includes the Beta density blend (the same call the generator makes), so the heights of the
  region show Beta's ground; its colours are the `beta_*` palette colours via the existing custom-biome palette. One code path with the server.

## Decisions
1. Existing worlds: chunks already generated keep their blocks and biomes; new chunks use the new rule (the ring chunks of a Beta region differ from what
   the old build would have made: the vanilla density there now reads Beta cells instead of ocean cells).
2. Worldgen version marker: `ENGINE_VERSION` (store.rs) is NOT bumped. Its contract is "the old engine's code stays runnable", which nothing implements;
   a bump would only make every stamped chunk of every world unblendable. The change is limited to configs with a Beta region.
3. The cell level uses Beta's biome at the cell centre (4 blocks); the block level is exact per column.
