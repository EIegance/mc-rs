//! VOX guard gear (alpha 2, package E2): the forge quality of the village's smiths and its level cap the tier; a barracks unlocks it (no ingots, user round 17).
//! E0 moved the alpha-1 dawn gear upgrade here unchanged; E2 replaces it (`docs/extensions/villagers/ALPHA2.md` E2).

use super::guards::{damage_of, health_of};
use super::DawnV;
use super::*;

/// Armour item ids by tier (leather, chain, iron, diamond), helmet first.
const ARMOUR: [i32; 4] = [298, 302, 306, 310];
/// Sword ids by tier (wood, stone, iron, diamond).
const SWORDS: [i32; 4] = [268, 272, 267, 276];

/// The armour tier the best armorer level forges (plan 1.8): none or L1 leather, L2-3 chain, L4 iron, L5 diamond.
pub fn armour_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=1 => 0,
        2 | 3 => 1,
        4 => 2,
        _ => 3,
    }
}

/// The weapon tier of the best weaponsmith level: none wood, L1-2 stone, L3-4 iron, L5 diamond.
pub fn weapon_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=0 => 0,
        1 | 2 => 1,
        3 | 4 => 2,
        _ => 3,
    }
}

impl World {
    /// The gear slot of the guard's dawn evaluation (E2): sets `guard.armour_tier` / `weapon_tier` and the equipment. Runs after `vox_guard_dawn` (morale, ranks).
    /// Alpha 1 body until E2 fills it.
    pub(in crate::world) fn vox_gear_dawn(&mut self, d: &DawnV, l: &mut LivingBase, v: &mut VoxVillager) {
        let barracks = v.job.is_some_and(|j| self.vox_barracks(j));
        let (at, wt) = self.vox_guard_stats(d.cfg, l, v, d.village, barracks);
        if let Some(g) = v.guard.as_mut() {
            (g.armour_tier, g.weapon_tier) = (at, wt);
        }
    }

    /// The guard's health, damage and gear at dawn (plan 1.8, round 17): the gear tier is the village smiths' forge tier, capped to leather and wood
    /// until a barracks (4 or more beds within 10 blocks of the post) stands.
    pub(in crate::world) fn vox_guard_stats(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &VoxVillager, village: Option<usize>, barracks: bool) -> (i32, i32) {
        let (smith_a, smith_w) = village.and_then(|i| self.vox.as_ref().map(|w| (w.villages[i].smith_armour, w.villages[i].smith_weapon))).unwrap_or((0, 0));
        let cap = if barracks { 3 } else { 0 };
        let (at, wt) = (armour_tier(smith_a).min(cap), weapon_tier(smith_w).min(cap));
        let morale = v.guard.as_ref().map_or(cfg.morale_start, |g| g.morale);
        let max = health_of(cfg, v.level);
        if (l.max_health - max).abs() > f32::EPSILON {
            l.max_health = max;
            l.max_health_dirty = true;
        }
        l.health = l.health.min(max);
        l.attack_damage = Some(damage_of(cfg, v.level, wt, morale));
        l.equipment[0] = Some(ItemStack::new(SWORDS[wt as usize], 1, 0));
        for slot in 1..=4usize {
            l.equipment[slot] = Some(ItemStack::new(ARMOUR[at as usize] + (4 - slot as i32), 1, 0));
        }
        l.drop_chances = [0.0; 5];
        (at, wt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_follow_the_smiths_levels() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(armour_tier), [0, 0, 1, 1, 2, 3]);
        assert_eq!([0, 1, 2, 3, 4, 5].map(weapon_tier), [0, 1, 1, 2, 2, 3]);
    }
}
