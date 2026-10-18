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

**A2b (GPU scenes, against the original).** Scenes `ach_toast_mid` (toast 100 ms in, mid-slide), `ach_toast_full` (1000 ms, fully shown),
`stats_general`, `stats_blocks`, `stats_items`: 0.000 %. `ach_map` (achievements map, some taken / can take / locked, scroll at the open-inventory
square): 14.389 %, OPEN. The map tiles, icons, connector lines, panel, title and Done button are identical (sampled); the differing area is the
sky band above the panel (original darker, up to ~9 levels of 255) and the hotbar strip at the bottom (original brighter). Ruled out: the vignette
(`opt.fancyGraphics=false` leaves it), the chat (cleared), clouds (`opt.clouds=false`); the survival inventory over the sky matches (0 %). The
same sky band does not occur over the ground (`screen=achievements` with pitch 75 differs only on one icon). Suspect GL state the original leaves
behind in AchievementsScreen.render (it ends with LIGHTING on, COLOR_MATERIAL on, last glColor is the font's) that reaches the next frame's
HUD / sky draws. Not reproduced; left. `stats_mobs` does not exist (1.6.4 has no mobs tab).
Harness: `toast=<index>:<age>[:hint]` draws the toast with the clock pinned (`TOAST_NOW`, both sides); `screen=achievements|stats:<tab>`;
`stats=<id>:<n>,...` PINS the shown statistics to those values at every tick (the original's startGame +1, login +1 and minutes-played ticks are
overwritten: the Rust side starts from the values, the minutes row moves at most one tick between frames); `vignette=<any>` pins
GameGui.vignetteBrightness to 0 at each frame start (it eases 1 % a frame, so the frame depends on the frame count); a screen scene clears the
chat (commands' replies). Hotbar scenes over the forest world differ in the sky (`hotbar=` without a screen: the port's sky darker, original
unchanged): a separate HUD / sky bug seen while bisecting, not fixed here (left).

A2b follow-up: ach_map is kept as tools/screens/scenes/ach_map.pending (not gated, like f3_debug.pending). Open item, 45-minute time box spent without a fix: the vanilla gradient is the same Screen.renderBackground (no drawDefaultBackground override) and drawOffset is 0 there, so the difference is in GL state left from the previous frame. Also open: hotbar= over the forest world (no screen) darkens the port's sky (about 0.8x at the top, original unchanged); seen by bisecting, not fixed.
