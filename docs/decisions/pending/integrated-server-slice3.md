## D-pending: The Rust client on the integrated server, behind `--integrated` (integrated server slice 3)

**What.** `net_client::conn::Connection` is a transport enum {Tcp, Memory}: `Connection::memory(MemoryPipe)` is `LocalConnection` (whole packets, no
encryption; `flush` hands the queued packets to the pipe, `fill` drains it, `finish` = `close_client()` with no 2 s wait). `Remote::local(pipe, name,
settings)` starts at the login phase (`pipe.connect(name)`, no handshake / key exchange). The pipe's end reads as `End of stream` (after the packets
that were queued, e.g. the "Server closed" kick), or as the server's error message (`integrated server: ...` -> `Failure::Lost` with the message: a
panicking / not-opening server shows the disconnect screen with "Not ported: ...", vanilla's crash screen would end the game).
New `integrated_start.rs` (methods on `App`): `start_integrated` (= `Minecraft.startGame` for a loaded world: `IntegratedServer::spawn`, loading screen
`menu.loadingLevel`), `poll_integrated` (stage text from `pipe.loading_stage()` each tick; at `is_ready()` the `Remote::local`; `pump_login` -> the
existing `JoinRemote` path), `stop_integrated` (`setWorld(null)`: connection dropped first = 255 "Quitting", then `request_stop` + join). Flag
`--integrated DIR` (the world to open at start; `--integrated` alone = the mode, so the single-player menu / `--open play:FOLDER` load through the server;
Create is a "not ported" screen, the sandbox stays the default). Test knobs (not vanilla): `MC_INTEGRATED_VIEW=N` (view distance, vanilla 10),
`MC_STDIN_CHAT=1` (stdin lines are `/line` chat: the checks' console), script steps `leave` (the game menu's button, then exit) and `time`.

**Decisions.**
1. *Pause.* `Minecraft.paused` is `isSingleplayer && screen.shouldPauseGame`: the game menu / options pause the game and the pipe (`LocalConnection.setPaused`
   every frame; the server saves once: "Saving and pausing game..."), and the game's `tick_remote` (world clock, entities, body) does not run, as
   `ClientWorld.tick` is `if (!paused)`. `DownloadingTerrainScreen` does not override `shouldPauseGame`, so it pauses too and its `tick` is the one network
   tick that still runs (`Game::tick_remote_network`). In vanilla the position packet follows the login packet within microseconds, so the screen opens and
   closes inside one client tick and the game is never paused there: `poll_integrated` does the same (reads the rest of the queue and closes the screen in the
   login's tick); the paused download path is only the fallback for a position packet that comes later.
2. *Owner rules (slice 4 verifies).* The setup hook sets the vanilla configuration `dedicated=false, singleplayer=true, cheats=level.allowCommands, single_user=owner`
   (so `isOp` = owner with cheats, no `ops.txt`); IntegratedPlayerManager's other rules (level.dat `Player`, `canLogin`, 204 difficulty) are slice 4's.
   Server settings: the client's difficulty, monsters unless peaceful, animals / PvP / flight on, view 10, 8 players, no spawn protection (vanilla's is the
   dedicated server's), the level's own game mode.
3. *Quit joins* the server thread (slice 2's decision), also on the window closing (`ApplicationHandler::exiting`) and a lost connection (`leave_world`).
4. *No title flash.* Vanilla's `openScreen(null)` after the loading loop shows the title screen until the login packet arrives (0..n frames); the loading
   screen stays until the login here.

**Evidence.** `check_multiplayer_net.py --server integrated` (new mode: the client is the server on a copied cheats world, console = stdin chat, one client at a
time): drop dropcreative xp pick creative creativeinv menus modes throws tables more trade horse horseride entities riding ridequit remote_ents remote_dispense
remote_piston remote_fall remote_end remote_mobs remote_endcreative + the new integrated-only `pause` (clock frozen behind the menu, one pause save, Save and
Quit and the window closing stop the server and wait, the player is saved) pass. Not run: playerlist sounds download pvp remote_cart remote_high remote_boat
(two players at once: LAN, slice 5). `remote_dragon` panics in the server ("an ender dragon part in water is not ported") on `--server rust` too. `pvp`
fails on `--server rust` in this worktree (the victim is knocked out of reach of the 2nd and 3rd punch: 19.0 instead of 17.0); the TCP path of this
slice is a structural change only (not re-run on the base commit: open for the coordinator). Unit tests
`net_client::tests::{a_local_connection_logs_in_plays_and_leaves, the_end_of_the_server_is_a_kick_then_the_end_of_the_connection,
a_server_that_fails_to_open_tells_the_connection_why}`.

**Mutants** (`tests/mutants/integrated_slice3.py`, 16 of the memory transport / `Remote::local` / `from_closed`, GCP `-n 2`, testpar `-p client -k net_client::tests`):
13 killed, 3 survive and are equivalent (the counter's initial value, `!empty || open` sends an empty buffer which the pipe ignores, the port literal 0 of the
local `Remote`). `leaving_a_paused_game_does_not_leave_the_server_paused` was written for the `close_client()` survivor. Live-check-only code (no headless
mutants; covered by `--server integrated` incl. `pause`): `integrated_start.rs`, the `StartWorld` / `QuitWorld` / `join_remote` / `leave_world` / `exiting` /
`update_paused` changes of `main.rs`, `Game::tick_remote_network` and the paused gate in `tick_world`.
