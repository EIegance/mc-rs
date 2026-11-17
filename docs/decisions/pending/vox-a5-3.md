# vox-a5-3: workstation stores and deliveries (alpha 5, A5-3)

All behind `vox-village-work` (off = the alpha-2 food and gear paths, untouched). Choices where ALPHA5 1.3 / the user's answers did not settle it:

1. **Gear chain**: the smith makes new pieces into its OWN store (kiln / grindstone) at tier = the village forge cap (`forge_armour` / `forge_weapon`, the best smith's cap, not the
   individual smith's forge), `smith.pieces` per work day by level, as many as guard posts lack (the most under-geared guard's missing slots first, then upgrades to the cap, then a
   worn piece). The target is re-derived at the walk (not saved); only `Carry` + `To` are. One delivery walk per smith per work day (`DELIVERED`); a spare piece waits for the next day or a porter.
2. **Repair = a swap**: a smith delivers a healthy piece; the post's worse piece of that slot comes out; a worn one (condition < `gear.repair-below`) goes back to a smith's store of that trade
   (first by position) and is repaired `gear.repair-per-day` a work day there; a sound lower tier is melted. A worn piece with no spare in the smith's store waits: the smith also makes a
   fresh piece for a worn post piece (need "replace"), so the cycle starts by itself.
3. **`Store::fill` of a guard post = pieces the guard wears now** (set by gear-up / gear-down), so a guard on duty with the set out of the store is not "under-geared". Saved as `Fill`.
4. **Food**: producers move food beyond their own keep (ration + breed spare + breed cost, as the alpha-2 deposit) from the pocket into the station store, only when the village has a larder
   chest (else the pocket as before: a village without a chest must not starve into a store). A food producer with >= 10 points in its store takes one load (16 items) a day to the chest.
   A producer's own meal eats from its store first. Farmers' harvest is not slowed yet (A5-5 rewrites the field tick; `World::vox_prod_loss` is ready for it).
5. **Essential links** (village dawn, `prod_loss`): Food missing = no farmer / butcher / fisherman, or half of the judged adults unfed (40 %); no guards 20 %; no mason 3 %; `essentials.other-loss`
   is not applied (no other profession is a production link). The loss thins each unit of a day's work by a hash (no Random draw): fisherman's catch, smith's repair and pieces.
6. **Porters**: at the dawn the village lists up to `porter.max-per-village` unemployed adults (sorted hash; nitwits never). A porter looks in the second half of the work window, walks to a station
   with something to hand on, picks it up and carries it (smith piece to a post, food to the chest). One walk a day.
7. **Hit wear**: `World::vox_guard_hit_wear` (one branch in `living_hurt`, `fresh` blows of villagers): `gear.wear-hurt` points on each worn armour piece (the sword wears when it strikes: not done).
8. A carried piece of gear is shown in the carrier's hand (`show.rs` `tick_held`); food carries show nothing.
9. Not done: the V3 -> V4 migration is A5-1's lazy seed; a broken station loses its items (A5-0); no Stores network message (A5-7).
