## D-pending: NP1 block arms: reachability audit (no arm added)

**What.** Audit of the 20 live block-arm panics in the B3 batch (`docs/reports/np-triage.md`). 18 sites are reclassified D
(the panic stays, no probe case). 2 sites stay open and need real arms: drops.rs:187 and explosion.rs:941.
No Rust behaviour changed, so no probe, golden or test was added.

**Method.** Vanilla overriders from `reference/src/client/net/minecraft/block/*.java`: ids from the `new Class(id` registrations
in Block.java, with the method resolved up the `extends` chain (base `Block` = no override). Compared with the port's arm
heads (multi-line aware) and its NEIGHBOR_NOOP / PLACEABLE / REMOVABLE / DEFAULT_COLLISION / RAY_DEFAULT_SHAPE lists.

**D: unreachable from any placeable block or player.**
- block_logic.rs:93 canSurvive, :144 canBePlaced: every caller (feature.rs, hoppers.rs, liquid.rs PLANTS, random_ticks.rs,
  client_mobs/golems/world snow) passes a fixed id that has an arm.
- liquid.rs:176 neighborChanged: NEIGHBOR_NOOP (86 ids) plus the arms cover every registered id.
- world.rs:1865: REMOVABLE and PLACEABLE contain every registered id 0-173.
- entities.rs:890 falling landing: only FallingBlock ids (12, 13, 145) and the dragon egg (122) make falling entities.
- entities.rs:962 step sounds: every move_entity caller passes a literal `false` for makes_steps.
- entities.rs:1441 collision box: stairs, fences, panes, hopper, brewing stand, cauldron, head and end frame are dispatched
  before collision_box; the rest are arms or DEFAULT_COLLISION.
- mining.rs:305 tripwire without a player: player_mine_block has no callers.
- mining.rs:634, 685, 693, 708, 1336 (brewing stand, dispenser/dropper, hopper, beacon, command block over a block entity of
  another class): a state the world cannot hold (setBlock removes the entity). Not checked against vanilla's cast; kept.
- pistons.rs:142 doEvent: block events are added only by NoteBlock (25), pistons (29, 33), chests (54, 146), ender chest
  (130) and spawner (52, doEvent false); all have arms.
- pistons.rs:571 chunk block entity: BlockEntity::create covers every has_block_entity id; moving block 36 is excluded first.
- redstone.rs:232 signal: all 19 is_signal_source ids have arms.
- redstone_io.rs:29 use_block: only levers and buttons reach it from play (mining.rs:658); other ids are probe-only.
- liquid.rs:327 tick: every scheduled-tick producer (plates, buttons, command block, comparator, repeater, detector rail,
  dispenser, dragon egg, falling blocks, fire, liquids, redstone torch and lamp, tripwire and hook) is handled by tick_block
  or random_tick_block. Caveat: World.java / ServerWorld.java also schedule ticks; not checked per id.

**Open (real arms needed).**
- drops.rs:187: only id 36 (MovingBlock) has no drop arm. Vanilla MovingBlock.dropItems delegates to the moved block's
  dropItems through its block entity. Whether drop_items(36) is reachable (explosion or piston path) is not verified.
- explosion.rs:941 block_ray_hit: ids that are neither in RAY_DEFAULT_SHAPE, nor in the block_bounds insert list, nor
  covered by ray_extra_bounds were not enumerated. Needs a probe with an explosion over every placeable block id.

**Next.** A probe scenario (ScenarioNpblocks) for the two open sites, plus a check of World.java / ServerWorld.java
scheduling callers for tick_block.
