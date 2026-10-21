## D-pending: the own player's hurt shake and flash come from status 2 (P7-7 regression)

**What.** After the P7-7 fix (the own entity's synced health, packet 40, sets the body's health silently) the Rust client no
longer shook the camera or flashed the hearts for fall damage and most other damage. Fix: `EntityEvent` status 2 of the own entity
(`Event::SelfStatus(2)`) now does what `LivingEntity.doEvent(2)` does: `walkAnimationSpeed = 1.5`, `invulnerableTimer = 20`,
`damagedTimer = damagedTime = 10`, `damagedSwingDir = 0` (`game/remote.rs: player_hurt_status`); the hurt sound was already played.
`takeDamage(GENERIC, 0)` of that handler is `LocalClientPlayerEntity.takeDamage` (false), so nothing more. The three health events go
through one function, `own_health_event`, which the game and the tests share.

**Why.** Vanilla's server sends, for a damage, status 2 (packet 38, `setEntityState` at the hit), then in the same tick the tracker's
metadata with the new health (packet 40, index 6), and packet 8 only when the player's move packet is handled (`tickPlayer`).
Golden `worldarmed`, tick 67: sizes 5 (38), 10 (40), 10 (8). So in vanilla `damageTo` of packet 8 finds `getHealth()` (the
synced data) already equal: it is status 2 that shakes. The P7-7 fix had that half right (data before packet 8 shows no shake) but
the port ignored the status for the own entity (only the sound), so nothing shook. The server's order is already vanilla's
(identical packet streams in the oracle tests); no server change.

**Not changed.** The phantom shake of regeneration stays fixed: status 2 is only sent for a damage, a gain in packet 8 sets only
`invulnerableTimer = 10` (vanilla, which makes the hearts blink for a moment: `10 / 3 % 2 == 1`; the tests allow that flash).
Status 3 of the own entity (`setHealth(0)`, `die`) still plays only the sound; packet 8 carries the death.

**Evidence.** `every_damage_of_the_own_player_shakes_the_view` (a real integrated server and the game's own event function: fire, fire
block, magic, starve, drown, cactus between ticks; a zombie's hits; a real fall by movement packets; drowning in water; starving by the
hunger effect; regeneration after a 10 point loss shakes nothing; order `status2, data, packet8` asserted), `status_2_starts_the_hurt_shake_and_the_flash`.
The first fails with 0 shakes when the status 2 arm is emptied. Not done: a side-by-side session with the original client.
