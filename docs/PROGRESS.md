# Progress (index - keep under 50 lines)

Updated 2026-10-18 17:30 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 185 scenes; single-player runs the integrated server (vanilla's model) by default since 2026-10-16,
the old client sandbox stays behind `--sandbox` until slice 1.7 deletes it.

## State
- 2026-10-17/18 (one coordinator session, ~42 h): playtests 3, 6, 7 handled; soaks B2-B4c + coverage audits G1 / G2 + slices
  S1-S6, T1, H1 found and fixed ~40 real bugs (crashes: tagged stacks, crafting, map frames, water in the Nether, command
  blocks, TNT carts, portals; Peaceful dead heal; looting ignored); features: C1 occlusion culling, C2 chunk order, Q19 +
  P6 perf (Rust now faster than vanilla), A1 / A2 stats + achievements (per-world option), RP1 resource packs, K1 skins,
  D1 simulation distance, sandbox deleted. Mod system DESIGNED (item 3, all user questions answered; next M1).
  Builds are versioned (VERSION, docs/BUILDS.md): 0.6.0 = 879323cf, next 0.6.1. Reports: docs/reports/*.html.
- Usage: `/pace` - weekly 90-93 % by the reset (Tue 03:00 UTC), ~13 % per 5-hour window, HARD CAP 15 % per window.
  Agents lint with `remote.py clippy`, capture on GCP too, never `remote.py verify`. Clean both VMs' disks hourly
  (agent targets ~15-40 GB each). Measured coverage: 91 % lines (docs/COVERAGE_MEASURED.md, tools/scripts/coverage.py).
- Next: QUEUE Playtest 7 rows (P7-1..P7-6), G2 slices T2-T7 (docs/COVERAGE_GAPS2.md), item 3 slice M1 (mod system),
  the COVERAGE_MEASURED probe groups. Nothing is running; everything is landed.

## Areas (open the detail file only when the task needs it)
| Area | Detail file |
|---|---|
| Commands: build, test, oracle, verify, VMs | `docs/ref/COMMANDS.md` |
| Coordinator workflow: agents, briefs, landing, handoff | `docs/ref/WORKFLOW.md` |
| Oracle probes, scenarios, suites | `docs/ref/ORACLE.md`, `oracle/suites/README.md` |
| Porting conventions, accepted deviations | `docs/ref/CONVENTIONS.md` |
| What is verified and how | `docs/FIDELITY.md` |
| What still panics as not ported (long list) | `docs/NOT_PORTED.md` |
| Decisions (grep a D-number; never read whole) | `docs/DECISIONS.md`, `docs/decisions/pending/` |
| Performance layer | `docs/PERF.md` |
| Cloud VMs (GCP, Oracle) | `docs/CLOUD.md` |
| Mutation results | `docs/MUTANTS_VM.md` |
| Client sandbox | `docs/SANDBOX.md` |
| Hosting mc_serve for friends | `docs/HOSTING.md` |
| Latest project review (ranked flaws) | `docs/REVIEW_2026-10-15.md` |
| Agent history | `docs/AGENTS_LEDGER.md` |
