//! Differential test (B4b): the respawn of a dead player in another dimension (`b4qdead2`: ScenarioB4qdead2): `removeEntityNow` ->
//! `PlayerEntity.remove()` closes the player menu, so the cursor stack and the crafting grid fall as items where the body lies.
//! Every packet, the player's state, the entities and Randoms of all three worlds match the original's (oracle/golden/worldb4qdead2.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qdead2_matches_oracle() {
    let seen = run_dims("worldb4qdead2.golden", 60, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qdead2: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qdead2: {} packets in 60 ticks identical", seen.packets);
}
