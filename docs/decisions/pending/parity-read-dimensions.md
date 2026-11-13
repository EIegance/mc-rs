# Parity reading audit: dimensions (2026-11-11, read-only)

Scope: the Rust server (`crates/mc-core/src/world/`, `crates/mc-server/src/`) against `reference/src/server` for nether portals
(`PortalForcer`, `PortalBlock`, `FireBlock.onAdded`), entity and player travel (`Entity.baseTick` portal step, `Entity.changeDimension`,
`PlayerManager.changeDimension`, `ServerPlayerEntity.changeDimension`), end portal frames / eyes, the End platform, the dragon
(`EnderDragonEntity`), end crystals, End population, leaving the End (credits, `respawn(.., true)`), beds outside the overworld, fortress
spawning, ghast fireball deflection, lava in the Nether. Every extension off. No cargo, no oracle run; every item needs a probe (or, for
the crash, a unit test) before any fix (parity lane, `docs/ref/PARITY.md`).

## Coverage found (oracle suites)
- Well covered: portals (`portal`, `portal2p*`, `portallight`, `portalnarrow`, `portalobs`, `portalplatform`, `portalsoak`,
  `portaldeath`, `portalpig`, `portalents*`, `nethertransfer*`, `boatportal`, `pistportal`, `creativeportal`), the End (`endeye`,
  `endenter`, `endspawn`, `endcrystal`, `enddragon*`, `dragon*`, `crystalhits`, `endtransfer*`, `np7end*`, `np8end`, `np9end`,
  `pistend`, `endbed`, `netherbed`), Nether mobs and fortresses (`netherghast`, `netherblaze`, `nethermagma`, `netherwither`,
  `netherfortress`, `netherpop49`, `netherwater`), `nonether`.
- Thin or none: a server STARTED while it rains (every suite starts clear); superflat worlds with a non-default biome; tamed wolves
  next to a player hitting non-living things; several travellers or spawners in the same entity loop as a traveller.

## Ranked suspected mismatches (crashes first)

| # | Rust | Java | What differs | How a player notices | Confidence | Oracle probe |
|---|------|------|--------------|----------------------|------------|--------------|
| 1 | **CRASH** `world/targets.rs:132` (`target_body(t).expect("an alive target has a body")`), fed by `world/nether_mobs.rs:806`, `world/combat.rs:706` | `LivingEntity.setLastAttackedMob(entity)`: a non-`LivingEntity` target stores **null**; `OwnerHurtGoal.canStart` -> `canTrack(null)` is false | Rust stores the fireball / minecart / boat id in `last_attacked_mob`. A tamed wolf's `TargetGoal::OwnerHurt` (`targets.rs:267`) sees a new attack time, `entity_alive` is true for a flying fireball or a cart / boat that survived the hit, the creeper / owner checks pass, then `target_body` returns None for a non-living kind: panic in the world tick (server crash report + shutdown). Crystals (removed at once) and dragon parts (pseudo id, not alive) are safe. | Survival owner of a tamed wolf punches a ghast fireball back, or hits a minecart / boat once: server crashes within 3 ticks. | High (code path read end to end) | Unit test first (tamed wolf + owner in map, `player_attack_vehicle` on a minecart, tick the wolf 3x). Probe: `worldwolfhitcart` - tamed wolf, owner punches a minecart and a boat (survival), and a deflected ghast fireball; record wolf target, `last_attacked_mob` ends null. Fix: set None for non-living targets (matches Java). |
| 2 | CRASH `world/pistons.rs:635` | `PistonBlockEntity` moving an `EnderCrystalEntity` -> `Entity.move` -> `EndPortalBlock.onEntityCollision` -> `changeDimension(1)` | Panic "an ender crystal in an end portal block while a piston moves it". | Piston pushes an End crystal into the exit portal (or an overworld end portal): crash. | Low (contrived) | `worldpistend` variant with a crystal in front of the piston. |
| 3 | CRASH `world/dragon.rs:258` (`dragon_target_position` panics), `world/entities.rs:122` (`GHOST_LIMIT` 2048, oldest quarter evicted) | `EnderDragonEntity.target` is a strong reference: a player that left keeps its last position | If more than ~2048 players/mobs are buried while the dragon still chases a player who left (died/quit/exited), the ghost is evicted and the dragon tick panics. | Very long End fight with mob farms: crash. | Low | Unit test: dragon targets a ghost, bury 2100 mobs, tick. |
| 4 | `world/dimension.rs:121` / `:157` (`init_weather_and_darkness` on a clear new world), `mc-server/src/host.rs:585-589` | `World.initWeatherGradients()` reads `DerivedWorldData.isRaining()/isThundering()` (the overworld's) when the Nether and End are built at start-up; `tickWeather` returns early without sky, so the gradients stay for the whole run | A server started while the overworld rains has `rainGradient = 1` (and thunder) in the Nether and End until restart; Rust keeps both dimensions clear. Effects: `sendWorldInfo` sends GameEvent(1) on every entry to the Nether/End; `isRaining()` is true there, so `tickChunks` fills cauldrons at the precipitation height (End islands, the Nether roof) and, while thundering, `nextInt(100000)==0 && isRaining && isThundering` advances `randomTickLCG` (random tick positions shift). | Cauldron left on an End island fills with water; packet capture shows the rain event on Nether entry. | High (code), impact low-medium | `worldendrainboot`: level.dat with raining=1, thundering=1, rainTime large; player enters the End next to a cauldron at the surface and a nether-roof cauldron; record GameEvent packets, cauldron metadata, 3000 ticks. |
| 5 | `world/beds.rs:199` (`if self.dimension != 0`) | `BedBlock.use`: `dimension.hasSpawnPoint() && getBiome(x, z) != Biome.HELL` | A superflat overworld whose biome is Hell (id 8, e.g. `2;7,2x3,2;8`) explodes beds in Java; Rust lets the player sleep. | Bed in a Hell-biome superflat world: no explosion. | High (code), impact low | `worldbeds` on superflat `2;7,2x3,2;8`: use a bed, record blocks / explosion packet. |
| 6 | `world/nether_mobs.rs:404` (`shooter_gone`: shooter id not in this world's `entity_map`) | `ProjectileEntity.tick`: removed only when `shooter.removed`; `PlayerManager.changeDimension` sets `player.removed = false` after `removeEntityNow` | A fireball deflected by a player who then changes dimension keeps flying in Java (the player object is not removed); Rust's old player id leaves the map, so the fireball is removed next tick. | A deflected ghast fireball vanishes when its deflector leaves through a portal before it lands. | Medium | `worldnetherghast` variant: creative player (portal time 0) deflects a fireball while standing in a portal; record the fireball's destroy packet tick and its explosion. |
| 7 | `mc-server/src/dimension.rs:227` (`process_transfers` after the whole entity loop), `world/dimension.rs:347/361` (queue) | `Entity.changeDimension` runs `PlayerManager.changeDimension` + `Entities.createSilently` in the middle of the source world's entity loop | The copy's entity id (`nextEntityId++`), the forcer's chunk loads / population in the destination (animals' ids, `Math.random` of new items / orbs) happen before the rest of the source's entities tick in Java, after them in Rust. Entities spawned later in the same loop (arrows, eggs, xp orbs, drops, fireballs) get their ids and pinned `Math.random` draws in swapped order. | Not visible in play; packet entity ids / item velocities differ in captures. | Medium (existing suites have one traveller in quiet worlds) | `worldportalents` variant: an item enters a portal in the same tick a skeleton later in the entity list shoots and a chicken lays; compare spawn packet ids. |
| 8 | `entity.rs:4622` (`Entity::Crystal(c) => !c.base.removed`) | `EnderCrystalEntity.hasCollision()` is always true (removed or not); `takeDamage` returns true even when removed | Within the tick a crystal explodes, a later arrow / fireball / thrown entity still collides with it in Java (the arrow stops and is removed, a fireball explodes there); Rust passes through. | Arrow volley at a crystal: the second arrow of the same tick flies on in Rust. | Low | `worldcrystalhits` variant: two arrows reaching the crystal in the same tick. |
| 9 | `mc-server/src/respawn.rs:105` (`p.living.health = old_player.living.health`) | `PlayerEntity.copyFrom(.., true)` -> `setHealth(getHealth())` clamps to the new player's max health (20) | A player above 20 health (Health Boost via `/effect 21`) leaving the End keeps it in Rust, is clamped to 20 in Java. | Only with commands. | Low | `worldb4endout` variant with `/effect @p 21 60 4` before the exit. |

Doc nits (not mismatches): the headers of `world/the_end.rs` and `world/dragon.rs` still list "not ported (panics)" items that are ported
(entities through end portals, the dragon hurting mobs).

## Read and found matching
- `PortalForcer.findNetherPortal`: radius 128, columns from `getDimensionHeight()-1` down, the lowest portal block of a run, `+0.5` squared
  distance, cache keyed by `ChunkPos.toLong(block x, block z)`, cache hit updates `lastUseTime` and is not re-validated, facing from the
  four neighbours, the opposite flip when both sides are blocked, the float offsets (`int * float`), velocity rotation and
  `yaw - facing*90 + dir*90`; `generateNetherPortal`: radius 16, `nextInt(4)` from the forcer's own seeded Random, 4 orientations x 3
  deep, `continue label` skipping the remaining orientations, the narrow fallback, the platform clamped to 70..h-10 (flags 3), the
  frame with flags 2 and `updateNeighbors`, four times; `tick(time)` every 100 ticks, 600-tick expiry in insertion order; the End's
  5 x 5 obsidian platform at `floor(y) - 1`.
- `PortalBlock.create` / `neighborChanged` / random tick (pigman, `nextInt(2000) < difficulty`, natural dimension only);
  `FireBlock.onAdded` (`dimension.id > 0` blocks portals in the End only).
- Portal step: `getMaxNetherPortalTime` 80 / 0 (invulnerable), cooldown 10 (player) / 900, decay 4, `allow-nether` leaves `inPortal`
  set, `onPortalCollision` facing, the vehicle / rider gates of both portal blocks.
- `Entity.changeDimension` / `PlayerManager.changeDimension(entity, OLD dim, ..)`: x/z by 8, the `(int)` clamp, the double `yOffset` of
  the End branch, `isAlive` gating, the End -> overworld copy at the spawn's surface (the destination's height), the End -> Nether limbo
  player, copy with `portalCooldown` and `facing`; player packet order (stat, teleport to 100/50/0 only from the overworld, respawn
  packet with the old world's difficulty, removal, forcer, teleport, world info, menu, slot, effects, last-sent resets).
- Leaving the End: stat 23, `removeEntity` (menus closed), GameEvent 4, move packets ignored, `respawn(.., 0, true)` copying inventory,
  food, xp, score, facing, ender chest (status effects dropped).
- `EnderEyeItem.useOn` / `startUsing` (Item.random draws, frame ring check, `findNearestStructure` null outside the overworld),
  `EnderEyeEntity.tick`, frame collision boxes, `EndPortalBlock.onAdded` + `forcePlace`.
- Dragon: `mobTick` (wing, segments, target, climb clamp, turn clamp 50, normalize threshold, rotation speed, `updateVelocity`, part
  placement and part `baseTick` order), `chooseTarget`, `tickEndCrystalInteraction` (section clamp of `getEntitiesOfType`), `destroyBlocks`
  (non short-circuit `|`, 3 draws), fling / damage lists excluding its own parts, `takeDamage(part)` quarter + 1 and 3 draws,
  `tickPostDeath` (orbs 10 x 1000 + 2000, event 1018 at tick 1, `move(0, 0.1F, 0)`, yaw + 20), `createPortal` with the egg and torches.
- End population: pillars (radius 1..4, height 6..37, below 128) with a crystal on bedrock, the dragon at chunk 0,0; crystal tick (fire)
  and `takeDamage` (power 6, no fire).
- Bed explosion outside the overworld (both halves, blast at `int + 0.5F`, power 5, fire).
- Fortress spawning (`isInside` / `isInsideBounds` of the first valid start + nether bricks below, Blaze 10 / PigZombie 5 / Skeleton 10 /
  LavaSlime 3), lava tick rate 10 without sky (Nether and End), lava spread step 1 only where `yeetsWater` (Nether), ice and bucket
  evaporation; time of day 0.5 (Nether) / 0 (End).
- Fireballs: `ProjectileEntity.tick` order, deflection (look vector, acceleration x 0.1, living attacker becomes shooter), small fireballs
  and skulls refusing, ghast 1000 damage + achievement 19, parts hit through `EnderDragonPart`.
