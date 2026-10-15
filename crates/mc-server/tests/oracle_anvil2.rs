//! Differential test (D22x): the anvil with many pairs of stacks (`anvil2`: ScenarioAnvil2). Enchanted books on every kind
//! of item, books on books, incompatible enchantments, renames to default and custom names. Both connections, every entity
//! state and the player state match the original's (oracle/golden/worldanvil2.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn anvil2_match_oracle() {
    d164::run_scenario("worldanvil2.golden", 1220, "anvil2", d164::Hooks::none());
}
