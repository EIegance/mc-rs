# vox-a5-5: farmers tend fields like 1.14, butchers keep visible pens (alpha 5, A5-5)

All behind `vox-village-work` (`cfg.parts.work`; off = the alpha-2 sampler and the instant cull, byte for byte). Choices the spec did not settle:

1. **Field phase = `PHASE_FARM`, picked in the work window** (`schedule.rs` Work arm: `(Farmer, job) if parts.work && vox_farm_wanted`). Target = the composter, so the pick stays
   stable; the farmer's own tick walks to cells. `PHASE_WORK` at the composter is the rest between rounds (`REST_TICKS` 600, a const: no new key) and where A5-3's
   `vox_work_produce` stores the harvest. The alpha-2 `vox_farm_tick` returns at once with the switch on (it walked away from the 4-block work reach and back).
2. **List built lazily once a day in the goal's first tick** (not at the dawn slot, so the dawn read budget is untouched; `farm_block` is an uncounted read). The A5-0 dawn stub
   `vox_fields_dawn` is gone (nothing called it). Dead farmers' entries are pruned when the table passes 256.
3. **Pass / compost**: a pass = every listed cell looked at in a row with nothing to do. Then the farmer walks to the composter, puts the wheat seeds above `farm.keep-seeds`
   in the fill (chance `farm.compost-chance`; carrots and potatoes are food, never composted), at 8 one bone meal goes to the store, and it rests. Bone meal use: level >= 3, store stock, one
   per action, the world's `bone_meal_use_on` (the world Random, not the villager's; event 2005).
4. **Wheat always leaves one seed** (`extra.max(1)`) so a seedless farmer replants; carrots and potatoes replant from their yield.
5. **Visible cull**: a player within `beats.player-range` -> the victim goes into `VoxRuntime.cull` (butcher -> animal), the butcher walks to it, swings, `mob_deal_damage` 1000 with
   `loot = None` on the victim (no drops, normal hurt and death). Meat (cooked, as before) goes to the pocket; A5-3 carries it to the store. No player: today's instant removal.
   Gives up after 900 goal ticks (the animal lives), or when the victim is gone.
6. **Keeper's feed**: with an audience the keeper holds wheat (cows, sheep), a carrot (pigs) or seeds (chickens) on its way (`VillagerState.vox_feed` keeps `tick_held` off the hand;
   `vox_goal_stop` clears it, the show then empties the hand).
7. **Not done / for INTEG**: the production loss of the missing essential links (A5-3's `vox_prod_loss` / `thin`) is not applied to the harvest, A5-3 is a separate branch: at INTEG
   thin `n` of the harvest in `vox_farm_act` (`Work::Harvest`) by `self.vox_prod_loss(job)`. A farmer that cannot walk to a cell drops it from today's list.
