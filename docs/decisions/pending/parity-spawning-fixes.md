## D-pending: spawning parity fixes (FP1-FP4 of parity-read-spawning)

What
- Custom surface biome animals: `mc-worldgen-config` has `POPULATION_ANIMALS` (Pig, Cow, MushroomCow, Wolf, EntityHorse, Sheep,
  Chicken). Validation rejects any other `SPAWNABLE` name in a band biome's `creatures` list with a message pointing at the other
  lists (monsters / ambient / water); the Studio combo of the creatures list offers the seven only. The core stays safe for a config
  that skipped validation: `creature_entries_in` keeps the seven only and `population_spawn` skips an unknown name (was a panic).
- Superflat witch huts: `pick_spawn_entry` asks `is_witch_hut` only when `!generator_flat` (`FlatChunkGenerator.getSpawnEntries` is the
  biome's list). The stale `spawner.rs` header (wolves, horses ... "panic as not ported") now lists what is ported.
- Calendar: `World.calendar_clock: Option<fn() -> (i32, i32)>`; `tick_server` rereads it when `time % 600 == 0` (vanilla
  `getCalendar()` does it lazily on a read; the reads of one tick all see that tick's date, so refreshing per 600th tick is the same).
  The host sets it to the local date (Windows: dynamic time zone rules at the date; elsewhere UTC) unless the clock seed is pinned
  (a replay keeps its date); the Nether and End copy the hook. Oracle runs and tests leave it `None`.
- `/setworldspawn` writes the spawn point in every dimension that exists (vanilla: one shared `WorldInfo`).

Why: the audit `parity-read-spawning.md` (findings 1-4). Alternatives for 1: constructing any class in `population_spawn` as vanilla
does (keeps every name valid, but lists with monsters in `creatures` are not meaningful in the creature category's cap logic);
rejecting at load is clearer for the author and cheap.

Evidence: unit tests `calendar_tests`, `hut_tests`, `custom_animal_tests` (mc-core), `the_creatures_list_of_a_surface_biome_takes_animals_only`
(f1_surface), `setworldspawn_reaches_every_dimension_...` (spawn_extensions). No oracle: the clock is wall time; the flat hut needs a probe
`ScenarioFlathut` (queued in the audit, FP1) to prove the golden.

NOT_PORTED rows: none. Open: probe `worldflathut`, FP5 swamp slimes by moon phase.
