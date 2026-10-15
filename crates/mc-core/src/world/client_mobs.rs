//! The client's tick of the mobs a server told it about (D232). A multiplayer client builds a mob from the add packet and ticks it
//! like any entity between the server's position packets (`World.tickEntity` -> `LivingEntity.tick`): the same `tick` with
//! `world.isMultiplayer` true. It runs no AI (a client mob is not locally controlled), but it does run its physics: the
//! interpolation towards the last packet, the 0.98 damping, gravity, the move with the collisions (without the server's tail:
//! no damage, no block touch), the water, and the class' own `mobTick` (a chicken's flap, a squid's tentacles and its pitch, a
//! slime's stretch, the dragon's flight history and its parts, the wither's side heads). What these set - `onGround`, the flap
//! fields, the squid's rotation, the stretch - is what the renderers read.
//!
//! The caller (`net_client::entities`) keeps the packet's target (`lerpX` ... `lerpSteps`) and ticks it first (for a dragon, inside).

use super::*;
use crate::entity::{Aabb, DragonState, Entity, EntityBase, LivingBase, MobKind, PathMob, SquidState};
use crate::math_helper::{cos, sin, sqrt_d, wrap_degrees_d, wrap_degrees_f};

const PI_F: f32 = std::f32::consts::PI;
const PI_FD: f64 = std::f32::consts::PI as f64;

/// `lerpX`, `lerpY`, `lerpZ`, `lerpYaw`, `lerpPitch` and `lerpSteps` of a mob (set by the position packets).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClientLerp {
    pub steps: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

/// A sound a client mob's tick plays on its own (`world.playSound(x, y, z, name, volume, pitch, false)`).
#[derive(Clone, Copy, Debug)]
pub struct ClientSound {
    pub name: &'static str,
    pub pos: (f64, f64, f64),
    pub volume: f32,
    pub pitch: f32,
}

/// What a client mob reads of the other entities the client knows.
pub struct ClientMobCtx<'a> {
    /// The ender crystals: world id and box.
    pub crystals: &'a [(u64, Aabb)],
    /// An entity by network id: its position and eye height (the wither's side heads look at them). The local player is one.
    pub entity: &'a dyn Fn(i32) -> Option<(f64, f64, f64, f32)>,
}

impl World {
    /// `LivingEntity.mobTick`' first part on a client (not for a dragon, which has its own): the interpolation towards the packet's
    /// place, or the damping when there is none. Returns whether it interpolated.
    pub fn client_lerp(e: &mut EntityBase, l: &mut LivingBase, lerp: &mut ClientLerp) -> bool {
        if l.jumping_cooldown > 0 {
            l.jumping_cooldown -= 1;
        }
        if lerp.steps > 0 {
            let n = lerp.steps as f64;
            let x = e.x + (lerp.x - e.x) / n;
            let y = e.y + (lerp.y - e.y) / n;
            let z = e.z + (lerp.z - e.z) / n;
            let dyaw = wrap_degrees_d(lerp.yaw as f64 - e.yaw as f64);
            e.yaw = (e.yaw as f64 + dyaw / n) as f32;
            l.pitch = (l.pitch as f64 + (lerp.pitch as f64 - l.pitch as f64) / n) as f32;
            lerp.steps -= 1;
            e.set_position(x, y, z);
            // setRotation(yaw, pitch): the angles modulo 360
            e.yaw %= 360.0;
            l.pitch %= 360.0;
            true
        } else {
            false
        }
    }

    /// `LivingEntity.tick` of a mob on a client, from `Entity.baseTick`' water to the end of `mobTick` (the walk, the body and the angle
    /// ranges are the caller's). `lerped`: the interpolation ran this tick (`client_lerp`); a dragon takes `lerp` instead and runs it itself.
    pub fn client_mob_tick(&mut self, c: &mut PathMob, lerped: bool, lerp: &mut ClientLerp, ctx: &ClientMobCtx) -> Option<ClientSound> {
        let kind = c.kind;
        if kind == MobKind::EnderDragon {
            return self.client_dragon_tick(c, lerp, ctx);
        }
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            Self::slime_stretch_pre(&mut c.slime);
        }
        let was_on_ground = c.base.on_ground;
        self.remote_mob_move = true;
        // Entity.baseTick: the water (and the flow's push) decides how the mob moves
        self.living_check_water_pub(&mut c.base, &mut c.living);
        if kind == MobKind::Wither {
            // WitherEntity.mobTick: the vertical damping, then the yaw along the horizontal velocity (the tracked target pull is the server's)
            c.base.velocity_y *= 0.6f32 as f64;
            let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
            if vx * vx + vz * vz > 0.05f32 as f64 {
                c.base.yaw = (mc_jvm::strict_trig::atan2(vz, vx) as f32) * (180.0f32 / PI_F) - 90.0f32;
            }
        }
        // LivingEntity.mobTick (lerpSteps is 0: not locally controlled -> damping)
        {
            let (e, l) = (&mut c.base, &mut c.living);
            if !lerped {
                e.velocity_x *= 0.98;
                e.velocity_y *= 0.98;
                e.velocity_z *= 0.98;
            }
            if e.velocity_x.abs() < 0.005 {
                e.velocity_x = 0.0;
            }
            if e.velocity_y.abs() < 0.005 {
                e.velocity_y = 0.0;
            }
            if e.velocity_z.abs() < 0.005 {
                e.velocity_z = 0.0;
            }
            if l.health <= 0.0 {
                l.jumping = false;
                l.sideways_speed = 0.0;
                l.forward_speed = 0.0;
                l.rotation_speed = 0.0;
            }
            // (`jumping` stays false: the jump block only resets the cooldown)
            l.jumping = false;
            l.jumping_cooldown = 0;
            l.sideways_speed *= 0.98f32;
            l.forward_speed *= 0.98f32;
            l.rotation_speed *= 0.9f32;
            let (s, f) = (l.sideways_speed, l.forward_speed);
            if l.water_mob {
                // SquidEntity.moveRelative: just move
                self.living_move(e, l);
            } else if l.flying_mob {
                self.flying_move_relative(e, l, s, f);
            } else {
                self.living_travel(e, l, s, f, None);
            }
        }
        self.remote_mob_move = false;
        // the class' own mobTick
        match kind {
            MobKind::Chicken => Self::chicken_client_tick(c),
            MobKind::Squid => {
                let squid_in_water = self.squid_is_in_water(&mut c.base);
                Self::squid_client_tick(&mut c.base, &mut c.living, &mut c.squid, squid_in_water);
            }
            MobKind::Wither => self.wither_client_heads(c, ctx),
            MobKind::Slime | MobKind::MagmaCube => {
                // the landing of `SlimeEntity.tick` after `super.tick()` (the particles and the sound are the caller's)
                let s = &mut c.slime;
                if c.base.on_ground && !was_on_ground {
                    s.target_stretch = -0.5f32;
                } else if !c.base.on_ground && was_on_ground {
                    s.target_stretch = 1.0f32;
                }
                s.target_stretch *= 0.6f32;
                // (`isMultiplayer`: setSize(0.6F * size, 0.6F * size) every tick)
                let size = s.size as f32;
                let (x, y, z) = (c.base.x, c.base.y, c.base.z);
                c.base.set_size(0.6f32 * size, 0.6f32 * size);
                c.base.set_position(x, y, z);
            }
            _ => {}
        }
        None
    }

    /// `ChickenEntity.mobTick` after `super.mobTick()` (the egg is the server's).
    fn chicken_client_tick(c: &mut PathMob) {
        c.last_flap_progress = c.flap_progress;
        c.last_flap_speed = c.flap_speed;
        c.flap_speed = (c.flap_speed as f64 + (if c.base.on_ground { -1 } else { 4 }) as f64 * 0.3) as f32;
        c.flap_speed = c.flap_speed.clamp(0.0, 1.0);
        if !c.base.on_ground && c.flapping < 1.0 {
            c.flapping = 1.0;
        }
        c.flapping = (c.flapping as f64 * 0.9) as f32;
        if !c.base.on_ground && c.base.velocity_y < 0.0 {
            c.base.velocity_y *= 0.6;
        }
        c.flap_progress += c.flapping * 2.0f32;
    }

    /// `SquidEntity.mobTick` after `super.mobTick()` on a client: the tentacles, the body turning with the velocity the server told (the
    /// velocity itself is the server's).
    fn squid_client_tick(e: &mut EntityBase, l: &mut LivingBase, s: &mut SquidState, in_water: bool) {
        const TAU32: f32 = (std::f64::consts::PI * 2.0) as f32;
        s.tentacle_movement += s.tentacle_speed;
        if s.tentacle_movement > TAU32 {
            s.tentacle_movement -= TAU32;
            if l.random.next_int_bounded(10) == 0 {
                s.tentacle_speed = 1.0f32 / (l.random.next_float() + 1.0f32) * 0.2f32;
            }
        }
        if in_water {
            if s.tentacle_movement < PI_F {
                let f = s.tentacle_movement / PI_F;
                s.tentacle_rotation = sin(f * f * PI_F) * PI_F * 0.25f32;
                if f as f64 > 0.75 {
                    s.speed = 1.0;
                    s.rotation_speed = 1.0;
                } else {
                    s.rotation_speed *= 0.8f32;
                }
            } else {
                s.tentacle_rotation = 0.0;
                s.speed *= 0.9f32;
                s.rotation_speed *= 0.99f32;
            }
            let h = sqrt_d(e.velocity_x * e.velocity_x + e.velocity_z * e.velocity_z);
            l.body_yaw += (-(mc_jvm::strict_trig::atan2(e.velocity_x, e.velocity_z) as f32) * 180.0f32 / PI_F - l.body_yaw) * 0.1f32;
            e.yaw = l.body_yaw;
            s.body_roll += PI_F * s.rotation_speed * 1.5f32;
            s.body_pitch += (-(mc_jvm::strict_trig::atan2(h as f64, e.velocity_y) as f32) * 180.0f32 / PI_F - s.body_pitch) * 0.1f32;
        } else {
            s.tentacle_rotation = crate::math_helper::abs_f(sin(s.tentacle_movement)) * PI_F * 0.25f32;
            s.body_pitch = (s.body_pitch as f64 + (-90.0f32 - s.body_pitch) as f64 * 0.02) as f32;
        }
    }

    /// `WitherEntity.mobTick` after `super.mobTick()` on a client: the side heads turn towards what the synced data names (entries
    /// 18 and 19; the first head's is the server's pull), or with the body.
    fn wither_client_heads(&mut self, c: &mut PathMob, ctx: &ClientMobCtx) {
        let (e, l) = (&mut c.base, &mut c.living);
        let Some(w) = l.wither.as_mut() else { return };
        for i in 0..2 {
            w.prev_side_head_yaws[i] = w.side_head_yaws[i];
            w.prev_side_head_pitches[i] = w.side_head_pitches[i];
        }
        let tracked = w.tracked;
        let body_yaw = l.body_yaw;
        for i in 0..2usize {
            let nid = tracked[i + 1];
            let target = if nid > 0 { (ctx.entity)(nid) } else { None };
            let Some(w) = l.wither.as_mut() else { return };
            if let Some((tx, ty, tz, eye)) = target {
                let (hx, hy, hz) = wither_head_pos(e, body_yaw, i as i32 + 1);
                let dx = tx - hx;
                let dy = ty + eye as f64 - hy;
                let dz = tz - hz;
                let h = sqrt_d(dx * dx + dz * dz) as f64;
                let yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / PI_FD) as f32 - 90.0f32;
                let pitch = (-(mc_jvm::strict_trig::atan2(dy, h) * 180.0 / PI_FD)) as f32;
                w.side_head_pitches[i] = next_angle(w.side_head_pitches[i], pitch, 40.0f32);
                w.side_head_yaws[i] = next_angle(w.side_head_yaws[i], yaw, 10.0f32);
            } else {
                w.side_head_yaws[i] = next_angle(w.side_head_yaws[i], body_yaw, 10.0f32);
            }
        }
    }

    /// `EnderDragonEntity.mobTick()` on a client: the wings, the flight history, the interpolation towards the packet, the parts placed
    /// by the history (the flight itself is the server's).
    fn client_dragon_tick(&mut self, c: &mut PathMob, lerp: &mut ClientLerp, ctx: &ClientMobCtx) -> Option<ClientSound> {
        let mut d = c.living.dragon.take()?;
        // the wings' downbeat (`isMultiplayer`): the cosine of the wing position climbs through -0.3
        let mut sound = None;
        {
            let wing = cos(d.wing_position * PI_F * 2.0f32);
            let last = cos(d.last_wing_position * PI_F * 2.0f32);
            if last <= -0.3f32 && wing >= -0.3f32 {
                let pitch = 0.8f32 + c.living.random.next_float() * 0.3f32;
                sound = Some(ClientSound { name: "mob.enderdragon.wings", pos: (c.base.x, c.base.y, c.base.z), volume: 5.0, pitch });
            }
        }
        d.last_wing_position = d.wing_position;
        if c.living.health <= 0.0 {
            // the death: tickPostDeath's part (the dragon rises and turns; the explosion particles are the caller's)
            let r = &c.living.random;
            r.next_float();
            r.next_float();
            r.next_float();
            d.ticks_since_death += 1;
            Self::move_no_clip(&mut c.base, 0.0, 0.1f32 as f64, 0.0);
            c.base.yaw += 20.0f32;
            c.living.body_yaw = c.base.yaw;
            c.living.dragon = Some(d);
            return sound;
        }
        // tickEndCrystalInteraction
        if let Some(cid) = d.connected_crystal {
            if !ctx.crystals.iter().any(|(id, _)| *id == cid) {
                d.connected_crystal = None;
            } else if c.base.ticks % 10 == 0 && c.living.health < c.living.max_health {
                c.living.health = (c.living.health + 1.0f32).clamp(0.0, c.living.max_health);
            }
        }
        if c.living.random.next_int_bounded(10) == 0 {
            let g = 32.0f32 as f64;
            let b = c.base.shape.grown(g, g, g);
            let mut best: Option<u64> = None;
            let mut best_d = f64::MAX;
            for (id, shape) in ctx.crystals {
                if !shape.intersects(&b) {
                    continue;
                }
                let (cx, cy, cz) = ((shape.min_x + shape.max_x) / 2.0, (shape.min_y + shape.max_y) / 2.0 + 1.0, (shape.min_z + shape.max_z) / 2.0);
                let (dx, dy, dz) = (cx - c.base.x, cy - c.base.y, cz - c.base.z);
                let dist = dx * dx + dy * dy + dz * dz;
                if dist < best_d {
                    best_d = dist;
                    best = Some(*id);
                }
            }
            d.connected_crystal = best;
        }
        let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
        let wing = 0.2f32 / (sqrt_d(vx * vx + vz * vz) * 10.0f32 + 1.0f32);
        let wing = wing * (2.0f64.powf(c.base.velocity_y) as f32);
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
        if lerp.steps > 0 {
            let n = lerp.steps as f64;
            let x = c.base.x + (lerp.x - c.base.x) / n;
            let y = c.base.y + (lerp.y - c.base.y) / n;
            let z = c.base.z + (lerp.z - c.base.z) / n;
            let dyaw = wrap_degrees_d(lerp.yaw as f64 - c.base.yaw as f64);
            c.base.yaw = (c.base.yaw as f64 + dyaw / n) as f32;
            c.living.pitch = (c.living.pitch as f64 + (lerp.pitch as f64 - c.living.pitch as f64) / n) as f32;
            lerp.steps -= 1;
            c.base.set_position(x, y, z);
            c.base.yaw %= 360.0;
            c.living.pitch %= 360.0;
        }
        c.living.body_yaw = c.base.yaw;
        self.dragon_place_parts(&mut c.base, &c.living, &mut d);
        c.living.dragon = Some(d);
        sound
    }

    /// The part of `EnderDragonEntity.mobTick` that sizes the parts and places them by the flight history (no fling, no damage, no
    /// block destruction: those are the server's).
    fn dragon_place_parts(&mut self, e: &mut EntityBase, l: &LivingBase, d: &mut DragonState) {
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
        let health = l.health;
        let pitch_a = (Self::dragon_segment_properties(d, health, 5)[1] - Self::dragon_segment_properties(d, health, 10)[1]) as f32 * 10.0f32 / 180.0f32 * PI_F;
        let f3 = cos(pitch_a);
        let f36 = -sin(pitch_a);
        let f5 = e.yaw * PI_F / 180.0f32;
        let f38 = sin(f5);
        let f7 = cos(f5);
        let (x, y, z) = (e.x, e.y, e.z);
        d.parts[DRAGON_BODY].place(x + (f38 * 0.5f32) as f64, y, z - (f7 * 0.5f32) as f64);
        d.parts[DRAGON_RIGHT_WING].place(x + (f7 * 4.5f32) as f64, y + 2.0, z + (f38 * 4.5f32) as f64);
        d.parts[DRAGON_LEFT_WING].place(x - (f7 * 4.5f32) as f64, y + 2.0, z - (f38 * 4.5f32) as f64);
        let seg5 = Self::dragon_segment_properties(d, health, 5);
        let seg0 = Self::dragon_segment_properties(d, health, 0);
        let hy = e.yaw * PI_F / 180.0f32 - l.rotation_speed * 0.01f32;
        let f43 = sin(hy);
        let f45 = cos(hy);
        d.parts[DRAGON_HEAD].place(x + (f43 * 5.5f32 * f3) as f64, y + (seg0[1] - seg5[1]) * 1.0 + (f36 * 5.5f32) as f64, z - (f45 * 5.5f32 * f3) as f64);
        for k in 0..3 {
            let part = [DRAGON_TAIL_BASE, DRAGON_TAIL_MIDDLE, DRAGON_TAIL_END][k];
            let seg = Self::dragon_segment_properties(d, health, 12 + k as i32 * 2);
            let wrapped = wrap_degrees_d(seg[0] - seg5[0]) as f32;
            let f47 = e.yaw * PI_F / 180.0f32 + wrapped * PI_F / 180.0f32 * 1.0f32;
            let f48 = sin(f47);
            let f49 = cos(f47);
            let f50 = 1.5f32;
            let f52 = (k as f32 + 1.0f32) * 2.0f32;
            d.parts[part].place(
                x - ((f38 * f50 + f48 * f52) * f3) as f64,
                y + (seg[1] - seg5[1]) * 1.0 - ((f52 + f50) * f36) as f64 + 1.5,
                z + ((f7 * f50 + f49 * f52) * f3) as f64,
            );
        }
    }

    /// `EnderCrystalEntity.tick` (the same on a client: the render counter, and the fire it stands in).
    pub fn crystal_client_tick(&mut self, c: &mut crate::entity::CrystalEntity) {
        self.crystal_tick(c);
    }
}

/// `WitherEntity.getHeadX/Y/Z(i)`: head 0 is the body's top, the side heads sit 1.3 to either side of it.
fn wither_head_pos(e: &EntityBase, body_yaw: f32, head: i32) -> (f64, f64, f64) {
    if head <= 0 {
        return (e.x, e.y + 3.0, e.z);
    }
    let a = (body_yaw + (180 * (head - 1)) as f32) / 180.0f32 * PI_F;
    (e.x + cos(a) as f64 * 1.3, e.y + 2.2, e.z + sin(a) as f64 * 1.3)
}

/// `WitherEntity.getNextAngle(previous, wanted, maxDelta)`.
fn next_angle(prev: f32, wanted: f32, max_delta: f32) -> f32 {
    let mut d = wrap_degrees_f(wanted - prev);
    if d > max_delta {
        d = max_delta;
    }
    if d < -max_delta {
        d = -max_delta;
    }
    prev + d
}

/// The entities of a world that are ender crystals: id and box (what the dragon of a world looks for).
pub fn crystals_of<'a>(entities: impl Iterator<Item = &'a Entity>) -> Vec<(u64, Aabb)> {
    entities.filter_map(|e| if let Entity::Crystal(c) = e { Some((c.base.id, c.base.shape)) } else { None }).collect()
}
