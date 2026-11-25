# perf-srv-1125b (items 4 and 5 of fable-server-perf-1125)

Bench: `siege_bench_table` on ovh (`SIEGE_BENCH=1 SIEGE_ONLY=off,ragdolls`, new `SIEGE_RAIN=1`: rain at full strength all run), tick-thread user
instructions, siege-window mean per tick (Minsn). Villager hashes identical before / after in every row.

| run | before (origin/main + bench switch) | after | delta |
|---|---|---|---|
| off, no rain | 2.486 | 2.488 | noise (the change is behind `is_raining()`) |
| off, rain | 2.478 (calm 1.949) | 2.466 (calm 1.942) | -12 k/tick, -0.5 % |
| ragdolls, no rain (item 4 only) | 6.713 | 6.680 | -33 k/tick, -0.5 % (SHELVED) |
| ragdolls, rain | 8.357 | 8.301 | -56 k/tick (item 4 + 5) |

## Item 5, rain: LANDED, smaller than estimated
`World::is_raining_at` got a fast path (`world/fire.rs`): when the chunk is in the slot cache, its precipitation height is computed, its column biome is
stored (not 255) and it has no band cells, the sky access, precipitation height and biome are read off one chunk reference instead of five lookups
(`has_sky_access`, `get_precipitation_height`, `band_id_at`, `is_chunk_loaded_at`, `loaded`); everything else takes the old path. All callers gain
(entity move, fire spread, fishing, client rain particles). Proof: `is_raining_at_matches_the_vanilla_reads` (12 000 random queries, cold and warm
columns, 255 biomes, snowy / desert / plains, above and below the height, with and without rain, unloaded chunks skipped) against the old read order.
- The proposed fused feet+head function was NOT written: in the open feet answers true and the head call never runs; under a roof both fail at the sky
  check. It would save one lookup only in the rare mixed case.
- The report's premise (get_precipitation_height 3.5-4.5 % in the rain-free bench) is not the mobs: `is_raining_at` returns at `is_raining()` there. The
  callers are `World::tick_chunks` (1 in 16 chunks per tick, 225 chunks) walking COLD columns in a fresh bench world; in a long run the columns are
  cached (invalidated only by a block change at or above the height). Not touched.

## Item 4, sleeping ragdoll bodies skip their steps: SHELVED
Implemented (skip the three `step()`s, the pose copy and the safety net when every part sleeps after `refresh_blocks` / `liquids`), gain -0.5 % of the
ragdoll variant (-33 k instr/tick with 13-15 corpses; the report estimated -0.2-0.4 M). Not landed: the result is not identical. Test with a body that
is stepped anyway as reference: bit for bit equal until something wakes it from outside (a kick: equal), but after a block under it goes the two differ
from the first contact on (1e-7 growing to 1e-3 in six ticks, chaotic contact order: the rapier broad phase / solver keeps history that a step of a
sleeping body updates). A measured win this small does not pay for a different trajectory. The rest of the sleeping cost is `refresh_blocks`
(`get_block_collisions` per tick), which would need the "every 4th tick" change of timing.
