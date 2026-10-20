//! Differential test (NP8, T10b; oracle/golden/worldnp8push.golden, ScenarioNp8push): a piston moves falling sand and a firework rocket
//! (`MovingBlockEntity.moveEntities` -> `Entity.move`). The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn np8push_matches_oracle() {
    stage::run_stage("worldnp8push.golden", 80, "np8push", |_, _| {});
}
