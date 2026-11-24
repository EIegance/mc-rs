# Guard combat bench (combat rebuild, slice 0)

The fight scenes of `vox-combat-review.md` section 6, as tests: `crates/mc-core/src/world/vox/fight_bench_tests.rs`. Each scene runs seeds
1-5 on the flat village arena at night (tick 13000), the seeds move only the spawn cells, and the whole bench takes under a second in
release. Every scene is a test of its own (`voxfight_a1_...` .. `voxfight_a11_...`) that asserts its bands in the normal test run;
`voxfight_bench_is_deterministic` checks that a scene gives the same numbers twice.

Table (prints as the test's failure):
`python -I tools/scripts/remote.py test --summary -- --profile release -p mc-core -k voxfight_bench_table --env FIGHT_BENCH=1`
(`FIGHT_BENCH=2` adds a trace of seed `FIGHT_SEED` per scene: every 100 ticks, each guard's cell, health, `*` = has a target).

## Rules

- A band bounds only the worse side of a number. A slice lands only when no band gets worse; a band that has to move changes in the same
  commit, with the reason. Improvements tighten the band in the slice that makes them.
- User decisions are bands in every scene: no sword hit on a creeper and no guard without a kit targeting one (`swC`, `swCt` = 0; creepers
  only for guards with a fletcher bow, 2026-11-21); on a lit fuse every guard steps out (A6 / A7 `blast` = 0); a guard with a
  fletcher-supplied bow (a bow and arrows in its post's store) counts as an archer (asserted in A7 and A8a).

## Columns

`kills` monsters killed / spawned (5 seeds); `clr` seeds where every monster was killed or blew up; `clear` mean ticks to that (the limit
when not); `kill` mean ticks until every monster but the creepers is dead; `vd` / `gd` villagers / guards dead; `dmg/k` health the guards
lost per kill; `up%` sword hits x 20 / guard-ticks with a monster within 3.5 blocks (strike uptime; above 100 when a fight is short, as
the knock-back of a hit ends the contact); `path/k` blocks the guards walked per kill (the total when nothing was killed); `sw` target
switches; `idle` guard-ticks still for 40 ticks with a monster within 16 blocks and none within 3.5, not drawing a bow; `fac%` share of
guard-ticks with a target within 8 blocks and the head more than 60 degrees off it; `blast` guards within 6 blocks of a creeper as it blew
/ creepers that blew; `uncov` ticks a monster within 6 blocks of a villager had no guard within 8 blocks of it; `pas` siege mobs never
aimed at a villager or a guard before they were hurt (A11 only); `jam` ticks with two guards in the house's door cell.

## Baseline (2026-11-23: vox-guard-tactics dca09e745 + main 0a238c492, branch vox-fight-bench)

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam known-bad
A1   1 guard, 1 zombie             5/5  5/5    88    88  0  0   5.2  151    9.9   0     0    4  0/0    0    0     0  0    0
A2   1 guard, crowd of 5           7/25 0/5  1200  1200  0  5  18.5   54   28.2   7     0   11  0/0    0    0     0  0    0 P19-V1
A3   4 guards, 8 zombies one side 40/40 5/5   252   252  0  1   6.9   67   20.6  20    10    3  0/0    0    0     0  0    0 P19-V1
A4   3+3 zombies, folk far side   30/30 5/5   270   270  0  0   4.4   77   33.4  12     4    3  0/0    0    0   437  0    0
A5   zombie + idle creeper 5 off   5/10 0/5   600   112  0  0   6.0  118   88.7   0   533   35  0/0    0    0     0  0    0 P19-V5
A6   creeper hunts, no archer      0/5  2/5  1009     0  0  0   0.0    0 1200.9   0    28    0  0/2    0    0     0  0    0 P19-V2
A7   creeper hunts, 1 archer       5/5  5/5   201     0  0  0   0.0    0   64.1   0    30   34  0/0    0    0     0  0    0
A8a  ledge skeleton, archer near   5/5  5/5   501   501  0  0   0.0    0   20.7   0  1389    0  0/0    0    0     0  0    0
A8b  ledge skeleton, archer away   5/5  5/5  1128  1128  0  0   0.0    0   90.1   0  3925    0  0/0    0    0     0  0    0 P19-V3
A8c  ledge skeleton, no archer     0/5  0/5  1200  1200  0  0   0.0    0  125.7   0  4286    0  0/0    0    0     0  0    0 P19-V3
A9   hit from behind              10/10 5/5   142   142  0  0   6.3   94    9.6   5     4   11  0/0    0    0     0  0    0 item 26
A10  6 guards, door, zombie in     5/5  5/5    88    88  0  0   3.9   58   33.2   0    71    1  0/0    0    0     0  0    0
A11  siege: spiders+witch         30/30 5/5   256   256  0  0   2.5   77   27.2   9    23    2  0/0    0    0     0 14    0 P19-V4
```

## Known bad today, and what the rebuild aims at

| Scene | Today | Aim |
|---|---|---|
| A2 (P19-V1) | the guard dies in every seed after 7 kills of 25; 7 switches | kills >= 10, guard alive in some seeds, `up%` above 60 |
| A3 (P19-V1) | 20 switches for 40 kills, one guard dead | switches <= 1 per 2 kills, no guard dead |
| A5 (P19-V5) | the zombie takes 112 ticks against A1's 88; 9 x A1's walk; 35 % facing away | A1's numbers (`kill` <= 95, `path/k` <= 15) |
| A6 (P19-V2) | one guard runs 1 200 blocks in 5 seeds (a lap of the village per seed) | holds 4-6 blocks off, far less walk, `blast` 0 |
| A8b (P19-V3) | the archer away comes only after ~800 ticks; 3 925 idle guard-ticks | the board pulls the archer: `clear` under 700 |
| A8c (P19-V3) | nothing can reach the skeleton; the swordsman stands in cover | a hold between it and the villagers with a timeout (slice 4) |
| A9 (item 26) | 5 switches in 5 seeds, 11 % facing away | the guard kills the one behind first (`Contact` rule), fewer switches |
| A11 (P19-V4) | 14 of the 15 spiders and witches never go for the village | 0 (siege focus for every kind: `vox-guard-fight-3`) |

A4: 437 ticks (over 5 seeds) with a zombie at the villagers and no guard near: the arrival-time assignment (slice 3) aims at under 100.

## After vox-guard-fight-3 (2026-11-23; `docs/decisions/pending/vox-guard-fight-3.md`)

The `pas` column now also counts a spider (old AI) aiming through its walk target (it only read the attack target: every siege spider
counted as passive whatever it did).

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam
A1   1 guard, 1 zombie             5/5  5/5    88    88  0  0   5.2  151    9.9   0     0    4  0/0    0    0     0  0    0
A2   1 guard, crowd of 5           8/25 0/5  1200  1200  0  5  16.2   87   21.0   7     0    7  0/0    0    0     0  0    0
A3   4 guards, 8 zombies one side 40/40 5/5   213   213  0  0   5.6   81   17.5  17    23    4  0/0    0    0     0  0    0
A4   3+3 zombies, folk far side   30/30 5/5   276   276  0  0   4.8   73   33.9  11     3    3  0/0    0    0   437  0    0
A5   zombie + idle creeper 5 off   5/10 0/5   600    69  0  0   5.6  107   92.6   0   746    0  0/0    0    0     0  0    0
A6   creeper hunts, no archer      0/5  0/5  1200     0  0  0   0.0    0 1313.6   0   327    0  0/0    0    0     0  0    0
A7   creeper hunts, 1 archer       5/5  5/5   192     0  0  0   0.0  444   51.6   0    30    2  0/0    0    0     0  0    0
A8a  ledge skeleton, archer near   5/5  5/5   501   501  0  0   0.0    0   20.7   0  1389    0  0/0    0    0     0  0    0
A8b  ledge skeleton, archer away   5/5  5/5   602   602  0  0   0.0    0   44.6   0  1517    0  0/0    0    0     0  0    0
A8c  ledge skeleton, no archer     0/5  0/5  1200  1200  0  0   0.0    0  125.7   0  4286    0  0/0    0    0     0  0    0
A9   hit from behind              10/10 5/5   131   131  0  0   5.6  121    9.5   5     0    5  0/0    0    0     0  0    0
A10  6 guards, door, zombie in     5/5  5/5    88    88  0  0   4.3   56   33.1   0    71    2  0/0    0    0     0  0    0
A11  siege: spiders+witch         30/30 5/5   253   253  0  0   4.3   77   24.5  14     7    3  0/0    0    0     0  1    0
```

Better: A2 dmg/k 18.5 -> 16.2, up% 54 -> 87, path/k 28 -> 21; A3 clear 252 -> 213, no guard dead (1), sw 20 -> 17; A5 kill 112 -> 69, facing
35 -> 0 %; A6 no creeper blows (2 blew); A8b clear 1128 -> 602 (the bow guard takes a target no swordsman reaches at any distance it sees); A9
clear 142 -> 131; A11 pas 14 -> 1. Not better: A2 the lone guard still dies (8 of 25 kills); A4 uncov (board, slice 3); A5 path/k 89 -> 93 and
A6 1201 -> 1314 (with no bow nobody may fight the creeper: a guard keeps 6.5 blocks from it, and one it hunts walks laps); A8c (no bow).
Bands tightened: A2 kills >= 6; A3 clear <= 270, gd = 0, sw <= 22; A5 kill <= 90, fac% <= 10; A6 booms = 0; A7 clear <= 240; A8b kills = 5,
clear <= 760; A9 clear <= 165; A11 pas <= 2.

## After vox-fight-rb1 (2026-11-23; combat rebuild slice 1, `docs/decisions/pending/vox-fight-rb1.md`)

New column `sch`: guard-ticks with a monster as target while the schedule goal ran (the fight record owns a fighting guard: band 0 in every scene). Before
(the vox-guard-fight-3 tip 9af4a857d, the table above) it was 25 / 41 / 251 / 248 / 15 / 0 / 25 / - / 40 / - / 38 / 150 / - in A1..A11: the schedule ran beside
the attack goal for a few ticks at each start of it, and three things leaned on that by accident (an A/B with the yield off on one thread gave the old numbers
exactly): the far archer's walk to a line of sight (A8b), the door queue's order (A10: the stall let the first guard pass) and a fighting patrol leader's
hand-out (siege switches). Each got a fix of its own: the Vantage intent holds (from a cell without a line the archer searches again, up to 2 times a fight,
instead of chasing under the ledge), a guard 1 block nearer a door than its claimer takes the claim, and a fighting patrol leader goes on handing out targets.

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch
A1   1 guard, 1 zombie             5/5  5/5    83    83  0  0   6.5  149   10.3   0     0    4  0/0    0    0     0  0    0   0
A2   1 guard, crowd of 5           9/25 0/5  1200  1200  0  5  14.4   81   21.5   6     0    9  0/0    0    0     0  0    0   0
A3   4 guards, 8 zombies one side 40/40 5/5   219   219  0  0   5.5   78   18.7  15    15    3  0/0    0    0     0  0    0   0
A4   3+3 zombies, folk far side   30/30 5/5   270   270  0  0   4.8   82   34.9  12     9    3  0/0    0    0   525  0    0   0
A5   zombie + idle creeper 5 off   5/10 0/5   600    69  0  0   5.6  112   15.6   0  2356    0  0/0    0    0     0  0    0   0
A6   creeper hunts, no archer      0/5  0/5  1200     0  0  0   0.0    0 1443.2   0    66    0  0/0    0    0     0  0    0   0
A7   creeper hunts, 1 archer       5/5  5/5   188     0  0  0   0.0  714   63.0   0    30    6  0/0    0    0     0  0    0   0
A8a  ledge skeleton, archer near   5/5  5/5   428   428  0  0   0.0    0   20.4   0  1024    0  0/0    0    0     0  0    0   0
A8b  ledge skeleton, archer away   5/5  5/5   604   604  0  0   0.0    0   44.3   0  1527    0  0/0    0    0     0  0    0   0
A8c  ledge skeleton, no archer     0/5  0/5  1200  1200  0  0   0.0    0  125.7   0  4286    0  0/0    0    0     0  0    0   0
A9   hit from behind              10/10 5/5   137   137  0  0   6.5  108    9.9   5     0    5  0/0    0    0     0  0    0   0
A10  6 guards, door, zombie in     5/5  5/5    74    74  0  0   5.2  110   35.8   0    48    0  0/0    0    0     0  0    0   0
A11  siege: spiders+witch         30/30 5/5   273   273  0  0   4.3   80   28.0  11    18    4  0/0    0    0     0  1    0   0
```

Better: A10 clear 88 -> 74, idle 71 -> 48; A5 path/k 92.6 -> 15.6 (a guard with no target that stepped out of an idle creeper's range stays out facing it
instead of walking its round back in; its `idle` 746 -> 2356 is that hold); A8a clear 501 -> 428, idle 1389 -> 1024; A2 kills 8 -> 9, dmg/k 16.2 -> 14.4; A3 sw
17 -> 15, idle 23 -> 15; A6 idle 327 -> 66; A1 clear 88 -> 83; `sch` 0 everywhere. Same: A8b 602 -> 604. Still worse, within their bands: A4 uncov 437 -> 525,
A11 clear 253 -> 273, A6 path/k 1314 -> 1443 (the hunted guard's laps, slice 5), A1 dmg/k 5.2 -> 6.5 (with the quicker kill), A7 fac% 2 -> 6.
Bands tightened: A2 kills >= 8, dmg/k <= 18; A3 sw <= 18; A5 path/k <= 25; A8a clear <= 530; A10 clear <= 90, idle <= 60; every scene `sch` = 0.

## After vox-fight-rb23b (2026-11-23; slices 2 + 3, `docs/decisions/pending/vox-fight-rb23.md`)

The `Contact` rule, the strike in reach at every ready blow and the threat board (spec below), with the finish fixes of rb23b: the board keeps its own
assignment (commitment: a guard keeps the threat the board gave it until its target is at its feet or it may no longer take it), no engaged guard is a donor,
a far failed search (16+ blocks) does not make a threat bow-only, threats beyond the leash get nobody, a blow turns a guard whose target is out of `CONTACT`
(3, was 4), the strike in reach takes only a monster within 45 degrees of the look, and an assigned target a guard already found no way to needs its sight again.
`FIGHT_AB=7` gives the rb1 logic on this main; `FIGHT_SCENE_AT=<tick>` prints the scene line for `voxcombat_shots.py`.

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch
A1   1 guard, 1 zombie             5/5  5/5    83    83  0  0   6.5  149   10.3   0     0    4  0/0    0    0     0  0    0   0
A2   1 guard, crowd of 5           9/25 0/5  1200  1200  0  5  14.4   89   18.3   4     0    5  0/0    0    0     0  0    0   0
A3   4 guards, 8 zombies one side 40/40 5/5   200   200  0  0   5.4   83   17.2  10     0    3  0/0    0    0     0  0    0   0
A4   3+3 zombies, folk far side   30/30 5/5   245   245  0  0   4.8   86   29.7  12    25    2  0/0    0    0   139  0    0   0
A5   zombie + idle creeper 5 off   5/10 0/5   600    69  0  0   5.6  112   15.6   0  2356    0  0/0    0    0     0  0    0   0
A6   creeper hunts, no archer      0/5  0/5  1200     0  0  0   0.0    0 1443.2   0    66    0  0/0    0    0     0  0    0   0
A7   creeper hunts, 1 archer       5/5  5/5   188     0  0  0   0.0  714   63.0   0    30    6  0/0    0    0     0  0    0   0
A8a  ledge skeleton, archer near   5/5  5/5   428   428  0  0   0.0    0   20.4   0  1024    0  0/0    0    0     0  0    0   0
A8b  ledge skeleton, archer away   5/5  5/5   604   604  0  0   0.0    0   44.3   0  1527    0  0/0    0    0     0  0    0   0
A8c  ledge skeleton, no archer     0/5  0/5  1200  1200  0  0   0.0    0  125.7   0  4286    0  0/0    0    0     0  0    0   0
A9   hit from behind              10/10 5/5   137   137  0  0   6.5  108    9.9   5     0    5  0/0    0    0     0  0    0   0
A10  6 guards, door, zombie in     5/5  5/5    74    74  0  0   5.2  110   35.8   0    48    0  0/0    0    0     0  0    0   0
A11  siege: spiders+witch         30/30 5/5   210   210  0  0   3.2   85   26.2  21     4    4  0/0    0    0     0  0    0   0
```

Against main (vox-guard-fight-3, the second table): A2 kills 8 -> 9, dmg/k 16.2 -> 14.4; A3 clear 213 -> 200, sw 17 -> 10, idle 23 -> 0; A4 clear 276 -> 245,
uncov 437 -> 139; A10 clear 88 -> 74; A11 clear 253 -> 210; A1, A5-A9 as rb1 (A8 back on rb1's numbers: the board had held the swordsman in cover, idle 5679).
Worse than main, inside their bands: A4 sw 11 -> 12 and idle 3 -> 25 (the far-side guards wait for the board), A11 sw 14 -> 21 (the board spreads the first
picks, which a failed early search had bunched). `voxcombat_siege` switches/s 0.087 / 0.048 / 0.035 / 0.030 (rb1 0.067 / 0.059 / 0.087 / 0.066; limit 0.1).
Bands tightened: A2 dmg/k <= 16; A3 clear <= 250, sw <= 14; A4 clear <= 300, uncov <= 200; A11 clear <= 260.

## After vox-fight-polish (2026-11-23; `docs/decisions/pending/vox-fight-polish.md`)

The killing blow received, the strafe out of a creeper's way, a hunting creeper shaken off past its follow range, the hold out of a ledge skeleton's range,
no path verdict off the ground, the board's range from the record, a taken doorway. `FIGHT_BENCH=3` prints per-seed lines.

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch
A1   1 guard, 1 zombie             5/5  5/5    77    77  0  0   4.3  122   10.4   0     0    1  0/0    0    0     0  0    0   0
A2   1 guard, crowd of 5           9/25 0/5  1200  1200  0  5  14.4   90   18.1   0     0    5  0/0    0    0     0  0    0   0
A3   4 guards, 8 zombies one side 40/40 5/5   204   204  0  0   6.2   79   16.8   0    18    2  0/0    0    0     0  0    0   0
A4   3+3 zombies, folk far side   30/30 5/5   235   235  0  0   4.5   87   28.7   2    39    1  0/0    0    0   120  0    0   0
A5   zombie + idle creeper 5 off   5/10 0/5   600    69  0  0   6.0  108   15.0   0  2359    0  0/0    0    0     0  0    0   0
A6   creeper hunts, no archer      0/5  0/5  1200     0  0  0   0.0    0  766.4   0    59    0  0/0    0    0     0  0    0   0
A7   creeper hunts, 1 archer       5/5  5/5   192     0  0  0   0.0  471   62.9   0    66    0  0/0    0    0     0  0    0   0
A8a  ledge skeleton, archer near   5/5  5/5   269   269  0  0   0.0    0    8.2   0   746    0  0/0    0    0     0  0    0   0
A8b  ledge skeleton, archer away   5/5  5/5   603   603  0  0   0.0    0   36.7   0  2005    0  0/0    0    0     0  0    0   0
A8c  ledge skeleton, no archer     0/5  0/5  1200  1200  0  0   0.0    0   39.4   0     0    0  0/0    0    0     0  0    0   0
A9   hit from behind              10/10 5/5   134   134  0  0   5.2  102    8.2   5     0    7  0/0    0    0     0  0    0   0
A10  6 guards, door, zombie in     5/5  5/5    69    69  0  0   4.3   93   37.6   0    16    0  0/0    0    0     0  0    0   0
A11  siege: spiders+witch         30/30 5/5   227   227  0  0   3.1   81   22.8   6    14    4  0/0    0    0     0  0    0   0
```

Against the pre-rebuild table (vox-guard-fight-3): A1 dmg/k 5.2 -> 4.3, clear 88 -> 77; A4 sw 11 -> 2, uncov 437 -> 120, clear 276 -> 235; A6 path 1314 -> 766;
A7 fac% 2 -> 0; A8a clear 501 -> 269; A8c idle 4286 -> 0; A9 dmg/k 5.6 -> 5.2; A10 clear 88 -> 69, idle 71 -> 16; A11 sw 14 -> 6, clear 253 -> 227; A3 sw 17 -> 0.
Kept from rb23b: A2 9 kills, A3/A10/A11 clear under fight-3's. Still worse: A3 dmg/k 5.6 -> 6.2, A4 idle 3 -> 39, A5 dmg/k 5.6 -> 6.0, A7 idle 30 -> 66,
A8b idle 1517 -> 2005 (and A11 clear against rb23b's 210). Bands tightened: A1 clear <= 95, dmg/k <= 5.5; A3 sw <= 6; A4 clear <= 290, uncov <= 160, sw <= 6;
A6 path/k <= 1000; A7 fac% <= 3; A8a clear <= 400; A8c idle <= 100; A10 idle <= 30; A11 sw <= 10.

## After vox-fight-polish2 (2026-11-23; `docs/decisions/pending/vox-fight-polish2.md`)

The hold out of a ledge skeleton's range for every swordsman (also with a bow guard on the board), and a creeper is no crowd for the `Receive` intent. Changed
rows only (the rest as the table above):

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch
A5   zombie + idle creeper 5 off   5/10 0/5   600    74  0  0   4.3  105   12.7   0  2367    0  0/0    0    0     0  0    0   0
A8a  ledge skeleton, archer near   5/5  5/5   269   269  0  0   0.0    0    9.0   0    15    0  0/0    0    0     0  0    0   0
A8b  ledge skeleton, archer away   5/5  5/5   603   603  0  0   0.0    0   30.8   0     0    0  0/0    0    0     0  0    0   0
```

Against fight-3: A5 dmg/k 5.6 -> 4.3 (kill 69 -> 74), A8b idle 1517 -> 0, A8a idle 1389 -> 15. Still worse than fight-3, causes in the decision note:
A3 dmg/k 6.2 (5.6), A4 idle 39 (3), A7 idle 66 (30). Bands: A5 dmg/k <= 5.5, A8a idle <= 100, A8b idle <= 100.

## After vox-fight-polish3 (2026-11-23; `docs/decisions/pending/vox-fight-polish3.md`)

No behaviour change. The `idle` column no longer counts a guard in the air (it cannot act) nor a swordsman with only creepers about (user rule: no sword on a creeper).
Changed rows (the rest as above):

```
scn  what                         kills clr clear  kill vd gd dmg/k up% path/k sw  idle fac% blast  swC swCt uncov pas jam sch
A3   4 guards, 8 zombies one side 40/40 5/5   204   204  0  0   6.2   79   16.8   0    14    2  0/0    0    0     0  0    0   0
A4   3+3 zombies, folk far side   30/30 5/5   235   235  0  0   4.5   87   28.7   2    16    1  0/0    0    0   120  0    0   0
A5   zombie + idle creeper 5 off   5/10 0/5   600    74  0  0   4.3  105   12.7   0     0    0  0/0    0    0     0  0    0   0
A6   creeper hunts, no archer      0/5  0/5  1200     0  0  0   0.0    0  766.4   0     0    0  0/0    0    0     0  0    0   0
A7   creeper hunts, 1 archer       5/5  5/5   192     0  0  0   0.0  471   62.9   0     0    0  0/0    0    0     0  0    0   0
A11  siege: spiders+witch         30/30 5/5   227   227  0  0   3.1   81   22.8   6    12    4  0/0    0    0     0  0    0   0
```

A4 idle 39 -> 16 (fight-3 3), A7 66 -> 0 (30). Bands tightened: A3 idle <= 30, A4 idle <= 25, A5 / A6 / A7 idle <= 10. A3 dmg/k 6.2 (fight-3 5.6) is left: see the note.

## Threat board (spec of slice 3, vox-fight-rb23; review 4.1 / 4.2)

- **Data** (`combat.rs` `CombatRt.boards`, code `board.rs`): one `Board` per loaded village with a monster in its box: `threats` (id, place, kind, its own
  target, at a villager / a child, flat distance to the nearest villager, `bow_only`), `guards` (id, place, bow kit, bow in hand, target, detection range; on duty
  or fighting, not out on patrol, not a patrol follower), `assign` (guard, threat). `bow_only` is the reach class: some swordsman's path search found no way to
  the monster (`combat.unreach`, valid while it stays within 2 blocks); no new per-guard map.
- **Writer**: the menace scan (`vox_menace_tick`, every 10 ticks) collects each village's monsters in its existing query and calls `vox_board_build`, which adds
  one MOB query of the same box (villagers and guards) only for a village with a monster, and assigns: (1) a guard keeps the target at its feet (`Contact`);
  (2) threats at the villagers first, nearest a villager first, then the rest nearest a guard first; (3) round one gives each threat its nearest able guard
  (its current target 8 blocks nearer: the hysteresis), round two fills the shares (2 swords + 1 bow, a witch twice); (4) a creeper or a `bow_only` threat
  only to a guard with a bow kit, the nearest one of the village at any distance (pulled off its round; user-approved 2026-11-23).
- **Readers**: a guard's pick and spread check (`vox_guard_cands` reads the board instead of two box queries of up to 64 blocks per call: the threats in its
  detection box, the assigned one at any distance and 40 blocks cheaper, shares counted only from guards within 20 blocks of the threat: review R3); the spread
  check hands the target over when the board assigns another threat and the target is not at the guard's feet.
- **Cost**: per village with a monster, every 10 ticks one more box query and an O(guards x threats) greedy (both small); per guard pick or spread check a
  scan of its board in place of the box queries. A village with no monster in its box costs nothing more than before.
- Not in this slice: the patrol leader's hand-out and the alert cells through the board, deleting `unreach` / `shun` / `hit_villager` (slice 4).

## Bands (in `bands()`)

Set on the baseline with room on the worse side (about 25 % on times and counts). A1 `clear` <= 110, `dmg/k` <= 7; A2 `kills` >= 5,
`up%` >= 40; A3 `kills` >= 38, `clear` <= 320, `gd` <= 2, `up%` >= 50, `sw` <= 28; A4 `clear` <= 340, `uncov` <= 550, `vd` = 0; A5 `kill` <=
140, `path/k` <= 110, `fac%` <= 45; A6 `gd` = 0, `blast` = 0; A7 `kills` >= 5, `clear` <= 260, no blast; A8a `clear` <= 630; A8b `kills` >= 4;
A9 `clear` <= 180, `sw` <= 8; A10 `clear` <= 110, `jam` = 0; A11 `kills` >= 28, `vd` = `gd` = 0, `pas` <= 15. The full list is the code.
