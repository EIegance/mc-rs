# Second coverage audit (G2, 2026-10-18)

Question: after G1 and the slices S1-S6 (crafting specials, map frames, sleepers, difficulty / dead state, dimension x action,
looting / respiration / trades, command blocks), where did we STILL not compare the port against the original jar? G1 looked at
suites, scenario headers and crash sites by feature; G2 looks at (1) every panic-class site, with the question "how does a player
reach it", (2) the places where the port approximates a vanilla routine instead of porting it, and (3) areas 2-7 of the brief.

**Method and limits.** Reading and grep only, at commit 879323cf, no builds, no captures. Tags: **[S]** static (I read the Rust and
the vanilla path; a 20-tick probe must confirm before a fix), **[K]** known (QUEUE / NOT_PORTED / G1 / a pending note). Not repeated
here: everything G1 ranked (G1-G24) and S1-S6 closed. Helper scripts used (not committed): a Python scan that lists `panic!` /
`unreachable!` / `unimplemented!` / `todo!` outside `#[cfg(test)]` modules (385 sites: mc-core 293, mc-server 68, client 23,
mc-jvm 1) plus the `assert!` / `expect` sites whose message says "not ported" (about 70 more).

**Severity model (matters for the ranking).** A panic inside the world tick is caught by `mc_serve` / the integrated server and is a
crash report plus a stop (vanilla's `MinecraftServer.run` does the same for a real exception); a panic inside a packet handler is
contained: the player is kicked "Internal server error" (`crash.rs:124`, `handler.rs:21`). So a tick panic ranks D5, a packet panic D3.

## 1. The panic list

### 1.1 Shape of the 385 sites

| Family | Sites | Reachable in play? |
|---|---|---|
| `unreachable!()` after an `entity_map` lookup the caller just made (`golems.rs` 19, `lightning.rs` 11, `wither.rs` 11, `explosion.rs`, `combat.rs`, `handler.rs` 13, `menu_net.rs`, `tracker.rs`, `dimension.rs`, ...) | ~177 | no: state-bug guards; the lookups are done by the same function |
| Java exception mirrors: `ClassCastException`, `NullPointerException`, `ArrayIndexOutOfBounds` (`anvil.rs` 6, `enchant.rs` 5, `block_entities.rs` 7, `hoppers.rs`, `redstone.rs`, `mining.rs`) | ~36 | only through edited NBT / another tool's world; vanilla throws too (class C) |
| "kind / arm not ported" over a closed set (`combat.rs:647`, `golems.rs:269,310`, `ocelot.rs:147`, `witch.rs:122`, `wither.rs:438,449,531,582`, `old_ai.rs:130`, `monsters.rs:792`, `vehicles.rs:121,248,328,554`, `boats.rs:112`, `lightning.rs:303`) | ~60 | no: every kind that can be a target / rider / struck entity has an arm (checked against `MobKind`, `HazardOp`); only a new entity kind (mod) reaches them |
| "never in the world / gone / left" (the actor of a pending effect) | ~25 | **yes**, see 1.2 (multiplayer quit, death + respawn = new entity id) |
| Block-id dispatch (`block_logic.rs:93,144`, `drops.rs:187`, `liquid.rs:176,327`, `pistons.rs:142`, `entities.rs:1423`, `explosion.rs:940`, `redstone.rs:232`, `redstone_io.rs:29`) | 13 | no for ids a player can place (G1: 163 placements, every `neighborChanged` / `tick` arm checked, `oracle_placeall`, `oracle_mineodd`) |
| Probe / test hooks (`handler.rs:423`, `lib.rs:1436,1439`), CLI (`mc_bot`, `mc_serve` unknown option), launcher scene loaders (`scene_entities.rs`, `bench.rs`) | ~15 | not game play |
| Client renderer / GUI (`item_render.rs` 4, `book_screen.rs`, `beacon.rs`, `atlas.rs`, `world_load.rs`, `main.rs`) | 23 | NBT type errors and an unknown effect icon only |

### 1.2 The reachable and the plausible ones (ranked; effect = what the player sees)

| # | file:line | Trigger | Reachable | Effect |
|---|---|---|---|---|
| P1 | `inventory.rs:27-33` (`slot_with_space`, called by every pickup: `players.rs:453`) and `hoppers.rs:386-390` (`can_merge`) | `matches_nbt` answers only (None, None) and (None, Some); every case where the stack already in the slot HAS a tag (`(Some, None)`, `(Some, Some)`) is `panic!("comparing item tags is not ported")`. Pick up an item entity while a same-id stackable stack with a tag is in the inventory: fireworks rockets / stars (S1 just made them craftable), a renamed stack (anvil renames whole stacks, `AnvilMenu` keeps the count), a skull with `SkullOwner` (stack 64), written books (stack 16), name tags, empty map; a hopper feeding any slot that holds a tagged stack of the same id and damage (enchanted tools pass `canMergeItems` too: size 1 is not `> max`) | **yes, daily** | tick panic (pickup runs in the player's tick) = server stop; `menu.rs:226` already has the full routine (`World::item_nbt_matches`), these two are leftovers |
| P2 | `maps.rs:530` | `assert!(is_chunk_loaded_at)` in `ItemMap.update`. Vanilla reads `world.getChunkFromBlockCoords`, which loads / generates. The map reaches 128 blocks (+1 pixel) round the holder at every scale, i.e. chunks up to 9 away; loaded only up to `view-distance` | yes: a dedicated server with `view-distance` <= 8 (common: 6-8; clamped to 3..15 by `ChunkMap`) and any player holding a map. The integrated server is fixed at 10 (`IntegratedPlayerManager.java:13`): not affected. The oracle runs at 10 (and 4 in three suites without maps) | tick panic |
| P3 | `projectiles.rs:493` | ender pearl lands, thrower is gone: vanilla (`EnderPearlEntity.onCollision`) skips the teleport when `networkHandler.disconnected` or the thrower's world differs; the port needs the thrower in the map. Player quits / dies and respawns (new entity id) while the pearl flies | yes (multiplayer: throw and quit; single player: die with a pearl in the air, respawn) | tick panic |
| P4 | `explosion.rs:374` | inside the per-entity loop of an explosion of a primed TNT that has an `igniter` (a player lit it): the igniter must still be in the map. Light TNT with flint and steel, log out within 4 s, any entity (item, mob, orb) within the blast radius | yes: the classic griefer pattern | tick panic |
| P5 | `sb.rs:93,101` (callers `mining.rs:1918`, `mobs.rs:669`, `hazards.rs:520`) | scoreboard teams exist (pvp team check) or a kill-count objective exists, and the shooter / thrower / killer is a player who has left | yes, only with scoreboard teams / objectives + quit during the flight | tick panic |
| P6 | `trade.rs:300` (+ `menu_net.rs:644,725,800` same family) | trade menu open, the villager dies or is removed (siege night, a zombie), the player clicks the result / offer; vanilla trades with the `IMerchant` object | yes, village at night; the `open_*` copies fire only when the target is gone between click and open (same tick: no) | click = packet panic = kick |
| P7 | `spawn_eggs.rs:89` (`65 =>`), `dispense.rs:111` | the bat spawn egg exists in the creative tab (and dispensers) [K, G1: "bat egg"] | yes (creative) | kick / tick panic (dispenser) |
| P8 | `interact.rs:778` | not a panic, an approximation: `areItemStacksEqual(held, packet.itemInHand)` is "same and both without tag"; a held tagged stack (enchanted sword, named block, book) therefore always gets an extra `InventoryMenuSlotContent` (103) after a right-click on a block; vanilla compares the tags and sends nothing | yes, every right-click with a tagged item | one extra packet per use, invisible but a differential failure |
| P9 | `host.rs:90` | a `level.dat` whose `version` is not 19133 (Alpha / McRegion world): `MinecraftServer.convertWorld` converts it, the port refuses with a message (clean, no crash) [K] | yes (old worlds) | start refused |
| P10 | `mob_spawner.rs:83,174`, `enchant.rs:88,127,143`, `populate.rs:122`, `potion.rs:374`, `anvil.rs:117-221` | a world made by another tool / version: a spawner of "Giant" or an entry that does not read back, an enchantment id outside the 1.6.4 table, a biome id >= 23 in a chunk's biome bytes, an effect id > 23 (partly closed by S1 `exoticnbt`) | only imported / edited worlds | panic at chunk load or use |
| P11 | `interact.rs:490`, `menu.rs:619`, ~30 `expect("a well-formed packet")` in `handler.rs` | lone surrogate in a command-block string, packet 108 outside an enchanting table, a malformed packet | hacked / modded client | kick |
| P12 | `interact.rs:308` | survival insta-mine right after `startMining` moved a dragon egg: vanilla throws a NullPointerException here too | rare; same crash in vanilla | (class C) |
| P13 | `lib.rs:1042` | a respawn packet of a kicked player in the same queue | race, memory connection only | tick panic |
| P14 | `world.rs:1089` (`get_biome`), `monsters.rs:509` (`inhabited_time`), `world.rs:1299` | the `&self` accessors answer "chunk not loaded (would be loaded/generated)" by panic when a real chunk source exists; the `&mut` ones load. Reached by a read of a block near a loaded-area edge through an `&self` path | unknown, see N3 / T3 | tick panic |
| P15 | `ai.rs:7` (header) | "path finding near unloaded chunks (vanilla's `ChunkCache` would load them)": a hunting mob at the loaded edge (follow range 40 + 8 = 48 blocks vs. the 32-block tick margin) | [S] suspected; T3 asks the original | tick panic or a differing world |

Checked and fine (ghost handling exists, do not re-open): arrow / potion / fireball / throwable shooter gone with a recorded
position (`removed_positions`, `entity_or_ghost`: `Left*`, `Projgone`, `Pvpquit`), death-message attackers (`hazards.rs:143-161`:
arrow / fireball without a shooter, removed names), dead player changing dimension (`b4qdead`), `/publish` [K G1], command block
removal [S6], `use_not_ported` (tail of the else-if chain in `interact.rs`, everything before it is handled), `HANDLED_IDS` vs. the
vanilla client-to-server list (all 24 handled; 9, 252, 254, 255 belong to the socket layer).

## 2. Other places where the port approximates (silent)

| # | Site | What | Impact |
|---|---|---|---|
| A1 | `particles/mod.rs:445-461` `item_sprite` | `iconcrack_<id>` knows 6 items (potion, snowball, egg, pearl, eye of ender, slime ball). Vanilla spawns it from `PlayerEntity.java:286` (eating: crumbs of the held food, every food) and `LivingEntity.java:688` (a tool breaking); every other item logs "particle iconcrack_N: not ported, not drawn" | client: no eating crumbs, no tool-break chips (the scene `part_item` only covers the 6) |
| A2 | `particles/fireworks.rs:4` | rocket sparks / bursts (`fireworksSpark`) are not drawn, only the sound; rockets and stars are craftable since S1 | client: fireworks invisible |
| A3 | `sound.rs:12` | looping entity sounds (minecart rolling) not ported | client: silent carts [K S2 notes] |
| A4 | `options.rs:449`, `chat.rs:464`, `death.rs:14`, `remote.rs:1838`, `sleep_screen.rs:1` | option side effects (sound volume change), chat link click, hardcore delete / leave button, scoreboard list objective and team colours on the client, chat while asleep | client |
| A5 | `maps.rs:191-212` | `readNbt` asserts 128 x 128 and the colours length; a map file without `width` / `height` (older version) loads in vanilla as a blank map (the copy loop runs 0 times), the port returns None (map lost) | old worlds |
| A6 | no `session.lock` in the server (`host.rs`; only `client/world_load.rs:183` writes it) | vanilla `AnvilSaveHandler.checkSessionLock` aborts the second process on one world | two servers on one world |
| A7 | `commands/mod.rs:497` | `/debug start|stop` answers "is not ported in this build" | tiny |
| A8 | `chat.rs:67`, `tick.rs:10`, `world.rs:513`, `spawner.rs:237` | doc comments that still say "not ported" for features that are ported (chat visibility, mob spawning, witch huts): stale text | docs only |
| A9 | `dispense.rs:126` | a dispensed rocket keeps no shared stack object ("a later save would show the decrement: not modelled") | an accepted deviation to add to `accepted-glitch-deviations` |

## 3. Coverage table, areas 2-7 (C covered by an oracle, P partial, N none)

| Area | Covered by | Missing |
|---|---|---|
| **2 World gen** terrain, caves, biome layers (default / largeBiomes / 1.1), decorators, lakes, dungeons, trees | C: `terrain` (210 chunks + 63 full), `terrainbiomes` (183 biome-targeted), layers, biomesrc, noise, decorators, features, population, 12 seeds in `worldseed*` | N: coordinates beyond a few thousand blocks (Far Lands at +-12.5M: noise `long` wrap; border at 29,999,872: portals only, `b4edge`), y = 0 / 255 columns of generated terrain; seeds other than the 12 only through hashes |
| Structures: village + NPC spawns, stronghold + portal frames + silverfish, mineshaft + cave spider spawner, desert / jungle temples (trap, loot), witch hut (witch list), fortress (blazes, wart), dungeons + loot | C: `structdefault` / `structlarge` (81 x 81 chunk grids), FeatureProbe post-process of each, `find_temple_seed`, `worldvillagepop`, `worldcavespider`, `worldnetherfortress`, `worldsilverfish`, `worldendeye` (nearest stronghold) | P: stronghold ring positions are only compared where `worldendeye` flies; N: `data/Village.dat`, `Mineshaft.dat`, ... neither written nor read [G1 G17]; whole-world golden at a stronghold ring or a witch hut |
| LARGEBIOMES, FLAT, generator-settings strings, superflat presets, bonus chest | C: largeBiomes terrain + structures (1 seed); N: FLAT is refused (`settings.rs:245`, `host.rs:302`), no `generator-settings` parsing, no bonus chest (`world_load.rs:171`) | the whole superflat feature (5 preset strings in 1.6.4 plus free text) |
| The End, Nether gen + mobs | C: `end*`, `nether*`, `netherpop`, `enddragon*`, `leftdragon`, `endspawn` | P: the dragon flies on its own AI only 8-30 ticks between teleports in every suite; N: a free-running 200-health dragon with crystals healing it (3000+ ticks) |
| **3 Mob AI**: villager breeding / doors / golem spawn / siege / roses / flee, zombie door break, wolves (collars, sitting, kinds, bite), ocelot taming + fear, horses (breed, inventory, armour, donkey / mule chests, undead), slimes + water, magma, silverfish, ghast, blaze, witch, wither (build, fight, inventory), snow golem rain, jockeys | C: `village*`, `golem*`, `siege`, `zombie*`, `wolves`, `wolfkinds`, `ocelot`, `naturalocelot`, `horse*`, `slimewater`, `nethermagma`, `silverfish`, `netherghast`, `netherblaze`, `witch`, `wither*`, `golemrain`, `jockey` | N: enderman picking / placing blocks (`old_ai.rs:561`: no scenario names it), free-running dragon (above), snow-golem damage in a hot biome and the trail by biome temperature (needs painted biomes [G1 G20]), squid / bat spawning by biome, zombie-pigman anger group radius at different difficulties |
| **4 Player**: exhaustion per action, saturation per food, eating timing, sleeping rules, xp / enchant costs, anvil costs / rename / repair, durability, fall damage, death messages | C: `survival`, `survival2`, `walk`, `eat`, `b4qeat`, `beds*`, `sleepquit*`, `enchant`, `enchmine`, `anvil*`, `tooluse`, `xpbottle`, `deaths1-3` (14 causes x 3 difficulties), `hazfuzz`, `vehhaz`, `healdead` | P: the 12 `addFatigue` callers of vanilla are all ported (grep: jump 0.2 / 0.8, the server's 0.2 for a step off the ground, swim, walk, sprint, mining 0.025, ice, attack and damage 0.3, hunger effect) but no probe isolates swim / sprint-jump / ice; N: death messages for drown, starve, thorns, fireball, witch (indirectMagic), `fell.accident.ladder|vines|water`, team prefix, named mob (`hazards.rs:70,93` panics for a name outside the list); durability per tool x material x block matrix |
| **5 Redstone**: tripwire + hooks, trapped chest, daylight sensor, BUD, quasi-connectivity, rail powering, detector rails per cart kind, note blocks, dispenser behaviours, dropper into containers | C: `tripwire` (rays), ServerProbe `redstone` mode (note blocks 9, tripwire items 14, sensors 15), `contraption`, `pistrail`, `railpower`, `cartdet*`, `dispense`, `dispensers2`, `eggdisp`, `cartdisp`, `worldcontainers` (S3) | P: the daylight sensor over a full 24000-tick day with rain / thunder; N: BUD switches (only emergent in fuzzers); tripwire triggered by arrows / minecarts / mobs / players walking (hook chains, 40 long); trapped chest signal strength with several viewers |
| **6 Client-only** options, key bindings, chat, F3, F1 / F2, sounds, music | C: 243 GPU scenes (HUD, GUIs, hands, particles), `hotkeys.rs` 2 tests, `chat.rs` 11, `sound.rs` 10 | N: `options_screens.rs` (485 lines) and `keys.rs` have 0 tests; client modules with 0 tests and > 150 lines: `container.rs` (621, input -> `clickSlot`), `multiplayer.rs` (648), `title.rs`, `connect.rs`, `screen.rs`, `credits.rs`, `weather.rs` (client rain), `integrated_start.rs`; every option's effect (fullscreen, gui scale, brightness, fov, anaglyph, particles, clouds, view bobbing, rebinding and its persistence in `options.txt`) has no differential; sounds per action [K G1] |
| **7 Save compatibility** | C: `region`, `chunknbt`, `entitynbt`, `savesoak` (the original and the port both save, unload and reload in one run), `check_*_export` scripts (port -> original), `level.dat` fallback to `level.dat_old` (`level.rs:195`), damaged region header (`storage.rs:88`: chunks not loaded, file kept) | N: a cold start of the PORT on a world that the ORIGINAL wrote (all entity kinds, villages.dat, scoreboard.dat, map_N.dat, idcounts.dat, stats, players/*.dat) continued for N ticks against the original continuing the same files; N: McRegion `.mcr` -> Anvil conversion (refused, P9); N: truncated / zero-length / garbage chunk payloads (vanilla `safeLoadChunk` regenerates), a bad `players/<name>.dat`, a `villages.dat` with a village door beyond 1000 blocks, unknown tile-entity ids; N: `session.lock` (A6) |

## 4. Ranked gaps (risk = F x P x D, each 1-5; P = chance the port differs)

| # | Gap | F | P | D | Score | Evidence |
|---|---|---|---|---|---|---|
| N1 | Tagged stacks in `matches_nbt` (pickup, hopper) + the held-item packet compare | 4 | 5 | 5 | **100** | P1, P8 |
| N2 | The actor of a pending effect leaves: ender pearl thrower, TNT igniter, scoreboard killer, trader, horse / cart owner | 3 | 5 | 5 | **75** | P3-P6 |
| N3 | Maps (and every other read) at the edge of the loaded area; `view-distance` != 4 / 10; pathfinding `ChunkCache` | 3 | 5 | 5 | **75** | P2, P14, P15 |
| N4 | Cold load of an original-written world; corrupt / odd files; McRegion; `session.lock` | 3 | 3 | 5 | 45 (user goal: vanilla file compatibility) | section 3 area 7 |
| N5 | Bat egg (creative + dispenser) | 4 | 5 | 2 | 40 | P7 [K] |
| N6 | Client: eating / tool-break crumbs, fireworks sparks, minecart loop sound, options screens untested | 5 | 5 | 1 | 25 (+ visible to the player) | A1-A4 |
| N7 | World gen far from the origin and at the world border; seeds beyond the 12 | 2 | 3 | 4 | 24 | area 2 |
| N8 | Free-running bosses, enderman carrying, snow golem by biome | 3 | 3 | 3 | 27 | area 3 |
| N9 | Death messages for the 8 causes the soak does not use; durability matrix | 3 | 2 | 2 | 12 | area 4 |
| N10 | FLAT / superflat / bonus chest [K] | 3 | 5 | 2 | 30 (feature) | `settings.rs:245` |
| N11 | Tripwire / hook with entities, daylight sensor over a day, BUD | 2 | 2 | 3 | 12 | area 5 |

## 5. Slice briefs (agent-sized, probe first: capture the original, then make the port identical)

**T0 (VM job, S, run first; G1's S0 is still undone).** Line coverage of the oracle tests: on GCP `RUSTFLAGS=-C instrument-coverage`,
`testpar` over mc-core and mc-server oracle tests, `llvm-profdata` + `llvm-cov report --show-functions`; deliver
`docs/reports/oracle-coverage.txt` (functions and files with 0 hits ranked by size, by module). It answers "what else is untested"
mechanically; expect it to confirm P1 (the `matches_nbt` arm), P2 (the `assert`) and to add rows. Also regenerate `docs/NOT_PORTED.md` from
the panic scan of this audit (sorted by section 1.2) so that it is no longer stale. No port change.

**T1 tagged stacks (S-M): N1, N5.** `ScenarioTagstacks`, suite `worldtagstacks`
(`{"worldtagstacks": {"level-seed":"3","level-type":"DEFAULT","mode":"players 300 tagstacks","boot":true,"spawn-animals":"false","spawn-monsters":"false"}}`;
template `ScenarioAnvil` for named stacks, `ScenarioCraftspecial` for rockets). Survival player on a stone stage with a chest, a hopper
chain, a dispenser. Rows: (a) pickup of item entities (`/give`-less: drops made by the probe) while the inventory holds a tagged
stack of the same id: rocket (Flight 1 and 2), firework star, renamed cobblestone x3, skull `SkullOwner`, written book x2, renamed name tag,
filled map, enchanted book, enchanted sword (size 1), plain stack with a tagged one in another slot, tagged with a plain one; (b) the same
by cursor click, double-click collect, drag, shift-click into / out of a chest (the menu code is ported: control rows); (c) hopper into a chest
slot holding the same id with the same tag / another tag / no tag, hopper from a tagged chest into a plain one, dropper into a hopper;
(d) a creative player takes the item out of the creative menu while holding the tagged stack; (e) right-click on a block with a tagged item
in hand (enchanted pickaxe, named stone, book): the extra 103. (f) bat spawn egg used on grass, on water, and dispensed. Compare: slot
packets (103 / 104 with item NBT), pickup (22) and sound packets, item entities left on the ground, hopper cooldown, inventory NBT, `estate`.
Port: one `matches_nbt` (`World::item_nbt_matches`) for `inventory.rs:27` and `hoppers.rs:378`, `interact.rs:778` as `ItemStack.areItemStacksEqual`
(size, id, damage, tag equality), the bat arm of `spawn_eggs.rs:89` and `dispense.rs` (`Entity::Bat`, `BatEntity.initialize`). ~300 ticks.

**T2 the actor leaves (M): N2.** Base: `ScenarioLeft` (player 2 joins at 40, connection lost at a chosen tick; `Pvpquit`, `Projgone` show
the mechanics). `ScenarioLeftthrown`, suite `worldleftthrown`: p2 throws an ender pearl (flight 40+ ticks over a pit), a snowball, an
egg, a splash potion at p1 and a mob, shoots a bow, lights TNT with flint and steel next to pigs, items and p1, casts a fishing rod, and in
variant B is killed (`/kill`) and respawns instead of quitting (new entity id, same name); p1 stays. A second suite
`worldleftscore` with `/scoreboard teams` (p1, p2 on different teams, friendly fire off) and `totalKillCount` / `playerKillCount`
objectives, p2's arrow hits p1 / a cow after p2 left. Third: `ScenarioTradegone`: p1 opens a librarian and a farmer trade, a zombie (or
the probe's `mkill`) removes the villager, p1 clicks every slot / the offer button / closes; same for a horse menu (horse killed) and a
chest-cart menu (cart removed by a second player). Compare: all packets of both connections each tick, entity states, `World.random`
after, saved player NBT. Port: the ghost lookups of `entity_or_ghost` for pearl, TNT igniter (`explosion.rs:372`), `sb.rs`, `take_villager`,
`open_trader` / `open_horse` / `open_cart_menu` (keep the menu when the trader is gone, as the `IMerchant` object lives on). ~400 ticks.

**T3 the loaded edge (M-L): N3.** `ScenarioViewdist`, suites `worldviewdist3`, `...5`, `...6`, `...8` (key `"view-distance": "N"`; the
harness already passes it, three suites use 4). One script, 500 ticks, an operator walking / `/tp`-ing along chunk borders: (a) a map of
scale 0, 1, 2, 3, 4 (filled and zoomed with the S1 recipe) held while standing at chunk offsets 0 and 15 in both axes, in the Nether (no_sky
halves the radius) and the End; (b) hunting zombies / skeletons / spiders at the edge (follow range 40 + 8 vs. margin 32), villagers and wolves
at the edge; (c) fire, lava, water, sand, leaves decay, saplings (tree wider than the margin), TNT and a creeper explosion, pistons and
hoppers on the border row of loaded chunks; (d) arrows, pearls, boats and carts leaving the loaded area, mobs at the edge unloading
with the chunk; (e) lightning and rain at the ticking margin (radius 7 from `purgeTickingChunks`). Compare chunk packets (51, 56), entity
states, block hashes of the border chunks, which chunks the original generated (the chunk list in order). Port: `maps.rs:530` as
`chunk_at` (load / generate), the `&self` accessors that panic (`world.rs:1089`, `monsters.rs:509`, `loaded`) versus the loading ones, `ai.rs`
`ChunkCache`. First step is to run the probe and see what breaks, then fix by cause.

**T4 save compatibility (M-L): N4.** (1) `ScenarioColdload` (two phases, one suite pair): phase A the original runs a rich soak
(`worldsavesoak`, `crowdsoak3`, `mpsoak`, `worldvillage*`, `maps`, `sboard`, `statcreative`, a ridden horse, a leashed pet, sleeping p2) and
`/save-all` + stop; its world folder is copied into the golden dir; phase B original and port both START from that folder (cold) and run
300 ticks with the same inputs. Compare packets, entity states, saved files after a second `/save-all` (bytes). (2) `ScenarioBadfiles`
on the same folder after damage by a script: zero-length region, truncated sector, chunk with compression type 3 / garbage zlib / NBT
without `Level`, `level.dat` gzip-corrupt with and without `level.dat_old`, `players/x.dat` corrupt, `villages.dat` with an out-of-range door,
`map_0.dat` without `width`, `scoreboard.dat` with an unknown criterion, tile entity of an unknown id, entity of an unknown id,
biome byte 255. Compare console lines (`java.lang.*` text), what is regenerated, and the packets after login. (3) Decide with the user:
McRegion conversion (`McRegionConverter` is ~300 lines in vanilla) or keep the refusal; and `session.lock` (write, check, refuse the
second process with vanilla's message). Port: `host.rs`, `storage.rs`, `maps.rs:191`, `entity_nbt.rs`.

**T5 world gen far out, FLAT (M, then L): N7, N10.** `GenFar` (a `FeatureProbe` / `ServerProbe` mode, no players): terrain, surface, caves,
population, structures for chunks at x = 781,250 (12.5M, Far Lands start), 1,000,000, 1,874,999 (30M - border), the same negative,
z and diagonal, y rows 0 and 255 columns, for seeds 3, 42 and 20 new random seeds (hash lines like `terrain.golden`); plus 4 whole-world
runs of 100 ticks at (12,500,000, 64, 0) and (-29,999,000, 70, 29,999,000) with a creative flier: block hashes, chunk packets, spawns. Then the superflat
feature as its own slice: `level-type FLAT`, `generator-settings` (the 1.6.4 grammar: `version;layers;biome;structures`, the presets of
the Create World screen: Classic Flat, Tunnelers' Dream, Water World, Overworld, Snowy Kingdom, Bottomless Pit, Desert, Redstone Ready),
villages / mineshafts in flat worlds, `FlatLevelSource` population, the client's "Create New World" screen with the presets and the
bonus chest. Port: `host.rs:302` (`generator_type`), `settings.rs:245`, a `FlatChunkGenerator` in `crates/mc-core`.

**T6 free-running bosses, endermen, biome AI (M): N8.** `ScenarioDragonfree` (End journey as `Enddragon`, no `dmove`, invulnerable
player on the platform, dragon at 200 health, 10 crystals, 3000 ticks; then the crystals killed by arrows): per tick the dragon and all seven parts,
target, health, the heal beam, block breaking, knockback of the player. `ScenarioEnderman`: endermen on grass / sand / gravel / TNT /
pumpkin / flowers with `World.random` free-running for 2000 ticks: pick-up (`old_ai.rs:561`) and place, the stare, teleport, rain damage,
a carried block saved and reloaded. `ScenarioBiomeai` (painted biomes as `naturalocelot`: desert, jungle, ice plains, mushroom island, swamp, ocean,
taiga): snow golem damage and trail by temperature, squid and bat spawns, rain / snow per biome, wolves in taiga, slime in swamp (moon phase).
Compare entity states, packets, `World.random`. Port by cause.

**T7 client gaps (M, PC / GPU: run only when the PC is free).** A1 `iconcrack_<id>` for every item the eating / break paths can pass
(`Item.getSprite` through the item atlas: `item_sprite` becomes a lookup in `item_atlas_table.rs`), A2 fireworks sparks and bursts, A3
minecart loop sound, A4 hardcore death buttons / chat link prompt / option side effects / tab-list objectives. Tests: unit tests for
`options_screens.rs`, `keys.rs` (rebinding writes `options.txt` keys in vanilla's format), `container.rs` (every click / drag / shift /
double-click -> the `clickSlot` arguments, against the server's menu code), `title.rs`, `connect.rs`, `multiplayer.rs`; GPU scenes
`part_eat` (apple, bread, steak, potion), `part_break_tool`, `fireworks_*` (small ball, large ball, star, creeper, burst, trail, flicker),
`options_*` (each options page, dropdown values, hover text). Differential: scene vs. the original client at 0.000 % as the other 243.

## 6. Order

1. T0 (cheap, VM) while T1 and T2 are written. 2. T1 (P1 is the highest score and a one-function fix of a leftover; it also
protects what S1 just shipped). 3. T2 and T3 (tick panics reachable by multiplayer and by dedicated-server settings). 4. T4 (the vanilla
file-compatibility goal of the project; a probe that finds nothing moves the row from N to C). 5. T5, T6. 6. T7 when the PC is free.
A probe that finds nothing is worth as much as a fix.
