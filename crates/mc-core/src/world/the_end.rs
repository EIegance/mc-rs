//! The End, part I (D163): end portal frames and eyes of ender (`EnderEyeItem.useOn` / `startUsing`, `EnderEyeEntity`),
//! the end portal block's collision, and ender crystals (`EnderCrystalEntity`).
//!
//! Not ported (panics): an end portal block touched by anything but a player, an eye used with a menu open.
#![allow(clippy::too_many_arguments)]

use super::*;
use crate::entity::{Aabb, CrystalEntity, EnderEyeEntity, Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, sqrt_d};

const PI_F: f64 = std::f32::consts::PI as f64;
/// `Facings.X_OFFSET`, `Z_OFFSET`, `CLOCKWISE`.
const X_OFFSET: [i32; 4] = [0, -1, 0, 1];
const Z_OFFSET: [i32; 4] = [1, 0, -1, 0];
const CLOCKWISE: [usize; 4] = [1, 2, 3, 0];
const FRAME: i32 = 120;
const END_PORTAL: i32 = 119;

/// `EndPortalFrameBlock.hasEye(metadata)`.
pub fn frame_has_eye(metadata: i32) -> bool {
    metadata & 4 != 0
}

impl World {
    /// `EnderEyeItem.useOn(stack, player, world, x, y, z, face, ...)`: an eye into a frame without one (metadata + 4, the
    /// comparators told, the stack one smaller, sixteen smoke particles' draws from `Item.random`), and when the frame
    /// completes a ring of twelve the nine portal blocks.
    pub(super) fn ender_eye_use_on(&mut self, _p: &mut PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, _face: i32) -> bool {
        let block = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if block != FRAME || frame_has_eye(meta) {
            return false;
        }
        if self.is_multiplayer {
            return true;
        }
        self.set_block_metadata(x, y, z, meta + 4, 2);
        self.update_neighbor_comparators(x, y, z, FRAME);
        stack.size -= 1;
        {
            let r = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned");
            for _ in 0..16 {
                // addParticle("smoke", x + (5.0F + nextFloat * 6.0F) / 16.0F, y + 0.8125F, z + (5.0F + nextFloat * 6.0F) / 16.0F, 0, 0, 0)
                r.next_float();
                r.next_float();
            }
        }
        let facing = (meta & 3) as usize;
        let mut first = 0;
        let mut last = 0;
        let mut seen = false;
        let mut complete = true;
        let along = CLOCKWISE[facing];
        for i in -2..=2 {
            let bx = x + X_OFFSET[along] * i;
            let bz = z + Z_OFFSET[along] * i;
            if self.get_block(bx, y, bz) == FRAME {
                let m = self.get_block_metadata(bx, y, bz);
                if !frame_has_eye(m) {
                    complete = false;
                    break;
                }
                last = i;
                if !seen {
                    first = i;
                    seen = true;
                }
            }
        }
        if complete && last == first + 2 {
            for i in first..=last {
                let mut bx = x + X_OFFSET[along] * i;
                let mut bz = z + Z_OFFSET[along] * i;
                bx += X_OFFSET[facing] * 4;
                bz += Z_OFFSET[facing] * 4;
                let b = self.get_block(bx, y, bz);
                let m = self.get_block_metadata(bx, y, bz);
                if b != FRAME || !frame_has_eye(m) {
                    complete = false;
                    break;
                }
            }
            let mut i = first - 1;
            while i <= last + 1 {
                for j in 1..=3 {
                    let mut bx = x + X_OFFSET[along] * i;
                    let mut bz = z + Z_OFFSET[along] * i;
                    bx += X_OFFSET[facing] * j;
                    bz += Z_OFFSET[facing] * j;
                    let b = self.get_block(bx, y, bz);
                    let m = self.get_block_metadata(bx, y, bz);
                    if b != FRAME || !frame_has_eye(m) {
                        complete = false;
                        break;
                    }
                }
                i += 4;
            }
            if complete {
                for i in first..=last {
                    for j in 1..=3 {
                        let mut bx = x + X_OFFSET[along] * i;
                        let mut bz = z + Z_OFFSET[along] * i;
                        bx += X_OFFSET[facing] * j;
                        bz += Z_OFFSET[facing] * j;
                        self.set_block_with_metadata(bx, y, bz, END_PORTAL, 0, 2);
                    }
                }
            }
        }
        true
    }

    /// `EndPortalFrameBlock.addCollisions`: the base (0.8125 high), and with an eye the pillar on it; the bounds are left at
    /// the base's (`resetShape`).
    pub(super) fn end_frame_collisions(&mut self, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let meta = self.get_block_metadata(x, y, z);
        let mut boxes: Vec<[f32; 6]> = vec![[0.0, 0.0, 0.0, 1.0, 0.8125, 1.0]];
        if frame_has_eye(meta) {
            boxes.push([0.3125, 0.8125, 0.3125, 0.6875, 1.0, 0.6875]);
        }
        for s in boxes {
            let c = Aabb::new(x as f64 + s[0] as f64, y as f64 + s[1] as f64, z as f64 + s[2] as f64, x as f64 + s[3] as f64, y as f64 + s[4] as f64, z as f64 + s[5] as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        }
        self.block_bounds.insert(FRAME, [0.0, 0.0, 0.0, 1.0, 0.8125, 1.0]);
    }

    /// `EnderEyeItem.startUsing(stack, world, player)`: unless the player looks at an end portal frame, an `EnderEyeEntity`
    /// flies from the player's eyes towards the nearest stronghold (if the world knows one): the sound, the world event
    /// 1002, one eye fewer outside creative. True when the stack changed.
    pub fn player_use_ender_eye(&mut self, p: &mut PlayerEntity) -> bool {
        if let Some(h) = self.player_use_target(p, false) {
            if self.get_block(h.x, h.y, h.z) == FRAME {
                return false;
            }
        }
        let Some((tx, ty, tz)) = self.find_nearest_stronghold(p.base.x as i32, p.base.y as i32, p.base.z as i32) else { return false };
        let mut e = EnderEyeEntity::new(p.base.x, p.base.y + 1.62 - p.base.eye_height as f64, p.base.z, self.entity_randoms);
        // setTarget(x, y, z)
        let (dx, dz) = (tx as f64 - e.base.x, tz as f64 - e.base.z);
        let dist = sqrt_d(dx * dx + dz * dz);
        if dist > 12.0f32 {
            e.target = (e.base.x + dx / dist as f64 * 12.0, e.base.y + 8.0, e.base.z + dz / dist as f64 * 12.0);
        } else {
            e.target = (tx as f64, ty as f64, tz as f64);
        }
        e.lifespan = 0;
        e.drops_item = e.random.next_int_bounded(5) > 0;
        self.add_entity(Entity::EnderEye(e));
        let r = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned");
        let pitch = 0.4f32 / (r.next_float() * 0.4f32 + 0.8f32);
        let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
        self.entity_notify(EntityEvent::Sound { name: "random.bow", x, y, z, volume: 0.5f32, pitch, except: None });
        self.entity_notify(EntityEvent::WorldEvent { event: 1002, x: p.base.x as i32, y: p.base.y as i32, z: p.base.z as i32, data: 0, except: None });
        if !p.abilities.creative_mode {
            let sel = p.selected_slot as usize;
            let st = p.inventory.items[sel].as_mut().expect("the held stack");
            st.size -= 1;
            if st.size == 0 {
                p.inventory.items[sel] = None;
            }
            return true;
        }
        false
    }

    /// `Entity.baseTick` of an eye of ender: the water check (the splash's sound and draws from its Random), the fire,
    /// lava, the void, the fire flag.
    pub(super) fn ender_eye_base_tick(&mut self, e: &mut EnderEyeEntity) {
        e.last_pitch = e.pitch;
        e.last_yaw = e.base.yaw;
        let b = e.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut e.base) {
            if !e.in_water && !e.base.first_tick {
                let v = &e.base;
                let mut volume = sqrt_d(v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64) * 0.2f32;
                if volume > 1.0f32 {
                    volume = 1.0f32;
                }
                let pitch = 1.0f32 + (e.random.next_float() - e.random.next_float()) * 0.4f32;
                // (a client's projectile: `Entity.playSound` is silent there, S2; the draws above are made)
                if !self.remote_mob_move {
                    self.entity_notify(EntityEvent::Sound { name: "liquid.splash", x: e.base.x, y: e.base.y - e.base.eye_height as f64, z: e.base.z, volume, pitch, except: None });
                }
                let n = 1.0f32 + e.base.width * 20.0f32;
                let mut k = 0;
                while (k as f32) < n {
                    e.random.next_float();
                    e.random.next_float();
                    e.random.next_float();
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    e.random.next_float();
                    e.random.next_float();
                    k += 1;
                }
            }
            e.base.fall_distance = 0.0;
            e.in_water = true;
            e.base.on_fire_timer = 0;
        } else {
            e.in_water = false;
        }
        if e.base.on_fire_timer > 0 {
            if e.base.immune_to_fire {
                e.base.on_fire_timer -= 4;
                if e.base.on_fire_timer < 0 {
                    e.base.on_fire_timer = 0;
                }
            } else {
                if e.base.on_fire_timer % 20 == 0 {
                    // Entity.takeDamage(ON_FIRE, 1): markDamaged
                    e.base.damaged = true;
                }
                e.base.on_fire_timer -= 1;
            }
        }
        let s = e.base.shape;
        let lava_box = crate::entity::Aabb::new(
            s.min_x + 0.1f32 as f64,
            s.min_y + 0.4f32 as f64,
            s.min_z + 0.1f32 as f64,
            s.max_x - 0.1f32 as f64,
            s.max_y - 0.4f32 as f64,
            s.max_z - 0.1f32 as f64,
        );
        if self.contains_material_pub(&lava_box, Material::Lava) {
            if !e.base.immune_to_fire {
                e.base.damaged = true;
                if e.base.on_fire_timer < 300 {
                    e.base.on_fire_timer = 300;
                }
            }
            e.base.fall_distance *= 0.5f32;
        }
        if e.base.y < -64.0 {
            e.base.removed = true;
        }
        e.base.set_fire_flag(e.base.on_fire_timer > 0);
        e.base.first_tick = false;
    }

    /// `EnderEyeEntity.tick()`.
    pub(super) fn ender_eye_tick(&mut self, e: &mut EnderEyeEntity) {
        self.ender_eye_base_tick(e);
        e.base.x += e.base.velocity_x;
        e.base.y += e.base.velocity_y;
        e.base.z += e.base.velocity_z;
        let h = sqrt_d(e.base.velocity_x * e.base.velocity_x + e.base.velocity_z * e.base.velocity_z);
        e.base.yaw = (mc_jvm::strict_trig::atan2(e.base.velocity_x, e.base.velocity_z) * 180.0 / PI_F) as f32;
        e.pitch = (mc_jvm::strict_trig::atan2(e.base.velocity_y, h as f64) * 180.0 / PI_F) as f32;
        while e.pitch - e.last_pitch < -180.0f32 {
            e.last_pitch -= 360.0f32;
        }
        while e.pitch - e.last_pitch >= 180.0f32 {
            e.last_pitch += 360.0f32;
        }
        while e.base.yaw - e.last_yaw < -180.0f32 {
            e.last_yaw -= 360.0f32;
        }
        while e.base.yaw - e.last_yaw >= 180.0f32 {
            e.last_yaw += 360.0f32;
        }
        e.pitch = e.last_pitch + (e.pitch - e.last_pitch) * 0.2f32;
        e.base.yaw = e.last_yaw + (e.base.yaw - e.last_yaw) * 0.2f32;
        let dx = e.target.0 - e.base.x;
        let dz = e.target.2 - e.base.z;
        let dist = (dx * dx + dz * dz).sqrt() as f32;
        let angle = mc_jvm::strict_trig::atan2(dz, dx) as f32;
        let mut speed = h as f64 + (dist - h) as f64 * 0.0025;
        if dist < 1.0f32 {
            speed *= 0.8;
            e.base.velocity_y *= 0.8;
        }
        e.base.velocity_x = mc_jvm::java_math::cos(angle as f64) * speed;
        e.base.velocity_z = mc_jvm::java_math::sin(angle as f64) * speed;
        if e.base.y < e.target.1 {
            e.base.velocity_y += (1.0 - e.base.velocity_y) * 0.015f32 as f64;
        } else {
            e.base.velocity_y += (-1.0 - e.base.velocity_y) * 0.015f32 as f64;
        }
        if !e.in_water {
            // addParticle("portal", x - vx * 0.25 + nextDouble * 0.6 - 0.3, y - vy * 0.25 - 0.5, z - vz * 0.25 + nextDouble * 0.6 - 0.3, ...)
            e.random.next_double();
            e.random.next_double();
        }
        let (x, y, z) = (e.base.x, e.base.y, e.base.z);
        e.base.set_position(x, y, z);
        e.lifespan += 1;
        if e.lifespan > 80 {
            e.base.removed = true;
            if e.drops_item {
                let it = crate::entity::ItemEntity::new(x, y, z, ItemStack::new(381, 1, 0));
                self.add_entity(Entity::Item(it));
            } else {
                // doEvent(2003, (int) Math.round(x), ...): JDK 8's round is floor(a + 0.5)
                let r = |v: f64| (v + 0.5).floor() as i32;
                self.entity_notify(EntityEvent::WorldEvent { event: 2003, x: r(x), y: r(y), z: r(z), data: 0, except: None });
            }
        }
    }

    /// `EnderCrystalEntity.tick()`: it burns where it stands (fire is set in the block its position is in, unless it is there).
    pub(super) fn crystal_tick(&mut self, c: &mut CrystalEntity) {
        c.render_ticks += 1;
        c.data_countdown = c.explosion_countdown;
        let (x, y, z) = (floor_d(c.base.x), floor_d(c.base.y), floor_d(c.base.z));
        if self.get_block(x, y, z) != 51 {
            self.set_block_with_metadata(x, y, z, 51, 0, 3);
        }
    }

    /// `PlayerEntity.attack(crystal)`: the attack damage attribute, the crystal explodes (`takeDamage` is true); the sprint
    /// knockback, the overkill stat and `setLastAttackedMob` follow; nothing that needs a living target (the critical hit,
    /// enchantments, the weapon's wear, the damage stat); the fatigue.
    pub(super) fn player_attack_crystal(&mut self, p: &mut PlayerEntity, target: u64) {
        let dmg = crate::entity::attribute_value(p.attack_base, &p.attack_mods) as f32;
        let mut knockback = 0;
        if p.base.sprinting {
            knockback += 1;
        }
        if dmg > 0.0 {
            // (the player is out of the map while its packet is handled; the blast must find it there)
            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));
            let hit = self.crystal_take_damage(target);
            if let Some(Entity::Player(q)) = self.entity_map.remove(&p.base.id) {
                *p = *q;
            }
            if hit {
                if knockback > 0 {
                    let a = p.base.yaw * std::f32::consts::PI / 180.0f32;
                    if let Some(e) = self.entity_map.get_mut(&target) {
                        let b = e.base_mut();
                        b.velocity_x += (-crate::math_helper::sin(a) * knockback as f32 * 0.5f32) as f64;
                        b.velocity_y += 0.1;
                        b.velocity_z += (crate::math_helper::cos(a) * knockback as f32 * 0.5f32) as f64;
                        b.velocity_dirty = true;
                    }
                    p.base.velocity_x *= 0.6;
                    p.base.velocity_z *= 0.6;
                    Self::player_set_sprinting(p, false);
                }
                if dmg >= 18.0f32 {
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + 25, amount: 1 });
                }
                p.living.last_attacked_mob = Some(target);
                p.living.last_attack_time = p.base.ticks;
            }
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + 0.3f32).min(40.0f32);
            }
        }
    }

    /// `EnderCrystalEntity.takeDamage(source, amount)` of the crystal `id` in the map (damage by anything): it explodes with
    /// power 6 (destructive, no fire) and is gone. True (the damage is taken).
    pub fn crystal_take_damage(&mut self, id: u64) -> bool {
        let Some(Entity::Crystal(c)) = self.entity_map.get_mut(&id) else { return false };
        if c.base.invulnerable {
            return false;
        }
        if !c.base.removed {
            c.explosion_countdown = 0;
            c.base.removed = true;
            let (x, y, z) = (c.base.x, c.base.y, c.base.z);
            self.explode_ext(None, x, y, z, 6.0f32, true);
        }
        true
    }
}
