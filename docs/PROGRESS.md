# Progress (index - keep under 50 lines)

Updated 2026-10-17 00:00 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 185 scenes; single-player runs the integrated server (vanilla's model) by default since 2026-10-16,
the old client sandbox stays behind `--sandbox` until slice 1.7 deletes it.

## State
- 2026-10-15/16 (one coordinator session, ~160 commits, all on origin): integrated server slices 1.1-1.6 + LAN
  (single-player = real local server), per-tick entity / player NBT oracles (enbt, pnbt), playtest fixes (/tp, minecart
  blocks, F5 head / legs, crouch view-bob, squids, jitter family, end crystals, creative drops, sounds, crits, horses,
  stairs ray trace, creeper discs, pressure plates, enchanting level, potion / beacon effects on the client, spawn egg
  babies, air-use items with menus, enchanting client, animated held blocks, cake crack, torch fizz), piston / rail / boat edge soaks (9 bugs), client memory leak, golden overlays +
  disk guard + promote fixes, offscreen scene captures. Report: `docs/reports/overnight-2026-10-16.md` (+ `.html`).
- Usage: `/pace` steers by the WEEKLY limit (90-93 % by the reset, Tue 03:00 UTC; ~13 % per 5-hour window, 24/7).
  Headless jobs on the VMs (GCP disk is tight: see WORKFLOW "Lessons").
- Next: `docs/QUEUE.md` top rows: P6b (players' hitboxes block placement; fix the probe's fake player first), P26
  client orb tick, M2, 1.2b, 1.7 (delete the sandbox). Nothing is running; every branch is landed (1d71b8da).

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
