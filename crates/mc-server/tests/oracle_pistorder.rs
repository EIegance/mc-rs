//! Differential test (parity-read-tick-order row 3, `pistorder`: ScenarioPistorder): two pistons (an item in the cell in front of each, a
//! hopper placed before the first piston and after the second one's moving block) extend in the overworld while the player stands in the
//! Nether. `World.tickEntities` ticks one block-entity list in insertion order. The entities of both worlds and every packet the player is
//! sent match the original's (oracle/golden/worldpistorder.golden). In the capture the items slide sideways out of their lanes before the
//! heads arrive (the probe's items start with a velocity of their own), so the golden does not tell the old two-pass order from the one
//! list: that is pinned by `moving_block_ticks_where_it_is_listed` in mc-core (`world/pistons.rs`). This test keeps the pistons' timeline
//! (blocks, moving blocks, pushed items, hoppers) checked against the original with the one list.

mod common;
use common::nether::run_nether;

#[test]
fn pistorder_matches_oracle() {
    let (total, in_nether) = run_nether("worldpistorder.golden", 200, &["*"], &mut |_run, _t| {});
    eprintln!("pistorder: {total} packets in 200 ticks identical ({in_nether} ticks in the Nether)");
}
