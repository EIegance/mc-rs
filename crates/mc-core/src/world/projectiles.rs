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
            if hit_entity.is_none() {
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
        let deg = 180.0 / (std::f64::consts::PI as f32) as f64;
        t.base.yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * deg) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * deg) as f32;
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
}
