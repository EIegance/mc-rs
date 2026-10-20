## D-pending: NP7 dimension and portals (B5, 16 sites)

**What.** Eleven oracle cases in two test files (`oracle_portal.rs`: `np7_*` x4, `oracle_np7end.rs` x3, plus the pearl and
spread tests in `oracle_portal.rs`), probes `ScenarioNp7pearl / Np7pdead / Np7psleep / Np7spread / Np7endtail / Np7enddead /
Np7endsleep` (suites `worldnp7*`). `oracle_portal.rs` learned the records `settime`, `nheld`, `pdmg`, `spreadseed`; `common/end.rs` the
records `settime`, `pdmg`.

**Cleared (port + oracle case):**
- `tracker.rs:833` pearl landing after its thrower changed dimension (`thrower.world == world` is false: nothing happens).
  `np7pearl`. A dead thrower whose handler serves a respawned player in another world stays a precise panic.
- `commands/spread.rs:249` spreadplayers over two dimensions: the first player's world is read for all, each player is teleported in
  his own. `np7spread` (both orders).
- `dimension.rs:33,58` a dead player changing dimension (nether portal 80 ticks after death; end portal): `PlayerManager.changeDimension`
  skips the placing for `!isAlive()` (the same branch as a player leaving the End), no platform, no extra gravity step.
  `np7pdead` (with the respawn from the limbo), `np7enddead`.
- `dimension.rs:34` a sleeping player in a nether portal (creative, bed beside the portal): `PlayerEntity.tick` checks the bed
  BEFORE `baseTick`'s portal step, so the check runs in the world he leaves (`World::player_sleep_check`, `sleep_checked`); the handler's
  second `updateEntity` runs in the OLD world and only where its chunks exist within 32 blocks of the new position. `np7psleep`.
- `mc-core dimension.rs:282,366` the rest of a mob's move in the End after an end portal (cactus, fire in the destination): `end_portal_mob_tail`
  mirrors `living_move_by`'s tail. `np7endtail` (pig + cactus, pig + fire). `367` (burning mob wet) is ported by the same helper but has no
  case (needs a daylight-burning zombie in water on the portal: left untested).
- `projectiles.rs:718` an arrow stuck in an end portal block (fast shot down onto it): `changeDimension(1)` in the middle of its tick, the
  rest of the tick runs in the End (`arrow_tick_rest`). `np7endtail`. Block 90 stays a panic (no collision shape: unreachable).

**Class D (unreachable, evidence):**
- `beds.rs:243` `trySleep` is reached only from `BedBlock.use` when `hasSpawnPoint()` and the biome is not Hell: overworld only.
- `dimension.rs:59` a sleeping player never touches an end portal: `np7endsleep` (portal block over the bed head, 60 ticks) shows no
  dimension change in the original.
- `dimension.rs:88,351` the pair (from, to) comes from `portal_travel` / `end_portal_travel` / `leave_the_end` only.
- `dimension.rs:290,352` every queue site checks `removed` first (`queue_*`, `living_move_by`); a nether portal step returns before the
  death update. The case `np7endtail` pig with health 0 touching the layer in its 20th tick (removed first) passes.
- `handler.rs:132` hoist and base tick read the same state (`portal_due` / `portal_step`); `player_tick_first` changes none of it.

**Left:** `entities.rs:983` (a piston pushing TNT / falling block / arrow into a nether portal: `pistons.rs` is NP8's file).

**Non-determinism.** `worldnp7pdead` (and `worldnp7pearl` on the Oracle VM) never capture twice alike: the identity hashes of the ticking
chunks shift by one element a few ticks after a player dies or respawns (the known race, S15), at a different tick each run. The tests
replay the recorded hash order, so any one capture is a consistent record; the coordinator should land the first-run golden.

**Evidence.** All np7 tests identical; mutation run skipped (user, one campaign over all NP batches at the end).
