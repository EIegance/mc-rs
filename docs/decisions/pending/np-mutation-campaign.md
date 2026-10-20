## D-pending: NP4..NP8 mutation campaign (one GCP night, 113 mutants, 54 survivors triaged)

**What.** `tests/mutants/np-campaign.py` (113 mutants from feature commits 0cd89235 NP4, 55deeec0 NP4b, 350cbeed NP5, ca17bf8f
NP5b, d69a7843 NP6, 18f12bb3 NP7, ebaa0ca5 NP8; HEAD 16949cbc). `remote.py mutate --vm gcp -n 4`, baseline passed: 59 killed,
54 survived, no INVALID / COMPILE-ERROR / STALE, 1700 s. Report: U:/mcwt/reports/np-campaign-20261020-075720.

**Test list.** Batch oracles plus `oracle_portal`; client and mc-core unit tests not run (#55, #56 "not run").
**mutgen caveat.** Stock `mutgen.py` matches by commit line number, which later commits shift (NP4 gave 5 not 8, NP4b 0 not 5).
This run matched exact text in HEAD instead. Recommend that fix in `mutgen.py`.

Per batch (mutants / killed / survived): NP4 8/6/2, NP4b 5/3/2, NP5 20/11/9, NP5b 20/13/7, NP6 20/5/15, NP7 20/10/10, NP8 20/11/9.

**Survivor triage.** E = equivalent (reason). G = real gap (the probe case to add; not written now).

| # | where | change | verdict |
|---|---|---|---|
| 0,1 | horse_ride.rs:55-56 | mob rider's riding deltas | G: mob bucked off a horse, record its next move packet |
| 8 | boats.rs:492 | fall reset on a boat's PathMob rider | E (likely): 1.6.4 boats take only players; confirm the mount rule first |
| 10 | mobs.rs:783 | flee cooldown 60 to 61 | G: animal's walk timing 60 ticks after a fall |
| 14 | entity_nbt.rs:962 | potion item NBT not copied | G: thrown potion with custom NBT |
| 16,18 | potion.rs:376,386 | colour of effect ids 13, 23 | G: custom-effect potions with those ids |
| 19 | dispense.rs:324 | `>= 0` on max_damage | G: dispense a non-damageable item without custom data |
| 22 | dispense.rs:333 | `<=` on next_float 0.6 | E: differs only when the draw equals 0.6f32 exactly (2^-24) |
| 24,25 | dispense.rs:339,341 | Unbreaking damage absorb | G: enchanted dispensed tool, absorb all / part |
| 30 | maps.rs:236 | (128-w)/2 vs (129-w)/2 | G: odd-sized non-128 map (differs only for odd w) |
| 32 | potions.rs:35 | `splash` flag on custom effect | E: read only by unit tests (potion.rs:413); no packet depends on it |
| 33 | entity_nbt.rs:134 | equipment modifiers on load | G: zombie loaded with an attribute-modifying item |
| 35,36 | item_attrs.rs:16-17 | HashMap table 3/4 boundary, growth x3 | G: >12 modifiers, order at the boundary |
| 38,39 | item_attrs.rs:36,52 | missing long / double default | G: NBT without UUID / amount key |
| 42 | item_attrs.rs:107 | dedupe `&&` to `||` | G: same modifier id under two keys |
| 48 | item_attrs.rs:209 | knockback resist min(1.0) | G: knockback modifier totals above 1 |
| 53,54 | client mod.rs:686-687 | horse id 0 to 1 | E: the screen reads only chest / armor, the test only Kind |
| 55 | client mod.rs:735 | chest size 2 | NOT RUN (client crate); G when run |
| 56 | client remote.rs:1479 | `slots >= 2` | NOT RUN (client crate); G when run |
| 58 | menu.rs:1038 | horse quick-move assert | G: shift-click in a horse menu (the assert fails every normal one) |
| 59 | horse_inv.rs:122 | inventory splice dropped | G: menu change, then reopen the horse |
| 61 | horses.rs:124 | `age < 0` to `<= 0` | G: foal aged exactly 0 |
| 62-66 | horses.rs:125-139 | breeding partner search | G (low value): only observable via chunk loads of old_path_to_entity; partners at 4.0-4.1 and 16.0-16.1, one not bred |
| 68 | leash.rs:372 | flag 32 cleared as 33 | G: leashed eating horse pulled past 6 blocks |
| 69 | menu_net.rs:97 | horse grid not truncated | G: 2-slot horse menu over 17 slots |
| 71 | menu_net.rs:713 | vanilla-crash assert | E: guard for the ArrayIndexOutOfBounds crash; no passing golden reaches it |
| 74 | dimension.rs:325 | arrow arm return value | G (cause unverified): read the caller of end_portal_tail_plain |
| 75 | dimension.rs:385 | rain `||` to `&&` | G: rain at the head only |
| 76,77,78 | dimension.rs:388,398,405 | tail fire, armour bypass, fizz | G: burning mob in the End tail, armoured mob, fizz into water |
| 79 | players.rs:203 | `> 100` to `>= 100` | E: both clamp to 100 |
| 82 | players.rs:212 | wake-up update_all flag | G: two sleeping players, dawn wake |
| 88 | handler.rs:108 | health `> 0.1` | G: player at 0 < health <= 0.1 at the portal |
| 90 | handler.rs:264 | loaded box 33 vs 32 | G: unloaded chunk on the 32-block edge |
| 92 | tracker.rs:838 | dimension `!=` to `==` | G: pearl thrower changed dimension, branch observed in the golden |
| 94 | block_entities.rs:53 | pending notify retain dropped | G: block entity placed twice in one ticking pass |
| 97 | dragon.rs:467 | `fire > 0` to `> 1` | G: part fire countdown reaches 0 (probe ends before 300 ticks) |
| 100 | dragon.rs:477 | lava damage 4.0 to 4.1 | G: dragon part lava damage amount |
| 102 | dragon.rs:478 | `< 300` to `< 301` | E: both leave fire at 300 |
| 108 | pistons.rs:506 | piston-pushed TNT ops dropped | G: piston pushes primed TNT with block ops |
| 109 | pistons.rs:510 | `\|\|` in the hurt/fizz assert | E: guard for an unported path; no passing probe reaches it |
| 110 | pistons.rs:510 | `fizz` assert on normal pushes | G: piston pushes an arrow, falling block or item |
| 111,112 | pistons.rs:760 | chunk-loaded check `\|\|`, `>> 5` | G: pending block entity in an unloaded chunk, or at x 16..31 |

**Summary.** 54 survivors = 43 real gaps + 9 equivalent (8 is probably unreachable, confirm first) + 2 not run (55, 56).
