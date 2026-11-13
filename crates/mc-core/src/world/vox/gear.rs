//! VOX guard gear (alpha 2, package E2): the forge caps of the village's smiths (`VoxVillage::forge_armour` / `forge_weapon`, set at each dawn by
//! `barracks.rs`) set the tier of a billeted guard; any other guard wears at most leather and a stone sword. No ingots from players (user round 17).

use super::guards::{damage_of, health_of};
use super::DawnV;
use super::*;
use crate::vox_ext::forge::guard_gear;

/// Armour item ids by tier (leather, chain, iron, diamond), helmet first.
const ARMOUR: [i32; 4] = [298, 302, 306, 310];
/// Sword ids by tier (wood, stone, iron, diamond).
const SWORDS: [i32; 4] = [268, 272, 267, 276];

impl World {
    /// The gear slot of the guard's dawn evaluation: sets `guard.armour_tier` / `weapon_tier` and the equipment. Runs after `vox_guard_dawn` (morale, ranks).
    /// (The brief: gear changes at the muster; the dawn applies them here because E1's muster hook is a separate file.)
    pub(in crate::world) fn vox_gear_dawn(&mut self, d: &DawnV, l: &mut LivingBase, v: &mut VoxVillager) {
        let billeted = v.guard.as_ref().is_some_and(|g| g.billet.is_some());
        let (at, wt) = self.vox_guard_stats(d.cfg, l, v, d.village, billeted);
        if let Some(g) = v.guard.as_mut() {
            (g.armour_tier, g.weapon_tier) = (at, wt);
        }
    }

    /// The guard's health, damage and gear (plan 1.8, round 17): a billeted guard wears the village's forge caps (`min(level tier, forge quality)` of the best
    /// smith), any other guard at most leather and a stone sword. Drop chances 0.
    pub(in crate::world) fn vox_guard_stats(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &VoxVillager, village: Option<usize>, billeted: bool) -> (i32, i32) {
        let (cap_a, cap_w) = village.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map_or((0, 0), |r| (r.forge_armour as i32, r.forge_weapon as i32));
        let (at, wt) = guard_gear(billeted, cap_a, cap_w);
        let morale = v.guard.as_ref().map_or(cfg.morale_start, |g| g.morale);
        let mut max = health_of(cfg, v.level);
        if cfg.parts.village_life {
            // E4 clothing: the village's leatherworker level adds max health (a guard's max health is set here, not by a modifier)
            let cl = village.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map_or(0, |r| r.clothing_level);
            max += super::clothing::health_bonus(cfg, cl);
        }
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
