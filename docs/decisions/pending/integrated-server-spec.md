## D-pending: Single-player through the integrated server - spec (QUEUE 1, REVIEW_2026-10-15 item 7)

### 1. Vanilla (reference/src/client/net/minecraft/...)
- **Start** `client/Minecraft.startGame(save, name, settings)`: `setWorld(null)`, level.dat made from the settings if missing,
  `new IntegratedServer(...)`, `server.start()` ("Server thread", non-daemon), screen `menu.loadingLevel` (create AND load;
  `menu.generatingLevel` is never used: the Rust create title is wrong). It loops `while (!server.isLoading())`: stage =
  `getLoadingStage()` translated (null -> ""), `Thread.sleep(200)`. Then `openScreen(null)`, `new ClientNetworkHandler(mc, server)`.
- **Server init** `IntegratedServer.init/loadWorld`: offline, animals / NPCs / PvP / flight on, worlds 0 / -1 / 1 (`ServerWorld` +
  two `ReadOnlyServerWorld`) from the client's `WorldSettings` (game mode, hardcore, bonus chest, seed, type),
  `setDifficulty(options.difficulty)`, `prepareWorlds()` = stage `menu.generatingTerrain`, 625 `loadChunk`s of dim 0 (x -192..192
  outer, z inner, step 16; progress logged only). `loading` (= ready) turns true after the first loop pass, so the world ticks
  0..n times (thread timing) before the player logs in.
- **Run loop** `MinecraftServer.run`: millis accumulator, `> 2000` capped with "Can't keep up!" (15 s apart), backwards time -> 0,
  `canSkipNight()` -> one tick per pass, else `while (acc > 50) tick()`, `sleep(1)`. `IntegratedServer.tick`: `paused =
  listener.isPaused()`; on false->true "Saving and pausing game...", `saveAll()` + `saveWorlds(false)`; paused -> `super.tick()`
  skipped (no `ticks++`, the accumulator is consumed: no catch-up burst).
- **Pause** `Minecraft.runGameLoop` end: `paused = isSingleplayer && screen.shouldPauseGame && !published`; on change
  `LocalConnection.setPaused` (a plain field read by the server thread). Paused client: no world tick, so no packet handling.
- **Connection** `network/LocalConnection`: packets are NOT serialized; `send` hands the object to the peer's
  `accept`: ids 0, 4, 6, 35, 200 are handled at once on the sender's thread when `canRunOffMainThread` (client: world and
  player exist; server: always), the rest go to a synchronized `readQueue` drained by the receiver's `tick()` (2501 per tick,
  then a warning; closed + empty -> `onDisconnect`). Objects are shared: `SyncedData.collectDirty()` returns the server's own
  entries and the client reads `getValue()` when it handles them; `ItemEntity.tryMerge` grows the server's ItemStack in place
  and `update(10, sameRef)` is not dirty (`equals`), yet the client holding that reference shows the new count.
  Slot / window / equipment packets `copy()` their stacks.
- **Login** `IntegratedConnectionListener.tick` (inside `tickWorlds`, connection phase): pending local connection ->
  `createForLogin(name)` -> `bind` -> `PlayerManager.onLogin` (no handshake, no 252/253/205), then the LAN `ListenThread.tick()`,
  then `super.tick()` (the new handler ticks the same tick). Client `handleLogin`: `DownloadingTerrainScreen`, 204 (settings,
  carries `difficulty`), `MC|Brand`.
- **IntegratedPlayerManager**: view distance 10; `save` keeps the owner's NBT -> level.dat `Player` (`ServerWorld.save` ->
  `getSingleplayerData`); `load` reads level.dat `Player` for the owner; `canLogin` refuses the owner's name ("That name is already taken.").
- **isSingleplayer branches** (`username != null`): moved-too-quickly exemption (`ServerPlayNetworkHandler:242`), owner logout
  -> `server.stop()` (:475), hardcore death -> `deleteWorldAndStop` (:647), 204 difficulty from the owner
  (`ServerPlayerEntity:763`), `setDifficulty` (`MinecraftServer:718`: monsters iff difficulty > 0, animals on), `isOp` (owner
  with `allowCommands`, or LAN `allowCommands`), `SeedCommand`. CommandManager: no dedicated commands, `publish` added;
  op level 4; command blocks on.
- **Quit** `GameMenuScreen` "Save and Quit": `world.disconnect()` (255 "Quitting") -> `setWorld(null)` -> `connection.stop()`,
  `server.stop()` (no wait; `shutdown()` in `run`'s finally saves players + worlds, kicks with "Server closed").
- **LAN** `OpenToLanScreen` -> `publish(mode, cheats)` on the client thread: `ListenThread` on `HttpUtil.getLocalPort()`
  (fallback 25564), `LanServerPinger` multicasts `[MOTD]..[/MOTD][AD]port[/AD]` to 224.0.2.60:4445 every 1500 ms, joiners
  get `mode`, `allowCommands` = every player an op; published -> never paused; chat "commands.publish.started".

### 2. Rust today
- `mc_serve` (`crates/mc-server/src/bin/mc_serve.rs`): everything in `main()` - properties, load / create (`load_level`,
  `start_with`, `prepare_spawn_area`), Nether / End, unpinned seeds, `save()` (players, chunks of 3 dims, villages,
  scoreboard, maps, level.dat without `Player`), `crash()`, a fixed 50 ms schedule; `Listener::poll` (netio.rs) BEFORE and
  AFTER `Server::tick` (login and 255 between ticks, not in the connection phase). `Net` already has `dedicated`,
  `singleplayer`, `cheats`, `single_user` (only commands read them). In `net_mode` packets go to `ServerPlayer.outbox`
  (concatenated frames), client packets come in by `queue_incoming(player, tick, bytes)`.
- Client: `net_client::conn::Connection` is a concrete non-blocking `TcpStream` (+CFB8); `Remote` (phases WaitKey ->
  WaitReply -> WaitLogin -> Play) parses frames with the registry; `game/remote.rs` is the full client-world path (D179/D195/
  D234). `World` is `!Send` (Rc random, D45): the server's world must be built and live on its thread.
- Sandbox (to retire): `game.rs` world tick + `catch_unwind` (657, 801, 1256, 1338, 1567, 2163, 2204, 2683, 2709),
  `game/{commands,save,dimensions,vehicles,sleep,pickup(sandbox_pickups),usage(throw),play,play_items,play_d210,play_sound,
  scenes,demos,particles_demo}.rs`, `survival.rs`, `mining.rs`, `world_load.rs` live-world half, `view_order` queue (D241-D251 tree note).
- Keep green: `screens.py` (all `--scene`, independent of the sandbox) and the gates (`check_world_export.py`). Sandbox-only
  checks to migrate: `check_d210.py` place / throw / watch, `check_interactions.py`, `check_remesh.py`, `check_anim.py`,
  `check_tnt_crater.py` (sandbox half), unit tests in `survival.rs` (10), `mining.rs` (6), `usage.rs` (7, incl.
  `a_sandbox_throw_follows_the_original` on worldthrowarc), `MC_SANDBOX_*` demo modes and `--gui` container demos.

### 3. Slices (in order)
1. **Host library** (Sonnet, M, low risk). `crates/mc-server/src/host.rs`: `HostConfig` (dir, seed / settings, view, flags),
   `Host::open` (= mc_serve's load / create / dims / unpinned seeds), `tick()`, `save(silent)`, `shutdown()`, `crash()`;
   mc_serve becomes a shell (properties, TCP, console). Proof: `check_world_export.py`, `check_leveldat_export.py`,
   `check_properties_export.py`, `tests/crash_safety.rs`, testpar mc-server unchanged. Shippable alone.
2. **Integrated server + memory connection, headless** (Sonnet, M; Opus review of the ordering). `mc_server::integrated`:
   `MemoryPipe` (two `Arc<Mutex<VecDeque<Vec<u8>>>>` of frames + atomics paused / stop / ready + `Mutex<Option<String>>`
   stage), `IntegratedServer::spawn(cfg) -> Handle` (thread builds Host inside), vanilla run loop with an injectable clock,
   login and 255 inside the tick's connection phase (a `Server::tick` hook before `handler_tick`), owner logout -> stop,
   pause save, per-tick flush, `step()` mode without a thread for tests. Proof: `tests/integrated_loopback.rs` - a scripted
   client through the pipe in step mode gives the same packet log as the existing in-process harness (`login_at` +
   `queue_incoming`) for an oracle scenario (e.g. walk); run-loop unit tests (2000 cap, skip-night burst, pause consumes time).
3. **Client on the pipe, behind `--integrated`** (Sonnet, M). `Connection` -> transport enum {Tcp, Memory}; `Remote::local`
   starting at WaitLogin; `startGame` flow (title `menu.loadingLevel`, stage polling, then DownloadingTerrainScreen);
   `setPaused`; Save and Quit = 255 + stop + join; window close joins. Proof: `check_multiplayer_net.py --server integrated`
   (new mode: opens the copied world in single-player; `give` via chat on a cheats world) passes the scenarios `--server rust`
   passes; `check_multiplayer.py`; screens 153/153.
4. **Integrated rules + oracle** (Sonnet M; Opus checks the probe). The isSingleplayer branches, IntegratedPlayerManager,
   `setDifficulty` SP rule, command set / op 4, `loadWorld` from client settings (bonus chest: panic "not ported").
   Probe: `oracle/java/src/oracle/IntegratedProbe.java` (client jar): `IntegratedServer` on a `Minecraft` from
   `Unsafe.allocateInstance` with gameDir / session / options set by reflection, ticked directly, a recording
   `LocalConnection` as the client; suite `worldintegrated.json`: login, walk, 204 difficulty, a cheat command, pause, logout;
   goldens = packets + level.dat. Test `oracle_integrated.rs`.
5. **LAN** (Sonnet, S-M). OpenToLanScreen, `publish`, the netio Listener polled in the connection phase, pinger,
   the multiplayer screen's LAN list if missing. Proof: a second Rust client joins (`check_multiplayer.py --server lan`),
   loopback via `MC_LAN_HOST=127.0.0.1`.
6. **Default switch + migrate checks** (Sonnet, M). Single-player = integrated; `--sandbox` keeps the old path one release.
   Port the sandbox-only checks to the integrated path (d210 remote modes exist; drop/xp/pick exist in check_multiplayer_net),
   move the throw unit test to mc-server. A soak (`docs/SOAK_SERVE.md`) of the integrated path before switching.
7. **Delete the sandbox** (Sonnet or Haiku, M, mechanical). Files of section 2; demo modes become a test-only server setup
   hook (`MC_INTEGRATED_SETUP=<file>` of console lines run at tick N) or go; SANDBOX.md rewritten. Proof: testpar client,
   screens, migrated checks.

### 4. Decisions taken (record each)
- **Frames, not objects.** Packets cross the pipe encoded (the codec is lossless): equal to vanilla except shared-reference
  effects (synced data read at handle time; the merged item-stack count). Logged as a known deviation; a later probe can show
  the stack-count case.
- **Delivery per server tick** (flush after each tick and after login): one of vanilla's interleavings. Off-thread ids 0, 4,
  6, 35, 200: whatever the TCP client does today, on both transports (one rule, decided in slice 2).
- **Run loop as vanilla** on the thread; tests use `step()` (deterministic login at tick 1).
- **World on the server thread only** (built there; no `SendWorld` for the integrated path).
- **Quit joins the server thread** (vanilla does not wait; same saved state, no session-lock race).
- **Server panic**: crash report + `shutdown()` save (mc_serve's `crash()`), client shows the disconnect screen with
  "Not ported: ..." (vanilla's crash screen would end the game); no per-tick `catch_unwind`.
- **LAN binds all interfaces only on the user's click** (as vanilla); tests force loopback.
- **Non-vanilla sandbox keys** (F4, P, Ctrl sprint) go with the sandbox; F6 overlay stays.

### Open questions
- Can `IntegratedServer` run headless from the client jar (Minecraft statics, LWJGL, snooper)? Slice 4 finds out; fallback:
  oracle the integrated branches through `DedicatedServer` with `setUsername` by reflection.
- Big oak state (D31) lives per JVM: across worlds of one session vanilla keeps it. Make it process-global in mc-core so
  sequential integrated servers share it?
- Biggest risk: every unported server path now ends the world (the sandbox swallowed panics), and the remote path's gaps
  (`useOn` prediction, scoreboards / teams display, chat links) become single-player gaps. Slice 6's soak gates the switch.
