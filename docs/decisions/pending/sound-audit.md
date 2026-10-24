## D-pending: Sound audit (every sound the client asks for and the server sends, original against port, tick for tick)

**What.** The earlier sound audits (D213, S2, P7-3/5, `sound-source-audit.md`) were read-the-reference audits. This one is a differential one: the ORIGINAL client
and the port run the same scripted scenes in the same saved world, each on its own integrated server, and every call that reaches the sound engine is
logged on both sides and diffed. Harness: `tools/scripts/check_sound_audit.py` (GPU job, the PC; the MVAUDIT harness underneath, `check_move_audit.py`).

- Original: `tools/screens/SoundLog.java` replaces `Minecraft.soundEngine` with a subclass that prints `SND jt k n name x y z vol pitch` for the three `play`
  forms, `playRecord`, `playLater` and the delayed events when due, BEFORE any filter (volume, sound existing, slider). `n=1` when `ClientNetworkHandler` is on
  the stack (a packet handler asked), else 0 (the client's own code). `SceneShot.java` gets `sndlog=1`, `simslot=`, `sndev=` (a packet 61 handed to
  `WorldRenderer.doEvent` / `doGlobalEvent` with the world Random seeded) and a `dig=` field (the interaction manager's mining state) in the `SIM` line.
- Port: `SoundEngine::trace` prints the same fields as `[snd]` (`MC_SOUND_TRACE` / `MC_TRACE_P86`); `Game::tick` counts ticks (`trace_tick`, stamped like
  `ticksInWorld`); the `act:` script step takes `slot=N` and `ev=TYPE,X,Y,Z,DATA,GLOBAL,SEED[;...]` fields (a step of its own costs a tick) and `lmb=` is the
  CURRENT tick's flags. The right button is read at the end of the port's tick, the original reads it at the start of the next: sounds it makes carry `b=1`.
- World: `soundcourse` (`tools/screens/sound_course.py`, 6 arenas: floor mosaic, 9 x 9 rows of every floor material, pillars 1..20 high, three rings of 16
  materials for digging, three rings of 12 + 4 interactive blocks, a lone nether portal). Nothing in it changes by itself (no random-tick block).
- Local sounds (`n=0`) are compared per tick in order (name, place, volume, pitch); sounds that came from packets (`n=1`) over the whole case, in order for
  the interactive families, as a set for walking (the integrated server's thread picks the tick a plate lets go in). Pitches that are drawn from an unseeded
  Random are compared by the formula's range (`PITCH_RANGES`); events are compared exactly (seeded). Not compared: random display ticks (lava, water, fire,
  portal, rain: a roll of the unseeded world Random), item / orb pickups (where the drop lay), `random.fizz` in the lava arenas.

**Scenarios x result** (final run: `SNDAUDIT: 46 cases identical (1442 local sounds tick for tick, 133 packet sounds)`).

| Scenario (cases) | Sounds | Result |
|---|---|---|
| Walking, sprinting, sneaking, strafing, jumping on 45 floor materials, snow layers, carpets, slabs, stairs, rails, plates (walk x 3 arenas x 3 seeds, creative + survival) | `step.*` by material (volume, pitch 1 / 1.5 / ...), the step distance, the landing step, fall sounds by height (`damage.fallsmall` / `fallbig`), the hurt sound of the fall (status, `n=1`) | identical |
| Movement arenas (ladders, water, lava, ice / soul sand / webs, shapes; 5 x 3) | swimming, splashing (the pitch range), wading, lava | identical (lava pops: random display) |
| Digging, creative (3 rings x 16 blocks) | break sound (2001, local) per material, volume / pitch | identical |
| Digging, survival, right tool per material (3 x 800 ticks) | hit sound every 4th tick (`(vol + 1) / 8`, pitch x 0.5), break, tool wear | identical after fix 1 |
| Placing (9 block kinds x 2) | server packet 62, the placer included (`dig.*` / `step.*` place sounds) | identical |
| Door, open door, trapdoor, gate, buttons, lever, note blocks (harp, snare, hat, bass drum, bass), repeater, cake, jukebox with a disc (3 rings, 2 clicks each) | local door prediction (1003), packets: clicks, notes, record | identical (the door's open / close coin is `Math.random`) |
| World events 1000-1022, 2001, 2002, 2004, 2005, global 1013 / 1018, ranges 15 / 16 / 17 / 100 / 159 / 161 (injected, seeded) | names, volumes, places, pitch formulas | identical after fix 3 (2002's pitch: range, see Left) |
| Eating, drinking (always-edible items), throwing, a bow, flint and steel | bites, finish, burp, shots, ignite | identical after fix 2 |
| Nether portal block (in, stand 40 ticks, out and in again) | `portal.trigger` on the first tick of each stay | identical |
| Server: donkey, mule, zombie horse, skeleton horse hurt / killed, ghast hurt / killed, wet wolf, tame ocelot in love, chicken egg due, observer player (`oracle_sndmisc`, golden `worldsndmisc`) | `mob.horse.*` by type, `mob.ghast.scream`, `mob.wolf.shake`, `mob.cat.purr`, `mob.chicken.plop` | identical (new golden, 300 ticks) |
| Packet-62 names no earlier oracle reached (scan of every golden, both players: 148 names) | cat.purr, chicken.plop, ghast.scream, horse donkey.angry / skeleton hit + death / soft / zombie death, wolf.shake, silverfish.step, `note.snare` | all but `donkey.angry`, `horse.soft` and `silverfish.step` now seen; `silverfish.step` is dead code (`makesSteps()` is false), the other two need a rearing / soft-floor horse (leftover) |

**Fixes** (each with a test).
1. The dig's hit sound was queued and played with the frame's `flush_breaks`, after the break sound of the same `tickBlockMining` call; vanilla plays hit
   then break inside the call. Now played at once (`net_client/interaction.rs`; test `the_hit_sound_comes_before_the_break_sound_of_the_same_tick`). It also
   no longer slips over a tick boundary when the frame comes late.
2. The sounds of the own player's statuses (2 / 3 hurt and death, 9 the finish of a meal or a drink) are asked for inside `ClientNetworkHandler` in the
   original, at the network step of the tick; the port left them in `world.heard` for `audio_tick` (end of the tick). Played at the status now (`remote.rs`).
3. `WorldRenderer.doEvent` 1004 (fizz) and 1020-1022 (anvil) add `0.5F` to the int in FLOAT arithmetic; the port added in double, so past 2^24 the half block
   was kept (`audio.rs`, test `the_fizz_and_anvil_events_add_their_half_block_in_float`).

**Findings that are not bugs** (so the next audit does not chase them): a pressure plate, an ice block next to a light source, a sapling, a TNT block next to a
redstone block, a drop picked up into the empty selected slot (restarts the dig: `miningTool` changes), a hatching egg, a thrown bottle's landing all depend on
unseeded Randoms or on the server thread's phase; chests, anvils and fences share ONE bounds object per block id in vanilla (`updateShape` of whatever was
drawn last decides the collision box), so a double chest / two anvils in a movement course are a coin toss in the original (the course avoids them).

**Left.**
- Event 2002 (potion): vanilla draws the pitch from `world.random` after the 8 + 100 particle draws of the same event; the port's particles use their own
  Random, so the pitch is a different draw (range-checked only; invisible, the stream is unseeded).
- Door events draw the open / close coin from the same Random as the pitch (`Math.random()` is a separate stream in the original); invisible.
- Not covered by the harness: rain (`ambient.weather.rain`) and the random displays (formulas read against the reference line by line, again this audit),
  minecart loops (`SoundLog` does not model `isPlaying`), music and records' streaming, GUI clicks (every screen shares `Base::clicked` = `Screen.mouseClicked`;
  read), the chest / ender chest lids (server packets, 41 in the goldens), brewing / furnace / enchanting (no sounds in 1.6.4).
- `mob.horse.donkey.angry`, `mob.horse.soft`: no scenario rears a donkey or walks a horse on its soft floor yet.
- The harness compares sounds only up to the first tick the bodies differ at (reported as `BODY differs`); none did in the final run.

**Run it.** `python -I tools/scripts/check_sound_audit.py [--family walk,walk_survival,move,mine_creative,mine_survival,events,use,place,useitem,portal] [--seeds 3 --ticks 500] [-j 3]`
(the PC; ~1 h for everything, goldens in `oracle/golden-overlay/screens/sn_<case>/`). `python -I tools/scripts/remote.py capture worldsndmisc --vm oracle` +
`remote.py test --vm oracle -- --profile release -k oracle_sndmisc` for the server scenario.
