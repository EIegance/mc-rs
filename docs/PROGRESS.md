# Progress (index - keep under 50 lines)

Phase 2 refresh 2026-10-26. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-14 (coordinator ledger `U:/mcwt/reports/coord-night-notes-1111.md`; main = 02e3f7f4f).
- Builds: v0.7.9 (gate OK), v0.7.10 (villager alpha 1), v0.7.11 (on the user's PC; playtest 2026-11-13 rows below).
- v0.7.12 in progress: batches 4b, 5, 6, Early-Z one-time reset and per-vertex illumination are on main. The first gate failed (bisect: the Early-Z + illum land, a render-vk image-replace test with the perf layer); fixed by 3b2600cb2 (IGPU-5 upload queue). Gate 0712b running, then `package_personal.py`.
- Landed since 0.7.11: batch 5 (fallbacks F1-F6 + zstd, 4ba1a9647); batch 6 (c721d56e8: playtest fixes, worldgen hash fix, auto blend frontier, jobless villagers, modern trade UI, barrel, workstation blocks, parity bundle, A3-0, A3-5, uniform sections, flight columns).
- Ready, not landed: batch 7 (villager alpha 3, COMPAT 34) + review fixes + NIO-3/5; land after the 0.7.12 build. Shelved: hybrid-CPU placement. Waiting on the user: AF snow-line clamp (+15-25 % GPU).
- Open user items: bell look and name (brainstorm); rename MinecraftU worldgen 0005 back at the 0.7.12 install.
- Rules (memory): no spawning during a land; graphics features off / lossless perf on; LODs client-side; no version kick; Fable only for quick tasks.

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
