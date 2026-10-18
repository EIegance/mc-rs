//! Differential test (B4): a dead player in a nether portal block changes dimension
//! (`b4qdead`: ScenarioB4qdead). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qdead.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qdead_matches_oracle() {
    let seen = run_dims("worldb4qdead.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qdead: {seen:?}");
    // (the dead player in the portal never changes dimension: the original and the port agree)
    assert_eq!(seen.hops, 0, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qdead: {} packets in 160 ticks identical", seen.packets);
}
