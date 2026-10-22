## D-pending: Particle source audit (who shows which particle in 1.6.4 multiplayer, against the Rust client + server)

**Method.** All ~110 `addParticle` / `addFireworksParticle` / `ParticleManager.add` calls of the reference were listed (`grep addParticle(` over reference/src/client)
and sorted by where the code runs. The rules of 1.6.4: `ServerWorldEventListener.addParticle` is EMPTY, so a server's `world.addParticle` is silent; the vanilla
server never sends packet 63 (no `new ParticlePacket` exists), so a client makes a particle only from (1) code the client itself runs - entity `tick` /
`baseTick` / `onLivingUpdate` of every entity it holds, `Block.randomDisplayTick` around the player, `Block.startMining` / `use` / `onSteppedOn` of its own
player, item `useOn` / `startUsing` of its own player, `MobSpawner.tick`; `WorldChunk.setBlock` does NOT run `onAdded` / `onRemoved` there (`!isMultiplayer`),
so the pumpkin / skull golems, the end-portal eye, the lava-water fizz and the redstone torch burnout are server-only and show nothing - or (2) a packet:
18 (animation 6 / 7: crit emitters), 22 (collect), 38 (status 3, 6, 7, 12-15, 17, 18), 54 (block event: the note), 60 (explosion), 61 (world events 2000-2005).
Each client-run site was read in the reference, then looked up in `crates/client` + `crates/mc-core` (`ClientParticle` pushes, `ParticleManager`), and the entity
ones were probed with a census (every entity kind dropped into a pool, every particle the client's tick returned counted).
Earlier work this builds on: D178 (the factory and 13 oracle scenes), D213, D237 (client ticks of remote mobs), the sound-source audit.

| Particle | Vanilla source: who shows it | Ours | Gap | Impact |
|---|---|---|---|---|
| Torch / redstone torch / furnace / fire / lava / water / portal / ender chest / enchanting table / mycelium / leaves drip / brewing stand / end portal / repeater / powered wire / lit ore | `Block.randomDisplayTick` of 1000 cells around the player (client only) | `particles/display.rs`, read against every override of the reference | none | - |
| Void / depthsuspend | `ClientWorld.doRandomDisplayTicks` | same | none | - |
| Note | block event 54 (`NoteBlock.doEvent`, every instrument) | `Event::BlockAction` + `other_instrument_note` | none | - |
| Spawner smoke + flame | `MobSpawner.tick` on a client, near a player (block entity) | `client_spawner_tick` | none | - |
| Spawner smoke + flame, SPAWNER MINECART | the cart's `tick` runs the same | the client's cart tick has no spawner | **left** | creative-only item; no smoke, the mob does not spin |
| Spawner burst (2004), bone meal (2005), smoke (2000), block break (2001), potion (2002), eye of ender (2003) | `WorldRenderer.doEvent` of packet 61 | `particles/events.rs` | none (bone meal: see "left") | - |
| Block break chips (own break) | `finishMiningBlock` -> `doEvent(2001)` local, server excludes the actor | `Interaction::finish` | none | - |
| Block hit chips | `handleMouseDown` -> `handleBlockMining` | `hit_particles` | block box simplified for variable shapes | slight |
| Explosion `explode` / `smoke` / `largeexplode` / `hugeexplosion` | packet 60 -> `Explosion.damageBlocks(true)` | `events.rs::explosion` | the direction length was a double sqrt; `MathHelper.sqrt(double)` is a float - **fixed** | velocity off in the 7th digit |
| Redstone ore sparks (`reddust` x5) | `RedstoneOreBlock.interact` from the client's own `startMining`, `use`, `onSteppedOn` | only the walking part existed, and drew without a particle | **fixed** (`client_block_touched`, hooked in `Interaction::start` and `remote_use_item`; walking / remote mobs now show too) | no sparks when hitting ore |
| Dragon egg trail (`portal` x128) | `DragonEggBlock.tryTeleport` with `isMultiplayer` from the client's `startMining` / `use` | server path only | **fixed** | no trail |
| Crit / magicCrit | packet 18 action 6 / 7 -> `EmitterParticle`; the local `attack` cannot crit (client `takeDamage` is false), so no doubling | `Event::Emitter` | none | - |
| Arrow crit trail, ender eye portal / bubble, fireball + wither skull smoke, bobber splash, thrown hit poof (snowball, egg, pearl) | the entity's own client tick | `client_ticks.rs`, `fishing.rs` | none | - |
| TNT / TNT cart / furnace cart smoke | `PrimedTnt.tick`, `TntMinecart.tick`, `FurnaceMinecart.tick` | `client_tnt_tick`, `entities.rs` | none | - |
| Water entry `splash` + `bubble` (1 + width * 20 of each) | `Entity.checkWaterCollisions` of every entity that runs `baseTick` | mobs and other players only | the CLIENT'S OWN BODY, arrows, thrown, fireballs, skulls, rockets, eyes, boats drew but showed nothing (and a projectile's stayed in the world's list) - **fixed** (`water_entry_particles`, `client_particle`) | no splash when you jump in |
| Drowning `bubble` x8 | `LivingEntity.baseTick` at air -20 | draws only | **fixed for the own body**; remote mobs and players left (their air is not synced / ticked) | drowning looked silent |
| Sprint `tilecrack` | `Entity.baseTick` | own body, remote players, mobs | none | - |
| Iron golem walk `tilecrack`, wolf shake `splash`, blaze `largesmoke` x2, enderman `portal` x2 + teleport trail, snow golem trail | `onLivingUpdate` | `client_mobs.rs` (D237) | none | - |
| Slime `slime` / magma cube `flame` (size * 8 ring on landing) | `SlimeEntity.tick` | draws only, even on a client | **fixed** | no landing puff |
| Wither `smoke` x3 a tick, `mobSpell` at half health and while summoned | `WitherEntity.mobTick` | server draws only | **fixed** | no smoke, no swirl |
| Dragon death: `largeexplode` every tick, `hugeexplosion` ticks 180-200 | `mobTick` + `tickPostDeath` | draws only | **fixed** | no death fireworks |
| Death puffs `explode` x20 (tick 20) | `LivingEntity.tickPostDeath` | `death_puffs` (remote, own body, server mobs) | none | - |
| Hearts, smoke, angry / happy villager, witch `witchMagic` | statuses 6, 7, 12, 13, 14, 15, 18 | `events.rs::entity_status` | none | - |
| Love hearts (every 10 ticks), breeding hearts | `AnimalEntity.mobTick` (the client's `inLoveTimer` is its own feeding) / server `AnimalBreedGoal` (no listener) | `client_animal_love` | none | - |
| Potion swirl `mobSpell` / `mobSpellAmbient` | `tickStatusEffects` from synced data 7 / 8 | remote + own body | none | - |
| Eating / drinking bits `iconcrack_<id>`, tool break `iconcrack_<id>` | `PlayerEntity.onConsumeItem`, `LivingEntity.onBrokenItem` (own, remote player) | the draws and the particle names, but the manager knew six sprites | **fixed** (every item of the items atlas, `item_sprite` from the GUI table) | crumbs of bread, apples, broken tools never drawn |
| Boat paddle `splash` | `BoatEntity.tick` | `boats.rs` | none | - |
| Item pickup flight | packet 22 -> `EntityPickupParticle` | `pickup_effect` | none | - |
| Rain splash / lava smoke | `GameRenderer.addRainParticles` | `particles/rain.rs` | none | - |
| Fireworks: rocket trail `fireworksSpark`, the burst (ball, star, creeper, burst, trails, flicker, fade) and its flash | `FireworksEntity.tick` (client) + status 17 -> `FireworksParticles.Starter` / `Spark` / `Overlay` | the sound only; every spark dropped ("not ported") | **fixed** (`particles/fireworks.rs`, `kinds::FireworkSpark` / `FireworkOverlay`) | rockets were invisible apart from the sound |
| `footstep`, `cloud`, `take` | no caller in 1.6.4 (only a packet 63 that no vanilla server sends) | factory + packet 63 handler present | none | - |
| Pumpkin / skull golem `snowshovel` / `snowballpoof` x120, end portal eye smoke, lava + water fizz, redstone torch burnout smoke, `animateSpawn` puffs, breeding birth hearts | server-run code (`onAdded`, neighbour changes, `serverTickAi`): `addParticle` on a server is silent; the client never runs them | not made | none (a pumpkin on a client does not build, tested in `client_world_guards`) | - |

**Fixed, with tests** (one commit each): `particles::source_tests::every_item_of_the_items_atlas_has_an_iconcrack_sprite`;
`mc-core/tests/client_particles.rs` (ore, dragon egg, server world draws the same stream) and `interaction::hitting_redstone_ore_sparks_and_lights_it_once`;
`survival::the_client_body_splashes_and_bubbles_when_it_falls_into_water`, `::a_drowning_client_body_blows_eight_bubbles_when_the_air_runs_out`,
`net_client::client_particle_tests::*` (projectiles, boat + remote player, slime / magma cube, wither, dragon);
`particles::fireworks::tests::*` (shapes 98 / 386 / 121 / 265 / 70 sparks, timing, burst velocity, spark ageing, trail copies, flicker, flash, factory).
New scene `tools/screens/scenes/part_firework.txt` (the rocket's spark against the original client).

**Left (not done).**
- Spawner minecart: no client tick for its spawner (smoke, flame, spinning mob).
- Remote mobs' and players' drowning bubbles: their air (data 1) is not tracked and they have no effect list on this side.
- `Block.updateShape`-dependent boxes for variable blocks (stems, cocoa, stairs, fences, doors): the mining chips and bone meal's `happyVillager` height use the static table box
  (`bounds_of`, `bone_meal`); vanilla uses what the last `updateShape` left.
- `FireworksParticles.Starter` does not draw the constructor's `Particle(...)` randoms (its own Random is unseeded in vanilla too).
- A star with no `Colors` is skipped (the original throws `ArrayIndexOutOfBoundsException`).
- The `iconcrack` of a block-id item (a block cannot be eaten or break) is not made.
