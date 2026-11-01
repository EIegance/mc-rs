//! `bp_baby_zombies` (a backport, not 1.6.4): a baby zombie, zombie pigman or zombie villager dies with the drops, the equipment (its own and what
//! it picked up, with the usual chances) and the experience of an adult. 1.6.4 gives a baby nothing: `LivingEntity.die` and `tickPostDeath` skip
//! the drops and the experience of `isBaby()`. Modern Minecraft keeps every zombie's loot and gives a baby zombie 2.5 times the experience (12
//! for a zombie, 5 in 1.6.4). Other babies (animals) keep dropping nothing. With the switch off the vanilla gate stays; no draw changes.

use crate::entity::{LivingBase, Loot};
use mc_backports::{Backports, Feature};

/// Whether a dying baby still drops its loot and gives experience as an adult does: a baby zombie, zombie pigman or zombie villager (the zombie kinds
/// of `Loot`), with the switch on. Any other baby, or any mob with the switch off, keeps 1.6.4's gate.
pub fn drops_as_adult(b: Backports, l: &LivingBase) -> bool {
    l.baby && b.is(Feature::BabyZombies) && matches!(l.loot, Loot::Zombie | Loot::Pigman)
}

/// The experience of a baby zombie-type mob before its equipment bonus: `(int)(xp * 2.5F)` (`EntityLiving.getExperiencePoints` of a child), so 5
/// becomes 12. A base of 0 or less (no experience) stays as it is.
pub fn child_xp(base: i32) -> i32 {
    if base > 0 {
        (base as f32 * 2.5f32) as i32
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_child_experience_is_modern_twelve_for_a_zombie() {
        assert_eq!(child_xp(5), 12);
        assert_eq!(child_xp(0), 0);
        assert_eq!(child_xp(-1), -1);
    }
}
