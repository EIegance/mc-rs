# vox-ai-2: AI-2 night doors for errands, AI-7 fence gates

Decisions (spec: U:/mcwt/reports/vox-ai-fable.md M5, M8; user answer 2: gates yes):
- **Errand = the VOX schedule goal runs** (`VillagerState::vox_errand`, set in `vil_goal_start`, cleared in `vox_goal_stop`), not a list of
  phases. Every phase (bed walk, patrol, delivery, work, meal, beat) counts: a villager that has somewhere to be is not shut in. A villager
  whose goal does not run (wander window, bedless at night) keeps the vanilla `RestrictOpenDoor` rule. Overhaul off: `vox_errand_active`
  needs `self.vox`, so the vanilla path is untouched (no extra draws, no packet change).
- At the errand start the nav gets `can_open_doors` / `can_walk_through_doors` back at once (the vanilla goal stops one tick later).
- Gates: `Navigation::can_pass_gates` (memo key bit 3), on only while the schedule goal runs. A closed gate on the next two path nodes within 1.5
  blocks is opened in `vox_goal_tick`; `vox_gates_close` (every 5 ticks from `vox_tick`) shuts it once no villager is within 1.6 blocks, or
  after 100 ticks. A gate in an unloaded chunk waits for the chunk. Gates a player opened are never touched (only the tracked list).
- NOT done: "drop the start search" of Fable's slice 2 (`vil_goal_start` nav_move_to; the budget tests of AI-1 touch it); the room/walk scans
  (`scan.rs`) still treat gates as walls (bed / bell reach checks), so a bed inside a gated pen is walkable but not "reachable" for claims.
- No COMPAT bump: no block, item, packet or save change (gate state is the ordinary block metadata).
