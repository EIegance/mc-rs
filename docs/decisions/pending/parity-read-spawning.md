# Parity reading audit: natural mob spawning and despawning (2026-11-13, read-only)

Scope: `NaturalSpawner.tick` / `getRandomPosInChunk` / `isValidSpawnPos` / `populateChunk`, `ServerWorld.pickSpawnEntry` and the
generators' `getSpawnEntries` (overworld + witch hut, flat, Nether + fortress, End), the biome spawn lists, every `canSpawn` /
`canSpawnAtLightLevel` / `getPathfindingFavor` / `getLimitPerChunk` override, `World.getEntityCount`, `MobEntity.checkDespawn` and
every `canDespawn` / `aiTick` despawn path, persistence (name tag, loot pickup, NBT), `MobSpawner` (block and cart), the spawn flags
(`MinecraftServer.setDifficulty`, hardcore, peaceful removal). Rust: `crates/mc-core/src/world/{spawner,mob_spawner,monsters,mobs,
old_ai,ocelot}.rs`, `populate.rs`, `crates/mc-server/src/{host,singleplayer}.rs`. Every extension off. No cargo, no oracle run.
Sleeping-player spawning (`findPlayerSpawn` wake-up monsters) does not exist in 1.6.4: `NaturalSpawner` has no such method; the only
sleep rule is `trySleep`'s monster check (already in parity-read-player #1).

## Result
No crash and no mismatch a player sees in regular play with every extension off. The class is ported with care and covered by
many suites (`nightspawn`, `naturaljockey`, `naturalocelot`, `flatslime`, `slimewater`, `squid*`, `bats`, `nether*`, `mooshroom`,
`witch`, `wolfmobs`, `horses`, `spawnernbt`, `spawncart`, `mobnamed*`, `D172`). Four small findings (one is a crash, but only with
an extension on) and one docs fix; plus one probe-only package for the least covered path (swamp slimes by moon phase).

## Verified identical (no action)
- `tick`: the edge-ring map (`JavaHashMap` + identities, D108), the category order and flags (peaceful / animals / rare =
  `time % 400`), the cap `count > cap * chunks / 256` with persistent mobs left out, the class tests (`Monster`, `AnimalEntity`
  incl. wolf / ocelot / horse, `AmbientEntity`, `WaterMobEntity`), the spot test (`!isSolidBlock && material == AIR/WATER`),
  3 groups x 4 tries, `nextInt(6)-nextInt(6)` / `nextInt(1)-nextInt(1)` order, the float 24-block player and spawn-point tests,
  the entry picked once per group (`break` on null), the world-Random yaw, `canSpawn` then add then `initialize(groupData)`,
  limits 4 / wolf 8 / horse 6 / ghast 1 (`continue label128` = next chunk).
- `getRandomPosInChunk`: loads the chunk, `nextInt(highestSectionOffset + 15)` with null sections skipped (empty ones count).
- Biome lists: default, desert / ocean / river / beach / frozen ocean+river / desert hills cleared animals, forest(+hills) wolf 5,
  taiga(+hills) wolf 8, plains horse 5/2/6, swamp slime 1/1/1, jungle(+hills) ocelot 2/1/1 + chicken, mushroom 8/4/8 only,
  Hell 50/100/1, End enderman 10/4/4; bats and squid cleared where vanilla clears them; fortress list and `isInside` /
  `isInsideBounds` + nether bricks; witch hut in the overworld (`findStructure` first-match order).
- `canSpawn`: animal (grass, `getActualLight > 8`, favour), ocelot (world-Random `nextInt(3)` first, y >= 63, grass / leaves),
  monster light (sky vs `nextInt(32)`, thunder darkness 10, `nextInt(8)`), silverfish, blaze, pigman, magma cube, ghast (own
  `nextInt(20)` first), squid 45..63 + unobstructed, bat (y < 63, Halloween window, coin, `nextInt(4|7)`), slime (flat `nextInt(4)`,
  swamp 50..70 + two floats + moon + light draw, slime chunk formula incl. int overflow and `^` precedence, y < 40).
- `populateChunk` (D47): `nextFloat < 0.1`, world-Random species, the z-against-rangeX bug, yaw then sheep colour order; flat worlds
  spawn no animals (vanilla too).
- Despawn: `persistent` reset, nearest player with `range -1` (first of equals), 128 instant, 600 + own `nextInt(800)` + 32, reset
  within 32; `farFromPlayerTicks` ++ in `serverTickAi` / `aiTick`, +2 for bright monsters (blaze always), reset on damage;
  slimes never age (no `super.aiTick`), squid's own counter; `canDespawn` of animals / villager / golems (false), wolf and ocelot
  (untamed && ticks > 2400), zombie (not converting), wither, dragon. Persistence from the name tag and loot pickup; NBT
  `PersistenceRequired`.
- `MobSpawner`: near-player test, delay -1, count of `isAssignableFrom` (cave spider / pigman / magma cube) in the 17x9x17 box,
  draw order x (2 doubles), y `nextInt(3)-1`, z, yaw; `initialize(null)` before `addEntity`, event 2004, `delay()` with the
  potentials pick and block event 1; unknown names stop the tick without a delay (vanilla `return`).
- Spawn flags: SP `difficulty > 0` / animals always, hardcore, dedicated keeps its flags; Nether / End copy them; peaceful removes
  monsters, slimes > size 0 and ghasts.

## Findings (ranked)

| # | Where (Rust) | Vanilla | Impact / repro | Fix | Size |
|---|--------------|---------|----------------|-----|------|
| 1 | CRASH, extension on (WG-F1 custom surface biome): `populate.rs:130` `creature_entries_in` -> `spawn_animals` -> `world/mobs.rs:2704` `population_spawn` panics for any name but the 7 animals; `mc-worldgen-config/src/validate.rs:1205` accepts all 19 `SPAWNABLE` names in `spawns.creatures` | `populateChunk` constructs whatever class the list holds, no `canSpawn` | A Studio config whose custom surface biome lists `Bat`, `Squid`, `Zombie`, `Ocelot`... under creatures passes validation, then the server panics on the first chunk of that biome it populates (world cannot be entered) | `population_spawn`: unknown kinds go through the generic constructor (`new_animal` / `new_bat`), `set_position_and_angles`, add, `initialize_kind` (the spawner's path, no `canSpawn`); or restrict `creatures` to the 7 animal names in validation. Prefer the first (keeps configs valid) | S |
| 2 | `world/spawner.rs:541` `pick_spawn_entry` asks `is_witch_hut` in every world type | `FlatChunkGenerator.getSpawnEntries` (FlatChunkGenerator.java:203) has no witch-hut branch | Custom superflat with a swamp biome and temples, e.g. `2;7,2x3,2;6;biome_1`: inside a hut Rust spawns only witches, vanilla the swamp list (spider, zombie, skeleton, creeper, slime, enderman). Rare | gate the branch with `!self.generator_flat` | XS |
| 3 | `crates/mc-server/src/host.rs:590` sets `world.calendar` once at open (UTC, the code says so) | `World.getCalendar()` refreshes from the clock when read on a tick with `getTime() % 600 == 0` (local zone) | A server up across Oct 20 / Nov 4 keeps the old rule for bats (coin + `nextInt(4)` vs `nextInt(7)`), across Oct 31 the zombie / skeleton pumpkins; fixed only by a restart | a clock hook on `World` (set by the host), refreshed in `tick_server` when `time % 600 == 0` (all dims; Nether / End copy at creation only) | S |
| 4 | extension `/setworldspawn` (`commands/player.rs:471`) writes only the overworld's `spawn_point`; Nether / End copies (`world/dimension.rs:123`, `:159`) go stale | `DerivedWorldData` reads the overworld's live spawn | After `/setworldspawn`, the Nether's and End's spawner keep the 24-block exclusion around the old point until restart. Cosmetic | write `spawn_point` in all three worlds | XS |
| 5 | docs: `world/spawner.rs:8-13` header says wolves, horses, mooshrooms, witches, ocelots, ghasts, magma cubes, blazes and End entries panic as not ported | (all are ported in `natural_spawn_one_vanilla`) | misleads the next porter | rewrite the header | XS |

Already decided, not re-reported: the spawner radius capped by the held view (`limit_ticking_to_view`, unloaded-chunk-fixes); a bat
spawner draws two world-Random steps fewer (SPWN2); spawner `Riding` mounts not ported; a negative day time wraps the moon phase.

## Deferred (deep edge cases)
- `getEntityCount` counts every entity still in `world.entities`, incl. one `remove()`d by another entity after its own turn in the
  previous `tickEntities`; whether `entity_order` keeps such entities until the same point was not traced.
- A dead player still in `world.players` anchors the spawn square and the despawn distance (vanilla too); not checked live.

## Fix packages (disjoint files)

**FP1 - flat witch hut + header (porter, Haiku, parity lane).** Files: `crates/mc-core/src/world/spawner.rs` only (+ probe files).
Brief: in `pick_spawn_entry` add `!self.generator_flat &&` before `self.is_witch_hut(x, y, z)` (vanilla
`FlatChunkGenerator.getSpawnEntries` = `biome.getSpawnEntries(category)` only); rewrite the module header (lines 8-13) to list the
kinds actually ported. Probe `ScenarioFlathut.java` + `oracle/suites/worldflathut.json`: superflat `2;7,2x3,2;6;biome_1`, pinned
seed, find the first hut start, set night, a player 30 blocks away on a pillar, monsters on, run 400 ticks of the spawner with the
spot pinned inside the hut box; golden = spawned entity kinds and positions. Test `oracle_flathut` identical.

**FP2 - calendar refresh (porter, Sonnet).** Files: `crates/mc-core/src/world.rs` (field `calendar_clock: Option<fn() -> (i32, i32)>`),
`crates/mc-core/src/world/tick.rs` (in `tick_server` before the spawner: `if self.time % 600 == 0 { if let Some(f) = ... }`),
`crates/mc-core/src/world/dimension.rs` (copy the hook), `crates/mc-server/src/host.rs` (set it; keep UTC). Vanilla refreshes
lazily on read; refreshing on every 600th tick is observably the same. No oracle (wall clock): a unit test with a fake clock that
crosses Oct 19 -> Oct 20 at tick 600 and a bat `mob_can_spawn` that switches to the 7-bound rule.

**FP3 - custom-biome population crash (builder, extension lane).** Files: `crates/mc-core/src/world/mobs.rs` (`population_spawn`)
only. Unknown kinds: build with `new_animal(kind)` / `new_bat` by the `natural_spawn_one_vanilla` name table, place with the given
yaw, `add_entity_id`, then `initialize_kind` (monsters get their equipment / jockeys as vanilla's `initialize(null)` would);
never panic (log once and skip a name with no entity). Unit test: a config with a custom surface biome whose creatures are
`[Bat, Zombie, Squid]`, populate one chunk, no panic, the mobs exist. `preland.py --quick`.

**FP4 - setworldspawn in every dimension (builder, extension command).** Files: `crates/mc-server/src/commands/player.rs` only:
`self.in_dim(world, d, |_, w| w.spawn_point = pos)` for 0, -1, 1 (the dims that exist). Unit test: after the command the Nether
world's `spawn_point` equals the new one.

**FP5 - probe only: swamp slimes by moon phase (porter, Haiku).** Files: oracle only (`ScenarioSwampslime.java`,
`oracle/suites/worldswampslime.json`). Default world, a seed with a swamp at y 62..64, two variants: day time 13000 (full moon,
size 1.0) and 4*24000+13000 (new moon, 0.0); dark area, monsters on, one player 30 blocks off, 600 ticks. Golden = slimes spawned
per tick. Rust test `oracle_swampslime*`; open a parity fix only if it differs.
