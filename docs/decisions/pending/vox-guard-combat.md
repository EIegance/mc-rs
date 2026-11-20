# vox-guard-combat (playtest 0.7.17 items 17, 19-22): decisions the brief did not settle

Code: `crates/mc-core/src/world/vox/combat.rs` (consts, no settings); tests `combat_tests.rs`. Design: GUARDS-DESIGN.md section 10.

1. **Armour loop cause.** A guard's watch / alert was read from the vanilla village lookup (`ax.vil.village`, refreshed every 70-120 ticks, lost at
   32 + radius from the centre). Out of it the guard's list was empty, so it counted as a "new" guard (on duty by day, night watch, no alert): at the edge
   (posts, rounds, a chase) the wanted duty flipped with each lookup, and each flip is a 20-tick gear visit. Fix: the guard's own record by its post / bell
   (`vox_guard_rec`) plus a committed state: no gear change for 400 ticks after one (`GEAR_COMMIT`), never ungear with a target or under an alert; arming for
   an alert is always allowed.
2. **Detection** 24 + 10 x (level - 1) (24 / 34 / 44 / 54 / 64); vertical = range / 4 (6..16; vanilla 4 at 16). Off duty stays 10 (unarmed guards do not
   charge far monsters). Beyond 8 blocks a monster must be in sight to be picked; an unseen one is kept 60 ticks. The detection range is the follow range,
   hence the path range: searches of a guard above 32 blocks stop at 1500 expanded nodes (the deep hunt's budget rule).
3. **Share per monster** 2 melee + 1 archer x threat (witch, blaze 2, others 1). A full monster costs +1000 blocks in the choice (still taken when
   all are full). Near a villager (6 blocks) -8 blocks, near a child -12. A guard over the share hands over every 20 ticks when a free monster is in range
   and it is not within 3 blocks of its own; patrol followers keep the leader's assignment.
4. **Focus**: a guard striking a monster within 3 blocks ignores a second attacker's revenge until the first dies. A target the patrol leash drops is shunned
   100 ticks (it was re-picked every 3 ticks and dropped again: the flicker).
5. **Alert sides**: up to 4 attack cells per village (12-block merge); each guard picks the nearest + 12 blocks per guard already going, and keeps it.
6. **Doors**: single file only for guards; a door / gate cell within the next 3 path nodes is claimed; others stand still behind (max 80 ticks, then go as
   before). A higher rank takes the claim from a guard that has not reached the door (the patrol leader first).
7. **The patrol answers the alert** (was: it went on with its round, playtest 0.7.16 item 6). The siege test showed the cause of "villages fall to a few
   zombies": the night patrol out at the ring never came back. Under an alert the patrol leash and the leader's assignments are off.
8. The siege test keeps the entities ticking with no player (`idle_timeout` held at 0): vanilla stops after 1200 player-less ticks.
9. **Sides by the target choice, not only the alert cells**: a monster at the villagers that no guard fights is 16 blocks cheaper, and a guard whose
   target is shared peels off to it (checked every 20 ticks, not while striking): from the muster all 6 guards ran east before, now they split.
