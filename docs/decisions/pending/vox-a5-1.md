# vox-a5-1: guards fight back, watches and duty (alpha 5, A5-1)

Decisions made where ALPHA5 1.2 and the user's answers did not settle it (all behind `vox-village-work` + `vox-guards`, guard with a post only):

1. **The bug**: a guard had no revenge goal and ActiveMonster started slowly (the vanilla `FleeZombie` was already refused for guards in `villagers.rs`); `vox_ensure_guard` adds `TargetGoal::Revenge`
   (priority 1, no call-others) and slow ActiveMonster starts. `vox_ensure_guard` adds the revenge goal for every guard (also with the work switch off: it is a bug fix).
   A guard never retaliates against a player through it (`vox_bandit_may_target` already refuses).
2. **Gear is real items in the post's store** (`stores.rs`, key = the post position = `VoxVillager::job`). Seeded once, when a store is missing: at the hire (`vox_finalize_job`) or lazily at
   the first gear-up (old saves), with what `guard_gear(billeted, forge caps)` gave before, so a 0.7.13 guard keeps its tier. A guard that is off duty but wears gear at a dawn (old save) puts it into the store.
3. **Wear**: a night's duty wears each piece `gear.wear-night` (6 of 100) as real item damage, charged when the gear goes on at night; the hit wear (`gear.wear-hurt`) is NOT applied yet
   (no per-hit hook for villagers; left for A5-3 with the repair walk). A piece at full damage stays in the store until repaired (A5-3: smiths); until then a village without smiths
   slowly loses its guards' gear, which is the user's "smiths stay valuable".
4. **Rota**: `work::on_watch` over `VoxVillage::guard_watch` (runtime, sorted uuid hashes of the adult guards counted at the dawn pass). A guard hired after the dawn count is on duty until the next one.
   Night = tod 12000..23000 (muster start .. patrol end). A billeted/bedded guard is never wanted in the patrol sleep window (23500..5000). Night guards that are not on the night watch live the plain day.
5. **Alarm**: an off-duty guard whose post is within `duty.gear-range` of it gears up; farther ones fight unarmed. On duty stays on while the alarm rings.
6. **Day rounds**: on duty by day the guard walks to a waypoint (heart, or one of the village doors, outside side) re-chosen every `duty.round-ticks`; it reuses `PHASE_WORK` (target = waypoint), so no new phase beyond `PHASE_GEAR` (17, the gear visit).
7. **Unreachable post**: after `walk.giveup` the guard takes/leaves its gear where it stands (the store is a record).
8. **Off-duty range**: follow range 8 off duty, 16 on (set at the gear change and at the dawn); unarmed damage = `guard.unarmed-damage` + level - 1 + the rank bonus.
9. A guard's death drops its post's store (the gear set is lost with the guard). `barracks.rs` forge caps are unchanged (they still cap the seeded kit); the production side is A5-3.
10. `eval.rs`: with `vox-village-work` a guard counts as having worked (the rota is its work), so the off-duty two thirds do not fail the RoleBasic need.
