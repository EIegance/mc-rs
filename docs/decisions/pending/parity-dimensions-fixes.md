## D-pending: parity fixes from the dimensions reading audit (crash paths, start-up weather, Hell-biome beds)

What (from `parity-read-dimensions.md`, every extension off):
- Row 3 (dragon target): `DragonState.target_last` remembers the target object's `x`, `z`, `minY` each time the dragon reads it. When the
  bounded ghost table (`GHOST_LIMIT` 2048) has evicted the object, the dragon flies on to the last position read (Java holds the object
  itself, whose fields outlive its leaving the world). A target never read and gone keeps the previous target position. No panic left.
  Unit test `target_gone_tests`.
- Row 2 (piston pushes an End crystal into an end portal block): queued like every other entity a piston moves (`queue_end_portal_change`,
  the crystal flagged removed, the copy made from its NBT at the destination). The old `panic!` is gone. Unit test in `pistons.rs`.
  No oracle probe (the crystal's transfer is the generic path of `transfer_to_end`).
- Row 4 (start-up weather): `new_nether_of` / `new_end_of` call `init_weather_from(overworld)`: the Nether and the End get `rain = 1`
  (`thunder = 1`) when the overworld rains at the moment they are made (start-up), as `World.initWeather` reads the shared
  `DerivedWorldData`. They keep it for the whole run (no sky: `tickWeather` returns). Observable: `sendWorldInfo` sends GameEvent 1 on every
  entry. Probe: `worldweatherboot` (`WeatherBoot` main writes a level.dat with `raining`, then `ServerProbe`; it sets `oracle.noalign` because
  writing the file takes two identity hashes off the main thread's stream, which the Rust side does not replay), test `oracle_weatherboot`.
  `common/mod.rs` `start_records_in` reads the golden's `wboot` record. The audit's cauldron / snow claims do not hold: Nether and End biomes
  disable rain, so `randomPrecipitationTick` and `canSnowFall` never fire there.
- Row 5 (bed biome): `BedBlock.use` explodes when `!hasSpawnPoint || biome(head x, z) == HELL`; the Rust port tested the dimension only.
  A superflat overworld `2;7,60x20;8` (glass, biome Hell) now explodes beds. Probe `worldhellbed` (`ScenarioHellbed`), test `oracle_hellbed`.
- Row 9 (End exit health): `copyFrom(.., true)` -> `setHealth` clamps to the new player's maximum (20): `respawn.rs` clamps.
  Fixed from the Java source only (needs `/effect` Health Boost to show; no probe).

- User decision on row 4: the base layer is vanilla (rain kept in the Nether / End after a rainy start, GameEvent 1 on entry), and the
  extension `dry-nether-end` (registry row, `World::dry_nether_end`, `HostConfig` / `server.properties` key `dry-nether-end`, default on,
  `Shown::Launcher`, `.integrated(..)` for the single-player switch) keeps them dry. Off = vanilla. Test in `dimension.rs` for both states.
  The audit's "cauldrons fill in the End" does not hold: Nether / End biomes disable rain.
- Unverified / found on the way: an item dropped by the bed's foot is not announced by the Rust tracker when it is added far from the origin
  and removed by the same blast (`worldhellbed` first version; the probe now sets doTileDrops false). Worth its own probe.

Left (not changed): row 1 (wolf target, another porter), rows 6, 7, 8 (need probes of their own: row 6 a fireball deflected by a player who
then leaves through a portal; row 7 an item entering a portal in the same tick later entities act; row 8 two arrows hitting a crystal in
the same tick).

Alternatives: the dragon's target kept alive in the ghost table (a pinned set) was rejected: the fallback position needs no extra state
in the world.
