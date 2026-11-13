# Parity reading audit: bosses and the End (2026-11-13, read-only)

Scope: `WitherEntity`, `WitherSkullEntity`, `SkullBlock.trySpawn`, `EnderDragonEntity` / `EnderDragonPart`, `EnderCrystalEntity`, the
client's `BossBar`, `WitherRenderer`, `CreditsScreen`, `GameRenderer.pick` and the part ids of `ClientNetworkHandler.onMobSpawn`,
against `crates/mc-core/src/world/{wither,dragon,the_end,explosion}.rs`, `crates/mc-server/src/{interact,tracker,respawn}.rs` and
`crates/client/src/{game/remote.rs,entity_render.rs,credits.rs,game.rs}`. Every extension off. No cargo, no oracle run.
Not repeated here: `parity-read-dimensions.md` (End platform, portals, eyes, the dragon's flight, crystals, death, exit portal,
leaving the End: all read and matching there; its items 2, 3, 8, 9 stay open), `parity-read-combat.md` #1 (`setLastAttackedMob`
with a part), `parity-read-physics.md` #5 (the wither boarding a cart), the running explosion-attacker / bobber fixes.

## Coverage found (oracle suites)
- Wither: `witherbuild`, `witherfight`, `witherinv`, `npwither`, `netherwither`, `cartwither`. Dragon / End: see the dimensions read
  (`enddragon*`, `dragon*`, `crystalhits`, `endcrystal`, `endtransfer*`, `np7end*` ...).
- None: anything the client does with a boss (crosshair on the dragon, the boss bar's text) - the oracle records the server only.
  No suite has a charged (blue) skull near a crystal or TNT cart.

## Ranked findings

| # | Where (Rust) | Vanilla | Impact / repro | Fix | Size |
|---|---|---|---|---|---|
| 1 | **client** `game/remote.rs:1914` `pick_remote_entity` | `GameRenderer.pick` (l.160-230): `world.getEntities(camera, box)` lists a dragon's 7 parts after it (`WorldChunk.getEntities` l.654); the dragon's `hasCollision()` is false, a part's true; a hit sends the part's network id (dragon id + 1..7, `ClientNetworkHandler` l.747) | The loop only walks `net.entities.map`; the dragon is skipped (`Entity::has_collision`, `entity.rs:4634`) and its parts are never tested. **Melee on the ender dragon is impossible in our client** (crosshair passes through, a click mines the block behind or swings at air); F3's targeted entity never shows a part. The server side (`interact.rs:89`, part by id range) is ready and oracle-tested. Repro: any dragon fight with a sword. | Test each dragon's `living.dragon.parts[k].shape` (the client places them, `client_mobs.rs:681`) grown by 0.1, return `network_id + 1 + k`. Same function, same fix: use `getPickRadius` (1.0 for a ghast fireball, `name_target.rs:34`; now 0.1, so deflecting a fireball needs a near-exact hit) and the Java tie / vehicle rules already in `name_target::targeted` | S-M |
| 2 | **client** `entity_render.rs:791,799` + `1076` (`BOSS_NAME: &'static str`), `game.rs:5412` | `BossBar.update`: `name = boss.getDisplayName()` -> `MobEntity.getName()` = the custom name when set | A name-tagged wither (or a summoned dragon with `CustomName`) shows "Wither" / "Ender Dragon" over the bar instead of its name. Repro: name tag a wither. | Store the bar's text as a `String`: `living.custom_name` when not empty, else the translated key (translate at update time, or keep a key/literal enum) | S |
| 3 | `explosion.rs:174-177` (`explosion_charged_skull` set around the whole blast), read at `:293` | `WitherSkullEntity.getBlastResistance` caps at 0.8F only for the skull's own `Explosion` (the exploder is the skull); a crystal / TNT cart set off in the skull blast's entity loop explodes with `exploder` null / the cart | The flag is a World field read by every explosion's rays, so a crystal (power 6) or TNT cart (power up to 4 x sqrt speed) nested inside a charged skull's blast also caps every resistance at 0.8: it breaks obsidian, end stone pillars, enchanting tables, anvils. Repro: blue skull lands 1-2 blocks from an end crystal on its pillar (wither in the End). | `explode_full`: `let charged = mem::take(&mut self.explosion_charged_skull)`, pass it to `explode_full_body` -> `explosion_damage_entities` (the ray loop) as a parameter, as `drop_all` already is | S |
| 4 | `dragon.rs:126` (`entity_map.get(&cid).is_none_or(removed)`) | `tickEndCrystalInteraction`: `connectedCrystal.removed` on the strong reference; a crystal unloaded with its chunk is not removed: the dragon keeps healing 1 / 10 ticks until the next `nextInt(10) == 0` re-pick | Rust treats an unloaded crystal as destroyed: 10 explosion damage to the head, 3 Random floats, a new target point. Needs the crystal's chunk out of every player's view while the dragon still ticks (view distance 3-4, player at the island's edge). Deferred (regular play rarely). | Keep removed crystals distinguishable from unloaded ones (`entity_or_ghost`, or a removed-id set) | S |

Doc nits: `wither.rs:8` still lists "a wither skull without a shooter hitting something" as not ported (it is: `MAGIC` 5, l.468);
`dragon.rs:11` lists "the dragon hurting a mob" (ported, l.233).

## Read and found matching
- `SkullBlock.trySpawn` (the type / y >= 2 / difficulty gate, both orientations, metadata 8 then air with flags 2, positions
  `x + 0.5, y - 1.45, z + var7 + 1.5` and body yaw 90 only for the z pattern, 120 x 3 `World.random` doubles, `onBlockChanged` x7).
- `WitherEntity`: attributes (300, 0.6F, 40), size, xp 50, armour 4, `onSummoned` (220, max / 3), `serverTickAi` (countdown, power 7
  blast at eye height with mobGriefing, global 1013, heal 10 / 10 ticks; side heads' cooldowns, charged-skull counter post-increment
  `> 15` on difficulty >= 2, `nextDouble` box 10 / 5 / 10, 900 range + `canSee`, the 10-try random pick with the creative-player
  skip, head 0 from the attack target, block breaking 3 x 3 x 4 minus bedrock / end portal / frame with `breakBlock(.., true)` and
  event 1012, heal 1 / 20 ticks), `mobTick` (0.6F damping, climb, 0.5 pull beyond 3 blocks, yaw from velocity, side-head angles 40 / 10,
  head 3 = head 1 position quirk kept, particles' draws incl. `world.random.nextInt(4)`), `takeDamage` gates (NBT invulnerable, drown,
  invulnerability timer, arrows at half health, same-type non-player attacker, cooldown 20, counters + 3), nether star, no despawn,
  no fall damage, no effects, `hasCollision`, targets (revenge + `MobEntity` non-undead, players only through revenge / side heads).
- `WitherSkullEntity`: size, drag 0.73F when charged, damage 8 / heal 5 on kill, `MAGIC` 5 without shooter, wither 10 / 40 s on
  normal / hard to living only, power 1 blast, `takeDamage` false, `hasCollision` false, synced 10, tracker 64 / 10 / false, type 66.
- Dragon: tracker (a `SpawnableEntity`: 80 / 3 / true), part ids after the dragon (7 ids and Randoms reserved), server part lookup
  by id range with the part's eye height 0 for `canSee`, `getEntities` adding parts only when the owner's box meets the area,
  fling / damage lists, part `baseTick` (water, fire, lava), `tickPostDeath` (12 000 xp: 10 x 1000 + 2000), `createPortal`.
- Client: boss bar geometry and 100-frame timer, wither sky darkening, `WitherRenderer` (invulnerable texture blink, scale ramp,
  armour layer), dragon death rays (`Random(432)`), wing sound, global 1013 / 1018 sounds, `CreditsScreen` (marker `§f§k§a§b`,
  `Random(8124371)`, 274 px split, scroll / fade / vignette, `ClientStatus 1` on end or Escape), credits on every exit (1.6.4 has no
  `seenCredits`), no dragon respawn anywhere (chunk 0,0 population only).

## Deferred (edge cases, not seen in regular play)
- #4 above. A wither whose head-0 target is removed earlier in the same tick: Java still pulls towards it once (`getEntity` finds it
  until the purge), Rust's map lookup does not. A skull whose wither was unloaded with its chunk: Java flies on (`removed` false),
  Rust removes it (same class as dimensions #6).

## Fix packages (disjoint files)

**P1 - client: pick dragon parts and fireballs** (`crates/client/src/game/remote.rs` `pick_remote_entity`; may move the shared loop
into `crates/client/src/name_target.rs` as `targeted_any` and keep `targeted` = living-only on top). Port `GameRenderer.pick`'s entity
half (l.160-230): for each entry in the client world's order, skip `!hasCollision`; box `shape.grown(r)` with `r = getPickRadius()`
(0.1F; `ProjectileEntity` 1.0F); after a dragon (`MobKind::EnderDragon` with `living.dragon`), its parts 0..7 in `DragonState.parts`
order (head, body, tail x3, right wing, left wing = `EnderDragonEntity` l.44-52, `entity.rs:1842`), id `network_id + 1 + k`, radius
0.1F. Keep the inside-box / `var8 == 0.0` and vehicle rules of `name_target::targeted`; no living filter. Attack and right-click
paths (`remote.rs:2777`, `:2820`) already send the id; `predict_attack` ignores unknown ids (`predict.rs:617`) - optional: Java's
client `PlayerEntity.attack(part)` still applies the sprint-hit slowdown (velocity x 0.6, sprint off) when knockback > 0. Tests:
client unit tests (camera aimed at the head part -> dragon id + 1; at the left wing -> + 7; at the dragon's centre gap -> None or the
block; a ghast fireball 0.9 off the ray is picked). Live check: `player_dimension_live`-style dragon summon + attack packet seen.

**P2 - client: boss bar text** (`crates/client/src/entity_render.rs` boss bar statics and the two calls; `crates/client/src/game.rs`
`:5207`, `:5412`, the HUD cache key). `BossBar.update` copies `getDisplayName()`: custom name if not empty, else
`entity.WitherBoss.name` / `entity.EnderDragon.name` translated. Test: a wither scene line with a custom name renders the name
(unit test on `boss_bar_name()` after `boss_bar_update`).

**P3 - server: charged-skull resistance only for the skull's own blast** (`crates/mc-core/src/world/explosion.rs`). Take the flag at
`explode_full` entry and pass it down like `drop_all`; nested blasts start with false. Probe: `ScenarioChargedskull.java` +
`oracle/suites/worldchargedskull.json`: End-like platform, an `EnderCrystalEntity` on obsidian at (0, 65, 0), stone at (2, 64, 0); in
Java `new WitherSkullEntity(world, x, y, z, 0, -0.1, 0)` with `setCharged(true)` added above the stone (Rust: the same through the
harness's summon with `charged`); record block changes and the explosion packets for 40 ticks. Expect the obsidian under the crystal
to survive in Java. Unit test: the same in `crash_fix_tests.rs`-style without the oracle.
