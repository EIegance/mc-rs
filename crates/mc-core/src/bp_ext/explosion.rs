//! `bp_explosion_drops`: primed TNT, TNT minecarts and creepers drop every block they destroy (user answer 9; ghast fireballs, the wither, end
//! crystals and beds stay as in 1.6.4).
//!
//! 1.6.4 (`Explosion.damageBlocks`): each destroyed block drops with chance `1 / power` (`Block.dropItems(.., 1.0F / power, 0)`).
//! Modern (1.21.7): the game rules `tntExplosionDropDecay` (false) and `mobExplosionDropDecay` (true) decide whether `1 / power` applies
//! (`ExplosionDamageCalculator` / `Explosion.interactWithBlocks`: with no decay the loot context has no `explosion_radius`, so the drop always
//! happens); the user wants both to drop all. The `nextFloat` of the drop test is still drawn (chance 1.0 never fails it), so the Random stream is
//! 1.6.4's.

/// The chance a destroyed block drops its items: 1.6.4's `1 / power`, or 1.0 for the sources that drop all.
pub fn drop_chance(drop_all: bool, power: f32) -> f32 {
    if drop_all {
        1.0f32
    } else {
        1.0f32 / power
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chance_is_one_only_for_the_sources_that_drop_all() {
        assert_eq!(drop_chance(false, 4.0), 0.25f32, "TNT in 1.6.4: one block in four");
        assert_eq!(drop_chance(true, 4.0), 1.0f32);
        assert_eq!(drop_chance(false, 3.0).to_bits(), (1.0f32 / 3.0f32).to_bits(), "a creeper's 1/3, bit for bit");
        assert_eq!(drop_chance(true, 6.0), 1.0f32);
    }
}
