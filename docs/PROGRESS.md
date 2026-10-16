# Progress (index - keep under 50 lines)

Updated 2026-10-16 03:15 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 146 scenes; single-player still runs the sandbox, not the integrated server.

## State
- 2026-10-15: crash-safe mc_serve, vanilla server.properties / level.dat, safe region saves, fishing rod, camera
  interpolation, vanilla chunk load order in the sandbox, per-tick entity NBT (enbt), stricter gates, perf layer default.
- 2026-10-15 night (unlanded, QUEUE R0-R11): user bugs fixed (/tp chat + camera, minecart blocks, F5 head), AdvCdm /
  undead horse menu, /spreadplayers + dragon-part hits, per-tick player NBT (pnbt), integrated server slices 1.1-1.2
  (reviewed), GCP disk guard, per-worktree golden overlays. GCP enbt recapture: 243/245 deterministic.
- Usage: `/pace` (10-15 % of each 5-hour window; one Sonnet ~1 %/h on the 20x plan). Headless jobs only on the VMs;
  the GCP disk (250 GB) filled 3 times: clean finished agents' targets, run worldsoak captures alone.
- Next: `docs/QUEUE.md` (R0 batch first).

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
