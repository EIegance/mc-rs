//! Differential test: anvil renames to names of white space (`anvilws`: ScenarioAnvilws). `StringUtils.isBlank` uses Java's
//! `Character.isWhitespace`, which is false for the no-break spaces and U+0085 (a rename) and true for U+180E, U+3000 ... (a blank
//! name). Both connections, every entity state and the player state match the original's (oracle/golden/worldanvilws.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn anvilws_match_oracle() {
    d164::run_scenario("worldanvilws.golden", 340, "anvilws", d164::Hooks::none());
}
