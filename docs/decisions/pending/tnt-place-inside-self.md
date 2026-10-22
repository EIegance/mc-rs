## D-pending: the client's `Block.use` guess answered true for TNT, flower pots and jukeboxes (blocks placeable inside yourself)

**What.** Playtest 2026-10-21: "you can place TNT blocks inside yourself". Vanilla's server accepts a block into the placer's own
box (`BlockItem.useOn` -> `canPlace(.., player, ..)` ignores the placer; verified by the P6 oracle `worldplaceinside`); the refusal is
the CLIENT's: `ClientPlayerInteractionManager.useBlock` calls the clicked block's `use`, and only when that answers false a held
`BlockItem` asks `onPlace` -> `canPlace(.., null, ..)` (the own box counts) before the click is sent.

**Cause.** `Game::block_has_use(id)` (the client's guess of `Block.use`) listed TNT (46) as always true. `TntBlock.use` is true only
with flint and steel in hand (otherwise `Block.use`, false). Pillaring up on TNT (clicking the TNT block under your feet with TNT)
skipped the `onPlace` precheck, sent the click, and the server accepted it into the own cell. Same class of error, fixed alike:
`FlowerPotBlock.use` (true only with a stack in hand, an empty pot and a plant: `flower_pot_metadata > 0`) and `JukeboxBlock.use`
(false for an empty jukebox). The other listed blocks answer true unconditionally on a client (checked against the reference:
containers, bed, anvil, beacon, note block, cauldron and fence return true on `isMultiplayer`; doors, trapdoors, gates, levers,
buttons, cake, repeater, comparator and dragon egg are always true).

**Fix.** `block_has_use(id, meta, held)` (crates/client/src/game.rs); `remote_use_item` passes the clicked block's metadata and the
held stack; `World::flower_pot_metadata` is now `pub`.

**Evidence.** Tests in `place_precheck` (aws, 29 passed): `only_flint_and_steel_makes_the_tnt_block_take_the_click`,
`tnt_is_not_placed_into_the_own_feet_cell_from_a_tnt_block_or_anywhere_else`,
`no_block_with_a_collision_box_is_sent_into_the_own_box_in_any_pose` (every placeable block x 8 cells x 5 poses: standing, jumping,
box edges at 0.3 from the cell border; never sent when the block's collision box meets the own box). Sneaking has the same box in
1.6.4 (only the eye drops), so it is no extra pose. The server stays vanilla (accepts), as the oracle shows.

**Not done.** A live comparison with the original client (TNT-on-TNT pillar) was not run (the PC is in use); a case for
`check_p8_6_inside.py` is the coordinator's to run.
