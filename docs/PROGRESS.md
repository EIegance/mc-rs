# Progress (index - keep under 50 lines)

Updated 2026-10-20 15:30 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
Bug-for-bug Rust port of Minecraft 1.6.4, verified against the original jars; then mod loader, Vulkan renderer,
vanilla import/export, multiplayer, launcher (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
pixel-exact on 185 scenes; single-player runs the integrated server (vanilla's model) by default since 2026-10-16,
the old client sandbox stays behind `--sandbox` until slice 1.7 deletes it.

## State
- 2026-10-18..20 (one coordinator session): VULKAN renderer playable and faster than GL (view 16: 1224/941 vs 640/533 fps; native terrain
  + particles + instanced entities, indirect draws, GPU culling, bindless tier), plan + settings in docs/CLIENT_PERF_VULKAN.md; launcher /
  in-game Rust Graphics screens (fog presets + curve editor, render distance 2..32, smooth frame limiter + FPS slider, detail toggles,
  particle amounts, relight option, mipmaps + AF, rod fix, no Downloading-terrain screen). AA (F2) built but PARKED (MSAA artifacts).
- Server: Lithium / Phosphor / Krypton plan (docs/SERVER_PERF.md; SP1 +6 %, SP2 +8 %, SP10); behaviour-changing ideas -> extension SPX.
  Not-ported batches NP1..NP11 + NP-end: docs/NOT_PORTED.md is GENERATED (np_triage.py; verify fails on unlisted panics); open sites 8
  (superflat F1-FLAT running, Anvil conversion DEFERRED by the user, 4 piston-into-fire/portal unverifiable, kick phantom). ~15 silent
  divergences fixed; mutation campaign + T10a-d probe strengthening.
- Client playtest 8 fixes: pillaring (local placement prediction), item-use prediction, own fire, bed, menu sounds, Vulkan terrain garbage.
- Goldens backed up to D:\mc-golden-backup (GCP access ending). Usage: temporary 18 % window cap toward ~98 % weekly (user, until revoked).
- Next: QUEUE "LAST GCP NIGHT" section; F1-FLAT, T10d, COV2 (coverage), F1-RCON running.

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
