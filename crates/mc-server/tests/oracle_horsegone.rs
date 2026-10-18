//! Differential test (T2, N2): a horse that leaves the world while its menu is open (ScenarioHorsegone, oracle/golden/worldhorsegone.golden):
//! the menu is no longer valid and is closed at the player's next tick, the clicks after it find no window; every packet of both
//! connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn horsegone_matches_oracle() {
    d164::run_scenario("worldhorsegone.golden", 140, "horsegone", d164::Hooks::none());
}
