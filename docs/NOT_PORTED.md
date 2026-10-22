# Not-ported sites (generated; do not edit by hand)

Made by `python -I tools/scripts/np_triage.py --write-not-ported`: it scans `crates/**/*.rs` for every panic, assert, expect, `todo!` or `unimplemented!` whose message says "not ported" (comments excluded). A site listed in `tools/scripts/np_kept.txt` is **D (kept)**: the panic stays on purpose, because no play input reaches it or vanilla throws too; the reason and the note that proved it are in the table below. Every other game-path site is **open** (effort `D?` on an open site: the message reads as defensive, but no note proved it yet). Harness sites (`crates/*/tests`) and client / diagnostic text are not counted.

`python -I tools/scripts/np_triage.py --check` (run by verify.py) fails when a game-path site is neither kept nor a row here, or a row / allowlist entry no longer matches the source. It matches file and message, not line numbers, so regenerate after a change: `--write-not-ported`. Full detail (effort guesses, vanilla names): docs/reports/np-triage.md.

Counts: 163 game-path sites, 16 open, 147 D (kept).

| area | open | D (kept) | total |
|---|---|---|---|
| items | 5 | 28 | 33 |
| mobs | 0 | 23 | 23 |
| combat | 0 | 20 | 20 |
| blocks | 0 | 17 | 17 |
| projectiles | 0 | 12 | 12 |
| vehicles | 0 | 10 | 10 |
| redstone | 0 | 8 | 8 |
| spawning | 1 | 5 | 6 |
| entities | 1 | 3 | 4 |
| server/commands | 0 | 4 | 4 |
| server/dimension | 0 | 4 | 4 |
| server/menu_net | 0 | 4 | 4 |
| server/interact | 0 | 3 | 3 |
| core/flat | 2 | 0 | 2 |
| core/mod | 2 | 0 | 2 |
| server/handler | 0 | 2 | 2 |
| core/item_attrs | 0 | 1 | 1 |
| core/java_math | 1 | 0 | 1 |
| core/packets | 1 | 0 | 1 |
| core/stronghold | 1 | 0 | 1 |
| server/host | 1 | 0 | 1 |
| server/integrated | 0 | 1 | 1 |
| server/lib | 1 | 0 | 1 |
| server/netio | 0 | 1 | 1 |
| server/tracker | 0 | 1 | 1 |

## Open (16)

| site | kind | effort | message | fn |
|---|---|---|---|---|
| `crates/mc-core/src/flat.rs:78` | guard | S1 | Integer.parseInt of a string with non-ASCII digits is not ported | java_parse_int |
| `crates/mc-core/src/flat.rs:111` | guard | S1 | Double.parseDouble of a hexadecimal literal is not ported | java_parse_double |
| `crates/mc-core/src/structure/mod.rs:653` | guard | S1 | Skipping Piece with id {id}: a piece without a class is not ported (vanilla keeps a null in the list) | from_nbt |
| `crates/mc-core/src/structure/mod.rs:771` | guard | S1 | Skipping Structure with id {id}: a start without a class is not ported | from_nbt |
| `crates/mc-core/src/structure/stronghold.rs:247` | arm | S1 | a RightTurn piece is not ported (the original never creates one: RightTurn.of is LeftTurn.of) | from_nbt |
| `crates/mc-core/src/world/entities.rs:1110` | guard | S1 | a piston-moved entity of a kind with no portal path (falling block, arrow, ...) touching a nether portal is not ported | move_entity_ex |
| `crates/mc-core/src/world/maps.rs:120` | guard | D? | ArrayIndexOutOfBoundsException: an empty map packet (SavedMapData.update) is not ported | update |
| `crates/mc-core/src/world/maps.rs:122` | guard | D? | ArrayIndexOutOfBoundsException: a map colour run without its column and row (SavedMapData.update) is not ported | update |
| `crates/mc-core/src/world/maps.rs:127` | guard | D? | ArrayIndexOutOfBoundsException: the map colour {at} (SavedMapData.update) is not ported | update |
| `crates/mc-core/src/world/maps.rs:141` | guard | D? | ArrayIndexOutOfBoundsException: a map scale packet without the scale (SavedMapData.update) is not ported | update |
| `crates/mc-core/src/world/maps.rs:362` | guard | D? | FilledMapItem.onResult of a map the client has no data of (NullPointerException) is not ported | map_on_result |
| `crates/mc-core/src/world/mob_spawner.rs:227` | guard | S1 | a spawner of a bat is not ported (SPWN2: its spawn draws two world-random steps fewer than the original) | spawner_tick |
| `crates/mc-jvm/src/java_math.rs:114` | guard | S1 | Math.pow with a base other than 2.0 is not ported | pow |
| `crates/mc-net/src/packets.rs:281` | guard | S1 | a synced id outside 0..31 is not ported | put |
| `crates/mc-server/src/host.rs:103` | diag | M | {}: level.dat has version {} (the Anvil format is 19133). The original converts such a world when it loads it; that is not ported. | open_impl |
| `crates/mc-server/src/lib.rs:1150` | guard | S1 | a respawn of a removed player is not ported | handle_on_departed |

## D (kept) (147): the panic stays

| site | message | reason | note |
|---|---|---|---|
| `crates/mc-core/src/anvil.rs:117` | ClassCastException: a StoredEnchantments tag that is not a list is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/anvil.rs:129` | ClassCastException: an ench tag that is not a list is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/anvil.rs:135` | ClassCastException: an enchantment that is not a compound is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/anvil.rs:139` | an enchantment tag of another type is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/anvil.rs:207` | ClassCastException: a written book whose title is not a string is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/anvil.rs:221` | ClassCastException: a SkullOwner that is not a string is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/block_logic.rs:93` | canSurvive of block {other} not ported yet | every caller passes a fixed id that has an arm | np1-block-arms |
| `crates/mc-core/src/block_logic.rs:144` | canBePlaced of block {other} not ported yet | every caller passes a fixed id that has an arm | np1-block-arms |
| `crates/mc-core/src/enchant.rs:88` | enchantment {id} is not ported | the 22 registered ids are armed; any other id is an NPE in vanilla | np5-enchant-potion-map-data |
| `crates/mc-core/src/enchant.rs:127` | enchantment {id} is not ported | the 22 registered ids are armed; any other id is an NPE in vanilla | np5-enchant-potion-map-data |
| `crates/mc-core/src/enchant.rs:143` | enchantment {id} is not ported | the 22 registered ids are armed; any other id is an NPE in vanilla | np5-enchant-potion-map-data |
| `crates/mc-core/src/enchant.rs:231` | WeightedPicker returned null: not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/enchant.rs:271` | ClassCastException: an ench tag that is not a list is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/enchant.rs:287` | ClassCastException: a StoredEnchantments tag that is not a list is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/enchant.rs:291` | ClassCastException: a stored enchantment that is not a compound is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/enchant.rs:295` | a stored enchantment tag of another type is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/entity_nbt.rs:98` | minecart variant {v} is not ported | carts are made with variants 0, 1, 2, 3, 5; type 4 is opaque NBT | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/entity_nbt.rs:1141` | a villager's offers with an unregistered item are not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/item_attrs.rs:221` | a horse's jumpStrength modifier is not ported | a horse has no equipment slot an item can sit in (its armour is in the chest inventory, `canPickUpLoot` is false): only a crafted Equipment tag AND a crafted AttributeModifiers tag reach it | np9-open-sites |
| `crates/mc-core/src/menu.rs:1038` | a quick move in a horse menu whose inventory is larger than its slots is not ported | `dropChest` (hasChest false with 17 slots kept) runs in `HorseBaseEntity.die`, health <= 0: `HorseMenu.isValid` (isAlive) is false and `handleWindowClick` refuses the click | np9-open-sites |
| `crates/mc-core/src/populate.rs:180` | creature spawn entries of biome {other} not ported | biome above 22: vanilla's biomeList[id] is null and throws too | np2-closed-sets |
| `crates/mc-core/src/scoreboard.rs:721` | a scoreboard list entry that is no compound is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/scoreboard.rs:726` | an unknown criterion in scoreboard.dat is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/scoreboard.rs:733` | a score of an unknown objective in scoreboard.dat is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/scoreboard.rs:764` | a team member that is no string is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world.rs:2065` | block callbacks not ported yet (replacing {old} with {id}) | REMOVABLE and PLACEABLE contain every registered id 0-173 | np1-block-arms |
| `crates/mc-core/src/world/beds.rs:247` | sleeping outside the overworld is not ported | trySleep is reached only from BedBlock.use with a spawn point (overworld) | np7-dimension-portals |
| `crates/mc-core/src/world/block_entities.rs:112` | a command that removes its own command block is not ported ({other:?}) | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/boats.rs:114` | a boat meeting {other:?} is not ported | HazardOps come from check_block_collisions and move_tail_collide only | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/boats.rs:516` | the fall of a rider that is not a living entity is not ported | boats are mounted by players, `MinecartEntity.push` pushees and spawner / chunk `Riding` tags only (a crafted compound puts an item on one) | np9-open-sites |
| `crates/mc-core/src/world/client_mobs.rs:231` | a jump of a ridden horse on a client is not ported | jumpStrength is set only by the server's packet handler | np6-mob-ai-states |
| `crates/mc-core/src/world/combat.rs:527` | a {kind:?} attacking is not ported | callers are the melee goals and the old AI kinds that have melee | np3-damage-matrix |
| `crates/mc-core/src/world/combat.rs:659` | a monster attacking {other:?} is not ported | a target is a goal's target (living) or the walk target = getAttacker() (alive) | np3-damage-matrix |
| `crates/mc-core/src/world/drops.rs:187` | dropItems of block {other} not ported yet | the arms cover every registered id except 0 (air has no Block object) and 160-169 (unregistered); 36 is answered before `drop_rule` (`moving_block_drop_items`) | np9-open-sites |
| `crates/mc-core/src/world/entities.rs:1039` | falling block {} landing not ported | only FallingBlock ids and the dragon egg make falling entities | np1-block-arms |
| `crates/mc-core/src/world/entities.rs:1108` | step sounds / onSteppedOn not ported | every move_entity caller passes makes_steps = false | np1-block-arms |
| `crates/mc-core/src/world/entities.rs:1651` | collision box of block {other} ({}) not ported | the blocks without an arm are dispatched or DEFAULT_COLLISION | np1-block-arms |
| `crates/mc-core/src/world/explosion.rs:402` | an explosion credited to an igniter that was never a player in the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/explosion.rs:470` | a vehicle blown up by an igniter that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/explosion.rs:1055` | ray tracing through block {other} ({}) is not ported | `ray_bounds_for` has an arm (explicit, `RAY_DEFAULT_SHAPE` or `ray_shapes.rs`) for every registered id except stairs (the StairsBlock path), the liquids 8-11 (answered before) and the moving block 36 (`moving_ray_bounds`); 160-169 are unregistered; a piston moves neither a liquid nor a moving block | np9-open-sites |
| `crates/mc-core/src/world/fishing.rs:181` | a bobber hooked to an ender dragon part whose dragon is gone is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/fishing.rs:553` | a fishing bobber that is gone but still held is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/fishing.rs:565` | a fishing bobber that could not be added is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/golems.rs:120` | a villager killed by an attacker that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/golems.rs:272` | a mob hurting {other:?} is not ported | golem callers pass living targets or entities with a collision box | np3-damage-matrix |
| `crates/mc-core/src/world/hazards.rs:72` | the death message of damage source {name} is not ported | the only unmapped PlayerDamage name is "thrown" (damage 0, never recorded) | np3-damage-matrix |
| `crates/mc-core/src/world/hazards.rs:96` | the fall location {other} is not ported | next_fall_location is only ladder / vines / water | np3-damage-matrix |
| `crates/mc-core/src/world/hazards.rs:166` | an attacker of that kind is not ported: {:?} | attacker ids are living entities or removed names | np3-damage-matrix |
| `crates/mc-core/src/world/hoppers.rs:592` | a dropper facing {f} (ArrayIndexOutOfBoundsException) is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/hoppers.rs:768` | a hopper facing {facing} (ArrayIndexOutOfBoundsException) is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/horse_ride.rs:62` | a bat thrown off a horse is not ported | only a crafted Riding tag reaches it | np6-mob-ai-states |
| `crates/mc-core/src/world/horse_ride.rs:86` | a rider of a horse that is neither a player nor a path-finding mob (a bat: only a crafted Riding tag puts one there) is not ported | a horse is mounted by `interact` (players) and by a crafted Riding tag; no vanilla mob mounts a horse in 1.6.4 | np9-open-sites |
| `crates/mc-core/src/world/horses.rs:202` | a bat rider taking a horse's fall damage is not ported | same: only a crafted Riding tag puts a bat on a horse | np9-open-sites |
| `crates/mc-core/src/world/leash.rs:279` | a leash holder without a UUID is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/lightning.rs:90` | a global entity added while the global entities tick is not ported | addGlobalEntity has one caller, ServerWorld.tickChunks, outside World.tickEntities | np8-tick-order-edge-cases |
| `crates/mc-core/src/world/lightning.rs:205` | a lightning bolt striking an entity that is gone is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/lightning.rs:331` | a lightning bolt striking an entity that is gone is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/liquid.rs:177` | neighborChanged of block {other} not ported yet | NEIGHBOR_NOOP (86 ids) plus the arms cover every registered id | np1-block-arms |
| `crates/mc-core/src/world/liquid.rs:328` | tick of block {other} not ported yet | every scheduled-tick producer is handled by tick_block or random_tick_block | np1-block-arms |
| `crates/mc-core/src/world/maps.rs:262` | a map with another number of colours is not ported | vanilla keeps the array, then ArrayIndexOutOfBounds in the server tick | np5-enchant-potion-map-data |
| `crates/mc-core/src/world/maps.rs:620` | a map over an unloaded chunk is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/mining.rs:325` | mining a TripwireBlock without its player is not ported (beforeMinedByPlayer reads the held item) | player_mine_block has no callers | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:654` | a brewing stand over {other:?} is not ported | a block entity of another class cannot sit under the block (setBlock removes it) | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:692` | NullPointerException / ClassCastException: an enchanting table over {other:?} is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/mining.rs:705` | a {} over {other:?} is not ported | same (dispenser / dropper over another block entity) | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:713` | a hopper over {other:?} is not ported | same | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:728` | a beacon over {other:?} is not ported | same | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:1351` | a command block over {other:?} is not ported | same | np1-block-arms |
| `crates/mc-core/src/world/mining.rs:1687` | placing item {block} is not ported | every block and item below 256 is in PLACEABLE_ITEMS | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/mob_spawner.rs:219` | a spawner of {kind_name} is not ported | `MobSpawner.setType` has 5 callers: DungeonFeature (Skeleton / Zombie / Spider), FortressPieces (Blaze), MineshaftPieces (CaveSpider), StrongholdPieces (Silverfish) and the default Pig; no item, command or packet sets it | np9-open-sites |
| `crates/mc-core/src/world/mob_spawner.rs:340` | a spawner entry whose entity rides a mount is not ported | SpawnPotentials / SpawnData exist only in a crafted block entity tag (no generator writes them) | np9-open-sites |
| `crates/mc-core/src/world/mob_spawner.rs:353` | a spawner entry that does not read back is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/mobs.rs:1505` | bodyMovement without a mob is not ported | the only None caller is a player (ai_enabled false) | np6-mob-ai-states |
| `crates/mc-core/src/world/mobs.rs:1600` | a mob's movement control is not ported | mob_server_tick_ai runs only for bats: no navigation, no movement control | np6-mob-ai-states |
| `crates/mc-core/src/world/mobs.rs:1603` | a mob's look control (looking at a target) is not ported | same | np6-mob-ai-states |
| `crates/mc-core/src/world/mobs.rs:2408` | the population of {other} entities is not ported | the caller draws names only from creature_entries | np2-closed-sets |
| `crates/mc-core/src/world/monsters.rs:125` | an enchantment entry that is not a compound is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/monsters.rs:129` | an enchantment tag of another type is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/monsters.rs:816` | initializing a {other:?} is not ported | game callers pass only the 13 kinds of initialize_kind | np2-closed-sets |
| `crates/mc-core/src/world/monsters.rs:828` | a skeleton turning into a wither skeleton after its first tick is not ported | the callers run before any tick | np2-closed-sets |
| `crates/mc-core/src/world/nether_mobs.rs:298` | a probe projectile shot by {other:?} is not ported | probe-only helper | np3-damage-matrix |
| `crates/mc-core/src/world/nether_mobs.rs:730` | a fireball hurting {other:?} is not ported | fireballs find only hasCollision() entities | np3-damage-matrix |
| `crates/mc-core/src/world/nether_mobs.rs:764` | the look vector of {other:?} is not ported | the attacker of a deflection is a player or a mob | np3-damage-matrix |
| `crates/mc-core/src/world/ocelot.rs:138` | an ocelot hurting a {:?} is not ported | the ocelot's only target goal is UntamedActiveTargetGoal(Chicken) | np3-damage-matrix |
| `crates/mc-core/src/world/ocelot.rs:149` | an ocelot hurting {other:?} is not ported | the ocelot's only target goal is UntamedActiveTargetGoal(Chicken) | np3-damage-matrix |
| `crates/mc-core/src/world/old_ai.rs:132` | the old AI's findTarget of a {other:?} is not ported | the old AI kinds are exactly the matched ones | np3-damage-matrix |
| `crates/mc-core/src/world/old_ai.rs:227` | a fleeing mob's speed bonus ending is not ported | fastMovementCooldown is set only by AnimalEntity.takeDamage, never in old AI | np6-mob-ai-states |
| `crates/mc-core/src/world/pig_ride.rs:39` | a pig ridden by something but a player is not ported | PlayerControlGoal.canStart needs a player rider | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/pistons.rs:176` | Block.doEvent of block {other} not ported yet | block events are added only by blocks that have arms | np1-block-arms |
| `crates/mc-core/src/world/pistons.rs:625` | a burning ender crystal put out while a piston moves it is not ported (its Random is not kept) | an ender crystal is removed by any damage (cactus, fire, lightning, a flame arrow), so a burning one is never in the world to be pushed; its Random is not kept | piston-entity-move-tail |
| `crates/mc-core/src/world/pistons.rs:630` | an ender crystal in an end portal block while a piston moves it is not ported | the crystals stand on the obsidian pillars of the End island and the exit portal is far from them; no oracle case got one there | piston-entity-move-tail |
| `crates/mc-core/src/world/pistons.rs:713` | block entity of block {id} not ported yet | BlockEntity::create covers every has_block_entity id | np1-block-arms |
| `crates/mc-core/src/world/potions.rs:27` | ClassCastException: a CustomPotionEffects that is no list is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/potions.rs:30` | ClassCastException: a custom potion effect that is no compound is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/potions.rs:143` | a potion whose thrower was never in the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/projectiles.rs:333` | a throwable whose thrower is gone is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/projectiles.rs:356` | a throwable whose thrower is gone is not ported (thrower {tid}: {:?}) | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/projectiles.rs:506` | an ender pearl whose thrower is gone is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/projectiles.rs:730` | an arrow stuck in a nether portal block is not ported (the block has no collision shape: unreachable) | nether portal block 90 has no collision shape: never hit | np7-dimension-portals |
| `crates/mc-core/src/world/projectiles.rs:1003` | an arrow whose shooter is neither a player nor a mob is not ported | only a player, a skeleton or nobody shoots an arrow | np3-damage-matrix |
| `crates/mc-core/src/world/projectiles.rs:1006` | an arrow whose shooter (entity {sid}) is gone, with no position known, is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/projectiles.rs:1084` | thorns damage to an arrow's shooter that left the world and is neither a player nor a mob is not ported | skeletons and players are the only arrow shooters (a dispenser's arrow has none) | np10-pearl-thorns |
| `crates/mc-core/src/world/projectiles.rs:1086` | thorns damage to an arrow's shooter that is neither a player nor a mob is not ported | `arrow_attacker` panics first for any shooter in the map that is no player or mob; skeletons and players are the only arrow shooters (a dispenser's arrow has none) | np9-open-sites |
| `crates/mc-core/src/world/projectiles.rs:1228` | releasing an item that left its slot is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/protection.rs:87` | an enchantment id outside 0..255 (ArrayIndexOutOfBoundsException) is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-core/src/world/redstone.rs:232` | signal of block {id} (a redstone signal source) not ported yet | all 19 is_signal_source ids have arms | np1-block-arms |
| `crates/mc-core/src/world/redstone_io.rs:29` | use of block {other} is not ported | only levers and buttons reach use_block from play | np1-block-arms |
| `crates/mc-core/src/world/reinforce.rs:159` | a reinforcement added in an unloaded chunk is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/sb.rs:94` | the attacking player of that damage source is out of the entity map (scoreboard teams are not ported for it) | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/sb.rs:102` | the killer {id} is out of the entity map (scoreboard kill counts are not ported for it) | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/silverfish.rs:55` | a silverfish made in an unloaded chunk is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/spawner.rs:293` | natural spawning of {other} entities is not ported | names come from monster_entries, creature_entries and the ambient / water lists | np2-closed-sets |
| `crates/mc-core/src/world/trade.rs:303` | a trader that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/vehicles.rs:123` | riding {:?} is not ported | `Entity.mountEntity` callers: players on a cart / boat / pig / horse, `MinecartEntity.push` (a living pushee), the spider jockey, the chicken jockey; any other vehicle needs a crafted Riding tag | np9-open-sites |
| `crates/mc-core/src/world/vehicles.rs:187` | dismounting from a vehicle that is not in the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/vehicles.rs:251` | a mob riding that entity is not ported | same | np9-open-sites |
| `crates/mc-core/src/world/vehicles.rs:332` | riding that entity is not ported | same (a player mounts only through `interact` of a cart, boat, pig or horse) | np9-open-sites |
| `crates/mc-core/src/world/vehicles.rs:559` | a minecart meeting {other:?} is not ported | HazardOps come from check_block_collisions and move_tail_collide only | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/vehicles.rs:823` | a minecart meeting {hz:?} is not ported | same | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/vehicles.rs:1346` | minecart variant {other} is not ported | same | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/vehicles.rs:1394` | the minecart item {other} is not ported | the five minecart items are the only ones that make carts | np4-item-vehicle-rider-arms |
| `crates/mc-core/src/world/witch.rs:123` | a witch attacking {other:?} is not ported | a witch targets players and living attackers only | np3-damage-matrix |
| `crates/mc-core/src/world/wither.rs:399` | a skull's target that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-core/src/world/wither.rs:440` | a wither skull whose shooter is {other:?} hitting an ender dragon part is not ported | only a wither shoots a skull; ProjectileEntity.tick removes a skull whose shooter is removed | np3-damage-matrix |
| `crates/mc-core/src/world/wither.rs:452` | a wither skull whose shooter is {other:?} is not ported | same | np3-damage-matrix |
| `crates/mc-core/src/world/wither.rs:541` | magic damage to {other:?} is not ported | the only caller is a wither skull's hit, and a skull only finds entities with `hasCollision()` (nether_mobs.rs:467): an item, orb, arrow, throwable, bobber, firework and eye have none | np9-open-sites |
| `crates/mc-core/src/world/wither.rs:593` | a wither hurt by {other:?} is not ported | the attacker of a living damage source is read from the map or `ghosts` (`bury` keeps every player, mob and bat that leaves the map), never another class | np9-open-sites |
| `crates/mc-server/src/commands/basic.rs:228` | /publish without an integrated server is not ported | publish is registered only in the singleplayer list (lan is set) | np2-closed-sets |
| `crates/mc-server/src/commands/mod.rs:517` | the command {other} is not ported | run_command looks up the 41-name registry, which are the arms | np4-item-vehicle-rider-arms |
| `crates/mc-server/src/commands/text.rs:41` | a colored sibling text is not ported | the only Seq is built in basic.rs and passed to source_message | np2-closed-sets |
| `crates/mc-server/src/commands/text.rs:49` | an italic sibling text is not ported | same | np2-closed-sets |
| `crates/mc-server/src/dimension.rs:77` | changing dimension from {from} to {to} is not ported | the (from, to) pair comes from the portal travel functions only | np7-dimension-portals |
| `crates/mc-server/src/dimension.rs:281` | a dead entity changing dimension is not ported: {} | every queue site checks removed first | np7-dimension-portals |
| `crates/mc-server/src/dimension.rs:352` | changing dimension from {from} to {to} is not ported | the (from, to) pair comes from the portal travel functions only | np7-dimension-portals |
| `crates/mc-server/src/dimension.rs:353` | a dead entity changing dimension is not ported | every queue site checks removed first | np7-dimension-portals |
| `crates/mc-server/src/handler.rs:144` | a player changing dimension outside the server's tick is not ported | hoist and base tick read the same portal state | np7-dimension-portals |
| `crates/mc-server/src/handler.rs:701` | handling packet {other} is not ported | the socket layer queues exactly HANDLED_IDS | np4-item-vehicle-rider-arms |
| `crates/mc-server/src/integrated.rs:369` | a second login on the memory connection is not ported | one Link per IntegratedServer; the in-process client logs in once | np2-closed-sets |
| `crates/mc-server/src/interact.rs:308` | NullPointerException: mining a block that startMining removed is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-server/src/interact.rs:494` | a command with an unpaired surrogate is not ported | NP0 rule D1: vanilla throws on malformed or unregistered data | np0-rule |
| `crates/mc-server/src/interact.rs:673` | using item {id} is not ported | every item with a startUsing is handled above the guard | np4-item-vehicle-rider-arms |
| `crates/mc-server/src/menu_net.rs:646` | a trader that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-server/src/menu_net.rs:713` | a horse menu over a chest flag with a 2-slot inventory (vanilla throws) is not ported | vanilla throws AIOOBE when the menu reads slot 2 | np6-mob-ai-states |
| `crates/mc-server/src/menu_net.rs:729` | a horse that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-server/src/menu_net.rs:807` | a minecart that left the world is not ported | NP0 rule D2: the object the site names is gone (defensive) | np0-rule |
| `crates/mc-server/src/netio.rs:397` | handling packet {other} is not ported | the reader accepts only the C2S ids, each handled in the socket layer or HANDLED_IDS | f1-cmd |
| `crates/mc-server/src/tracker.rs:847` | an ender pearl landing for a thrower whose handler's player is not in the world is not ported | the handler's player is in the entity map of its dimension whenever an entity event is handled (it is out of the map only inside with_player, which handles no entity events) | np10-pearl-thorns |
