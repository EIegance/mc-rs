//! Zombie villagers (D157), bug-for-bug: a zombie that kills a villager on normal or hard difficulty turns it into a zombie
//! villager (`ZombieEntity.onKill`; normal: half of the time, from the killer's Random), a weakened zombie villager fed a
//! golden apple starts converting back (`interactMob`, `setConversionTime`: Strength, entity event 16) and, when its
//! timer has run down (faster near iron bars and beds), becomes a villager again (`convertToVillager`).

// `!(a > b)` as vanilla writes it (floats)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::*;
use crate::math_helper::floor_d;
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
            let (ix, iy, iz) = (c.base.x as i32, self.path_trunc(c.base.y), c.base.z as i32);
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
        if self.vox.is_some() {
            self.vox_zombie_cured(c, &mut v);
        }
        if c.living.baby {
            let PathMob { base, living, age, kind, .. } = &mut v;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
        }
        c.base.removed = true;
        // (the effect comes after addEntity: the trackers' start-tracking packets list the effects present then)
        let id = self.add_entity_id(Entity::PathMob(Box::new(v))).expect("the villager was added");
        let Some(Entity::PathMob(mut v)) = self.entity_map.remove(&id) else { unreachable!() };
        self.mob_add_effect(&mut v.living, EffectInstance::new(NAUSEA, 200, 0));
        self.entity_map.insert(id, Entity::PathMob(v));
        self.entity_notify(EntityEvent::WorldEvent { event: 1017, x: c.base.x as i32, y: self.path_trunc(c.base.y), z: c.base.z as i32, data: 0, except: None });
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
        if self.vox.is_some() {
            self.vox_zombie_keeps(&mut z, victim);
        }
        if victim_l.baby {
            self.zombie_set_baby(&mut z);
        }
        self.add_entity(Entity::PathMob(Box::new(z)));
        self.entity_notify(EntityEvent::WorldEvent { event: 1016, x: killer.x as i32, y: self.path_trunc(killer.y), z: killer.z as i32, data: 0, except: None });
    }

    // ---- BreakDoorGoal

    /// `AbstractDoorInteractGoal.canStart` (the door fields are set as it scans) and `BreakDoorGoal.canStart`: blocked
    /// sideways with a path that may open doors, a wooden door within 1.5 of the next path nodes or at the head, and (with
    /// mobGriefing) closed.
    pub(super) fn break_door_can_start(&mut self, e: &EntityBase, nav: &super::ai::Navigation, goal: &mut crate::entity::Goal) -> bool {
        let crate::entity::Goal::BreakDoor { door, .. } = goal else { unreachable!() };
        if !e.colliding_horizontally {
            return false;
        }
        let Some(p) = nav.path.as_ref().filter(|p| !p.is_done() && nav.can_open_doors) else { return false };
        let n = (p.current + 2).min(p.len());
        let mut found = false;
        for &(nx, ny, nz) in &p.nodes[..n] {
            *door = (nx, ny + 1, nz);
            let (dx, dz) = (nx as f64 - e.x, nz as f64 - e.z);
            if !(dx * dx + dz * dz > 2.25) && self.get_block(door.0, door.1, door.2) == 64 {
                found = true;
                break;
            }
        }
        if !found {
            *door = (floor_d(e.x), floor_d(e.y + 1.0), floor_d(e.z));
            if self.get_block(door.0, door.1, door.2) != 64 {
                return false;
            }
        }
        if !self.mob_griefing {
            return false;
        }
        self.door_combined_metadata(door.0, door.1, door.2) & 4 == 0
    }

    /// `BreakDoorGoal.shouldContinue`.
    pub(super) fn break_door_should_continue(&mut self, e: &EntityBase, goal: &mut crate::entity::Goal) -> bool {
        let crate::entity::Goal::BreakDoor { door, break_progress, .. } = goal else { unreachable!() };
        let (dx, dy, dz) = (e.x - door.0 as f64, e.y - door.1 as f64, e.z - door.2 as f64);
        let d = dx * dx + dy * dy + dz * dz;
        *break_progress <= 240 && self.door_combined_metadata(door.0, door.1, door.2) & 4 == 0 && d < 4.0
    }

    /// `BreakDoorGoal.tick`.
    pub(super) fn break_door_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, goal: &mut crate::entity::Goal) {
        let crate::entity::Goal::BreakDoor { door, should_stop, offset_x, offset_z, break_progress, previous_break_progress } = goal else { unreachable!() };
        // AbstractDoorInteractGoal.tick
        let vx = ((door.0 as f32 + 0.5f32) as f64 - e.x) as f32;
        let vz = ((door.2 as f32 + 0.5f32) as f64 - e.z) as f32;
        if *offset_x * vx + *offset_z * vz < 0.0f32 {
            *should_stop = true;
        }
        let (x, y, z) = *door;
        if l.random.next_int_bounded(20) == 0 {
            self.entity_notify(EntityEvent::WorldEvent { event: 1010, x, y, z, data: 0, except: None });
        }
        *break_progress += 1;
        let stage = (*break_progress as f32 / 240.0f32 * 10.0f32) as i32;
        if stage != *previous_break_progress {
            self.entity_notify(EntityEvent::MiningProgress { id: e.network_id, x, y, z, progress: stage });
            *previous_break_progress = stage;
        }
        // VOX-HOUSE-SAFETY: a monster hammering a village door alerts the guards (every 20th tick; the alert itself is rate-limited per door)
        if self.vox.is_some() && *break_progress % 20 == 1 {
            self.vox_menace_door_break([e.x, e.y, e.z], (x, y, z));
        }
        // VOX-THREATS hook 5: a siege zombie breaks a door on every difficulty, through the damage ledger (rebuilt by the masons)
        let siege = self.vox.is_some() && self.vox_threat_breaker(e.id);
        if *break_progress == 240 && siege {
            self.vox_threat_break_door(e.id, x, y, z);
        } else if *break_progress == 240 && self.difficulty == 3 {
            let block = self.get_block(x, y, z);
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            self.entity_notify(EntityEvent::WorldEvent { event: 1012, x, y, z, data: 0, except: None });
            self.entity_notify(EntityEvent::WorldEvent { event: 2001, x, y, z, data: block, except: None });
        }
    }

    // ---- what the probe does to a zombie it placed (the test replays it)

    /// `PassiveEntity.setBreedingAge(age)` of the entity with id `id`.
    pub fn entity_set_breeding_age(&mut self, id: u64, age: i32) {
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { panic!("no mob {id}") };
        {
            let PathMob { base, living, age: a, kind, .. } = &mut *m;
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
