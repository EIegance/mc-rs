# CLAUDE.md — Minecraft Java 1.6.4 Remake

Read this file first every session. Then read `docs/HANDOFF.md` (current state, oracle workflow, next steps), `docs/PROGRESS.md` (session log) and `docs/PROJECT_BRIEF.md` (full spec + roadmap).

## Mission
Build our own source-code version of Minecraft Java Edition **1.6.4** that is **behaviorally identical to the original, bugs included**, and then make it extensible:
a modern mod loader, a swappable Vulkan renderer (original OpenGL renderer stays the default), full import/export compatibility with vanilla 1.6.4 files, multiplayer (offline accounts only for now), and a simple Windows launcher for instances and mods.

## Git Conventions & Automation
- Create git commits automatically after completing each logical unit of work.
- Use conventional commit messages (e.g., "feat:", "fix:", "refactor:").

## Hard rules (never break these)
1. **The original 1.6.4 jar is the oracle.** If our code and the original disagree, our code is wrong. "Bug-for-bug" is the requirement, not a nice-to-have. Never "fix" a vanilla bug in core behavior; fixes belong in optional mods.
2. **No subsystem is "done" without a passing differential test** against the original (golden data from `oracle/`). Never claim fidelity based on reading the code. Show test output.
3. **Vanilla-export purity.** Anything exported as "vanilla" must load in the original 1.6.4 client/server. Mod-only content (blocks, entities, extra height, etc.) must be stripped or refused, and the user must be told exactly what was dropped.
4. **Offline accounts only** (username = identity). Do not build Mojang/Microsoft account login yet. Do not touch online-mode authentication servers.
5. **Record, don't guess.** When a decision is non-obvious, write it in `docs/DECISIONS.md` (what, why, alternatives). When you are unsure about vanilla behavior, build a test that asks the original jar rather than assuming.
6. **Update `docs/PROGRESS.md` at the end of every session**: what changed, what's verified, what's broken, next 3 steps.

## Repo layout (create as needed)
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

## Autonomy
Keep working slice after slice without waiting for the user; when something blocks (a dialog, a prompt, a missing tool), work around it (e.g. bind test servers to 127.0.0.1 so no firewall prompt appears) and continue with the next slice.

## Working loop (use this for every subsystem)
1. Pick one target (a class group, packet, generator, renderer pass).
2. Write or extend the oracle capture for it first (inputs → recorded outputs from the original jar).
3. Implement/clean our version.
4. Run the differential test. Diff must be empty (or documented as an accepted, tracked deviation).
5. Mutation-test the slice (`tools/scripts/mutate.py`, mutants in `tests/mutants/`: change one constant / branch, expect `test result: FAILED`); a survivor is either explained in DECISIONS.md or the oracle set-up is strengthened until it is caught. A reviewer subagent only for large slices (ordering, float/int semantics, iteration order).
6. Commit with a message stating what was verified and how; verify the commit on a snapshot (`verify.py`, in the background) before pushing, and keep working meanwhile.

## Skills, agents and profiles (`.claude/`)
- Profiles: `/conservative`, `/normal`, `/aggressive` set `.claude/active-profile` (default `normal`); the rules
  (models, efforts, parallel porters, verify / mutant cadence, usage-check cadence, hand-off threshold) are in
  `.claude/profiles.md`. Read the active profile at session start.
- Skills: `/slice` (the loop above, pipelined with agents; brief template `.claude/skills/slice/brief.md`), `/verify`,
  `/mutate`, `/capture`, `/handoff` (end a long coordinator session cleanly: its context is the main cost).
- Agents: `porter` (Sonnet: probe + port + test from a self-contained brief), `triage` (Haiku: reviews of generated
  mutants, log triage, sweeps), `architect` (Opus: specs for ordering-heavy slices, divergences a porter could not
  fix, reviews of large diffs), `fable` (Fable: last resort after two architect attempts, or redstone / renderer
  puzzles). The coordinator specs, reviews, merges, commits. Never sleep-wait on a long command: run it in the
  background and do the next useful thing.
- New probe scenarios are files of their own (`oracle/java/server-src/oracle/Scenario<Name>.java`,
  `oracle/suites/world<name>.json`), so parallel slices do not collide.

## Commands (fill in as they are established; keep this section accurate)
All Python runs use `python -I`. Needs Python 3.10+, a Java 17+ `java` on PATH (or `MCR_TOOL_JAVA`) for build tools; the game itself always uses `tools/jdk/zulu8` (see `docs/DECISIONS.md` D3).
- Reference build (all stages, idempotent): `python -I tools/scripts/setup_reference.py`
  - stages: `fetch mappings tools remap decompile compile verify`; extra: `diffpatches`, `acceptverify`
  - `verify` fails on any recompiled-vs-original difference not in the accepted baseline (`vendor-private/verify-baseline/`); review new findings before `acceptverify`
  - after hand-editing `reference/src/<side>`: `python -I tools/scripts/setup_reference.py diffpatches` (saves patches to gitignored `vendor-private/patches/`)
- Bytecode fidelity check only: `python -I tools/scripts/setup_reference.py verify` (reports in `reference/verify/`)
- Run server: `python -I tools/scripts/run_reference.py server --variant {original|named|recompiled} --nogui` (forces online-mode=false)
- Run client: `python -I tools/scripts/run_reference.py client --variant {original|named|recompiled} --username NAME [--server localhost:25565]`
- Toolchains for a shell: `. tools/env.sh` (bash) or `. .\tools\env.ps1` (PowerShell) — project-local Rust + JDK 8
- Run oracle capture (golden data, determinism-checked): `python -I tools/scripts/oracle.py [-j N] [suite ...]` (world suites and their reruns N at a time) - probes are remapped to official names and run against Mojang's ORIGINAL jars (D30); use `oracle.Names` for any reflection or name in probe code
  - whole-world suites `worlddefault`, `worldlarge`: the original server generates + populates its spawn area (D25)
- Run all Rust tests (differential vs golden), parallel on all cores: `python -I tools/scripts/testpar.py` (profiles `checked` - release speed with overflow checks and debug assertions, replacing the slow debug run - and `release`; both must pass before a push; ~2.5 min). While iterating: `python -I tools/scripts/testpar.py --profile release -k oracle_breed` (or `cargo test -p mc-core --release --test oracle_ticks redstone`)
- Verify a commit on a snapshot worktree (tests both profiles + clippy, main tree stays free): `python -I tools/scripts/verify.py [REV]` [--perf-layer] [--export]` → `VERIFY OK <rev>`; the player builds ship the performance layer (2026-10-15), so gate pushes with `--perf-layer`
- Mutants from a commit, mechanically: `python -I tools/scripts/mutgen.py REV -o tests/mutants/D<n>_<name>.py [--max 30]`
- Mutation testing in parallel worktrees (below-normal priority): `python -I tools/scripts/mutate.py tests/mutants/D110_breed.py --test mc-server/oracle_breed -n 4 [--base 4]`
- Heavy jobs on the Linux VMs (D218, docs/CLOUD.md; the PC stays free; goldens live on the VM): `python -I tools/scripts/remote.py verify REV [--vm gcp|oracle]` (prints `VERIFY OK <rev>` like verify.py; report in U:/mcwt/reports/), `remote.py test [--vm gcp] -- <testpar args>` (current work incl. uncommitted), `remote.py capture SUITE... [-j N]`, `remote.py mutate FILE --test mc-server/oracle_x [-n N]`, `remote.py status|clean|sync|attach`
- Back up goldens (PC mirror to D:, VM platform goldens; never deletes): `python -I tools/scripts/backup_goldens.py [--vm gcp|oracle] [--dry-run] [--restore]`
- Launcher tests incl. live server start/stop: `cargo test -p launcher -- --include-ignored`
- Build the launcher: `cargo build --release -p launcher` → `target/release/mc-launcher.exe`
- Hands-on sandbox build (fly, break / place blocks, creative inventory, live ticking world; D58): `play-sandbox.bat` (needs the release client below), see `docs/SANDBOX.md`
- Rust server the original client can join: `cargo build --release -p mc-server` → `target/release/mc_serve.exe [--world DIR] [--port P] [--seed N]` (loopback by default; `--host 0.0.0.0` for LAN; console: `save-all`, `stop`); join with `python -I tools/scripts/run_reference.py client --variant original --username NAME --server localhost:25565`
- Vanilla-export check of mc_serve's saved world (the original server loads and re-saves it): `python -I tools/scripts/check_world_export.py`
- Zip for a friend (launcher, client, mc_serve, README, VERSION; refuses any Mojang material): `python -I tools/scripts/package_friend.py [--no-build]` → `dist/mc164-rust-<commit>.zip`; tests `python -I tools/scripts/test_package_friend.py`; hosting guide `docs/HOSTING.md`
- Build the Rust client: `cargo build --release -p client` → `target/release/mc-client.exe` (`--jar vendor-private/1.6.4/client.jar`; `--screenshot out.png --frames N` saves a frame and exits); the launcher's "Rust port" build starts it

## Tooling notes
- Original game targets **Java 8** and LWJGL 2.9.x. Use a JDK 8 for anything that must match the original runtime. Newer JDKs are fine for build tooling.
- Prefer scripting over manual steps so everything is reproducible from a clean checkout plus the user's own legitimately obtained game files.
