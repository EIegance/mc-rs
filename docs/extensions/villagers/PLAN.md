# Balanced Villager Overhaul (VOX) - design and build plan (2026-11-11)

Source of truth for the user's choices: `U:/mcwt/reports/villager-design-answers.md` (10 rounds, 2026-11-11). Every rule below follows
them; numbers the user did not give are the designer's and are flagged **(tunable)**. They all go into `villagers.properties`.
Base: the 1.14 villager system (professions, job sites, schedule, food, breeding, trading screen), researched for ideas only. Not taken
from 1.14: gossip and per-player prices (everyone pays the same), trade XP leveling, mid-cycle restocks, 1.14 textures for the existing
looks, and 1.14 golem rules (the 1.6.4 golem spawning stays).

**User decisions 2026-11-14:** (1) **"We're not doing visitors"**: the visitors (refugee family, bard, pilgrim cleric, kingdom caravan) are struck from the
plan (LIVING-VILLAGE section 3 row and rank 15, alpha 3 lists). (2) **"Just do whatever is next"**: the next alpha-3 package is A3-6, the living-village content
(work beats, children and nitwit life, friends; `docs/decisions/pending/vox-a3-6-beats.md`).

**Core principle (user):** villagers level up because the player builds them a good life (home, work, social life, freedom, food,
sleep, family), not because the player trades with them. Building is what drives trading power.

## 0. Switches (registry rows; server extension + single-player switch, same default)
| key (client file / `server.properties`) | label | default | covers |
|---|---|---|---|
| `villager_overhaul` / `villager-overhaul` | Villager Overhaul | **on** | master; everything below `.needs()` it |
| `vox_levels` / `vox-levels` | Needs & Levels | on | needs, levels, decay |
| `vox_economy` / `vox-economy` | Village Economy | on | bi-daily re-roll, stock, size and happiness prices |
| `vox_happiness` / `vox-happiness` | Village Happiness | on | happiness, mourning |
| `vox_guards` / `vox-guards` | Guards | on | guard profession, guard post, smith gear |
| (alpha 2) `vox_hostile` / `vox-hostile-villages`, `vox_cleric_magic`, `vox_clothing`, `vox_nitwit_leisure` | | on | section 1.12-1.14 |

- Page **Gameplay > Villagers...** (new `PageId::Villagers`), rows `.integrated(...)`, `Apply = NextWorld`. The numbers live in
  `villagers.properties` (an `ExtSpec` in `mc-settings/src/ext_files.rs` with a schema `ext_vox.rs`, same as ENCH). The loader is
  `mc_core::vox_ext::config::VoxConfig`, and `crates/mc-server/tests/ext_schema.rs` pins the schema to the loader.
- Oracle/parity safety: `HostConfig.villagers: Option<Arc<VoxConfig>>` defaults to `None`, and so does `World.vox: Option<Box<VoxWorld>>`.
  This is the DMD/bedrock pattern: tests stay vanilla. Every hook starts with `let Some(vox) = &self.vox else { vanilla }`.
- With the master off, the game runs the 1.6.4 villager code byte for byte. The `Vox` NBT stays dormant on the entity (section 2.2), and
  placed VOX blocks stay and keep working (backports rule 2.1).
- Enchanting: book-only enchanting is the existing ENCH key `table.books=false`, active when `enchanting-rework` is on. VOX does not touch it.
  With ENCH off the table still enchants books (vanilla), and librarians are an extra source.

## 1. Rules and numbers

### 1.1 Professions (13 from 1.14 + Guard), ids, workstations, looks
| id | profession | workstation (block id) | 1.6.4 family (`Profession` int) | look |
|---|---|---|---|---|
| 0 | unemployed | - | 5 (generic) | 1.6.4 `villager.png` |
| 1 | farmer | composter (206) | 0 | 1.6.4 farmer |
| 2 | fisherman | barrel (207) | 0 | 1.14 placeholder* |
| 3 | shepherd | loom (212) | 0 | placeholder* |
| 4 | fletcher | fletching table (211) | 0 | placeholder* |
| 5 | librarian | lectern (213) | 1 | 1.6.4 librarian |
| 6 | cartographer | cartography table (210) | 1 | placeholder* |
| 7 | cleric | brewing stand (117) | 2 | 1.6.4 priest |
| 8 | armorer | blast furnace (208) | 3 | 1.6.4 smith |
| 9 | weaponsmith | grindstone (214) | 3 | 1.6.4 smith |
| 10 | toolsmith | smithing table (215) | 3 | 1.6.4 smith |
| 11 | butcher | smoker (209) | 4 | 1.6.4 butcher |
| 12 | leatherworker | cauldron (118) | 4 | placeholder* |
| 13 | mason | stonecutter (200, backport) | 3 | placeholder* |
| 14 | nitwit | none, never employed | 5 | placeholder* (1.14 nitwit) |
| 15 | guard | guard post (217, new) | 3 | placeholder** |

\* Placeholders are built at asset time: the 1.14 plains base plus the profession overlay, composited into the 1.6.4 64x64 villager UV
layout (no hat layer). They are listed in `assets.tsv` with the fallback `sprite:villager`, and the user replaces them later.
\** A guard is drawn with the zombie-villager humanoid model (arms down) so the armour layers fit. Its texture is a recolour of
`zombie_villager.png` to villager skin (placeholder).
- **Job claim (1.14):** every 100 ticks, staggered by `entity_id % 100`, an unemployed villager asks the POI index (section 3) for the
  nearest unclaimed workstation its family allows. The search covers 48 blocks horizontally and +-8 vertically. The claim is
  provisional while the villager walks there, is released after 60 s without a path, and becomes final within 2 blocks of the block.
  The profession is **locked** at level 2 or after its first trade. If its workstation breaks, a locked villager looks for another of the
  same type; an unlocked one becomes unemployed again.
- **Family:** a converted 1.6.4 villager may only take the workstations of its family (so a 1.6.4 smith can become an armorer,
  weaponsmith, toolsmith, mason or guard). Villagers born or spawned under VOX have no family limit.
- **Nitwits:** 1 in 12 births and generated villagers. They have no job and no levels and use 8 food points a day.
- **Jobless at spawn (user 2026-11-13, VOX-JOBLESS):** "all villagers need to spawn jobless with default textures, with only a chance of spawning like a
  nitwit, then when they get their job they change clothes." With the overhaul on, every new villager (village generation, breeding, spawn egg,
  a cured zombie villager that had no profession) starts unemployed in the generic look (`Profession` int 5, `villager.png`), a nitwit with
  the chance above (setting `jobs.nitwit-one-in`, default 12, 0 = never; the nitwit has no own texture yet, so it looks generic). When a
  villager finalises a claim its `Profession` int becomes the profession's family (the 1.6.4 clothes); the server sends it on metadata 16 (the
  old-client fallback) and 17 (the overhaul's), the client redraws at once. A job lost sends it back to the generic look. Saved villagers keep
  their profession (a cured zombie that had one keeps it). Overhaul off: vanilla (random profession, no extra Random draw).
- **Beds** are claimed like 1.14 beds: within 48 blocks, the head block, no other villager's claim. Bells are meeting points; any number
  of villagers can share one.

### 1.2 Schedule (1.14 adult ticks; children: wander, play 3000-6000 and 10000-12000, sleep)
| time of day | 10-2000 | 2000-9000 | 9000-11000 | 11000-12000 | 12000-24000 |
|---|---|---|---|---|---|
| activity | wander | **work** at the job site (farmers farm) | **gather** at the bell | wander + evening **meal** | **sleep** in the claimed bed |

Guards: 2000-12000 they stand at the post and walk inside the village. From 13000 to 23000 they **patrol** (1.8).
Sleeping villagers lie in the bed (a new entity flag; the client draws them like a sleeping player). Doors are opened as in 1.6.4.

### 1.3 Needs (per villager, measured, shown in the UI)
Two sorts of needs. **Runtime flags** are set by the AI during the day and cost no scans. **Structure checks** run in the dawn
evaluation (section 3).
| need | how it is measured | met when |
|---|---|---|
| **Home: bed** | flag: slept in its claimed bed during the last night | true |
| **Home: space** | room flood from the bed head (below) | >= 12 effective floor cells per bed in the room |
| **Home: decor** | distinct decor categories in the room (below) | >= 2 categories |
| **Food** | flag: the evening meal ate the full ration from its own inventory | adult 4, child 2, nitwit 8 points |
| **Social** | flag: reached its bell during gather time with >= 2 other villagers within 6 blocks; plus >= 2 other claimed beds within 32 blocks | both |
| **Freedom** | village walk graph (below) | bed, job site and bell are in one walkable component of >= 64 cells |
| **Role (basic / advanced)** | work-area count around the claimed workstation (1.4) plus flag: reached it during work time on any day of the cycle | the tier's counts are met |
| **Guard: morale / outside** | 1.8 | 1.8 |
| **Family** (bonus, never required) | a living parent/child/sibling in the same village | adds happiness (1.6) |

**Room flood (space, anti-tiny-box):** a 2D flood at the bed's y level. A cell joins if the blocks at y and y+1 are passable (y+2
passable as well counts the cell as "3-high"). Doors, fence gates and solid blocks are walls. Every cell must be covered by a
non-air block within 8 blocks above it. The flood stops at 256 cells.
- If the flood goes over 256 cells, or reaches a cell that is not covered, the result is "bed is not in a room".
- Effective cells = 3-high cells + 0.5 x 2-high cells. Space per bed = effective cells / beds whose head lies in the room.
- 12 is the user's number (a 3x4 room, 3 high). Bigger is never better: the score is capped at "met".

**Decor categories (anti-spam):** each category counts **once**, however many blocks it has. The check looks at the room's cells, the
walls around them and the hanging entities inside the room's box.
1. carpet (171) on the floor;
2. a flower pot holding a plant;
3. a painting, or an item frame holding an item;
4. a window: glass or a pane (20, 102, 201, 202) in a wall;
5. lighting: any light-emitting block in the room or its walls;
6. furniture: stairs, slab, fence, trapdoor, chest or crafting table inside the room;
7. music: a jukebox or a note block.

The need is met at 2 or more categories. 4 or more counts as "well decorated" toward happiness. 50 carpets score exactly like 1.

**Village walk graph (freedom, guard exit):** one 3D BFS per village per day.
- It starts at the bell, or at the village centre when there is no bell, over standable cells: a solid or bed block below and 2
  passable blocks. A step may go up or down 1 block.
- Wooden doors are passable. Fence gates are passable for the guard exit only. Iron doors and trapdoors are walls.
- Bounds: village centre +- (radius + 16) horizontally and +-12 vertically. Cap: 32,768 cells; a capped graph counts as "open" (passes).
- A villager whose bed is outside the main component is checked by a small BFS from its own bed, capped at 512 cells. That covers
  isolated 1x1 cells: they fail.
- "Village has an exit": the main component reaches a cell farther than radius + 2 from the centre.

### 1.4 Role requirements (work area around the claimed workstation; counts above the target add nothing)
Box sizes: S = 11x5x11 (r5, y-1..y+3), L = 17x5x17 (r8). Animals: entity query within 16 blocks horizontally, +-4 vertically.
| profession | basic (needed from L2) | advanced (needed from L4) |
|---|---|---|
| farmer | S/L: >= 24 farmland, >= 16 of them planted | >= 48 farmland, 2 crop kinds, a chest in S |
| fisherman | L: >= 32 water source blocks | >= 96 water, a chest in S |
| shepherd | 4 sheep | 8 sheep of >= 3 colours |
| fletcher | 4 chickens | 8 chickens, gravel or flint chest in S |
| librarian | S: >= 10 bookshelves | >= 20 bookshelves + an enchanting table in S |
| cartographer | S: >= 1 item frame | >= 4 item frames holding maps |
| cleric | S: a cauldron | + >= 4 nether wart on soul sand in L |
| armorer / weaponsmith / toolsmith | S: an anvil + a furnace (61/62/208) | + >= 3 furnaces total + a supply chest in S |
| butcher | 4 cows/pigs/chickens/sheep | 8 animals of >= 2 kinds |
| leatherworker | 4 cows or horses | 8 cows/horses + a chest in S |
| mason | S: a furnace | >= 3 furnaces + water in L |
| guard | the village has an exit (1.3), post in the main component, morale >= 30 | morale >= 60 + an armoury chest in S |

Interacting with the area (butchers using the pen, and so on) is a later feature. Today the area only has to exist (user, round 2).

### 1.5 Levels, progress, decay (user: 1 day for L2 up to 5 days for L5; 3 days unmet -> -1 level)
| level | name | needs required (to reach AND keep) | good days to reach it from the level below |
|---|---|---|---|
| 1 | Novice | none | - |
| 2 | Apprentice | home bed + space, food, role basic | 1 |
| 3 | Journeyman | + social, freedom | 2 |
| 4 | Expert | + decor, role advanced | 3 |
| 5 | Master | all + village happiness >= 60 | 5 |

- **Good day** (judged at dawn): every need for the *next* level is met. Progress += 1 x (1 - mourning). It does not depend on
  happiness: user round 7, no faster leveling.
- **Bad day:** a need of the *current* level is unmet. The villager gets a bad-day count, progress halves, and the UI warns ("2 days
  left before losing Journeyman"). Angry particles show while a player is within 16 blocks.
- **3 bad days in a row:** -1 level, never below 1, and progress resets. Any good day resets the count.
- Without needs for the next level, progress holds. The level stays while the current level's needs hold.
- **No catch-up:** an unloaded village does not age. At most one evaluation runs per loaded dawn, and several dawns skipped by
  `/time` or by sleeping count as one.
- On a level-up the villager gets that level's offers at once, rolled with the cycle seed. On a level-down they go.

### 1.6 Village happiness H (0-100, at dawn; inputs per user round 7, no player gifts)
| part | max | rule |
|---|---|---|
| Needs | 50 | 50 x average over adult villagers of (needs met / needs required for its next level, or for its current level at L5) |
| Safety | 25 | base 10. Guards: +10 at >= 1 guard per 8 villagers (pro rata below), +5 if the average guard morale is >= 40. No guards but a golem: +5. Attacks on villagers (1.6.4 `attackers`) in the last 2 days: -5 each, down to -10. Each mourning: -5, down to -10 |
| Leisure | 25 | bell reachable from the main component +5; well-decorated homes +6 x share; a jukebox that played in the village in the last day +4; a garden (>= 8 flowers within 16 of the bell) +4; families +1 each, up to +3; nitwits at the bell (alpha 2) +3 each, up to +9 (until then the room stays empty) |

**Effects** (user: more stock, better prices, more rare offers; NOT faster leveling):
- `stock_mult` = 0.75 + 0.75 x H/100
- `price_happy` = 1.10 - 0.30 x H/100 (+10 % at 0, -20 % at 100)
- `rare_chance` = 5 % + 20 % x H/100

### 1.7 Economy: bi-daily cycle, stock, size curve
- **Cycle** c = floor(day / 2), day = world time / 24000. At the first dawn evaluation of a new cycle each villager re-rolls its offers:
  - 2 offers per unlocked level, 3 at L5 for librarians, drawn without repeats from the level's pool (1.10);
  - the RNG is seeded `hash(world seed, villager UUID, c)`, so a reload rolls the same offers;
  - stock is set to `max(1, round(S x stock_mult x (1 - mourning)))`.
  - No mid-cycle restock (user).
- **Worked rule:** a villager that never reached its job site in the closing cycle keeps its old offers and stock (sold-out stays sold
  out). The UI says "could not reach its workstation".
- **Price multiplier** `m = size x price_happy`, clamped to 0.7..1.65.
  - `size = 1 + min(0.50, 0.02 x max(0, adults - 10))`, the user's gentle capped curve.
  - Sell offers: the player pays `round(E x m x level_factor)` emeralds.
  - Buy offers: the player gives `ceil(n x m)` items (capped at 64) per emerald.
- **Level factor** (the user's "L5 very expensive"): L1-L3 x1.0, L4 x1.5, L5 x2.5, on the emerald price of sell offers.
- **Prices over 64 emeralds** use emerald blocks (133): primary = floor(P/9) blocks, secondary = P mod 9 emeralds when the second slot is
  free. When the second slot holds the book (librarian), the price is ceil(P/9) blocks.
- Iron, iron blocks and diamonds the player sells to an armorer, weaponsmith or toolsmith go into the **village supply** (1.9).

### 1.8 Guards (morale need, patrol, outside access)
- **Entity:** `MobKind::Villager` with profession 15. Health 20 / 24 / 28 / 32 / 40 by level; melee damage 3 + weapon + (level - 1).
  It attacks zombies, skeletons, spiders, cave spiders, witches and slimes within 16 blocks (24 while hunting). It ignores creepers
  (designer's choice: no blasts inside the village) and endermen unless they attack it.
- Zombies, skeletons, spiders and witches target guards as zombies target villagers. Creepers do not.
- **Patrol** 13000-23000: every 400 ticks the guard picks a hunting spot.
  - Candidates are cells in the ring from the village radius to radius + 24 from the centre, with block light < 8, reachable by
    navigation (path of 48 or less).
  - Leaving and coming back need the village exit (1.3). That is the user's "very little setup": any walkable route through a door,
    gate or gap counts.
  - The guard hunts within 12 blocks of the spot. It goes home beyond radius + 32 or below 40 % health, and returns at dawn.
- **Morale** 0-100, starting at 50: +10 per hostile kill, -15 at each dawn.
  - Below 30: damage x0.8, no patrol (stays at the post), role need unmet. 30-69: normal. 70 or more: damage x1.15, speed x1.1.
  - A torch-spammed world with no monsters lets morale sink in about 4 days. Guards then lose levels, which is the user's purpose.
- **Loot trades:** a guard's kills fill a loot count (bones, string, gunpowder, spider eyes, ender pearls, rotten flesh). Its sell
  offers' stock is the smaller of the table stock and that loot.
- **Gear from smiths** (user, round 6):
  - Armour tier comes from the best armorer level in the village: none/L1 leather, L2-L3 chain, L4 iron, L5 diamond.
  - Weapon tier comes from the best weaponsmith level: none wooden, L1-L2 stone, L3-L4 iron, L5 diamond sword.
  - Upgrades run at dawn and spend the **village supply**:

    | upgrade | cost |
    |---|---|
    | chain set | 8 iron |
    | iron set | 24 iron |
    | diamond set | 24 diamonds |
    | iron sword | 2 iron |
    | diamond sword | 2 diamonds |
    | leather, wood, stone | free |

  - Supply comes from smith trades and from **supply chests**: chests in a smith's S box, emptied of iron, diamonds and their blocks
    (x9) at dawn.
  - Mob armour does not wear out in 1.6.4. Drop chance is 0 (no gear farming). Without supply the guard keeps its tier until it can
    pay.

### 1.9 Librarian books (user: L1 level-I ... L5 max level and rare ones)
- The highest book level offered for an enchantment with vanilla max M at villager level t: `t < 5 ? max(1, min(M-1, ceil(M*t/5))) : M`.
  - Sharpness (M=5): I / II / III / IV / V.
  - Protection (M=4): I / II / III / III / IV.
  - M=3: I / II / II / II / III.
  - M=2: I until L5.
- Single-level enchantments: Aqua Affinity and Flame from L4. **Rare** enchantments come only from L4 up and only through the
  `rare_chance` roll: Silk Touch, Infinity, Fortune, Looting.
- Price E = (6 + 8 x level) x (2 if rare) x level_factor, plus 1 book. Stock S: 3 at L1-L3, 2 at L4, 1 at L5.
- Luck of the Sea and Lure are offered only with `bp_fishing_enchants` on. Never above vanilla max (the ENCH bonus levels stay
  table-only).

### 1.10 Trade pools (base numbers before `m`; S = stock; "buy" = villager buys, "sell" = villager sells; 1.6.4 items only)
| prof | L1 | L2 | L3 | L4 | L5 (x2.5) |
|---|---|---|---|---|---|
| farmer | buy 20 wheat / 26 potato / 22 carrot (S16); sell 1E->6 bread | buy 6 pumpkin; sell 1E->4 pie, 1E->4 apple | buy 4 melon; sell 1E->18 cookie | sell 1E->cake, 2E->3 golden carrot | sell 4E->3 glistering melon, 12E->golden apple; rare 8 blocks->enchanted golden apple (S1) |
| fisherman | buy 20 string, 10 coal; sell 1E+6 fish->6 cooked | buy 15 raw fish; sell 2E->rod | sell 3E->4 lily pads, 1E->4 ink | sell 12-22E->rod ench 15 (S3) | sell 30-50E->rod ench 30 (S1); rare 20E->name tag |
| shepherd | buy 18 wool; sell 2E->shears | buy 12 dye (4 colours); sell 1E->wool any colour, 1E->4 carpet | buy 12 dye (4 more); sell 3E->bed | sell 2E->4 wool any colour | sell 3E->painting, 12E->16 wool any colour |
| fletcher | buy 32 sticks; sell 1E->16 arrows, 1E+10 gravel->10 flint | buy 26 flint; sell 2E->bow | buy 14 string; sell 3E->32 arrows | buy 24 feathers; sell 12-24E->bow ench 15 | buy 8 tripwire hooks; sell 40-60E->bow ench 30 (S1); rare: same with Infinity |
| librarian | buy 24 paper; sell 9E->bookshelf; 1 book (1.9) | buy 4 books; sell 1E->4 glass; book | buy 5 ink sacs; sell 4E->compass; book | buy book & quill; sell 5E->clock; 2 books | 3 books (max level, rares) |
| cartographer | buy 24 paper; sell 7E->empty map | buy 11 panes; sell 4E->2 item frames | buy 1 compass; sell 3E->2 paintings | sell 7E->item frame, 8E->4 empty maps | sell 8E->eye of ender (S2); rare (alpha 2) 30E->hostile-village map |
| cleric | buy 32 rotten flesh; sell 1E->2 redstone | buy 3 gold; sell 1E->2 lapis | buy 4 spider eyes; sell 4E->glowstone, 3E->potion I (healing / swiftness / fire res.) | buy 9 bottles; sell 5E->ender pearl, 6E->potion II or extended | buy 22 nether wart; sell 3E->XP bottle, 12E->splash II / extended; rare 40E->regeneration II |
| armorer | buy 15 coal; sell 5/9/7/4E->iron helm/chest/legs/boots | buy 4 iron (supply); sell 36E->bell, 3E->chain legs, 1E->chain boots | buy 1 lava bucket, buy 1 diamond (supply); sell 1E->chain helm, 4E->chain chest | sell 12-24E->iron piece ench 15 | sell 4-7 blocks->diamond helm/boots ench 30, 6-9 blocks->diamond chest/legs ench 30 (S1) |
| weaponsmith | buy 15 coal; sell 3E->iron axe, 4E->iron sword | buy 4 iron (supply); sell 36E->bell | buy 24 flint | buy 1 diamond (supply); sell 10-20E->iron sword ench 15 | sell 6-9 blocks->diamond sword ench 30, 5-8 blocks->diamond axe ench 30 (S1) |
| toolsmith | buy 15 coal; sell 1E->stone tools | buy 4 iron (supply); sell 4E->iron pickaxe | buy 30 flint; sell 6-15E->iron tool ench 10, 4E->diamond hoe | buy 1 diamond (supply); sell 15-25E->diamond axe/shovel ench 15 | sell 6-10 blocks->diamond pickaxe ench 30 (S1) |
| butcher | buy 14 raw chicken, 7 raw pork; sell 1E->mushroom stew | buy 15 coal; sell 1E->8 cooked chicken, 1E->5 cooked pork | buy 10 raw beef; sell 1E->6 steak | sell 3E->8 cooked beef | sell 2E->12 cooked pork; rare 20E->2 leads |
| leatherworker | buy 6 leather; sell 3E->leather pants, 7E->tunic | buy 26 flint; sell 5E->cap, 4E->boots | buy 4 leather; sell 7E->dyed tunic | sell 20E->iron horse armour | sell 24E->saddle, 40E->gold horse armour; rare 9 blocks->diamond horse armour |
| mason (user's hard items) | buy 10 clay balls; sell 1E->10 bricks | buy 20 stone; sell 1E->4 chiseled stone bricks, 1E->4 mossy cobblestone | sell 1E->4 cracked stone bricks, 1E->4 mossy stone bricks, 1E->4 clay blocks, 1E->4 stained clay | buy 12 quartz; sell 2E->4 quartz blocks, 2E->8 ice, 3E->4 mycelium, 1E->8 glowstone dust | sell 4E->4 obsidian, 8E->4 end stone, 6E->4 grass blocks, 15E->4 cobwebs; rare 20E->sponge |
| guard | buy 16 bones, 12 gunpowder | sell 1E->16 bones (loot) | sell 1E->16 string (loot) | sell 3E->ender pearl (loot) | sell 2E->16 gunpowder (loot); rare 30E->wither skeleton skull (S1) |

**Balance check** (H = 50, 20 adults, so m = 1.20 x 0.95 = 1.14):
| offer | price |
|---|---|
| L1 farmer bread | 1E (vanilla-like) |
| L3 librarian Sharpness III | 34E |
| L4 Protection III | 51E |
| L5 Sharpness V | 46 x 2.5 x 1.14 = 131E, so 15 blocks + book |
| L5 rare Fortune III | 30 x 2 x 2.5 x 1.14 = 171E, so 19 blocks |
| L5 diamond chestplate ench 30 | 7-10 blocks |

At 20 wheat a 1E, one Sharpness V costs about 2,600 wheat. That is very expensive by design (user, round 10), and it gets cheaper only
through happiness: the price falls by up to 30 % (-20 % below vanilla at H = 100).

### 1.11 Mourning (user, round 7)
Each villager death in the village opens a mourning entry: 7 days, -30 %, two entries stacking to -60 %. A villager that turns into a
zombie villager counts as a death.
- Mourning lowers production: restock amounts and level progress.
- Each entry is also -5 safety in happiness (1.6).
- Curing that zombie villager (stored UUID) removes its entry.

### 1.12 Food, breeding, curing, golems
- **Inventory:** 8 slots (1.14). A villager picks up bread, carrots, potatoes and wheat within 4 blocks; farmers also pick up seeds.
- **Wheat:** 3 wheat become 1 bread in the inventory.
- **Points:** bread 4, carrot 1, potato 1, baked potato 1.
- **Farmer work:** a farmer harvests ripe wheat, carrots and potatoes within L of its composter and replants from its inventory.
- **Sharing (1.14):** at the bell or near another villager, one with >= 24 points throws food to one with < 12, and a farmer with > 32
  wheat shares wheat.
- **Breeding (1.14):** two adults with >= 12 spare points above tonight's ration, and an unclaimed bed with 2 free blocks above it within
  48 blocks. Each pays 12 points. The baby is unemployed, or a nitwit at 1 in 12.
  - The 1.6.4 door-based mating goal is off under VOX. The population is bounded by beds.
- **Iron golems:** the 1.6.4 rules, unchanged (doors > 20, golems < population/10, 1/7000).
- **Zombie villagers:** the 1.6.4 infection and cure (weakness + golden apple) stay. Under VOX the zombie keeps the villager's `Vox`
  (profession, level, family). A cured villager gets them back at level - 1 (minimum 1) and re-rolls next cycle. There is no gossip
  discount.

### 1.13 Old worlds (user, round 8)
The first time a villager without `Vox` loads with VOX on:
- it gets `Vox{prof: 0, family: Profession, level: 1}` and claims a workstation of its family when one is placed; until then it is
  unemployed (no trades);
- its 1.6.4 `Offers` stay untouched (they are used again if VOX is switched off);
- its look stays the 1.6.4 one, by family.

**Removed (user 2026-11-16): the village kit and the well bell. Villages generate vanilla (block for block, VOX on or off); the player places beds, workstations and bells. Hostile villages (ALPHA2.md E5) are kept. The old-world bell migration stays.**

~~New villages generated under VOX get the **village kit** (alpha 1, WP-B):~~ (historical, removed)
- a bell on the well;
- one bed per villager the piece spawns;
- the workstation of each piece's role: library -> lectern, smithy -> blast furnace or grindstone or smithing table (piece RNG
  after vanilla's draws), church -> brewing stand, butcher -> smoker, field -> composter at a corner.

The kit is placed after vanilla post-processing, without any extra draw from the vanilla Random. Old villages get nothing: the player builds.

### 1.14 Alpha 2 (designed now, built later)
- **Hostile villages (1 in 20)**, seeded by `hash(world seed, start chunk)`:
  - bandits (profession 16) are hostile to players, with bandit guards;
  - walls and towers come from the user's schematics (custom structures);
  - a guarded vault chest holds emeralds, enchanted books, iron/diamond gear and maps.
  - **Conquest:** when every bandit guard is dead, the rest surrender (white particles) and become unemployed level-1 villagers. Weakness
    + golden apple converts a bandit in 60 s. The village flag turns friendly.
- **Cleric magic** (cooldowns scale with level):
  - a hostile within 10 blocks: splash slowness or weakness, every 10 s;
  - a hurt villager: splash regeneration, every 20 s.
- **Clothing (leatherworker L):** villagers in its village get +L half hearts of max health and +1 armour at L3 and L5. Happiness +2 x L,
  up to +8.
- **Nitwit leisure:** see 1.6. Nitwits keep using 8 food points a day (the drain).
- Other alpha 2 items:
  - a village food stock (option);
  - lectern, grindstone, loom and cartography-table functions;
  - raids later;
  - the user's barracks and defense tower schematics in villages;
  - real work interaction (butcher using its pen).

## 2. Data model, save format, network, UI

### 2.1 Code layout
- `crates/mc-core/src/vox_ext/`: pure, no world access.
  - `config.rs` (`VoxConfig`), `types.rs` (`Prof`, `Need`, `NeedReport`, `VoxVillager`, `VoxVillage`, `VoxOffer`),
    `prof.rs` (the 1.1 table and families), `trades.rs` (pools, roll, prices).
  - `needs.rs` (scoring from counts), `levels.rs` (1.5), `happiness.rs` (1.6, 1.11), `books.rs` (1.9).
- `crates/mc-core/src/world/vox/`: world runtime.
  - `poi.rs`, `eval.rs` (the dawn job), `schedule.rs` (goals), `food.rs`, `guards.rs`, `trade_hooks.rs`, `village_data.rs`.

### 2.2 Save (versioned, our format)
- **Villager entity NBT:** the vanilla `Profession`, `Riches` and `Offers` stay as they are, and a compound `Vox` is added:
  - `{V:1b, Prof:b, Fam:b, Lvl:b, Prog:f, Bad:b, Lock:b, Job:[I;x,y,z]?, Bed:[I;x,y,z]?, Inv:[8 stacks], Flags:i (slept, worked, met,
    ate), Cycle:i, Offers:[{A,B?,R,Uses:i,Max:i,Tier:b}], Need:i (last report bits), Hint:b[], Guard:{Mor:b, Tier:b, Wpn:b, Loot:[s]}}`.
  - With VOX off, the unread `Vox` compound is kept raw (`VillagerState.vox_raw`) and written back.
- **Zombie villager:** `VoxVillager` = the same compound.
- **Village data:** `<world>/data/mcrs_villages.dat`, NBT `{V:1, Villages:[{Id:i, Supply:{Iron:i, Diamond:i}, H:b, Mourn:[{Until:l,
  UUIDMost:l, UUIDLeast:l}], LastDay:l, LastCycle:i, Hostile:b (alpha 2)}]}`.
  - Each 1.6.4 `Village` gets a stable `vox_id`, written as `VoxId` in `villages.dat`. A village without one is matched to the nearest
    stored centre within radius + 16, or else gets a new id.
  - V is checked on load. An unknown higher version loads read-only (VOX acts as off for that world, with a log line).

### 2.3 Network (our protocol; COMPAT +1 once, at alpha 1)
- **Blocks** 206-217: ids < 256, no protocol change. Recipes and creative entries go to the client through `MCRS|Vox` Hello.
- **Entity metadata** (villager): index 17 `int` = prof | level << 8 | sleeping << 12 | angry << 13. Index 16 stays the family, so the
  1.6.4 renderer path keeps working.
- **Channel `MCRS|Vox`** (`mc-net/src/vox_channel.rs`), the `MCRS|Ench` convention: every message is `[VERSION=1][kind][body]`, and the
  client lists the channel in `REGISTER`.

  | dir | kind | body |
  |---|---|---|
  | S2C | 0 Hello | `[u8 parts bits]` (levels, economy, happiness, guards, ...) |
  | S2C | 1 Offers | `[window i8][entity i32][prof u8][level u8][count u8]{slot A, slot B?, slot R, uses i16, max i16, tier u8}` |
  | S2C | 2 Needs | `[entity i32][prog f32][days_next u8][bad u8][n u8]{need u8, state u8 (met/unmet/n.a./warn), hint u8, have i16, want i16}[H u8][size_pct i16][happy_pct i16][mourn_pct u8][mourn_days u8][days_to_reroll u8][supply iron i16, diamond i16]` |
  | C2S | 3 Pick | `[window i8][offer u8]`: 1.14 click-to-fill; the server moves the payment from the inventory into slots 0/1 (`MerchantMenu.tryMoveItems` idea) |

- The server still sends `MC|TrList`. A client that got Hello uses Offers and ignores TrList.
- Hint codes are a table in `vox_channel.rs`, and the client keeps the English text (vanilla-style wording).

### 2.4 UI
- **Trading screen (1.14 layout):** the offer list on the left, 7 rows visible plus a scrollbar. A row shows cost -> result, and a red X
  on a sold-out row, with "Stock 2/3" in the tooltip. Clicking a row sends Pick. On the right: the 1.6.4 payment slots and result,
  the level name ("Journeyman Librarian") and a progress bar in days (the 1.14 XP bar's place).
  - The texture is 1.14 `gui/container/villager2.png`, a manifest row with a fallback drawn from the 1.6.4 `villager.png` parts.
- **Needs panel:** a tab button above the list swaps the list for the panel:
  - one row per need with a tick or cross and a hint ("Home too small: 9/12 floor per bed", "No bookshelves nearby: 6/10",
    "Couldn't reach the bell", "Warning: 2 days before losing Journeyman");
  - a village block: happiness, prices "+14 % (size +20 %, happiness -5 %)", mourning "-30 % for 5 days", "New offers in 1 day",
    and the guard supply.
- An unemployed villager opens the panel only, with "Needs a workstation" and the family's list.
- **Textures:** the 1.6.4 villager textures stay for the five 1.6.4 looks. Modern art is a placeholder only for the new blocks and
  professions (1.1).
- **Blocks** (ids in `mc-backports/src/ids.rs`, rows in `bp_ext::blocks::BLOCKS`; recipes active while VOX is on):

  | id | block | function | recipe |
  |---|---|---|---|
  | 206 | composter | levels 0-8 (meta); seeds, saplings, leaves; bone meal at 8 | 7 wood slabs |
  | 207 | barrel | 27-slot container, window type 0 | 6 planks + 2 slabs |
  | 208 | blast furnace | furnace block entity, ores only, x2 speed, window type 2 | 5 iron + furnace + 3 stone |
  | 209 | smoker | furnace block entity, food only, x2 speed, window type 2 | 4 logs + furnace |
  | 210 | cartography table | claim only (alpha 1) | 2 paper + 4 planks |
  | 211 | fletching table | claim only (alpha 1) | 2 flint + 4 planks |
  | 212 | loom | claim only (alpha 1) | 2 string + 2 planks |
  | 213 | lectern | claim only (alpha 1) | 4 slabs + bookshelf |
  | 214 | grindstone | claim only (alpha 1) | 2 sticks + stone slab + 2 planks |
  | 215 | smithing table | claim only (alpha 1) | 2 iron + 4 planks |
  | 216 | bell | rings (sound) and calls villagers to gather | 3 sticks over 5 gold ingots, cup shape **(tunable)**; also sold by L2 armorer and weaponsmith; 1.14 has no recipe, but old villages need a way |
  | 217 | guard post | claim only | iron sword over an oak log, iron ingots left and right; placeholder texture |

  - **Bell look/name (user 2026-11-14, open):** the bell model "didn't really fit 1.6.4; still deserves brainstorming". The block works as a placeholder (small standing bell, gold-block stand-in for older clients); ringing = gather by day, alarm at night (user confirmed).
  - **User 2026-11-15:** still undecided; it may not be a bell at all. Keep the gold stand-in and its current name; build the behaviour (gather, alarm, fairness) where relevant, and no new player-visible text, sounds or looks that assume a bell. A4-8 (look) waits.
  - The stonecutter (200) is craftable while VOX or `bp_stonecutter` is on.
  - Block textures come from the 1.21.7 jar, with fallbacks in `assets.tsv` (`backport_assets.py`).

## 3. Performance budget (village scans: incremental, daily, cached)
- **Steady state:** under 2 us per villager per tick on top of 1.6.4. The schedule is a phase switch on time of day, the flags are
  booleans, and nothing scans per tick.
- **POI index:** per-chunk lists of (pos, kind) for the 15 POI ids (bed head, bell, workstations).
  - A list is built lazily on the first query, with a section scan only within the village Y band (centre +-16).
  - It is invalidated by a one-lookup hook (`VOX_POI[id]` for the old and new id) in `World::set_block_with_metadata`, next to
    `observers_saw`, and by chunk unload. It is not saved.
  - Claim queries for unemployed or bedless villagers run every 100 ticks, staggered, and read at most 7x7 chunk lists.
- **Dawn job (`world/vox/eval.rs`):** a sliced state machine.
  - One village at a time: the walk graph, then per villager the room flood (256 cells or less), the decor categories and the work-area
    box (2,000 reads or less), then happiness, cycle, gear and upgrades.
  - Budget: **4,096 block reads per tick** (about 0.25 ms). A 30-villager village finishes in under 100 ticks.
  - It runs only for villages whose box is fully loaded. Otherwise it is deferred, which is not a bad day.
- **Network:** Offers on open, after a trade and at re-roll. Needs once on open.
- **Bench:** a 3-village x 30-villager world, A/B with the master off, measured by tick-thread instructions (memory: perf bench =
  instructions).
  - Outside the dawn window: within +3 %.
  - Dawn window: the peak tick is at most 1 ms above the baseline.
- **Memory:** about 0.5 KB per villager and about 1 KB per village. A walk graph is a `HashSet<i64>` freed after the job.

## 4. Build plan

**WP-0, skeleton (Haiku/Sonnet, small, lands first; the other WPs build on it in parallel):**
- `vox_ext/{mod,types,config}.rs` with the types and field names of 2.1-2.2, and the config keys with defaults (every number in
  section 1);
- the registry rows and the page (section 0), `ext_vox.rs` and the `ExtSpec`;
- `mc-server/src/settings.rs` parses the keys, `HostConfig.villagers`, `Server::set_villager_overhaul` sets `World.vox`, and
  `integrated.rs`/`integrated_start.rs` do the same for single player;
- the block id constants 206-217 in `mc-backports/src/ids.rs`;
- `mc-net/src/vox_channel.rs` with the message structs and codec (2.3) and a round-trip test.

### Alpha 1 = the core loop (user, round 9): four builders in parallel on WP-0, disjoint files
| WP | contents | files / functions |
|---|---|---|
| **A, rules and trading** | pools 1.10 with prices 1.7 and books 1.9; roll(seed, prof, level, ctx) -> offers; needs scoring, levels and decay (1.5), happiness and mourning math (1.6, 1.11) as pure functions with unit tests; trade hooks: `villager_get_offers` returns VOX offers, `villager_trade` counts stock, adds smith buys to the supply and skips the 1.6.4 trade level-up | `vox_ext/{trades,books,needs,levels,happiness,prof}.rs`; `world/trade.rs` (`villager_get_offers`, `villager_trade`, `villager_add_trade_offers` guard) |
| **B, blocks and village kit** | 12 blocks: rows, shapes, collision, drops, recipes, creative, names; barrel / blast furnace / smoker / composter / bell behaviour; assets manifest rows; village kit (1.13) | `mc-backports/src/ids.rs` (BLOCKS), `bp_ext/blocks.rs`, `bp_ext/recipes.rs`, new `bp_ext/vox_blocks.rs`, `world/bp_blocks.rs`, `structure/village.rs` (`post_process` tail), `client/src/block_render_table.rs`, `client/src/block_renderer/*`, `client/src/creative.rs`, `lang_names.rs`, `crates/mc-backports/assets.tsv` |
| **C, world runtime** | POI index and claims; dawn job (scans 1.3/1.4, cycle, gear, supply chests); schedule goals (work, gather, meal, sleep, wander); farmer harvest; food inventory and sharing; 1.14 breeding; mourning events; zombie keep and cure; `Vox` NBT; `mcrs_villages.dat`; guards (1.8: goals, targeting, patrol, morale, gear, loot) | new `world/vox/*.rs`; `world/villagers.rs` (goal dispatch when VOX is on); `entity_nbt.rs`; `village.rs` (`VoxId`); `world/zombies.rs` (`zombie_convert_to_villager`); `world/targets.rs` (mobs target guards); `world.rs` (POI hook, `World.vox`) |
| **D, network and client** | send Offers/Needs/Hello and handle Pick (autofill); metadata index 17; 1.14 trading screen and needs panel; sleeping pose, angry particles; textures by profession; guard drawn on the zombie-villager humanoid with armour; COMPAT 27 -> 28 | `mc-server/src/menu_net.rs` (`open_trader`, new `vox_net.rs`), `mc-server/src/tracker.rs` (metadata), `client/src/container_screens/trade.rs` (rewrite), `client/src/net_client/mod.rs` (channel), `client/src/entity_render.rs` + `mob_models.rs`, `mc-update/src/lib.rs` (COMPAT) |

C is the largest piece (L). If two builders are free, split it by file: C1 = everything except guards, and C2 = `world/vox/guards.rs`
+ `targets.rs`. C2 builds on the C1 types and lands after C1. Each WP runs `preland.py --quick`. Landing order: A, B, C(1, 2), D,
then one alpha integration build.

**Alpha 2:** hostile villages and conquest; cleric magic; clothing; nitwit leisure; the village food stock option; lectern, grindstone,
loom and cartography functions; hostile-village maps; user schematics (barracks, defense tower) in the village kit; work-area
interaction; raids (backport, later).

## 5. User test plan (alpha 1; a new creative/survival world plus an old 1.6.4-era world copy)
| # | try | expected |
|---|---|---|
| 1 | Open an old world with a village | villagers keep their old looks, show "Novice", trading shows only the needs panel ("Needs a workstation") |
| 2 | Place a lectern near a 1.6.4 librarian | it walks to it, claims it within about 10 s, offers L1 trades with one level-I book |
| 3 | Same with a blast furnace next to a 1.6.4 farmer | ignored (family); a smith takes it instead |
| 4 | A new world: find a village | bell on the well, beds, workstations in houses; new professions show placeholder looks |
| 5 | Watch a day | work at the job site (2000), gather at the bell (9000), eat, sleep lying in beds (12000); doors used |
| 6 | Give a villager a 2x2 room with a bed | panel: "Home too small: 4/12"; at 3x4, 3 high: tick |
| 7 | Fill a room with 50 carpets, then add a flower pot | carpets: decor 1/2 (cross); with the pot: tick |
| 8 | Trap a villager in a 1x1 trading cell | freedom cross; at L3+, warnings, and after 3 days -1 level (never below 1) |
| 9 | Meet all L2 needs for 1 night | Apprentice at dawn, 2 new offers |
| 10 | Buy out a book | sold-out X; same offers after a reload; new offers and stock 2 days later |
| 11 | Grow the village from 10 to 25 adults | prices +30 % (panel shows size %); higher happiness lowers them |
| 12 | Kill a villager | panel: mourning -30 % for 7 days; a second death: -60 %; less stock at the next re-roll |
| 13 | L5 librarian | 3 books incl. max level, prices in emerald blocks (for example Sharpness V about 15 blocks) |
| 14 | Place a guard post, no exit from a walled village | guard cross "No way out of the village"; open a gap or gate: tick |
| 15 | Night with dark land around the village | guards leave through the gate, hunt, come back at dawn; morale rises (panel) |
| 16 | Torch-spam everything | morale falls over days, guards stop patrolling and lose levels |
| 17 | Armorer to L4 + 24 iron in its supply chest | guards wear iron at the next dawn; the chest's iron is gone; dead guards drop no gear |
| 18 | Breed: throw bread, free beds | a baby appears only if a free bed exists |
| 19 | Zombie infects a villager, cure it | it returns with its profession at level - 1; the mourning entry is removed |
| 20 | Turn Villager Overhaul off, reload | 1.6.4 villagers and trades again; turn it on: levels and offers back |

## 6. Consul and Town Hall (user, 2026-11-11, alpha 1)
- New profession CONSUL; workstation TOWN HALL block (craftable, player-built, never generated; next free block id after 217).
- Valid Town Hall: the block inside the village in a qualifying room (>= 40 floor blocks, a bell or banner within 16 blocks); an unemployed villager claims it and becomes the Consul (one per village).
- **Update (user, 2026-11-15): no bell or banner distance rule.** A Ledger is valid inside a village in a room of >= 40 floor blocks, nothing else; an unemployed villager claims it and becomes the Consul (a villager outside every village does not claim it).
- **Update (user, 2026-11-15): the Ledger setup screen.** Right-clicking a Ledger that is not set up opens a vanilla-styled setup screen (like the Ledger screen) instead of the chat line. It lists each requirement with a tick or cross and the current value: inside a village (which one, or the distance to the nearest), room floor size (n/40), a Consul (an unemployed villager has claimed it, or none is free and how to get one: breed one or break a villager's workstation), and what happens next (the Consul takes the Ledger, then the player claims it as King). It updates live while open (the screen asks the server about once a second) and gives way to the Ledger screen the moment the Ledger is set up. No chat spam. Wire: `MCRS|Vox` SetupStatus (kind 14, S2C) and SetupAsk (kind 15, C2S), only to a client that lists the feature channel `MCRS|Vox.Setup`; a client without it keeps the chat line.
- Control: anyone nearby can open the Consul UI and view; governors (player list, stored per village) can edit; with no governors set, anyone nearby can edit.
- Consul UI (WP-D): village overview (happiness H, population, mourning, size price multiplier, guard morale), villager list with needs (ticks/crosses + hints, days to next level / decay), rename village (name shown on entering, in the UI, on maps), manage governors (add/remove by player name).
- Data (WP-0/C): `VoxVillage { name, governors: Vec<String>, town_hall: Option<BlockPos> }` in mcrs_villages.dat; network messages VillageInfo / VillageEdit (WP-0 codec, WP-D UI, WP-C server handling with the permission check).
- Later: village banner designer.

### 6.1 Update (user, 2026-11-11): Ledger, members, kings, kingdoms
- The town hall block is named **Ledger**.
- Members: any player joins a village at its Ledger. The first claimer is **King**; Kings can add/remove other players as King. Kings edit (rename, manage Kings and members); members and strangers can view.
- Prices: non-members (strangers) pay **+50 %** on top of the size curve; a village with no Ledger treats everyone as a stranger. (Supersedes "same prices for everyone".)
- A player can be a member of any number of villages. Villages can be grouped into one **Kingdom/Empire** (a name, its villages, its Kings); a village shows "Village name, Kingdom name". Alpha 1: data + Ledger UI to create/join a kingdom by name; alpha 2: kingdom-wide view.
- Data: `VoxVillage { name, kingdom: Option<KingdomId>, kings: Vec<String>, members: Vec<String>, ledger: Option<BlockPos> }`, `Kingdom { id, name, kings: Vec<String> }` in mcrs_villages.dat (versioned).

## 7. Workstations update (user, 2026-11-11; textures in .gib/Textures, see villager-design-answers.md round 13)
- Butcher -> BUTCHER BLOCK (no smoker in the game; no player function). Armorer -> KILN (no blast furnace block): cauldron model, user top texture, filled with animated lava, light 13. Mason -> existing stonecutter. Librarian -> enchanting table (no lectern).
- Barrel: a working container block (chest-like) with the user's open/close sounds. Cartography table: block now, function later.
- Easel and lathe: new user textures; break faster with axes (wood material).
- WP-B builds these blocks with the user's textures via the asset manifest `user` source (32x32 face maps decoded per *_Texture_map.txt; JSON models for barrel / fletching / cartography).

## 8. Alpha 4 (user, 2026-11-14): "why is my village unhappy" first (proposal: `U:/mcwt/reports/vox-alpha4-proposal.md`)
- **A4-0 contract** (COMPAT 35): `MCRS|Vox` kinds 10 Happy (the three whole-number parts, summing to the shown happiness, + one row per input with have/want), 11 Price (who pays, factor percents, one breakdown row per offer), 12 History (the chronicle, A4-2 fills it, nothing draws it yet), 13 Ui (flags of the switches; sent after Hello). Older clients ignore unknown kinds. Keys in `villagers.properties` ("Village UI"): `ui.happy-parts`, `ui.need-hints`, `ui.price-breakdown`, all default on (the user asked for the explanations; each is a hover or one split line, nothing added to the vanilla layout).
- **A4-1, built:** (1) the Ledger Overview's Happiness line reads `Happiness 62: Needs 38/50, Safety 15/25, Leisure 9/25` (parts rounded so they add up to the total) and hovering it lists the inputs, green where as wanted and red where not (guards 2 of 3 wanted, jukebox no, ...); the trade screen's Village tab shows the same three parts. (2) Need marks on the Ledger's Villagers tab and the trade screen's Needs tab have a hover tooltip: need, met / missing / at risk, the villager's own hint (when known), and one plain line on how to fix it; the Villagers tab lists the unhappiest villager first. (3) Hovering an offer shows `Price: 17` and the steps (base, village size, happiness, price limit, stranger fee or rounding); the steps add up exactly to the price (in tenths).
- **Not built (user, round 17 and the proposal's notes):** no need counts on the Overview, no "show me" outline, no projects. VOX has no reputation: the player-specific part of a price is member or stranger only, so the breakdown has no reputation line. The level factor (x1.5 / x2.5) is not applied by `priced_offer` (the pools carry it), so it is not a step either.
- Known limit: the happiness inputs are runtime (counted at each dawn, not saved), so a freshly loaded world shows the one-number Happiness until its first dawn.

### 8.3 Playtest 1115 fixes (V1, V3-V6; the user's notes `playtest-0713-notes.md`)
- **V1 Bell (user: likes the look "for now"):** the bell works only attached. Metadata: 0 = standing on the ground (inert: no ring, no gather, no village heart, no `bell_reachable`), 1 = hanging under a solid block or a fence (a 2x2 pixel hanger up to the block above; the bell lifted 5 pixels), 2..5 = hanging on the side of a fence (the number is the face clicked: 2 north, 3 south, 4 west, 5 east; the fence is on the opposite side; the bell is lifted 5 px and pulled 3 px towards the fence under a two-bar arm that reaches the post). Placement: clicking the underside of a block or fence, or a side of a fence, attaches; a side click with a block above also hangs it; the top of a block (the ground) places a standing, inert one. A hanging bell whose support goes drops as an item (neighbour update); a ground one stays and is simply inert. Old worlds: bells placed attached keep working; ground ones stop (one log line `[vox] a bell at ... is not attached`, once per run). Boxes follow the mount (`bell_shape`). The well's bell now hangs under the arm of a small fence gallows on the roof (same cell). The fallback row for older clients (a block of gold) is unchanged. No new id or packet (no COMPAT bump).
- **V3 Work animation:** inside a burst the arms swing in separate slow strokes (hammer 11 ticks, stir 16 ticks) with a pause of folded arms between them (14 / 18 ticks); the rest between bursts is 110-230 ticks (was 80-160), so the work sound plays about 20 % less often. A work item is drawn in the hands (5 px down, 1.5 px forward of the old spot); a meal's food stays at the mouth.
- **V4 Texture:** with the overhaul only a nitwit is green (`vox_show::NITWIT_TEXTURE`); an unemployed villager (and the Consul, family 5) wears `vox_show::BLANK_TEXTURE` (the plain farmer robe). That constant is the one place to swap in the user's later farmer textures.
- **V5 Sleep pose:** a villager in its bed is turned like a sleeping player (bed orientation, then 90 about z, 270 about y), head on the pillow end, face up; the head yaw (which the server sets to the bed orientation) drives it, not the unsynced body yaw.
- **V6** A villager asleep makes no idle sound (the ambient draw still runs).
