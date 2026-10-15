# What still panics as "not ported"

Updated after D196 and D197 (2026-10-14): 19 rows closed (beacon jump boost, farmland, beds outside the overworld, scattered stacks with tags, skull owners, nested double chests, named spawn eggs, fire protection, thorns on a mob victim and from arrows, a nether star in a blast, a named stack in a mob's hand, a renamed weapon), five rows were added for the new guards, two stale rows were dropped (a player attacking a player, D183; sleeping while riding, D196), and the line numbers of the older rows below were left as listed; the total is now **282 rows** (mc-core 224, mc-server 43, client 15). The earlier refresh of 2026-10-14 (298 sites) was a grep over `crates/mc-core/src`, `crates/mc-server/src` and `crates/client/src` (test code and comment lines skipped), after D183 to D194 (PvP, dye, leads, explosions, block use, mining, enchanted tools, placement, creative mode, helmets). Total: **298 sites** whose message says not ported, not yet or not implemented: mc-core 240, mc-server 43, client 15. The 2026-10-13 header said 338 by a broader count (it also counted `expect` messages and multi-line panics), so the totals are not directly comparable. Per row: 272 old rows kept (line numbers refreshed where the code moved), 66 deleted (site gone), 26 added.

Rates are judgement from 1.6.4 survival and multiplayer play, from reading the code only (no builds or tests run). Check any slice against the oracle before relying on it.

## Class counts (before and after)

| Class | 2026-10-13 | 2026-10-14 |
|---|---|---|
| Top-40 rows, REACHABLE / FALLBACK / GONE | 28 / 11 / 1 | folded into the tables below |
| Tagged rows in the full list, REACHABLE / FALLBACK / GONE | 17 / 8 / 0 | 17 / 18 / 0 after D196 and D197 |
| Table rows below, REACHABLE / FALLBACK / GONE / PORTED | 7 / 3 / 1 / 4 (of 15) | 3 / 3 / 1 / 4 (of 11) after D196 and D197 |

The 2026-10-13 top-40 section is folded in: its surviving rows are in the table and the full list. Rows whose site is gone were deleted, not reclassified.

## Table: most likely to be hit

Deleted this refresh: PvP melee and PvP arrow (`combat.rs:112`, `projectiles.rs:603`), a PvP death (`hazards.rs:102`), a riding player disconnect (`lib.rs:466`, no site left), dye and lead on a mob (`combat.rs:271`, `combat.rs:221`, PORTED), a mob killed by a blast (`explosion.rs:302`, PORTED), stairs and other right-click block classes (`mining.rs:603`, PORTED).

| # | Site (file:line) | What panics | Likely rate in survival / multiplayer | class |
|---|---|---|---|---|
| 1 | `crates/mc-core/src/world/spawner.rs:274` | natural spawn of an unlisted kind (wolf, horse and mushroom cow are ported at `spawner.rs:253-255`) | minutes | FALLBACK |
| 2 | `crates/mc-core/src/world/mobs.rs:2079` (was 2065) | population of an unlisted entity kind; the cited arm now succeeds, this residual arm is the only one left | minutes | GONE (cited arm now succeeds) |
| 3 | `crates/mc-core/src/world/combat.rs:122` | a renamed weapon hitting a player (PvP) | minutes (multiplayer) | PORTED (D196) |
| 4 | `crates/mc-core/src/world/projectiles.rs:819` | an enchanted bow stopping use | minutes | REACHABLE (new) |
| 5 | `crates/mc-core/src/world/drops.rs:187` (was 178) | dropItems of a block class with no drop arm (hopper, dropper, stained glass, jukebox, ...) | minutes | REACHABLE |
| 6 | `crates/mc-core/src/world/beacon.rs:100` | a beacon's jump boost | minutes to hours (once a beacon is built) | PORTED (D196) |
| 7 | `crates/mc-core/src/world/mining.rs:1439` (was 1305) | placing a block item with no arm in `block_item_use_on` (non-block items are ported) | minutes | REACHABLE |
| 8 | `crates/mc-core/src/world/hazards.rs:327` (was 312) and `crates/mc-core/src/world/mobs.rs:1070` (was 1061) | a player or mob falling onto farmland | hours (farming) | PORTED (D196) |
| 9 | `crates/mc-core/src/world/vehicles.rs:1013` (was 1012) | placing a minecart item other than the plain minecart | hours | FALLBACK |
| 10 | `crates/mc-core/src/world/combat.rs:442` (was 416) | a monster attacking a kind outside its list | hours | FALLBACK |
| 11 | `crates/mc-core/src/world/explosion.rs:749` (was 736) | an explosion ray through a block class with no arm | minutes | PORTED (D184) |

## Top 10 REACHABLE, most likely to be hit first

1. `drops.rs:187` - now only unreachable ids (air, the moving piston) fall through; every other registered block has a drop arm (hopper, dropper, jukebox, fence gate, enchanting table, trapped chest, weighted plates, daylight sensor were verified by `oracle_mineodd`). **PORTED**
2. `hazards.rs:327` - a player falling onto farmland (minutes, farming). **PORTED (D196)**
3. `beacon.rs:100` - a beacon's jump boost (minutes to hours). **PORTED (D196)**
4. `combat.rs:122` - a renamed weapon hitting a player (minutes, multiplayer). **PORTED (D196)**
5. `projectiles.rs:819` - an enchanted bow stopping use (minutes).
6. `mining.rs:1439` - placing a block item with no arm. **PORTED (D221)**: all 163 registered block ids place (`oracle_placeall`).
7. `mobs.rs:1070` - a mob falling onto farmland (hours). **PORTED (D196)**
8. `client/src/game.rs` (~3019, 3030, 3045, 3067) - the SANDBOX's menu of a named furnace, dispenser, brewing stand or hopper. The server side (naming on placement, menu title) was ported in D193 (`oracle_namedcont`); only the client sandbox panics.
9. `mc-server/src/interact.rs:356` - mining a block another player removed (hours, multiplayer).
10. `mc-server/src/menu_net.rs:614` - the menu of a zombie or skeleton horse (hours).

## Full list by subsystem

Rows are `crates/<path>:<line>` with the current line. Tags are kept from the 2026-10-13 list where the row still matches. New rows are classified from the code around them; `(not traced)` marks a class taken from the message alone.

### Blocks, mining, placement and world ticks (22)

- `crates/mc-core/src/world.rs:1641` - block callbacks for a block outside REMOVABLE or PLACEABLE are not ported **[FALLBACK]**
- `crates/mc-core/src/world.rs:1726` - an end portal block placed outside the overworld by anything but the dragon is not ported **[FALLBACK]**
- `crates/mc-core/src/world/beds.rs:223` - sleeping outside the overworld is not ported **[REACHABLE]**
- `crates/mc-core/src/world/block_entities.rs:39` - setting a block entity while block entities tick is not ported **[FALLBACK]**
- `crates/mc-core/src/world/drops.rs:187` - dropItems of block {other} not ported yet **[REACHABLE]**
- `crates/mc-core/src/world/items.rs:46` - an item entering the End is not ported **[REACHABLE]**
- `crates/mc-core/src/world/liquid.rs:172` - neighborChanged of block {other} not ported yet **[REACHABLE]**
- `crates/mc-core/src/world/liquid.rs:318` - tick of block {other} not ported yet **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:299` - mining a TripwireBlock without its player is not ported (beforeMinedByPlayer reads the held item) **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:612` - a {} over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:650` - a hopper over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:663` - a beacon over {other:?} is not ported **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:671` - a hopper over a block entity of another type (defensive) **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:686` - a beacon over a block entity of another type (defensive) **[FALLBACK]**
- `crates/mc-core/src/world/mining.rs:1439` - placing a block item with no arm in block_item_use_on is not ported **[REACHABLE]**
- `crates/mc-core/src/world/random_ticks.rs:152` - triggered tripwire tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:154` - pressed plate tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:155` - pressed weighted plate tick not ported yet
- `crates/mc-core/src/world/random_ticks.rs:157` - pressed button tick not ported yet
- `crates/mc-core/src/world/reinforce.rs:75` - a reinforcement added in an unloaded chunk is not ported
- `crates/mc-core/src/world/tools.rs:56` - water evaporating in the Nether is not ported

### Redstone, pistons, dispensers and hoppers (16)

- `crates/mc-core/src/world/dispense.rs:102` - a splash potion with custom effects is not ported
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
- `crates/mc-core/src/world/redstone.rs:226` - signal of block {id} (a redstone signal source) not ported yet
- `crates/mc-core/src/world/redstone.rs:1078` - jukebox analog signal not ported ({other:?})
- `crates/mc-core/src/world/redstone_io.rs:29` - use of block {other} is not ported

### Mob AI, spawning and special mobs (53)

- `crates/mc-core/src/populate.rs:122` - creature spawn entries of biome {other} not ported
- `crates/mc-core/src/world/dragon.rs:230` - the ender dragon hurting a mob is not ported
- `crates/mc-core/src/world/dragon.rs:240` - an ender dragon whose target left the world is not ported
- `crates/mc-core/src/world/dragon.rs:551` - fire aspect is not ported
- `crates/mc-core/src/world/dragon.rs:597` - a saddle used on the ender dragon is not ported
- `crates/mc-core/src/world/golems.rs:61` - an attacker of a village that left the world before the village noticed is not ported
- `crates/mc-core/src/world/golems.rs:222` - a mob hurting {other:?} is not ported
- `crates/mc-core/src/world/golems.rs:286` - a mob hurting a {other:?} is not ported
- `crates/mc-core/src/world/golems.rs:382` - a golem that left the world while a villager follows it is not ported
- `crates/mc-core/src/world/mob_spawner.rs:83` - a spawner of {kind_name} is not ported
- `crates/mc-core/src/world/mob_spawner.rs:160` - Riding is not ported
- `crates/mc-core/src/world/mob_spawner.rs:174` - a spawner entry that does not read back is not ported
- `crates/mc-core/src/world/mobs.rs:111` - a bat changing dimension is not ported
- `crates/mc-core/src/world/mobs.rs:633` - the fall of a ridden mob (the rider takes it too) is not ported
- `crates/mc-core/src/world/mobs.rs:1177` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/mobs.rs:1250` - bodyMovement without a mob is not ported
- `crates/mc-core/src/world/mobs.rs:1340` - a mob's movement control is not ported
- `crates/mc-core/src/world/mobs.rs:1343` - a mob's look control (looking at a target) is not ported
- `crates/mc-core/src/world/mobs.rs:2055` - a skeleton changing its weapon while its goals run is not ported
- `crates/mc-core/src/world/mobs.rs:2079` - the population of {other} entities is not ported
- `crates/mc-core/src/world/mobs.rs:2750` - a mate that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2837` - a ranged attack's target that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2878` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2938` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2962` - a goal following a player who left the world is not ported
- `crates/mc-core/src/world/mobs.rs:3336` - a goal following a player who left the world is not ported
- `crates/mc-core/src/world/monsters.rs:125` - an enchantment entry that is not a compound is not ported
- `crates/mc-core/src/world/monsters.rs:129` - an enchantment tag of another type is not ported
- `crates/mc-core/src/world/monsters.rs:680` - a spider jockey initialized before its spider is added is not ported
- `crates/mc-core/src/world/monsters.rs:714` - initializing a {other:?} is not ported
- `crates/mc-core/src/world/monsters.rs:726` - a skeleton turning into a wither skeleton after its first tick is not ported
- `crates/mc-core/src/world/nether_mobs.rs:526` - a fireball whose shooter is gone is not ported
- `crates/mc-core/src/world/nether_mobs.rs:529` - a fireball without a shooter hitting something is not ported
- `crates/mc-core/src/world/nether_mobs.rs:557` - a fireball hurting {other:?} is not ported
- `crates/mc-core/src/world/nether_mobs.rs:571` - the look vector of {other:?} is not ported
- `crates/mc-core/src/world/nether_mobs.rs:601` - fire aspect is not ported
- `crates/mc-core/src/world/ocelot.rs:137` - an ocelot hurting a {:?} is not ported
- `crates/mc-core/src/world/ocelot.rs:147` - an ocelot hurting {other:?} is not ported
- `crates/mc-core/src/world/old_ai.rs:130` - the old AI's findTarget of a {other:?} is not ported
- `crates/mc-core/src/world/old_ai.rs:220` - a fleeing mob's speed bonus ending is not ported
- `crates/mc-core/src/world/old_ai.rs:587` - an enderman's walk target that left the world (a creeper that exploded) is not ported **[REACHABLE]**
- `crates/mc-core/src/world/pets.rs:119` - a wolf attacking a horse ({:?}) is not ported
- `crates/mc-core/src/world/pets.rs:122` - a wolf joining a fight between players is not ported
- `crates/mc-core/src/world/pets.rs:141` - wolf food points for an unlisted item (defensive; callers pass listed food) **[FALLBACK]**
- `crates/mc-core/src/world/pets.rs:153` - a wolf biting {other:?} is not ported
- `crates/mc-core/src/world/pets.rs:290` - the entity a pet goal follows left the world: not ported
- `crates/mc-core/src/world/pets.rs:438` - an owner that left the world is not ported
- `crates/mc-core/src/world/siege.rs:63` - the siege's zombies (VillageSiege.spawnZombies) are not ported: findSpawnPos never returns a position
- `crates/mc-core/src/world/silverfish.rs:55` - a silverfish made in an unloaded chunk is not ported
- `crates/mc-core/src/world/spawner.rs:274` - natural spawning of {other} entities is not ported
- `crates/mc-core/src/world/villagers.rs:518` - a mate that left the world is not ported
- `crates/mc-core/src/world/villagers.rs:564` - a mate that left the world is not ported
- `crates/mc-core/src/world/witch.rs:122` - a witch attacking {other:?} is not ported

### Combat, damage, projectiles and effects (45)

- `crates/mc-core/src/world/combat.rs:63` - fire aspect is not ported
- `crates/mc-core/src/world/combat.rs:236` - using an item on a bat is not ported
- `crates/mc-core/src/world/combat.rs:319` - spawn eggs on mobs are not ported
- `crates/mc-core/src/world/combat.rs:381` - a mob kind outside the listed set in the shear path is not ported (defensive; caller not traced) **[FALLBACK]**
- `crates/mc-core/src/world/combat.rs:390` - fire aspect on a mob's weapon is not ported
- `crates/mc-core/src/world/combat.rs:426` - a cave spider poisoning a mob is not ported
- `crates/mc-core/src/world/combat.rs:429` - knockback and fire aspect on a mob's weapon hitting a mob are not ported
- `crates/mc-core/src/world/combat.rs:442` - a monster attacking {other:?} is not ported
- `crates/mc-core/src/world/combat.rs:445` - a burning zombie setting its target on fire is not ported
- `crates/mc-core/src/world/combat.rs:458` - an attack damage modifier of operation {} is not ported
- `crates/mc-core/src/world/combat.rs:539` - thorns on a mob hurt by another mob is not ported
- `crates/mc-core/src/world/effects.rs:208` - the attribute modifier of the status effect {id} is not ported
- `crates/mc-core/src/world/effects.rs:237` - the attribute modifier of the status effect {id} is not ported
- `crates/mc-core/src/world/effects.rs:382` - the status effect {id} acting is not ported
- `crates/mc-core/src/world/effects.rs:456` - the status effect {} acting is not ported
- `crates/mc-core/src/world/explosion.rs:50` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/explosion.rs:181` - an explosion's block set with tree bins (identity-hash order) is not ported
- `crates/mc-core/src/world/explosion.rs:247` - an explosion credited to a player who left is not ported
- `crates/mc-core/src/world/explosion.rs:749` - ray tracing through block {other} ({}) is not ported (now only the moving piston block; D184)
- `crates/mc-core/src/world/hazards.rs:68` - the death message of damage source {name} is not ported
- `crates/mc-core/src/world/hazards.rs:91` - the fall location {other} is not ported
- `crates/mc-core/src/world/hazards.rs:119` - an attacker of an unlisted kind in a death message is not ported **[FALLBACK]**
- `crates/mc-core/src/world/hazards.rs:176` - a player changing dimension outside the server's tick is not ported
- `crates/mc-core/src/world/orbs.rs:14` - an experience orb changing dimension is not ported
- `crates/mc-core/src/world/orbs.rs:64` - an experience orb entering the End is not ported
- `crates/mc-core/src/world/projectiles.rs:147` - a throwable entering a nether portal is not ported
- `crates/mc-core/src/world/projectiles.rs:284` - a throwable whose thrower is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:300` - a dispensed throwable hitting a {:?} is not ported
- `crates/mc-core/src/world/projectiles.rs:387` - an ender pearl whose thrower is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:505` - a burning arrow hitting an entity is not ported
- `crates/mc-core/src/world/projectiles.rs:549` - an arrow shot by a player hitting a player is not ported
- `crates/mc-core/src/world/projectiles.rs:586` - an arrow touching a nether portal is not ported
- `crates/mc-core/src/world/projectiles.rs:587` - an arrow touching an end portal block is not ported
- `crates/mc-core/src/world/projectiles.rs:619` - an arrow whose shooter is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:621` - an arrow without a shooter hitting a living entity is not ported
- `crates/mc-core/src/world/projectiles.rs:669` - a creative player's arrow hitting a minecart is not ported
- `crates/mc-core/src/world/projectiles.rs:673` - a creative player's arrow hitting a boat is not ported
- `crates/mc-core/src/world/projectiles.rs:709` - an arrow hitting its own shooter in thorns armour is not ported
- `crates/mc-core/src/world/projectiles.rs:732` - thorns damage to an arrow's shooter that is not a player or a path mob is not ported
- `crates/mc-core/src/world/projectiles.rs:835` - a skeleton with a punch or flame bow is not ported (power is ported, D197)
- `crates/mc-core/src/world/projectiles.rs:811` - releasing an item that left its slot is not ported
- `crates/mc-core/src/world/projectiles.rs:819` - an enchanted bow stopping use is not ported **[REACHABLE]**

- `crates/mc-core/src/world/protection.rs:78` - an enchantment id outside 0..255 (ArrayIndexOutOfBoundsException) is not ported
- `crates/mc-core/src/world/protection.rs:91` - the static EnchantmentHelper.RANDOM unpinned while a protection enchantment is worn (live play seeds it) **[FALLBACK]**
### Vehicles, boats, riding and horses (30)

- `crates/mc-core/src/world/boats.rs:26` - a boat changing dimension is not ported
- `crates/mc-core/src/world/boats.rs:61` - a burning boat is not ported
- `crates/mc-core/src/world/boats.rs:62` - a boat in lava is not ported
- `crates/mc-core/src/world/boats.rs:153` - a boat meeting {other:?} is not ported
- `crates/mc-core/src/world/boats.rs:197` - a boat breaking a lily pad is not ported
- `crates/mc-core/src/world/horse_ride.rs:53` - a mob rider thrown off a horse is not ported
- `crates/mc-core/src/world/horse_ride.rs:77` - that rider of a horse is not ported
- `crates/mc-core/src/world/horse_ride.rs:112` - a jump boost on a ridden horse is not ported
- `crates/mc-core/src/world/horses.rs:120` - a bred foal looking for its parent is not ported
- `crates/mc-core/src/world/horses.rs:183` - a mob rider taking a horse's fall damage is not ported
- `crates/mc-core/src/world/horses.rs:277` - spawn eggs on horses are not ported
- `crates/mc-core/src/world/leash.rs:257` - a leash holder without a UUID is not ported **[FALLBACK]**
- `crates/mc-core/src/world/leash.rs:349` - a leashed horse eating hay is not ported (not traced) **[REACHABLE]**
- `crates/mc-core/src/world/lightning.rs:167` - a lightning bolt striking a part of an ender dragon is not ported
- `crates/mc-core/src/world/lightning.rs:215` - fire resistance on a mob (or, at :224, a bat) struck by lightning is not ported
- `crates/mc-core/src/world/lightning.rs:242` - a lightning bolt striking {other:?} (a boat, a minecart, an arrow ...: only players, mobs, items and experience orbs are ported) is not ported **[FALLBACK]**
- `crates/mc-core/src/world/lightning.rs:157` - a lightning bolt in lava is not ported
- `crates/mc-core/src/world/pig_ride.rs:37` - a pig ridden by something but a player is not ported
- `crates/mc-core/src/world/vehicles.rs:113` - riding {:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:177` - dismounting from a vehicle that is not in the world is not ported
- `crates/mc-core/src/world/vehicles.rs:240` - a mob riding that entity is not ported
- `crates/mc-core/src/world/vehicles.rs:320` - riding that entity is not ported
- `crates/mc-core/src/world/vehicles.rs:388` - the minecart kilometre achievement is not ported
- `crates/mc-core/src/world/vehicles.rs:494` - a ridden minecart landing from a fall is not ported
- `crates/mc-core/src/world/vehicles.rs:501` - a minecart meeting {other:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:701` - a minecart changing dimension is not ported
- `crates/mc-core/src/world/vehicles.rs:726` - a minecart meeting {hz:?} is not ported
- `crates/mc-core/src/world/vehicles.rs:840` - a mob rider of a destroyed vehicle is not ported
- `crates/mc-core/src/world/vehicles.rs:851` - a named minecart is not ported
- `crates/mc-core/src/world/vehicles.rs:953` - a minecart variant outside the known set (message text says a mob boarding; not traced) **[FALLBACK]**
- `crates/mc-core/src/world/vehicles.rs:988` - opening a chest minecart is not ported
- `crates/mc-core/src/world/vehicles.rs:991` - minecart variant {} is not ported
- `crates/mc-core/src/world/vehicles.rs:1013` - the minecart item {other} is not ported
- `crates/mc-core/src/world/vehicles.rs:1017` - a named minecart item is not ported

### Entities and NBT (18)

- `crates/mc-core/src/entity.rs:1781` - an attribute with more than 12 modifiers is not ported
- `crates/mc-core/src/entity_nbt.rs:91` - minecart variant {v} is not ported
- `crates/mc-core/src/entity_nbt.rs:584` - a knockback resistance is not ported
- `crates/mc-core/src/entity_nbt.rs:586` - a knockback resistance modifier of operation 1 or 2 is not ported
- `crates/mc-core/src/entity_nbt.rs:623` - a status effect with id {id} is not ported
- `crates/mc-core/src/entity_nbt.rs:674` - an entity riding another (a Riding compound written by the original jar) is not ported **[REACHABLE]**
- `crates/mc-core/src/entity_nbt.rs:714` - a falling block with block entity data is not ported **[FALLBACK]**
- `crates/mc-core/src/entity_nbt.rs:924` - a villager's offers with an unregistered item are not ported
- `crates/mc-core/src/entity_nbt.rs:1064` - a minecart with a custom display block (a command-set tile) is not ported **[FALLBACK]**
- `crates/mc-core/src/entity_nbt.rs:1105` - a map in an item frame is not ported
- `crates/mc-core/src/entity_nbt.rs:1340` - a sleeping player's data is not ported
- `crates/mc-core/src/world/entities.rs:575` - an entity but an item or an experience orb touching an end portal block is not ported
- `crates/mc-core/src/world/entities.rs:602` - a falling block landing in a moving piston block is not ported
- `crates/mc-core/src/world/entities.rs:604` - falling block {} landing not ported
- `crates/mc-core/src/world/entities.rs:675` - step sounds / onSteppedOn not ported
- `crates/mc-core/src/world/entities.rs:677` - a non-living entity but an item touching a nether portal is not ported
- `crates/mc-core/src/world/entities.rs:1128` - collision box of block {other} ({}) not ported

### Items: enchanting, anvil, potions, maps, eggs, brewing (33)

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
- `crates/mc-core/src/world/item_use.rs:106` - SkullBlock.trySpawn (building a wither) is not ported **[REACHABLE]**
- `crates/mc-core/src/world/maps.rs:154` - a map of the Nether is not ported
- `crates/mc-core/src/world/maps.rs:198` - width is not ported
- `crates/mc-core/src/world/maps.rs:203` - a map with another number of colours is not ported
- `crates/mc-core/src/world/maps.rs:248` - a map without data outside the Overworld is not ported
- `crates/mc-core/src/world/maps.rs:267` - a map made outside the Overworld is not ported is not ported
- `crates/mc-core/src/world/maps.rs:434` - a map outside the Overworld is not ported
- `crates/mc-core/src/world/maps.rs:464` - a map over an unloaded chunk is not ported
- `crates/mc-core/src/world/potions.rs:25` - CustomPotionEffects is not ported
- `crates/mc-core/src/world/potions.rs:119` - a potion thrown by something other than a player or a mob is not ported
- `crates/mc-core/src/world/potions.rs:133` - a potion hitting a bat is not ported
- `crates/mc-core/src/world/potions.rs:147` - a potion hitting a bat is not ported
- `crates/mc-core/src/world/spawn_eggs.rs:81` - spawning entity {id} from an egg is not ported
- `crates/mc-core/src/world/trade.rs:300` - a trader that left the world is not ported

### Menus, crafting and inventory (7)

- `crates/mc-core/src/block_logic.rs:93` - canSurvive of block {other} not ported yet
- `crates/mc-core/src/block_logic.rs:144` - canBePlaced of block {other} not ported yet
- `crates/mc-core/src/inventory.rs:31` - comparing item tags is not ported
- `crates/mc-core/src/menu.rs:303` - crafting {}: not ported
- `crates/mc-core/src/menu.rs:605` - a button click in a menu that is not the enchanting table is not ported
- `crates/mc-core/src/menu.rs:795` - recipe remainders are not ported
- `crates/mc-core/src/menu.rs:1144` - dragging over the enchanting table's slot and others is not ported

### Server: networking, commands, dimensions and menus (43)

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
- `crates/mc-server/src/handler.rs:95` - an end portal entered from water is not ported
- `crates/mc-server/src/handler.rs:491` - the {ch} plugin channel is not ported
- `crates/mc-server/src/handler.rs:541` - handling packet {other} is not ported
- `crates/mc-server/src/interact.rs:356` - mining a block that startMining removed (NullPointerException path) is not ported **[REACHABLE]**
- `crates/mc-server/src/interact.rs:542` - throwing with a menu open is not ported
- `crates/mc-server/src/interact.rs:552` - throwing an eye with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:563` - throwing with a menu open is not ported
- `crates/mc-server/src/interact.rs:572` - using a glass bottle with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:581` - using a bucket with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:589` - equipping armour with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:597` - using a spawn egg with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:606` - using an empty map with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:615` - using a boat with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:627` - using a carrot on a stick with a menu open or an item in use is not ported
- `crates/mc-server/src/interact.rs:631` - using item {id} is not ported
- `crates/mc-server/src/interact.rs:638` - using an item with a menu open is not ported
- `crates/mc-server/src/interact.rs:739` - the build-too-high message is not ported
- `crates/mc-server/src/menu_net.rs:406` - opening a brewing stand menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:513` - opening a dispenser or hopper menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:547` - opening a trade menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:550` - a trader that left the world is not ported
- `crates/mc-server/src/menu_net.rs:613` - the menu of a zombie or skeleton horse is not ported
- `crates/mc-server/src/menu_net.rs:614` - the menu of a zombie or skeleton horse is not ported **[REACHABLE]**
- `crates/mc-server/src/menu_net.rs:622` - a horse that left the world is not ported
- `crates/mc-server/src/menu_net.rs:744` - opening an enchanting table menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:811` - opening a beacon menu over an open menu is not ported
- `crates/mc-server/src/menu_net.rs:850` - a non-ASCII item name is not ported
- `crates/mc-server/src/menu_net.rs:866` - opening an anvil menu over an open menu is not ported

### Client rendering and GUI (15)

- `crates/client/src/block_entity_render.rs:162` - a chest with metadata 0 (ChestBlock.updateState while rendering) is not ported
- `crates/client/src/block_entity_render.rs:337` - a player skull with a name (its skin download) is not ported
- `crates/client/src/block_renderer/special2.rs:627` - a comparator as a repeater's side input is not ported
- `crates/client/src/container_screens/beacon.rs:53` - the icon of status effect {effect} is not ported
- `crates/client/src/container_screens/beacon.rs:66` - the name of status effect {effect} is not ported
- `crates/client/src/equipment_render.rs:183` - a mob skull helmet is not ported
- `crates/client/src/font.rs:358` - wrapping text with formatting codes is not ported
- `crates/client/src/game.rs:2504` - a named furnace menu is not ported **[REACHABLE]**
- `crates/client/src/game.rs:2515` - a named dispenser menu is not ported **[REACHABLE]**
- `crates/client/src/game.rs:2530` - a named brewing stand menu is not ported **[REACHABLE]**
- `crates/client/src/game.rs:2552` - a named hopper menu is not ported **[REACHABLE]**
- `crates/client/src/game/usage.rs:41` - using an item with no arm in the client dispatch is not ported **[REACHABLE]**
- `crates/client/src/item_render.rs:870` - renderAsItem for render type {t} is not ported
- `crates/client/src/map_render.rs:31` - ArrayIndexOutOfBoundsException: the map colour {v} is not ported
- `crates/client/src/scene_entities.rs:168` - scene entity kind {k} is not ported


### Scoreboard (D22x)

- `crates/mc-core/src/scoreboard.rs:215,535` - creating an objective / team whose name exists (a Java `IllegalArgumentException`; the commands check first)
- `crates/mc-core/src/scoreboard.rs:317,324,331` - changing a read-only (`health`) score (an `IllegalStateException`; the commands refuse it first)
- `crates/mc-core/src/scoreboard.rs:636` - removing a member from a team it is not on
- `crates/mc-core/src/scoreboard.rs:721,726,733,764` - a corrupt `scoreboard.dat` (unknown criterion, score of an unknown objective, non-compound or non-string entries)
- `crates/mc-core/src/world/sb.rs:93` - a team check for an attacking player that is out of the entity map (teams exist) **[FALLBACK]**
- `crates/mc-core/src/world/sb.rs:101` - a kill count for a killer that is out of the entity map (kill objectives exist) **[FALLBACK]**
- Closed: `/scoreboard` no longer answers "not ported"; a wolf taking its owner's side in a fight between players (`pets.rs`) is ported.
- Still unported: `/spreadplayers` (uses teams).
