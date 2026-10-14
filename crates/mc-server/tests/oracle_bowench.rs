//! Differential test (D203): enchanted bows (oracle/golden/worldbowench.golden, ScenarioBowench). The player shoots bows with
//! power, punch, flame and infinity (an infinity bow shoots without an arrow, and its arrow cannot be picked up), an
//! all-enchantments bow worn down (unbreaking draws the player's Random) and a bow with one point of wear left (it breaks) at
//! zombies, a pig and a cow, and a burning arrow into the ground; skeletons with punch, flame and power bows shoot at him
//! (knockback, burning). The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn bowench_matches_oracle() {
    stage::run_stage("worldbowench.golden", 600, "bowench", |_run, _t| {});
}
