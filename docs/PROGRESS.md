# Progress (index - keep under 50 lines)

Updated 2026-10-26 (phase 2 refresh). Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-10 (coordinator).
- Latest user build: v0.7.8 = 29b56cc1 (2026-11-10, compat 24); hotfixes 0.7.6 (click lists) and 0.7.7 (y -2 freeze, server + client); VERSION 0.7.9 next. `docs/BUILDS.md`.
- Landed since 0.7.8 (in the next build, COMPAT 25): command suggestions, has_vehicles parity (oracle_boatload), Disc Lathe video files, GUI timing columns, Studio Beta regions own their biomes.
- Done this week: Deep (entities/items, view, slow chunks, audit, beacons, block lag, y -2 freeze), culling (farm, async worker, face removal; Table Culling and Hi-Z shelved/removed), jukebox automation + multi, beacon tint/tall beam, content manager M1-M5, Vulkan default + Performance > Advanced, crash/stall reports.
- Running: SRV-RANDOM-TICK (lossless random ticks / leaves), LOD-SERVER-CACHE (server-built LOD, L5). Open: FARM-DROPS-SCATTER (needs the user's farm details), GP-8 mesh shader spike, LOD ring (user decides).
- Rules learned this week (memory): big temp on D:, don't land what isn't a measured win, vendor GPU paths only if isolated (no DLSS/Reflex), same-picture options go to Advanced.
- VM disk (gcp 377 GB) fills with 2 agent prelands + a land: delete idle land targets, Oracle VM for a second preland.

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
