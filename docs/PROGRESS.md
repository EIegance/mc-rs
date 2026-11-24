# Progress (index - keep under 50 lines)

Phase 2 refresh 2026-10-26. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-24 (coordinator ledger `U:/mcwt/reports/coord-night-notes-1111.md`, entries from 11-22 22:38). Main = 1139cc3b5, COMPAT 52.
- Build 0.7.20 IN PROGRESS (VERSION 0.7.20): gate #3 running (`land.py --full`), then package_personal.py. Open rows: `docs/QUEUE.md` TOP.
- Build 0.7.19 (c212f31f3, packaged 9bad17b52) was playtested by the user on 11-22. Before it: 0.7.18 (2026-11-20). List: `docs/BUILDS.md`.
- VMs: civo (base, 16 vCPU); ovh 40.160.15.198 (32 vCPU, default big VM, 2 heavy slots); oracle (overflow, captures); akamai 172.232.171.164 (small). gcp closed and drained; AWS account suspended.
- Landed 11-22..24, one line per area:
  - LOD: skull/sign voxels, grass overlay, zoom + hysteresis + side AO (22b013ad8), handover / RD gaps (7f38bd288), shadow lines (cb9dfa8c2), memory store + mesh jobs (39262950f). LOD-MEM-C shelved.
  - Villagers / guards: combat rebuild (fight record, threat board; fight-3 de9035857, rb23b 91c53bba2, polish 1139cc3b5), bell spread (39262950f), armour legs (32e7ea8b1).
  - Places: P1 4e8119db7, P2 d8b578d8f. Cleric summon: 2a9c129ae (COMPAT 51).
  - Ragdoll v2 (Rapier, server-simulated): 012c20730 (COMPAT 50).
  - Worldgen: LOD seedgen + Deep off the tick thread (acad61d3a); biome Size x13-15 + cave rim (10ad74395, share_draw flag).
  - Server / client perf: srv tick f04d1aebe + pkg3 32e7ea8b1; client water draws d8b578d8f; cpu-small (a0a2b8e6d).
  - Sound, enchanting, dim-sync: integ-b31 10ad74395 (sound S2-S9, ench E1-E7, DS1-3).
  - Studio: live atmosphere apply b5fa7945c (COMPAT 52).
  - Tools: probe lock 30ddf3a37, probe-cheap b2b1a9dc9, slot-parallel 815f4f5c3, pc-low-power 7f38bd288, vm-akamai 0a238c492, retire-gcp 094cfcde3.
- Rules (memory): no spawning during a land; agents in `U:/mcwt/<name>`; graphics off / lossless perf on; LODs client-side (discrete GPUs); no version kick; Fable sparingly; PC = low-power screenshot sessions only.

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
| Cloud VMs (civo, ovh, oracle, akamai) | `docs/CLOUD.md` |
| Mutation results | `docs/MUTANTS_VM.md` |
| Hosting mc_serve for friends | `docs/HOSTING.md` |
| Agent history | `docs/AGENTS_LEDGER.md` |
