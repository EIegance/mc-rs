# VOX alpha 2 - scope and work packages (2026-11-11)

Inputs: `PLAN.md` 0-7, `GUARDS-DESIGN.md` (design B), `LIVING-VILLAGE.md`, `docs/decisions/pending/villager-balance-review.md`, the user's answers
`U:/mcwt/reports/villager-design-answers.md` rounds 1-17 (binding; later rounds win). Prerequisite: alpha 1 (WP-0, A, B, C, D) landed. Every number
here is a `villagers.properties` key **(tunable)** unless the user gave it (marked *user*).

## 0. Scope
**In:** guard ranks + patrols, night clerics + day magic, forge/barracks gear without ingots, shows and events with small buffs, self-kept pens
with slaughter, moving house, the bell chest, hostile villages + conquest, tiers, clothing, nitwit leisure. **Never (round 17):** bubbles, names,
projects, market day, block changes beyond own fields. **Alpha 3:** repairs, chronicle, weddings/births/gossip, hauls + links, ~~visitors~~ (struck 2026-11-14),
user schematics (walls, towers, barracks), hostile-village maps, kingdom-wide view, lectern/loom/grindstone/cartography functions, raids.

## 1. Switches (registry rows, server + single-player switch, same default; `.needs("villager_overhaul")`, NextWorld)
| key / server key | label | default | covers |
|---|---|---|---|
| `vox_patrols` / `vox-patrols` | Guard Patrols | on | ranks, patrol groups, coverage; `.needs("vox_guards")` |
| `vox_cleric_magic` / `vox-cleric-magic` | Cleric Magic | on | day defence + night patrol support |
| `vox_village_life` / `vox-village-life` | Village Life | on | shows, events, tiers, bell chest, pens, moving, clothing, nitwit leisure |
| `vox_hostile` / `vox-hostile-villages` | Hostile Villages | on | bandit villages in NEW chunks, conquest |
Barracks/forge gear is part of `vox_guards` (round 17 replaces the alpha-1 supply rule; no new switch). Each switch off = alpha-1 behaviour.

## 2. Work packages
E0 lands first; E1-E6 then run in parallel on disjoint files (`preland.py --quick --vm gcp` each, one INTEG merge), then the bench and `--full`.

### E0 - skeleton and shared hooks (lands first)
Files: `vox_ext/{mod,types,config}.rs`, `mc-settings/src/{registry,ext_vox}.rs`, `mc-net/src/vox_channel.rs`, `mc-core/src/entity_nbt.rs`,
`world/vox/{mod,village_data,eval,schedule}.rs`, `world/mobs.rs` (`animal_breed`), `world/spawner.rs`, `world/siege.rs`, `world/villagers.rs`,
`mc-server/src/{tracker,vox_net}.rs`, `mc-update/src/lib.rs`; NEW stub files (empty bodies, final signatures):
`world/vox/{patrols,gear,barracks,clerics,larder,pens,moving,events,tiers,show,hostile}.rs`.
- Rows of section 1; every key of this doc in `ext_vox.rs` + `VoxConfig` (`ext_schema.rs` pins them). `Prof::Bandit = 16`. Types: `VoxGuardState +=
  rank u8 (0 none, 1 Legionary, 2 Optio, 3 Centurion), merit u16, form [u8;3], patrol u8 (0 none), garrison bool, hired i64 (day), billet
  Option<[i32;3]>`; `VoxVillager += activity u8, moved_day i64, bandit bool`; `VoxVillage += patrols Vec<Patrol{id u8, name String, pin i8 (-1
  none), sector i8, cleric Option<uuid>}>, coverage u8 (0-100), tier u8, tier_low u8, h_streak u8, last_feast i64, last_festival i64, feast_until
  i64, extra_rare bool, rank_changed bool, funeral_due bool, hostile bool, bandit_guards i32, vault Option<BlockPos>, bell_chests Vec<BlockPos>`.
  NBT: `Vox.V` 2 (V1 loads with defaults); `mcrs_villages.dat` V 2.
- Move the alpha-1 dawn gear upgrade out of `guards.rs` into `gear.rs` unchanged (mechanical), so E1 and E2 never share a file.
- Hooks (no-op stubs until filled): eval dawn slots `{patrols,gear,barracks,larder,pens,moving,events,tiers,hostile}::dawn`; `patrols::muster`
  (12000), `patrols::dusk` (13000); schedule phases -> `show::set_activity`; `mobs.rs` baby -> `pens::on_baby(a, b, child)`; `spawner.rs`
  hostile attempt -> `patrols::spawn_refused(x,z)`; `siege.rs` start -> `events::alarm`; `villagers.rs` -> `hostile::on_interact`, bandit AI.
- Network: metadata index 17 gains `rank << 14` (2 bits) and `bandit << 16`; new index 18 byte = activity (Idle 0, Work 1, Gather 2, Meal 3, Sleep
  4, Sit 5, Mourn 6, Celebrate 7, March 8, Ring 9, Throw 10, Surrender 11). Channel kinds **7** Guards (S2C: village, coverage, tier, patrol rows, guard rows: entity, rank, merit, form sum, morale,
  patrol, level, armour/weapon tier, billeted), **8** PatrolEdit (C2S: village, op move/pin/garrison/rename, entity, patrol, sector, name), **9** Title (S2C: kind
  tier-up/conquest, tier, village name); kind 6 stays alpha 1's Inspect. New hint codes (barracks, forge, bell chest). COMPAT +1 (one bump for alpha 2). Tests: codec round-trips,
  V1 -> V2 NBT load, `ext_schema`.

### E1 - patrol groups and ranks (server; Sonnet, L)
Files: `world/vox/{guards,patrols}.rs`, NEW `vox_ext/ranks.rs` (pure), NEW `mc-server/src/vox_patrol_net.rs`.
- **Eligible** at dusk: guards with morale >= 30, not garrison. N < 3: solo patrol (alpha 1), rank Legionary. N >= 3: P = ceil(N/6) patrols of 3-6
  *user*, sizes differ by <= 1. Memberships persist; new guards join the smallest patrol; when P falls the highest patrol id dissolves into the
  smallest ones. Names "I Century", "II Century"... The Consul forms them (no Consul: the same rule).
- **Ranks per patrol** *user*: exactly 1 Centurion, 1 Optio, the rest Legionaries. A new patrol ranks by total merit, ties: oldest `hired`, then
  UUID; guards hired since the last dusk are Legionaries unless no one else can fill. A vacancy (death, move, dissolve) is filled by merit at the
  next dusk (Optio steps up first). **Overtake** at dawn: if a lower rank's form (sum of the last 3 nights) >= the holder's form + 2, they swap; at
  most one swap per rank pair per patrol per dawn; sets `rank_changed`.
- **Merit:** +1 per hostile kill (witch +2; creepers excluded as targets), +1 to each other member within 16 blocks of a group kill, +1 per night
  patrolled and returned alive. **Morale** (review): +10 own kill, +5 to members within 16 on a group kill, cap +30 per night, -10 per dawn, 0 on a
  slept night with >= 16 reachable dark spots in the ring, frozen at 50 in Peaceful / no mob spawning.
- **Rank stats** *user*: Optio +2 max HP, +0.5 melee; Centurion +4 HP, +1 melee (attribute modifiers with fixed UUIDs). **Aura:** members within 12
  blocks of their Centurion deal x1.1 damage and retreat at 15 % health instead of 25 % (user 2026-11-17).
- **Muster** 12000: members walk to the bell, line up behind the Centurion (activity March). **March-out** 13000. Movement (GUARDS B): only the
  leader paths to the hunting spot (ring sector, light < `monster-spawn-max-light` + 1, path <= 48, 64 with an Optio alive); followers hold slots
  (behind-left, behind-right, behind 2.5 blocks by leader yaw; `Behind` is the cleric's) and repath (<= 16 nodes) only when > 3 off, every 20
  ticks staggered; > 24 off: path to the leader. The leader scans every 20 ticks (16 / 24 hunting) and assigns the nearest free member; 12-block
  leash. Retreat: a member < 25 % goes home; all go when the leader < 25 % (an aura member 15 %) or half retreated; the Optio leads if the Centurion falls.
- **Sectors:** 4, or 8 when radius >= 48; largest patrol first takes a free sector, rotation +1 per night, a King's pin wins. `coverage` = covered
  sectors / sectors. Covered sectors flag their inner-band chunks (radius..radius+16) at dusk, cleared at dawn; `spawn_refused` refuses 50 % of
  hostile spawn attempts there by `hash(x, y, z, world time) & 1` (never the world Random).
- **Sleep (gap G1):** guards sleep 23500-5000 (bed or billet); it counts as slept. Patrol deaths: half mourning (-15 %, 3 days, round 14). **Ledger
  Guards tab** (server half): kind 6 on open; PatrolEdit only from Kings; a moved guard is a Legionary unless it fills a vacancy.
- Tests: `ranks` pure (sizes for N = 1..20, merit ties, overtake margin, vacancy order, new guards); world: 7 guards -> patrols 4+3, one Centurion
  each; slots kept; ~50 % / 0 % spawn refusal in / out of the band; PatrolEdit refused for non-Kings.

### E2 - barracks, forge gear, clerics (server; Sonnet, M)
Files: `world/vox/{gear,barracks,clerics}.rs`, NEW `vox_ext/{forge,cleric}.rs` (pure), the role table in `vox_ext/needs.rs` (smith and guard rows
only), `world/trade.rs` (supply buys only).
- **Forge quality** per armorer / weaponsmith (S box): Q1 = anvil + 1 furnace/kiln; Q2 = anvil + 3 furnaces/kilns + a water source (the new smith
  advanced role, replacing the supply chest); Q3 = Q2 + >= 6 furnaces/kilns of which >= 2 kilns. Q0 = none.
- **Cap** = min(level tier, quality tier) of the best smith. Armour: L1 leather, L2-3 chain, L4 iron, L5 diamond; Q0 leather, Q1 chain, Q2 iron, Q3
  diamond. Weapon: no smith wood, L1-2 stone, L3-4 iron, L5 diamond; Q0 wood, Q1 stone, Q2 iron, Q3 diamond.
- **Barracks** (dawn): a covered room (PLAN 1.3 room flood, cap 512) holding a guard post, >= 4 bed heads, >= 8 effective floor cells per bed.
  Capacity = its beds; several barracks add up. **Billeting** by rank (Centurion, Optio, Legionary), then merit, then oldest: a billeted guard
  sleeps in its barracks bed (home bed released). Billeted guards get the cap; others at most leather + stone sword. No barracks: nobody is
  billeted. Guard advanced role = morale >= 60 + billeted (replaces the armoury chest).
- **No ingots** *user*: upgrades are free; supply chests are no longer emptied; smith "buy iron/diamond (supply)" offers are plain buys; `Supply`
  stays in the save, unused. Gear changes apply at muster (12000) or 13000 without a muster; downgrades too; drop chance 0.
- **Cleric day magic** (L2+): hostile within 10 in the village -> splash slowness I (L2-3) / weakness I (L4+), cd 200; villager < 75 % within
  10 -> regeneration I (II at L5), cd 400; cd x (1 - 0.1 x (L - 1)). Vanilla splash potion entities, witch throw math (`witch.rs`).
- **Night clerics** *user* (+ `vox_patrols`): at dusk each patrol takes at most one L4+ cleric with a brewing stand (highest level, then nearest
  the bell); no sleep, the night counts as slept; slot `Behind`, leader's far side when a hostile is within 4, home with the patrol. Splashes by
  priority, global cd 40 ticks, cd L4 / L5: member < 50 % -> instant health I (II at L5) 300 / 200; member < 80 % without regen -> regeneration
  I (II at L5) 600 / 400; leader engages -> strength I on the group 1200 / 800; move > 24 or retreat -> speed I 1200 / 800. No ingredients *user*.
- Tests: forge quality from block counts; cap table; barracks valid/invalid (3 beds, uncovered, cramped); billeting order with 6 beds and 8 guards;
  no iron leaves a chest; cleric picks the right potion by priority and cooldown; one cleric per patrol, L3 never.

### E3 - the village runs itself: bell chest, pens, moving (server; Sonnet, M)
Files: `world/vox/{larder,pens,moving,food}.rs`, NEW `vox_ext/home_score.rs` (pure).
- **Bell chest** *user* (round 17 mix): any chest or barrel within 8 blocks horizontally and +-3 vertically of the bell, found by a 17x7x17 scan in
  the dawn job, up to 2 per village. 1.14 sharing (PLAN 1.12) stays.
  - Deposit at 9000 (end of work): a farmer keeps 24 food points and deposits the rest (wheat -> bread first); a fisherman whose role basic is met
    and who worked that day gets `1 + level` cooked fish and deposits them; a butcher deposits its cooked meat.
  - Eat at the meal (11000-12000): a villager short of its ration walks to the bell chest and takes food up to it. Points: bread 4, cooked fish 2,
    cooked chicken 3, cooked pork 4, steak 4, carrot / potato 1, baked potato 2. Player items in the chest count too.
- **Pens** *user*: breeders and kinds: butcher (cow, pig, chicken, sheep), shepherd (sheep), fletcher (chicken), leatherworker (cow). Pen = the
  role's animal query (16 horizontal, +-4) around its workstation. Kind target = the advanced count per kind (butcher 4 of each kind it keeps,
  shepherd 8 sheep, fletcher 8 chickens, leatherworker 8 cows); with several breeders the highest target of a kind in range wins. Once per work day
  (beat 2000-9000, staggered), with >= 2 adults of a kind and fewer than target + 2, the villager walks to two adults (path <= 16) and sets vanilla
  love (600 ticks), no food cost. Babies of villager-set love get NBT `VoxBred:1b`.
  - **Slaughter** (butcher only): once per work day, when a kind's count > its target, it kills one adult `VoxBred` animal of the most numerous such
    kind; never a baby, a named animal, a horse, a player-bred animal, or below 4 of a kind. Item drops are suppressed; the cooked meat (1-3) goes
    into its inventory for the bell chest; leather / feathers / wool are discarded (links are alpha 3).
- **Moving** *user*: at dawn, a villager whose home fails space or decor (or has no bed) compares free beds (POI index, 48 blocks; at most 4
  candidates per village per dawn, in the read budget): score = 10 if space met + min(decor categories, 4); it moves when a candidate scores higher
  and passes space. A locked worker swaps to a free workstation of its type whose role tier (none / basic / advanced) is higher. At most one move
  per villager per 2 days. Guards are skipped (E2 billets them).
- Tests: deposit and eat move real items; full chest keeps the rest; breeding stops at target + 2, culling at target; slaughter never touches
  non-VoxBred or named animals and never drops below 4; a villager moves into a 3x4 decorated room and not into a worse one; 2-day limit.

### E4 - events, tiers, shows, happiness inputs (server; Sonnet, M)
Files: `world/vox/{events,tiers,show}.rs`, NEW `vox_ext/events.rs` (pure), `vox_ext/happiness.rs`, NEW `world/vox/clothing.rs`.
- **Director:** at dawn at most one major event per village per day, priority funeral > promotion > feast > festival. Shows run only with a player
  within 64 blocks of the bell; else only the effect applies.
- **Funeral** (`funeral_due` after a death): at the next gather villagers stand at the bell (activity Mourn), bell tolls 3 times (pitch 0.5, 40
  ticks apart). If a cleric of the village reaches the bell, that mourning entry ends 1 day earlier *user*.
- **Promotion** (`rank_changed`): at gather the patrol lines up at the bell, `random.levelup`, one firework rocket (small ball).
- **Feast** (Town+; bell chest food >= 60 points of >= 3 kinds; every 8 days at most): evening 11000-13500 at the bell, activity Celebrate, 2
  fireworks at 12500. Removes 25 % of the bell chest food (last slots first); next dawn every food flag is met; Leisure +3 for 2 days *user*.
- **Festival** (Town+; H >= 75 on 3 dawns in a row; every 16 days at most): work 2000-5500, gather 5500-11000, 4 fireworks at dusk; the next re-roll
  draws the rare roll twice *user* (`extra_rare`).
- **Alarm bell:** at night, or on a siege start, a hostile within the village radius (checked every 20 ticks, only with a player within 64): the
  nearest awake non-guard villager within 32 of the bell walks to it and rings it (activity Ring, 3 rings); villagers outside go to bed early;
  garrison guards and billeted guards at home converge. Ends 200 ticks after the last hostile; cooldown 1200.
- **Tiers** (dawn, cheap): Hamlet < 10 adults; Village 10+; Town 20+, >= 6 professions, a Ledger, H >= 50; City 35+, >= 10 professions, >= 2
  patrols, H >= 70. Down only after 3 dawns below. Tier-up sends Title to players within 64. Town unlocks feast and festival.
- **Happiness inputs:** Safety + 5 x coverage (E1); Leisure: nitwits at the bell during gather +3 each up to +9 (activity Sit), clothing +2 x best
  leatherworker level up to +8, feast +3; parts keep their caps (Safety 25, Leisure 25).
- **Clothing** (PLAN 1.14): villagers and guards of a village with a leatherworker of level L: +L half hearts max health, +1 armour at L3, +2 at L5,
  applied at dawn (fixed-UUID modifiers).
- **Show (server half):** held item (equipment slot 0) at work: farmer hoe, fisherman rod, shepherd shears, fletcher arrow, librarian book,
  cartographer map, cleric potion, armorer ingot, weaponsmith sword, toolsmith pickaxe, butcher porkchop, leatherworker leather, mason brick.
- Tests: director priority; funeral shortens by 1 day only with a cleric; feast removes 25 % and sets flags; festival doubles the rare roll; tier
  thresholds + hysteresis; happiness caps hold with all inputs maxed; alarm only with a player near.

### E5 - hostile villages and conquest (server; Sonnet, M)
Files: `world/vox/hostile.rs`, NEW `vox_ext/hostile.rs` (pure), `structure/village.rs` (kit tail), `village.rs` (golem gate), `world/targets.rs`.
- **Chance:** `hash(world seed, start chunk) % hostile.one-in == 0`, new chunks only; no draw from the vanilla Random. **1 in 40** (*user* 2026-11-25, verbatim: "hostile villages are kinda broken right now, they are too common and the hostile vilagers move extremely fast"; decision: the rate becomes 1 in 40, deterministic by seed, villages already generated keep their state; it was 1 in 20 *user* 2026-11). Measured before the change over 200 seeds x 441 village starts: 1 in 20 as designed, so the rate itself was no bug. **Bandit pace:** a bandit chases at a guard's `COMBAT_SPEED` (0.68, about 5 blocks a second), not the skeleton factor 1.2 (about 16 blocks a second).
- **Kit:** (the village kit was removed 2026-11-16; hostile villages kept) + skulls on fence posts at the 4 well corners + a **vault**: 5x5x4 stone-brick hut, iron door with buttons, on the first
  flat (+-1) 5x5 spot 8-24 blocks from the well, a chest at the back EMPTY until conquest (review 11). Walls/towers: user schematics, alpha 3.
- **Bandits** (hash RNG): 1 in 3 spawned villagers is a bandit guard (2-6), the rest `Prof::Bandit` (20 HP, leather cap + tunic, stone sword, attack
  a player within 8 blocks inside the bounds). Bandit guard: alpha-1 guard at L3-L4, iron armour + sword, hunts players within 16 (24 at night) up
  to radius + 16; 2 stand at the vault. No trades (angry particles), needs, Ledger, golems or mourning.
- **Conquest:** `bandit_guards` counts down per bandit guard death (unloaded ones count). At 0 every bandit surrenders (activity Surrender, 10
  `explode` particles) into an unemployed L1 villager (unloaded: on load), `hostile` = false, Title to players within 64, the vault fills.
  Before that, weakness + golden apple turns one bandit passive in 1200 ticks.
- **Vault loot** (review 11, hash-seeded): 6-10 emerald blocks, 3 enchanted books (1 at max level, none rare; PLAN 1.9 L4 rules for the others), 1
  diamond armour piece or sword with enchant level 30, 8-16 iron ingots.
- Tests: chance hash stable per seed; generation draws the vanilla Random identically with the switch on/off; vault empty before and filled after
  conquest; surrender converts all; cure before conquest; no golem spawns while hostile.

### E6 - client (Sonnet, M)
Files: `client/src/entity_render.rs`, `client/src/mob_models.rs`, NEW `client/src/vox_show.rs`, the alpha-1 Ledger screen (WP-D) + NEW
`client/src/container_screens/ledger_guards.rs`, `client/src/title.rs`, `client/src/net_client/mod.rs`, `crates/mc-backports/assets.tsv`.
- Activity (index 18): poses (Sit, Mourn head down, Ring, Throw, March); held item in front of the folded arms (guards hold normally); 1.6.4 work
  particles/sounds: farmer `happyVillager`, smiths `crit` + quiet `random.anvil_use`, librarian `enchantmenttable`, cleric `witchMagic`, butcher
  `iconcrack`, shepherd `mob.sheep.shear`, mason `dig.stone`, Celebrate `note`; <= 1 sound per villager per 100 ticks. No bubbles, no names *user*.
- **Rank badge** *user*: two tinted boxes: crest on the head/helmet and a tunic band. Legionary grey band, no crest; Optio white band + small
  front-to-back red crest; Centurion red band + large transverse crest.
- Bandits: guard humanoid with placeholder `bandit.png` (guard tinted dark red, `assets.tsv`). **Ledger Guards tab:** kind 6 rows; King buttons
  move, pin sector, garrison, rename.
- Titles: tier-up ("Oakham is now a Town"; unnamed: "The village is now a Town"), conquest ("Village conquered"); the entering title and the Ledger
  header show the tier word. New hint texts for barracks, forge and bell chest.
- Tests: metadata decode (rank, bandit, activity); badge boxes by rank; Guards tab hides King buttons for members.

## 3. Performance budget (server perf = tick-thread instructions)
- One patrol <= 2 solo guards per tick (1 target scan per 20 ticks, leader path per 400, follower paths only off-slot). Shows/alarms only with a
  player within 64. No per-tick scans: bell chests, barracks, forges, free beds run in the sliced dawn job (4,096 reads per tick).
- Bench (after all lands): the PLAN 3 world (3 x 30 villagers, 12 guards each), one player parked at a bell: day <= +5 %, night window <= +5 % vs
  alpha 1, event day peak <= +0.3 ms per tick.

## 4. User test checklist (alpha 2 integration, 2026-11-13; a new survival world with 2 villages, 12+ guards in one)
Settings: master `villager_overhaul` on, plus Guard Patrols, Cleric Magic, Village Life, Hostile Villages (all NextWorld: make a NEW world). Hostile villages
only exist in chunks generated after the switch, about 1 village in 20: use a few seeds or `/tp` along a long line.
Tip: `/time set 11900` for the muster, `/time set 12900` for dusk, `/time set 23000` for dawn; `/give` the gear and `/summon` zombies as needed.

| # | try | expected |
|---|---|---|
| 1 | 7 guards with morale >= 30 at dusk (time 11900, stay near the bell) | at 12000 they muster at the bell and form 2 patrols (e.g. 4 + 3), each with a Centurion (large red crest, red tunic band) and an Optio (small red crest, white band); Legionaries grey. At 13000 they march out; followers keep formation behind the leader; the leader hunts in its sector; they walk home at dawn and stand normally again (the march pose ends with the patrol); a guard that meets a zombie fights it |
| 2 | Let a Legionary out-kill its Optio for 3 nights (or `/kill` the Optio) | ranks swap at dawn; at the next gather (9000-11000) with you at the bell: the members of that patrol line up at the bell, level-up sound, one firework |
| 3 | Kill a Centurion | its Optio leads that night; the next muster fills the vacancy by merit; half mourning (-15 % production, 3 days) |
| 4 | Ledger as King: Guards tab | list with rank, patrol, level, gear tiers, billeted; buttons Move / Pin sector / Garrison / Rename a patrol; as a plain member: read only. Pin a patrol to "South-east" (sector 0 of 4, which the server counts from east towards south; an 8-sector village shows ESE, SSE, ... too and can pin all 8): at dusk that patrol walks the band south-east of the village |
| 5 | Run many patrols around one village for 2-3 nights | fewer monsters spawn at the walls (about half refused in covered chunks); the needs panel Safety shows the coverage bonus |
| 6 | L4 cleric with a patrol at night | it joins one patrol, walks behind it, throws healing / regeneration / strength / speed splashes; next dawn its sleep need is met |
| 7 | Zombie walks into the village by day | an L2+ cleric splashes slowness / weakness; hurt villagers get regeneration |
| 8 | Armorer L4 with anvil + 3 furnaces + WATER (no chest needed), no barracks; then build a barracks (guard post block, 6 beds, roofed) for 8 guards | smith panel: advanced role met by water. First all guards leather + stone sword; then the 6 billeted guards (officers first) wear iron at muster, 2 Legionaries stay in leather; no ingots asked anywhere. Guard advanced role needs morale >= 60 and a billet (not a chest) |
| 9 | Chest or barrel next to the bell | farmers / fishers / butchers walk there and fill it at 9000; hungry villagers walk to it at the meal. A fisherman who worked brings `1 + level` cooked fish |
| 10 | Put 2 cows near a butcher block | the butcher breeds them up to 5-6 and culls villager-bred extras above 4 (one a day at most, however often its work restarts); cooked beef appears in the bell chest; your own bred / named cows are never killed |
| 11 | Build a better 3x4 decorated room with a free bed | a villager from a worse home moves in within 2 dawns (a worker also takes a better workstation tier; one move per 2 days; guards are billeted, not moved) |
| 12 | A villager dies, a cleric lives here | funeral at the bell at the next gather (slow tolls, mourning pose); the newest mourning ends a day earlier |
| 13 | In a Town: fill the bell chest with 3 food kinds; keep happiness >= 75 for 3 days | a feast evening with fireworks (Leisure +3 for 2 days); a festival day (work 2000-5500, gather, 4 fireworks at dusk); the next offer re-roll draws the rare roll twice (more rare offers, books) |
| 14 | Zombie inside the walls at night, you near the bell | a villager with a bed within 32 of the bell walks to it and rings it 3 times (note-block pling, ring pose); the other villagers go to bed early; garrison guards, and billeted guards in their sleep hours, walk to the bell. Ends 200 ticks after the last hostile; 1200-tick cooldown |
| 15 | Grow to 20 adults with 6 professions and a Ledger, happiness >= 50 | screen title "X is now a Town"; the tier word in the Ledger header. Drop below for 3 dawns: it steps down one tier |
| 16 | Leatherworker L3 (and L5) | villagers gain hearts (+1 per level) and armour; guards get the hearts too (added to their level health); Leisure +2 per level |
| 17 | Find a hostile village | 4 skulls on the well; bandit villagers (dark red) attack you within range (they hit you, the server does not crash; guards hit harder); guards (1 in 3) in iron; the vault (stone-brick hut, iron door, buttons) holds an empty chest; no golems, no mourning for bandits; hitting or killing a bandit costs no reputation. Quit and reload part-way: the rest of the village still spawns bandits and skulls |
| 18 | Cure one bandit (weakness splash + golden apple), then kill every bandit guard (also one that chased you far from the village) | the cured one shows happy particles at the start and turns passive after 60 s; the rest surrender (white puffs), screen title "Village conquered", the vault chest fills; the new iron golems leave you alone |
| 19 | Watch a villager at work | poses and held item (hoe, rod, shears, book...), 1.6.4 particles and quiet sounds; nitwits sit at the bell during the gather |
| 20 | Turn Guard Patrols / Cleric Magic / Village Life / Hostile Villages off, reload (new world) | each part back to alpha-1 behaviour; master `villager_overhaul` off = vanilla villagers |
| 21 | Spawn villagers (spawn egg, breed, a new village); then place a workstation (e.g. composter) near a jobless one | all are jobless in the plain villager look (about 1 in 12 a nitwit: never takes a job, plain look for now); the one that claims the composter walks there and changes into the farmer clothes; break the workstation of an unlocked one and it changes back. Villagers saved before the overhaul keep their clothes. A cured zombie villager that was a cleric is a priest again |
| 22 | Open a villager's trade screen (run `backport_assets.py` first) | the modern 1.14+ layout: grey panel, the offers as a list on the left (cost, second cost, arrow, result per row; 7 rows, a scroll handle past 7, mouse wheel scrolls), click a row: the payments move into the two slots and the result shows; the title "Journeyman Librarian" with the thin progress bar under it (none at level 5); a sold-out row has a red-crossed arrow and, selected, the big red cross over the arrow. Tabs Trades / Needs / Village on top of the list. Without the backport files: flat grey panel, same layout. Overhaul off: the 1.6.4 merchant screen |

**Stubbed in this alpha (do not report as bugs):** the Centurion hands out no targets and followers have no 12-block leash (they fight with their own
target goal); no path-length caps for patrols; the "0 morale on a slept night with many dark spots" rule; the 2 bandit guards standing at the vault
(they wander); no entering-title when walking into a village; held-item / pose offsets are not visually checked (adjust after you look); the bell uses
`note.pling` (1.6.4 has no bell sound); alpha 3 items (repairs, chronicle, weddings, raids, user schematics) are out.

## 5. E0 result: the contracts the packages fill (landed with the skeleton, 2026-11-12)
**Dawn slots.** Per village, in `vox_village_pass` after the happiness (gated by the part): `vox_barracks_dawn` (guards), `vox_larder_dawn`, `vox_tiers_dawn`,
`vox_events_dawn` (village life), `vox_patrols_dawn` (patrols), `vox_hostile_dawn` (hostile), all `(cfg, vi, day)`. Per villager, in `vox_dawn_eval` with a `DawnV`:
`vox_moving_dawn`, `vox_pens_dawn` (the alpha-1 code until E3; with `vox_village_life` off the alpha-1 behaviour must stay), `vox_clothing_dawn` (village life),
`vox_guard_dawn` (E1: morale, ranks) then `vox_gear_dawn` (E2). `vox_patrols_muster` / `vox_patrols_dusk` run once per village when the clock passes 12000 / 13000.
**Schedule.** New goal phases 7 SUPPORT (E2), 8 MUSTER (E1), 9 EVENT (E4), 10 PEN, 11 CHEST (E3): each has a `*_pick` (`vox_override_pick`, first match wins: events,
cleric support, chest, pens) and a goal tick with the same signature as `vox_patrol_tick` (`spot` and `timer` are the goal's scratch). The guard's pick is
`guards::vox_guard_pick` (E1: muster, patrol, sleep). The schedule writes `activity` through `show::set_activity` (it never overwrites 6..=11).
**Other hooks.** `vox_cleric_tick` (E2, every cleric tick with `vox_cleric_magic`), `vox_pens_on_baby` (E3; sets `vil.vox_bred`, `vil.vox_love`), spawner ->
`vox_patrols_spawn_refused` (E1, only while `rt.covered_chunks` is not empty), siege start -> `vox_events_alarm`, `vox_hostile_on_interact` (combat.rs), `vox_ensure_bandit` (mobs.rs).
**Runtime state** (`VoxWorld.rt`, never saved): `covered_chunks` (E1), `cleric_cd` (E2), `alarm` / `show` / `show_step` / `titles` (E4, E5), `surrender_pending` (E5); per village
`forge_armour`, `forge_weapon`, `barracks_beds` (E2), `bell_food`, `bell_food_kinds` (E3), `professions`, `clothing_level` (filled by E0). `titles` is drained by
`Net::vox_flush_titles`. **Config:** 127 keys in `villagers.properties` (sections Patrols and ranks, Cleric magic, Forge and barracks, Village life, Hostile villages), typed fields in `VoxConfig`.
**Happiness:** one formula, `vox_ext::happiness` (E0 already wired coverage, clothing and the feast; E4 only fills the data and the events). **Changed from section 2:** the channel kinds above;
E0 also owns `mc-server/src/vox_patrol_net.rs` (stub, E1 fills), `combat.rs` (one hook line) and the empty `vox_ext/{ranks,forge,cleric,events,home_score,hostile}.rs` so no package edits a shared file.

### File map (who edits what)
| package | files |
|---|---|
| E1 patrols | `world/vox/{guards,patrols}.rs`, `vox_ext/ranks.rs`, `mc-server/src/vox_patrol_net.rs` |
| E2 barracks, gear, clerics | `world/vox/{gear,barracks,clerics}.rs`, `vox_ext/{forge,cleric}.rs`, `vox_ext/needs.rs` (smith, guard rows), `world/trade.rs` (supply buys) |
| E3 larder, pens, moving | `world/vox/{larder,pens,moving,food}.rs`, `vox_ext/home_score.rs` |
| E4 events, tiers, shows, clothing | `world/vox/{events,tiers,show,clothing}.rs`, `vox_ext/{events,happiness}.rs` |
| E5 hostile | `world/vox/hostile.rs`, `vox_ext/hostile.rs`, `structure/village.rs`, `village.rs`, `world/targets.rs` |
| E6 client | `client/src/{entity_render,mob_models,vox_show,title,vox_ui}.rs`, Ledger screens, `net_client/mod.rs`, `assets.tsv` |
