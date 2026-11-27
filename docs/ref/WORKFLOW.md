# Coordinator workflow (phase 2: features, since 2026-10-26)

Open in a coordinator session (the session that briefs agents, merges and pushes). Agents do not need this file: their
primer is `.claude/agents/builder.md` (features) or `.claude/agents/porter.md` (parity fixes).

## The lanes

| Lane | When | Agent | Checks before the land | Land |
|---|---|---|---|---|
| **Feature** (default) | an extension, QoL, graphics or perf option, a fix inside an extension | `builder` (Sonnet; Haiku for S items with a clear spec) | the feature's own tests, `preland.py --quick` (VM) | `land.py <branch>` (fast; stamp = check skipped) |
| **Build gate** | before every build for the user, or about once a day when lands piled up | coordinator | - | `land.py --full` (no branch), then `package_personal.py` |
| **Parity** | the game differs from the original 1.6.4 with every extension off | `porter` / `architect` | oracle test identical, `preland.py` | `land.py --full <branch>`; see `docs/ref/PARITY.md` |

Why: phase 1 checked every change against the original game (goldens, mutation runs, two 422-scene screenshot passes,
both test profiles), about 3 h per item. Extensions are new behaviour behind a setting: with the setting off, the
existing tests already prove the vanilla path is unchanged, so the feature only needs tests of its own, and the heavy
regression gate runs once per user build instead of once per item.

## Roles and allocation (cheapest model that can do the job)
- **Coordinator (Opus):** turns the user's requests into QUEUE rows and specs, briefs agents, lands, makes builds. It
  does not implement; anything longer than a few tool calls goes to an agent.
- **builder (Sonnet):** one feature or one slice of a big feature. Haiku (`model: haiku`) for small, exactly specified
  items, re-merges, integration branches, tooling.
- **architect (Opus):** design specs of big features (e.g. sorting, mob difficulty), reviews of subtle diffs, perf
  investigations. Costs ~3 Sonnets: runs instead of other agents, not on top.
- Every agent works in its own worktree (`isolation: "worktree"`). Two writers never own the same files.
- Usage: the `/pace` skill; every headless job runs on a VM through `tools/scripts/remote.py` (`civo` is the default VM and `--vm auto` spreads over civo, ovh, oracle, akamai since 2026-11-27;
  perf/PMU work on ovh or oracle). The PC is for editing, GPU screenshots and benches, never cargo.

## Feature specs
- Big features (several slices): an `architect` design doc in `docs/extensions/<feature>-design.md` first; the user's
  decisions go into it. QUEUE rows per slice.
- Small features: the QUEUE row plus the user's words are the spec; the builder plans its own slice (<= 40 lines in its
  pending decision file, first thing in its report).
- **When an Opus plan is justified** (user 2026-11-10: adopt the rule, "but opus planning isn't something we often do").
  Write one only when at least one holds: (a) the user has confirmed the feature AND must decide look / behaviour before
  code (the plan's "Decisions for the user" section is the deliverable); (b) the design needs a correctness argument a
  Sonnet is likely to get wrong (tick / iteration order, identity hash, float, Random draw order, protocol versioning);
  (c) three or more slices by two or more builders share a format or contract. Limits: ONE open (un-started) plan per lane;
  no second plan for a lane until the first one's top slice landed; no separate IMPL docs (builders write the
  implementation); plans <= 150 lines (the slice list and the user's questions, not shader sketches or data layouts);
  no plan for a feature the user has not confirmed. Research docs only when the plan's decision depends on them. Spare
  weekly budget goes to Sonnet slices from existing plans or to zero-token VM work, not to more plans.
- Ask the user only about choices that change what they will see; pick sensible defaults for the rest and record them.

## Briefs (features)
Under ~250 words: "Read `.claude/agents/builder.md`", the worktree line, the feature (what the player sees), the setting
(key, page, default, live or restart), where it hooks in (files), the cases to test, and "Scope: stay within the brief".
Batch 2-3 small related items in one brief when they touch the same files. Never tell an agent to read CLAUDE.md or
other big docs whole.

### Done checklist (features; reject a report that misses one)
1. Tests of the feature's behaviour pass (the lines in the report).
2. `PRELAND OK` from `preland.py --quick` (VM) (the agent's own tests and the touched crates only).
3. One conventional commit in the worktree.
4. Visual feature: a screenshot path; perf option: A/B numbers (GPU ms).
5. Decisions the agent made are in `docs/decisions/pending/<slug>.md` and in the report.

Reports (2026-11-10): the agent writes its full report to `U:/mcwt/reports/agent-<id>.md` and its final message is <= 50 words
(`branch sha / PRELAND OK hash / checklist n/5 / decisions file / report path`); the coordinator opens the file only on a failed
checklist or before telling the user. Agents call `remote.py test|clippy|attach --summary` (full log in `U:/mcwt/reports/<job>.log`,
only failures and result lines printed; env `MCR_SUMMARY=1` does the same); `preland.py` already keeps its logs in files and
prints only tails. Briefs name the exact spec section / line range (builders read in <= 250-line ranges, builder.md "Reading").

## Landing
- VM mode (2026-10-28, default): CPU-heavy work (preland, the land check, the `--full` verify) runs on the build VMs
  (`--vm auto`: civo / ovh, then oracle, akamai); the PC keeps the GPU jobs. PC mode is the COORDINATOR's fallback only (`land.py --local`; agents never pass `--local` and stop and report when
  the VM does not answer, builder.md): `preland.py --local` (default when no VM
  answers, or env `MCR_LOCAL=1`) runs at below-normal priority in the persistent
  `target/preland`: ONE clippy pass (perf-layer + client/vulkan, `--all-targets`) and the release tests, touched crates only
  (`--deps` adds dependents). A pass on a clean committed tree writes `U:/mcwt/reports/preland-ok/<tree hash>.txt`.
  Caveat: the PC's `oracle/golden` lacks goldens the Oracle VM holds (bonus chest, nbtfuzz, ~15 mc-server `oracle_*`
  suites as of 2026-10-28): in PC mode tests of mc-core / mc-server then fail with "N golden file(s) are missing on this PC";
  use the VM mode (every current VM holds the full set) for those crates.
- Flake gate (VM mode, `preland.py`): a `#[test]` fn NEW or CHANGED on the branch runs 3 times on the VM; a failed run prints
  `FLAKY: <test> passed k/3` and fails. `tools/flaky_tests.txt` lists known-flaky tests (`crate/test  # reason, date`; a reason is required).
  A listed test that fails is re-run once, alone: it prints `RETRIED` and passes if the rerun passes.
- `python -I tools/scripts/land.py <branch> [<branch> ...]`: merge, regenerate NOT_PORTED, then the check: skipped when
  the merged tree has a stamp (one branch based on the current main: `check OK (stamp)`), else `preland.py --quick --vm auto --full-clippy`
  on the merged main (the VM; PC mode `--local --deps` when no VM answers, `--local` or `MCR_LOCAL=1`), push. One line: `LANDED <sha>: ..., check OK, screens
  skipped, pushed` or `LAND FAILED at <step>: ...`. The land's VM check keeps the two workspace clippy passes (`--full-clippy`); an agent's
  `preland.py --quick` runs ONE pass (perf feature set) over the touched crates (`remote.py clippy --one-pass -p ...`); `--remote` forces the VM check even when `MCR_LOCAL=1`.
  **Docs-only sets** (every changed path is `*.md` or under `docs/`, not with `--full`): merge + push only, no vm-target, no check, no bisect, no NOT_PORTED
  regeneration (`LANDED ...: docs only, no check ...`); `--dry-run` predicts it. Land stamped single-code branches one by one or in a batch; docs branches ride along for free.
- `land.py --full [<branch>]`: verify with the shipped build (release profile, perf layer, vanilla export, perf-layer
  clippy) and ONE screenshot pass (perf-layer, always on the PC: it needs the GPU); the verify runs on the VM, or on the PC at
  below-normal priority when `--local`, `MCR_LOCAL=1` or no VM answers. `--full-both` restores both profiles, both clippy passes and both screenshot passes. For the build gate and
  parity fixes.
- One land at a time (the pid lock in `U:/mcwt/reports/land.lock`).
- Several branches in one `land.py A B C ...` (HZW-3): a TRIAL first (`git merge-tree --write-tree`, ~1 s per branch, no
  working-tree change) tries each branch on main plus the ones accepted before it. Conflicting branches are not merged; the
  final line ends `NOT LANDED n: B (conflicts with A in <files>)` (partner: `main`, a branch, or the merged set; the log also
  lists every pair). Send only those to an INTEG branch. The rest land with ONE check; if it fails, main is reset and the set is
  landed by halves (a half that passes stays), so one bad branch is named (`NOT LANDED ...: B (check failed: ...)`) and the
  others land. `--no-trial` / `--no-bisect` give the old behaviour. Worktrees are cleaned after the check, so a culprit keeps its branch.
- A `--full` gate that fails (HZW-2): `reports/last-green-full.txt` holds the commit of the last land whose whole gate (verify +
  screens) was green. The failing tests / scenes are re-run alone on the first-parent commits since then (binary search,
  `remote.py test -k ...` / `screens.py all <scenes>`, main checked out detached and restored), and the LAND FAILED line ends
  `(auto-bisect: first bad commit <sha> <subject> ...)`. No record yet: create it once with the sha of a known-green commit.
- Watchdog: check / verify / screens have limits (`MCR_LAND_CHECK_TIMEOUT_S` 90 min, `_VERIFY_` 4 h, `_SCREENS_` 3 h); on expiry the
  process tree is killed and the VM jobs it named are asked for their `done` marker (finished: their exit codes decide and the
  land goes on; running: `LAND FAILED ... VM job X has no result yet (remote.py attach X)`). `remote.py follow` has per-poll ssh
  timeouts and a 4 h limit (`MCR_JOB_MAX_WAIT_S`). Every land ends with a LANDED / LAND FAILED line, also after an exception.
- A build gate that fails: the auto-bisect names the first bad commit; fix it in the lane it belongs to, run the gate again.
  Don't ship a build from a failed gate.
- Pending decision notes: the land only renames `worktree-agent-*.md` to a slug of its first heading (`rename_pending`); it does NOT
  append to `docs/DECISIONS.md` (551 KB, frozen history). After the merges the land (step `archive-pending`, `archive_pending.py`)
  moves pending files whose last commit is older than 7 days and that are <= 8 KB into `docs/decisions/archive/YYYY-MM.md` and
  `git rm`s them (`grep -rn WORD docs/decisions/` still finds them; larger ones are design docs: move them to `docs/extensions/`
  by hand). A failure there never fails the land. Need an old decision? grep the archive, read the range.
- `docs/QUEUE.md` holds open rows only: after a land batch run `python -I tools/scripts/queue_archive.py` (closed rows and old
  dated sections without an open row move verbatim to `docs/history/queue-YYYY-MM.md`; `grep -n ID docs/history/queue-*.md`).
  Edit QUEUE with `Read offset/limit` around the grep'd row, never a whole-file Read.

## Builds for the user
`land.py --full` on main, then `python -I tools/scripts/package_personal.py` (the user's assets, `dist/`); commit
VERSION + docs/BUILDS.md (`docs/BUILDS.md` lists what each build contains). Tell the user the zip path and what is new.

## Hourly check (the cron / loop prompt)
One command, no skill load and no QUEUE read on a hold hour: `python -I tools/scripts/pace.py <weekly used %>` (the `/pace` skill:
99.9 % at the Wed 03:00 UTC reset - `--reset <resetsAt from get_usage>` is the truth, `--target P --by ISO` a user burn target - line = 99.9 - rate x hours_left, no 5-hour caps). It prints `GO` / `HOLD`, the margin and the
first `todo` row. `HOLD` (or 2 agents already working and nothing finished): answer with that one line and stop, no other tool
calls. `GO`: start the printed item with the right model (Haiku: INTEG merges, docs-only edits, queue archiving, one registry row;
Sonnet: a slice with new logic; Opus: only the plan rule above).

## Wake-ups
Agents run their long jobs with `run_in_background` and wait for the completion notification, then report once (builder.md).
**Ignore interim notifications entirely**: no reply, no tool call (every wake-up re-reads the coordinator's whole context, ~300k tokens);
read a builder's result only on its completion. A builder that stops early and "waits for preland" is told once to wait in the background.

## Handing off (only when the user asks)
The coordinator continues in the same session indefinitely. On `/handoff`: update `docs/PROGRESS.md` (< 50 lines) and
`docs/QUEUE.md`, land / push, then start a fresh session ("Read CLAUDE.md and docs/PROGRESS.md, then work the top of
docs/QUEUE.md").

## Operational notes
- Logs of the coordinator's background commands: `U:/mcwt/reports/coord-<name>.txt` (never `%TEMP%`); land logs
  `U:/mcwt/reports/land-*.log`.
- Never `cd` into an agent worktree (`git -C <path>`); never `rm -rf` a glob or parent dir; before deleting a worktree,
  remove its junctions (`worktree.py`), since a forced remove once wiped the goldens.
- VM disk (civo 296 GB, ovh 400 + 500 GB, oracle 193 GB, akamai 161 GB; the 377 GB figure was the retired gcp VM): an agent's three target dirs reach ~70 GB (booked as 70), the guard (`remote.py` GC) starts under 150 GB free and
  frees idle (30 min) agent dirs up to 220 GB; `land.py` and `preland.py` clean the targets of merged agents; check `remote.py
  status` when a job fails with "No space" / bus errors and delete finished agents' `~/mcwt/*agent-<id>*`. Cargo jobs run with
  `CARGO_BUILD_JOBS=8` (2 heavy slots x 8 = 16 vCPU); clippy jobs take one flock (`/tmp/mcwt-locks/heavy-clippy.lock`).
  The land has its own lane: `land.py` exports `MCR_HEAVY_CLASS=0`, `remote.py` forwards it into the VM job, and `testpar.heavy_slot` then
  takes `land-0.lock` (one land job at a time) instead of a `heavy-N.lock` slot, so agent jobs (any testpar version) cannot starve a land
  (2026-11-11: a land waited 4 h at "all 2 slots busy"); the land job still runs at its `CARGO_BUILD_JOBS` cap.
- **PC game runs are capped (3 sessions, benchmarks exclusive), below-normal, half the cores** (user 2026-11-17: the PC overheated when 3+ clients and local servers
  ran at once). Every game process an agent script starts on the PC (client window, local `mc_serve`, bot, bench probe) goes through
  `tools/scripts/bgproc.py` (`popen_background` / `run_background` / `call_background` for windows; `popen_game` / `run_game` /
  `call_game` for servers and probes; no bare `subprocess` launches; for a one-off shell command: `python -I tools/scripts/pc_gate.py
  run -- <cmd>`). `tools/scripts/pc_gate.py` then (1) lets up to `MCR_PC_GAME_SLOTS` (default 3, user 2026-11-19) agent game sessions run machine-wide
  (locks `U:/mcwt/locks/pc-game.lock`, `pc-game-1.lock`, `pc-game-2.lock` with holder pid + command, FIFO queue, waiters log who holds
  one, stale / dead-pid lock taken over, 4 h wait limit; a script holds a slot while any of its game processes lives, child scripts
  inherit it), (2) starts the process at BELOW_NORMAL priority (its local server inherits it), (3) restricts it to half the logical
  cores (highest ones; affinity mask; the SAME cores for every session, so 3 screenshot runs together still use at most half the
  machine). **Benchmarks are exclusive**: a bench script calls `bgproc.mark_bench()` first thing (or `bench=True` on one launch,
  `MCR_PC_BENCH=1`, `pc_gate.py run --bench -- <cmd>`); it waits until no other session holds a slot, holds ALL slots while it runs and
  normal sessions wait behind it (FIFO: a queued bench also blocks later normal takers). The existing `*_bench.py`, `rd80_*_ab.py`,
  `gpu_gate.py`, `stress.py`, `perf_bench.py`, `chunk_load_probe.py`, `far_ring_probe.py`, `cull_farm_pc.py`, `studio_bench.py` are marked;
  a new fps / GPU ms / CPU ms script must call it too. Knobs: `MCR_PC_CPU_FRACTION` (0.5), `MCR_PC_FULL_CPU=1` (no mask, still gated and
  below-normal), `MCR_PC_GATE=0` (off; off Windows it is off by default). **A/B benchmarks measure both arms under the SAME cap** (do not
  switch `MCR_PC_FULL_CPU` between A and B; the `[pc-gate]` line logged at each launch shows the mask); a bench that needs the full CPU
  sets `MCR_PC_FULL_CPU=1` for both arms.
  Since 2026-11-23 every session is also LOW POWER (EcoQoS, 4 cores, 2 LOD / mesh / seed threads, 30 fps background cap); `--full-power` / `MCR_PC_FULL_POWER=1` restores the plain behaviour (see COMMANDS.md); frame-time benches must run full power and say so.
  `python -I tools/scripts/pc_gate.py status` shows the slots in use (bench or not) and the queue. Only processes the scripts start are touched, never the user's
  launcher, their own game or their installed build's server.
- Never push on top of a failed land; read the land's line first.
- Phase 1 lessons (oracle captures, mutation campaigns, GCP): `docs/reports/workflow-lessons-phase1.md`.

## Lessons (phase 2)
- Chain several lands in one background script (`land a; land b; ...`) or one `land.py a b c` call. Never use waiters that watch each other's output files: a bad wait condition stalled 6 lands for 2 h.
- `land.py a b c` merges several branches with one check. Settings branches still collide on key lists (ext_options KEYS length, page counts): use a Haiku integration branch (INTEG-n) when they do.
- Agents never edit `docs/QUEUE.md`: every agent edit conflicted at land.
- Coordinator doc commits go on main only between lands: an uncommitted tracked file blocks the next land's preconditions.
- AWS disk: `land.py` caps and cleans the land's target and target-verify (LAND-TGT). When an agent reports "no VM qualifies", check `remote.py status`.
- Server perf A/Bs are judged by tick-thread instruction counts (BENCH-DET); wall time on the shared AWS box drifts with load.
- Run `--full` before every user build. The fast land tests the release profile only, so debug-assertion failures show up only in `--full` (WG-B1 test).
- Measure first: SOD-11, PERF-4 and PERF-7 measured no gain and were dropped. Briefs say "stop and report if the gain is below a stated threshold".
- Usage: check the weekly % and the hours to the weekly reset, not only the 5-hour window.
