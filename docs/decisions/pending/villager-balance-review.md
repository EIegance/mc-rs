## D-pending: Villager overhaul (VOX) - balance and exploit review (2026-11-11)

Read: `docs/extensions/villagers/PLAN.md` (0-7), `TEST-PLAN.md` appendices, the user's 13 rounds (binding), the ENCH and DMD
designs. Nothing was run. Changes below are numbers or rule details inside the user's decisions; the rest are questions.

### Emerald economy: is L5 "very expensive yet reachable"?
Model: 20 adults, H 50, member, m = 1.14; one 2-day cycle = 40 min real. The plan gives stock only for wheat (S16); with S16
assumed for every buy, an offer pays 18 E per cycle. Income is capped by stock, not goods: a player with crops, trees and
coal fills 4-8 buy offers per cycle = **about 100-200 E per hour** (estimate, not measured).

| goal | price | income time | wait for the offer (stock 1; 3 of ~18 common max books per cycle) |
|---|---|---|---|
| Sharpness V | 131 E -> 15 blocks | 0.7-1.3 h | 1 L5 librarian: mean 6 cycles = 4 h; 3 librarians: ~1.5 h |
| 4 x Protection IV | 4 x 108 E (12 blocks each) | 2-4 h | 1 librarian: ~16 h; 3 librarians: ~5 h |
| diamond set, ench 30 | 20-32 blocks x 1.14 = 205-330 E | 1-3 h | 2 of 4 pieces per armorer cycle: 2-4 cycles |
| the first L5 villager | - | - | 11 good dawns = 3.7 h loaded (about 2 h if the player sleeps) |

Verdict: reachable, at 2-3x the 1.6.4 price (a level V book was 17-71 E). Emeralds are not the binding cost; the lottery wait
is, which is the user's "check if he has it". But concern 1 lets a player skip the whole L4/L5 premium today.

### Ranked concerns (proposed numbers; all are `villagers.properties` keys)
1. **Anvil merging cancels the L5 price (largest hole).** The book price is linear, (6 + 8 x level), but two level-N books
   make N+1 on the anvil (ENCH keeps `policy.book-to-book`; book-on-item upgrades equal levels too). At m 1.14: 2 x
   Sharpness IV (L4) = 130 E vs V = 131 E; 4 x III from an **L3** librarian = 136 E; Protection IV = 2 x III = 68 E vs
   108 E; Unbreaking III = 2 x II from an **L2** = 50 E vs 86 E. An L3 librarian (no decor, no advanced role, no H gate)
   covers everything but the rares. Fix inside VOX: the price doubles per level, anchored at the top:
   `E = TOP / 2^(M - level)`, TOP = 120 (rare 240), level factor 1.0 for books. Sharpness I-V = 8/15/30/60/120,
   Protection I-IV = 15/30/60/120, Unbreaking I-III = 30/60/120: two lower books never cost less than the next level.
2. **More villagers do not cost more building.** Work areas are shared: one anvil + 3 furnaces + chest + water serves every
   smith and mason within 5 blocks, one mixed pen serves shepherd, butcher, fletcher and leatherworker, 20 shelves serve
   any number of librarians. Since section 7 the librarian's workstation IS the enchanting table, so "an enchanting table
   in S" is always met and the player's own enchanting room is a free L4 library. Decor is free as well: any house has a
   torch and a window (2 categories), and 2 more blocks make a 20-bed dormitory "well decorated".
   - Divide a work area's blocks and animals among the claimants of that need whose box holds them.
   - Librarian: 6 / 15 shelves **per librarian** (4 librarians = 60 shelves); advanced = 15 shelves + a chest in S.
   - Decor: lighting + window become one category (6 left); need 2, well decorated 4 of 6; in a shared room a category
     counts only with 1 item per 4 beds (more than that adds nothing, so spam is still not rewarded).
3. **Guard morale punishes normal play and misses the user's purpose.**
   - Sleeping skips 13000-23000: no patrol, no kills, -15 at every dawn, so guards sink in an untorched world. On a
     skipped night use 0 if the patrol ring has >= 16 reachable dark spots, else -15 (torches and walls still cost).
   - Peaceful or `doMobSpawning false`: morale 0 in 4 days, warnings forever. Freeze it at 50 while nothing can spawn.
   - Break-even is 1.5 kills per guard per night, creepers excluded, in a ring that holds few surface mobs. Use -10 per
     dawn, +10 per kill, at most +30 per night (the cap also blunts a zombie spawner beside the post).
   - Patrol spots use "block light < 8"; with `monster-spawn-max-light` under 7 nothing spawns there. Use that key.
   - No healing rule: a guard under 40 % health stays home for good. Add +1 HP per 4 s by day, full at dawn after a meal.
   - Guards are optional: a lit, walled village without them reaches H 82 (50 + 10 + 22) and loses 3 % price. Question 2.
4. **Kings can lock builders out (multiplayer).** The first claimer is King, also of a village someone else built; Kings
   remove members, so the builder pays +50 % at home. Anyone can break the Ledger (all strangers again). A kingdom is joined
   by typing its name. Names are offline names. The damage is bounded (prices and naming, no block protection). Proposals:
   the founder King cannot be removed; the last King cannot leave; Kings and members survive a broken Ledger and return
   when one is placed within 16 blocks; joining a kingdom needs a kingdom King's accept; ops can always edit.
5. **Decay has cliffs and noise.**
   - L5 needs H >= 60 "to reach AND keep": one siege night (-10 attacks, -10 mourning) can push H under 60, and 3 days
     later every Master falls at once (5 days x mourning = up to 12.5 days to return). Reach at 60, keep at 45.
   - Bed, food and social are AI flags (1.6.4 pathing jams at doors): accept a flag set on 1 of the last 2 days.
   - One bad day halves progress (4/5 -> 2/5 days). First bad day: warning only; halve from the second.
6. **Mourning can become permanent.** Guards fight nightly and 1.6.4 sieges start at 20 villagers. Proposals: a death
   while two entries are open extends no timer; count by bed claim, not by place of death (else exiling a nitwit 100
   blocks away is a free kill); count the 7 days in evaluated dawns, not world time (else 2.3 h away clears it while
   levels are frozen). Guards killed on patrol: question 5.
7. **Price mechanics leak.**
   - Stock is missing for almost every offer. Default: buys 16 (L1-L2) / 12 (L3+); food and blocks 12; gear and books
     3 / 3 / 3 / 2 / 1 by level.
   - The balance check prices L5 diamond gear without the x2.5 of the column header (7-10 blocks; 17-26 with it). As
     written an ench-30 diamond sword (62-92 E) costs less than the Sharpness V book alone. Question 6.
   - `round(1 x m)` is 1 for every m under 1.5: 1 E sells ignore size, happiness and, in a small village, the stranger
     fee. For prices of 1-3 E scale the item count instead: `max(1, floor(n / m))`.
   - Buys cap at 64 items, so sticks, rotten flesh and potatoes dodge part of the stranger fee: use both input slots.
   - Loops: 1 E -> 4 clay blocks = 16 balls -> 1.6 E; guard 1 E -> 16 bones, buys 13 at H 100. Sell 2 clay blocks and
     12 bones. Sticks at 32 per E (2.3 logs) undercut every crop: 48.
   - TEST-PLAN C2: apply the stranger +50 % after the clamp (worst case 2.475: Sharpness V = 32 blocks).
8. **Home space fails the user's own example.** Beds, chests and pots are not passable: a 3x4 room with a bed, a chest and
   a pot floods 8 of 12, so decorating shrinks the room. Count every interior cell whose block at y is not a full cube and
   whose y+1 is passable. The generated library has 7 shelves (10 needed) and the small houses look under 12 cells (not
   measured), so few generated villagers reach L2 without building: intended, but the needs hint should say what to build.
9. **Re-roll: pressure or tedium?** It does push for more librarians, at the cost of a door-to-door check of 20 villagers
   every 40 minutes. Add a members' "offers this cycle" list to the Ledger UI: the rule stays, the walking goes. Define the
   rare roll per L4/L5 book slot (Fortune III about 11 % per librarian cycle at H 50), not per villager (4 %).
10. **Size curve and first contact.** Hamlets of 10 adults 80 blocks apart never pay the curve; acceptable (each needs a
    bell, a Ledger and guards), but do not count nitwits and the unemployed as adults in alpha 1. Every new village is
    +50 % until a Ledger exists, against "early levels ~vanilla": joining should need only the placed block, with a cheap
    recipe (1 book + 6 planks); the 40-block hall is for the Consul.
11. **Hostile villages (alpha 2).** About one per world at 1 in 20. Fill the vault only on conquest, else Peaceful or a
    tunnel is free loot. Proposed vault: 6-10 emerald blocks, 3 books (1 at max level, no rare), 1 diamond piece ench 30,
    iron: about 350-450 E, 2-3 h of trading. Bandit guards fixed at L3-L4 iron: DMD does not scale villager kinds.
12. **ENCH and DMD.** Villager gear is never exceptional, so books apply: L5 gear + L5 books is a full kit with no XP
    levels and no merge debt; the table keeps the above-vanilla levels. Fine once concern 1 is fixed. DMD keys on held
    levels, so an emerald-geared player at level 0-10 meets vanilla mobs (question 7).

### Questions only the user can answer (recommendation first)
1. **Lower books merging upward:** (a) keep it, the price doubles per level so buying is never worse [recommended];
   (b) librarian books cannot be merged upward (a new ENCH rule); (c) leave as is.
2. **Guards and Master:** (a) Master needs 1 guard per 12 villagers with average morale >= 30 [recommended: the only way
   the anti-torch, anti-wall purpose reaches every village]; (b) guards stay optional, worth 10 happiness.
3. **Sleeping and Peaceful:** (a) no morale loss on a slept night or in Peaceful [recommended]; (b) always real kills.
4. **Strangers and the last stock:** (a) L4-L5 offers are members-only on a cycle's first day [recommended]; (b) open.
5. **Guards killed on patrol:** (a) half mourning, -15 % for 3 days [recommended]; (b) the full -30 % for 7 days.
6. **L5 diamond gear:** (a) the listed blocks are final, a set is 205-330 E [recommended]; (b) x2.5 on top, 510-820 E.
7. **Emerald gear under DMD:** (a) leave it, judge in the playtest [recommended]; (b) L4-L5 purchases also need held levels.
8. **Joining a Ledger:** (a) anyone joins alone (round 12), Kings can set invite-only [recommended]; (b) only Kings add members.
