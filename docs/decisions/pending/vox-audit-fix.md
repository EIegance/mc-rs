# vox-audit-fix: the 4 findings of vox-audit-1120 (overhaul on only; off = vanilla)

All four claims were right in the code. No setting (the guards' combat consts are in code, as in vox-guard-combat); `self.vox` is `None` with the overhaul off, so the vanilla path runs.

- **H1** `vox_goal_target_ok` (`vox/combat.rs`) replaces the vanilla `isValidGoalTarget` for a guard of the overhaul in `track_can_target` (so the pick, the Revenge goal
  and the golem-style goal) and in the melee goal's `shouldContinue` (`mobs.rs`, the same home test, else the guard stops chasing at 19 blocks): the target must lie within
  the village record's radius + `HOME_MARGIN` (16) horizontally of its centre (the record of `vox_guard_rec`); a guard without a record, and everyone else, keeps the vanilla check.
  Decision: horizontal only (the audit said so; the vanilla check counted the height too, which is why a monster on a roof or in a pit was out of range).
- **M1** `CombatRt.unreach`: (guard, monster) -> expiry, `UNREACH_TICKS` = 40 after a search that found no path; `vox_guard_cands` skips them like `shun`; pruned at 256 entries.
  `CombatRt.searches` counts the searches (test read-out only).
- **L1** `vox_guard_spread_keep`, `shared` branch: a candidate counts only when the pick's own checks accept it (sight, home, path: `track_can_target` with a fresh path state,
  at most `MAX_PATH_CHECKS` searches per check, verdicts cached as in M1). This needed `nav` and the guard's context passed down `target_goal_should_continue` -> `vox_guard_target_keep`
  (`l` is `&mut` there now: the path search draws from the mob's Random, as the pick does).
- **L2** `scaf_resume_descent` (`vox/scaffold.rs`, from `vox_scaffold_override`): a mason on the ground-level of a listed scaffold block with no job makes a `Down` job
  (col = the lowest cell of the contiguous listed column, `placed = height`) and the existing descent runs. Not on a listed block: no job.
- Siege harness: `siege_from(.., dist)` (the zombies start `dist` blocks out; `siege` = 27.5 as before). New tests are named `voxaudit_*`.
- The wait after the last block of a descent: the job stays until `JOB_DEAD_TICKS` (pre-existing, harmless: the override finds no village list for it, the mason walks on).
