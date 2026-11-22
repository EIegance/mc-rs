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
- **Alerts (decision, not in the brief)**: a creeper within a village's radius + 8 alerts the guards (every 100 ticks per creeper), and any non-ranged monster that stayed 600 ticks within it too. Reason:
  a patrol out holds to its leash and left creepers at the village edge alive for the whole night (creeper seeds 4, 5). Under an alert the guards answer by their own choice (the alert pick). Cheap
  (one box query per village per 100 ticks). Revert by deleting the two calls in `village_data.rs`.
- **Measured** (5 seeds, `voxdefend_report_*`, main -> now): creeper left 2 (seeds 4, 5) -> 0, villagers dead 0 -> 0, creepers shot 9 -> 11; complex cleared 0/5 -> 3/5, villagers dead 7 -> 6, guards dead 0 -> 0
  (the zombie in the house at t0 is the VOX-CORNERED slice, not this one); night 0/0 -> 0/0 (all cleared), siege 0/0 -> 0/0, house 5 -> 5 (unchanged: the same house zombie).
  `idle` (standing guard-ticks with a monster in range) goes UP in complex and night (1584 -> 3426, 131 -> 2100): a guard in cover or at its watch stands on purpose; that counter cannot tell it from a stuck one.
- **Open**: complex seeds 2 and 4 still end with one spider standing 32-37 blocks west that no guard takes within 4500 ticks (patrols out; the lingering alert did not move them: not diagnosed, a single
  guard takes the same spider in `voxtact_a_swordsman_takes_a_spider_at_the_village_edge`). Probably the patrol logic (`patrols.rs`), outside the guard combat code.
- Tests: `vantage_tests.rs` (9, `voxtact_*`). Shots: `U:/mcwt/reports/vox-guard-tactics-shots/` (creeper_start / creeper_end, cover_start / cover_end).
