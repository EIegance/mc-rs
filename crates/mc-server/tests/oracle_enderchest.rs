//! Differential test (D164): ender chests (`enderchest`: ScenarioEnderchest). Three chests set by the probe and one
//! placed with the item; the player's ender inventory filled through one (shift-clicks, picks, a split), emptied through
//! another, a chest under a solid block that does not open, a chest removed while its menu is open, one mined with a
//! diamond pickaxe; the lid, sounds and block events go to a second player (joined at 40). Both connections, every
//! entity's state, the first player's state and save data (the `EnderItems`) match the original's
//! (oracle/golden/worldenderchest.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn enderchest_match_oracle() {
    d164::run_scenario("worldenderchest.golden", 230, "enderchest", d164::Hooks::none());
}
