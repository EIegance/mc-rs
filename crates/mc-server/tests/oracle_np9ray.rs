//! Differential test (NP9; oracle/golden/worldnp9ray.golden, ScenarioNp9ray): a blast's rays to a pig cross a piston's moving blocks
//! (`MovingBlock.updateShape`: the moved block's shape pulled back by the progress; the head's and the stone's, at progress 0 to 1).
//! The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn np9ray_matches_oracle() {
    stage::run_stage("worldnp9ray.golden", 190, "np9ray", |_, _| {});
}
