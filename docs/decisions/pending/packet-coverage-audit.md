## D-pending: packet coverage audit - every packet the vanilla 1.6.4 client and server handle, against the Rust client and server

**What.** Method: each `handle*` of `reference/.../ClientNetworkHandler.java` (S2C, 62 handlers) against `crates/client/src/net_client/mod.rs::apply`
and what its events do in `game/remote.rs`; each `handle*` of `ServerPlayNetworkHandler.java` (C2S) against `crates/mc-server/src/handler.rs`,
`interact.rs`, `menu_net.rs`, `chat.rs`, `netio.rs`; the packets the vanilla client SENDS against what the Rust client sends. The fields were
compared statement by statement for the packets listed as "checked". The server side was already oracle-tested packet by packet; it had no gap in
what it handles or validates (only the connection-queue limits below).

### S2C (vanilla client handler vs Rust client)

| packet | client status | gap | regular-play impact |
|---|---|---|---|
| 0, 1, 3, 4, 8, 9, 13, 16, 17, 22, 26, 28-35, 43, 51-56, 61-63, 200, 201, 203, 255 | handled, fields checked (angle / velocity scaling, rain quirk `setRain(0.0F)` on begin, tab list, stats) | none | - |
| 5 equipment, 6 spawn point, 39 attach / leash, 133 / 132 / 130 signs and block entities | handled | 6: `player.setSpawnPoint` is not kept (the client never reads it) | none |
| 18 animation | 1, 3, 6, 7 handled; 5 and 4 are no-ops in vanilla too | 2 (`animateDamage`) sets `damaged_timer` only, not `damagedTime` / swing dir; the 1.6.4 server never sends it | none |
| 20 add player, 24 add mob | handled | **FIXED**: the angle bytes were `yaw * 360 / 256` in integer division (vanilla `/ 256.0F`); 24 ignored the packet's velocity (`velocityX / 8000.0F`). Giant (53) is no mob the client builds (no vanilla way to spawn one) | angles up to 1 degree off; a mob first tracked in a fall / jump started at rest |
| 23 add entity | all vanilla object types (1, 2, 10, 50, 51, 60-66, 70-73, 75-77, 90) | none | - |
| 38 entity event | 2, 3, 4, 6, 7, 8, 9 (own), 10, 11, 12-16, 18 handled | **FIXED**: 17 (rocket) never reached the firework starter, its blast / twinkle sound was never played. Left: the spark particles of `FireworksParticles` (`fireworksSpark`, NOT_PORTED), spawner minecart event 1, 9 for other players | rockets: no sparks (known), now the sound |
| 40 entity data | all kinds (byte, short, int, float, string, item, position) merged; mobs are rebuilt from them | none found | - |
| 41 / 42 effects, 44 attributes | the local player only | other entities' effects / attributes are dropped; the client predicts nothing from them (a ridden horse's speed is the server's: `client_mobs` does not move a ridden horse) | none |
| 60 explosion | blocks removed, player knockback, particles; the blast sound is packet 62 (6-argument `playSound` is silent on a client) | none | - |
| 70 game event | 0, 1, 2, 3, 4, 6 handled | 5 (demo screens / help messages) not ported: no demo mode | none |
| **71 add global entity** | **was ignored** | **FIXED**: the bolt is `world.global_entities` of the client world (no fire, no strike, silent: the 6-argument `playSound` is the empty listener), `lightningCooldown = 2` while it strikes (sky and light map flash, `sky_env` read 0 for ever), and `LightningBoltRenderer` is ported (not compared with a screenshot of the original) | thunderstorms had no bolt and no flash, in single player too |
| 100-106 windows | all 12 kinds of 100, slot / items / data / confirm | 103: the creative-tab guard (`CreativeInventoryScreen` with a tab other than the inventory ignores menu 0 slot packets) is not ported (not verified whether the creative list shares the menu's slots here); chest sizes other than 27 / 54 are refused (vanilla never sends them) | none |
| **131 map data** | not handled | assigned to another agent | maps depend on the local `FilledMapItem.tick` (guard audit) |
| **206-209 scoreboard / team** | not handled (logged once as "not handled yet") | no sidebar (slot 1), no tab-list objective (slot 0), no below-name score (slot 2), no team prefix / suffix / colour on name tags, tab list and chat. Needs a client `Scoreboard` (the mc-core one is the server's) and three GUI draws. **Left, M-L** | only with `/scoreboard` commands |
| **202 abilities** | flags handled | **FIXED**: `setFlySpeed` / `setWalkSpeed` were not taken | none with the vanilla server (always 0.05 / 0.1) |
| 250 custom payload | `MC|TrList` (trades), `MC|Brand` read and not shown (vanilla shows it in no 1.6.4 screen), the port's skin channel | none | - |
| 252 / 253 login | key exchange; an online-mode server is refused (rule 4) | by design | - |

### C2S (vanilla server handler vs Rust server) - handled and validated like vanilla

0 (ping `(ping * 3 + delay) / 4`), 3 (100 chars, illegal characters, `normalizeSpace`, visibility, 20 per message / 200 spam kick unless op),
7 (6 / 3 blocks by `canSee`, items / orbs / arrows / self -> "Attempting to attack an invalid entity"), 9 (no-op), 10-13 (stance 0.1-1.65, 3.2E7,
"moved too quickly" 100, "moved wrongly" 0.0625, floating 80 ticks, `leavingTheEnd`, vehicle, sleeping), 14 (36 blocks, height, spawn
protection; 3 / 4 / 5), 15 (64 blocks, `build.tooHigh`, `teleported`, the slot sync), 16 (0-8), 18, 19 (1-7), 27 (only while riding, -1..1),
101, 102 (synced + transactions), 106, 107 (creative only, slot 1-44, id / meta / size, 200 drop budget, `resetAge`), 108, 130 (editable and
the editing player, 15 chars, valid characters -> "!?"), 202 (`flying && canFly`), 203, 204 (visibility, owner's difficulty, cape; view
distance is dead code in vanilla too: `256 >> d` never lies in 4..14), 205 (respawn / hardcore / End), 250 (BEdit, BSign, TrSel, AdvCdm, Beacon, ItemName),
255; 1 / 2 / 252 / 254 in play -> "Protocol error, unexpected packet"; ids outside the C2S list -> "Bad packet id".
**Left**: `RemoteConnection.tick` kicks with `disconnect.overflow` when the send queue passes 2 MiB (`Conn.wbuf` grows without limit here: a client that
reads slowly but keeps sending is never kicked) and `disconnect.timeout` after 1200 idle ticks (unreachable: the 30 s socket timeout comes first).

### C2S (what the Rust client sends)

Every packet the vanilla client sends exists (7, 14, 15, 16, 18, 19, 27, 101, 102, 106, 107, 108, 130, 202, 203, 204, 205, 250 incl. the book,
command block, beacon, anvil and trade channels). **FIXED**: 204 was sent at the login only; `GameOptions.save()` ends with `syncClientSettings()`,
so the difficulty chosen in the in-game options of a single-player world (the server takes the owner's), the chat visibility and the cape never
reached the server. The game now sends it again after every tick that saw an options save (vanilla: once per save).

**Fixed (commits, tests):** angle / velocity of spawn packets (`remote_player_tests::the_angle_bytes_...`, `a_mob_spawns_with_...`); lightning
(`mc-core/tests/client_lightning.rs`, `net_client::tests::packet_71_...`); abilities speeds (`packet_202_...`); rocket event 17
(`status_17_of_a_rocket_...`); client settings (`the_client_settings_go_out_again_...`, `every_save_of_the_options_is_counted`).
**Not checked:** the bolt's picture against the original (the renderer is a statement-by-statement port); no side-by-side session.
**NOT_PORTED rows to add:** 206-209 client scoreboard; `disconnect.overflow`; spawner minecart event 1; `FireworksParticles` sparks (exists);
`Entity.animateDamage` action 2 of packet 18 (unsent by 1.6.4).

**Alternatives.** Sending 204 from `Options::save` itself: the options live in `Ctx`, the connection in the game; a save counter read by the
remote tick keeps both apart. Bolt as an `Entity` variant: rejected (global entities are not in the entity table; the enum is matched everywhere).

**Evidence.** Regression (release, aws): mc-server + mc-core + client 2003 passed, 0 failed; clippy OK (default + perf layer).
