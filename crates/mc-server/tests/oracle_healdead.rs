//! Differential test (H1): healing never brings the dead back - two pigs dying under a regeneration potion, a dead peaceful player
//! (`PlayerEntity.mobTick`'s regeneration every 20 ticks), a dead player on Easy with full food and a regeneration effect running
//! (oracle/golden/worldhealdead.golden, ScenarioHealdead).

mod common;
mod stage;

#[test]
fn healdead_matches_oracle() {
    stage::run_stage("worldhealdead.golden", 370, "healdead", |_run, _t| {});
}
