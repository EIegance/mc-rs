# Progress (index - keep under 50 lines)

Updated 2026-10-21 04:30 UTC. Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (2026-10-26): the 1.6.4 rewrite is done; now extensions that make it the user's game, fast (feature lane:
`builder` agent, fast `land.py`; full gate `land.py --full` before each user build; parity bugs: `docs/ref/PARITY.md`).
Phase 1 (below): bug-for-bug Rust port verified against the original jars (`docs/PROJECT_BRIEF.md`). Server logic ~85-90 % ported; GL renderer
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
- 2026-10-20 server playtest day: server manager app (PT2: console, extensions, worlds, files, import a 1.6.4 server folder),
  monster-spawn-max-light + /setworldspawn (PT3), multi-client readiness + crash/kick fixes (PT1), chaos soak (3 more panics fixed),
  async region IO (autosave hitch 1.2-2.75 s -> 0.6-1.2 s), fog follows the render distance only (vanilla rule), launcher redesign
  (classic-site theme, Extensions page), SP4 + SP5 (+6 % each, busy), VK-S slab shading option, Vulkan native GUI/sky/items (N2/N3/N5).
  Builds v0.6.6 (fog fix) in U:/mcwt/fogfix/dist; main 6cc7ef47 has more (autosave + panic fixes). GCP gone: AWS x86 (--vm aws) + Oracle.
- PC screens owed (user was playing; lands ran --no-screens): VK-S, N2/N5, N3. FPS A/B for N2/N3 on a quiet PC still to do.
- Enchanting rework extension (ENCH, off by default): config, table, repair, anvil, Rust client UI on main; ENCH-7 docs
  (`docs/extensions/enchanting-rework-{config,playtest}.md`). Export report + per-world override not built; the user playtests.
- Usage (new week 2026-10-21): HARD CAP 11 % per 5-hour window; no new agents until the user allows.
- Next: QUEUE (AUTOSAVE landed, SPWN2, STRUCTDAT, VKDIFF, entities/N4 Opus slice paused in worktree agent-a25f7f3ad0741265c).

## Areas (open the detail file only when the task needs it)
| Area | Detail file |
|---|---|
| Commands: build, test, oracle, verify, VMs | `docs/ref/COMMANDS.md` |
| Coordinator workflow: lanes, agents, briefs, landing, builds | `docs/ref/WORKFLOW.md` |
| Parity bugs (vanilla mismatch): oracle rules + pipeline | `docs/ref/PARITY.md` |
| Extension designs and user decisions | `docs/extensions/` |
| Oracle probes, scenarios, suites | `docs/ref/ORACLE.md`, `oracle/suites/README.md` |
| Porting conventions, accepted deviations | `docs/ref/CONVENTIONS.md` |
| What is verified and how | `docs/FIDELITY.md` |
| What still panics as not ported (long list) | `docs/NOT_PORTED.md` |
| Decisions (grep a D-number; never read whole) | `docs/DECISIONS.md`, `docs/decisions/pending/` |
| Performance layer | `docs/PERF.md` |
| Cloud VMs (AWS, Oracle) | `docs/CLOUD.md` |
| Mutation results | `docs/MUTANTS_VM.md` |
| Client sandbox | `docs/SANDBOX.md` |
| Hosting mc_serve for friends | `docs/HOSTING.md` |
| Latest project review (ranked flaws) | `docs/REVIEW_2026-10-15.md` |
| Agent history | `docs/AGENTS_LEDGER.md` |
