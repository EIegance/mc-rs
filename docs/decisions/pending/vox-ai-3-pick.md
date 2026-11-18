# VOX AI-3 pick (vox-ai-3)

Spec: U:/mcwt/reports/vox-ai-fable.md M4. Built on vox-ai-1.

- `rules::class` / `commit_ticks` / `keep_running` / `eta_skip` / `window_end` / `next_activity` are pure (tests in rules.rs). The keep rule sits in `vox_goal_continue`:
  a different phase that is not more urgent does not replace a running one while `task < commit_ticks` (carrying a stack until the hand-over, plaza group 200, work visit 400 (not a farm visit: the field phase ends into the plain work phase)).
  Never held off: no pick at all (`PHASE_NONE`: a customer, the end of the day), a retarget inside the same phase, and anything more urgent (class 0 events / muster, the alarm's bed).
- "Carrying" = `VoxVillager::carry.is_some()` (a porter walking to the station to pick up is not carrying yet).
- ETA: `rules::PACE = 0.2` blocks per tick for the schedule walk (0.6); a test checks the measured speed is within a factor 2. AI-4's `walk_speed` should feed `eta_skip` its own pace.
  The skip chains Work -> Gather -> Meal -> Sleep (at most two steps; Sleep and the morning wander have no end). The gathering and the meal share the bell: a far villager at the end of
  the gathering takes up the meal (phase MEAL, no plaza spot) instead of the gathering.
- Deliver gate (audit row 3): no NEW delivery walk starts at or after `schedule.meal-start` (raw time of day); a stack in hand (`v.to`) goes on.
- Path kept across a pick change to the same goto: `vox_goal_continue` records `(tick, goto)` in `rt.next_goto` when it ends the goal; `vox_goal_stop` keeps `nav.path` when it matches
  its own goto; `vil_goal_start` keeps it when the walk record (`rt.walks`) is on that cell with a path, seen within 4 ticks. (The `nav_move_to` in start was already dropped by AI-1.)
- No new setting, no COMPAT change (no packet / format / id).
- Not done: intent byte (AI-4).
