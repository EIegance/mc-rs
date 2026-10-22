//! Firework rockets (`FireworksEntity`, D165): the flight (`tick`: the speed grows by 15 % a tick, rising ever faster),
//! the launch sound, the end of the flight (entity event 17, which only a client turns into particles), and the item
//! that launches one (`FireworksItem.useOn`; the dispenser's behaviour is in `dispense.rs`).
//!
//! Not ported (panic): step sounds of a rocket that touches the ground.

use super::*;
use crate::entity::{Entity, FireworkEntity, PlayerEntity};
use crate::item::ItemStack;

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `Entity.baseTick` of a rocket (the same as a throwable's): the water check (the splash draws from the entity's
    /// Random), the fire timer, lava, the void.
    pub(super) fn firework_base_tick(&mut self, t: &mut FireworkEntity) -> bool {
        if !self.portal_resume {
            t.last_pitch = t.pitch;
            t.last_yaw = t.base.yaw;
            // the portal step: true when `changeDimension` is due (the caller carries the rocket over)
            if !self.empty_for_missing && Self::portal_step(&mut t.base, false, self.nether_allowed) {
                return true;
            }
        }
        let b = t.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut t.base) {
            if !t.in_water && !t.base.first_tick {
                let v = &t.base;
                let sum = v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64;
                let mut vol = crate::math_helper::sqrt_d(sum) * 0.2f32;
                if vol > 1.0f32 {
                    vol = 1.0f32;
                }
                let pitch = 1.0f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
                self.living_sound(&t.base, "liquid.splash", vol, pitch);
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
            if t.base.on_fire_timer % 20 == 0 {
                // takeDamage(ON_FIRE, 1): Entity.takeDamage only marks it damaged (a velocity packet follows)
                t.base.damaged |= !t.base.invulnerable;
            }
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
            // takeLavaDamage: takeDamage(LAVA, 4) marks it damaged, setOnFireFor(15)
            t.base.damaged |= !t.base.invulnerable;
            if t.base.on_fire_timer < 300 {
                t.base.on_fire_timer = 300;
            }
            t.base.fall_distance *= 0.5f32;
        }
        if t.base.y < -64.0 {
            t.base.removed = true;
        }
        t.base.set_fire_flag(t.base.on_fire_timer > 0);
        t.base.first_tick = false;
        false
    }

    /// `FireworksEntity.tick`.
    pub(super) fn firework_tick(&mut self, f: &mut FireworkEntity) {
        let (lx, lz) = (f.base.x, f.base.z);
        if self.firework_base_tick(f) {
            // Entity.changeDimension: the rocket as it is now goes over, this one is removed
            self.queue_dimension_change(Entity::Firework(f.clone()));
            f.base.removed = true;
            return;
        }
        self.portal_resume = false;
        f.base.velocity_x *= 1.15;
        f.base.velocity_z *= 1.15;
        f.base.velocity_y += 0.04;
        let (vx, vy, vz) = (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z);
        // (`makesSteps()` is true: the step logic only plays a sound for a block under it once `distanceMoved` passes
        // `blocksWalkedOn`, which the horizontal flight of a rocket does not reach near a block)
        f.base.in_water = f.in_water;
        let (damage, fizz) = self.move_entity_ex(&mut f.base, vx, vy, vz, false, true);
        self.firework_move_after(f, damage, fizz, lx, lz);
    }

    /// What `Entity.move` did to a rocket on the way (as `item_move_after`), then the rest of its tick. The rest also runs on the removed
    /// old rocket in the destination of an end portal ([`World::end_portal_tail`]).
    pub(super) fn firework_move_after(&mut self, f: &mut FireworkEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) {
        if self.firework_move_ops(f, damage, fizz, lx, lz) {
            return;
        }
        self.firework_tail(f);
    }

    /// What `Entity.move` did to a rocket on the way (the same when a piston moves it): true when it touched an end portal block (the transfer is
    /// queued, the rocket is removed and goes no further).
    pub(super) fn firework_move_ops(&mut self, f: &mut FireworkEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) -> bool {
        // takeDamage of a rocket (fire, lava): Entity.takeDamage marks it damaged and nothing else
        let mut hurt = false;
        let mut crossed = false;
        for op in damage {
            match op {
                // PortalBlock.onEntityCollision
                crate::entity::HazardOp::Portal => f.base.on_portal_block_collision(lx, lz),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1); the rest of the tick runs in the destination
                    crossed = true;
                    break;
                }
                _ => hurt = true,
            }
        }
        if hurt {
            f.base.damaged = true;
        }
        if crossed {
            self.queue_end_portal_change(Entity::Firework(f.clone()));
            f.base.removed = true;
            return true;
        }
        if fizz {
            // Entity.move: an entity on fire put out by water or rain plays `random.fizz` (0.7, 1.6 + (r - r) * 0.4) from
            // its own Random, at its position less yOffset (as `orb_sound`); D203 follow-up, not yet oracle-checked
            let pitch = 1.6f32 + (f.random.next_float() - f.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (f.base.x, f.base.y - f.base.eye_height as f64, f.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
        false
    }

    /// What `FireworksEntity.tick` does after its move: the angles from the velocity, the launch sound at age 0, the age. It also
    /// runs on the removed old rocket in the End after `changeDimension(1)` (see `Net::transfer_to_end`).
    pub fn firework_tail(&mut self, f: &mut FireworkEntity) {
        let h = (f.base.velocity_x * f.base.velocity_x + f.base.velocity_z * f.base.velocity_z).sqrt() as f32;
        f.base.yaw = (mc_jvm::strict_trig::atan2(f.base.velocity_x, f.base.velocity_z) * 180.0 / PI_F) as f32;
        f.pitch = (mc_jvm::strict_trig::atan2(f.base.velocity_y, h as f64) * 180.0 / PI_F) as f32;
        while f.pitch - f.last_pitch < -180.0f32 {
            f.last_pitch -= 360.0f32;
        }
        while f.pitch - f.last_pitch >= 180.0f32 {
            f.last_pitch += 360.0f32;
        }
        while f.base.yaw - f.last_yaw < -180.0f32 {
            f.last_yaw -= 360.0f32;
        }
        while f.base.yaw - f.last_yaw >= 180.0f32 {
            f.last_yaw += 360.0f32;
        }
        f.pitch = f.last_pitch + (f.pitch - f.last_pitch) * 0.2f32;
        f.base.yaw = f.last_yaw + (f.base.yaw - f.last_yaw) * 0.2f32;
        if f.age == 0 {
            let (x, y, z) = (f.base.x, f.base.y - f.base.eye_height as f64, f.base.z);
            self.entity_notify(EntityEvent::Sound { name: "fireworks.launch", x, y, z, volume: 3.0f32, pitch: 1.0f32, except: None });
        }
        f.age += 1;
        if f.age > f.max_age {
            self.entity_notify(EntityEvent::Status { entity: f.base.network_id, status: 17 });
            f.base.removed = true;
        }
    }

    /// `FireworksItem.useOn`: a rocket at the clicked point (the block plus the click's offsets), the stack one fewer
    /// (not in creative; the rocket's shared stack shows it). Always true on the server.
    #[allow(clippy::too_many_arguments)]
    pub fn firework_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, fx: f32, fy: f32, fz: f32) -> bool {
        // (`if (!world.isMultiplayer) {...return true} else return false`: the client's world makes no rocket)
        if self.is_multiplayer {
            return false;
        }
        let rocket = FireworkEntity::new((x as f32 + fx) as f64, (y as f32 + fy) as f64, (z as f32 + fz) as f64, Some(stack), self.entity_randoms);
        let rid = self.add_entity_id(Entity::Firework(rocket));
        if !p.abilities.creative_mode {
            stack.size -= 1;
        }
        self.firework_share_item(rid, stack);
        true
    }

    /// The rocket keeps the very stack it was made from (`syncedData.update(8, item)`): once the creator has used one up,
    /// the entity's synced item shows the new size (the tracker sends it with the dirty entry on its first look; the
    /// spawn packets went out with the size before).
    pub(super) fn firework_share_item(&mut self, id: Option<u64>, stack: &ItemStack) {
        let Some(id) = id else { return };
        // (while the tracker has not yet seen the rocket added - a packet handler is running - the new size waits for it)
        if self.entity_events.contains(&EntityEvent::Added(id)) {
            self.pending_rocket_items.push((id, stack.clone()));
            return;
        }
        if let Some(Entity::Firework(f)) = self.entity_map.get_mut(&id) {
            if f.item.is_some() {
                f.item = Some(stack.clone());
            }
        }
    }
}
