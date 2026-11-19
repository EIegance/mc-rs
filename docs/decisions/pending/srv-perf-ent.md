# srv-perf-ent: server tick, vanilla entity code (behaviour identical, no setting)

Tick-thread user-space instructions per tick on the oracle VM (perf_event_open), base = origin/main 0619ede12, medians of 3 runs (survival rounds: 2). Same
sequence of phases on both sides; every villager cell hash of the town bench is identical (4377d0e1 / 87bfa20a).

| scenario | before | after | change |
|---|---|---|---|
| town 1x200 day (`town_bench_one_town_of_200`) | 4,131,357 | 3,731,294 | -9.7 % |
| town night | 3,084,686 | 3,055,693 | -0.9 % |
| town alarm (20 zombies) | 3,731,189 | 3,677,739 | -1.4 % |
| srv-farm (420 mobs + 20 hoppers, `--phases hall`) Minsn/tick | 25.274 | 24.749 | -2.1 % |
| survival `fly` / `crowd` / `busy` Minsn/tick | 59.41 / 111.01 / 80.85 | 58.95 / 109.41 / 78.69 | -0.8 / -1.4 / -2.7 % |

Changes (all pure: same answers, same RNG draws, same order of reads that matter):
1. `block::registered` (and so `by_id` / `is_solid`): air (id 0) and a vanilla table row answer from `INDEX` alone (inlined); the extension tables (4 lookups, `lacks_block`)
   were asked for every air read. `registered_slow` is the old body.
2. `World::is_in_wall_eyes` (every living tick, 8 `is_solid_block` reads): each axis is floored twice instead of eight times and a cell asked before (it was not solid) is not
   asked again. A read changes nothing, a repeated cell is the same chunk.
3. `vox_inside_gated_fence` (flood fill, up to 200 cells, ~1000 set operations): `PosSet` instead of SipHash `HashSet` (only `contains` / `insert` / `len` are used).
Tests: `world/srv_ent_tests.rs` (in-wall vs the old eight-point loop on 3000 random cases, NaN / inf / unloaded columns; `registered` / `is_solid` for every id 0..4096).

Profile of what is left (town day): `tick_entity_with` 7 % (the 3.7 KB `Entity` swap), `clone_light` + `EntityBase::clone_from` + the `ItemStack` slice clone ~7 % (the working
copy), `move_collide` 4 %, `push_away_fused` 3.7 % (22 % of the farm: one `entity_map` lookup per list entry), `can_walk_on` 3 %. Tried and dropped: `can_walk_above` through the
`scan_class` table (-0.07 %, not worth the table's staleness risk).
Not done (risk / size, for a later slice): (a) `Entity::PathMob(Box<PathMob>)`, or boxing `dmd` (432 B) / `horse` (232 B) / the two equipment arrays (480 B): ~30 % of the copy and swap
cost, but 130-210 call sites each; (b) a position cache in the section lists to skip the `entity_map` lookup in `push_away_fused`: needs every writer of an entity position to refresh it
(pistons, teleports), no safe hook today; (c) a cheaper hasher for `entity_map` changes its iteration order, which VOX code (`patrols`, `threat`) walks.
