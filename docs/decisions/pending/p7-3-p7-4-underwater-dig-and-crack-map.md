## D-pending: P7-3 client dig speed under water + P7-4 crack map (packet 55)

**What.** (1) The client's mining prediction (`Interaction`, multiplayer) now uses `World::client_player_mining_speed`, which tests
`isSubmergedIn(WATER)` at the client body's `y + 0.12` (PlayerEntity.getEyeHeight() = 0.12F, the client's `y` is the eyes). The shared
`player_mining_speed` (server player: `y` at the feet, getEyeHeight() 1.62F) is unchanged. (2) `net_client/mining_progress.rs` ports
`WorldRenderer.miningProgress` (map by entity id, `updateBlockMiningProgress`, `tick` expiry after 400 ticks every 20th tick, 32-block
cull in `renderMiningProgress`); the own crack goes through it at once from `Interaction` (as `ClientPlayerInteractionManager` calls
`world.updateBlockMiningProgress(player.networkId, ...)`), other players' through packet 55 (`Event::MiningProgress`).

**Why.** The client used the server's formula on its own body: eyes at `y + 1.62` with `y` already at the eyes = 3.24 blocks over the
feet, so a swimmer standing in 2 blocks of water was never "submerged": the client dug 5x too fast, finished (block removed locally,
packet 14 status 2) before the server's 0.7 progress check, the server answered with the block again (flash / reappear), and later
(next dig cycle) the server finished it. "Sometimes never breaks" is the same: the client's cooldown/restart loop vs the server's
tick count.

**Placing under water (coordinator addendum).** Compared `useBlock`/`onPlace`/`useOn` against the Rust path: the cell of water is
`Material.isReplaceable`, the ray ignores liquids, prediction and server share `block_item_use_on_among`. No mismatch found; test
`a_block_is_placed_into_a_water_cell_as_on_land` pins it (click sent, block predicted in the water cell, own cell refused). The
remaining lag is the server's flow updates / block-change echo, which are vanilla.

**Alternatives.** Changing the server rule to the client's: wrong (server y is feet, oracle-tested). Passing a flag into the shared
function instead of a second entry point: same, kept the diff small.

**Evidence.** client unit tests: `mining_speed_cases_water_air_ground_aqua_affinity_efficiency`, `the_client_and_the_server_agree_under_water`,
`a_dig_under_water_takes_five_times_the_ticks`, `the_own_crack_is_in_the_progress_map_with_the_others`, mining_progress tests.
No scene vs the original client for the crack (the draw path is unchanged, only its source).
