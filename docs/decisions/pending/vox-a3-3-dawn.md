# VOX A3-3 Dawn and performance (builder, 2026-11-14)

Files: `world/vox/{eval,scan,village_data}.rs` (+ `dawn_tests.rs`, `dawn_bench.rs`), one field `rt.dawn` in `vox_ext/mod.rs`. `barracks.rs` and `gear.rs`
needed no change: the village pass now simply runs first (L4).

Decisions the audit text left open:
- **Walk root and seeds.** The village walk floods from the standable cells within 3 blocks of the village's bell (the village centre when it has no bell;
  1.6.4 villages have none until A3-1). Walkable areas touching the seeds are numbered; a villager looks up its bed cell (exact area) and checks its bell /
  job cell box (`near`: 1 horizontal, 2 vertical) against that area. A bed the walk did not reach (sealed room, area behind the cap) or a villager of a village
  without a record falls back to its own per-villager flood (`vox_walk`, unchanged answer). `vox_walk` is also the test reference.
- **Cap.** Walk area cap 12288 cells (4x a villager's 3072); a lookup reports `capped` when the area has >= 3072 cells, as the per-villager flood would.
- **Budget.** `vox_block` counts every read (`rt.dawn.reads`); the dawn bills its own reads per tick (`spent`). A villager's dawn starts only while
  `spent < dawn.read-budget`; the village walk is built in slices of the remaining budget; the villager waits (retries each tick) until its village's walk is
  done. One evaluation may overshoot the budget (it cannot be split). `id % 100` is gone; `tod >= 40` stays.
- **L4.** The village pass (happiness, barracks, billets, forge caps, ...) now runs from tod 40 (was 150) and a villager's dawn waits for `last_pass_day == day`
  (not past tod 1000). Happiness is computed from yesterday's reports (needs, levels); a villager never judged yet is left out of the needs average so the first
  day of a new village is not read as "every need unmet".
- **L7.** The pass drops expired `rt.show` entries and `rt.assign` entries whose member or target is gone. `cleric_cd`, `alarm`, `titles` were already pruned.
  `show_step` keys (funeral stamps) are kept: they carry state across days.
- **Re-roll show.** After `vox_reroll_offers` a trading villager sends status 14 and `mob.villager.yes` (volume of the villager, pitch 1.0, no Random draw)
  when a player is within 32 blocks.
- The dawn walks are dropped at tod 3000 (`vox_tick`).
