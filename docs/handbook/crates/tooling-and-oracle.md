# Tooling and the oracle (non-crate tooling)

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers everything that is not a Rust crate but that the project cannot be built, tested or landed without:
the **oracle** (runs Mojang's original 1.6.4 jars and records "golden" data), the **screenshot oracle**, the **land /
test pipeline** (`preland.py`, `land.py`, `testpar.py`, `verify.py`, `remote.py`), the **VM build farm**, the
**table generators** (`gen_*.py`) and the helper folders under `tools/`. The one Rust crate involved, `mc-golden`
(the golden reader), is described here too.

## 1. Purpose

- **Oracle** (`oracle/`, `oracle.py`): Java probes run Mojang's ORIGINAL jars headless and write line-based golden files; Rust differential tests replay the same inputs and must match exactly.
- **Reference build** (`setup_reference.py`, `run_reference.py`): a deobfuscated, readable 1.6.4 built from the user's own downloads (never committed).
- **Screenshot oracle** (`screens.py`, `screendiff.py`, `tools/screens/`): ~420 scenes rendered by the original and the Rust client, compared pixel by pixel.
- **Land pipeline** (`preland.py`, `land.py`, `verify.py`, `testpar.py`) and **VM farm** (`remote.py`, `vm_disk.py`, `cloud_setup.sh`): the check, merge and push, with heavy jobs on Linux VMs over ssh.
- **Generators** (`gen_*.py`): regenerate checked-in Rust tables from goldens, the original jars or CSV files.

Hard rules that shape all of it (`CLAUDE.md`): offline accounts only; never commit `vendor-private/`, `reference/`,
`oracle/golden/`, `oracle/build/`, jars, class files, `.mca` or game assets; Python is always `python -I`; the game runs
on `tools/jdk/zulu8` (JDK 8); heavy jobs never run on the user's PC.

No executable of the game is built here. The tools produce goldens, reports, generated `.rs` tables, PNGs, and zips
(`package_*.py`, see `launcher-installer-update.md`).

## 2. Where it sits

```
 Mojang jars (vendor-private/1.6.4/)  --setup_reference.py-->  reference/ (named jars, decompiled src, nests, feather tiny)
        |                                                              |
        | (original, unmodified)                                       | (compile-time only: names for probe source)
        v                                                              v
   oracle.py: javac probe against NAMED jar -> tiny-remapper named->official -> run against ORIGINAL jar
        |                                                    twice, require identical bytes
        v
   oracle/golden/*.golden[.gz] + MANIFEST.sha256   (gitignored; full set only on VMs, ~52 GB, 1165 entries)
        |
        v   crates/mc-golden (reader)  <-- dev-dependency of mc-core, mc-server, mc-net, mc-jvm, client
   crates/*/tests/oracle_*.rs   (443 in mc-server, 38 in mc-core ...)  replay + compare
```

`crates/mc-golden/Cargo.toml` depends only on `flate2` + `libz-sys` (gzip-framed goldens). `mc-core`, `mc-server`,
`mc-net`, `mc-jvm` and `client` list it as a dependency (checked in their `Cargo.toml`).

Tool layering (Python, all in `tools/scripts/`, stdlib only, no pip packages):

```
 land.py -> preland.py -> remote.py -> vm_disk.py, verify.py (CLIPPY_PASSES, PERF_FEATURES), testpar.py
        \-> verify.py -> testpar.py, worktree.py, np_triage.py, check_world_export.py
        \-> cross_build.py -> remote.py        screens.py -> bgproc.py -> pc_gate.py, setup_reference.py, golden_paths.py
 oracle.py -> setup_reference.py, golden_paths.py          worktree.py -> golden_paths.py
```

## 3. The oracle

### 3.1 How it works (`docs/ref/ORACLE.md`, read before writing any probe)

- Probes are Java sources compiled against the deobfuscated **named** jar (`reference/jars/client-named.jar`,
  `server-named.jar`) so they can use readable names, then the compiled classes are remapped to **official**
  (obfuscated) names with tiny-remapper (`oracle.remap_to_official`, using `reference/jars/feather-nested.tiny`
  written by `oracle.nested_tiny()`) and run on Mojang's **original** jars (DECISIONS D30). The named jars are never
  executed: they carry restored metadata and widened access that changed reflection-dependent behaviour once (D28).
- **Strings are not remapped.** Reflective lookups and any name written to a golden go through `oracle.Names`
  (`oracle/java/common/oracle/Names.java`): `Names.field/method(Class, "named", params...)`, `Names.simpleName`,
  `Names.fieldName`, `Names.init(Class)`. The mapping file comes from `-Doracle.mappings=<tiny>`.
- Original access is narrower than the named jar's: a probe calling a protected / package-private member gets
  `IllegalAccessError`; call it through `Names.method` and unwrap `InvocationTargetException`.
- Static init order: `Names.init(Block.class)` before `Item`; server probes call `Stats.init()` first.
- Compile units: `oracle/java/src` (client-side probes, one JVM: `oracle.Probe <outDir> <suite...>`; classes
  `Probe`, `TerrainProbe`, `BlockProbe`, `ItemProbe`, `ChunkProbe`, `DecoratorProbe`, `NbtProbe`, `PacketProbe`,
  `JavaMath2Probe`), `oracle/java/server-src` (about 550 files: `ServerProbe`, `PlayerProbe`, `LightProbe`,
  `FeatureProbe`, `StructureProbe`, `NetherProbe`, `RecipeProbe`, `VeinProbe`, `IntegratedProbe`, 510 `Scenario*.java`
  player scenarios, and helper bases `CmdBase`, `EdgeBase`, `StageBase`, ...), `oracle/java/common` (`Names`).
- Two clean-room replacements are put in front of the JDK with `-Xbootclasspath/p` for determinism:
  `oracle/java/boot/java/util/Random.java` (entity Randoms seeded by construction order, D69, suite key `"boot"`) and
  `oracle/java/boot-uuid/java/util/UUID.java` (counter-based `randomUUID()`, key `"uuid"`).

### 3.2 Golden file format (`crates/mc-golden/src/lib.rs`)

One record per line: `<op> <token> <token> ...`. Typed tokens: `i:<i32>`, `l:<i64>`, `z:<0|1>`, `f:<f32 raw bits hex>`,
`d:<f64 raw bits hex>` (raw bits so NaN payloads and signed zero compare exactly), `x:<bytes hex>`, `u:` strings
(UTF-16 units), plus bare marker words (`in`, `out`, ...) that split value lists. Rust API:

| Item | Use |
|---|---|
| `mc_golden::load(name) -> Vec<Record>` | whole file parsed; panics with "Generate it with: python -I tools/scripts/oracle.py" when missing |
| `Lines::open(name)` / `next_record()` | lazy line reader, plain or gzip (`<name>.gz`); soak files are gigabytes |
| `TickStream::new(name, tick_ops, global_ops, lead)` | bucketed per-tick streaming with a reader thread (`header`, `take(t)`, `globals`) for the long streamed suites |
| `Record { op, line, .. }` | `v(n)` -> `Value` (`.i() .l() .z() .f() .d() .f_bits() .d_bits()`), `bytes(n)`, `units(n)`, `section(word)`, `tokens_between(word, until)` |
| `mc_golden::path(name)` | resolved path (overlay first, then shared) |

Lookup order (`golden_dirs()`): `oracle/golden-overlay/` of the checkout (when it exists), then `oracle/golden/`; a
name may exist as `x.golden` or `x.golden.gz` (plain wins within one dir).

### 3.3 `tools/scripts/oracle.py` (capture)

```
python -I tools/scripts/oracle.py                      all client suites + every world suite, each captured twice
python -I tools/scripts/oracle.py random noise         only these client suites
python -I tools/scripts/oracle.py -j 8 worldtempt worldbreed    world suites N at a time (default 6)
```

- **Two families of suites.** (a) Client-side `Probe` suites (`random math sine strictlog noise nbt nbtorder compress
  region streamread hmfuzz layers layerhash biomesrc terrain terrainbiomes blocks chunknbt javamath javamath2 items
  decorators packets ...`; list in `Probe.main`) run in one JVM. (b) **World suites** (`WORLDS` dict: 79 inline in
  `oracle.py` plus 604 in `oracle/suites/*.json`, merged at import; a duplicate key is a `SystemExit`) each run the
  real dedicated server in its own temp dir (`oracle/build/worlds/<suite>-<run>`), offline mode, 127.0.0.1, port 0,
  with `ServerProbe` as main. `ServerProbe` calls `init()` (creates the world, finds spawn, generates and populates 625
  chunks) and never enters the tick loop unless the mode asks for ticks; it must always `System.exit` (non-daemon server
  threads).
- **Suite JSON** (`oracle/suites/world<name>.json`, one file each so parallel slices never touch a shared file; see
  `oracle/suites/README.md`): `{"world<name>": {"level-seed": "3", "level-type": "DEFAULT", "mode": "players 200 <name>",
  "boot": true, "spawn-animals": "true", "spawn-monsters": "false"}}`. Keys other than the reserved ones become
  `server.properties` lines. Reserved keys: `mode` (arguments for `ServerProbe`: `light`, `features`, `structures`,
  `shapes`, `nether`, `recipes`, `veins`, `ticks N [variant]`, `entitynbt`, `players <ticks> <scenario>`, `endworld`,
  `netherworld`, `popworld`, ...), `boot`, `uuid`, `heap` (default 2G), `stream` (probe writes records as it goes,
  `-Doracle.stream=1`), `gzip` (golden is `<suite>.golden.gz`), `test-ticks` (test-only), `client: true` (compiled and
  run against the CLIENT jar because `IntegratedServer` exists only there; `IntegratedProbe`), `main` (another main class, e.g.
  `oracle.DoubletostrProbe`). Counts today: 572 suites use `mode`, 567 `boot`, 34 `main`, 7 `client`, 4 `gzip`.
- **Determinism check.** Every suite is captured twice (second copy under `oracle/build/rerun`) and the SHA-256 must
  match, else `NON-DETERMINISTIC golden output: [...]`. A matching rerun file is deleted at once (disk guard). A pair that
  differs is re-captured up to 3 times (S15: identity-hash races in the original with 12 JVMs on 20 cores). Known
  nondeterminism sources: entity UUIDs, unseeded `World.random` (mob species), JIT-dependent `Math.sin`,
  `System.identityHashCode`.
- **Outputs.** `oracle/golden/<suite>.golden[.gz]` plus `oracle/golden/MANIFEST.sha256`
  (`<sha256>  <name>` lines). In a worktree: `oracle/golden-overlay/` (see 3.5). `oracle/build/` holds compiled probe
  jars (`probe-official.jar`, `server/`, `client-world/`, `boot/`).
- Windows command lines overflow at 32 k, so `javac` gets an `@argfile` (`oracle.javac`).

### 3.4 `setup_reference.py` stages (build the reference)

`python -I tools/scripts/setup_reference.py [stage ...]` (no args = all; each stage idempotent, checksummed):

| Stage | Does | Output |
|---|---|---|
| `fetch` | Mojang version JSON, `client.jar`, `server.jar`, libraries, natives, legacy assets (piston-meta / resources.download, as a launcher does) | `vendor-private/1.6.4/` |
| `mappings` | Ornithe feather gen2 names + raven exceptions + sparrow signatures + nests | `vendor-private/mappings/` |
| `tools` | tiny-remapper, Vineflower, nester, exceptor, signature-changer | `tools/bin/` |
| `remap` | official -> +Exceptions/Signature -> named -> +InnerClasses (nests) -> access widened | `reference/jars/{client,server}-named.jar` |
| `decompile` | Vineflower over `net/minecraft/**` -> `reference/src-pristine/`, copy to `reference/src/`, apply hand-fix patches from `vendor-private/patches/` | `reference/src/{client,server}` |
| `compile` | javac 8 (source/target 1.7) | `reference/build/{side}/classes/` |
| `verify` | bytecode checks (remap round trip, widening, recompiled vs original against `vendor-private/verify-baseline/`) | `reference/verify/` |
| extra: `diffpatches`, `acceptverify` | save edits in `reference/src` as patches; accept new verify findings | |

The oracle only needs `fetch mappings tools remap` (what `cloud_setup.sh` runs). `run_reference.py server|client
[--variant original|named|recompiled] [--username N] [--server host:port] [--port N] [--nogui]` launches the
original / named / recompiled game on JDK 8 in `run/<side>-<variant>/` and always forces `online-mode=false`.
`tools/oracle_beta/` is the same method for Beta 1.7.3 (see section 8).

### 3.5 Golden overlay, promotion, backups

A worktree's `oracle/golden` is a link / junction to the shared dir of the main checkout (`worktree.py LINKS`), so a
recapture there used to alter everybody's goldens. Now (`tools/scripts/golden_paths.py`):

- **Write dir:** `<root>/oracle/golden-overlay/` in a linked worktree (gitignored, with its own `MANIFEST.sha256`),
  `<root>/oracle/golden/` in the main checkout. The overlay is active when `oracle/golden` is a link, or
  `MCR_GOLDEN_OVERLAY=1`; `0` switches it off (`remote.py` sets 0 for jobs started from the main checkout).
- **Read:** overlay first, then shared (Python: `golden_paths.find_or_shared(name, root)`, `read_dirs`, `names`; Rust: `mc_golden`).
- **Promote:** `land.py` calls `golden_paths.promote(overlay, shared)` after each merge (PC), and
  `remote.promote_overlays` on each VM (`remote.py promote agent-<id> --vm X` retries). A promoted golden replaces
  the same name (its stale `.gz` / plain twin goes), the manifest is merged. `screens/` is a nested dir promoted
  entry by entry. The file is stdlib-only because it is also copied to the VMs (`python3 -I golden_paths.py promote OVERLAY SHARED`
  prints `PROMOTED <n> <bytes>`).
- Overlays count against VM disk; `clean`, `clean_worktrees.py` and the land's vm-disk step never delete a snapshot /
  worktree whose overlay holds files.
- `golden_gz.py [--min-mb 5] [--idle-min 15] [--dry-run] [DIR]` compresses big plain goldens to `.golden.gz` after a
  SHA-256 round-trip check (VMs have limited disk); `oracle.py` removes a stale `.gz` when it recaptures plain.
- `golden_diff.py SUITE A B [--max N] [--per-op N] [--ops OP,..] [--limit LINES]` compares one suite's capture between
  two machines (`local`, `gcp`, `oracle`, `aws`, `azure`, `gcp:/abs/dir`, or a path) record by record via per-record
  indexes (goldens never leave their machine) and buckets differences: `harness:identity-hash`, `harness:order`,
  `harness:crlf`, `harness:path`, `harness:timestamp`, `harness:missing`, `math:nan-sign`, `math:ulp`, `os`, `other`.
  The first difference matters; later ones cascade (D220).
- `backup_goldens.py [--golden DIR] [--dest DIR] [--min-mb N] [--dry-run] [--restore] [--vm NAME] [--force]` mirrors
  the PC golden dir (27 GB) to `D:/mc-golden-backup/pc` (gzipping big plain files, `MANIFEST.txt` with
  name/stored/mode/size/mtime/sha256) and pulls VM goldens the PC lacks. It never deletes. Only copies the shared dir,
  not overlays.
- Where full sets live: the Linux VMs listed in `remote.GOLDENS_VMS` (`oracle`, `civo`, `ovh`, `akamai`; 1165 entries,
  ~52 GB). Goldens must come from **x86_64** (original-server captures differ on aarch64, `docs/CLOUD.md`). The PC
  holds only part of the set; PC-mode tests of mc-core / mc-server therefore fail with "N golden file(s) are missing".

### 3.6 Probe patterns

- **Server world logic** (`LightProbe`, `FeatureProbe`): record a site's 7x7 chunks, apply scripted operations, hash the 5x5
  chunks (height map, blocks, meta, both light layers) plus the tick list after each; Rust loads the same chunks and replays.
- **Player scenarios** (`PlayerProbe` + `Scenario<Name>.java`, mode `players <ticks> <name>`): scripted client packets in
  (`clientpkt` records), the original's replies and per-tick entity / world state out (`tickstate`, `mob`, ...). Rust test
  template: `crates/mc-server/tests/oracle_breed.rs` (helpers in `tests/common`).
- **Coverage is part of the job:** print and assert counts of what happened, and prove branches covered with mutants (5.8).

## 4. The screenshot oracle

### 4.1 Scripts and layout

| File | Role |
|---|---|
| `tools/scripts/screens.py` | `oracle`, `rust`, `diff`, `all` commands; the module docstring is the full key reference for scene files |
| `tools/scripts/screendiff.py A.png B.png [--diff OUT.png] [--tol N]` | pure-Python PNG compare: mismatch %, mean/max channel diff, red diff image (no Pillow; 8-bit non-interlaced) |
| `tools/scripts/screencrop.py`, `contact_sheet.py` | zoomed side-by-side crop of a scene; tile PNGs into one sheet |
| `tools/screens/scenes/*.txt` | 999 scene files (key=value). 422 are in the default compared list at this commit; 257 are `rustonly=1` (never compared) and the rest `simlive=` live-frame scenes. `*.pending` files (4) are scenes not gated yet (screens.py globs `*.txt` only) |
| `tools/screens/*.java` | `SceneShot` (world scenes), `MenuShot` + `GuiPin` + `InGui` + `Script` (menus and in-world GUI held still), `SceneEntities` / `SceneKinds` / `SceneParticles` (entities and particles built from the original's classes), `HudState`, `NetShot` (original client on a dedicated server), `SoundLog` (sound-engine logger) |
| `tools/screens/build_world.py NAME DEST` | synthetic worlds written from scratch (no Mojang data; level.dat + region files) used by scenes with `world=NAME` |
| `tools/screens/scene_packs.py`, `menu_saves.py`, `*_course.py`, `*_cases.py`, `gen_p712_fuzz.py` | fixture resource packs; level.dat-only saves for the world-list menu; scripted-case grids shared by builders and `check_*` harnesses; seeded fuzz scene generator |

Commands (`screens.py`):

```
python -I tools/scripts/screens.py oracle [-j N] [SCENE ...]   ORIGINAL client -> oracle/golden/screens/<scene>/{vanilla.png,chunks.txt,world/,...}
python -I tools/scripts/screens.py rust   [SCENE ...]          Rust client (release) -> run/screens/<scene>/rust.png
python -I tools/scripts/screens.py diff   [SCENE ...] [--tol N]    mismatch per scene, run/screens/<scene>/diff.png
python -I tools/scripts/screens.py all    [SCENE ...]          rust + diff (the oracle capture is kept)
```

`diff` / `all` end with `SCREENS OK n/n` (exit 0) or `SCREENS FAILED k of n: <names>` (exit 1). A scene fails when any
pixel differs above `--tol` (default 0 = exact), when a render or oracle file is missing, or (outlinedump scenes) when the
block-outline comparison is not complete. Env: `MC_SCREENS_EXE=<path>` renders with a cross-built client (no cargo on the PC);
`MCR_CLIENT_FEATURES=perf-layer` builds the client with that feature; `-v` verbose; `-j N` parallel oracle captures.

### 4.2 How a capture works

`SceneShot.java` (compiled against the named jar and remapped like probes) starts a creative single-player world on the
integrated server (offline, loopback), pins camera / time / animation counters / torch flicker / partial tick, waits for the
chunk renderer, reads the frame with `glReadPixels`, saves the world, and writes `vanilla.png`, `chunks.txt` (also
`clientlight.nbt`, `particles.txt`, `outline.txt` when relevant) under `oracle/golden/screens/<scene>/`. The Rust side
copies that saved world into `run/screens/<scene>/game/saves/scene` and renders it with
`mc-client --jar vendor-private/1.6.4/client.jar --gameDir ... --scene <file> --screenshot rust.png --width W --height H`
(`MC_NO_FOCUS=1`, run through `bgproc.run_background`, so the window never takes focus and is subject to `pc_gate`).
Rust renders run with `VANILLA_LOOK_ENV` (look-changing extensions off) so a scene compares vanilla with vanilla.

Scene keys (details in the `screens.py` docstring): `seed`, `x y z yaw pitch` (position = eye), `time`, `weather`, `wait`,
`anim`, `partial` and `last*`, `width`/`height`, `world=<name>`, `opt.<key>=<value>` (vanilla `options.txt` names, both
clients read them), `e<N>=<kind> x y z key=value...` entities, `p<N>=...` particles, `packs=`, `optgui=`, `menu=`,
`ingui=`, `env.<NAME>=` (Rust client only), `golden=<scene>` (reuse another scene's capture), `rustonly=1` (Rust-only, never
compared), `lookmask=1` + `mask=` boxes (an ON-by-default look extension: compared, passes when pixels outside the
boxes are identical), `rebuild=1`, `outlinedump`, `simlive=` (live frame logging, run by name from a `check_*` script).

### 4.3 In the gate

`land.py --full` runs `screens.py all` once with `MCR_CLIENT_FEATURES=perf-layer` (two passes, plain then perf-layer,
with `--full-both`) when the diff touches `crates/client/`, `crates/mc-core/` or `tools/screens/` (`SCREEN_PATHS`).
The client is `cross_build.py`'s build of the merged HEAD fetched to `target/cross/screens-<sha8>` (checked against
`CROSS_BUILD.txt`) and passed as `MC_SCREENS_EXE`. Failed scenes are re-rendered alone once; those that then pass are
reported "flaky". The screenshot pass runs on the PC because it needs the GPU. The feature lane never runs it.

Many extension-specific "picture gates" and benches exist as `*_diff.py` / `*_bench.py` / `*_shots.py` scripts (section 7.4):
each forces one switch with `MC_GFX_DIFF=<key>:N:seed[:radius[:vertical]]` and diffs scene pictures byte for byte.

## 5. The land / test pipeline

All of these print one final verdict line and exit 0/1. Their logs go to `U:/mcwt/reports/` (`worktree.WT / "reports"`;
`WT` = `$MCR_WT`, else `U:/mcwt` on Windows, `<repo parent>/mcwt` elsewhere).

### 5.1 `testpar.py` - parallel test runner

Builds each profile's test binaries once (`cargo test --no-run`), lists every test, runs each as its own process
(`--exact NAME --test-threads 1`) on a pool, longest first (timings from the previous run), never starting one while free
memory is below `RESERVE_MB` (3000). Doc tests are one more job. Profiles: `checked` (release speed + overflow checks +
debug assertions) and `release`.

Flags: `--profile P` (repeatable), `-j N` (default cores-2), `-k SUBSTR` (match `binary::test`), `-p PKG`, `--no-doc`,
`--list`, `--fail-fast`, `--repeat N` (flake hunts), `--env K=V`, `--nice`, `--report FILE`, `--show-builds`,
`--features F`, `--test-timeout S`, `--by-binary` (with `-k`: build only matching integration binaries),
`--root` / `--target-dir`. Hard per-test limits: `TEST_TIMEOUT_S` release 600 s / checked 1200 s;
`LONG_TEST_TIMEOUT_S` soak 2400, `mesh_bench::` 1500, `doctests` 1800; the whole process tree is killed and the test is
`FAIL (timeout)`. Heavy-slot queue: `/tmp/mcwt-locks` (`MCR_HEAVY_SLOTS`). Outputs under `<target-dir>/testpar/<profile>/`.
Python tests: `test_testpar.py`.

### 5.2 `verify.py` - pre-merge check of a commit

Snapshot worktree at REV (via `worktree.py`), own target dir, `testpar` for both profiles, clippy, plus a cheap first step
`np_triage.py --check`. Flags: `--perf-layer` (testpar release + clippy with `PERF_FEATURES`), `--export` (vanilla-export
purity: `check_world_export.py` - the original server loads and re-saves a world the Rust server wrote), `--no-clippy`,
`--release-only` (the shipped-build gate used by `land.py --full`). Constants: `PERF_FEATURES = ("mc-server/perf-layer",
"client/perf-layer", "client/vulkan")` (= what the player builds ship) and `CLIPPY_PASSES` (default features
`--workspace --release --all-targets`, and the perf-layer set; `-D warnings`); `remote.py clippy` runs exactly these, so the
agents' clippy and the land's are one definition. Writes `U:/mcwt/reports/verify-<short rev>.txt` / `.json`; last line
`VERIFY OK <rev>` / `VERIFY FAILED <rev>`.

### 5.3 `preland.py` - the agent's check before reporting

Runs on the work in the current checkout (committed + uncommitted + untracked). Steps (skipped when the branch does not
touch them):

1. **clippy** on a VM (`remote.py clippy`): with `--quick` one pass over the touched crates (`-p`, shipped features,
   `--all-targets`); with `--full-clippy` or without `--quick` verify's two workspace passes.
2. **tests** of the touched crates and every crate that depends on them, and of crates whose sources mention a changed
   non-source file (`include_str!` of a test data file). Root `Cargo.toml` / `rust-toolchain` / `.cargo` select the whole
   workspace; a `Cargo.lock` change selects crates whose resolved graph changed (`lock_selection`). Crates that read
   goldens go to a VM holding them (`remote.py test`); others run `--no-goldens`.
3. **python** tests: `tools/scripts/test_*.py` of every changed script (or of a module it imports / a file it reads).
4. **np**: `np_triage.py --check` (a stale `np_kept.txt` line fails).
5. **flake gate** (VM mode): `#[test]` fns new or changed vs the merge base run 3x (`flake_gate.py`,
   `FLAKE_REPEAT = 3`); a failed run prints `FLAKY: <test> passed k/3` and fails. `tools/flaky_tests.txt` lists known-flaky
   tests as `crate/test_name  # reason, date` (reason REQUIRED, else `ValueError`; the name may be `binary::test` or just
   `test`). A listed test that fails is re-run once alone: `RETRIED` and passes if the rerun passes. Seeded entries are
   timing / port tests (`blend_quality`, `mesh_bench`, `oracle_loginnet`, `socket_forward`, `wg_tall_320`).

Flags: `--vm auto|civo|ovh|oracle|...` (default `auto`), `--base main`, `--quick`, `--full-clippy`, `--profiles
checked,release`, `--dry-run` (prints plan: changed files -> crates -> tests -> VM per job), `--no-remote`, `--keep`
(keep the VM target dirs; default deletes them via `remote.py clean-agent` unless another job of this checkout holds a
lease), `--crate NAME` (repeatable), `--local` (PC mode), `--remote`, `--deps`. **PC mode** (`--local` or `MCR_LOCAL=1`,
never chosen just because no VM answers): below-normal priority, one machine-wide heavy slot, persistent
`target/preland`, one clippy pass, release tests of the touched crates (+dependents with `--deps`).

**Stamp:** a pass on a clean committed tree writes `U:/mcwt/reports/preland-ok/<git tree hash of HEAD>.txt`. `land.py`
skips its own check when the merged tree has a stamp (a branch based on the current main, pre-landed clean). Logs:
`U:/mcwt/reports/preland-<checkout>-{clippy,tests,tests-plain}.log`. Last line `PRELAND OK ...` / `PRELAND FAILED: <reasons>`.
Tests: `test_preland.py`, `test_flake_gate.py`.

### 5.4 `land.py` - one command, one line

```
python -I tools/scripts/land.py [BRANCH ...] [--full [--full-both]] [--local|--remote] [--no-push] [--no-screens]
                                [--no-verify] [--no-trial] [--no-bisect] [--allow-ahead] [--vm civo|oracle|...] [--dry-run]
```

Fast land (default): preconditions (main checkout on `main`, tracked files clean) -> **trial** merge with 2+ branches
(`git merge-tree --write-tree`; a conflicting branch is named and left out) -> `git merge --no-ff` each -> promote each
branch's golden overlay -> regenerate `docs/NOT_PORTED.md` (`np_triage.py --write-not-ported`; a conflict only in
`GENERATED_FILES` is resolved by regenerating) -> `archive_pending.py` -> promote on the VMs -> `clean_worktrees.py` ->
check (stamp, else `preland.py --quick --base origin/main --keep` on the VM with `--full-clippy`; PC fallback `--local
--deps`) -> push. With several branches a failed check is **bisected by halves**; the culprit is named and left unmerged.
A docs-only set (all `*.md` or under `docs/`) is merge + push only.

`--full` (before every user build, and for parity / renderer-core changes): verify with the shipped build only
(`verify.py HEAD --perf-layer --export --release-only`, on the VM) + one screenshot pass; `--full-both` restores both
profiles and passes. After a failed verify / screens, **auto-bisect** re-runs the failing tests / scenes alone on the commits
since the last green full gate (`reports/last-green-full.txt`, written by every green `--full`).

Watchdog: `MCR_LAND_CHECK_TIMEOUT_S` 5400, `MCR_LAND_VERIFY_TIMEOUT_S` 14400, `MCR_LAND_SCREENS_TIMEOUT_S` 10800; on expiry
the process tree is killed and VM jobs are asked for their `done` marker. Output: `LANDED <sha>: <n> branch(es), check OK
(stamp)|verify OK, screens skipped|OK n/n [flaky: ...], pushed` or `LAND FAILED at <step>: <reason> (log <path>)`; full log
`U:/mcwt/reports/land-<timestamp>.log`. Rule: run `git diff --stat origin/main <branch>` first (an agent once committed an
old-base tree that would have reverted 3k lines). Do not spawn agents while a land is merged but unpushed (worktrees branch
from main's HEAD). Tests: `test_land.py`, `test_land_trial.py`, `test_land_screens.py`.

### 5.5 `remote.py` - the VM driver

`remote.py <sub> [--vm NAME|auto] [--summary] ... [-- <args>]`. Repo on the VM: `~/mc-rs` (cloned from a **git bundle**; no
GitHub there; new commits travel as incremental bundles into `refs/pc/*`). Snapshots, targets, jobs, reports live in
`~/mcwt` (`s-<checkout>` snapshot, `target-s-<checkout>*`, `jobs/<id>/{log,lease,done}`). Jobs run detached
(`setsid nohup`), the client polls every 8 s, so a dropped ssh or ctrl-C does not kill a job (`attach JOBID`).

| Subcommand | Does |
|---|---|
| `sync [REV]` | bundle new commits to the VM, fetch into `refs/pc/*` |
| `test [--vm auto] [--no-goldens] [--dry-run] [--no-sccache] -- <testpar args>` | the current work (uncommitted tracked + new files via a temporary commit; index, branches, stash untouched) in a per-checkout snapshot with its own target dir |
| `clippy [--vm auto] [--one-pass [-p CRATE..]]` | verify's two clippy passes, or one pass over chosen crates |
| `verify [REV] [--no-clippy] [--perf-layer] [--export] [--release-only]` | `verify.py` on a VM snapshot; report fetched back |
| `capture SUITE.. [-j N]` | `oracle.py` on the VM from the snapshot (overlay from a worktree, shared dir from main) |
| `mutate FILE --test T.. [-n N]` | `mutate.py` on the VM; report dir fetched back |
| `perf [--vm oracle] [--rev A [--rev B]] [--rounds N] [--phases ..\|--scene survey-busy] [--callgraph] [--no-profile] [--max-load L] [--world-out DIR]` | server perf probe (`perfbench.py`), interleaved A/B rounds, `perf record` on the tick thread. Only `oracle` has a PMU |
| `status` | free disk, load, running jobs, goldens, overlays + size, VM rustc vs the pin (`WARNING` on mismatch) |
| `clean [--days N] [--full] [--force]` / `clean-merged` / `clean-agent` | remove idle snapshots / targets / bundles; those of merged-or-gone agents; this checkout's agent targets |
| `gc [--vm X] [--target-gb N] [--dry-run]` | the lease-aware disk GC (use instead of `rm -rf` over ssh); lists leases |
| `disk JOB [COUNT]` | dry run of the disk guard (estimate, free space, deletable dirs) |
| `promote NAME.. [--vm X]` | promote golden overlays of worktrees `agent-<id>` into the VM's shared dir |
| `sccache [--zero]` | the shared compile cache's hits / misses / size |
| `nightly` | print the newest nightly report |

`--summary` (or `MCR_SUMMARY=1`): the full log goes to `U:/mcwt/reports/<job>.log`, only failures (failed tests with panic,
errors, `test result:` lines, the final line) are printed - the form agents use. `--vm` default is `civo` (`DEFAULT_VM`);
`test` and `clippy` default to `auto` and agents never name a VM.

**VM table (`VMS` in `remote.py`)**: one row per machine with `user`, `host`, `key` (a path under `~/.ssh`; keys never in the repo),
`slots` (heavy jobs at once), `jobs` (`CARGO_BUILD_JOBS` per slot), `floor_gb` (free disk to keep), optional `weight` and `small`.

| VM | Spec (code comments / `docs/CLOUD.md`) | State at this commit |
|---|---|---|
| `civo` | 16 vCPU / 29 GB, 73 GB root + 296 GB `/data` (bind-mounted at `/home`, `/tmp`); 1 slot x 8 jobs, floor 40 | `DEFAULT_VM`, auto tier 0, full goldens |
| `ovh` | 32 vCPU / 61 GB, 400 + 500 GB; `OVH_SLOTS` 2 x 8 jobs, floor 40 | auto tier 1, full goldens (change `OVH_SLOTS` on a resize) |
| `oracle` | 20 vCPU / 47 GB, 193 GB (cannot grow); 1 slot x 10, floor 25 | auto tier 2; the only VM with a perf PMU (`remote.py perf` default) |
| `akamai` | 4 vCPU / 15 GB + 8 GB swap, 161 GB; 1 slot x 3, floor 10, `weight` 4, `small` | auto tier 3: light jobs prefer it, heavy only as a last resort |
| `aws` `gcp` `azure` `ibm` | historical rows | out of `AUTO_VMS` (aws suspended 2026-11-23, gcp retired 2026-11-22, ibm in `RETIRED_VMS`) |

`AUTO_VMS = (civo, ovh, oracle, akamai)`, `AUTO_TIER = {civo 0, ovh 1, oracle 2, akamai 3}`, `GOLDENS_VMS = (oracle, civo, ovh, akamai)`.
`choose_vm` (`--vm auto`) probes each VM (cached 60 s: free disk, golden count, testpar jobs, cores, load). **Job size classes**
(`job_size` / `test_size`): `LIGHT` (1-2 crates, none in `BIG_CRATES = {client, mc-client, render-vk, render-gl}`), `LIGHT_WARM` (a
`-k` test; light only where the agent's target is warm), `HEAVY` (workspace tests / clippy, client, cross builds, captures).
`allowed_vms` and `overflow_pool` pick the best (group, tier) with a free heavy slot (`queue_pressure < 1`); when all are busy
queues are ranked by jobs per slot x weight. A checkout keeps the VM holding its target dir unless that slot is busy and another is
free. A NEW agent target dir books `new_target_gb` (1.3 x the biggest live agent target there, `NEW_TARGET_GB["test"]` 70 default) plus
headroom, in a short `cache_lock` file (never held across an ssh). Disk guard `DISK_NEED_GB` (GB: mutate 15 per worker, capture 1 per suite
with `CAPTURE_ALL_GB` 50 for a whole set, verify 20, test 10); `--force-disk` overrides.

**Disk budget** (`vm_disk.py`, `docs/ref/VM-DISK.md`): (1) *lean targets*: `test` / `verify` / `mutate` jobs export
`CARGO_PROFILE_{RELEASE,CHECKED,DEV,TEST}_DEBUG=0` and `CARGO_INCREMENTAL=0` (`LEAN_ENV`; cross / perf / capture keep debug); a target
dir carries a `.mcr-profile` stamp and is wiped WHOLE when it changes or the dir passes `RECYCLE_GB` 90 (partial deletes gave E0463 /
E0460). (2) *leases*: a PC process owning VM dirs keeps `U:/mcwt/leases/<snapshot>~<what>~<pid>.json`, touched every 30 s (stale after
180 s); the GC never removes a leased checkout's dirs. (3) *admission*: free disk minus floor minus the growth other leased jobs may
still take; a job that does not fit **waits** (`MCR_DISK_WAIT_S`, default 7200, re-asks every 150 s and runs the GC). GC order
(`gc_plan` / `gc_orphans`): idle dirs of agents without a worktree, orphan `*-s-agent-<id>` dirs, then targets of agents with a
worktree (45 min idle). Tests: `test_remote.py` (plus doctests in `remote.py`), `test_vm_disk.py`.

### 5.6 VM bootstrap (`cloud_setup.sh`, `docs/CLOUD.md`)

`tools/scripts/cloud_setup.sh [-j N] [SUITE ...]` (idempotent): (1) Rust via rustup into `tools/rust/{rustup,cargo}` at the exact
`rust-toolchain.toml` channel (never `stable`), plus sccache 0.18 (SHA-256 checked, cache `/tmp/mcwt-sccache`, 40 GB cap); (2)
Azul Zulu 8.0.504 into `tools/jdk/zulu8` (SHA from Azul's API) and a Java 17+ for build tools (`MCR_TOOL_JAVA`, else
`tools/jdk/zulu17`); (3) `setup_reference.py fetch mappings tools remap` retried up to 5 times (`MCR_RETRIES`); (4) with SUITE
arguments, `oracle.py -j N SUITE ...`. Afterwards `. tools/env.sh` (bash) or `. .\tools\env.ps1` sets `RUSTUP_HOME`,
`CARGO_HOME`, `JAVA_HOME`, `PATH` and `RUSTC_WRAPPER` (sccache). Timings go to `target/cloud-setup/timings.txt`.

New-VM recipe as done for Civo / OVH / Akamai (`docs/CLOUD.md`, per-VM sections): apt packages (build-essential cmake pkg-config
libssl-dev git python3 unzip xvfb mesa/vulkan drivers, audio / X dev libs, perf tools, zstd rsync curl jq, clang lld); on VMs with a
second disk, bind-mount `/data/home` at `/home` and `/data/tmp` at `/tmp` (NOT symlinks: `remote.py` measures `df $HOME`);
`git config --global --add safe.directory '*'`, `git init ~/mc-rs`, `remote.py sync HEAD --vm X`, `cloud_setup.sh -j N`,
`mkdir -p ~/mcwt/reports`; goldens streamed VM -> PC -> VM through ssh tar (no key copied anywhere), or VM-to-VM rsync with a
temporary key pair; then add a `VMS` row (and `golden_diff.py`'s VM table), `AUTO_VMS`, `AUTO_TIER`, `GOLDENS_VMS`.
Rust pin: `rust-toolchain.toml` `channel` (an exact `x.y.z`); `rust_pin.py` prints it and parses `rustc -V`; `remote.py status`
compares each VM; to move the project change that one line, then run `cloud_setup.sh` on each VM (a different clippy version
flags lints in untouched files and fails prelands). `docs/ref/VM-DISK.md` documents the disk budget above.

### 5.7 Other pipeline scripts

| Script | Purpose / flags | Output |
|---|---|---|
| `cross_build.py [--vm civo] [--rev REV] [--fast] [--keep-debug] [--no-sccache] [--no-icons] [--out DIR] [--pgo PROFDATA\|--no-pgo\|--pgo-gen] [--linux-only\|--no-linux] [--only client] [--extra-exe X]` | Build the Windows programs ON the VM (`x86_64-pc-windows-gnu(llvm)`, llvm-mingw UCRT, `dist` profile with `package_personal.build_cmd`'s packages and features), strip DWARF, verify no MinGW runtime DLL import, write `SHA256SUMS`; also the static Linux `mc_serve` / `mc-agent` (musl). Mojang files never go to the VM | `target/cross/<profile>/` (+ `CROSS_BUILD.txt`: commit, profile, features, sizes; `linux/`) |
| `pgo_collect.py` | PGO: run the instrumented client + server through bench scenes on the PC, merge `.profraw` on the VM | `vendor-private/pgo/mc.profdata` (never in git) |
| `det_check.py [--vm oracle] [--out DIR] [--no-build]` | worldgen cross-platform determinism: Linux vs cross-built Windows `worldgen_digest_print` lines | `DET OK` / `DET DIFF` |
| `package_personal.py [--no-bump] [--highlights ..] [--fast] [--vm] [--no-build] [--no-pgo]` / `package_friend.py` / `package_smoke.py` / `make_installer.py` / `buildver.py` | personal build zip with the user's own jars (second PC only) vs a Mojang-free friend zip; smoke start of the packed exes; installers; `VERSION` + `docs/BUILDS.md` (0.MINOR.PATCH) | `dist/` (gitignored). Covered in `launcher-installer-update.md` |
| `nightly.py` / `nightly_install.py [--vm] [--time 09:00] [--dry-run] [--uninstall]` | unattended nightly full gate ON a VM (cron 09:00 UTC; main = last `remote.py sync main`): verify with perf-layer + export, compare with the last night, auto-bisect new failures, delete targets. `--dry-run`, `--latest`, `--date D`. Exit 3 when another night holds the lock | `~/mcwt/reports/nightly/<date>.{json,txt,verify.log}`; `remote.py nightly` prints the newest |
| `np_triage.py [--csv] [-o FILE] [--write-not-ported] [--check]` | scans `crates/**/*.rs` for "not ported" panics / `todo!` / `unimplemented!`, classifies (D kept via `tools/scripts/np_kept.txt`, open, not-game); `--write-not-ported` regenerates `docs/NOT_PORTED.md` (+ `docs/reports/np-triage.md`); `--check` fails on an unlisted site | |
| `queue_archive.py [--dry-run] [--queue docs/QUEUE.md] [--out docs/history/queue-YYYY-MM.md]` | moves closed rows (landed / done / closed / dropped / superseded / merged / shelved / no-go / accepted ...) verbatim to the history file, keeps `QUEUE.md` to open rows | `docs/history/queue-YYYY-MM.md` |
| `archive_pending.py [--dry-run] [--days 7] [--max-bytes 8192]` | `docs/decisions/pending/*.md` older than 7 days and <= 8 KB go to `docs/decisions/archive/YYYY-MM.md` and are `git rm`'d (called by `land.py`; grep still finds them) | |
| `pace.py USED_PCT [--reset ISO] [--rate R] [--target P --by ISO] [--now ISO]` | the hourly weekly-usage check in one line: `GO` / `HOLD` against the line 99.9 - rate x hours_left (week resets Wed 03:00 UTC), plus the first open `todo` row of `docs/QUEUE.md` | stdout |
| `coverage.py run [--vm] [-p PKG] [-k S] [--keep]` / `analyse` / `show FILE [--top N]` | `-C instrument-coverage` over mc-core / mc-server / mc-net tests on a VM (~30 GB) | `U:/mcwt/reports/coverage-<name>-<vm>.{json,txt}` |
| `wgbench.py`, `wg_gates.py [size\|perf\|fuzz\|client\|all]`, `blend_quality.py`, `height_audit.py` | worldgen benches, size / perf gates, blending quality (reports in `U:/mcwt/reports/blend-quality/`) | |
| `stress.py [--client\|--server\|--netio] [--compare REV] [--rounds N] [--scenarios a,b] [--list] [--exe P --label L] [--set-baseline] [--no-history] [--vm oracle]` | the standard stress suite: fixed seeded scenarios, A/B interleaved, medians; client on the PC GPU via a cross-built exe + `MC_BENCH_SPEC`, server via `remote.py perf` (judge by tick-thread instructions, not wall time) | `docs/perf/stress-baseline.json`, a row in `docs/perf/STRESS-HISTORY.md` |
| `perfbench.py`, `perf_bench.py`, `perf_ab.py`, `gpu_gate.py`, `gen_bench.py`, ... | server and client perf rigs (see 7.4) | |

### 5.8 Mutation testing (`mutate.py`, `mutgen.py`, `tests/mutants/`)

`mutgen.py REV|A..B [-o tests/mutants/D112_shear.py] [--max 40] [--path ...] [--files --path FILE]` mechanically mutates the
added lines of a commit (comparison flips, `&&`/`||`, integer / float literal +1, `+`/`-`, `true`/`false`, dropped `!`, deleted
calls); candidates are located in HEAD by text and unlocatable ones are written as `# NOT LOCATED`. A mutants file is Python
`MUTS = [(path, old, new), ...]` (`old` must occur exactly once, else SKIP); `tests/mutants/` holds 283 of them
(`D<n>_<name>.py`, `A1_..`, `B2_..`, `vk6..vk9`, `np-*`).

`mutate.py MUTANTS.py (--test crate/binary [--test ..] | --cmd "cargo test ..." | --testpar "-p mc-server") [-n N] [--base N]
[--timeout S] [--recheck] [--allow-baseline-fail]` runs parallel worktrees `U:/mcwt/w<N>` (or `<checkout>/../mcwt/w<N>`) each
with `target<N>`, all reset to HEAD (commit first). Baseline first (unmutated tests must pass, else exit 2). Verdicts: KILLED
(`test result: FAILED` or timeout), SURVIVED (`ok.`), COMPILE-ERROR / NO-RESULT, STALE-BUILD (the build did not recompile the
mutant's crate; mtimes are forced strictly later), INVALID (every failing test panicked on a missing golden: the oracle was not
captured), FLAKY (changed verdict on `--recheck`). Reports `U:/mcwt/reports/<name>-<timestamp>/{results.txt,m<idx>.log}`. On a VM:
`remote.py mutate FILE --test T -n N`. On Windows Git Bash is needed (the subprocess `bash` can be WSL). Tests: `test_mutgen.py`.

### 5.9 Soak, stress and live checks

`soak_night.py run|plan|summarize [--hours 14] [--bin-dir DIR] [--vm auto] [--lanes pc,vm,agent] [--smoke] [--out DIR]`: overnight soak
of the final build in three lanes (PC: up to 3 game sessions - LOD flights, single player with default / heavy extensions, village,
dimensions, Deep, multiplayer, HDR; VM: `mc_serve` longhaul with churning bots, a kill -9 every 4th cycle, world integrity checks;
agent: a real `mc-agent` driven by `agent_soak`). Output `U:/mcwt/reports/soak-night-<date>/SUMMARY.md` (PASS / WARN / FAIL per job).
`soak_serve.py run|vm` (console admin commands + `mc_bot --portal --churn` soak) and `soak_integrated.py` (single player through the
integrated server, scripted player + console + LAN bots, `run/soak-integrated/`) need `mc_serve`, `mc_bot`, `mc-client` from
`cross_build.py` and go through `bgproc` / `pc_gate`. Docs: `docs/SOAK_SERVE.md`. The 48 `check_*.py` scripts are live harnesses
(movement audit, interaction matrix, sound audit, multiplayer, world exports, sorting ...): each runs the original and / or the Rust game
on scenario worlds from `tools/screens/` and compares logs; run them by name.

## 6. PC safety: `pc_gate.py`, `bgproc.py`, worktrees

- **`bgproc.py`**: every script that starts a game window or local server goes through `popen_background` / `run_background` /
  `call_background` (windows) or `popen_game` / `run_game` / `call_game` (headless game processes). A test window NEVER takes
  keyboard, mouse or focus (user rule 2026-10-21). The Rust client runs `SW_SHOWNOACTIVATE` + `MC_NO_FOCUS=1`; the original
  client (`java`) is created on a hidden desktop `mcbg` (`BGPROC_DESKTOP=0` turns that off). `foreground_window()`,
  `cursor_pos()` are for checks.
- **`pc_gate.py`**: machine-wide game-session slots (`MCR_PC_GAME_SLOTS`, default 3; lock files `U:/mcwt/locks/pc-game*.lock`,
  FIFO queue `pc-game.q/`, stale after `MCR_PC_STALE_SECS` 600, wait timeout `MCR_PC_GATE_TIMEOUT` 14400). Every session is pinned
  to the SAME highest half of the cores (`MCR_PC_CPU_FRACTION` 0.5; `MCR_PC_FULL_CPU=1` opts out) at below-normal priority.
  **Benchmarks are exclusive**: `MCR_PC_BENCH=1`, `bgproc.mark_bench()` or `pc_gate.py run --bench -- <cmd>` waits for all
  sessions, then holds all slots. **Low power is the default** (2026-11-23): EcoQoS, `MCR_PC_LOW_POWER_CORES` 4,
  `MC_LOD_MESH_THREADS` / `MC_LOD_SEED_THREADS` / `MC_PERF_WORKERS` = `MCR_PC_LOW_POWER_THREADS` 2, `MC_BG_FPS` =
  `MCR_PC_LOW_POWER_FPS` 30; a bench measuring frame time or CPU must pass `--full-power` (or `MCR_PC_FULL_POWER=1`) and say
  which mode. Only processes the module launched are touched. Off Windows the gate is off unless `MCR_PC_GATE=1`.
  `python -I tools/scripts/pc_gate.py status` shows holders and queue. Tests: `test_bgproc.py`, `test_pc_gate.py`.
- **`worktree.py`**: detached worktrees under `WT` for `verify.py` / `mutate.py` (`lock_worktree` / `unlock_worktree`, numbered
  `w<N>`), reset with `checkout -f` + `clean -fd`, and `LINKS = (oracle/golden, vendor-private, reference, tools/rust, tools/jdk,
  tools/bin)` junctions / symlinks to the main tree's gitignored inputs. `worktree.py link` re-links inside any worktree.
- **JUNCTION DANGER.** A recursive delete through a junction once wiped the main tree's goldens, reference and JDK (2026-10-14,
  again later). `clean_worktrees.py [--dry-run] [--also-unmerged-empty]` removes every junction / symlink in a worktree first
  (found with `os.walk(followlinks=False)`), deletes only when none is left, only for worktrees whose branch is merged into
  main with no uncommitted tracked changes and no non-empty `golden-overlay`, then deletes the branch and prunes. Never delete a
  worktree by hand with `rm -rf` / `Remove-Item -Recurse` before removing its junctions. Agents' worktrees are
  `.claude/worktrees/agent-<id>`; never `cd` into another agent's worktree.

## 7. Table generators (`gen_*.py`) and `tools/` subfolders

### 7.1 Generators: what they produce and when to rerun

| Script | Generates | Source | Rerun when | Guard |
|---|---|---|---|---|
| `gen_block_table.py` | `crates/mc-core/src/block_table.rs` | `oracle/golden/blocks.golden` (`oracle.py blocks` first) | the Block registry golden changes | `mc-core/tests/oracle_blocks.rs` |
| `gen_item_table.py` | `crates/mc-core/src/item_table.rs` (items, `Enchantment.ALL`, dungeon loot) | `items.golden` | items golden changes | `oracle_items.rs` |
| `gen_decorator_table.py` | `crates/mc-core/src/decorator_table.rs` | `decorators.golden` | decorators golden changes | `oracle_decorators.rs` |
| `gen_recipe_table.py` | `crates/mc-core/src/recipe_table.rs` | `recipes.golden` | recipes golden changes | `oracle_recipes.rs` |
| `gen_tool_table.py` | `crates/mc-core/src/tool_table.rs` (mining speed / canMine) | `recipes.golden` | same | `oracle_recipes.rs` |
| `gen_item_display_names.py` | `crates/mc-core/src/item_display_names.rs` | `worldcmds2.golden` (`iname` records) | item names change | `mc-server/tests/oracle_cmds2.rs` |
| `gen_item_names.py` | `crates/mc-content/src/item_names_table.rs` (snake_case names for loot tables) | `item_display_names.rs` | after the display-name table | |
| `gen_lang_names.py` | `crates/mc-core/src/lang_names.rs` (potion / spawn-egg names) | `en_US.lang` of the server jar + decompiled `reference/src/server` | rarely | |
| `gen_float_table.py <golden dir>` | `crates/mc-jvm/tests/float_table.rs` (x86 float results for the arm parity guard) | math goldens (run where they live: VMs) | arm-float-parity guard changes | `mc-jvm/tests/float_parity.rs` |
| `gen_block_render_table.py` | `crates/client/src/block_render_table.rs` (render type, shapes, sprites per face and meta, atlas names) | `tools/blockrender/BlockRenderDump.java` run on the ORIGINAL `client.jar` | block rendering data changes | raw dump in `tools/blockrender/build/` (gitignored) |
| `gen_item_gui_table.py` | `crates/client/src/item_gui_table.rs` (creative tabs, tooltips, rarity, tints, 3D item looks) | `tools/itemgui/ItemGuiDump.java` on the original client | item GUI data changes | `tools/itemgui/build/` gitignored |
| `gen_packets.py` | `crates/mc-net/src/packets_gen.rs` (simple packet codecs; "MANUAL" ones listed on stdout, written by hand) | decompiled `reference/src/server/.../packet` | a packet class is (re)generated | |
| `gen_settings_doc.py [--check]` | `docs/ref/SETTINGS.md` from `crates/mc-settings/src/registry.rs` (text parse of the `tog/slider/...` builder rows) | the registry | after adding or editing a setting row; `--check` exits 1 when stale | |
| `gen_sort_groups.py [--check]` | `crates/mc-core/src/inv_sort/groups_table.rs` | `docs/extensions/inventory-sorting/groups.csv` (+ `groups.md` order; checked against the item registry by `check_sort_groups.py`) | the CSV changes | `test_gen_sort_groups.py` |
| `gen_ctm_testpack.py` | `crates/client/testdata/ctm_pack/` (4x4 solid-colour CTM test pack) | none; deterministic | the CTM test pack changes | |
| `gen_fortress.py`, `j2r.py` | Rust method bodies translated from decompiled Java (porting aid; output is reviewed, oracle-verified) | `reference/src/` | porting, by hand | |
| `nbtfuzz_table.py`, `nbtfuzz_coverage.py`, `nbt_audit.py` | `oracle/java/server-src/oracle/NbtfuzzTable.java` (every entity key / block-entity id's tags); coverage and static tag audits | decompiled writers | NBT writers change | |
| `tools/blockrender/gen_special.py` + `java2rs.py` | `crates/client/src/block_renderer/generated.rs` (fire, redstone wire, tripwire, wall, fence gate, cocoa, piston head) via a typed mini Java -> Rust translator | `reference/.../BlockRenderer.java` | block-renderer special cases change | |

Rule of thumb: the generated `.rs` is checked in and is **guarded by a differential test against the golden**, so a stale or
hand-edited table fails the tests. Regenerate through the script, never by hand.

### 7.2 `tools/` subfolders

| Folder | Holds |
|---|---|
| `tools/bytecode-tools/src` | `AccessWidener.java`, `BytecodeDiff.java`: used by `setup_reference.py` `remap` / `verify` |
| `tools/blockrender/` | `BlockRenderDump.java` (dump from the original client), `gen_special.py`, `java2rs.py` |
| `tools/itemgui/` | `ItemGuiDump.java` (creative tabs / tooltips dump from the original client) |
| `tools/clientprobe/` | `RelightDump.java`: starts the original client and dumps blocks, both light layers and height maps on request (`check_server_relight_clients.py`) |
| `tools/perf/` | `PerfBench.java` (original client on a scripted camera path; the Rust client replays the same spec via `crates/client/src/bench.rs` / `MC_BENCH_SPEC`), `GapProbe.java` (render-window gap after respawn / teleport) |
| `tools/screens/` | the screenshot oracle (section 4) |
| `tools/oracle_beta/` | Beta 1.7.3 generator oracle (WG-BETA-0): `fetch_reference.py` (version manifest -> `reference/beta173`, feather b1.7.3 names), `run_harness.py [--seeds ..] [--no-store]` runs `src/Beta173Harness.java` twice (determinism) and stores 9 goldens (3 seeds x raw / populated / light, 8x8 chunks) under `oracle/golden/beta173/`; last line `BETA173 GOLDENS OK` |
| `tools/dev/` | `bisect_gl.py`, `solve_narrow.py`: scratch tools from the original decompile fidelity work |
| `tools/java/PropOrder.java` | prints `server.properties` key order of the original (for the Rust writer) |
| `tools/friend/README.txt` | the README shipped in the friend zip |
| `tools/jdk/` (zulu8, zulu17), `tools/rust/` (rustup, cargo, sccache), `tools/bin/` (remapper, Vineflower) | gitignored, installed by `cloud_setup.sh` / `setup_reference.py`; `tools/env.sh` / `env.ps1` put them on `PATH`; `tools/build-test.bat` is the user's own test-build launcher |

### 7.3 Python tests (`tools/scripts/test_*.py`)

Plain scripts run with `python -I tools/scripts/test_<name>.py` (42 files, mostly `unittest`; `remote.py` also carries doctests).
They cover the pipeline itself (`land`, `land_trial`, `land_screens`, `preland`, `remote`, `vm_disk`, `testpar`, `flake_gate`,
`golden_paths`, `backup_goldens`, `bgproc`, `pc_gate`, `screens`, `mutgen`, `nightly`, `np_triage`, `pace`, `queue_archive`,
`archive_pending`, `cross_build`, `rust_pin`, `stress`, `perfbench`, `soak_night`) and the packagers / small tools. `preland.py` runs
the `test_*.py` of every script a branch changed, so editing a script means keeping its test green.

### 7.4 Bench / picture-gate families (not listed one by one)

Well over 100 scripts are named after the extension slice that introduced them: `<slice>_bench.py` (GPU / CPU ms, A/B interleaved,
PC with a cross-built exe or a VM) and `<slice>_diff.py` / `*_shots.py` (picture gates: the same exe draws screens scenes with one
switch off and on via `MC_GFX_DIFF=<key>:N:seed[:radius[:vertical]]` and compares byte for byte, or screenshots for the user).
Families: client perf (`af_`, `entity_*`, `graph_`, `occlusion_`, `translucent_`, `n1..n3`, `rd80*`, `gpu_gate`), look (`atm*`, `ctm_*`,
`fog_*`, `hdr_shots`, `vk_*`), LOD (`lod*`), villagers (`vox*`), worldgen (`presets3_shots`, `studio*`). Benches call
`bgproc.mark_bench()`, judge by medians of interleaved rounds and state low-power vs `--full-power`; server perf is judged by
tick-thread instruction counts (`remote.py perf`), because VM wall time swings 30 %+ with load.

## 8. Entry points (what to run first)

- Is my change ready to report? `python -I tools/scripts/preland.py --quick` (agents; `--dry-run` prints the plan).
- One test on a VM: `python -I tools/scripts/remote.py test --summary -- --profile release -p mc-core -k <name>`.
- Land: `land.py <branch> [...]`; before a user build `land.py --full`, then `package_personal.py`.
- Goldens: `remote.py capture world<x>` (VM) or `oracle.py` where the reference exists. Screenshots: `screens.py all [SCENE ...]` (PC GPU).
- Disk full on a VM: `remote.py status --vm X`, then `remote.py gc --vm X --dry-run`. New VM: section 5.6.

## 9. Invariants and gotchas

- `python -I` always (no cwd imports), Python 3.10+, stdlib only (some scripts are copied to VMs).
- Heavy work never on the user's PC; agents pass `--vm civo` / `auto`, never `--local`. The PC is for editing, GPU screenshots, benches.
- Goldens, jars, `reference/`, `vendor-private/` are Mojang-derived: never committed, never copied off their machine (except the
  VM-to-VM tar stream of the whole set). `.gitignore` covers `vendor-private/`, `reference/`, `oracle/golden/`, `oracle/build/`,
  `tools/jdk/`, `tools/bin/`, `tools/rust/`, `target/`, `*.jar`, `*.mca`.
- The oracle runs the ORIGINAL jars only (D28/D30); a non-deterministic suite is a probe bug to fix before it becomes a golden;
  goldens come from x86_64 (aarch64 differs). Probes and servers use offline mode, loopback, ephemeral ports.
- A recapture from a worktree goes to the overlay and reaches the shared dir only when `land.py` promotes it.
- VM test targets carry no debug info (no backtrace line numbers); `MCR_VM_DEBUG=1` for one job.
- Never hand-edit generated tables or `docs/NOT_PORTED.md` / `docs/reports/np-triage.md` (a merge conflict there: take ours, regenerate).
- Windows: mutation runs need Git Bash (the generic `bash` may be WSL). Big temp files go to `D:/mc-offload/scratch`, never C: temp.
- One agent per worktree; do not spawn agents while a land is merged but unpushed.

## 10. How to add something

**A new oracle probe / player scenario** (parity lane, `docs/ref/PARITY.md`):
1. `oracle/java/server-src/oracle/Scenario<Name>.java` (copy `Scenario.java` or a sibling; `Names` for every reflective name).
2. `oracle/suites/world<name>.json` (`mode: "players <ticks> <name>"`, `boot: true`, spawn flags): no shared file is edited.
3. Capture on a VM: `python -I tools/scripts/remote.py capture world<name>` (twice, determinism-checked; from a worktree into the overlay).
4. `crates/mc-server/tests/oracle_<name>.rs` from `oracle_breed.rs` (`common::start("world<name>.golden")`, feed `clientpkt` records,
   `compare` every tick); assert the counts of what happened are non-zero.
5. Optionally `mutgen.py` + `remote.py mutate`; then `preland.py` and `land.py --full <branch>`.

**A client-side probe suite:** add a class under `oracle/java/src/oracle/`, register the name in `Probe.main`'s default list and
dispatch chain, capture with `oracle.py <suite>`, read it with `mc_golden::load`.

**A screenshot scene:** `tools/screens/scenes/<name>.txt` (keys in 4.2; a synthetic world is a new entry in `build_world.py`), then
`screens.py oracle <name>` (original, on the PC), `screens.py all <name>` until identical; commit only the `.txt`. Look extensions
that are ON by default: `rustonly=1` + `golden=<scene>` + `lookmask=1` + `mask=`.

**A generated table:** copy a `gen_*.py` (`golden_paths.find_or_shared` for input; docstring with the run line), add a differential
test comparing the table with the golden.

**A VM:** section 5.6; the `VMS` row, `AUTO_VMS`, `AUTO_TIER`, `GOLDENS_VMS`, `golden_diff.py`'s VM table, `docs/ref/COMMANDS.md`,
`docs/CLOUD.md`; check with `remote.py status --vm NEW`.

**A script:** stdlib only, `python -I`, usage docstring, pure functions apart from I/O, `test_<name>.py` beside it (preland runs it),
logs under `U:/mcwt/reports/`, game processes through `bgproc`, benches with `mark_bench()`.

**A known-flaky test:** `crate/test  # reason, date` in `tools/flaky_tests.txt` (reason mandatory), only after proving it is timing or
port related.

## 11. Further reading

- `docs/ref/ORACLE.md` - how the oracle works (read before writing a probe); `oracle/suites/README.md` - suite JSON.
- `docs/ref/PARITY.md` - the parity lane; `docs/ref/WORKFLOW.md` - lanes, roles, briefs, landing; `docs/ref/COMMANDS.md` - the command
  list (long, one line per tool); `docs/ref/VM-DISK.md` - disk budget, leases, lean targets.
- `docs/CLOUD.md` - VM setup per provider, timings, Linux portability, the Rust pin; `docs/MUTANTS_VM.md` - mutation wall times.
- `docs/FIDELITY.md` - what is verified against the original; `docs/NOT_PORTED.md` (generated; grep, never read whole); `docs/DECISIONS.md`
  (grep `^## D30`, `D155` screenshots, `D189` heavy slots, `D220` golden diff; `D218` has no entry, the remote workflow is in `docs/CLOUD.md`).
- `docs/SOAK_SERVE.md`, `docs/SERVER_PERF.md`, `docs/CLIENT_PERF_VULKAN.md`, `docs/perf/STRESS-HISTORY.md` - soaks, perf rigs, results.
- `docs/BUILDS.md` and `VERSION` - build version log (0.MINOR.PATCH).
- Sibling handbook files: [mc-core](./mc-core.md), [server-and-net](./server-and-net.md), [client-and-render](./client-and-render.md),
  [launcher-installer-update](./launcher-installer-update.md), [hosting-and-remote](./hosting-and-remote.md);
  [../BUILD-AND-RUN.md](../BUILD-AND-RUN.md), [../ARCHITECTURE.md](../ARCHITECTURE.md), [../GLOSSARY.md](../GLOSSARY.md).
