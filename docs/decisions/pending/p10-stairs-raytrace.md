## D-pending: the client aims at stairs with `StairsBlock.rayTrace` (slice P10)

**What.** The client's aim ray (`Game::raycast`) tested every selectable block against one box (`selection_box`), and for
stairs that box is the outline's full cube (`StairsBlock.getOutlineShape` = the base block's). So the missing step of a
stair (the quarter at the corner of two stairs, the upper half in front of a straight one) was solid for the crosshair.
Vanilla aims with `Block.rayTrace` of the stairs class: the eight octants are traced one by one, the two the stair does
not fill (`ROTATIONS[meta & 3 + 4 * upside-down]`) are dropped, the hit farthest from `to` wins; a miss lets
`World.rayTrace` go on to the next cell. The outline stays the full cube, so vanilla highlights the block behind.

**Port.** `mc_core::world::stairs_ray_shape(meta, x, y, z, from, to)` (the former body of `World::stairs_ray_hit`, minus
the side effect on the shared bounds, which stays in the world method) is public; `crates/client/src/game/stairs_aim.rs`
calls it from the aim for the ten stair blocks (53 67 108 109 114 128 134 135 136 156).

**Vanilla fact.** The ray trace of a stair never looks at its neighbours: an "outer corner" of two stairs is two
independent L shapes (the collision boxes and the model do join, `rayTrace` does not), so the hole is each stair's own
missing step. `oracle_shapes` (worldshapes.golden: stairs alone and beside every other stair, `World.rayTrace` bit for
bit) already pinned the server-side function; no new golden was needed.

**Evidence.** `stairs_aim::tests::stair_aim_matches_world_ray_trace`: 10 stair blocks x 8 metadata x 6 sides x 49 rays,
hit / miss, face and point bit-identical with `World::ray_trace` (more than 1000 hits and 1000 misses).
`missing_step_lets_the_ray_through`: hand-computed faces and heights.

**Alternatives.** A new Java probe for `collisionRayTrace`: not needed, the existing ShapeProbe covers exactly this.
A screen scene: needs an original-client screenshot to compare with; left.

**Not ported / open.** The client aim is still its own voxel walk (not `World.rayTrace`'s stepping) and the other
multi-box ray traces use `selection_box` only; ladders, trap doors etc. are unchanged.
