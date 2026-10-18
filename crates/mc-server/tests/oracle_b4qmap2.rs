//! Differential test (B4): maps and the End: a map of the End, the player back in the overworld by the exit portal
//! (`b4qmap2`: ScenarioB4qmap2). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qmap2.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qmap2_matches_oracle() {
    let seen = run_dims("worldb4qmap2.golden", 140, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qmap2: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qmap2: {} packets in 140 ticks identical", seen.packets);
}
