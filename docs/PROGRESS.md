# Progress (index - keep under 50 lines)

Phase 2 refresh 2026-10-26. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-21 (coordinator ledger `U:/mcwt/reports/coord-night-notes-1111.md`; main = 056395f5b, COMPAT 47).
- Builds: list in `docs/BUILDS.md`. Latest build 0.7.18 (c4c23f68e: verify OK, screens 422/422) shipped 2026-11-20 on the user's PC; VERSION 0.7.19. Before it: 0.7.17, 0.7.16.
- In 0.7.17: LOD keep detail + client cache (launcher Terrain cache, delete / prune 30 d), far look (stretched texture, snow), world id; Smooth Skies (soft far fog); villager playtest fixes (1.14 trades, guards forgive, tools, scaffolds, bed pose, life); villager + entity perf (town instr -7..-10 %); Studio UX + audit fixes; RD80 main thread still -32 %.
- Landed since 0.7.17: rd80-move walk/fly main thread -34 %, vox-scaffold-2 (masons clean recorded dirt); SMOOTH-SKIES-ALWAYS, VOX-GUARD-SHIFTS, RD80-MOVE-2, SRV-PERF-ENT2, NETIO-FLAKE, LOD-LOADIN, LOD-LOOK-2 (see QUEUE TOP).
- Villager alpha 5: plan `docs/extensions/villagers/ALPHA5.md` (+ user answers). All A5 rows landed; batch 3 fixes landed in 0.7.17 (integ-b23).
- LOD v2: plan `docs/extensions/lod/V2-PLAN.md` + `BEST-LOD-TECH.md`, `LOD-TECH-2-HORIZON.md`, `LOD-TECH-HARDENED.md` (build order). LOD-SEAM landed; V2-2 landed off by default; LK-7, V2-1 shelved; dither opt-in.
- User playtest notes: `docs/playtest/NOTES-0.7.13.md` (open items in QUEUE PLAYTEST-1115). Work queue: `docs/QUEUE.md`; closed rows in `docs/history/queue-*.md`.
- VMs: `gcp` (default); `civo` unreachable since 2026-11-21 07:40 UTC (was in `--vm auto` since 2026-11-20; user to check); Oracle (disk too small for a full preland). IBM `ibm` retired and cancelled (2026-11-19/20).
- Rules (memory): no spawning during a land; agents make their own worktree in `U:/mcwt/<name>`; graphics features off / lossless perf on; LODs client-side (discrete GPUs); no version kick; Fable sparingly.

## Areas (open the detail file only when the task needs it)
| Area | Detail file |
|---|---|
| Commands: build, test, oracle, verify, VMs | `docs/ref/COMMANDS.md` |
| Coordinator workflow: lanes, agents, briefs, landing, builds | `docs/ref/WORKFLOW.md` |
| Parity bugs (vanilla mismatch): oracle rules + pipeline | `docs/ref/PARITY.md` |
| Extension designs and user decisions | `docs/extensions/` |
| Villager overhaul (VOX) / LOD plans | `docs/extensions/villagers/`, `docs/extensions/lod/` |
| Builds and user playtest checklists | `docs/BUILDS.md`, `docs/playtest/` |
| World gen builder, customizer and World Studio | `docs/extensions/worldgen/PLAN.md` |
| Lossless perf survey (client frame + server tick) | `docs/research/PERF_SURVEY_2026-10-26.md` |
| Oracle probes, scenarios, suites | `docs/ref/ORACLE.md`, `oracle/suites/README.md` |
| Porting conventions, accepted deviations | `docs/ref/CONVENTIONS.md` |
| What is verified and how | `docs/FIDELITY.md` |
| What still panics as not ported (long list) | `docs/NOT_PORTED.md` |
| Decisions (grep a D-number; never read whole) | `docs/DECISIONS.md`, `docs/decisions/pending/` |
| Performance layer | `docs/PERF.md` |
| Cloud VMs (gcp, ibm, Oracle) | `docs/CLOUD.md` |
| Mutation results | `docs/MUTANTS_VM.md` |
| Client sandbox (deleted, slice 1.7; tombstone only) | `docs/SANDBOX.md` |
| Hosting mc_serve for friends | `docs/HOSTING.md` |
| Latest project review (ranked flaws) | `docs/REVIEW_2026-10-15.md` |
| Agent history | `docs/AGENTS_LEDGER.md` |
