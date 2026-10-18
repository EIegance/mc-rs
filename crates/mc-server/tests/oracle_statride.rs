//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statride` (ScenarioStatride,
//! oracle/golden/worldstatride.golden). A player on a saddled pig falls 5 blocks (the "flyPig" achievement needs more than 5:
//! none) and then 8 (the achievement), and rides the pig with a carrot on a stick that has no uses left until the pig's control
//! goal wears it out (the broken-item statistic of the carrot on a stick; a fishing rod takes its place). Both connections,
//! every entity's state and the player's save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn statride_matches_oracle() {
    d164::run_scenario("worldstatride.golden", 700, "statride", d164::Hooks::none());
}
