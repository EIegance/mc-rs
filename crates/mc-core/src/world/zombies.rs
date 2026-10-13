//! Zombie villagers (D157), bug-for-bug: a zombie that kills a villager on normal or hard difficulty turns it into a zombie
//! villager (`ZombieEntity.onKill`; normal: half of the time, from the killer's Random), a weakened zombie villager fed a
//! golden apple starts converting back (`interactMob`, `setConversionTime`: Strength, entity event 16) and, when its
//! timer has run down (faster near iron bars and beds), becomes a villager again (`convertToVillager`).

use super::*;
use crate::entity::{EffectInstance, Entity, EntityBase, LivingBase, MobKind, PathMob, PlayerEntity};

/// The status effect ids.
const STRENGTH: i32 = 5;
const WEAKNESS: i32 = 18;
const NAUSEA: i32 = 9;

impl World {
    /// `ZombieEntity.setConversionTime(time)` (a zombie out of the map): the timer and the flag, Weakness removed, Strength for
    /// the whole time (`Math.min(difficulty - 1, 0)`), and, if `event`, entity event 16.
    pub(crate) fn zombie_start_conversion(&mut self, m: &mut PathMob, time: i32, event: bool) {
        m.zombie_conversion = time;
        if let Some(inst) = m.living.effects.remove(&WEAKNESS) {
            // LivingEntity.removeStatusEffect: onStatusEffectRemoved
            m.living.effects_changed = true;
            m.living.effect_remove_modifiers(WEAKNESS, inst.amplifier, false);
        }
        self.mob_add_effect(&mut m.living, EffectInstance::new(STRENGTH, time, (self.difficulty - 1).min(0)));
        if event {
            self.entity_notify(EntityEvent::Status { entity: m.base.network_id, status: 16 });
        }
    }

    /// `ZombieEntity.interactMob(player)` of the zombie with id `target` (in the map): a golden apple (damage 0) on a
    /// weakened zombie villager is eaten (not in creative) and starts the conversion for `nextInt(2401) + 3600` ticks.
    pub(super) fn zombie_interact(&mut self, p: &mut PlayerEntity, target: u64, sel: usize) -> bool {
        let Some(Entity::PathMob(z)) = self.entity_map.get(&target) else { return false };
        let ok = p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 322 && s.metadata == 0) && z.zombie_villager && z.living.has_effect(WEAKNESS);
        if !ok {
            return false;
        }
        if !p.abilities.creative_mode {
            p.inventory.items[sel].as_mut().expect("held").size -= 1;
        }
        if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
            p.inventory.items[sel] = None;
        }
        let Some(Entity::PathMob(mut z)) = self.entity_map.remove(&target) else { unreachable!() };
        let time = z.living.random.next_int_bounded(2401) + 3600;
        self.zombie_start_conversion(&mut z, time, true);
        self.entity_map.insert(target, Entity::PathMob(z));
        true
    }

    /// `ZombieEntity.getTicksUntilConversionDecrement()`: 1, and now and then (1 in 100) more for the iron bars and beds
    /// within 4 blocks (at most 14 counted, each adding one with a chance of 0.3).
    fn zombie_conversion_decrement(&mut self, c: &mut PathMob) -> i32 {
        let mut dec = 1;
        if c.living.random.next_float() < 0.01f32 {
            let mut n = 0;
            let (ix, iy, iz) = (c.base.x as i32, c.base.y as i32, c.base.z as i32);
            let mut x = ix - 4;
            while x < ix + 4 && n < 14 {
                let mut y = iy - 4;
                while y < iy + 4 && n < 14 {
                    let mut z = iz - 4;
                    while z < iz + 4 && n < 14 {
                        let id = self.get_block(x, y, z);
                        if id == 101 || id == 26 {
                            if c.living.random.next_float() < 0.3f32 {
                                dec += 1;
                            }
                            n += 1;
                        }
                        z += 1;
                    }
                    y += 1;
                }
                x += 1;
            }
        }
        dec
    }

    /// The start of `ZombieEntity.tick()`: a converting zombie counts down and, at 0, becomes a villager.
    pub(super) fn zombie_tick_conversion(&mut self, c: &mut PathMob) {
        if c.zombie_conversion >= 0 {
            let dec = self.zombie_conversion_decrement(c);
            c.zombie_conversion -= dec;
            if c.zombie_conversion <= 0 {
                self.zombie_convert_to_villager(c);
            }
        }
    }

    /// `ZombieEntity.convertToVillager()`: a new villager at its place (a child if it is one), nauseous for ten seconds; the
    /// zombie is removed.
    fn zombie_convert_to_villager(&mut self, c: &mut PathMob) {
        let mut v = self.new_villager(0, 0.0, 0.0, 0.0);
        let (x, y, z, yaw, pitch) = (c.base.x, c.base.y, c.base.z, c.base.yaw, c.living.pitch);
        Self::set_position_and_angles(&mut v.base, &mut v.living, x, y, z, yaw, pitch);
        // initialize(null): the follow range bonus, a profession from World.random
        Self::mob_initialize(&mut v);
        v.vil.profession = self.random.next_int_bounded(5);
        v.vil.converted_zombie = true;
        if c.living.baby {
            let PathMob { base, living, age, kind, .. } = &mut v;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
        }
        c.base.removed = true;
        self.mob_add_effect(&mut v.living, EffectInstance::new(NAUSEA, 200, 0));
        self.add_entity(Entity::PathMob(v));
        self.entity_notify(EntityEvent::WorldEvent { event: 1017, x: c.base.x as i32, y: c.base.y as i32, z: c.base.z as i32, data: 0, except: None });
    }

    /// `ZombieEntity.onKill(victim)` for the zombie `killer` (its Random is `self.killer_random` meanwhile): on normal or hard
    /// difficulty a villager killed becomes a zombie villager (on normal only if `nextBoolean()`), a child stays one;
    /// the villager is removed, world event 1016.
    pub(super) fn zombie_on_kill(&mut self, killer: super::mobs::Attacker, victim: &mut EntityBase, victim_l: &LivingBase) {
        if self.difficulty < 2 || !victim_l.is_villager {
            return;
        }
        if !matches!(self.entity_map.get(&killer.id), Some(Entity::PathMob(k)) if k.kind == MobKind::Zombie) {
            return;
        }
        if self.difficulty == 2 {
            let r = self.killer_random.as_ref().expect("the killer's Random is lent while it kills").next_boolean();
            if r {
                return;
            }
        }
        let mut z = self.new_animal(MobKind::Zombie, 0.0, 0.0, 0.0);
        Self::set_position_and_angles(&mut z.base, &mut z.living, victim.x, victim.y, victim.z, victim.yaw, victim_l.pitch);
        victim.removed = true;
        let mut data = None;
        self.monster_initialize(&mut z, &mut data);
        z.zombie_villager = true;
        if victim_l.baby {
            self.zombie_set_baby(&mut z);
        }
        self.add_entity(Entity::PathMob(z));
        self.entity_notify(EntityEvent::WorldEvent { event: 1016, x: killer.x as i32, y: killer.y as i32, z: killer.z as i32, data: 0, except: None });
    }

    // ---- what the probe does to a zombie it placed (the test replays it)

    /// `PassiveEntity.setBreedingAge(age)` of the entity with id `id`.
    pub fn entity_set_breeding_age(&mut self, id: u64, age: i32) {
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { panic!("no mob {id}") };
        {
            let PathMob { base, living, age: a, kind, .. } = &mut m;
            let k = *kind;
            self.set_breeding_age(base, living, k, a, age);
        }
        self.entity_map.insert(id, Entity::PathMob(m));
    }

    /// `setType(true)`, `setBaby(baby)` and, for `weakness` > 0, Weakness for that many ticks, on a zombie in the world.
    pub fn zombie_make_villager(&mut self, id: u64, baby: bool, weakness: i32) {
        let Some(Entity::PathMob(mut z)) = self.entity_map.remove(&id) else { panic!("no mob {id}") };
        z.zombie_villager = true;
        if baby {
            self.zombie_set_baby(&mut z);
        }
        if weakness > 0 {
            self.mob_add_effect(&mut z.living, EffectInstance::new(WEAKNESS, weakness, 0));
        }
        self.entity_map.insert(id, Entity::PathMob(z));
    }

    /// `ZombieEntity.setConversionTime(time)` on a zombie in the world.
    pub fn zombie_set_conversion_time(&mut self, id: u64, time: i32) {
        let Some(Entity::PathMob(mut z)) = self.entity_map.remove(&id) else { panic!("no mob {id}") };
        self.zombie_start_conversion(&mut z, time, true);
        self.entity_map.insert(id, Entity::PathMob(z));
    }
}
