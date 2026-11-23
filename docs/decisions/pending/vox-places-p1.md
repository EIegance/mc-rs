# VOX places P1 (branch vox-places-p1, spec `vox-places-spec:docs/extensions/villagers/PLACES.md` section 10, slice P1)

Builder decisions where the spec left room (none is a user number):

1. **Stall keeper stands on the stall's spot**, not beside it (spec section 4: "the stall cell's side"). The spot is a plain ground cell of the meeting area, not a block, so
   rule S0 (no seat on the anchor block or its floor) does not apply; keeping the cell means the hand-out range and the pictures stay as they were. The owner (prio Owner)
   evicts a gatherer standing on it, as the spec says for keeper seats.
2. **Village key = `plaza_key` of the bell** (one meeting area = one village's places), not the VOX village id.
3. **No `places.*` tuning keys in `VoxConfig`**: `TRIES` 64, `TTL` 100, `QUEUE_WAIT` 600 are consts in `places.rs`; the retry wait after `Full` is `plaza.mingle-ticks`
   (the old "ask again each mingle period"). Adding keys needs the config parser, docs and registry tests; left for the slice that needs a knob.
4. **The alpha-4 ring (`stand.rs` `vox_stand_ring`, `StandRt.cells/of`) stays** for the no-area fallback (`vox-village-work` off, or a bell with no open ground). Spec section 2
   moves it with P2 (`StandRt.cells/of` deleted there; the loiter shuffle of the alpha-4 gather depends on it). Its `unwrap_or(c)` full case (F2) is still the bell block there.
5. **Seats are held while the goal runs, not for the day** (bell-spread kept them all day): the goal's end (`vox_goal_stop`) releases the hold, a hold not refreshed for 100
   ticks (and a holder gone from the world) is free. The same villager asks again at its next pick and gets the first free seat of its centre's order (usually its old one).
6. **`Claim::Later`** (anchor missing / build budget spent) is answered as `PHASE_NONE` by the gather pick: the pick runs every 10 ticks, so it asks again at once.
7. `Plaza.slots` stays as the group record (`group`, `idx`); its `cell`/`none`/`epoch` and `held`/`plaza_seat` are gone. Stall extras are the four heart seats nearest the stall.
8. Rope kind has its seat list, claim, eviction and face but no caller yet (P3: ringer, Consul); `Station`, `Chest`, `Door`, `BedFoot`, `Play` are P2/P5.
9. `places_probe_positions` (tests) is an inert probe for the pictures: it only runs with an uncommitted marker file `crates/mc-core/.places_probe`.
10. Pictures (`U:/mcwt/reports/shots/vox-places-p1/`): in the probe world no villager walked to the bell chest at meal time (all stayed on their heart seats, phase 15 from 10100 to 11450,
    even with empty pockets), so the "meal" pictures show the same seats with the chest in view. The chest rush (F6) is P2's.
11. Known pre-existing failure seen in the world::vox run: `menace_tests::a_villager_in_an_infested_house_goes_to_the_nearest_safe_house_and_never_to_the_bell` (alarm false) also
    failed in the 2026-11-21 test logs; it does not touch the meeting area.
