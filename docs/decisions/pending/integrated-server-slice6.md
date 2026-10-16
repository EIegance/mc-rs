## D-pending: Single player on the integrated server by default (integrated server slice 6)

**What.** Singleplayer -> world list -> play / create runs the integrated server (`Minecraft.startGame`); the legacy sandbox is `--sandbox`, and is implied by
any `MC_SANDBOX_*` demo mode and by `--gui <container>` (they build scenes in the sandbox's own world). Create shows `menu.loadingLevel` (vanilla never uses
`menu.generatingLevel`). Scenes (`--scene`, screens.py) are untouched. Test knobs added (not vanilla): `--do @FILE`, `--open new:SEED[:cheats]`,
`MC_REMOTE_PLAY=d210:place|throw|remote|torch` (scripted checks of a server game; `MC_SANDBOX_PLAY=d210:remote` still works against `mc_serve`),
`MC_AUTO_RESPAWN=1`. `MC_SANDBOX_*` modes stay as they are under `--sandbox` (no `MC_INTEGRATED_SETUP` hook: slice 7 decides what survives).

**Server exception (decision).** Vanilla: `MinecraftServer.run` catches the Throwable, writes `crash-reports/crash-DATE-server.txt`, `shutdown()` saves, then
`onServerCrashed` -> `Minecraft.integratedServerCrashed` and the client's main loop calls `gameCrashed`: prints the report, writes `crash-DATE-client.txt`, `System.exit(-1)`
(-2 if it cannot be saved). There is NO way back to the title screen. Ported: `MemoryPipe::crashed()` (set by the server thread's panic paths), `Failure::Crashed`,
`App::game_crashed` (same files, same two console lines, exit -1 / -2). A panic that says "not ported" is a gap of this port and not a vanilla crash: it keeps
slice 3's disconnect screen with the message (world saved, game goes on at the title), as does a world that did not open. Live check: `MC_SERVE_TEST_PANIC_TICK=N`
(exit code -1, both reports, the world saved). Unit tests: `net_client::tests::{the_end_of_the_integrated_server_is_a_crash_only_for_a_real_exception,
a_server_whose_tick_panics_crashes_the_game}`, `integrated::tests` (the flag).

**Sandbox-only checks, migrated** (each runs on the integrated server by default, the sandbox variant under `--sandbox`):
`check_d210.py place | throw | watch` (new `MC_REMOTE_PLAY` modes + a `--do` script + `build_world.py d210 / d210portal`: twelve frames, nine portal blocks, hooks; three
throws vs the formulas incl. the 2 ticks the spawn packet is into the flight - the sandbox read it at tick 0; a survival player lights and enters the portal, no damage,
Nether fills with pigmen); `check_interactions.py` (= `check_multiplayer_net --server integrated --only drop,dropcreative,xp,pick`); `check_remesh.py` (`d210:torch`: the
block change and light by packets re-mesh the neighbours in 2 ticks); `check_anim.py` (any game; dumps taken in order); `check_tnt_crater.py --server integrated`
(default; the old `--sandbox` half stays); `check_tp_far.py` (integrated scenario).

**Sandbox unit tests** (the sandbox keeps its copies until slice 7): `mining.rs` - stone / dirt ticks: MIGRATED (`mc-server singleplayer_migrated::mining_figures` +
`net_client::interaction::tests::stone_and_dirt_take_the_vanilla_ticks`); crack stage, 5-tick cooldown, creative every 5 ticks: MIGRATED to the integrated path's own
machine (`interaction::tests`); drops / tool wear: covered (`oracle_mining`, `oracle_tools`). `survival.rs` - fall table: MIGRATED (`fall_damage_*`, creative none);
sprint food: covered (`oracle_walk` exhaustion); drowning, death + respawn, portal suffocation: covered (`oracle_survival`, `oracle_death`, `oracle_portal`); eating: covered
(`oracle_eat`) + the full-stomach line MIGRATED (`hungry_players_start_to_eat_...`); FOV speed and the blinking hearts: KEPT, HUD code both paths use (slice 7 must move
them out of `survival.rs`); water breath at the eyes (D210): DROPPED, the sandbox body's eye-height `y` convention does not exist on the server. `usage.rs` - food, bow,
sword, milk, armour, throwables, fishing: covered (`oracle_eat`, `oracle_bow`, `oracle_useair`, `oracle_survival2`, `oracle_throwarc`, `oracle_fishing`);
`a_sandbox_throw_follows_the_original`: covered (same golden, `oracle_throwarc`, and the live `check_d210 throw`); crit trail in the sandbox: DROPPED (sandbox particle log;
`pvpcrit` is the integrated path's live check). `check_interactions` drop key from `Random(1234)`: MIGRATED (`the_drop_key_throws_where_the_player_looks`).

**Soak** (`tools/scripts/soak_integrated.py`: the real client, `MC_BG_FPS=30`, fixed seed 7 cheats world, view 10, a seeded scripted player + console events + 2 `mc_bot`
players on the LAN; hard timeout, kills in `finally`). Run 1 (42 min incl. a stuck client): the server panicked after 17 min, "spawn eggs on mobs are not ported"
(`combat.rs`, `player_interact_entity`) - FIXED (the egg item does not override `Item.interact`: a click on a mob does nothing; test `a_spawn_egg_clicked_on_a_mob_does_nothing`).
Final run (after the fix): 34.4 min, 226 console lines (23 `tp`), 2 bots on the LAN for 24 min (36 deaths, 32 respawns, ~4700 teleports), clean `Save and Quit`, no panic, no
"Can't keep up". Observed, not fixed: the client process (server inside) grew from 260 MB to 1.85 GB in 34 min at view distance 10 with teleports and bots (steady, ~45 MB/min; a leak or
chunks never unloaded - not investigated); `packet 44 / 132 / 200 not handled yet` at each login (client).

**Evidence.** `check_multiplayer_net --server integrated`: all 27 scenarios (incl. `pause`); `--server lan`: playerlist download pvpcrit remote_cart remote_high remote_boat lanscreen pass, `sounds` fails its
door check on `--server rust` too, `pvp` needed the victim to stay 150 ticks instead of 100 (the attacker's script no longer fit; the harness constant changed, 18.5 hp). `screens.py all` 161/161. `check_d210`
place 18 / throw 12 / watch (health 20 until the Nether, 16 pigmen) / `remote`; `check_remesh`, `check_anim` (60 ticks, 7 sprites), `check_tnt_crater` (4 stations, 0 differences), `check_tp_far`, `check_interactions`: all OK on the
integrated server, the `--sandbox` variants of d210 / remesh still pass. GCP `testpar -p mc-server -p mc-core -p client`: 841 passed. Mutants (`tests/mutants/integrated_slice6.py`, 15, GCP `-n 2`): 15 killed.
The crash path live: `MC_SERVE_TEST_PANIC_TICK=200` -> exit -1, `crash-*-server.txt` + `crash-*-client.txt`.

**Open.** (1) `remote_use_item` predicts only block placing (`id < 256`): an item whose `useOn` vanilla's client counts as used (eye of ender in a frame, ...) also goes out as a
use in the air - the eye is thrown as well. (2) A real LAN with other machines was not tried. (3) Superflat and bonus chest worlds still say "not ported" on creation.
