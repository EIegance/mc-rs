# vox-tactics: guard fight stances (uncompiled, 2026-11-16)

Design: `docs/extensions/villagers/TACTICS.md`. Code: `crates/mc-core/src/world/vox/tactics.rs`.

1. No settings or config keys (user correction 2026-11-16): part of the overhaul's guards; numbers are constants in `tactics.rs`.
2. Tactics never choose the weapon: H3's bow rules do. Tactics read "can shoot now" through `World::vox_tactics_bow` (today `flag::ARCHER`).
3. One stance per engagement; "occasional" comes from a hash mood per (guard, enemy, day), 40 % stand / 70 % at an alarm, plus cooldowns.
4. Guards never stand-and-wait against a player (exploitable); patrol members out at night only get the fall-back.
5. State is runtime only (`VoxRuntime.tactics`): no NBT, no packet, COMPAT unchanged.
6. Not compiled, no test run. World-level tests are outlines.
