//! Thrown projectiles (`ThrownEntity`: snowballs, eggs), bug-for-bug: their tick (block ray trace, the nearest entity
//! whose box grown by 0.3 the path clips, collision, drag 0.99 or 0.8 in water, gravity 0.03, yaw / pitch eased from
//! atan2) and the parts of `Entity.baseTick` they use (water splash with the entity's Random, fire, lava, the void).
//!
//! Not ported (panics): a throwable entering a nether portal, an egg hatching chickens (mobs), throwers.

use super::*;
use crate::entity::{Entity, ThrownEntity, ThrownKind};

impl World {
    /// `Entity.baseTick` for an entity that is not an item: `checkWaterCollisions` (the box lowered by 0.4 and shrunk by
    /// 0.001; entering water, unless on the first tick, draws a splash: 2 floats for the sound, then per particle 3 and
    /// 2 floats), the fire timer, lava, the void.
    pub(super) fn thrown_base_tick(&mut self, t: &mut ThrownEntity) {
        t.last_pitch = t.pitch;
        t.last_yaw = t.base.yaw;
        let b = t.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut t.base) {
            if !t.in_water && !t.base.first_tick {
                t.random.next_float();
                t.random.next_float();
                let n = 1.0f32 + t.base.width * 20.0f32;
                let mut k = 0;
                while (k as f32) < n {
                    t.random.next_float();
                    t.random.next_float();
                    t.random.next_float();
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    t.random.next_float();
                    t.random.next_float();
                    k += 1;
                }
            }
            t.base.fall_distance = 0.0;
            t.in_water = true;
            t.base.on_fire_timer = 0;
        } else {
            t.in_water = false;
        }
        if t.base.on_fire_timer > 0 {
            // takeDamage(ON_FIRE) does nothing to a throwable
            t.base.on_fire_timer -= 1;
        }
        let s = t.base.shape;
        let lava_box = crate::entity::Aabb::new(
            s.min_x + 0.1f32 as f64,
            s.min_y + 0.4f32 as f64,
            s.min_z + 0.1f32 as f64,
            s.max_x - 0.1f32 as f64,
            s.max_y - 0.4f32 as f64,
            s.max_z - 0.1f32 as f64,
        );
        if self.contains_material_pub(&lava_box, Material::Lava) {
            // takeLavaDamage: setOnFireFor(15)
            if t.base.on_fire_timer < 300 {
                t.base.on_fire_timer = 300;
            }
            t.base.fall_distance *= 0.5f32;
        }
        if t.base.y < -64.0 {
            t.base.removed = true;
        }
        t.base.fire_flag = t.base.on_fire_timer > 0;
        t.base.first_tick = false;
    }

    /// `ThrownEntity.tick`.
    pub(super) fn thrown_tick(&mut self, t: &mut ThrownEntity) {
        self.thrown_base_tick(t);
        if t.shake > 0 {
            t.shake -= 1;
        }
        if t.in_ground {
            if self.get_block(t.block_x, t.block_y, t.block_z) == t.in_block {
                t.ticks_in_block += 1;
                if t.ticks_in_block == 1200 {
                    t.base.removed = true;
                }
                return;
            }
            t.in_ground = false;
            t.base.velocity_x *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_y *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_z *= (t.random.next_float() * 0.2f32) as f64;
            t.ticks_in_block = 0;
            t.ticks_in_air = 0;
        } else {
            t.ticks_in_air += 1;
        }
        let from = (t.base.x, t.base.y, t.base.z);
        let mut to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        let block_hit = self.ray_trace(from, to);
        if let Some(h) = &block_hit {
            to = h.point;
        }
        // the nearest entity the path clips (no thrower: dispensed)
        let area = t.base.shape.expanded(t.base.velocity_x, t.base.velocity_y, t.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(t.base.id), &area) {
            let e = &self.entity_map[&id];
            if !e.has_collision() {
                continue;
            }
            let g = 0.3f32 as f64;
            if let Some(p) = e.base().shape.grown(g, g, g).clip(from, to) {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = Some(id);
                    best = d;
                }
            }
        }
        if hit_entity.is_some() || block_hit.is_some() {
            if hit_entity.is_some() {
                self.projectile_entity_hits += 1;
            } else {
                let h = block_hit.as_ref().unwrap();
                assert!(self.get_block(h.x, h.y, h.z) != 90, "a throwable entering a nether portal is not ported");
            }
            // onCollision: an entity is damaged (nothing happens to falling blocks or TNT); an egg may hatch
            if t.kind == ThrownKind::Egg {
                assert!(t.random.next_int_bounded(8) != 0, "an egg hatching chickens (mobs) is not ported");
            }
            t.base.removed = true;
        }
        t.base.x += t.base.velocity_x;
        t.base.y += t.base.velocity_y;
        t.base.z += t.base.velocity_z;
        let h = (t.base.velocity_x * t.base.velocity_x + t.base.velocity_z * t.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        t.base.yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * 180.0 / pi_f) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        while t.pitch - t.last_pitch < -180.0f32 {
            t.last_pitch -= 360.0f32;
        }
        while t.pitch - t.last_pitch >= 180.0f32 {
            t.last_pitch += 360.0f32;
        }
        while t.base.yaw - t.last_yaw < -180.0f32 {
            t.last_yaw -= 360.0f32;
        }
        while t.base.yaw - t.last_yaw >= 180.0f32 {
            t.last_yaw += 360.0f32;
        }
        t.pitch = t.last_pitch + (t.pitch - t.last_pitch) * 0.2f32;
        t.base.yaw = t.last_yaw + (t.base.yaw - t.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if t.in_water {
            drag = 0.8f32;
        }
        t.base.velocity_x *= drag as f64;
        t.base.velocity_y *= drag as f64;
        t.base.velocity_z *= drag as f64;
        t.base.velocity_y -= 0.03f32 as f64;
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        t.base.set_position(x, y, z);
    }

    /// `DispenseProjectileBehavior.dispenseItem` for snowballs and eggs: the projectile at the dispense position, aimed
    /// along the face (y + 0.1F) with force 1.1 and variation 6, added; one item used.
    pub(super) fn dispense_thrown(&mut self, kind: ThrownKind, x: i32, y: i32, z: i32, item: &mut crate::item::ItemStack) {
        let f = ((self.get_block_metadata(x, y, z) & 7) % 6) as usize;
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
        let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
        let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
        // constructed now: its Random takes the next entity seed (World::add_entity counts it)
        let mut t = ThrownEntity::new(kind, px, py, pz, self.entity_randoms);
        t.dispense(DX[f] as f64, (DY[f] as f32 + 0.1f32) as f64, DZ[f] as f64, 1.1f32, 6.0f32);
        self.add_entity(Entity::Thrown(t));
        item.size -= 1;
    }

    /// `ArrowEntity.tick`.
    pub(super) fn arrow_tick(&mut self, a: &mut crate::entity::ArrowEntity) {
        self.arrow_base_tick(a);
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        if a.last_pitch == 0.0 && a.last_yaw == 0.0 {
            let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
            a.last_yaw = a.base.yaw;
            a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
            a.last_pitch = a.pitch;
        }
        let id = self.get_block(a.block_x, a.block_y, a.block_z);
        if id > 0 {
            // updateShape, then getCollisionShape containing the arrow (open box)
            if let Some(b) = self.collision_shape(id, a.block_x, a.block_y, a.block_z) {
                let (x, y, z) = (a.base.x, a.base.y, a.base.z);
                if x > b.min_x && x < b.max_x && y > b.min_y && y < b.max_y && z > b.min_z && z < b.max_z {
                    a.in_ground = true;
                }
            }
        }
        if a.shake > 0 {
            a.shake -= 1;
        }
        if a.in_ground {
            let b = self.get_block(a.block_x, a.block_y, a.block_z);
            let m = self.get_block_metadata(a.block_x, a.block_y, a.block_z);
            if b == a.block && m == a.block_data {
                a.in_block_ticks += 1;
                if a.in_block_ticks == 1200 {
                    a.base.removed = true;
                }
            } else {
                a.in_ground = false;
                a.base.velocity_x *= (a.random.next_float() * 0.2f32) as f64;
                a.base.velocity_y *= (a.random.next_float() * 0.2f32) as f64;
                a.base.velocity_z *= (a.random.next_float() * 0.2f32) as f64;
                a.in_block_ticks = 0;
                a.in_air_ticks = 0;
            }
            return;
        }
        a.in_air_ticks += 1;
        let from = (a.base.x, a.base.y, a.base.z);
        let mut to = (a.base.x + a.base.velocity_x, a.base.y + a.base.velocity_y, a.base.z + a.base.velocity_z);
        let block_hit = self.ray_trace_ext(from, to, true);
        if let Some(h) = &block_hit {
            to = h.point;
        }
        let area = a.base.shape.expanded(a.base.velocity_x, a.base.velocity_y, a.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(a.base.id), &area) {
            let e = &self.entity_map[&id];
            if !e.has_collision() {
                continue;
            }
            let g = 0.3f32 as f64;
            if let Some(p) = e.base().shape.grown(g, g, g).clip(from, to) {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = Some(id);
                    best = d;
                }
            }
        }
        if hit_entity.is_some() {
            self.projectile_entity_hits += 1;
            // takeDamage of a falling block or a primed TNT is false: the arrow bounces back
            let v = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_y * a.base.velocity_y + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            let dmg = crate::math_helper::ceil_d(v as f64 * a.damage);
            if a.critical {
                a.random.next_int_bounded(dmg / 2 + 2);
            }
            assert!(a.base.on_fire_timer <= 0, "a burning arrow hitting an entity is not ported");
            a.base.velocity_x *= -0.1f32 as f64;
            a.base.velocity_y *= -0.1f32 as f64;
            a.base.velocity_z *= -0.1f32 as f64;
            a.base.yaw += 180.0f32;
            a.last_yaw += 180.0f32;
            a.in_air_ticks = 0;
        } else if let Some(h) = block_hit {
            a.block_x = h.x;
            a.block_y = h.y;
            a.block_z = h.z;
            a.block = self.get_block(h.x, h.y, h.z);
            a.block_data = self.get_block_metadata(h.x, h.y, h.z);
            a.base.velocity_x = (h.point.0 - a.base.x) as f32 as f64;
            a.base.velocity_y = (h.point.1 - a.base.y) as f32 as f64;
            a.base.velocity_z = (h.point.2 - a.base.z) as f32 as f64;
            let len = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_y * a.base.velocity_y + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            a.base.x -= a.base.velocity_x / len as f64 * 0.05f32 as f64;
            a.base.y -= a.base.velocity_y / len as f64 * 0.05f32 as f64;
            a.base.z -= a.base.velocity_z / len as f64 * 0.05f32 as f64;
            a.random.next_float(); // the hit sound's pitch
            a.in_ground = true;
            a.shake = 7;
            a.critical = false;
            if a.block != 0 {
                assert!(
                    !matches!(a.block, 70 | 72 | 147 | 148 | 132 | 143 | 28 | 90 | 119 | 46 | 30),
                    "an arrow hitting block {} (onEntityCollision) is not ported",
                    a.block
                );
            }
        }
        a.base.x += a.base.velocity_x;
        a.base.y += a.base.velocity_y;
        a.base.z += a.base.velocity_z;
        let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
        a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
        a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        while a.pitch - a.last_pitch < -180.0f32 {
            a.last_pitch -= 360.0f32;
        }
        while a.pitch - a.last_pitch >= 180.0f32 {
            a.last_pitch += 360.0f32;
        }
        while a.base.yaw - a.last_yaw < -180.0f32 {
            a.last_yaw -= 360.0f32;
        }
        while a.base.yaw - a.last_yaw >= 180.0f32 {
            a.last_yaw += 360.0f32;
        }
        a.pitch = a.last_pitch + (a.pitch - a.last_pitch) * 0.2f32;
        a.base.yaw = a.last_yaw + (a.base.yaw - a.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if a.in_water {
            drag = 0.8f32;
        }
        a.base.velocity_x *= drag as f64;
        a.base.velocity_y *= drag as f64;
        a.base.velocity_z *= drag as f64;
        a.base.velocity_y -= 0.05f32 as f64;
        let (x, y, z) = (a.base.x, a.base.y, a.base.z);
        a.base.set_position(x, y, z);
        let mut damage = Vec::new();
        self.check_block_collisions(&mut a.base, &mut damage); // damage does nothing to an arrow
    }

    /// `Entity.baseTick` for an arrow (as for throwables).
    fn arrow_base_tick(&mut self, a: &mut crate::entity::ArrowEntity) {
        let mut t = ThrownEntity::new(ThrownKind::Snowball, 0.0, 0.0, 0.0, 0);
        std::mem::swap(&mut t.base, &mut a.base);
        std::mem::swap(&mut t.random, &mut a.random);
        t.in_water = a.in_water;
        t.pitch = a.pitch;
        self.thrown_base_tick(&mut t);
        std::mem::swap(&mut t.base, &mut a.base);
        std::mem::swap(&mut t.random, &mut a.random);
        a.in_water = t.in_water;
        a.last_pitch = t.last_pitch;
        a.last_yaw = t.last_yaw;
    }

    /// The arrow dispense behaviour: an arrow (pickup 1) at the dispense position, aimed as the throwables.
    pub(super) fn dispense_arrow(&mut self, x: i32, y: i32, z: i32, item: &mut crate::item::ItemStack) {
        let f = ((self.get_block_metadata(x, y, z) & 7) % 6) as usize;
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
        let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
        let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
        let mut a = crate::entity::ArrowEntity::new(px, py, pz, self.entity_randoms);
        a.pickup = 1;
        a.dispense(DX[f] as f64, (DY[f] as f32 + 0.1f32) as f64, DZ[f] as f64, 1.1f32, 6.0f32);
        self.add_entity(Entity::Arrow(a));
        item.size -= 1;
    }
}
