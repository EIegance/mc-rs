# Parity reading audit: chunk population and decoration (2026-11-12, read-only)

Scope: `crates/mc-core/src/populate.rs`, `feature.rs` (patches, plants, lakes, springs, vines, desert well), the
population trigger (`world.rs` `populate_neighbors` / `populate_chunk_at` / `load_chunk`), `structure/mod.rs`
`place_in_chunk`, against `reference/src/server` (`OverworldChunkGenerator`, `FlatChunkGenerator`,
`NetherChunkGenerator`, `TheEndChunkGenerator.populateChunk`, `FeatureDecorator`, `EndIslandDecorator`, the `Biome`
subclasses, `NaturalSpawner.populateChunk`, `World.canFreeze` / `canSnowFall`, `WorldChunk.populate`). Every extension
off. No cargo, no oracle run; each item needs a probe before any fix (parity lane, `docs/ref/PARITY.md`).

## Coverage found
- Strong: whole spawn areas byte for byte (`oracle_population.rs`: seeds 42, 9, 4, 2, 53, 38, large biomes, with and
  without structures, so desert, extreme hills, forest, jungle, mushroom island, swamp, ocean, plains); load order
  (`oracle_population_order.rs`); animals and `World.random` afterwards (`oracle_population_pets.rs`, seeds 37s / 57s,
  so taiga snow too); Nether (`oracle_nether49*`); End (`oracle_end.rs`); decorator counts per biome
  (`decorator_table.rs` is generated from `decorators.golden`); superflat (`oracle_flat.rs`, biomes 1, 2, 4 only).
- Thin or none: superflat with biomes other than 1/2/4 and `decoration`; anything that depends on JVM-lifetime state
  (a second world in one single-player session); nested population reaching a structure start.

## Checked and identical (no action)
Population seed (`(cx*a + cz*b) ^ seed`, long math), order structures -> water lake (not desert/desert hills, not
village) -> lava lake (`nextInt(nextInt(120)+8)`, `<63 || 1/10`) -> 8 dungeons -> `Biome.decorate` -> animals ->
ice/snow at +8; `FeatureDecorator.decorate` draw order (veins dirt 20/32, gravel 10/32, coal 20/16, iron 20/8 <64,
gold 2/8 <32, redstone 8/7 <16, diamond 1/7 <16, lapis triangular 16/16; sand x3 size 7, clay x1 size 4, the gravel loop
placing the sand patch; trees with the 1/10 extra and x, z, pick, getHeight order; huge mushrooms; flowers + 1/4 rose;
grass with pick after the coordinates; dead bush; lily pad x, z, y + sink; mushrooms in/out of the loop with their
mixed y sources; per-biome reeds x, z, y then 10 extra x, y, z; pumpkin 1/32; cactus; 50 water / 20 lava springs);
`pickTree` / `pickPlant` per class; extras (desert well 1/1000 at getHeight+1, emerald `3+nextInt(6)` y 4..31,
7 silverfish veins size 8 <64, 50 jungle vines at 64); `NaturalSpawner.populateChunk` (species from `World.random`,
z tested against rangeX, yaw, sheep colour); creature lists per biome; `canFreeze(.., false)` / `canSnowFall`;
Nether order and counts; End decorator; `WorldChunk.populate` conditions (duplicated tests kept); flat order.

## Suspected mismatches (crashes first)

| # | Rust file:line | Java method | What differs | How a player notices | Confidence | Suggested oracle probe |
|---|---|---|---|---|---|---|
| 1 | `structure/mod.rs:1359-1362` | `StructureFeature.place` -> `StructureStart.postProcess` | Re-entering the post-process of a start that is already being post-processed (a nested population reached from inside it) panics in Rust ("not ported"); Java re-enters and goes on (or CMEs only if an inner piece is removed). | Server crash where the original keeps running. Reachability looks very low: pieces clip to the chunk box, which lies inside the four loaded chunks. | low (reachability), high (code) | Only if a fuzz run ever hits the panic: capture that world's load order with `PopOrderProbe` and compare. |
| 2 | `populate.rs:187-188` -> `populate.rs:339-399` (`biome_decorate`, no `TheEnd` arm) | `FlatChunkGenerator.populateChunk` -> `TheEndBiome.decorate` = `EndIslandDecorator.decorate` | A superflat world with biome 9 (Sky / The End) and `decoration`: Java runs the End decorator (veins, then `nextInt(5)==0` obsidian pillar on end stone with an ender crystal, and at chunk 0,0 an ender dragon with `nextFloat()*360` yaw). Rust runs the plain `FeatureDecorator` after the veins (sand/clay/gravel patches, the 1/10 extra oak or big oak, flowers, grass, mushrooms, reeds, 1/32 pumpkins, 50+20 springs). | A custom preset such as `2;7,2x3,2;9;decoration`: Rust grows flowers, grass and the odd tree; the original has none and spawns an Ender Dragon over the overworld at 0,128,0 (with end stone layers also pillars and crystals). | high (code) | New flat variant: `worldflatsky.json` with `2;7,3x121,2x3,2;9;decoration` and one with grass top, spawn area saved, entities listed (dragon, crystals). Fix: route `BiomeKind::TheEnd` through the `populate_end` body (veins, pillar, dragon) with the population Random. |
| 3 | `populate.rs:519-522`, `world.rs:3213` (`ChunkSource.big_oaks`) | `Biome.largeTree` (static `Biome` singletons, D31) | Big oak state (`height` rolled once, then only lowered; `foliageClusterHeight`) lives per chunk source in Rust and per JVM in Java: the second world opened in one single-player session (and a superflat world after a default one) inherits the first world's big-oak heights in the original; Rust starts at 0. | Big oaks in new chunks of the second world of a session differ in height from the original (same seed, same load order). Dedicated servers are unaffected (fresh JVM). | medium (code), low impact | ServerProbe on the integrated path: generate world A's spawn area, then world B in the same JVM; compare B's saved chunks with Rust generating B after A in one process. Decide whether to keep per-process state (a process-wide map keyed by biome id). |

No mismatch was found in the overworld, Nether or End population order, counts, offsets or Random draws; the
existing goldens cover those paths.
