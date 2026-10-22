## D-pending: Piston-moved entities run vanilla's `Entity.move` tail (NP8 follow-up)

**What.** `MovingBlockEntity.moveEntities` -> `Entity.move(dx, dy, dz)` is now one path for every kind (`pistons.rs`, `moving_move_entities`): the
entity runs the same move its own tick does and then what its tick does with what the move met (`HazardOp`s in order, the fizz). No panic is left for
the kinds a piston can reach: falling block, firework, arrow, thrown item (`Thrown`), eye of ender, fireball / skull, bobber, primed TNT (the old
"fire / lava / portal / fizz" panics), item, orb, minecart, boat, mobs, player. An ender crystal is moved too (cactus / fire: `crystal_take_damage`);
its fizz and its end portal stay panics (its Random is not kept; nothing reaches them).

- The tails were split out of the tick code, behaviour unchanged: `tnt_move_after`, `falling_move_after`, `firework_move_ops`; `entity_steps` /
  `move_entity_with_steps` (the walk step logic of `Entity.move` for `makesSteps()` kinds that have no move of their own; the bobber uses it too).
- `lastX` / `lastZ` of the nether portal's `Entity.onPortalCollision` (the facing) is where the entity's last tick began: `base.prev_x` / `prev_z`
  (the piston arms used the current position for items and orbs before).
- An end portal block touched while moved: `changeDimension(1)` at once, and in the destination only the rest of that move runs
  (`EntityBase::move_only_tail`, set by `queue_end_portal_change` while `World::piston_moving_entity`); `end_portal_tail` skips the tick-rest of the kind.
  A mob moved into an end portal block queues its transfer at once (it used to wait for its next tick).
- Vanilla facts the old comments had wrong: primed TNT is NOT fire-immune (`PrimedTntEntity` never sets `immuneToFire`): fire contact is
  `takeFireDamage` -> `markDamaged` and the fire timer; TNT has no base tick, so `inWater` stays false and only rain puts it out; a burning entity in
  water is put out by `baseTick` (`checkWaterCollisions` clears `onFireTimer`), so the fizz after a push is rain (or a stale `inWater`).

**Evidence.** `oracle_pistfire` (ScenarioPistfire): TNT into fire, sand / arrow / rocket into a cactus, burning TNT / sand / item / orb in rain.
`oracle_pistportal` (ScenarioPistportal): TNT, sand, rocket, arrow, item, orb and burning TNT pushed into a nether portal block, the ones with a base
tick change dimension. Not covered by an oracle: `Thrown` / `EnderEye` / `Fireball` / `Bobber` / `Crystal` arms and the end portal arms (a thrown
entity next to a moving block reaches `World.rayTrace` through it, which is not ported; the end portal needs the End).

**Alternatives.** Per-kind copies of the tail inside the piston code (rejected: the tick code and the piston must not drift); keeping the panics for the
unreachable kinds (rejected: they are reachable with a dropper, a dispenser or a bow).
