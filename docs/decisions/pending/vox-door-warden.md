# VOX-DOOR-WARDEN + VOX-RALLY (slice 6 and 7 of vox-gap-audit-1121, code-only, NOT COMPILED)

Files: `world/vox/warden.rs`, `world/vox/rally.rs`, `world/vox/warden_tests.rs` (new). No setting, no packet, no new id (no COMPAT bump): overhaul guards only.

## Hooks in shared files (all marked `VOX-DOOR-WARDEN hook` / `VOX-RALLY hook`)
1. `vox_ext/mod.rs`: `VoxRuntime.warden`, `VoxRuntime.rally` (runtime, never saved). `world/vox/mod.rs`: `pub mod warden; pub mod rally;`, test mod.
2. `village_data.rs` `vox_tick`: `vox_warden_tick()` and `vox_rally_tick()` after `vox_menace_tick()` (menace.rs itself is untouched).
3. `guards.rs` `vox_guard_pick`: one `if let` after the menace creeper cell (warden cell, else rally cell, `PHASE_POST`).
4. `guards.rs` `vox_guard_kill_by`: first line `self.vox_rally_kill(killer)`. `vox_guard_range` got the entity as first parameter (`mobs.rs` call updated) so the victory pose can set `FIGHTING_NOW`.
5. `tactics.rs` `vox_tactics_move`: one `if` after `vox_menace_backoff` (the warden leash). combat.rs is untouched.
6. `schedule.rs` `vox_goal_tick`: after the post's look at its cell, a warden looks out of the house.

## Decisions (closest to the spec)
- Warden only while the village alarm rings (`rt.alarm`), not for a plain guard alert. Child = `age < 0` inside the door plane (5.5 blocks of the point 2.5 inside). Wardens <= half of the on-duty guards (a lone guard never becomes one), nearest guard within 48, houses nearest a monster first.
- Cell = the door cell if standable (solid below, door/air above), else the cell inside; a give-up of the walk (`unreach::OTHER`) switches to the inside cell.
- Leash: no chase past 6 blocks from the door (target) / 7 (guard); skeleton, witch and player targets are not leashed. The target is NOT dropped (a far monster stays its target while the warden holds).
- Review (pre-compile): a warden takes no `tactics.rs` stance (the tactics hook returns the leash's answer for a warden, so a wall/fall-back stance never walks it off its door; menace's creeper step-out still runs first). No rally when the leader's target is a creeper (archers always stand against creepers; the side cells are inside the blast). A house whose door has no free guard within 48 no longer stops the look at the other houses.
- Rally: only `StandGround`, a villager (no guard) within 14 of the monster, 2 free guards of the same village within 24, one rally per stand, join ends with the stand. Joiners stand beside the leader perpendicular to the enemy.
- Victory: a guard's kill, 20 ticks later, no monster within 16, the guard has no target, per-village cooldown 2400 ticks, 50 % hash roll (no Random draw); killer + up to 3 free guards within 16 hold `FIGHTING_NOW` (the attacking arms the clients draw) for 20 ticks. The pose moves nobody.

## Open
- The pose is the existing attacking-arms bit, not a distinct raised-weapon pose (a new activity byte would need the client pose table, `client/src/vox_show.rs`). Warden has no "weapon up" for the same reason.
- The alarm is rung only by the Consul or a player (`events.rs`): wardens are rare by design. An alert (monster in the village, no bell) gives none.
- Not tested in a world: the leash (`vox_warden_leash`) and the rally walk; the pure rules are.
