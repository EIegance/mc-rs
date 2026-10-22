//! The Nether's flying mobs and their fireballs (D158), bug-for-bug: the ghast (`GhastEntity` over `FlyingMobEntity`: the
//! waypoint wandering, `canReachTarget`, the target search, the charge cycle with its two world events, the large
//! fireball it makes, the fireball kill) and the fireballs (`ProjectileEntity` -> `FireballEntity` /
//! `SmallFireballEntity`: the tick with its entity search, the acceleration, the hit, the explosion, deflection by an
//! attacker's look vector).
//!
//! Not ported (panics): a fireball touching a nether portal.
#![allow(clippy::too_many_arguments)]

use super::explosion::RayHit;
use super::mobs::Attacker;
use super::*;
use crate::entity::{Entity, EntityBase, FireballEntity, GhastState, LivingBase, MobKind, PathMob, PlayerEntity};
use crate::math_helper::{cos, floor_d, sin, sqrt_d};

const PI_F: f64 = std::f32::consts::PI as f64;
const DEG_TO_RAD_F: f32 = (std::f64::consts::PI / 180.0) as f32;

impl World {
    /// `LivingEntity.getLookVector(1.0F)`.
    pub(super) fn look_vector(yaw: f32, pitch: f32) -> (f64, f64, f64) {
        let a = cos(-yaw * DEG_TO_RAD_F - std::f32::consts::PI);
        let b = sin(-yaw * DEG_TO_RAD_F - std::f32::consts::PI);
        let c = -cos(-pitch * DEG_TO_RAD_F);
        let d = sin(-pitch * DEG_TO_RAD_F);
        ((b * c) as f64, d as f64, (a * c) as f64)
    }

    /// `BlazeEntity.mobTick()` before `super.mobTick()`: water or rain hurts it (DROWN 1), the hover height offset is
    /// re-rolled every 100 ticks, a walk target above its eyes lifts it, the fire sound now and then, the fall slowed, the
    /// smoke particles' draws.
    pub(super) fn blaze_mob_tick_pre(&mut self, c: &mut PathMob) {
        let (e, l) = (&mut c.base, &mut c.living);
        let in_rain = l.in_water || self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z)) || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z));
        if in_rain {
            Self::living_take_damage(self, e, l, 1.0f32, true, true, None);
        }
        c.blaze.eye_offset_cooldown -= 1;
        if c.blaze.eye_offset_cooldown <= 0 {
            c.blaze.eye_offset_cooldown = 100;
            c.blaze.eye_offset = 0.5f32 + l.random.next_gaussian() as f32 * 3.0f32;
        }
        if let Some(t) = c.mob.walk_target {
            // (the target may be a dead object - an arrow, a mob that left: `MobEntity.updateAITasks` clears it after this - which keeps its position)
            let body = self.target_body(t).map(|b| (b.1, b.3)).or_else(|| {
                self.removed_positions.get(&t).map(|p| (p.1, self.removed_eyes.get(&t).copied().unwrap_or(0.0f32)))
            });
            if let Some((ty, eye)) = body {
                if ty + eye as f64 > e.y + l.eye_height(e) as f64 + c.blaze.eye_offset as f64 {
                    e.velocity_y += (0.3f32 as f64 - e.velocity_y) * 0.3f32 as f64;
                }
            }
        }
        if l.random.next_int_bounded(24) == 0 {
            let volume = 1.0f32 + l.random.next_float();
            let pitch = l.random.next_float() * 0.7f32 + 0.3f32;
            self.entity_notify(EntityEvent::Sound { name: "fire.fire", x: e.x + 0.5, y: e.y + 0.5, z: e.z + 0.5, volume, pitch, except: None });
        }
        if !e.on_ground && e.velocity_y < 0.0 {
            e.velocity_y *= 0.6;
        }
        // two "largesmoke" particles: x, y, z from three nextDouble each
        for _ in 0..2 {
            for _ in 0..3 {
                l.random.next_double();
            }
        }
    }

    /// `BlazeEntity.targetInSight(target, distance)`: a melee hit when touching, else within 30 the fire cycle (a charge of 60
    /// ticks with the fire flag, three small fireballs 6 ticks apart - the first step only lights it -, then 100 ticks off),
    /// turning to the target and standing still (`stoppedMoving`).
    pub(super) fn blaze_target_in_sight(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut crate::entity::MobBase, b: &mut crate::entity::BlazeState, stopped_moving: &mut bool, target: u64, distance: f32) {
        let tb = self.entity_or_ghost(target).expect("a target body").base().clone();
        if l.attack_timer <= 0 && distance < 2.0f32 && tb.shape.max_y > e.shape.min_y && tb.shape.min_y < e.shape.max_y {
            l.attack_timer = 20;
            self.monster_try_damage(e, l, &mut super::reinforce::MonsterParts::goal(m), MobKind::Blaze, target);
        } else if distance < 30.0f32 {
            let var3 = tb.x - e.x;
            let var5 = tb.shape.min_y + (tb.height / 2.0f32) as f64 - (e.y + (e.height / 2.0f32) as f64);
            let var7 = tb.z - e.z;
            if l.attack_timer == 0 {
                b.fire_activation += 1;
                if b.fire_activation == 1 {
                    l.attack_timer = 60;
                    b.fire_active = true;
                } else if b.fire_activation <= 4 {
                    l.attack_timer = 6;
                } else {
                    l.attack_timer = 100;
                    b.fire_activation = 0;
                    b.fire_active = false;
                }
                if b.fire_activation > 1 {
                    let var9 = crate::math_helper::sqrt_f(distance) * 0.5f32;
                    self.entity_notify(EntityEvent::WorldEvent { event: 1009, x: e.x as i32, y: e.y as i32, z: e.z as i32, data: 0, except: None });
                    let gx = l.random.next_gaussian() * var9 as f64;
                    let gz = l.random.next_gaussian() * var9 as f64;
                    let mut f = self.new_fireball_by_mob(true, e, l.pitch, var3 + gx, var5, var7 + gz);
                    f.base.y = e.y + (e.height / 2.0f32) as f64 + 0.5;
                    self.add_entity(Entity::Fireball(f));
                }
            }
            e.yaw = (mc_jvm::strict_trig::atan2(var7, var3) * 180.0 / PI_F) as f32 - 90.0f32;
            *stopped_moving = true;
        }
    }

    /// `FlyingMobEntity.moveRelative(sideways, forwards)`: in water or lava a slow swim, else flight with the ground's friction
    /// (the ground only matters while the mob stands on it); then the walk animation. (Its `checkFallDamage` is empty: the
    /// mob has `checks_fall` off.)
    pub(super) fn flying_move_relative(&mut self, e: &mut EntityBase, l: &mut LivingBase, sideways: f32, forwards: f32) {
        if l.in_water {
            Self::update_velocity(e, sideways, forwards, 0.02f32);
            self.living_move(e, l);
            e.velocity_x *= 0.8f32 as f64;
            e.velocity_y *= 0.8f32 as f64;
            e.velocity_z *= 0.8f32 as f64;
        } else if self.is_in_lava(e) {
            Self::update_velocity(e, sideways, forwards, 0.02f32);
            self.living_move(e, l);
            e.velocity_x *= 0.5;
            e.velocity_y *= 0.5;
            e.velocity_z *= 0.5;
        } else {
            let f = self.ground_friction(e);
            let accel = 0.16277136f32 / (f * f * f);
            Self::update_velocity(e, sideways, forwards, if e.on_ground { 0.1f32 * accel } else { 0.02f32 });
            let friction = self.ground_friction(e);
            self.living_move(e, l);
            e.velocity_x *= friction as f64;
            e.velocity_y *= friction as f64;
            e.velocity_z *= friction as f64;
        }
        l.last_walk_animation_speed = l.walk_animation_speed;
        let dx = e.x - l.last_x;
        let dz = e.z - l.last_z;
        let mut s = sqrt_d(dx * dx + dz * dz) * 4.0f32;
        if s > 1.0 {
            s = 1.0;
        }
        l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;
        l.walk_animation_progress += l.walk_animation_speed;
    }

    /// `GhastEntity.canReachTarget(x, y, z, distance)`: the box stepped along the unit vector to the float target (`distance`
    /// is the float square root widened); every step must be free of block collisions.
    fn ghast_can_reach_target(&mut self, e: &EntityBase, g: &GhastState, distance: f64) -> bool {
        let dx = (g.float_target.0 - e.x) / distance;
        let dy = (g.float_target.1 - e.y) / distance;
        let dz = (g.float_target.2 - e.z) / distance;
        let mut b = e.shape;
        let mut i = 1;
        while (i as f64) < distance {
            b = b.moved(dx, dy, dz);
            if !self.get_collisions(&b).is_empty() {
                return false;
            }
            i += 1;
        }
        true
    }

    /// `GhastEntity.aiTick()`.
    pub(super) fn ghast_ai_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, g: &mut GhastState) {
        if self.difficulty == 0 {
            // this.remove()
            e.removed = true;
        }
        self.check_despawn(e, l);
        g.last_charge_ticks = g.charge_ticks;
        let dx = g.float_target.0 - e.x;
        let dy = g.float_target.1 - e.y;
        let dz = g.float_target.2 - e.z;
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < 1.0 || d2 > 3600.0 {
            g.float_target.0 = e.x + ((l.random.next_float() * 2.0f32 - 1.0f32) * 16.0f32) as f64;
            g.float_target.1 = e.y + ((l.random.next_float() * 2.0f32 - 1.0f32) * 16.0f32) as f64;
            g.float_target.2 = e.z + ((l.random.next_float() * 2.0f32 - 1.0f32) * 16.0f32) as f64;
        }
        let cooldown = g.collision_check_cooldown;
        g.collision_check_cooldown -= 1;
        if cooldown <= 0 {
            g.collision_check_cooldown = g.collision_check_cooldown + l.random.next_int_bounded(5) + 2;
            let dist = sqrt_d(d2) as f64;
            if self.ghast_can_reach_target(e, g, dist) {
                e.velocity_x += dx / dist * 0.1;
                e.velocity_y += dy / dist * 0.1;
                e.velocity_z += dz / dist * 0.1;
            } else {
                g.float_target = (e.x, e.y, e.z);
            }
        }
        if g.target.is_some_and(|t| self.entity_map.get(&t).is_none_or(|x| x.base().removed)) {
            g.target = None;
        }
        let search = match g.target {
            None => true,
            Some(_) => {
                let t = g.find_target_timer;
                g.find_target_timer -= 1;
                t <= 0
            }
        };
        if search {
            g.target = self.nearest_player_to_attack(e.x, e.y, e.z, 100.0);
            if g.target.is_some() {
                g.find_target_timer = 20;
            }
        }
        let range = 64.0f64;
        let near = g.target.and_then(|t| {
            let b = self.entity_map.get(&t)?.base();
            let (tx, ty, tz) = (b.x - e.x, b.y - e.y, b.z - e.z);
            (tx * tx + ty * ty + tz * tz < range * range).then_some(t)
        });
        if let Some(t) = near {
            let tb = self.entity_map[&t].base().clone();
            let var11 = tb.x - e.x;
            let var13 = tb.shape.min_y + (tb.height / 2.0f32) as f64 - (e.y + (e.height / 2.0f32) as f64);
            let var15 = tb.z - e.z;
            let yaw = -(mc_jvm::strict_trig::atan2(var11, var15) as f32) * 180.0f32 / std::f32::consts::PI;
            l.body_yaw = yaw;
            e.yaw = yaw;
            if self.mob_can_see(e, l, t) {
                if g.charge_ticks == 10 {
                    self.entity_notify(EntityEvent::WorldEvent { event: 1007, x: e.x as i32, y: e.y as i32, z: e.z as i32, data: 0, except: None });
                }
                g.charge_ticks += 1;
                if g.charge_ticks == 20 {
                    self.entity_notify(EntityEvent::WorldEvent { event: 1008, x: e.x as i32, y: e.y as i32, z: e.z as i32, data: 0, except: None });
                    let mut f = self.new_fireball_by_mob(false, e, l.pitch, var11, var13, var15);
                    f.explosion_power = g.fireball_strength;
                    // (`getLookVector(1.0F)`: a vector from the pool)
                    self.vec3_pool.create_n(1);
                    let look = Self::look_vector(e.yaw, l.pitch);
                    let reach = 4.0f64;
                    f.base.x = e.x + look.0 * reach;
                    f.base.y = e.y + (e.height / 2.0f32) as f64 + 0.5;
                    f.base.z = e.z + look.2 * reach;
                    self.add_entity(Entity::Fireball(f));
                    g.charge_ticks = -40;
                }
            } else if g.charge_ticks > 0 {
                g.charge_ticks -= 1;
            }
        } else {
            let yaw = -(mc_jvm::strict_trig::atan2(e.velocity_x, e.velocity_z) as f32) * 180.0f32 / std::f32::consts::PI;
            l.body_yaw = yaw;
            e.yaw = yaw;
            if g.charge_ticks > 0 {
                g.charge_ticks -= 1;
            }
        }
        g.charging = (g.charge_ticks > 10) as i8;
    }

    /// `new FireballEntity(world, shooter, ax, ay, az)` / `new SmallFireballEntity(...)` (`ProjectileEntity(world, shooter,
    /// ...)`): at the shooter with its angles, still, the aim plus 0.4 gaussian noise per axis from the fireball's own
    /// Random, normalized to 0.1 (the length is the float square root). The caller adds it (and may move `x` / `y` / `z` without
    /// the box: the box follows at the end of the first tick).
    pub(super) fn new_fireball_by_mob(&mut self, small: bool, shooter: &EntityBase, shooter_pitch: f32, ax: f64, ay: f64, az: f64) -> FireballEntity {
        let mut f = FireballEntity::new(small, self.entity_randoms);
        f.shooter = Some(shooter.id);
        f.shooter_network_id = shooter.network_id;
        // setPositionAndAngles(shooter.x, y, z, yaw, pitch) (the eye height is still 0), setPosition
        f.base.yaw = shooter.yaw;
        f.pitch = shooter_pitch;
        f.base.set_position(shooter.x, shooter.y, shooter.z);
        f.base.eye_height = 0.0;
        f.base.velocity_x = 0.0;
        f.base.velocity_y = 0.0;
        f.base.velocity_z = 0.0;
        let ax = ax + f.random.next_gaussian() * 0.4;
        let ay = ay + f.random.next_gaussian() * 0.4;
        let az = az + f.random.next_gaussian() * 0.4;
        let len = sqrt_d(ax * ax + ay * ay + az * az) as f64;
        f.accel = (mc_jvm::java_math::div(ax, len) * 0.1, mc_jvm::java_math::div(ay, len) * 0.1, mc_jvm::java_math::div(az, len) * 0.1);
        if small {
            // SmallFireballEntity's constructor ends with setSize(0.3125F, 0.3125F): the box keeps its corner
            f.base.set_size(0.3125f32, 0.3125f32);
        }
        f
    }

    /// A projectile as the oracle's probes make them (kind 0 `FireballEntity`, 1 `SmallFireballEntity`, 2 `WitherSkullEntity`, 3 a
    /// charged skull): with a shooter, `new X(world, shooter, ax, ay, az)` and then the fields `x` / `y` / `z` set (the box follows at
    /// the end of the first tick, as `WitherEntity.shootSkullAt` leaves it); without, `new X(world, x, y, z, ax, ay, az)` (the box
    /// placed). Not added to the world.
    pub fn probe_projectile(&mut self, kind: i32, shooter: Option<u64>, x: f64, y: f64, z: f64, ax: f64, ay: f64, az: f64) -> FireballEntity {
        let small = kind == 1;
        let mut f = match shooter {
            Some(sid) => {
                let (base, pitch) = match self.entity_map.get(&sid) {
                    Some(Entity::Player(p)) => (p.base.clone(), p.living.pitch),
                    Some(Entity::PathMob(m)) => (m.base.clone(), m.living.pitch),
                    // (NP3, D: a probe's helper: the oracle's probes shoot from a player or a mob)
                    other => panic!("a probe projectile shot by {other:?} is not ported"),
                };
                let mut f = self.new_fireball_by_mob(small, &base, pitch, ax, ay, az);
                if kind >= 2 {
                    f.base.set_size(0.3125f32, 0.3125f32);
                }
                f.base.x = x;
                f.base.y = y;
                f.base.z = z;
                f
            }
            None => {
                // ProjectileEntity(world, x, y, z, ax, ay, az): size 1 x 1, setPositionAndAngles, setPosition, the normalized acceleration
                let mut f = FireballEntity::new(small, self.entity_randoms);
                // (the server's WitherSkullEntity has no such constructor: `new WitherSkullEntity(world)` by hand, which sizes the box
                // before it is placed, as a skull read back from a chunk is)
                if kind >= 2 {
                    f.base.set_size(0.3125f32, 0.3125f32);
                }
                f.base.set_position(x, y, z);
                let len = sqrt_d(ax * ax + ay * ay + az * az) as f64;
                f.accel = (mc_jvm::java_math::div(ax, len) * 0.1, mc_jvm::java_math::div(ay, len) * 0.1, mc_jvm::java_math::div(az, len) * 0.1);
                if kind == 1 {
                    f.base.set_size(0.3125f32, 0.3125f32);
                }
                f
            }
        };
        if kind >= 2 {
            f.wither = true;
            f.charged = kind == 3;
        }
        f
    }

    /// `Entity.baseTick` of a fireball: the water check (the splash: its sound and the particle draws from the fireball's Random),
    /// the fire (burning every tick: the `ON_FIRE` damage only marks it damaged), lava, the void, the fire flag.
    pub(super) fn fireball_base_tick(&mut self, f: &mut FireballEntity) {
        f.last_pitch = f.pitch;
        f.last_yaw = f.base.yaw;
        let b = f.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut f.base) {
            if !f.in_water && !f.base.first_tick {
                let v = &f.base;
                let mut volume = sqrt_d(v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64) * 0.2f32;
                if volume > 1.0f32 {
                    volume = 1.0f32;
                }
                let pitch = 1.0f32 + (f.random.next_float() - f.random.next_float()) * 0.4f32;
                // (a client's projectile: `Entity.playSound` is silent there, S2; the draws above are made)
                if !self.remote_mob_move {
                    self.entity_notify(EntityEvent::Sound { name: "liquid.splash", x: f.base.x, y: f.base.y - f.base.eye_height as f64, z: f.base.z, volume, pitch, except: None });
                }
                let n = 1.0f32 + f.base.width * 20.0f32;
                let mut k = 0;
                while (k as f32) < n {
                    f.random.next_float();
                    f.random.next_float();
                    f.random.next_float();
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    f.random.next_float();
                    f.random.next_float();
                    k += 1;
                }
            }
            f.base.fall_distance = 0.0;
            f.in_water = true;
            f.base.on_fire_timer = 0;
        } else {
            f.in_water = false;
        }
        if f.base.on_fire_timer > 0 {
            if f.base.immune_to_fire {
                f.base.on_fire_timer -= 4;
                if f.base.on_fire_timer < 0 {
                    f.base.on_fire_timer = 0;
                }
            } else {
                if f.base.on_fire_timer % 20 == 0 {
                    // takeDamage(ON_FIRE, 1): ProjectileEntity.takeDamage marks it damaged and refuses (no attacker); a small
                    // fireball's override refuses at once
                    f.base.damaged |= !(f.small || f.wither);
                }
                f.base.on_fire_timer -= 1;
            }
        }
        let s = f.base.shape;
        let lava_box = crate::entity::Aabb::new(
            s.min_x + 0.1f32 as f64,
            s.min_y + 0.4f32 as f64,
            s.min_z + 0.1f32 as f64,
            s.max_x - 0.1f32 as f64,
            s.max_y - 0.4f32 as f64,
            s.max_z - 0.1f32 as f64,
        );
        if self.contains_material_pub(&lava_box, Material::Lava) {
            // takeLavaDamage: LAVA 4 (marks it damaged), on fire for 15 seconds
            if !f.base.immune_to_fire {
                f.base.damaged |= !(f.small || f.wither);
                if f.base.on_fire_timer < 300 {
                    f.base.on_fire_timer = 300;
                }
            }
            f.base.fall_distance *= 0.5f32;
        }
        if f.base.y < -64.0 {
            f.base.removed = true;
        }
        f.base.set_fire_flag(f.base.on_fire_timer > 0);
        f.base.first_tick = false;
    }

    /// `ProjectileEntity.tick`.
    pub(super) fn fireball_tick(&mut self, f: &mut FireballEntity) {
        let shooter_gone = f.shooter.is_some_and(|s| self.entity_map.get(&s).is_none_or(|x| x.base().removed));
        let (ix, iy, iz) = (f.base.x as i32, f.base.y as i32, f.base.z as i32);
        let loaded = (0..256).contains(&iy) && self.is_chunk_loaded_at(ix >> 4, iz >> 4);
        if shooter_gone || !loaded {
            f.base.removed = true;
            return;
        }
        self.fireball_base_tick(f);
        // setOnFireFor(1)
        if f.base.on_fire_timer < 20 {
            f.base.on_fire_timer = 20;
        }
        if f.in_ground {
            if self.get_block(f.block_x, f.block_y, f.block_z) == f.block {
                f.in_block_ticks += 1;
                if f.in_block_ticks == 600 {
                    f.base.removed = true;
                }
                return;
            }
            f.in_ground = false;
            f.base.velocity_x *= (f.random.next_float() * 0.2f32) as f64;
            f.base.velocity_y *= (f.random.next_float() * 0.2f32) as f64;
            f.base.velocity_z *= (f.random.next_float() * 0.2f32) as f64;
            f.in_block_ticks = 0;
            f.in_air_ticks = 0;
        } else {
            f.in_air_ticks += 1;
        }
        let from = (f.base.x, f.base.y, f.base.z);
        let mut to = (f.base.x + f.base.velocity_x, f.base.y + f.base.velocity_y, f.base.z + f.base.velocity_z);
        self.vec3_pool.create_n(2);
        let block_hit = self.ray_trace(from, to);
        self.vec3_pool.create_n(2 + usize::from(block_hit.is_some()));
        if let Some(h) = &block_hit {
            to = h.point;
        }
        let area = f.base.shape.expanded(f.base.velocity_x, f.base.velocity_y, f.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(f.base.id), &area) {
            // (an ender dragon's part: `hasCollision()` is true, the box is its own, and `EnderDragonPart.is(entity)` is also true
            // for the dragon itself)
            let shape = match super::dragon::part_shape(self, id) {
                Some((shape, _)) => {
                    if super::dragon::dragon_part_of(id).map(|p| p.0) == f.shooter && f.shooter.is_some() && f.in_air_ticks < 25 {
                        continue;
                    }
                    shape
                }
                None => {
                    let e = &self.entity_map[&id];
                    if !e.has_collision() {
                        continue;
                    }
                    // (!entity.is(shooter) || inAirTicks >= 25)
                    if Some(id) == f.shooter && f.in_air_ticks < 25 {
                        continue;
                    }
                    e.base().shape
                }
            };
            let g = 0.3f32 as f64;
            let (clipped, made) = shape.grown(g, g, g).clip_counted(from, to);
            self.vec3_pool.create_n(made);
            if let Some(p) = clipped {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = Some(id);
                    best = d;
                }
            }
        }
        if hit_entity.is_some() {
            self.vec3_pool.create_n(1);
        }
        if hit_entity.is_some() || block_hit.is_some() {
            self.fireball_on_hit(f, hit_entity, block_hit);
        }
        f.base.x += f.base.velocity_x;
        f.base.y += f.base.velocity_y;
        f.base.z += f.base.velocity_z;
        let h = sqrt_d(f.base.velocity_x * f.base.velocity_x + f.base.velocity_z * f.base.velocity_z);
        f.base.yaw = (mc_jvm::strict_trig::atan2(f.base.velocity_z, f.base.velocity_x) * 180.0 / PI_F) as f32 + 90.0f32;
        f.pitch = (mc_jvm::strict_trig::atan2(h as f64, f.base.velocity_y) * 180.0 / PI_F) as f32 - 90.0f32;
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
        // WitherSkullEntity.getDrag: 0.73F while charged
        let mut drag = if f.wither && f.charged { 0.73f32 } else { 0.95f32 };
        if f.in_water {
            drag = 0.8f32;
        }
        f.base.velocity_x += f.accel.0;
        f.base.velocity_y += f.accel.1;
        f.base.velocity_z += f.accel.2;
        f.base.velocity_x *= drag as f64;
        f.base.velocity_y *= drag as f64;
        f.base.velocity_z *= drag as f64;
        let (x, y, z) = (f.base.x, f.base.y, f.base.z);
        f.base.set_position(x, y, z);
    }

    /// `FireballEntity.onHit` / `SmallFireballEntity.onHit` (server side).
    fn fireball_on_hit(&mut self, f: &mut FireballEntity, hit: Option<u64>, block: Option<RayHit>) {
        if f.wither {
            self.wither_skull_on_hit(f, hit);
            return;
        }
        if !f.small {
            if let Some(hid) = hit {
                self.fireball_damage_entity(f, hid, 6.0f32);
            }
            let griefing = self.mob_griefing;
            self.explode_full(None, f.base.x, f.base.y, f.base.z, f.explosion_power as f32, griefing, true);
            f.base.removed = true;
            return;
        }
        if let Some(hid) = hit {
            let immune = self.entity_map.get(&hid).is_some_and(|e| match e {
                Entity::PathMob(m) => m.base.immune_to_fire,
                Entity::Player(p) => p.base.immune_to_fire,
                other => other.base().immune_to_fire,
            });
            if !immune && self.fireball_damage_entity(f, hid, 5.0f32) {
                // setOnFireFor(5)
                self.entity_set_on_fire_for(hid, 5);
            }
        } else if let Some(h) = block {
            let (mut x, mut y, mut z) = (h.x, h.y, h.z);
            match h.face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
            if self.is_air(x, y, z) {
                self.set_block_with_metadata(x, y, z, 51, 0, 3);
            }
        }
        f.base.removed = true;
    }

    /// `Entity.setOnFireFor(seconds)` of an entity in the map (its fire timer, raised to `seconds * 20`; a living entity's
    /// fire-protection armour is not ported).
    pub(super) fn entity_set_on_fire_for(&mut self, id: u64, seconds: i32) {
        if let Some((did, k)) = super::dragon::dragon_part_of(id) {
            self.dragon_part_set_on_fire_for(did, k, seconds);
            return;
        }
        if let Some(e) = self.entity_map.get_mut(&id) {
            Self::entity_set_on_fire_for_ent(e, seconds);
        }
    }

    /// `Entity.setOnFireFor(seconds)` of an entity the caller holds (fire protection of a player's or mob's worn armour
    /// shortens it).
    pub(super) fn entity_set_on_fire_for_ent(e: &mut Entity, seconds: i32) {
        let ticks = seconds * 20;
        match e {
            Entity::Player(p) => {
                let ticks = super::protection::modify_on_fire_timer(&p.inventory.armor, ticks);
                if p.base.on_fire_timer < ticks {
                    p.base.on_fire_timer = ticks;
                }
            }
            Entity::PathMob(m) => {
                let ticks = super::protection::modify_on_fire_timer(&m.living.equipment, ticks);
                if m.base.on_fire_timer < ticks {
                    m.base.on_fire_timer = ticks;
                }
            }
            e => {
                let b = e.base_mut();
                if b.on_fire_timer < ticks {
                    b.on_fire_timer = ticks;
                }
            }
        }
    }

    /// `entity.takeDamage(DamageSource.fireball(fireball, shooter), amount)`: the victim by kind. A ghast hit by a fireball
    /// whose shooter is a player takes 1000 (the kill-ghast-with-fireball achievement).
    fn fireball_damage_entity(&mut self, f: &FireballEntity, hid: u64, amount: f32) -> bool {
        // (the shooter is a Java reference: a shooter that left the world - killed, despawned, a player who quit - is
        // still the object `getAttacker()` returns, with its last position)
        let shot = f.shooter.is_some();
        let attacker = match f.shooter {
            Some(sid) => match self.entity_or_ghost(sid) {
                Some(Entity::Player(sp)) => Attacker { id: sid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: super::monsters::ench_level(sp.inventory.items[sp.selected_slot as usize].as_ref(), 21) },
                Some(Entity::PathMob(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
                Some(Entity::Bat(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
                _ => match self.removed_positions.get(&sid) {
                    Some(p) => Attacker { id: sid, x: p.0, y: p.1, z: p.2, player: self.player_names.contains_key(&sid), living: true, looting: 0 },
                    None => panic!("a fireball whose shooter was never in the world"),
                },
            },
            // `DamageSource.fireball(fireball, null)` is `ProjectileDamageSource("onFire", fireball, fireball)`: the fireball itself is
            // the attacker (not a living one: no revenge target; the knockback away from it)
            None => Attacker { id: f.base.id, x: f.base.x, y: f.base.y, z: f.base.z, player: false, living: false, looting: 0 },
        };
        // `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)`: always true; only a source whose
        // attacker is a player (a fireball a player deflected) goes on to hurt the dragon
        if let Some((did, k)) = super::dragon::dragon_part_of(hid) {
            let source = if attacker.player { super::dragon::DragonDamage::Player(attacker) } else { super::dragon::DragonDamage::Other };
            return self.dragon_part_take_damage(did, k, source, amount);
        }
        match self.entity_map.get(&hid) {
            Some(Entity::Player(pl)) => {
                let mut p = pl.clone();
                let own = if shot { 0 } else if f.small { 2 } else { 1 };
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Fireball { shooter: attacker.id, x: attacker.x, z: attacker.z, own, player: attacker.player }, amount);
                self.entity_map.insert(hid, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(_)) => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&hid) else { unreachable!() };
                // DamageSource.fireball: a fire and projectile source (the protection enchantments read both)
                m.living.damage_flags = crate::entity::DamageFlags { fire: true, projectile: true, ..Default::default() };
                let hit = if m.kind == MobKind::Ghast && attacker.player {
                    // GhastEntity.takeDamage: "fireball" from a player: super.takeDamage(source, 1000), the achievement
                    let _ = self.pathmob_take_damage(&mut m, attacker, 1000.0f32);
                    self.entity_notify(EntityEvent::Stat { player: attacker.id, stat: 5242880 + 19, amount: 1 });
                    true
                } else {
                    self.pathmob_take_damage(&mut m, attacker, amount)
                };
                self.entity_map.insert(hid, Entity::PathMob(m));
                hit
            }
            Some(Entity::Fireball(_)) => {
                let Some(Entity::Fireball(mut other)) = self.entity_map.remove(&hid) else { unreachable!() };
                let hit = if shot {
                    let look = self.attacker_look_vector(attacker.id);
                    self.vec3_pool.create_n(1);
                    Self::fireball_take_damage(&mut other, Some((attacker.id, look)), self.entity_network_id(attacker.id))
                } else {
                    Self::fireball_take_damage_by_projectile(&mut other)
                };
                self.entity_map.insert(hid, Entity::Fireball(other));
                hit
            }
            // EnderCrystalEntity.takeDamage(DamageSource.fireball(..), amount): any damage makes it explode (true)
            Some(Entity::Crystal(_)) => self.crystal_take_damage(hid),
            // a bat: LivingEntity.takeDamage (a roosting bat wakes up first), a fire and projectile source
            Some(Entity::Bat(_)) => {
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&hid) else { unreachable!() };
                b.living.damage_flags = crate::entity::DamageFlags { fire: true, projectile: true, ..Default::default() };
                let hit = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), Some(attacker));
                self.entity_map.insert(hid, Entity::Bat(b));
                hit
            }
            // Entity.takeDamage: `markDamaged` unless invulnerable, never taken (a falling block, a primed TNT)
            Some(Entity::FallingBlock(_)) | Some(Entity::PrimedTnt(_)) => {
                let b = self.entity_map.get_mut(&hid).expect("entity").base_mut();
                if !b.invulnerable {
                    b.damaged = true;
                }
                false
            }
            // MinecartEntity / BoatEntity.takeDamage(fireball source, amount): a creative player (the shooter of a deflected fireball)
            // breaks it at once; the source is a fire source (a furnace or TNT cart's drops, the TNT cart goes off)
            Some(Entity::Minecart(_)) => {
                let Some(Entity::Minecart(mut m)) = self.entity_map.get(&hid).cloned() else { unreachable!() };
                let hit = match self.shooter_player_copy(f.shooter) {
                    Some((sid, mut sp)) => {
                        let hit = self.minecart_take_damage_src(&mut m, amount, Some(&mut sp), super::vehicles::CartHit { fire: true, explosive: false });
                        self.entity_map.insert(sid, Entity::Player(Box::new(sp)));
                        hit
                    }
                    None => self.minecart_take_damage_src(&mut m, amount, None, super::vehicles::CartHit { fire: true, explosive: false }),
                };
                self.entity_map.insert(hid, Entity::Minecart(m));
                hit
            }
            Some(Entity::Boat(_)) => {
                let Some(Entity::Boat(mut b)) = self.entity_map.get(&hid).cloned() else { unreachable!() };
                let hit = match self.shooter_player_copy(f.shooter) {
                    Some((sid, mut sp)) => {
                        let hit = self.boat_take_damage(&mut b, amount, Some(&mut sp));
                        self.entity_map.insert(sid, Entity::Player(Box::new(sp)));
                        hit
                    }
                    None => self.boat_take_damage(&mut b, amount, None),
                };
                self.entity_map.insert(hid, Entity::Boat(b));
                hit
            }
            // DecorationEntity.takeDamage(fireball source): removed, its items dropped (none for a creative shooter)
            Some(Entity::Hanging(_)) => {
                let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&hid) else { unreachable!() };
                let creative = f.shooter.and_then(|s| match self.entity_map.get(&s) {
                    Some(Entity::Player(p)) => Some(p.abilities.creative_mode),
                    _ => None,
                });
                let hit = self.hanging_take_damage(&mut h, creative);
                self.entity_map.insert(hid, Entity::Hanging(h));
                hit
            }
            // (NP3, D: a fireball only finds entities with `hasCollision()` (`Entity::has_collision`); an item, an orb, an arrow, a
            // throwable, a bobber, a firework and an eye have none)
            other => panic!("a fireball hurting {other:?} is not ported"),
        }
    }

    /// The shooter of a projectile when it is a player in the map: its id and a copy (the caller puts the changed copy back).
    fn shooter_player_copy(&self, shooter: Option<u64>) -> Option<(u64, PlayerEntity)> {
        shooter.and_then(|s| match self.entity_map.get(&s) {
            Some(Entity::Player(p)) => Some((s, (**p).clone())),
            _ => None,
        })
    }

    /// `ProjectileEntity.takeDamage` with a projectile as its own attacker (a shooterless fireball, a dispenser's arrow): marked
    /// damaged; `Entity.getLookVector()` is null (the velocity stays) and the attacker is no `LivingEntity` (the shooter stays); true.
    /// A small fireball or a wither skull refuses (`takeDamage` is false), as does an invulnerable one.
    pub(super) fn fireball_take_damage_by_projectile(f: &mut FireballEntity) -> bool {
        if f.small || f.wither || f.base.invulnerable {
            return false;
        }
        f.base.damaged = true;
        true
    }

    /// The network id of an entity in the map (0 if gone).
    pub(super) fn entity_network_id(&self, id: u64) -> i32 {
        self.entity_or_ghost(id).map_or(0, |e| e.base().network_id)
    }

    /// `source.getAttacker().getLookVector()` of a living attacker (`LivingEntity.getLookVector(1.0F)`).
    pub(super) fn attacker_look_vector(&self, id: u64) -> (f64, f64, f64) {
        match self.entity_or_ghost(id) {
            Some(Entity::Player(p)) => Self::look_vector(p.base.yaw, p.living.pitch),
            Some(Entity::PathMob(m)) => Self::look_vector(m.base.yaw, m.living.pitch),
            // (NP3, D: the attacker of a deflection is a player or a mob that was in the world or left it (a ghost); a bat does not attack)
            other => panic!("the look vector of {other:?} is not ported"),
        }
    }

    /// `ProjectileEntity.takeDamage(source, amount)` with an attacker (its look vector `look`, None for an attacker whose
    /// `getLookVector()` is null): marks it damaged; the velocity becomes the look vector, the acceleration a tenth of it,
    /// a living attacker becomes the shooter. True if there is an attacker.
    pub(super) fn fireball_take_damage(f: &mut FireballEntity, attacker: Option<(u64, (f64, f64, f64))>, attacker_network_id: i32) -> bool {
        // SmallFireballEntity.takeDamage: false
        // (WitherSkullEntity.takeDamage: false)
        if f.small || f.wither || f.base.invulnerable {
            return false;
        }
        f.base.damaged = true;
        let Some((id, look)) = attacker else { return false };
        f.base.velocity_x = look.0;
        f.base.velocity_y = look.1;
        f.base.velocity_z = look.2;
        f.accel = (f.base.velocity_x * 0.1, f.base.velocity_y * 0.1, f.base.velocity_z * 0.1);
        f.shooter = Some(id);
        f.shooter_network_id = attacker_network_id;
        true
    }

    /// `PlayerEntity.attack(fireball)`: the held item's attack damage (no enchantments: the target is not living), the
    /// fireball deflected by the player's look vector (`takeDamage(DamageSource.player(this), damage)`), a sprinting
    /// player's knockback (`addVelocity`), the last attacked mob, the fatigue. (The held item is not worn: `ItemStack.attack` is for
    /// living targets.)
    pub(super) fn player_attack_fireball(&mut self, p: &mut PlayerEntity, target: u64, f: &mut FireballEntity) {
        let dmg = crate::entity::attribute_value(p.attack_base, &p.attack_mods) as f32;
        // (Fire Aspect does nothing here: its three steps are all gated by `target instanceof LivingEntity`)
        let mut knockback = 0;
        if p.base.sprinting {
            knockback += 1;
        }
        if dmg > 0.0 {
            let look = Self::look_vector(p.base.yaw, p.living.pitch);
            let hit = Self::fireball_take_damage(f, Some((p.base.id, look)), p.base.network_id);
            if hit {
                if knockback > 0 {
                    let a = p.base.yaw * std::f32::consts::PI / 180.0f32;
                    let b = &mut f.base;
                    b.velocity_x += (-sin(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_y += 0.1;
                    b.velocity_z += (cos(a) * knockback as f32 * 0.5f32) as f64;
                    b.velocity_dirty = true;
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
}
