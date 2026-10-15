//! Differential test (D228): an anvil falling on every kind of mob (`anvilmobs`: ScenarioAnvilmobs). Vanilla hurts every
//! entity under a falling anvil with `DamageSource.ANVIL` through its own `takeDamage` chain; both connections, every
//! entity's state and the player's state match the original's (oracle/golden/worldanvilmobs.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn anvilmobs_match_oracle() {
    d164::run_scenario("worldanvilmobs.golden", 120, "anvilmobs", d164::Hooks::none());
}
