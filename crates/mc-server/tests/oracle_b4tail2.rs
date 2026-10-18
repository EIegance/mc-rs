//! Differential test (B4c): the rest of the tick of non-living entities that touch an end portal block IN the End (`b4tail2`:
//! ScenarioB4tail2): they go to the overworld at the coordinates times 8 and the rest of the move and of the tick (an item's lava
//! bounce, a rocket's launch sound, a falling block's landing, a primed TNT's explosion) is the overworld's, heard and seen by a
//! second player there. Every packet of both connections, the players' states, the entities and Randoms of all three worlds match
//! the original's (oracle/golden/worldb4tail2.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4tail2_matches_oracle() {
    let seen = run_dims("worldb4tail2.golden", 90, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4tail2: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4tail2: {} packets in 90 ticks identical", seen.packets);
}
