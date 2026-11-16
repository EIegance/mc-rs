## D-pending: entities get random UUIDs like vanilla (no more (0,0))

**What.** `Entity.<init>` in 1.6.4 does `UUID.randomUUID()`; the port gave every entity (0,0), saved it as 0, and the leash reload
asserted on it (server crash). Now `World::seed_unpinned` also seeds `uuid_random` (clock seed ^ 0x3C05, shared across dimensions via
`SharedStatics`), and `World::assign_uuid` gives a v4 UUID to every entity whose UUID is (0,0) in `add_entity_constructed`,
`add_loaded_entity_in`, `add_player_entity`, `add_limbo_player_entity`. Oracle / test worlds have no live seed: UUIDs stay (0,0),
so goldens and every deterministic test are unchanged (probes zero UUIDs anyway).
**Old saves.** Our older saves hold explicit zeros: they are healed on load (vanilla would keep 0; unobservable).
**Leash.** The `assert!(uuid != (0,0))` in `read_leash_nbt` is gone: a zero tag is a UUID nobody has, so the holder is not found
(vanilla's absent-holder path).
**Modifiers.** `SharedMonsterAttributes.loadAttributes` replaces a modifier with an equal id; ids are random in vanilla, so a (0,0) id
(our zero-UUID modifiers: random spawn bonus, zombie bonuses, charges) never replaces another on read (entity_nbt.rs).
Modifier ids themselves are not changed (packet 44 / HashSet order are observable in goldens).
**Alternatives.** UUID at join only (misses chunk-loaded and spawned mobs); random modifier ids (would shift golden hash order).
**Evidence.** crates/mc-core/src/world/uuid_tests.rs (6 tests, pass).
