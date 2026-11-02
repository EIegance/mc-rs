# wg-beta-1: Beta 1.7.3 generator (PRESETS-2 slice 8)

Decided by the agent (spec silent); the user may overrule. Code: `crates/mc-core/src/beta/`, `world/beta_pop.rs`. Evidence: `beta::tests` (goldens of WG-BETA-0, VMs only).

1. **Parity reached**: raw chunks (blocks, height map, biomes, temperature / downfall bits), populated chunks (blocks, metadata, height map, chest / spawner
   tile entities slot by slot) and the sky light are identical to the goldens for the 3 seeds x 64 chunks. No list of tolerated differences.
2. **Quirk found, now in the spec**: `Block.IS_SOLID_RENDER[leaves]` is `true` in the generation world (`LeavesBlock.isSolidRender()` is `!culling`, read
   by the `Block` constructor before `culling` is set; the opacity is then lowered to 1). So birch / pine / spruce do not overwrite leaves under them and
   mushrooms stand on leaves. Ported as is (`world::is_solid_render`).
3. **Model world, not the 1.6.4 world**: population runs on `beta::world::BWorld` (b1.7.3 `setBlock` / `onAdded` / `onRemoved` / neighbour updates, falling
   sand, flowing-liquid immediate ticks, leaf decay flags, light as `WorldChunk` keeps it) and the changes are written back with flags 2
   (`world/beta_pop.rs`). Reason: exact draw order and block behaviour of b1.7.3 independent of 1.6.4 block code. Lost: scheduled ticks (the model
   drops queued ticks as the original's harness does); liquids placed by springs are settled, the 1.6.4 world may tick them again.
4. **Window = the 2 x 2 chunks `cx..=cx+1`, `cz..=cz+1`**. A feature that reaches beyond (a big oak near the edge) reads air / writes nothing there; the
   original would read the loaded neighbour (parity test windows are the whole 10 x 10 and pass). Rare, not seen in the goldens.
5. **`World.random`** (fizz, flowing lava ticks, drops) is seeded per population from the world seed and the chunk (`seed ^ cx * 341873128712 ^ cz *
   132897987541`), so a world is reproducible. The parity test seeds it as the harness does (`setSeed(seed)` once).
6. **Config**: `GenConfig.beta: Option<BetaTerrain>` (absent from the document and the hash while `None`; vanilla hash `15e51225ee32624c` unchanged), preset
   `beta-1.7.3` = base vanilla + `beta` + 11 band biomes `beta_*` (ids 40..=50, column biomes, no band rules). No structures (`place_structures` is
   forced off), no animals at population, no perf-layer terrain workers for such a source.
7. **Colours**: per-biome grass / foliage from the 1.6.4 colour maps at the climate each biome has in the b1.7.3 table (approximate: jungle, forest,
   plains, taiga, desert, ice anchors); water not tinted, one sky colour. Exact per-column colour of b1.7.3 later (as the user answered).
8. **Height**: chunks are 128 tall in a 256-tall world (the original's height; the top half is air). Sea level 64 (water top block 63) is kept, so the
   water is one block higher than 1.6.4's.
9. **Spawn point** still comes from the vanilla biome layers (`generator.biome_source`), then the usual grass search; may start next to water.
10. **Chests** keep metadata 0 (facing) as the original wrote it; the 1.6.4 chest renders it south.
11. `mc_update::COMPAT` not bumped: no block / item id, packet or world format change (the worldgen document gains an optional key; biome definitions
    use the existing band-biome sync).
12. `tests/data/worldgen_frozen.txt`: three rows for `beta-1.7.3` (engine v1) added; `tests/bands.rs` skips the preset (it has band biomes by design).
