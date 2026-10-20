//! Differential test (NP4b: does an animal's fall damage reset its love, as `AnimalEntity.takeDamage` does; oracle/golden/worldnpfall.golden,
//! ScenarioNpfall). Thirty trials: a cow, a pig, a sheep, a chicken and a wolf, each loved or not, dropped 4, 6 or 10 blocks into a pit (the
//! fall damage of ceil(d - 3), none for a chicken, whose `takeFallDamage` is empty). The packets and every entity's state (love timer,
//! health, hurt time) match the original's every tick.

mod common;
mod stage;

#[test]
fn npfall_matches_oracle() {
    stage::run_stage("worldnpfall.golden", 728, "npfall", |_, _| {});
}
