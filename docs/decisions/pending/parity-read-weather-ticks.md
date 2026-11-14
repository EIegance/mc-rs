# Parity reading audit: weather and random ticks (2026-11-13, read-only)

Scope: rain / thunder timers and transitions, lightning (strike selection, the bolt entity, fire, `struckByLightning`), snow
and ice forming / melting, fire, plant growth and spread, leaf decay, farmland, the random-tick selection per section, and
the rain effects on entities. Rust `crates/mc-core/src/world/` (`tick.rs`, `lightning.rs`, `random_ticks.rs`, `fire.rs`,
`brewing.rs`, `pets.rs`, `golems.rs`, `old_ai.rs`, `monsters.rs`, `entities.rs`, `dimension.rs`), `mc-server/src/tracker.rs`,
`client/src/game/remote.rs` against `reference/src/{server,client}`. Every extension off. No cargo, no oracle run.

Not repeated here (already in `parity-read-blocks.md` "Read and found matching", `parity-read-light-chunks.md` (time and
weather), `parity-read-dimensions.md` #4 (now the extension `dry-nether-end`)): fluids, fire, growth, leaves, farmland,
ice / snow block ticks, the random-tick selection and LCG, `tickWeather`, `/weather`, `canSkipNight`.

## Result

No crash and no mismatch a player sees in regular play was found. The class is the best covered of the server: suites
`storm`, `stormsoak` (4000 ticks of natural thunderstorm, 13 bolts), `boltmix`, `biomeai` (rain, snow and ice by biome, snow
golems, wolves), `golemrain`, `b4qrain`, `weatherboot`, `np7endrain`, `cauldron`, `firefuzz`, `firelone`, `leaves`,
`farmland`, `flatsnow`, `viewdist3/5/6/8` (rain and lightning at the ticked ring's edge) and `oracle_ticks.rs`.

## Ranked findings

| # | Where | Impact | Repro | Fix / size |
|---|---|---|---|---|
| 1 | `world/tick.rs:283` (`radius = simulation_distance.min(held_view)`), `world/spawner.rs:216`, `mc-server/src/lib.rs:1859 limit_ticking_to_view` (always called by `Host::open`) vs `World.purgeTickingChunks` (literal 7) and `NaturalSpawner.tick` (literal 8) | Hard rule 3: a vanilla behaviour changed without a setting. Already decided in `unloaded-chunk-fixes.md` (item 2) but no registry row, and the goldens never see it (`held_view` is `None` in `Server::new`). Only a dedicated server with `view-distance` 3..6 (vanilla accepts 3..15): the random ticks, the thunder roll and the ice / snow / cauldron roll run in (2v+1)^2 chunks instead of 225 per player (view 3: 49, about 4.6x fewer lightning strikes; snow and ice build up only in held chunks, so a long snowfall leaves the chunks just past the view bare when walked into), the spawner in (2v+3)^2 instead of 289. Every `World.random` draw after the first tick shifts (weather durations, fire ages, crop rolls). Single-player is unaffected at the default 10 (vanilla's integrated server is fixed at 10). | `server.properties` `view-distance=4`, thunderstorm, count `AddGlobalEntity` (71) packets per 10 000 ticks; or: a snowy plain, `/weather rain` 20 min, walk 6 chunks out and look at the snow cover | User decision (ask): (a) a settings row `tick-past-view` ("Tick chunks past the view", SP switch per rule; vanilla = on) gating `limit_ticking_to_view`, or (b) accept, and write the row "server ticks only held chunks" into the server-perf extension doc. S (one `tog` row in `mc-settings/src/registry.rs`, one `if` in `host.rs:615`, the dedicated settings plumbing). |

## Read and found matching (new in this read)

- Thunder strike: `nextInt(100000)` before `isRaining() && isThundering()`, one LCG draw, `getPrecipitationHeight` (lazy
  per-column cache, reset at or above the height, -999 on load, liquids count) and `isRaining(x, y, z)` (sky access,
  precipitation height, snowy -> false, `isRainy`); bolt at the integer position as doubles.
- `LightningBoltEntity`: constructor draws (`nextLong`, `nextInt(3) + 1`, 4 x 3 `nextInt(3)` only inside the fire branch),
  `doFireTick` + difficulty >= 2 + `isAreaLoaded(.., 10)`, `canBePlaced` of fire; `tick` (sound pitches drawn before the
  `isMultiplayer` test, `stage < -nextInt(10)`, re-seed, fire without the difficulty test), strike box (3, +6 up), global
  entities ticked first and removed in place, `AddGlobalEntity` within 512 of the dimension, client `lightningCooldown`.
- `struckByLightning`: pig -> zombie pigman (no `initialize`, so no golden sword; the pig is only flagged removed, so a
  second bolt in the same tick converts it again, as vanilla: box queries keep removed entities), creeper powered after the
  fire damage, the plain `takeFireDamage(5)` + `onFireTimer++` for every kind incl. dragon parts, crystals, hanging,
  vehicles (5 x 10 > 40: destroyed), projectiles (`markDamaged` only); fire immunity checks per kind.
- Rain packets: `GameEvent` 1 / 2 to every player of every dimension (`PlayerManager.sendPacket`), `sendWorldInfo` on join /
  respawn; client `setRain` (rain and prevRain) then its own 0.01 ramp; thunder never sent, so the client's thunder stays 0.
- `isInWaterOrRain` callers: `Entity.move` fizz and fire timer (all move tails incl. end-portal ones), enderman, blaze,
  wolf wet / shake, snow golem; `MonsterEntity.canSpawnAtLightLevel` thunder darkness 10; `calculateAmbientDarkness`.
- `CauldronBlock.randomPrecipitationTick` (`World.random.nextInt(20) == 1`, the only override), biome rain / snow flags.
- Re-read against Java: stem fruit placement, cactus / sugar cane (cactus `neighborChanged` at y+1), farmland
  `isNearWater` early exit, snow (78 / 80) and ice melt, lit redstone ore, the random-tick dispatch list.

## Deferred (edge cases, not seen in regular play; probe before touching)

- A cactus or sugar cane at y 255: `isAir(x, 256, z)` is true, `setBlock` at 256 fails, the metadata still resets to 0
  every 16 growths. Rust path not traced through `set_block_with_metadata` at y 256.
- A TNT minecart struck by lightning (fire source: `TntMinecartEntity` explodes at once); `boltmix` has boat, minecart and
  chest minecart only.
- A saddled pig ridden by a player struck: the rider is let go by the removed-vehicle path next tick (code read, no golden).
- A bolt over a column with no blocks (End void, superflat air columns): precipitation height -1, `hasSkyAccess(x, -1, z)`.

## Fix packages

**P1 (feature lane, after the user's answer to #1; builder, Haiku-size).** Files: `crates/mc-settings/src/registry.rs`,
`crates/mc-server/src/host.rs` (`:615`), `crates/mc-server/src/settings.rs` (+ the integrated mapping if it gets an SP
switch). Contract: setting `tick_past_view` / property `tick-past-view`, default as the user decides; on = do not call
`limit_ticking_to_view` (vanilla radii 7 / 8). Test: `mc-server/tests/simulation_distance.rs` gets one case per value
(`held_view` None vs Some(view)). Move the decision text from `unloaded-chunk-fixes.md` item 2 into the extension doc.

**P2 (parity probe, optional, porter Sonnet; only coverage, no known bug).** `oracle/java/server-src/oracle/ScenarioBoltedge.java`
+ `oracle/suites/worldboltedge.json` (seed 42, FLAT, difficulty 2, doMobSpawning off) + `crates/mc-server/tests/oracle_boltedge.rs`
modelled on `oracle_boltmix.rs`. Script: tick 5 `/weather thunder`; bolts made by the probe (`addGlobalEntity(new
LightningBoltEntity(..))`) at 10 on a TNT minecart (record the explosion packet and blocks), at 40 on a saddled pig ridden
by player 2 (record vehicle / rider links and the pigman's equipment each tick), at 70 two bolts at the same pig in one tick
(count pigmen), at 100 a cactus 2 high with metadata 15 at y 254 and a sugar cane at y 254 (record ids / metadata at
y 254..255 for 400 ticks; the probe calls `Block.CACTUS.tick` / `Block.SUGAR_CANE.tick` on them every tick, Rust the same
`random_tick_block`). Compare
`estate`, both players' packets and `wfill`. Expected: identical; any difference is a new porter slice in `lightning.rs` /
`random_ticks.rs` only.
