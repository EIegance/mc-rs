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
