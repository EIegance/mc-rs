//! Differential test (NP11; oracle/golden/worldnp11.golden, ScenarioNp11): an arrow, a snowball and an egg fly through a piston's moving
//! block (`World.rayTrace` and the arrow's `getCollisionShape` through block 36). The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn np11_matches_oracle() {
    stage::run_stage("worldnp11.golden", 265, "np11", |_, _| {});
}
