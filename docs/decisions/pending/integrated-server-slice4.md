## D-pending: Integrated server rules + the IntegratedProbe oracle (integrated server slice 4)

**What.** The `isSingleplayer()` / `isDedicated()` branches as methods on `Net` (`singleplayer.rs`) and `integrated::apply_rules(host, owner)` (called by
`IntegratedServer::open`; slice 3's client hook that set the flags is gone): not dedicated, owner = user, cheats = level `allowCommands`, op level 4,
command blocks on, `World.dedicated = false` in all three worlds. `Host::open_integrated` (no first save of a loaded world: level.dat keeps its `Player`
until the owner is saved; `net.sp_player_data` = level.dat `Player`, `net.generator_key`), `HostConfig::integrated` (the vanilla values), `Net::set_difficulty`
(204 from the owner, `/difficulty`; hardcore -> 3 and everything on, single-player -> monsters iff > 0, dedicated -> flags kept), `/defaultgamemode` in
single player (`pm_default_game_mode`: PlayerManager only, level.dat keeps GameType; copyGameMode gives it to the next login), `IntegratedPlayerManager.save`
(`sp_save` -> level.dat `Player` via `World::level_dat_with_player`), load (owner reads level.dat's `Player`), `canLogin` ("That name is already taken."),
"moved too quickly" exempt for the owner, hardcore death (owner: disconnect + `deleteWorldAndStop`, nothing saved, folder deleted; others: ban).

**Corrections found by the oracle** (each fails the new test without it): (1) spawn radius 16, not 0, for `HostConfig::integrated` (`getSpawnProtectionRadius()`
is the base 16; only `isSpawnProtected` is false: the radius spreads where a new player appears); (2) `takeDamage`'s fall exemption is
`isDedicated() && pvp && fall`: an integrated player is protected from falls for its first 60 ticks (`World.dedicated`); (3) the login's `initMenu` sent 45 EMPTY
slots whatever the saved inventory held (vanilla: contents, cursor, then `updateListeners()`'s stack diffs) - dedicated servers too; (4) the login packet
carried `hardcore: false` and the default generator key (now `Net.hardcore`, `generator_key`; respawn / dimension packets too); (5) `Host::save` overwrote GameType with
the commands' default (dedicated behaviour only).
**Differs from the brief:** view distance is a constant 10 (`IntegratedPlayerManager`); the client's option only reaches `ServerPlayerEntity.chunkViewDistance`,
which nothing reads. Bonus chest: no field in `HostConfig` and no create path yet, so nothing can reach it.

**Probe.** `IntegratedProbe` lives in `oracle/java/server-src/oracle/` (it uses `PlayerProbe` / `ServerProbe` helpers), not `src/`. The suites say `"client": true,
"main": "oracle.IntegratedProbe"`: `oracle.py` compiles server-src against the CLIENT named jar (it holds every server class) and runs it on the client jar
(`compile_client_world_probe`; the only shared-file edits: that function, two lines in `capture_world`/`main`, `PlayerProbe.Fake.stop()` without `@Override` because the
client jar's `Connection` has it, and `ChunkIo.waitUntilFinished` opening a shut gate so a `shutdown()` between two sessions draws the same identity hashes). The client
jar's access flags differ from the server jar's (`worlds`, `viewDistance`, `init()`, `tick()` ... are not public): reflection through `Names`. `IntegratedServer` on
`Unsafe.allocateInstance(Minecraft)` (gameDir, session, options by reflection), started as `startGame` does (level.dat from `WorldSettings`, `init()`), ticked directly,
a recording `LocalConnection` subclass as the client (`accept` = the packet's bytes at the server tick it is sent in), login via `setConnection` inside tick 1. Suites:
`worldintegrated` (cheats: flags, registry, 204, /difficulty, /seed, /give, /stop unknown, /defaultgamemode, a 50-block jump, a fall, pause + save, Save and Quit),
`worldintegratedlocked` (cheats off, the 255 handled by a tick: owner logout stops the server), `worldintegratedhard`, `worldintegratedload` (second session on the saved
folder, records prefixed `b`: `ProbeServer` installs ItemPinner / AttrRecorder before `prepareWorlds`, entity counters reset to the port's).

**Evidence.** `oracle_integrated`: cheats 741+ packets in 62 ticks, locked 523 / 48, hard 96 / 14, load 108 / 16 + 56 / 10, all identical, plus the rules, canLogin,
registry, level.dat / players files (the owner logs in from level.dat's `Player`: the player file is deleted before the second session). Mutants
(`tests/mutants/integrated_slice4.py`, 34, GCP `-n 2`, `oracle_integrated` + the lib unit tests): all killed; the ones the oracle cannot see got unit tests
(`singleplayer.rs`, `integrated.rs`: owner, `canLogin`, `setDifficulty`, registry, generator key, hardcore login, `/defaultgamemode`). Not covered by any oracle: the
dedicated server's hardcore ban, the dimension / respawn packets' generator key, a vehicle in level.dat's `Player`, `Net.dedicated` in the Nether / End.
Open: `add_loaded_entity` pins a LOADED item's yaw like the oracle's ItemPinner (live play re-randomises it); a second login of the owner panics; LAN (`publish`) is slice 5.
