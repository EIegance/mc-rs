//! D197: the protection enchantments, bug-for-bug. `LivingEntity.getDamageAfterEffectsAndEnchantments` asks
//! `EnchantmentHelper.modifyProtection(getEquipment(), source)` for every damage above 0 (after resistance): the sum of the
//! worn pieces' `getExtraProtection` (protection, fire protection, feather falling, blast protection, projectile protection),
//! capped at 25, as `(sum + 1) >> 1` plus `RANDOM.nextInt((sum >> 1) + 1)` from the static, unseeded `EnchantmentHelper.RANDOM`
//! ([`World::enchant_random`]); the result, at most 20, takes `(25 - it) / 25` off the damage. Also
//! `ProtectionEnchantment.modifyOnFireTimer` (fire protection shortens the burn) and `modifyExplosionDamage` (blast
//! protection takes `floor(damage * level * 0.15F)` off a blast's push).

use super::*;
use crate::entity::DamageFlags;
use crate::item::ItemStack;

/// `ProtectionEnchantment.getExtraProtection(level, source)` of the enchantment with id `ty` (0 to 4: its `type`).
fn extra_protection(ty: i32, level: i32, f: DamageFlags) -> i32 {
    if f.out_of_world {
        return 0;
    }
    let var3 = (6i32.wrapping_add(level.wrapping_mul(level))) as f32 / 3.0f32;
    if ty == 0 {
        crate::math_helper::floor_f(var3 * 0.75f32)
    } else if ty == 1 && f.fire {
        crate::math_helper::floor_f(var3 * 1.25f32)
    } else if ty == 2 && f.fall {
        crate::math_helper::floor_f(var3 * 2.5f32)
    } else if (ty == 3 && f.explosive) || (ty == 4 && f.projectile) {
        crate::math_helper::floor_f(var3 * 1.5f32)
    } else {
        0
    }
}

/// `EnchantmentHelper.getHighestEnchantmentLevel(id, equipment)`.
pub(super) fn highest_level(equipment: &[Option<ItemStack>], id: i32) -> i32 {
    equipment.iter().map(|s| super::monsters::ench_level(s.as_ref(), id)).fold(0, i32::max)
}

/// `LivingEntity.updateBreathUnderwater(breath)`: with Respiration (5) on any worn piece, `nextInt(level + 1) > 0` (a draw only
/// then) keeps the air, else one is breathed.
pub(super) fn update_breath_underwater(equipment: &[Option<ItemStack>], breath: i32, random: &mc_jvm::JavaRandom) -> i32 {
    let level = highest_level(equipment, 5);
    if level > 0 && random.next_int_bounded(level + 1) > 0 {
        breath
    } else {
        breath - 1
    }
}

/// `ProtectionEnchantment.modifyOnFireTimer(entity, ticks)` for a living entity's equipment.
pub(super) fn modify_on_fire_timer(equipment: &[Option<ItemStack>], ticks: i32) -> i32 {
    on_fire_ticks(highest_level(equipment, 1), ticks)
}

/// `ProtectionEnchantment.modifyOnFireTimer` for the highest fire protection level `level` of the equipment.
pub(super) fn on_fire_ticks(level: i32, ticks: i32) -> i32 {
    if level > 0 {
        ticks - crate::math_helper::floor_f(ticks as f32 * (level as f32 * 0.15f32))
    } else {
        ticks
    }
}

/// `ProtectionEnchantment.modifyExplosionDamage(entity, damage)` for a living entity's equipment.
pub(super) fn modify_explosion_damage(equipment: &[Option<ItemStack>], damage: f64) -> f64 {
    let level = highest_level(equipment, 3);
    if level > 0 {
        damage - crate::math_helper::floor_d(damage * (level as f32 * 0.15f32) as f64) as f64
    } else {
        damage
    }
}

/// `LivingEntity.getArmorProtection()` of a mob: the `ArmorItem.protection` of every piece of its equipment (the kind's own
/// base in `LivingBase.armor`: a zombie's 2, a slime's size * 3, a horse's tier), a zombie's capped at 20.
pub(super) fn mob_armor_protection(l: &crate::entity::LivingBase) -> i32 {
    let sum: i32 = l.equipment.iter().flatten().filter_map(|s| super::monsters::armor_protection(s.id)).sum();
    (l.armor + sum).min(20)
}

impl World {
    /// `EnchantmentHelper.modifyProtection(equipment, source)`: the sum over the pieces' enchantments, capped at 25, then
    /// the draw from the static Random. Unpinned (the oracle pins it at the start of a scenario), a draw whose bound is 1
    /// cannot be seen and is skipped; a larger one panics.
    pub(super) fn modify_protection(&mut self, equipment: &[Option<ItemStack>], f: DamageFlags) -> i32 {
        let mut protection: i32 = 0;
        for stack in equipment {
            for (id, level) in super::monsters::ench_entries(stack.as_ref()) {
                assert!((0..256).contains(&id), "an enchantment id outside 0..255 (ArrayIndexOutOfBoundsException) is not ported");
                if id <= 4 {
                    protection = protection.wrapping_add(extra_protection(id, level, f));
                }
            }
        }
        if protection > 25 {
            protection = 25;
        }
        let bound = (protection >> 1) + 1;
        let roll = match self.enchant_random.as_mut() {
            Some(r) => r.next_int_bounded(bound),
            None => {
                assert!(bound == 1, "EnchantmentHelper.RANDOM (unseeded, static) is not pinned");
                0
            }
        };
        ((protection + 1) >> 1) + roll
    }

    /// The enchantment half of `LivingEntity.getDamageAfterEffectsAndEnchantments` for `damage` above 0: the protection of
    /// the equipment (at most 20) takes `(25 - it) / 25` off.
    pub(super) fn damage_after_protection(&mut self, equipment: &[Option<ItemStack>], f: DamageFlags, mut damage: f32) -> f32 {
        let mut p = self.modify_protection(equipment, f);
        if p > 20 {
            p = 20;
        }
        if p > 0 {
            let v = damage * (25 - p) as f32;
            damage = v / 25.0f32;
        }
        damage
    }
}
