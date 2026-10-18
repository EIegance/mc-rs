//! Differential test (B4): portals at the bottom of the world (platforms at y 1 to 3, stone in place of bedrock)
//! (`b4low`: ScenarioB4low). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4low.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4low_matches_oracle() {
    let seen = run_dims("worldb4low.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4low: {seen:?}");
    assert!(seen.hops >= 3, "the player changed dimension {} times", seen.hops);
    eprintln!("b4low: {} packets in 160 ticks identical", seen.packets);
}
