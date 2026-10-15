---
name: pace
description: The usage standard (2026-10-15, 20x plan) - spend about 15% of each 5-hour window, spread evenly to the window's end, never idle. Use at session start, after every agent launch or landing, and whenever deciding whether to start more work.
---

**Target:** about 15% of each 5-hour window, spread evenly so the week lasts to the reset. 15% is a hard ceiling,
not a goal to reach early. Never stop working: something productive is always running.

**Budget line:** `allowed = 15% x (minutes elapsed in the window / 300)`, about 3% an hour. Window times come from
`mcp__ccd_session_mgmt__get_usage` (`resetsAt` minus 5 h is the start).

**Check usage:** at session start, 20-30 min after every agent launch, then about every 45 min. Never in a loop.

**Decide from the gap (`used - allowed`):**
- **Over by more than 1%:** start nothing that costs tokens. Let running agents finish, and fill the time with
  zero-token work: VM jobs that are only scripts (`remote.py mutate`, `capture`, `verify`, `backup_goldens.py`).
- **Within ±1%:** keep the current fleet.
- **Under by more than 2%:** add one agent, cheapest first: Haiku for chores and mechanical slices, Sonnet for real
  slices (docs/ref/WORKFLOW.md table).
- **Last 30 min of the window:** land and verify only; start a new agent only if the window is under by more than 3%.

**Default fleet:** one Sonnet porter running continuously, plus a Haiku when there is chore work. An Opus `architect`
costs about three Sonnets: only when the window is under by more than 4% and the task needs it. Fable: only with the
user's go-ahead.

**Calibrate:** on the first window of a new plan, run one Sonnet alone for about 45 min. Record its %/hour in the
calibration line below, then size the fleet from it.

**Coordinator cost:** every wake-up re-reads this session's context. Keep turns short, batch landings, and hand off at
~250k context (WORKFLOW.md).

Calibration: (none yet on the 20x plan; on the 5x plan one Sonnet was ~7-9% an hour)
