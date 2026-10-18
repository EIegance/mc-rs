//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statbreak` (ScenarioStatbreak,
//! oracle/golden/worldstatbreak.golden). Items given with their last use break on the player's next wear: a wooden sword and a
//! stone axe hitting animals, shears on a sheep, a hoe (not a used item) and a golden shovel hitting a pig, flint and steel on TNT,
//! a fishing rod reeled in on the ground, a bow shot. The broken-item and used-item statistics, damage dealt, both connections
//! and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn statbreak_matches_oracle() {
    d164::run_scenario("worldstatbreak.golden", 260, "statbreak", d164::Hooks::none());
}
