# VOX AI-1 walk (vox-ai-1)

Decisions (spec: U:/mcwt/reports/vox-ai-fable.md M1, M2; user answers 2026-11-16):
- A path is kept while the walker moved >= 1 block since the last call (`vox_walk_keep`); no search then. Callers' 40-tick timers stay (progress check).
- Steps score road (+36), off-level (-64), failed ring (4 cells whose path ended > 3 blocks short). Sidestep ladder at walk.giveup/6 (side by uuid hash), 5/12 (other side), give-up at walk.giveup. The "try another stand cell" part of stage 2 is left to AI-5.
- Unreachable is a per-villager, per-kind table (bed, job, meal, gather, plaza spot, other) with a fixed expiry of 2400 ticks (`walk::unreach::RETRY`; a constant, no `walk.retry` config key yet). The dawn evaluation clears it. The `UNREACH_*` flag bits stay as the dawn report's hint only. A blocked plaza spot (kind spot) now falls back to the heart-block gather instead of cancelling gather and meal.
- Speed: AI-1 applies the hurry rule centrally in `vox_walk_to` (alarm of the village 0.85, rain +0.1 for paces < 0.7) and `rules::late` (0.7 in the schedule walk when the activity began >= 400 ticks ago). AI-4's `walk_speed(intent)` should replace both.
- No give-up sound or particles (user answer 1). `vil_goal_start` no longer searches (path cleared; first goal tick walks through the budget).
- Bench (Oracle PMU, mean instr/tick, base -> AI-1): 1x200 day 3.926M -> 3.927M, night 3.627M -> 3.623M, gather 7.877M -> 7.888M, dusk 3.549M -> 3.562M; 4x50 day 4.159M -> 4.160M, night 3.668M -> 3.633M, dusk 3.530M -> 3.524M, gather 9.405M -> 10.401M (+10.6 %: 187 instead of 174 of 200 villagers reach the bell and run the plaza logic; path searches 1351 -> 997; peak tick 26.9M -> 24.9M).
- Observed, not fixed: a villager standing 8 blocks from its bed does not start the sleep goal when the sleep phase begins after tick ~14300 of day 0 in a headless world (the tests use 12000-13500); not caused by AI-1 (the pick path is unchanged there) but worth a look.
