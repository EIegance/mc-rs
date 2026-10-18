//! Differential test (B4): entities from the Nether into the End (an end portal block in the Nether), with a player in each dimension
//! (`b4mp2`: ScenarioB4mp2). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4mp2.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4mp2_matches_oracle() {
    let seen = run_dims("worldb4mp2.golden", 120, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4mp2: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4mp2: {} packets in 120 ticks identical", seen.packets);
}
