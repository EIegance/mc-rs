# D183 brief: player-versus-player combat (research only, not started)

- Panic: `combat.rs` `player_attack`'s `Entity::Player(_)` arm (the acting player is out of the map; the target is the other `Entity::Player`).
- Damage goes through `World::player_take_damage` (`mining.rs`): add `PlayerDamage::Player { id, x, z }` - name "player" (`death.attack.player`), not scaled with difficulty, `attacker()` the player, the `player_hit_timer = 100` / `attacking_player` branch, `PlayerEntity.canAttack` (the pvp flag; scoreboard teams), `attacker_name` in `hazards.rs` ~102, the xp-on-kill assert ~266 and ~439, the killer's score and kill stat.
- Also: an arrow hitting a player (`projectiles.rs` `arrow_damage_entity` ~603, the shooter's GameEvent 6), disconnecting while riding (`mc-server/src/lib.rs` ~466).
- Vanilla: `PlayerEntity.attack` (842), `PlayerEntity.takeDamage` (678), `ServerPlayerEntity.takeDamage` (306: invulnerable, spawn protection, `canAttack` for a player or an arrow's player shooter), `ServerPlayerEntity.canAttack` (false without pvp), `ServerPlayerEntity.die` (`getLastAttacker().takeKillScore`), `LivingEntity.takeDamage` (583).
- Probe: from `ScenarioMpbasics.java` / `oracle_mpbasics.rs`; the second player "probe2" logs in at 40 (`conn2`, `PlayerProbe.queue2`); `estate` skips players, so record player 2's state per tick from `before()`.
- Split: fists / sword with the pvp flag; death message and score; arrows.
