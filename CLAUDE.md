# CLAUDE.md - Minecraft 1.6.4, the user's own version

## Mission (phase 2, since 2026-10-26)
Phase 1 is done: a Rust rewrite of Minecraft Java 1.6.4 that behaves like the original (bugs included), with a
Vulkan renderer, a launcher, a server manager and multiplayer. Phase 2: turn it into the game the user wants, through
**extensions** (gameplay, QoL, graphics, performance), fast. The vanilla 1.6.4 behaviour stays in the code base as the
base layer: it is what you get with an extension off.

## Hard rules (never break these)
1. Offline accounts only. No Mojang/Microsoft login, never touch online-mode authentication.
2. Never commit `vendor-private/`, `reference/`, `oracle/golden/`, `oracle/build/`, jars, class files, `.mca` or game
   assets. The repo stays private.
3. Extensions change the game behind their own setting (a registry row in `crates/mc-settings`). The user decides each
   default. Don't change vanilla behaviour without a setting. No compatibility with the original 1.6.4 client,
   server or world files is required for new work (user 2026-10-26: "It's just our version now"): design for our
   client + server only, and change formats or packets freely (versioned, so our own older worlds still load).
4. Record decisions: anything not obvious goes to `docs/decisions/pending/<slug>.md`. The user's feature decisions go
   into the extension's design doc (`docs/extensions/`).
5. End of session: update `docs/PROGRESS.md` (an index, under 50 lines) and `docs/QUEUE.md`.

## How we work (details: `docs/ref/WORKFLOW.md`)
- **Feature lane (the default).** A `builder` agent (`.claude/agents/builder.md`) implements an extension, with tests of
  its own behaviour, and runs `preland.py --quick`. The coordinator lands it with `land.py`, the fast land of about
  15-25 min. No oracle captures, mutation runs or screenshot gate for extension work.
- **Build gate.** Before each build for the user: `land.py --full` (the whole verify + screenshots, ~70 min), then
  `package_personal.py`. This one run catches regressions for every feature since the last build.
- **Parity lane (only when a vanilla mismatch is found).** A bug where the Rust game differs from the original 1.6.4
  with every extension off: follow `docs/ref/PARITY.md` (the oracle, goldens, `porter` agent, `land.py --full`).

## Session start
Read only `docs/PROGRESS.md` (the index) and the top of `docs/QUEUE.md`; follow the `/pace` skill for usage. Open
other files when a task needs them. Never read `docs/DECISIONS.md`, `docs/NOT_PORTED.md` or the history files whole:
grep them.

## Git
Commit after each logical unit, conventional messages (`feat:`, `fix:`, `docs:` ...).

## Working
Keep going item after item; work around blockers (bind test servers to 127.0.0.1). Heavy jobs run on the Civo VM `civo` (the `remote.py` default since 2026-11-22; GCP `gcp` retired 2026-11-22, credit limit), never on the user's PC (the user
uses it): `preland.py --quick` / `land.py` pick the VM; agents use `--vm civo` (or `auto`), never `--local`. Commands: `docs/ref/COMMANDS.md`. Python is always
`python -I`; the game runs on `tools/jdk/zulu8`.
