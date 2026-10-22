## D-pending: Piston-moved entities run vanilla's `Entity.move` tail (NP8 follow-up)

**What.** `MovingBlockEntity.moveEntities` -> `Entity.move(dx, dy, dz)` is one path for every kind (`pistons.rs`, `moving_move_entities`): the
entity runs the move its own tick runs and then what its tick does with what the move met (the `HazardOp`s in order, the fizz). No panic is left for
a kind a piston can reach: falling block, firework, arrow, thrown item, eye of ender, fireball / skull, bobber, primed TNT (the old fire / portal /
fizz panics), item, orb, minecart, boat, mobs, player. An ender crystal is moved too (cactus / fire: `crystal_take_damage`); its fizz and its end
portal stay panics (kept D: it is removed by any damage, so it never burns; it stands far from the exit portal).

- The tails were split out of the tick code, behaviour unchanged: `tnt_move_after`, `falling_move_after`, `firework_move_ops`; `entity_steps` /
  `move_entity_with_steps` = the walk step logic of `Entity.move` for `makesSteps()` kinds that have no move of their own (the bobber uses it too).
- `lastX` / `lastZ` of `Entity.onPortalCollision` (the facing) is where the entity's last tick began: `base.prev_x` / `prev_z` (items and orbs
  used their current position before).
- An end portal block touched while moved: `changeDimension(1)` at once; in the destination only the rest of that move runs
  (`EntityBase::move_only_tail`, set by `queue_end_portal_change` while `World::piston_moving_entity`; `end_portal_tail` skips the tick-rest of the
  kind). The old object is not removed by a tick of its own: it stays in the list of the world it left, flagged removed, at the End's place and in
  the End's state until that world's next pass (`transfer_to_end` writes it back), as the same Java object does.
- Found on the way: a falling block's `Entity.random` was never seeded (always seed 0): now `entity_randoms - 1` like TNT (its fizz is oracle-checked
  now; an anvil's wear draws from it too). `Explosion.damageEntities` is `if (dist <= 1.0)`: an entity at a NaN position takes nothing; the port had
  `dist > 1.0 -> skip`. (Found with a first draft of the scenario: an arrow made at rest exactly on the floor hits it at distance 0 and
  `x -= vx / |v| * 0.05` makes its position NaN in vanilla; it stays frozen there and a later blast met it. The scenarios now drop it from 0.3 above.)
- Vanilla facts the old comments had wrong: primed TNT is NOT fire-immune (`PrimedTntEntity` never sets `immuneToFire`): fire contact is
  `takeFireDamage` -> `markDamaged` and the fire timer; TNT has no base tick, so `inWater` stays false and only rain puts it out; a burning entity in
  water is put out by `baseTick`, so the fizz of a push needs rain (or a stale `inWater`) and an entity that did not fizz in its own move (the push comes in
  the same tick, after the entities): the oracle roofs the lane and pushes the entity out from under the roof.

**Evidence.** `oracle_pistfire` (ScenarioPistfire: sand and TNT into fire, sand / arrow / rocket into a cactus, burning sand / item / orb / TNT pushed
out from under a roof into rain: 4 fizzes from the entities' own Randoms), `oracle_pistportal` (ScenarioPistportal, ScenarioNether base: TNT, sand,
rocket, arrow, item, orb, burning TNT pushed into a nether portal block; rocket, item, orb change dimension), `oracle_pistend` (ScenarioPistend,
ScenarioDims base: item, orb, sand, TNT pushed into an end portal block): all identical. `pistons::tests`: the arms no oracle reaches (thrown item,
eye, bobber, fireballs, crystal) in a cactus, a nether portal block, an end portal block.

**Not covered by an oracle.** A thrown entity next to a moving block reaches `World.rayTrace` through it in its own tick (not ported), so the
`Thrown` / `EnderEye` / `Fireball` / `Bobber` arms rest on the unit tests and on sharing the macro and `entity_steps` with the covered kinds;
mobs / bats into an end portal block (queued at once like the others).

**Alternatives.** A copy of the tail per kind in the piston code (rejected: the tick code and the piston must not drift); keeping the panics for
the kinds that need a dropper or a bow to get there (rejected: reachable).
