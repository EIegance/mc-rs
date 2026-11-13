//! The client's tick of the projectiles the server told it about (D214). A multiplayer client builds an `ArrowEntity` /
//! `ThrownEntity` / fireball / `FireworksEntity` from the add packet and ticks it like any entity (`World.tickEntity`), between
//! the server's position packets: the same `tick` with `world.isMultiplayer` true, which skips every server-only branch -
//! a throwable does not look for entities to hit, a hit removes nothing (the remove packet does), a fireball's hit does nothing
//! at all, an arrow hitting an entity cannot hurt it (`takeDamage` of a client entity is false) and bounces off.
//!
//! The effects a client makes (particles) are returned for the caller; sounds and block-touch callbacks are not made.

use super::*;
use crate::entity::{Aabb, ArrowEntity, Entity, FireballEntity, FireworkEntity, ThrownEntity, ThrownKind};

/// A particle one client tick asks for (`world.addParticle(name, x, y, z, vx, vy, vz)`).
#[derive(Clone, Debug)]
pub struct ClientParticle {
    pub name: std::borrow::Cow<'static, str>,
    pub pos: (f64, f64, f64),
    pub vel: (f64, f64, f64),
}

fn part(name: &'static str, pos: (f64, f64, f64), vel: (f64, f64, f64)) -> ClientParticle {
    ClientParticle { name: name.into(), pos, vel }
}

/// `LivingEntity.tickPostDeath`'s 20 `explode` puffs of the body going (the 20th tick of its death): three gaussians for the velocity
/// (0.02 each), then three floats for the place in the box, per puff, drawn from the entity's own Random.
pub fn death_puffs(pos: (f64, f64, f64), width: f32, height: f32, random: &mc_jvm::JavaRandom) -> Vec<ClientParticle> {
    let mut out = Vec::with_capacity(20);
    for _ in 0..20 {
        let vx = random.next_gaussian() * 0.02;
        let vy = random.next_gaussian() * 0.02;
        let vz = random.next_gaussian() * 0.02;
        // (`this.x + nextFloat() * width * 2.0F - width`: the float product is added to the double, then the width is taken off)
        let px = (pos.0 + (random.next_float() * width * 2.0f32) as f64) - width as f64;
        let py = pos.1 + (random.next_float() * height) as f64;
        let pz = (pos.2 + (random.next_float() * width * 2.0f32) as f64) - width as f64;
        out.push(part("explode", (px, py, pz), (vx, vy, vz)));
    }
    out
}

impl World {
    /// `entity.tick()` on a client for the projectile kinds (nothing for the rest). `others` are the other entities of the
    /// client: their ids and boxes, those that `hasCollision()` (what an arrow can hit).
    pub fn client_tick_projectile(&mut self, e: &mut Entity, others: &[(u64, Aabb)]) -> Vec<ClientParticle> {
        let mut out = Vec::new();
        // (the sounds these ticks make - the splash of entering water - are a client's own: they are collected, not sent as the
        // server's events)
        let muted = matches!(e, Entity::Thrown(_) | Entity::Arrow(_) | Entity::Firework(_) | Entity::Bobber(_) | Entity::Fireball(_) | Entity::EnderEye(_));
        let remote = self.remote_mob_move;
        self.remote_mob_move = remote || muted;
        let before = self.remote_particles.len();
        match e {
            Entity::Thrown(t) => self.thrown_client_tick(t, &mut out),
            Entity::Arrow(a) => self.arrow_client_tick(a, others, &mut out),
            Entity::Fireball(f) => self.fireball_client_tick(f, &mut out),
            Entity::Firework(f) => self.firework_client_tick(f, &mut out),
            Entity::EnderEye(e) => self.ender_eye_client_tick(e, &mut out),
            Entity::FallingBlock(f) => self.falling_block_client_tick(f),
            Entity::Bobber(b) => self.bobber_client_tick(b, others, &mut out),
            _ => {}
        }
        self.remote_mob_move = remote;
        if muted {
            self.remote_sounds.clear();
        }
        // what the base tick asked for (the splash of entering the water) comes before the entity's own trail
        let mut made: Vec<ClientParticle> = self.remote_particles.drain(before..).collect();
        made.append(&mut out);
        made
    }

    /// `PrimedTntEntity.tick` on a client (the server's TNT is told by the add packet and moves on the client's own tick between its
    /// position packets, which put it right): gravity 0.04, the move, drag 0.98 and, on the ground, 0.7 on x / z and -0.5 on y, then the
    /// fuse: `fuseTimer-- <= 0` removes it (the explosion is the server's, `!isMultiplayer`), else one `smoke` puff 0.5 above it. The
    /// fizz of a burning TNT in water draws its Random but is silent (the server's packet is what is heard); a portal or a lava touch
    /// is the server's (`PrimedTntEntity.tick` never calls `tickPortal`: the portal touch `move_entity_ex` returns is dropped, it must not
    /// panic a client when a lit TNT falls through a portal block). `lastX` is the caller's (`tick_entity`).
    pub fn client_tnt_tick(&mut self, t: &mut crate::entity::PrimedTntEntity, out: &mut Vec<ClientParticle>) {
        let remote = self.remote_mob_move;
        self.remote_mob_move = true;
        t.base.velocity_y -= 0.04f32 as f64;
        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
        let (_damage, fizz) = self.move_entity_ex(&mut t.base, vx, vy, vz, false, true);
        if fizz {
            let _pitch = 1.6f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
        }
        t.base.velocity_x *= 0.98f32 as f64;
        t.base.velocity_y *= 0.98f32 as f64;
        t.base.velocity_z *= 0.98f32 as f64;
        if t.base.on_ground {
            t.base.velocity_x *= 0.7f32 as f64;
            t.base.velocity_z *= 0.7f32 as f64;
            t.base.velocity_y *= -0.5;
        }
        let fuse = t.fuse;
        t.fuse -= 1;
        if fuse <= 0 {
            t.base.removed = true;
        } else {
            out.push(part("smoke", (t.base.x, t.base.y + 0.5, t.base.z), (0.0, 0.0, 0.0)));
        }
        self.remote_sounds.clear();
        self.remote_mob_move = remote;
    }

    /// `FallingBlockEntity.tick` with `isMultiplayer`: it falls on its gravity and the velocity the server told it (its landing is the
    /// server's: the entity stays where it stopped until the remove packet).
    fn falling_block_client_tick(&mut self, f: &mut crate::entity::FallingBlockEntity) {
        if f.block == 0 {
            f.base.removed = true;
            return;
        }
        (f.last_x, f.last_y, f.last_z) = (f.base.x, f.base.y, f.base.z);
        f.falling_ticks += 1;
        f.base.velocity_y -= 0.04f32 as f64;
        let (vx, vy, vz) = (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z);
        let _ = self.move_entity_ex(&mut f.base, vx, vy, vz, false, true);
        f.base.landed_fall = 0.0;
        f.base.velocity_x *= 0.98f32 as f64;
        f.base.velocity_y *= 0.98f32 as f64;
        f.base.velocity_z *= 0.98f32 as f64;
    }

    /// `EnderEyeEntity.tick` with `isMultiplayer`: it flies on the velocity the server told it (the steering towards the target and the
    /// end of its life are the server's), the portal particles behind it.
    fn ender_eye_client_tick(&mut self, e: &mut crate::entity::EnderEyeEntity, out: &mut Vec<ClientParticle>) {
        self.ender_eye_base_tick(e);
        e.base.x += e.base.velocity_x;
        e.base.y += e.base.velocity_y;
        e.base.z += e.base.velocity_z;
        let h = (e.base.velocity_x * e.base.velocity_x + e.base.velocity_z * e.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64;
        e.base.yaw = (mc_jvm::strict_trig::atan2(e.base.velocity_x, e.base.velocity_z) * 180.0 / pi_f) as f32;
        e.pitch = (mc_jvm::strict_trig::atan2(e.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        wrap_angles(&mut e.pitch, &mut e.last_pitch, &mut e.base.yaw, &mut e.last_yaw);
        e.pitch = e.last_pitch + (e.pitch - e.last_pitch) * 0.2f32;
        e.base.yaw = e.last_yaw + (e.base.yaw - e.last_yaw) * 0.2f32;
        let q = 0.25f32 as f64;
        let v = (e.base.velocity_x, e.base.velocity_y, e.base.velocity_z);
        if e.in_water {
            for _ in 0..4 {
                out.push(part("bubble", (e.base.x - v.0 * q, e.base.y - v.1 * q, e.base.z - v.2 * q), v));
            }
        } else {
            let px = e.base.x - v.0 * q + e.random.next_double() * 0.6 - 0.3;
            let py = e.base.y - v.1 * q - 0.5;
            let pz = e.base.z - v.2 * q + e.random.next_double() * 0.6 - 0.3;
            out.push(part("portal", (px, py, pz), v));
        }
    }

    /// `ThrownEntity.tick` with `isMultiplayer`.
    fn thrown_client_tick(&mut self, t: &mut ThrownEntity, out: &mut Vec<ClientParticle>) {
        let _ = self.thrown_base_tick(t);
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
        let to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        // (no entity search: `!this.world.isMultiplayer`)
        if let Some(h) = self.ray_trace(from, to) {
            if self.get_block(h.x, h.y, h.z) == 90 {
                // onPortalCollision: only flags that nothing on a client reads
            } else {
                // onCollision: the particles; the removing is the server's
                let p = (t.base.x, t.base.y, t.base.z);
                match t.kind {
                    ThrownKind::Snowball | ThrownKind::Egg => {
                        for _ in 0..8 {
                            out.push(part("snowballpoof", p, (0.0, 0.0, 0.0)));
                        }
                    }
                    ThrownKind::EnderPearl => {
                        for _ in 0..32 {
                            let y = t.base.y + t.random.next_double() * 2.0;
                            let vx = t.random.next_gaussian();
                            let vz = t.random.next_gaussian();
                            out.push(part("portal", (p.0, y, p.2), (vx, 0.0, vz)));
                        }
                    }
                    ThrownKind::Potion | ThrownKind::XpBottle => {}
                }
            }
        }
        t.base.x += t.base.velocity_x;
        t.base.y += t.base.velocity_y;
        t.base.z += t.base.velocity_z;
        let h = (t.base.velocity_x * t.base.velocity_x + t.base.velocity_z * t.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64;
        t.base.yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * 180.0 / pi_f) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        wrap_angles(&mut t.pitch, &mut t.last_pitch, &mut t.base.yaw, &mut t.last_yaw);
        t.pitch = t.last_pitch + (t.pitch - t.last_pitch) * 0.2f32;
        t.base.yaw = t.last_yaw + (t.base.yaw - t.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if t.in_water {
            for _ in 0..4 {
                let q = 0.25f32 as f64;
                out.push(part(
                    "bubble",
                    (t.base.x - t.base.velocity_x * q, t.base.y - t.base.velocity_y * q, t.base.z - t.base.velocity_z * q),
                    (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z),
                ));
            }
            drag = 0.8f32;
        }
        t.base.velocity_x *= drag as f64;
        t.base.velocity_y *= drag as f64;
        t.base.velocity_z *= drag as f64;
        t.base.velocity_y -= t.gravity() as f64;
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        t.base.set_position(x, y, z);
    }

    /// `ArrowEntity.tick` with `isMultiplayer`: an entity it reaches cannot be hurt (`takeDamage` is false on a client), so the arrow
    /// turns back; a block it reaches holds it.
    fn arrow_client_tick(&mut self, a: &mut ArrowEntity, others: &[(u64, Aabb)], out: &mut Vec<ClientParticle>) {
        let _ = self.arrow_base_tick(a);
        let pi_f = (std::f64::consts::PI as f32) as f64;
        if a.last_pitch == 0.0 && a.last_yaw == 0.0 {
            let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
            a.last_yaw = a.base.yaw;
            a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
            a.last_pitch = a.pitch;
        }
        let id = self.get_block(a.block_x, a.block_y, a.block_z);
        if id > 0 {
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
        let mut hit_entity = false;
        let mut best = 0.0f64;
        for (id, shape) in others {
            if !shape.intersects(&area) || (Some(*id) == a.shooter && a.in_air_ticks < 5) {
                continue;
            }
            let g = 0.3f32 as f64;
            if let Some(p) = shape.grown(g, g, g).clip(from, to) {
                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();
                if d < best || best == 0.0 {
                    hit_entity = true;
                    best = d;
                }
            }
        }
        if hit_entity {
            // the damage roll is made before the (false) takeDamage
            let v = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_y * a.base.velocity_y + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
            let mut dmg = crate::math_helper::ceil_d(v as f64 * a.damage);
            if a.critical {
                dmg += a.random.next_int_bounded(dmg / 2 + 2);
            }
            let _ = dmg;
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
            // (the hit sound is the client's own `playSound`; the block's `onEntityCollision` is not run)
            let _ = a.random.next_float();
            a.in_ground = true;
            a.shake = 7;
            a.critical = false;
        }
        if a.critical {
            for i in 0..4 {
                let k = i as f64;
                out.push(part(
                    "crit",
                    (a.base.x + a.base.velocity_x * k / 4.0, a.base.y + a.base.velocity_y * k / 4.0, a.base.z + a.base.velocity_z * k / 4.0),
                    (-a.base.velocity_x, -a.base.velocity_y + 0.2, -a.base.velocity_z),
                ));
            }
        }
        a.base.x += a.base.velocity_x;
        a.base.y += a.base.velocity_y;
        a.base.z += a.base.velocity_z;
        let h = (a.base.velocity_x * a.base.velocity_x + a.base.velocity_z * a.base.velocity_z).sqrt() as f32;
        a.base.yaw = (mc_jvm::strict_trig::atan2(a.base.velocity_x, a.base.velocity_z) * 180.0 / pi_f) as f32;
        a.pitch = (mc_jvm::strict_trig::atan2(a.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        wrap_angles(&mut a.pitch, &mut a.last_pitch, &mut a.base.yaw, &mut a.last_yaw);
        a.pitch = a.last_pitch + (a.pitch - a.last_pitch) * 0.2f32;
        a.base.yaw = a.last_yaw + (a.base.yaw - a.last_yaw) * 0.2f32;
        let mut drag = 0.99f32;
        if a.in_water {
            for _ in 0..4 {
                let q = 0.25f32 as f64;
                out.push(part(
                    "bubble",
                    (a.base.x - a.base.velocity_x * q, a.base.y - a.base.velocity_y * q, a.base.z - a.base.velocity_z * q),
                    (a.base.velocity_x, a.base.velocity_y, a.base.velocity_z),
                ));
            }
            drag = 0.8f32;
        }
        a.base.velocity_x *= drag as f64;
        a.base.velocity_y *= drag as f64;
        a.base.velocity_z *= drag as f64;
        a.base.velocity_y -= 0.05f32 as f64;
        let (x, y, z) = (a.base.x, a.base.y, a.base.z);
        a.base.set_position(x, y, z);
        let mut damage = Vec::new();
        self.check_block_collisions(&mut a.base, &mut damage);
    }

    /// `ProjectileEntity.tick` with `isMultiplayer` (a fireball's `onHit` does nothing on a client, so the motion alone is left).
    fn fireball_client_tick(&mut self, f: &mut FireballEntity, out: &mut Vec<ClientParticle>) {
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
        f.base.x += f.base.velocity_x;
        f.base.y += f.base.velocity_y;
        f.base.z += f.base.velocity_z;
        let h = (f.base.velocity_x * f.base.velocity_x + f.base.velocity_z * f.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64;
        f.base.yaw = (mc_jvm::strict_trig::atan2(f.base.velocity_z, f.base.velocity_x) * 180.0 / pi_f) as f32 + 90.0f32;
        f.pitch = (mc_jvm::strict_trig::atan2(h as f64, f.base.velocity_y) * 180.0 / pi_f) as f32 - 90.0f32;
        wrap_angles(&mut f.pitch, &mut f.last_pitch, &mut f.base.yaw, &mut f.last_yaw);
        f.pitch = f.last_pitch + (f.pitch - f.last_pitch) * 0.2f32;
        f.base.yaw = f.last_yaw + (f.base.yaw - f.last_yaw) * 0.2f32;
        let mut drag = 0.95f32;
        if f.in_water {
            for _ in 0..4 {
                let q = 0.25f32 as f64;
                out.push(part(
                    "bubble",
                    (f.base.x - f.base.velocity_x * q, f.base.y - f.base.velocity_y * q, f.base.z - f.base.velocity_z * q),
                    (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z),
                ));
            }
            drag = 0.8f32;
        }
        f.base.velocity_x += f.accel.0;
        f.base.velocity_y += f.accel.1;
        f.base.velocity_z += f.accel.2;
        f.base.velocity_x *= drag as f64;
        f.base.velocity_y *= drag as f64;
        f.base.velocity_z *= drag as f64;
        out.push(part("smoke", (f.base.x, f.base.y + 0.5, f.base.z), (0.0, 0.0, 0.0)));
        let (x, y, z) = (f.base.x, f.base.y, f.base.z);
        f.base.set_position(x, y, z);
    }

    /// `FireworksEntity.tick` with `isMultiplayer`: the flight, a spark behind it every tick, nothing at the end of its life (the
    /// server removes it and tells the clients).
    fn firework_client_tick(&mut self, f: &mut FireworkEntity, out: &mut Vec<ClientParticle>) {
        self.firework_base_tick(f);
        f.base.velocity_x *= 1.15;
        f.base.velocity_z *= 1.15;
        f.base.velocity_y += 0.04;
        let (vx, vy, vz) = (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z);
        let _ = self.move_entity_ex(&mut f.base, vx, vy, vz, false, true);
        let h = (f.base.velocity_x * f.base.velocity_x + f.base.velocity_z * f.base.velocity_z).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64;
        f.base.yaw = (mc_jvm::strict_trig::atan2(f.base.velocity_x, f.base.velocity_z) * 180.0 / pi_f) as f32;
        f.pitch = (mc_jvm::strict_trig::atan2(f.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        wrap_angles(&mut f.pitch, &mut f.last_pitch, &mut f.base.yaw, &mut f.last_yaw);
        f.pitch = f.last_pitch + (f.pitch - f.last_pitch) * 0.2f32;
        f.base.yaw = f.last_yaw + (f.base.yaw - f.last_yaw) * 0.2f32;
        f.age += 1;
        let vx = f.random.next_gaussian() * 0.05;
        let vz = f.random.next_gaussian() * 0.05;
        out.push(part("fireworksSpark", (f.base.x, f.base.y - 0.3, f.base.z), (vx, -f.base.velocity_y * 0.5, vz)));
    }
}

/// The four `while` loops that bring `lastPitch` / `lastYaw` within half a turn of the new values.
fn wrap_angles(pitch: &mut f32, last_pitch: &mut f32, yaw: &mut f32, last_yaw: &mut f32) {
    while *pitch - *last_pitch < -180.0f32 {
        *last_pitch -= 360.0f32;
    }
    while *pitch - *last_pitch >= 180.0f32 {
        *last_pitch += 360.0f32;
    }
    while *yaw - *last_yaw < -180.0f32 {
        *last_yaw -= 360.0f32;
    }
    while *yaw - *last_yaw >= 180.0f32 {
        *last_yaw += 360.0f32;
    }
}
