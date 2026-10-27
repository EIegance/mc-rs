# Progress (index - keep under 50 lines)

Updated 2026-10-26 (phase 2 refresh). Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
- Latest user build: v0.6.13 = a28ed909 (PLAYTEST 9 fixes; personal build, `docs/BUILDS.md`). Next: the PT9-* rows in `docs/QUEUE.md`, bugs before features.
- Extension families landed (most off by default): inventory sorting (EXT-SORT-4/7, client side), enchanting rework (ENCH-1..7), dynamic mob difficulty (DMD-2..6, DMD-8), modern trapdoors (on by default), HUD opacity + idle fade, far clouds (CLOUDS-FAR), chunk fade-in (FADE-IN, true opacity fade in 0.6.13), anti-aliasing + TAAU + FSR/sharp upscalers, settings hub (one registry; launcher and game share `rust-extensions.txt`).
- Lossless perf (Sodium technique; `docs/research/PERF_SURVEY_2026-10-26.md`, PERF-1..8 in QUEUE): SOD-1..4 meshing ~1.45x; SOD-22b late sky -4..18 % GPU; vk_early_alpha rain/snow -36..49 % GPU; PERF-1/2 draw lists -28 % main-thread CPU; PATH-PERF A* -8..14 % busy tick. PERF-3/5/8 landed (gains in QUEUE); PERF-4 not landed, PERF-7 todo.
- World gen (`docs/extensions/worldgen/PLAN.md`): phase A done (A1 bench, A2 GenConfig, A3 mc-worldgen-config crate, A4 per-world worldgen folder, A5 frozen goldens). World Studio B1 app shell, B2 2D seed/biome map, B3 3D preview landed; next B4 (tweak pages on the preview) and B5 (admin socket + live mode).
- Open: PT9-* (all todo), EXT-SORT-1/2/3/5/6/9, ENCH-8/9, DMD-7 parkour redo, PERF-4/7.
- Phase 1 leftovers: open not-ported sites in `docs/NOT_PORTED.md` (generated; verify fails on unlisted panics).

## Areas (open the detail file only when the task needs it)
| Area | Detail file |
|---|---|
| Commands: build, test, oracle, verify, VMs | `docs/ref/COMMANDS.md` |
| Coordinator workflow: lanes, agents, briefs, landing, builds | `docs/ref/WORKFLOW.md` |
| Parity bugs (vanilla mismatch): oracle rules + pipeline | `docs/ref/PARITY.md` |
| Extension designs and user decisions | `docs/extensions/` |
| World gen builder, customizer and World Studio | `docs/extensions/worldgen/PLAN.md` |
| Lossless perf survey (client frame + server tick) | `docs/research/PERF_SURVEY_2026-10-26.md` |
| Oracle probes, scenarios, suites | `docs/ref/ORACLE.md`, `oracle/suites/README.md` |
| Porting conventions, accepted deviations | `docs/ref/CONVENTIONS.md` |
| What is verified and how | `docs/FIDELITY.md` |
| What still panics as not ported (long list) | `docs/NOT_PORTED.md` |
| Decisions (grep a D-number; never read whole) | `docs/DECISIONS.md`, `docs/decisions/pending/` |
| Performance layer | `docs/PERF.md` |
| Cloud VMs (AWS, Oracle) | `docs/CLOUD.md` |
| Mutation results | `docs/MUTANTS_VM.md` |
| Client sandbox (deleted, slice 1.7; tombstone only) | `docs/SANDBOX.md` |
| Hosting mc_serve for friends | `docs/HOSTING.md` |
| Latest project review (ranked flaws) | `docs/REVIEW_2026-10-15.md` |
| Agent history | `docs/AGENTS_LEDGER.md` |
