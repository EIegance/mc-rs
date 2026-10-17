# Progress (index - keep under 50 lines)

Updated 2026-10-17 08:10 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 185 scenes; single-player runs the integrated server (vanilla's model) by default since 2026-10-16,
the old client sandbox stays behind `--sandbox` until slice 1.7 deletes it.

## State
- 2026-10-17 00:00-08:10 (one coordinator, user away from 05:20): 17 slices landed, all verified on GCP (+ screens
  188/188 once the PC was free), pushed at 4c7e9992: client placement precheck (P6b), orb tick, packet queue, book screen,
  entity portals, client mob ticks, client relight, sandbox DELETED (1.7), client-only sounds silenced, potion names,
  block-entity ghosts, wolf / cave spider crashes, dimension-change fixes. Log: `docs/history/PROGRESS_LOG.md` top.
- Usage: `/pace` - weekly 90-93 % by the reset (Tue 03:00 UTC), ~13 % per 5-hour window, HARD CAP 15 % per window.
  Heavy jobs on the VMs; agents lint with `remote.py clippy`, never `remote.py verify`. Check both VMs' disk each hour.
- Next: `docs/QUEUE.md` "Playtest 3" Q-rows (Q1b thorns crash, Q6 signs, Q8 portal effects, Q9 riding pose / horse jump
  bar, Q5, Q10, Q12-Q17, Q20-Q23), then B2 (edge-case soaks + mutation campaign to break things). Nothing is running.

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
