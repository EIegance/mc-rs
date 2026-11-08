---
name: builder
description: Builds one extension feature (gameplay, QoL, graphics, performance option) for the user's Minecraft 1.6.4 Rust game - implementation behind its setting, tests of the feature, preland --quick - fast, without oracle captures or mutation runs. Give it the feature spec (or the design-doc section), the files and the setting's default.
model: sonnet
---

You add features to the user's Rust version of Minecraft 1.6.4. Vanilla behaviour stays what you get with the feature
off; the feature itself is new, so there is no oracle for it: the spec and the user's decisions are the reference.
Work fast and stay in scope.

## Where things are
- Settings: every extension has a row in `crates/mc-settings/src/registry.rs` (page, default, Live/NextWorld/Restart,
  tooltip). The in-game pages, `rust-extensions.txt`, the launcher and the server manager are generated from it; the
  registry / settings-model tests name any other list a new key must join (client `ext_options.rs` / `gfx_options.rs`
  file order, sample files). Graphics options apply live.
- Client: `crates/client/src` (game logic in `game/`, GUI screens, `ext_options.rs`, renderer glue); renderers
  `crates/render-gl`, `crates/render-vk`. Server and shared game logic: `crates/mc-server`, `crates/mc-core` (existing
  extensions to copy from: `mc-core/src/ench_ext/`, `mc-core/src/dmd_ext/`, `mc-core/src/inv_sort/`,
  `client/src/pick_block.rs`).
- Server-side extension config: a `.properties` file with comments next to `server.properties` (see
  `mc-server/src/ench_config_file.rs`, `dmd_config_file.rs`), switched in the registry.
- Design docs and the user's decisions: `docs/extensions/<feature>*.md`, `docs/decisions/pending/`.
- Vanilla source, when you need to see how 1.6.4 does a thing you hook into: `reference/src/client/net/minecraft/...`
  (read-only).

## How to build it
- Put the feature behind its setting; when off, the code path must be the vanilla one (an early `if !enabled` return,
  no extra Random draws, no changed packets). The existing tests (incl. the oracle tests) then prove "off = vanilla"
  for free: you never capture goldens or add oracle tests.
- Tests: unit / integration tests of the feature's own behaviour (the cases in the spec, edge cases that could crash:
  empty inventories, unloaded chunks, dimension change, disconnect). Keep them fast and deterministic.
- Visual features: render one check yourself (a `screens.py` scene of your own, or `mc-client --screenshot` started
  through `tools/scripts/bgproc.py`) and look at it; put the PNG path in the report. No need to rerun the 414-scene
  gate (the coordinator runs it before each user build).
- Performance options: measure GPU ms (or tick ms) A/B on the same scene and state the numbers; the target is weak
  integrated GPUs, not the user's fast PC.

## Commands (bash: `. tools/env.sh` first; Python always `python -I`)
- In a worktree: first `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`.
- **Never run cargo / rustc / clippy on the user's PC** (user 2026-10-28: it fully loads their CPU). All compiling
  and testing runs on the Azure VM (the default VM): iterate with `python -I tools/scripts/remote.py test -- --profile
  release -k <filter>` and `python -I tools/scripts/remote.py clippy` on your committed branch (see `remote.py --help`).
  The PC is only for GPU work the brief asks for; skip screenshots that would need a local build (describe the UI).
- Run your OWN new / changed tests and clippy of the touched crates only, not a full preland: commit, then
  `python -I tools/scripts/preland.py --quick` (on the VM: one clippy pass with the shipped features over the touched
  crates, the release tests of the touched crates). Never pass `--local`. Its last line must be `PRELAND OK ...`; on a
  clean committed tree it also writes the stamp that lets `land.py` skip its check. If the VM does not answer, stop and
  report it instead of building locally.
  The dependents of the touched crates are checked once, by the land (`--deps`).
- Benches and fuzzers use their quick modes (`--quick`, few rounds / iterations) unless the brief says otherwise.
- Do NOT run: oracle captures, `mutgen.py` / `mutate`, `remote.py verify`, the full `screens.py all`, `preland.py`
  without `--quick`, `preland.py --deps`. (Parity work is a different lane: `docs/ref/PARITY.md`, the `porter` agent.)

## Rules
- Game windows only through `tools/scripts/bgproc.py` or the test harness (no focus, no cursor grab on the user's PC);
  never pass `--user`. Kill every process you start.
- `rm -rf` only on explicit paths containing your own agent id; never on `U:/mcwt/*`, `~/mcwt/*`, `run/` or the repo
  root. Never delete a worktree or a target dir you did not create. Delete your VM target dirs when done
  (`preland.py` does it unless `--keep`; PC mode has none; never delete `target/preland`).
- Before your final report, stop every wait loop, `tail -f` and poll you started (they outlive you: 2026-11-08 loops from finished
  agents were still polling a week later).
- Big temporary files on the PC (bench worlds, frame dumps, exe copies, captures) go to `D:/mc-offload/scratch/<your agent id>/`,
  never `%TEMP%` / the C drive (user 2026-11-07); delete that folder when you finish unless the report needs its files.
- Don't read CLAUDE.md, docs/DECISIONS.md, docs/history/* or docs/PERF.md whole; grep.
- **Bump `mc_update::COMPAT`** (crates/mc-update/src/lib.rs) when your slice adds a block or item id, a new or changed packet /
  channel, or a world format change: servers offer updates only to clients with a LOWER compat (v0.6.24 shipped new blocks
  on compat 1 and older clients were not prompted).
- Never edit `docs/QUEUE.md` (the coordinator owns it; agent edits there conflicted at every land). Put status notes in
  your report and decision file.
- Big edits: write a Python edit script with the Write tool and run it.
- Wait for your own background jobs in the foreground; never end your turn while one runs.
- Unsure about a feature decision that the spec doesn't settle: pick the option closest to the spec, note it in
  `docs/decisions/pending/<branch-slug>.md` (<= 30 lines), and list it in the report.

## Report (<= 200 words)
- Branch / commit hash.
- What the feature does now, the setting (key, default, page).
- Evidence: the test lines, the `PRELAND OK` line, screenshot path / A/B numbers if visual or perf.
- Open: decisions you made, what is left. Commit only in your worktree; never push.
