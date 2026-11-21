# srv-perf-4: server tick in a big village (behaviour identical, no setting)

Base = origin/main 99a0dd446. Bench `town_bench_one_town_of_200` (`TOWN_BENCH=day,dusk,night,alarm TOWN_GUARDS=1`), oracle VM (PMU), mean tick-thread user-space
instructions per tick. Villager cell hashes identical in every phase (day 77c69b41.., dusk b01a523d.., night e4426e8b.., alarm 65579589..; the alarm hash differs from
srv-perf-3's because the guard logic changed since, base and branch agree).

| scenario | base | after | change |
|---|---|---|---|
| day | 3,568,767 | 3,519,965 | -1.4 % |
| dusk | 2,991,171 | 2,941,974 | -1.6 % |
| night (guards) | 3,172,268 | 3,050,193 | -3.8 % |
| siege (alarm) | 5,483,805 | 5,391,187 | -1.7 % |

Survey scenes (`remote.py perf --vm oracle`, 2 interleaved rounds; instructions are deterministic, spread 0.001 %), Minsn/tick base -> after: hall 6.2343 -> 6.2315 (-0.04 %),
crowd 107.7393 -> 107.7348, busy 41.1685 -> 41.1143 (-0.13 %), tnt 83.0165 -> 82.9657 (-0.06 %). Nothing is slower in instructions (tnt cycles -0.9 % is round noise).

Profile of the base (flat; one-time `soft_math::div_small` 5 % in the day profile is the sine table's first build, not a per-tick cost): `clone_light` 3-5 %, `push_away_fused`
4-5 %, collision ~10 %, path memo / `blocking_type_raw` (alarm) 10 %+, `vox_claimed` 3.2-3.7 %, `vox_guard_cands` 1.4-3.9 %, `vox_nearest_bell` 1.1 %, `living_sync_equipment` 1.2 %.

Changes (all pure, same answers, same order):
1. `section_class::MONSTER` (bit 128, next to `FLEE`): set on every `PathMob` of a hostile kind (`is_monster_kind`; the kind never changes). Entries stay `MOB | ..`, so every MOB query is as before.
2. `vox_guard_cands`: the monsters first by the MONSTER bit alone; a box without one (most guard picks / spread checks) returns without walking the villagers. Then the villagers in a second query
   (guards' target counts as a small list instead of a `HashMap`). Same candidates, same order.
3. Same bit for `vox_menace` house scan, `vox_hostile_id_near` (clerics.rs) and the patrol hostile list (their closures / keep filters are unchanged).
4. `vox_claimed`: from the 8th question of a pass the rows are indexed by job / bed position (`ClaimIndex`); earlier questions scan as before.
5. `living_sync_equipment`: the stack is cloned only when the slot changed (it was cloned for every slot of every mob every tick).
Tests: `the_monster_class_bit_is_the_hostile_kinds_only`, the class-grouped box query test now also asks the MONSTER masks, `the_claim_view_answers_like_the_box_scan` runs through the index.

Left: `clone_light`, `push_away_fused`, collision and path machinery; `vox_nearest_bell` (its `bell_functions` check has side effects in sorted order, so it was left alone);
`vox_poi_build` (one-time per chunk) scans 4096 cells per section.
