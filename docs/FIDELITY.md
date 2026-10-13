# Fidelity hazards

Each hazard: how we handle it, and the test that guards it. "Planned" = not yet covered by a test.

## Reference build hazards (Phase 0, found so far)

| # | Hazard | Handling | Test |
|---|--------|----------|------|
| R1 | Remapping changes code | Only names change; metadata attributes are added | `verify`: named→official round-trip is instruction-identical to Mojang's jars (client 13,264 / server 36,128 methods) |
| R2 | Package split breaks package-private overrides/access (wrong method dispatched, IllegalAccessError) | AccessWidener: package-private/protected → public, private untouched (DECISIONS D5) | `verify`: widening changes access flags only; named client joins a server with 0 GL errors, same as original |
| R3 | Decompiled source binds to a different overload than the original | Fixes checked against original bytecode (e.g. `Gson.fromJson(JsonElement, Type)`) | `verify` ops report (`reference/verify/*-recompiled.txt`) |
| R4 | Decompiler restructures control flow / merges or swaps variables | Cannot be proven by bytecode diff ("flow-only" bucket ignores locals and jumps) | Planned: Phase 1 oracle differential tests |
| R5 | javac 8 vs Mojang's javac 6 codegen (qualified `new` null checks via `getClass()`, accessor naming) | Accepted: behaviorally equivalent | `verify` normalizes synthetic-member names and JDK call owners |
| R6 | Anonymous class numbering differs between builds | Names carry no runtime meaning; paired by content in `verify` | — |
| R7 | Constructor-less server `LocalConnection` | Default ctor added; dead code on dedicated server (DECISIONS D8) | — |
| R8 | Decompiler types `int` locals as `byte`/`short` → silent wrap-around (render IDs, worldgen, anvil cost) | Widen to `int` unless the original narrows; per-method solver (DECISIONS D10) | `verify`: no extra `I2B/I2S/I2C` except `(byte)(flag?1:0)`; oracle join test: 0 GL errors |
| R9 | Changing a local's type changes autoboxing (`Byte.valueOf` → `Integer.valueOf`) | Keep narrow types where values are boxed (DECISIONS D11) | `verify`: no `valueOf` owner differences; 60 s in-world run with mobs, no crash |
| R10 | Decompiler drops bridge/delegating overrides → wrong virtual dispatch (cave spider renderer) | Hand overrides; `verify` fails on missing/extra instance synthetics (D12.1) | `verify`: bridges 0 missing / 0 extra |
| R11 | Inherited fields shadow captured locals in anonymous classes (anvil coordinates) | Rename parameters; review every anonymous ctor descriptor mismatch (D12.2) | `verify`: MISSING/EXTRA `<init>` gated by baseline |
| R12 | Bytecode comparison hides reordering/operand swaps ("ops" is a multiset) | All non-identical methods count as unverified (D9 correction) | Planned: oracle tests |
| R13 | Same-named subclass/superclass fields: source binds to the wrong one (Ender Dragon renderer NPE) | `super.` per original bytecode (D21) | `verify`: FIELDREF (field accesses resolved to declaring class) |
| R14 | javac inlines `static final` constants the original read at run time (class-init timing) | blank finals + initializer blocks (D21) | `verify`: FIELDS / FIELDREF |

## Game-logic hazards (from PROJECT_BRIEF §3; all planned for Phase 1+)
1. `java.util.Random` LCG, `nextInt(bound)` rejection, `nextGaussian` caching, seeding formulas.
2. `MathHelper` sine table vs `Math`/`StrictMath`; float/double transcendental results.
3. Integer overflow, division/modulo signs, saturating casts, shift masking, float vs double promotion.
4. `HashMap`/`HashSet` iteration order, `TreeSet` scheduled ticks, removal during iteration.
5. Update ordering: entities, tile entities, scheduled/random ticks, lighting, chunk load/unload.
6. Threading/timing: integrated server thread, async chunk IO, wall-clock tick catch-up.
7. Entity ID counters, offline UUID/name identity, static state.
8. Packet ordering and field encodings (protocol 78).

## Rust port (status per subsystem; golden data from the named jar, `tools/scripts/oracle.py`)

| Subsystem | Rust | Golden suite | Status |
|-----------|------|--------------|--------|
| `java.util.Random` (all methods, setSeed, Gaussian cache) | `mc_jvm::JavaRandom` | `random` (23,882 calls, 12 seeds) | **identical** (debug + release) |
| `StrictMath.log` (fdlibm, incl. NaN bits) | `mc_jvm::strict_math::log` | `strictlog` (100,021 incl. subnormals, negatives, NaN payloads) | **identical** |
| Java float/double `%` incl. NaN bits | `mc_jvm::java_frem/java_drem` | via `wrapDegrees` | **identical** |
| `MathHelper` (all methods) + 65,536-entry sine table | `mc_core::math_helper` | `math` (58,542), `sine` (65,536) + hash pin | **identical** |
| `ImprovedNoise`, `PerlinNoise` (2D + 3D, huge/inf coords, cache aliasing, buffer reuse) | `mc_core::noise` | `noise` (732 records) | **identical** except NaN sign for inf/NaN inputs (D16) |
| `java.util.HashMap<String>` order incl. TreeNode bins | `mc_jvm::JavaHashMap` | `nbtorder` (490 sequences), `hmfuzz` (800,000 ops) | **identical** |
| Modified UTF-8 (`readUTF`/`writeUTF`), DataInput/Output | `mc_jvm::{jstring, io}` | via `nbt` | **identical** |
| NBT read/write + Java exceptions, `copy()` | `mc_core::nbt` | `nbt` (643 round trips, 26 errors, 600 copies) | **identical** (OOM model, D18) |
| Lazy stream reads (`BufferedInputStream`, `InflaterInputStream`, `GZIPInputStream`, `DataInputStream`) | `mc_jvm::io`, `mc_core::compression` | `streamread` (572 damaged streams) | **identical** |
| level.dat loading (`WorldData`, `loadData` fallback) | `mc_core::level` | unit tests (semantics from source) | ported; no golden suite yet |
| GZIP / zlib (`GZIPOutputStream`, `DeflaterOutputStream`) | `mc_core::compression` (C zlib) | `compress` (166 streams) | **byte-identical** |
| `RegionFile` (Anvil) incl. vanilla bugs | `mc_core::region` | `region` (13 sessions, 88 writes, 338 reads) | **identical files** (save times masked) |
| Biome layers (`Layer.init`, all 16 layers incl. Voronoi; default / largeBiomes / default_1_1) | `mc_core::biome_layer` | `layers` (210 full areas), `layerhash` (1,080 areas, 17.7M cells, every reachable id) | **identical** (D22; vanilla's cross-thread IntCache race not reproduced) |
| Biome table (fields worldgen reads) + `BiomeSource` (temperatures, downfalls, noise/block biomes, `getBiome`, `isBiomeWithin`, `findBiome` incl. Random use) | `mc_core::{biome, biome_source}` | `biomesrc` (23 biomes, 1,344 records) | **identical** |
| Overworld raw chunk generation: `buildTerrain`, `generateHeightMap`, `buildSurfaces`, caves, ravines (`getChunk` blocks + biome ids) | `mc_core::overworld` | `terrain` (210 chunks x 4 stage hashes + 63 full arrays, chunk coords up to +-1.87M), `terrainbiomes` (183 chunks centred on every biome) | **identical** (D23) |
| Block registry: all static block data + 33 Materials (`Block.<clinit>`) | `mc_core::block` (generated table, D24) | `blocks` (163 blocks x 40 properties, 4,096 static-array slots) | **identical** |
| Chunk sections, `populateHeightMap` (height map, sky light), Anvil chunk NBT write/load incl. damaged data | `mc_core::chunk` | `chunknbt` (24 states, 24 byte-identical writes incl. ticks, 264 loads incl. no-sky worlds and partial tick loading: 156 ok / 24 null / 84 exact exceptions) | **identical**; chunks with entities/block entities refused until entities are ported (D24) |
| World block access, `setBlockWithMetadata` (no callbacks yet), height-map updates, light engine (`checkLight`/`updateLight`) | `mc_core::world` | `worldlight` (1,159 edits on the live server world, inside and at the edge of the loaded area: state hash after each + 40 final chunks byte-identical) | **identical** (D26); callbacks/neighbour updates/chunk loading guarded |
| Scheduled ticks (`scheduleTick`/`loadScheduledTick`, TreeSet order, dedup), `getMaterial`, `getSurfaceHeight`, FallingBlock.onAdded; `VeinFeature`, `BlockPatchFeature`, `ClayPatchFeature` | `mc_core::{world, feature}` | `worldfeatures` (160 placements + 150 scheduleTick calls on the live server world: blocks/light/ticks after each) | **identical** (D27) |
| Plant features (flowers, mushrooms, tall grass, dead bush, sugar cane, cactus, pumpkin, lily pad) + their survival rules, `getActualLight`, `hasSolidTop`, `setBlockMetadata`, `LeavesBlock.onRemoved` | `mc_core::{feature, block_logic, world}` | `worldfeatures` (240 plant placements + 25 leaves removals, same per-step checks) | **identical** (D27) |
| Trees: oak, small jungle (vines, cocoa), birch, spruce, pine, swamp, jungle bush; `LogBlock.onRemoved` | `mc_core::tree` | `worldfeatures` (190 trees on prepared spots, 2,874 vines, 17 cocoa) | **identical** |
| Lakes (water, lava; boundary check, grass/mycelium regrowth, lava rim, freezing), `getBiome`, `canFreeze` | `mc_core::{feature, world}` | `worldfeatures` (120 lakes incl. 36 on prepared boxes under painted cold / mushroom / 0.2 / unregistered biomes) | **identical**, incl. Random state; mutation-checked (D32) |
| Items (registry, generated), enchantments, loot (`WeightedPicker`, `LootEntry.addLoot`, enchanted books), `ItemStack` NBT | `mc_core::{item, item_table}` | `items` (333 items, 22 enchantments, 15 loot entries, 400 chests byte for byte) | **identical** (D34) |
| Block entities (chest, mob spawner) + chunk map order, `ChestBlock` callbacks, `updateNeighborComparators`; dungeons | `mc_core::{block_entity, world::block_entities, feature}` | `worldfeatures` (210 dungeon attempts, 48 placed, 33 adjacent chests; 83 block entities compared as NBT after each op) | **identical**; mutation-checked (D34) |
| `populateChunk`'s snow and ice pass: `getPrecipitationHeight`, `canFreeze`, `canSnowFall`, snow layer `canBePlaced` | `mc_core::{populate, world}` | `worldfeatures` (24 passes under painted biomes: 50 ice, 1,268 snow layers) | **identical** (D35) |
| Neighbour updates, immediate ticks, liquids (`LiquidBlock`, `LiquidSourceBlock`, `FlowingLiquidBlock`), `FallingBlock.tryFall`; liquid falls and pockets | `mc_core::{world::liquid, feature}` | `worldfeatures` (80 falls incl. 30 natural springs and 40 prepared rooms, 12 pockets) | **identical**, incl. the shared `spread` array quirk; mutation-checked (D33) |
| Big oak (persistent per-biome state, D31), giant jungle tree, huge mushrooms | `mc_core::tree` | `worldfeatures` (264 placements: 119 big oaks with the instance height after each, 66 giant trees, 79 huge mushrooms; incl. y 240..255 and the clearance boundaries) | **identical**, incl. the `Random` state after every placement (all 879 feature placements); mutation-checked (D31) |
| `StrictMath.sin/cos` (fdlibm) | `mc_jvm::strict_trig` | `javamath` (80,032 values) | **identical**; `Math.sin/cos` JIT variance accepted (D29) |
| Whole world after spawn-area generation + population (original server, D25) | (acceptance target) | `worlddefault`, `worldlarge` (1,253 chunks) | biome arrays **identical**; structures pending |
| Structures: framework, start map order, start checks (all types), mineshafts; torches, rails, signal queries (D38) | `mc_core::{structure, world::rails}` | `structdefault`, `structlarge` (layouts), `worldfeatures` (18 post-processed), `worlddefault` + `worldlarge` with structures | **identical** (mineshafts); villages, strongholds, temples pending |
| Temples (desert pyramid, jungle temple, witch hut) + unpowered redstone placement: wire, tripwire, hooks, piston check, repeater, lever, plates, dispenser block entity (D40) | `mc_core::{structure::temple, world::redstone}` | `worldfeatures` (60 temples), `worldseed2`, `worldseed53`, `worldseed38` (whole worlds with temples), `structlarge` (layouts) | **identical**; powered paths reviewed, not exercised |
| Villages: layout + all pieces, doors, ladders, farmland, crops, furnaces (D41) | `mc_core::{structure::village, world::village_blocks}` | `structlarge` (layouts), `worldseed3`, `worldseed60`, `worldseed36`, `worldseed138` (whole worlds with villages) | **identical** |
| Server tick loop without players: weather, darkness, time, scheduled ticks, World.random (drops, fizz, lava) (D42) | `mc_core::world::{tick, drops}` | `worldticks` (400 ticks), `worldticks53` (600), `worldticks3` (24,100: day and night) | **identical** per tick + final chunks; World.random seeded before ticking (generation-time state needs entities) |
| Fire: tick, burning, spreading; still lava setting fire (D43) | `mc_core::world::fire` | `worldfire` (seed 3: 60 fires, 1200 ticks) | **identical** per tick + final chunks; TNT ignition and portals refused |
| Random ticks around a player, light gaps, cave sound, ticking-chunk order (HashMap tree bins with identity hashes) (D44) | `mc_core::world::{tick, random_ticks}`, `mc_jvm::hash_map` | `worldplayer` (600 ticks), `worldplayer24` (6000) | **identical** per tick + final chunks; identity hashes injected from the original |
| Saplings (all trees, notify flags 3), stems + fruit, nether wart (D45) | `mc_core::world::random_ticks`, `mc_core::tree` | `worldplants` (600 plantings + 200 targeted set-ups, 12,000 ticks) | **identical** per tick + final chunks; 21/21 mutants caught |
| Population animals (species via World.random, positions, yaw, sheep colours) and World.random after generation (D47) | `mc_core::populate::spawn_animals` | `worlddefault`, `worldlarge`, `worldseed2/53/38/3/60/36/138/4s`; the 9 tick suites start from it | **identical**: 1,460 animals, World.random state in all 10 worlds |
| Ticking entities: `Entity.move`, block collision boxes, falling blocks, the idle timeout (D48) | `mc_core::entity`, `mc_core::world::entities` | `worldfalling`, `worldfalling42` (1300 ticks, 6522 falling blocks, targeted set-ups) | **identical** every tick + final chunks; 12/15 mutants caught, 3 equivalent |
| Item entities: water flow drag, lava / fire / cactus damage, push-out, merging, friction, despawn; chunk entity sections (D49) | `mc_core::world::items` | `worldfalling`, `worldfalling42` with item targets | **identical** every tick (item hash) + final chunks; 21/24 mutants caught |
| Primed TNT, explosions (rays, block set order, entity damage / knockback, ray-traced density, drops with chance, chains) (D50) | `mc_core::world::explosion` | `worldtnt` (16 sites, 400 ticks) | **identical** every tick + final chunks; 14/17 mutants caught |
| Thunderstorms: lightning bolts from the random-tick LCG (D51) | `mc_core::world::tick` | `worldthunder` (18000 ticks) | **identical**: 18 bolts, every tick + final chunks |
| Block shapes read directly: ray hit points / faces, collision boxes, leftover bounds of stairs, cake, walls, slabs, fences, panes, snow, torches (D58) | `mc_core::world::{explosion, entities}` | `worldshapes` (314 set-ups, 31,400 rays, 12,560 box queries) | **identical**; 9/9 shape mutants caught |
| Redstone torches, repeater ticks, willTickThisTick; random circuits with clocks, burn-out, locking (D59) | `mc_core::world::redstone` | `worldcircuits` (60 areas, 300 ticks after a warm-up) | **identical** every tick + final chunks; 20 burn-outs; 8/11 mutants caught |
| Snowballs from dispensers (ThrownEntity), atan2, entity Randoms by construction order (D69, D70) | `mc_core::world::projectiles`, `mc_jvm::strict_trig` | `worlddispensers` (boot Random), `javamath` | **identical** every tick; 8/11 mutants caught (3 equivalent / unexercised) |
| Arrows from dispensers (ArrowEntity: sticking, release, pass-through ray trace) (D71) | `mc_core::world::projectiles` | `worlddispensers` (boot Random) | **identical** every tick; 14/14 mutants caught; entity hits (TNT targets, D72) 6/6 |
| Bats: LivingEntity / MobEntity tick, travel, controls, stepping, suffocation damage, Math.random pinned (D73, D74) | `mc_core::world::mobs` | `worldbats` (boot Random) | **identical** every tick (41 bats, 400 ticks); 30/30 mutants caught |
| Chickens: goal selector, path finding, navigation, controls, pushing, step sounds, death drops (D75) | `mc_core::world::{ai, mobs}` | `worldchickens` (boot Random) | **identical** every tick (37 chickens, 400 ticks); 40/40 mutants caught |
| Pigs, cows, sheep (eat grass): animals by kind, data-driven goal selector (D76) | `mc_core::world::mobs` | `worldanimals` (boot Random) | **identical** every tick (1100 ticks, up to 44); 12/12 mutants caught; fall damage and deaths (D77) 6/6 |
| Skeletons, creepers: sunlight avoidance / escape, fuse (D79) | `mc_core::world::mobs` | `worldmonsters` (boot Random) | **identical** every tick (1100 ticks); mutants pending (D80) |
| Redstone I/O and contraptions: quasi-connectivity, pulse shaping, clocks, plates / weighted plates, buttons, levers, tripwire, note blocks, trapdoors, daylight sensors (D81) | `mc_core::world::{redstone, redstone_io, pistons}` | `worldredstone` (96 areas, 600 ticks) | **identical** every tick; 29/41 mutants killed, the rest equivalent / covered elsewhere / unexercised (D81) |
| Spiders (old AI, wall climbing, cobwebs) and lava / drowning / void damage, burning animals fleeing (D82) | `mc_core::world::{mobs, ai}` | `worldspiders`, `worldhazards` (boot Random, 1100 ticks) | **identical** every tick; mutants pending |
| Squids: liquid-drag `isInWater()`, tentacle cycle, drowning out of water (D83) | `mc_core::world::mobs` | `worldsquids` (boot Random, 1100 ticks) | **identical** every tick; mutants pending |
| Network packets: codec, `getSize`, field dump, truncation errors for all 82 registered ids (D84) | `mc_net` | `packets` (random fills, rewrite, 40 variants + cuts) | **identical**: 3931 records; mutants pending |
| A player joins: login packets, chunk map, 5 chunks / tick, block change packets, keep-alive, time sync (D85) | `mc_server` | `worldjoin` (300 ticks, 4429 packets + `World.random` per tick) | **identical** (tracker included for players, items, falling blocks); mutants pending |
| Player movement: `handlePlayerMove`, `tickPlayer`, hunger, chunk map moves, chunk unload + reload from NBT (D86) | `mc_server`, `mc_core::world::players` | `worldfly` (400 ticks, 14503 packets + player state + `World.random` per tick) | **identical** (mob tracker packets excluded); mutants pending |
| Second player joins / leaves; chat; client state packets (D89, D93, D94) | `mc_server::{lib, chat, handler}` | `worldtwo`, `worldchat`, `worldactions` | **identical** on both connections; join/leave mutants 12/27 killed, survivors equivalent |
| Digging, pickup, placing, inventory menu + crafting result slot (D90-D92, D98) | `mc_server::{interact, menu_net}`, `mc_core::{world::mining, inventory, menu}` | `worlddig`, `worldpickup`, `worldplace`, `worldmenu` | **identical** on both connections; mutants pending |
| Tools (mining speed, wear, breaking; D99), crafting tables and chests (D100, D101) | `mc_core::{tool_table, world::{mining, chests}, menu}`, `mc_server::menu_net` | `worldtools`, `worldtable`, `worldchest`, `recipes` (710 tool entries) | **identical** on both connections; mutants pending |
| Crafting results (`CraftingManager.getResult`, D97) | `mc_core::{crafting, recipe_table}` | `recipes` (266 recipes, 5525 grids) | **identical** (3 map upscalings not ported) |
| Damage, death and respawn; containers scattering; eating; furnaces; experience orbs; animals around players (D102-D107) | `mc_server::{respawn, menu_net, tracker}`, `mc_core::world::{mining, block_entities, orbs, mobs, ai}`, `menu` | `worlddeath`, `worldbreakchest`, `worldeat`, `worldfurnace` (480 ticks), `worldorbs` (160 ticks, entity states), `worldtempt` (220 ticks, entity states) | **identical** on both connections; mutants pending |
| Natural spawning: animals, bats, squid (D108) | `mc_core::world::spawner` | `worldspawning` (220 ticks, entity states and Randoms, the spawner map's identity hashes) | **identical** on both connections; mutants pending |
| Players attacking mobs: damage, knockback, sounds, fleeing, kills, drops, experience (D109) | `mc_core::world::{combat, mobs}`, `mc_server::interact` | `worldattack` (200 ticks, entity states) | **identical** on both connections; mutants pending |
| Breeding: love, mating, babies growing and following (D110) | `mc_core::world::{mobs, combat}` | `worldbreed` (400 ticks, entity states) | **identical** on both connections; mutants pending |
| Shearing, milking, saddles (D112) | `mc_core::world::{combat, entities}` | `worldshear` (200 ticks, entity states) | **identical** on both connections; porter's own mutants killed; full mutants pending |
| Signs: placing, editing, breaking (D113) | `mc_core::world::signs`, `mc_server::{interact, handler}` | `worldsigns` (160 ticks, entity states) | **identical** on both connections; mutants pending |
| Doors, trapdoors, gates, levers, buttons by right-click (D115) | `mc_core::world::{mining, redstone_io}` | `worlddoors` (160 ticks, entity states) | **identical** on both connections; mutants pending |
| Zombies vs players: targets, melee, mob damage, killing zombies (D117) | `mc_core::world::{targets, mobs, combat, mining}` | `worldzombieattack` (300 ticks, entity and player states) | **identical** on both connections; mutants pending |
| Bows and arrows (D116) | `mc_core::world::projectiles`, `mc_server::{interact, tracker}` | `worldbow` (200 ticks, entity states) | **identical** on both connections; 23/27 mutants killed |
| Note blocks, repeaters, comparators, cake, pots, jukeboxes, dragon eggs by right-click (D118) | `mc_core::world::{block_use, mining, redstone}` | `worldblocks2` (200 ticks, entity states) | **identical** on both connections; 17/24 mutants killed |
| Target selector guards: revenge without sight, losing / re-acquiring the target (D119) | `mc_core::world::targets` | `worldzombiewall` (360 ticks, entity and player states) | **identical** on both connections |
| Skeletons shooting players, arrows hitting players (D120) | `mc_core::world::{projectiles, mobs, mining}` | `worldskeleton` (300 ticks, entity and player states) | **identical** on both connections; mutants pending |
| Player damage and death: lava, fire, drowning, cactus, suffocation, starvation, mob / arrow / explosion kills, fall messages (D128) | `mc_core::world::{hazards, mining, players}`, `mc_server::tracker` | `worldsurvival` (970 ticks, 9 deaths), `worldsurvival2` (1790 ticks, 14 deaths) | **identical** on both connections; mutants 23/30 |
| Client survival: damage, HUD bars, death screen, respawn, eating (D131) | client `survival`, `death` over `mc_core::world::{hazards, walk}` | unit tests, screenshots | server half oracle-tested (D127, D128) |
| Block placement, part I: 70 plain and subtype block items (D135) | `mc_core::world::mining` | `worldplaceblocks` (300 ticks) | **identical** on both connections; part II (oriented / block-entity blocks) pending |
| Right-click on air: no-op items, sword blocking start, milk bucket (D136) | `mc_core::world::mining`, `mc_server::interact` | `worlduseair` (200 ticks) | **identical** on both connections |
| Armour, sword blocking, equipping (D132) | `mc_core::world::mining`, `mc_server::interact` | `worldsurvival2` | **identical** on both connections |
| Natural monster spawning, slimes, endermen, spiders (D133) | `mc_core::world::{spawner, monsters, old_ai}` | `worldnightspawn` (889 ticks) | **identical** on both connections; mutants 10/30 |
| Mining hooks, part I: leaves / grass / vine shears, tripwire, note, ice, snow, redstone ore, TNT, diodes, doors, stairs (D134) | `mc_core::world::{mining, drops}`, `mc_server::interact` | `worldmining` (380 ticks) | **identical** on both connections; cake, egg, skull, infested, piston head pending |
| Client entity models: mobs, players, items, orbs, arrows, TNT (D137) | client `entity_model`, `entity_render` | model-geometry unit tests, screenshots | looks vanilla by eye; no pixel diff |
| Block placement, part II: oriented, special and item-placed blocks, 116 ids (D138) | `mc_core::world::{mining, pistons, rails}` | `worldplace2` (660 ticks) | **identical** on both connections |
| Q drop, non-op chat commands, stew (D139) | `mc_server::{interact, chat}`, `mc_core::world::mining` | `worldmpbasics` (200 ticks) | **identical** on both connections |
| Throwing snowballs, eggs, ender pearls (D141) | `mc_core::world::projectiles` | `worldthrow` (300 ticks) | **identical** on both connections |
| Launcher profiles, skins, capes, texture packs, world report (D142) | `launcher`, client `skins`, `resources` | unit tests, pack overlay screenshot | skins / capes not visually checked |
| Buckets, flint and steel, hoes, bone meal (D145) | `mc_core::world::{tools, mining, explosion, liquid}` | `worldbuckets`, `worldtooluse`, `worldbonemeal` | **identical** on both connections |
| Unported entities / block entities kept verbatim (D144) | `mc_core::{chunk, world::storage}` | unit tests + `check_unported_entities.py` (original re-save) | counts identical |
| Wolves, horses, mooshrooms incl. population (D143) | `mc_core::world::{pets, horses}` | 5 scenarios + `oracle_population_pets` | **identical**; riding / tame horses pending |
| Status effects, food effects, golden apples, milk (D148) | `mc_core::world::effects` | `worldeffects` (600 ticks) | **identical** on both connections |
| Block entities removed with their block (D147) | `mc_core::{world, chunk}`, `world::block_entities` | `worldblockents` (saved chunks) | **identical** |
| Client renderers: wolves, horses, mooshrooms, held items, armour (D149) | client `animal_models`, `equipment_render` | unit tests, screenshots | looks vanilla by eye |
| Weapons and tools: attack-damage modifiers, enchantment damage, crits (D152) | `mc_core::world::{combat, mobs, monsters}` | `worldarmed` (540 ticks) | **identical** on both connections |
| Enchanting table, enchanted books, the client screen (D126) | `mc_core::{enchant, menu, world::enchanting}`, `mc_server::menu_net` | `worldenchant` (400 ticks) | **identical** on both connections |
| Villagers: spawning, AI, villages, trading (D150) | `mc_core::{village, world::{villagers, trade}}` | 4 village scenarios, `worldtrade`, population | **identical** on both connections |
| Iron / snow golems, villager combat, zombie villagers, siege (D157) | `mc_core::world::{golems, zombies, siege, villagers}` | 11 golem / zombie suites + NBT | **identical** |
| The Nether: portals, second dimension, travel, pigmen (D156) | `mc_core::world::{portal, dimension}`, `mc_server::dimension` | 8 suites + `check_nether_export.py` | **identical**; original re-saves the port's Nether unchanged |
| The Nether part II: ghasts, magma cubes, blazes, fortresses, portal transfer of items / mobs (D158) | `mc_core::world::{nether_mobs, dimension}` | 7 nether suites + `netherpop49` | **identical** |
| Client renderers: villagers, golems, Nether mobs, fireballs; trade screen (D159) | client `mob_models`, `container_screens::trade` | unit tests, screenshots | looks vanilla by eye |
| Potions, brewing stands, glass bottles, cauldrons (D162) | `mc_core::{potion, world::{potions, brewing}}` | 4 suites (up to 1900 ticks) | **identical** on both connections |
| Vehicles: minecarts, boats, riding pigs and horses (D160) | `mc_core::world::{vehicles, boats, pig_ride, horse_ride}` | 6 suites | **identical** on both connections |
| Paintings, item frames, anvils, ender chests, beacons, flower pots (D164) | `mc_core::{anvil, world::{hanging, anvil, beacon}}` | 6 suites | **identical** on both connections |
| The End: portals, dimension, crystals, the dragon, the exit (D163) | `mc_core::world::{the_end, dragon}` | 5 suites + `check_end_export.py` | **identical**; original re-saves the port's End unchanged |
| Dispenser behaviours, spawn eggs, xp bottles, fireworks, fire charges (D165) | `mc_core::world::{dispense, spawn_eggs}` | `worlddispense`, `worlduseitems` | **identical** on both connections |
| Client world rendering vs the original client: lightmap, sky, clouds, fog, RenderBlocks, block entities, rain, video settings (D155) | client `render_world`, `block_renderer`, `sky`, `weather`, `block_entity_render` | screenshot oracle, 47 scenes incl. 22 entity scenes (`screens.py`) | **pixel-identical** in all 47 |
| Horse inventory, breeding, maps (D167) | `mc_core::world::{horse_inv, maps}` | 3 suites | **identical** on both connections |
| Client survival mining: break progress, crack overlay, drops, pickup (D130) | client `mining` over `mc_core::world::mining` | unit tests (break ticks), screenshots | server half oracle-tested (packet 14); client timing by unit tests |
| Client container screens: crafting table, chest, furnace, dispenser, hopper (D129) | client `container_screens` over `mc_core::menu` | screenshots + unit tests (layout, click mapping) | layout matches by eye; no pixel diff |
| Dispenser, dropper and hopper menus (D124) | `mc_core::{menu, world::hoppers}`, `mc_server::menu_net` | `worlddispensers2` (200 ticks, entity states) | **identical** on both connections; mutants pending |
| Redstone-driven doors with a player nearby; a skeleton killed: equipment wear, experience from equipment (D123) | `mc_core::world::{redstone_io, mobs}` | `worldredstonedoors`, `worldskeletonkill` (200 ticks each) | **identical**; D115 mutants 25/40, D120 mutants 21/40 against them |
| Client HUD, survival and creative inventory screens (D121) | `client::{game, inventory_screen, creative, item_render, container}` | screenshots (no original-client capture yet), 5 unit tests | layout matches by inspection; **pixel diff pending** |
| Creepers: ignite goal, fuse, explosions hurting players / creepers, ExplosionPacket (D122) | `mc_core::world::{targets, mobs, explosion, mining}`, `mc_server::tracker` | `worldcreeper` (240 ticks), `worldcreeperwall` (220 ticks) | **identical** on both connections; mutants 15/22 |
| Beds: placing, sleeping, waking, spawn point, night skip, bed respawn (D125) | `mc_core::world::{beds, players, tick}`, `mc_server::{handler, respawn, tracker}` | `worldbeds` (270 ticks) | **identical** on both connections; mutants 18/30 |
| Player movement physics: walk, sprint, jump, sneak edge, step-up, swim, ladder, fly (D127) | `mc_core::world::{walk, mobs, entities}`, client `game.rs` | `worldwalk` (860 ticks) | **bit-identical** player state every tick; client key timers not oracle-checked; mutants 6/30 (18 survivors client-only) |
| Player files (D96), mc_serve world on disk (D95) | `mc_core::{entity_nbt, world::storage}` | player NBT in place/pickup/actions/menu; `check_world_export.py` | player NBT **identical**; the original re-saves our world unchanged |
| Entity NBT: write / read of 14 kinds, chunk unload with entities and reload (D87) | `mc_core::entity_nbt`, `world::chunk_cache` | `worldentitynbt` (93 entities), `worldfly*` (4 flights, up to the first unported entity) | **identical**; mutants pending |
| Zombies: daylight burning, fire / cactus damage with armor, monster light counter (D78) | `mc_core::world::mobs` | `worldzombies` (boot Random) | **identical** every tick (1100 ticks); 17/17 mutants caught |
| The End: raw generation, pillars, the server-saved End (D68) | `mc_core::{end, populate}` | `worldend` (10 raw + 289 saved chunks) | **identical**; 10/11 mutants caught (survivor equivalent) |
| The Nether generated and populated, fortress blocks (D67) | `mc_core::{nether, populate, structure::fortress}` | `worldnetherpop` (494 saved chunks) | **identical**; 12/12 mutants caught |
| Nether fortress layout: starts, pieces, weights, NBT (D66) | `mc_core::structure::fortress` | `worldnether` (8 grid + 300 seeded starts) | **identical** (NBT bytes, map order, Random after) |
| Nether raw generation: terrain, surfaces, nether caves (D65) | `mc_core::nether` | `worldnether` (174 chunks) | **identical**; 10/10 mutants caught |
| Bone meal from dispensers: saplings, mushrooms, stems, crops, cocoa, grass (D64) | `mc_core::world::hoppers` | `worlddispensers` (24 bone meal areas) | **identical** every tick + final chunks; 9/12 mutants caught |
| Dispensers and droppers firing (default, TNT, flint and steel), chest bounds (D63) | `mc_core::world::hoppers` | `worlddispensers` (80, 500 ticks) | **identical** every tick (658 items) + final chunks; 9/11 mutants caught |
| Hoppers, container inventories, block-entity tick order (D62) | `mc_core::world::hoppers` | `worldhoppers` (40 areas, 600 ticks) | **identical** every tick (containers, cooldowns, item entities) + final chunks; 16/19 mutants caught |
| Furnaces ticking: fuel, smelting, lit state, comparators (D61) | `mc_core::world::redstone` | `worldfurnaces` (80 furnaces, 800 ticks) | **identical** every tick + final chunks; 18/21 mutants caught |
| Comparators and analog signal sources (D60) | `mc_core::world::redstone` | `worldcircuits` (48 comparator areas) | **identical** every tick + final chunks; 12/17 mutants caught |
| Night and rain (darkness, grass death, snowfall, farmland in rain, the siege's start state) (D46) | `mc_core::world::{tick, random_ticks}` | `worldnight`, `worldrain` (6000 ticks each) | **identical** per tick + final chunks; 4/4 mutants caught |
| Fire igniting TNT; drop rules for ores, planks, sandstone, obsidian (D52) | `mc_core::world::{fire, drops}` | `worldfiretnt` (14 sites, 600 ticks, chain explosions) | **identical** every tick + final chunks |
| Pistons, block events, moving blocks and their block entity (D54) | `mc_core::world::pistons` | `worldpistons` (40 machines, 9 kinds, 600 ticks) | **identical** every tick + final chunks |
| Block entities read from chunk NBT: all block entity kinds but spawner potentials (D57) | `mc_core::chunk` | `chunknbt` loads (10 variants x 12 chunks) | **identical** re-written NBT |
| Drop rules for mineral / brick / quartz blocks, pane ray tracing (D56) | `mc_core::world::{drops, explosion}` | `worldfiretnt` (48 sites incl. a 20-block row) | **identical** every tick + final chunks |
| Powered, activator and detector rails (D55) | `mc_core::world::rails` | `worldrails` (40 lines, 300 ticks, random ticks) | **identical** every tick + final chunks |
| Population driver, decorators, chunk source, server start-up (spawn search, spawn area) without structures | `mc_core::{populate, server, world}` | `worldnostruct`, `worldnostructlarge`, `worldseed9`, `worldseed4`, `decorators` | **2,680 saved chunks byte-identical** (D36) |
| Client: window, main loop timing, title screen, font, buttons (D37) | `client`, `render-gl` | none yet (planned: screenshot diff vs the original client) | **preview for human testing**, unverified |
| Client menus: singleplayer / multiplayer / options screens, widgets, options.txt, servers.dat (D39) | `client` | unit tests only (options.txt round trip, folder names); screenshots | **preview**, ported from the sources but not differential-tested |
| New-world save written by the client: level.dat + region files (D39) | `mc_core::level::NewLevel`, `client::world_load` | `worlddefault`, `worldlarge` (level.dat bytes); one-off load + re-save by the original server (625 chunks equal) | level.dat **identical**; region content **identical** after vanilla re-save (manual check) |
| World view (free camera, simplified block renderer) (D39) | `client::{render_world, game}` | none | **preview only**, not a port of WorldRenderer |
| Everything else | — | — | not started (order: DECISIONS D13) |

Java ↔ Rust numeric rules: DECISIONS D15. Hazard 1 (Random) and the MathHelper part of hazard 2 above are now
covered by tests.

**Note (D80):** the mutant counts quoted for D71-D78 above came from a broken harness and are not valid; the
differential tests are. Re-run results so far are in D80.
