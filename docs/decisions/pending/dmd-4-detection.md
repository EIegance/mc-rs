## D-pending: DMD-4 - detection range and through-wall tracking

**What.** Design 4.1 / 4.2, only with the extension on. `world/dmd.rs`: `dmd_update_detect` (per tick, before the entity loop in
`tick_entities`: `DmdWorld.max_detect_bonus` = the largest detection bonus among the online non-exempt players), `dmd_detects`,
`dmd_player_in_reach`, `dmd_nearest_player` (old AI), `dmd_hears`, `dmd_sight_tick`, `detect_range`, `ping_offset`.
`DmdMobState` gains `detection`, `tracking`, `unseen`, `ping_timer`, `ping_pos`, `ping_due` (+ `sight_step`, `pinging`, `reset_tracking`),
all set/reset from `dmd_apply` / `dmd_reconcile` (the counters reset when the target id changes).
- New AI acquisition (`targets.rs`, ActiveTarget player branch): when `max_detect_bonus > 0` and the mob is scaled, the entity query box
  is `range + max_detect_bonus`, and each candidate is kept only if his box meets the mob's box grown by `range + bonus(his level)`.
  Otherwise vanilla's code path, untouched.
- New AI keeping the target (`track_should_continue`): for a target of a tracking level `time_without_visibility > 60` becomes
  `> tracking.memory-ticks`, and an unseen target farther than `tracking.max-distance` is dropped at once (from the first unseen tick).
  The existing follow-range modifier (DMD-2) already widens the `dist > range` test.
- Pings: once per AI tick (after the target selector) `dmd_sight_tick` counts consecutive unseen ticks (own counter, so it also runs
  while the melee goal is stopped and for targets that were not picked by a visibility-checking goal). After vanilla's 60 ticks the first
  ping comes at unseen tick 61, then every `tracking.refresh-ticks`: target feet position + `(r*2-1)*inaccuracy` in x and z.
  Melee goal: `canStart` paths to the last ping instead of the exact position once past 60 unseen ticks; a fresh ping re-paths at once
  (bypassing the 4-10 tick countdown, so no vanilla draw). Ranged goal: its per-tick `moveTo` aims at the last ping past 60 unseen ticks.
- `tracking.hear-range`: `track_can_target` skips the sight test for a player of a tracking level within that distance (3D), and
  `track_should_continue` does not count unseen ticks for him.
- Old AI: `old_find_target` of spider, cave spider, silverfish, pigman, blaze uses `dmd_nearest_player` (per-player range sum, the
  sneaking 0.8 applied to the sum) when a bonus is online; `old_path_to_entity` range is `16 + st.detection`. The enderman stare is unchanged;
  no tracking for the old AI (spiders/silverfish already pursue without sight; design 4.2).

**Randomness.** Off: no change, no extra draw (the new code is behind `World.dmd`/`DmdMobState` checks; `dmd_offgate_*` byte-identical).
On: the only extra draws are two `nextDouble` of `world.dmd.random` per ping; the mob's own Random and `World.random` get none
(test: the zombie's Random is identical for two inaccuracies). The visibility cache is filled one step earlier for tracked targets (no draw).

**Choices / not done.** Look control still aims at the exact target position while unseen (head rotation only; vanilla). The player search
for creepers/witches uses the same ActiveTarget branch, so they get detection too (design table). DMD-2's old-AI test moved its spider to
30 blocks (a level-50 player is now noticed at 16 + 9.6).

**Evidence.** `dmd_detect.rs` (10 synthetic-world tests), unit tests in `dmd_ext/state.rs` and `world/dmd.rs`, `dmd_attach`, `dmd_config`,
`dmd_commands`, `dmd_offgate_{creeper,skeleton,zombieattack,mobs}` pass.
