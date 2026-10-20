//! Differential test (COV3a; oracle/golden/worldcov3b.golden, ScenarioCov3b): an eye of ender flying through a sheet of water and a sheet of
//! lava, and firework rockets launched into water, lava, fire and lava under water (`Entity.baseTick` of both). The packets and every
//! entity's state match the original's.

mod common;
mod stage;

#[test]
fn cov3b_matches_oracle() {
    stage::run_stage("worldcov3b.golden", 220, "cov3b", |_, _| {});
}
