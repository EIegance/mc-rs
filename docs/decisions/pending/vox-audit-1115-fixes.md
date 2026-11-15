# VOX audit 1115 fixes

- #1: not the reorder (a new world's spawn area is generated inside `mc_core::server::start_*`, before any `World` is ours). `Server` install then
  `World::vox_adopt_loaded(fresh_world)`: raw records that are not a newer format become records; on a NEW world the loaded villagers without a
  record are made jobless (`vox_jobless_spawn`). An existing world's recordless villager is left to the tick (keeps its family).
- #3: skip per village whose saved `last_day == day` (not a global `last_pass_day` restore), so a village that was not loaded earlier still gets its pass.
- #5: the Ledger is cleared in the daily pass when its chunk is loaded and the block is not the Ledger.
- #7: after a trade the server resends Offers + Price (no client change).
- #8: `DIM-1/mcrs_villages.dat`, `DIM1/mcrs_villages.dat` (written only when the dimension has villages or the file exists); titles flushed per dimension.
- #9: kills of ids no longer in the entity map are dropped in the daily pass (a guard out of the map during its own tick is not an issue: the pass runs in `vox_tick`).
- #10: Inspect throttled to one per 5 ticks per player (the answer is dropped).
- #11: `clear_covered` also runs on the morning time jump.
