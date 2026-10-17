## D-pending: experience bottle impact matches the original tick for tick; late client orbs are a client cause

**What.** Playtest report: XP orbs from a thrown bottle o' enchanting appear later than in vanilla. The server side was
checked against the original with a new probe (`ScenarioXpbottle`, variant `xpbottle`, suite `worldxpbottle`, test
`oracle_xpbottle`): four bottles thrown by one player (feet, shallow, steep, backwards) onto a stone field, 200 ticks.
Every packet of the connection, the entity states (`estate`, `enbt`) and the player state match the golden. In the
golden a bottle thrown at tick 12 lands at tick 15: world event 2002 (packet 61), the orbs (packet 26) and then the
destroy (29) go out in the same tick as the impact, as vanilla `ExperienceBottleEntity.onCollision` does. No server
change was needed.

**Cause (client, not fixed here).** The client does not run `ExperienceOrbEntity.tick` for remote orbs.
`crates/client/src/net_client/entities.rs` `tick_body` has branches for mobs, bats, minecarts, boats and players only;
`simulated()` lists projectiles and not orbs. An orb spawned by packet 26 therefore stays where it appeared until the
server's movement packets arrive. The golden shows the server sends velocity updates (28) for the orbs every few ticks
and relative moves (31, 34) only at sync points (ticks 30, 52, 53, 70, 72, 75, ...), so between syncs the client orb
is frozen, then jumps. Vanilla moves it every tick (velocity, gravity 0.03, drag, ground bounce, pull to the nearest
player within 8).

**Why not fixed now.** `orb_tick` (`crates/mc-core/src/world/orbs.rs`) is the server tick: it also queues entity
sounds (`entity_notify`), dimension changes and the nearest-player search over the server's player map. A client
variant needs the client's player set and the client's sound path, and no client golden exists for it yet.

**Alternatives.** (a) Call `orb_tick` from `tick_body` for `Entity::XpOrb` as the client does for projectiles: rejected
for now, it would run server-only effects on the client. (b) Interpolate orb positions from packets 31/34 only: rejected,
it leaves the orb still between syncs, which is the bug.

**Evidence.** `oracle_xpbottle`: all ticks and packets identical (test output below); golden deterministic after seeding
`Math.random` (4242), the entity Random counter and `Item.random` (384), as `ServerProbe.resetEntityRandoms` does.
Orbs draw `Math.random` in `ExperienceOrbEntity`'s constructor, so an unseeded probe is not repeatable.

**Next.** Port a client-side orb tick (vanilla `ExperienceOrbEntity.tick` on the client world, with the pickup done by
`pickup.rs`), and a client unit test: a remote orb spawned by packet 26 moves on the next client tick with the same
velocities as the server orb in the golden.

## Client tick (landed)

**What.** A remote orb (packet 26) now runs `ExperienceOrbEntity.tick` on the client. `Entities::tick_body` has an `Entity::XpOrb`
branch calling `World::client_orb_tick` (mc-core `orbs.rs`). `orb_tick` became `orb_tick_in(o, players)`: the server passes `None`
(entity-map lookups, eye height 1.62, byte-identical: `oracle_xpbottle` and the full mc-core / mc-server run pass), the client passes the
client's players (`OrbPlayer { id, pos, eye }`: the local player first, then the table's players).

**Vanilla facts used.** `ExperienceOrbEntity.tick` has no `isMultiplayer` branch, so everything runs on the client: lava bounce and its
Random draws, `pushAwayFrom`, the 20-tick target search (`lastTargetUpdateTick < renderTicks - 20 + networkId % 100`), the pull, the
ground friction and bounce, and the 6000-tick `remove()` (the table drops the orb). Only `onPlayerCollision` (pickup) is
`!isMultiplayer`; `pickup.rs` stays the server's. The pull aims at `igniter.y + getEyeHeight()`: 0.12 for the local player
(`PlayerEntity`), 1.82 for a `RemoteClientPlayerEntity`, 1.62 for the `ServerPlayerEntity` (new field `XpOrbEntity.igniter_eye` keeps the
value for an igniter that left). The fizz sounds go to `remote_sounds` (the client plays them itself) instead of the server's events.
Skipped as server-only: `Entity.changeDimension` (nether portal step via `portal_resume`, end portal touch ignored under
`remote_mob_move`), plates / tripwires / buttons (`remote_mob_move`).

**Packets.** 28 sets the velocity directly (`Entity.lerpVelocity`), 31/34 set the place at once (`Entity.lerpPositionAndAngles`: no
easing for an orb) and leave the velocity: both already did, now checked by a test. The spawn does what the 5-argument constructor
does: an own `Random`, `networkId = packet.id`, a yaw and a velocity from `Math.random` (the client's own draws, not reproducible; the
server's packet 28 sets them right). A rebuild (data packet) keeps the whole orb.

**Evidence.** 8 client tests `a_remote_orb_*` / `a_spawned_orb_*` (gravity+drag exact, 31/28 handling, pull to the local and a remote
player with the 0.12 / 1.82 eyes, the 8-block boundary, the search schedule for network id 7 = tick 15, ground friction, lava with a
seeded Random, age 6000). Run on GCP: client + mc-core + mc-server 932 passed incl. `oracle_xpbottle`.

**Not done.** No client golden (the server orb positions between syncs equal the client tick by construction: same function). The
players' order is the table's id order, not arrival order (only matters for exactly equal distances).
