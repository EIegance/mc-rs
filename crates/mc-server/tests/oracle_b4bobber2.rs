//! Differential test (B4b): a fishing bobber of the player's touches an end portal block IN the End (`b4bobber2`: ScenarioB4bobber2): it goes
//! to the overworld at the coordinates times 8 (no copy), and the rest of its tick runs there, on the chunk border (see `b4endout2`).

mod common;
use common::dims::run_dims;

#[test]
fn b4bobber2_matches_oracle() {
    let seen = run_dims("worldb4bobber2.golden", 70, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4bobber2: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4bobber2: {} packets in 70 ticks identical", seen.packets);
}
