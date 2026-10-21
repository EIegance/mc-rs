## D-pending: P7-7 reopened - the client body healed itself (phantom hurt shake)

**What.** The Rust client's own body ran `HungerManager.tick` and the peaceful `mobTick` regeneration locally, and the next
packet 8 (the server's health) then looked like a loss: `damageTo` started the hurt shake (`hurtTime = 10`, the camera tilt,
the red flash) with no damage. It showed "randomly some time after taking damage" because the body's natural regeneration
(food >= 18, every 80 ticks; difficulty 0: every 20 ticks) ran at the client's own phase, ahead of the server's.

**Cause.** `World::player_tick_rest` called `hunger_tick` unconditionally. Vanilla `PlayerEntity.tick` has
`if (!this.world.isMultiplayer) this.hungerManager.tick(this)`. The peaceful regeneration in `PlayerEntity.mobTick` calls
`heal(1.0F)`, which `LocalClientPlayerEntity` overrides to do nothing; the port healed directly. (Starvation damage on the
client body was the same bug the other way round.) `tick_remote_body` reset food / saturation / exhaustion after every tick
but not the health, which hid the hunger part of the bug from the existing tests.

**Fix.**
- `mc-core/src/world/players.rs`: `hunger_tick` only when `!is_multiplayer`; the difficulty-0 heal only when `!is_multiplayer`.
- Client: `DataWatcher` index 6 of the own entity (packet 40, `EntityTrackerEntry` sends metadata to the player too) now sets
  the body's health silently (`Event::SelfHealthData`), as `getHealth()` reads the synced data in vanilla; packet 8's
  `damageTo` compares with it. So a damage whose data arrives before packet 8 shows no shake (vanilla), a regeneration never does.
- `MC_TRACE_HEALTH=1` traces every health write (packet 8, data, status 2/3) and every shake start.

**Alternatives.** Resetting the body's health after each client tick (like food) would hide the divergence without matching
vanilla; rejected.

**Evidence.** `a_client_body_does_not_heal_or_starve_by_itself` (failed before: difficulty 0, food 20, health 10 -> 20 in 400
ticks), `the_health_packets_shake_only_for_a_loss_packet_8_sees`, and `the_own_health_events_shake_for_damage_only` (a real
integrated server: every poison loss reaches packet 8 before the data, the regeneration afterwards starts no shake).
Not run: a side-by-side session with the original client (the cause was found by reading and reproduced in a unit test).
