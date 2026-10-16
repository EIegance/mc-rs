---
name: pace
description: The usage standard (2026-10-15, 20x plan) - spend 10-15% of each 5-hour window, spread evenly to the window's end, never idle. Use at session start and when a wake-up is due for a usage check (about hourly).
---

**Target:** 10-15% of each 5-hour window, spread evenly so the week lasts to the reset. 15% is the ceiling; ending a
window under 10% wastes budget. Never idle: something productive is always running.

**Budget line:** `allowed = 15% x (minutes elapsed in the window / 300)`, about 3% an hour. Window times come from
`mcp__ccd_session_mgmt__get_usage` (`resetsAt` minus 5 h is the start).

**Projection:** `projected = used + (rate in the last hour) x (hours left)`.

**When to check (each check costs a coordinator turn):** never wake up just to check. Piggyback on wake-ups that
happen anyway (an agent report, a landing). Check if at least ~60 min have passed since the last check, plus once at
session start and once ~30 min after launching an Opus.

**Decide:**
- **`used` more than 1% over the line:** start nothing that costs tokens. Let running agents finish; fill the time
  with zero-token VM jobs (`remote.py mutate`, `capture`, `verify`, `backup_goldens.py`).
- **Projected under 10%:** add agents now, cheapest that fits (Haiku chores, Sonnet slices), until the projection
  reaches about 12-15%.
- **Otherwise:** keep the current fleet.
- **Last 30 min of the window:** land and verify. Start new work only when the projection is under 10%.

**Fleet:** two Sonnet porters running continuously, a third when the projection is under 12 % (the 2026-10-16 experiment with 3-4 overshot to 16 %). Haiku porters (Agent `model: "haiku"`) take the small, well-specified S items (sounds, particles, creative drops, one-method fixes, chores); they cost a fraction of a Sonnet, so one or two can run on top (user, 2026-10-16). A Haiku whose result fails review is re-briefed once, then the item goes to a Sonnet., plus a Haiku when there is chore work. One Opus `architect` is
fine for an important task (refining the code base, performance, a hard spec or review). It costs about three Sonnets,
so it runs instead of other agents, not on top of them. Never Fable.

**Calibrate:** on the first window of the 20x plan, run one Sonnet alone for about 45 min. Write its %/hour on the
calibration line below, then size the fleet from it.

**Coordinator cost:** every wake-up re-reads this session's context. Keep turns short, batch landings, and hand off at
~250k context (WORKFLOW.md).

Calibration: 20x plan, 2026-10-16 03:00-08:00 UTC window: 3-4 Sonnets + a ~300k-context coordinator used 16 % (over the 15 % ceiling; last hour 5 %). One Sonnet ~1.2 %/h, the coordinator ~1 %/h at that context. Size: 2 Sonnets + coordinator ~ 3.5 %/h ~ 14-15 % a window; a 3rd only when the projection is under 12 %.
