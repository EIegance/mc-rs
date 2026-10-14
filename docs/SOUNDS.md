# Sounds in the Rust client (D213)

The engine is D177 (`crates/client/src/sound.rs`, `sound_mixer.rs`; the sounds are the user's own assets, nothing is committed), the
packets 61 / 62 are D195. D213 is the audit of every place vanilla 1.6.4 makes a sound against what the port plays, and the
filling of the gaps.

## How a sound reaches the speakers in 1.6.4 (what shaped the port)

- `WorldRenderer.playSound(...)`, both overloads, is **empty**. So `world.playSound(x, y, z, ...)`, `world.playSound(Entity, ...)` and
  `world.playSound(PlayerEntity, ...)` (the 6-argument forms, the ones all game logic uses) make no sound on the client, only on the
  server, where `ServerWorldEventListener` sends them as packet 62 to everyone within 16 x volume blocks (the `PlayerEntity` form: to
  everyone but that player). `World.playAuxSFX*` (`doEvent`) likewise: packet 61, to everyone within 64 (the form with a player: but him).
- A client therefore plays: packet 62 (`ClientWorld.playSound(..., false)`), packet 61 (`WorldRenderer.doEvent`), and what client code
  asks of the engine itself: the 7-argument `ClientWorld.playSound(..., ignoreDistance)` (the random displays, the rain, the fireworks,
  the zombie cure, the dragon's wings, `InputClientPlayerEntity.playSound` = everything the local player does to itself) and
  `soundEngine.play(...)` (GUI clicks, mining hits, block breaking, the portal trigger).
- The local player's own sounds (`PlayerEntity.playSound`: steps, swimming, splashing, falls, the bites of eating and drinking, hurt
  and death by status 2 / 3) are *not* in the server's packets for that player: the client's copy of the player plays them.
- Single player is an integrated server with the same packets to the one client. The Rust sandbox is server and client in one
  `mc_core::world::World`: its `EntityEvent::Sound / WorldEvent / GlobalEvent` stand for packets 62 / 61 (`except` is the "all but the
  source" of the packet), collected in `World.heard` (`log_sounds`) and drained by `Game::audio_tick`.
- **The bug the play test found:** the sandbox world logs its events for the particles (`log_changes`), and with it on
  `entity_notify` does not fill `heard`. Everything the world's tick and the player's clicks made (placing, doors, pistons, chests,
  levers, mobs, the body's own steps ...) was silent; only the engine calls made by hand (the break sound, the mining hit, the GUI
  click) played. `audio::hear_logged` now copies the sounds, world events and global events of the logged queue to `heard` (the
  particles still read the queue).

## The audit (about 215 vanilla sites: 158 `playSound` calls, 50 `doEvent` calls, 7 direct `soundEngine` calls)

| Sites (vanilla) | Arrives as | Sandbox before -> after | Server game before -> after | Checked by |
|---|---|---|---|---|
| Blocks (plates, buttons, levers, comparators, repeaters, chests, ender chests, note blocks, pistons, TNT fuse, tripwire, fizz of lava / torches, dispensers) | server 62 / 61 | silent -> played | played -> played | oracle (packet 62 / 61 contents), `check_multiplayer_net.py sounds` |
| Items (placing: `BlockItem`, `SlabItem`, `SnowLayerItem`, `PlaceableItem`; hoe, flint and steel, fire charge, buckets' fizz, food's burp, bow, the throwables) | server 62 | silent -> played | played -> played | oracle; `check_sounds.py own` on both servers |
| Entities (mob ambient / hurt / death / step, the player's drops and pickups, arrows, orbs, TNT, lightning and thunder, explosions, slimes, endermen, ...) | server 62 | silent -> played | played -> played | oracle |
| World events 1000-1022, 2001, 2002 (dispensers, doors, anvils, records, ghasts, zombies breaking doors, bats, wither, potions) | server 61 | silent -> played | played -> played | oracle, `unit: world_events_become_their_sounds` |
| Cave ambience (`World.tickAmbienceAndLight`, `!isMultiplayer`) | server 62 | silent -> played | played -> played | oracle |
| Block breaking, mining hits (`ClientPlayerInteractionManager`) | client direct | played | played | D177 |
| Local player: steps, swim, splash, fizz | client (`InputClientPlayerEntity.playSound`) | silent -> played | played -> played | `check_sounds.py own` / `sound:step` |
| Local player: eating and drinking bites (`onConsumeItem`, every 4th tick from 25, the status-9 finish) | client | silent -> played | **missing -> played** | `check_sounds.py own` on both servers: same count and order of `random.eat` / `random.burp` |
| Local player: the fall (`damage.fallsmall` / `fallbig`, the block's step sound) | client | silent -> played | **missing -> played** | same scenario (`tp` 7 blocks up): identical on both servers |
| Local player: hurt and death (status 2 / 3: `damage.hit`) | client | silent -> played | **missing -> played** | same scenario |
| Local player: the wooden door / trap door / fence gate it clicks (the client's own `Block.use`, world event 1003) | client prediction | silent -> played | **missing -> played** | same scenario (`random.door_close`) |
| The player's arrow hit another player (`GameEvent` 6 to the shooter: `random.successful_hit`) | client | n/a (one player) | **missing -> played** | by reading `ClientNetworkHandler.handleGameEvent` |
| Random displays: `fire.fire`, `liquid.water` (flowing), `liquid.lavapop`, `liquid.lava`, `portal.portal` | client (7-arg) | draws only -> played | draws only -> played | `sound:ambient`; unit tests of the formulas |
| Rain (`GameRenderer.tickRain`: splashes, smoke on lava, `ambient.weather.rain` 0.1 / 0.5 under a roof, else 0.2 / 1.0) | client | **missing -> played** (and the splashes) | **missing -> played** | `sound:ambient` with `MC_SOUND_RAIN=1`; unit tests |
| `portal.trigger` (`InputClientPlayerEntity`, first tick in a portal) | client direct | missing -> played | not applicable (no portal overlay in server games yet) | by reading |
| Zombie cure begins (status 16: `mob.zombie.remedy`) | client (7-arg) | missing -> played | missing -> played | by reading |
| Ender dragon's wings (`mobTick` with `isMultiplayer`) | client (7-arg) | missing -> played | not played (the dragon is not simulated in server games) | unit test of the beat rule |
| Fireworks (`FireworksParticles.Starter`: blast, large blast, twinkle, near and far, heard from 320 blocks) | client (7-arg, `ignoreDistance`) | missing -> played | not played (rockets are not drawn in server games) | `sound:fireworks`; unit tests |
| Minecart rolling (`MinecartSoundInstance`: looping `minecart.base` / `minecart.inside`) | client loops | missing -> played | missing -> played | `MC_SANDBOX_VEHICLES=cart`, `check_sounds.py cart`; unit tests |
| GUI click (`Screen.mouseClicked`) | client direct | played | played | D177; D213 adds the trader's page buttons and the beacon's |
| "Now playing: C418 - ..." (`playRecordMusic`, the overlay) | client | missing -> shown | missing -> shown | `MC_SANDBOX_PLAY=use` screenshot |
| Leaving a world (`setWorld`: `playRecord(null)`, `stop()`) | client | record played on -> stops | same | by reading |
| `pause()` / `resume()` (game menu: only the looping sources) | client | n/a -> loops hold still while a pausing screen is open | same | unit test of the mixer |

## Left (not ported, with the reason)

- Wither boss sounds (`mob.wither.idle / hurt / death`) and the fishing bobber's `random.splash`: the entities are not ported in `mc-core`.
- The sparks of a firework (`fireworksSpark`, `EmitterParticle`) are not drawn; only the starter's sounds are made. Rockets are not
  tracked in server games at all (the object is not drawn), so they are silent there.
- Server games: the dragon's wings, the nether portal's `portal.trigger` and its screen overlay.
- `Block.getMinY()` of the rain splash: the original reads the field the last `setBlockBounds` call left; here it is the block's own `minY`.
- The mixer is still not OpenAL (D177): linear distance gain, a stereo pan, no Doppler (the loops' velocity is not used).
- The vanilla quirk that closing the game menu with Escape does not `resume()` the loops is not copied (any unpause resumes).

## How to check

- `python -I tools/scripts/check_sounds.py --server rust|original --only own,cart`: a client walks to a fixed spot of the `mp_net` world and places a block, eats, opens a
  door, throws a snowball, shoots a bow and falls; its `[sound]` lines are printed. `own` on both servers gives the same names, volumes
  and order (the pitch is random; a packet's pitch is in 63rds).
- `MC_SOUND=null MC_SOUND_LOG=1 MC_SANDBOX_PLAY=sound:<place|step|ambient|fireworks>` (add `MC_SOUND_RAIN=1`, `MC_SOUND_CREATIVE=1`;
  `--open new:42 --screenshot x.png --frames N`, `pauseOnLostFocus:false` in `options.txt`) prints what the sandbox plays.
- `cargo test -p client --release -- sound game::audio particles::sound_tests fireworks overlay_tests`.
