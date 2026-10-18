//! Differential test (B4): end portal blocks (119) in the Nether and the End
//! (`b4n119`: ScenarioB4n119). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4n119.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4n119_matches_oracle() {
    let seen = run_dims("worldb4n119.golden", 100, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4n119: {seen:?}");
    // overworld -> Nether -> End (an end portal block in the Nether) -> the credits and the respawn into the overworld
    assert_eq!(seen.hops, 3, "the player changed dimension {} times", seen.hops);
    eprintln!("b4n119: {} packets in 100 ticks identical", seen.packets);
}
