# vox-fight-polish: the fight bench back to (or past) the pre-rebuild baseline (overhaul only; off = vanilla)

Branch vox-fight-polish on origin/main 91c53bba2 (rb1 + rb23 landed). Numbers: `COMBAT-BENCH.md` "After vox-fight-polish". Each part has a test-only A/B bit
(`combat.rs` `ab`: RECEIVE 8, STRAFE 16, SHAKE 32, HOLD 64, AIR 128, RANGE 512, DOORWAY 2048; `FIGHT_AB=<mask>` on `voxfight_bench_table`; `FIGHT_BENCH=3`
prints per-seed lines, `FIGHT_HIT` / `FIGHT_FAC` / `FIGHT_PICK` / `FIGHT_FROM` / `FIGHT_FINE` add trace detail).

1. **Receive the killing blow** (`tactics.rs` `Receive` intent): a guard alone with a melee monster that walks at it and that its next blow kills stands
   and lets it walk into reach. Equal reach and equal 20-tick blows make every exchange a trade; whoever closes the last gap is struck first, and the killing
   blow then leaves the monster none. A1 dmg/k 6.5 -> 4.3, A9 6.5 -> 5.2. A hold on every exchange was tried: kills 20-40 % slower (A1 clear 122, A5, A9 out
   of band); in a crowd (another monster within 5) no hold (A2 lost a kill).
2. **Strafe** (`vox_strafe`, hook after the movement control in `mobs.rs`): a step out of a creeper's way and an archer's walk with its creeper within 8
   face the creeper (sideways / backwards walk; rb1 decision 5). A7 fac% 6 -> 0.
3. **Shake off a hunting creeper** (`menace.rs` `KEEP_HUNTED` 18): a guard with no target and no bow kit backs off a creeper that hunts it past the
   creeper's follow range (16), then holds out there (`Fight::shake`). A6 path 1443 -> 766. Before, it kept 6.5 ahead and walked laps.
4. **Hold out of a ledge skeleton's range** (`vantage.rs` `vox_cover_hold`, review slice 4's "hold between it and the villagers"): a swordsman with an
   unreachable skeleton and no bow guard on its board stands 17 blocks from it on its way to the village centre, not in cover in its range. A8c idle 4286 -> 0.
   With a bow guard on the board the old near cover stays (the archer kills it; A8a/b).
5. **No path verdict off the ground** (AIR): vanilla finds no path for a mob in the air; a knocked-back guard (and every guard on its spawn tick) noted
   `unreach` and the board then moved guards. The keep's re-search and the revenge check also wait for the ground.
6. **The board's detection range from the record** (RANGE): the board read `follow_range()`, still vanilla 16 on a fresh guard's first board, and sent
   A4's guards to the near side first (3 switches a seed). A4 sw 12 -> 2, uncov 139 -> 120; A11 sw 21 -> 6; A3 sw 10 -> 0.
7. **A doorway with a guard in it is taken** (DOORWAY): a guard fighting in a doorway holds no claim (it is not walking); the next one waited for nobody
   (A10 jam 4 with 5.). The next guard waits (`DOOR_WAIT_MAX` still caps it).

Post-land review fixes (`U:/mcwt/reports/review-combat-rebuild-1124.md`; tests `fight_polish_tests.rs`, `board.rs` review_1124_*):
#1 the pick's board refresh only for a guard the build takes in (on duty/fighting, no patrol, no follower, no warden), once a scan period (counter `refreshes`);
#2 the review's option (b), not (a): the user rule pulls the nearest bow guard at any distance, so the pick takes an assigned bow-need threat beyond the
guard's range without a path search (vantage walk) and `track_should_continue` keeps a board-assigned target past the follow range; #3 no villager blow on
a creeper (`vox_villager_try_damage`); #4 a target-less guard whose schedule goal does not run steps out of a lit fuse (`vox_fuse_step_out`, villager hooks);
#5 the handover goes only to an assigned threat the pick would take (not unreach-tried and unseen); #6 boards cleared when the scan stops, a board older
than a scan period is none, no refresh with the scan off; #7 a swordsman keeps a target another guard's search called bow-only unless its own failed.
Not done: review #8-#10 (low).

Tried and dropped: a "coming" rule (monsters just past the leash on the board): no effect once 6. was in.
Still worse than the pre-rebuild table: A3 dmg/k 5.6 -> 6.2; A4 idle 3 -> 39; A5 dmg/k 5.6 -> 6.0; A7 idle 30 -> 66 (the shake hold); A8b idle 1517 -> 2005
(the swordsman's near cover); A11 clear 210 (rb23b) -> 227 (fight-3: 253). Not attributed further.
Bands tightened (bench test): A1 clear 95 dmg/k 5.5; A3 sw 6; A4 clear 290 uncov 160 sw 6; A6 path 1000; A7 fac% 3 (new); A8a clear 400; A8c idle 100;
A10 idle 30; A11 sw 10 (new). None loosened.
