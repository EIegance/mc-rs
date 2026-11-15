# VOX A3-2b, patrols finish (decisions)

Package: `docs/decisions/pending/vox-alpha3-audit.md`, "A3-2b". Files: `world/vox/{patrols,guards}.rs`, `vox_ext/ranks.rs` (+ one hook line in `world/mobs.rs`, the new keys in
`vox_ext/config.rs` and `mc-settings/src/ext_vox.rs`, the kill mark in `eval.rs`, two fields in `VoxGuardState` and the NBT).

## The user's decision (Q1, morale)
"-15 after two nights of no kills" (relayed by the coordinator). A guard loses `morale.dawn-loss` (15) after `morale.dry-nights` (2) consecutive dawns without a kill; a kill
(its own, or a kill of a member of its patrol within `merit.group-radius`) resets the count; kills still add morale as before (`morale.kill`, `morale.night-cap`).
`morale.dry-nights` 1 gives the old "-15 at every dawn". Details I chose: after a loss the count starts again (so -15 every 2 kill-less nights); a skipped or
kept-inside night and the Peaceful freeze do not count; the count is saved (`Dry`, `Killed` bytes in the guard compound, missing = 0, no version change). With the defaults a
guard at 50 keeps patrolling through 2 kill-less nights (35) and drops below 30 at the 4th.

## Decisions
- **Leash and hand-out.** The leader scan (every `patrol.leader-scan` ticks, 20; the whole group tick now runs on that step) notices hostiles within `guard.hunt-radius` (16) /
  `guard.hunt-radius-active` (24 while the leader has a hunt spot) but only hands out those within `patrol.leash` (12) of the leader, nearest first, one per free member
  within 40 blocks (`rt.assign`). Creepers and endermen are excluded as in the vanilla villager target rule. A follower that has a target is checked every 4 ticks in a hook
  after the target selector (`vox_patrol_target_hook`, `mobs.rs`): a target beyond the leash is dropped (the selector would pick it again before the goal tick, so the
  drop is after it); an assigned target is set as the attack target. The leader itself is never leashed.
- **Path cap.** `guard.path-max` 48 (`patrol.path-max-optio` 64 with an Optio of the patrol alive) was never applied. It is now the straight-line limit to the spot plus the
  path length when the walk is a single path. With the `vox_walk_to` stub (nav_move_to, follow range 16) a spot farther than ~16 blocks fails; the 40-block case waits for A3-2a
  (the test walks 32 blocks with a raised follow range instead).
- **Timeout.** The walk to a spot has `walk.giveup` (600) ticks; on arrival (3 blocks) the stay is `guard.patrol-interval` (400). A failed pick (8 candidates) waits 40 ticks.
- New key: `morale.dry-nights` (key count 295).
