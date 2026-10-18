## D-pending: A2 statistics and achievements on the Rust client (+ per world / server records and the profile aggregate)

**What.** The client side of A1: packet 200 -> `LocalClientPlayerEntity.incrementRemoteStat(Stats.byKey(id), n)` (unknown id: nothing; a local
statistic is not taken from the network) -> `InputClientPlayerEntity.incrementStat` (achievement: parent null or taken, toast when new, then
`PlayerStats.increment`). The client's own local statistics are counted by its body: `PlayerEntity` has `local_stats` (None on the server's
players), filled by the shared tick (`players.rs`: minutes played, jumps, `tickNonRidingMovementRelatedStats` walk / swim / dive / climb / fly
(over 25 cm a tick), `hazards.rs` + `client_player.rs` fall (>= 2.0F), `vehicles.rs` + `remote.rs tick_riding` minecart / boat / pig); the game
drains it each tick (`tick_client_stats`) together with the menus' `player.dropItem` calls (a click outside, the drop key in a menu; not the
close of a menu: the client's `closeMenu` runs no `Menu.close`) and the "Press E" hint (`setTutorial` every tick until `openInventory` is
taken). `openInventory` is counted when the inventory screen opens; games started / worlds created and loaded / multiplayer joined / games left at
the vanilla places. New in mc-core: `stats.rs` (the tables A1 verified - moved from mc-server, which re-exports them -, the 23 general statistics
with their formatters, the 27 achievements, MD5, `PlayerStats`, `serialize` / `deserialize` with the checksum) and `stats_store.rs`
(`StatsSyncer`, the records, the aggregate). Client: `client_stats.rs` (rules + `ToastGui`), `stats_screens.rs` (`AchievementsScreen`,
`StatsScreen`; the game menu buttons), `ListWidget` got the header row / decorations the stats lists use, `ItemRenderer.apply_color_tint`.

**Vanilla facts kept.** The file is `stats/stats_<lower user>_unsent.dat` (JSON-like, CRLF, `checksum` = MD5(`local` + `uuid,value,...`) as
`BigInteger.toString(16)`: no leading zeros); `stats_<user>.dat` is only read (added to the unsent totals at the first tick); the unsent file is
never emptied; `.tmp` -> `.old` -> file rotation; `dirty` is never cleared, so after the first increment the file is written every 100 ticks and at
every `openScreen`. The constructor reads the unsent file only if the `.dat` exists (the `.old` / `.tmp` fallbacks are dead there). The map
`achievement/map.txt` of the jar has no uuid for achievements 16-26: their text in the checksum is `null`. An unknown id in a file is registered
(`UnknownStat`) and left out of the map but counted in the checksum. A zero increment still marks an achievement taken. The statistics screen
has General / Blocks / Items only (1.6.4 has no mobs list); the buttons on the inventory screens are dead code in 1.6.4 (not ported).

**Extension (not vanilla; the user's, a2-stats-scope.md).** Launcher checkbox "Stats and achievements per world / server" (default ON; passes
`--stats-dir run/profiles/<profile>/stats --stats-per-world on|off`, `MC_STATS_PER_WORLD`). ON: one record per single-player world
(`world-<folder>`) and server (`server-<host>_<port>`), files `<scope>.dat` (the role of the unsent file) and `<scope>.base.dat`; the title
screen's counters go to `global.dat`. OFF: exactly vanilla's names in the game folder. Both modes keep `...noncreative.dat`, the same
statistics counting only what happened outside creative mode (play time included); the Profiles tab sums them over the profile's folders. Not a
decision of vanilla: a LAN guest on a world uses the server scope; creative is the player's game mode when the increment arrives.

**Alternatives.** Stats screen `Mobs` tab (not in 1.6.4). A thread for the file writes (the files are small: written on the calling thread,
the 100-tick cooldown kept). The aggregate in the same file as the record (a second file keeps the vanilla file readable by the original).

**Evidence.** Unit tests (mc-core `stats`, `stats_store`; client `client_stats`, `stats_screens`, body / riding / fall / flight counts in
`game/remote.rs`; launcher flags and the profile view); the checksum of a file over the jar's real uuid map against an independent MD5 (Python);
A1's oracle tests (`oracle_statcraft` ...) still identical with the tables in mc-core. Open: GPU scenes `ach_toast`, `ach_map`, `stats_general`,
`stats_blocks` against the original (the PC was busy); LAN guest scope.
