## D-pending: Sound source audit (who hears which sound in 1.6.4, against the Rust client + server)

**Method.** All ~290 sound sites of the reference (`playSound`, `doEvent`, `soundEngine.*`, `playRecordMusic`) were listed and grouped by the
channel that reaches a client. The rule of 1.6.4: `WorldRenderer.playSound(...)` (both overloads) is EMPTY, so `World.playSound(entity|x,y,z|player ...)`
(the 6-argument and Entity forms) is silent on a client; the server turns it into packet 62 (`ServerWorldEventListener`: everyone within 16 x max(1, volume),
the `PlayerEntity` form excludes that player). `World.doEvent` is packet 61 (within 64, the form with a player excludes him). A client therefore plays only:
packet 62 / 61 / 71..., the 7-argument `ClientWorld.playSound`, `InputClientPlayerEntity.playSound` (everything the LOCAL player does to itself) and
direct `soundEngine.play`. Earlier audits: D213 (docs/SOUNDS.md), S2 (client-silent sounds), P7-5 (place twice, mining hits, own tool break), P7-3 (bites), P23.
This audit re-derived the table below from the reference, then looked for client-run code (prediction, client ticks) that makes or loses a sound.

| Sound | Vanilla source: who hears | Ours | Gap | Impact |
|---|---|---|---|---|
| Block placing (BlockItem, slab, snow, placeable, hoe, bucket fizz) | 6-arg `playSound`: client silent; server packet 62 to ALL in range incl. the placer | server packet; `client_item_use_on` drops the client's `Sound`s | none (P7-5a) | - |
| Lever / button / plate / tripwire / repeater / comparator click, note block, piston, chest + ender chest lid, TNT / creeper / cart fuse, explosion, fire.ignite, lava / torch fizz, dispenser | 6-arg or Entity form: server 62 to all in range; client tick of the same code silent | server; client tick paths gated (`is_multiplayer`, `quiet_neighbors`, `remote_mob_move`) | none; oracle_* identical | - |
| Item in lava (`random.fizz` 0.4), burning item put out by water (`random.fizz` 0.7) | `Entity.playSound`: server 62; client tick of the item silent | server ok; the CLIENT's tick of every item (told by the server, and its own drops) pushed the fizz into `heard`, so it played locally on top of the packet | **fixed** (`drop_sounds_since` in `client_item_tick`, `client_tick_own_items`) | double fizz, items in lava |
| Burning entity pushed by a moving piston block into water (fizz) | `Entity.playSound`, silent on a client | unguarded macro on the client's moving-block tick | **fixed** (`quiet_neighbors` gate) | rare double |
| Own tool break (`random.break` 0.8), by mining | `onBrokenItem` -> `InputClientPlayerEntity.playSound`: local; server sends it to the OTHERS | local (P7-5c) | none | - |
| Own tool break by flint and steel (`useOn` damages on the client too) | local, same | `client_item_use_on` dropped every `Sound` incl. the break | **fixed** (keeps `random.break`) | flint and steel never heard breaking |
| Own flint and steel on a TNT block (`TntBlock.use`: remove block + wear 1 on the client) | local break | not predicted at all (block stayed, no wear) | **fixed** (`right_click_block`) | TNT stayed until the server's update; no break sound |
| Own bow breaks on release (`BowItem.stopUsing` runs on the client via `stopUsingHand`) | local break; arrow entity and shot sound silent / server-only | release only sent the packet; no local wear, no arrow taken | **fixed** (`player_client_stop_using_item`, `bow_stop_using` client-aware) | bow break and the arrow count lagged the server |
| Own sword / tool break by hitting a mob, shears on a sheep | local (client runs `attack` / `interact`) | done in 15aae654 (predict.rs) by another slice | none | - |
| Eating / drinking bites (`random.eat` / `random.drink`) | local for the eater (every 4th tick from 25, status 9 finish); server to the others | local + server except eater (P7-3) | none | - |
| Burp, level-up, arrow hit sounds, bow / throw shot (Entity form) | server 62 to ALL incl. the actor | server | none | - |
| Own steps, swim, splash, fizz-on-water, fall (`damage.fall*` + landing step), hurt / death (`damage.hit` by status 2 / 3) | local (`InputClientPlayerEntity.playSound`); server to the others | local via `sends_sounds` + `client_player.rs` | none | - |
| Mob steps / ambient / hurt / death / attack / splash / fall (all kinds) | Entity form: server 62; client tick + statuses silent | server; client `remote_mob_move` gate | none; **new test runs all 28 mob kinds dry, wet, in lava, through statuses 0-24** | regression net |
| Arrow hit (`random.bowhit`), arrow pickup pop | server 62; client arrow tick silent | gated | none; new test: client arrow into wall and mob is silent | regression net |
| Door / trapdoor / fence gate (event 1003) | `doEvent(player, ...)`: the actor's client plays its own prediction, server sends to the others | prediction in `remote_use_item` (64 / 96 / 107), server except actor | none | - |
| World events 1000-1022, 2001, 2002, 1013 / 1018 | packet 61 -> `WorldRenderer.doEvent` (7-arg / direct) | `audio.rs::play_event` | none (formulas checked line by line, incl. the `Math.random() < 0.5` open / close coin) | - |
| Own block break 2001 | `finishMiningBlock` -> `doEvent(2001)` local; server excludes the actor | `Interaction::finish` | none | - |
| Mining hit (`(vol + 1) / 8`, pitch x 0.5 every 4th dig tick) | direct `soundEngine.play`, no distance check | `Interaction::tick` | none (P7-5b) | - |
| `portal.trigger`, GUI click (`Screen.mouseClicked`, `StatsScreen`, beacon / trade / book buttons) | direct `soundEngine.play` GUI form (x 0.25) | `play_gui`; every screen shares `Base::clicked` | none | - |
| Random display ticks: fire, flowing water, lava, lavapop, portal | `ClientWorld.playSound` 7-arg | `particles/display.rs`, draw order checked | none | - |
| Rain (`ambient.weather.rain`) | `GameRenderer.tickRain` 7-arg | `particles/rain.rs`, checked | none (minY deviation already noted) | - |
| Fireworks blast / large / twinkle, near / far, `ignoreDistance` | `FireworksParticles.Starter` 7-arg | `particles/fireworks.rs` + status 17 (144edcd8) | none | - |
| Zombie cure (status 16), dragon wings, `random.successful_hit` (game event 6) | 7-arg, client only | `net_client/mod.rs`, `client_mobs.rs`, `remote.rs` | none | - |
| Lightning thunder + explode | 6-arg in the bolt's tick: server 62 only | client bolt gated | none | - |
| Cave ambience | `!isMultiplayer` tick: server 62 | not run on the client | none | - |
| Minecart rolling loops, music (`tickMusic`), records, pause / resume | `MinecartSoundInstance`, `SoundEngine` | `sound.rs`, D177 | none | - |
| Item / XP pickup pop / orb (`handleEntityPickup`) | `playSound((Entity) ...)` silent on the client; server 62 | silenced, draws kept (S2) | none | - |

**Evidence.** New tests: `client_use_on::a_flint_and_steel_that_breaks_on_the_click_is_heard_by_its_own_player`,
`client_use_on::a_bow_released_on_the_client_wears_takes_an_arrow_and_a_broken_one_is_heard`,
`client_world_guards::an_item_ticked_by_a_client_is_silent_in_lava_and_when_put_out_by_water`,
`remote::flint_and_steel_on_tnt_wears_and_a_broken_one_is_heard_locally`,
`client_sound_tests::every_client_mob_is_silent_dry_wet_and_through_every_status`, `::a_client_arrow_that_hits_a_wall_or_a_mob_is_silent`.

**Left (not done).** The client does not run `Block.use` side effects other than doors / TNT (a lever's click etc. are the server's anyway). A stack
changed by the server mid-draw makes the client bow release a different item than vanilla's held reference (we test the slot's id is a bow).
Stats increments of the client-side wear (`ITEMS_USED` etc.) are not counted locally. No side-by-side session with the original client was run:
all rows are by reading the reference plus the tests above.
