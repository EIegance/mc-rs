## D-pending: NP10 - a pearl whose thrower respawned elsewhere, and thorns on a removed player shooter

**What.** The three open sites NP9 left (`tracker.rs` GhostTeleport x2, `projectiles.rs` thorns on a player ghost) are ported.

**Pearl (`np10pearl`, ScenarioNp10pearl, `oracle_np10pearl`).** Two players arrive in the Nether through lone portal blocks; the first looks
straight up, throws a pearl, takes `OUT_OF_WORLD` damage the next tick and its client asks to respawn in the same tick (the pearl must still be
flying: the portal blocks and 20 blocks of air over them are cleared, a pearl that touches a portal block changes dimension; the second player is
moved 2.5 blocks aside, else the pearl hits him). The pearl lands 16 ticks later with the Nether kept loaded by the second player.
Vanilla (`EnderPearlEntity.onCollision`): `thrower.world == world` is about the OLD body (removed from the Nether, `world` field unchanged),
`networkHandler.disconnected` is false, so `ServerPlayerEntity.teleport` -> `networkHandler.teleport(x, y, z, body.yaw, body.pitch)` moves the
handler's player - the respawned one, in the OVERWORLD - to the Nether coordinates (`updatePositionAndAngles`, a PlayerMove packet; the client's
next move packet makes the handler answer with a second identical teleport), and the dead body takes the fall damage (nothing). The old
code asserted the network ids equal and did nothing; a respawned player keeps its network id, so the assert passed silently and the teleport was
missing. Fix: `World::ghost_went_through_portal` (a ghost that is not `removed` is a player that went through a portal: its world is another one;
nothing happens); otherwise the handler's player is moved in whichever dimension it is (`with_dimension`).
Second bug found by the probe: `refresh_ghost_player` replaced the dead body's ghost (same network id as the respawned player) with a clone of the
new player; now only ghosts that are not `removed` are refreshed.

**Thorns (`np10thorns`, `np10thorns2`).** The second player shoots an arrow at the first (thorns VII) and (1) loses his connection between
ticks, (2) dies (`setHealth(0)`) and respawns in the same tick. The arrow hits two ticks later; `shooter.takeDamage(thorns)` runs on the removed
object (ServerPlayerEntity.takeDamage: dead -> nothing) and the "damage.thorns" sound plays. Port: the player ghost takes the damage as a clone
(like the PathMob ghost). Variant (1) was already identical (the quit player is still in the map for the tick).

**Harness.** `common/dims.rs` applies `attrhash` records over time (a respawned player keeps its network id and has new attribute instances; the
stage runner already did this, D208): the first hash pair per id from the start, each later pair in the tick of its `entadd`.

**Alternatives.** Keeping the assertion on network ids (wrong: ids repeat on respawn); an id-based ghost flag (the `removed` flag already
distinguishes the two ghosts, set before `bury` in `remove_entity_now`, cleared by `ghost_changed_dimension`).
