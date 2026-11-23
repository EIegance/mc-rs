# vox-fight-rb1: combat rebuild slice 1, the fight record owns a fighting guard (overhaul on only; off = vanilla)

Branch on `vox-guard-fight-3` (9af4a857d). Spec: `vox-combat-review.md` sections 4.3 and 5, slice 1. No new per-guard map or timer: three maps went into one record.

- **One `Fight` record per guard** (`tactics.rs`, the `Tactic` of vox-tactics generalised; `VoxRuntime.tactics.fights`). It holds the stance, the step out of a
  blast (`back`, was `menace.back`), the archer's walk to a line of sight (`go`, was `vantage.go`) and the `intent` that moved the guard last (Evade > Vantage > Stance
  > Chase; Watch with no target). Maps deleted: `tactics.of`, `menace.back`, `vantage.go`.
- **One executor per state**: with a target, `vox_tactics_move` (the pursuit hook of both attack goals: the goal looks at the target every tick, also while the
  guard steps back); with no target, `vox_fight_idle_tick` at the top of the schedule goal's tick (the step out of a blast: lit fuse, or 6.5 from an unlit creeper,
  facing it; the watch after a fight). The blast and watch picks of `vox_guard_pick` are gone.
- **The schedule yields** (`schedule.rs` `vox_fighting`): for a guard with a target it neither starts nor runs on. **A target beyond the leash** (village radius + 16,
  where the attack goal stops) **is let go at once** (`combat.rs` `vox_guard_target_keep`): before, the guard kept it and the schedule walked it to its rounds with the
  target set (R1).
- Bench: new column `sch` (guard-ticks with a target while the schedule goal ran), band 0 in every scene.

Decisions (closest to the spec, open to change):
1. The swordsman's cover (`vox_cover_cell`) stays a pick of a guard with no target: it is a slice-4 map (`unreach` / cover) and never runs for a fighting guard.
2. An off-duty guard (its pick is `None`: the plain villager day) no longer steps back from an unlit creeper (the blast pick ran before the duty check); a lit fuse
   still sends every villager away (`FleeZombie`, `vox_menace_flee_creepers`).
3. The step back keeps the look on the creeper, but the body turns to the walk: the vanilla body clamp (75 degrees) means a guard walking straight away cannot face
   it. Facing while backing needs a strafe walk (later slice).
4. Slice 2 (the Contact rule replacing `vox_guard_keeps_focus`) did not fall out of this one: not done.
