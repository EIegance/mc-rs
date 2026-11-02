## D-pending: a traveller is misplaced for the players watching it arrive (vanilla 1.6.4, kept)

**What.** User playtest (multiplayer): after a player goes through a portal, the OTHER players in the destination dimension see it invisible
or tens of blocks inside the ground (or in the air) for about 30-40 seconds. Probe `dimwatch` (ScenarioDimwatch, suite `worlddimwatch`):
p3 stands in the Nether, p1 follows through a nether portal, p3 watches for 900 ticks. The ORIGINAL 1.6.4 server does exactly this:
- `PlayerManager.changeDimension` adds the player to the destination (`spawnEntity` -> `TrackedEntity` created, `updatePlayers` sends the
  spawn packet 20) at the position BEFORE the portal forcer runs: the old x/8 (or x*8), z/8 and the OLD y (80 in the capture), then the forcer
  moves it to the portal (y 60.5).
- The first `TrackedEntity.tick` has `ticks == 0`, and `if (this.ticks > 0 || entity instanceof ArrowEntity)` skips the position packet; but
  `moved` is true, so `lastX/Y/Z` are set to the new position. Later moves are relative to it, so the watcher keeps the wrong spawn position.
- The next absolute packet is the forced teleport when `ticksWithoutVehicle > 400` (counted once per two ticks, players): tick 27 (arrival)
  -> tick 824 in the capture (about 40 s), packet 34 (EntityTeleport).
The Rust port is identical: `oracle_dimwatch` compares every packet of both connections over 900 ticks (1728 packets, identical).

**Why not fixed in the parity lane.** The oracle shows the original has the bug; vanilla behaviour stays as the base layer.

**Proposed extension (needs a setting, the user decides the default).** "Tracker first-tick sync": in `tracker_tick` (crates/mc-server/src/tracker.rs,
the `ticks > 0 || is_arrow` guard) also send the EntityTeleport when `ticks == 0` and the encoded position differs from the one the add
packet carried, or set `ticks_without_vehicle = 401` for a player's entry in `change_dimension` so the second evaluation teleports. Covers
mobs/items moved by a portal in the same tick too. The viewing client needs no change (it handles packet 34 already).

**Evidence.** golden `worlddimwatch.golden` (azure overlay); spawn `y = 0x0a00/32 = 80` vs the player at 60.5; `p3 824 34` (teleport).
