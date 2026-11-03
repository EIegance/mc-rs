# SPECTATOR: decisions of slice 1 (2026-11-03)

Design: docs/extensions/spectator.md. Setting `spectator_mode` (World Rules, NextWorld), default **on** in the game, the launcher and the
dedicated server (the core `Net` default is off, so the oracle and parity tests stay vanilla).

- Mode id 3 reuses the existing game-mode byte (login, respawn, game event 3) and `playerGameType`; no new packet. COMPAT bumped 9 -> 10
  because an older client would read 3 as survival and walk, visible and solid, in a server's spectator world.
- With the switch off the server clamps 3 to survival where it is read (login, level default, saved player, `gamemode=` property) and the
  commands refuse it with vanilla's own usage errors.
- Other spectators see a spectator as a normal player entity (the user said: translucent head or nothing, my call). Nothing special is drawn;
  a translucent render needs the entity renderer's alpha path, which is a slice-2 item.
- Interaction is refused by dropping the packets on the server (7, 14, 15, 18, 102, 107, 108, 130) and by not sending them from the client.
  An open container is not closed on the switch (the client cannot open one in the mode; a menu open before the switch can still be closed).
- Area queries leave a spectator out (`entities_in_box_of`), which is also why it is not hit by arrows or blasts and pushed by nothing.
  `World::has_spectator` scans `player_ids` per query (a handful of players); a sticky flag can replace it if profiling asks.
- Tab list: a custom payload `MCRS|Spec` to every player (vanilla clients ignore unknown channels, like `MCRS|Hook`), not a name prefix:
  PlayerInfo names are limited to 16 characters.
- Fly speed from the wheel is client-side only (the server's abilities packet resends 0.05 on a mode change); not persisted.
- Portals and fluids do nothing to a spectator (the `no_clip` move skips block collisions). Modern lets spectators use portals; not done.
- Not done here: spectate-an-entity, the teleport menu, translucency, mob-spawn exclusion (see the design doc).
