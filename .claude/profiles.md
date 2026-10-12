# Work profiles

The active profile is the one word in `.claude/active-profile` (gitignored; `normal` when missing). Switch with
`/conservative`, `/normal`, `/aggressive`. Read it at session start; it decides how much each slice may spend.
Usage is checked with `mcp__ccd_session_mgmt__get_usage` only at session start and at the cadence below - never
in a loop.

| | Conservative | Normal | Aggressive |
|---|---|---|---|
| **When** | the weekly budget looks short before the reset | start of the week: steady progress | plenty of weekly budget left and the reset close: spend it |
| **Target** | stay well inside the week; about 20-30% of a 5-hour window per session | 40-60% of each 5-hour window | 95-99% of each 5-hour window until the reset |
| **Coordinator** (this session) | Sonnet, effort medium (`set_session_model` / `set_session_effort` when available, else ask the user); Opus only via `architect` | Opus, effort high | Opus, effort high (xhigh for the hardest specs) |
| **Porters** (Sonnet) | 1 at a time, `effort: medium`, narrow scope | 1-2 at once (main tree + a worktree) | 2-3 at once in worktrees, `effort: high`, "scope: extend freely" in the brief |
| **architect** (Opus) | only after a porter failed twice on the same divergence | specs for ordering-heavy slices; after one porter failure | specs for every non-trivial slice; reviews of large diffs |
| **fable** | never unless the user asks | after two failed architect attempts | after two failed architect attempts, or from the start for redstone / renderer-class problems |
| **triage** (Haiku) | not used: `mutgen.py` alone | `mutgen.py` + a Haiku review | `mutgen.py` + Haiku review + survivor triage |
| **Verify** | one `verify.py` per two slices, push after it | every slice | every slice |
| **Mutants** | `mutgen.py --max 20`, `-n 3`, no reruns | `--max 30`, `-n 4` | `--max 40`, `-n 6`; survivors become scenario work for a porter |
| **Usage check** | session start, every 3 slices | session start, every 3 slices | session start, every 2 slices |
| **Hand off** (fresh session) at coordinator context | ~250k tokens | ~400k tokens | ~500k tokens |

## Pacing (Normal, Aggressive)
- Behind the target with more than half the window left: start one more porter (a parallel slice, or scenario
  work for old mutation survivors); Aggressive also lets the architect spec the next two slices ahead.
- Close to the target (within ~10%): start nothing new; finish, verify and commit the running slices; then hand off.
- Conservative never starts a second porter; when a slice needs more than a porter and one architect call, it is
  parked with a note in `docs/PROGRESS.md`.

## Effort parameter
The `effort` values above are explicit profile instructions, so pass them on the `Agent` calls (`effort: "medium"`
etc.). Without a value in the table, leave `effort` unset.
