# Coverage gap audit (G1, 2026-10-18)

Question: where have we NOT compared the port against the original jar? Model: the Peaceful bug (`world/players.rs:277` heals a
dead player inline, `LivingEntity.heal`'s `health > 0` guard skipped): a setting (difficulty 0) x a rare state (dead).

**Method and limits.** Reading only, at commit 915dc281, no builds, no captures. Sources: the 354 suite files, the ~344
`Scenario*.java` headers (read in full), the 306+29+5+1 oracle tests, `docs/FIDELITY.md`, `docs/MUTANTS_VM.md`, the QUEUE, and
greps of the Rust and the vanilla sources (the suite count is 354 files). Findings tagged **[S]** are static (I read the Rust path and the vanilla path; a
20-tick probe must confirm them before a fix); **[K]** = known (in QUEUE / NOT_PORTED / a pending note). `docs/NOT_PORTED.md` is
stale (header 2026-10-14, 282 rows; the panics in the code today are 200: mc-core 162, mc-server 25, client 13); several of its
rows are the real crashes below, listed there as "FALLBACK" or without a reachability rating. Regenerating it from the code
(grep `panic!|expect(|assert!` with "not ported|not yet") is one of the cheap tasks at the end.

## 1. What exists (inventory)

| Layer | Count / content |
|---|---|
| Oracle suites (`oracle/suites/*.json`) | 354 (seed 3 in 376 of 385 world entries; level-type DEFAULT in all; 14 with spawn-monsters true, 16 with spawn-animals false; view-distance 4 in 2; pvp false in 2; enable-command-block in 1) |
| Scenario classes (`oracle/java/server-src/oracle`) | ~344 `Scenario*.java` + `PlayerProbe` built-ins (join, walk, fly, place, dig, pickup, menu, chest, table, furnace, death, eat, orbs, tempt, breed, attack ...) + IntegratedProbe (6 suites), ServerProbe / StructureProbe / FeatureProbe / Nether / End / Region / Nbt probes for whole-world and unit-level goldens |
| Oracle tests | mc-core 29, mc-server 306, mc-jvm 5, mc-net 1 (packets: 82 ids, 3,931 records) |
| Soaks | worldsoak, stormsoak, long1000/1900, edgesoak 1-2, bordersoak 1-2, savesoak 1-2, crowdsoak 1-3, mpsoak 1-2, firefuzz, redfuzz, hazfuzz, pistfuzz, railfuzz, boatfuzz, tntcarts x5, b4* x32 (portals) |
| Unit tests | 1,399 `#[test]` (87 client files) |
| GPU scenes | 243 files in `tools/screens/scenes` (world, entities x28, particles, hands, signs, skulls, HUD, chest / enchant / book / skull / creative / player inventory GUIs, fishing, riding, sneaking) |
| Mutation | `docs/MUTANTS_VM.md`: D183-D241, B2 (nether_mobs 28/50, wither 37/50, combat partial); weak: D208 commands 3/28, D204 craters 1/12, D233 1/9, D234 slimewater 0/7, D239 pending ticks 12/38, D240 java math 2/25, D184 16/32 |
| Code coverage | **never measured** (no llvm-cov / tarpaulin anywhere in tools or docs) |

Reading of the settings in the suites: **difficulty** is set explicitly by about 35 scenarios, almost all to 2 or 3 (survival sets 2, 3;
cmds4 runs `/difficulty peaceful`; witherbuild uses 0); scenarios that never set it run at the harness default 1. Game rules:
`cmds4`/`cmds5` flip each one once; `mobGriefing` is also in creeper / farmland / fireball / projhit.

## 2. Coverage table (C = covered by an oracle, P = partial, N = none; the gap id points to section 4)

| System | Covered by | Missing |
|---|---|---|
| **World gen** terrain, caves, biome layers (default, largeBiomes, 1.1), decorators, lakes, dungeons, trees, snow / ice | C: terrain, terrainbiomes, layers, biomesrc, decorators, features, population, ~10 seeds | FLAT (superflat) not ported [K]; seeds other than 3 only in gen goldens |
| Structures: mineshaft, stronghold, temples, village, fortress | C: layouts + block post-process (structures, features, 9 whole worlds) | saved structure files `data/<Name>.dat` neither written nor read (G17); no whole-world golden reaches a stronghold ring (spawn area only) |
| Nether, End gen + fortress mobs, End platform / dragon | C: nether*, end*, netherpop, portal suites, enddragon* | - |
| **Blocks** liquids, falling, fire, plants, crops, leaves, grass, ice, snow | C: ticks, fire, plants, falling, rain, thunder, bonemeal, farmland, liquidmix, firefuzz | fire spread vs difficulty 0 / 2 / 3 (G9) |
| Redstone: torches, repeaters, comparators, plates, buttons, levers, tripwire, note, lamps, daylight, doors, pistons, rails, dispensers, droppers, hoppers, furnaces, TNT | C: circuits, redstone, pistons*, rails*, hoppers, dispensers*, fuzzers | comparator reading a jukebox with a record panics (G11); hopper / dropper <-> brewing stand panics (G5); command block neighbour update panics, never executes (G10) |
| Containers: chest, ender chest, furnace, brewing, enchant, anvil, beacon, hopper, trade, horse, minecart menus | C: chest*, enchant, anvil*, brewing, beacon*, trade (farmer, blacksmith), horse*, cartmenu, overopen | villager librarian / priest / butcher offers (G16) |
| **Items** use in air, use on block, placement of all 163 block ids, buckets, tools, food, potions, eggs, books, fishing, fireworks, throwables | C: useair, useitems, placeall, buckets, tooluse, potions, splash, eat, book, fishing*, throw* | water bucket in the Nether panics (G7); bat egg [K]; crafting grid specials panic (G1) |
| Crafting: 266 recipes x 5,525 grids | C: recipes | dye leather armour, firework rocket / star, copy map, zoom map panic (G1) |
| Enchantments | table / anvil / bow / thorns / protection / fortune / silk / efficiency / unbreaking / knockback / fire aspect / sharpness / smite C | **looting ignored**, **respiration ignored**, bane of arthropods unverified (G8, G13) |
| Status effects (23) | C: effects, potions, beacon, cmds4 | consumers per effect on dead player (G12) |
| **Mobs** (all 40 kinds: AI, spawning, drops, NBT) | C: ~120 suites (animals, monsters, nether, end, villagers, golems, wolves, ocelots, horses, witch, wither, dragon) | peaceful / easy behaviour (G9); biome-specific spawns only through painted biomes (G20); drops with looting (G8) |
| **Player**: movement, hunger, exhaustion, regen, damage, death, respawn, bed, sleep, xp, creative, adventure, riding, PvP, portals | C: walk, fly, survival x2, death, beds, creative*, pvp*, portals x8, b4q* | difficulty 0 / 1 in hunger, regen, death (G3, G9); dead for more than ~3 ticks (G12); quit while asleep (G6); stats / achievements A1 running |
| Player files / world save: region, level.dat, players, villages.dat, scoreboard.dat, idcounts.dat, map_N.dat | C: region, chunknbt, entity nbt, savesoak, check_*_export scripts | Sleeping player data panics (G6); map in an item frame panics on chunk read (G2); maps files read back P |
| **Commands** (33) + selectors + tab complete | C: cmds 1-6, sboard 1-4, spread | mutants survive (3/28); `/publish` on a dedicated server panics (G23) |
| Scoreboard, teams | C: sboard 1-4 | - |
| Chat, spam kick, packets | C: chat, integrated, packets | - |
| **server.properties** | C: pvp, spawn-animals / monsters, level-seed, generate-structures, op-permission-level, enable-command-block (editor only), force-gamemode (command only) | **spawn-protection with ops (G4)**; allow-flight, view-distance != 4 / 10, max-players, white-list at login; REFUSED at start-up: spawn-npcs=false, texture-pack, force-gamemode login, player-idle-timeout, query, rcon, allow-nether=false, max-build-height, hardcore, FLAT, gamemode=-1 (G15) |
| Login over a socket (handshake, version, name, ban, whitelist, full, duplicate) | C: unit tests, scripts (`check_multiplayer_net.py`) | no oracle: the original runs in-process on a memory connection (G14) |
| Integrated server (pause, LAN, locked, queue, hard) | C: worldintegrated x6 | hardcore creation, bonus chest [K] |
| **Client** rendering: world, entities, particles, hands, signs, skulls, HUD, 7 GUIs | C: 243 scenes, 0.000 % | other container GUIs, death / pause / options / title / world list / chat / stats screens P (unit tests, by eye) (G18); client panics: comparator beside a repeater (G11) |
| Client sounds, input, options | P: unit tests, S1 / S2 by reading | no differential |

## 3. Findings from the code (all [S] unless marked)

| # | Where | What | Impact |
|---|---|---|---|
| F1 | `crafting.rs:213-236`, `menu.rs:313` | `Err(NotPorted)` -> `panic!("crafting ..: not ported")` for DyeArmor, Fireworks (rocket, star), map copy, map zoom, raised whenever the grid MATCHES | any player who puts leather armour and a dye in the grid: packet 102 panics, `contain_packet_panic` kicks "Internal server error" |
| F2 | `entity_nbt.rs:1251` | `assert!(stack.id != 358, "a map in an item frame is not ported")` in the READ of an item frame (the live frame with a map is ported: `hanging.rs`, `tracker.rs`) | a map wall survives until its chunk unloads or the world restarts; the reload is a chunk load: in the tick a crash report (and again at every start when the chunk is in the spawn area), from a move packet a kick |
| F3 | `entity_nbt.rs:1492`; `mc-server/lib.rs:786` | `save_player` keeps `Sleeping:1` (vanilla `PlayerManager.remove` does not wake the player either); `read_player` panics on it | quit in a bed (or an autosave while asleep, then a stop) -> the next login / world load panics |
| F4 | `tools.rs:57` | `yeets_water && liquid == 8` -> panic (the Nether fizz is not ported) | every player who pours water in the Nether: kick |
| F5 | `liquid.rs:51-176` + `NEIGHBOR_NOOP` | command block (137) is the ONLY registered block with no `neighborChanged` arm (script over `block_table.rs`) -> `panic!("neighborChanged of block 137 ...")`; `tick_block` 137 panics too; `CommandBlock.run` does not exist | placing any block or toggling redstone next to a command block: tick panic = server crash report; execution: none [K: "do not execute"] |
| F6 | `hoppers.rs:182,411` | hopper <-> brewing stand `panic!` | potion automation: crash in the tick |
| F7 | `redstone.rs:1103-1105` | comparator reading a jukebox with a record `panic!` (empty jukebox is fine) | crash in the tick |
| F8 | `client/block_renderer/special2.rs:627` | a powered comparator pointing into a repeater's side panics the renderer | client crash while meshing |
| F9 | `players.rs:277` | peaceful heal without the `health > 0` guard [K: p6-7 pending note] | dead player on Peaceful stands up with 1 hp and never respawns |
| F10 | `mobs.rs:631-668`, `living_drops`, `living_die` | drops "looting 0", rare drop `nextInt(200)` without `- looting`; no `ench_level(.., 21)` anywhere in `world/` | silent: a Looting sword gives vanilla's drops minus the bonus, and the Random streams differ afterwards |
| F11 | `hazards.rs:276`, `mobs.rs:385` | "no respiration": `updateBreathUnderwater` has no `nextInt(level + 1)` draw (no `ench_level(.., 5)`) | silent: breath / drowning differ, one Random draw per tick missing |
| F12 | `mc-server/interact.rs:403` | "isSpawnProtected: there are no operators, nothing is protected" | wrong on every dedicated server with an op (`DedicatedServer.isSpawnProtected`: overworld, ops list not empty, not op, radius 16 square around the world spawn): non-ops can dig and build at spawn; `canModify` (bucket, bottle, lily pad, egg) likewise |
| F13 | `structure/mod.rs:825` | structures are never saved to `data/<Name>.dat` (and vanilla's are not read) | vanilla export is fine only if the starts are re-derived equal; unverified |
| F14 | `settings.rs:213-252` | 11 refused keys (section 2) | server refuses to start: known, but it is a feature list |
| F15 | `commands/basic.rs:228` | `/publish` on a dedicated server panics | operator typo = crash |

Checked and fine: every `use` of a block class, the `neighborChanged` / `tick` dispatch (except 137), the 163 block placements, item
`startUsing`, all death-message sources, biome creature lists (ids 0-22), client-to-server packet ids (all handled), the player
login refusals exist in `netio.rs` / `admin.rs`, hardcore clamp, game-rule sites (mobGriefing 11 of 11, doFireTick, keepInventory,
doMobLoot, doTileDrops, naturalRegeneration, doDaylightCycle, doMobSpawning present; `commandBlockOutput` has no site because
command blocks do not run).

## 4. Ranked gaps (risk = frequency F x chance the port differs P x damage D, each 1-5)

| # | Gap | F | P | D | Score | Evidence |
|---|---|---|---|---|---|---|
| G1 | Crafting specials: dye armour, firework rocket / star, copy map, zoom map | 5 | 5 | 3 | **75** | F1 |
| G2 | Map in an item frame: chunk reload / restart | 3 | 5 | 5 | **75** | F2 |
| G3 | Peaceful (and every difficulty) x dead player | 3 | 5 | 4 | **60** | F9, the model |
| G4 | Spawn protection with ops (dedicated server) | 4 | 5 | 3 | **60** | F12 |
| G6 | Quit / autosave while asleep, then load | 3 | 5 | 4 | **60** | F3 |
| G7 | Water bucket in the Nether | 5 | 5 | 2 | **50** | F4 |
| G9 | Difficulty 0 / 1 / 2 / 3 matrix (regen, hunger, starvation, monsters vanish, spawns, fire spread, portal pigmen, zombie vs villager, door breaking, arrow accuracy, damage scaling, cave spider poison, skull effect) | 5 | 3 | 3 | **45** | tested at 2 / 3 mostly, 0 only witherbuild + cmds4 |
| G5 | Hopper / dropper / dispenser <-> brewing stand | 2 | 5 | 4 | 40 | F6 |
| G8 | Looting enchantment ignored | 4 | 5 | 2 | 40 | F10 |
| G10 | Command blocks: neighbour panic + no execution | 2 | 5 | 4 | 40 | F5 |
| G11 | Comparator + jukebox (server), comparator beside repeater (client) | 2 | 5 | 4 | 40 | F7, F8 |
| G12 | Dead-player state soak (effects, hunger, hazards, packets, mobs, plates, pickups, menu, riding, leash) | 3 | 3 | 4 | 36 | generalises G3 |
| G21 | Dimension x action matrix (overworld / Nether / End: water, lava, ice, bed, fire, torches, eggs, breeding, boats, cauldron, potions, bonemeal, saplings) | 4 | 3 | 3 | 36 | G7 was found by one cell of it |
| G15 | Refused server.properties as features: allow-nether=false, hardcore, idle timeout, force-gamemode login, spawn-npcs, max-build-height, texture-pack | 3 | 5 | 2 | 30 | F14 |
| G14 | Socket login paths vs the original (version, name, ban, IP ban, whitelist, full, duplicate, ping, repeated handshake) | 4 | 2 | 3 | 24 | no oracle |
| G20 | Biome matrix: natural spawns, mob behaviour, snow / ice, rain per biome (desert, jungle, swamp, taiga, snow, mushroom, ocean) | 4 | 2 | 3 | 24 | seed 3 spawn in 376 of 385 |
| G13 | Respiration (F11), bane of arthropods, lure n/a | 2 | 5 | 1 | 10 (+ Random drift) | F11 |
| G16 | Villager trades of professions 1, 2, 4; restock; level up | 4 | 2 | 2 | 16 | ScenarioTrade uses 0 and 3 |
| G18 | Pixel scenes for the other GUIs (crafting, furnace, dispenser, hopper, anvil, beacon, trade, horse, death, pause, options, title, world list, chat) | 5 | 2 | 2 | 20 | FIDELITY D129 / D39 |
| G19 | Weak mutation spots (section 1) | - | - | - | 20 | MUTANTS_VM |
| G17 | Structure data files and vanilla export | 2 | 2 | 3 | 12 | F13 |
| G22 | Exotic NBT on load (knockback modifier ops 1 / 2, falling block tile data, minecart display tile, status effect ids > 23, attribute with > 12 modifiers) | 1 | 5 | 4 | 20 | `entity_nbt.rs` asserts |
| G23 | `/publish` on a dedicated server | 1 | 5 | 3 | 15 | F15 |
| G24 | No code-coverage measurement | - | - | - | meta | do first |

Not present at all (features, not test gaps) [K]: superflat, bonus chest, hardcore world creation in the client, dedicated hardcore,
query, rcon, resource pack screen (RP1), bat spawn egg, achievements / stats client (A2 running).

## 5. Slices (agent-sized; each is a probe-first slice: capture the original, then make the port identical)

**S0 (VM job, first, S): line coverage of the oracle tests.** On GCP: `RUSTFLAGS=-C instrument-coverage`, run `testpar` over mc-core /
mc-server oracle tests, `llvm-profdata` + `llvm-cov report --show-functions`; deliver `docs/reports/oracle-coverage.txt`: functions and
files with 0 hits ranked by size, grouped by module. It finds the unknown unknowns this audit cannot read; expect it to confirm G1, G5,
G7, G10, G11 and to add new ones. Needs `rustup component add llvm-tools` on the VM. No code change.

**S1 crash sweep A (M): G1, G2, G6, G22.**
- `ScenarioCraftspecial`, suite `worldcraftspecial` (`{"level-seed":"3","mode":"players 260 craftspecial","boot":true,"spawn-animals":"false","spawn-monsters":"false"}`).
  Survival player at a stone stage, inventory (2 x 2) and a crafting table (3 x 3, template `oracle_table.rs`). Rows: leather helmet / chest / legs /
  boots + 1, 2, 3 dyes (metas 0-15, a re-dye, iron armour + dye = no result, two pieces + dye = none, 8 dyes); firework star (gunpowder + dyes + each
  modifier: glowstone, diamond, ghast tear, fire charge, feather, gold nugget, head; fade dyes), rocket (paper + 1-3 gunpowder, + 1-7 stars);
  copy map (filled + empty, + 2 empty), zoom (8 paper + map at scale 0-3, 4 refused); every result taken by click, shift-click and drag-out. Compare:
  every slot packet (103 / 104) with item NBT, grid after take, `map_N.dat` / `idcounts.dat` (map rows). Port: `RecipesArmorDyes`, `RecipesFireworks`,
  `RecipesMapCloning`, `RecipesMapExtending`; remove the four `NotPorted` arms. ~260 ticks.
- `ScenarioMapframe`, suite `worldmapframe`: empty map -> filled map (as `maps`), into an item frame, rotated twice, a second frame with a map of the
  Nether trip; `/save-all`; the player `/tp`s 400 blocks away for 150 ticks (the chunk unloads: `ridelogin2` / `tpfar` show how), comes back. Compare chunk
  packets on return, 131 / 34 map packets, frame NBT in the saved chunk, `data/map_*.dat`. Port: the frame read path with a map (`entity_nbt.rs:1251`),
  decoration registration at load (`maps.rs`). ~500 ticks.
- `ScenarioSleepquit`, suite `worldsleepquit` (base: `ScenarioRidelogin`, which already logs a player out and back in): night, bed, player 2 lies down,
  connection lost at sleep timer 40 (`onDisconnect` as `ScenarioLeft`), back after 40 ticks; variant A: autosave (`/save-all`) while asleep then
  quit; variant B: morning comes while he is offline. Compare player NBT file (`Sleeping`, `SleepTimer`, position), the login packets, bed block
  meta (occupied bit) packets, the re-join position. Port: `wakeUp(true, true, false)` inside `readCustomNbt` (`PlayerEntity.java:606`).
- `ScenarioExoticnbt` (cheap, no ticks beyond 20): a chunk and a player written with exotic NBT by the probe (via `readNbt`) and saved: falling block with
  `TileEntityData`, minecart `CustomDisplayTile`, `Attributes` with knockback modifiers op 1 / 2, `ActiveEffects` id 24+, 13 modifiers.

**S2 difficulty, peaceful and the dead state (M): G3, G9, G12.** Includes the one-line fix of F9 (the heal uses `living_heal`).
- `ScenarioDiffmatrix`, suite `worlddiffmatrix` (spawn-monsters true): one script cycling `/difficulty` 0, 1, 2, 3, 2, 0 (150 ticks each) with: (a) the
  player at health 6 with food 20 / 10 / 0 (regen at 18+, peaceful regen every 240 ticks, starvation at health 20 / 8 / 1); (b) six sealed pens with
  zombie, skeleton, creeper, spider, enderman, witch + a slime, a cave spider, a villager next to a zombie (conversion 50 % at normal, always at hard, never
  at easy), a skeleton shooting a mannequin pig (arrow spread and damage), a zombie on fire next to the player (target ignition 0.3 x difficulty),
  a wooden wall with a lit fire (spread rate `difficulty * 7`), a lone nether portal block (pigmen `random < difficulty`), a creative-built wither T
  (skull hit effect duration); (c) the monster hits on the player at each level (damage scaling 0 / half+1 / full / x1.5); (d) natural spawning at
  night with monsters and animals on (`setAllowedMobSpawns` after `/difficulty peaceful`). Compare entity states, player state, packets, `World.random`
  after each tick. 900 ticks.
- `ScenarioDead`, suite `worlddead` (the dead-state soak, template `ScenarioPvpdead` / `b4qdead`): `/kill` at tick 20 (and lava, fall, drown variants over
  four difficulties), the client does not respawn until 140. During those 120 ticks, every 8 ticks the next item: `/effect` poison / regeneration /
  hunger / wither / absorption / health boost, `/give`, `/xp`, `/tp`, `/gamemode 1`; client packets while dead (move, dig 0-2, place, use item,
  chat, menu click, close, animation, entity action 1-6, respawn twice, `ClientStatus 0`); world: a creeper, zombie, skeleton (arrows), wolf, lava
  and a cactus under / beside the body, items and orbs dropping on it, a pressure plate and a tripwire, TNT, lightning, a minecart, a leash, a bow
  drawn and a chest open at the moment of death. Then respawn with: bed present / missing / obstructed, End, Nether, `keepInventory`. Compare per tick
  player state (health, food, effects, position), all packets of both connections, entities. 300 ticks x 4 difficulties = 4 suites sharing one class
  (`worlddead0` .. `worlddead3` via a mode argument).

**S3 dimension x action matrix and container panics (M): G7, G21, G5, G11 server.**
- `ScenarioDimactions` (base `Dims` / `Nether` / `End`, all three worlds recorded): per dimension a stage with: water bucket emptied on air, on lava, on
  stone, into a cauldron; lava bucket; dispenser with water / lava bucket; ice placed and mined with / without silk touch; bed; flint and steel on
  netherrack / end stone / obsidian; torches, redstone; saplings and bone meal on netherrack / end stone / grass; spawn eggs + breeding (cows in
  the Nether); boat on lava; splash potion on water; fishing in lava; snowball, egg, pearl; cake; jukebox. Port: the fizz branch of `BucketItem.place`
  (sound + 8 smoke particles, `tools.rs:57`), whatever else this finds.
- `ScenarioContainers`, suite `worldcontainers`: hopper above / below / beside a brewing stand with water bottles, potions, nether wart, blaze powder
  (slot rules of `BrewingStandBlockEntity` as `SidedInventory`); dropper and dispenser facing one; a comparator on it; a jukebox with each of the 12 discs
  and empty read by a comparator, hopper pointing into a jukebox, record inserted by the player and by a dispenser. Compare block entity NBT, item
  entities, comparator output each tick. ~600 ticks.

**S4 dedicated-server semantics (M-L): G4, G14, G15, G23.**
- `ScenarioSpawnprot`, suite `worldspawnprot` (+ `worldspawnprot0` with `"spawn-protection":"0"`, `worldspawnprot32`): console `op probe` at tick 3, the
  second player (non-op, as `portal2pcmd`) from 40: digs (actions 0 / 2), places a block, bucket, bone meal, flint and steel, boat, lily pad, sign, spawn egg,
  door / lever / chest use, extinguish fire, at distances 0, 15, 16, 17, 32 from the world spawn on x and on z; the op does the same; `deop` mid-run;
  a variant with an empty ops list (no protection). Compare the packets of both connections (block-change reverts) and blocks. Port: `isSpawnProtected` in
  `interact.rs` (dig, place) and `World::can_modify` for the item paths.
- `ScenarioLoginnet` (Java TCP bot against a loopback listener: the oracle's `server.properties` already says loopback, port 0 (`ServerProbe`); check that the PlayerProbe's DedicatedServer binds it, else bind one in the probe): handshake with
  version 77 / 78 / 79, name with `§` / empty / 17 chars, banned name, banned IP (127.0.0.1), whitelist on, `max-players=1` with one player in, the same
  name twice (the first is kicked "You logged in from another location"), ping 254 old and new, a second handshake, an unknown packet in login, a play
  packet before login. Record the bytes the server sends back and when it closes. The Rust `netio.rs` is compared by a loopback test (`socket_forward.rs`
  is the template).
- Refused keys one by one, each its own suite with the key in the JSON: `allow-nether=false` (portal block lit, no travel; `PortalBlock` + `changeDimension`),
  `player-idle-timeout=1` ("You have been idle for too long!"), `force-gamemode=true` (login forces the mode), `hardcore=true` (death: kick "You have died. Game
  over, man, it's game over!" + ban), `spawn-npcs=false`, `max-build-height=128`, `gamemode=-1`, `texture-pack=` (the `MC|TPack` payload at login), `allow-flight` (fly kick).
  Port each and drop it from `unsupported()`.

**S5 item effects and trading (S-M): G8, G13, G16.**
- `ScenarioLooting`, suite `worldlooting`: sword Looting 0, 1, 2, 3 (`enchanted(276, 0, 21, L)`, template `ScenarioArmed` / `Bowench`, `Item.random` and
  `EnchantmentHelper.RANDOM` pinned) kills one mob of each drop-bearing kind in sealed cells (zombie, skeleton, wither skeleton, creeper, spider, cave spider,
  pigman, ghast, blaze, slime sizes 1-4, magma cube, witch, enderman, cow, pig, sheep, chicken, squid, wolf, mooshroom, iron golem, snow golem, horse, ocelot),
  by sword, with fire aspect, and by a player's arrow; the zombie's / creeper's rare drops. Compare item entities (id, count, order), mob `Random` after,
  experience. Port: `looting` through `living_drops`, `drop_equipment`, the rare-drop roll, each `dropItems(hitByPlayer, looting)`.
- `ScenarioRespiration`, suite `worldrespiration`: helmet Respiration 0-3, water breathing, aqua affinity, 400 ticks under water; plus bane of arthropods
  0-5 on spider / cave spider / silverfish (damage and the slowness it adds). Compare breath, damage, player `Random` draws.
- `ScenarioTrade2`, suite `worldtrade2`: 24 villagers of professions 1, 2, 4 (and 0 / 3 children) in a pen, each opened once (the `MC|TrList` payload bytes), every
  offer traded to exhaustion, level up, restock; shuffle seed pinned as `ScenarioTrade`.

**S6 command blocks (M-L): G10.** `ScenarioCmdblock`, suite `worldcmdblock` (`enable-command-block` true, `op-permission-level` 2 as `worldadvcdm`): creative op
`/give 137`, places a command block, sets commands with `MC|AdvCdm`: `say hi`, `tp @p ~ ~5 ~`, `give @p 1`, `testfor @p`, `gamerule commandBlockOutput false`, an
invalid command, an empty one, `time set 0`, `kill @e[type=Pig]`-style selectors; powered by lever, redstone block, button, a repeater clock; rising edge only;
comparator reading the success count; blocks placed / broken beside it (the F5 panic); piston push; second player as witness for `commandBlockOutput`. Compare packets
of both connections, block entity NBT (`Command`, `SuccessCount`, `CustomName` "@"), chat. Port `CommandBlock.neighborChanged` / `tick`, `CommandBlockBlockEntity.run`
(the command block as `CommandSource`: name, position, permission 2, `sendMessage` gated by `commandBlockOutput`), then drop `enable-command-block` from `unsupported()`.

**Later (needs the PC / GPU or a different tool):** S7 client: F8 (comparator beside a repeater) + pixel scenes for the container GUIs, death, pause, options, title
and world-list screens (G18); S8 biome matrix `ScenarioBiomes` (G20: painted biomes as `naturalocelot`, natural spawns and weather in ten biomes); S9 mutation
re-runs of the weak files after S1-S6; S10 regenerate `docs/NOT_PORTED.md` from the code with a script, sorted by the reachability found here.

## 6. Order of work

1. S0 (VM, cheap) while S1 and S2 are written. 2. S1 + S2 (the highest scores; S2 also fixes the bug the user hit). 3. S3 + S5 (small ports behind clear
panics / silent drops). 4. S4 (largest; the multiplayer-server user value: spawn protection first). 5. S6 (largest port). A probe that finds nothing is worth
as much as a fix: it moves the row of section 2 from N to C.
