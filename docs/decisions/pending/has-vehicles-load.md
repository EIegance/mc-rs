## D-pending: has_vehicles is set where a vehicle enters a chunk list (HAS-VEHICLES-LOAD)

**What.** `World::has_vehicles` (the fast path that skips boats / minecarts in the entity part of `getCollisions`) was set only in
`add_entity_constructed`. A boat or minecart that came in from a saved chunk (`add_loaded_entity_in`: chunk loads, band loads) did not set it,
so a pig / item / player was not blocked by a loaded boat until another vehicle was added in the session. Vanilla always tests the boxes.

**Fix.** The flag is now set in `section_add` (every way an entity enters a chunk section list: `addEntity`, `loadEntities`, band loads,
re-entry in `tick_entity_unforced`) for the BOAT and MINECART classes. The old set in `add_entity_constructed` stays (harmless). The
`debug_assert` in `mobs.rs` (no minecart with the flag false) is unchanged and still holds: `minecart_listed` is set at the same place.
`World::entity_constructed_unused` became `pub` (the test counts the constructor of the discarded first entity).

**Evidence.** New probe `ScenarioBoatload` (suite `worldboatload`): boat + cart made from NBT and loaded as a chunk would (`WorldChunk.addEntity`
+ `World.loadEntities`), a pig and an item dropped on each. `oracle_boatload`: 80 ticks identical with the fix; without it the test
fails at tick 18 (pig y 80.0 vs 80.6 on the boat's box).

**Alternatives.** Counting loaded vehicles (needs decrements on every removal path; the flag is only a hint, a sticky bool is enough).
