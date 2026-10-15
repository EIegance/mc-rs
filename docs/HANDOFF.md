# Handoff — state of the Rust rewrite and how to continue

Written 2026-10-10, last updated 2026-10-13 (session 38g, through D165 and D155 step 5 - D155 step 6 and D166 in flight; next steps in PROGRESS and docs/NOT_PORTED.md: the original client can join `mc_serve`, see PROGRESS; sections 1-4 below were last fully revised in (see docs/PROGRESS.md "Handoff 2026-10-15")
session 18 - the newest state is the top of PROGRESS.md). Read in this order: `CLAUDE.md` (hard rules + commands),
this file, `docs/PROGRESS.md` (session log), `docs/DECISIONS.md` (D1–D59, the why behind everything),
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
| Population features: ore/dirt/gravel veins, sand/gravel/clay patches, flowers, mushrooms, tall grass, dead bush, sugar cane, cactus, pumpkins, lily pads, trees (oak, small jungle + vines + cocoa, birch, spruce, pine, swamp, jungle bush, big oak with its persistent per-biome state, giant jungle tree), huge mushrooms | `mc-core::{feature, tree, block_logic}` | worldfeatures (831 placements) |
| Launcher (Windows exe): instances, offline play, world/NBT import with a 1.6.4 compatibility report | `crates/launcher` | unit tests |

The whole-world oracle (`worlddefault`, `worldlarge`) holds the original server's freshly generated and
populated spawn area. So far only the biome arrays are compared against it (all 1,253 chunks identical).

**Sandbox build (D58, `docs/SANDBOX.md`):** the client also runs the live world: fly, break / place blocks, a creative
inventory, the verified simulation ticking. `play-sandbox.bat` starts it. Nothing in it is differential-tested; use it to
look at what the port does and to find the next refusal ("Not ported: ...").

**Client (preview, D37 + D39):** `mc-client` has the whole main menu (singleplayer / multiplayer / options with
options.txt), creates worlds with the verified server start-up and saves them as vanilla saves (the original
server loads them; chunks equal after its re-save), and shows worlds in a free-camera preview. The GUI and the
world view are not differential-tested yet; the world view is a stand-in renderer, not a port.

**Also done since (all verified, see FIDELITY.md):**
- **All overworld structures:** mineshafts (D38), strongholds, temples + the redstone parts they place (D40),
  villages (D41). Whole worlds with each kind at spawn are byte-identical (`worldseed2/53/38` temples,
  `worldseed3/60/36/138` villages). Default worlds now always generate with structures.
- **Server tick loop** (D42): `World::tick_server` = `ServerWorld.tick` - weather, ambient darkness, time,
  scheduled ticks; `World.random` is modelled (`World::random`, drops in `world::drops`, fizz, lava).
- **Fire** (D43), **random ticks around players + light gaps** (D44), with `JavaHashMap` tie breaks by identity hash.
- **Plants** (D45: saplings -> trees, stems, nether wart), **night and rain** (D46), **population animals as data +
  `World.random` after generation** (D47), **ticking entities** (D48: `Entity.move`, falling blocks), **item entities**
  (D49), **primed TNT + explosions + block ray tracing** (D50), **lightning** (D51: bolts added, striking refused),
  **fire burning TNT** (D52), more drop rules + stairs / pane collisions (D53), **pistons + block events + moving blocks**
  (D54: `world/pistons.rs`, the world's block-entity lists for moving blocks), **powered / activator / detector rails**
  (D55), drop rules for mineral / brick / quartz blocks + pane ray tracing (D56), and **block entities read from chunk
  NBT** (D57: every vanilla kind except spawner potentials; `Chunk::load_nbt` no longer refuses `TileEntities`).
- **Tick oracles** (`ServerProbe` ticks mode, test `oracle_ticks`; per tick: World.random state, LCG, weather,
  darkness, pending ticks, ticking-chunk order with injected identity hashes, entity hashes; final chunks): suites
  `worldticks*`, `worldfire`, `worldfiretnt`, `worldplayer*`, `worldplants`, `worldnight`, `worldrain`,
  `worldfalling*`, `worldtnt`, `worldthunder`, `worldpistons`, `worldrails`. World.random after generation is now reproduced (D47), so the probe no
  longer seeds it. Unseeded per-entity Randoms (item spawn motion, TNT's `Math.random`, horses) are pinned by a world
  listener in the probe (`ItemPinner`) that the Rust side mirrors.

**Not done (everything below panics or is refused rather than diverging silently):**
- Entities: mobs beyond population (AI uses per-entity unseeded Randoms), minecarts (detector rails assume none, D55),
  XP orbs (the amount is only counted: `World::xp_dropped`), lightning striking entities / fire at difficulty >= 2
  (the bolt's constructor uses its own unseeded Random, so it cannot be pinned from the probe), chunks with an
  `Entities` list (D24), entities hurt or put out while a piston moves them.
- Blocks: drop rules for the rest (`drops.rs` panics for an unlisted block: signs, trapdoors, gates, bed, cake, portals,
  lamps, anvil, skulls, ender chest, hopper ...; add them when an oracle reaches one), ray tracing through stairs,
  collision boxes of walls / beds / chests / anvils, comparators, portals, cauldron rain, hoppers / beacons / brewing
  stands ticking (refused in `check_block_entity_ticks`), spawners with `SpawnPotentials` / `SpawnData`.
- World: ticking entities with a player present, chunk loading/unloading around a moving player, unloaded-chunk access,
  flat worlds, the Nether/End.
- Everything else: networking, the real client renderer (the client's world view is a preview, D39), mod loader,
  Vulkan renderer.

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

**Session 36 state (read first):** the Rust server now has a networked player: crates `mc-net` (packets) and `mc-server` (join,
chunk map, tracker, movement; see D84-D87 and `docs/PROGRESS.md` session 36). Differential tests: `cargo test -p mc-server --release`
(needs the goldens `worldjoin`, `worldfly*`; `python -I tools/scripts/oracle.py worldjoin worldfly worldflyn worldflyw worldflys
worldentitynbt`). The flight tests compare packets until the first entity the port does not have (the probe records every entity
added: `entadd`); extend the port, raise the `min_ticks` in `tests/oracle_fly.rs`. Observer effect: probe code that asks for
identity hashes changes the original's later `HashSet` orders - the goldens record what the run had (`tickorder`, `attrhash`).
**Session 33 state:** entities now include arrows, bats, chickens, pigs, cows, sheep, zombies, skeletons,
creepers (`world/{projectiles, mobs, ai}.rs`; suites `worlddispensers`, `worldbats`, `worldchickens`, `worldanimals`,
`worldzombies`, `worldmonsters`, all with the oracle's boot Random and pinned `Math.random`, D69 / D73). Immediate
to-do: the mutation re-run of D80 (the D71-D79 mutant claims are void), then spiders (old AI). On a `mobstate`
mismatch the test prints the first differing mob and field (`mobone` records) and dumps the port's entity; the
scratchpad script `lcg_steps.py` (golden, tick, index, port seed) counts how many `next()` calls each side made.

Done: population, all structures, the tick loop, fire, random ticks, plants, weather/night, population animals,
item / falling-block / TNT entities, explosions, lightning bolts, pistons, rails, block entity NBT (D31-D57). Now:

1. **Small, high-value:** drop rules for the blocks still missing (list above; add a target row to `fireTntSetups` and
   its Rust mirror, recapture `worldfiretnt`), ray tracing through stairs (`StairsBlock.rayTrace`, 8 boxes), XP orbs as
   entities, brewing stands and dispensers firing (hoppers, furnaces and comparators are done: D60-D62),
   cauldron rain, spawner `SpawnPotentials` NBT, reading `Entities` lists as raw NBT for import (not differential-tested
   yet). Piston gaps noted in D54 (ghost metadata 14/15 collision bounds, no tests with players / world-height limits).
2. **Mob entities:** spawned mobs ticking (zombies, creepers, animals): their AI/Entity Randoms are per-entity and
   unseeded, so pin them through the probe's world listener like items (D49) - then the saves' `Entities` lists
   (masked in the golden data today, D25) can be compared.
3. **A moving player:** chunk loading/unloading (`ServerChunkCache` unload queue, `PlayerChunkMap`), entity ticking with
   players present, then the network protocol so a vanilla client can join the Rust server (offline mode only,
   CLAUDE.md rule 5).
4. Client: replace the preview world view (D39) with ported `WorldRenderer` / `BlockRenderer`, screenshot-diffed.

**Comparators (D60) are ported and verified** (`world/redstone.rs`, oracle `worldcircuits`). Open: jukebox records, `use`,
minecart contents, and the surviving mutants listed in D60.

**Oracle tips learned in session 18:** (1) a golden that records its own set-ups and timed changes (`circset`, `circact`,
`circhash`, `shaperay`, ...) needs no Rust mirror of the probe - prefer that style; (2) always warm the world up first
(`circwarm`), generation leaves ~284k scheduled ticks; (3) with a player, the ticking-chunk identity hashes must be injected
for every tick including warm-up (`warmorder`); (4) run mutants (scripts are easy to rebuild: replace one expression, run the
suite, restore) - they showed the blast-density oracle was too coarse for shapes, which is why `worldshapes` exists.

How to add a block behaviour: find it in `reference/src/server/net/minecraft/block/`, port callbacks into the
`world/*.rs` dispatchers (`set_block_in_chunk` onAdded/onRemoved, `neighbor_changed` in `liquid.rs`, `tick_block` /
`random_tick_block`, drop rules in `drops.rs`), add its id to `PLACEABLE` / `REMOVABLE` in `world.rs`, then let an
oracle that reaches it prove it (the per-tick `World.random` state pinpoints the first divergence).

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
  - Inline Python heredocs containing quotes, `<` or `>` often break the Bash tool's parsing; write edit scripts to
    the scratchpad with the Write tool and run `python -I file.py` (a Windows Python cannot see Git Bash's `/tmp`; use
    `C:/Users/...` scratchpad paths). Source files are CRLF in the working tree: patch scripts should read with
    `newline=''`, normalise to `
`, and write back with the original line ending (see git history of the scratchpad
    scripts in the session log).
  - The full check (`cargo clippy --workspace --all-targets`, `cargo test --workspace`, `--release`) takes ~15 minutes;
    run it in the background and wait for the notification. `oracle_ticks` alone is ~150 s in debug.
  - Long server captures can exceed a 10-minute tool timeout.
  - Mutation harnesses must call Git Bash by its full path (`shutil.which("bash")`; a bare `bash` from Python is WSL
    and fails silently) and count a kill only on `test result: FAILED` (D80).
  - Quick mutation check of a slice: copy the file, `sed` one constant/branch, run the one test, restore, expect FAILED;
    mutants that survive must be explained (equivalent, or branch not reached) in the DECISIONS entry.
  - A temporary `eprintln!("COV name")` per branch (removed afterwards) is the cheap way to prove which branches the
    oracle data reaches.
  - The user may have `mc-launcher.exe` running; don't kill their processes.

## 6. Accepted deviations and open notes

All documented in DECISIONS:
- **NaN sign** for infinite/NaN noise inputs (D16).
- **IntCache cross-thread race** in vanilla, not reproduced (D22).
- **`Math.sin/cos` JIT variance**; we use fdlibm (D29).
- **Entities:** chunks with an `Entities` list are refused until entities are ported (D24); block entities load (D57).
- **Probe limits (D57):** an unknown block entity id logs through `MinecraftServer.getInstance()` (null in the probe) and
  two chests at one position call `updateShape` through the probe's fake world, so neither is differential-tested.
- **`lowestHeight`, `precipitationHeight`, `recheckGap`:** not yet tracked (D26).
- **Per-biome persistent big-oak state:** modelled as a stateful `LargeOakTreeFeature`; the population driver
  must own one per biome for the generator's lifetime (D31).

## 7. Review status of the entity / explosion slices (session 14-15 notes)

Adversarial reviewer subagents (CLAUDE.md working loop, step 5) reported on D45-D49 and their findings are fixed and
committed. **D50 (primed TNT, explosions, block ray tracing, drops with luck; commit 848fda6) has NOT been reviewed:**
its reviewer died on a usage limit before reporting. Run one before building on it. Suggested attack points: HashSet
order of the blast block set (`BlockPos` hash, resize, tree bins are refused), `World.rayTrace` face selection and the
persistent `block_bounds` state vs what vanilla leaves on the shared block objects, `Explosion` float/double promotion
(ray direction, strength, density stepping with float counters), per-class `dropItems` overrides vs the `luck` roll
(`drops.rs`), `getEntities` section clamping. Known unexercised branches from the mutation run: the torch ray shape,
gravel's flint roll, the TNT landing bounce (equivalent). D51 (lightning) records bolts only; the same applies to the
later slices (D52-D57) if their commit messages do not mention a reviewer.
