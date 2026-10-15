//! Differential test (D22x): a menu opened over an open menu (`overopen`: ScenarioOveropen). Vanilla replaces the open
//! menu without closing it (except for chests); both connections, every entity's state and the player's state match the
//! original's (oracle/golden/worldoveropen.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn overopen_match_oracle() {
    d164::run_scenario("worldoveropen.golden", 100, "overopen", d164::Hooks::none());
}
