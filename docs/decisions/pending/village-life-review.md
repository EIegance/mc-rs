# Village life review: how a village's days should flow (Fable, read-only, 2026-11-15)

Asked by the user: "all the village systems, and ai, how they should live out their days ... should every day be the same for all
villagers, or do some villagers need different days for different duties, the logistics essentially". Design level only; ALPHA5.md (the
playtest asks V1-V15) and later slices build on it. Read: PLAN, LIVING-VILLAGE, the alpha-4 proposal, playtest 0.7.13, the 11-15 bug
audit, `world/vox/{schedule,beats,rules,food,larder,pens,guards,gear,events,walk}.rs` on `vox-alpha5-plan` @87f14428e.
Respected: no visitors, no market day, no bubbles, no names, no projects, no block changes beyond own fields, no player ingots for gear
(round 17), morale -15 / 2 dry nights, heart block = gather by day / alarm at night and may stop being a bell (no bell words in new text).

## 1. Answer in one paragraph
Not the same day for everyone, but one shared frame. Keep the five phases (wander, work, gather, meal, sleep): a player can learn them
and plan around them. Vary three things on top: **(1) profession hours** (who is up when), **(2) a duty of the day** inside the work
phase (what this villager does today), **(3) the village's day type** (ordinary, rest day, watch night, rain, mourning). All three are a
hash of (uuid, day, slot), the pattern `beats.rs` already uses: nothing saved, no Random draw, the same on reload.

## 2. What the code does today (so the gaps are concrete)
- `rules::activity` is one clock for every adult; the only variety is a +-600 tick offset per uuid and the A3-6 beats (a walk to a
  partner workstation, empty outcome). Guards alone have their own hours (`vox_guard_pick`: sleep, muster, patrol, else stand at the post).
- Production is thin: the farmer really farms; the fisherman gets `1 + level` fish once a day (`vox_produce`); the butcher's pen runs;
  every other profession only sets `WORKED`. Nothing is stored at a workstation. Food roles deposit to a chest near the heart block.
- Gear is not a chain: `gear.rs` sets a billeted guard's tier at dawn from the forge caps. No item is made, carried or worn out.
- The gathering is one point: everyone walks to the heart block and loiters within 4 blocks (the clump the user saw, V2).
- Weather is not read anywhere in `world/vox` on this branch; the path budget of A4-5 is not in `walk.rs` here (check both landed).

## 3. The day, per role (ticks; frame = PLAN 1.2; "duty" = one 1200-tick slot, the existing `beats.slot-ticks`)
| who | hours that differ | duties that rotate (hash picks 1-2 per day) | fits code |
|---|---|---|---|
| Farmer | in the field from 1000 | field (harvest, replant, re-till: V12) every day; then **delivery** to the larder OR **feed run** to a pen; hands out bread at the gathering | farm tick exists; delivery = beat with an outcome |
| Fisherman | up first (500), home early | fish at the shore; delivery of fish to the larder; string to the fletcher every other day | produce exists; hours new |
| Butcher | - | pen care (breed, cull: V7, exists); chop at the block; hands out meat at the gathering; leather to the leatherworker | pens exist |
| Shepherd / leatherworker | - | shear or wash; delivery of wool / leather; **fitting** visit to one villager (clothing buff exists) | beat partners exist |
| Armorer / weaponsmith / fletcher | - | forge day (makes one piece into the own store); **armoury run** to the guard post when a piece is ready | new: produced gear (5.2) |
| Toolsmith / mason | - | bench work; tool round to one worker; mason walks the walls (look only, repairs stay off) | beats |
| Librarian / cartographer | start 3000 | desk; librarian reads to children at the gathering; cartographer walks the village edge at sunrise | beats + child beat |
| Cleric | - | brew; rounds to hurt villagers; leads funerals (exists); L4+ joins the night patrol (exists) | exists |
| Consul | - | Ledger; rounds to 2-3 villagers with unmet needs (stands by them, `mob.villager.no`/`yes`); stands at the centre of the gathering (V15: makes it visible) | new small beat |
| Guard | **three watches** (4) | gear up, post, gate, drill, patrol, off duty | most exists |
| Nitwit | sleeps to 3000, bed last | loafs, watches workers, is the crowd at the gathering (exists) | exists |
| Unemployed | as adults | **porter**: carries the deliveries of others, so a 6-villager hamlet's chain still runs; else waits at the Ledger | new, small |
| Children | play windows (exist) | tag (exists); **shadow a worker** for one slot; story time at the gathering; wave the patrol off | child beat kinds |
| Elder (= a Master, L5; no ageing) | work ends 7000 | a fixed seat at the gathering, children and friends group around it | hours + group anchor |

Rules that keep it fair: a duty never removes the `WORKED` flag (the beat runs only after it, as today); deliveries and hand-outs never
create a new need. A villager's level never depends on which duty the hash gave it.

## 4. Guards: three watches instead of "all out at night, all asleep by day"
- **Night watch** (patrol members): muster, patrol 13000-23000, sleep 23500-5000 (exists).
- **Day watch**: gear up at the post at 2000 (a 60-tick visit: armour and weapon appear, V10), then one guard per village exit on gate
  duty and the rest walking a loop of post -> heart block -> gates; at 11000 back to the post, armour off, arms folded.
- **Garrison** (the `garrison` flag exists): awake at night inside the village, on the alarm's side.
- Rotation: the patrol list of `ranks.rs` already orders guards; shift the day-watch / night-watch split by `day % 2` so every guard
  sleeps in a bed often enough for Home: bed, and the player sees different guards at the gate. With 1-2 guards: no rota, as today.
- Fighting is not a schedule matter: a guard in any phase with a hostile within 16 targets it (V10's death at the post is a targeting
  bug for ALPHA5: the day `PHASE_WORK` stand must not suppress the attack goal). An unarmoured off-duty guard still fights, with fists
  or its weapon tier, and runs to the post first only if the post is within 12 blocks.

## 5. Logistics: who makes what, where it sits, who carries it
### 5.1 Stores (V13)
One small **store per workstation**: up to 4 rows of (item id, count), saved in `mcrs_villages.dat` keyed by the block position
(about 16 B each; freed when the POI hook sees the block go). Villager-only. The guard post's store is the **armoury**; chests and
barrels near the heart block stay the **larder** (real items, as today). Stores are counters, so no block entity, no comparator, no
dupe surface (the bug audit's finding 2 does not grow).

### 5.2 Chains
| chain | made by (rate, tunable) | stored at | carried by | used by | when the link breaks |
|---|---|---|---|---|---|
| Food | farmer (field), fisherman (1 + level fish), butcher (culls) | own store, surplus to the larder | producer or porter, 1 run a day | evening meal: hungry villagers are handed food at the gathering, then the larder, then own inventory | the Food need fails as today; at the hand-out spot the giver stands empty-handed and the hungry shake heads (`mob.villager.no`) |
| Feed | farmer (wheat, seeds) | farmer's store | farmer | butcher / shepherd / fletcher pens | pens stop growing past the first pair's natural rate; nothing dies |
| Armour | armorer: 1 piece per `5 - quality` days, tier = min(level tier, forge quality) (the existing caps) | kiln store -> armoury | smith or porter | the day and night watch take a set at gear-up and put it back | guards go out in what the armoury holds; the rest wear leather (free). Nothing decays |
| Weapons | weaponsmith: 1 sword per 3 days; fletcher: 1 bow + arrows per 3 days (V11) | own store -> armoury | same | guards; a guard with a bow and no sword holds the gate and shoots | stone swords (free), no archers |
| Clothing | leatherworker (needs the butcher's leather delivery for the top step) | own store | fitting visits | every villager (exists as a buff) | buff stays at its level-only value |
| Loot | guards | armoury | guard, at dawn | cleric (flesh, eyes), fletcher (string), loot trades (exists) | cleric / fletcher get no link bonus |

- **Replacement, not upkeep:** a set is lost only when the guard wearing it dies (drop chance stays 0). So smiths matter after every
  bad night without any player ingots, and a village with no deaths never grinds. This is the one new "sink"; see question 4.
- **Link bonus** (LIVING-VILLAGE 2, never built): a delivery that arrived this cycle gives the receiver +10 % stock, up to +30 %.
  Bonus only; question 6.
- **The walk is the show, the store is the truth.** A transfer is applied at the end of its slot whether or not a player watched; the
  carried item (A4-4) and the walk run only with a player within `beats.player-range`. Reachability comes from the dawn walk graph
  (same component), not from the watched walk, so a village behaves the same loaded-with-audience and loaded-without.

## 6. The social layer
- **Gathering area (V2).** At dawn each heart block gets up to 24 standable **spots** in the ring 3-10 blocks around it (the existing
  `beat_ring_spot`, cached per day like `beat_points`). Villagers form **groups of 2-4** by hash: friend pairs first (exists), then
  family (bed neighbours), then same trade family; a group shares a spot, faces inward, haggle sound at most once per 200 ticks. Every
  600 ticks one villager in three moves to another group, so the square shifts instead of freezing.
- **Hand-out.** One spot nearest the larder chest (or the heart block) is the hand-out spot: the farmer and the butcher stand there
  holding bread / meat; hungry villagers come two at a time, get the 1.14 food toss (`vox_share`, exists), and return to their group.
- **A needed rule change:** `MET` is "2 other villagers within 6 blocks" checked by a box query per villager per 20 ticks. Groups
  on a 10-block ring would fail it. Count once per village per 100 ticks who stands inside the area and set `MET` for all of them:
  correct for small groups and cheaper (400 villagers = 20 entity queries per tick today, 1 per 100 ticks after).
- **Homes.** After the meal a villager spends its last 500 ticks at its own door or room before bed; bed neighbours within 16 stand
  together at a doorstep. Children sleep with the family (exists). In rain everyone not at work is at home (alpha-4 Q5, if answered yes).
- **Friends and families** stay hash pairs and bed neighbours: no stored relations, no gossip, no reputation.

## 7. The week: the moon is the calendar (1.6.4 already has 8 phases; zero new state, the player reads it in the sky)
- **Rest day** (the day of the new moon, 1 in 8): work ends at 6000, the gathering runs to the meal, children play all afternoon, the
  feast (exists, already "at most once per 8 days") is checked on this day. Role flags are "any day of the cycle", so no bad day follows.
- **Watch night** (full moon): every guard with morale is on duty (night watch + garrison at the gates), villagers go home 1000 ticks
  early; the next morning the guards sleep to 7000. Kills that night count as usual, so it is the best night for morale.
- **Mourning day** (exists as the funeral) and **rain** stay day types the director already has room for (one major show per day).
- No seasons (the game has none) and no market day (round 17).
- Day numbers: use the true day counter of playtest M5 when it lands, so `/time set` does not scramble rotas or the 2-day cycle.

## 8. What the player sees and can do
- Sees: a fisherman out before sunrise, a porter crossing the square with a chestplate, guards arming at the post at 2000 and standing
  bare-armed at dusk, small talking groups, a bread line, an empty-handed farmer when the fields are short, a full square under a new
  moon and a doubled watch under a full one.
- Does (building only, as round 17): place the heart block where the square should be and keep 3-10 blocks around it walkable; a chest
  or barrel there for the larder; a guard post + barracks; better forges for better and faster gear; gates for gate duty; fields, pens.
- Reads: a view-only **Stores / Duties** page at the Ledger (larder points, armoury "3 of 5 sets, 2 iron", today's watches, which
  links arrived this cycle). It also answers V15: the page says what a Ledger needs and who the Consul is. Nothing is assigned by hand.

## 9. Staying cheap at 200-400 villagers
1. Every choice is `hash(uuid, day, slot)`, resolved once per slot into the existing `rt.beats.cur` cache; the 10-tick pick only reads it.
2. No audience, no show (exists): without a player in range a duty is one counter change at the slot's end.
3. Spots, groups and the hand-out spot are built once per day per heart block; group membership is arithmetic.
4. `MET` by area (6) removes the largest per-villager entity query of the gather phase.
5. Rings spread 200 villagers over 24 spots: far fewer entity-push pairs than one clump at the block (collision is the hidden n^2).
6. At most 1 delivery per producer per day and 2 villagers walking to the hand-out spot at once; all through `vox_walk_to` and the
   A4-5 path budget (2 new searches per village per tick).
7. Gear-up changes equipment twice a day per guard: 2 equipment packets, no per-tick metadata.
8. Bench before landing (instructions, VM): add "200 at one gathering with a hand-out" and "rest day" scenes to the A4-5 town bench;
   keep its targets (no VOX tick over 2 ms, steady <= 2 us per villager).

## 10. Ideas ranked by value
| # | idea | value | size | code |
|---|---|---|---|---|
| 1 | Gathering area: spots, small groups, mingling, `MET` by area | very high (seen every day; fixes V2; perf win) | M | extends `beats.rs`, `schedule.rs` gather |
| 2 | Hand-out at the gathering (farmer, butcher) | high (V2) | S | `vox_share` + one spot |
| 3 | Guard watches + gear-up / gear-off at the post | very high (V10) | M | `guards.rs`, `ranks.rs`, client pose |
| 4 | Workstation stores + deliveries with outcomes (porters) | high (V13; gives every walk a purpose) | M-L | NEW store map in `village_data.rs`; beats get results |
| 5 | Produced gear into the armoury, lost on death, bows from fletchers | high (V11, V13) | M | replaces the dawn tier in `gear.rs`; needs 4 |
| 6 | Profession hours (fisherman early, librarian late, elder short) | medium-high, nearly free | S | a per-profession shift in `vox_pick` next to the uuid offset |
| 7 | Moon week: rest day + watch night | medium-high, cheap | S | `rules::activity` gets a day type; director |
| 8 | Stores / Duties page at the Ledger | medium (V8, V15) | S-M | new channel kind, client page |
| 9 | Children shadow workers, story time; Consul rounds | medium | S | child / Consul beat kinds |
| 10 | Evening at home, doorstep neighbours | medium | S | meal phase tail |
| 11 | Link bonus +10 % stock per arrived delivery | low-medium | S | `trades.rs` stock; needs 4 |

Order: 1+2 and 3 are independent and belong in alpha 5; 4 is the contract everything else in logistics waits on (write the store format
and the "store is the truth" rule first, Opus-level, small); then 5, 6+7, 8.

## 11. Questions for the user (recommendation first)
1. **Are days the same?** (a) one frame, plus profession hours and a duty of the day *rec*; (b) also whole different days per villager
   (a field day, an errand day); (c) every day the same, only the look varies.
2. **A week by the moon?** (a) rest day at the new moon + watch night at the full moon *rec*; (b) rest day only; (c) no week.
3. **Workstation stores:** (a) villager-only, players can look but not take *rec*; (b) players can take (stealing, the village minds);
   (c) hidden counters, nothing to open.
4. **Guard gear:** (a) smiths make sets over days into the armoury; a set is lost when its guard dies *rec*; (b) made over days, never
   lost; (c) as today: the tier appears at dawn.
5. **Guard hours:** (a) rotating day watch / night watch / garrison, armour only on duty *rec*; (b) as today, everyone on the night
   patrol; (c) Kings set the watches at the Ledger.
6. **A broken link** (no farmer delivery, no smith): (a) only what exists (needs, gear tier) plus visible signs *rec*; (b) also lose
   the +10 % stock link bonus; (c) hard: a worker without its input stops working.
7. **Elders:** (a) no ageing; Masters act as elders (short day, a seat at the gathering) *rec*; (b) no elders at all; (c) real ageing
   and natural death (mourning would then hit every village on a timer).
8. **Unemployed and children:** (a) unemployed carry deliveries, children shadow workers *rec*; (b) porters only; (c) neither.
