//! `BoatEntity` (D160): the water physics (five buoyancy slices), the speed from the rider's forward input, breaking on
//! hard hits, damage and interaction, bug-for-bug. Riding itself is in `vehicles.rs`.

use super::*;
use crate::entity::{Aabb, BoatEntity, Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, wrap_degrees_d};

const BOAT_ITEM: i32 = 333;

impl World {
    /// `Entity.baseTick` of a boat: the portal step, the water check (`checkWaterCollisions`: the splash draws), fire and
    /// lava (not ported), the void.
    fn boat_base_tick(&mut self, b: &mut BoatEntity) -> bool {
        if !self.portal_resume {
            if let Some(v) = b.base.vehicle {
                if self.entity_map.get(&v).is_none_or(|e| e.base().removed) {
                    b.base.vehicle = None;
                }
            }
            b.last_x = b.base.x;
            b.last_y = b.base.y;
            b.last_z = b.base.z;
            b.last_pitch = b.pitch;
            b.last_yaw = b.base.yaw;
            if !self.empty_for_missing && Self::portal_step(&mut b.base, false, self.nether_allowed) {
                return true;
            }
        }
        // checkWaterCollisions
        let shape = b.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&shape, Material::Water, &mut b.base) {
            if !b.in_water && !b.base.first_tick {
                let v = &b.base;
                let sum = v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64;
                let mut vol = crate::math_helper::sqrt_d(sum) * 0.2f32;
                if vol > 1.0f32 {
                    vol = 1.0f32;
                }
                let pitch = 1.0f32 + (b.random.next_float() - b.random.next_float()) * 0.4f32;
                let (x, y, z) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);
                self.entity_notify(EntityEvent::Sound { name: "liquid.splash", x, y, z, volume: vol, pitch, except: None });
                self.water_entry_particles(&b.base, &b.random);
            }
            b.base.fall_distance = 0.0;
            b.in_water = true;
            b.base.on_fire_timer = 0;
        } else {
            b.in_water = false;
        }
        // Entity.baseTick: a burning boat (a boat is never fire-immune) takes `takeDamage(ON_FIRE, 1)` once a second
        if b.base.on_fire_timer > 0 {
            if b.base.on_fire_timer % 20 == 0 {
                self.boat_take_damage(b, 1.0f32, None);
            }
            b.base.on_fire_timer -= 1;
        }
        if self.is_in_lava(&b.base) {
            // takeLavaDamage: LAVA 4 (a boat's takeDamage ignores the source: damage + 40), on fire for 15 seconds (a boat wears
            // nothing: no fire protection); the fall halves
            if !b.base.immune_to_fire {
                self.boat_take_damage(b, 4.0f32, None);
                if b.base.on_fire_timer < 300 {
                    b.base.on_fire_timer = 300;
                }
            }
            b.base.fall_distance *= 0.5f32;
        }
        if b.base.y < self.void_y() {
            b.base.removed = true;
        }
        b.base.set_fire_flag(b.base.on_fire_timer > 0);
        b.base.first_tick = false;
        false
    }

    /// What `Entity.move` meant for a boat: the rider's fall (a boat has no fall of its own in 1.6.4), cactus and fire hurting it for 1, the
    /// portals, a burning boat put out by water or rain (`random.fizz` from its own Random). True when its tick ends (the end portal).
    pub(super) fn boat_move_after(&mut self, b: &mut BoatEntity, ops: Vec<crate::entity::HazardOp>, fizz: bool) -> bool {
        // Entity.checkFallDamage -> takeFallDamage: the rider takes the fall
        if b.base.landed_fall > 0.0 {
            if let Some(r) = b.base.rider {
                self.rider_take_fall_damage(r, b.base.landed_fall);
            }
        }
        for op in ops {
            match op {
                crate::entity::HazardOp::Cactus | crate::entity::HazardOp::Fire => {
                    self.boat_take_damage(b, 1.0, None);
                }
                // PortalBlock.onEntityCollision
                crate::entity::HazardOp::Portal => b.base.on_portal_block_collision(b.last_x, b.last_z),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1)
                    self.queue_end_portal_change(Entity::Boat(b.clone()));
                    b.base.removed = true;
                    return true;
                }
                // (NP4, unreachable: `check_block_collisions` pushes only Cactus, Portal and EndPortal and `move_tail_collide` Fire;
                // `Fizz` is made by `mobs.rs` alone and the boat passes `fizz` on its own)
                other => panic!("a boat meeting {other:?} is not ported"),
            }
        }
        // (`Entity.move` ends with the burning check: the damage of the blocks it touched came first)
        if fizz {
            // Entity.move: playSound("random.fizz", 0.7F, 1.6F + (r - r) * 0.4F) at its position less yOffset
            let pitch = 1.6f32 + (b.random.next_float() - b.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
        false
    }

    /// `BoatEntity.tick()` on the server.
    pub(super) fn boat_tick(&mut self, b: &mut BoatEntity) {
        if self.boat_base_tick(b) {
            // Entity.changeDimension: the boat as it is now goes over, this one is removed
            self.queue_dimension_change(Entity::Boat(b.clone()));
            b.base.removed = true;
            return;
        }
        self.portal_resume = false;
        // (`bp_leads`: a led boat is towed, or let go)
        self.boat_update_leash(b);
        if b.damaged_timer > 0 {
            b.damaged_timer -= 1;
            b.synced_touched |= 1;
        }
        if b.damage > 0.0 {
            b.damage -= 1.0;
            b.synced_touched |= 4;
        }
        b.last_x = b.base.x;
        b.last_y = b.base.y;
        b.last_z = b.base.z;
        // (`bp_boats`: the modern boat; the 1.6.4 one below is what the switch off keeps)
        if crate::bp_ext::boats::on(self.backports) {
            self.boat_modern_tick(b);
            return;
        }
        let slices = 5;
        let mut var2 = 0.0f64;
        for k in 0..slices {
            let s = b.base.shape;
            let y0 = s.min_y + (s.max_y - s.min_y) * k as f64 / slices as f64 - 0.125;
            let y1 = s.min_y + (s.max_y - s.min_y) * (k + 1) as f64 / slices as f64 - 0.125;
            let bx = Aabb::new(s.min_x, y0, s.min_z, s.max_x, y1, s.max_z);
            if self.contains_liquid_material(&bx, Material::Water) {
                var2 += 1.0 / slices as f64;
            }
        }
        let var23 = (b.base.velocity_x * b.base.velocity_x + b.base.velocity_z * b.base.velocity_z).sqrt();
        if var23 > 0.26249999999999996 {
            // the splash particles: nothing is sent, the draws are made
            let mut k = 0;
            while (k as f64) < 1.0 + var23 * 60.0 {
                b.random.next_float();
                b.random.next_int_bounded(2);
                b.random.next_boolean();
                k += 1;
            }
        }
        if var2 < 1.0 {
            let var24 = var2 * 2.0 - 1.0;
            b.base.velocity_y += 0.04f32 as f64 * var24;
        } else {
            if b.base.velocity_y < 0.0 {
                b.base.velocity_y /= 2.0;
            }
            b.base.velocity_y += 0.007f32 as f64;
        }
        if let Some(r) = self.rider_info(b.base.rider).filter(|r| r.living) {
            let var25 = r.forward_speed as f64;
            if var25 > 0.0 {
                let ang = r.yaw * std::f32::consts::PI / 180.0f32;
                let var29 = -mc_jvm::java_math::sin(ang as f64);
                let var36 = mc_jvm::java_math::cos(ang as f64);
                b.base.velocity_x += var29 * b.speed_boost * 0.05f32 as f64;
                b.base.velocity_z += var36 * b.speed_boost * 0.05f32 as f64;
            }
        }
        let mut var26 = (b.base.velocity_x * b.base.velocity_x + b.base.velocity_z * b.base.velocity_z).sqrt();
        if var26 > 0.35 {
            let var30 = 0.35 / var26;
            b.base.velocity_x *= var30;
            b.base.velocity_z *= var30;
            var26 = 0.35;
        }
        if var26 > var23 && b.speed_boost < 0.35 {
            b.speed_boost += (0.35 - b.speed_boost) / 35.0;
            if b.speed_boost > 0.35 {
                b.speed_boost = 0.35;
            }
        } else {
            b.speed_boost -= (b.speed_boost - 0.07) / 35.0;
            if b.speed_boost < 0.07 {
                b.speed_boost = 0.07;
            }
        }
        if b.base.on_ground {
            b.base.velocity_x *= 0.5;
            b.base.velocity_y *= 0.5;
            b.base.velocity_z *= 0.5;
        }
        let (vx, vy, vz) = (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z);
        b.base.in_water = b.in_water;
        b.pre_move_speed = var23;
        let (ops, fizz) = self.move_entity_ex(&mut b.base, vx, vy, vz, false, true);
        if self.boat_move_after(b, ops, fizz) {
            return;
        }
        self.boat_tick_rest(b, var23);
    }

    /// What `BoatEntity.tick()` does after `Entity.move` (`var23`: the speed before it): the drag, the crash, the angles, the push of the
    /// boats around, the snow and lily pads. It also runs on the old boat in the destination of an end portal ([`World::end_portal_tail`]).
    pub(super) fn boat_tick_rest(&mut self, b: &mut BoatEntity, var23: f64) {
        if !b.base.colliding_horizontally || var23 <= 0.2 {
            b.base.velocity_x *= 0.99f32 as f64;
            b.base.velocity_y *= 0.95f32 as f64;
            b.base.velocity_z *= 0.99f32 as f64;
        } else if !b.base.removed {
            b.base.removed = true;
            self.boat_detach_leash(b, true, true);
            let base = b.base.clone();
            for _ in 0..3 {
                self.entity_drop_stack(&base, ItemStack::new(5, 1, 0), 0.0);
            }
            for _ in 0..2 {
                self.entity_drop_stack(&base, ItemStack::new(280, 1, 0), 0.0);
            }
        }
        b.pitch = 0.0;
        let mut var33 = b.base.yaw as f64;
        let var37 = b.last_x - b.base.x;
        let var12 = b.last_z - b.base.z;
        if var37 * var37 + var12 * var12 > 0.001 {
            var33 = ((mc_jvm::strict_trig::atan2(var12, var37) * 180.0 / std::f64::consts::PI) as f32) as f64;
        }
        let mut var14 = wrap_degrees_d(var33 - b.base.yaw as f64);
        var14 = var14.clamp(-20.0, 20.0);
        b.base.yaw = (b.base.yaw as f64 + var14) as f32;
        b.base.yaw %= 360.0f32;
        b.pitch %= 360.0f32;
        self.boat_pushes_and_blocks(b);
    }

    /// The end of `BoatEntity.tick()`: the boats around are pushed, snow and lily pads in the way are cleared, a rider that is gone is forgotten.
    pub(super) fn boat_pushes_and_blocks(&mut self, b: &mut BoatEntity) {
        let g = 0.2f32 as f64;
        for id in self.entities_in_box(Some(b.base.id), &b.base.shape.grown(g, 0.0, g)) {
            if Some(id) != b.base.rider && matches!(self.entity_map.get(&id), Some(Entity::Boat(_))) {
                self.boat_push_boat(id, b);
            }
        }
        for k in 0..4 {
            let bx = floor_d(b.base.x + ((k % 2) as f64 - 0.5) * 0.8);
            let bz = floor_d(b.base.z + ((k / 2) as f64 - 0.5) * 0.8);
            for dy in 0..2 {
                let by = floor_d(b.base.y) + dy;
                let id = self.get_block(bx, by, bz);
                if id == 78 {
                    self.set_block_with_metadata(bx, by, bz, 0, 0, 3);
                } else if id == 111 {
                    // World.breakBlock(x, y, z, true): the break event (2001), the drops, the block removed
                    self.break_block_with_drops(bx, by, bz);
                }
            }
        }
        if let Some(r) = b.base.rider {
            if self.entity_map.get(&r).is_none_or(|e| e.base().removed) {
                b.base.rider = None;
            }
        }
    }

    /// `BoatEntity.lerpPositionAndAngles` (`handleEntityMove` / `handleEntityTeleport` on a client): an empty boat eases over `steps + 5`
    /// ticks; a ridden one only when it is more than a block from where the packet puts it (then 3 ticks); the velocity is the last
    /// `lerpVelocity`.
    pub fn boat_lerp_position_and_angles(b: &mut BoatEntity, x: f64, y: f64, z: f64, yaw: f32, pitch: f32, steps: i32) {
        if b.empty || (b.bp_modern && !b.bp_local) {
            b.lerp_steps = steps + 5;
        } else if b.bp_local && b.bp_modern {
            // (`bp_boats`: the local driver's client moves the boat; the server's place only matters when it is far away (a teleport))
            let (dx, dy, dz) = (x - b.base.x, y - b.base.y, z - b.base.z);
            if dx * dx + dy * dy + dz * dz <= crate::bp_ext::boats::CLIENT_KEEPS * crate::bp_ext::boats::CLIENT_KEEPS {
                return;
            }
            b.lerp_steps = 3;
        } else {
            let (dx, dy, dz) = (x - b.base.x, y - b.base.y, z - b.base.z);
            let d = dx * dx + dy * dy + dz * dz;
            if d <= 1.0 {
                return;
            }
            b.lerp_steps = 3;
        }
        b.lerp = (x, y, z, yaw as f64, pitch as f64);
        (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = b.lerp_velocity;
    }

    /// `BoatEntity.lerpVelocity` (`handleEntityVelocity` on a client).
    pub fn boat_lerp_velocity(b: &mut BoatEntity, v: (f64, f64, f64)) {
        b.lerp_velocity = v;
        (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = v;
    }

    /// `BoatEntity.tick()` on a multiplayer client (`world.isMultiplayer`): the water slices and the splash particles, then an empty
    /// boat eases towards the last position packet (and, when that is done, drifts on its velocity), a ridden one runs the physics of
    /// the server's tick (the speed from the rider's forward input) without the server-only parts (crash drops, boat pushes, snow and
    /// lily pads). `rider` is the rider's `(forwardSpeed, yaw)` when it is a living entity.
    pub fn boat_client_tick(&mut self, b: &mut BoatEntity, rider: Option<(f32, f32)>) -> Vec<crate::world::client_ticks::ClientParticle> {
        use crate::world::client_ticks::ClientParticle;
        let mut out = Vec::new();
        // Entity.baseTick: the previous values, the water (`checkWaterCollisions`; its sound and bubbles are not made here, only the
        // draws), the fire counter, the void. (The portal step is the server's.)
        b.last_x = b.base.x;
        b.last_y = b.base.y;
        b.last_z = b.base.z;
        b.last_pitch = b.pitch;
        b.last_yaw = b.base.yaw;
        let shape = b.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&shape, Material::Water, &mut b.base) {
            if !b.in_water && !b.base.first_tick {
                b.random.next_float();
                b.random.next_float();
                self.water_entry_particles(&b.base, &b.random);
            }
            b.base.fall_distance = 0.0;
            b.in_water = true;
            b.base.on_fire_timer = 0;
        } else {
            b.in_water = false;
        }
        if b.base.on_fire_timer > 0 {
            b.base.on_fire_timer -= 1;
        }
        if b.base.y < self.void_y() {
            b.base.removed = true;
        }
        b.base.first_tick = false;
        if b.damaged_timer > 0 {
            b.damaged_timer -= 1;
            b.synced_touched |= 1;
        }
        if b.damage > 0.0 {
            b.damage -= 1.0;
            b.synced_touched |= 4;
        }
        b.last_x = b.base.x;
        b.last_y = b.base.y;
        b.last_z = b.base.z;
        let slices = 5;
        let mut var2 = 0.0f64;
        for k in 0..slices {
            let s = b.base.shape;
            let y0 = s.min_y + (s.max_y - s.min_y) * k as f64 / slices as f64 - 0.125;
            let y1 = s.min_y + (s.max_y - s.min_y) * (k + 1) as f64 / slices as f64 - 0.125;
            let bx = Aabb::new(s.min_x, y0, s.min_z, s.max_x, y1, s.max_z);
            if self.contains_liquid_material(&bx, Material::Water) {
                var2 += 1.0 / slices as f64;
            }
        }
        let var23 = (b.base.velocity_x * b.base.velocity_x + b.base.velocity_z * b.base.velocity_z).sqrt();
        if var23 > 0.26249999999999996 {
            let a = b.base.yaw as f64 * std::f64::consts::PI / 180.0;
            let (var6, var8) = (mc_jvm::java_math::cos(a), mc_jvm::java_math::sin(a));
            let mut k = 0;
            while (k as f64) < 1.0 + var23 * 60.0 {
                let var11 = (b.random.next_float() * 2.0f32 - 1.0f32) as f64;
                let var13 = ((b.random.next_int_bounded(2) * 2 - 1) as f64) * 0.7;
                let v = (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z);
                if b.random.next_boolean() {
                    let x = b.base.x - var6 * var11 * 0.8 + var8 * var13;
                    let z = b.base.z - var8 * var11 * 0.8 - var6 * var13;
                    out.push(ClientParticle { name: "splash".into(), pos: (x, b.base.y - 0.125, z), vel: v });
                } else {
                    let x = b.base.x + var6 + var8 * var11 * 0.7;
                    let z = b.base.z + var8 - var6 * var11 * 0.7;
                    out.push(ClientParticle { name: "splash".into(), pos: (x, b.base.y - 0.125, z), vel: v });
                }
                k += 1;
            }
        }
        // (`bp_boats`: the boat the local player drives runs the modern physics here, every other one eases to the packets like an empty boat)
        let modern = crate::bp_ext::boats::on(self.backports);
        b.bp_modern = modern;
        if modern && b.bp_local && !b.empty {
            let (ops, _) = self.boat_modern_physics(b, Some(crate::bp_ext::boats::Input::from_ride(b.bp_keys.0, b.bp_keys.1)));
            if ops.contains(&crate::entity::HazardOp::Portal) {
                let facing = b.base.facing;
                b.base.on_portal_block_collision(b.last_x, b.last_z);
                b.base.facing = facing;
            }
            return out;
        }
        if b.empty || modern {
            if b.lerp_steps > 0 {
                let n = b.lerp_steps as f64;
                let (nx, ny, nz) = (b.base.x + (b.lerp.0 - b.base.x) / n, b.base.y + (b.lerp.1 - b.base.y) / n, b.base.z + (b.lerp.2 - b.base.z) / n);
                let var40 = wrap_degrees_d(b.lerp.3 - b.base.yaw as f64);
                b.base.yaw = (b.base.yaw as f64 + var40 / n) as f32;
                b.pitch = (b.pitch as f64 + (b.lerp.4 - b.pitch as f64) / n) as f32;
                b.lerp_steps -= 1;
                b.base.set_position(nx, ny, nz);
                b.base.yaw %= 360.0f32;
                b.pitch %= 360.0f32;
            } else {
                let (nx, ny, nz) = (b.base.x + b.base.velocity_x, b.base.y + b.base.velocity_y, b.base.z + b.base.velocity_z);
                b.base.set_position(nx, ny, nz);
                if b.base.on_ground {
                    b.base.velocity_x *= 0.5;
                    b.base.velocity_y *= 0.5;
                    b.base.velocity_z *= 0.5;
                }
                b.base.velocity_x *= 0.99f32 as f64;
                b.base.velocity_y *= 0.95f32 as f64;
                b.base.velocity_z *= 0.99f32 as f64;
            }
            return out;
        }
        if var2 < 1.0 {
            let var24 = var2 * 2.0 - 1.0;
            b.base.velocity_y += 0.04f32 as f64 * var24;
        } else {
            if b.base.velocity_y < 0.0 {
                b.base.velocity_y /= 2.0;
            }
            b.base.velocity_y += 0.007f32 as f64;
        }
        if let Some((forward, yaw)) = rider {
            let var25 = forward as f64;
            if var25 > 0.0 {
                let ang = yaw * std::f32::consts::PI / 180.0f32;
                let var29 = -mc_jvm::java_math::sin(ang as f64);
                let var36 = mc_jvm::java_math::cos(ang as f64);
                b.base.velocity_x += var29 * b.speed_boost * 0.05f32 as f64;
                b.base.velocity_z += var36 * b.speed_boost * 0.05f32 as f64;
            }
        }
        let mut var26 = (b.base.velocity_x * b.base.velocity_x + b.base.velocity_z * b.base.velocity_z).sqrt();
        if var26 > 0.35 {
            let var30 = 0.35 / var26;
            b.base.velocity_x *= var30;
            b.base.velocity_z *= var30;
            var26 = 0.35;
        }
        if var26 > var23 && b.speed_boost < 0.35 {
            b.speed_boost += (0.35 - b.speed_boost) / 35.0;
            if b.speed_boost > 0.35 {
                b.speed_boost = 0.35;
            }
        } else {
            b.speed_boost -= (b.speed_boost - 0.07) / 35.0;
            if b.speed_boost < 0.07 {
                b.speed_boost = 0.07;
            }
        }
        if b.base.on_ground {
            b.base.velocity_x *= 0.5;
            b.base.velocity_y *= 0.5;
            b.base.velocity_z *= 0.5;
        }
        let (vx, vy, vz) = (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z);
        // (the hazards a move meets - a cactus, fire - hurt a client's boat not at all: `takeDamage` is the server's, and the end
        // portal's `changeDimension` needs `!isMultiplayer`; a nether portal's `onPortalCollision` does run: with a cooldown it only
        // renews it, otherwise `inPortal` is set - and `facing` is not (`!isMultiplayer`); nothing on a client reads them back, its
        // `baseTick` has no portal step)
        let (ops, _) = self.move_entity_ex(&mut b.base, vx, vy, vz, false, true);
        if ops.contains(&crate::entity::HazardOp::Portal) {
            let facing = b.base.facing;
            b.base.on_portal_block_collision(b.last_x, b.last_z);
            b.base.facing = facing;
        }
        if !b.base.colliding_horizontally || var23 <= 0.2 {
            b.base.velocity_x *= 0.99f32 as f64;
            b.base.velocity_y *= 0.95f32 as f64;
            b.base.velocity_z *= 0.99f32 as f64;
        }
        b.pitch = 0.0;
        let mut var33 = b.base.yaw as f64;
        let var37 = b.last_x - b.base.x;
        let var12 = b.last_z - b.base.z;
        if var37 * var37 + var12 * var12 > 0.001 {
            var33 = ((mc_jvm::strict_trig::atan2(var12, var37) * 180.0 / std::f64::consts::PI) as f32) as f64;
        }
        let mut var14 = wrap_degrees_d(var33 - b.base.yaw as f64);
        var14 = var14.clamp(-20.0, 20.0);
        b.base.yaw = (b.base.yaw as f64 + var14) as f32;
        b.base.yaw %= 360.0f32;
        b.pitch %= 360.0f32;
        out
    }

    /// `rider.takeFallDamage(distance)` of a vehicle's rider: a player (none when it may fly) or a mob (`LivingEntity`, with
    /// the creeper fuse; a chicken, a golem, a bat and the like take none).
    pub(super) fn rider_take_fall_damage(&mut self, rider: u64, distance: f32) {
        // (a player stays in the map while it is hurt, the hurt copy replaces it: the fall may kill it, its inventory spills as
        // new entities, and the tracker offers them to every player of the world, this one among them, reading its position)
        if let Some(Entity::Player(mut p)) = self.entity_map.get(&rider).cloned() {
            self.player_take_fall_damage(&mut p, distance);
            self.entity_map.insert(rider, Entity::Player(p));
            return;
        }
        match self.entity_map.remove(&rider) {
            Some(Entity::Player(_)) => unreachable!("handled above"),
            Some(Entity::PathMob(mut m)) => {
                if m.living.fall_damage {
                    self.living_take_fall_damage(&mut m.base, &mut m.living, distance);
                    Self::animal_fall_reset(m.kind, &mut m.living, &mut m.in_love, &mut m.fast_movement_cooldown, &mut m.mob);
                }
                self.entity_map.insert(rider, Entity::PathMob(m));
            }
            Some(Entity::Bat(b)) => {
                // BatEntity.takeFallDamage: nothing
                self.entity_map.insert(rider, Entity::Bat(b));
            }
            Some(other) => {
                self.entity_map.insert(rider, other);
                // (NP4: every `startRiding` caller of vanilla is a `LivingEntity` - a player, `MinecartEntity.push`'s living pusher, the
                // spider's skeleton - except a crafted `Riding` compound of a spawner or a chunk, which can put an item on a boat)
                panic!("the fall of a rider that is not a living entity is not ported");
            }
            None => {}
        }
    }

    /// `World.containsLiquid(box, material)`: a block of the material whose surface reaches the box's bottom.
    pub(super) fn contains_liquid_material(&mut self, b: &Aabb, m: Material) -> bool {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    let id = self.get_block(x, y, z);
                    if id != 0 && crate::block::by_id(id).is_some_and(|p| p.material == m) {
                        let meta = self.get_block_metadata(x, y, z);
                        let mut top = (y + 1) as f64;
                        if meta < 8 {
                            top = (y + 1) as f64 - meta as f64 / 8.0;
                        }
                        if top >= b.min_y {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// `Entity.push(entity)` with `this` the boat `other` and `entity` the boat `b`.
    fn boat_push_boat(&mut self, other: u64, b: &mut BoatEntity) {
        let Some(Entity::Boat(o)) = self.entity_map.get_mut(&other) else { return };
        if b.base.rider == Some(o.base.id) || b.base.vehicle == Some(o.base.id) {
            // (entity.rider != this && entity.vehicle != this)
            return;
        }
        let dx = b.base.x - o.base.x;
        let dz = b.base.z - o.base.z;
        let mut d = crate::math_helper::abs_max(dx, dz);
        if d >= 0.01f32 as f64 {
            d = crate::math_helper::sqrt_d(d) as f64;
            let nx = dx / d;
            let nz = dz / d;
            let mut f = 1.0 / d;
            if f > 1.0 {
                f = 1.0;
            }
            let mut ddx = nx * f;
            let mut ddz = nz * f;
            ddx *= 0.05f32 as f64;
            ddz *= 0.05f32 as f64;
            ddx *= (1.0f32 - 0.0f32) as f64;
            ddz *= (1.0f32 - 0.0f32) as f64;
            o.base.velocity_x += -ddx;
            o.base.velocity_y += 0.0;
            o.base.velocity_z += -ddz;
            o.base.velocity_dirty = true;
            b.base.velocity_x += ddx;
            b.base.velocity_y += 0.0;
            b.base.velocity_z += ddz;
            b.base.velocity_dirty = true;
        }
    }

    /// `BoatEntity.takeDamage(source, amount)`: the swing; past 40 (or at once for a creative player) the boat is
    /// destroyed: its rider put back on it, a boat item dropped (not for a creative player), removed.
    pub fn boat_take_damage(&mut self, b: &mut BoatEntity, amount: f32, attacker: Option<&mut PlayerEntity>) -> bool {
        let creative = attacker.as_ref().is_some_and(|a| a.abilities.creative_mode);
        if b.base.invulnerable {
            return false;
        }
        if !b.base.removed {
            b.swing_direction = -b.swing_direction;
            b.synced_touched |= 2;
            if b.damaged_timer != 10 {
                b.synced_touched |= 1;
            }
            b.damaged_timer = 10;
            if amount * 10.0f32 != 0.0 {
                b.synced_touched |= 4;
            }
            b.damage += amount * 10.0f32;
            b.base.damaged = true;
            if creative || b.damage > 40.0f32 {
                if let Some(r) = b.base.rider {
                    self.rider_remount(r, b.base.id, b.base.network_id, attacker);
                }
                if !creative {
                    let base = b.base.clone();
                    self.entity_drop_stack(&base, ItemStack::new(BOAT_ITEM, 1, 0), 0.0);
                }
                // (`bp_leads`: the lead of a destroyed boat drops)
                self.boat_detach_leash(b, true, !creative);
                b.base.removed = true;
            }
        }
        true
    }

    /// `BoatEntity.interact(player)`.
    pub fn boat_interact(&mut self, p: &mut PlayerEntity, boat: u64) -> bool {
        let Some(Entity::Boat(b)) = self.entity_map.get(&boat) else { return false };
        if let Some(r) = b.base.rider {
            // (`bp_boats`: one rider, a player or an animal; a boat with anybody aboard is full)
            let full = if crate::bp_ext::boats::on(self.backports) { self.entity_map.contains_key(&r) } else { matches!(self.entity_map.get(&r), Some(Entity::Player(_))) };
            if full && r != p.base.id {
                return true;
            }
        }
        self.player_start_riding(p, Some(boat));
        true
    }
}

impl World {
    /// `BoatItem.startUsing(stack, world, player)` through `ServerPlayerInteractionManager.useItem`: the block (or water)
    /// the player looks at within 5 blocks, unless an entity is at the eyes; a boat is put on it where nothing is in the
    /// way. True when the stack changed (the caller sends the menu).
    pub fn player_use_boat(&mut self, p: &mut PlayerEntity) -> bool {
        self.player_use_boat_among(p, &[])
    }

    /// [`World::player_use_boat`] on a client world: `entities` are the shapes (and `hasCollision`) of the entities the server told about,
    /// which are not in this world's table; the boat is not added there (`if (!world.isMultiplayer)`), the stack is used all the same.
    pub fn player_use_boat_among(&mut self, p: &mut PlayerEntity, entities: &[(Aabb, bool)]) -> bool {
        let sel = p.selected_slot as usize;
        let mut stack = p.inventory.items[sel].take().expect("the held boat");
        let (old_size, old_damage) = (stack.size, stack.metadata);
        self.boat_item_start_using(p, &mut stack, entities);
        let changed = stack.size != old_size;
        if p.abilities.creative_mode && changed {
            super::tools::creative_use_item_restore(&mut stack, old_size, old_damage);
        }
        p.inventory.items[sel] = if stack.size == 0 { None } else { Some(stack) };
        changed
    }

    fn boat_item_start_using(&mut self, p: &mut PlayerEntity, stack: &mut ItemStack, entities: &[(Aabb, bool)]) {
        let t = 1.0f32;
        let pitch = p.living.last_pitch + (p.living.pitch - p.living.last_pitch) * t;
        let yaw = p.living.last_yaw + (p.base.yaw - p.living.last_yaw) * t;
        let x = p.living.last_x + (p.base.x - p.living.last_x) * t as f64;
        let y = p.living.last_y + (p.base.y - p.living.last_y) * t as f64 + 1.62 - p.base.eye_height as f64;
        let z = p.living.last_z + (p.base.z - p.living.last_z) * t as f64;
        let rad = (std::f64::consts::PI / 180.0) as f32;
        let pi = std::f64::consts::PI as f32;
        let c = crate::math_helper::cos;
        let s = crate::math_helper::sin;
        let v14 = c(-yaw * rad - pi);
        let v15 = s(-yaw * rad - pi);
        let v16 = -c(-pitch * rad);
        let v17 = s(-pitch * rad);
        let (v18, v19, v20) = (v15 * v16, v17, v14 * v16);
        let reach = 5.0f64;
        let to = (x + v18 as f64 * reach, y + v19 as f64 * reach, z + v20 as f64 * reach);
        // (`create(x, y, z)` and its `add`; after a hit `player.getLookVector(1.0F)`)
        self.vec3_pool.create_n(2);
        let (hit, start) = self.ray_trace_mutating((x, y, z), to, true, false);
        let Some(hit) = hit else { return };
        self.vec3_pool.create_n(1);
        // (World.rayTrace stepped the start vector along: the entity test below uses where it ended)
        let (x, y, z) = start;
        // player.getLookVector(1.0F): the current angles
        let lc = c(-p.base.yaw * rad - pi);
        let ls = s(-p.base.yaw * rad - pi);
        let lpc = -c(-p.living.pitch * rad);
        let lps = s(-p.living.pitch * rad);
        let (lx, ly, lz) = ((ls * lpc) as f64, lps as f64, (lc * lpc) as f64);
        let grow = 1.0f32 as f64;
        let area = p.base.shape.expanded(lx * reach, ly * reach, lz * reach).grown(grow, grow, grow);
        let mut inside = false;
        for id in self.entities_in_box(Some(p.base.id), &area) {
            let e = &self.entity_map[&id];
            if e.has_collision() {
                let r = 0.1f32 as f64;
                let bx = e.base().shape.grown(r, r, r);
                if x > bx.min_x && x < bx.max_x && y > bx.min_y && y < bx.max_y && z > bx.min_z && z < bx.max_z {
                    inside = true;
                }
            }
        }
        for (shape, collides) in entities {
            if *collides && area.intersects(shape) {
                let r = 0.1f32 as f64;
                let bx = shape.grown(r, r, r);
                if x > bx.min_x && x < bx.max_x && y > bx.min_y && y < bx.max_y && z > bx.min_z && z < bx.max_z {
                    inside = true;
                }
            }
        }
        if inside {
            return;
        }
        let (bx, mut by, bz) = (hit.x, hit.y, hit.z);
        if self.get_block(bx, by, bz) == 78 {
            by -= 1;
        }
        let mut boat = BoatEntity::new((bx as f32 + 0.5f32) as f64, (by as f32 + 1.0f32) as f64, (bz as f32 + 0.5f32) as f64, self.entity_randoms);
        boat.base.yaw = (((crate::math_helper::floor_d((p.base.yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3) - 1) * 90) as f32;
        if crate::bp_ext::boats::on(self.backports) {
            // (`bp_boats`: the boat faces where the player looks)
            boat.base.yaw = crate::bp_ext::boats::placement_heading(p.base.yaw);
            boat.last_yaw = boat.base.yaw;
        }
        let g = -0.1;
        let probe = boat.base.shape.grown(g, g, g);
        // (`BoatEntity.getCollisionAgainstShape`: the shape of every entity in the grown box; a client world's are `entities` and the player's)
        let g25 = 0.25;
        let near = probe.grown(g25, g25, g25);
        let outside = self.is_multiplayer
            && (entities.iter().any(|(s, _)| near.intersects(s) && s.intersects(&probe)) || (near.intersects(&p.base.shape) && p.base.shape.intersects(&probe)));
        if outside || !self.get_collisions_as(None, Some(2), &probe).is_empty() {
            // (constructed all the same: a network id and a Random seed were taken)
            self.entity_constructed_unused();
            return;
        }
        if !self.is_multiplayer {
            self.add_entity(Entity::Boat(boat));
        }
        if !p.abilities.creative_mode {
            stack.size -= 1;
        }
    }
}
