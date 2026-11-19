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
use super::client_ticks::ClientParticle;
use crate::entity::{Aabb, BatEntity, DragonState, Entity, EntityBase, LivingBase, MobKind, PathMob};
use crate::math_helper::{cos, floor_d, sin, sqrt_d, wrap_degrees_d, wrap_degrees_f};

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

/// What one tick of a client mob makes: the sounds it plays itself and the particles it adds (`world.playSound`, `world.addParticle`).
#[derive(Default)]
pub struct ClientOut {
    pub sounds: Vec<ClientSound>,
    pub particles: Vec<ClientParticle>,
}

/// What a saddled horse reads of its rider (`HorseBaseEntity.moveRelative`): the angles it takes over and `forwardSpeed`.
#[derive(Clone, Copy, Debug)]
pub struct ClientRider {
    pub yaw: f32,
    pub pitch: f32,
    pub forward: f32,
}

/// What a client mob reads of the other entities the client knows.
pub struct ClientMobCtx<'a> {
    /// The rider of this mob (`rider`), if the client has one: the local player, a remote player or a mob.
    pub rider: Option<ClientRider>,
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
    /// The sounds and particles the tick makes - the steps, the splash, the fall, a blaze's smoke - are returned.
    pub fn client_mob_tick(&mut self, c: &mut PathMob, lerped: bool, lerp: &mut ClientLerp, ctx: &ClientMobCtx) -> ClientOut {
        self.remote_mob_move = true;
        // VOX: a villager asleep in its bed is pinned (as the server pins it): no velocity, no push by the water or by another entity
        let asleep = c.vox_asleep();
        let pinned = (c.base.x, c.base.y, c.base.z);
        if asleep {
            (c.base.velocity_x, c.base.velocity_y, c.base.velocity_z) = (0.0, 0.0, 0.0);
        }
        if c.kind == MobKind::Villager {
            c.living.pushes = !asleep;
        }
        let push_off = self.liquid_push_off;
        self.liquid_push_off = push_off || asleep;
        self.client_mob_tick_inner(c, lerped, lerp, ctx);
        self.liquid_push_off = push_off;
        if asleep {
            // (the tick's own move - the gravity, the buoyancy - leaves no trace: the lerp of this tick was made before)
            c.base.set_position(pinned.0, pinned.1, pinned.2);
            (c.base.velocity_x, c.base.velocity_y, c.base.velocity_z) = (0.0, 0.0, 0.0);
        }
        self.remote_mob_move = false;
        ClientOut { sounds: std::mem::take(&mut self.remote_sounds), particles: std::mem::take(&mut self.remote_particles) }
    }

    /// `Entity.baseTick`'s sprint particle: an entity that is sprinting and was not in the water at the end of the last tick adds a
    /// fragment of the block under its feet (`tilecrack_<id>_<metadata>`), two `nextFloat` of its own Random for x and z, thrown up
    /// and back against the velocity. Nothing over air. (A server world draws the same two floats and shows nothing.)
    pub fn sprint_particle(&mut self, e: &EntityBase, in_water: bool, random: &mc_jvm::JavaRandom) -> Option<ClientParticle> {
        if !e.sprinting || in_water {
            return None;
        }
        let (bx, by, bz) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
        let id = self.get_block(bx, by, bz);
        if id <= 0 {
            return None;
        }
        let meta = self.get_block_metadata(bx, by, bz);
        let x = e.x + (random.next_float() as f64 - 0.5) * e.width as f64;
        let z = e.z + (random.next_float() as f64 - 0.5) * e.width as f64;
        Some(ClientParticle { name: format!("tilecrack_{id}_{meta}").into(), pos: (x, e.shape.min_y + 0.1, z), vel: (-e.velocity_x * 4.0, 1.5, -e.velocity_z * 4.0) })
    }

    /// `Entity.baseTick` of another player on a client (`RemoteClientPlayerEntity`): the sprint particle, then the water (`inWater`, the
    /// splash on entering it). The rest of its tick is the caller's.
    pub fn client_player_base_tick(&mut self, p: &mut crate::entity::PlayerEntity) -> ClientOut {
        self.remote_mob_move = true;
        if let Some(cp) = self.sprint_particle(&p.base, p.living.in_water, &p.living.random) {
            self.remote_particles.push(cp);
        }
        self.living_check_water_pub(&mut p.base, &mut p.living);
        p.base.first_tick = false;
        // (a remote player's eyes are at 1.82, `RemoteClientPlayerEntity.getEyeHeight`; an invulnerable one never drowns)
        let invulnerable = p.abilities.invulnerable;
        let breathes = p.living.has_effect(super::effects::WATER_BREATHING) || invulnerable;
        let under = p.living.is_alive(&p.base) && self.is_submerged_in_water_eyes(&p.base, p.base.y + 1.82f32 as f64);
        self.client_drown_tick(&p.base, &mut p.living.breath, &p.living.random, &p.inventory.armor, under.then_some((!breathes, !breathes)));
        self.remote_mob_move = false;
        ClientOut { sounds: std::mem::take(&mut self.remote_sounds), particles: std::mem::take(&mut self.remote_particles) }
    }

    /// `LivingEntity.baseTick`'s drowning on a client (`isMultiplayer`) for the entity the client ticks - a mob, a bat or another player. The
    /// air is `getBreath()`: synced data 1, which the client counts down between the server's packets. `rule` is `None` out of the water (or
    /// dead): the air is 300. Under water it is `Some((update, drowns))`: the air goes down by one a tick unless Respiration saves it
    /// (`update`); at -20 it is 0 again, 8 `bubble`s come from the body (three float differences each, the entity's own Random) and DROWN 2
    /// hurts - a client's `takeDamage` is false, so that is all (`drowns`).
    pub(super) fn client_drown_tick(&mut self, e: &EntityBase, breath: &mut i32, random: &mc_jvm::JavaRandom, equipment: &[Option<crate::item::ItemStack>], rule: Option<(bool, bool)>) {
        let Some((update, drowns)) = rule else {
            *breath = crate::bp_ext::air::out_of_water(self.backports.is(mc_backports::Feature::AirRefill), *breath);
            return;
        };
        if update {
            *breath = super::protection::update_breath_underwater(equipment, *breath, random);
        }
        if drowns && *breath == -20 {
            *breath = 0;
            for _ in 0..8 {
                let dx = random.next_float() - random.next_float();
                let dy = random.next_float() - random.next_float();
                let dz = random.next_float() - random.next_float();
                self.client_particle(ClientParticle { name: "bubble".into(), pos: (e.x + dx as f64, e.y + dy as f64, e.z + dz as f64), vel: (e.velocity_x, e.velocity_y, e.velocity_z) });
            }
        }
    }

    /// `PlayerEntity.tick` of another player's body whose flag 4 (`isUsingItem`) is set, in the last 25 ticks of the use, every fourth:
    /// `onConsumeItem(stack, 5)` - food gives 5 `iconcrack_<id>` bits at the mouth (`RemoteClientPlayerEntity.getEyeHeight()` is 1.82); the
    /// sound is the server's (`Entity.playSound` of a client's world is silent). The entity's own `Random` and `Math.random()` are drawn
    /// as the original does, the sound's arguments included. A drink or a sword has no bits.
    pub fn client_remote_player_consume(&mut self, p: &mut crate::entity::PlayerEntity, item: i32, out: &mut Vec<ClientParticle>) {
        if super::mining::food(item).is_some() {
            self.player_consume_draws(p, 5, item, 1.82f32, out);
        }
    }

    /// `BatEntity.tick` on a client: the physics of any mob (the bat steers by the server's velocity packets), then a roosting bat is
    /// held under its ceiling and a flying one slows its fall.
    pub fn client_bat_tick(&mut self, b: &mut BatEntity, lerped: bool) -> ClientOut {
        self.remote_mob_move = true;
        self.living_check_water_pub(&mut b.base, &mut b.living);
        b.base.first_tick = false;
        let (update, drowns) = breath_flags(&b.living);
        let under = b.living.is_alive(&b.base) && self.is_submerged_in_water(&b.base, &b.living);
        self.client_drown_tick(&b.base, &mut b.living.breath, &b.living.random, &b.living.equipment, under.then_some((update, drowns)));
        self.client_living_physics(&mut b.base, &mut b.living, lerped, None);
        if b.roosting {
            b.base.velocity_x = 0.0;
            b.base.velocity_y = 0.0;
            b.base.velocity_z = 0.0;
            // the position only, not the box
            b.base.y = floor_d(b.base.y) as f64 + 1.0 - b.base.height as f64;
        } else {
            b.base.velocity_y *= 0.6f32 as f64;
        }
        self.remote_mob_move = false;
        ClientOut { sounds: std::mem::take(&mut self.remote_sounds), particles: std::mem::take(&mut self.remote_particles) }
    }

    /// `LivingEntity.mobTick` as a client runs it (`lerpSteps` is 0 when it did not interpolate: not locally controlled -> the damping;
    /// no AI), then `moveRelative` - the `Entity.move` with its sounds.
    fn client_living_physics(&mut self, e: &mut EntityBase, l: &mut LivingBase, lerped: bool, rider: Option<ClientRider>) {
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
        // (`isDead()`: a horse's is "ridden and saddled, eating or rearing")
        let dead = match l.horse.as_ref() {
            Some(h) => h.movement_blocked(),
            None => l.health <= 0.0,
        };
        if dead {
            l.jumping = false;
            l.sideways_speed = 0.0;
            l.forward_speed = 0.0;
            l.rotation_speed = 0.0;
        }
        // (`entity_net_smooth`: no velocity deeper into a block the box already overlaps)
        if self.remote_net_smooth {
            self.net_smooth_guard(e);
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
        } else if l.horse.is_some() {
            self.horse_client_move_relative(e, l, s, f, rider);
        } else {
            self.living_travel(e, l, s, f, None);
        }
    }

    /// `HorseBaseEntity.moveRelative(sideways, forwards)` on a client (`isMultiplayer`). A saddled horse with a rider takes the rider's
    /// angles and does not move itself at all (`setSpeed` and `super.moveRelative` are the server's): the packets carry it, the
    /// walk is read off the distance they moved it. Any other horse has the plain step height and air speed and travels like a mob.
    fn horse_client_move_relative(&mut self, e: &mut EntityBase, l: &mut LivingBase, sideways: f32, forwards: f32, rider: Option<ClientRider>) {
        let saddled = l.horse.as_ref().expect("a horse").flag(4);
        let Some(r) = rider.filter(|_| saddled) else {
            e.step_height = 0.5f32;
            l.speed_in_air = 0.02f32;
            self.living_travel(e, l, sideways, forwards, None);
            return;
        };
        e.yaw = r.yaw;
        l.last_yaw = r.yaw;
        l.pitch = r.pitch * 0.5f32;
        // setRotation(yaw, pitch)
        e.yaw %= 360.0f32;
        l.pitch %= 360.0f32;
        l.head_yaw = e.yaw;
        l.body_yaw = e.yaw;
        if r.forward <= 0.0f32 {
            l.horse.as_mut().expect("a horse").sound_ticks = 0;
        }
        // (the jump: `jumpStrength` is only ever set by the server's packet handler, never on a client)
        assert!(l.horse.as_ref().expect("a horse").jump_strength == 0.0f32, "a jump of a ridden horse on a client is not ported");
        e.step_height = 1.0f32;
        l.speed_in_air = l.speed * 0.1f32;
        if e.on_ground {
            let h = l.horse.as_mut().expect("a horse");
            h.jump_strength = 0.0f32;
            h.in_air = false;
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

    fn client_mob_tick_inner(&mut self, c: &mut PathMob, lerped: bool, lerp: &mut ClientLerp, ctx: &ClientMobCtx) {
        let kind = c.kind;
        if kind == MobKind::EnderDragon {
            self.client_dragon_tick(c, lerp, ctx);
            return;
        }
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            Self::slime_stretch_pre(&mut c.slime);
        }
        if kind == MobKind::Silverfish {
            // SilverfishEntity.tick: bodyYaw = yaw before the tick
            c.living.body_yaw = c.base.yaw;
        }
        let was_on_ground = c.base.on_ground;
        // Entity.baseTick: the sprint particle, then the water (and the flow's push) decides how the mob moves
        if let Some(cp) = self.sprint_particle(&c.base, c.living.in_water, &c.living.random) {
            self.remote_particles.push(cp);
        }
        self.living_check_water_pub(&mut c.base, &mut c.living);
        // (the end of `Entity.baseTick`, then `LivingEntity.baseTick`'s drowning)
        c.base.first_tick = false;
        let (update, drowns) = breath_flags(&c.living);
        let under = c.living.is_alive(&c.base) && self.is_submerged_in_water(&c.base, &c.living);
        self.client_drown_tick(&c.base, &mut c.living.breath, &c.living.random, &c.living.equipment, under.then_some((update, drowns)));
        // MobEntity.baseTick: the client plays the ambient sound of its copy as well (`isMultiplayer` does not guard it), and draws for it
        if c.living.is_alive(&c.base) {
            let delay = c.mob.ambient_sound_delay;
            c.mob.ambient_sound_delay += 1;
            if c.living.random.next_int_bounded(1000) < delay {
                c.mob.ambient_sound_delay = -c.living.ambient_interval;
                self.mob_play_ambient_sound(c);
            }
        }
        // the class' own mobTick, before `super.mobTick()`
        match kind {
            MobKind::Wither => {
                // WitherEntity.mobTick: the vertical damping, then the yaw along the horizontal velocity (the tracked target pull is the server's)
                c.base.velocity_y *= 0.6f32 as f64;
                let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
                if vx * vx + vz * vz > 0.05f32 as f64 {
                    c.base.yaw = (mc_jvm::strict_trig::atan2(vz, vx) as f32) * (180.0f32 / PI_F) - 90.0f32;
                }
            }
            MobKind::Blaze => self.blaze_client_pre(c),
            MobKind::Enderman => self.enderman_client_pre(c),
            // HorseBaseEntity.mobTick: `type = 1` now and then (the rearing counter the model reads), then `super.mobTick()`
            MobKind::Horse => {
                c.living.horse.as_mut().expect("a horse").ridden = c.base.rider.is_some();
                Self::horse_mob_tick_pre(&mut c.living);
            }
            // SheepEntity.mobTick: `isMultiplayer` -> the grazing counts down
            MobKind::Sheep => c.eat_grass_timer = (c.eat_grass_timer - 1).max(0),
            _ => {}
        }
        // LivingEntity.mobTick
        self.client_living_physics(&mut c.base, &mut c.living, lerped, ctx.rider);
        // AnimalEntity.mobTick (the `super.mobTick()` of the class' own): the love the client's own feeding started
        if super::client_predict::mob_is_animal(kind) {
            self.client_animal_love(c);
        }
        // the class' own mobTick
        match kind {
            MobKind::Chicken => Self::chicken_client_tick(c),
            MobKind::Squid => {
                self.squid_client_tick(&mut c.base, &mut c.living, &mut c.squid);
            }
            MobKind::Wither => {
                self.wither_client_heads(c, ctx);
                // WitherEntity.mobTick's particles
                self.wither_particles(&c.base, &mut c.living);
            }
            MobKind::Slime | MobKind::MagmaCube => {
                // the landing of `SlimeEntity.tick` after `super.tick()`: the particles, the sound's draws (it is silent on a client) and
                // the stretch
                self.slime_landing(&mut c.base, &mut c.living, &mut c.slime, was_on_ground);
                // (`isMultiplayer`: setSize(0.6F * size, 0.6F * size) every tick)
                let size = c.slime.size as f32;
                let (x, y, z) = (c.base.x, c.base.y, c.base.z);
                c.base.set_size(0.6f32 * size, 0.6f32 * size);
                c.base.set_position(x, y, z);
            }
            MobKind::IronGolem => self.iron_golem_client_tick(c),
            MobKind::SnowGolem => self.snow_golem_client_tick(c),
            _ => {}
        }
        // the class' own tick, after `LivingEntity.tick`
        if kind == MobKind::Wolf {
            self.wolf_tick_tail(&mut c.base, &mut c.living, &mut c.tame);
        }
        if kind == MobKind::Horse {
            // HorseBaseEntity.tick: the rearing counter, the three animation progresses (the renderer and the rider's lift read them)
            Self::horse_tick_tail(&mut c.living, true);
            c.living.horse.as_mut().expect("a horse").anim_driven = true;
        }
    }

    /// `LivingEntity.tick` after `mobTick` for a living entity of a client: the walk, `bodyMovement` and the ranges of the angles.
    /// `MobEntity.bodyMovement` runs the body control when the class has the new AI (`aiEnabled()`), `LivingEntity`'s turning by the
    /// velocity when it does not.
    pub fn client_living_rest(&mut self, e: &mut Entity) {
        match e {
            Entity::PathMob(m) => self.living_tick_rest(&mut m.base, &mut m.living, Some(&mut m.mob)),
            Entity::Bat(b) => self.living_tick_rest(&mut b.base, &mut b.living, Some(&mut b.mob)),
            Entity::Player(p) => self.living_tick_rest(&mut p.base, &mut p.living, None),
            _ => {}
        }
    }

    /// `AnimalEntity.mobTick` after `LivingEntity.mobTick`: an animal that is a baby (or no longer a grown one) is out of love; the love
    /// timer counts down and every tenth tick a heart rises (three gaussians for its drift, three floats for its place). A client's timer
    /// is only ever started by its own feeding (`lovePlayer`; the server's is not synced, its event 18 shows seven hearts once).
    fn client_animal_love(&mut self, c: &mut PathMob) {
        if c.age != 0 {
            c.in_love = 0;
        }
        if c.in_love > 0 {
            c.in_love -= 1;
            if c.in_love % 10 == 0 {
                let r = &c.living.random;
                let vx = r.next_gaussian() * 0.02;
                let vy = r.next_gaussian() * 0.02;
                let vz = r.next_gaussian() * 0.02;
                let width = c.base.width;
                let x = c.base.x + (r.next_float() * width * 2.0f32 - width) as f64;
                let y = c.base.y + 0.5 + (r.next_float() * c.base.height) as f64;
                let z = c.base.z + (r.next_float() * width * 2.0f32 - width) as f64;
                self.remote_particles.push(ClientParticle { name: "heart".into(), pos: (x, y, z), vel: (vx, vy, vz) });
            }
        } else {
            c.breeding_ticks = 0;
        }
    }

    /// `BlazeEntity.mobTick` before `super.mobTick()` on a client: the crackle now and then, the fall slowed to 0.6, and two puffs of
    /// smoke inside the box (the hovering, the drowning and the fireballs are the server's).
    fn blaze_client_pre(&mut self, c: &mut PathMob) {
        let r = &c.living.random;
        if r.next_int_bounded(24) == 0 {
            // (`world.playSound(x, y, z, "fire.fire", ...)`, the 6-argument one: silent on a client; the draws are made)
            let _volume = 1.0f32 + r.next_float();
            let _pitch = r.next_float() * 0.7f32 + 0.3f32;
        }
        if !c.base.on_ground && c.base.velocity_y < 0.0 {
            c.base.velocity_y *= 0.6;
        }
        for _ in 0..2 {
            let x = c.base.x + (r.next_double() - 0.5) * c.base.width as f64;
            let y = c.base.y + r.next_double() * c.base.height as f64;
            let z = c.base.z + (r.next_double() - 0.5) * c.base.width as f64;
            self.remote_particles.push(ClientParticle { name: "largesmoke".into(), pos: (x, y, z), vel: (0.0, 0.0, 0.0) });
        }
    }

    /// `EndermanEntity.mobTick` before `super.mobTick()` on a client. What `isMultiplayer` skips: the carrying of blocks, the sun, and
    /// the work of the target (a client has no `walkTarget`). What it does not: the water and the rain "hurt" it (`takeDamage` angers it
    /// and then answers false), the portal particles, and `teleport()` when it is wet or burning - the 64 spots, the 128 particles of a
    /// success, the two sounds - and the angry flag (synced data 18) that a client calms by itself, 1 in 100 a tick.
    fn enderman_client_pre(&mut self, c: &mut PathMob) {
        if self.entity_in_water_or_rain(&c.base, &c.living) {
            self.enderman_take_drowning(&mut c.base, &mut c.living, &mut c.mob);
        }
        // (`lastTarget != walkTarget`: both are null on a client)
        let r = &c.living.random;
        for _ in 0..2 {
            let x = c.base.x + (r.next_double() - 0.5) * c.base.width as f64;
            let y = c.base.y + r.next_double() * c.base.height as f64 - 0.25;
            let z = c.base.z + (r.next_double() - 0.5) * c.base.width as f64;
            let vx = (r.next_double() - 0.5) * 2.0;
            let vy = -r.next_double();
            let vz = (r.next_double() - 0.5) * 2.0;
            self.remote_particles.push(ClientParticle { name: "portal".into(), pos: (x, y, z), vel: (vx, vy, vz) });
        }
        // (`EndermanEntity`: `isInWaterOrRain() || isOnFire()`, and `Entity.isOnFire` is the timer or the synced flag)
        let burning = !c.base.immune_to_fire && (c.base.on_fire_timer > 0 || c.base.fire_flag);
        if self.entity_in_water_or_rain(&c.base, &c.living) || burning {
            c.mob.walk_target = None;
            c.living.set_ender_angry(false);
            c.ender.attacked_by_player = false;
            self.enderman_teleport(&mut c.base, &mut c.living);
        }
        if c.living.ender_angry && !c.ender.attacked_by_player && c.living.random.next_int_bounded(100) == 0 {
            c.living.set_ender_angry(false);
        }
        c.living.jumping = false;
    }

    /// `SnowGolemEntity.mobTick` after `super.mobTick()` on a client: the rain and the heat do it no harm (`takeDamage` is false), but
    /// the snow trail is an unguarded `world.setBlock` - the client lays its own layers on its own world, on the four cells round its
    /// feet where the biome is cold, wherever its eased position puts them.
    fn snow_golem_client_tick(&mut self, c: &mut PathMob) {
        for i in 0..4 {
            let x = floor_d(c.base.x + ((i % 2 * 2 - 1) as f32 * 0.25f32) as f64);
            let y = floor_d(c.base.y);
            let z = floor_d(c.base.z + ((i / 2 % 2 * 2 - 1) as f32 * 0.25f32) as f64);
            if self.get_block(x, y, z) == 0 && self.get_biome(x, z).temperature < 0.8f32 && crate::block_logic::can_be_placed(self, 78, x, y, z) {
                self.set_block_with_metadata(x, y, z, 78, 0, 3);
            }
        }
    }

    /// `IronGolemEntity.mobTick` after `super.mobTick()` on a client: the attack and look timers count down; a moving golem now and then
    /// kicks up fragments of the block below.
    fn iron_golem_client_tick(&mut self, c: &mut PathMob) {
        if c.vil.golem_attack_ticks > 0 {
            c.vil.golem_attack_ticks -= 1;
        }
        if c.vil.golem_looking_ticks > 0 {
            c.vil.golem_looking_ticks -= 1;
        }
        let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
        if vx * vx + vz * vz > 2.5000003E-7f32 as f64 && c.living.random.next_int_bounded(5) == 0 {
            let (x, y, z) = (floor_d(c.base.x), floor_d(c.base.y - 0.2f32 as f64 - c.base.eye_height as f64), floor_d(c.base.z));
            let id = self.get_block(x, y, z);
            if id > 0 {
                let meta = self.get_block_metadata(x, y, z);
                let r = &c.living.random;
                let px = c.base.x + (r.next_float() as f64 - 0.5) * c.base.width as f64;
                let pz = c.base.z + (r.next_float() as f64 - 0.5) * c.base.width as f64;
                let pvx = 4.0 * (r.next_float() as f64 - 0.5);
                let pvz = (r.next_float() as f64 - 0.5) * 4.0;
                self.remote_particles.push(ClientParticle { name: format!("tilecrack_{id}_{meta}").into(), pos: (px, c.base.shape.min_y + 0.1, pz), vel: (pvx, 0.5, pvz) });
            }
        }
    }

    /// `LivingEntity.doEvent(2 | 3)`: the hurt or death sound on the status (`getHurtSound`, `getSoundVolume`, a pitch round 1) is
    /// `playSound(entity ...)`: silent on a client (the server's packet is heard), but its draws are made; `takeDamage` and `die` do
    /// nothing there.
    pub fn client_status_sound(l: &mut LivingBase, death: bool) {
        // (a horse's `getHurtSound` / `getDeathSound` call `setEating` and `updateAnger`, which are `!isMultiplayer`: the draw stays, the
        // flags are the server's)
        let before = l.horse.clone();
        let horse = if l.horse.is_some() { Some(if death { Self::horse_death_sound(l) } else { Self::horse_hurt_sound(l) }) } else { None };
        l.horse = before;
        let _name = horse.or(if death { l.death_sound } else { l.hurt_sound });
        // (the pitch is an argument: drawn whether or not there is a sound)
        let _pitch = (l.random.next_float() - l.random.next_float()) * 0.2f32 + 1.0f32;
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
    fn client_dragon_tick(&mut self, c: &mut PathMob, lerp: &mut ClientLerp, ctx: &ClientMobCtx) {
        let Some(mut d) = c.living.dragon.take() else { return };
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
            // the death. `tickPostDeath` (the base tick, first): from the 180th to the 200th tick since the death a `hugeexplosion` over the
            // body (the experience, the portal and the end of it are the server's), then it rises and turns; `mobTick` after: a `largeexplode`
            // over the body each tick
            d.ticks_since_death += 1;
            if (180..=200).contains(&d.ticks_since_death) {
                let r = &c.living.random;
                let dx = (r.next_float() - 0.5f32) * 8.0f32;
                let dy = (r.next_float() - 0.5f32) * 4.0f32;
                let dz = (r.next_float() - 0.5f32) * 8.0f32;
                self.client_particle(ClientParticle { name: "hugeexplosion".into(), pos: (c.base.x + dx as f64, c.base.y + 2.0 + dy as f64, c.base.z + dz as f64), vel: (0.0, 0.0, 0.0) });
            }
            Self::move_no_clip(&mut c.base, 0.0, 0.1f32 as f64, 0.0);
            c.base.yaw += 20.0f32;
            c.living.body_yaw = c.base.yaw;
            let r = &c.living.random;
            let dx = (r.next_float() - 0.5f32) * 8.0f32;
            let dy = (r.next_float() - 0.5f32) * 4.0f32;
            let dz = (r.next_float() - 0.5f32) * 8.0f32;
            self.client_particle(ClientParticle { name: "largeexplode".into(), pos: (c.base.x + dx as f64, c.base.y + 2.0 + dy as f64, c.base.z + dz as f64), vel: (0.0, 0.0, 0.0) });
            c.living.dragon = Some(d);
            self.remote_sounds.extend(sound);
            return;
        }
        // tickEndCrystalInteraction
        if let Some(cid) = d.connected_crystal {
            if !ctx.crystals.iter().any(|(id, _)| *id == cid) {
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
        self.remote_sounds.extend(sound);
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
/// The breathing conditions of a mob or a bat (`LivingEntity.baseTick` and the class's `canBreatheUnderwater`): `(update, drowns)` - a water
/// mob, a water-breathing one and (for the air's count) an iron golem keep their air.
fn breath_flags(l: &LivingBase) -> (bool, bool) {
    let breathes = l.has_effect(super::effects::WATER_BREATHING);
    (!l.water_mob && !breathes && !l.is_iron_golem, !l.water_mob && !breathes)
}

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
