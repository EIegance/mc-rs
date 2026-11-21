# vox-guard-defend: guards change targets when hit (overhaul on only; off = vanilla)

Playtest 0.7.18: "guards just die or stand still in a complex scenario". No setting (guards' combat consts are in code, `vox/combat.rs`); `self.vox` is `None` with the overhaul off.

- **D1, retarget on a hit** (`vox_guard_keeps_focus`, the Revenge goal's `canStart` for a guard in `targets.rs`): a guard hit by a monster turns on the attacker. It keeps its target only when: it turned
  less than `SWITCH_COMMIT` (30) ticks ago (no ping-pong); the target is within 4 blocks, level, with at most 1.5 of the guard's blows of health left; the target strikes a villager other than the
  guard, within 4 blocks of the target, with the guard within 8; or the attacker is out of reach by path (one search per hit) and the guard has no bow. Before: any target within 3 blocks was kept
  (item 22), so a guard in melee with one zombie ignored a skeleton or a second zombie hitting it. A turn is also kept `HIT_STICKY` (100) ticks against the spread hand-over.
- **Pull**: a monster that hit a villager counts as "at the villagers" for the guards' choice for `PULL_TICKS` (100): the nearest free guards take it first (the existing cost: -8, -32 when unguarded).
- **Watch yields to an alert** (`vox_guard_pick`): the post-fight watch (60-120 ticks standing at the cell) held a guard from answering a running alert.
- **Not done**: a stall watchdog (drop a target the guard has not got closer to for 100 ticks) was built and measured: fewer stuck guard-ticks (614 -> 357) but more idle ones (2060 -> 4065), deaths not lower: removed.
- **Open, user's call**: creepers are never a guard's target (the vanilla `canAttack` rule, `vox_guard_cands` skips them), so a sapper or a stray creeper that reaches the village kills villagers
  and nobody answers it; `tactics.rs` already has creeper stances for archers that cannot trigger. Letting an archer guard shoot a creeper beyond 6 blocks would be the fix (a rule change: not done).
  Also open: a zombie spawned inside a door-registered house kills the villagers that go in for the night (complex scenario, 1 per seed at t144) before any guard arrives; the door queue and the
  closed door are the delay.
- **Measured** (5 seeds each, villagers / guards dead; idle = guard-ticks standing 40 ticks with a monster within 16 blocks and no target, stuck = same with a target out of reach): night (7 guards, mixed spawns) 0/0 -> 0/0; complex
  (hill and moat skeletons, a zombie in a house, spider, creeper, zombies from two sides) 7/1 -> 7/1, idle 2060 -> 819, stuck 614 -> 374; siege (director, 4-7 guards) 0/0 -> 0/0. The deaths do not move: they are the house zombie
  (t144, every seed) and a lone guard. The harness did not reproduce the playtest's deaths, so the gain of D1 shows in the rule tests, not in these numbers.
- Harness: `vox/defend_tests.rs` (`voxdefend_report_night|complex|siege`, run with `--env DEFEND_REPORT=1`, `DEFEND_SEED=n DEFEND_REPORT=2` for causes and examples).
