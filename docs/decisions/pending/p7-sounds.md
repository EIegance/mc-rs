## D-pending: P7-2 click-free voice stops, P7-3 bites heard twice

**P7-3 (eating / drinking heard several times at once).** Cause: the client ticked the item in use twice. `walk.tick` ->
`World::player_tick_first` already runs `PlayerEntity.tick`'s item part for the body (it has `item_in_use` from
`sync_use_to_body`: bite sounds every 4th tick from timer 25, `--timer`, and the finish at 0), and `remote.rs` then called
`player_client_use_tick` on top with its own timer copy: every bite sound twice, and at timer 0 the body also ran
`finishUsingItem` on the client (the real food / burp code, which vanilla's `--itemUseTimer == 0 && !world.isMultiplayer`
forbids). Fix: `player_tick_first` finishes only `!is_multiplayer` (as vanilla); `player_client_use_tick` is removed and
`remote.rs` reads the timer back from the body into `use_state`. The server side was already vanilla: `EntityEvent::Sound` of
`random.eat` / `random.drink` carries `except: Some(eater)` (`PlayerEntity.playSound` -> `World.playSound(PlayerEntity, ...)`),
the burp is `World.playSound((Entity)player, ...)` to everyone. `FoodItem.finishUsing` on the client plays nothing
(`WorldRenderer.playSound` is empty), so the burp is heard once (packet 62) and the last bites once (status 9).
Evidence: `oracle_eat` (both connections identical to the original's) now also asserts the packet-62 stream: the eater gets the
burp only, the onlooker the bites and the burp. `bow` / `fishing rod` / thrown items use `playSoundAtEntity(Entity)` (to all, the
shooter included, as in the existing oracle suites); not changed.

**P7-2 (pop when a sound is cut off).** `Mixer::fill` removed voices with `retain` (a cut mid-waveform) and applied gain
changes as steps (the cart's volume per tick, a source moving, the attenuation). Now every voice slews its left / right gain
toward the target by at most 1 per `RAMP_SECONDS` (20 ms); stopping (`stop_loop`, `stop(kind)`, a loop replaced under the same
key) sets the target to 0 and the voice is removed when silent; a stopping voice is "not playing" for the engine at once. A new
voice starts at its target (no fade-in: a short sound keeps its attack). Alternative: ramp only the stop; rejected because the
per-tick `set_loop_gain` 0.7 -> 0 is a step as well. OpenAL has no smoothing, so this is a deliberate non-vanilla refinement of
the output stage only (what is played, when, at what pitch and volume is unchanged). `reload` and `pause_loops` are unchanged
(clear / hold).
Evidence: mixer unit tests (no step above the waveform's own at the stop, monotone fall of a constant level to exactly 0, voice
removed, ramped 0.7 <-> 0, `stop(Record)` fades).

Mutants (30, oracle VM): 13 killed first run; a second test (loops addressed by key) killed the real survivors (replace-by-key, sfx count, gain / position of other keys). Left, explained: the other survivors mutate test literals (frames mixed, `<` to `<=`, 1.01 to 1.02, a pitch) or are equivalent; `loop_playing(3)` to `(4)` is a test-key edit (the removal of `!v.stopping` there is killed separately). `remote.rs` use_state read-back (deleting it freezes the eating timer at 32): only the running game loop reaches it (no headless harness for `Game::remote_tick`); the walk-tick tests cover the body side. Check in a playtest: eat bread, one bite sound every 4th tick.
