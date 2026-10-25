## D-pending: monster-spawn-max-light is a block-light limit; configurable mob caps and a split monster cap

What: (1) `monster-spawn-max-light` (0..15, default 7) no longer lowers `nextInt(8)`; vanilla's rule (sky light vs `nextInt(32)`,
combined sky-darkened brightness vs `nextInt(8)`) runs unchanged with its two draws, and the key adds one condition: the BLOCK light
(`World::get_raw_block_light`: `getRawBrightness` without the sky, same neighbour-slab lookup) is at most the limit. Applies to
`monster_light_ok` (zombie, skeleton, creeper, spider, cave spider, witch, enderman, wither) and the swamp slime check. The Rust field is
`monster_spawn_block_light_limit` (renamed); the property key is unchanged (shipped since 0.6.4). (2) New keys `mob-cap-monsters` (70),
`mob-cap-animals` (10), `mob-cap-ambient` (15), `mob-cap-water` (5), `mob-cap-split-monsters` (false), `mob-cap-monsters-surface` (70),
`mob-cap-monsters-underground` (70); `World::mob_caps: MobCaps`, `MobCaps::exceeded(cap, chunks, count)` = vanilla's
`count > cap * chunks / 256`, plus cap 0 = category off.

Why: user playtest 2026-10-25: with the old min(rand, 0) the night surface (sky 15 less darkness 11 = 4) never spawned. 1.18+ separates
block light (a limit of 0) from the sky.

Alternatives: replace the combined check by block light only (rejected: day-time spawns in the open would appear, a vanilla change
beyond the extension); keep min() and exempt the sky (rejected: needs the sky/block split anyway). Default limit 7 is skipped without a
lookup, since vanilla's own rule implies block light <= 7. Split pools: monsters counted by `has_sky_access` (height map) at the feet
block; a candidate spot by the same test at its position, so a full pool refuses only its own spots, no extra Random draw. Cap 0 off
(vanilla's `>` would let a first group through). Surface/underground default to a fixed 70, not to `mob-cap-monsters`.

Evidence: mc-core tests/monster_spawn_light.rs (night surface = vanilla per seed incl. draws; torch beside stops; block light 3 vs
limits 3 / 2), tests/mob_caps.rs (math, cap 0 / 2, pools spawn only in their own spots over 300 night ticks), mc-server settings.rs and
tests/spawn_extensions.rs (keys, three dimensions); existing oracle_nightspawn et al. run unchanged through the new code with defaults.
No golden for the extension on (the original jar has none); the off path is covered by the existing goldens.
