//! Differential test (the piston-moved entities' `Entity.move` tail, end portal; oracle/golden/worldpistend.golden, ScenarioPistend): a piston pushes an
//! item, an experience orb, falling sand and a primed TNT into an end portal block (`MovingBlockEntity.moveEntities` -> `Entity.move` ->
//! `EndPortalBlock.onEntityCollision` -> `changeDimension(1)`): the entity goes to the End at once, and in the End only the rest of that move is run
//! (no tick of its own). Every packet, the player's state, the entities and Randoms of all three worlds match the original's.

mod common;
use common::dims::run_dims;

#[test]
fn pistend_matches_oracle() {
    let seen = run_dims("worldpistend.golden", 90, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("pistend: {seen:?}");
    eprintln!("pistend: {} packets in 90 ticks identical", seen.packets);
}
