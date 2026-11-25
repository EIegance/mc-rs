# VOX places P5 (branch vox-places-p5-b): Field, Shore, Play as counted places

The branch name `vox-places-p5` was taken (a stale worktree holds a one-commit merge of p34); this work is on `vox-places-p5-b`, from origin/main (a4e4b897d).

1. **What moved.** `rt.field_claims` (farm.rs), the fishermen's spot reservation (`fish_taken`, fisher.rs) and `rt.kids.play` (kids_play.rs `PLAY_CAP`) are now one table, `PlacesRt::slots`
   (`places_slots.rs`), with the new kinds `Kind::Field`, `Kind::Shore`, `Kind::Play`. API: `place_slot_claim / _release / _release_at / _held / _slots_held_by_others`.
2. **Not seats.** PLACES.md section 4 lists Field and Shore as "the cell itself, cap 1". They are counted places, not seats of the seat service: no `vox_step_cell_ok` (a farmland cell
   is no standing cell), no `taken` grid entry, no `Hold` (a villager has ONE seat hold, and a farmer's field claim must not take the place of its bell seat or station seat; the goal
   tick refreshes any held seat of the farm goal with `_ => true`). The seat service's `place_ask` is untouched, so the 414 scenes and the town bench states keep their meaning.
3. **Identical behaviour kept:** field claim 400 ticks (`FIELD_TICKS`, farm's `CELL_TICKS`), owner renews, farmer holds one cell, G4 release at goal stop; a fishing spot is held while the
   fisherman is in the world (also while its goal is stopped, as `cur` did), released when its list is rebuilt, dropped (`fish_drop_spot`) or empty; play cap 8 per (anchor, hop), not
   released within the hop. Differences (deliberate, tiny): a child that asks twice in a hop counts once (the old count counted calls; the beat cache made it one call anyway); a farmer
   that claims a second cell lets the first go (it only ever had one at a time).
4. **Bench.** The spec's "section 8 bench row" (a 40-villager gather start vs bell-spread's `plaza_seat` scan) measures the seat service, already done in P1; P5 moves three maps and
   adds no seat work, so no bench row was added. `village_state_after_n_ticks_is_unchanged_by_the_perf_rewrites`: state hashes unchanged (no re-record needed) unless the preland says otherwise.
5. No COMPAT bump (runtime only, never saved), no setting.
6. **Screenshots** (`tools/scripts/voxplaces_shots.py`, world `voxplaces` in `tools/screens/build_world.py`, Vulkan, low power, via bgproc): POSED scenes (the scene renderer does not run
   the village simulation): three farmers on three field cells, three fishermen on three shore spots, eight children at one play place and a ninth wandering. The simulation
   behaviour itself is asserted by `places_p5_tests.rs` and the farm / fisher / kids tests. PNGs: `D:/mc-offload/scratch/agent-a66c6b12be37ebfe9/shots/places_p5_{field,shore,play}_vulkan.png`.
