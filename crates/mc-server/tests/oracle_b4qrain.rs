//! Differential test (B4): rain in the overworld and the trips to the Nether and back
//! (`b4qrain`: ScenarioB4qrain). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qrain.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qrain_matches_oracle() {
    let seen = run_dims("worldb4qrain.golden", 200, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qrain: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qrain: {} packets in 200 ticks identical", seen.packets);
}
