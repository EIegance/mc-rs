//! VOX clothing (alpha 2, package E4, `vox_village_life`): a leatherworker's level gives the villagers and guards of the village health and armour.
//! Applied at the villager's dawn: the health as a fixed-id modifier on the max health (a villager), the armour as the mob's natural armour (a guard's gear adds to it).
//! A guard's max health is set from its level by `gear.rs` (`health_of`), which adds [`health_bonus`] itself (a modifier would be overwritten there).

use super::DawnV;
use super::*;
use crate::entity::{attribute_value, AttrMod};

/// The id of the clothing modifier ("VOXCLOTH", 1): fixed, so a re-roll replaces it instead of stacking.
pub const CLOTHING_ID: (i64, i64) = (0x564F_5843_4C4F_5448, 1);

/// The max health the clothing of a leatherworker of `level` adds (`clothing.health-per-level` per level).
pub fn health_bonus(cfg: &VoxConfig, level: i32) -> f32 {
    (level.max(0) * cfg.clothing_health_per_level) as f32
}

/// The armour points the clothing adds: `clothing.armour-l3` from level 3, `clothing.armour-l5` from level 5.
pub fn armour_bonus(cfg: &VoxConfig, level: i32) -> i32 {
    if level >= 5 {
        cfg.clothing_armour_l5
    } else if level >= 3 {
        cfg.clothing_armour_l3
    } else {
        0
    }
}

impl World {
    /// The per-villager dawn slot of clothing (E4; runs when `vox_village_life` is on): applies the fixed-UUID health / armour modifiers by the village's `clothing_level`.
    pub(in crate::world) fn vox_clothing_dawn(&mut self, d: &DawnV, l: &mut LivingBase, v: &VoxVillager) {
        if v.prof == Prof::Bandit {
            return;
        }
        let level = d.village.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map_or(0, |r| r.clothing_level);
        l.armor = armour_bonus(d.cfg, level);
        if v.prof != Prof::Guard {
            apply_health(l, health_bonus(d.cfg, level) as f64);
        }
    }
}

/// Puts the clothing modifier on the max health (replacing its last value), without touching a villager that never had one and still gets none.
pub(in crate::world) fn apply_health(l: &mut LivingBase, amount: f64) {
    let have = l.health_mods.of_operation(0).iter().find(|m| m.id == CLOTHING_ID).map(|m| m.amount);
    if have == Some(amount) || (have.is_none() && amount == 0.0) {
        return;
    }
    l.health_base = Some(l.max_health_base());
    l.health_mods.retain(|m| m.id != CLOTHING_ID);
    if amount != 0.0 {
        l.health_mods.push(AttrMod { name: mc_jvm::JString::from("vox.clothing"), amount, operation: 0, id: CLOTHING_ID });
    }
    l.max_health = attribute_value(l.health_base.expect("a base"), &l.health_mods) as f32;
    l.max_health_dirty = true;
    l.health = l.health.min(l.max_health);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bonus_follows_the_leatherworkers_level() {
        let c = VoxConfig::default();
        assert_eq!([0, 1, 2, 3, 4, 5].map(|l| health_bonus(&c, l)), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!([0, 1, 2, 3, 4, 5].map(|l| armour_bonus(&c, l)), [0, 0, 0, 1, 1, 2]);
    }

    #[test]
    fn the_health_modifier_replaces_itself_and_never_stacks() {
        let mut l = LivingBase::new(20.0, 0.0, 0.5, 0.5, 1);
        apply_health(&mut l, 0.0);
        assert!(l.health_base.is_none(), "no clothing and no change: untouched");
        apply_health(&mut l, 3.0);
        assert_eq!(l.max_health, 23.0);
        apply_health(&mut l, 3.0);
        assert_eq!(l.max_health, 23.0);
        apply_health(&mut l, 5.0);
        assert_eq!(l.max_health, 25.0);
        apply_health(&mut l, 0.0);
        assert_eq!(l.max_health, 20.0);
        assert!(l.health <= 20.0);
    }
}
