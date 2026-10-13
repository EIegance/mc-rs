//! Differential test (D163): the third dimension. A player standing in a completed end portal is carried to the End in the middle
//! of its move (`EndPortalBlock.onEntityCollision` -> `ServerPlayerEntity.changeDimension(1)`: the teleport to (100, 50, 0), the
//! respawn packet, the obsidian platform, the End's chunk map); the End's main island is populated (the ender dragon and a crystal
//! on every pillar) and ticks around the player. Every packet, the player's state, and the entities and Randoms of both worlds
//! match the original's (oracle/golden/worldendenter.golden, ScenarioEndenter).

mod common;
use common::end::{player_of, run_end};

#[test]
fn endenter_matches_oracle() {
    let mut in_end = 0;
    let total = run_end(
        "worldendenter.golden",
        200,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
            }
        },
    );
    assert!(in_end > 100, "the player spent {in_end} ticks in the End");
    eprintln!("endenter: {total} packets in 200 ticks identical ({in_end} ticks in the End)");
}
