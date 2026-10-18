//! Differential test (B4): a player holding a leashed cow changes dimension
//! (`b4qleash`: ScenarioB4qleash). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qleash.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qleash_matches_oracle() {
    let seen = run_dims("worldb4qleash.golden", 120, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qleash: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qleash: {} packets in 120 ticks identical", seen.packets);
}
