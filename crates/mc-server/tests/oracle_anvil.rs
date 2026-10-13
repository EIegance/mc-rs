//! Differential test (D164): anvils (`anvil`: ScenarioAnvil). Anvil items placed on the floor (they face the player), the
//! anvil menu (a rename with too few levels and with enough, a repair with ingots, two damaged swords combined, a book on a
//! sword, a sword that is too expensive, sticks renamed until the anvil wears out), then anvils set in the air above a
//! zombie in a shaft. A second player (joined at 40) watches. Both connections, every entity's state, the first player's
//! state and save data match the original's (oracle/golden/worldanvil.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn anvil_match_oracle() {
    d164::run_scenario("worldanvil.golden", 420, "anvil", d164::Hooks::none());
}
