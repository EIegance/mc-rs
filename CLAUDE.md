# CLAUDE.md — Minecraft Java 1.6.4 Remake

Read this file first every session. Then read `docs/HANDOFF.md` (current state, oracle workflow, next steps), `docs/PROGRESS.md` (session log) and `docs/PROJECT_BRIEF.md` (full spec + roadmap).

## Mission
Build our own source-code version of Minecraft Java Edition **1.6.4** that is **behaviorally identical to the original, bugs included**, and then make it extensible:
a modern mod loader, a swappable Vulkan renderer (original OpenGL renderer stays the default), full import/export compatibility with vanilla 1.6.4 files, multiplayer (offline accounts only for now), and a simple Windows launcher for instances and mods.

## Git Conventions & Automation
- Create git commits automatically after completing each logical unit of work.
- Use conventional commit messages (e.g., "feat:", "fix:", "refactor:").
- Do not push to the remote repository unless explicitly asked.

## Hard rules (never break these)
1. **The original 1.6.4 jar is the oracle.** If our code and the original disagree, our code is wrong. "Bug-for-bug" is the requirement, not a nice-to-have. Never "fix" a vanilla bug in core behavior; fixes belong in optional mods.
2. **No subsystem is "done" without a passing differential test** against the original (golden data from `oracle/`). Never claim fidelity based on reading the code. Show test output.
3. **Never commit Mojang material.** Original jars, version JSONs, assets, libraries, mappings pulled from third parties, and decompiled/deobfuscated sources live only in gitignored folders (`vendor-private/`, `reference/`). Before every commit, check `git status` for anything under those paths or any `.jar`, `.class`, `.mca`, `.ogg`, game `.png` assets. This repo is private.
4. **Vanilla-export purity.** Anything exported as "vanilla" must load in the original 1.6.4 client/server. Mod-only content (blocks, entities, extra height, etc.) must be stripped or refused, and the user must be told exactly what was dropped.
5. **Offline accounts only** (username = identity). Do not build Mojang/Microsoft account login yet. Do not touch online-mode authentication servers.
6. **Small verified steps.** One subsystem or one slice at a time. Build, run, test, commit. Do not rewrite large areas speculatively.
7. **Record, don't guess.** When a decision is non-obvious, write it in `docs/DECISIONS.md` (what, why, alternatives). When you are unsure about vanilla behavior, build a test that asks the original jar rather than assuming.
8. **Update `docs/PROGRESS.md` at the end of every session**: what changed, what's verified, what's broken, next 3 steps.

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

## Working loop (use this for every subsystem)
1. Pick one target (a class group, packet, generator, renderer pass).
2. Write or extend the oracle capture for it first (inputs → recorded outputs from the original jar).
3. Implement/clean our version.
4. Run the differential test. Diff must be empty (or documented as an accepted, tracked deviation).
5. Spawn a separate reviewer subagent to attack the result: look for unported branches, ordering differences, float/int semantic differences, collection-iteration-order dependence, and threading/timing dependence. Fix findings.
6. Commit with a message stating what was verified and how.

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
- Run oracle capture (golden data, determinism-checked): `python -I tools/scripts/oracle.py [suite ...]` - probes are remapped to official names and run against Mojang's ORIGINAL jars (D30); use `oracle.Names` for any reflection or name in probe code
  - whole-world suites `worlddefault`, `worldlarge`: the original server generates + populates its spawn area (D25)
- Run all Rust tests (differential vs golden): `cargo test --workspace` (also `--release`; both must pass)
- Launcher tests incl. live server start/stop: `cargo test -p launcher -- --include-ignored`
- Build the launcher: `cargo build --release -p launcher` → `target/release/mc-launcher.exe`
- Hands-on sandbox build (fly, break / place blocks, creative inventory, live ticking world; D58): `play-sandbox.bat` (needs the release client below), see `docs/SANDBOX.md`
- Build the Rust client: `cargo build --release -p client` → `target/release/mc-client.exe` (`--jar vendor-private/1.6.4/client.jar`; `--screenshot out.png --frames N` saves a frame and exits); the launcher's "Rust port" build starts it

## Tooling notes
- Original game targets **Java 8** and LWJGL 2.9.x. Use a JDK 8 for anything that must match the original runtime. Newer JDKs are fine for build tooling.
- Prefer scripting over manual steps so everything is reproducible from a clean checkout plus the user's own legitimately obtained game files.
