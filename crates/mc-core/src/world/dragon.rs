//! The ender dragon (`EnderDragonEntity` with its seven `EnderDragonPart`s, D163), bug-for-bug: the flight (`mobTick`: the
//! target, the turn, the velocity, the 64-segment history that places the head, the body, the wings and the tail), the
//! crystals that heal it, flinging and hurting what its wings and head touch, the blocks its head and body destroy, the
//! damage routed through its parts (a body part takes a quarter plus one; any hit makes it look for a new point to fly to),
//! and the 200 ticks of its death with the experience, the global sound and the exit portal.
//!
//! The parts are not entities of the world's map: `entities_in_box` offers them as pseudo ids ([`dragon_part_id`]) right
//! after the dragon, as `WorldChunk.getEntities` does, and the player's packets name them by the network ids that follow
//! the dragon's own.
//!
//! Not ported (panics): the dragon hurting a mob (only players are).
#![allow(clippy::too_many_arguments)]

use super::mobs::Attacker;
use super::mining::PlayerDamage;
use super::*;
use crate::entity::{Aabb, DragonState, Entity, EntityBase, LivingBase, PathMob, PlayerEntity};
use crate::math_helper::{cos, floor_d, sin, sqrt_d, wrap_degrees_d, wrap_degrees_f};

const PI_F: f32 = std::f32::consts::PI;
const PI_FD: f64 = std::f32::consts::PI as f64;

/// The pseudo id of part `k` of the dragon `id` (the parts' network ids follow the dragon's).
pub fn dragon_part_id(id: u64, k: usize) -> u64 {
    id + ((k as u64 + 1) << 32)
}

/// The dragon and the part of a pseudo id.
pub fn dragon_part_of(id: u64) -> Option<(u64, usize)> {
    if id >> 32 != 0 {
        Some((id & 0xFFFF_FFFF, (id >> 32) as usize - 1))
    } else {
        None
    }
}

/// What damaged a dragon part: `source.getAttacker() instanceof PlayerEntity || source.isExplosive()` lets the damage through.
#[derive(Clone, Copy, Debug)]
pub enum DragonDamage {
    /// `DamageSource.explosion(explosion)`: its attacker is `Explosion.getSource()` (a TNT's igniter, a creeper), none for a crystal or
    /// an unlit TNT.
    Explosion(Option<Attacker>),
    /// `DamageSource.player(player)`.
    Player(Attacker),
    /// Anything else: the dragon turns away and takes nothing.
    Other,
}

/// `Vec3d.normalize()` of a vector: the length is a float (`MathHelper.sqrt`), a vector shorter than 1.0E-4 becomes zero.
fn normalize(x: f64, y: f64, z: f64) -> (f64, f64, f64) {
    let len = sqrt_d(x * x + y * y + z * z) as f64;
    if len < 1.0E-4 {
        (0.0, 0.0, 0.0)
    } else {
        (x / len, y / len, z / len)
    }
}

/// `EnderDragonEntity.getSegmentProperties(segment, tickDelta 1.0F)`: yaw, y and (always 0) of an earlier tick.
fn segment_properties(d: &DragonState, health: f32, segment: i32) -> [f64; 3] {
    let mut tick_delta = 1.0f32;
    if health <= 0.0 {
        tick_delta = 0.0f32;
    }
    tick_delta = 1.0f32 - tick_delta;
    let a = ((d.latest_segment - segment) & 63) as usize;
    let b = ((d.latest_segment - segment - 1) & 63) as usize;
    let mut out = [0.0f64; 3];
    let mut v = d.segments[a][0];
    let mut w = wrap_degrees_d(d.segments[b][0] - v);
    out[0] = v + w * tick_delta as f64;
    v = d.segments[a][1];
    w = d.segments[b][1] - v;
    out[1] = v + w * tick_delta as f64;
    out[2] = d.segments[a][2] + (d.segments[b][2] - d.segments[a][2]) * tick_delta as f64;
    out
}

impl World {
    /// `getSegmentProperties(segment, 1.0F)` for the client's copy of the dragon.
    pub(super) fn dragon_segment_properties(d: &DragonState, health: f32, segment: i32) -> [f64; 3] {
        segment_properties(d, health, segment)
    }

    /// The crystals (`getEntitiesOfType(EnderCrystalEntity.class, box)`) in the chunk lists' order: the loaded chunks within 2
    /// blocks of the box, section by section (this method clamps the sections differently from `getEntities`).
    fn crystals_in_box(&self, b: &Aabb) -> Vec<u64> {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let mut out = Vec::new();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                if !self.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                let Some(s) = self.entity_sections.get(&(cx, cz)) else { continue };
                let mut y0 = floor_d((b.min_y - 2.0) / 16.0);
                let mut y1 = floor_d((b.max_y + 2.0) / 16.0);
                if y0 < 0 {
                    y0 = 0;
                } else if y0 >= 16 {
                    y0 = 15;
                }
                if y1 >= 16 {
                    y1 = 15;
                } else if y1 < 0 {
                    y1 = 0;
                }
                for list in &s[y0 as usize..=y1 as usize] {
                    for en in list {
                        let id = en.id;
                        if let Some(Entity::Crystal(c)) = self.entity_map.get(&id) {
                            if c.base.shape.intersects(b) {
                                out.push(id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// `EnderDragonEntity.tickEndCrystalInteraction()`.
    fn dragon_crystal_interaction(&mut self, c: &mut PathMob, d: &mut DragonState) {
        if let Some(cid) = d.connected_crystal {
            let removed = self.entity_map.get(&cid).is_none_or(|e| e.base().removed);
            if removed {
                // takeDamage(head, DamageSource.explosion(null), 10.0F)
                self.dragon_hit_part(c, d, crate::entity::DRAGON_HEAD, DragonDamage::Explosion(None), 10.0f32);
                d.connected_crystal = None;
            } else if c.base.ticks % 10 == 0 && c.living.health < c.living.max_health {
                c.living.health = crate::math_helper::clamp_f(c.living.health + 1.0f32, 0.0, c.living.max_health);
            }
        }
        if c.living.random.next_int_bounded(10) == 0 {
            let g = 32.0f32 as f64;
            let b = c.base.shape.grown(g, g, g);
            let mut best: Option<u64> = None;
            let mut best_d = f64::MAX;
            for id in self.crystals_in_box(&b) {
                let e = self.entity_map[&id].base();
                let (dx, dy, dz) = (e.x - c.base.x, e.y - c.base.y, e.z - c.base.z);
                let dist = dx * dx + dy * dy + dz * dz;
                if dist < best_d {
                    best_d = dist;
                    best = Some(id);
                }
            }
            d.connected_crystal = best;
        }
    }

    /// `EnderDragonEntity.chooseTarget()`.
    fn dragon_choose_target(&mut self, c: &mut PathMob, d: &mut DragonState) {
        d.needs_new_target = false;
        let r = &c.living.random;
        if r.next_int_bounded(2) == 0 && !self.player_ids.is_empty() {
            let k = r.next_int_bounded(self.player_ids.len() as i32) as usize;
            d.target = Some(self.player_ids[k]);
        } else {
            loop {
                d.target_x = 0.0;
                d.target_y = (70.0f32 + r.next_float() * 50.0f32) as f64;
                d.target_z = 0.0;
                d.target_x += (r.next_float() * 120.0f32 - 60.0f32) as f64;
                d.target_z += (r.next_float() * 120.0f32 - 60.0f32) as f64;
                let (dx, dy, dz) = (c.base.x - d.target_x, c.base.y - d.target_y, c.base.z - d.target_z);
                if dx * dx + dy * dy + dz * dz > 100.0 {
                    break;
                }
            }
            d.target = None;
        }
    }

    /// `EnderDragonEntity.destroyBlocks(box)`: every block in the box but obsidian, end stone and bedrock is removed (with
    /// mobGriefing; those three, with it off all, make the result true); a removal draws the particle's position.
    fn dragon_destroy_blocks(&mut self, c: &mut PathMob, b: Aabb) -> bool {
        let (x0, y0, z0) = (floor_d(b.min_x), floor_d(b.min_y), floor_d(b.min_z));
        let (x1, y1, z1) = (floor_d(b.max_x), floor_d(b.max_y), floor_d(b.max_z));
        let mut blocked = false;
        let mut removed = false;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let id = self.get_block(x, y, z);
                    if id != 0 {
                        if id != 49 && id != 121 && id != 7 && !crate::fallback::is_placeholder_block(id) && self.mob_griefing {
                            removed = self.set_block_with_metadata(x, y, z, 0, 0, 3) || removed;
                        } else {
                            blocked = true;
                        }
                    }
                }
            }
        }
        if removed {
            let r = &c.living.random;
            r.next_float();
            r.next_float();
            r.next_float();
        }
        blocked
    }

    /// `EnderDragonEntity.flingMobs(entities)`.
    fn dragon_fling(&mut self, d: &DragonState, ids: Vec<u64>) {
        let body = d.parts[crate::entity::DRAGON_BODY].shape;
        let cx = (body.min_x + body.max_x) / 2.0;
        let cz = (body.min_z + body.max_z) / 2.0;
        for id in ids {
            let Some(e) = self.entity_map.get_mut(&id) else { continue };
            if matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)) {
                let b = e.base_mut();
                let (dx, dz) = (b.x - cx, b.z - cz);
                let dist2 = dx * dx + dz * dz;
                // Entity.addVelocity
                b.velocity_x += mc_jvm::java_math::div(dx, dist2) * 4.0;
                b.velocity_y += 0.2f32 as f64;
                b.velocity_z += mc_jvm::java_math::div(dz, dist2) * 4.0;
                b.velocity_dirty = true;
            }
        }
    }

    /// `EnderDragonEntity.damageMobs(entities)`: `takeDamage(DamageSource.mob(dragon), 10)` for every living entity.
    fn dragon_damage_mobs(&mut self, c: &PathMob, ids: Vec<u64>) {
        for id in ids {
            match self.entity_map.get(&id) {
                Some(Entity::Player(p)) => {
                    // (the player stays in the map while it is hurt: the hurt copy replaces it)
                    let mut p = p.clone();
                    self.player_take_damage(&mut p, PlayerDamage::Mob { id: c.base.id, x: c.base.x, z: c.base.z }, 10.0f32);
                    self.entity_map.insert(id, Entity::Player(p));
                }
                Some(Entity::PathMob(_)) => {
                    // (the dragon itself is not in the list; its parts take nothing here)
                    let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                    let by = Attacker { id: c.base.id, x: c.base.x, y: c.base.y, z: c.base.z, player: false, living: true, looting: 0 };
                    self.pathmob_take_damage_src(&mut m, Some(by), 10.0f32, false);
                    self.entity_map.insert(id, Entity::PathMob(m));
                }
                Some(Entity::Bat(_)) => {
                    let Some(Entity::Bat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                    let by = Attacker { id: c.base.id, x: c.base.x, y: c.base.y, z: c.base.z, player: false, living: true, looting: 0 };
                    Self::living_take_damage_from(self, &mut b.base, &mut b.living, 10.0f32, false, false, Some(&mut b.roosting), Some(by));
                    self.entity_map.insert(id, Entity::Bat(b));
                }
                _ => {}
            }
        }
    }

    /// The target player's `x`, `z` and `shape.minY`.
    /// `None` when the object is gone from the bounded table of left-the-world objects (the caller then uses the last position it read).
    fn dragon_target_position(&self, id: u64) -> Option<(f64, f64, f64)> {
        self.entity_or_ghost(id).map(|e| (e.base().x, e.base().z, e.base().shape.min_y))
    }

    /// `EnderDragonEntity.mobTick()` (server side).
    pub(super) fn dragon_mob_tick(&mut self, c: &mut PathMob) {
        let mut d = c.living.dragon.take().expect("the dragon's state");
        d.last_wing_position = d.wing_position;
        if c.living.health <= 0.0 {
            let r = &c.living.random;
            r.next_float();
            r.next_float();
            r.next_float();
            c.living.dragon = Some(d);
            return;
        }
        self.dragon_crystal_interaction(c, &mut d);
        let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
        let wing = 0.2f32 / (sqrt_d(vx * vx + vz * vz) * 10.0f32 + 1.0f32);
        let wing = wing * (mc_jvm::java_math::pow(2.0, c.base.velocity_y) as f32);
        if d.restrict_movement {
            d.wing_position += wing * 0.5f32;
        } else {
            d.wing_position += wing;
        }
        c.base.yaw = wrap_degrees_f(c.base.yaw);
        if d.latest_segment < 0 {
            for s in d.segments.iter_mut() {
                s[0] = c.base.yaw as f64;
                s[1] = c.base.y;
            }
        }
        d.latest_segment += 1;
        if d.latest_segment == 64 {
            d.latest_segment = 0;
        }
        let ls = d.latest_segment as usize;
        d.segments[ls][0] = c.base.yaw as f64;
        d.segments[ls][1] = c.base.y;
        // the flight
        let dx = d.target_x - c.base.x;
        let dy = d.target_y - c.base.y;
        let dz = d.target_z - c.base.z;
        let dist2 = dx * dx + dy * dy + dz * dz;
        if let Some(t) = d.target {
            let found = self.dragon_target_position(t);
            if found.is_some() {
                d.target_last = found;
            }
            // (an object that was never read and is gone keeps the previous target position: nothing else is known)
            let (tx, tz, tmin_y) = d.target_last.unwrap_or((d.target_x, d.target_z, d.target_y));
            d.target_x = tx;
            d.target_z = tz;
            let (ddx, ddz) = (d.target_x - c.base.x, d.target_z - c.base.z);
            let hyp = (ddx * ddx + ddz * ddz).sqrt();
            let mut h = 0.4f32 as f64 + hyp / 80.0 - 1.0;
            if h > 10.0 {
                h = 10.0;
            }
            d.target_y = tmin_y + h;
        } else {
            d.target_x += c.living.random.next_gaussian() * 2.0;
            d.target_z += c.living.random.next_gaussian() * 2.0;
        }
        if d.needs_new_target || dist2 < 100.0 || dist2 > 22500.0 || c.base.colliding_horizontally || c.base.colliding_vertically {
            self.dragon_choose_target(c, &mut d);
        }
        let mut climb = mc_jvm::java_math::div(dy, sqrt_d(dx * dx + dz * dz) as f64);
        let limit = 0.6f32 as f64;
        if climb < -limit {
            climb = -limit;
        }
        if climb > limit {
            climb = limit;
        }
        c.base.velocity_y += climb * 0.1f32 as f64;
        c.base.yaw = wrap_degrees_f(c.base.yaw);
        let aim = 180.0 - mc_jvm::strict_trig::atan2(dx, dz) * 180.0 / PI_FD;
        let mut turn = wrap_degrees_d(aim - c.base.yaw as f64);
        turn = turn.clamp(-50.0, 50.0);
        // (`create(..).normalize()` three times a tick: the way to the target, the way it faces, the way it moves)
        self.vec3_pool.create_n(4);
        let to_target = normalize(d.target_x - c.base.x, d.target_y - c.base.y, d.target_z - c.base.z);
        let facing = normalize(sin(c.base.yaw * PI_F / 180.0f32) as f64, c.base.velocity_y, -cos(c.base.yaw * PI_F / 180.0f32) as f64);
        let dot = facing.0 * to_target.0 + facing.1 * to_target.1 + facing.2 * to_target.2;
        let mut align = ((dot + 0.5) as f32) / 1.5f32;
        if align < 0.0f32 {
            align = 0.0f32;
        }
        c.living.rotation_speed *= 0.8f32;
        let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
        let slow_f = sqrt_d(vx * vx + vz * vz) * 1.0f32 + 1.0f32;
        let mut slow_d = (vx * vx + vz * vz).sqrt() * 1.0 + 1.0;
        if slow_d > 40.0 {
            slow_d = 40.0;
        }
        c.living.rotation_speed = (c.living.rotation_speed as f64 + turn * (0.7f32 as f64 / slow_d / slow_f as f64)) as f32;
        c.base.yaw += c.living.rotation_speed * 0.1f32;
        let f21 = (2.0 / (slow_d + 1.0)) as f32;
        let f22 = 0.06f32;
        Self::update_velocity(&mut c.base, 0.0f32, -1.0f32, f22 * (align * f21 + (1.0f32 - f21)));
        let (vx, vy, vz) = (c.base.velocity_x, c.base.velocity_y, c.base.velocity_z);
        if d.restrict_movement {
            Self::move_no_clip(&mut c.base, vx * 0.8f32 as f64, vy * 0.8f32 as f64, vz * 0.8f32 as f64);
        } else {
            Self::move_no_clip(&mut c.base, vx, vy, vz);
        }
        self.vec3_pool.create_n(2);
        let heading = normalize(c.base.velocity_x, c.base.velocity_y, c.base.velocity_z);
        let along = heading.0 * facing.0 + heading.1 * facing.1 + heading.2 * facing.2;
        let mut damp = ((along + 1.0) as f32) / 2.0f32;
        damp = 0.8f32 + 0.15f32 * damp;
        c.base.velocity_x *= damp as f64;
        c.base.velocity_z *= damp as f64;
        c.base.velocity_y *= 0.91f32 as f64;
        // the parts
        c.living.body_yaw = c.base.yaw;
        use crate::entity::{DRAGON_BODY, DRAGON_HEAD, DRAGON_LEFT_WING, DRAGON_RIGHT_WING, DRAGON_TAIL_BASE, DRAGON_TAIL_END, DRAGON_TAIL_MIDDLE};
        for (k, w, h) in [
            (DRAGON_HEAD, 3.0f32, 3.0f32),
            (DRAGON_TAIL_BASE, 2.0, 2.0),
            (DRAGON_TAIL_MIDDLE, 2.0, 2.0),
            (DRAGON_TAIL_END, 2.0, 2.0),
            (DRAGON_BODY, 5.0, 3.0),
            (DRAGON_RIGHT_WING, 4.0, 2.0),
            (DRAGON_LEFT_WING, 4.0, 3.0),
        ] {
            d.parts[k].width = w;
            d.parts[k].height = h;
        }
        let health = c.living.health;
        let pitch_a = (segment_properties(&d, health, 5)[1] - segment_properties(&d, health, 10)[1]) as f32 * 10.0f32 / 180.0f32 * PI_F;
        let f3 = cos(pitch_a);
        let f36 = -sin(pitch_a);
        let f5 = c.base.yaw * PI_F / 180.0f32;
        let f38 = sin(f5);
        let f7 = cos(f5);
        let (x, y, z) = (c.base.x, c.base.y, c.base.z);
        // (each part's `tick()` - `Entity.baseTick`: a burning part takes its fire damage - runs before the part is placed)
        self.dragon_part_tick(c, &mut d, DRAGON_BODY);
        d.parts[DRAGON_BODY].place(x + (f38 * 0.5f32) as f64, y, z - (f7 * 0.5f32) as f64);
        self.dragon_part_tick(c, &mut d, DRAGON_RIGHT_WING);
        d.parts[DRAGON_RIGHT_WING].place(x + (f7 * 4.5f32) as f64, y + 2.0, z + (f38 * 4.5f32) as f64);
        self.dragon_part_tick(c, &mut d, DRAGON_LEFT_WING);
        d.parts[DRAGON_LEFT_WING].place(x - (f7 * 4.5f32) as f64, y + 2.0, z - (f38 * 4.5f32) as f64);
        if c.living.damaged_timer == 0 {
            let id = c.base.id;
            let rw = d.parts[DRAGON_RIGHT_WING].shape.grown(4.0, 2.0, 4.0).moved(0.0, -2.0, 0.0);
            let list = self.entities_in_box(Some(id), &rw);
            self.dragon_fling(&d, list);
            let lw = d.parts[DRAGON_LEFT_WING].shape.grown(4.0, 2.0, 4.0).moved(0.0, -2.0, 0.0);
            let list = self.entities_in_box(Some(id), &lw);
            self.dragon_fling(&d, list);
            let hd = d.parts[DRAGON_HEAD].shape.grown(1.0, 1.0, 1.0);
            let list = self.entities_in_box(Some(id), &hd);
            self.dragon_damage_mobs(c, list);
        }
        let seg5 = segment_properties(&d, health, 5);
        let seg0 = segment_properties(&d, health, 0);
        let hy = c.base.yaw * PI_F / 180.0f32 - c.living.rotation_speed * 0.01f32;
        let f43 = sin(hy);
        let f45 = cos(hy);
        self.dragon_part_tick(c, &mut d, DRAGON_HEAD);
        d.parts[DRAGON_HEAD].place(x + (f43 * 5.5f32 * f3) as f64, y + (seg0[1] - seg5[1]) * 1.0 + (f36 * 5.5f32) as f64, z - (f45 * 5.5f32 * f3) as f64);
        for k in 0..3 {
            let part = [DRAGON_TAIL_BASE, DRAGON_TAIL_MIDDLE, DRAGON_TAIL_END][k];
            let seg = segment_properties(&d, health, 12 + k as i32 * 2);
            let wrapped = wrap_degrees_d(seg[0] - seg5[0]) as f32;
            let f47 = c.base.yaw * PI_F / 180.0f32 + wrapped * PI_F / 180.0f32 * 1.0f32;
            let f48 = sin(f47);
            let f49 = cos(f47);
            let f50 = 1.5f32;
            let f52 = (k as f32 + 1.0f32) * 2.0f32;
            self.dragon_part_tick(c, &mut d, part);
            d.parts[part].place(
                x - ((f38 * f50 + f48 * f52) * f3) as f64,
                y + (seg[1] - seg5[1]) * 1.0 - ((f52 + f50) * f36) as f64 + 1.5,
                z + ((f7 * f50 + f49 * f52) * f3) as f64,
            );
        }
        let head_box = d.parts[DRAGON_HEAD].shape;
        let a = self.dragon_destroy_blocks(c, head_box);
        let body_box = d.parts[DRAGON_BODY].shape;
        let b = self.dragon_destroy_blocks(c, body_box);
        d.restrict_movement = a | b;
        c.living.dragon = Some(d);
    }

    /// `Entity.tick()` (`baseTick`, server side) of the dragon's part `k`, as `EnderDragonEntity.mobTick` calls it before placing the
    /// part: a burning part (`setOnFireFor` by a fireball) takes `DamageSource.ON_FIRE` for 1 whenever its timer is a multiple of 20
    /// (`EnderDragonPart.takeDamage` -> the dragon turns), then the timer runs down. A part in water splashes and is put out
    /// (`checkWaterCollisions`); a part in lava takes `LAVA` for 4 (the dragon turns) and burns for 15 s; below y -64 `voidTick` only marks the part
    /// removed (nothing reads that). The portal steps are not reached (`inPortal` stays false).
    fn dragon_part_tick(&mut self, c: &mut PathMob, d: &mut DragonState, k: usize) {
        // checkWaterCollisions: the part as a plain entity (its box, its velocity the current pushes, its Random, its flags)
        let mut e = crate::entity::EntityBase::new();
        e.id = u64::MAX;
        {
            let p = &d.parts[k];
            (e.x, e.y, e.z) = (p.x, p.y, p.z);
            e.width = p.width;
            e.height = p.height;
            e.shape = p.shape;
            (e.velocity_x, e.velocity_y, e.velocity_z) = p.velocity;
            e.first_tick = p.first_tick;
            e.on_fire_timer = p.fire;
        }
        {
            let p = &mut d.parts[k];
            self.check_water_collisions(&mut e, &mut p.in_water, &p.random, true);
            p.velocity = (e.velocity_x, e.velocity_y, e.velocity_z);
            p.fire = e.on_fire_timer;
        }
        // (Entity.baseTick in order: the water, the fire timer, lava, the void)
        let fire = d.parts[k].fire;
        if fire > 0 {
            if fire % 20 == 0 {
                self.dragon_hit_part(c, d, k, DragonDamage::Other, 1.0f32);
            }
            d.parts[k].fire -= 1;
        }
        // isInLava: the box shrunk by (0.1F, 0.4F, 0.1F); takeLavaDamage (the part is not immune to fire): takeDamage(LAVA, 4.0F) turns the
        // dragon like any damage that is not a player's or an explosion's, then setOnFireFor(15) (a part wears no fire protection)
        let hot = d.parts[k].shape.grown(-0.1f32 as f64, -0.4f32 as f64, -0.1f32 as f64);
        if self.contains_material_pub(&hot, Material::Lava) {
            self.dragon_hit_part(c, d, k, DragonDamage::Other, 4.0f32);
            if d.parts[k].fire < 300 {
                d.parts[k].fire = 300;
            }
        }
        // `y < -64.0` (false for a NaN, which a part placed from a dragon that never found its segments can have): voidTick is
        // `remove()`, which only sets the part's `removed` flag - nothing reads it (parts are found by their boxes and ids)
        d.parts[k].first_tick = false;
    }

    /// `part.setOnFireFor(seconds)` of the dragon `id`'s part `k` (a living entity's armour would shorten it; a part wears none).
    pub(super) fn dragon_part_set_on_fire_for(&mut self, id: u64, k: usize, seconds: i32) {
        if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
            if let Some(d) = m.living.dragon.as_mut() {
                let ticks = seconds * 20;
                if d.parts[k].fire < ticks {
                    d.parts[k].fire = ticks;
                }
            }
        }
    }

    /// `EnderDragonEntity.takeDamage(part, source, amount)`: a part but the head takes a quarter plus one; the dragon turns
    /// towards a point just ahead of it (three floats from its Random) and drops its target; damage from a player or an
    /// explosion goes on to `damageDragon`. Always true. The dragon (`c`) is out of the world's map.
    pub(super) fn dragon_hit_part(&mut self, c: &mut PathMob, d: &mut DragonState, part: usize, source: DragonDamage, mut amount: f32) -> bool {
        if part != crate::entity::DRAGON_HEAD {
            amount = amount / 4.0f32 + 1.0f32;
        }
        let a = c.base.yaw * PI_F / 180.0f32;
        let s = sin(a);
        let co = cos(a);
        let r = &c.living.random;
        d.target_x = c.base.x + (s * 5.0f32) as f64 + ((r.next_float() - 0.5f32) * 2.0f32) as f64;
        d.target_y = c.base.y + (r.next_float() * 3.0f32) as f64 + 1.0;
        d.target_z = c.base.z - (co * 5.0f32) as f64 + ((r.next_float() - 0.5f32) * 2.0f32) as f64;
        d.target = None;
        match source {
            DragonDamage::Player(at) => {
                self.dragon_damage(c, d, Some(at), amount);
            }
            DragonDamage::Explosion(at) => {
                c.living.damage_flags = crate::entity::DamageFlags::EXPLOSIVE;
                self.dragon_damage(c, d, at, amount);
            }
            DragonDamage::Other => {}
        }
        true
    }

    /// `EnderDragonEntity.damageDragon(source, amount)`: `LivingEntity.takeDamage` (the dragon's own `takeDamage` refuses).
    fn dragon_damage(&mut self, c: &mut PathMob, d: &mut DragonState, attacker: Option<Attacker>, amount: f32) -> bool {
        // (the living damage code refuses while the state is in place: the entity's own `takeDamage` is `false`; the state is
        // out of `c.living` whenever this runs)
        let _ = d;
        assert!(c.living.dragon.is_none());
        Self::living_take_damage_from(self, &mut c.base, &mut c.living, amount, false, false, None, attacker)
    }

    /// A part of the dragon `id` (in the map) damaged from outside (an explosion, a player): the dragon is taken out of the
    /// map for the call. False when the dragon is gone.
    pub fn dragon_part_take_damage(&mut self, id: u64, part: usize, source: DragonDamage, amount: f32) -> bool {
        let Some(Entity::PathMob(mut c)) = self.entity_map.remove(&id) else { return false };
        let mut d = c.living.dragon.take().expect("the dragon's state");
        let r = self.dragon_hit_part_with(&mut c, &mut d, part, source, amount);
        c.living.dragon = Some(d);
        self.entity_map.insert(id, Entity::PathMob(c));
        r
    }

    fn dragon_hit_part_with(&mut self, c: &mut PathMob, d: &mut DragonState, part: usize, source: DragonDamage, amount: f32) -> bool {
        self.dragon_hit_part(c, d, part, source, amount)
    }

    /// `EnderDragonEntity.tickPostDeath()`.
    pub(super) fn dragon_tick_post_death(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        let mut d = l.dragon.take().expect("the dragon's state");
        d.ticks_since_death += 1;
        let t = d.ticks_since_death;
        if (180..=200).contains(&t) {
            let r = &l.random;
            r.next_float();
            r.next_float();
            r.next_float();
        }
        if t > 150 && t % 5 == 0 {
            let mut xp = 1000;
            while xp > 0 {
                let r = crate::entity::XpOrbEntity::round_size(xp);
                xp -= r;
                let o = crate::entity::XpOrbEntity::new(e.x, e.y, e.z, r, self.entity_randoms);
                self.add_entity(Entity::XpOrb(o));
            }
        }
        if t == 1 {
            self.entity_notify(EntityEvent::GlobalEvent { event: 1018, x: e.x as i32, y: self.path_trunc(e.y), z: e.z as i32, data: 0 });
        }
        Self::move_no_clip(e, 0.0, 0.1f32 as f64, 0.0);
        e.yaw += 20.0f32;
        l.body_yaw = e.yaw;
        if t == 200 {
            let mut xp = 2000;
            while xp > 0 {
                let r = crate::entity::XpOrbEntity::round_size(xp);
                xp -= r;
                let o = crate::entity::XpOrbEntity::new(e.x, e.y, e.z, r, self.entity_randoms);
                self.add_entity(Entity::XpOrb(o));
            }
            self.dragon_create_portal(floor_d(e.x), floor_d(e.z));
            e.removed = true;
        }
        l.dragon = Some(d);
    }

    /// `EnderDragonEntity.createPortal(x, z)`: the exit portal of bedrock and end portal blocks around (x, 64, z), the four
    /// torches, the pillar and the dragon egg on it; the air above.
    fn dragon_create_portal(&mut self, x: i32, z: i32) {
        let base = 64;
        self.end_portal_force_place = true;
        let r = 4;
        for y in base - 1..=base + 32 {
            for px in x - r..=x + r {
                for pz in z - r..=z + r {
                    let dx = (px - x) as f64;
                    let dz = (pz - z) as f64;
                    let d2 = dx * dx + dz * dz;
                    if d2 <= (r as f64 - 0.5) * (r as f64 - 0.5) {
                        if y < base {
                            if d2 <= (r as f64 - 1.0 - 0.5) * (r as f64 - 1.0 - 0.5) {
                                self.set_block_with_metadata(px, y, pz, 7, 0, 3);
                            }
                        } else if y > base {
                            self.set_block_with_metadata(px, y, pz, 0, 0, 3);
                        } else if d2 > (r as f64 - 1.0 - 0.5) * (r as f64 - 1.0 - 0.5) {
                            self.set_block_with_metadata(px, y, pz, 7, 0, 3);
                        } else {
                            self.set_block_with_metadata(px, y, pz, 119, 0, 3);
                        }
                    }
                }
            }
        }
        self.set_block_with_metadata(x, base, z, 7, 0, 3);
        self.set_block_with_metadata(x, base + 1, z, 7, 0, 3);
        self.set_block_with_metadata(x, base + 2, z, 7, 0, 3);
        self.set_block_with_metadata(x - 1, base + 2, z, 50, 0, 3);
        self.set_block_with_metadata(x + 1, base + 2, z, 50, 0, 3);
        self.set_block_with_metadata(x, base + 2, z - 1, 50, 0, 3);
        self.set_block_with_metadata(x, base + 2, z + 1, 50, 0, 3);
        self.set_block_with_metadata(x, base + 3, z, 7, 0, 3);
        self.set_block_with_metadata(x, base + 4, z, 122, 0, 3);
        self.end_portal_force_place = false;
    }

    /// `PlayerEntity.attack(part)` of the dragon `id`'s part (reached by its network id): the attack damage; `takeDamage` of the
    /// part is true. Sprint knockback, the overkill stat, `setLastAttackedMob` follow; the weapon wears (the dragon is the
    /// living entity `var10`), the damage-dealt stat is not counted (the part is no `LivingEntity`); the fatigue.
    pub fn player_attack_dragon_part(&mut self, p: &mut PlayerEntity, id: u64, part: usize) {
        let dmg = crate::entity::attribute_value(p.attack_base, &p.attack_mods) as f32;
        // (Fire Aspect does nothing here: its three steps are all gated by `target instanceof LivingEntity`)
        // (the target is no LivingEntity: no enchantment damage, no knockback enchantment, no critical hit)
        let mut knockback = 0;
        if p.base.sprinting {
            knockback += 1;
        }
        if dmg > 0.0 {
            let attacker = Attacker { id: p.base.id, x: p.base.x, y: p.base.y, z: p.base.z, player: true, living: true, looting: 0 };
            // (the player is out of the map while its packet is handled; the dragon must find it there)
            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));
            let hit = self.dragon_part_take_damage(id, part, DragonDamage::Player(attacker), dmg);
            if let Some(Entity::Player(q)) = self.entity_map.remove(&p.base.id) {
                *p = *q;
            }
            if hit {
                if knockback > 0 {
                    let a = p.base.yaw * PI_F / 180.0f32;
                    // (addVelocity on the part: its own velocity, unseen)
                    p.base.velocity_x *= 0.6;
                    p.base.velocity_z *= 0.6;
                    Self::player_set_sprinting(p, false);
                    let _ = a;
                }
                if dmg >= 18.0f32 {
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + 25, amount: 1 });
                }
                // setLastAttackedMob(dragon part): an Entity, not a LivingEntity, so null (the time is still set)
                p.living.last_attacked_mob = None;
                p.living.last_attack_time = p.base.ticks;
            }
            // ItemStack.attack(dragon, player): swords wear by 1, tools by 2; the used-item stat
            let sel = p.held_idx();
            if let Some(item) = p.inventory.items[sel].as_ref().map(|s| s.id) {
                let wear = match item {
                    267 | 268 | 272 | 276 | 283 => 1,
                    256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => 2,
                    _ => 0,
                };
                if wear > 0 {
                    if self.take_damage_and_break(p, sel, wear) {
                        self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + item, amount: 1 });
                    }
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16908288 + item, amount: 1 });
                    if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                        p.inventory.items[sel] = None;
                    }
                }
                if item == 329 {
                    // SaddleItem.attack: interact(stack, null, dragon) does nothing for a living entity that is no pig; the attack
                    // always counts as the item used
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16908288 + item, amount: 1 });
                }
            }
            if !p.abilities.invulnerable {
                p.exhaustion = (p.exhaustion + 0.3f32).min(40.0f32);
            }
        }
    }
}

/// The box of a pseudo id's part, and its position.
pub fn part_shape(w: &World, id: u64) -> Option<(Aabb, (f64, f64, f64))> {
    let (did, k) = dragon_part_of(id)?;
    match w.entity_map.get(&did) {
        Some(Entity::PathMob(m)) => m.living.dragon.as_ref().map(|d| (d.parts[k].shape, (d.parts[k].x, d.parts[k].y, d.parts[k].z))),
        _ => None,
    }
}

/// The `height` of a pseudo id's part.
pub fn part_height(w: &World, id: u64) -> Option<f32> {
    let (did, k) = dragon_part_of(id)?;
    match w.entity_map.get(&did) {
        Some(Entity::PathMob(m)) => m.living.dragon.as_ref().map(|d| d.parts[k].height),
        _ => None,
    }
}

#[cfg(test)]
mod target_gone_tests {
    use super::*;
    use crate::entity::MobKind;

    fn world() -> World {
        let mut w = World::new(false);
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        w
    }

    /// The dragon holds its target object (Java: a strong reference): when that object has left the world and is evicted from the bounded
    /// table of such objects, the dragon goes on with the position it last read (it used to panic).
    #[test]
    fn a_target_evicted_from_the_ghost_table_keeps_the_last_position() {
        let mut w = world();
        let mut dragon = w.new_animal(MobKind::EnderDragon, 0.0, 70.0, 0.0);
        let mut target = w.new_animal(MobKind::Zombie, 30.0, 64.0, 40.0);
        target.base.set_position(30.0, 64.0, 40.0);
        let tid = 1_000_000u64;
        w.bury(tid, &Entity::PathMob(Box::new(target.clone())));
        dragon.living.dragon.as_mut().unwrap().target = Some(tid);
        w.dragon_mob_tick(&mut dragon);
        let d = dragon.living.dragon.as_ref().unwrap();
        assert_eq!(d.target_last, Some((30.0, 40.0, target.base.shape.min_y)));
        for i in 0..2100u64 {
            w.bury(2_000_000 + i, &Entity::PathMob(Box::new(target.clone())));
        }
        assert!(w.entity_or_ghost(tid).is_none(), "the ghost is evicted");
        let last = dragon.living.dragon.as_ref().unwrap().target_last;
        dragon.living.dragon.as_mut().unwrap().target = Some(tid);
        w.dragon_mob_tick(&mut dragon);
        assert_eq!(dragon.living.dragon.as_ref().unwrap().target_last, last);
    }
}
