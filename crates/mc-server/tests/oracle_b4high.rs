//! Differential test (B4): portals near the top of the world (platforms at y 250 to 254 in the overworld and the Nether)
//! (`b4high`: ScenarioB4high). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4high.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4high_matches_oracle() {
    let seen = run_dims("worldb4high.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4high: {seen:?}");
    assert!(seen.hops >= 3, "the player changed dimension {} times", seen.hops);
    eprintln!("b4high: {} packets in 160 ticks identical", seen.packets);
}
