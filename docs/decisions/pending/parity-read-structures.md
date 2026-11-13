# Parity reading audit: generated structures and their contents (2026-11-12, read-only)

Scope: with every extension off, the Rust structure code (`crates/mc-core/src/structure/`, `feature.rs` dungeon and bonus chest,
`item.rs` loot, `populate.rs`, `world.rs` chunk scan, `world/dimension.rs`, `world/monsters.rs` structure queries) against
`reference/src/server` (`world/gen/structure/*`, `DungeonFeature`, `BonusChestFeature`, `ServerWorld.placeBonusChest`, the
overworld / nether / flat chunk generators). No cargo, no oracle run. Every item needs a probe before any fix (parity lane,
`docs/ref/PARITY.md`). The Studio custom structures (ST-4), blending (WG-C3), custom biomes (WG-F4) and Beta regions were only
checked for leaks into the vanilla path: they make no Random draw and change nothing when their inputs are `None`/empty.

## Coverage found (oracle suites)
- Layout / start NBT: the `structdefault` / `structlarge` goldens (`tests/oracle_structures.rs`), `worldstructdat`, `structtemple`; villages `worldvillage*` (pop 3/36/60);
  witch huts `worldwitch`; fortress `worldnetherfortress`, `worldnetherpop49`; mineshaft `worldmineodd`, `worldcavespider`;
  bonus chest `worldbonus*` (9 seeds + flat + large); population with dungeons `worldpopvan`, `worldpopring`.
- Thin or none: chest / dispenser / minecart contents of mineshafts, strongholds (library, corridor, crossing) and fortresses;
  stronghold end portal frame eye flags; desert villages; village `size` > 0 and superflat villages; worlds with
  "Generate Structures: OFF" in the Nether.

## Suspected mismatches (crashes first)

| # | Rust file:line | Java method | What differs | How a player notices | Confidence | Suggested oracle probe |
|---|---|---|---|---|---|---|
| 1 | `world.rs:1910` (`expect` in `scan_structures`), `populate.rs:1104` (`structures[0].take()`) | `NetherChunkGenerator.populateChunk` -> `StructureFeature.place(world, random, cx, cz)` iterating `structures.values()` | While a feature is taken out for post-processing, any nested chunk generation panics in Rust. Java only throws `ConcurrentModificationException` when the nested chunk's 17x17 scan `put`s a NEW start; otherwise it carries on. The only vanilla way in found: the castle entrance (NeCE) lava, placed with `scheduledUpdatesAreImmediate` (`do_ticks_immediately`), flowing toward a chunk not generated yet. | Server crash in the Nether where vanilla keeps running (rare layouts only) | low (needs a rare layout; the reach of the lava flow was not traced) | Seed search for NeCE pieces whose lava cell is within 1 block of the population box edge with air beside it; generate there in both games and compare |
| 2 | `world/dimension.rs:95-97` (the Nether copies the overworld's `place_structures`), gate at `world.rs:1838` / `world.rs:1934` | `NetherChunkGenerator.getChunk` (l.206), `populateChunk` (l.335), `placeStructures` (l.453): `fortress.place(...)` unconditionally | With "Generate Structures: OFF" (`generate-structures=false`), vanilla still makes nether fortresses (and their blaze / wither skeleton spawn list). Rust makes none: the scan that creates starts is gated, so `populate_nether` has nothing to place. Nothing in DECISIONS or the pending decisions explains it (it came in with `c8c90f6d8`, the two-dimension skeleton). | A no-structures world has no fortresses: no blaze rods, no way to reach the End | high (code read on both sides) | `worldnetherfortress` / `worldnetherpop49` with map features off: generate nether chunks -40..40 around a known fortress seed, compare `data/Fortress.dat` and the blocks |
| 3 | `stronghold.rs:248` | `StructureManager.getPieceFromNbt` "SHRT" | Rust panics on a saved `SHRT` piece; Java reads a RightTurn. Vanilla never writes one (`RightTurn.of` builds a LeftTurn). | A hand-edited save only: crash instead of a load | low | none needed |
| 4 | `crates/mc-jvm/src/java_math.rs:88` (`cos`/`sin` used by `structure/mod.rs:1406`) | `Math.cos`/`Math.sin` in `StrongholdStructure.isFeatureChunk` | The x87 `fcos`/`fsin` model runs only on Linux builds; a Windows build uses the strict functions. A 1-ulp difference matters only if `cos(angle) * d` lands on a .5 rounding edge. Known platform choice (`LINUX_X87`), listed for the owner of `mc-jvm`. | Practically never: one stronghold off by a chunk on a Windows build | low | none practical; a sweep of 10^6 seeds comparing both formulas would find any hit |

Equal on both sides (not mismatches, listed so nobody re-reads them): an unknown start or piece id (`structure/mod.rs:671`,
`:793`) panics where Java keeps a null and crashes on first use; a malformed `BB` / mineshaft room entry panics where Java throws
`ClassCastException`; the dungeon spawner `panic!` (`feature.rs:866`) cannot be reached (the centre was cleared to air just before).

## Read and found matching
- **Feature core** (`structure/mod.rs`): `Generator.place` seeding (`nextLong` a, b; `x*a ^ z*b ^ seed`, range 8) for both the
  scan and `findNearestPosition`; `place` draws `nextInt()` only for chunks not in the map; `ChunkPos.toLong`; the JDK 8
  `HashMap<Long>` iteration order for population, `isInside` (witch hut), `findStructure` and the `isInsideBounds` quirk (only
  the first valid start is asked, `monsters.rs:359`); saved-data load order (compound order) and the `[x,z]` keys;
  `findNearestPosition` (int squared distance, first of equals, stronghold potential positions at y 64, none before the
  positions were computed).
- **StructureBox / StructureStart / StructurePiece**: `orient`, both `intersects`, `union`, `contains`, centres, the 4-int
  constructor's y 1..512, the 6-int array rule; `findBounds`, `moveBelowSeaLevel`, `moveBetweenYCoords` (draw only when there is
  room), `postProcess` removing failed pieces in order; `transformX/Y/Z`, `setBlockWithMetadata` (flag 2, clipped),
  `getBlock`, `fillWithOutline` (both), `fillRandomlyWithOutline` (draw before the air test), `setBlockWithThreshold`,
  `placeUpperHemisphere` (float math), `bordersOnLiquids`, `fillColumnDown`, `fillAirColumnUp`, `placeChestWithLoot`,
  `placeDispenserWithLoot`, the stone brick picker.
- **Loot** (`item.rs:112-150`): `WeightedPicker.pick`, `LootEntry.addLoot` (count drawn even when min == max, oversize counts
  split into singles, slot `nextInt(27)` / `nextInt(9)`), `EnchantedBookItem.createLoot` (enchantment, then level). With no
  content pack and no `MC_LOOT_FORCE_TABLES`, `world.loot_table` is `None`, so every site takes its legacy 1.6.4 entries.
- **Dungeons** (`feature.rs:771`): size draws, the opening count 1..5, the clear / wall / mossy floor loop (`nextInt(4)` per solid
  floor cell), two chests x three tries with the book drawn after the chest is set, 8 picks, `pickDungeonType` (skeleton, zombie
  x2, spider), all 15 loot rows; the 8 tries per chunk after the lakes in `populateChunk`.
- **Bonus chest** (`feature.rs:1027`, `server.rs:54`): the world Random (shared `Rc`), 10 tries, the leaves / air walk-down, four
  tries, 10 picks, the torch support test at (x - 1, y - 1, z) for all four sides (bug kept), all 9 loot rows.
- **Population order**: mineshaft, village (its result suppresses both lakes), stronghold, temple; superflat's feature order
  (village with size 1, biome_1, mineshaft, stronghold) and `distance` minimum 9.
- **Villages** (`village.rs`): the 9 weights and limits, `updateTotalWeight` once before 5 tries, the previous-piece rule,
  lamp post fallback, roads (`findSize`, 112-block limit, parent depth kept, biome check), start validity (> 2 non-road
  pieces), grid salt 10387312, every building's block order, crop draws, door hinges, the blacksmith chest (17 rows, `3 +
  nextInt(6)` before the placement check), villager professions and the clip break, NBT keys.
- **Strongholds and mineshafts** (`stronghold.rs`, `mineshaft.rs`): ring Random, `Math.round` edge, `findBiome` sharing the
  Random, the 12 biomes, the `i == spread` quirk; piece weights / limits (library depth > 4, portal room > 5), forced
  five-way crossing, retry until a portal room exists, the 12 eye frames (`nextFloat() > 0.9F`), silverfish spawner, library
  (tall variant, two chests), the three loot tables; mineshaft start (`nextDouble() < 0.01 && nextInt(80) < max(|x|,|z|)`), piece
  choice, depth 8 / 80 blocks, corridor rails / webs / supports / torch thresholds, the cave spider spawner flag, two chest
  minecarts, 13 loot rows.
- **Fortresses, temples, witch huts** (`fortress.rs`, `temple.rs`): fortress grid (chunk >> 4, `nextInt(3)`, 4 + `nextInt(8)`),
  13 piece weights / limits / connector rule, 5 tries, depth 30, 112-block limit, all 14 piece builds, blaze spawner flag,
  nether wart room, loot (`2 + nextInt(4)` only when in the box), spawn list rule; temples: salt 14357617, the five biomes,
  pyramid layout / TNT / book-before-count, jungle cobblestone picker, tripwire meta, two dispensers with 2 arrow picks,
  levers / pistons / repeater; witch hut layout and witch at +0.5.

## Probe ideas for the coverage gaps
1. Populated region over a mineshaft and a stronghold: dump chest minecart / chest inventories, spawner types and the 12 frame
   metadata (only the layout is pinned today).
2. A desert village seed (and one whose start is in desert hills) in `worldvillagepop`.
3. Superflat preset `village(size=3 distance=9)`: start NBT and blocks.
4. Item 2 above (Nether with map features off).
