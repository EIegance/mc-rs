//! Differential test (B4): zombies hunting a survival player that leaves by a nether portal block; one crosses before the player (its
//! target is in the other world), one stays (its target leaves) (`b4ghost`: ScenarioB4ghost). Every packet, the player's state, the
//! entities and Randoms of all three worlds match the original's (oracle/golden/worldb4ghost.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4ghost_matches_oracle() {
    let seen = run_dims("worldb4ghost.golden", 200, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4ghost: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4ghost: {} packets in 200 ticks identical", seen.packets);
}
