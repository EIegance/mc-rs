# Commands and tooling

Open when you need to build, test, capture, verify or run something. Heavy jobs go to the VMs (`remote.py`; AWS was shut down 2026-10-28 (credits): Oracle is the only VM, the default and the `--vm auto` candidate; its goldens were copied from AWS, the AWS-only ones are in `D:/mc-golden-backup/aws`. Test and clippy default to `--vm auto`, which picks the VM with room, and a checkout keeps the VM that holds its target dir).

## Commands
All Python runs use `python -I`. Needs Python 3.10+, a Java 17+ `java` on PATH (or `MCR_TOOL_JAVA`) for build tools; the game itself always uses `tools/jdk/zulu8` (see `docs/DECISIONS.md` D3).
- Reference build (all stages, idempotent): `python -I tools/scripts/setup_reference.py`
  - stages: `fetch mappings tools remap decompile compile verify`; extra: `diffpatches`, `acceptverify`
  - `verify` fails on any recompiled-vs-original difference not in the accepted baseline (`vendor-private/verify-baseline/`); review new findings before `acceptverify`
  - after hand-editing `reference/src/<side>`: `python -I tools/scripts/setup_reference.py diffpatches` (saves patches to gitignored `vendor-private/patches/`)
- Bytecode fidelity check only: `python -I tools/scripts/setup_reference.py verify` (reports in `reference/verify/`)
- Run server: `python -I tools/scripts/run_reference.py server --variant {original|named|recompiled} --nogui` (forces online-mode=false)
- Run client: `python -I tools/scripts/run_reference.py client --variant {original|named|recompiled} --username NAME [--server localhost:25565]`
- Toolchains for a shell: `. tools/env.sh` (bash) or `. .\tools\env.ps1` (PowerShell) â€” project-local Rust + JDK 8
- Run oracle capture (golden data, determinism-checked): `python -I tools/scripts/oracle.py [-j N] [suite ...]` (world suites and their reruns N at a time) - probes are remapped to official names and run against Mojang's ORIGINAL jars (D30); use `oracle.Names` for any reflection or name in probe code
  - whole-world suites `worlddefault`, `worldlarge`: the original server generates + populates its spawn area (D25)
- Run all Rust tests (differential vs golden), parallel on all cores: `python -I tools/scripts/testpar.py` (profiles `checked` - release speed with overflow checks and debug assertions, replacing the slow debug run - and `release`; both must pass before a push; ~2.5 min). While iterating: `python -I tools/scripts/testpar.py --profile release -k oracle_breed` (or `cargo test -p mc-core --release --test oracle_ticks redstone`)
- Verify a commit on a snapshot worktree (tests both profiles + clippy, main tree stays free): `python -I tools/scripts/verify.py [REV] [--perf-layer] [--export]` â†’ `VERIFY OK <rev>`; the player builds ship the performance layer (2026-10-15), so gate pushes with `--perf-layer`
- Land: `python -I tools/scripts/land.py BRANCH...` (fast: merge + check + push; the check is skipped when the merged tree has a `preland-ok` stamp, else `preland.py --quick --local --deps`; `--remote` = the VM check); `land.py --full [BRANCH...]` (verify: release + perf-layer + export, one perf-layer screenshot pass, on the PC when no VM answers; `--full-both` = both profiles and both screenshot passes; before every user build and for parity fixes); `--dry-run` shows the steps
- Agents' check on the PC: `python -I tools/scripts/preland.py --local --quick [--deps] [--dry-run]` (below-normal priority, `target/preland`, one clippy pass with the shipped features over the touched crates, release tests of the touched crates; writes the `preland-ok` stamp on a clean committed tree; `MCR_LOCAL=1` makes it the default, `--vm oracle` / `--remote` offload)
- Mutants from a commit, mechanically: `python -I tools/scripts/mutgen.py REV -o tests/mutants/D<n>_<name>.py [--max 30]` (REV may be a range A..B; candidates are located by text in HEAD, unlocatable ones are listed as NOT LOCATED)
- Mutation testing in parallel worktrees (below-normal priority): `python -I tools/scripts/mutate.py tests/mutants/D110_breed.py --test mc-server/oracle_breed -n 4 [--base 4]`
- Heavy jobs on the Linux VMs (D218, docs/CLOUD.md; the PC stays free; goldens live on the VM): `python -I tools/scripts/remote.py verify REV [--vm aws|oracle]` (prints `VERIFY OK <rev>` like verify.py; report in U:/mcwt/reports/), `remote.py test [--vm auto|aws|oracle] [--no-goldens] [--dry-run] -- <testpar args>` (current work incl. uncommitted; `--no-goldens` = the tests read no golden file; `--dry-run` prints the VM choice and the disk checks, starts nothing), `remote.py clippy [--vm auto] [--dry-run]` (verify.CLIPPY_PASSES, both `--all-targets`, the perf pass with client/vulkan, on the current work: agents use this, never `verify`), `python -I tools/scripts/preland.py [--vm auto] [--keep] [--dry-run]` (the pre-report check agents must pass: clippy + tests of the touched crates and their dependents + test-data readers + python tests + not-ported check; the golden-reading crates' tests run on AWS, the rest `--no-goldens` on the VM with room; afterwards this checkout's agent target dirs are deleted on the VMs it used unless `--keep`; last line `PRELAND OK` / `PRELAND FAILED: <reasons>`), `remote.py sccache [--zero]` (the VM's shared compile cache stats; `test` / `clippy` take `--no-sccache`), `remote.py capture SUITE... [-j N]`, `remote.py mutate FILE --test mc-server/oracle_x [-n N]`, `remote.py clean-agent [--vm]` (deletes this checkout's target dirs on a VM), `remote.py status|clean|clean-merged|sync|attach` (clean-merged: the snapshots/targets of merged or gone agent branches on a VM; land.py runs it itself)
- World generation bench (stage timers, record sizes; docs/extensions/worldgen/PLAN.md section 7): `python -I tools/scripts/wgbench.py [--vm aws|oracle [--force-disk]] [-- --radius R --seeds a,b --runs N --no-structures --large --quick]` (= `cargo run --release -p mc-core --example worldgen_bench`; on a VM through `remote.py test` + fetching the log; prints a hash per seed, identical on every machine)
- Blend quality harness (WG-C4; old vanilla chunks next to a new config, 3 seeds x 7 configs x 4 frontier shapes, seam metrics + isometric/top-down PNGs + report in `U:/mcwt/reports/blend-quality/`, ~75 s on the PC): `python -I tools/scripts/blend_quality.py [--quick] [--check] [--out DIR --seeds 0,2 --configs sea+30 --shapes edge --no-png --serial]` (= `cargo run --release -p mc-core --example blend_quality`; `--check` asserts the thresholds, also `cargo test -p mc-core --release --test blend_quality`)
- Tall / deep world gates and fuzzers (WG-D9; docs/decisions/pending/wg-d9.md): `python -I tools/scripts/wg_gates.py [size|perf|fuzz|client|all] [--check] [--quick] [--seeds N --steps M --from SEED] [--renderer gl|vulkan --rounds N --no-build]` (size = region-file budgets `cargo test -p mc-core --release --test wg_d9_size`; perf = chunk load + server tick vanilla vs tall bands asleep/awake, `--example wg_gates`, instructions on Linux; fuzz = `wg_d9_fuzz` band-edge fuzzer + client `random_edit_stream` protocol-v2 sync; client = mc_serve vanilla vs tall + frame log, opens a background window)
- Server tick bench on the same heavy scene as the lossless survey (~2900 entities in busy, ~20 ms ticks): `python -I tools/scripts/remote.py perf --vm oracle --scene survey-busy [--rev A --rev B] [--rounds N] [--callgraph]` (= `--phases fly crowd busy tnt`; `busy` alone or before `crowd` has ~290 entities); BENCH-DET (2026-10-26): tick ms on the shared AWS box follows the other jobs' load (15 vs 22 ms per round), so decide on the `insn` rows (user-space instructions of the tick thread, `perf_event_open`, within 0.1 % run to run on crowd/busy/tnt) and use `--max-load N` (wait for the 1-min load) + `--rounds >= 4`; per-tick CSVs come back to `U:/mcwt/reports/perf-*-ticks/` (docs/SERVER_PERF.md section 4)
- Code coverage of the whole suite (S0; Oracle VM, `-C instrument-coverage`, ~1-2 h, 30 GB, summary back to U:/mcwt/reports/coverage-*.json/.txt): `python -I tools/scripts/coverage.py run [--vm oracle] [-p PKG] [-k SUBSTR] [--keep]`; read it with `coverage.py show FILE`. Numbers: docs/COVERAGE_MEASURED.md
- Back up goldens (PC mirror to D:, VM platform goldens; never deletes): `python -I tools/scripts/backup_goldens.py [--vm aws|oracle] [--dry-run] [--restore]`
- Launcher tests incl. live server start/stop: `cargo test -p launcher -- --include-ignored`
- Build the launcher: `cargo build --release -p launcher` â†’ `target/release/mc-launcher.exe`
- Hands-on sandbox build (fly, break / place blocks, creative inventory, live ticking world; D58b): `play-sandbox.bat` (needs the release client below), see `docs/SANDBOX.md`
- Rust server the original client can join: `cargo build --release -p mc-server` â†’ `target/release/mc_serve.exe [--world DIR] [--port P] [--seed N]` (loopback by default; `--host 0.0.0.0` for LAN; console: `save-all`, `stop`); join with `python -I tools/scripts/run_reference.py client --variant original --username NAME --server localhost:25565`
- Vanilla-export check of mc_serve's saved world (the original server loads and re-saves it): `python -I tools/scripts/check_world_export.py`
- Zip for a friend (launcher, client, mc_serve, README, VERSION; refuses any Mojang material): `python -I tools/scripts/package_friend.py [--no-build] [--no-bump] [--highlights "..."]` â†’ `dist/mc164-rust-v<version>-<commit8>.zip` (version scheme and build log: `docs/BUILDS.md`, `VERSION`; the packager bumps VERSION's PATCH and appends the row, uncommitted); tests `python -I tools/scripts/test_package_friend.py`; hosting guide `docs/HOSTING.md`
- Build the Rust client: `cargo build --release -p client` â†’ `target/release/mc-client.exe` (`--jar vendor-private/1.6.4/client.jar`; `--screenshot out.png --frames N` saves a frame and exits); the launcher's "Rust port" build starts it

## Tooling notes
- Original game targets **Java 8** and LWJGL 2.9.x. Use a JDK 8 for anything that must match the original runtime. Newer JDKs are fine for build tooling.
- Prefer scripting over manual steps so everything is reproducible from a clean checkout plus the user's own legitimately obtained game files.

## Repo layout
```
CLAUDE.md
docs/            PROJECT_BRIEF.md, PROGRESS.md, DECISIONS.md, FIDELITY.md, FORMATS.md
tools/           RetroMCP-Java, helper scripts (no Mojang files)
vendor-private/  GITIGNORED: client+server jars, version JSON, libs, natives, assets
reference/       GITIGNORED: deobfuscated decompiled sources (read-only reference)
oracle/          harness that runs the ORIGINAL jar headlessly and records golden data
engine/          our core game logic (client+server shared)
render-gl/       original-style OpenGL renderer backend
render-vk/       Vulkan renderer backend
crates/          Rust port: mc-jvm (Java semantics), mc-core (game logic), mc-golden (test reader), launcher
modloader/       mod loader + public mod API
launcher/        Windows launcher (instances, mods, offline profile)
tests/           differential, format round-trip, protocol, screenshot-diff tests
```
