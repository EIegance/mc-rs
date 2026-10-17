## D-pending: sounds the vanilla client never plays on its own (S2)

**What.** On a vanilla client, `World.playSound(Entity, ...)` and the 6-argument `World.playSound(x, y, z, ...)` only call the event
listeners, and the client's listener (`WorldRenderer.playSound`, World.java:918-943, WorldRenderer.java:1486) is empty. So an entity's
`playSound` (`Entity.playSound`, `ItemEntity`, `ExperienceOrbEntity`, `FishingRodItem`, ...) is silent on a client; what is heard is the
server's packet 62 (`ServerWorldEventListener.playSound` -> `SoundEventPacket`). Only `ClientWorld.playSound(..., ignoreDistance)`
(7 arguments, ClientWorld.java:326), the local player's `InputClientPlayerEntity.playSound` override (line 500) and the direct
`soundEngine.play` calls make noise on a client.

**Result of the audit** (site: vanilla call -> Rust). "kept" = audible, "silenced" = made silent with its random draws kept.

| Site | Vanilla call | Result |
|---|---|---|
| `mc-core orbs.rs` `orb_sound` (lava fizz, move fizz of an orb on a client) | `Entity.playSound` -> `World.playSound(entity)` | silenced (draws kept) |
| `client game/pickup.rs` `pickup_effect` (`random.orb` / `random.pop`, packet 22 and the sandbox's pickups) | `ClientNetworkHandler.handleEntityPickup`: `world.playSound((Entity)entity, ...)` | silenced (two pitch draws kept); the sandbox's own pop (`players.rs:436`) stays, so a sandbox pickup no longer pops twice |
| `client game/remote.rs` `client_use_rod` (`random.bow` 0.5) | `FishingRodItem.startUsing`: `world.playSound((Entity)player, ...)` | silenced (pitch draw kept) |
| `client_ticks.rs` projectile ticks: thrown, arrow, firework, bobber (`random.bowhit`, `random.splash`, `fireworks.launch`, `random.pop`) | `Entity.playSound` | already silent (`muted`, remote_sounds cleared); probe `the_client_ticks_of_projectiles_boats_and_carts_are_silent` |
| boats on a client (`boat_client_tick`) | the splash is not made on a client (comment in boats.rs) | already silent (probe) |
| mob ticks (ambient, hurt, death, steps, splash; `living_sound`, `client_status_sound`) | `playSound(entity)` | already silent (commit 269eef1e) |
| fireball splash (`nether_mobs.rs:339`) and ender eye splash (`the_end.rs:183`), client ticks | `Entity.playSound` | **was a leak** (the probe heard `liquid.splash` from a fireball entering water): silenced by `muted` (client_ticks.rs) + `!remote_mob_move` gate, draws kept |
| piston sounds on a client block event (`pistons.rs:196`, `:246`, `client_block_event`) | 6-argument `World.playSound` (PistonBaseBlock.java:183, :231) | **LEAK, left open**: heard on the client and again as the server's packet 62 |
| note block (`pistons.rs:124`, block event 25, client) | `NoteBlock.doEvent`: 6-argument `World.playSound` + `addParticle("note")` | client plays the particle only (remote.rs `block == 25`): correct |
| `ArrowHit` `random.successful_hit` (remote.rs) | `ClientNetworkHandler:1169`: 7-argument | kept |
| packet 62 sounds (`Event::Sound`) | `handleSoundEvent`: 7-argument (line 1265) | kept |
| world events (`audio.rs` `play_event`: 1000-2002, 1013/1018) | `WorldRenderer.doEvent`: 7-argument or `soundEngine.play` | kept |
| dragon wings on a client (`client_mobs.rs:504`) | `EnderDragonEntity.mobTick` (isMultiplayer): 7-argument | kept |
| block break / mining hit (`mining.rs:133`, `:234`) | `WorldRenderer` 2001 / `ClientPlayerInteractionManager`: `soundEngine.play` | kept |
| portal trigger (`game.rs:1497`) | `InputClientPlayerEntity` 116: `soundEngine.play` | kept |
| the local body: hurt, fall, step, drink, eat (`client_player.rs`, walk) | `InputClientPlayerEntity.playSound` override (7-argument) | kept (`sends_sounds`) |
| particle sounds: fireworks, rain, display ticks (`particles/*.rs`) | `ClientWorld.playSound(..., false / true)` | kept |
| minecarts (`sound.rs` `CartView`) | `MinecartSound` (an ISound loop) | kept |
| ambient cave (`tick.rs` `tick_ambience`) | `tickAmbienceAndLight`: `!isMultiplayer` | not run on the MP client (`client_tick_chunks` does not call it) |
| `play_sound.rs` debug scenes | dev scenes | kept (not simulation) |

**QUEUE item 6** ("client sounds for ticked projectiles / bobbers"): vanilla plays none from a client's projectile or bobber tick.
The sounds a player hears for them (bobber splash, arrow hit, arrow pickup pop) are the server's packet 62, which
`mc-server/src/tracker.rs` `play_sound` sends to every player in range. A missing one in a playtest is a server-side or packet gap,
not a client gap.

**P24 claim** ("vanilla also plays the note sound on the client"): wrong as worded. The client's block event is silent; the note is
heard only through the server's packet 62 from `do_block_event` (`pistons.rs:124`).

**Alternatives.** Gate every client-tick `entity_notify` Sound on `remote_mob_move` in `entity_notify` itself (one line, wider than
needed; the ender eye and fireball splashes are unreachable today, and the pistons need a flag, not `remote_mob_move`, because
`piston_push` moves entities). Chosen: targeted gates at the sites in the owned files.

**Evidence.** `client_sound_tests::the_client_ticks_of_projectiles_boats_and_carts_are_silent`,
`a_client_bobber_and_an_orb_in_lava_and_water_are_silent`, `a_client_mob_in_water_or_lava_is_silent_except_the_dragons_wings`;
`entities::tests::a_remote_orb_in_lava_bounces_silently_with_its_own_random` (draws replayed). Pickup and rod are Game methods with no
test harness: silence is by code reading (no sound call) and draws are kept in code order.
