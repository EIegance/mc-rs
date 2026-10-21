## D-pending: SP5 - entity box queries by class group per chunk section

**What.** `World.entity_sections` (the `WorldChunk.entities` section lists) now holds `SectionEntry { id, class }`; the class
(`section_class`: PLAYER, MOB = PathMob + Bat, BOAT, MINECART, ITEM, OTHER) is fixed by the `Entity` variant at `section_add`.
`entities_in_box(except, box)` is `entities_in_box_of(.., ALL)`. A caller that discards every other kind passes a mask and the
scan skips the other entries without an `entity_map` lookup (no hash, no cache miss on the big `Entity`): target selectors
(PLAYER / MOB), `push_away_colliding` (the pushable kinds), `get_collisions_as` (BOAT for a plain mover, the pushable kinds for a
minecart, ALL for a boat), mate / parent / horse / village / ocelot / loot (`ITEM`) queries, `items_in_box`.
A query for PLAYER only (the hostile mobs' `ActiveTarget(Player)`, every 3 ticks per mob) is answered from `player_slots`
(id and the list each player is in; kept by `section_add` / `section_remove` / chunk unload): only the players inside the box's
chunk and section ranges are visited, sorted into the chunk loop's order (x, z, section, then position in the list).
Also: the `entity_sections` lookup now precedes `is_chunk_loaded_at` (a miss is the common case), the section range is computed
once, and the entity lookup is a single `get` (the cart-in-flight branch is its `None` arm).

**Why identical.** A class group is the subsequence of the section list with that class, in list order; the entity's variant
never changes under its id. Every masked call site only used the entities of those classes afterwards (all others `continue`d).
`debug_assert`s: each lookup checks `section_class::of(entity) == entry.class`; each player query is compared with the
full scan. Unit test `world::explosion::query_tests` (random world: items, xp orbs, boats, minecarts, pigs, zombies, players;
adds, moves across sections / chunks, removals; 400 boxes x 8 masks x 6 rounds): new == the pre-SP5 scan filtered by class,
order included.

**One difference, not observable in vanilla.** `get_collisions_as` indexed `entity_map[&id]` for every entity of the box; a dragon's
part (a pseudo id, not in the map) in the box of a plain mover with `has_vehicles` panicked. With the BOAT mask that path is gone.

**Alternatives.** Storing each entity's shape in its entry to cull without the lookup: the map's copy of an entity is replaced after its
tick and ~60 sites write `shape`, so a snapshot cannot be proven current; dropped. Dropping the `is_chunk_loaded_at` test: kept (tests
`assume_loaded` chunks and clear sections).

**Evidence.** perf (AWS, `remote.py perf --rev b5fe9032 --rev 5371075e --rounds 7`): busy mean tick 22.87 -> 21.87 ms (+4.3 %),
p95 31.92 -> 30.71 ms (+3.8 %); crowd mean +1.8 %. `entities_in_box` self share in busy 10.7 % -> 7.7 %.
