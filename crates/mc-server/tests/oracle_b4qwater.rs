//! Differential test (B4): a player with its head in water touches an end portal block
//! (`b4qwater`: ScenarioB4qwater). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qwater.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qwater_matches_oracle() {
    let seen = run_dims("worldb4qwater.golden", 80, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qwater: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qwater: {} packets in 80 ticks identical", seen.packets);
}
