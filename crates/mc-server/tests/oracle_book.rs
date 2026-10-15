//! Differential test (D22x): book and quill (`book`: ScenarioBook). A right-click in the air, `MC|BEdit` and `MC|BSign`
//! payloads (valid and every rejected kind); both connections, every entity state and the player state match the
//! original's (oracle/golden/worldbook.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn book_match_oracle() {
    d164::run_scenario("worldbook.golden", 60, "book", d164::Hooks::none());
}
