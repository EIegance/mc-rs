# What still panics as "not ported"

Generated 2026-10-12 by grep over `crates/mc-core/src`, `crates/mc-server/src` and `crates/client/src` (test code and comments skipped). Read-only: no builds or tests were run, so every reachability claim below comes from reading the code and the reference decompile (`reference/src/server/net/minecraft/block/`), and the hit-time estimates are judgement from 1.6.4 survival play. Check any slice against the oracle before relying on it.

Counts: **151 panic sites** whose message says not ported / not yet / not implemented (`panic!`, `assert!`, `expect`, `NotPorted`). Unlabelled invariant panics (`ClassCastException`, `unreachable!`, the tracker's "taken out of the world") are not counted. The 10 client GUI notes that are not panics are listed at the end.

| Group | Sites |
|---|---|
| Blocks (use, placement, mining, drops, callbacks) | 18 |
| Items and item use | 7 |
| Entities and mobs (collision, touch, falls, spawning) | 24 |
| Mob AI | 15 |
| World gen and population | 2 |
| Redstone (pistons, redstone use) | 7 |
| Menus and containers | 19 |
| Player (sleep, creative, server interaction) | 10 |
| Combat and damage | 31 |
| NBT and saves | 10 |
| Networking (server) | 4 |
| Client rendering and GUI | 1 |
| Other (weather, server start-up) | 3 |

In progress and excluded from the top 15: **D132** (armour damage and equipping) and **D133** (natural monster spawning: zombies, skeletons, creepers, spiders, slimes, endermen, witches). Their sites are tagged in the full list.

## Gating lists and what they exclude

- `world/mining.rs` `OVERRIDING` (20 classes, 29 ids): `props()` panics on mining start, mine and after-mined. Covers leaves (18), tall grass and double plants (31), dead bush (32), note block (25), piston head (34), TNT (46), all ten stair ids, doors (64, 71), redstone ore (73, 74), snow layer (78), ice (79), cake (92), repeaters and comparators (93, 94, 149, 150 by name), trapdoor (96), infested stone (97), vine (106), dragon egg (122), tripwire (132), skull (144).
- `world/mining.rs` `USABLE` (33 classes): `block_use` falls through to `panic!` for any class without its own arm. Panics today for stairs (10 ids), fence (85, 113), piston base (29, 33), daylight sensor (151), TNT (46), redstone ore (73, 74), anvil (145), beacon (138), brewing stand (117), cauldron (118), command block (137), enchanting table (116), ender chest (130), moving block (36). The reference shows several of these return false (stairs delegate to a base block that never overrides `use`; piston base returns false; the daylight sensor has no override; fence `use` attaches leads, which is false with no leashed mobs, and leashes are not ported). TNT with flint and redstone ore glow do need code.
- `world/mining.rs` `PLACEABLE` (8 classes): `block_item_use_on` rejects 142 of the 163 registered ids below 256 (every class not in the list: planks, logs, leaves, torches, stairs, slabs, wool, doors, beds, chests, ...). It also rejects every non-block item (`block >= 256` falls to the same panic), so flint and steel, hoes, buckets, seeds and bone meal panic on a block (server). The client does not hit this: `Stack::of` uses `World::can_place_id` and `catch_unwind` shows "Not ported".
- `world/mining.rs` `use_not_ported` (air use, items >= 256): a whitelist of 81 ids. Any other non-food item panics on right-click air, 67 ids in all (listed in the table row for slice 3). Some of them do nothing on air in vanilla (redstone dust, coal, iron ingot, doors, minecarts, compass, clock, ...). Real unported uses are buckets, fishing rod, ender pearl, potions, books, maps, eggs, snowballs, firework rockets.
- `world/mining.rs` `FOODS` (20 entries): mushroom stew (282), golden apple (322) and milk (335) are missing, so using them panics. Foods with an effect roll (raw chicken 365 at 30%, rotten flesh 367 at 80%, spider eye 375 at 100%, poisonous potato 394 at 60%) panic when the roll succeeds (`mining.rs:795`).
- `world.rs` `REMOVABLE` and `PLACEABLE` (both 153 ids, identical): ids 90, 95, 108 (stone brick stairs), 116, 117, 119, 130, 137, 138, 144, 145 are missing, so `set_block` panics ("block callbacks not ported yet", `world.rs:1285`). The client cannot place stone brick stairs for this reason.
- `world/drops.rs` arms (139 match arms): registered ids with no arm: 25, 36, 46, 84 (jukebox), 90, 95, 107 (fence gate), 116, 117, 118, 119, 120, 122, 130, 137, 138, 144, 145, 146 (trapped chest), 147, 148, 151, 154 (hopper), 158 (dropper). Mining any of them panics in `drop_items` (`drops.rs:165`).
- `world/entities.rs` `collision_box` (`DEFAULT_COLLISION`, 75 ids, plus explicit arms): ids with no collision box: 64, 71 (doors), 96 (trapdoor), 117, 118, 120, 127 (cocoa), 144, 145 (anvil, `panic`), 151 (daylight sensor, `panic`). `get_collisions` calls this for every block the moving box covers, so a player who walks into a closed door panics. The plants, rails, torches, panes, fences, stairs, hoppers and chests are handled elsewhere (`collision_shape`, `get_collisions`, or the null list).
- `world/drops.rs`, `world/mining.rs` and `world/random_ticks.rs`: scheduled ticks go through `liquid.rs` `tick_block`. Plates, buttons and tripwires have their own tick functions there, so the `random_ticks.rs` asserts for them are not reached by scheduled ticks.
- `world/spawner.rs` `spawn_entries`: `Monster` panics (D133). Creature entries come from `populate::creature_entries`, which covers every overworld biome id 0 to 22, so it cannot panic. Ambient gives bats, water creatures give squid (none on mushroom islands).
- `world/spawner.rs` `natural_spawn_one`: accepts Pig, Cow, Sheep, Chicken, Squid and Bat. Anything else panics, so **Wolf** (forests and taigas, biomes 4, 5, 18, 19), **EntityHorse** (plains, biome 1) and **MushroomCow** (mushroom islands, 14, 15) panic when picked. `do_mob_spawning` and `spawn_animals` are on by default (`world.rs:513-515`), and the client calls `tick_server` (`client/game.rs:807`) under `catch_unwind` (`game.rs:804`), so the client abandons that tick each time.
- `world/mobs.rs` `population_spawn`: accepts Sheep, Pig, Chicken and Cow. The server sets `populate_entities = true` (`mc-server/src/lib.rs:590`), so chunk generation in forests, plains and mushroom islands panics on the same three kinds. The client leaves it false.
- `world/entities.rs` `get_collisions` and `storage.rs:73`: saved chunk entities are stripped before `Chunk::load_nbt` (which refuses chunks with entities, `chunk.rs:809`), so vanilla saves with animals do not hit `EntitiesNotPorted` at load. Entity kinds that `read_entity` does not list are a separate question (not checked).
- `world/combat.rs` lines 147 to 208 (an item used on a mob): leads, dyes, curing a zombie villager, spawn eggs, riding a pig and an item used on a bat panic. Right-clicking a cow, pig, sheep or chicken with an empty hand is handled.
- Client: `client/game.rs:1162-1260` (use and placement) and `:804` (world tick) use `catch_unwind` and show "Not ported: ..." instead of exiting. The server has no such guard (`mc_serve` stops on panic).

## Top 15 next slices

Ranked by how soon a survival player hits the panic, then by how many sites one slice removes. Slices 1 to 5 are first-hour survival blockers; 6 to 8 are minutes-level or multiplayer; 9 to 15 are hour-level.

| # | Slice (scope) | Sites removed | Hit when | Files |
|---|---|---|---|---|
| 1 | Mining hooks for the 29 `OVERRIDING` ids (leaves, tall grass, dead bush, stairs, doors, trapdoor, cake, note, TNT, ice, snow layer, vine, redstone ore, tripwire, skull, dragon egg, piston head, infested stone, repeater, comparator). Most of these are Block defaults in the reference; check each class's overrides. | `mining.rs:38` (one site, 29 ids, reached from start, mine and after-mined) | Minutes: the first tree | `crates/mc-core/src/world/mining.rs`, `world/drops.rs` (arms for 25, 46, 84, 107, 122, 144) |
| 2 | Block placement parity: `block_item_use_on` accepts the 153 ids `World::can_place_id` already accepts on the client, not the 8 classes. | `mining.rs:365` (142 ids rejected) | Minutes: first planks, log, torch, stairs on the server | `world/mining.rs` (PLACEABLE, block_item_use_on), `mc-server/src/interact.rs:496-505`, `world.rs:859` |
| 3 | Item use on air and on blocks: list the items that do nothing (redstone dust, coal, ingots, diamond, arrow, compass, clock, doors, minecarts, saddle, painting, bed, repeater, comparator, discs, pumpkin and melon seeds on air); then port the real ones in order: flint and steel and hoes on blocks, buckets, fishing rod, mushroom stew, golden apple, milk, ender pearl, books. | `interact.rs:444` (67 air ids), plus `mining.rs:365` for non-block ids (flint and steel, hoes, buckets, seeds, bone meal, dyes) | Minutes: server stops on right-click air with an unlisted item | `world/mining.rs` (use_not_ported, FOODS, block_item_use_on), `mc-server/src/interact.rs:443-456, 496-505`, `world/items.rs` |
| 4 | Natural and chunk-population spawning of wolves (forest, taiga), horses (plains) and mooshrooms (mushroom islands). `creature_entries` already lists them; the three entity kinds (AI, NBT, spawn) are the work. | `spawner.rs:218`, `mobs.rs:1545` (two sites, each fires many times per minute in forests on the client) | Minutes: entering forest or plains | `world/spawner.rs`, `world/mobs.rs` (population_spawn, new_animal), `populate.rs`, `entity_nbt.rs` |
| 5 | Block-use gate: return nothing for the classes whose reference `use()` returns false (stairs, fence without leashes, piston base, daylight sensor, TNT without flint). Then port the ones that act: TNT with flint (ignite), redstone ore glow (`interact`, then super). | `mining.rs:314` (18 ids: stairs x10, fence x2, piston x2, daylight 1, TNT 1, redstone ore x2) | Minutes: right-clicking a fence or stairs | `world/mining.rs` (USABLE, block_use), `world/redstone_io.rs`, `world/redstone.rs:1493` (TNT ignite) |
| 6 | Chicken eggs: egg laying (`lay_egg_cooldown` reaches 0), the egg item, chick hatching. Then thrown egg and snowball tracking and their save (after slice 3 lets players throw). | `mobs.rs:1723`, `tracker.rs:889`, `entity_nbt.rs:48, 477`, `projectiles.rs:136` (five sites) | 5 to 10 minutes after a chicken spawns | `world/mobs.rs` (chicken tick), `world/projectiles.rs`, `mc-server/src/tracker.rs`, `entity_nbt.rs` |
| 7 | Food effects: potion effects for raw chicken (30% hunger), rotten flesh, spider eye, poisonous potato, and `ActiveEffects` in NBT. | `mining.rs:795`, `entity_nbt.rs:344` (two sites) | Minutes: eating raw chicken | `world/mining.rs`, `entity_nbt.rs`, a new effects module |
| 8 | Multiplayer player actions: the Q drop (needs item entities; drops are currently recorded in `dropped_items`) and the non-op reply to `/` chat. | `interact.rs:349`, `chat.rs:80` (two sites) | Multiplayer, minutes | `mc-server/src/interact.rs`, `mc-server/src/chat.rs`, `mc-core/src/world/items.rs` |
| 9 | Walk-on blocks: the redstone ore glow when a mob or player stands on it (`mobs.rs:946`, the same code path for players), and farmland trampling on landing (mobs and players). | `mobs.rs:946`, `mobs.rs:879`, `hazards.rs:231` (three sites) | First hour: mining and the first farm | `world/mobs.rs`, `world/hazards.rs`, `world/redstone_io.rs` |
| 10 | Doors and trapdoors: collision boxes (state-dependent for doors 64 and 71, trapdoor 96), door item placement (324, 330), and door neighbour updates for the placed blocks. | `entities.rs:926` (64, 71, 96), `mining.rs:365` (324, 330) | First hour: villages, any door | `world/entities.rs` (collision_box), `world/redstone_io.rs` (door_use), `world/village_blocks.rs`, `world/mining.rs` |
| 11 | Collision boxes and drops for the remaining blocks: brewing stand 117, cauldron 118, cocoa 127, end portal frame 120, skull 144, anvil 145 and daylight sensor 151 (collision); drops for fence gate 107, trapped chest 146, hopper 154, dropper 158, jukebox 84, enchanting table 116, anvil 145, weighted plates 147 and 148, ender chest 130. | `entities.rs:924, 926`, `drops.rs:165` (about 19 ids) | Hours | `world/entities.rs` (collision_box), `world/drops.rs`, `world/block_entities.rs` |
| 12 | Right-click menus of the USABLE blocks: enchanting table 116, anvil 145, brewing stand 117, beacon 138, ender chest 130, cauldron 118 (command block 137 is op-only). | `mining.rs:314` (seven ids) | Hours | `world/mining.rs` (block_use), `mc-server/src/menu_net.rs`, `mc-server/src/interact.rs`, `crates/client/src/game.rs` (container opening) |
| 13 | Lightning: the strike's fire at difficulty 2 and up, and the bolt's entity tick (the strike list is pushed, then asserted empty). | `tick.rs:169`, `entities.rs:303` (two sites) | First hour: the first thunderstorm | `world/tick.rs`, `world/entities.rs`, `world/fire.rs` |
| 14 | Player-on-player combat: attack, knockback, the hit timer, arrows from players, death messages with a player attacker. | `combat.rs:77`, `hazards.rs:80, 190`, `projectiles.rs:384` (four sites) | First multiplayer fight | `world/combat.rs`, `world/hazards.rs`, `world/projectiles.rs` |
| 15 | Enchanted items and item NBT: enchanted tools, the enchanted bow, and stack equality with tags (stacking, hoppers, menus, merging). | `mining.rs:74, 131`, `inventory.rs:31`, `menu.rs:132`, `hoppers.rs:304`, `items.rs:338`, `projectiles.rs:516, 551` (eight sites) | Hours: enchanting table and dungeon loot | `world/mining.rs`, `inventory.rs`, `menu.rs`, `world/hoppers.rs`, `world/items.rs`, `world/projectiles.rs` |

Not in the top 15: crafting results (`menu.rs:219`: fireworks, dyeing leather armour, map copy and upscale) and recipe remainders (`menu.rs:322`), which are hours. Sword blocking (`mining.rs:630`) is currently unreachable because only food and the bow set `item_in_use`.

## BLOCKER: reachable at world load or in the first minute of play

These panic in normal play. Tier 1 is minutes; tier 2 is the first hour; load-time and multiplayer are listed last.

Tier 1, minutes (server stops; the client shows "Not ported" where it is caught):
- `world/mining.rs:38` - mining leaves, tall grass, stairs, doors (client: block stays, note shown).
- `world/mining.rs:365` - placing planks, logs, torches, stairs (client can place, no crash).
- `mc-server/src/interact.rs:444` - right-click air with an unlisted item (coal, ingots, redstone dust, arrow, bucket, compass, clock).
- `world/mining.rs:314` - right-click stairs, fence, piston, TNT, redstone ore.
- `world/spawner.rs:218` - natural spawn of wolves (forest), horses (plains), mooshrooms (mushroom islands); the client abandons the tick each time.
- `world/mobs.rs:1545` - server chunk population of wolves, horses, mooshrooms.
- `world/mobs.rs:1723` - a chicken's first egg (5 to 10 minutes).
- `world/mining.rs:795` - eating raw chicken (30%).

Tier 2, first hour:
- `world/mobs.rs:946` - standing on redstone ore (players as well as mobs).
- `world/mobs.rs:879`, `world/hazards.rs:231` - landing on farmland.
- `world/entities.rs:926` - walking into a closed door or trapdoor (villages).
- `world/tick.rs:169`, `world/entities.rs:303` - a thunderstorm lightning strike.

Multiplayer:
- `mc-server/src/chat.rs:80` - any chat line starting with `/`.
- `mc-server/src/interact.rs:349` - the Q drop.
- `world/combat.rs:77`, `world/hazards.rs:80` - the first player-on-player hit or kill.

Load time:
- `mc-server/src/bin/mc_serve.rs:22` - `--world-type` flat on the server.
- `entity_nbt.rs:725` - loading a save made while the player was in bed.

Checked and not blockers: the chunk entity refusal at load (storage strips entities first), `achievement_id`'s fallback (`menu_net.rs:56`; `achievement()` only produces names it maps), and the sword-blocking panic (unreachable as above).

## Full list by group

Each line is `file:line - message`. Tags: BLOCKER tiers as above, "in progress" for D132 and D133, and the reason where it differs.


### Blocks (18)

- `crates/mc-core/src/block_logic.rs:93` - canSurvive of block {other} not ported yet
- `crates/mc-core/src/block_logic.rs:144` - canBePlaced of block {other} not ported yet
- `crates/mc-core/src/world.rs:1285` - block callbacks not ported yet (replacing {old} with {id})
- `crates/mc-core/src/world.rs:1406` - snow golem creation not ported yet
- `crates/mc-core/src/world.rs:1410` - iron golem creation not ported yet
- `crates/mc-core/src/world/drops.rs:165` - dropItems of block {other} not ported yet
- `crates/mc-core/src/world/fire.rs:64` - a nether portal would be created: portals are not ported yet
- `crates/mc-core/src/world/liquid.rs:171` - neighborChanged of block {other} not ported yet
- `crates/mc-core/src/world/liquid.rs:309` - tick of block {other} not ported yet
- `crates/mc-core/src/world/mining.rs:38` - mining a {} is not ported  **BLOCKER (minutes: first tree, leaves/tall grass/stairs/doors)**
- `crates/mc-core/src/world/mining.rs:314` - using a {} is not ported  **BLOCKER (minutes: right-click stairs, fence, piston, TNT, redstone ore)**
- `crates/mc-core/src/world/mining.rs:365` - placing item {block} is not ported  **BLOCKER (minutes: server stops on placing planks, logs, torches, stairs)**
- `crates/mc-core/src/world/mining.rs:386` - adventure-mode placement is not ported
- `crates/mc-core/src/world/random_ticks.rs:148` - triggered tripwire tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:150` - pressed plate tick (entities) not ported yet
- `crates/mc-core/src/world/random_ticks.rs:151` - pressed weighted plate tick not ported yet
- `crates/mc-core/src/world/random_ticks.rs:153` - pressed button tick not ported yet
- `crates/mc-core/src/world/signs.rs:49` - adventure-mode placement is not ported

### Items and item use (7)

- `crates/mc-core/src/inventory.rs:31` - comparing item tags is not ported
- `crates/mc-core/src/world/hoppers.rs:456` - dispensing an enchanted flint and steel is not ported
- `crates/mc-core/src/world/hoppers.rs:486` - dispensing item {} is not ported
- `crates/mc-core/src/world/items.rs:338` - merging item stacks with NBT (NbtCompound.equals) is not ported
- `crates/mc-core/src/world/mining.rs:74` - enchanted tools are not ported
- `crates/mc-core/src/world/mining.rs:131` - damaging an enchanted item is not ported
- `crates/mc-core/src/world/mining.rs:795` - status effects (eating food {effect}) are not ported  **BLOCKER (minutes: raw chicken, 30% hunger effect)**

### Entities and mobs (24)

- `crates/mc-core/src/world/combat.rs:155` - using an item on a bat is not ported
- `crates/mc-core/src/world/combat.rs:160` - leads and name tags on mobs are not ported
- `crates/mc-core/src/world/combat.rs:188` - dyeing a sheep is not ported
- `crates/mc-core/src/world/combat.rs:189` - curing a zombie villager is not ported
- `crates/mc-core/src/world/combat.rs:207` - riding a pig is not ported
- `crates/mc-core/src/world/combat.rs:208` - spawn eggs on mobs are not ported
- `crates/mc-core/src/world/entities.rs:296` - a spawner with a player in range (spawning near players) is not ported  **hours (dungeon spawners near players)**
- `crates/mc-core/src/world/entities.rs:303` - ticking lightning bolts is not ported  **BLOCKER (hour 1: thunderstorm strike, any difficulty)**
- `crates/mc-core/src/world/entities.rs:368` - a beacon's tick (pyramid scan, effects) is not ported
- `crates/mc-core/src/world/entities.rs:370` - a brewing stand's tick with an ingredient is not ported
- `crates/mc-core/src/world/entities.rs:486` - a falling block landing in a moving piston block is not ported
- `crates/mc-core/src/world/entities.rs:488` - falling block {} landing (anvil) not ported
- `crates/mc-core/src/world/entities.rs:545` - step sounds / onSteppedOn not ported
- `crates/mc-core/src/world/entities.rs:924` - collision box of block {id} (bounds from updateShape state) not ported  **BLOCKER (hours: anvil, daylight sensor boxes)**
- `crates/mc-core/src/world/entities.rs:926` - collision box of block {other} ({}) not ported  **BLOCKER (hour 1: walking into a closed door or trapdoor)**
- `crates/mc-core/src/world/entities.rs:1245` - an entity touching block {id} (onEntityCollision) is not ported
- `crates/mc-core/src/world/mobs.rs:127` - a mob's equipment with tags is not ported
- `crates/mc-core/src/world/mobs.rs:129` - a mob's equipment with attribute modifiers is not ported
- `crates/mc-core/src/world/mobs.rs:417` - killing a spider is not ported  **in progress D133 (spiders)**
- `crates/mc-core/src/world/mobs.rs:879` - a living entity falling on farmland (trampling) is not ported  **BLOCKER (hour 1: mob landing on farmland)**
- `crates/mc-core/src/world/mobs.rs:946` - stepping on redstone ore is not ported  **BLOCKER (hour 1: standing on redstone ore, players too)**
- `crates/mc-core/src/world/mobs.rs:1723` - a chicken laying an egg is not ported  **BLOCKER (5-10 min: a chicken's first egg)**
- `crates/mc-core/src/world/spawner.rs:67` - natural spawning of monsters is not ported  **in progress D133 (monsters)**
- `crates/mc-core/src/world/spawner.rs:218` - natural spawning of {other} entities is not ported  **BLOCKER (minutes: wolves in forest, horses on plains)**

### Mob AI (15)

- `crates/mc-core/src/world/ai.rs:261` - doors in path finding are not ported
- `crates/mc-core/src/world/ai.rs:389` - path finding reaching an unloaded chunk is not ported
- `crates/mc-core/src/world/mobs.rs:1026` - bodyMovement without a mob is not ported
- `crates/mc-core/src/world/mobs.rs:1116` - a mob's movement control is not ported
- `crates/mc-core/src/world/mobs.rs:1119` - a mob's look control (looking at a target) is not ported
- `crates/mc-core/src/world/mobs.rs:1524` - a skeleton changing its weapon while its goals run is not ported
- `crates/mc-core/src/world/mobs.rs:1882` - a fleeing mob's speed bonus ending is not ported
- `crates/mc-core/src/world/mobs.rs:2062` - a mate that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2121` - a zombie / skeleton attacking with an item in hand (swing, enchantments) is not ported  **in progress D133 (monsters with items)**
- `crates/mc-core/src/world/mobs.rs:2127` - a ranged attack's target that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2162` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2200` - the target of a creeper that left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2224` - a goal following a player who left the world is not ported
- `crates/mc-core/src/world/mobs.rs:2443` - a zombie breaking a door is not ported  **in progress D133 (zombie doors, hard difficulty)**
- `crates/mc-core/src/world/mobs.rs:2446` - a zombie breaking a door is not ported  **in progress D133 (zombie doors, hard difficulty)**

### World gen and population (2)

- `crates/mc-core/src/populate.rs:122` - creature spawn entries of biome {other} not ported
- `crates/mc-core/src/world/mobs.rs:1545` - the population of {other} entities is not ported  **BLOCKER (minutes, server: chunk population picks wolves/horses/mooshrooms)**

### Redstone (7)

- `crates/mc-core/src/world/pistons.rs:105` - Block.doEvent of block {other} not ported yet
- `crates/mc-core/src/world/pistons.rs:409` - an entity hurt or put out while a piston moves it is not ported
- `crates/mc-core/src/world/pistons.rs:477` - block entity of block {id} not ported yet
- `crates/mc-core/src/world/pistons.rs:584` - removing a block entity while block entities tick is not ported
- `crates/mc-core/src/world/redstone.rs:222` - signal of block {id} (a redstone signal source) not ported yet
- `crates/mc-core/src/world/redstone.rs:1074` - jukebox analog signal not ported ({other:?})
- `crates/mc-core/src/world/redstone_io.rs:29` - use of block {other} is not ported

### Menus and containers (19)

- `crates/client/src/game.rs:1278` - a named furnace menu is not ported
- `crates/client/src/game.rs:1289` - a named dispenser menu is not ported
- `crates/client/src/game.rs:1299` - a named hopper menu is not ported
- `crates/mc-core/src/menu.rs:132` - comparing item tags is not ported
- `crates/mc-core/src/menu.rs:219` - crafting {}: not ported
- `crates/mc-core/src/menu.rs:322` - recipe remainders are not ported
- `crates/mc-core/src/world/block_entities.rs:39` - setting a block entity while block entities tick is not ported
- `crates/mc-core/src/world/block_entities.rs:130` - a container's stack with tags scattering is not ported
- `crates/mc-core/src/world/chests.rs:210` - a chest with chests on several sides (nested DoubleInventory) is not ported
- `crates/mc-core/src/world/hoppers.rs:163` - a brewing stand as a hopper's inventory is not ported
- `crates/mc-core/src/world/hoppers.rs:304` - comparing item tags (matchesNbt) is not ported
- `crates/mc-core/src/world/hoppers.rs:374` - a brewing stand as a hopper's inventory is not ported
- `crates/mc-core/src/world/hoppers.rs:505` - a dropper facing {f} (ArrayIndexOutOfBoundsException) is not ported
- `crates/mc-core/src/world/hoppers.rs:672` - a hopper facing {facing} (ArrayIndexOutOfBoundsException) is not ported
- `crates/mc-core/src/world/mining.rs:295` - a {} over {other:?} is not ported
- `crates/mc-core/src/world/mining.rs:303` - a hopper over {other:?} is not ported
- `crates/mc-server/src/menu_net.rs:323` - a named dispenser menu is not ported
- `crates/mc-server/src/menu_net.rs:326` - a named hopper menu is not ported
- `crates/mc-server/src/menu_net.rs:331` - opening a dispenser or hopper menu over an open menu is not ported

### Player (10)

- `crates/mc-core/src/world/beds.rs:94` - adventure-mode placement is not ported
- `crates/mc-core/src/world/beds.rs:196` - using a bed outside the overworld is not ported
- `crates/mc-core/src/world/beds.rs:225` - sleeping outside the overworld is not ported
- `crates/mc-core/src/world/players.rs:227` - equipment with tags is not ported
- `crates/mc-server/src/interact.rs:216` - creative mining is not ported
- `crates/mc-server/src/interact.rs:349` - dropping items is not ported  **BLOCKER (multiplayer: Q drop)**
- `crates/mc-server/src/interact.rs:444` - using item {id} is not ported  **BLOCKER (minutes: server stops on right-click air with an unlisted item)**
- `crates/mc-server/src/interact.rs:451` - using an item with a menu open is not ported
- `crates/mc-server/src/interact.rs:487` - creative placement is not ported
- `crates/mc-server/src/interact.rs:521` - the build-too-high message is not ported

### Combat and damage (31)

- `crates/mc-core/src/world/combat.rs:36` - an attack damage modifier of operation {} is not ported
- `crates/mc-core/src/world/combat.rs:52` - a player attacking a {:?} is not ported  **in progress D133 (spiders)**
- `crates/mc-core/src/world/combat.rs:63` - zombie reinforcements are not ported  **in progress D133 (zombie reinforcements)**
- `crates/mc-core/src/world/combat.rs:77` - a player attacking a player is not ported  **BLOCKER (multiplayer: first player-on-player hit)**
- `crates/mc-core/src/world/combat.rs:265` - a {kind:?} attacking is not ported  **in progress D133 (monster attacks)**
- `crates/mc-core/src/world/combat.rs:267` - a monster attacking something but a player is not ported  **in progress D133 (monster attacks)**
- `crates/mc-core/src/world/combat.rs:273` - a burning zombie setting its target on fire is not ported  **in progress D133 (burning zombie)**
- `crates/mc-core/src/world/explosion.rs:140` - an explosion's block set with tree bins (identity-hash order) is not ported
- `crates/mc-core/src/world/explosion.rs:183` - a nether star in an explosion is not ported
- `crates/mc-core/src/world/explosion.rs:213` - an explosion hurting a mob but a creeper is not ported  **in progress D133 (creepers)**
- `crates/mc-core/src/world/explosion.rs:554` - ray tracing through block {other} ({}) is not ported
- `crates/mc-core/src/world/hazards.rs:44` - the death message of damage source {name} is not ported
- `crates/mc-core/src/world/hazards.rs:67` - the fall location {other} is not ported
- `crates/mc-core/src/world/hazards.rs:76` - a named mob killing a player is not ported
- `crates/mc-core/src/world/hazards.rs:80` - a player killing a player is not ported  **BLOCKER (multiplayer: player kills player)**
- `crates/mc-core/src/world/hazards.rs:81` - an attacker of that kind is not ported: {:?}
- `crates/mc-core/src/world/hazards.rs:190` - a player killed by a player (experience of the attacker's hit) is not ported
- `crates/mc-core/src/world/hazards.rs:231` - a player falling on farmland (trampling) is not ported  **BLOCKER (hour 1: player landing on farmland)**
- `crates/mc-core/src/world/mining.rs:630` - a player blocking with a sword when hit is not ported  **unreachable today (no sword use sets item_in_use); D132 area**
- `crates/mc-core/src/world/mining.rs:633` - a player with armour being hit (armour reduction and wear) is not ported  **in progress D132 (armour worn when hit)**
- `crates/mc-core/src/world/projectiles.rs:132` - a throwable entering a nether portal is not ported
- `crates/mc-core/src/world/projectiles.rs:136` - an egg hatching chickens (mobs) is not ported
- `crates/mc-core/src/world/projectiles.rs:274` - a burning arrow hitting an entity is not ported
- `crates/mc-core/src/world/projectiles.rs:312` - an arrow hitting block {} (onEntityCollision) is not ported
- `crates/mc-core/src/world/projectiles.rs:377` - an arrow whose shooter is gone is not ported
- `crates/mc-core/src/world/projectiles.rs:379` - an arrow without a shooter hitting a living entity is not ported
- `crates/mc-core/src/world/projectiles.rs:384` - an arrow shot by a player hitting a player is not ported
- `crates/mc-core/src/world/projectiles.rs:393` - an arrow hitting a monster is not ported  **in progress D133 (arrows hitting monsters)**
- `crates/mc-core/src/world/projectiles.rs:516` - a skeleton with an enchanted bow is not ported
- `crates/mc-core/src/world/projectiles.rs:543` - releasing an item that left its slot is not ported
- `crates/mc-core/src/world/projectiles.rs:551` - an enchanted bow is not ported

### NBT and saves (10)

- `crates/mc-core/src/entity_nbt.rs:48` - saving an egg is not ported
- `crates/mc-core/src/entity_nbt.rs:332` - a knockback resistance is not ported
- `crates/mc-core/src/entity_nbt.rs:344` - status effects are not ported
- `crates/mc-core/src/entity_nbt.rs:380` - a leashed mob is not ported
- `crates/mc-core/src/entity_nbt.rs:428` - a falling block with block entity data is not ported
- `crates/mc-core/src/entity_nbt.rs:477` - a thrown entity with an owner is not ported
- `crates/mc-core/src/entity_nbt.rs:530` - baby and villager zombies are not ported
- `crates/mc-core/src/entity_nbt.rs:533` - a converting zombie is not ported
- `crates/mc-core/src/entity_nbt.rs:539` - wither skeletons are not ported
- `crates/mc-core/src/entity_nbt.rs:725` - a sleeping player's data is not ported  **BLOCKER (load: a save made while the player was in bed)**

### Networking (server) (4)

- `crates/mc-server/src/chat.rs:80` - commands are not ported  **BLOCKER (multiplayer: any chat line starting with /)**
- `crates/mc-server/src/handler.rs:317` - the {ch} plugin channel is not ported
- `crates/mc-server/src/handler.rs:362` - handling packet {other} is not ported
- `crates/mc-server/src/tracker.rs:889` - tracking thrown entities is not ported

### Client rendering and GUI (1)

- `crates/client/src/item_render.rs:789` - renderAsItem for render type {t} is not ported

### Other (3)

- `crates/mc-core/src/world/tick.rs:169` - lightning setting fire (difficulty >= 2) is not ported  **BLOCKER (hour 1: thunderstorm strike, difficulty 2 and up)**
- `crates/mc-core/src/world/tick.rs:186` - rain filling a cauldron is not ported yet
- `crates/mc-server/src/bin/mc_serve.rs:22` - the {other} world type is not ported  **BLOCKER (load: --world-type flat on the server)**

### Client GUI notes (not panics, 10)

- `crates/client/src/game.rs:2036` - achievements screen (MessageScreen note, no panic)
- `crates/client/src/game.rs:2037` - statistics screen (MessageScreen note, no panic)
- `crates/client/src/game.rs:2038` - open to LAN (MessageScreen note, no panic)
- `crates/client/src/multiplayer.rs:113` - joining a server (MessageScreen note: the Rust client cannot join servers)
- `crates/client/src/multiplayer.rs:234` - pinging servers (note text, no panic)
- `crates/client/src/options_screens.rs:88` - resource packs (MessageScreen note, no panic)
- `crates/client/src/title.rs:316` - Minecraft Realms (MessageScreen note, no panic)
- `crates/client/src/worlds.rs:530` - superflat customisation (MessageScreen note; superflat world not generated)
- `crates/client/src/death.rs:80` - delete world on death screen (MessageScreen note, no panic)
- `crates/client/src/widgets.rs:221` - clipboard copy/paste (silent: does nothing, no panic)
