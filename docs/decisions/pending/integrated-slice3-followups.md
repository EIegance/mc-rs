## D-pending: Slice 1.3b - pvp and "no critical hits", dragon parts in water, create-world on the integrated server

**1. `pvp` 19.0 vs 17.0 and "no critical hits" (QUEUE P20).** The server is right; the scenario was wrong, and the missing crits were a
client display gap.
- `check_multiplayer_net.py --server original --only pvp` (Mojang's server, the base scenario) also ends at 19.0: the first punch knocks the
  victim out of the attacker's fixed crosshair, so the later punches miss (the old D2xx note called it "flaky"). It is not a regression of
  the port. `pvp` now walks up to the victim before each punch and checks a range (17.0 <= health < 20.0; the original gave 19.0, 18.0, 18.5
  across runs - a punch while the attacker steps off a ledge is critical).
- New exact checks, identical on `rust`, `original` and `integrated`: `pvpcrit` (two players: a punch on the way down takes 1.5 half hearts,
  victim 18.5) and `critcow` (one player, the integrated server's case: a cow's 10 hp -> 8.5). So `PlayerEntity.attack`'s critical
  (fallDistance > 0, not on the ground ...), the fall distance kept from the client's packets (`handleFall`) and the x1.5 are right.
- What the playtest missed is the sparks: the server sends `EntityAnimationPacket` 6 / 7 (`ServerPlayerEntity.addCritParticles`) to the
  attacker and the trackers, and `handleEntityAnimation` makes an `EmitterParticle`. The Rust client ignored 6 / 7. Ported:
  `particles::kinds::Kind::Emitter` (16 tries of a point in the unit sphere per tick, 3 ticks, the constructor ticks once, "crit" / "magicCrit"),
  `ParticleManager::add_emitter`, `emit_boxes` (the server's entities and the local body, filled before each tick), `Event::Emitter`.
  A local `attack` on a multiplayer world makes no sparks (the entity's `takeDamage` is false on a client), so there is no local copy.

**2. `remote_dragon`: "a dragon part in water is not ported".** `EnderDragonEntity.mobTick` ticks its seven `EnderDragonPart`s (plain
entities); `Entity.baseTick` -> `checkWaterCollisions`: the water's current pushes the part (`velocity`), a part that enters water after its
`firstTick` splashes (`liquid.splash`, volume from that velocity, pitch from the part's own Random, then 3+2 floats per particle), `inWater`
is kept, a burning part is put out. `check_water_collisions(e, in_water, random, sends_sounds)` now serves living entities and parts;
`DragonPart` gained `velocity`, `in_water`, `first_tick` and its own `Random` (seed = the dragon's + 1 .. + 7, as `Entity.<init>` takes the
oracle's counter: `DragonState::new_seeded`). Oracle: `worlddragonwater` (`ScenarioDragonwater`: a 16x19x16 pool of water in the End, the
dragon put into it every 18 ticks; the head and body also destroy the water; at tick 8 a block of water at the origin and at tick 10 a second
dragon whose parts tick there first, in water: no splash on a part's first tick): `oracle_dragonwater` 200 ticks identical, wings splash.
That second dragon flies from its own target (0/0: a NaN velocity), which showed a missing `World.tickEntity` step: a NaN or infinite yaw / pitch of
a mob goes back to its last one (positions and the arrow / thrown / bobber angles were done); now for `PathMob` and `Bat`.

**3. Create world with `--integrated`.** The client's `StartWorld(Create)` went to a "not ported" screen. Now `world_load::start_create_only`
runs the sandbox's `create` (the terrain of the spawn area, regions, `level.dat` with game mode, hardcore, cheats and structures flags; a
structure that panics falls back to no structures; flat shows its message) on the loading thread, drops the generated world, and
`start_integrated` opens the folder like any save. The spawn area is generated twice (create, then the host's load): accepted for a client-side
change; a later slice can give `HostConfig` hardcore / allow_commands and drop the first pass (host.rs was off limits). Still "not ported"
(unchanged from the sandbox): bonus chest (a note on stderr), superflat.
Live check: `mc-client --integrated --open new:42` creates "Preview 42", the server loads it, the player joins at the spawn.
