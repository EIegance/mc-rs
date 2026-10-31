# Hit-chip bounds (agent ae2917128fa42901a)

`ParticleManager.handleBlockMining` reads the block's bounds fields (`getMinX()`..`getMaxZ()`), i.e. what the `Block.rayTrace`
that found the block left. Rust: `World::hit_chip_bounds` (mc-core `world/explosion.rs`) re-runs the same per-block ray bounds
(`ray_bounds_opt`, shared with `block_ray_hit`) at the hit position.

- Stairs: `StairsBlock.rayTrace` loops stairType 0..7 with isCorner=true and never restores, so the chip box is octant 7
  (0.5..1 in every axis). Copied exactly (the chip hovers on the upper far corner whatever the stair's orientation).
- Doors, beds, vines, panes, fences, walls etc.: the box of their `updateShape` at the hit state (the world stores only the
  `RAY_STORED` ones between calls; for a chip it is the same value).
- Blocks without an `updateShape`/`rayTrace` override (cauldron, brewing stand, flower pot, lily pad, wire, repeaters, ...):
  the fields as they are: Block's full cube until a collision query ran, then what it left (`block_bounds`), as in Java. So a
  brewing stand or end portal frame hit before anything collided with one throws chips off a full cube (vanilla quirk, kept);
  after a collision query: 1/8 and 13/16 high (`resetShape`).
- A class whose ray shape is not ported (ray_extra_bounds is None) falls back to the kept bounds instead of panicking.
- The modern-trapdoors switch no longer matters: vanilla 1.6.4 already chips off the trapdoor's plate (the old
  `hit_state_bounds` gated it on the switch, wrongly).
- `addBlockDestroyEffects` (`handleBlockBreaking`) is a full 4x4x4 grid in Java: unchanged.
- Scenes (`make_scene`) still use `Game::bounds_of` (no ray trace there); not touched.
