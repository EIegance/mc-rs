# VOX alpha 1 integration (branch worktree-agent-a1b12bf1c0897fe75)

- **COMPAT 30.** Main was 28; the WP-D branch had 29; the wall-snap branch also takes 29, so VOX takes 30 (channel, blocks 206-217, metadata 17).
- **`VillagerState.vox` is `Option<Arc<VoxVillager>>`** (WP-C's shape; WP-A / WP-D code adapted). Build values through `world::vox::share` (clippy `arc_with_non_send_sync`).
- **Mourning clock = world ticks everywhere** (WP-A's functions had days). A guard's death is WP-A's half entry (`guard: true`, 3 days); "on patrol" is approximated by "the dead villager was a guard".
- **Two happiness formulas exist** (WP-A `vox_ext::happiness::HappyInput`, WP-C `world::vox::rules::HappyIn`); the dawn job uses WP-C's. WP-A's is kept for its tests; merge later.
- **WP-A offers are rolled at the dawn cycle** by `vox_reroll_offers` from `eval.rs` (trading professions only); cycle = `cycle_of(World.time / 24000)`, never `day_time`.
- **Dawn judge** triggers on `eval_day != day` so `/time set` back does not freeze levels (a repeated `/time set` can re-judge a day: accepted for alpha).
- **Master off: the `Vox` NBT compound is not loaded** (so no metadata 17, no guard look, no zombie flee change). Cost: a villager saved while off loses its VOX state; the plan's "keep it raw" is not done.
- Village record lookup in trading and the Needs panel is the centre match of `vox_village_at` (ids are not arena indices).
- Not done from the review: #7 (WORKED flag at every dawn), #11 (three crosses for a missing bed), #12 (guard morale on days it may not patrol), #13 (save per dimension).
- Review #10 (summoned villagers have no family limit) NOT done: the test the_family_limit_and_the_free_villager fixes the vanilla family limit for a villager first seen; testers summon with a spawn-egg profession instead.
