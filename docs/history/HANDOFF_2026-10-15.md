# Handoff — state of the Rust rewrite and how to continue

Sections 1 and 4 were last revised 2026-10-15 (review: `docs/REVIEW_2026-10-15.md`); sections 2-3 and 5-7 are older, and
the newest session log is the top of `docs/PROGRESS.md`. Read in this order: `CLAUDE.md` (hard rules + commands), this
file, `docs/PROGRESS.md` (session log), `docs/FIDELITY.md` (what is verified and how). `docs/DECISIONS.md` (233 entries)
is grep-only: `grep -n "^## D123" docs/DECISIONS.md`. `docs/PROJECT_BRIEF.md` has the long-term roadmap.

## 1. Where things stand (2026-10-15)

Goal: a bug-for-bug Rust port of Minecraft Java 1.6.4 (server + client), verified against the original jar. Judgement
from the review: server logic about 85-90 % of vanilla and mostly oracle-verified, client about 60 %, the extensibility
goals (mod loader, Vulkan, launcher instances and mods) about 0-15 %. Overall about half the mission.

**Done and verified** (differential tests against golden data recorded from the original jars; numbers in FIDELITY.md):
- Java semantics (`mc-jvm`: Random, StrictMath per platform since D240, HashMap order, MUTF-8, streams).
- World generation: Overworld, Nether, End, all structures, population; saved chunks byte-identical.
- Server tick: blocks, liquids, fire, redstone, pistons, rails, hoppers, furnaces, weather, lighting, chunk loading and
  unloading (`world/chunk_cache.rs`); suites `oracle_ticks` and the `world*` suites.
- Entities: mobs (incl. dragon, wither, villagers, horses), vehicles, projectiles, items, orbs.
- Network protocol 78: the original client joins `mc_serve`, and the Rust client joins the original server (packets in
  the `oracle_*` tests, `socket_forward.rs`; bot soaks in docs/SOAK_SERVE.md).
- Client GL renderer: screenshot-diffed, 140 scenes at 0.000 % (PC GPU only, manual gate: `tools/scripts/screens.py`).
- Launcher: profiles, skins, packs, world import with a 1.6.4 compatibility report.

**Partial:**
- Client single-player is a stand-in: the sandbox drives `mc_core::World` with its own player rules
  (`crates/client/src/player.rs`), not an integrated server. "Open to LAN" is not ported.
- Vanilla import / export: Anvil worlds and player files yes; McRegion (.mcr) conversion missing; `mc_serve` rewrites
  level.dat from a few fields.
- Server crash safety: reachable "not ported" panics remain (review 3.1; NOT_PORTED.md, 282 rows).
- Nether / End gaps (NOT_PORTED.md): entering the End from the Nether (`mc-server/src/dimension.rs:58`), items and XP
  orbs entering the End (`items.rs:46`, `orbs.rs:64`), throwables and arrows touching a nether portal
  (`projectiles.rs:147`, `:586`), a map of the Nether (`maps.rs:154`), water evaporating in the Nether
  (`tools.rs:56`), eating or sleeping in a portal (`dimension.rs:33`, `:60`).
- Launcher: no instances, mods or renderer choice.

**Not started:**
- Mod loader (G5, `tallworld`): no `modloader/`, no extension points. Blockers: the 255 / 256 height literals, the
  `[_; 16]` section array, unnamed block and item ids.
- Vulkan renderer (G4): no backend seam; about 1748 raw `gl::` calls in 50 client files.
- Fishing rod (item 346): no server handling yet (cast, bobbing, catch and loot, reeling, client line).

Backups: `tools/scripts/backup_goldens.py` mirrors the PC's `oracle/golden` to `D:/mc-golden-backup/pc` (manifest,
restore with `--restore`) and pulls the VMs' differing goldens with `--vm gcp|oracle`. The VM credits end within about a
week, and until the first full run no backup of the PC goldens exists (review 2.6).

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

## 4. Next steps (2026-10-15)

Queue from the PROGRESS handoff of 2026-10-15, in order:
1. **Client perf-layer nondeterminism:** `nv_day` renders one level off in 2-3 of 8 runs with
   `MCR_CLIENT_FEATURES=perf-layer`. Bisect the client layer features with repeated `screens.py all nv_day` renders.
   Then the user decides whether to ship perf-layer (server first).
2. **Fishing rod:** EntityFishHook (cast, bobbing, catch timing and loot, reeling entities, client line render), with
   oracle scenarios.
3. **Single-player on its own thread:** vanilla's integrated server in process, the client joined over loopback, the
   sandbox's own player rules retired (review item 7; also unlocks Open to LAN). Design: D215 notes.

Review's ranked actions (`docs/REVIEW_2026-10-15.md` section 5), the ones not yet done:
- Crash-safe `mc_serve`: a per-connection packet failure kicks with "Internal server error", a tick failure writes a
  crash report and saves; port the six reachable panics of review 3.1 (M, Sonnet, Opus spec for the unwind boundaries).
- Socket filter = handler: derive the queued-id list from the handler's ids (S, Haiku).
- `mc_serve` properties and level.dat fidelity: `level-seed`, `white-list`, the other properties, level.dat keeps
  `Player`, `generatorOptions`, `LastPlayed` (S-M, Sonnet).
- Region storage durability: refuse instead of `unwrap_or_default` on read errors, temp file + rename on flush, an
  eviction cap like RegionFileCache (S-M, Sonnet).
- Entity comparisons: an NBT hash of each entity in `estate` (M, Sonnet); then rerun the D184 / D194 / D203 / D204 / D208
  mutant survivors.
- Gate what ships: `verify.py` already has `--perf-layer` and `--export` (11805c5); still to add: `check_world_export.py`
  in the gate, and a probe version stamp in golden headers so stale goldens fail loudly (`oracle_place`).
- Renderer seam (L, Opus design + Sonnet): a backend trait in render-gl, the screenshot oracle proves the GL backend
  unchanged, then a `render-vk` crate.
- Mod-loader seams (L, Opus): named block / item ids, a world-height constant, an open entity extension point, a
  dimension registry, and the DECISIONS entry for the mod ABI and the `tallworld` protocol / save extension.

Block behaviour recipe (unchanged): port the callbacks from `reference/src/server/net/minecraft/block/` into the
`world/*.rs` dispatchers (`set_block_in_chunk`, `neighbor_changed` in `liquid.rs`, `tick_block` / `random_tick_block`,
drop rules in `drops.rs`), add the id to `PLACEABLE` / `REMOVABLE` in `world.rs`, and let an oracle that reaches it prove
it; the per-tick `World.random` state pinpoints the first divergence.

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
