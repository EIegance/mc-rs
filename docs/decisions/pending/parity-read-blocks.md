# Parity reading audit: block ticks and block behaviour (2026-11-11, read-only)

Scope: the Rust server (`crates/mc-core/src/world/` + `block_logic.rs`, `chunk.rs`) against `reference/src/server` for
fluids, fire, plant growth, leaf decay, falling blocks, ice/snow, farmland, grass/mycelium and the random-tick
selection, every extension off. No cargo, no oracle run; each item needs a probe before any fix (parity lane,
`docs/ref/PARITY.md`).

## Coverage found
- Well covered: `oracle_ticks.rs` (400-tick seed-42 run with every saved chunk compared byte for byte, jungle variant,
  `random_ticks_match_oracle*`, `fire_matches_oracle` with 60 fires over 1200 ticks, `falling_blocks_match_oracle*`,
  `thunder`, `fire_tnt`), suites `farmland`, `firefuzz`, `firelone`, `leaves`, `liquidmix`, `flatwater`,
  `netherwater`, `squidflow`, `bonemeal`, `anvil*`, `golemsand`, `npfall`, `cauldron`.
- Thin or none: falling-block entities of other block ids (`/summon FallingSand {TileID:..}`), the locked chest (95),
  leaf decay with its 11x11x11 area not loaded (low server view-distance), dragon-egg falls, ice formation and
  snowfall in a cold biome during rain, stem fruit placement, cactus growth into a blocked cell.

## Ranked suspected mismatches

| # | Rust | Java | What differs | How a player would notice | Confidence | Probe |
|---|------|------|--------------|---------------------------|------------|-------|
| 1 | `world/entities.rs:1158` (`falling_tick_after_move`), `:1170`/`:1176`, `:1201 falling_can_place` | `FallingBlockEntity.tick`, `World.canPlace(block, x, y, z, true, 1, null, null)` | A falling block of any id other than 12/13/122/145 hits `assert!(... "landing not ported")` and the server panics; vanilla places it. Also: the drop uses damage 0 for every non-anvil block (vanilla `getDropItemMetadata(metadata)`, e.g. wool keeps its colour); `canPlace` uses the plain air/replaceable test instead of the block's own `canBePlaced(world, x, y, z, side 1)` (torch, cactus, rail ... need support); `TileEntityData` is never merged into the placed block entity. Reachable: `/summon FallingSand ~ ~ ~ {TileID:1,Time:1}` (the 1.6.4 command-block "falling structure" trick; `summon.rs:183` + `entity_nbt.rs:990` read `TileID`, `Data`, `Time`, `TileEntityData`). | Server crash when a command block or op summons a falling stone/wool/chest; once fixed: wrong wool colour on drop, torches settling in mid-air, chests without contents | high (code), impact medium | `ScenarioFallTile` / `worldfalltile.json`: summon FallingSand with `Time:1` 8 blocks up: TileID 1, 35 `Data:14`, 50 over air and over stone, 81 next to sand, 54 with `TileEntityData:{Items:[{Slot:0b,id:264s,Count:5b}]}`, and one in a 1x1 shaft over lava (600-tick drop); record per tick the landing cell id/meta, chest slot 0, item entities (id, damage) |
| 2 | `world/random_ticks.rs:91-174` (`random_tick_block`), `world/liquid.rs:385` | `AprilFoolsChestBlock.tick` (`world.removeBlock`), `Block.LOCKED_CHEST.setTicksRandomly(true)` | Id 95 ticks randomly (block table bit set, `chunk.rs` counts it) but has no arm: `tick_block` panics "tick of block 95 not ported yet". Vanilla removes the block (`setBlock(0, 0, 3)`) on its first random tick. Placeable through item 95 (`/give @p 95`; `mining.rs:1036` `canBePlaced` true). | Server crash a few minutes after someone places a locked chest | high (code), impact low-medium (needs `/give 95`) | `ScenarioLockedChest` / `worldlockedchest.json`: 64 locked chests set on the surface of the 15x15 ticking square, 4000 ticks, record per 50 ticks how many are left and `randomTickLCG` |
| 3 | `world.rs:1016` `decay_center` (per `World`), `random_ticks.rs:207-210` | `LeavesBlock.decayRegion` (field of the one static `Block.LEAVES`) | The stale centre a leaf uses when its 11x11x11 area is not loaded is the last value computed by ANY world of the JVM (overworld, Nether, End share it, and it survives quitting to the title screen and opening another world in the integrated server). Rust keeps one per `World` and starts each at 0. | Practically never: needs leaves (meta 8, not 4) ticked next to unloaded chunks (server `view-distance` < 8) right after a leaf in another dimension found no log | high (code), impact negligible | `ScenarioLeafScope`: `view-distance=4`; overworld: one log-less natural leaf ticked (centre -2); then Nether: natural leaves (sapling-grown tree, log removed with flags 4) at the loaded edge; record which leaves decay |
| 4 | `world/block_use.rs:207-214` (`dragon_egg_try_fall`) | `DragonEggBlock.tryFall` -> `new FallingBlockEntity(...)` (`Entity.random`) | The egg's falling entity keeps `JavaRandom::new(0)`; sand/gravel/anvil take `JavaRandom::new(self.entity_randoms)`. Only the oracle's pinned entity Randoms see it (vanilla is unseeded): the fizz pitch of a burning egg put out by water. | Not in play; a differential test of an egg falling through lava into water | high (code), impact test-only | add an egg through lava into water to `falling_blocks_match_oracle` setups |

## Read and found matching
- Random tick selection (`tick.rs:276-387` vs `ServerWorld.tickChunks`): ticking-set order, `random.nextInt(100000)`
  thunder then `nextInt(16)` ice/snow/cauldron with the LCG draws, 3 LCG draws per section with a nonzero count
  checked once per section, the SRV-RANDOM-TICK batching (no side effects between skipped draws), `tickAmbienceAndLight`
  LCG draw first; section counters (`chunk.rs` `set_block`, `validate_block_counters`) identical incl. the odd
  branch structure; the random-ticking id set equals the Java `setTicksRandomly(true)` classes (8, 10, 11 included).
- Fluids (`liquid.rs` vs `FlowingLiquidBlock`, `LiquidBlock`, `LiquidSourceBlock`): tick order, `adjacentSources`
  per block object, source creation (2 sources + solid or source below), lava `nextInt(4)` x4 delay only when the
  preceding conditions hold, removed liquid still spreading down / turning water below to stone, shared `spread` /
  `distanceToGap` arrays, `isLiquidBlocking` (standing sign only), `canSpreadTo`, `spreadTo` drops/fizz, tick rates
  (5; lava 30, 10 without sky), Nether lava step, `checkBlockCollisions` order (z-1, z+1, x-1, x+1, y+1), fizz draws
  (2 `World.random` floats, 16 `Math.random`); still lava random tick (fire placement); WG-PERF-1 gap cache
  equivalent (pure reads, box +-5 loaded).
- Fire (`fire.rs` vs `FireBlock`): flammability table, rain checks incl. the `z` typo, age draw, delay draw, burnout,
  humid -50 / halving, spread loop order and range, `burnNeighbor` + TNT, `onAdded` portal/delay, End bedrock,
  `doFireTick`, continuing after the `canBePlaced` removal.
- Growth (`random_ticks.rs`): crops/carrots/potatoes (`getGrowthSpeed` float math, survival first), stems (fruit side
  draw, soil), sapling (8-bit first, then `grow`: draw order, giant 2x2 search, flags 4 removal/restore, metadata on
  air), nether wart (draw before survival), cocoa (`World.random`, stage math), sugar cane/cactus (height, age 15,
  cactus `neighborChanged` at y+1), mushrooms (count loop order, 4 hops, `canSurvive`), vines (every branch,
  `y < 255` / `y > 1`, crowding), plants' `canSurvive`/`canBePlaced` in `block_logic.rs`.
- Leaves: decay BFS equals the 4-pass fill (min distance, same reads, no draws), `breakLeaves` drops (sapling chance
  20/40, apple 200), leaves/log `onRemoved` flagging.
- Grass/mycelium spread and death, `getRawBrightness` / `getActualLight` (neighbour light order, null section).
- Farmland: `isNearWater` box, rain at y+1, drying, crop list, `neighborChanged`, trample draw and mobGriefing order,
  the landing-block lookup (fence/wall/gate render types).
- Ice/snow: melt thresholds (11 - opacity 3; 11), Nether ice removal, drops (layer 0, block 4 snowballs), ice
  mined by player, `canFreeze`, `canSnowFall` (snow `canBePlaced` with the instance `isSolidRender`).
- Falling blocks (sand/gravel/anvil/egg): `tryFall` incl. `fallImmediately` re-place without metadata, entity
  spawn at float centre, gravity/drag, first-tick removal, landing, 100/600-tick drops, anvil damage and wear,
  dragon-egg teleport draws.
- Extension leaks: none on the vanilla path (bands gated by `bounds.has_bands()`/`is_vanilla()`, Deep ambience by
  `min_y < 0`, sponge by its backport flag, `simulation_distance` defaults to 7, `plants_ignore_light` is
  population-only).
