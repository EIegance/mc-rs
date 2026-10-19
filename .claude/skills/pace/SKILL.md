---
name: pace
description: The usage standard (2026-10-16, 20x plan) - steer by the WEEKLY limit (reach ~95 % by the weekly reset, Tue 03:00 UTC; user 2026-10-19), about 14.5 % of each 5-hour window around the clock, never idle. Use at session start and when a usage check is due (about hourly).
---

**Goal (user, 2026-10-16):** use the week. Reach **95 % of the weekly limit by its reset** (raised from 90-93 % by the user, 2026-10-19) (Tue 03:00 UTC = Mon 20:00
the user's time, UTC-7; `resetsAt` of the "Weekly · all models" window), spread evenly, never idle. The 5-hour window
is only the fine-grained steering wheel; it is far from its own cap.

**Exchange rate (measured 2026-10-15/16):** 1 % of a 5-hour window ~ 0.28 % of the week. So 1 % weekly per hour needs
~3.6 % of a 5-hour window per hour. Re-measure each check: `weekly_rate = Δweekly / Δhours` over the last few hours.

**Per-window target:** `needed_weekly_per_hour = (95 - weekly_used) / hours_to_weekly_reset`, then
`window_target = needed_weekly_per_hour x 5 / 0.28` (2026-10-16 19:40 UTC: 16 % used, 103 h left -> 0.74 %/h -> ~13 % per
window). Floor 11 %, ceiling `min(window_target + 3 %, 16 %)` (user, 2026-10-19: 16 % per window is the hard max; was 15 % from 2026-10-17). A user-announced heavy day is planned for by lowering the target
before it, or it falls into the next week.

**Budget line inside a window:** `allowed = window_target x minutes_elapsed / 300`.

**Check (hourly, plus at session start; piggyback on wake-ups):**
- `weekly_projected = weekly_used + weekly_rate x hours_to_reset`. Under 91 %: add agents (Sonnet slices first, Haikus
  for small exact items, an Opus for a spec / review counts as ~3 Sonnets). Over 97 %: start nothing new until back
  on track; fill time with zero-token VM jobs (`remote.py mutate`, `capture`, `verify`, `backup_goldens.py`).
- Inside the window: more than 1.5 % over the line -> start nothing new; under the line by 2 %+ -> add an agent.
- Last 30 min of a window: land and verify; start new work only if the next window is already planned for it.
- Before a user deadline (handoff, a demo): stop launching early enough that every agent can report and land.

**Fleet sizing:** a Sonnet ~1.2 %/h of a window, a Haiku ~0.6-1 %/h (nearly a Sonnet on debugging-heavy items), an
Opus ~3.5 %/h, the coordinator ~1 %/h at 300k+ context. ~13 %/window = coordinator + 2 Sonnets + a Haiku, or
coordinator + 3 Sonnets when the coordinator is small. A Haiku whose result fails review is re-briefed once, then the
item goes to a Sonnet. Never Fable.

**Coordinator cost:** every wake-up re-reads this session's context. Keep turns short, batch landings, and hand off at
~250k context when the user can start the next session (WORKFLOW.md).

History: 2026-10-15/16 windows used ~12, 16, 12, 11 % (5x-plan-era rule "10-15 % per window"); the weekly went 0 -> 16 %
in 22 h (0.74 %/h), on track for ~92 % at the reset if kept up around the clock.
