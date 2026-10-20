# Coordinator workflow

Open in a coordinator session (the session that briefs agents, merges and pushes). Agents do not need this file:
their primer is `.claude/agents/porter.md`.

## Roles and allocation (cheapest model that can do the job)

| Work | Agent (`subagent_type`) | Model | Notes |
|---|---|---|---|
| Tooling / docs / scripts with unit tests, driving VM jobs (mutation runs, captures), log or mutant triage, doc rows | `triage`, or `porter` with `model: haiku` | Haiku | exact paths + expected output in the brief |
| Mechanical port guarded by an existing oracle test (drop rows, placement parity, no-op audits) | `porter`, `model: haiku` | Haiku | needs a test that already catches mistakes |
| A port slice with a new scenario + golden, a client scene, a bug from a play test | `porter` | Sonnet | the default for real work |
| Spec of an ordering-heavy slice; a divergence a porter could not fix; review of a large / subtle diff; refining the code base; performance work; a periodic project review | `architect` | Opus | ~3 Sonnets of cost: runs instead of other agents, not on top. Never Fable (user, 2026-10-15) |

- The coordinator (Opus) specs, reviews one-line results, lands and pushes. It does not investigate or port itself;
  anything longer than a few tool calls goes to an agent.
- Every agent runs in its own worktree (`isolation: "worktree"`). Two writers never own the same files.
- Usage: the `/pace` skill (about 15% of each 5-hour window, spread evenly to its end, never idle). Agents are added
  one at a time.
- Every headless job runs on a VM through `tools/scripts/remote.py` (the AWS VM by default; the Oracle VM for mutation runs or when AWS is busy or full; the GCP VM is gone):
  captures, testpar, verify, mutation runs (`mutate.py` refuses on Windows). Only GPU screenshot tests (`screens.py`),
  editing, `cargo check` and a final clippy run on the user's PC.

## Batching
Give one agent 2-3 related small queue items in one brief when they touch the same files or vanilla classes: the reading
cost is paid once (the fishing client + thrown-entity splash slice is the model).

## Work queue
`docs/QUEUE.md` is the ranked work list (brief, status, owner per item). Sessions and agents work from it, not from
conversation memory. Update the item's status when an agent starts / lands.

## Briefs
Template: `.claude/skills/slice/brief.md`. Under ~350 words: point at `.claude/agents/porter.md`, name the exact files
and vanilla methods, and end with the Done checklist below. Never tell an agent to read CLAUDE.md, the history files,
PERF.md or DECISIONS.md in full.

### Done checklist (every brief ends with it; reject a report that misses an item)
1. The test command and its pass line (`identical`, `N passed, 0 failed`), run on the AWS VM (the `remote.py` default) for anything heavy.
2. clippy `-D warnings` clean for the touched crates.
3. One conventional commit in the worktree.
4. A decision note `docs/decisions/pending/<slug>.md` if anything was non-obvious.
5. No helper processes left running.
6. Mutants on your own commit before reporting: `python -I tools/scripts/mutgen.py HEAD -o tests/mutants/<slug>.py --max 30`
   and `python -I tools/scripts/remote.py mutate tests/mutants/<slug>.py --test <crate>/<test> -n 2 --vm oracle` (or `--vm aws`; `-n 2`: each worker target is 15-20 GB); every survivor
   is killed (stronger scenario) or explained in the decision note. (Done while the slice is still in context: cheaper than a
   second agent re-reading it later.)
7. Report <= 200 words: branch + commit, result, evidence, open items.

## Landing
`python -I tools/scripts/land.py <branch> [<branch> ...]` merges, renames pending notes, cleans worktrees, frees VM
disk, runs the AWS verify (`--perf-layer --export`) and the screenshot gate when client / core changed, and pushes.
It prints one line: `LANDED ...` or `LAND FAILED at <step>: ...`. Land in batches of 2-3 finished branches.
Each branch's golden overlay (`oracle/golden-overlay`, its own recaptures) is promoted into the shared goldens in the merge
step, on the PC and on every VM that has it (docs/ref/ORACLE.md); an agent never writes the shared dir.
Pending decision notes are appended to `docs/DECISIONS.md` with their number (`cat >>`), then `git rm`'d.

## Wake-ups
Agents wait for their own jobs in the foreground and report once. Answer an interim notification with one line and no
tool calls. When several agents of a batch are still running, land the batch together rather than one by one.

## Handing off (only when the user asks)
User, 2026-10-19: the coordinator continues in the same session indefinitely; no automatic handoff at any context size.
Keep PROGRESS.md / QUEUE.md current as you go. On `/handoff` (or the user asking): update `docs/PROGRESS.md` (< 50 lines)
and `docs/QUEUE.md`, land / push, append session detail to `docs/history/PROGRESS_LOG.md`, then start a fresh session
(`mcp__ccd_session__start_session`, context "fresh") with: "Read CLAUDE.md and docs/PROGRESS.md, then work the top of docs/QUEUE.md."

## Lessons (2026-10-15/16 overnight run)
- 2026-10-17: goldens an agent captured only on the Oracle VM fail the GCP land verify ("cannot read golden"): briefs say
  "capture on GCP too"; fix with `remote.py capture <suites>` (default VM: aws) from main, then `land.py` (no branch).
- 2026-10-17: stopped agents can leave live tests running for hours on a VM (16 h, 42 GB held): check
  `ps -eo etimes,args` for old `deps/` binaries at each heartbeat; never `pkill -f` a pattern that matches your own ssh
  command line (use `[s]-agent...`).
- 2026-10-17: agents must never run `remote.py verify` (one shared ~/mcwt/verify dir: a concurrent run corrupted the
  coordinator's land verify); they lint with `remote.py clippy` (default VM: aws). verify.py prints only the tail of clippy's
  output: when it shows only "could not compile", run clippy on the VM with `--message-format short`.
- 2026-10-17: a land that fails at verify skips the VM cleanup: delete those agents' `~/mcwt/target-s-agent-*` by hand;
  mutation targets (`target1..4`) piled up on the Oracle VM too. Check both VMs' disk at every heartbeat.
- 2026-10-17: the vanilla CLIENT plays no sound through `World.playSound(entity, ...)` / the 6-arg `playSound`
  (`WorldRenderer.playSound` is empty): only the 7-arg ClientWorld.playSound and the local player's override make noise.
- Logs of the coordinator's background commands go to `U:/mcwt/reports/coord-<name>.txt`, never `%TEMP%`
  (Windows cleaned Temp mid-run and the land logs vanished; `land.py`'s own log is in `U:/mcwt/reports/land-*.log`).
- The coordinator never `cd`s into an agent worktree (it moves the session's working directory): use `git -C <path>`
  or run a script by its path from the main checkout.
- GCP disk (250 GB) filled three times: agents' `~/mcwt/target-s-agent-<id>` (~22 GB each) and mutate workers `target<N>`
  (15-20 GB each) next to a full capture. Briefs say: `remote.py status` 30+ GB free before a job, `mutate -n 2`, delete
  your `target-s-agent-<id>` when done. After landing, delete landed agents' dirs on the VMs. Run worldsoak captures alone.
- Goldens: `worldsoak` and `worldnaturaljockey` vary run to run on GCP (known; one variant kept); all 253 suites were
  deterministic on the Oracle VM. A test that reads its golden through its own record filter must list `enbt` / `pnbt`.
- Agents that capture write their branch's golden overlay; `land.py` promotes it (fixed 2026-10-16: the VM promote ran a
  /tmp copy of golden_paths.py). If a promote still fails, `remote.py promote agent-<id> --vm aws`, then `land.py` again.
- Usage (20x plan): a Sonnet ~1.2 %/h, an Opus review ~3 Sonnets, a Haiku on a debugging-heavy item costs nearly a
  Sonnet (250-300k tokens): use Haikus for items with an exact vanilla reference and an existing test. The coordinator at
  300k+ context costs ~1 %/h by itself: keep its turns short, hand off at ~250k.
- `start_session` needs the user's own words; when the user is away, the coordinator keeps going in its session
  (hourly usage cron, morning report cron) and hands off when they return.

- 2026-10-18: a branch merged by hand (conflict) and then `land.py` with no branch skips the VM cleanup of that agent: delete
  `~/mcwt/s-agent-<id>` and `target-s-agent-<id>*` on both VMs yourself (GCP fell to 1.4 GB). Never amend a commit an agent
  may already have merged (it conflicts at land).
- 2026-10-18 (user): several agents may use the PC GPU at the same time if their instances do not conflict (own processes,
  ports, output dirs; kill only their own). Benches interleave A/B rounds in one session and state what else ran on the GPU.
- 2026-10-20: the AWS VM (m7g.4xlarge, aarch64) replaced GCP as the default heavy VM (`remote.py`, `land.py`, `coverage.py`
  default `--vm aws`); briefs say "capture on AWS too" where they said GCP. GCP is only a name in old notes.
- 2026-10-19: mutation runs fill GCP (each `-n` worker target is 15-30 GB, more with `--testpar` over several crates):
  agents run `remote.py mutate` on the **Oracle VM** by default (`--vm oracle`, `-n 1`), with only the tests that can kill
  the mutants, and delete their mutation targets after. `land.py`'s clean-merged step does not touch `target0..4`.
- 2026-10-19: a land's worktree cleanup deleted an agent worktree created seconds earlier (not yet locked, no commits:
  looked merged). `clean_worktrees.py` now keeps a worktree < 3 h old whose branch tip is on main's first-parent line.
- 2026-10-19: read the land's result line BEFORE committing / pushing on top of it: a coordinator push after a failed verify
  publishes the unverified merge (T8: harmless, a 600 s testpar timeout under VM load; re-verified OK afterwards).
