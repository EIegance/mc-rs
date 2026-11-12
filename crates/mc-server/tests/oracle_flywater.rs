//! Differential test (parity read audit): flowing water does not push a flying player
//! (`PlayerEntity.hasLiquidCollision` = `!abilities.flying`), and pushes it again when the flag is withdrawn: the player's state
//! (velocity included) after every tick and all packets match the original's (oracle/golden/worldflywater.golden, ScenarioFlywater).

mod common;
mod stage;

#[test]
fn flywater_matches_oracle() {
    stage::run_stage("worldflywater.golden", 50, "flywater", |run, t| stage::compare_pstate(run, t));
}
