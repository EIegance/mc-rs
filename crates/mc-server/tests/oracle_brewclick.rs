//! Differential test: clicks on a brewing stand's slots that move part of a stack (`brewclick`: ScenarioBrewclick).
//! `BrewingStandBlockEntity.removeItem` hands over the whole stack whatever the amount: a right-click takes all, Q drops all, a
//! double-click takes `n` for the cursor and the slot's rest is gone. Both connections and every entity's state match the
//! original's (oracle/golden/worldbrewclick.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn brewclick_match_oracle() {
    let hooks = d164::Hooks::none();
    d164::run_scenario("worldbrewclick.golden", 100, "brewclick", hooks);
}
