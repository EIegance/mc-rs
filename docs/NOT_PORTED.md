# What still panics as "not ported"

Refreshed 2026-10-13 by grep over `crates/mc-core/src`, `crates/mc-server/src` and `crates/client/src` (test code skipped). Total: **338 sites** whose message says not ported, not yet or not implemented: mc-core 276, mc-server 48, client 14. Enum variants, `Err` returns and `assert_eq!` test asserts are excluded.

Rates are judgement from 1.6.4 survival and multiplayer play, from reading the code only (no builds or tests run). Check any slice against the oracle before relying on it.

## Top-40 classification (sweep 2026-10-13)

Each of the first 40 unique sites (the 15 top-table rows, which hold 16 sites, plus the first 25 entries of the full list, one of which repeats `mining.rs:603`) is tagged with a class: **REACHABLE** (a player can hit it), **FALLBACK** (a defensive arm the ported paths never reach), or **GONE** (no longer panics as described). Sweep by reading code only: nothing was built, run or tested. Five cited lines have moved; the class cell gives the live line.

Counts: REACHABLE 28, FALLBACK 11, GONE 1.

Claim check: the spawn of **wolf, horse and mushroom cow** is ported (`spawner.rs:253-255`, `mobs.rs:2066-2067`); the cited spawner panic (`spawner.rs:274`) now only catches names no spawn table produces (FALLBACK).

REACHABLE, most likely to be hit first:
1. `explosion.rs:302` - a creeper or TNT blast hurts a zombie, skeleton, animal or bat. **PORTED (D184).**
2. `mining.rs:22` - breaking a cake, piston head, skull or dragon egg (`props()` panics; if `props()` runs on break).
3. `mining.rs:603` - right-clicking stairs, a piston, redstone ore, trapped chest, daylight sensor or command block (no arm in `block_use`; the client calls it at `game.rs:2259`).
4. `combat.rs:271` - right-clicking a sheep while holding dye. **PORTED (D184).**
5. `combat.rs:221` - right-clicking a mob while holding a lead or name tag. **PORTED (D184).**
6. `explosion.rs:748` (was 736) - a blast ray through a ladder, lever, sign, button, piston, pressure plate, carpet or skull. **PORTED (D184).**
7. `drops.rs:178` - breaking a hopper, dropper, stained glass, jukebox, fence gate, enchanting table, trapped chest, weighted plate or daylight sensor.
8. `mining.rs:1305` - server right-click on a block with a non-block item (bucket, food, furnace minecart); `interact.rs:659-666` has no item gate in the lines read.
9. `projectiles.rs:617` (was 603) - a player's arrow hitting a player (PvP).
10. `combat.rs:112` - a player hitting a player (PvP).
11. `hazards.rs:312` and `mobs.rs:1064` (was 1061) - a player or mob falling onto farmland. **PORTED (D196).**
12. `beds.rs:196` and `beds.rs:225` - using or sleeping in a bed in the Nether. **PORTED (D196).**
13. `mining.rs:70`, `mining.rs:234`, `mining.rs:985` - an enchanted or named tool mined with, armour with tags equipped, a named furnace placed.
14. `mc-server/src/lib.rs:466` - a player disconnects while riding a boat, minecart or pig.
15. `block_entities.rs:132` - breaking a chest, furnace, dispenser or hopper that holds a stack with tags. **PORTED (D196).**
16. `chests.rs:210` - a chest touching chests on three sides. **PORTED (D196).**
17. `items.rs:46` - an item carried into an end portal in the overworld.
18. `beacon.rs:100` - a beacon's jump boost. **PORTED (D196).**
19. `beds.rs:226` - sleeping while riding. **PORTED (D196).**
20. `hazards.rs:102` - a player killed by a player's TNT (melee PvP crashes first at `combat.rs:112`).
21. `block_entities.rs:204` - breaking an owned player skull (needs `/give`). **PORTED (D196).**
22. `liquid.rs:172` - neighbour update of a command block (op-placed only).
23. `beds.rs:94`, `hanging.rs:184` - adventure-mode placement (adventure mode only).

Outside the 40, seen while reading and not classified: `mining.rs:1050`, `:1056`, `:1073`, `:1075` (named chest, dispenser, hopper, brewing stand placed); `interact.rs:654` (`creative placement is not ported`, reached for any creative block placement that the use does not take); `projectiles.rs:612` (an arrow with no shooter hitting a mob; dispenser arrows may hit this).

## Top 15 most likely to be hit

| # | Site (file:line) | What panics | Likely rate in survival / multiplayer | class |
|---|---|---|---|---|
| 1 | `crates/mc-core/src/world/spawner.rs:274` | natural spawn of wolf, horse or mushroom cow (forest, plains, mushroom biomes) | minutes | FALLBACK (wolf, horse, mushroom ported at spawner.rs:253-255; this arm only sees unlisted names) |
| 2 | `crates/mc-core/src/world/mobs.rs:2065` | chunk population of wolves, horses or mushroom cows on new chunks (server sets `populate_entities`) | minutes | GONE (cited arm now succeeds at 2065; residual panic at mobs.rs:2068 is FALLBACK) |
| 3 | `crates/mc-core/src/world/combat.rs:112` | a player attacking a player (PvP) | minutes (multiplayer) | REACHABLE |
| 4 | `crates/mc-core/src/world/hazards.rs:102` | a player killed by a player | minutes (multiplayer) | REACHABLE (melee PvP crashes first) |
| 5 | `crates/mc-core/src/world/projectiles.rs:603` | an arrow shot by a player hitting a player | minutes (multiplayer) | REACHABLE (panic now projectiles.rs:617) |
| 6 | `crates/mc-core/src/world/combat.rs:271` | dyeing a sheep with a dye item | minutes | PORTED (D184: oracle_dyesheep, oracle_lead, oracle_creepermobs) |
| 7 | `crates/mc-core/src/world/combat.rs:221` | a lead or name tag used on a mob | minutes | PORTED (D184: oracle_dyesheep, oracle_lead, oracle_creepermobs) |
| 8 | `crates/mc-core/src/world/mining.rs:603` | right-clicking a block class in `USABLE` with no own arm (stairs, fences, piston, TNT, enchanting table, ...) | minutes (check each class: some return false in vanilla) | REACHABLE |
| 9 | `crates/mc-core/src/world/mining.rs:1305` | placing a non-block item on a block on the server (flint and steel, buckets, hoes, seeds) | minutes | REACHABLE |
| 10 | `crates/mc-core/src/world/explosion.rs:302` | a creeper or TNT explosion hurting a zombie, skeleton, animal or other mob | minutes | PORTED (D184: oracle_dyesheep, oracle_lead, oracle_creepermobs) |
| 11 | `crates/mc-core/src/world/explosion.rs:736` | an explosion ray passing through a block class with no arm | minutes (which classes: check) | PORTED (D184: oracle_dyesheep, oracle_lead, oracle_creepermobs) |
| 12 | `crates/mc-server/src/lib.rs:466` | a player disconnecting while riding a boat, minecart or pig | hours (multiplayer) | REACHABLE |
| 13 | `crates/mc-core/src/world/vehicles.rs:1012` | placing a minecart item other than the plain minecart (chest, furnace, ...) | hours | FALLBACK (only 328 and 342 are routed here; furnace minecart 343 hits mining.rs:1305) |
| 14 | `crates/mc-core/src/world/hazards.rs:312` and `crates/mc-core/src/world/mobs.rs:1061` | a player or mob falling onto farmland (trampling) | hours (farming) | REACHABLE (hazards.rs:312; mobs.rs:1064 now) |
| 15 | `crates/mc-core/src/world/combat.rs:416` | a monster attacking a kind outside its list | hours | FALLBACK (monsters only target Player or PathMob) |


## Full list by subsystem

### Blocks, mining, placement and world ticks (54)

- `crates/mc-core/src/world/beacon.rs:100` - a beacon's jump boost is not ported **[REACHABLE]**
- `crates/mc-core/src/world/beds.rs:94` - adventure-mode placement is not ported **[REACHABLE]**
- `crates/mc-core/src/world/beds.rs:196` - using a bed outside the overworld is not ported **[REACHABLE]**
- `crates/mc-core/src/world/beds.rs:225` - sleeping outside the overworld is not ported **[REACHABLE]**
- `crates/mc-core/src/world/beds.rs:226` - sleeping while riding is not ported **[REACHABLE]**
- `crates/mc-core/src/world/block_entities.rs:39` - setting a block entity while block entities tick is not ported **[FALLBACK]**
- `crates/mc-core/src/world/block_entities.rs:132` - a container's stack with tags scattering is not ported **[REACHABLE]**
- `crates/mc-core/src/world/block_entities.rs:204` - a skull with an owner name (its tag on the dropped item) is not ported **[REACHABLE]**
- `crates/mc-core/src/world/chests.rs:210` - a chest with chests on several sides (nested DoubleInventory) is not ported **[REACHABLE]**
- `crates/mc-core/src/world/drops.rs:178` - dropItems of block {other} not ported yet **[REACHABLE]**
- `crates/mc-core/src/world/hanging.rs:184` - adventure-mode placement is not ported **[REACHABLE]**
- `crates/mc-core/src/world/items.rs:46` - an item entering the End is not ported **[REACHABLE]**
- `crates/mc-core/src/world/liquid.rs:172` - neighborChanged of block {other} not ported yet **[REACHABLE]**
- `crates/mc-core/src/world/liquid.rs:318` - tick of block {other} not ported yet **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:22` - mining a {} is not ported **[REACHABLE]**
- `crates/mc-core/src/world/mining.rs:70` - enchanted tools are not ported **[REACHABLE]**
- `crates/mc-core/src/world/mining.rs:234` - equipping armour with tags is not ported **[REACHABLE]**
- `crates/mc-core/src/world/mining.rs:279` - mining a TripwireBlock without its player is not ported (beforeMinedByPlayer reads the held item) **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:514` - a brewing stand over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:552` - NullPointerException / ClassCastException: an enchanting table over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:565` - a {} over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:573` - a hopper over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:588` - a beacon over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:603` - using a {} is not ported **[REACHABLE]**
- `crates/mc-core/src/world/mining.rs:985` - a named furnace is not ported **[REACHABLE]**
- `crates/mc-core/src/world/mining.rs:1050` - a named chest is not ported
- `crates/mc-core/src/world/mining.rs:1056` - a named dispenser is not ported
- `crates/mc-core/src/world/mining.rs:1073` - a named hopper is not ported
- `crates/mc-core/src/world/mining.rs:1075` - a named brewing stand is not ported
- `crates/mc-core/src/world/mining.rs:1108` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1149` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1185` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1197` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1239` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1305` - placing item {block} is not ported
- `crates/mc-core/src/world/mining.rs:1313` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1350` - adventure-mode placement is not ported
- `crates/mc-core/src/world/mining.rs:1643` - dying by a player's explosion or potion is not ported
- `crates/mc-core/src/world/random_ticks.rs:152` - triggered tripwire tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:154` - pressed plate tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:155` - pressed weighted plate tick not ported yet
- `crates/mc-core/src/world/random_ticks.rs:157` - pressed button tick not ported yet
- `crates/mc-core/src/world/reinforce.rs:75` - a reinforcement added in an unloaded chunk is not ported
- `crates/mc-core/src/world/signs.rs:49` - adventure-mode placement is not ported
- `crates/mc-core/src/world/the_end.rs:33` - adventure-mode placement is not ported
- `crates/mc-core/src/world/tick.rs:184` - lightning setting fire (difficulty >= 2) is not ported
- `crates/mc-core/src/world/tools.rs:47` - water evaporating in the Nether is not ported
- `crates/mc-core/src/world/tools.rs:76` - adventure-mode placement is not ported
- `crates/mc-core/src/world/tools.rs:105` - adventure-mode placement is not ported
- `crates/mc-core/src/world/tools.rs:115` - buckets in creative mode are not ported
- `crates/mc-core/src/world/tools.rs:135` - adventure-mode placement is not ported
- `crates/mc-core/src/world/tools.rs:161` - adventure-mode placement is not ported
- `crates/mc-core/src/world/tools.rs:178` - adventure-mode placement is not ported
- `crates/mc-core/src/world.rs:1586` - an end portal block placed outside the overworld by anything but the dragon is not ported

### Redstone, pistons, dispensers and hoppers (17)

- `crates/mc-core/src/world/dispense.rs:102` - a splash potion with custom effects is not ported
- `crates/mc-core/src/world/dispense.rs:112` - a named spawn egg is not ported
- `crates/mc-core/src/world/dispense.rs:220` - dispensing an enchanted flint and steel is not ported
- `crates/mc-core/src/world/dispense.rs:263` - dispensing the minecart item {other} is not ported
- `crates/mc-core/src/world/dispense.rs:278` - a named minecart item is not ported
- `crates/mc-core/src/world/hoppers.rs:167` - a brewing stand as a hopper's inventory is not ported
- `crates/mc-core/src/world/hoppers.rs:308` - comparing item tags (matchesNbt) is not ported
- `crates/mc-core/src/world/hoppers.rs:378` - a brewing stand as a hopper's inventory is not ported
- `crates/mc-core/src/world/hoppers.rs:465` - a dropper facing {f} (ArrayIndexOutOfBoundsException) is not ported
- `crates/mc-core/src/world/hoppers.rs:635` - a hopper facing {facing} (ArrayIndexOutOfBoundsException) is not ported
- `crates/mc-core/src/world/pistons.rs:108` - Block.doEvent of block {other} not ported yet
- `crates/mc-core/src/world/pistons.rs:423` - an entity hurt or put out while a piston moves it is not ported
- `crates/mc-core/src/world/pistons.rs:491` - block entity of block {id} not ported yet
- `crates/mc-core/src/world/pistons.rs:600` - removing a block entity while block entities tick is not ported
- `crates/mc-core/src/world/redstone.rs:222` - signal of block {id} (a redstone signal source) not ported yet
- `crates/mc-core/src/world/redstone.rs:1074` - jukebox analog signal not ported ({other:?})
- `crates/mc-core/src/world/redstone_io.rs:29` - use of block {other} is not ported

### Mob AI, spawning and special mobs (56)

- `crates/mc-core/src/populate.rs:122` - creature spawn entries of biome {other} not ported
- `crates/mc-core/src/world/dragon.rs:230` - the ender dragon hurting a mob is not ported
- `crates/mc-core/src/world/dragon.rs:240` - an ender dragon whose target left the world is not ported
- `crates/mc-core/src/world/dragon.rs:551` - fire aspect is not ported
- `crates/mc-core/src/world/dragon.rs:597` - a saddle used on the ender dragon is not ported
- `crates/mc-core/src/world/golems.rs:61` - an attacker of a village that left the world before the village noticed is not ported
- `crates/mc-core/src/world/golems.rs:222` - a mob hurting {other:?} is not ported
- `crates/mc-core/src/world/golems.rs:258` - a mob hurting a {other:?} is not ported
- `crates/mc-core/src/world/golems.rs:354` - a golem that left the world while a villager follows it is not ported
- `crates/mc-core/src/world/mobs.rs:111` - a bat changing dimension is not ported
- `crates/mc-core/src/world/mobs.rs:632` - the fall of a ridden mob (the rider takes it too) is not ported
- `crates/mc-core/src/world/mobs.rs:1061` - a living entity falling on farmland (trampling) is not ported
- `crates/mc-core/src/world/mobs.rs:1149` - stepping on redstone ore is not ported
- `crates/mc-core/src/world/mobs.rs:1163` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/mobs.rs:1236` - bodyMovement without a mob is not ported
- `crates/mc-core/src/world/mobs.rs:1326` - a mob's movement control is not ported
- `crates/mc-core/src/world/mobs.rs:1329` - a mob's look control (looking at a target) is not ported
- `crates/mc-core/src/world/mobs.rs:2041` - a skeleton changing its weapon while its goals run is not ported
- `crates/mc-core/src/world/mobs.rs:2065` - the population of {other} entities is not ported
- `crates/mc-core/src/world/mobs.rs:2352` - a chicken laying an egg is not ported
- `crates/mc-core/src/world/mobs.rs:2721` - a mate that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2808` - a ranged attack's target that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2849` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2906` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2930` - a goal following a player who left the world is not ported
- `crates/mc-core/src/world/mobs.rs:3304` - a goal following a player who left the world is not ported
- `crates/mc-core/src/world/mob_spawner.rs:83` - a spawner of {kind_name} is not ported
- `crates/mc-core/src/world/mob_spawner.rs:160` - a spawner entry whose entity rides a mount is not ported
- `crates/mc-core/src/world/mob_spawner.rs:174` - a spawner entry that does not read back is not ported
- `crates/mc-core/src/world/monsters.rs:125` - an enchantment entry that is not a compound is not ported
- `crates/mc-core/src/world/monsters.rs:129` - an enchantment tag of another type is not ported
- `crates/mc-core/src/world/monsters.rs:677` - a spider jockey initialized before its spider is added is not ported
- `crates/mc-core/src/world/monsters.rs:711` - initializing a {other:?} is not ported
- `crates/mc-core/src/world/monsters.rs:723` - a skeleton turning into a wither skeleton after its first tick is not ported
- `crates/mc-core/src/world/nether_mobs.rs:497` - fire protection armour is not ported
- `crates/mc-core/src/world/nether_mobs.rs:503` - fire protection armour is not ported
- `crates/mc-core/src/world/nether_mobs.rs:526` - a fireball whose shooter is gone is not ported
- `crates/mc-core/src/world/nether_mobs.rs:529` - a fireball without a shooter hitting something is not ported
- `crates/mc-core/src/world/nether_mobs.rs:557` - a fireball hurting {other:?} is not ported
- `crates/mc-core/src/world/nether_mobs.rs:571` - the look vector of {other:?} is not ported
- `crates/mc-core/src/world/nether_mobs.rs:601` - fire aspect is not ported
- `crates/mc-core/src/world/ocelot.rs:137` - an ocelot hurting a {:?} is not ported
- `crates/mc-core/src/world/ocelot.rs:147` - an ocelot hurting {other:?} is not ported
- `crates/mc-core/src/world/old_ai.rs:130` - the old AI's findTarget of a {other:?} is not ported
- `crates/mc-core/src/world/old_ai.rs:220` - a fleeing mob's speed bonus ending is not ported
- `crates/mc-core/src/world/pets.rs:119` - a wolf attacking a horse ({:?}) is not ported
- `crates/mc-core/src/world/pets.rs:122` - a wolf joining a fight between players is not ported
- `crates/mc-core/src/world/pets.rs:153` - a wolf biting {other:?} is not ported
- `crates/mc-core/src/world/pets.rs:290` - the entity a pet goal follows left the world: not ported
- `crates/mc-core/src/world/pets.rs:438` - an owner that left the world is not ported
- `crates/mc-core/src/world/siege.rs:63` - the siege's zombies (VillageSiege.spawnZombies) are not ported: findSpawnPos never returns a position
- `crates/mc-core/src/world/silverfish.rs:55` - a silverfish made in an unloaded chunk is not ported
- `crates/mc-core/src/world/spawner.rs:274` - natural spawning of {other} entities is not ported
- `crates/mc-core/src/world/villagers.rs:518` - a mate that left the world is not ported
- `crates/mc-core/src/world/villagers.rs:564` - a mate that left the world is not ported
- `crates/mc-core/src/world/witch.rs:122` - a witch attacking {other:?} is not ported

### Combat, damage, projectiles and effects (53)

- `crates/mc-core/src/world/combat.rs:57` - fire aspect is not ported
- `crates/mc-core/src/world/combat.rs:112` - a player attacking a player is not ported
- `crates/mc-core/src/world/combat.rs:119` - thorns on a mob is not ported
- `crates/mc-core/src/world/combat.rs:215` - using an item on a bat is not ported
- `crates/mc-core/src/world/combat.rs:221` - leads and name tags on mobs are not ported (ported, D184)
- `crates/mc-core/src/world/combat.rs:271` - dyeing a sheep is not ported (ported, D184)
- `crates/mc-core/src/world/combat.rs:298` - spawn eggs on mobs are not ported
- `crates/mc-core/src/world/combat.rs:355` - a {kind:?} attacking is not ported
- `crates/mc-core/src/world/combat.rs:364` - fire aspect on a mob's weapon is not ported
- `crates/mc-core/src/world/combat.rs:379` - thorns on a mob's target is not ported
- `crates/mc-core/src/world/combat.rs:400` - a cave spider poisoning a mob is not ported
- `crates/mc-core/src/world/combat.rs:403` - knockback and fire aspect on a mob's weapon hitting a mob are not ported
- `crates/mc-core/src/world/combat.rs:404` - thorns on a mob is not ported
- `crates/mc-core/src/world/combat.rs:416` - a monster attacking {other:?} is not ported
- `crates/mc-core/src/world/combat.rs:419` - a burning zombie setting its target on fire is not ported
- `crates/mc-core/src/world/combat.rs:432` - an attack damage modifier of operation {} is not ported
- `crates/mc-core/src/world/effects.rs:207` - the attribute modifier of the status effect {id} is not ported
- `crates/mc-core/src/world/effects.rs:236` - the attribute modifier of the status effect {id} is not ported
- `crates/mc-core/src/world/effects.rs:381` - the status effect {id} acting is not ported
- `crates/mc-core/src/world/effects.rs:455` - the status effect {} acting is not ported
- `crates/mc-core/src/world/explosion.rs:42` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/explosion.rs:173` - an explosion's block set with tree bins (identity-hash order) is not ported
- `crates/mc-core/src/world/explosion.rs:239` - an explosion credited to a player who left is not ported
- `crates/mc-core/src/world/explosion.rs:244` - a nether star in an explosion is not ported
- `crates/mc-core/src/world/explosion.rs:302` - an explosion hurting a mob but a creeper, ghast, blaze or magma cube (or by a player-lit TNT) is not ported (ported, D184)
- `crates/mc-core/src/world/explosion.rs:736` - ray tracing through block {other} ({}) is not ported (now only the moving piston block; D184)
- `crates/mc-core/src/world/hazards.rs:66` - the death message of damage source {name} is not ported
- `crates/mc-core/src/world/hazards.rs:89` - the fall location {other} is not ported
- `crates/mc-core/src/world/hazards.rs:98` - a named mob killing a player is not ported
- `crates/mc-core/src/world/hazards.rs:102` - a player killing a player is not ported
- `crates/mc-core/src/world/hazards.rs:103` - entity
- `crates/mc-core/src/world/hazards.rs:160` - a player changing dimension outside the server's tick is not ported
- `crates/mc-core/src/world/hazards.rs:266` - a player killed by a player (experience of the attacker's hit) is not ported
- `crates/mc-core/src/world/hazards.rs:312` - a player falling on farmland (trampling) is not ported
- `crates/mc-core/src/world/hazards.rs:439` - a death after damage by a player is not ported
- `crates/mc-core/src/world/orbs.rs:14` - an experience orb changing dimension is not ported
- `crates/mc-core/src/world/orbs.rs:64` - an experience orb entering the End is not ported
- `crates/mc-core/src/world/projectiles.rs:147` - a throwable entering a nether portal is not ported
- `crates/mc-core/src/world/projectiles.rs:283` - a throwable whose thrower is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:299` - a dispensed throwable hitting a {:?} is not ported
- `crates/mc-core/src/world/projectiles.rs:373` - an ender pearl whose thrower is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:488` - a burning arrow hitting an entity is not ported
- `crates/mc-core/src/world/projectiles.rs:563` - an arrow touching a nether portal is not ported
- `crates/mc-core/src/world/projectiles.rs:564` - an arrow touching an end portal block is not ported
- `crates/mc-core/src/world/projectiles.rs:596` - an arrow whose shooter is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:598` - an arrow without a shooter hitting a living entity is not ported
- `crates/mc-core/src/world/projectiles.rs:603` - an arrow shot by a player hitting a player is not ported
- `crates/mc-core/src/world/projectiles.rs:622` - an arrow hitting a monster is not ported
- `crates/mc-core/src/world/projectiles.rs:647` - a creative player's arrow hitting a minecart is not ported
- `crates/mc-core/src/world/projectiles.rs:651` - a creative player's arrow hitting a boat is not ported
- `crates/mc-core/src/world/projectiles.rs:762` - a skeleton with an enchanted bow is not ported
- `crates/mc-core/src/world/projectiles.rs:789` - releasing an item that left its slot is not ported
- `crates/mc-core/src/world/projectiles.rs:797` - an enchanted bow is not ported

### Vehicles, boats, riding and horses (29)

- `crates/mc-core/src/world/boats.rs:26` - a boat changing dimension is not ported
- `crates/mc-core/src/world/boats.rs:61` - a burning boat is not ported
- `crates/mc-core/src/world/boats.rs:62` - a boat in lava is not ported
- `crates/mc-core/src/world/boats.rs:153` - a boat meeting {other:?} is not ported
- `crates/mc-core/src/world/boats.rs:197` - a boat breaking a lily pad is not ported
- `crates/mc-core/src/world/boats.rs:316` - boats in creative mode are not ported
- `crates/mc-core/src/world/horses.rs:120` - a bred foal looking for its parent is not ported
- `crates/mc-core/src/world/horses.rs:183` - a mob rider taking a horse's fall damage is not ported
- `crates/mc-core/src/world/horses.rs:277` - spawn eggs on horses are not ported
- `crates/mc-core/src/world/horse_ride.rs:53` - a mob rider thrown off a horse is not ported
- `crates/mc-core/src/world/horse_ride.rs:77` - that rider of a horse is not ported
- `crates/mc-core/src/world/horse_ride.rs:112` - a jump boost on a ridden horse is not ported
- `crates/mc-core/src/world/pig_ride.rs:37` - a pig ridden by something but a player is not ported
- `crates/mc-core/src/world/pig_ride.rs:169` - a carrot on a stick in creative mode is not ported
- `crates/mc-core/src/world/vehicles.rs:113` - riding {:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:176` - dismounting from a vehicle that is not in the world is not ported
- `crates/mc-core/src/world/vehicles.rs:239` - a mob riding that entity is not ported
- `crates/mc-core/src/world/vehicles.rs:319` - riding that entity is not ported
- `crates/mc-core/src/world/vehicles.rs:387` - the minecart kilometre achievement is not ported
- `crates/mc-core/src/world/vehicles.rs:493` - a ridden minecart landing from a fall is not ported
- `crates/mc-core/src/world/vehicles.rs:500` - a minecart meeting {other:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:700` - a minecart changing dimension is not ported
- `crates/mc-core/src/world/vehicles.rs:725` - a minecart meeting {hz:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:839` - a mob rider of a destroyed vehicle is not ported
- `crates/mc-core/src/world/vehicles.rs:850` - a named minecart is not ported
- `crates/mc-core/src/world/vehicles.rs:987` - opening a chest minecart is not ported
- `crates/mc-core/src/world/vehicles.rs:990` - minecart variant {} is not ported
- `crates/mc-core/src/world/vehicles.rs:1012` - the minecart item {other} is not ported
- `crates/mc-core/src/world/vehicles.rs:1016` - a named minecart item is not ported

### Entities and NBT (21)

- `crates/mc-core/src/entity.rs:1759` - an attribute with more than 12 modifiers is not ported
- `crates/mc-core/src/entity_nbt.rs:91` - minecart variant {v} is not ported
- `crates/mc-core/src/entity_nbt.rs:556` - a knockback resistance is not ported
- `crates/mc-core/src/entity_nbt.rs:558` - a knockback resistance modifier of operation 1 or 2 is not ported
- `crates/mc-core/src/entity_nbt.rs:595` - a status effect with id {id} is not ported
- `crates/mc-core/src/entity_nbt.rs:634` - a leashed mob is not ported
- `crates/mc-core/src/entity_nbt.rs:644` - an entity riding another (the Riding compound) is not ported
- `crates/mc-core/src/entity_nbt.rs:684` - a falling block with block entity data is not ported
- `crates/mc-core/src/entity_nbt.rs:894` - a villager's offers with an unregistered item are not ported
- `crates/mc-core/src/entity_nbt.rs:1034` - a minecart with a custom display block is not ported
- `crates/mc-core/src/entity_nbt.rs:1075` - a map in an item frame is not ported
- `crates/mc-core/src/entity_nbt.rs:1185` - saving a riding player (the Riding compound) is not ported
- `crates/mc-core/src/entity_nbt.rs:1311` - a sleeping player's data is not ported
- `crates/mc-core/src/world/entities.rs:356` - ticking lightning bolts is not ported
- `crates/mc-core/src/world/entities.rs:563` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/entities.rs:590` - a falling block landing in a moving piston block is not ported
- `crates/mc-core/src/world/entities.rs:592` - falling block {} landing not ported
- `crates/mc-core/src/world/entities.rs:663` - step sounds / onSteppedOn not ported
- `crates/mc-core/src/world/entities.rs:665` - a non-living entity but an item touching a nether portal is not ported
- `crates/mc-core/src/world/entities.rs:1108` - collision box of block {id} (bounds from updateShape state) not ported
- `crates/mc-core/src/world/entities.rs:1110` - collision box of block {other} ({}) not ported

### Items: enchanting, anvil, potions, maps, eggs, brewing (39)

- `crates/mc-core/src/anvil.rs:117` - ClassCastException: a StoredEnchantments tag that is not a list is not ported
- `crates/mc-core/src/anvil.rs:129` - ClassCastException: an ench tag that is not a list is not ported
- `crates/mc-core/src/anvil.rs:135` - ClassCastException: an enchantment that is not a compound is not ported
- `crates/mc-core/src/anvil.rs:139` - an enchantment tag of another type is not ported
- `crates/mc-core/src/anvil.rs:304` - renaming an item to the name of an item (its own default name?) is not ported
- `crates/mc-core/src/enchant.rs:88` - enchantment {id} is not ported
- `crates/mc-core/src/enchant.rs:127` - enchantment {id} is not ported
- `crates/mc-core/src/enchant.rs:143` - enchantment {id} is not ported
- `crates/mc-core/src/enchant.rs:231` - WeightedPicker returned null: not ported
- `crates/mc-core/src/enchant.rs:271` - ClassCastException: an ench tag that is not a list is not ported
- `crates/mc-core/src/enchant.rs:287` - ClassCastException: a StoredEnchantments tag that is not a list is not ported
- `crates/mc-core/src/enchant.rs:291` - ClassCastException: a stored enchantment that is not a compound is not ported
- `crates/mc-core/src/enchant.rs:295` - a stored enchantment tag of another type is not ported
- `crates/mc-core/src/potion.rs:374` - the potion colour of the status effect {id} is not ported
- `crates/mc-core/src/world/anvil.rs:70` - an anvil or a falling block on a player wearing a helmet is not ported
- `crates/mc-core/src/world/anvil.rs:77` - an anvil or a falling block on a mob wearing a helmet is not ported
- `crates/mc-core/src/world/anvil.rs:95` - an anvil or a falling block on a {other:?} is not ported
- `crates/mc-core/src/world/anvil.rs:112` - an anvil or a falling block on a vehicle is not ported
- `crates/mc-core/src/world/anvil.rs:113` - an anvil or a falling block on a bat is not ported
- `crates/mc-core/src/world/brewing.rs:173` - adventure-mode placement is not ported
- `crates/mc-core/src/world/brewing.rs:190` - glass bottles in creative mode are not ported
- `crates/mc-core/src/world/maps.rs:154` - a map of the Nether is not ported
- `crates/mc-core/src/world/maps.rs:198` - a map of another size than 128 x 128 is not ported
- `crates/mc-core/src/world/maps.rs:203` - a map with another number of colours is not ported
- `crates/mc-core/src/world/maps.rs:248` - a map without data outside the Overworld is not ported
- `crates/mc-core/src/world/maps.rs:267` - an empty map used in creative mode is not ported
- `crates/mc-core/src/world/maps.rs:268` - a map made outside the Overworld is not ported
- `crates/mc-core/src/world/maps.rs:425` - a map outside the Overworld is not ported
- `crates/mc-core/src/world/maps.rs:455` - a map over an unloaded chunk is not ported
- `crates/mc-core/src/world/potions.rs:25` - custom potion effects are not ported
- `crates/mc-core/src/world/potions.rs:34` - a creative player's splash potion is not ported
- `crates/mc-core/src/world/potions.rs:116` - a potion thrown by something other than a player or a mob is not ported
- `crates/mc-core/src/world/potions.rs:130` - a potion hitting a bat is not ported
- `crates/mc-core/src/world/potions.rs:144` - a potion hitting a bat is not ported
- `crates/mc-core/src/world/spawn_eggs.rs:27` - a named spawn egg is not ported
- `crates/mc-core/src/world/spawn_eggs.rs:42` - adventure-mode placement is not ported
- `crates/mc-core/src/world/spawn_eggs.rs:45` - a named spawn egg is not ported
- `crates/mc-core/src/world/spawn_eggs.rs:83` - spawning entity {id} from an egg is not ported
- `crates/mc-core/src/world/trade.rs:300` - a trader that left the world is not ported

### Menus, crafting and inventory (7)

- `crates/mc-core/src/block_logic.rs:93` - canSurvive of block {other} not ported yet
- `crates/mc-core/src/block_logic.rs:144` - canBePlaced of block {other} not ported yet
- `crates/mc-core/src/inventory.rs:31` - comparing item tags is not ported
- `crates/mc-core/src/menu.rs:300` - crafting {}: not ported
- `crates/mc-core/src/menu.rs:595` - a button click in a menu that is not the enchanting table is not ported
- `crates/mc-core/src/menu.rs:785` - recipe remainders are not ported
- `crates/mc-core/src/menu.rs:1134` - dragging over the enchanting table's slot and others is not ported

### Server: networking, commands, dimensions and menus (48)

- `crates/mc-server/src/bin/mc_serve.rs:22` - the {other} world type is not ported
- `crates/mc-server/src/chat.rs:180` - target selectors in commands are not ported
- `crates/mc-server/src/chat.rs:196` - target selectors in commands are not ported
- `crates/mc-server/src/chat.rs:255` - the usage of /{canon} for /help is not ported
- `crates/mc-server/src/dimension.rs:32` - a dead player changing dimension is not ported
- `crates/mc-server/src/dimension.rs:33` - a player eating or sleeping in a portal is not ported
- `crates/mc-server/src/dimension.rs:34` - a player with a menu open changing dimension is not ported
- `crates/mc-server/src/dimension.rs:58` - entering the End from the Nether is not ported
- `crates/mc-server/src/dimension.rs:59` - a dead player changing dimension is not ported
- `crates/mc-server/src/dimension.rs:60` - a player eating or sleeping in an end portal is not ported
- `crates/mc-server/src/dimension.rs:61` - a player with a menu open changing dimension is not ported
- `crates/mc-server/src/dimension.rs:90` - changing dimension from {from} to {to} is not ported
- `crates/mc-server/src/dimension.rs:263` - changing dimension from {from} to {to} is not ported
- `crates/mc-server/src/dimension.rs:264` - a dead entity changing dimension is not ported
- `crates/mc-server/src/dimension.rs:266` - a dead mob changing dimension is not ported
- `crates/mc-server/src/handler.rs:90` - an end portal entered from water is not ported
- `crates/mc-server/src/handler.rs:486` - the {ch} plugin channel is not ported
- `crates/mc-server/src/handler.rs:536` - handling packet {other} is not ported
- `crates/mc-server/src/interact.rs:239` - creative mining is not ported
- `crates/mc-server/src/interact.rs:504` - throwing with a menu open is not ported
- `crates/mc-server/src/interact.rs:514` - throwing an eye with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:525` - throwing with a menu open is not ported
- `crates/mc-server/src/interact.rs:534` - using a glass bottle with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:543` - using a bucket with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:551` - using a carrot on a stick with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:559` - using a spawn egg with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:568` - using an empty map with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:577` - using a boat with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:589` - equipping armour with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:593` - using item {id} is not ported
- `crates/mc-server/src/interact.rs:600` - using an item with a menu open is not ported
- `crates/mc-server/src/interact.rs:654` - creative placement is not ported
- `crates/mc-server/src/interact.rs:697` - the build-too-high message is not ported
- `crates/mc-server/src/lib.rs:466` - a player leaving while riding is not ported
- `crates/mc-server/src/menu_net.rs:406` - opening a brewing stand menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:409` - a named brewing stand menu is not ported
- `crates/mc-server/src/menu_net.rs:504` - a named dispenser menu is not ported
- `crates/mc-server/src/menu_net.rs:507` - a named hopper menu is not ported
- `crates/mc-server/src/menu_net.rs:512` - opening a dispenser or hopper menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:546` - opening a trade menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:549` - a trader that left the world is not ported
- `crates/mc-server/src/menu_net.rs:612` - a horse menu over a chest that does not fit the animal is not ported
- `crates/mc-server/src/menu_net.rs:613` - the menu of a zombie or skeleton horse is not ported
- `crates/mc-server/src/menu_net.rs:621` - a horse that left the world is not ported
- `crates/mc-server/src/menu_net.rs:731` - opening an enchanting table menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:798` - opening a beacon menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:837` - a non-ASCII item name is not ported
- `crates/mc-server/src/menu_net.rs:853` - opening an anvil menu over an open menu is not ported

### Client rendering and GUI (14)

- `crates/client/src/block_entity_render.rs:162` - a chest with metadata 0 (ChestBlock.updateState while rendering) is not ported
- `crates/client/src/block_entity_render.rs:337` - a player skull with a name (its skin download) is not ported
- `crates/client/src/block_renderer/special2.rs:627` - a comparator as a repeater's side input is not ported
- `crates/client/src/container_screens/beacon.rs:53` - the icon of status effect {effect} is not ported
- `crates/client/src/container_screens/beacon.rs:66` - the name of status effect {effect} is not ported
- `crates/client/src/equipment_render.rs:183` - a mob skull helmet is not ported
- `crates/client/src/font.rs:358` - wrapping text with formatting codes is not ported
- `crates/client/src/game.rs:2225` - a named furnace menu is not ported
- `crates/client/src/game.rs:2236` - a named dispenser menu is not ported
- `crates/client/src/game.rs:2251` - a named brewing stand menu is not ported
- `crates/client/src/game.rs:2273` - a named hopper menu is not ported
- `crates/client/src/item_render.rs:870` - renderAsItem for render type {t} is not ported
- `crates/client/src/map_render.rs:31` - ArrayIndexOutOfBoundsException: the map colour {v} is not ported
- `crates/client/src/scene_entities.rs:168` - scene entity kind {k} is not ported

