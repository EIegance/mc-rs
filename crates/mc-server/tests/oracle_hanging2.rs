//! Differential test (D164): what else breaks paintings and item frames (`hanging2`: ScenarioHanging2): arrows shot at a
//! painting and at a frame holding a stick, a TNT block lit with flint and steel next to a painting and a frame, a piston
//! that extends through a painting's cell. A second player (joined at 40) watches. Both connections, every entity's
//! state, the first player's state and save data match the original's (oracle/golden/worldhanging2.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn hanging2_match_oracle() {
    d164::run_scenario("worldhanging2.golden", 300, "hanging2", d164::Hooks::none());
}
