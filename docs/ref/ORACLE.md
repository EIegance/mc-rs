# How the oracle works

Read before writing or changing a probe, scenario or suite. (From HANDOFF section 2, 2026-10-15.)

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
- **Per-worktree golden overlay.** `oracle/golden` in a worktree (or a VM snapshot `~/mcwt/s-<name>`) is a link to the
  ONE shared dir (main checkout / `~/mc-rs/oracle/golden`); recapturing there used to change everybody's goldens. Now a
  capture from a worktree (`oracle.py`, `remote.py capture`, `screens.py oracle`, `golden_gz.py`) writes to the
  worktree's own `oracle/golden-overlay/` (gitignored, with its own `MANIFEST.sha256` of just those files); every
  reader looks there first, then in the shared dir (`.golden` and `.golden.gz` both; plain wins within a dir):
  `tools/scripts/golden_paths.py` for Python, `mc_golden::path` / `load` / `Lines` for Rust (it checks the overlay dir
  if it exists). Captures started from the main checkout (`remote.py` sets `MCR_GOLDEN_OVERLAY=0`) still write the
  shared dir. `land.py` promotes the overlay of each landed branch right after its merge (PC: `golden_paths.promote`,
  VMs: `remote.promote_overlays`; a golden replaces the same name in the shared dir, its stale `.gz`/plain twin goes,
  `MANIFEST.sha256` is merged; retry on a VM with `remote.py promote agent-<id> --vm gcp`). `remote.py verify` from a
  worktree lets the verify snapshot read that worktree's overlay too. Overlays count against the disk: `remote.py
  status` lists them with size, a capture's guard estimate adds the overlay copy of each suite's shared golden, and
  nothing (`clean`, `clean_worktrees.py`, land's vm-disk step) deletes a snapshot / worktree whose overlay holds files.
  Compare overlay vs shared with `golden_diff.py <dir> <dir>` (a local path is a side); `backup_goldens.py` only copies the shared dir.
- **Coverage is part of the job.** Every review so far found branches the data never exercised. Print counts
  of what actually happened (e.g. "17 cocoa placed"), assert they are non-zero, and prove a branch is covered
  by mutating the Rust code and checking that the test fails.
