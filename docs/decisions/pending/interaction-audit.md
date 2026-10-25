## D-pending: interaction audit (left/right clicks: held item x target x state, original client vs Rust client, packets and server state)

**Method.** `tools/scripts/check_interact_audit.py` (GPU job, PC) = the P8-6b harness (`check_p8_6b_useon.py`: both clients on their own integrated
server, same saved world, same scripted look/keys/buttons, one trace line per tick) over 430 cases (`tools/screens/interact_cases.py`, worlds
`interact` / `interact_creative` of `build_world.py`, one spot per case; append new cases at the END, spots are numbered by position). Added to the
P8-6b comparison: (1) the PACKETS the client sends (original: `SceneShot` `simpkt=1`; port: `MC_TRACE_PKT=1`), per tick group, movement packets and
the port's kick 255 left out, entity ids masked; (2) the integrated SERVER's state (`simsrv` / `MC_TRACE_SRV`: watched cells, inventory, food, new
entities); (3) sneaking, held use button, left button, container windows closed by escape, `simscreens=1`, `spawn=`.
Matrix: 50 empty-hand block uses, 17 + 9 + 6 placements, 69 floor/face placements, 103 tool/item-on-block, 31 dig, 83 + 19 right/left-click entity,
reach, creative/sneak variants.

**Fixed (each verified by the harness against the original):**
1. Client `Block.use` for the blocks with no `isMultiplayer` guard (wooden door, trap door, fence gate, button, repeater, comparator, cake, flower
   pot) runs before the packet (`World::client_block_use`; test `client_block_use.rs`).
2. The packet carries the stack AFTER the client's own `use` (flower pot plant, flint and steel on TNT: damage 1, block removed, the hand does not dip:
   `Hand::adopt_in_place`).
3. Brewing stand pick shape (`resetShape()`: the clickable stand is the 0.125 base plate; `renderer_shapes`).
4. `Minecraft.attackCooldown`: a left click that hits nothing (survival) blocks clicks and digging for 10 ticks (`dig_air_then_block`: identical).
5. Held left button no longer digs behind a mob; horse `interactMob` answer; no hand dip on tool wear in place.
6. `EmptyMapItem.startUsing` runs on the client's world (`World::client_use_empty_map`, no creative restore): the filled map is in the hand the tick of
   the click and the hand dips once, not twice (`tool_map_block`; test `client_use_empty_map.rs`).
7. Live worlds (`seed_unpinned`) start `entity_randoms` at a clock value. Before, every entity's `Random` was `new Random(counter)` (the oracle's
   numbering) in play too: the same cows walked the same way in every session, which is what made the `rent_*` cases miss their mob 15 runs in a row
   (`rent_cow_food` was NOT a load bug: the spot's cow had walked 6 blocks away by the first sample). Test `live_entity_randoms.rs`.

**Harness robustness (not bugs):** `--retries 3` (a case differs only when every run differs); the port's kick packet 255 ignored; state sequences are
compared after `settle` (a state of up to 2 ticks that is a flicker of, or a mix of, its neighbours is dropped: the original's own goldens show the
server echo flicker in some runs and not in others, e.g. `tool_bucket_lava` 3 captures, 3 shapes), lags -2..2 ticks, changes in the last tick ignored;
`drops` cases (dig_, lent_) tolerate a pickup at the end; `DRINK` cases leave out packets/hand (the repeated click after the server finishes the drink).
Known (not counted, reason in the case): `tool_pearl_block` (gaussian spread), `lent_cow_hold_fist` (the hit cow leaves the crosshair at tick 3 to 10 in
the original's own runs), the mount cases (`rent_pig_*saddle*`, `rent_horse_tame_hand`, `rent_minecart_*`, `rent_boat_*` hand/sneak/stick), the
water-flow-on-body bucket cases (wall, creative, nether).

**Leftovers (real, not done):** a riding client body runs no travel of its own (`tick_riding`): the original's `rideTick` ticks the body first, so
vy -0.0784 / onGround false (the port: 0 / true, the look packet's onGround flag differs); adventure mode on the client (`startMiningBlock` ignores
`canMineBlock`); `attackCooldown = 10000` while a screen is open; the port's tracker shows mobs after a far `/tp` (the original's does not); brewing
stand collision boxes; the integrated server's answers still come 0-2 ticks after the original's (accepted since P8-6b).
