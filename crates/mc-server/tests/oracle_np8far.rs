//! Differential test (NP8, T10b; oracle/golden/worldnp8far.golden, ScenarioNp8far): block entities put on the pending list while the world's
//! block entities tick (two comparators read chests whose block entities were removed, a stone block arrives between them), 700 blocks from
//! the spawn: the pending ones are told to the players at the end of the loop when their chunk is loaded and they are in it - the chunk
//! `x >> 5` of the stage is not loaded, the chunk `x >> 4` is. The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn np8far_matches_oracle() {
    stage::run_stage("worldnp8far.golden", 140, "np8far", |_, _| {});
}
