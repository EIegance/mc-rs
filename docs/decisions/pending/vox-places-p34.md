# VOX places P3 + P4 (branch vox-places-p34, on P1 + P2; spec `vox-places-spec:docs/extensions/villagers/PLACES.md` section 10)

Shows on seats and attendance by need. Builder decisions where the spec left room (none is a user number):

1. **Where the show's seat is claimed.** In `vox_goto` for `PHASE_EVENT` (`events.rs` `vox_event_goto`), so every caller (events pick, Consul, garrison, moments, children's puddles)
   gets it. Only when the target is the villager's own bell; a refuge house, a home, a post stay plain walks. A full heart is `None`: the goal does not start, the villager keeps its day.
   The goal's `goto` is the seat; arrival is within 1 block of it (the old walk stopped at 5 blocks of the bell's floor and kept `nav.path`).
2. **Roles.** Ringer (alarm + the ringer's bed) and the Consul on his errand (alarm, or no show running) take the `Rope` seat (Prio Role, one at a time). The garrison (any guard at an alarm)
   takes outer heart seats (`Ask::outer`: the seat list backwards, the hold looks `Outward`). The wedding pair takes the new `Front` anchor: the heart seat nearest the bell's floor and the heart
   seat nearest to that one, each looking at the other; Prio Role evicts a gatherer standing there. Everyone else: a heart seat of its gather group (hash of the uuid when it has no slot).
   The officiant (cleric/Consul at a wedding) is a plain guest facing its nearest neighbour, not specially placed. No area (vox-village-work off): the alpha-4 `Ring`.
3. **Faces.** Funeral, ringer, rope: the bell. Wedding pair: each other. Garrison: outward. The rest: nearest villager (`place_face`), refreshed every 40 ticks in the goal's `crop` scratch.
4. **Promotion's muster (`PHASE_MUSTER`) is NOT moved** to seats (it is the patrols' group walk behind a Centurion, `patrols.rs`); left for a later slice.
5. **Attendance (`attend.rs`).** Away: hurt (below half health, runtime flag `HURT_NOW` = 1<<16, set every 20 ticks in `eval.rs`, never saved) -> goes home (`PHASE_EVENT` to its bed);
   guard on duty -> busy; for gather and non-funeral shows also goods in hand (`v.to`), a farmer whose list of today has fields and whose rest is over, a fisherman reeling/landing.
   Busy -> the Work pick (a busy farmer keeps farming). Funeral: everyone but guards on duty and the hurt. **Deviations:** (a) the meal only has the hurt/guard rules (a villager that
   works through the meal would never get `ATE`); (b) rule 5 (pocket food, chest out of reach) is not implemented for the same reason; (c) "sick" has no state in this code base, only hurt;
   (d) a mason on its scaffold and a carrier are picked by their own overrides before any gathering (already true).
6. **70-90 % default.** Not a number in the code: it falls out of the rules. The test `ordinary_village_70_to_90_percent_present` scripts 3 busy farmers, 1 guard on duty and 1 hurt of 20 adults
   (15 of 20 = 75 %) and asserts 14..=18. A builder default, not a user number.
7. **Triggered moves (F7).** The 600-tick wave was already gone with P1 (seats are held while the goal runs). `place_step`: a villager on a heart seat with nobody within 4 blocks steps ONE seat
   counter-clockwise round its centre (within ~70 degrees and 3 blocks of the same radius, so the way never passes within 2 blocks of the bell), at most once per `plaza.mingle-ticks`, the
   moment `(time + uuid hash) % mingle < 40` (offset over the whole period). The plaza goal changes its own target/goto (no goal restart, one path search). The stall hand-out trigger is not done
   (food roles keep their stall seat).
8. No COMPAT bump (runtime only: no block, item, packet or save change; `HURT_NOW` is masked on load).
