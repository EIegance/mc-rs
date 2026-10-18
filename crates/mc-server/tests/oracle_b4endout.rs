//! Differential test (B4): entities out of the End by an end portal block
//! (`b4endout`: ScenarioB4endout). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4endout.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4endout_matches_oracle() {
    let seen = run_dims("worldb4endout.golden", 100, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4endout: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4endout: {} packets in 100 ticks identical", seen.packets);
}
