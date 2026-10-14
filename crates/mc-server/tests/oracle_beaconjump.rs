//! Differential test (D196): a beacon's jump boost (`beaconjump`: ScenarioBeaconjump). A two-layer pyramid, jump boost
//! chosen through the beacon menu and the `MC|Beacon` payload, given to the player every 80 ticks; the player then falls
//! into a pit three times, and `LivingEntity.takeFallDamage` takes `amplifier + 1` blocks off each fall. Both
//! connections, every entity's state, the first player's state and save data match the original's
//! (oracle/golden/worldbeaconjump.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn beaconjump_match_oracle() {
    d164::run_scenario("worldbeaconjump.golden", 300, "beaconjump", d164::Hooks::none());
}
