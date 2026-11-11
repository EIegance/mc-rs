## D-pending: workflow review 2026-11-10 - tokens, VM hours, wall-clock

Read-only review of how the coordinator + agents run the project (CLAUDE.md, docs/ref/WORKFLOW.md, COMMANDS.md,
.claude/agents/*.md, .claude/skills/*, memory notes, land.py / preland.py / remote.py / testpar.py, today's branches).
Symptoms of 2026-11-10: GCP disk at 100 % several times (70 GB per agent target, 12-24 GB land target, 41 GB sccache),
load 50-95 on 16 vCPU, one 2-branch land over 2.5 h, prelands queued an hour, builders ending turns "waiting for preland",
3 prelands for one branch, ~18 Opus plan docs in one afternoon, coordinator context growing from notifications.

### 1. Top 10 inefficiencies (ranked by waste)

| # | Waste | Evidence | Fix | Saving (est.) |
|---|---|---|---|---|
| 1 | **Every agent preland runs two WORKSPACE clippy passes** (`--workspace --all-targets`, release + perf features), although builder.md promises "one clippy pass ... over the touched crates" | `remote.py:1235-1250` runs `verify.CLIPPY_PASSES` (`verify.py:40-43`); `WORKFLOW.md:64` "The VM check runs two full clippy passes"; `builder.md:45-46` says otherwise (the PC-mode text, `preland.py:33-35`) | `preland.py --quick` passes the touched crates to `remote.py clippy -p ...` and runs ONE pass (perf feature set) for agents; both workspace passes only in the land check | ~50 % of the VM's clippy CPU (2 x 16 threads per agent -> 1 x 8); the `-clippy` + `-clippy-perf` dirs shrink; prelands 30-60 min -> 15-25 |
| 2 | **Clippy jobs take no heavy slot and every cargo runs -j16**; the 2 slots only gate `testpar` | `testpar.py:137-145` (slots default 2, taken at `testpar.py:338`); `cmd_clippy` body has no `heavy_slot`; preland starts up to 5 jobs at once (`preland.py:665-679`: clippy, tests, tests-plain, flake, flake-plain) | VM-side `flock` on `/tmp/mcwt-locks/heavy-*` around each clippy pass; `CARGO_BUILD_JOBS=8` in every job (2 slots x 8 = 16 vCPU); flake-gate jobs run AFTER the test job in the same job script, not beside it | load 50-95 -> ~16-20; no more `ld Bus error`; wall-clock of every job predictable |
| 3 | **Per-agent target dirs (3 per agent, ~70 GB) with stale guard numbers**: booking 32 GB, GC only after 6 h idle, deletable after 2 h | `remote.py:105` `NEW_TARGET_GB = {"test": 32}` "measured 2026-10-26"; `remote.py:1058-1060` `GC_TRIGGER_GB 80`, `GC_MIN_IDLE_MIN 360`; `remote.py:124` idle 120 min; `remote.py:678-685` three dirs per checkout | Section 2 (shared pools). Quick: booking 70, GC trigger 150 / target 220, idle 30 min | 6-8 agents x 70 GB = 420-560 GB of demand on a 377 GB disk -> ~160 GB fixed; no ENOSPC |
| 4 | **Cleanup runs only when the PC-side `preland.py` process finishes** - an agent whose Bash call hit its 10-min cap, or that ended its turn, leaves 70 GB and the VM job still running | `preland.py:756` `clean_agent_targets(...)` at the end of `main`; jobs are detached (`remote.py:320` `setsid nohup`) so they outlive the caller; builder.md:71 asks agents to wait, but a Bash call is capped at 600 s | Move the cleanup INTO the VM job script (`job.sh` ends with `rm -rf target-$NAME*` for `--quick` runs, after the `done` marker); add `preland.py --attach` that re-follows the jobs recorded in `U:/mcwt/reports/preland-<tag>.jobs` instead of re-submitting | the "3 prelands for one branch" case becomes 1 set of VM jobs; stale builds stop at once |
| 5 | **A land of 2+ branches can never use the stamp, and a failed check bisects = up to 3 full prelands under the 90-min watchdog** | `land.py:711-719` `check_tree` returns None for several branches; `land.py:880-916` bisect by halves; `land.py:110` check timeout 90 min; memory vm-disk-limits: "land check timed out twice ... retry with 14400" | (a) docs-only branches (`git diff --name-only` under docs/ only) skip the check and never enter the bisect; (b) with 2 branches and a failed check, test only the code branch; (c) land ONE code branch at a time when its stamp is valid (`check OK (stamp)` costs 0) and batch only unstamped ones | today's 2.5 h land -> ~5 min (docs) or one 25-min check |
| 6 | **Agents wake the coordinator many times per slice** | `WORKFLOW.md:93-94` and `pace/SKILL.md:33` ("every wake-up re-reads this session's context"); builders end turns while preland queues; the Agent tool notifies on every stop | builder.md: run `preland.py --quick` with `run_in_background: true` and WAIT for its completion notification (no turn end, no interim message); the coordinator never replies to an interim notification (today: "one line, no tool calls" still costs a 300k-token re-read) | with ~300k coordinator context, 25-40 wake-ups/day x 300k = 8-12M (cached) input tokens/day saved; coordinator context grows ~40 % slower |
| 7 | **Opus planning burst**: 18 plan docs (2.2k-6.5k words each, ~70k words) in ~4 h, several for unconfirmed or far-off work, some pairs covering one item | Section 4 below (branches `worktree-agent-a*` 13:33-17:00); CLIENT-PLAN-2 `section 7` already says "E-2 last (D4)" yet E2-GPU-POSE-PLAN (228 lines) was written the same hour; STAGE-DIRECT is CLIENT-PLAN-3 item 5 AND a 226-line design doc; LOOK-PLAN -> LOOK-IMPL (397 lines) before LK-0 landed | Section 4 rule: one open Opus plan per lane; no IMPL doc before the plan's first slice landed; no plan for a feature the user has not confirmed | ~8 of 18 docs were avoidable now: ~1.5-2.5M Opus tokens (roughly 6-10 % of a week) |
| 8 | **Builders re-run the full preland after small fixes** | builder.md:44-48 names `preland.py --quick` as the only check; porter.md:68 has the right rule ("run only your test; the regression run once, at the end") but builder.md lacks it | builder.md: iterate with `remote.py test -- -k <test>` and `remote.py clippy -p <crate>`; `preland.py --quick` exactly once, as the last command before the report; after a post-preland fix run only the failing part again, then the stamp run | 2 of 3 prelands per branch gone: ~1 VM-hour and ~30 GB per branch |
| 9 | **Land overhead per docs-only branch**: trial, `clean-merged` on each VM (a `du` over every dir, twice), VM target size check, NOT_PORTED regeneration (5 regen commits today), lock | `land.py:523-535`, `step_vm_target 678-698`, `step_regen_np 428-438`; today 7 of 15 merges were docs-only | `land.py --docs` fast path (or auto when the diff is docs-only): merge + push, no VM contact; regenerate NOT_PORTED only when `crates/` changed | ~5-10 min wall-clock and two ssh `du` sweeps per docs land; the land lock frees for code lands |
| 10 | **Usage pacing by hand, hourly, in the coordinator** (a 300k-context Opus turn to do arithmetic) | `pace/SKILL.md:20-26`; memory usage-normal-247 (26 rule changes) | a `tools/scripts/pace.py` that prints `used %, hours left, line %, verdict` from `get_usage` output (or the user pastes the numbers); the coordinator reads one line | each check ~5k output + the context re-read -> one tool call; also removes mis-conversions (memory: "my window->weekly conversion was wrong") |

Also seen: `builder.md:41` still says "Azure VM (the default VM)" (Azure is gone, `remote.py:85` default gcp); `COMMANDS.md:3` and
`WORKFLOW.md:27,50` still describe Azure as default: agents reading them pin `--vm azure` and get "no VM qualifies" retries.
`sccache` 40G lives in `/tmp` on the same 377 GB disk (`testpar.py:95-96`, `tools/env.sh:12`): fine at 11 %, but it is
not in `PROBE_SH`'s dir list, so the guard under-counts what it can never free.

### 2. Proposed VM / disk policy (gcp, 377 GB, 16 vCPU)

- **Shared target pools instead of per-agent dirs.** `~/mcwt/target-pool-0`, `-1` (tests; one per heavy slot) and
  `~/mcwt/target-clippy-shared` (+ `-perf` for the land). A job takes slot N and builds in pool N; cargo's own target lock
  serialises two jobs in one pool, which is what the slots do anyway. Different branches share most artifacts (same deps,
  same untouched crates), so a switch rebuilds only the touched crates and their dependents. Budget: 2 x 80 + 2 x 15 GB
  pools + 40 GB sccache + 30 GB land target + 60 GB goldens/repos = ~310 GB worst case, with a hard cap per pool.
  Snapshots stay per agent (`s-agent-<id>`, source only, small). Alternative if pools prove too slow on hot switches:
  keep per-agent dirs but delete them from inside the job script (fix 4) and set idle 30 min.
- **Cleanup triggers.** (1) Job end: a `--quick` job deletes its own target (per-agent model) or `cargo-sweep`-style
  prunes files older than 2 days in its pool (shared model). (2) Land start and end: `clean-merged` as today, plus
  `land.py` deletes any `target-s-agent-*` whose branch has no PC worktree (`live_agent_ids`, `land.py:557`). (3) Guard:
  `GC_TRIGGER_GB 150`, `GC_TARGET_GB 220`, idle 30 min; the guard also lists `/tmp/mcwt-sccache`. (4) A `--full` gate
  refuses to start under 200 GB free (memory lesson 2026-11-05) instead of the current 40/15 (`land.py:100`).
- **Concurrency limits.** `MCR_HEAVY_SLOTS=2` covers EVERY cargo invocation on the VM (tests, clippy, perf, cross builds),
  each with `CARGO_BUILD_JOBS=8`. Queue order: land check first (its own reserved slot or priority lock), agent prelands
  FIFO. The coordinator keeps at most 2 working agents (memory pace-two-agents) - today 6-8 ran; the slots make the
  extra ones wait instead of thrashing, so the agent count stops mattering for load.
- **Preland scope.** Agents: one clippy pass (perf feature set) over touched crates, release tests of touched crates,
  flake gate 3x for new tests, python tests, np check. Land: both workspace clippy passes + touched crates and their
  dependents (`--deps`) - once per landed set. Full verify only in `land.py --full`.
- **sccache.** Keep 40G (hit rate is the reason cold builds are no longer 10-15 min), but count it in the guard and
  `sccache --zero-stats` weekly to see if 25G suffices. Never raise it while the disk is the constraint.

### 3. Agent-brief and agent-file changes (notification churn, repeated runs)

builder.md:
- Replace lines 44-48 with the real `--quick` scope (after fix 1) and: "Iterate with `remote.py test -- --profile release -k
  <test>` and `remote.py clippy -p <crate>`. Run `preland.py --quick` ONCE, as your last command before the report. A fix
  after it: rerun only the failing part, then one final `preland.py --quick` for the stamp."
- "Run `preland.py --quick` with `run_in_background: true` and wait for its completion notification; never end the turn
  while it runs; never send an interim message. If a Bash call timed out, `preland.py --attach` re-follows the same jobs."
- "Before the report: `remote.py clean-agent` (your dirs), kill every process you started, check with `ps` / `Get-CimInstance`."
- Fix "Azure VM (the default VM)" -> gcp / `--vm auto`.
- Add porter.md:62-70 "Token and time discipline" to builder.md (it is missing there).

WORKFLOW.md / slice skill / feature brief:
- Brief line: "One preland. Report once. No interim messages." (feature-brief.md `## Done`).
- Coordinator: ignore interim notifications entirely (no reply); read a builder only on its completion. Land in batches of
  stamped single-code branches; docs-only branches by the docs fast path.
- "Feature specs" section: the Opus rule of section 4.

architect.md: add "Plans: <= 150 lines; one doc per feature; no IMPL doc before the plan's first slice landed; the slice
list and user questions are the deliverable, not shader sketches or data layouts (the builder writes those in its slice)".

### 4. Today's Opus spend: which plan docs were worth it

| Doc (lines) | Verdict | Why |
|---|---|---|
| CLIENT-PLAN-2 (179) | worth it | ranks the client lane, got the user's D1-D5; the lane's spec |
| SERVER-PLAN-3 (295) | worth it | 13 ranked lossless items with evidence and user decisions |
| LOOK-PLAN (157) | worth it | diagnosis + acceptance shots; the user's look decisions needed it ("LODs look bad") |
| GPU-MICROBENCH (259) | worth it | cross-cutting: ATM, LOD, Shine, E-2 all key their Auto tiers on it |
| TICKING-SET-DESIGN (281) | worth it, early | identity-hash order proof is Opus-grade, but it is SERVER-PLAN-3 item 7 (items 1-6 first) |
| CLIENT-PLAN-3 (252) | overlap | 2 h after PLAN-2, same lane, before any PLAN-2 slice landed; its item 8 "extends PLAN-2 #8"; should have been a 20-line addendum to PLAN-2 |
| STAGE-DIRECT-DESIGN (226) | premature | CLIENT-PLAN-3 item 5 already describes it; a design doc for one M slice is the builder's job |
| E2-GPU-POSE-PLAN (228) | premature | CLIENT-PLAN-2 section 7 puts E-2 last, "only on D4" |
| LOOK-IMPL (397) | premature | written before LK-0/LK-1 numbers existed; shader sketches, formats and per-slice tests for 7 slices - builders would have planned each |
| GPU-LOD-PLAN (214) | premature | user 2026-11-10: look first, then LOD perf; section 5 "contract with the look work" is glue only needed because two docs exist |
| BIOME-ATMOSPHERE-PLAN (171) | worth it | feature the user asked for; the ten decisions came from it |
| VOLUMETRICS-RESEARCH (219) + ATM-IMPL (459) | premature | 680 lines before ATM-1 landed; the user set graphics features off and gated ATM-8a on later shots |
| SHINE IMPL (440) | borderline | useful shared formats (T1 light tint), but 4 slices' full designs; half would do |
| SPAWN-SONAR (198), MOUSETWEAKS (134), REPLAY (217), RAGDOLL (149) | premature | roadmap memory: "whichever of spawn sonar / MouseTweaks / ragdoll / replay they confirm" - plans before confirmation; RAGDOLL was re-cut after the user answered |

Score: 5 worth it, 1 borderline, 12 premature or overlapping (~60 % of the burst). An Opus plan costs ~3 Sonnets per hour
(WORKFLOW.md:24); spending spare weekly budget on plans that will be re-cut when the user decides or the lane's first
slice reports is worse than idling, because every later brief must now reconcile the doc with reality.

**Rule: when an Opus plan is justified.** Write one only when at least one holds: (a) the user has confirmed the feature
AND must decide look / behaviour before code - the plan's "Decisions for the user" section is the deliverable; (b) the
design needs a correctness argument a Sonnet is likely to get wrong (tick/iteration order, identity hash, float, draw
order, protocol versioning); (c) three or more slices by two or more builders share a format or contract. Otherwise the
QUEUE row + the user's words are the spec and the builder plans its own slice (<= 40 lines in its pending decision file,
first thing in its report). Limits: one open (un-started) plan per lane; no second plan for a lane until the first's top
slice landed; no IMPL doc at all - builders write the implementation; plans <= 150 lines; research docs only when the
plan's decision depends on them. Spare weekly budget goes to Sonnet slices from existing plans or to zero-token VM work
(`remote.py mutate`, captures), as the pace skill already says.

### 5. Quick wins (under an hour each)

1. `remote.py` constants: `NEW_TARGET_GB["test"]` 32 -> 70, `GC_TRIGGER_GB` 80 -> 150, `GC_TARGET_GB` 120 -> 220,
   `GC_MIN_IDLE_MIN` 360 -> 30, `DELETABLE` idle 120 -> 30; add `/tmp/mcwt-sccache` to `PROBE_SH`'s dir list.
2. `remote.py cmd_clippy`: wrap the passes in `flock -w 7200 /tmp/mcwt-locks/heavy-clippy.lock` and export
   `CARGO_BUILD_JOBS=8`; add `CARGO_BUILD_JOBS=8` to `cmd_test`'s body too.
3. `preland.py --quick` (VM mode): pass `-p <touched>` and a `--one-pass` flag to `remote.py clippy` (perf feature set).
4. `land.py`: docs-only branch set -> skip `step_vm_target`, `step_check`, the bisect and `step_regen_np`.
5. builder.md edits of section 3 (scope text, one preland, background wait, Azure -> gcp, token discipline block).
6. WORKFLOW.md: Opus plan rule (section 4) under "Feature specs"; "ignore interim notifications" under "Wake-ups";
   Azure -> gcp in lines 27, 50, 62.
7. Coordinator policy today: stop all but 2 working agents; `remote.py clean-merged --vm gcp`; delete `target-s-agent-*`
   of agents with no live worktree; kill VM processes whose `CARGO_TARGET_DIR` names a dead agent (`in_use` snippet,
   `remote.py:527-531`, inverted).
