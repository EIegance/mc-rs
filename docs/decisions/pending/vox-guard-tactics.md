# vox-guard-tactics: archers find a line of sight, swordsmen take cover (overhaul on only; off = vanilla)

Slices 4 (VOX-CREEPER-LOS) and 5 (VOX-UNREACHABLE) of `vox-gap-audit-1121.md`. No setting; code in `world/vox/vantage.rs`, hooks marked `VOX-GUARD-TACTICS` in `combat.rs`, `archers.rs`, `tactics.rs`
(`vox_tactics_move`), `guards.rs` (`vox_guard_pick`), `village_data.rs` (two alert calls), `vox_ext/mod.rs` (`VoxRuntime.vantage`). `menace.rs` is untouched. Gated by `vox_menace_on()` (the
overhaul + `rt.menace.off`, the A/B switch of the report tests).

- **Archer on a creeper it cannot see**: the pick takes it when a cell with a line exists (bounded search, <= 400 ray traces, radius 10 round the guard, or round a point 22 blocks from a far target;
  cells 8 blocks or more from the creeper and from every creeper, at most 18 from the target); the pursuit hook walks there (normal speed), stands and shoots with line + range, never chases.
  A failed search is not repeated for 40 ticks.
- **Targets no swordsman can reach** (the pick's path verdict 2, within 22 blocks, in sight): an archer takes them without the path check and shoots from a cell with a line; the bow is used at any range
  above the sword range (`vox_vantage_marked`). A swordsman that noted such a skeleton (the existing `unreach` record) stands in a cell the skeleton cannot see (search radius 12; else beside the nearest
  villager), held 60 ticks after the last record; only skeletons within 18 blocks.
- **Under the target**: the vanilla path check lets a goal end within 1.5 blocks of the target at any height (a skeleton at the edge of a hill). A guard within 4 blocks and 2.5+ under its target for
  60 ticks: a swordsman gives it up (shunned 400 ticks, recorded unreachable -> cover), an archer shoots it from further away.
- **Alerts (decision, not in the brief)**: a creeper within a village's radius + 8 alerts the guards (every 100 ticks per creeper), gathering them 9 blocks from it on the side of the heart (out of its
  blast range; a first version sent them to the creeper's own cell and broke `a_guard_fighting_a_zombie_still_keeps_out_of_a_creepers_blast_range`); any monster other than a creeper or enderman that stayed 600
  ticks within the radius + 8 alerts too (ranged ones at a 9-block standoff). Reason: a patrol out holds to its leash and left creepers at the village edge alive all night (creeper seeds 4, 5). One box query
  per village per 100 ticks. Revert by deleting the two calls in `village_data.rs`.
- **Measured** (5 seeds, `voxdefend_report_*`, main -> now): creeper left 2 -> 0 (all cleared by t957), villagers dead 0 -> 0, creepers shot 9 -> 12, boom 3 -> 3; complex cleared 0/5 -> 2/5, villagers dead 7 -> 6,
  guards dead 0 -> 0 (the zombie in the house at t0 is VOX-CORNERED, not this slice); night 0/0 -> 0/0 (all cleared), siege 0/0 -> 0/0, house 5 -> 5 (the same house zombie).
  `idle` (standing guard-ticks with a monster in range) goes UP in complex (1584 -> 20161) and night (131 -> 3402): guards in cover or gathered at an alert stand on purpose, the counter cannot tell it from stuck.
- **Open (complex not clear)**: seeds 1, 3, 5 still end with the skeleton on the hill and/or a spider 32-38 blocks west alive. Guards gather under the hill, but the two archers are out with a patrol and nothing
  brings them (seed 1: 19000 idle guard-ticks, guards in cover under a skeleton nobody can shoot); the spider is taken by a lone guard in `voxtact_a_swordsman_takes_a_spider_at_the_village_edge` but not in the
  scenario (patrol leash, `patrols.rs`, not diagnosed). Next step: a squad's archer answers an alert on a ranged unreachable target, and the swordsmen leave the hill foot after the cover timeout.
- Tests: `vantage_tests.rs` (9, `voxtact_*`). Shots: `U:/mcwt/reports/vox-guard-tactics-shots/` (creeper_start / creeper_end, cover_start / cover_end).
