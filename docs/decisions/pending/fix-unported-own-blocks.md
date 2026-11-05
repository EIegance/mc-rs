# Unported paths for our own blocks (0.6.32 quick patch)

Cause: the Easel (232) and Disc Lathe (233) had no arm in `World::ray_bounds_opt` (explosion.rs), so any ray trace through them
(the client's pick, the server's line-of-sight check, the hit chip) hit `panic!("ray tracing through block ... is not ported")`.

Fix (class-wide): `block::is_extension_block(id)` (id > 173, the last 1.6.4 block). Every "block N not ported" panic that matches on a block id
(ray bounds, collision box, drops, neighbour update, tick, block event, signal source, use, block entity, canSurvive/canBePlaced) now falls
back to `Block`'s default for such an id (cube bounds from the row, no-op, false, itself as drop). Vanilla ids keep the panic (parity lane).
Test: `world/ext_block_tests.rs` runs every registered block above 173 x metadata 0..15 through all those entry points (+ a world tick and an
explosion) and fails by naming the block. A future block needs no extra list: the test discovers it from `block::by_id`.

Server robustness (checked, not changed): a panic in one player's packet handler is already contained (`Net::contain_packet_panic`: log
"Failed to handle packet", kick "Internal server error", keep ticking). A panic in the world tick itself is vanilla's crash path
(`Host::crash`: crash report, save, stop; the integrated server tells the client via `fail_crash`). Containing tick panics (drop the offending
action and keep ticking) would risk half-updated worlds; not done in this patch. The client already catches the port's panics in `with_body`,
`pick_ray` and the remote paths ("Not ported: ..." line); with the class fix none of them is reached by our own blocks.
