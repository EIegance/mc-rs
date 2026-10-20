# Measured code coverage (S0 2026-10-18, re-measured COV2 2026-10-20)

The measured counterpart of `docs/COVERAGE_GAPS.md`: what the test suite (the oracle differential tests included) executes.
The 2026-10-20 run is on main `7f394707` (after the NP10 / NP11 batches); the 2026-10-18 figures are kept beside it.
The uncovered list below is the next probe queue.

**How it was measured (both runs).** `python -I tools/scripts/coverage.py run --vm gcp`: `RUSTFLAGS=-C instrument-coverage`, release
profile, own target dir, `testpar.py -p mc-core -p mc-server -p mc-net --no-doc` (every test of those packages, the goldens on the VM),
one `.profraw` per test binary, `llvm-profdata merge`, `llvm-cov export`, summarised by `coverage.py analyse` (lines = LLVM line
coverage; a function counts as covered when any monomorphisation ran). Source scope: `crates/*/src` without `tests/`. The instrumented
target dir is removed afterwards. Summaries (not committed): `U:/mcwt/reports/coverage-<snapshot>-gcp.{json,txt}`.

- 2026-10-18: 778 passed, 1 failed (`mc_core::noise::tests::gradients_match_reference_bits`), 779 jobs, 405 profraw / 399 binaries.
- 2026-10-20: 909 passed, 1 failed (the same test), 910 jobs, 461 profraw / 455 binaries; testpar build 185 s, tests 1971 s wall.

## Numbers

| scope | 2026-10-18 lines | 2026-10-20 lines | 2026-10-20 regions | 2026-10-20 functions |
|---|---|---|---|---|
| **mc-core** | 47739 / 52537 = 90.9 % | **49387 / 54029 = 91.4 %** | 91.8 % | 3594 / 3831 = 93.8 % |
| **mc-server** | 11167 / 12337 = 90.5 % | **11848 / 12956 = 91.4 %** | 91.8 % | 1363 / 1466 = 93.0 % |
| mc-net | 3564 / 3708 = 96.1 % | 3564 / 3708 = 96.1 % | 94.7 % | 565 / 582 |
| mc-core + mc-server + mc-net | 62470 / 68582 = 91.1 % | 64799 / 70693 = **91.7 %** | | |
| core + server minus client-side and tooling files | 58186 / 62228 = 93.5 % | 60467 / 64316 = **94.0 %** | | |
| mc-jvm (dependency) | 1518 / 1895 = 80.1 % | 1518 / 1895 = 80.1 % | 80.7 % | 186 / 208 |
| mc-golden (not in the 2026-10-18 table) | 226 / 261 = 86.6 % | 220 / 261 = 84.3 % | 85.0 % | 53 / 68 |

Uncovered lines in mc-core + mc-server: 5968 -> 5750 (-218) while the instrumented source grew by 2111 lines. Uncovered functions
(all crates): 377 of 5832 -> 381 of 6038 (the functions grew faster than the misses).

Client-side and tooling files still hold 1901 of the 5750 uncovered lines: `world/client_mobs.rs` (484 uncovered), `world/client_ticks.rs`
(378), `world/boats.rs` (206, the client lerp half), `world/walk.rs` (161), `client_player.rs` (46), `src/bin/mc_bot.rs` (451, a tool),
`lang_names.rs` (93, client text). That code is the client's own prediction and text; the `client` crate (GPU / screenshot tests) is
not in this run (`-p client` would measure it).

## Uncovered game code, grouped by area (top 50 runs of uncovered lines)

"Lines" = executable lines of the uncovered run (`coverage.py show`). "Reach" = how a player gets there. Client-only runs are excluded.

### A. Crops and growth
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 32 | `world/random_ticks.rs:441` `crop_growth_speed` (never ran) | `WheatBlock.getGrowthSpeed`: growth chance from farmland moisture and the 8 neighbours | plant wheat / carrots / potatoes on tilled land, light >= 9, wait (open since COV1) |
| 9 | `tree.rs:774` `place_trunk` `trunk_width == 2` | the 2 x 2 trunk of a giant (mega) tree | four jungle saplings in a square, bone meal |

### B. Projectiles, fire and falling blocks
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 28 + 10 | `world/the_end.rs:179-222` eye of ender `baseTick` (water, fire / lava, void) | `Entity.baseTick` of an eye | throw an eye of ender into water, lava, or over the void |
| 27 | `world/fireworks.rs:27` firework `baseTick` (water) | the same for a firework rocket | launch a rocket into water |
| 13 | `world/projectiles.rs:124` `thrown_tick`, `inGround` branch | a thrown entity stuck in a block (`block == in_block`) | snowball / egg / potion stuck in a block |
| 13 | `world/nether_mobs.rs:428` `fireball_tick` `in_block_ticks` | a fireball stuck in a block | ghast fireball into a wall |
| 11 | `world/projectiles.rs:698` stuck arrow on plates 70/72/147/148, tripwire 132 | `onEntityCollision` of pressure plates / tripwire | shoot an arrow into a wooden plate or tripwire |
| 11 | `world/projectiles.rs:903` arrow hits a bat | `DamageSource` arrow onto a `Bat` | shoot a bat in a cave |
| 9 | `world/nether_mobs.rs:719` fireball breaks a hanging (painting / item frame) | fireball destroys a `Hanging` | ghast fireball at a painting |
| 8 | `world/anvil.rs:46` falling block, damage bits of the metadata (`>> 2`) | a damaged anvil falls with its damage | drop an anvil with metadata 4 or 8 |
| 9 | `world/anvil.rs:91` falling anvil onto a minecart | a block damages a `Minecart` | drop an anvil on a rail cart |

### C. Combat and damage sources
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 18 | `world/wither.rs:508` `magic_deal_damage` crystal and minecart arms | `DamageSource.MAGIC` onto a crystal / minecart | splash harming on an end crystal or a minecart |
| 14 | `world/golems.rs:237` `mob_deal_damage` minecart target | a mob attacks a minecart | iron golem or zombie beside a minecart |
| 11 | `world/the_end.rs:338` crystal melee, knockback | `attackEntityFrom` on a crystal with Knockback | hit a crystal with a knockback sword |
| 10 | `world/combat.rs:222` `SaddleItem.attack` on a pig | left-click a pig holding a saddle | left-click a saddle-holding pig |
| 9 | `world/dispense.rs:298` armour dispensed onto a `PathMob` | dispenser behaviour for armour | dispenser facing a zombie / skeleton with a helmet |
| 8 | `world/effects.rs:542` instant-damage (6/7) tick on a non-undead mob | `InstantPotion` damage branch | harming effect ticking on a mob (confirm the caller) |

### D. Pets, horses, mobs and spawners
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 26 | `world/pets.rs:75` `wolf_tick_tail` `shake_progress == 0` | a wet wolf shakes | wolf leaving water / rain |
| 10 | `world/pets.rs:217` `wolf_interact` survival food use | feed a hurt tame wolf in survival | feed meat to a hurt tame wolf in survival |
| 9 | `world/horses.rs:324` untamed horse with armour | angry sound | right-click an untamed horse holding horse armour |
| 12 | `world/siege.rs:54` zombie siege start | village siege at night | a village with >= 10 doors and 20 villagers at night |
| 11 | `world/mob_spawner.rs:29` names Silverfish / Witch / Ozelot / Squid | spawner mob types | spawner block entity set to those mobs |
| 8 | `world/beds.rs:285` sleep while riding a vehicle | `EntityPlayer.sleepInBedAt` dismount | use a bed while in a boat or minecart |

### E. Inventory, menus and items
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 17 | `menu.rs:1334` pick up onto a same-id stack with NBT (`max_size > 1`) | merge with the NBT comparison | click enchanted / named stacks onto each other |
| 16 | `menu.rs:1489` `slot_of_mut` arm | slot access for one menu kind | (check the arm at :1489 for the menu type) |
| 8 | `menu.rs:955` `quick_move` furnace-fuel arm | shift-click a fuel item into a furnace | shift-click coal into a furnace |
| 13 | `item.rs:154` `enchanted_book_add` raises a stored level | `EnchantedBookItem` merge | anvil: book + book of the same enchantment |
| 8 | `inventory.rs:154` `menu_slot` arm | player inventory slot to menu slot | (check the arm at :154) |

### F. Pistons and block entities
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 16 | `world/pistons.rs:662` `set_moving_block_entity` | moving block entity added while block entities tick | a piston chain that pushes during the block-entity phase |
| 12 | `world/pistons.rs:766` `tick_block_entities` removal | removed moving entities leave the list | the same chain, the entity finishing |
| 9 | `world/pistons.rs:398` `moving_block_drop_items` | a moving block's items drop when its entity is removed | a piston pushes a block whose moving entity is dropped |
| 16 | `block_entity.rs:76` `SpawnEntry::from_data` | spawner `SpawnData` entries | a spawner with `SpawnData` in its saved chunk |
| 22 | `chunk.rs:693` `block_entity_read_nbt` arm (beacon / skull) | `BlockEntityUpdatePacket` for that kind | a skull or beacon NBT edit (see the arm at :693) |
| 10 | `entity_nbt.rs:1633` `read_player` `EnderItems` slot loop | ender chest contents of a saved player | log in again with an item in the ender chest |
| 17 | `world/leash.rs:278` `read_leash_nbt` holder by UUID | the holder of a leash found by UUID | save and reload a world with a mob leashed to a player |

### G. Saves, maps, stats and structures
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 13 | `mc-server/src/host.rs:419` `save_maps` `map_N.dat` | `SavedDataStorage.saveAllData` | save a world holding a changed map |
| 15 | `world/maps.rs:168` `add_decoration` kind 6 | map markers | a held map with a marker moving over it |
| 16 | `stats.rs:692` JSON string escapes | stats file parse | stats file with `\u` escapes |
| 8 | `stats.rs:776` `tick_unsent` with a stats map | stat sync | a tick with the stats map supplied (check the caller) |
| 10 | `structure/mod.rs:785` `find_nearest_position` | eye of ender / locate: nearest valid start | locate in a world with generated strongholds |
| 9 | `structure/temple.rs:141` `to_nbt` `hasPlacedChest0..3` | structure start saved with its chest flags | save a chunk containing a desert temple |

### H. Server shell (respawn, network, commands)
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 27 | `mc-server/src/respawn.rs:139` bed / forced spawn chunk loads | `PlayerManager.respawn` with a bed | die after sleeping in a bed (open since COV1) |
| 13 | `mc-server/src/netio.rs:378` packet 254 | server list ping | the multiplayer menu pings the server |
| 13 | `mc-server/src/netio.rs:183` `flush` with a connection that has no player | queued packets with no player | odd login orders |
| 13 | `mc-server/src/commands/admin.rs:624` `ban_ip` victims | `/ban-ip <ip>` kicks the matching players | `/ban-ip` with a connected address |
| 12 | `mc-server/src/commands/player.rs:500` `/playsound` minimum volume | `playerTooFar` path | `/playsound` with a volume below the minimum |
| 11 | `mc-server/src/commands/mod.rs:725` tab completion of `/whitelist add|remove` | tab completion | press tab after `/whitelist add` |
| 9 | `mc-server/src/console.rs:9` `parse_game_mode` word branch | console game-mode word | console `gamemode creative` (a word, not a number) |

### I. Other world mechanics
| lines | where | vanilla behaviour | reach |
|---|---|---|---|
| 12 | `world/orbs.rs:184` `nearest_of` | XP orb picks the nearer player | an XP orb with two players in range |
| 15 | `entity.rs:3349` `pitch` arm for one entity kind | pitch read for that kind | low value: check which kind in the match |

The 50 runs hold 686 lines. Left out on purpose: `lib.rs:1217` `Server::mem_counts` (a debug count, no player path) and
`relight.rs:145` `is_idle` (no caller in the crates), plus the client-side runs listed above.

## Largest uncovered game-code files (lines uncovered, all areas)

Some counts include client-only functions: `fishing.rs` (bobber client tick 74), `pistons.rs` (client block event 20),
`potion.rs` (colour helper 17), `chunk.rs` (`load_nbt_view_only`, client load 16).

| uncovered | file | covered |
|---|---|---|
| 149 | `world/mining.rs` (33 of it client-only) | 90.8 % |
| 135 | `menu.rs` | 88.0 % |
| 121 | `world/fishing.rs` (74 client-only) | 80.3 % |
| 104 | `entity_nbt.rs` | 92.5 % |
| 99 | `world/projectiles.rs` | 90.1 % |
| 95 | `world/pistons.rs` (20 client-only) | 83.7 % |
| 87 | `world/mobs.rs` | 97.4 % |
| 83 | `chunk.rs` (16 client-only) | 87.9 % |
| 78 | `world/the_end.rs` | 75.1 % |
| 77 | `potion.rs` (17 client-only) | 72.2 % |
| 68 | `world/nether_mobs.rs` | 89.6 % |
| 67 | `stats.rs` | 88.1 % |
| 65 | `entity.rs` | 95.5 % |
| 63 | `world/pets.rs` | 83.6 % |
| 61 | `world/leash.rs` | 79.4 % |
| 52 | `world/fireworks.rs` | 68.1 % |
| 52 | `world/random_ticks.rs` | 89.7 % |
| 52 | `mc-server/src/host.rs` | 90.4 % |
| 49 | `structure/mod.rs` | 92.6 % |
| 47 | `world/effects.rs` (client_add_effect 12) | 87.6 % |

## Closed since 2026-10-18 (no longer in the uncovered list)

Double-click collect (`menu.rs` click action 6, was 31 lines); the main path of `read_leash_nbt` (was 37 lines, only the UUID
fallback at :278 is left); `MapData::from_nbt` (was 21 lines). Still open: bed respawn (`respawn.rs:139`).

## Caveats

- Functions never instantiated or removed by the linker have no record; "never ran" counts only recorded ones.
- `biome.rs:76` `const fn b` (14 lines) is evaluated at compile time, so it shows as uncovered without being a gap.
- Line runs of 8-10 lines are often one `match` arm: they show which arm, not how to reach it - see "Reach".
- `gradients_match_reference_bits` fails under instrumentation in both runs (NaN payload bits differ); it passes in the normal release run.
  Its lines still count.
- llvm-cov reports "4282 functions have mismatched data" (2026-10-20; 1 warning in the 2026-10-18 log); it is the instrumented build's
  generic duplication, not a missing count.
- Region coverage counts branch halves; it is stricter than lines and reads the same within 1 point.

## Next

Highest value per probe (vanilla behaviour a player meets, still never run): P1 crops (`crop_growth_speed`, 32 lines), the
eye-of-ender / rocket water and lava branches (about 65 lines, one probe with three throws), bed respawn (27), the wolf shake (26),
piston block-entity phase (16 + 12 + 9). Re-measure after each batch with `coverage.py run --vm gcp -k oracle_<new>` and read
`coverage.py show FILE`.
