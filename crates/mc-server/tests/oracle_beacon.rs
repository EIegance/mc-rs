//! Differential test (D164): a beacon (`beacon`: ScenarioBeacon). A pyramid that grows from one layer to four, the
//! beacon measuring it and giving effects every 80 ticks to the players in range, the effects chosen through the beacon
//! menu and the `MC|Beacon` payload, the sky shut out at the end. A second player (joined at 40) is in range too. Both
//! connections, every entity's state, the first player's state and save data (the active effects) match the original's
//! (oracle/golden/worldbeacon.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn beacon_match_oracle() {
    d164::run_scenario("worldbeacon.golden", 800, "beacon", d164::Hooks::none());
}
