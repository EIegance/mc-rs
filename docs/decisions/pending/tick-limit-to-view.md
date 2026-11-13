# tick-limit-to-view (parity-read-weather-ticks P1, 2026-11-13)

`Host::open` always limited random ticks, the thunder / snow / ice rolls and the spawner to the chunks the players hold (`World::held_view`,
decided in `unloaded-chunk-fixes.md` item 2) with no setting. Now the registry row `tick_limit_to_view` (Gameplay, World > Simulation, "Tick
Only Held Chunks"), `server.properties` `tick-limit-to-view`, single-player switch `.integrated("tick-limit-to-view")`, applied NextWorld.

- ON (the DEFAULT, for the dedicated server and single player): the behaviour before the setting, `held_view = Some(view)`.
- OFF: `held_view = None`, the radii are vanilla's `simulation-distance` (7; the spawner 8) whatever the view distance. With `view-distance`
  3..6 the ticked ring then reaches chunks no player holds: `getChunkAt` generates them and they stay loaded (the reason for the limit).
- Single player is unaffected at the default view 10 (>= 8); the key is read only when the file has it and is never written back.
- `Server::set_tick_limit_to_view(on)` can be flipped while the world runs (tests do); the setting itself is NextWorld (read at `Host::open`).
- No packet or world format change: `mc_update::COMPAT` not bumped.

## Question for the user (not decided)

Which default? ON keeps small-view servers cheap (49 chunks ticked at view 3) but lightning is about 4.6x rarer and snow / ice only form in held
chunks (a long snowfall leaves chunks just past the view bare). OFF is vanilla 1.6.4 ticking, but a view-distance 3..6 server then generates and
keeps up to 225 chunks per player loaded. The user decides; the default stays ON until then.
