//! Living entities and mobs, bug-for-bug: `LivingEntity` (base tick, tick, `mobTick`, travel), `MobEntity` (base tick's
//! ambient sound, `serverTickAi` with empty goal selectors, the look / move / jump / body controls) and the first mob,
//! the bat (`BatEntity`: roosting, a random hang position it flies at).
//!
//! Damage: suffocation (`takeDamage(IN_WALL, 1)`: the invulnerability window, absorption, the hurt sound, death and
//! the death animation's draws). Not ported (panics): other damage (drowning, fire, lava, the void, cactus, attackers),
//! status effects, lava movement, goals, path finding, equipment, riding, leashes, players nearby (despawning, bats
//! waking up).

use super::*;
use crate::entity::{BatEntity, EntityBase, LivingBase, MobBase};
use crate::math_helper::{cos, floor_d, sin, sqrt_d, sqrt_f, wrap_degrees_f};

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `new BatEntity(world)` at a position (`setPosition`): the living constructor's three `Math.random()` (D73), the
    /// entity's Random seeded in construction order (D69).
    pub fn new_bat(&mut self, x: f64, y: f64, z: f64) -> BatEntity {
        let mut base = EntityBase::new();
        let f1 = (self.math_random.next_double() + 1.0) as f32 * 0.01f32;
        base.set_position(base.x, base.y, base.z);
        let f2 = self.math_random.next_double() as f32 * 12398.0f32;
        base.yaw = (self.math_random.next_double() * PI_F * 2.0) as f32;
        base.step_height = 0.5;
        let living = LivingBase::new(6.0, base.yaw, f1, f2, self.entity_randoms);
        base.set_size(0.5, 0.9);
        base.set_position(x, y, z);
        BatEntity { base, living, mob: MobBase::default(), roosting: true, hang_pos: None }
    }

    /// `BatEntity.tick`.
    pub(super) fn bat_tick(&mut self, b: &mut BatEntity) {
        // LivingEntity.tick: Entity.tick (baseTick: MobEntity -> LivingEntity -> Entity)
        self.living_base_tick(&mut b.base, &mut b.living, Some(&mut b.roosting));
        // MobEntity.baseTick: the ambient sound
        if b.living.is_alive(&b.base) {
            let delay = b.mob.ambient_sound_delay;
            b.mob.ambient_sound_delay += 1;
            if b.living.random.next_int_bounded(1000) < delay {
                b.mob.ambient_sound_delay = -80;
                // getAmbientSound: a roosting bat squeaks one time in four
                if !(b.roosting && b.living.random.next_int_bounded(4) != 0) {
                    // getSoundPitch (not a baby), times 0.95
                    b.living.random.next_float();
                    b.living.random.next_float();
                }
            }
        }
        // (stuck arrows: none; equipment: none)
        self.living_mob_tick(&mut b.base, &mut b.living, |w, base, living| {
            w.mob_server_tick_ai(base, living, &mut b.mob);
            w.bat_server_tick_ai(base, living, &mut b.roosting, &mut b.hang_pos);
        });
        self.living_tick_rest(&mut b.base, &mut b.living, Some(&mut b.mob));
        // MobEntity.tick: the leash (none). BatEntity.tick:
        if b.roosting {
            b.base.velocity_x = 0.0;
            b.base.velocity_y = 0.0;
            b.base.velocity_z = 0.0;
            // the position only, not the box
            b.base.y = floor_d(b.base.y) as f64 + 1.0 - b.base.height as f64;
        } else {
            b.base.velocity_y *= 0.6f32 as f64;
        }
    }

    /// `Entity.baseTick` and `LivingEntity.baseTick` for a living entity.
    fn living_base_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, roosting: Option<&mut bool>) {
        l.last_attack_animation_progress = l.attack_animation_progress;
        // Entity.baseTick
        l.last_x = e.x;
        l.last_y = e.y;
        l.last_z = e.z;
        l.last_pitch = l.pitch;
        l.last_yaw = e.yaw;
        // (portal: not in one; cooldown 0. Not sprinting.)
        let b = e.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, e) {
            if !l.in_water && !e.first_tick {
                // the splash: sound (2 floats), then 3 and 2 floats per particle
                l.random.next_float();
                l.random.next_float();
                let n = 1.0f32 + e.width * 20.0f32;
                let mut k = 0;
                while (k as f32) < n {
                    l.random.next_float();
                    l.random.next_float();
                    l.random.next_float();
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    l.random.next_float();
                    l.random.next_float();
                    k += 1;
                }
            }
            e.fall_distance = 0.0;
            l.in_water = true;
            e.on_fire_timer = 0;
        } else {
            l.in_water = false;
        }
        assert!(e.on_fire_timer <= 0, "a burning living entity (fire damage) is not ported");
        if self.is_in_lava(e) {
            panic!("a living entity in lava (damage) is not ported");
        }
        assert!(e.y >= -64.0, "a living entity in the void (damage) is not ported");
        e.first_tick = false;
        // LivingEntity.baseTick
        if l.is_alive(e) && self.is_in_wall(e, l) {
            Self::living_take_damage(self, e, l, 1.0, true, roosting);
        }
        if l.is_alive(e) && self.is_submerged_in_water(e, l) {
            // updateBreathUnderwater: no respiration
            l.breath -= 1;
            assert!(l.breath != -20, "a living entity drowning (damage) is not ported");
            e.on_fire_timer = 0;
        } else {
            l.breath = 300;
        }
        l.last_tilt = l.tilt;
        if l.attack_timer > 0 {
            l.attack_timer -= 1;
        }
        if l.damaged_timer > 0 {
            l.damaged_timer -= 1;
        }
        if l.invulnerable_timer > 0 {
            l.invulnerable_timer -= 1;
        }
        if l.health <= 0.0 {
            Self::living_tick_post_death(e, l);
        }
        // (no attacker, no status effects: their synced data only)
        l.last_total_walk_distance = l.total_walk_distance;
        l.last_body_yaw = l.body_yaw;
        l.last_head_yaw = l.head_yaw;
        l.last_yaw = e.yaw;
        l.last_pitch = l.pitch;
    }

    /// `LivingEntity.takeDamage(source, amount)` (and `BatEntity`'s: a roosting bat wakes up first) for a source with no
    /// attacker that is not drowning: the invulnerability window (half of 20 ticks: only more damage counts), the
    /// damage (`bypasses_armor`, else not ported), `markDamaged` (`nextDouble`), the swing direction from
    /// `Math.random()`, the hurt or death sound's pitch (2 floats), `die`. False if nothing was taken.
    fn living_take_damage(w: &mut World, e: &mut EntityBase, l: &mut LivingBase, amount: f32, bypasses_armor: bool, roosting: Option<&mut bool>) -> bool {
        if let Some(r) = roosting {
            *r = false;
        }
        l.far_from_player_ticks = 0;
        if l.health <= 0.0 {
            return false;
        }
        l.walk_animation_speed = 1.5;
        let mut fresh = true;
        if l.invulnerable_timer as f32 > 20.0f32 / 2.0f32 {
            if amount <= l.last_damage_taken {
                return false;
            }
            let d = amount - l.last_damage_taken;
            Self::living_apply_damage(l, d, bypasses_armor);
            l.last_damage_taken = amount;
            fresh = false;
        } else {
            l.last_damage_taken = amount;
            l.prev_health = l.health;
            l.invulnerable_timer = 20;
            Self::living_apply_damage(l, amount, bypasses_armor);
            l.damaged_timer = 10;
            l.damaged_time = 10;
        }
        l.damaged_swing_dir = 0.0;
        if fresh {
            // (entity event 2) markDamaged: knockback resistance 0
            l.random.next_double();
            l.damaged_swing_dir = ((w.math_random.next_double() * 2.0) as i32 * 180) as f32;
        }
        if l.health <= 0.0 {
            if fresh {
                // the death sound's pitch
                l.random.next_float();
                l.random.next_float();
            }
            // die: no attacker, no drops (a bat drops nothing), entity event 3
            l.dead = true;
        } else if fresh {
            // the hurt sound's pitch
            l.random.next_float();
            l.random.next_float();
        }
        let _ = e;
        true
    }

    /// `LivingEntity.applyDamage`: armor (bypassed), no effects; enchantment protection 0 (its static Random's
    /// `nextInt(1)` is drawn - unobservable, not modelled); absorption first, then health (clamped).
    fn living_apply_damage(l: &mut LivingBase, mut damage: f32, bypasses_armor: bool) {
        assert!(bypasses_armor, "armor against damage is not ported");
        if damage <= 0.0 {
            damage = 0.0;
        } else {
            // modifyProtection: no armor, 0
        }
        let rest = (damage - l.absorption).max(0.0);
        l.absorption = (l.absorption - (damage - rest)).max(0.0);
        if rest != 0.0 {
            let h = l.health;
            l.health = (h - rest).clamp(0.0, l.max_health);
            l.absorption = (l.absorption - rest).max(0.0);
        }
    }

    /// `LivingEntity.tickPostDeath`: after 20 ticks removed (no experience: no player hit it), 20 particles' draws.
    fn living_tick_post_death(e: &mut EntityBase, l: &mut LivingBase) {
        l.death_ticks += 1;
        if l.death_ticks == 20 {
            e.removed = true;
            for _ in 0..20 {
                l.random.next_gaussian();
                l.random.next_gaussian();
                l.random.next_gaussian();
                l.random.next_float();
                l.random.next_float();
                l.random.next_float();
            }
        }
    }

    /// `Entity.isInLava`.
    fn is_in_lava(&mut self, e: &EntityBase) -> bool {
        let b = e.shape.grown(-0.1f32 as f64, -0.4f32 as f64, -0.1f32 as f64);
        self.contains_material_pub(&b, Material::Lava)
    }

    /// `Entity.isInWall`: any of 8 points around the eyes in a solid block.
    fn is_in_wall(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        for k in 0..8 {
            let ox = ((k % 2) as f32 - 0.5f32) * e.width * 0.8f32;
            let oy = (((k >> 1) % 2) as f32 - 0.5f32) * 0.1f32;
            let oz = (((k >> 2) % 2) as f32 - 0.5f32) * e.width * 0.8f32;
            let x = floor_d(e.x + ox as f64);
            let y = floor_d(e.y + l.eye_height(e) as f64 + oy as f64);
            let z = floor_d(e.z + oz as f64);
            if self.is_solid_block(x, y, z) {
                return true;
            }
        }
        false
    }

    /// `Entity.isSubmergedIn(WATER)`: the eyes below the water surface of their block.
    fn is_submerged_in_water(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        let eyes = e.y + l.eye_height(e) as f64;
        let (x, y, z) = (floor_d(e.x), floor_d(floor_d(eyes) as f64), floor_d(e.z));
        let id = self.get_block(x, y, z);
        if id != 0 && block::by_id(id).expect("registered").material == Material::Water {
            let loss = super::items::height_loss(self.get_block_metadata(x, y, z)) - 0.11111111f32;
            let top = (y + 1) as f32 - loss;
            eyes < top as f64
        } else {
            false
        }
    }

    /// `LivingEntity.mobTick` (via `MobEntity.mobTick`: no loot pick-up): velocity cut-off, the AI (`ai`, as
    /// `serverTickAi`), jumping, travel; pushing is the caller's (bats push nothing).
    fn living_mob_tick(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        ai: impl FnOnce(&mut World, &mut EntityBase, &mut LivingBase),
    ) {
        if l.jumping_cooldown > 0 {
            l.jumping_cooldown -= 1;
        }
        let dead = l.health <= 0.0;
        // (no interpolation steps; locally controlled: no 0.98 damping)
        if e.velocity_x.abs() < 0.005 {
            e.velocity_x = 0.0;
        }
        if e.velocity_y.abs() < 0.005 {
            e.velocity_y = 0.0;
        }
        if e.velocity_z.abs() < 0.005 {
            e.velocity_z = 0.0;
        }
        if dead {
            l.jumping = false;
            l.sideways_speed = 0.0;
            l.forward_speed = 0.0;
            l.rotation_speed = 0.0;
        } else {
            ai(self, e, l);
        }
        if l.jumping {
            assert!(!l.in_water && !self.is_in_lava(e), "a living entity jumping in a liquid is not ported");
            assert!(!(e.on_ground && l.jumping_cooldown == 0), "a living entity jumping is not ported");
        } else {
            l.jumping_cooldown = 0;
        }
        l.sideways_speed *= 0.98f32;
        l.forward_speed *= 0.98f32;
        l.rotation_speed *= 0.9f32;
        let (s, f) = (l.sideways_speed, l.forward_speed);
        self.living_travel(e, l, s, f);
    }

    /// `Entity.updateVelocity(sideways, forwards, scale)`.
    fn update_velocity(e: &mut EntityBase, mut sideways: f32, mut forwards: f32, scale: f32) {
        let mut len = sideways * sideways + forwards * forwards;
        if len >= 1.0e-4f32 || len.is_nan() {
            let mut r = sqrt_f(len);
            if r < 1.0 {
                r = 1.0;
            }
            len = scale / r;
            sideways *= len;
            forwards *= len;
            let s = sin(e.yaw * std::f32::consts::PI / 180.0f32);
            let c = cos(e.yaw * std::f32::consts::PI / 180.0f32);
            e.velocity_x += (sideways * c - forwards * s) as f64;
            e.velocity_z += (forwards * c + sideways * s) as f64;
        }
    }

    /// The slipperiness under an entity on the ground (0.6 * 0.91 off a block), or 0.91 in the air.
    fn ground_friction(&mut self, e: &EntityBase) -> f32 {
        let mut f = 0.91f32;
        if e.on_ground {
            f = 0.54600006f32;
            let id = self.get_block(floor_d(e.x), floor_d(e.shape.min_y) - 1, floor_d(e.z));
            if id > 0 {
                f = block::by_id(id).expect("registered").slipperiness * 0.91f32;
            }
        }
        f
    }

    /// `LivingEntity.isClimbing`: a ladder or vines at the feet.
    fn is_climbing(&mut self, e: &EntityBase) -> bool {
        let id = self.get_block(floor_d(e.x), floor_d(e.shape.min_y), floor_d(e.z));
        id == 65 || id == 106
    }

    /// `LivingEntity.moveRelative` (travel), for an entity with the new AI (`aiEnabled`), not a player.
    fn living_travel(&mut self, e: &mut EntityBase, l: &mut LivingBase, sideways: f32, forwards: f32) {
        if !l.in_water {
            assert!(!self.is_in_lava(e), "a living entity moving in lava is not ported");
            let f = self.ground_friction(e);
            let accel = 0.16277136f32 / (f * f * f);
            let speed = if e.on_ground { l.speed * accel } else { l.speed_in_air };
            Self::update_velocity(e, sideways, forwards, speed);
            let friction = self.ground_friction(e);
            if self.is_climbing(e) {
                let m = 0.15f32 as f64;
                if e.velocity_x < -m {
                    e.velocity_x = -m;
                }
                if e.velocity_x > m {
                    e.velocity_x = m;
                }
                if e.velocity_z < -m {
                    e.velocity_z = -m;
                }
                if e.velocity_z > m {
                    e.velocity_z = m;
                }
                e.fall_distance = 0.0;
                if e.velocity_y < -0.15 {
                    e.velocity_y = -0.15;
                }
            }
            self.living_move(e, l);
            if e.colliding_horizontally && self.is_climbing(e) {
                e.velocity_y = 0.2;
            }
            e.velocity_y -= 0.08;
            e.velocity_y *= 0.98f32 as f64;
            e.velocity_x *= friction as f64;
            e.velocity_z *= friction as f64;
        } else {
            let y0 = e.y;
            Self::update_velocity(e, sideways, forwards, 0.04f32);
            self.living_move(e, l);
            e.velocity_x *= 0.8f32 as f64;
            e.velocity_y *= 0.8f32 as f64;
            e.velocity_z *= 0.8f32 as f64;
            e.velocity_y -= 0.02;
            if e.colliding_horizontally {
                let dy = e.velocity_y + 0.6f32 as f64 - e.y + y0;
                if self.can_move(e, e.velocity_x, dy, e.velocity_z) {
                    e.velocity_y = 0.3f32 as f64;
                }
            }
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

    /// `Entity.move` for a living entity that makes no steps and takes no fall damage (a bat); damage on the way is
    /// not ported.
    fn living_move(&mut self, e: &mut EntityBase, _l: &mut LivingBase) {
        let (vx, vy, vz) = (e.velocity_x, e.velocity_y, e.velocity_z);
        let (damage, fizz) = self.move_entity(e, vx, vy, vz, false);
        assert!(damage.is_empty(), "a living entity damaged while moving (cactus, fire) is not ported");
        assert!(!fizz, "a burning living entity put out is not ported");
    }

    /// `Entity.canMove(dx, dy, dz)`: the box moved is free of collisions and liquid.
    fn can_move(&mut self, e: &EntityBase, dx: f64, dy: f64, dz: f64) -> bool {
        let b = e.shape.moved(dx, dy, dz);
        self.get_collisions(&b).is_empty() && !self.contains_liquid(&b)
    }

    /// The rest of `LivingEntity.tick` after `mobTick`: walk progress, body yaw (`MobEntity.bodyMovement`: the body
    /// control, for the new AI), the angles' wrap.
    fn living_tick_rest(&mut self, e: &mut EntityBase, l: &mut LivingBase, mob: Option<&mut MobBase>) {
        let dx = e.x - l.last_x;
        let dz = e.z - l.last_z;
        let d = (dx * dx + dz * dz) as f32;
        let mut body = l.body_yaw;
        let mut movement = 0.0f32;
        l.last_walk_progress = l.walk_progress;
        let mut walking = 0.0f32;
        if d > 0.0025000002f32 {
            walking = 1.0;
            movement = (d as f64).sqrt() as f32 * 3.0f32;
            body = mc_jvm::strict_trig::atan2(dz, dx) as f32 * 180.0f32 / std::f32::consts::PI - 90.0f32;
        }
        if l.attack_animation_progress > 0.0 {
            body = e.yaw;
        }
        if !e.on_ground {
            walking = 0.0;
        }
        l.walk_progress += (walking - l.walk_progress) * 0.3f32;
        let moved = match mob {
            Some(m) => {
                m.body_control_tick(e, l);
                movement
            }
            None => {
                let _ = body;
                panic!("bodyMovement of the old AI is not ported")
            }
        };
        while e.yaw - l.last_yaw < -180.0f32 {
            l.last_yaw -= 360.0f32;
        }
        while e.yaw - l.last_yaw >= 180.0f32 {
            l.last_yaw += 360.0f32;
        }
        while l.body_yaw - l.last_body_yaw < -180.0f32 {
            l.last_body_yaw -= 360.0f32;
        }
        while l.body_yaw - l.last_body_yaw >= 180.0f32 {
            l.last_body_yaw += 360.0f32;
        }
        while l.pitch - l.last_pitch < -180.0f32 {
            l.last_pitch -= 360.0f32;
        }
        while l.pitch - l.last_pitch >= 180.0f32 {
            l.last_pitch += 360.0f32;
        }
        while l.head_yaw - l.last_head_yaw < -180.0f32 {
            l.last_head_yaw -= 360.0f32;
        }
        while l.head_yaw - l.last_head_yaw >= 180.0f32 {
            l.last_head_yaw += 360.0f32;
        }
        l.total_walk_distance += moved;
    }

    /// `MobEntity.serverTickAi` with no goals, no path and no players: the counters, then the move / look / jump
    /// controls.
    fn mob_server_tick_ai(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase) {
        l.far_from_player_ticks += 1;
        // checkDespawn: no player; sensing cleared; the two goal selectors only count their ticks
        m.target_selector_ticks += 1;
        m.goal_selector_ticks += 1;
        m.navigation_ticks += 1;
        // the movement control: never updated
        l.forward_speed = 0.0;
        assert!(!m.moving, "a mob's movement control is not ported");
        // the look control: not looking at anything
        l.pitch = 0.0;
        assert!(!m.looking, "a mob's look control (looking at a target) is not ported");
        l.head_yaw = clamp_and_wrap(l.head_yaw, l.body_yaw, 10.0);
        // (the navigation is done: no clamp to the body)
        let _ = e;
        // the jump control
        l.jumping = m.jump_active;
        m.jump_active = false;
    }

    /// `BatEntity.serverTickAi` after the mob's.
    fn bat_server_tick_ai(&mut self, e: &mut EntityBase, l: &mut LivingBase, roosting: &mut bool, hang: &mut Option<(i32, i32, i32)>) {
        if *roosting {
            if !self.is_solid_block(floor_d(e.x), e.y as i32 + 1, floor_d(e.z)) {
                *roosting = false;
                // (world event 1015: a sound for the clients)
            } else if l.random.next_int_bounded(200) == 0 {
                l.head_yaw = l.random.next_int_bounded(360) as f32;
            }
            // (no player within 4 blocks)
        } else {
            if let Some((hx, hy, hz)) = *hang {
                if self.get_block(hx, hy, hz) != 0 || hy < 1 {
                    *hang = None;
                }
            }
            let (bx, by, bz) = (e.x as i32, e.y as i32, e.z as i32);
            let replace = match *hang {
                None => true,
                Some((hx, hy, hz)) => {
                    l.random.next_int_bounded(30) == 0 || {
                        let (ax, ay, az) = ((hx - bx) as f32, (hy - by) as f32, (hz - bz) as f32);
                        ax * ax + ay * ay + az * az < 4.0f32
                    }
                }
            };
            if replace {
                let x = bx + l.random.next_int_bounded(7) - l.random.next_int_bounded(7);
                let y = by + l.random.next_int_bounded(6) - 2;
                let z = bz + l.random.next_int_bounded(7) - l.random.next_int_bounded(7);
                *hang = Some((x, y, z));
            }
            let (hx, hy, hz) = hang.expect("set");
            let dx = hx as f64 + 0.5 - e.x;
            let dy = hy as f64 + 0.1 - e.y;
            let dz = hz as f64 + 0.5 - e.z;
            e.velocity_x += (signum(dx) * 0.5 - e.velocity_x) * 0.1f32 as f64;
            e.velocity_y += (signum(dy) * 0.7f32 as f64 - e.velocity_y) * 0.1f32 as f64;
            e.velocity_z += (signum(dz) * 0.5 - e.velocity_z) * 0.1f32 as f64;
            let target = (mc_jvm::strict_trig::atan2(e.velocity_z, e.velocity_x) * 180.0 / PI_F) as f32 - 90.0f32;
            let turn = wrap_degrees_f(target - e.yaw);
            l.forward_speed = 0.5;
            e.yaw += turn;
            if l.random.next_int_bounded(100) == 0 && self.is_solid_block(floor_d(e.x), e.y as i32 + 1, floor_d(e.z)) {
                *roosting = true;
            }
        }
    }

    /// `World.containsLiquid(box)`: any liquid block in the box's blocks (one more below a negative minimum).
    fn contains_liquid(&mut self, b: &crate::entity::Aabb) -> bool {
        let (mut x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (mut y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (mut z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if b.min_x < 0.0 {
            x0 -= 1;
        }
        if b.min_y < 0.0 {
            y0 -= 1;
        }
        if b.min_z < 0.0 {
            z0 -= 1;
        }
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    let id = self.get_block(x, y, z);
                    if block::by_id(id).is_some_and(|p| p.material.props().liquid) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// `Math.signum(double)`.
fn signum(d: f64) -> f64 {
    if d > 0.0 {
        1.0
    } else if d < 0.0 {
        -1.0
    } else {
        d
    }
}

/// The controls' `clampAndWrapAngle(from, to, max)`: `from` turned towards `to` by at most `max`.
fn clamp_and_wrap(from: f32, to: f32, max: f32) -> f32 {
    let mut d = wrap_degrees_f(to - from);
    if d > max {
        d = max;
    }
    if d < -max {
        d = -max;
    }
    from + d
}

impl MobBase {
    /// `BodyControl.tick`.
    pub fn body_control_tick(&mut self, e: &EntityBase, l: &mut LivingBase) {
        let dx = e.x - l.last_x;
        let dz = e.z - l.last_z;
        if dx * dx + dz * dz > 2.5000003e-7f32 as f64 {
            l.body_yaw = e.yaw;
            l.head_yaw = body_clamp(l.body_yaw, l.head_yaw, 75.0);
            self.body_last_head_yaw = l.head_yaw;
            self.body_active_ticks = 0;
        } else {
            let mut max = 75.0f32;
            if (l.head_yaw - self.body_last_head_yaw).abs() > 15.0f32 {
                self.body_active_ticks = 0;
                self.body_last_head_yaw = l.head_yaw;
            } else {
                self.body_active_ticks += 1;
                if self.body_active_ticks > 10 {
                    max = (1.0f32 - (self.body_active_ticks - 10) as f32 / 10.0f32).max(0.0) * 75.0f32;
                }
            }
            l.body_yaw = body_clamp(l.head_yaw, l.body_yaw, max);
        }
    }
}

/// `BodyControl.clampAndWrapAngle(a, b, max)`: `a` minus the wrapped difference, clamped (`>=` at the top).
fn body_clamp(a: f32, b: f32, max: f32) -> f32 {
    let mut d = wrap_degrees_f(a - b);
    if d < -max {
        d = -max;
    }
    if d >= max {
        d = max;
    }
    a - d
}
