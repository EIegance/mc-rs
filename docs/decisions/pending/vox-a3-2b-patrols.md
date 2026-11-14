# VOX A3-2b, patrols finish (decisions)

Package: `docs/decisions/pending/vox-alpha3-audit.md`, "A3-2b". Files: `world/vox/{patrols,guards}.rs`, `vox_ext/ranks.rs` (+ one hook line in `world/mobs.rs`, one key in `vox_ext/config.rs` and `mc-settings/src/ext_vox.rs`).

## Pending user confirmation
- **Q1 morale (F4): the audit's recommended rule (a) is implemented, behind a key.** `morale.dawn-rule` (Patrols and ranks page, default 0): 0 = a night patrolled to dawn or slept
  costs no morale, -`morale.dawn-loss` (15) only for a guard that did neither; kills still add (`morale.kill`, `morale.night-cap`, unchanged). 1 = the plan's -15 at every
  dawn (what alpha 2 did). Switching to rule (b) needs no code. Rule (c) (+5 for a covered sector) is not built. Note that with rule 0 almost no guard loses morale (any guard
  that sleeps in its bed has `SLEPT`); the drain only reaches guards that stayed awake without patrolling.

## Decisions
- **Leash and hand-out.** The leader scan (every `patrol.leader-scan` ticks, 20; the whole group tick now runs on that step) notices hostiles within `guard.hunt-radius` (16) /
  `guard.hunt-radius-active` (24 while the leader has a hunt spot) but only hands out those within `patrol.leash` (12) of the leader, nearest first, one per free member
  within 40 blocks (`rt.assign`). Creepers and endermen are excluded as in the vanilla villager target rule. A follower that has a target is checked every 4 ticks in a hook
  after the target selector (`vox_patrol_target_hook`, `mobs.rs`): a target beyond the leash is dropped (the selector would pick it again before the goal tick, so the
  drop is after it, every tick it matters); an assigned target is set as the attack target. The leader itself is never leashed.
- **Path cap.** `guard.path-max` 48 (`patrol.path-max-optio` 64 with an Optio of the patrol alive) was never applied. It is now the straight-line limit to the spot plus the
  path length when the walk is a single path. With the `vox_walk_to` stub (nav_move_to, follow range 16) a spot farther than ~16 blocks fails; the 40-block case waits for A3-2a.
- **Timeout.** The walk to a spot has `walk.giveup` (600) ticks; on arrival (3 blocks) the stay is `guard.patrol-interval` (400). A failed pick (8 candidates) waits 40 ticks.
- New key: `morale.dawn-rule` (key count 295).
