# Progress (index - keep under 50 lines)

Phase 2 refresh 2026-10-26. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology). **Project handbook (start here for anything not in this index): `docs/handbook/README.md`.**

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-28 (coordinator ledger `U:/mcwt/reports/coord-night-notes-1111.md`; handover rows: `docs/QUEUE.md` "HANDOVER 2026-11-27"). Main = 908aebf9d (+ this wrap-up), COMPAT 56, VERSION 0.7.25.
- Build 0.7.24 SHIPPED (09a58402, Setup-0.7.24.exe; `dist/linux-server-0.7.24/` = Linux install file + server bundle + LINUX-SERVER.html; playtest `docs/playtest/PLAYTEST-0.7.24.md`).
  Gate: full verify ran twice on 76d62fea9+docs; the only failures were load flakes (region_safety dirty-region, worldgen_admin publish; both pass alone)
  and one outdated mesh-ahead test (fixed d1d48f61d). The RELIGHT-HANG fix landed after it with the fast check. Screenshot pass NOT run on 0.7.24.
- 0.7.24 contents: Linux remote manager (RM-1..10, audit fixes, LAN-only default), Pause When Empty, mouse-button bindings, nine audits' fixes,
  LOD-FLY-LEAK (snapshot cap + Drop Unloaded Ticks), RELIGHT-HANG (quadratic relight flush -> 90 s watchdog at RD 32), DIMS-PANIC, voice PTT mic, Studio P1-P13.
- Soak 11-27 (`U:/mcwt/reports/soak-night-2026-11-27/SUMMARY.md`): server, agent, presets, village, MP pass; LOD flights failed on the pre-fix build.
  Rechecks: leak gone (RSS flat 80 min); freeze gone (70 min); open: RSS still grows ~2.6 GB/h on a nonstop RD 32 flight (server-held chunks).
- Wrap-up 11-28: merged `U:/mcwt` worktrees cleaned; 58 leaked test servers killed on civo/ovh (TEST-SERVER-LEAK queued).
- Project handbook: `docs/handbook/README.md` (code, features, philosophy, process) - read it before anything not in this index.
- VMs: ovh 40.160.15.198 (32 vCPU, default big); civo (16 vCPU); oracle (overflow, low disk); akamai (small). gcp closed; AWS suspended.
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
