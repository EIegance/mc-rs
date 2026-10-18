//! Differential test (B4): more mobs through a nether portal, overworld to Nether, with the player in the Nether
//! (`b4zoo3`: ScenarioB4zoo3). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4zoo3.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4zoo3_matches_oracle() {
    let seen = run_dims("worldb4zoo3.golden", 300, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4zoo3: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4zoo3: {} packets in 300 ticks identical", seen.packets);
}
