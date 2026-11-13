---
name: pace
description: The usage standard (user 2026-11-03, current) - pace by the WEEKLY limit only, aim 99.9 % at the weekly reset (Wed 03:00 UTC = Tue 19:00 Pacific), no 5-hour caps. Use at session start and for the hourly check (`pace.py`).
---

**Rule (user 2026-10-31, target raised 2026-11-03):** there is NO 5-hour limit; ignore every 5-hour figure. Aim for **99.9 % of the
weekly "all models" limit at the weekly reset** (Wed 03:00 UTC = Tue 19:00 Pacific), spread evenly, never idle.
Line = 99.9 - rate x hours_left, rate = (99.9 - used at week start) / hours of the week (0.595 %/h for a week from 0 %).

**Hourly check = one command**, no QUEUE read, no skill reload on a hold hour:
`python -I tools/scripts/pace.py <weekly used %> [--reset <resetsAt>]` prints `GO` / `HOLD`, the margin and the first `todo` row.
The reset is Wed 03:00 UTC by default; the source of truth is `resetsAt` from `get_usage` (pass it as `--reset`, any ISO time).
An explicit user burn target ("100 % by Friday night") replaces the 99.9 % line for that week: `--target 100 --by <ISO UTC>`
(line from 0 % at the week start to P % at that time; the user's word overrides the 2-agent cap, WORKFLOW.md notes the date).
- `GO` (at or under the line): start that item; up to two working agents (+ short Haikus; an Opus plan counts as ~3 Sonnets).
- `HOLD` (over the line): exactly ONE agent keeps running, start nothing new until clearly under (user 2026-11-02). Never zero agents
  (one Haiku minimum), never idle: fill spare time with zero-token VM jobs.
- If 2 agents are already working and the verdict is `HOLD`, or nothing finished: answer in ONE line and stop (no other tool calls).
- A user-announced heavy day lowers the target before it; near a user deadline stop launching early enough to report and land.

**Coordinator cost:** every wake-up re-reads the session context: short turns, batched lands, ignore interim notifications
(docs/ref/WORKFLOW.md "Wake-ups"). History of the old 95 % / 5-hour rules: `docs/history/` (usage notes), memory `usage-normal-247`.
