//! Witches (`WitchEntity`, D172), bug-for-bug: drinking potions (`mobTick`: fire resistance when burning, healing when hurt,
//! swiftness when the target is far; the "Drinking speed penalty" modifier; the status event 15), and the ranged attack
//! that throws a splash potion (`doRangedAttack`: harming, or slowness, poison and weakness by the target's state).

use super::*;
use crate::entity::{AttrMod, Entity, EntityBase, LivingBase, PathMob, ThrownEntity, ThrownKind};

/// `WitchEntity.DRINKING_SPEED_PENALTY_UUID` = 5CD17E52-A79A-43D3-A529-90FDE04B181E.
const DRINKING_PENALTY_ID: (i64, i64) = (0x5CD1_7E52_A79A_43D3_u64 as i64, 0xA529_90FD_E04B_181E_u64 as i64);

const POTION: i32 = 373;
const FIRE_RESISTANCE: i32 = 12;
const SPEED: i32 = 1;
const SLOWNESS: i32 = 2;
const WEAKNESS: i32 = 18;
const POISON: i32 = 19;

impl World {
    /// The witch of a swamp hut (`TemplePieces`): made, placed at the centre of the cell, `initialize(null)`, added.
    pub fn spawn_hut_witch(&mut self, x: i32, y: i32, z: i32) {
        let mut w = self.new_animal(crate::entity::MobKind::Witch, 0.0, 0.0, 0.0);
        Self::set_position_and_angles(&mut w.base, &mut w.living, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.0, 0.0);
        self.initialize_kind(&mut w);
        self.add_entity(Entity::PathMob(Box::new(w)));
    }

    /// `WitchEntity.mobTick()` before `super.mobTick()` (server): a drinking witch finishes after `drinkTimeLeft` ticks (the
    /// potion's effects are added, the penalty removed); otherwise it may start to drink on a roll.
    #[allow(clippy::if_same_then_else)]
    pub(super) fn witch_mob_tick(&mut self, c: &mut PathMob) {
        if c.witch.aggressive {
            let left = c.witch.drink_time_left;
            c.witch.drink_time_left -= 1;
            if left <= 0 {
                c.witch.aggressive = false;
                let held = c.living.equipment[0].take();
                if let Some(stack) = held.filter(|s| s.id == POTION) {
                    if let Some(effects) = Self::potion_effects_of(&stack) {
                        for e in effects {
                            self.mob_add_effect(&mut c.living, crate::entity::EffectInstance::new(e.id, e.duration, e.amplifier));
                        }
                    }
                }
                // getAttribute(MOVEMENT_SPEED).removeModifier(DRINKING_SPEED_PENALTY)
                c.living.speed_mods.retain(|m| m.id != DRINKING_PENALTY_ID);
                c.living.speed_dirty = true;
            }
        } else {
            let mut drink = -1;
            let r = &c.living.random;
            let on_fire = c.base.on_fire_timer > 0 || c.base.fire_flag;
            let far_target = |w: &World, c: &PathMob| {
                c.mob.attack_target.is_some_and(|t| {
                    w.entity_map.get(&t).is_some_and(|o| {
                        let b = o.base();
                        let (dx, dy, dz) = (b.x - c.base.x, b.y - c.base.y, b.z - c.base.z);
                        dx * dx + dy * dy + dz * dz > 121.0
                    })
                })
            };
            if r.next_float() < 0.15f32 && on_fire && !c.living.has_effect(FIRE_RESISTANCE) {
                drink = 16307;
            } else if r.next_float() < 0.05f32 && c.living.health < c.living.max_health {
                drink = 16341;
            } else if r.next_float() < 0.25f32 && c.mob.attack_target.is_some() && !c.living.has_effect(SPEED) && far_target(self, c) {
                drink = 16274;
            } else if r.next_float() < 0.25f32 && c.mob.attack_target.is_some() && !c.living.has_effect(SPEED) && far_target(self, c) {
                drink = 16274;
            }
            if drink > -1 {
                c.living.equipment[0] = Some(crate::item::ItemStack::new(POTION, 1, drink));
                // PotionItem.getUseDuration
                c.witch.drink_time_left = 32;
                c.witch.aggressive = true;
                c.living.speed_mods.retain(|m| m.id != DRINKING_PENALTY_ID);
                c.living.speed_mods.push(AttrMod { name: mc_jvm::JString::from("Drinking speed penalty"), amount: -0.25, operation: 0, id: DRINKING_PENALTY_ID });
                c.living.speed_dirty = true;
            }
        }
        if c.living.random.next_float() < 7.5E-4f32 {
            self.entity_notify(EntityEvent::Status { entity: c.base.network_id, status: 15 });
        }
    }

    /// `new PotionEntity(world, thrower, value)` for a mob thrower (`ThrownEntity(world, living)`): at its eyes, 0.16 back and 0.1
    /// lower, aimed by its yaw and pitch (the vertical aim 20 degrees higher) with speed 0.4 and `dispense(..., 0.5, 1.0)`.
    fn new_potion_by_mob(&self, thrower: u64, e: &EntityBase, l: &LivingBase, value: i32) -> ThrownEntity {
        let mut t = ThrownEntity::new(ThrownKind::Potion, 0.0, 0.0, 0.0, self.entity_randoms);
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (e.yaw, l.pitch);
        t.thrower = Some(thrower);
        t.base.yaw = yaw;
        t.pitch = pitch;
        let x = e.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        let y = e.y + l.eye_height(e) as f64 - 0.1f32 as f64;
        let z = e.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        let var3 = 0.4f32;
        let vx = -crate::math_helper::sin(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vy = -crate::math_helper::sin((pitch + -20.0f32) / 180.0f32 * pi) * var3;
        t.dispense(vx as f64, vy as f64, vz as f64, 0.5f32, 1.0f32);
        t.potion = value;
        t
    }

    /// `WitchEntity.doRangedAttack(target, range)`: nothing while it drinks; else a harming splash potion (32732), swapped for
    /// slowness (32698) at 8 or more blocks when the target is not slowed, poison (32660) on a target of 8 or more health
    /// without poison, weakness (32696) within 3 blocks on a one in four roll, thrown 0.75 fast with a spread of 8.
    pub(super) fn witch_ranged_attack(&mut self, e: &EntityBase, l: &mut LivingBase, aggressive: bool, target: u64) {
        if aggressive {
            return;
        }
        let mut t = self.new_potion_by_mob(e.id, e, l, 32732);
        // pitch -= -20.0F
        t.pitch -= -20.0f32;
        let (tx, ty, tz, eye, ..) = self.target_body(target).expect("the target of a witch");
        // (`ProjectileAttackGoal` keeps its own reference: the target may have left the world, the object keeps its last state)
        let (tvx, tvy_health, tvz, slowed, poisoned, weakened) = match self.entity_or_ghost(target) {
            Some(Entity::Player(p)) => (p.base.velocity_x, p.living.health, p.base.velocity_z, p.living.has_effect(SLOWNESS), p.living.has_effect(POISON), p.living.has_effect(WEAKNESS)),
            Some(Entity::PathMob(m)) => (m.base.velocity_x, m.living.health, m.base.velocity_z, m.living.has_effect(SLOWNESS), m.living.has_effect(POISON), m.living.has_effect(WEAKNESS)),
            // (NP3, D: a witch's targets are players and `LivingEntity` attackers (revenge): a mob or a player; a bat does not attack)
            other => panic!("a witch attacking {other:?} is not ported"),
        };
        let dx = tx + tvx - e.x;
        let dy = ty + eye as f64 - 1.1f32 as f64 - e.y;
        let dz = tz + tvz - e.z;
        let f = crate::math_helper::sqrt_d(dx * dx + dz * dz);
        if f >= 8.0f32 && !slowed {
            t.potion = 32698;
        } else if tvy_health >= 8.0f32 && !poisoned {
            t.potion = 32660;
        } else if f <= 3.0f32 && !weakened && l.random.next_float() < 0.25f32 {
            t.potion = 32696;
        }
        t.dispense(dx, dy + (f * 0.2f32) as f64, dz, 0.75f32, 8.0f32);
        self.add_entity(Entity::Thrown(t));
    }
}
