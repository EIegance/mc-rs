# Coordinator workflow

Open in a coordinator session (the session that briefs agents, merges and pushes). Agents do not need this file:
their primer is `.claude/agents/porter.md`.

## Roles and allocation (cheapest model that can do the job)

| Work | Agent (`subagent_type`) | Model | Notes |
|---|---|---|---|
| Tooling / docs / scripts with unit tests, driving VM jobs (mutation runs, captures), log or mutant triage, doc rows | `triage`, or `porter` with `model: haiku` | Haiku | exact paths + expected output in the brief |
| Mechanical port guarded by an existing oracle test (drop rows, placement parity, no-op audits) | `porter`, `model: haiku` | Haiku | needs a test that already catches mistakes |
| A port slice with a new scenario + golden, a client scene, a bug from a play test | `porter` | Sonnet | the default for real work |
| Spec of an ordering-heavy slice; a divergence one porter could not fix; review of a large / subtle diff; a periodic project review | `architect` | Opus | spec or review only, no porting; ~3 Sonnets of cost |
| A divergence that survived two architect attempts | `fable` | Fable | rare, with the full record of what was tried |

- The coordinator (Opus) specs, reviews one-line results, lands and pushes. It does not investigate or port itself;
  anything longer than a few tool calls goes to an agent.
- Every agent runs in its own worktree (`isolation: "worktree"`). Two writers never own the same files.
- 2-4 agents at once, added one at a time; pace by the 5-hour window (`mcp__ccd_session_mgmt__get_usage` about every
  hour). The usage standard is being redefined by the user; until then: no Opus/Fable agent without a reason above.
- Heavy jobs (captures, testpar, verify, mutation runs) run on the GCP VM through `tools/scripts/remote.py`, never as
  load on the user's PC. GPU screenshot tests (`screens.py`) run locally.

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
1. The test command and its pass line (`identical`, `N passed, 0 failed`), run on GCP for anything heavy.
2. clippy `-D warnings` clean for the touched crates.
3. One conventional commit in the worktree.
4. A decision note `docs/decisions/pending/<slug>.md` if anything was non-obvious.
5. No helper processes left running.
6. Mutants on your own commit before reporting: `python -I tools/scripts/mutgen.py HEAD -o tests/mutants/<slug>.py --max 30`
   and `python -I tools/scripts/remote.py mutate tests/mutants/<slug>.py --test <crate>/<test> -n 8 --vm gcp`; every survivor
   is killed (stronger scenario) or explained in the decision note. (Done while the slice is still in context: cheaper than a
   second agent re-reading it later.)
7. Report <= 200 words: branch + commit, result, evidence, open items.

## Landing
`python -I tools/scripts/land.py <branch> [<branch> ...]` merges, renames pending notes, cleans worktrees, frees VM
disk, runs the GCP verify (`--perf-layer --export`) and the screenshot gate when client / core changed, and pushes.
It prints one line: `LANDED ...` or `LAND FAILED at <step>: ...`. Land in batches of 2-3 finished branches.
Pending decision notes are appended to `docs/DECISIONS.md` with their number (`cat >>`), then `git rm`'d.

## Wake-ups
Agents wait for their own jobs in the foreground and report once. Answer an interim notification with one line and no
tool calls. When several agents of a batch are still running, land the batch together rather than one by one.

## Handing off (automatic)
When the coordinator's context passes ~250k tokens and no agent or background command is running: update
`docs/PROGRESS.md` (the index, < 50 lines) and `docs/QUEUE.md`, land / push, append any session detail to
`docs/history/PROGRESS_LOG.md`, then start a fresh session (`mcp__ccd_session__start_session`, context "fresh") whose
prompt is: "Read CLAUDE.md and docs/PROGRESS.md, then work the top of docs/QUEUE.md." Tell the user in one line.
