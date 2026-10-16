## D-pending: per-tick player NBT hash (`pnbt`), opt-in

**What.** After the `estate` lines the probe can record `pnbt i:tick i:networkId l:hash` for every player in `world.entities`
order (`npnbt` / `xpnbt` in `ScenarioPortal` / `ScenarioEnd`'s per-dimension loops): FNV-1a 64 of `writeNbtWithoutId` (the
`players/NAME.dat` form, the `Riding` chain included) - `EnbtProbe.recordPlayer`, sharing `emit` with `enbt`. Canonicalisation
as for `enbt`: every `UUIDMost` / `UUIDLeast` zeroed (the player's own and the attribute modifiers'; both random per run),
`Modifiers` sorted by (Operation, Name, Amount) (HashSet over random UUIDs). Nothing else in a player's data depends on the run
(inventory, abilities, hunger, effects, xp, spawn point are plain state; no timestamps). `ORACLE_ENBTFULL=<from>-<to>` also
records `pnbtfull` bytes. **Opt-in**: `Scenario.pnbt()` (default false) or env `ORACLE_PNBT`; older goldens stay valid (writing the
data renames the inventory's stack tags like the periodic save, so a scenario that does not compare it must not pay for it).
Rust: `compare_pnbt` (+ `pnbt_compound`: `entity_nbt::write_player` + the vehicle's `write_entity_riding`, `nbt_key_diff` shared
with `compare_enbt`) in `tests/common/mod.rs`, called by `compare_estates_op` (`estate` -> `pnbt`, `nestate` -> `npnbt`) and by
`oracle_walk` directly; active only when the golden has the records. `World::touch_player_tags` replays the rename (main slots,
armour, ender chest; not the cursor).

**Suites on** (recaptured, deterministic): zombieattack, walk, effects, potions, tooluse, enchant, pvp, trade, boltmix, armortag (`pnbt()` true).
Older sibling goldens of those tests (bottles, buckets, ...) are not recaptured.

**Fixed (exposed by pnbt, both on the walk).**
1. `PlayerEntity.tick`: `if (isOnFire() && abilities.invulnerable) extinguish()` - `extinguish()` sets the timer to 0; the port set
   `-safeOnFireTime` (that is `Entity.move`'s). And `isOnFire()` also counts the synced flag (set at the end of the base tick).
2. The player's eyes in `baseTick` (`isSubmergedIn(WATER)`, `isInWall`) are `y + getEyeHeight()` (`ServerPlayerEntity`: 1.62) whatever `y`
   is; the port subtracted `eyeHeight` (a sandbox adaptation). Only the walk probe's hand-made body (eyeHeight 1.62) differs: its
   Air stayed 300 one tick longer. Real server players have eyeHeight 0, so nothing else changes.

**Alternatives.** Hash all players unconditionally (rejected: renaming tags changes the next tick's menu sync in every old golden);
only hash the first player (rejected: `pvp` / two-player suites have the victim as the second).

**Not ported / open.** `LivingEntity.updateBreathUnderwater` for a player with Respiration (`random.nextInt(level + 1)`): the port
just decrements. Players in `world.entities` of the other dimensions are only recorded by the portal / end scenarios when they opt in.

**Mutants** (`tests/mutants/pnbt_mutants.py`, 9, `-n 2` GCP): 6 killed, including the D253 survivor `combat.rs` zombie fire `2 * difficulty` (killed by `oracle_boltmix`: a lightning-lit zombie hits the player). Survivors: ender-chest tag rename (unobservable, nothing syncs it), `on_fire_timer >= 0` (equivalent: 0 -> 0), dropping `fire_flag` from the extinguish test (needs a burning invulnerable player made wet in one tick; no scenario).
