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
3. Three things leaned on the schedule running beside the attack goal (A/B-proven): the far archer's vantage walk (A8b), the door queue order (A10), a fighting
   patrol leader's hand-out (siege switches). Fixes: the Vantage intent searches again from a cell without a line (`vantage::RESEARCH` = 2 a fight, a
   `Fight::vantage_tries` field), a guard 1 block nearer a door than its claimer takes the claim (`combat.rs` `DOOR_NEARER`), a fighting leader on patrol hands out
   targets from the patrol target hook. A8b 602 -> 604, A10 clear 88 -> 74; still worse within bands: A4 uncov, A11 clear, A6 path, A1 dmg/k (COMBAT-BENCH.md).
4. An off-duty guard (pick `None`) no longer steps back from an unlit creeper (the blast pick ran before the duty check); a lit fuse still sends villagers away.
5. Backing off keeps the look on the creeper, but the body turns to the walk (vanilla 75-degree head clamp): facing while backing needs a strafe walk.
6. Slice 2 (the Contact rule in place of `vox_guard_keeps_focus`) did not fall out of this one: not done.

Shots (crowd fight, start / middle / end, close and top): `U:/mcwt/reports/shots/vox-fight-rb1/`.
