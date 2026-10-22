//! Riding a horse (D160): `HorseBondWithPlayerGoal` (taming by riding: the temper roll, bucking), `putPlayerOnBack`,
//! the ridden saddled horse's `moveRelative` (the rider's yaw and inputs, the jump), `setJumpStrength`, the saddle put in
//! the inventory, bug-for-bug.

use super::*;
use crate::entity::{Entity, EntityBase, LivingBase, PlayerEntity};
use crate::math_helper::{cos, sin};

impl World {
    /// `HorseBondWithPlayerGoal.canStart`: not tame, ridden: a spot within 5 x 4 to run to.
    pub(super) fn horse_bond_can_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, target: &mut (f64, f64, f64)) -> bool {
        let tame = l.horse.as_ref().expect("a horse").flag(2);
        if tame || e.rider.is_none() {
            return false;
        }
        let Some((x, y, z)) = self.target_finder(e, l, 5, 4, |w, x, y, z| w.animal_pathfinding_favor(x, y, z)) else { return false };
        *target = (x as f64, y as f64, z as f64);
        true
    }

    /// `HorseBondWithPlayerGoal.tick`: now and then (1 in 50) the horse either accepts a player rider (the temper against a
    /// roll below the maximum: it becomes tame, the hearts) or raises its temper by 5 and throws the rider off, angry.
    pub(super) fn horse_bond_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        if l.random.next_int_bounded(50) != 0 {
            return;
        }
        let rider = e.rider.expect("a rider");
        let name = match self.entity_map.get(&rider) {
            Some(Entity::Player(p)) => Some(p.name.clone()),
            _ => None,
        };
        if let Some(name) = name {
            let temper = l.horse.as_ref().expect("a horse").temper;
            let max = 100;
            if max > 0 && l.random.next_int_bounded(max) < temper {
                // bondWithPlayer: setOwnerName, setTame(true); the hearts
                let h = l.horse.as_mut().expect("a horse");
                h.owner = name;
                h.set_flag(2, true);
                self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 7 });
                return;
            }
            // addTemper(5)
            let h = l.horse.as_mut().expect("a horse");
            h.temper = (h.temper + 5).clamp(0, max);
        }
        // rider.startRiding(null); rider = null
        match self.entity_map.get(&rider).cloned() {
            Some(Entity::Player(mut pl)) => {
                self.player_start_riding(&mut pl, None);
                self.entity_map.insert(rider, Entity::Player(pl));
            }
            // Entity.startRiding(null) of a mob: the deltas cleared, the rider put on top of the horse (its own angles), the horse forgets it
            Some(Entity::PathMob(mut m)) => {
                m.base.riding_pitch_delta = 0.0;
                m.base.riding_yaw_delta = 0.0;
                let (yaw, pitch) = (m.base.yaw, m.living.pitch);
                Self::set_position_and_angles(&mut m.base, &mut m.living, e.x, e.shape.min_y + e.height as f64, e.z, yaw, pitch);
                m.base.vehicle = None;
                self.entity_map.insert(rider, Entity::PathMob(m));
            }
            _ => panic!("a bat thrown off a horse is not ported"),
        }
        e.rider = None;
        self.horse_angry_sound(e, l);
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 6 });
    }

    /// `HorseBaseEntity.putPlayerOnBack(player)`: the player takes the horse's angles, the horse stops eating and rearing,
    /// the player rides it.
    pub(super) fn horse_put_player_on_back(&mut self, p: &mut PlayerEntity, horse: u64) {
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&horse) else { panic!("no horse {horse}") };
        p.base.yaw = m.base.yaw;
        p.living.pitch = m.living.pitch;
        let h = m.living.horse.as_mut().expect("a horse");
        h.set_flag(32, false);
        h.set_flag(64, false);
        self.player_start_riding(p, Some(horse));
    }

    /// What a ridden horse reads of its rider: yaw, pitch, `sidewaysSpeed`, `forwardSpeed`.
    fn rider_controls(&self, rider: u64) -> (f32, f32, f32, f32) {
        match self.entity_map.get(&rider) {
            Some(Entity::Player(p)) => (p.base.yaw, p.living.pitch, p.living.sideways_speed, p.living.forward_speed),
            Some(Entity::PathMob(m)) => (m.base.yaw, m.living.pitch, m.living.sideways_speed, m.living.forward_speed),
            _ => panic!("a rider of a horse that is neither a player nor a path-finding mob (a bat: only a crafted Riding tag puts one there) is not ported"),
        }
    }

    /// `HorseBaseEntity.moveRelative(sideways, forwards)` of a horse that is ridden and saddled.
    pub(super) fn horse_ridden_travel(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        let rider = e.rider.expect("a rider");
        let (ryaw, rpitch, rside, rforward) = self.rider_controls(rider);
        e.yaw = ryaw;
        l.last_yaw = ryaw;
        l.pitch = rpitch * 0.5f32;
        // setRotation(yaw, pitch)
        e.yaw %= 360.0f32;
        l.pitch %= 360.0f32;
        l.head_yaw = e.yaw;
        l.body_yaw = e.yaw;
        let mut var8 = rside * 0.5f32;
        let mut var9 = rforward;
        if var9 <= 0.0f32 {
            var9 *= 0.25f32;
            l.horse.as_mut().expect("a horse").sound_ticks = 0;
        }
        {
            let h = l.horse.as_ref().expect("a horse");
            if e.on_ground && h.jump_strength == 0.0f32 && h.flag(64) && !h.jumping {
                var8 = 0.0f32;
                var9 = 0.0f32;
            }
        }
        let (js, in_air, jump_base) = {
            let h = l.horse.as_ref().expect("a horse");
            // (`RangedEntityAttribute(0.7, 0, 2)`)
            let value = crate::entity::compute_value(h.jump_base, &h.jump_mods);
            (h.jump_strength, h.in_air, value.clamp(0.0, 2.0))
        };
        if js > 0.0f32 && !in_air && e.on_ground {
            e.velocity_y = jump_base * js as f64;
            if let Some(amp) = l.effect_amplifier(super::effects::JUMP_BOOST) {
                // velocityY + (amplifier + 1) * 0.1F (the int times the float is a float, widened)
                e.velocity_y += ((amp + 1) as f32 * 0.1f32) as f64;
            }
            l.horse.as_mut().expect("a horse").in_air = true;
            e.velocity_dirty = true;
            if var9 > 0.0f32 {
                let var3 = sin(e.yaw * std::f32::consts::PI / 180.0f32);
                let var4 = cos(e.yaw * std::f32::consts::PI / 180.0f32);
                e.velocity_x += (-0.4f32 * var3 * js) as f64;
                e.velocity_z += (0.4f32 * var4 * js) as f64;
                self.living_sound(e, "mob.horse.jump", 0.4f32, 1.0f32);
            }
            l.horse.as_mut().expect("a horse").jump_strength = 0.0f32;
        }
        e.step_height = 1.0f32;
        l.speed_in_air = l.speed * 0.1f32;
        // (not a client) setSpeed(movement speed attribute): MobEntity.setSpeed sets the forward speed too
        l.speed = l.speed_attribute() as f32;
        l.forward_speed = l.speed;
        self.living_travel(e, l, var8, var9, None);
        if e.on_ground {
            let h = l.horse.as_mut().expect("a horse");
            h.jump_strength = 0.0f32;
            h.in_air = false;
        }
        l.last_walk_animation_speed = l.walk_animation_speed;
        let dx = e.x - l.last_x;
        let dz = e.z - l.last_z;
        let mut var7 = crate::math_helper::sqrt_d(dx * dx + dz * dz) * 4.0f32;
        if var7 > 1.0f32 {
            var7 = 1.0f32;
        }
        l.walk_animation_speed += (var7 - l.walk_animation_speed) * 0.4f32;
        l.walk_animation_progress += l.walk_animation_speed;
    }

    /// `HorseBaseEntity.setJumpStrength(strength)` (the client's `PlayerMovementActionPacket` 6) of the horse `horse`.
    pub fn horse_set_jump_strength(&mut self, horse: u64, strength: i32) {
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&horse) else { return };
        let h = m.living.horse.as_mut().expect("a horse");
        if h.flag(4) {
            let mut strength = strength;
            if strength < 0 {
                strength = 0;
            } else {
                h.jumping = true;
                Self::horse_update_anger(h);
            }
            if strength >= 90 {
                h.jump_strength = 1.0f32;
            } else {
                h.jump_strength = 0.4f32 + 0.4f32 * strength as f32 / 90.0f32;
            }
        }
    }

    /// The inventory's slot 0 set to a stack (`AnimalInventory.setItem`) and its listener (`onInventoryChanged`):
    /// `updateSaddle`, and past 20 ticks the leather sound for a new saddle.
    pub fn horse_put_saddle(&mut self, horse: u64, stack: Option<crate::item::ItemStack>) {
        self.horse_set_slot(horse, 0, stack);
    }
}
