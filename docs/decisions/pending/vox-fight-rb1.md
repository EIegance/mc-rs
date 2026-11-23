# vox-fight-rb1: combat rebuild slice 1, the fight record owns a fighting guard (overhaul on only; off = vanilla)

Branch on `vox-guard-fight-3` (9af4a857d). Spec: `vox-combat-review.md` 4.3 and 5, slice 1. No new per-guard map or timer: three maps went into one record.

- **One `Fight` record per guard** (`tactics.rs`, the `Tactic` generalised; `VoxRuntime.tactics.fights`): the stance, the step out of a blast (`back`, was
  `menace.back`), the archer's walk to a line of sight (`go`, was `vantage.go`) and the `intent` that moved it last (Evade > Vantage > Stance > Chase; Watch).
- **Executors**: with a target `vox_tactics_move` (pursuit hook of both attack goals, which look at the target every tick); with none `vox_fight_idle_tick`
  (top of the schedule tick: out of a creeper's range facing it, then the watch). The blast and watch picks of `vox_guard_pick` are gone.
- **The schedule yields** (`schedule.rs` `vox_fighting`): it neither starts nor runs on for a guard with a target. A guard's melee goal runs while it has a
  target; the leash is `combat.rs` `vox_fight_leash_hook` (after the target selector): a target beyond radius + 16 + 8 (`LEASH_SLACK`, so an edge monster is
  not dropped and re-taken) is let go; a patrol out at night keeps the patrol leash (`patrols.rs`). Before, a target past the leash was kept while the schedule
  walked the guard to its rounds (R1).
- Bench: new column `sch` (band 0). Numbers and the moved bands: `COMBAT-BENCH.md` "After vox-fight-rb1".

Decisions (closest to the spec, open to change):
1. The swordsman's cover (`vox_cover_cell`) stays a pick of a guard with no target: its maps are slice 4, and it never runs for a fighting guard.
2. A guard with no target that stepped out of an idle creeper's range holds there facing it while the creeper is within 6.5 + 3 (`EVADE_HOLD`; not for a
   creeper that hunts: it walks in, the guard keeps backing off). A5's walk per kill 93 -> 16.
3. Accepted regressions of the yield (an A/B with the schedule beside the attack goal again gives the old numbers exactly): A8b clear 602 -> 761, A10 idle
   71 -> 186, siege switches 0.076 -> 0.125. The schedule's alert walk did part of the approach; the approach is the board's (slices 3-4). Bands moved with reasons.
4. An off-duty guard (pick `None`) no longer steps back from an unlit creeper (the blast pick ran before the duty check); a lit fuse still sends villagers away.
5. Backing off keeps the look on the creeper, but the body turns to the walk (vanilla 75-degree head clamp): facing while backing needs a strafe walk.
6. Slice 2 (the Contact rule in place of `vox_guard_keeps_focus`) did not fall out of this one: not done.

Shots (crowd fight, start / middle / end, close and top): `U:/mcwt/reports/shots/vox-fight-rb1/`.
