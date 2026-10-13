//! Differential test (D164): flower pots (`flowerpot`: ScenarioFlowerpot). Pots placed with the item, filled with every
//! plant a pot takes, refused the others, mined by hand and left without their floor. A second player (joined at 40)
//! watches. Both connections, every entity's state, the first player's state and save data match the original's
//! (oracle/golden/worldflowerpot.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn flowerpot_match_oracle() {
    d164::run_scenario("worldflowerpot.golden", 200, "flowerpot", d164::Hooks::none());
}
