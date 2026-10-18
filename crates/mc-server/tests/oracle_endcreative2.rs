//! Differential test (P6-10): a CREATIVE player carried to the End by an end portal block, with a client that ANSWERS the platform's
//! teleports as the vanilla client does (`endcreative2`: ScenarioEndcreative2; the first test, `oracle_endcreative`, has a client that
//! never answers). The answer is the packet `handlePlayerMove` takes for the end of the teleport; the chunk map of the End then follows
//! the player's place again. Every packet, the player's state, and the entities and Randoms of both worlds match the original's
//! (oracle/golden/worldendcreative2.golden).

mod common;
use common::end::{player_of, run_end};

#[test]
fn endcreative2_matches_oracle() {
    let mut in_end = 0;
    let total = run_end(
        "worldendcreative2.golden",
        200,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
            }
        },
    );
    assert!(in_end > 100, "the player spent {in_end} ticks in the End");
    eprintln!("endcreative2: {total} packets in 200 ticks identical ({in_end} ticks in the End)");
}
