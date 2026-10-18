//! Differential test (B4b): a fishing bobber of the player's touches an end portal block (`b4bobber`: ScenarioB4bobber): no copy, the old
//! object goes onto the End's platform and finishes its tick there. Every packet, the player's state, the entities and Randoms of all three
//! worlds match the original's (oracle/golden/worldb4bobber.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4bobber_matches_oracle() {
    let seen = run_dims("worldb4bobber.golden", 50, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4bobber: {seen:?}");
    eprintln!("b4bobber: {} packets in 50 ticks identical", seen.packets);
}
