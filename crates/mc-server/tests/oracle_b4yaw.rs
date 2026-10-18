//! Differential test (B4): portal trips with the player looking somewhere (yaw 123.5, pitch 17), into the Nether and back
//! (`b4yaw`: ScenarioB4yaw). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4yaw.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4yaw_matches_oracle() {
    let seen = run_dims("worldb4yaw.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4yaw: {seen:?}");
    assert!(seen.hops >= 3, "the player changed dimension {} times", seen.hops);
    eprintln!("b4yaw: {} packets in 160 ticks identical", seen.packets);
}
