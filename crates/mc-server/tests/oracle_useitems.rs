//! Differential test (D165): the player's own use of spawn eggs (on open ground, on a fence, in a closed room, on water),
//! experience bottles, firework rockets and fire charges (`useitems`: ScenarioUseitems). A second player (joined at 40)
//! watches. Both connections, every entity's state, the first player's state and save data match the original's
//! (oracle/golden/worlduseitems.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn useitems_match_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            if t == 1 {
                for r in run.records.iter().filter(|r| r.op == "horsehash") {
                    run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worlduseitems.golden", 220, "useitems", hooks);
}
