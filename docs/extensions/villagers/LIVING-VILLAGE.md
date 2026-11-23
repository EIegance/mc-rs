# Living Village - daily life, society and events (VOX alpha 2/3 design, 2026-11-11)

Input: `PLAN.md` (0-7), `GUARDS-DESIGN.md`, `docs/decisions/pending/villager-balance-review.md`, the user's 16 rounds
(`U:/mcwt/reports/villager-design-answers.md`, binding). Design only; every number is **tunable** (`villagers.properties`).
User goal: villagers "really feel alive and fun to interact with, have cool AI events, but without requiring micromanaging; a player's
only purpose is to build up villages and infrastructure; the village should be capable of running itself".

## 0. Four principles
1. **Show layer over the simulation.** The PLAN already computes flags (worked, met, ate, slept), needs and happiness. This doc mostly
   makes that state VISIBLE (walks, carried items, sounds, ceremonies) instead of adding rules. No new need, no new happiness input
   outside round 7 (needs, safety, leisure; never player gifts).
2. **Links are bonus-only.** A missing profession or building never blocks or decays anything beyond the PLAN's needs. Each link
   that works adds something. A village left alone is stable; a village the player builds for gets better.
3. **The player builds, the Consul asks.** Villagers never need hand-feeding, job assignment, herding or restocking. They tell the
   player what to build next (section 4).
4. **1.6.4 look.** Old villager textures and model, 1.6.4 particles and sounds only (`heart`, `happyVillager`, `angryVillager`,
   `note`, `crit`, `enchantmenttable`, `splash`, fireworks; `mob.villager.yes/no/haggle`, `random.anvil_use`, `mob.sheep.shear`...).

## 1. A day in the village (ticks; PLAN 1.2 stays the frame, each villager shifts +-600 ticks by UUID hash so nobody moves in lockstep)
Work time is a cycle of 2-4 **beats** per profession: stand at the workstation, walk to an **interest point** of the work area
(cached by the dawn job, section 6), **haul** the product to its receiver, repeat. A beat lasts 400-1200 ticks.

| who | dawn 0-2000 | work 2000-9000 (beats) | gather 9000-11000 (bell) | evening 11000-12500 | night | the player sees / hears |
|---|---|---|---|---|---|---|
| Farmer | in the field from 1000 | harvest + replant (PLAN), re-till trampled soil, compost spare seeds -> bone meal on own crops, haul wheat to the larder | throws food to the hungry (1.14) | meal at home | sleep | hoe or wheat in hands, composter filling up, green sparkles on crops |
| Fisherman | first one up (500): fishes at first light | fish at the shore cell of its water (rod + bobber), haul fish to its barrel / the larder, string to the fletcher | shows the catch | mends the rod at the barrel | sleep | rod cast, `random.splash`, barrel opening with the user's sounds |
| Shepherd | counts the flock | shear (wool regrows as vanilla), dye one sheep a day toward a missing colour, weave at the loom, wool to the leatherworker | chats | meal | sleep | shears / wool block carried, `mob.sheep.shear`, the flock slowly turning colourful |
| Fletcher | gathers feathers at the coop | fletch at the table, knap flint, haul arrows to the guard post | chats | meal | sleep | arrow / feather in hands, a bundle left at the post |
| Librarian | late riser (starts 3000), reads at home | at the enchanting table (the book opens for it, glyph particles), walks the shelves with a book, writes the chronicle | **story time**: children sit around it | reads by a light | sleep | open book, glyphs, a ring of children |
| Cartographer | **survey walk** along the village edge with a map | draws at the table, checks its framed maps, briefs the Consul at the Ledger | chats | meal | sleep | map in hand, a villager seen far out at the border at sunrise |
| Cleric (day) | visits mourners, tolls the bell once per open mourning | brew (bubbles, smoke), tend nether wart, **rounds**: walk to hurt villagers / guards and splash regeneration | leads funerals and weddings | blesses the patrol at muster | sleep, or below | potion in hand, `witchMagic`/`mobSpell` particles, hurt guards being healed |
| Cleric L4+ (night, round 16) | returns with the patrol, no sleep need that night | as above (shorter day) | as above | joins a patrol at muster (1 per patrol) | marches behind the Optio, splashes healing / strength / speed | a robed figure in the formation, splash particles in the dark |
| Armorer | fetches ingots from the supply chest | kiln (lava pops, glow), anvil hammering, carries ingot -> armour piece | chats with smiths | **muster**: hands the dawn job's armour upgrades to guards at the bell | sleep | sparks (`crit`), quiet `random.anvil_use`, a guard visibly getting its iron |
| Weaponsmith | fetches ingots | grindstone sparks, sharpens, inspects the guards' drill at the post | chats | muster: hands over swords | sleep | sword in hand, sparks |
| Toolsmith | - | smithing table, then **tool rounds**: brings a hoe / rod / shears / pick to one worker; re-hangs doors zombies broke | chats | meal | sleep | tool carried across the village, a door coming back |
| Butcher | feeds the pen (wheat from the farmer; animals breed up to the role target + 2) | culls above the target, chops at the butcher block, meat to the larder, leather to the leatherworker | grills at feasts | meal | sleep | meat / leather carried, `iconcrack` bits, a pen that keeps itself full |
| Leatherworker | - | washes hides at the cauldron (splash), **fittings**: visits one villager a day (hearts) | chats | meal | sleep | leather / tunic carried, the fitted villager's hearts |
| Mason | walks the walls | stonecutter (stone bits, `dig.stone`), **repairs** logged mob damage, 1 block per trip (section 4) | chats | meal | sleep | brick / stone carried, creeper holes closing over a few days |
| Guard | back at 23000, **sleeps 23500-5000** (gap G1) | 5000-9000: drill in pairs at the post (swings, no damage), one guard per village exit on **gate duty** | **night-watch story** (section 3) | meal, 12000 **muster** at the bell: Centurion in front, gear hand-out, march out through the gate | patrol groups 13000-23000 (GUARDS B) | crests and bands, formation leaving at dusk and returning at sunrise |
| Consul | reads the dawn report at the Ledger | **rounds**: visits up to 3 villagers with unmet needs, then the Ledger (book and quill) | rings the bell, **announces** the top project (section 4) | leads ceremonies, forms patrols at dusk (round 15) | sleep | bell + a bubble with the project's icon; the village visibly "has a boss" |
| Nitwit | sleeps until 3000 | loafs: sits on seats near the bell, watches the smiths, naps in the garden, plays with children, dances at a playing jukebox | centre of the crowd (this is its leisure score, PLAN 1.6) | last one out (bed at 13500) | sleep | sitting pose, `note` particles, villagers around it going "yes" |
| Children | wake, jump on beds (1.14) | play 3000-6000: tag, hide and seek, "guards and zombies"; follow a worker for a while (apprentice); take the golem's rose (vanilla) | story time | play 10000-12000, wave the patrol off at the gate | sleep | running packs, laughter-pitch `villager.idle`, a child shadowing the smith |
| Unemployed | - | **porter**: carries hauls for others so links work in small villages; waits at the Ledger | chats | meal | sleep | a bubble with a workstation icon: "wants a job" |

- **Seen state:** one metadata short per villager (index 18: activity u8 | emote u8), sent on change only. The client derives the
  pose (sit, sleep, swing, head down), the held item (drawn in front of the folded arms; guards hold it normally), particles and
  sounds from it. **Emote bubbles** are small icons above the head (an item sprite, heart, anger, note, bed, bread, bell), no text.
- **Names:** every villager gets a name from `hash(UUID)` and a name table: "Journeyman Librarian Livia" in the trade title, the
  Ledger list, the chronicle and on crosshair look-at. Zero bytes stored.
- **Friends:** each adult has one friend among its neighbours (hash). Friends pair up at the bell and walk home together.
- **The bell is a centre, not a place (VOX-LIFE, user playtest 0.7.16 item 15):** the bell only defines the centre of the **meeting area** (open ground
  within `plaza.radius`). The gather AND the evening meal stand on the area's spots, which are spread by farthest-point sampling (4+ blocks from the bell,
  `plaza.spot-spacing` apart); the spots come in rounds of one spot a group, each round far from itself and from the round before, so the groups stand at
  opposite sides of the area and, small groups facing each other, move to the far side every `plaza.mingle-ticks`. Elders and reading librarians sit in their group's circle; the food roles face the nearest customer, not the bell; the free-time
  "sit" beat, the friends' meeting spot and the children's play pack use an area cell too. Nothing falls back to the bell block when a spot is given up (the
  villager wanders); only a village with no open ground round the bell keeps the alpha-4 walk to it. Villagers go to the bell itself only for a purpose: the
  Consul ringing it, the guards' muster and event shows, the chest deposit, and the **alarm / a player's ring** (run to the bell, as before).
- **The farmer works like 1.14's `HarvestFarmland` (VOX-LIFE, item 16):** one look over the field list queues the cells that need work; the farmer takes the
  queued cell nearest to itself (it sweeps a row, then steps to the next), walks there, works from about a block away facing the crop (harvest and replant /
  plant / bone meal at level 3), waits a short cooldown (`farm.check-ticks / 2`), and drops a cell it cannot make headway to after 80 idle ticks. No crop is
  trampled (farmland stays farmland). When a new look finds no work it composts and rests as before.

## 2. One society: who supplies whom
Three shared stores, all counters in `mcrs_villages.dat` (no item scans): the **larder** (food points; the round 3 "village food
stock"), the **armoury supply** (iron, diamonds; PLAN 1.8) and the **loot shelf** (guard drops; PLAN 1.8 loot count).

| flow | giver -> receiver (carried) | runs alone | gets better when the player builds |
|---|---|---|---|
| Food | farmer (bread, vegetables), fisherman (fish), butcher (cooked meat) -> larder -> anyone whose own inventory is short at the evening meal; nitwits and children eat from it first | yes: farmers replant, pens refill, nobody starves because a throw missed | more fields, water, a pen; each barrel within 8 of the bell or a composter = +64 larder capacity (base 64); 3 food kinds = "good meals", Leisure +3 inside the 25 cap |
| Animals | farmer -> butcher / shepherd / fletcher (wheat, seeds) | pens breed up to their role target once a first pair exists | a bigger fenced pen, a second kind |
| Clothing | butcher (leather) + shepherd (wool) -> leatherworker -> every villager (PLAN 1.14 buff) | buff as planned | with both suppliers the buff also covers guards (+1 armour) |
| Arms | armoury supply -> armorer / weaponsmith -> guards at muster; fletcher -> guard post (arrows) | tier upgrades as PLAN 1.8 | supply chests, more furnaces; a tower (alpha 3: archers use the arrows) |
| Tools | toolsmith -> farmer, fisherman, shepherd, mason | link bonus | - |
| Loot | guards -> cleric (flesh, spider eyes), fletcher (string), their own loot trades | yes | more guards, more patrols |
| Care | cleric -> hurt villagers (day), patrols (night); leads funerals | yes | nether wart, a cauldron (the role needs) |
| Upkeep | mason + toolsmith -> the village (repairs) | yes, slowly | more masons = faster |
| Knowledge | librarian -> children (story time), Consul (chronicle); cartographer -> Consul (survey) | yes | shelves, framed maps |
| Order | Consul -> everyone (projects, patrol groups, ceremonies) | yes | a Ledger hall |

- **Link rule (one rule, cheap):** a link counts for a cycle when the giver worked and one haul reached the receiver's workstation
  or store (a flag set by the haul beat). Each counted link gives the receiver **+10 % stock** on its offers next cycle, up to +30 %.
  The trade tooltip says why ("+1: fresh leather from the butcher"). No link: the PLAN's numbers, never less.
- **Smart job choice:** an unemployed villager prefers the reachable free workstation of the profession the village has fewest of
  (ties: nearest). Villages balance themselves instead of becoming five farmers.
- **Growth pays back:** the size curve (round 4) makes big villages pricier; links, more patrols, the market and village tiers
  (section 3) are the reward side of growing.

## 3. Events (an event director per village picks at most ONE major event per day at dawn; small ones are free-running beats)
Effects stay inside existing levers (stock, rare chance, morale, mourning days, the capped Leisure part). Most events are outputs.

**Gatherings (bell, festival, feast, funeral) - user decision 2026-11-23: attendance "most, by need".** Most villagers attend; those busy with urgent work (the harvest, guard duty, sickness, a crafting job) stay away; a big village spreads over 2-3 open spots (the meeting area grows along the open ground until every attendee has a seat of its own, 2 blocks from the next, and a crowd past the seats stays at its own place). The bell may hang anywhere (under a beam, on a post, on a wall): the gathering is made on the floor cells under and round it, never at the bell block. First slice (VOX-BELL-SPREAD): a villager with the goods of a work visit (`flag::CARRY`) skips the gather and the seat limit decides the rest; the urgent-work, sickness and show attendance rules for the shows (`events.rs`) are still to do with the shared places service.

| event | trigger | what happens | effect / tie | cost |
|---|---|---|---|---|
| **Morning bell + announcement** | daily, gather time, a Consul exists | the Consul rings the bell and shows the top project's icon; villagers face it | tells the player what to build | none |
| **Market day** | the first day of each bi-daily cycle (re-roll) | traders stand at the bell (or at **stalls**: a barrel or chest under a wool/slab canopy within 12 of the bell) holding their best new offer; holders of a rare offer sparkle | answers "check if he has it" (round 4) without a door-to-door walk; members also get an "offers this cycle" list at the Ledger (review 9) | reuses the gather goal |
| **Night-watch story** | a patrol came back with >= 3 kills | at the bell the patrol stands in the middle, children and nitwits around; bubbles show mob-head icons of the kills | shows guard morale and what lives outside the walls | none |
| **Muster / march-out** | every dusk with >= 1 patrol | section 1; the Centurion leads, a cleric blesses | makes gear tiers and ranks readable | none (GUARDS B) |
| **Promotion** | a rank changes in the dawn job (round 15) | at gather: guards in a line, the Consul in front, `random.levelup`, one firework | chronicle entry | 1 rocket entity |
| **Alarm bell** | a hostile within the village radius at night, or a siege start | the nearest awake villager rings the bell; villagers run home and close up, garrison guards converge | fewer deaths = less mourning | 1 flag per village, checked every 20 ticks |
| **Wedding** | the PLAN's breeding conditions are met (food + spare bed) | the pair becomes spouses (family, PLAN 1.3); at the next gather the cleric or Consul weds them at the bell: hearts, bell, friends around | the family Leisure bonus (existing) | none |
| **Birth** | the dawn after the wedding (or after a later breeding of the pair) | the baby appears in the parents' home; neighbours visit with `happyVillager` sparkles | population bounded by beds (PLAN) | none |
| **Funeral** | a death opened a mourning entry | next gather: slow bell tolls, heads down, the cleric leads; spouse and friend walk slowly and visit the bell during the mourning | with a cleric present the entry is 6 days instead of 7 (question 8) | none |
| **Harvest feast** | larder >= 80 % and 3 food kinds; at most once per 8 days | evening at the bell (or tavern) until 13500: the butcher grills, nitwits dance, a jukebox plays, fireworks at dusk | spends 25 % of the larder; everyone's food flag is met next day; Leisure +3 for 2 days (inside the cap) | one late bedtime |
| **Festival** | happiness >= 75 for 3 dawns; at most once per 16 days | a whole day: half work time, games at the bell, children run with fireworks, the market is open | the next re-roll draws its rare roll twice (question 8) | as the feast |
| **Project done** | a Consul project's need turns met (section 4) | at the next gather: bell, hearts, one firework, the Consul bows to the builders | chronicle entry; the next project appears | none |
| **Village tier-up** | Hamlet < 10 adults; Village 10+; Town 20+ with 6 professions, a Ledger and H >= 50; City 35+ with 10 professions, 2 patrols and H >= 70 | title on screen like the village name ("Oakham is now a Town"), fireworks | tiers unlock: market (Village), feast and festival (Town), ~~visitors and caravans~~ (struck) (City) | none |
| ~~**Visitors**~~ (struck, user 2026-11-14: "We're not doing visitors") | Town or larger; 1 in 6 days | **refugee family** takes spare beds when H >= 70; **bard** (note bubbles at the bell for a day); **pilgrim cleric** (heals); **kingdom caravan** (a villager with a chested donkey from another village of the same Kingdom) | refugees = growth without breeding; a caravan gives both villages +10 % stock that cycle | 1-3 entities, despawn at dusk |
| **Children's games / nitwit leisure / gossip** | free-running beats | tag, hide and seek, sitting, dancing; at the bell villagers swap one **news token** (death, birth, promotion, rare offer); the needs panel shows it as one line ("They say the librarian has Fortune III") | information only: no prices, no reputation (the 1.14 gossip stays out) | 1 byte per villager |
| **Weather** | rain or thunder | wanderers prefer covered cells; thunder cancels the gathering (the 1-of-2-days flag rule of review 5 covers it) | none | a path-cost tweak |

- **Chronicle:** the Ledger keeps the last 64 events (births, deaths with cause, weddings, promotions, projects, sieges, tier-ups,
  conquests) with names and days. This is the cheapest "the village has a history" feature (Dwarf Fortress in one list).

## 4. Zero micromanagement
**The village does this alone:**
- **Claims** beds, workstations and stalls the player places (PLAN 1.1, every 100 ticks).
- **Moves in:** at dawn a villager whose home fails space or decor re-claims a free bed in a room that passes; a locked worker
  takes a free workstation of its type with a better work area. At most one move per villager per 2 days; chronicle line.
  Without this the player has to break old beds to make villagers use a new house (gap G4).
- **Feeds itself** (larder), **replants**, re-tills its own fields, keeps its **pens** at the role target, shears and dyes.
- **Restocks** bi-daily (PLAN), forms patrols, hands out gear, promotes guards, picks jobs (smart job choice).
- **Repairs** (masons, toolsmiths): the village logs blocks destroyed inside its bounds by explosions, zombies (doors), endermen
  and fire (old id + meta, 256 entries per village) and puts them back, 1 block per mason trip. Blocks a player broke or placed are
  never touched; a logged cell the player has built on since is dropped.
- **Stays put while unloaded** (PLAN 1.5: no catch-up), so leaving a village never costs levels.

**The player's role: builder and patron.** Build homes, work areas, walls with a gate, a market, barrels for the larder, seats, a
garden, a Ledger hall, later barracks and towers (the user's schematics). As patron: found and name the village, join a kingdom,
bring the first animal pair, and supply the ingots and diamonds for the top gear tiers (question 4).

**Feedback (what to build next):**
- **Projects tab at the Ledger:** the dawn job groups every villager's unmet need by kind and place and lists the top 3 by
  villagers affected: "4 villagers have no bed", "Library: 6/15 shelves for 2 librarians", "The guards have no way out",
  "3 villagers want work: no mason, no cleric here", "No fish in the larder: a barrel near water". Each row shows have/want.
- **Show me:** a row's button outlines the measured thing in the world for 30 s: the room flood cells, the work-area box, the
  missing walk link. The player sees WHY a home is too small (review 8 hints become spatial).
- **In the world:** the Consul's announcement, a need icon over a villager the player looks at, the project-done celebration.
- Kings may pin one project to the top; nothing else is ever assigned by hand.

## 5. Gaps in the current plan, and additions ranked by fun per effort
**Gaps found (G):**
- G1 Guards patrol all night and stand at the post all day: they can never set the "slept" flag, so they fail Home: bed. Fix: the
  guard sleep window 23500-5000 counts.
- G2 Food for non-farmers depends on a 1.14 food throw at the bell; one jammed door starves a villager into decay. Fix: larder.
- G3 Role needs ask the player to breed and dye animals by hand (8 sheep of 3 colours) and keep them alive. Fix: pens self-maintain.
- G4 Claims are sticky: a better house stays empty. Fix: move-in.
- G5 Nearest-workstation job choice gives lopsided villages. Fix: smart job choice.
- G6 The Consul UI lists up to 30+ villagers x needs; nothing says what to build first. Fix: projects.
- G7 Deaths, level-ups, gear upgrades and re-rolls happen silently at dawn. Fix: muster, funeral, market, chronicle.
- G8 Nitwits, children and the unemployed have no visible life; the only leisure buildings are a jukebox and flowers.
- G9 Guard gear needs player ingots forever (round 6, binding): the one place a village cannot run itself. Question 4.
- G10 Everyone follows one clock to the tick. Fix: per-villager offsets and per-profession windows (section 1).

| # | addition | effort | fun | alpha |
|---|---|---|---|---|
| 1 | Names + chronicle | S | high | 2 |
| 2 | Projects tab + announcement + "show me" outlines + project-done celebration | M | very high | 2 |
| 3 | Move-in, smart job choice, guard sleep window (G1, G4, G5) | S | high (removes chores) | 2 |
| 4 | Activity/emote metadata, carried items, work beats for 6 professions (farmer, 3 smiths, librarian, butcher) | M | very high | 2 |
| 5 | Market day + Ledger offers list | M | high | 2 |
| 6 | Muster, march-out, promotion ceremony (with GUARDS B1/B2 and night clerics) | S on top of B | high | 2 |
| 7 | Alarm bell + run home | S | high | 2 |
| 8 | Larder + self-maintained pens (G2, G3) | M | medium, big for "runs itself" | 2 |
| 9 | Village tiers | S | medium | 2 |
| 10 | Remaining work beats, hauls, link rule, porters | M | high | 3 |
| 11 | Sitting, seats, tavern evenings, nitwit and children beats, friends | M | high | 3 |
| 12 | Weddings, births, funerals, night-watch story, gossip tokens | M | high | 3 |
| 13 | Feast + festival + fireworks | M | high | 3 |
| 14 | Repairs log (mason, toolsmith) | M | medium | 3 |
| 15 | ~~Visitors and kingdom caravans~~ (struck, user 2026-11-14) | - | - | - |
| 16 | Tower archers fed by the fletcher (with the user's defense tower schematic) | L | medium | 3+ |
| 17 | Desire paths: masons turn the most-walked grass into gravel (off by default, question 3) | M | medium | 3+ |

## 6. Performance guardrails (on top of PLAN 3; server perf is judged by tick-thread instructions)
- **No new scans.** Beats walk to interest points the dawn job already found while counting the work area (4 positions per
  villager, 48 B) and to known POIs (bell, partner workstation, stores). Projects are a sort of the existing `NeedReport` bits.
- **No audience, no show.** Beats, hauls and events run only while a player is within 64 blocks of the bell. Otherwise the PLAN's
  plain phase switch runs and event effects are applied as numbers at dawn. Link flags are then set from "giver worked".
- **Event director:** O(1) per village at dawn; a 20-tick check during an event window. One major event per village per day and one
  major event start per tick server-wide.
- **Paths:** every event reuses the gather goal with another target. At most 2 new paths per village per tick (queue), staggered
  by entity id; followers in a march use the GUARDS slot follow, not paths.
- **Client-side looks:** poses, bobber, sparks, sounds and bubbles come from the activity/emote bytes. No per-particle packets;
  metadata is sent on change, an emote at most once per villager per 10 s.
- **Entities:** fireworks <= 4 per event; visitors <= 3 per village; no item entities for hauls (the held item is a metadata slot).
- **Budgets:** steady state stays within PLAN 3 (+3 %) with no player near; a watched village of 30 villagers <= +5 % tick
  instructions; an event day peak <= +0.3 ms per tick. Bench: the PLAN's 3 x 30 world with one player parked at a bell.
- **Data:** per villager +6 B (activity, emote, friend, news); per village larder 2 B, chronicle 64 x 24 B, repairs log <= 256 x 12 B.

## 7. Questions for the user (questionnaire; recommendation first)
1. **Bubbles over villagers?** Icon bubbles, no text (an item, heart, bed, bread) / none, only particles and sounds / short text lines.
2. **Villager names?** Yes, Roman-flavoured to match Consul and Centurion (Aulus, Livia, Marcus) / yes, plain medieval English / no names.
3. **May villagers change blocks?** Only put back what mobs, explosions and fire destroyed, plus their own fields / also lay
   gravel paths where they walk most (option) / never.
4. **Guard gear without the player (G9)?** A slow village supply up to iron (about 1 iron a day per smith with the advanced work
   area, plus guard loot), diamonds always from the player / player ingots only, as round 6 / full self-supply.
5. **Animals?** Butcher, shepherd and fletcher keep their own pens stocked once the first pair is there / the player breeds them.
6. **Moving house?** Villagers move by themselves into a better free home or work area / only homeless villagers claim / Kings assign at the Ledger.
7. **Projects?** Top 3 asks from the Consul, a celebration when done, no reward beyond the need itself / plus a one-off rare
   offer for the builders / no projects, only the needs lists.
8. **How strong are events?** Mostly show, with small short buffs (funeral -1 mourning day, festival one extra rare roll, feast
   Leisure +3) / purely cosmetic / strong buffs.
9. **Market day?** Traders show their new offers at the bell or at stalls on re-roll day, plus the Ledger list for members /
   the Ledger list only / neither (walk door to door).
10. **Larder?** A shared village food store filled by farmers, fishers and butchers, capacity from barrels / personal inventories only (PLAN).
11. **Village tiers?** Hamlet, Village, Town, City by population, professions and happiness, unlocking events / titles only / none.
12. ~~**Visitors?**~~ **Answered 2026-11-14: no visitors.** Refugee families, a bard, a pilgrim cleric, kingdom caravans / refugees only / none.
