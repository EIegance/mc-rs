//! Differential test (B4): a rider and a mount in a nether portal block
//! (`b4qride`: ScenarioB4qride). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qride.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qride_matches_oracle() {
    let seen = run_dims("worldb4qride.golden", 200, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qride: {seen:?}");
    // a rider and a mount in a portal block change nothing (the original and the port agree for 200 ticks); the pig left alone in it
    // goes to the Nether (the Nether's forcer builds a portal for it), the player does not leave its stuck state
    assert_eq!(seen.hops, 0, "the player changed dimension {} times", seen.hops);
    assert_eq!(seen.nether_log, ["built", "found"], "the pig went to the Nether");
    eprintln!("b4qride: {} packets in 200 ticks identical", seen.packets);
}
