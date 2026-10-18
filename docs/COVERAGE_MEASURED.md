# Measured code coverage (S0, 2026-10-18)

First real measurement of what the test suite (the oracle differential tests included) executes. Before this, `docs/COVERAGE_GAPS.md`
only had a hand-made table (C / P / N per feature). This file is the measured counterpart; the gaps below are the next probe slices.

**How it was measured.** `python -I tools/scripts/coverage.py run --vm gcp` (docs/ref/COMMANDS.md): `RUSTFLAGS=-C instrument-coverage`, the
release profile, own target dir, `testpar.py -p mc-core -p mc-server -p mc-net --no-doc` (every test of those packages, 779 jobs, with the
goldens on the VM), one `.profraw` per test binary (`%m`), `llvm-profdata merge`, `llvm-cov export` over all 395 binaries, summarised by
`coverage.py analyse` (lines = LLVM line coverage; a function counts as covered when any monomorphisation ran). Source scope: `crates/*/src`
without `tests/`. Wall time 33 min tests + 4 min build on the loaded GCP VM; the instrumented target dir (about 25 GB) is removed afterwards. Summary JSON and
text: `U:/mcwt/reports/coverage-<snapshot>-gcp.{json,txt}` (not committed). Result of the run: 778 passed, 1 failed -
`mc_core::noise::tests::gradients_match_reference_bits` (a unit test of NaN bit patterns; see "Caveats").

## Numbers

| scope | lines | regions | functions |
|---|---|---|---|
| mc-core + mc-server + mc-net | 62470 / 68582 = **91.1 %** | 140825 / 154262 = 91.3 % | 5314 / 5669 = 93.7 % |
| mc-core | 47739 / 52537 = 90.9 % | 106925 / 117321 = 91.1 % | 3462 / 3697 = 93.6 % |
| mc-server | 11167 / 12337 = 90.5 % | 26664 / 29299 = 91.0 % | 1286 / 1390 = 92.5 % |
| mc-net | 3564 / 3708 = 96.1 % | 7236 / 7642 = 94.7 % | 566 / 582 = 97.3 % |
| mc-jvm (dependency) | 1518 / 1895 = 80.1 % | 2451 / 3037 = 80.7 % | 186 / 208 = 89.4 % |
| the three crates minus client-side code, `mc_bot`, `*_tests.rs` | 62249 / 66771 = **93.2 %** | 93.1 % | 95.1 % |
| client-side simulation in mc-core (`client_mobs/ticks/player.rs`, `walk.rs`) | 67 / 1150 = 5.8 % | 6.1 % | 11 / 55 |

So the server logic is covered to about 93 % of its lines; the remaining 7 % is listed below. 377 of 5832 source functions never ran.
The 1150 client-side lines are not a server gap: that code is the client's own prediction (`client` crate, the GPU / screenshot tests),
which this run does not execute. A second measurement over `-p client` (non-GPU tests, or a GPU box) would close that blind spot.

Lowest files (non-client, 20+ lines): `boats.rs` 65 % (the `boat_lerp_*` client half), `lang_names.rs` 53 % (client text), `potion.rs` 66 %,
`fireworks.rs` 68 %, `anvil.rs` 68 % (`world/anvil.rs`: falling anvil), `leash.rs` 73 %, `the_end.rs` 75 %, `mc-server/netio.rs` 75 %,
`mc_serve.rs` 75 %, `biome.rs` 60 %, `item_display_names.rs` 60 %. Most uncovered lines in absolute terms: `menu.rs` 168, `mining.rs` 144,
`fishing.rs` 121 (mostly client), `entity_nbt.rs` 105, `projectiles.rs` 105, `pistons.rs` 94, `mobs.rs` 90, `packets.rs` 87.

## The largest uncovered functions and regions (server side), as probe slices

Line counts are executable lines of the uncovered run (`coverage.py show`). "Reach" = how a player gets there in the real game.
Client-only code (listed last) is excluded from the 40.

### P1 farming and growth (random ticks)
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 32 | `world/random_ticks.rs:441` `crop_growth_speed` (function never ran; its caller at :262 too) | `WheatBlock.getGrowthSpeed`: growth chance from farmland moisture and the 8 neighbours | plant wheat / carrots / potatoes on tilled land and wait with light >= 9 (also the S3 open list: crops in sky-less dimensions) |
| 9 | `tree.rs:774` `place_trunk` `trunk_width == 2` | the 2 x 2 trunk of a giant (mega) tree | four jungle saplings in a square, bone meal |
| 46 | `feature.rs:739` `DesertWellFeature::place` (function never ran) | desert well worldgen | generate a desert chunk that rolls the 1/1000 well; `/tp` there |

### P2 inventory menu clicks
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 31 | `menu.rs:1398` `click` action 6 | `InventoryMenu.onClickSlot` mode 6: double click collects all matching stacks onto the cursor | double-click an item in any container |
| 17 | `menu.rs:1317` `click`, same id and custom data, `max_size > 1` | picking up onto an NBT stack: merge branch with the NBT comparison | click enchanted / named stacks of the same item on each other |
| 13 | `item.rs:154` `enchanted_book_add` | raises a stored entry of an enchanted book, or appends one | anvil: book + book of the same enchantment |
| 9 | `world/mining.rs:1079` `placement_metadata` fallback `is_solid_block(x - 1, ..)` | wall-attached blocks placed with no clicked side | place a torch / ladder on a block whose clicked face is not a wall |

### P3 entities: loaded from disk
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 37 | `world/leash.rs:271` `read_leash_nbt` | `MobEntity.readLeashNbt`: holder found by UUID within 10 blocks, or the fence knot | save and reload a world with a leashed mob |
| 21 | `world/maps.rs:192` `MapData::from_nbt` | read `map_N.dat` (128 x 128) | restart a server that has a used map |
| 13 | `mc-server/host.rs:410` `save_maps` | `SavedDataStorage.saveAllData`: `map_N.dat` and `idcounts.dat` | save a world holding a changed map |
| 10 | `entity_nbt.rs:1534` `read_player` `EnderItems` | the ender chest contents of a saved player | log in again after using an ender chest |
| 16 | `block_entity.rs:76` `SpawnEntry::from_data` | spawner `SpawnData` entries | load a chunk with a spawner that has `SpawnData` |
| 11 | `world/mob_spawner.rs:29` `mob_kind_of_name` arms Silverfish / Witch / Ozelot / Squid | spawner mob types by name | spawner set to those mobs (`/give` of a spawn egg is not enough: needs the block entity) |
| 9 | `structure/temple.rs:141` `to_nbt` desert pyramid `hasPlacedChest0..3` | structure start saved with its chest flags | save a chunk containing a desert temple |
| 10 | `structure/mod.rs:785` `find_nearest_position` loop body | eye of ender / locate: nearest valid start | throw an eye of ender in a world with generated strongholds (the oracle `endeye` has none in range) |

### P4 projectiles, damage sources and mobs meeting items
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 28 + 10 | `world/the_end.rs:176-219` `ender_eye_base_tick` | `Entity.baseTick` of an eye of ender: water splash, fire, lava, void | throw an eye into water / lava / over the void |
| 27 | `world/fireworks.rs:27` `firework_base_tick` | the same for a firework rocket | launch a rocket into water / lava |
| 13 + 13 | `world/projectiles.rs:124` `thrown_tick`, `nether_mobs.rs:427` `fireball_tick` | `inGround` branch: the block at the stuck position is still there | a thrown entity / fireball that stops in a block (`block == in_block`) |
| 11 | `world/projectiles.rs:685` `arrow_tick` | a stuck arrow calls `onEntityCollision` of pressure plates (70, 72, 147, 148), tripwire (132), button (143) | shoot an arrow into a wooden button / plate / tripwire |
| 11 | `world/projectiles.rs:859` `arrow_damage_entity` `Entity::Bat` | arrow hits a bat | shoot a bat in a cave |
| 9 | `world/nether_mobs.rs:718` `fireball_damage_entity` `Hanging` | fireball breaks a painting / item frame | ghast fireball at a painting |
| 19 | `world/wither.rs:505` `magic_deal_damage` arms (crystal and others) | `DamageSource.MAGIC` onto non-player targets | splash potion of harming / witch potion on an end crystal, bat, ... |
| 14 | `world/golems.rs:237` `mob_deal_damage` minecart target | mob attacks a minecart | iron golem / zombie next to a minecart |
| 9 | `world/anvil.rs:91` `entity_take_block_damage` `Minecart` | falling anvil / block damages a minecart | drop an anvil on a rail cart |
| 11 | `world/the_end.rs:335` `player_attack_crystal` knockback | melee on an end crystal with Knockback | hit a crystal with a knockback sword |
| 10 | `world/combat.rs:222` saddle `attack` | `SaddleItem.attack` saddles a pig on left click | left-click a pig holding a saddle |
| 9 | `world/dispense.rs:301` armour dispensed onto `PathMob` | `DispenserBehaviour` for armour on a mob in front | dispenser facing a zombie / skeleton with a helmet |
| 9 | `world/horses.rs:294` horse armour on a wild horse | angry sound | right-click an untamed horse with horse armour |
| 26 | `world/pets.rs:75` `wolf_tick_tail` `shake_progress == 0` | wet wolf shakes | wolf leaving water / rain |
| 10 | `world/pets.rs:217` `wolf_interact` tame wolf, survival heal | feed a hurt tame wolf | feed meat to a hurt tame wolf in survival |

### P5 world mechanics
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 27 | `mc-server/respawn.rs:136` bed / forced spawn branch of `respawn` | `PlayerManager.respawn`: load the spawn chunks, bed lookup (`bed_spawn_point`), forced spawn | die after sleeping in a bed (or `/spawnpoint`-like forced spawn) |
| 16 + 12 | `world/pistons.rs:640` `set_moving_block_entity`, `:734` `tick_block_entities` removal | moving block entity added while block entities tick; removed ones leave the list | a piston chain that pushes during the block-entity phase |
| 14 | `world/villagers.rs:738` `village_add_door_at` | which door side is open to the sky | build a village-sized door cluster |
| 12 | `world/siege.rs:54` `village_siege_tick` | zombie siege at night | a village with >= 10 doors and 20 villagers at night |
| 15 | `world/maps.rs:168` `add_decoration` | map markers | a held map moving over a player / frame |
| 11 | `world/potion.rs:228` `parse_recipe` operand branch | `PotionHelper.parseRecipe` | brew recipes using the operand form |

### P6 server shell (console, network, commands)
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 15 | `mc-server/netio.rs:353` packet 254 | server list ping (answer, and the NPE when the host field is missing) | the multiplayer menu pings the server |
| 15 + 9 | `netio.rs:293`, `lib.rs:1140` | queued packets of a connection with no player; `mem_counts` (debug) | odd login orders |
| 14 | `commands/admin.rs:61` `BanList::load_line` | `BanEntry.deserialize` | start with a `banned-players.txt` |
| 13 | `commands/admin.rs:366` `ban_ip` | `/ban-ip <ip>` | the command with an address |
| 12 | `commands/player.rs:500` `cmd_playsound` min volume | `/playsound` | the command with a minimum volume |
| 11 | `commands/mod.rs:721` tab completion of `/whitelist add|remove` | tab completion | pressing tab in chat |
| 16 | `stats.rs:692` JSON `string` escapes | statistics file parse | stats file with `\u` escapes |

### Client-side (largest uncovered code, not a server gap; measure with `-p client`)
`world/boats.rs:278` `boat_lerp_position_and_angles` 182 lines (and `boat_client_tick` 175), `client_ticks.rs:229` `arrow_client_tick` 136,
`client_mobs.rs:495` `client_dragon_tick` 94, `walk.rs:166` `WalkClient::tick` 94, `client_mobs.rs:240` 89, `client_ticks.rs:148` 78,
`fishing.rs:395` `bobber_client_tick` 74, `client_ticks.rs:367` 55, `mining.rs:1539` `client_block_item_on_place` 32, `block_entities.rs:282` 28,
`pistons.rs:71` 22, `chests.rs:412` 20, `chunk.rs:693` 22, `effects.rs:167` 15, `orbs.rs:184` 12; text and rendering helpers
`lang_names.rs` (46 lines in 2 runs), `potion.rs:342` `color` / `potion_color_of` (31); the bot `bin/mc_bot.rs` (451 lines, a tool), `mc-jvm`
`strict_trig.rs:162` `kernel_rem_pio2` (165, used only for huge arguments of `Math.sin/cos/tan`: a probe with an argument > 2^20 pi/2 would
cover it, e.g. a boat on a far-out world or `Math.atan2` inputs; low value).

## Caveats

- Functions that were never instantiated or that the linker removed have no coverage record; the "never ran" count is of recorded ones.
- Line runs of 9-10 lines at the end of the list are often a single `match` arm; they show which arm, not how to reach it - see "Reach".
- `gradients_match_reference_bits` failed in the instrumented run (0.0 s, `assert_eq!` on `f64::to_bits`); the same test is part of the
  normal regression run, where it passes if that run is green - the failure is the instrumentation changing a NaN payload, not a port bug.
  (Checked against the regression result of this slice's report.)
- Overlapping tests inflate nothing; failing tests still contribute their coverage up to the failure.
- Region coverage counts branch halves, so it is a stricter figure than lines; both are 91 %.

## Next

Highest value per probe (vanilla behaviour a player meets all the time, never run): P1 crops (`crop_growth_speed`), P2 double click
(mode 6) and book merge, P3 reload of leashed mobs / maps / ender chests, P5 bed respawn. Re-measure after each batch:
`python -I tools/scripts/coverage.py run --vm gcp -k oracle_<new>` shows only that test's coverage (use `show FILE`).
