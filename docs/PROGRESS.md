# Progress (index - keep under 50 lines)

Updated 2026-10-18 02:00 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 185 scenes; single-player runs the integrated server (vanilla's model) by default since 2026-10-16,
the old client sandbox stays behind `--sandbox` until slice 1.7 deletes it.

## State
- 2026-10-17 (one coordinator session, ~36 h incl. an unattended day): playtest 3 (Q1-Q27) fixed or explained; soaks B2 / B3 / B4
  + mutation campaign found and fixed real bugs (100-TNT-cart stack overflow, fireball deflect crash, pigman tracking panic,
  portal limbo, ...); C1 occlusion culling, C2 vanilla-like chunk fill, D1 simulation-distance option, K1 skins (WIP);
  sandbox deleted (1.7). Report: `docs/reports/overview-2026-10-17.html`. Pushed at the QUEUE commit after beb6b57f.
- Usage: `/pace` - weekly 90-93 % by the reset (Tue 03:00 UTC), ~13 % per 5-hour window, HARD CAP 15 % per window.
  Agents lint with `remote.py clippy`, capture on GCP too, never `remote.py verify`. Clean both VMs' disks every hour.
- The user is PLAYTESTING (since 2026-10-18 01:30 UTC): nothing on the PC; `land.py --no-screens`.
- Next: QUEUE row R67 (resume K1, B4b, Q19 WIP branches), then the QUEUE top rows (2 renderer seam, 3 mod-loader seams).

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
