//! Differential test (D203): enchanted bows (oracle/golden/worldbowench.golden, ScenarioBowench). The player shoots bows with
//! power, punch, flame and infinity (an infinity bow shoots without an arrow, and its arrow cannot be picked up), an
//! all-enchantments bow worn down (unbreaking draws the player's Random) and a worn-out bow (the shot breaks it) at
//! pigs and cows, a burning arrow into the ground, at a block of TNT (the burning arrow primes it), at a boat (it burns,
//! taking damage once a second) and at zombies (a burning one sets the player on fire; a punched one is pushed); skeletons
//! with punch, flame and power bows shoot at him (knockback, burning). The packets of both connections and every entity's
//! state match the original's.

mod common;
mod stage;

#[test]
fn bowench_matches_oracle() {
    stage::run_stage("worldbowench.golden", 600, "bowench", |_run, _t| {});
}
