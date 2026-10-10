# Handoff — state of the Rust rewrite and how to continue

Written 2026-10-10 for the next agent picking this up. Read in this order: `CLAUDE.md` (hard rules + commands),
this file, `docs/PROGRESS.md` (session log), `docs/DECISIONS.md` (D1–D30, the why behind everything),
`docs/FIDELITY.md` (what is verified and how). `docs/PROJECT_BRIEF.md` has the long-term roadmap.

## 1. Where things stand

Goal: a bug-for-bug Rust port of Minecraft Java 1.6.4 (server + client), verified against the original jar.

**Done and verified identical to the original** (each has a differential test against golden data recorded
from Mojang's original jars; see FIDELITY.md for numbers):

| Area | Rust | Golden suites |
|---|---|---|
| Java semantics: `java.util.Random`, `StrictMath.log/sin/cos`, float `%`, Java strings / modified UTF-8, `HashMap` iteration + JDK 8 tree bins (generic `JavaKey`), JDK 8 stream classes | `crates/mc-jvm` | random, strictlog, javamath, nbtorder, hmfuzz, streamread |
| MathHelper + sine table, Perlin/Improved noise | `mc-core::{math_helper, noise}` | math, sine, noise |
| NBT, gzip/zlib (byte-identical), region files, level.dat loading | `mc-core::{nbt, compression, region, level}` | nbt, compress, region, streamread |
| Biome layers, biome table, BiomeSource | `mc-core::{biome_layer, biome, biome_source}` | layers, layerhash, biomesrc |
| Overworld raw generation: terrain, surface, caves, ravines | `mc-core::overworld` | terrain, terrainbiomes |
| Block registry (generated table), chunk sections, height map, Anvil chunk NBT | `mc-core::{block, block_table, chunk}` | blocks, chunknbt |
| World core: block get/set, height maps, full light engine | `mc-core::world` | worldlight (1,159 edits on the live server) |
| Scheduled ticks (server set, exact dedup, TreeSet order) | `mc-core::world` | worldfeatures |
| Population features: ore/dirt/gravel veins, sand/gravel/clay patches, flowers, mushrooms, tall grass, dead bush, sugar cane, cactus, pumpkins, lily pads, trees (oak, small jungle + vines + cocoa, birch, spruce, pine, swamp, jungle bush) | `mc-core::{feature, tree, block_logic}` | worldfeatures (615 placements) |
| Launcher (Windows exe): instances, offline play, world/NBT import with a 1.6.4 compatibility report | `crates/launcher` | unit tests |

The whole-world oracle (`worlddefault`, `worldlarge`) holds the original server's freshly generated and
populated spawn area. So far only the biome arrays are compared against it (all 1,253 chunks identical).

**Not done:** the rest of population (see §4), structures, entities, ticking/game loop, networking, client
(rendering, GUI, sound), mod loader, Vulkan renderer. Rough size: ~5–6% of the game logic is ported, but most
of the infrastructure (oracle harness, Java-exact primitives, file formats) is in place.

## 2. How the oracle works (important — read before writing any probe)

- **The oracle runs Mojang's ORIGINAL, unmodified `client.jar` / `server.jar` (D30).** Probes in
  `oracle/java/{src,server-src,common}` are *compiled* against the deobfuscated named jars (only so the probe
  source can use readable names). `tools/scripts/oracle.py` then remaps the compiled probe classes to the
  obfuscated names with tiny-remapper, and runs them against the original jars. The named jars are never
  executed by the oracle.
  - Why: the named jars carry restored metadata and widened access that change reflection-dependent behaviour.
    This produced a false "vanilla" finding once (D28). Do not go back to running the named jars.
- **Strings are not remapped.** Every reflective lookup or name written to a golden file must go through
  `oracle.Names`:
  - `Names.field(Class, "namedField")` and `Names.method(Class, "namedMethod", params...)` for lookups;
  - `Names.simpleName(Class)` and `Names.fieldName(Field)` for names that get recorded;
  - `Names.init(Class)` to run a static initializer.
- **Access in the original is narrower than in the named jar.** If a probe calls a protected or
  package-private member (examples so far: `RegionFile.writeChunkData`, `World.isChunkLoadedAt`,
  `AnvilChunkStorage.loadChunk(World,int,int,NbtCompound)`, `DedicatedServer.init`, `new BiomeSource()`), it
  fails with `IllegalAccessError`. Call it through `Names.method(...)` and unwrap
  `InvocationTargetException`.
- **Static initialization order matters:**
  - Initialize `Block` before `Item` (`Names.init(Block.class)`).
  - Server probes call `Stats.init()` first, as `MinecraftServer.main` does.
- **Client-side suites** (`oracle/java/src`) run in one JVM: `oracle.Probe <outDir> <suite...>`.
  - World-dependent probes use a World allocated with `Unsafe` and only the fields they need (see
    `TerrainProbe.world`).
- **Server suites** (`WORLDS` in `oracle.py`) each run the real dedicated server in its own temp directory:
  - Settings: offline mode, loopback, port 0. Never enable online auth (hard rule 5).
  - The probe calls `init()`, which creates the world, finds spawn, and generates and populates 625 chunks.
    The tick loop is never entered.
  - Modes: none (save the world and dump every chunk), `light` (`LightProbe`), `features` (`FeatureProbe`).
    New modes: add to `WORLDS` with `"mode"` and dispatch in `ServerProbe.run`.
  - `ServerProbe` must always `System.exit`, because the server's non-daemon threads otherwise hang the JVM.
- **Pattern for testing world logic on the live server (LightProbe / FeatureProbe):**
  1. Pick a site whose 7x7 chunks have no block entities.
  2. Record those chunks and the area's ticks; FeatureProbe also rebuilds the tick sets from just those.
  3. Apply scripted operations.
  4. After each operation, record a hash of the 5x5 chunks (height map, blocks, metadata, block light, sky
     light) plus a tick-list hash.
  5. Rust loads the same chunks and replays the operations.
  - `featprep` lines are set-up edits that are replayed but not hashed individually (cheap).
- **Every capture runs twice** and must be byte-identical. If it isn't, find the nondeterminism. Known
  sources: entity UUIDs, the unseeded `World.random` used for mob species, and JIT-dependent `Math.sin`.
- **Golden files are gitignored** (`oracle/golden/`). Some are large (worlddefault ~100 MB). Prefer hashes
  plus a few full dumps.
- **Coverage is part of the job.** Every review so far found branches the data never exercised. Print counts
  of what actually happened (e.g. "17 cocoa placed"), assert they are non-zero, and prove a branch is covered
  by mutating the Rust code and checking that the test fails.

## 3. Conventions for the Rust port

- **Port statement by statement.** Keep Java's evaluation order, `f32` vs `f64` promotion points
  (`int + float` is float!), left-to-right association, `wrapping_*` integer arithmetic, truncating `/`, and
  short-circuit order (it decides how many `Random` calls happen).
- **Never guess behaviour that isn't ported. Panic instead.**
  - `world.rs` has `REMOVABLE` / `PLACEABLE`: block ids whose callbacks (`beforeRemoved`, `onRemoved`,
    `onAdded`) are verified no-ops or ported. Extend them only after checking the class *and its
    superclasses* in `reference/src/server/net/minecraft/block/`.
  - Flag-1 neighbour updates, block entities and unloaded-chunk access also panic. On the server,
    `ServerChunkCache.forceLoad` is always true, so any such access generates the chunk; that isn't ported yet.
  - Panics are how the tests discovered vanilla behaviour such as sugar cane overwriting leaves and snow.
- **Keep vanilla bugs.** Document them in a doc comment and in DECISIONS (e.g. the gravel-patch loop that
  places sand, `getScheduledTicks`' asymmetric margin, chunk relocation that keeps the wrong position).
- Literal ports may trip clippy. Add module-level `#![allow(...)]` with a one-line reason; don't restructure
  the logic.
- Tests live in `crates/*/tests/oracle_*.rs` and read golden data via `mc_golden::load`. Both
  `cargo test --workspace` and `--release` must pass, and `cargo clippy --workspace --all-targets` must be
  clean.

## 4. Next steps (in order)

1. **Trees part B** (sources in `reference/src/server/net/minecraft/world/gen/feature/`):
   - `LargeOakTreeFeature` (big oak):
     - **Vanilla bug:** the instance fields persist across calls, because each biome object owns one shared
       `largeTree`. `height` is only rolled when it is 0, so after the first big oak in a biome it keeps that
       height (and `canPlace` can lower it) for the rest of the JVM's life.
     - Model this as persistent per-biome feature state owned by the generator/decorator, and say so in
       DECISIONS. In the probe, reuse ONE instance across placements, calling `prepare(1.0, 1.0, 1.0)` before
       each, as the decorator does.
     - It uses `Math.sin/cos`: use `mc_jvm::strict_trig` (D29). `Math.pow(x, 2.0)` equals `x * x` (verified).
     - It keeps its own `Random`, seeded from `random.nextLong()`.
     - Watch the int/float/double mixing in `makeBranches`, `getTreeShape`, `placeCluster`, `placeBranch` and
       `tryBranch`.
   - `GiantTreeFeature`: it calls `placeLeavesRing(world, x, z, y + h, …)` against an `(x, y, z, …)`
     signature. The swap is consistent; port it literally. It accepts saplings (6) during its clearance check.
   - `HugeMushroomFeature`:
     - the dead condition `y >= y + h - 1` (always false) is kept;
     - mushroom blocks 99/100 have no callbacks (checked);
     - `notifyNeighbors` is false for the worldgen constructor.
   - Extend `FeatureProbe` with these, on prepared spots. Mushrooms need dirt, grass or mycelium below.
2. **Lakes, liquid falls/pockets, dungeons, snow and ice** (from `OverworldChunkGenerator.populateChunk` and
   `FeatureDecorator.decorate`):
   - Liquids need `LiquidBlock.onAdded` / `FlowingLiquidBlock.onAdded`, and `World.doTicksImmediately`
     (set by `LiquidFallFeature` / `LiquidPocketFeature`, which tick the block immediately: port `tick()` of
     flowing water and lava).
   - Dungeons need block entities: chest with loot via `WeightedPicker` + `LootEntry`, and a mob spawner with
     an entity id. Port block entities as data with their NBT.
   - Snow and ice need `canFreeze` / `canSnowFall` (light + temperature + `getPrecipitationHeight`).
3. **Population driver + chunk provider:**
   - Port `populateChunk` (seed mixing `random.nextLong()/2*2+1`, the per-biome decorator settings, the
     decorator order including the gravel-patch bug) and `NaturalSpawner.populateChunk`. Its mob species come
     from the unseeded `World.random`, so only its consumption of the generator `Random` matters for blocks.
   - Port `ServerChunkCache.loadChunk`: when a chunk is populated (needs loaded neighbours), cascading
     generation, and `forceLoad`.
   - Then the **whole-world acceptance test**: generate + populate the spawn area in Rust (same chunk-load
     order as `MinecraftServer.prepareWorlds`, incl. the spawn search in `ServerWorld`) and compare every chunk
     with `worlddefault` / `worldlarge`: blocks, metadata, light, height map, TileTicks, block entities.
     Entities are masked in the golden data.
4. **Structures** (mineshaft, village, stronghold, temple):
   - `StructureFeature.place` reseeds and draws from `World.random` (D23 note), and keeps `SavedFeatureData`
     in `data/*.dat`.
5. Then: the light-gap rechecks on tick (`WorldChunk.lightGaps`), block ticks, entities, the server tick loop,
   networking (so a vanilla client can join a Rust server), and finally the client.

## 5. Working loop and rules (from CLAUDE.md, with lessons learned)

- **Small slices.** Capture the oracle first, port, run the differential test, then run an adversarial
  reviewer subagent on the slice (ask it to attack evaluation order, int/float semantics, coverage gaps and
  whether the test could pass vacuously). Fix its findings. Update DECISIONS/FIDELITY/PROGRESS, then commit
  with a message saying what was verified and how.
- **Before every commit:** check `git status`. Never commit anything from `vendor-private/`, `reference/`,
  `oracle/golden/` or `oracle/build/`, or any `.jar`, `.class`, `.mca` or game asset.
- **Offline accounts only.** Never touch online authentication.
- **Practical tips on this Windows machine:**
  - Run `. tools/env.sh` in Git Bash before cargo.
  - Inline Python heredocs containing quotes sometimes break bash parsing; write edit scripts to the
    scratchpad and run `python -I file.py`.
  - Long server captures can exceed a 10-minute tool timeout.
  - The user may have `mc-launcher.exe` running; don't kill their processes.

## 6. Accepted deviations and open notes

All documented in DECISIONS:
- **NaN sign** for infinite/NaN noise inputs (D16).
- **IntCache cross-thread race** in vanilla, not reproduced (D22).
- **`Math.sin/cos` JIT variance**; we use fdlibm (D29).
- **Entities and block entities:** loading chunks with them is refused until entities are ported (D24).
- **`lowestHeight`, `precipitationHeight`, `recheckGap`:** not yet tracked (D26).
- **Per-biome persistent big-oak state:** must be modelled (see §4.1).
