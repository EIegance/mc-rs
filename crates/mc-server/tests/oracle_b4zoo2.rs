//! Differential test (B4): more mobs through a nether portal, Nether to overworld
//! (`b4zoo2`: ScenarioB4zoo2). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4zoo2.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4zoo2_matches_oracle() {
    let seen = run_dims("worldb4zoo2.golden", 300, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4zoo2: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4zoo2: {} packets in 300 ticks identical", seen.packets);
}
