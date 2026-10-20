## D-pending: NP11 - arrows and thrown entities through a piston's moving block (block 36)

**What.** The panic that NP11 names does not reproduce on current main: NP9's `moving_ray_bounds` already answers the ray trace through
block 36 (the `np8push` comment, "World.rayTrace through it is not ported", predates NP9). Probe `np11` (`ScenarioNp11`, suite
`worldnp11`, 265 ticks) shoots an arrow, a snowball and an egg along -z through eight pistons' moving blocks (moved: stone, cobblestone,
sand, wool, TNT, chest, pumpkin, glass) at six x offsets and tick offsets b-4..b+2. It found three divergences, all in the arrow /
moving-block path, all fixed:

1. `ArrowEntity.tick` first calls `Block.BY_ID[id].updateShape(world, blockX, blockY, blockZ)` on the arrow's own cell, then tests
   `getCollisionShape` for `contains`. The port called only `collision_shape`. Now `World::update_shape_at` (projectiles.rs
   `arrow_tick`): block 36 -> `moving_update_shape`; ids in `RAY_STORED` -> the block's `ray_bounds_for` stored in `block_bounds`.
2. Vanilla's `updateShape` writes the block's own shared fields (`MovingBlock.updateShape` calls the moved block's `updateShape`:
   `PistonHeadBlock` sets its facing plate, which stays). The port stored only a list of ids, without the piston head (34) and without
   the moved block. `RAY_STORED` now has 34, and `moving_ray_bounds` stores the moved block's bounds.
3. The consequence: `MovingBlockEntity.moveEntities` reads the head's fields through `MovingBlock.getCollisionShape` (max side pulled back
   by the progress, min side kept): with the plate the box is degenerate and an arrow next to the head is not pushed (golden: unchanged x).

**Why.** The golden decides: the arrow stuck in the stone at tick 67 is released when the cell turns into block 36 (tick 70) and is not
pushed; the port pushed it by 0.26 and then diverged. Each divergence was found from the first differing field of the first differing
tick (`DIFFERING tick 70 / 230`), with a temporary print of the arrow's state (removed).

**Alternatives.** Leave the shapes unstored and special-case the head in `moving_shape`: rejected, vanilla's fields are shared per block
and later reads (a plain head's collision, a ray trace) must see the same plate. Store every `updateShape` result: not done; the other
ids' fields are not read by any collision path the probes reach (kept to `RAY_STORED`, the list `block_ray_hit` already used).

**Evidence.** `worldnp11` captured on gcp, deterministic (sha256 63612d66dbd2e141...). `oracle_np11`: 265 ticks identical after the three
fixes (before: differs at tick 70). Stuck-then-released arrows, plate-degenerate pushes and flying projectiles through 36 are all in the
golden (`n11`, `arrowat`, `putlate`).

**Open.** `arrow_tick` -> `ray_trace_ext(.., true)` -> `collision_shape(36)` through a moved block with no collision box
(`collision_box` panic arm, entities.rs) is unreached: no moved block of the probe has a missing arm. The np8push comment is stale (its
golden is unchanged; not edited).
