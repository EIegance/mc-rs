# WG-C3: carvers, rivers, structures, decoration in the blend zone (decisions)

- Code: `mc-core/src/blend.rs` (`CarveMap`, `carve_map_from`, `BlendContext::carve_map` / `blocks_new_start` / `foreign_stamp`),
  `overworld.rs` (`carve_chunk_mixed`, `Carver::place_one`), `overworld/blend_gen.rs` (`CarvePlan`, river rule), `structure/mod.rs`
  (`set_blend`, check in `place_start`), `populate.rs` (`on_blend_cliff`), `world.rs` (`ChunkSource::set_blend` hands the context to the
  structure features). No new setting (blending runs only with a frontier, extension `worldgen`).
- **Carvers: exact, not tapered.** The plan said "old carvers where w_old >= 0.5, new elsewhere, radius scaled down near the switch".
  A start is decided by its own position instead, one config for its whole tunnel: old config when a foreign frontier chunk lies within
  the carver range (Chebyshev, chunks; max of old and new range, capped 8, or 16 for ranges > 8) of the start, new config otherwise.
  A tunnel that crossed into an old chunk was made by an old-config start there, so it continues exactly (test: 100% of the old
  generator's carved cells in the new chunks next to the old ones are carved, 12173 of 12173); a new-config start cannot reach an old
  chunk, so no tunnel ends in a wall and nothing needs tapering. Cost: cave density changes where the old band ends (8 chunks from
  the old chunks), hidden by the length of the tunnels; a fade by probability would leave walls, so it is not done.
- Carver reach of the zone: chunks up to 16 chunks from an old chunk can get old-config tunnels (their start is in the band); beyond
  that nothing differs (test: byte-identical). Terrain, surface and biomes keep the 6 chunk / 96 block zone.
- Only the frontier's border chunks (a frontier chunk with a missing 8-neighbour) are sources for the carve map; a start deeper inside
  the old world than 8 chunks from every border chunk is the new config's (it cannot touch a new chunk). Ties between two stamps go to
  the first source in scan order (all equal for the usual single old stamp). An old config that cannot be run (unknown engine,
  missing version file) = its starts are the new config's.
- A blended chunk made only with old carvers (outside the 6 chunk zone) is not flagged `gen_blended`: its terrain is the plain output
  of its stamp, and exact terrain continuation for a later switch matters more than its caves.
- **Rivers:** old river / frozen river biome columns are not dithered while the old weight > 0.3 (plan), and the weight along an old
  river's channel uses a 1.75x wider blend (`RIVER_WIDTH_MUL`, mine) so the valley keeps going. Test (new config with rivers elsewhere):
  324 of 415 old river columns in the first three chunks stay river (plain new chunks: 0); they fade out ~4 chunks (64 blocks) in.
- **Structures:** a new start is not made while a foreign frontier chunk lies within 8 chunks of its start chunk (pieces never leave
  that radius). Old saved starts are untouched. Checked after `is_feature_chunk`, so only a would-be start pays for it. **Strongholds
  are exempt** (their 3 positions are fixed; a blocked one would be gone for good and the End could become unreachable); a stronghold
  near the seam may be cut by it. Decide if you want that instead blocked.
- **Decoration:** population already uses the blended biome (chunk biome bytes are the dithered ones) and the new config's ore lists
  (ores are not biome-dependent): nothing changed. New: in a `gen_blended` chunk, trees and sand / clay / gravel patches are skipped
  where the ground rises or falls more than `BLEND_CLIFF` (4) blocks within 3 blocks (random draws of the skipped feature are not made;
  only inside blended chunks, so vanilla and far chunks are untouched).
- Cost (`blend_demo`, same machine): zone chunk 0.98 ms vs 0.57 plain = 1.71x (C2: 1.70x), far chunks 1.00x. With the new config's
  carvers off the plain chunk is cheaper and the same blend costs 2.1x (0.49 -> 1.04 ms).
- Screenshots: `docs/extensions/worldgen/img/c3_xray_before.png` / `c3_xray_after.png` (seed 35, new config without carvers and with
  other rivers; red = caves under the ground, blue = rivers, black = border of the old chunks). `blend_demo --seed N --no-carvers
  --river-zoom N` makes them.
- Test seeds: rivers need seed 35 (the layer config of the test zooms its river layer twice more; at seed 12345 there is no river near
  the origin). Mineshafts with chance 1.0 stand in for villages (no biome condition).
