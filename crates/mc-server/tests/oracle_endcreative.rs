//! Differential test (D236): a CREATIVE player carried to the End by an end portal block (`endcreative`: ScenarioEndcreative).
//! `handlePlayerMove` goes on after the move with the world it read before it: a survivor is sent back by "moved wrongly", a
//! creative player is put at the packet's OVERWORLD coordinates inside the End (its chunk there is watched by the End's chunk
//! map, its entity stays in the End's list). Every packet, the player's state, and the entities and Randoms of both worlds
//! match the original's (oracle/golden/worldendcreative.golden).

mod common;
use common::end::{player_of, run_end};

#[test]
fn endcreative_matches_oracle() {
    let mut in_end = 0;
    let total = run_end(
        "worldendcreative.golden",
        200,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
            }
        },
    );
    assert!(in_end > 100, "the player spent {in_end} ticks in the End");
    eprintln!("endcreative: {total} packets in 200 ticks identical ({in_end} ticks in the End)");
}
