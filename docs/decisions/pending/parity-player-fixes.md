## D-pending: player lifecycle parity fixes (parity-read-player rows C1 C2 1 3 4 5 6 11)

Source: `docs/decisions/pending/parity-read-player.md` (read-only audit). Every behavioural fix has a probe variant on the original
jars (golden on the Oracle VM) and a differential test; vanilla quirks were kept.

**Fixed**
- C1: a player file with a `Dimension` other than -1 / 0 / 1 logs in to the overworld (`MinecraftServer.getWorld`); the odd id is kept in the
  entity and written back (`player_file_odd.rs`). Dimension -1 / 1 whose world is not enabled falls back to the overworld (Java would use the
  disabled world; the Rust server has none: an approximation instead of a panic, listed in NOT_PORTED).
- C2: `SelectedItemSlot` outside 0..8 is an empty hand (`PlayerInventory.getSelectedItem`). `PlayerEntity::held_idx()` replaces the 93
  `selected_slot as usize` index sites; `PlayerInventory.items` is `MainSlots` (36 slots, an index >= 36 reads an empty slot and writes a
  scratch one) so the many `items[sel]` reads and writes cannot panic. The raw slot is still sent and saved.
- 1: every `MonsterEntity` blocks sleep (cave spider, enderman, zombie pigman, silverfish, witch, blaze, wither too); slimes, ghasts and the
  dragon do not (`oracle_sleepmobs`, `worldsleepmobs`).
- 3: the respawn passes the level's default game mode to `new ServerPlayerEntity`: adventure levels do not scatter the spawn
  (`oracle_advrespawn`, `worldadvrespawn`, suite property `gamemode=2`).
- 4: `ping` restarts at 0 on a respawn (`respawn_ping.rs`; the ping is wall time, so no golden).
- 5: a dead player's menus close at death tick 20 (the body's removal), the window stays `menu`, so the client's close packet closes the
  chest again (viewer count -1, the vanilla lid glitch) (`oracle_deadmenu`, `worlddeadmenu`). The close runs in `server_tick_player` the
  tick the body is flagged removed, and the 20 `explode` puffs (their Random draws) of that tick follow it (`World::player_finish_removal`):
  vanilla's `remove()` closes the menus first, and the drops' draws showed the order (the item velocities were 224 draws off).
- 6: a kick (`disconnect`) wakes a sleeper before the 255 (`ServerPlayerEntity.onDisconnect`) (`oracle_kicksleep`, `worldkicksleep`).
- 11: `announceSleep` is the extension `announce-sleep` (registry row `announce_sleep`, World > Rules, default on, single-player switch
  `.integrated("announce-sleep")`, `server.properties` `announce-sleep`, never written to a file that lacks it). Core default is off: the rule is
  hidden (`GameRules::hide`) and nothing is announced, so a vanilla-configured server lists the nine vanilla rules.

**Not done (other porters / low)**: row 2 (death XP vs doMobLoot: combat porter), row 7 (bed in a Hell biome: dimensions porter), rows 8-10.
**Alternatives rejected**: clamping `selected_slot` at load (would hold a hotbar item Java does not); a 37th slot in the inventory array
(every iteration would see it).
