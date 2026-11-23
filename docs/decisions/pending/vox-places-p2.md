# VOX places P2 (branch vox-places-p2, on vox-places-p1 + vox-bell-spread; spec `vox-places-spec:docs/extensions/villagers/PLACES.md` section 10, slice P2)

Single-use places and the overflow rule. Builder decisions where the spec left room (none is a user number):

1. **Where claims are made.** The chest and the ring (gather with no area) claim in the *pick* (a full place is then `PHASE_NONE` / the next pick of the chain, `larder` wrapper in
   `vox_override_pick`, `vox_meet_pick`). Station, door, bed foot, spot and the beat's seats claim in `vox_goto`, which now answers `Option<cell>`: `None` (full, or the anchor is not
   built yet this tick) means the goal does not start (`vox_goal_can_start`) or ends (`vox_goal_continue`), so the villager keeps its own day; a beat that found its place full is
   killed (`beat_kill`). Nothing ever walks to the anchor block.
2. **New kinds** (internal, no setting, no save): `Ring` (the alpha-4 ring of a bell with no meeting area: `stand::ring_order`, even cells only, nearest the walker first),
   `Spot` (one exact cell of a beat: play, dusk watch; falls back to `Station` beside it). Seats carry a `bias` and `Ask::near` tries them nearest to the walker first (stations,
   the ring), so the old "nearest side first" picture is kept. A bell sitter (K_SIT) and other exact-cell beats take their own cell (`Spot`) first, then a cell beside it.
3. **Chest.** Seats = up to four sides, `cap` 2 users (`CHEST_USERS`), 3 waiting cells 2..=3 blocks out on the bell's side, two apart (`QUEUE_LEN`). The deposit/eat now takes
   `CHEST_DWELL` = 30 ticks at the seat (it was instant on arrival, so no seat was ever held long enough to matter); a queued villager stands on its cell and faces the chest. A queue
   wait of `QUEUE_WAIT` = 600 gives up with the `OTHER` unreach kind (the chest pick leaves it alone for 2400 ticks; the meal then happens wherever it stands as before).
   Deliveries to a chest or a station block claim a seat the same way (full: the carrier waits where it stands until `deliver.give-up`).
4. **Station.** Every standable cell within two blocks (tiers as `beside_order`), the owner (work, claim, gear: `Prio::Owner`) takes the place of a visitor only when every cell is
   taken. A station with no standable cell (a walled-in block) is simply never started (no unreach flag; the claim backs off `plaza.mingle-ticks`).
5. **Door.** One user + one waiting cell (not in front of the doorway). Own door (K_DOOR) and a friend's doorstep (K_VISIT) are two anchors (the two cells).
6. **Bed foot.** Children only (K_BED, K_SHELTER at the family bed): the cell past the foot and its two sides, 2 at most. The sleeper's lying position is unchanged. Adults at their own bed
   (K_SHELTER) and the bed phase of an adult keep the plain behaviour (a station claim / `vox_approach`).
7. **F2 fallbacks removed.** `beat_area_spot` (`.or(Some(spot))`) and `beat_play_spot` (`unwrap_or(spot)`) now scan every cell round the spot from a hash start and answer `None` /
   `DEAD` when none is standable. `StandRt.cells/of`, `vox_stand_*` deleted; `stand.rs` keeps the giving way, the orders and the bell-floor cache. `vox_aside_cell` asks
   `place_cell_free` (every village's table).
8. **Village key** for the places of a villager without a bell: `i32::MIN` (one shared table; anchors are keyed by cell, so it only shares the occupancy grid). Small anchors carry
   their own build day (rebuilt at the first claim of a new day); the heart/stalls still wait for the dawn install.
9. `full_until` is per (villager, anchor) now (a full chest must not block the villager's next station claim).
10. Not done (P3-P5): shows on seats, attendance rules, triggered moves, field/fisher/play adapters (`Play` stays the exact-cell `Spot` for now).
11. **Tests changed on purpose.** `town_bench` state hash (day state and night-raid state) re-recorded. `vox_h2_an_l5_armorer_delivers_three_pieces...` accepts 2 pieces for level 5: the third
    walk needs the last minutes of the smith's window and the walk home from the post is path-chaotic (a different post seat, the kiln claim); level 1 and the walk count stay exact.
    Beat arrival is now at the own seat (within 1.5 blocks), a walker stuck short of it within the old 3 blocks stands where it is after 100 idle ticks.
12. **Known soft spot (from P1):** the gather pick claims a heart seat as a side effect even when a later step of the pick overrides it (beats, home walk), so such a villager holds a
    phantom heart seat up to `TTL` ticks; the goal tick re-claims its own place every 20 ticks (`mine` check in `vox_goal_tick`). A claim-on-commit for the plaza is P4 material.
13. Pictures: `U:/mcwt/reports/shots/vox-places-p2/` (meal at the chest, 20 villagers, hung bell in a lane): 5 of 20 go to the chest (2 seats + 3 waiting cells), the rest keep the plaza meal.
