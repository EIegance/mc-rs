# vox-tactics: guard fight stances (compiled and tested on vox-h3t, 2026-11-17)

Design: `docs/extensions/villagers/TACTICS.md`. Code: `crates/mc-core/src/world/vox/tactics.rs`.

1. No settings or config keys (user correction 2026-11-16): part of the overhaul's guards; numbers are constants in `tactics.rs`.
2. Tactics never choose the weapon: H3's bow rules do. Tactics read "can shoot now" through `World::vox_tactics_bow` = `archers::can_shoot_now` (kit in the post store and the enemy 3.5-20 blocks away: H3's bow rule with the bow taken as in hand).
3. One stance per engagement; "occasional" comes from a hash mood per (guard, enemy, day), 40 % stand / 70 % at an alarm, plus cooldowns.
4. Guards never stand-and-wait against a player (exploitable); patrol members out at night only get the fall-back.
5. State is runtime only (`VoxRuntime.tactics`): no NBT, no packet, COMPAT unchanged.
6. World tests (fletcher_tests.rs `mod h3`): hold the wall, watch, prune, no record for non-guards, vanished enemy. Not covered: man-the-wall at an alarm, stand-the-ground and the fall-back in the world (rules unit-tested only), a stance whose cell is unreachable.
