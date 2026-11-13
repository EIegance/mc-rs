# Progress (index - keep under 50 lines)

Phase 2 refresh 2026-10-26. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-13 (coordinator ledger `U:/mcwt/reports/coord-night-notes-1111.md`; main = dbe0dc50f).
- Builds: v0.7.9 (7e2a7a21, gate OK, 414/414 screens), v0.7.10 (976710c3, villager alpha 1, 422/422 screens). VERSION 0.7.11 next.
- Landed 2026-11-11..13: big integration 2521db388 (14 branches: MAP-TEX, unloaded-chunk, save, desync, state reset, drops, LK-2, MouseTweaks, Deep fixes, Vulkan lifetimes, merged test binaries); batch 2 + villager alpha 1 (COMPAT 30) + crash/parity batch 3a (976710c30; x87 sin/cos soft model on every host; wall-snap, boats, textures, determinism, ragdoll, ATM-2, protocol without version kick).
- Tooling landed: dedicated land lane (18f473328), load-aware VM choice + per-VM booking (001e7bb11), verify takes the land lane (01093e9ed), lock-contention waits (3a4a6445c), oracle out of `--vm auto` (193 GB disk), IBM VM `ibm` in AUTO_VMS (delete ~Nov 20). Rule: goldens only on AMD VMs (gcp/oracle), never ibm; <= 8 VM agents.
- In flight: batch 3b (12 branches, COMPAT 31: client perf 4, cmd UI, DMD AI, registry hints, Studio presets, ruins, LK-3, seedgen S1, iGPU, settings answers, sonar, sort) retrying after a clippy fix, plus review fixes (sonar default OFF).
- Batch 4 candidates: parity 3a gaps, map-frame / decoration / tick-order / explosion / animal parity fixes, LK-4, client perf 5, server perf. Perf: PGO/LTO, GPU draw lists, stress suite, RD 80 (extended view option).
- Villager alpha 2 (E0 done, E1-E6 running): integration + build after the user tests alpha 1. See `docs/QUEUE.md` top section.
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
