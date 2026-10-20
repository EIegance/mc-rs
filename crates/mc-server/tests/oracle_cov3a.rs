//! Differential test (COV3a; oracle/golden/worldcov3a.golden, ScenarioCov3a): fireballs the player punched (as a survival and as a
//! creative player) into a boat, minecarts, a chest minecart, paintings and a falling sand block, arrows stuck in a cactus and in soul
//! sand, the player's arrows into bats, and falling anvils (damage bits 0, 4, 8; twelve heights) on the floor, minecarts, an item, an
//! orb, a painting and an ender crystal. The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn cov3a_matches_oracle() {
    stage::run_stage("worldcov3a.golden", 330, "cov3a", |_, _| {});
}
