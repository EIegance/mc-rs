# Progress (index - keep under 50 lines)

Updated 2026-10-26 (phase 2 refresh). Older session logs: `docs/history/PROGRESS_LOG.md` (open only for archaeology).

## Current goal
PHASE 2 (since 2026-10-26): the 1.6.4 port is done (phase 1, `docs/PROJECT_BRIEF.md`); now extensions that make it the user's game, built on the fast feature lane (`builder` agent, fast `land.py`; `land.py --full` before each user build).
No vanilla client/server/world compatibility is required for new work (user, CLAUDE.md). Parity bugs (vanilla mismatch) still follow `docs/ref/PARITY.md`.

## State
Updated 2026-11-11 08:45 (coordinator, after the night run; report: https://claude.ai/artifact/RWhRCgbUwSkmSNtjxv9fnh).
- Latest user build: v0.7.8 = 29b56cc1; VERSION 0.7.9 next. Landed since: 9e71e050f (hotspot, unbreaking-any on, ILLUM per-pixel + item frames, texture edge lines, ATM-1, E-2 GPU pose on, LOD look LK-0/1 COMPAT 27, LOD holes, trapdoor facing, server channel robustness, workflow tooling), df9e93ada (dead VM job detection), 823541aad (plans/audits docs).
- Next land (integration `coord-integ-1111b`, failed once on 6 cross-branch issues, fixer running): Deep fixes, MAP-TEX, Vulkan lifetimes, unloaded-chunk crash, save fixes, desync, state reset + voice privacy, drops (hopper bowl), LK-2, MouseTweaks, micro-bench, client plan 3. Then: throughput tooling (merged test binaries 9.8 -> 0.78 GB), iGPU wins, wall-snap, protocol, update security, ATM-2, srv3, ragdoll.
- Running fixes: memory growth, backports interplay, Studio robustness. Queued: live-apply audit fixes, GL-state parity (screens), mob parity probes.
- Week plan (user 2026-11-11): no usage limit, 100 % by Thursday night; VM disk is the limit (user asked to grow disks; see the report).
- Rules learned (memory): no spawning during a land; Opus plans only for decisions/proofs/contracts; graphics features off by default, lossless perf on; LODs are client-side.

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
