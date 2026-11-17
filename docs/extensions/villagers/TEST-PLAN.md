# Villager Overhaul (VOX) alpha 1 - in-game test plan for the user

Source: `docs/extensions/villagers/PLAN.md` (sections 0-6.1) and the design answers. The alpha is built code-first with few automated
tests, so this checklist is the main check. Work through it in order: later parts build on the test village from part 3. Every
expected number below comes from PLAN.md. If the game shows something else, that is a bug to report, even when the game's number
looks better.

Appendix A has the number tables. Appendix B lists the cheap unit tests the builders should add. Appendix C lists the open points this
plan found in PLAN.md: when one comes up, write down what the game does, and that settles it.

---

## 0. Before you start

### 0.1 What you need
| what | how |
|---|---|
| A build with VOX | the alpha integration build (`tools/build-test.bat`) |
| **World O ("old")** | Make it **before** you switch VOX on: Options > Gameplay > Villagers... > Villager Overhaul **off**. Create a survival world with a village (`/locate village`), walk to it, and take a screenshot of each villager's trades (1.6.4 screen). Save and quit. Copy the world folder as a backup. |
| **World N ("new")** | Default world type, VOX on, creative, a seed you note down. Used for the village kit and the guard nights. |
| **World T ("Testville")** | Superflat, creative, VOX on, cheats on, `/difficulty peaceful` at first. Every needs, levels and price test happens here. |
| **World S ("same seed")** | VOX **off**, same seed as N. Only used for the generation comparison in 2.2. |
| Multiplayer | Two clients with two offline names (for example `King` and `Stranger`), on a server or Open to LAN (part 12). |

### 0.2 Switches (Options > Gameplay > Villagers...; changes take effect when you next open a world)
| switch | default | covers |
|---|---|---|
| Villager Overhaul (master) | on | everything below |
| Needs & Levels | on | needs, levels, decay |
| Village Economy | on | bi-daily re-roll, stock, size and happiness prices |
| Village Happiness | on | happiness, mourning |
| Guards | on | guard profession, guard post, smith gear |

Dedicated server: `villager-overhaul`, `vox-levels`, `vox-economy`, `vox-happiness`, `vox-guards` in `server.properties`. The numbers live in
`villagers.properties`.

### 0.3 Command cheat sheet (Modern Commands is on by default: World Rules page)
| goal | command |
|---|---|
| Find a village | `/locate village` |
| Time and day counter | `/time query daytime`, `/time query day` |
| Freeze the clock while building | `/gamerule doDaylightCycle false` (set it back to `true` before testing days) |
| Move the clock forward | `/time add <ticks>`. **Never use `/time set <n>` (or `set day`/`noon`) during a test:** like 1.6.4, it resets the day counter, which moves the 2-day offer cycle back. Test that once on purpose in 7.8. |
| Villager | `/summon villager ~ ~ ~`, or the spawn egg (383:120) |
| Old-style villager | `/summon villager ~ ~ ~ {Profession:3}` (whether a summoned villager counts as "old" is open: Appendix C, item 9) |
| Zombie villager | `/summon zombie ~ ~ ~ {IsVillager:1b}` |
| Kill nearby villagers | `/kill @e[type=villager,r=3,c=1]` |
| Build | `/fill x1 y1 z1 x2 y2 z2 <block> [data] [hollow\|outline\|replace]`; `~` coordinates work |
| VOX blocks | Creative inventory, or `/give <you> <id>`: composter 206, barrel 207, blast furnace 208, smoker 209, cartography table 210, fletching table 211, loom 212, lectern 213, grindstone 214, smithing table 215, bell 216, guard post 217, Ledger (next free id, probably 218), stonecutter 200. Brewing stand 117, cauldron 118. |
| Cure items | splash potion of Weakness `/give <you> 373 1 16456`, golden apple `/give <you> 322` |

### 0.4 How to speed up days
- Each dawn (time of day 0) runs the **dawn evaluation**. It takes up to about 5 s (100 ticks) for a 30-villager village. Wait **10 s
  after dawn** before you read a panel.
- The needs flags (slept, worked, reached the bell, ate) need the villagers to really live through the day. Skipping the whole day
  gives a bad day. Use the **fast day** (about 3 minutes, starting at time 0):
  1. `/time add 2000` (work time). Wait about 30 s, until every villager stands at its workstation.
  2. `/time add 7000` (gather, 9000). Wait about 30 s, until they stand around the bell.
  3. `/time add 2000` (meal, 11000). Wait about 20 s.
  4. `/time add 1000` (sleep, 12000). Wait until every villager lies in its bed.
  5. `/time add 11900` (23900). Wait 5 s for dawn, then 10 s for the evaluation.
- Sleeping in a bed yourself also skips the night. Check once that it still gives a dawn evaluation (7.7).
- Stay within about 6 chunks of the village. **An unloaded village does not age**, and a village box that is not fully loaded defers
  its evaluation (that is not a bad day).
- From L1 to L5 takes 1 + 2 + 3 + 5 = **11 good days**, so about 35-45 minutes of fast days for one villager.

### 0.5 How to read the panels
- **Trading screen (1.14 layout):** offers on the left (7 rows and a scrollbar). Clicking a row fills the payment slots from your
  inventory. A red X marks a sold-out row. The tooltip shows "Stock n/m". The level name ("Journeyman Librarian") and the progress
  bar (in days) are at the top.
- **Needs tab** (button above the list): one row per need, with a tick or cross, a hint and have/want numbers ("Home too small: 9/12
  floor per bed"). Below the needs is the village block: happiness, prices "+14 % (size +20 %, happiness -5 %)", mourning
  "-30 % for 5 days", "New offers in 1 day" and the guard supply.
- **Ledger / Consul UI:** see part 11.

### 0.6 What to report when something is wrong
Copy this per finding (a screenshot of the panel is worth more than the text):
```
#<test id> <short title>   [crash | wrong number | wrong behaviour | looks wrong | balance feel]
World/seed: ...   Coords (F3): ...   Day (/time query day): ...   Time of day: ...
Switches: master on/off, parts ...    SP or server: ...
Did: ...
Expected (from this plan): ...
Saw: ...
Repeatable? yes/no/once   Screenshot: ...   Crash log: (launcher > logs) ...
```
**Balance feel** findings ("L5 is far too slow") are welcome too. Name the number you would change (PLAN.md marks the tunable ones).

---

## 1. Smoke test (5 min)
| id | do | expected |
|---|---|---|
| 1.1 | Open Options > Gameplay > Villagers... | 5 switches as in 0.2, all on, with vanilla-style labels |
| 1.2 | Create World T. Open the creative inventory. | composter, barrel, blast furnace, smoker, cartography table, fletching table, loom, lectern, grindstone, smithing table, bell, guard post and Ledger are there, with names and textures (some are placeholders). No missing-texture purple. |
| 1.3 | Place each block, break it in survival mode | each drops itself (or the 1.14 drop) and has a sensible hitbox. You can stand on the barrel, the blast furnace and the smoker. |
| 1.4 | Craft (survival inventory, 1.14 layouts): composter (7 wood slabs), barrel (6 planks + 2 slabs), blast furnace (5 iron + furnace + 3 stone), smoker (4 logs + furnace), cartography table (2 paper + 4 planks), fletching table (2 flint + 4 planks), loom (2 string + 2 planks), lectern (4 slabs + bookshelf), grindstone (2 sticks + stone slab + 2 planks), smithing table (2 iron + 4 planks), bell (3 sticks over 5 gold ingots, cup shape), guard post (iron sword over an oak log, an iron ingot left and right), stonecutter, Ledger | all craft. Report the Ledger recipe you find (PLAN.md does not fix it). |
| 1.5 | Use the blocks | **Composter:** fills levels 0-8 from seeds, saplings and leaves; at 8 it gives bone meal. **Barrel:** 27 slots. **Blast furnace:** ores only, twice as fast (iron ore in 5 s, not 10 s). **Smoker:** food only, twice as fast. **Bell:** rings when clicked, and villagers in sight walk to it. The other workstations have no function yet (claim only). |

## 2. Old worlds and generation
### 2.1 Old-world conversion (World O, VOX now **on**)
| id | do | expected |
|---|---|---|
| 2.1.1 | Open World O | No crash. Villagers keep their 1.6.4 looks (farmer, librarian, priest, smith, butcher). |
| 2.1.2 | Right-click a villager | Only the needs panel opens: "Needs a workstation", with its family's list (below). No trades. Level "Novice". |
| 2.1.3 | Place a **lectern** within about 10 blocks of a 1.6.4 **librarian** | Within about 10 s it walks there and claims it. Trading now shows L1 librarian offers: buy 24 paper, sell 9E -> bookshelf, and **one level-I enchanted book**. |
| 2.1.4 | Place a **blast furnace** next to a 1.6.4 **farmer** | The farmer ignores it (wrong family). A 1.6.4 **smith** within 48 blocks takes it and becomes an armorer. |
| 2.1.5 | Check the families: farmer -> composter, barrel, loom or fletching table; librarian -> lectern or cartography table; priest -> brewing stand; smith -> blast furnace, grindstone, smithing table, stonecutter or guard post; butcher -> smoker or cauldron | each converts only to its family's jobs |
| 2.1.6 | Switch the master **off**, reopen | Every villager has its **exact old 1.6.4 trades** again (compare with your screenshots). VOX blocks stay placed and still work. Crafting a composter now fails (the recipe is off). |
| 2.1.7 | Switch it **on**, reopen | The VOX professions, levels and offers are back as they were |

### 2.2 New villages: the village kit (World N, and World S with the same seed)

> Removed by the user 2026-11-16: villages generate vanilla; the rows below are void except that 2.2.2 now holds for every block (a VOX-on village is identical to a VOX-off one; hostile villages excepted).
| id | do | expected |
|---|---|---|
| 2.2.1 | `/locate village` in N, go there | a **bell on the well**; one **bed** per villager the house spawns; library -> lectern; smithy -> blast furnace, grindstone or smithing table; church -> brewing stand; butcher shop -> smoker; field -> composter at a corner |
| 2.2.2 | Same command and village in World S (VOX off) | The **same village position and the same houses**: VOX adds its kit after the vanilla pieces and draws nothing from the vanilla Random. Only the kit blocks differ. Compare 3 villages. |
| 2.2.3 | Watch the generated villagers | they claim the kit's workstations and beds within a minute; new professions have placeholder looks |

## 3. Build Testville (World T) - used by parts 4 to 10
`/gamerule doDaylightCycle false`, `/time set 1000` (fine now: no test has started), `/difficulty peaceful`.
1. **Village core:** a 1.6.4 village needs doors. Build **4 small houses** (5x6 outside, so a 3x4 floor inside; 3 blocks of air above
   the floor, then a full roof; a wooden door each), all within 15 blocks of one spot, the **plaza**. The village centre is the average
   of the door positions, and the radius is at least 32. Put a **bell** on a fence post in the plaza.
2. **Homes:** in each house one bed, one torch and one glass pane in a wall.
3. **Villagers:** summon 4 villagers in the plaza (`/summon villager ~ ~ ~` x4). Breeding is in part 9.
4. **Food:** stand in the plaza and drop 8 bread on the ground per villager (they pick it up within 4 blocks). Top up every few
   days.
5. **Workstations:** start with one **lectern** in house 1 (plus 10 bookshelves within 5 blocks of it, at y-1 to y+3) and one
   **composter** at a 5x5 wheat field (24 farmland, 16 planted) 10 blocks from the plaza.
6. `/gamerule doDaylightCycle true`.

Note the plaza coordinates. Every "Testville" test below starts from this state.

## 4. Professions, claiming, schedule
| id | do | expected |
|---|---|---|
| 4.1 | Watch the 4 villagers after building | within 5 s (one check every 100 ticks, staggered) two unemployed villagers claim the lectern and the composter, walk there, and turn into a librarian and a farmer (1.6.4 looks) |
| 4.2 | Place one each of the 13 workstations (part 1) for 13 unemployed villagers (summon more if needed) | each becomes the matching profession: composter farmer, barrel fisherman, loom shepherd, fletching table fletcher, lectern librarian, cartography table cartographer, brewing stand cleric, blast furnace armorer, grindstone weaponsmith, smithing table toolsmith, smoker butcher, cauldron leatherworker, stonecutter mason, guard post guard. Placeholder looks on the new professions; the guard on the zombie-villager body with arms down. |
| 4.3 | Place a workstation **50** blocks away from any villager, then one **9** blocks above them | both are ignored (search 48 blocks horizontally, +-8 vertically) |
| 4.4 | Place a workstation on a pillar enclosed in glass (no path) | a villager claims it, fails to reach it, and **releases it after about 60 s**. It stays unemployed. |
| 4.5 | Unlocked villager (L1, never traded): break its workstation | it becomes unemployed again |
| 4.6 | Trade once with an L1 villager, then break its workstation and place another of the **same** type 20 blocks away | **locked** after the first trade: it walks to the new one and keeps its job. Do the same with another **type**: it ignores that one. |
| 4.7 | Two villagers, one bed | only one claims it (head block); the other's panel shows the bed need as a cross |
| 4.8 | Watch one fast day (0.4), without skipping steps | **0-2000** wander; **2000-9000** at the workstation (the farmer harvests ripe wheat within its area and replants); **9000-11000** gather at the bell; **11000-12000** wander and eat; **12000-24000** asleep, **lying** in the bed (sleeping pose). Doors open and close as in 1.6.4. Children (part 9) wander, play 3000-6000 and 10000-12000, then sleep. |
| 4.9 | Nitwit (1 in 12 births; try to get one in part 9) | no job, does not claim workstations, no levels, eats 8 points a day (2 bread) |

## 5. Needs (Testville; read the needs tab after each dawn)
Do each row as a pair: **bad example -> cross with the hint**, then **fix it -> tick at the next dawn**. Run a fast day between steps.

### 5.1 Home: bed, space, decor
| id | build | expected |
|---|---|---|
| 5.1.1 | The villager has no claimed bed, or sleeps somewhere else | Bed: cross |
| 5.1.2 | Room 2x2 floor, 3 high, roofed, with the bed | Space: cross, "Home too small: 4/12 floor per bed" |
| 5.1.3 | Room **3x4, 3 high** | Space: **tick (12/12)**. If it shows 10/12, the bed's own cells are not counted: report it (Appendix C, item 1). |
| 5.1.4 | Room 3x4 but **2 high** | 6/12 (2-high cells count half): cross |
| 5.1.5 | Room **4x6, 2 high** | 12/12: tick |
| 5.1.6 | 3x4, 3 high, with **two** beds (two villagers) | 6/12 each: cross for both |
| 5.1.7 | Remove one roof block (sky above a floor cell) | "Bed is not in a room": space cross |
| 5.1.8 | Room bigger than 256 floor cells, for example 17x17 | "Bed is not in a room". Bigger is never better: 12/12 is the cap. |
| 5.1.9 | Roof 9 or more blocks above the floor (with a 3-high room under it) | every cell must have a non-air block within 8 above, so this is "not in a room" |
| 5.1.10 | Decor: **50 carpets**, nothing else (take out the torch and the glass) | Decor 1/2: cross |
| 5.1.11 | Add **one** flower pot with a flower | 2/2: tick |
| 5.1.12 | Category by category, check each counts once: carpet; potted plant (an empty pot does not count); painting or item frame **with an item** (an empty frame does not count); glass or a pane in a wall; any light source (torch, glowstone); furniture (stairs, slab, fence, trapdoor, chest, crafting table) inside the room; jukebox or note block | each adds one category. With 4 or more the home is "well decorated" (it feeds happiness, part 8). |

### 5.2 Food
| id | do | expected |
|---|---|---|
| 5.2.1 | Villager with an empty inventory (summon a new one, give it no bread) | Food: cross after the evening meal |
| 5.2.2 | Drop 1 bread near it | 4 points (adult ration): tick |
| 5.2.3 | Drop 3 wheat only | it makes 1 bread in its inventory: tick |
| 5.2.4 | Drop 4 carrots, or 4 potatoes | tick (1 point each). Two carrots: cross. |
| 5.2.5 | Child | 2 points are enough |
| 5.2.6 | Give one villager 8 bread (32 points) and another none; let them meet at the bell | the rich one throws food to the poor one (>= 24 gives to < 12) |
| 5.2.7 | Farmer with more than 32 wheat | shares wheat with others |

### 5.3 Social
| id | do | expected |
|---|---|---|
| 5.3.1 | 3 villagers at the bell during 9000-11000, beds within 32 blocks of each other | Social: tick (>= 2 others within 6 blocks of the bell, and >= 2 other claimed beds within 32 blocks) |
| 5.3.2 | Only 2 villagers in the village | Social: cross (only one other) |
| 5.3.3 | Move one villager's house 40 blocks away (its bed claim with it) | that villager: cross ("lonely": fewer than 2 claimed beds within 32) |
| 5.3.4 | Break the bell | "Couldn't reach the bell": cross for all |

### 5.4 Freedom
| id | do | expected |
|---|---|---|
| 5.4.1 | Normal Testville | Freedom: tick (bed, job site and bell in one walkable area of >= 64 cells) |
| 5.4.2 | **1x1 trading cell:** wall a villager in with its workstation and bed | Freedom: cross |
| 5.4.3 | Fence off the house with a **fence gate** as the only way out | Freedom: cross (gates are walls for villagers; only guards pass them) |
| 5.4.4 | Replace the wooden door with an **iron door** (no button) | Freedom: cross. Back to wood: tick. |
| 5.4.5 | Put the workstation on a 2-high step (no stairs) | cross (a step can go only 1 block up or down) |
| 5.4.6 | A closed, roofless 7x9 pen with the bed, workstation and bell inside (about 63 standable cells, give or take the block cells) | cross; at 9x9: tick (the threshold is 64 cells) |

### 5.5 Role (work area around the workstation: S = 11x5x11, radius 5, y-1 to y+3; L = 17x5x17, radius 8; animals within 16 horizontally, +-4 vertically)
Test at least the **bold** rows, both tiers. The villager must also **reach the workstation during work time** on at least one day of
the cycle.

| profession | basic (from L2) - build this | advanced (from L4) - build this |
|---|---|---|
| **farmer** | 24 farmland, 16 of them planted, in S or L | 48 farmland, 2 crop kinds (wheat + carrots), a chest in S |
| fisherman | 32 water sources in L | 96 water sources, a chest in S |
| **shepherd** | 4 sheep within 16 | 8 sheep of 3+ colours |
| fletcher | 4 chickens | 8 chickens, a chest with gravel or flint in S |
| **librarian** | 10 bookshelves in S | 20 bookshelves + an enchanting table in S |
| cartographer | 1 item frame in S | 4 item frames holding maps |
| cleric | a cauldron in S | + 4 nether wart on soul sand in L |
| **armorer / weaponsmith / toolsmith** | an anvil + a furnace (furnace, lit furnace or blast furnace) in S | 3 furnaces in total + a supply chest in S |
| butcher | 4 cows, pigs, chickens or sheep | 8 animals of 2+ kinds |
| leatherworker | 4 cows or horses | 8 cows/horses + a chest in S |
| mason | a furnace in S | 3 furnaces + water in L |
| **guard** | part 10 | part 10 |

Bad examples: 9 bookshelves -> "No bookshelves nearby: 9/10"; 23 farmland; 3 sheep; bookshelves 6 blocks from the lectern (outside
S); 30 bookshelves count like 20 (no bonus above the target).

### 5.6 Family (bonus only)
| id | do | expected |
|---|---|---|
| 5.6.1 | After a birth (part 9) | parent and child: no "family" row as a requirement; happiness leisure +1 per family, up to +3 (part 8) |

## 6. Levels, progress, decay
| level | needs (to reach AND keep) | good days from the level below |
|---|---|---|
| 1 Novice | none | - |
| 2 Apprentice | bed + space, food, role basic | 1 |
| 3 Journeyman | + social, freedom | 2 |
| 4 Expert | + decor, role advanced | 3 |
| 5 Master | all + village happiness >= 60 | 5 |

| id | do | expected |
|---|---|---|
| 6.1 | Librarian in Testville with all L2 needs met: one fast day | **Apprentice** at dawn, and 2 new offers at once (2 offers per unlocked level) |
| 6.2 | Keep the L3 needs met | Journeyman after **2** good days. The progress bar shows 1/2 after the first. |
| 6.3 | Meet the L4 and L5 needs (H >= 60, part 8) | Expert after 3 more, Master after 5 more: **11 good days in total** |
| 6.4 | L1 villager with only bed, space and food (no role) | the bar stays put (no progress without the next level's needs); no warning |
| 6.5 | **Decay:** Journeyman, then break the bell (social is an L3 need) | Dawn 1: bad day, progress halves, warning "**2 days left before losing Journeyman**", angry particles while you are within 16 blocks. Dawn 2: "1 day left". Dawn 3: **Apprentice**, progress reset, its L3 offers are gone. |
| 6.6 | Same, but fix the bell after 2 bad days | the good day resets the count; no level lost |
| 6.7 | L1 villager with nothing met for 4 days | stays L1 (never below 1) |
| 6.8 | L4 villager with 2 of the 3 days toward L5, then one bad day | progress 2 -> 1 (halved) |
| 6.9 | **No catch-up:** L2 villager with all needs met, `/time add 72000` (3 days at once) | at most **one** evaluation: +1 day of progress, not 3 |
| 6.10 | Same for decay: L3 villager with a need broken, `/time add 72000` | at most **one** bad day, not 3 (no level loss) |
| 6.11 | Fly 20 chunks away for 2 in-game days, come back | nothing changed while away (an unloaded village does not age) |
| 6.12 | **Mourning slows progress:** kill one villager (part 9), then meet L2 needs for an L1 villager | progress +0.7 per good day, so Apprentice after **2** days, not 1 |
| 6.13 | Profession lock | a villager that reached L2 is locked (4.6 behaviour) even without a trade |

## 7. Economy: cycle, stock, prices
Prices depend on H (part 8) and on the adult count. Read both from the panel before you check a number. Formulas and tables are in
Appendix A. **Without a Ledger every player is a stranger and pays +50 %.** For the member numbers below, first build a Ledger and join
(part 11), or check the stranger column.

| id | do | expected |
|---|---|---|
| 7.1 | Note a librarian's offers on day 0 or 1 (`/time query day`) | Cycle = floor(day / 2). The panel shows "New offers in N day(s)". |
| 7.2 | **Buy out** its book | the row shows a red X; tooltip "Stock 0/3" |
| 7.3 | Save and quit, reopen (same cycle) | the **same** offers, and the book is still sold out (the roll is seeded by world seed, villager and cycle) |
| 7.4 | Live to the next even day (day 2) | new offers and full stock at that dawn; no restock earlier |
| 7.5 | **Worked rule:** block a villager's path to its workstation for the whole cycle (days 2 and 3) | at the day-4 dawn it keeps its old offers and stock (sold out stays sold out); the panel says "could not reach its workstation" |
| 7.6 | **Stock:** read the stock of the L1 book (table stock 3) at different H | H 0: 2. H 50: 3. H 80: 4. Formula: max(1, round(S x (0.75 + 0.75 x H/100) x (1 - mourning))). Wheat buy (S 16): H 0 -> 12, H 50 -> 18. |
| 7.7 | Sleep through the night yourself | dawn evaluation still runs once (levels, cycle) |
| 7.8 | (once, on purpose) `/time set 1000` on day 5 | the day counter goes back to 0 (1.6.4 behaviour), so the cycle goes back. Report what the offers do: no crash and no duplicated offers is the bar. |
| 7.9 | **Size curve:** grow Testville from 10 to 25 adults (summon; give them beds), compare the same offer | size +0 % at 10 adults, **+30 % at 25**, +50 % cap from 35. The panel shows "size +30 %". |
| 7.10 | **Happiness price:** same village, H from about 30 to about 80 (part 8) | the happiness part of the price falls: +10 % at H 0, -5 % at H 50, -20 % at H 100 |
| 7.11 | **Worked example** (10 adults, H 50, member): L1 librarian "9E -> bookshelf" | **9E** (9 x 0.95 = 8.55). Stranger: **13E**. |
| 7.12 | Same village: L1 farmer "buy 20 wheat" | member gives **19 wheat** per emerald (ceil(20 x 0.95)); stranger **29** |
| 7.13 | **Level factor:** L5 mason "4E -> 4 obsidian" at 10 adults, H 50 | 4 x 2.5 x 0.95 = 9.5 -> **10E** (member) |
| 7.14 | **Emerald blocks:** L5 librarian Sharpness V at 10 adults, H 50 | 46 x 2.5 x 0.95 = 109E, so **13 emerald blocks + a book** (ceil when the book takes the second slot). At 20 adults, H 50 (m 1.14): **15 blocks** (131E). |
| 7.15 | A sell offer over 64E without a book (for example L5 armorer gear) | floor(P/9) blocks in the first slot + P mod 9 emeralds in the second |
| 7.16 | **Smith supply:** sell 4 iron to an L2 armorer | the panel's village supply shows iron +4 |
| 7.17 | Click-to-fill | clicking an offer row moves the payment from your inventory into the slots; with too little it fills what it can |
| 7.18 | Old trade level-up | trading no longer unlocks new offers (the 1.6.4 trade level-up is off) |

## 8. Village happiness H (0-100, at dawn; the panel shows the total)
| part | max | rule |
|---|---|---|
| Needs | 50 | 50 x average over adults of (needs met / needs required for its next level; for an L5, its own level) |
| Safety | 25 | base 10; guards +10 at >= 1 per 8 villagers (pro rata below); +5 if the average guard morale is >= 40; no guards but a golem +5; each attack on a villager in the last 2 days -5 (down to -10); each mourning -5 (down to -10) |
| Leisure | 25 | bell reachable +5; well-decorated homes +6 x share; a jukebox that played in the village in the last day +4; garden (>= 8 flowers within 16 of the bell) +4; families +1 each, up to +3; nitwits are alpha 2 (+0) |

**The highest H in alpha 1 is 97** (the nitwit leisure is not built yet). A Master needs H >= 60.

| id | do | expected |
|---|---|---|
| 8.1 | Testville as built, no guard, no golem, every villager with its next level's needs met | Needs 50 + Safety 10 + bell 5 = **65** |
| 8.2 | Add 8 flowers within 16 of the bell | +4 |
| 8.3 | Play a disc in a jukebox in the village during the day | +4 at the next dawn; gone a day later |
| 8.4 | Bring every home to 4 decor categories | +6 (half the homes: +3) |
| 8.5 | 1 guard per 8 villagers, morale >= 40 | Safety 10 + 10 + 5 = 25 |
| 8.6 | Half the villagers break one need | the needs part drops proportionally (for example 8 villagers, 4 at 2/3 of their needs: 50 x (4 x 1 + 4 x 0.67) / 8 = about 42) |
| 8.7 | Hit a villager (no kill) | -5 safety for 2 days; two hits -10, a third adds nothing |
| 8.8 | **Effects:** compare stock and prices at H about 30 and about 90 | more stock (x0.975 vs x1.425), lower prices (1.01 vs 0.83), **more rare offers** (rare chance 11 % vs 23 %). Leveling speed does **not** change. |
| 8.9 | Example total: 8 adults with 3/4 of their needs met; 1 guard at morale 50; bell, half the homes well decorated, jukebox, garden, 1 family | 37.5 + 25 + (5 + 3 + 4 + 4 + 1) = **79.5** (the rounding is open: Appendix C, item 4) |

## 9. Mourning, death, zombies, breeding
| id | do | expected |
|---|---|---|
| 9.1 | Kill a villager (sword, or `/kill @e[type=villager,r=3,c=1]`) | panel: "**mourning -30 % for 7 days**"; safety -5 (and -5 more for the attack, if you hit it) |
| 9.2 | Kill a second one | -60 %. A third: still -60 % (two entries at most) |
| 9.3 | Next re-roll | stock x0.7 (or x0.4): the L1 book at H 50 is 2 (or 1, never below 1) |
| 9.4 | Wait 7 days | the entry ends; the stock is back at the next re-roll |
| 9.5 | `/difficulty hard`, `/summon zombie ~ ~ ~` next to a librarian at night (or let it happen) | the villager turns into a zombie villager: this counts as a death (mourning) |
| 9.6 | Cure it: splash Weakness + right-click with a golden apple; wait 2-5 min | it comes back with its **profession**, at **level - 1** (minimum 1), its mourning entry is **removed**, and it re-rolls at the next cycle |
| 9.7 | **Breeding:** two adults with 16+ food points each (4 bread each: 12 spare + tonight's 4), and a free unclaimed bed with 2 air blocks above it within 48 blocks | a baby appears; each parent loses 12 points. The baby is unemployed (or a nitwit, 1 in 12). |
| 9.8 | Same, but no free bed | no baby, however many doors there are (the 1.6.4 door rule is off) |
| 9.9 | Same, but only 8 points each | no baby |
| 9.10 | Iron golems in a large village (21+ doors, 10+ villagers) | still spawn by the 1.6.4 rule, at most population/10 |

## 10. Guards (Testville at `/difficulty normal`: monsters spawn on the dark superflat; World N for a natural village)
| id | do | expected |
|---|---|---|
| 10.1 | Place a guard post in the village; an unemployed villager claims it | a guard (humanoid body, armour layers). Health **20** at L1 (24/28/32/40 at L2-L5). Gear with no smiths: **leather + wooden sword**. |
| 10.2 | Daytime 2000-12000 | stands at the post or walks inside the village |
| 10.3 | **No exit:** wall the village with no gap (`/fill ... cobblestone hollow`, walls 3 high), keeping every cell within radius + 2 of the centre (for Testville: a square of half-width 22 around the plaza; its corners stay within 34 blocks) | guard role cross, "**No way out of the village**" |
| 10.4 | Open a 1-wide gap, or put in a wooden door or a fence gate | tick at the next dawn ("any walkable route counts": no special block) |
| 10.5 | Put in an iron door or a trapdoor instead | still a cross |
| 10.6 | Guard post in an enclosed hut cut off from the bell's area | cross ("post in the main component") |
| 10.7 | **Night patrol** 13000-23000: an open village with dark land around it | the guard leaves through the gap or gate, goes to dark spots (block light < 8) up to radius + 24 from the centre, hunts within 12 of the spot, comes back at dawn |
| 10.8 | Watch its range | it never goes farther than radius + 32; under 40 % health (8 of 20 at L1) it goes home |
| 10.9 | Targets | it attacks zombies, skeletons, spiders, cave spiders, witches and slimes (16 blocks; 24 while hunting). It **ignores creepers**, and endermen unless one attacks it. Zombies, skeletons, spiders and witches attack guards; creepers do not go for them. |
| 10.10 | **Morale** (panel): starts at **50**; each kill +10; each dawn -15 | for example 2 kills in a night: 50 + 20 - 15 = 55 at dawn |
| 10.11 | **Torch spam:** light everything within radius + 24 (or `/difficulty peaceful`) | morale 35, 20, 5, 0 over 4 dawns. Below 30: no patrol (stays at the post), damage x0.8, role need cross. Then 3 bad days and the guard **loses a level**. |
| 10.12 | Morale 70+ (many kills) | damage x1.15, speed x1.1 (it looks faster) |
| 10.13 | Advanced role | morale >= 60 + a chest in S of the post (armoury) |
| 10.14 | **Gear from smiths:** best armorer level -> armour (none or L1 leather, L2-L3 chain, L4 iron, L5 diamond); best weaponsmith level -> sword (none wooden, L1-L2 stone, L3-L4 iron, L5 diamond) | upgrades happen at **dawn**, paid from the village supply |
| 10.15 | Armorer at L4, **24 iron** in a chest within 5 blocks of the blast furnace (S box), 1 guard | next dawn: the chest's iron is **gone**, the supply shows it, the guard wears **iron** (24 iron spent). Iron blocks count as 9 iron each. |
| 10.16 | Armorer L4 but only 7 iron supply | no upgrade; the guard keeps its tier until there is enough (chain 8, iron set 24, diamond set 24 diamonds, iron sword 2 iron, diamond sword 2 diamonds; leather, wood and stone are free) |
| 10.17 | Kill a geared guard | it drops **no gear** (drop chance 0) |
| 10.18 | **Loot trades:** an L3 guard with string in its offers | its stock is the smaller of the table stock and the string its kills gave. With no spider kills: sold out. |
| 10.19 | Guard in the happiness | at 1 guard per 8 villagers +10 safety, +5 if the average morale is >= 40 (part 8) |

## 11. Ledger, Consul, Kings, kingdoms (single player)
| id | do | expected |
|---|---|---|
| 11.1 | Place a Ledger in a 3x4 room | no Consul (the room needs >= 40 floor blocks and a bell within 16 blocks) |
| 11.2 | Ledger in a **5x8** roofed room (40 floor blocks), bell within 16 blocks, inside the village | an unemployed villager claims it and becomes the **Consul**. Only one per village: a second Ledger is ignored. |
| 11.3 | Right-click the Ledger (or the Consul) | the UI opens: village overview (happiness, population, mourning, size price multiplier, guard morale) and the villager list with each one's needs (ticks/crosses, hints, days to the next level or to decay) |
| 11.4 | **Join** as the first player | you are **King** (the first claimer) |
| 11.5 | Rename the village to "Testville" | the name shows when you enter the village, in the UI, and on maps (report if maps do not show it yet) |
| 11.6 | Compare prices before and after joining | before: stranger (+50 %, for example 13E bookshelf); after: member (9E) |
| 11.7 | Break the Ledger | the village has no Ledger: everyone is a stranger again (+50 %). Note whether the members list survives a re-placed Ledger. |
| 11.8 | **Kingdom:** create the kingdom "Northreach" at Testville's Ledger, then at a second village's Ledger join "Northreach" | both villages show "**Testville, Northreach**"-style names. Create/join by name only (the kingdom-wide view is alpha 2). |
| 11.9 | Be a member of 3 villages | allowed (any number) |
| 11.10 | Save, quit, reopen | name, Kings, members and kingdom are all still there (`mcrs_villages.dat`) |

## 12. Multiplayer (two players: "King" and "Stranger"; a dedicated server and once Open to LAN)
| id | do | expected |
|---|---|---|
| 12.1 | Server with VOX on (`server.properties`), both join | the trading screen and needs tab work for both; no disconnect |
| 12.2 | King joins the Ledger first | King is King; Stranger is not a member |
| 12.3 | Both open the **same** librarian | same offers. Stranger pays **+50 %** (for example 9E vs 13E). No other per-player price difference. |
| 12.4 | King buys the last book while Stranger has the screen open | Stranger's row turns sold out (shared stock) |
| 12.5 | Stranger opens the Ledger | can **view**; rename and member editing are refused (greyed out, or the server says no) |
| 12.6 | King adds Stranger as a **member** | Stranger now pays member prices; can still view only |
| 12.7 | King makes Stranger a **King** | Stranger can rename and add or remove Kings and members. Report what happens if the last King removes himself (Appendix C, item 8). |
| 12.8 | Stranger joins a second village's Ledger first | Stranger is King there and King is the stranger |
| 12.9 | Both stand near the village at dawn | one evaluation, not one per player |
| 12.10 | One player sleeps, the other is awake | 1.6.4 sleeping rules (the night is not skipped unless both sleep); the evaluation still runs at dawn |
| 12.11 | Server with `villager-overhaul=false`, both clients with their own switch on | both see 1.6.4 villagers and the 1.6.4 trading screen (the server decides) |

## 13. Persistence, performance, visuals
| id | do | expected |
|---|---|---|
| 13.1 | Save, quit, reopen at each level | levels, progress, bad days, claims, inventory, offers, stock, morale, supply and mourning are unchanged |
| 13.2 | A village of 30 villagers: watch F3 at dawn | no visible hitch when the dawn evaluation runs (budget: under 1 ms extra on the peak tick) |
| 13.3 | Normal daytime fps and tps in the 30-villager village | the same as with VOX off (A/B with the master switch) |
| 13.4 | Visuals | sleeping pose; angry particles only on bad days and only within 16 blocks; the 1.6.4 looks for the 5 old professions; placeholders for the rest; the guard's armour sits right on its body |

## 14. Switches off = vanilla (do last; use copies of World T)
| id | switch off | expected |
|---|---|---|
| 14.1 | **Master** | 1.6.4 villagers: 1.6.4 trades (the old `Offers`), the 1.6.4 trading screen, door-based breeding, no needs tab, no sleeping in beds, no guards' AI (a guard becomes a plain villager with its family look). VOX blocks stay and work; their recipes are gone. Turn it on again: everything comes back as it was (2.1.7). |
| 14.2 | **Needs & Levels** only | no needs tab and no level changes. Report what the levels and offers become (PLAN.md does not say: Appendix C, item 5). |
| 14.3 | **Village Economy** only | no bi-daily re-roll and no size or happiness prices. Report what pricing and stock do (Appendix C, item 5). |
| 14.4 | **Village Happiness** only | no H in the panels, no mourning; prices and stock use a neutral value. Report what you see. |
| 14.5 | **Guards** only | guard posts are not claimed; existing guards become (report what); no smith gear upgrades |
| 14.6 | Each part off, then on again | no data lost: levels, offers and morale come back |

---

## Appendix A - number tables

**Price multiplier m** = size x happiness factor, clamped to 0.7-1.65 (members; strangers +50 %).
| adults | <= 10 | 15 | 20 | 25 | 30 | >= 35 |
|---|---|---|---|---|---|---|
| size | 1.00 | 1.10 | 1.20 | 1.30 | 1.40 | 1.50 |

| H | 0 | 25 | 50 | 75 | 97 (alpha 1 max) |
|---|---|---|---|---|---|
| happiness factor 1.10 - 0.30 x H/100 | 1.10 | 1.025 | 0.95 | 0.875 | 0.809 |
| stock factor 0.75 + 0.75 x H/100 | 0.75 | 0.94 | 1.125 | 1.31 | 1.48 |
| rare chance 5 % + 20 % x H/100 | 5 % | 10 % | 15 % | 20 % | 24 % |

- Sell price = round(E x m x level factor) emeralds. Level factor: L1-L3 x1, **L4 x1.5, L5 x2.5**.
- Buy = ceil(n x m) items per emerald, at most 64.
- Over 64E: floor(P/9) emerald blocks + (P mod 9) emeralds; with a book in the second slot: ceil(P/9) blocks.

**Librarian book levels** (highest offered) by villager level, and base price E = (6 + 8 x book level), x2 for a rare book:
| enchantment max | L1 | L2 | L3 | L4 | L5 |
|---|---|---|---|---|---|
| 5 (Sharpness, Smite, Bane, Efficiency, Power) | I | II | III | IV | V |
| 4 (Protection kinds, Feather Falling) | I | II | III | III | IV |
| 3 (Unbreaking, Respiration, Thorns) | I | II | II | II | III |
| 2 (Knockback, Fire Aspect, Punch) | I | I | I | I | II |
| single level (Aqua Affinity, Flame) | - | - | - | yes | yes |
| rare, only via the rare roll (Silk Touch, Infinity, Fortune, Looting) | - | - | - | yes | yes |

Book stock before the stock factor: 3 at L1-L3, 2 at L4, 1 at L5. Offers: 2 per unlocked level, 3 books at L5. Luck of the Sea and Lure
only with the fishing backport on.

**Guards:** health 20/24/28/32/40; damage 3 + weapon + (level - 1); morale 50 at start, +10 per kill, -15 per dawn.
**Mourning:** 7 days, -30 % per entry, two at most (-60 %).

---

## Appendix B - cheap pure-function unit tests for the builders (`vox_ext/*`, no world)
| # | test name | inputs | expected |
|---|---|---|---|
| 1 | `size_curve_gentle_capped` | adults 0, 10, 11, 25, 35, 60 | 1.00, 1.00, 1.02, 1.30, 1.50, 1.50 |
| 2 | `price_mult_clamped` | (adults, H) = (10, 50), (35, 0), (10, 100) | 0.95, 1.65, 0.80 |
| 3 | `sell_price_rounds_and_level_factor` | (E 9, m 0.95, L1), (E 4, m 0.95, L5), (E 46, m 1.14, L5) | 9, 10, 131 |
| 4 | `buy_count_ceil_and_cap` | (20, 0.95), (20, 1.425), (48, 1.65) | 19, 29, 64 |
| 5 | `stranger_surcharge` | bookshelf 9E at m 0.95, stranger | 13 |
| 6 | `emerald_block_split` | (P 131, book in slot 2), (P 131, slot 2 free), (P 64, free) | (15 blocks, -), (14 blocks, 5 E), (64 E, no blocks) |
| 7 | `book_max_level_table` | M 5, 4, 3, 2 at t = 1..5 | I-V; I II III III IV; I II II II III; I I I I II |
| 8 | `book_price` | (Sharpness III, L3, m 1.14), (Protection III, L4, m 1.14), (Fortune III rare, L5, m 1.14) | 34, 51, 171 |
| 9 | `stock_after_happiness_and_mourning` | S 3 at (H 0), (H 50), (H 100), (H 50, mourn 0.3), (H 50, mourn 0.6); S 1 at (H 0, mourn 0.6) | 2, 3, 5, 2, 1; 1 (never 0) |
| 10 | `room_space_score` | (3-high 12, 2-high 0, beds 1), (0, 24, 1), (12, 0, 2), flood of 257 cells, an uncovered cell | met 12, met 12, unmet 6, NotARoom, NotARoom |
| 11 | `decor_counts_categories_once` | {carpet x50}, {carpet, potted plant}, {carpet, pot, painting, window} | 1 unmet, 2 met, 4 well decorated |
| 12 | `level_progress_and_decay` | L1 good day; L2 two good days; L1 good days at mourning 0.3; L3 three bad days; L3 two bad days + one good; L1 four bad days; L4 at progress 2 + one bad day | L2; L3; L2 after day 2 (0.7, 1.4); L2 with progress 0; L3 with the count 0; L1; progress 1.0 |
| 13 | `happiness_total` | the 8.9 example; safety with 3 attacks + 3 mournings; no guards + a golem | 79.5 (as rounded); 10 - 10 - 10 floored as designed; 15 |
| 14 | `morale_and_thresholds` | 50 then 4 dawns without kills; 2 kills then a dawn; damage multiplier at 29, 30, 69, 70 | 35, 20, 5, 0; 55; 0.8, 1.0, 1.0, 1.15 |
| 15 | `guard_gear_tier_and_cost` | armorer none/1/2/3/4/5; weaponsmith none/1/2/3/4/5; supply 7 iron for chain; 2 iron blocks + 3 iron in a chest | leather, leather, chain, chain, iron, diamond; wood, stone, stone, iron, iron, diamond; no upgrade; 21 iron |
| 16 | `cycle_and_roll_seed` | day 0, 1, 2, 3; roll(seed, uuid, c) twice; c vs c+1 | 0, 0, 1, 1; equal; different (for a fixed sample) |

---

## Appendix C - open points PLAN.md leaves undecided (write down what the game does)
1. Room flood: do the bed's own 2 cells count as floor? (If not, a 3x4 room gives 10/12 and the user's "3x4 is enough" fails.)
2. Stranger +50 %: before or after the 0.7-1.65 clamp? At 35 adults and H 0 that decides 1.65 vs 2.475.
3. Safety floor: attacks -10 and mourning -10 on a base of 10. Is safety clamped at 0?
4. H rounding: the network field is a `u8`, so 79.5 becomes 79 or 80?
5. Each part switch off (Needs & Levels, Economy, Happiness, Guards) with the master on: what do offers, prices and existing guards fall
   back to?
6. `/time set` resets the 1.6.4 day counter, and with it `c = floor(day / 2)`. Should the cycle use the total world time instead?
7. Social without a bell (old villages): is it always unmet until a bell is placed?
8. Ledger: can the last King remove himself, and does the member list survive a broken and re-placed Ledger?
9. A villager from `/summon` or a spawn egg with a `Profession` tag: is it "spawned under VOX" (no family limit) or converted (family
   limit)?
