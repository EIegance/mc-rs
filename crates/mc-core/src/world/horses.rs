//! Horses (`HorseBaseEntity`, entity id 100), bug-for-bug as far as a wild horse goes: `initialize` (type, variant,
//! attributes from the horse's own Random), the random timers of `mobTick` / `tick` (rearing, healing, eating grass),
//! the sounds with their draws and the anger they cause, feeding (healing, growing up, the temper), falls.
//!
//! Not ported (panics): leads, bred foals looking for their parent (the bred flag is only set by NBT), zombie / skeleton
//! horses fighting.

use super::*;
use crate::entity::{Entity, EntityBase, HorseState, LivingBase, MobKind, PathMob, PlayerEntity};
use crate::math_helper::floor_d;

impl World {
    /// `HorseBaseEntity.updateAnger()`: rearing for 20 ticks.
    pub(super) fn horse_update_anger(h: &mut HorseState) {
        h.angry_ticks = 1;
        // setAngry(true): not eating hay any more
        h.set_flag(32, false);
        h.set_flag(64, true);
    }

    /// `HorseBaseEntity.setEating()`.
    pub(super) fn horse_set_eating(h: &mut HorseState) {
        h.eating_ticks = 1;
        h.set_flag(128, true);
    }

    /// `getAmbientSound()`.
    pub(super) fn horse_ambient_sound(l: &mut LivingBase) -> &'static str {
        let alive_dead = l.horse.as_ref().expect("a horse").movement_blocked();
        let anger = l.random.next_int_bounded(10) == 0;
        let h = l.horse.as_mut().expect("a horse");
        Self::horse_set_eating(h);
        // (setEating comes first in the Java; it draws nothing, so the draw above is still the first)
        if anger && !alive_dead_after(h, alive_dead) {
            Self::horse_update_anger(h);
        }
        match h.htype {
            3 => "mob.horse.zombie.idle",
            4 => "mob.horse.skeleton.idle",
            1 | 2 => "mob.horse.donkey.idle",
            _ => "mob.horse.idle",
        }
    }

    /// `getHurtSound()`.
    pub(super) fn horse_hurt_sound(l: &mut LivingBase) -> &'static str {
        let h = l.horse.as_mut().expect("a horse");
        Self::horse_set_eating(h);
        let anger = l.random.next_int_bounded(3) == 0;
        let h = l.horse.as_mut().expect("a horse");
        if anger {
            Self::horse_update_anger(h);
        }
        match h.htype {
            3 => "mob.horse.zombie.hit",
            4 => "mob.horse.skeleton.hit",
            1 | 2 => "mob.horse.donkey.hit",
            _ => "mob.horse.hit",
        }
    }

    /// `getDeathSound()`.
    pub(super) fn horse_death_sound(l: &mut LivingBase) -> &'static str {
        let h = l.horse.as_mut().expect("a horse");
        Self::horse_set_eating(h);
        match h.htype {
            3 => "mob.horse.zombie.death",
            4 => "mob.horse.skeleton.death",
            1 | 2 => "mob.horse.donkey.death",
            _ => "mob.horse.death",
        }
    }

    /// `playAngrySound()`: anger, the angry sound with the horse's volume and pitch.
    pub(super) fn horse_angry_sound(&mut self, e: &EntityBase, l: &mut LivingBase) {
        let h = l.horse.as_mut().expect("a horse");
        Self::horse_update_anger(h);
        // getAngrySound: setEating, updateAnger
        Self::horse_set_eating(h);
        Self::horse_update_anger(h);
        let name = match h.htype {
            3 | 4 => None,
            1 | 2 => Some("mob.horse.donkey.angry"),
            _ => Some("mob.horse.angry"),
        };
        if let Some(name) = name {
            let pitch = Self::living_sound_pitch(l);
            self.living_sound(e, name, 0.8f32, pitch);
        }
    }

    /// `HorseBaseEntity.mobTick` before its `super.mobTick()`.
    pub(super) fn horse_mob_tick_pre(l: &mut LivingBase) {
        if l.random.next_int_bounded(200) == 0 {
            l.horse.as_mut().expect("a horse").rear_counter = 1;
        }
    }

    /// `HorseBaseEntity.mobTick` after it: healing, grazing.
    pub(super) fn horse_mob_tick_post(&mut self, e: &EntityBase, l: &mut LivingBase, age: i32) {
        if l.random.next_int_bounded(900) == 0 && l.death_ticks == 0 {
            // heal(1.0F)
            if l.health > 0.0 {
                l.set_health(crate::math_helper::clamp_f(l.health + 1.0f32, 0.0, l.max_health));
            }
        }
        let eating = l.horse.as_ref().expect("a horse").flag(32);
        if !eating && e.rider.is_none() && l.random.next_int_bounded(300) == 0 && self.get_block(floor_d(e.x), floor_d(e.y) - 1, floor_d(e.z)) == 2 {
            l.horse.as_mut().expect("a horse").set_flag(32, true);
        }
        let h = l.horse.as_mut().expect("a horse");
        if h.flag(32) {
            h.eating_grass_ticks += 1;
            if h.eating_grass_ticks > 50 {
                h.eating_grass_ticks = 0;
                h.set_flag(32, false);
            }
        }
        // a bred foal (the flag is only ever set by NBT) that is not eating looks for the nearest bred horse within the box grown 16
        // blocks towards +x, +y, +z (`findNearestEntity(this, 16.0)`; `World.getEntities` excludes itself): farther than 2 blocks, it asks
        // for a path to it (`World.findPath`, which loads the chunks around the foal) and `setPath`, the old AI's field that a horse
        // (new AI) never reads - the path has no other effect.
        let (bred, eating) = (h.flag(16), h.flag(32));
        if bred && age < 0 && !eating {
            let b = e.shape.expanded(16.0, 16.0, 16.0);
            let mut best: Option<(f64, u64)> = None;
            for id in self.entities_in_box_of(Some(e.id), &b, section_class::MOB) {
                let Some(Entity::PathMob(o)) = self.entity_map.get(&id) else { continue };
                if !o.living.horse.as_ref().is_some_and(|oh| oh.flag(16)) {
                    continue;
                }
                let (dx, dy, dz) = (o.base.x - e.x, o.base.y - e.y, o.base.z - e.z);
                let d = dx * dx + dy * dy + dz * dz;
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, id));
                }
            }
            if let Some((d, id)) = best {
                if d > 4.0 {
                    let _ = self.old_path_to_entity(e, l, id);
                }
            }
        }
    }

    /// `HorseBaseEntity.tick` after `super.tick()`. `multiplayer`: a client's copy (`world.isMultiplayer`): the rearing timer
    /// (`angryTicks`) is the server's and does not count there.
    pub(super) fn horse_tick_tail(l: &mut LivingBase, multiplayer: bool) {
        let h = l.horse.as_mut().expect("a horse");
        if h.eating_ticks > 0 {
            h.eating_ticks += 1;
            if h.eating_ticks > 30 {
                h.eating_ticks = 0;
                h.set_flag(128, false);
            }
        }
        if !multiplayer && h.angry_ticks > 0 {
            h.angry_ticks += 1;
            if h.angry_ticks > 20 {
                h.angry_ticks = 0;
                h.set_flag(64, false);
            }
        }
        if h.rear_counter > 0 {
            h.rear_counter += 1;
            if h.rear_counter > 8 {
                h.rear_counter = 0;
            }
        }
        if h.cooldown > 0 {
            h.cooldown += 1;
            if h.cooldown > 300 {
                h.cooldown = 0;
            }
        }
        h.step_animations();
    }

    /// `HorseBaseEntity.takeFallDamage(distance)`.
    pub(super) fn horse_take_fall_damage(&mut self, e: &mut EntityBase, l: &mut LivingBase, distance: f32) {
        if distance > 1.0f32 {
            self.living_sound(e, "mob.horse.land", 0.4f32, 1.0f32);
        }
        let d = crate::math_helper::ceil_f(distance * 0.5f32 - 3.0f32);
        if d > 0 {
            l.damage_flags = crate::entity::DamageFlags::FALL;
            l.animal_fall_hit = !e.invulnerable;
            Self::living_take_damage(self, e, l, d as f32, true, false, None);
            // the rider takes the same fall damage
            if let Some(r) = e.rider.filter(|_| !self.remote_mob_move) {
                match self.entity_map.get(&r).cloned() {
                    Some(Entity::Player(mut pl)) => {
                        self.player_take_damage(&mut pl, super::mining::PlayerDamage::Fall, d as f32);
                        self.entity_map.insert(r, Entity::Player(pl));
                    }
                    // rider.takeDamage(DamageSource.FALL, d): the rider's own takeDamage chain (an animal's flee state and love, a monster's walk target)
                    Some(Entity::PathMob(mut m)) => {
                        m.living.damage_flags = crate::entity::DamageFlags::FALL;
                        self.pathmob_take_damage_src(&mut m, None, d as f32, true);
                        self.entity_map.insert(r, Entity::PathMob(m));
                    }
                    _ => panic!("a bat rider taking a horse's fall damage is not ported"),
                }
            }
            // the block at (y - 0.2 - lastYaw): the yaw in degrees where the y offset belongs
            let id = self.get_block(floor_d(e.x), floor_d(e.y - 0.2 - l.last_yaw as f64), floor_d(e.z));
            if id > 0 {
                let s = crate::bp_ext::bed::sounds_of(self.backports, id);
                self.living_sound(e, s.step_sound, s.volume * 0.5f32, s.pitch * 0.75f32);
            }
        }
    }

    /// `HorseBaseEntity.getMovementSpeedBonus` / `getChildJumpStrengthBonus` / `getChildHealthBonus`.
    pub(super) fn horse_speed_bonus(l: &LivingBase) -> f64 {
        let r = &l.random;
        (0.45f32 as f64 + r.next_double() * 0.3 + r.next_double() * 0.3 + r.next_double() * 0.3) * 0.25
    }

    pub(super) fn horse_jump_bonus(l: &LivingBase) -> f64 {
        let r = &l.random;
        0.4f32 as f64 + r.next_double() * 0.2 + r.next_double() * 0.2 + r.next_double() * 0.2
    }

    pub(super) fn horse_health_bonus(l: &LivingBase) -> f32 {
        15.0f32 + l.random.next_int_bounded(8) as f32 + l.random.next_int_bounded(9) as f32
    }

    /// `HorseBaseEntity.initialize(data)` (over `MobEntity.initialize`): the shared group data (type, variant) is
    /// taken from `self.horse_group` or made and stored there.
    pub fn horse_initialize(&mut self, m: &mut PathMob) {
        // MobEntity.initialize: the follow range bonus
        let g = m.living.random.next_gaussian();
        let amount = g * 0.05;
        m.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount, operation: 1, id: (0, 0) });
        let l = &mut m.living;
        let (ty, variant);
        if let Some((t, v)) = self.horse_group {
            ty = t;
            variant = v & 0xFF | (l.random.next_int_bounded(5) << 8);
        } else {
            if l.random.next_int_bounded(10) == 0 {
                ty = 1;
                variant = 0;
            } else {
                let v4 = l.random.next_int_bounded(7);
                let v5 = l.random.next_int_bounded(5);
                ty = 0;
                variant = v4 | v5 << 8;
            }
            self.horse_group = Some((ty, variant));
        }
        {
            let h = l.horse.as_mut().expect("a horse");
            h.htype = ty;
            h.variant = variant;
        }
        if l.random.next_int_bounded(5) == 0 {
            let PathMob { base, living, age, kind, .. } = m;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, -24000);
        }
        let l = &mut m.living;
        if ty != 4 && ty != 3 {
            l.max_health = Self::horse_health_bonus(l);
            if ty == 0 {
                l.movement_speed = Self::horse_speed_bonus(l);
            } else {
                l.movement_speed = 0.175f32 as f64;
            }
        } else {
            l.max_health = 15.0;
            l.movement_speed = 0.2f32 as f64;
        }
        let jump = if ty != 2 && ty != 1 { Self::horse_jump_bonus(l) } else { 0.5 };
        let h = l.horse.as_mut().expect("a horse");
        h.jump_base = jump;
        h.note_changed("horse.jumpStrength");
        l.health = l.max_health;
    }

    /// `initialize` of the horse with this entity id (the entity is in the map).
    pub fn initialize_horse(&mut self, id: u64) {
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { panic!("no mob {id}") };
        self.horse_initialize(&mut m);
        self.entity_map.insert(id, Entity::PathMob(m));
    }

    /// `HorseBaseEntity.interactMob(player)`. True when it consumed the click. A tame adult clicked while sneaking, armour or a
    /// saddle on a tame one opens the horse menu ([`EntityEvent::OpenHorseMenu`]); a chest goes on a tame donkey or mule; a
    /// golden carrot or apple puts a tame horse of age 0 in love.
    pub(super) fn horse_interact(&mut self, p: &mut PlayerEntity, target: u64, held: Option<i32>, sel: usize) -> bool {
        let creative = p.abilities.creative_mode;
        // HorseBaseEntity.interactMob: a spawn egg goes to super.interactMob (the passive egg, `egg_baby.rs`)
        if held == Some(383) {
            return false;
        }
        let Some(Entity::PathMob(m)) = self.entity_map.get(&target) else { return false };
        let h = m.living.horse.as_ref().expect("a horse");
        let (tame, ty, saddled) = (h.flag(2), h.htype, h.flag(4));
        let (adult, rider) = (!m.living.baby, m.base.rider);
        let (has_rider, has_chest) = (rider.is_some(), h.flag(8));
        let angry_horse = ty == 3 || ty == 4;
        if !tame && angry_horse {
            return false;
        }
        if tame && adult && p.base.sneaking {
            self.horse_open_inventory(p, target);
            return true;
        }
        // acceptsFoodFromPassenger (an adult) with a rider: AnimalEntity.interactMob, which does nothing for a horse
        if adult && has_rider {
            return false;
        }
        if let Some(id) = held {
            let mut done = false;
            let mut m = match self.entity_map.remove(&target) {
                Some(Entity::PathMob(m)) => m,
                _ => unreachable!(),
            };
            if ty == 0 && (417..=419).contains(&id) {
                if !tame {
                    // a horse armour on a wild horse: the angry sound
                    let PathMob { base, living, .. } = &mut *m;
                    self.horse_angry_sound(base, living);
                    self.entity_map.insert(target, Entity::PathMob(m));
                    return true;
                }
                self.entity_map.insert(target, Entity::PathMob(m));
                self.horse_open_inventory(p, target);
                return true;
            }
            if !angry_horse {
                let (mut heal, mut grow, mut temper) = (0.0f32, 0, 0);
                match id {
                    296 => (heal, grow, temper) = (2.0, 60, 3),
                    353 => (heal, grow, temper) = (1.0, 30, 3),
                    297 => (heal, grow, temper) = (7.0, 180, 3),
                    170 => (heal, grow, temper) = (20.0, 180, 0),
                    260 => (heal, grow, temper) = (3.0, 60, 3),
                    396 => (heal, grow, temper) = (4.0, 60, 5),
                    322 => (heal, grow, temper) = (10.0, 240, 10),
                    _ => {}
                }
                if matches!(id, 396 | 322) && tame && m.age == 0 {
                    // lovePlayer(): 600 ticks, no walk target, entity event 18
                    done = true;
                    m.in_love = 600;
                    let nid = m.base.network_id;
                    self.entity_notify(EntityEvent::Status { entity: nid, status: 18 });
                }
                if m.living.health < m.living.max_health && heal > 0.0 {
                    Self::living_heal(&mut m.living, heal);
                    done = true;
                }
                if m.age < 0 && grow > 0 {
                    // growUp(grow): at most 0
                    let a = (m.age + grow * 20).min(0);
                    let PathMob { base, living, age, kind, .. } = &mut *m;
                    let k = *kind;
                    self.set_breeding_age(base, living, k, age, a);
                    done = true;
                }
                if temper > 0 && (done || !tame) && temper < 100 {
                    done = true;
                    let h = m.living.horse.as_mut().expect("a horse");
                    h.temper = (h.temper + temper).clamp(0, 100);
                }
                if done {
                    // playEatingAnimation: setEating, the eating sound
                    let h = m.living.horse.as_mut().expect("a horse");
                    Self::horse_set_eating(h);
                    let pitch = 1.0f32 + (m.living.random.next_float() - m.living.random.next_float()) * 0.2f32;
                    self.living_sound(&m.base, "eating", 1.0f32, pitch);
                }
            }
            if !tame && !done {
                // the item's interact(player, horse) (a name tag names it); otherwise the horse is angered
                self.entity_map.insert(target, Entity::PathMob(m));
                if self.mob_item_interact(p, target, sel) {
                    return true;
                }
                let Some(Entity::PathMob(mm)) = self.entity_map.remove(&target) else { unreachable!("the horse") };
                m = mm;
                let PathMob { base, living, .. } = &mut *m;
                self.horse_angry_sound(base, living);
                self.entity_map.insert(target, Entity::PathMob(m));
                return true;
            }
            if !done && (ty == 1 || ty == 2) && !has_chest && id == 54 {
                // setHasChest(true), the chest plops into place, the inventory grows
                m.living.horse.as_mut().expect("a horse").set_flag(8, true);
                let pitch = (m.living.random.next_float() - m.living.random.next_float()) * 0.2f32 + 1.0f32;
                self.living_sound(&m.base, "mob.chickenplop", 1.0f32, pitch);
                done = true;
                Self::horse_update_inventory(&mut m.living);
            }
            self.entity_map.insert(target, Entity::PathMob(m));
            if !done && adult && !saddled && id == 329 {
                self.horse_open_inventory(p, target);
                return true;
            }
            if done {
                if !creative {
                    let st = p.inventory.items[sel].as_mut().expect("held");
                    st.size -= 1;
                    if st.size == 0 {
                        p.inventory.items[sel] = None;
                    }
                }
                return true;
            }
        }
        // !acceptsFoodFromPassenger || rider != null: AnimalEntity.interactMob (nothing)
        if !adult || has_rider {
            return false;
        }
        // the held item's interact(player, horse) (a name tag names it); otherwise the player is put on its back
        if held.is_some() && self.mob_item_interact(p, target, sel) {
            return true;
        }
        self.horse_put_player_on_back(p, target);
        true
    }

    /// `HorseBaseEntity.openInventory(player)`: for a tame horse with no rider (or the player riding it), the player's horse
    /// menu opens (the server sends the packets: [`EntityEvent::OpenHorseMenu`]).
    pub fn horse_open_inventory(&mut self, p: &PlayerEntity, horse: u64) {
        let Some(Entity::PathMob(m)) = self.entity_map.get(&horse) else { return };
        let tame = m.living.horse.as_ref().expect("a horse").flag(2);
        if (m.base.rider.is_none() || m.base.rider == Some(p.base.id)) && tame {
            self.entity_notify(EntityEvent::OpenHorseMenu { player: p.base.id, horse });
        }
    }
}

/// `!isDead()` after `setEating()` and before the anger: the horse's flags are unchanged by `setEating` apart from the
/// eating bit, which `isDead` ignores.
fn alive_dead_after(_h: &HorseState, was: bool) -> bool {
    was
}

#[allow(dead_code)]
fn unused(_: MobKind) {}
