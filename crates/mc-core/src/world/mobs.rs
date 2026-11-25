//! Living entities and mobs, bug-for-bug: `LivingEntity` (base tick, tick, `mobTick`, travel), `MobEntity` (base tick's
//! ambient sound, `serverTickAi` with empty goal selectors, the look / move / jump / body controls) and the first mob,
//! the bat (`BatEntity`: roosting, a random hang position it flies at).
//!
//! Damage: suffocation (`takeDamage(IN_WALL, 1)`: the invulnerability window, absorption, the hurt sound, death and
//! the death animation's draws). Not ported (panics): other damage (drowning, fire, lava, the void, cactus, attackers),
//! status effects, lava movement, goals, path finding, equipment, riding, leashes, players nearby (despawning, bats
//! waking up).
#![allow(clippy::manual_clamp, clippy::neg_cmp_op_on_partial_ord)]

use super::*;
use crate::entity::{Entity, PathMob, MobKind, BatEntity, EntityBase, Goal, GoalSelector, LivingBase, Loot, MobBase, TargetGoal, TargetKind, TargetSelector};
use super::ai::{LookControl, MoveControl, Navigation};

/// What the goals of a passive mob read and change: its kind, breeding age and love timer.
#[derive(Clone, Debug)]
pub(super) struct AnimalCtx {
    pub kind: MobKind,
    pub age: i32,
    pub in_love: i32,
    /// `attackTarget` (set by the target selector, which ticks first) and `getSafeFallDistance()` for the path searches.
    pub attack_target: Option<u64>,
    pub safe_fall: i32,
    /// A wolf's tameable state.
    pub tame: crate::entity::TameState,
    /// A villager's state.
    pub vil: crate::village::VillagerState,
    /// A witch's `isAggressive()` (drinking).
    pub witch_aggressive: bool,
    /// Dynamic Mob Difficulty's per-mob state (copied in and out of `PathMob.dmd`).
    pub dmd: Option<crate::dmd_ext::DmdMobState>,
    /// DEEP-HUNT: the mob hunts this tick (`World::deep_hunter`) and its ticks until the next search towards a far or unseen target (`MobBase::hunt_cd`
    /// copied in and out; a `Cell` because the goals' `canStart` only borrow the context).
    pub hunter: bool,
    pub hunt_cd: std::cell::Cell<i32>,
}

impl AnimalCtx {
    /// `MobEntity.getLookPitchSpeed()`: 40, a sitting wolf's 20.
    pub(super) fn pitch_speed(&self) -> f32 {
        if self.kind == MobKind::Wolf && self.tame.sitting {
            20.0
        } else {
            40.0
        }
    }
}

/// The adult size of an animal (`setSize` in its constructor).
fn animal_size(kind: MobKind) -> (f32, f32) {
    match kind {
        MobKind::Chicken => (0.3, 0.7),
        MobKind::Pig => (0.9, 0.9),
        MobKind::Cow | MobKind::Sheep | MobKind::MushroomCow => (0.9, 1.3),
        MobKind::Wolf => (0.6, 0.8),
        MobKind::Horse => (1.4, 1.6),
        MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper => (0.6, 1.8),
        MobKind::Spider => (1.4, 0.9),
        MobKind::CaveSpider => (0.7, 0.5),
        MobKind::Silverfish => (0.3, 0.7),
        MobKind::Witch => (0.6, 1.8),
        MobKind::Ocelot => (0.6, 0.8),
        MobKind::Squid => (0.95, 0.95),
        MobKind::Slime | MobKind::MagmaCube => (0.6, 0.6),
        MobKind::Ghast => (4.0, 4.0),
        MobKind::Blaze => (0.6, 1.8),
        MobKind::EnderDragon => (16.0, 8.0),
        MobKind::Enderman => (0.6, 2.9),
        MobKind::Villager => (0.6, 1.8),
        MobKind::IronGolem => (1.4, 2.9),
        MobKind::SnowGolem => (0.4, 1.8),
        MobKind::Wither => (0.9, 4.0),
    }
}

/// `source.getAttacker()` of a damage source: the entity id, its position (the knockback points away from it), whether
/// it is a player.
#[derive(Clone, Copy, Debug)]
pub struct Attacker {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub player: bool,
    /// The attacker is a `LivingEntity` (`setAttacker` runs for it). False for an arrow that has no shooter:
    /// `DamageSource.arrow(arrow, null)` makes the arrow itself the attacker (a dispenser's arrow).
    pub living: bool,
    /// `EnchantmentHelper.getLootingModifier(attacker)` when the attacker is a player: the Looting level of the stack it
    /// holds (`getDisplayItemInHand`); 0 for anything else.
    pub looting: i32,
}
use crate::math_helper::{cos, floor_d, sin, sqrt_d, sqrt_f, wrap_degrees_f};

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// The attacker with the Looting level of the player it names (the stack in its hand now), for an attacker that is a
    /// reference to a player (`getAttacker()` of a TNT's igniter); a player who left the world counts as 0.
    pub(super) fn attacker_with_looting(&self, a: Option<Attacker>) -> Option<Attacker> {
        a.map(|mut a| {
            if a.player {
                if let Some(Entity::Player(sp)) = self.entity_or_ghost(a.id) {
                    a.looting = super::monsters::ench_level(sp.inventory.items[sp.held_idx()].as_ref(), 21);
                }
            }
            a
        })
    }

    /// `new BatEntity(world)` at a position (`setPosition`): the living constructor's three `Math.random()` (D73), the
    /// entity's Random seeded in construction order (D69).
    pub fn new_bat(&mut self, x: f64, y: f64, z: f64) -> BatEntity {
        let mut base = EntityBase::new();
        let f1 = (self.math_random.next_double() + 1.0) as f32 * 0.01f32;
        base.set_position(base.x, base.y, base.z);
        let f2 = self.math_random.next_double() as f32 * 12398.0f32;
        base.yaw = (self.math_random.next_double() * PI_F * 2.0) as f32;
        base.step_height = 0.5;
        let mut living = LivingBase::new(6.0, base.yaw, f1, f2, self.entity_randoms);
        living.mob_type = 65;
        living.makes_steps = false;
        living.checks_fall = false;
        living.pushes = false;
        living.sends_sounds = true;
        living.hurt_sound = Some("mob.bat.hurt");
        living.death_sound = Some("mob.bat.death");
        living.sound_volume = 0.1;
        living.sound_pitch_factor = 0.95;
        base.set_size(0.5, 0.9);
        base.set_position(x, y, z);
        living.is_bat = true;
        BatEntity { base, living, mob: MobBase::default(), roosting: true, extra_flags: 0, hang_pos: None, roost_version: 0 }
    }

    /// `BatEntity.tick`.
    pub(super) fn bat_tick(&mut self, b: &mut BatEntity) {
        // LivingEntity.tick: Entity.tick (baseTick: MobEntity -> LivingEntity -> Entity)
        b.living.bat_woken = false;
        let r0 = b.roosting;
        self.living_base_tick(&mut b.base, &mut b.living, Some(&mut b.roosting));
        if b.roosting != r0 {
            b.roost_version += 1;
        }
        self.portal_resume = false;
        if let Some(to) = b.base.pending_dimension.take() {
            // Entity.baseTick's portal step: Entity.changeDimension(to) (as a mob's in `animal_tick`): the bat as it is now goes over,
            // the rest of its tick is run by `resume_after_portal` in the destination
            let mut old = b.clone();
            old.base.dimension = to;
            self.push_transfer(Entity::Bat(old), to);
            b.base.removed = true;
            return;
        }
        // MobEntity.baseTick: the ambient sound
        if b.living.is_alive(&b.base) {
            let delay = b.mob.ambient_sound_delay;
            b.mob.ambient_sound_delay += 1;
            if b.living.random.next_int_bounded(1000) < delay {
                b.mob.ambient_sound_delay = -b.living.ambient_interval;
                // getAmbientSound: a roosting bat squeaks one time in four
                if !(b.roosting && b.living.random.next_int_bounded(4) != 0) {
                    // getSoundPitch (not a baby), times 0.95; volume 0.1
                    let pitch = ((b.living.random.next_float() - b.living.random.next_float()) * 0.2f32 + 1.0f32) * 0.95f32;
                    let (x, y, z) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);
                    self.entity_notify(EntityEvent::Sound { name: "mob.bat.idle", x, y, z, volume: 0.1f32, pitch, except: None });
                }
            }
        }
        Self::living_stuck_arrows_tick(&mut b.living);
        self.living_sync_equipment(&b.base, &mut b.living, false);
        self.living_mob_tick(&mut b.base, &mut b.living, |w, base, living| {
            w.mob_server_tick_ai(base, living, &mut b.mob);
            let r1 = b.roosting;
            w.bat_server_tick_ai(base, living, &mut b.roosting, &mut b.hang_pos);
            if b.roosting != r1 {
                b.roost_version += 1;
            }
        });
        // BatEntity.takeDamage of a fire or cactus touched while moving: setRoosting(false)
        let woken = |b: &mut BatEntity| {
            if std::mem::take(&mut b.living.bat_woken) && b.roosting {
                b.roosting = false;
                b.roost_version += 1;
            }
        };
        woken(b);
        self.living_tick_rest(&mut b.base, &mut b.living, Some(&mut b.mob));
        woken(b);
        // MobEntity.tick: the leash. BatEntity.tick:
        self.bat_update_leash_status(b);
        if b.roosting {
            b.base.velocity_x = 0.0;
            b.base.velocity_y = 0.0;
            b.base.velocity_z = 0.0;
            // the position only, not the box
            b.base.y = floor_d(b.base.y) as f64 + 1.0 - b.base.height as f64;
        } else {
            b.base.velocity_y *= 0.6f32 as f64;
        }
        if let Some(to) = b.base.pending_dimension.take() {
            // Entity.changeDimension(1) from the end portal block it touched in its move: the bat as it is now goes over
            let mut old = b.clone();
            if let Some((base, living)) = self.end_portal_snapshot.take() {
                (old.base, old.living) = (base, living);
            }
            old.base.dimension = to;
            old.base.pending_dimension = None;
            self.push_transfer(Entity::Bat(old), to);
            b.base.removed = true;
        }
    }

    /// `LivingEntity.tick`'s equipment sync of a mob (after the stuck arrows, before `mobTick`): every slot whose stack
    /// no longer matches what the trackers saw (`ItemStack.matches`) is sent to them (and its attribute modifiers
    /// swapped: a tool's or weapon's attack damage).
    pub(super) fn living_sync_equipment(&mut self, e: &EntityBase, l: &mut LivingBase, zombie: bool) {
        for slot in 0..5 {
            let same = match (&l.equipment[slot], &l.last_equipment[slot]) {
                (None, None) => true,
                (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata && super::monsters::nbt_matches(a.nbt.as_ref(), b.nbt.as_ref()),
                _ => false,
            };
            // (SRV-PERF-4: the stack is copied only for a change, not every tick of every mob)
            if !same {
                let cur = l.equipment[slot].clone();
                let tag = cur.as_ref().and_then(|c| c.nbt.clone());
                let has_tag = tag.is_some();
                if let Some(t) = tag {
                    self.equipment_tags.push_back(t);
                }
                // removeModifiers(old), addModifiers(new) (an attribute the mob does not have ignores them)
                let prev = l.last_equipment[slot].clone();
                let reg = crate::item_attrs::Registered::mob(l, zombie);
                crate::item_attrs::swap_equipment(l, None, reg, prev.as_ref(), cur.as_ref());
                let (id, size, meta) = cur.as_ref().map_or((-1, 0, 0), |c| (c.id, c.size, c.metadata));
                self.entity_notify(EntityEvent::Equipment { entity: e.network_id, slot: slot as i32, id, size, meta, tag: has_tag });
                l.last_equipment[slot] = cur.map(|c| c.copy());
            }
        }
    }

    /// `LivingEntity.tick`'s stuck-arrow decay (after `Entity.tick`, before the equipment and `mobTick`): one arrow less
    /// every `20 * (30 - n)` ticks.
    pub(super) fn living_stuck_arrows_tick(l: &mut LivingBase) {
        let n = l.stuck_arrows;
        if n > 0 {
            if l.arrow_despawn_timer <= 0 {
                l.arrow_despawn_timer = 20 * (30 - n);
            }
            l.arrow_despawn_timer -= 1;
            if l.arrow_despawn_timer <= 0 {
                l.stuck_arrows = ((n - 1) as i8) as i32;
            }
        }
    }

    /// `Entity.baseTick` and `LivingEntity.baseTick` for a living entity.
    pub(super) fn living_base_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, mut roosting: Option<&mut bool>) {
        if let Some(v) = e.vehicle {
            if self.entity_map.get(&v).is_none_or(|x| x.base().removed) {
                e.vehicle = None;
            }
        }
        if !self.portal_resume {
            l.last_attack_animation_progress = l.attack_animation_progress;
            // Entity.baseTick
            l.last_x = e.x;
            l.last_y = e.y;
            l.last_z = e.z;
            l.last_pitch = l.pitch;
            l.last_yaw = e.yaw;
            // the portal timers; a mob that stood in a portal changes dimension (the caller carries it over). Not sprinting.
            let change = Self::portal_step(e, false, self.nether_allowed);
            if change && l.minion {
                // VOX-CLERIC-SUMMON (audit 1124 M1): a minion never crosses; it poofs at the portal (a copy would be a real, saved mob)
                self.vox_minion_portal_poof(e);
                return;
            }
            if change {
                e.pending_dimension = Some(if self.dimension == -1 { 0 } else { -1 });
                return;
            }
        }
        // Entity.baseTick: a sprinting entity out of the water kicks up the particles of the block under it (the server only
        // draws their arguments: two floats)
        if e.sprinting && !l.in_water {
            let (bx, by, bz) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
            if self.get_block(bx, by, bz) > 0 {
                l.random.next_float();
                l.random.next_float();
            }
        }
        self.living_check_water(e, l);
        if e.on_fire_timer > 0 {
            if e.immune_to_fire {
                // burning down four times as fast, without damage
                e.on_fire_timer -= 4;
                if e.on_fire_timer < 0 {
                    e.on_fire_timer = 0;
                }
            } else {
                // 1 damage (ON_FIRE, bypasses armor) every 20 ticks
                if e.on_fire_timer % 20 == 0 {
                    l.damage_flags = crate::entity::DamageFlags::FIRE;
                    Self::living_take_damage(self, e, l, 1.0, true, false, roosting.as_deref_mut());
                }
                e.on_fire_timer -= 1;
            }
        }
        if self.is_in_lava(e) {
            // takeLavaDamage (unless fire-immune): LAVA 4 (armor applies), on fire for 15 seconds; the fall halves
            if !e.immune_to_fire {
                l.damage_flags = crate::entity::DamageFlags::FIRE;
                Self::living_take_damage(self, e, l, 4.0, false, false, roosting.as_deref_mut());
                let ticks = super::protection::modify_on_fire_timer(&l.equipment, 300);
                if e.on_fire_timer < ticks {
                    e.on_fire_timer = ticks;
                }
            }
            e.fall_distance *= 0.5f32;
        }
        if e.y < self.void_y() {
            // voidTick: OUT_OF_WORLD 4 (bypasses armor)
            l.damage_flags = crate::entity::DamageFlags::OUT_OF_WORLD;
            Self::living_take_damage(self, e, l, 4.0, true, false, roosting.as_deref_mut());
        }
        e.set_fire_flag(e.on_fire_timer > 0);
        e.first_tick = false;
        self.living_base_tick_rest(e, l, roosting);
    }

    /// `Entity.checkWaterCollisions` for a living entity: in water (the box lowered by 0.4, shrunk by 0.001) it is
    /// pushed by the flow; entering it, unless on the first tick, splashes (2 floats for the sound, then 3 and 2 floats
    /// per particle); fall distance and fire are reset.
    pub(super) fn living_check_water_pub(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        self.living_check_water(e, l);
    }

    /// [`World::living_check_water_pub`] for a player of this world: `PlayerEntity.hasLiquidCollision()` is `!abilities.flying`, so the
    /// flow of the water does not push a flying player.
    pub(super) fn player_check_water(&mut self, p: &mut crate::entity::PlayerEntity) {
        let before = std::mem::replace(&mut self.liquid_push_off, p.abilities.flying);
        self.living_check_water(&mut p.base, &mut p.living);
        self.liquid_push_off = before;
    }

    fn living_check_water(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        let sends_sounds = l.sends_sounds;
        self.check_water_collisions(e, &mut l.in_water, &l.random, sends_sounds);
    }

    /// A `world.addParticle` of one tick of an entity of a client's world: a client mob's, a projectile's or an orb's tick (`remote_mob_move`)
    /// hands it to [`World::remote_particles`], the client's own body (a world a game shows: `is_multiplayer`, or `log_client_particles`)
    /// to [`World::client_particles`]; a server's world has no listener that shows it (the draws that made it were still taken).
    pub(super) fn client_particle(&mut self, p: super::client_ticks::ClientParticle) {
        if self.remote_mob_move {
            self.remote_particles.push(p);
        } else if self.log_client_particles || self.is_multiplayer {
            self.client_particles.push(p);
        }
    }

    /// The bubbles and the spray of `Entity.checkWaterCollisions` after the splash sound (an entity that enters the water, not on its first tick):
    /// `1 + width * 20` of each, a bubble's three floats (x, z, and the fall taken off its y velocity) and a spray's two, at the surface over the
    /// box's floor. The draws are made in every world; a client's (`remote_mob_move`, `is_multiplayer`) shows the particles ([`World::client_particle`]).
    pub(super) fn water_entry_particles(&mut self, e: &EntityBase, random: &mc_jvm::JavaRandom) {
        let n = 1.0f32 + e.width * 20.0f32;
        let surface = floor_d(e.shape.min_y) as f32 + 1.0f32;
        let mut k = 0;
        while (k as f32) < n {
            let dx = (random.next_float() * 2.0f32 - 1.0f32) * e.width;
            let dz = (random.next_float() * 2.0f32 - 1.0f32) * e.width;
            let dvy = random.next_float() * 0.2f32;
            self.client_particle(super::client_ticks::ClientParticle {
                name: "bubble".into(),
                pos: (e.x + dx as f64, surface as f64, e.z + dz as f64),
                vel: (e.velocity_x, e.velocity_y - dvy as f64, e.velocity_z),
            });
            k += 1;
        }
        let mut k = 0;
        while (k as f32) < n {
            let dx = (random.next_float() * 2.0f32 - 1.0f32) * e.width;
            let dz = (random.next_float() * 2.0f32 - 1.0f32) * e.width;
            self.client_particle(super::client_ticks::ClientParticle {
                name: "splash".into(),
                pos: (e.x + dx as f64, surface as f64, e.z + dz as f64),
                vel: (e.velocity_x, e.velocity_y, e.velocity_z),
            });
            k += 1;
        }
    }

    /// `Entity.checkWaterCollisions` of any entity: `in_water` is its `inWater`, `random` its own Random, `sends_sounds` whether the
    /// splash sound is sent (a living entity's `sends_sounds`; a plain entity always plays it).
    pub(super) fn check_water_collisions(&mut self, e: &mut EntityBase, in_water: &mut bool, random: &mc_jvm::JavaRandom, sends_sounds: bool) {
        let b = e.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, e) {
            if !*in_water && !e.first_tick {
                // the splash: the sound (volume from the velocity, the pitch's 2 floats), then 3 and 2 floats per particle
                let mut volume = sqrt_d(e.velocity_x * e.velocity_x * 0.2f32 as f64 + e.velocity_y * e.velocity_y + e.velocity_z * e.velocity_z * 0.2f32 as f64) * 0.2f32;
                if volume > 1.0f32 {
                    volume = 1.0f32;
                }
                let pitch = 1.0f32 + (random.next_float() - random.next_float()) * 0.4f32;
                if sends_sounds {
                    self.living_sound(e, "liquid.splash", volume, pitch);
                }
                self.water_entry_particles(e, random);
            }
            e.fall_distance = 0.0;
            *in_water = true;
            e.on_fire_timer = 0;
        } else {
            *in_water = false;
        }
    }

    /// `LivingEntity.baseTick` after `Entity.baseTick`.
    fn living_base_tick_rest(&mut self, e: &mut EntityBase, l: &mut LivingBase, mut roosting: Option<&mut bool>) {
        // (PlayerEntity.isInWall: not while sleeping)
        if l.is_alive(e) && !l.sleeping && self.is_in_wall(e, l) {
            Self::living_take_damage(self, e, l, 1.0, true, false, roosting.as_deref_mut());
        }
        if e.immune_to_fire {
            // LivingEntity.baseTick: extinguish()
            e.on_fire_timer = 0;
        }
        if l.is_alive(e) && self.is_submerged_in_water(e, l) {
            // updateBreathUnderwater: one less per tick unless Respiration (any of the five slots) saves it; at -20 the air is
            // reset, 8 bubbles' positions are drawn (3 float differences each) and DROWN 2 hurts
            // (IronGolemEntity.updateBreathUnderwater returns the air unchanged)
            if !l.water_mob && !l.has_effect(super::effects::WATER_BREATHING) && !l.is_iron_golem {
                l.breath = super::protection::update_breath_underwater(&l.equipment, l.breath, &l.random);
            }
            if !l.water_mob && !l.has_effect(super::effects::WATER_BREATHING) && l.breath == -20 {
                l.breath = 0;
                for _ in 0..8 {
                    // addParticle("bubble", x + (r - r), y + (r - r), z + (r - r), vx, vy, vz): a client shows it
                    let dx = l.random.next_float() - l.random.next_float();
                    let dy = l.random.next_float() - l.random.next_float();
                    let dz = l.random.next_float() - l.random.next_float();
                    self.client_particle(super::client_ticks::ClientParticle {
                        name: "bubble".into(),
                        pos: (e.x + dx as f64, e.y + dy as f64, e.z + dz as f64),
                        vel: (e.velocity_x, e.velocity_y, e.velocity_z),
                    });
                }
                Self::living_take_damage(self, e, l, 2.0, true, true, roosting.as_deref_mut());
            }
            e.on_fire_timer = 0;
            // `isRiding() && vehicle instanceof LivingEntity`: a rider with its head under water gets off a living mount
            if let Some(v) = e.vehicle {
                if let Some((vx, vmin, vheight, vz)) = self.entity_map.get(&v).filter(|ve| matches!(ve, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_))).map(|ve| {
                    let b = ve.base();
                    (b.x, b.shape.min_y, b.height as f64, b.z)
                }) {
                    // Entity.startRiding(null)
                    e.riding_pitch_delta = 0.0;
                    e.riding_yaw_delta = 0.0;
                    let (yaw, pitch) = (e.yaw, l.pitch);
                    Self::set_position_and_angles(e, l, vx, vmin + vheight, vz, yaw, pitch);
                    if let Some(ve) = self.entity_map.get_mut(&v) {
                        ve.base_mut().rider = None;
                    }
                    e.vehicle = None;
                }
            }
        } else {
            l.breath = crate::bp_ext::air::out_of_water(self.backports.is(mc_backports::Feature::AirRefill), l.breath);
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
            self.living_tick_post_death(e, l);
        }
        if l.player_hit_timer > 0 {
            l.player_hit_timer -= 1;
        } else {
            l.attacking_player = None;
        }
        if let Some(m) = l.last_attacked_mob {
            if !self.entity_alive(m) {
                l.last_attacked_mob = None;
            }
        }
        if let Some(a) = l.attacker {
            if !self.entity_alive(a) {
                l.attacker = None;
                l.last_attacked_time = e.ticks;
            }
        }
        self.mob_tick_effects(e, l, roosting);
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
    pub(super) fn living_take_damage(w: &mut World, e: &mut EntityBase, l: &mut LivingBase, amount: f32, bypasses_armor: bool, drown: bool, roosting: Option<&mut bool>) -> bool {
        // AnimalEntity.takeDamage (any damage, an attacker-less one included: fire, lava, the void, a wall, drowning, a cactus,
        // poison, a fall): the invulnerable return first, then the flee cooldown, no walk target and out of love, even when the
        // damage is refused afterwards. The mob tick applies the flag (`animal_fall_reset`) for an animal.
        if !e.invulnerable {
            l.animal_fall_hit = true;
        }
        let hit = Self::living_take_damage_from(w, e, l, amount, bypasses_armor, drown, roosting, None);
        // ZombieEntity.takeDamage (B2): the end of it runs for every damage, a fall or a fire included - a hurt zombie with a target
        // draws its reinforcement roll (hard difficulty)
        if hit && matches!(l.loot, crate::entity::Loot::Zombie | crate::entity::Loot::Pigman) {
            w.zombie_reinforcements_targets(e, l, (l.view_attack_target, l.view_walk_target), None, None);
        }
        hit
    }

    /// [`World::living_take_damage`] with an attacker (`source.getAttacker()`: a player here): `setAttacker`, the
    /// player hit timer, the knockback away from it (`Math.random` while it stands on the spot), the swing direction
    /// towards it; on death the kill is the player's (`takeKillScore`: the mobs-killed stat; `onKill`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn living_take_damage_from(w: &mut World, e: &mut EntityBase, l: &mut LivingBase, mut amount: f32, bypasses_armor: bool, drown: bool, roosting: Option<&mut bool>, attacker: Option<Attacker>) -> bool {
        // (the kind of the source, set by the caller for this call only)
        let flags = std::mem::take(&mut l.damage_flags);
        if w.remote_mob_move {
            // LivingEntity.takeDamage: `if (this.world.isMultiplayer) return false`
            return false;
        }
        // VOX-THREATS hook 3a: villagers take half of a sapper's blast (nothing without the overhaul)
        if l.is_villager && w.vox.is_some() {
            amount = w.vox_threat_blast_scale(amount);
        }
        if l.wither.is_some() && !w.wither_take_damage_gate(e, l, drown, flags.arrow, attacker) {
            return false;
        }
        if l.dragon.is_some() {
            // EnderDragonEntity.takeDamage(source, amount) is false (damageDragon calls LivingEntity's with the state out)
            return false;
        }
        if l.is_enderman {
            // EndermanEntity.takeDamage: setAngry(true) first, whatever the source (a fall, fire, the drowning in rain)
            l.set_ender_angry(true);
        }
        if l.is_ocelot {
            // OcelotEntity.takeDamage: sitGoal.setEnabledWithOwner(false)
            l.sit_enabled = false;
        }
        if l.is_wolf {
            // WolfEntity.takeDamage: sitGoal.setEnabledWithOwner(false); an attacker that is not a player halves it
            l.sit_enabled = false;
            // (`attacker != null && !(attacker instanceof PlayerEntity) && !(attacker instanceof ArrowEntity)`)
            // (a shooterless arrow is its own attacker, an ArrowEntity: no halving; a shooterless fireball (a dispenser's fire charge)
            // is its own attacker too and is none of the excluded classes: it halves)
            if let Some(a) = attacker {
                if !a.player && (a.living || !matches!(w.entity_or_ghost(a.id), Some(Entity::Arrow(_)))) {
                    amount = (amount + 1.0f32) / 2.0f32;
                }
            }
        }
        if l.damage_immune && !(bypasses_armor && e.y < w.void_y()) {
            return false;
        }
        if let Some(r) = roosting {
            *r = false;
        } else if l.is_bat {
            l.bat_woken = true;
        }
        l.far_from_player_ticks = 0;
        if l.health <= 0.0 {
            return false;
        }
        // LivingEntity.takeDamage: `source.isFire() && hasStatusEffect(FIRE_RESISTANCE)`
        if flags.fire && l.has_effect(super::effects::FIRE_RESISTANCE) {
            return false;
        }
        if flags.block && l.equipment[4].is_some() {
            // `(source == ANVIL || source == FALLING_BLOCK) && getEquipment(4) != null`: the helmet takes
            // `(int)(amount * 4.0F + random.nextFloat() * amount * 2.0F)` and the blow is softened (before the invulnerability timer)
            let wear = (amount * 4.0f32 + l.random.next_float() * amount * 2.0f32) as i32;
            w.mob_wear_piece(e, l, 4, wear);
            amount *= 0.75f32;
        }
        l.walk_animation_speed = 1.5;
        let mut fresh = true;
        if l.invulnerable_timer as f32 > 20.0f32 / 2.0f32 {
            if amount <= l.last_damage_taken {
                return false;
            }
            let d = amount - l.last_damage_taken;
            Self::living_apply_damage(w, l, flags, d, bypasses_armor, attacker.is_some_and(|a| a.id == e.id), e.ticks, attacker);
            l.last_damage_taken = amount;
            fresh = false;
        } else {
            l.last_damage_taken = amount;
            l.prev_health = l.health;
            l.invulnerable_timer = 20;
            Self::living_apply_damage(w, l, flags, amount, bypasses_armor, attacker.is_some_and(|a| a.id == e.id), e.ticks, attacker);
            l.damaged_timer = 10;
            l.damaged_time = 10;
        }
        l.damaged_swing_dir = 0.0;
        // VOX-THREATS hook 3: a threat mob's lethal blow beyond the village's loss cap leaves the villager at 1 HP (it flees, the vanilla panic)
        if l.is_villager && l.health <= 0.0 && w.vox.is_some() {
            if let Some(a) = attacker {
                if w.vox_threat_spare(e, a.id) {
                    l.set_health(1.0);
                }
            }
        }
        if let Some(a) = attacker {
            // setAttacker (a LivingEntity only: not an arrow that is its own attacker); a player: playerHitTimer 100, attackingPlayer
            if a.living {
                l.attacker = Some(a.id);
                l.last_attacked_time = e.ticks;
                if l.is_villager {
                    // VillagerEntity.setAttacker
                    w.villager_set_attacker(e, l, a);
                }
            }
            if a.player {
                l.player_hit_timer = 100;
                l.attacking_player = Some(a.id);
            } else if a.living && matches!(w.entity_or_ghost(a.id), Some(Entity::PathMob(wolf)) if wolf.kind == MobKind::Wolf && wolf.tame.tamed) {
                // `attacker instanceof WolfEntity && isTamed()`: the kill counts as a player's (loot, experience), without one
                l.player_hit_timer = 100;
                l.attacking_player = None;
            }
        }
        if fresh {
            if l.is_villager {
                // alpha 5 (A5-3): a blow wears a guard's armour (nothing without the overhaul)
                w.vox_guard_hit_wear(l);
            }
            w.entity_notify(EntityEvent::Status { entity: e.network_id, status: 2 });
            // markDamaged (not for drowning): knockback resistance 0
            if !drown {
                e.damaged = l.random.next_double() >= l.kb_resist;
            }
            match attacker {
                Some(a) => {
                    let mut dx = a.x - e.x;
                    let mut dz = a.z - e.z;
                    while dx * dx + dz * dz < 1.0E-4 {
                        dx = (w.math_random.next_double() - w.math_random.next_double()) * 0.01;
                        dz = (w.math_random.next_double() - w.math_random.next_double()) * 0.01;
                    }
                    l.damaged_swing_dir = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / std::f32::consts::PI as f64) as f32 - e.yaw;
                    Self::living_knockback(e, l, dx, dz);
                }
                None => l.damaged_swing_dir = ((w.math_random.next_double() * 2.0) as i32 * 180) as f32,
            }
        }
        if l.health <= 0.0 {
            if fresh {
                // (a horse's name is chosen first: it draws, and changes the horse)
                let horse_name = if l.horse.is_some() { Some(Self::horse_death_sound(l)) } else { None };
                let pitch = Self::living_sound_pitch(l);
                if let (Some(name), true) = (horse_name.or(l.death_sound), l.sends_sounds) {
                    let v = l.sound_volume;
                    w.living_sound(e, crate::villager_sound::child_voice(name, l.baby && w.vox.is_some()), v, pitch);
                }
            }
            if w.backports.is(mc_backports::Feature::PetDeath) {
                w.note_pet_death(e, l, attacker, flags, drown);
            }
            w.living_die(e, l, attacker, flags.arrow);
        } else if fresh {
            let horse_name = if l.horse.is_some() { Some(Self::horse_hurt_sound(l)) } else { None };
            let pitch = Self::living_sound_pitch(l);
            if let (Some(name), true) = (horse_name.or(l.hurt_sound), l.sends_sounds) {
                let v = l.sound_volume;
                w.living_sound(e, crate::villager_sound::child_voice(name, l.baby && w.vox.is_some()), v, pitch);
            }
        }
        true
    }

    /// `bp_pet_death`: a named wolf, ocelot or horse died of this blow; remembers the message for its owner ([`World::tell_pet_owners`] sends it, when
    /// it finds the pet tamed).
    fn note_pet_death(&mut self, e: &EntityBase, l: &LivingBase, attacker: Option<Attacker>, flags: crate::entity::DamageFlags, drown: bool) {
        if !(l.is_wolf || l.is_ocelot || l.horse.is_some()) || !crate::bp_ext::pets::announces(&l.custom_name.to_string()) {
            return;
        }
        // (an attacker that is no living entity - a shooterless arrow - names nothing)
        let named = attacker.filter(|a| a.living).and_then(|a| self.pet_attacker_name(a.id).map(|n| (a.player, n)));
        let (key, uses_attacker) = crate::bp_ext::pets::message_key(flags, drown, named.map(|n| n.0));
        let attacker = named.filter(|_| uses_attacker).map(|n| n.1);
        self.pet_deaths.push(crate::bp_ext::pets::PetDeathNote { id: e.id, key, attacker });
    }

    /// The display name of a killer for a pet's death message: a mob, a bat or a player; nothing for anything else (no panic).
    fn pet_attacker_name(&self, id: u64) -> Option<&'static str> {
        // (a mob acting right now is out of the map: `attacker_name` knows it by its name; so does a killer that has left)
        if self.acting_names.iter().any(|(i, _)| *i == id) || self.removed_names.contains_key(&id) {
            return Some(self.attacker_name(id));
        }
        match self.entity_or_ghost(id)? {
            Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_) => Some(self.attacker_name(id)),
            _ => None,
        }
    }

    /// `bp_pet_death`: tells the owners (online players) of the named tamed pets that died since the last call: [`EntityEvent::PetDeath`].
    pub(super) fn tell_pet_owners(&mut self) {
        for note in std::mem::take(&mut self.pet_deaths) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&note.id) else { continue };
            let (tamed, owner) = match (m.kind, &m.living.horse) {
                (_, Some(h)) => (h.flags & 2 != 0, h.owner.clone()),
                (MobKind::Wolf | MobKind::Ocelot, None) => (m.tame.tamed, m.tame.owner.clone()),
                _ => (false, String::new()),
            };
            let name = hazards::path_mob_name(m);
            if tamed && !owner.is_empty() {
                self.entity_notify(EntityEvent::PetDeath { owner: hazards::intern_name(&owner), key: note.key, name, attacker: note.attacker });
            }
        }
    }

    /// `getSoundPitch()` (not a baby), times the kind's factor.
    pub(super) fn living_sound_pitch(l: &mut LivingBase) -> f32 {
        ((l.random.next_float() - l.random.next_float()) * 0.2f32 + if l.baby { 1.5f32 } else { 1.0f32 }) * l.sound_pitch_factor
    }

    /// `LivingEntity.applyKnockback(attacker, amount, dx, dz)`: knockback resistance 0 (its `nextDouble` drawn), the
    /// velocity halved and pushed 0.4 away (float length), up by 0.4 at most.
    pub(super) fn living_knockback(e: &mut EntityBase, l: &mut LivingBase, dx: f64, dz: f64) {
        if l.random.next_double() < l.kb_resist {
            return;
        }
        e.velocity_dirty = true;
        let len = crate::math_helper::sqrt_d(dx * dx + dz * dz);
        let f = 0.4f32;
        e.velocity_x /= 2.0;
        e.velocity_y /= 2.0;
        e.velocity_z /= 2.0;
        e.velocity_x -= mc_jvm::java_math::div(dx, len as f64) * f as f64;
        e.velocity_y += f as f64;
        e.velocity_z -= mc_jvm::java_math::div(dz, len as f64) * f as f64;
        if e.velocity_y > 0.4f32 as f64 {
            e.velocity_y = 0.4f32 as f64;
        }
    }

    /// RAGDOLL V2 easter egg (not vanilla; odds 0 = never): the dice for a mob a player just killed (`ragdoll_mob_odds`: 1 in N); a hit holds
    /// its body for the server's corpse (`ragdoll_hold`, `ragdoll_corpses_new`). A hash of the entity and the time, no Random draw. True: a corpse.
    pub fn ragdoll_death_dice(&mut self, id: u64) -> bool {
        if self.ragdoll_mob_odds == 0 || self.is_multiplayer {
            return false;
        }
        let mut h = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (self.time as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
        let hit = h.is_multiple_of(u64::from(self.ragdoll_mob_odds));
        if hit {
            self.ragdoll_hold.insert(id);
            self.ragdoll_corpses_new.push(id);
        }
        hit
    }

    /// `LivingEntity.die(source)`: the killer's score and stat (`takeKillScore`: score 0, mobs killed), `onKill` (a
    /// monster: the killEnemy achievement - not ported), the drops (the player attacker's Looting level) and, when a player hit it, the rare drop's
    /// roll; entity event 3.
    fn living_die(&mut self, e: &mut EntityBase, l: &mut LivingBase, attacker: Option<Attacker>, by_arrow: bool) {
        if l.minion {
            // VOX-CLERIC-SUMMON: a spectral minion falls without drops, experience, statistics or kill credit
            l.dead = true;
            l.player_hit_timer = 0;
            self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 3 });
            return;
        }
        if l.is_villager {
            self.villager_die_hook(e, l, attacker);
        }
        if l.is_iron_golem {
            self.golem_die_hook(l);
        }
        // getLastAttacker(): the damage tracker's initial attacker, else the attacking player, else the attacker
        let killer = l.initial_attacker().or(l.attacking_player).or(l.attacker);
        if let Some(k) = killer {
            if matches!(self.entity_or_ghost(k), Some(Entity::Player(_))) || attacker.is_some_and(|a| a.player && a.id == k) {
                self.entity_notify(EntityEvent::Stat { player: k, stat: 2023, amount: 1 });
                self.bp_killed(k, l.mob_type);
                // the totalKillCount objectives (`PlayerEntity.takeKillScore`)
                self.sb_take_kill_score(k, false);
            }
        }
        if let Some(a) = attacker {
            // Entity.onKill of the attacker: PlayerEntity.onKill - a monster victim earns the killEnemy achievement
            // (statistic 5242880 + 13); a spider is not attacked yet
            if matches!(l.loot, Loot::Zombie | Loot::Pigman | Loot::Skeleton | Loot::Creeper | Loot::Spider | Loot::Slime { .. } | Loot::MagmaCube { .. } | Loot::Enderman | Loot::Ghast | Loot::Blaze | Loot::WitherSkeleton | Loot::EnderDragon | Loot::Witch | Loot::Silverfish | Loot::Wither) && a.player {
                self.entity_notify(EntityEvent::Stat { player: a.id, stat: 5242880 + 13, amount: 1 });
            }
        }
        if let Some(a) = attacker {
            if !a.player && a.living {
                // Entity.onKill of a mob attacker: ZombieEntity.onKill
                self.zombie_on_kill(a, e, l);
                if self.vox.is_some() && matches!(l.loot, Loot::Zombie | Loot::Skeleton | Loot::Creeper | Loot::Spider | Loot::Witch | Loot::Silverfish | Loot::Slime { .. }) {
                    self.vox_guard_kill_by(a.id, matches!(l.loot, Loot::Witch));
                }
            }
        }
        // VOX-MOMENTS hook 8: a player who kills a threat mob of a village is a defender there (a short discount)
        if self.vox.is_some() {
            if let Some(a) = attacker.filter(|a| a.player) {
                self.vox_moments_defender(e.id, a.id, (e.x, e.y, e.z));
            }
        }
        l.dead = true;
        // RAGDOLL V2 easter egg (not vanilla; odds 0 = never): a mob a player killed may die as a physics ragdoll. The dice is a hash of the
        // entity and the time, no Random draw.
        if attacker.is_some_and(|a| a.player) && l.dragon.is_none() {
            self.ragdoll_death_dice(e.id);
        }
        // `bp_wither_rose`: a mob the wither killed leaves a wither rose
        if self.backports.is(mc_backports::Feature::WitherRose) && !self.is_multiplayer {
            self.wither_rose_on_kill(e, l, attacker);
        }
        // `source.getAttacker() instanceof PlayerEntity`: `EnchantmentHelper.getLootingModifier(player)`
        let looting = attacker.filter(|a| a.player).map_or(0, |a| a.looting);
        // (ST-6) the content packs' table of this mob: its drops, equipment, rare drop and music disc; none = the 1.6.4 code
        let table = self.mob_table(l);
        // (`bp_baby_zombies`: a zombie-type baby drops as an adult, else a baby drops nothing)
        if (!l.baby || crate::bp_ext::baby::drops_as_adult(self.backports, l)) && self.game_rules.get_bool("doMobLoot") {
            // (ST-5) a variant's own drops, instead of the base mob's or after them
            let variant = if self.variants.is_some() { self.variant_of(l) } else { None };
            if !variant.as_ref().is_some_and(|v| v.replace_drops) {
                self.living_drops(e, l, l.player_hit_timer > 0, looting);
            }
            if let Some(v) = &variant {
                self.variant_drops(e, l, v, l.player_hit_timer > 0, looting);
            }
            self.living_death_extras(e, l, table.as_ref(), l.player_hit_timer > 0, looting);
        }
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 3 });
        // HorseBaseEntity.die: the inventory drops, then the chest
        if l.horse.is_some() {
            self.horse_drop_inventory_and_chest(e, l);
        }
        self.living_death_final(e, l, table.as_ref(), attacker, l.player_hit_timer > 0, looting);
        // SkeletonEntity.die (either type): after `super.die(source)`, a skeleton an arrow of a player killed from 50 blocks or more
        // (horizontally; the player's position as the arrow's hit found it) is the "snipeSkeleton" achievement
        if by_arrow && matches!(l.loot, Loot::Skeleton | Loot::WitherSkeleton) {
            if let Some(a) = attacker.filter(|a| a.player) {
                let (dx, dz) = (a.x - e.x, a.z - e.z);
                if dx * dx + dz * dz >= 2500.0 {
                    self.entity_notify(EntityEvent::Stat { player: a.id, stat: 5242880 + 16, amount: 1 });
                }
            }
        }
    }

    /// After the main drops (and a variant's): `dropEquipment` and the rare drop. With a table (ST-6) its `extras` pools do both (a table without
    /// them drops no equipment and no rare item), else the 1.6.4 code.
    pub(super) fn living_death_extras(&mut self, e: &EntityBase, l: &mut LivingBase, table: Option<&crate::loot::LootHandle>, by_player: bool, looting: i32) {
        let Some(h) = table else {
            self.living_drop_equipment(e, l, by_player, looting);
            self.living_rare_drop(e, l, by_player, looting);
            return;
        };
        if !h.has_stage(mc_content::loot::Stage::Extras) {
            return;
        }
        let mut ctx = Self::drop_context(e, l, by_player, looting);
        ctx.equipment = (0..5).filter_map(|slot| l.equipment[slot].clone().map(|stack| crate::loot::EquipSlot { slot, stack, chance: l.drop_chances[slot] })).collect();
        let (stacks, worn) = h.mob_roll(Some(mc_content::loot::Stage::Extras), &l.random, &ctx);
        // the dropped stack is the very object in the equipment slot: the damage shows there too
        for (slot, d) in worn {
            if let Some(eq) = l.equipment[slot].as_mut() {
                eq.metadata = d;
            }
        }
        for s in stacks {
            self.entity_drop_stack(e, s, 0.0);
        }
    }

    /// The rare drop of 1.6.4 (`dropRareDrop`): after a player hit the mob, `nextInt(200) - looting < 5` (a draw for every mob) gives a zombie
    /// an iron ingot, a carrot or a potato, a pigman a gold ingot, a wither skeleton a skull.
    fn living_rare_drop(&mut self, e: &EntityBase, l: &mut LivingBase, by_player: bool, looting: i32) {
        if !by_player {
            return;
        }
        let r = l.random.next_int_bounded(200) - looting;
        if r < 5 {
            match l.loot {
                // ZombieEntity.dropRareItem: an iron ingot, a carrot or a potato (dropItem(id, 1))
                Loot::Zombie => {
                    let id = [265, 391, 392][l.random.next_int_bounded(3) as usize];
                    self.entity_drop_stack(e, crate::item::ItemStack::new(id, 1, 0), 0.0);
                }
                // ZombiePigmanEntity.dropRareItem: a gold ingot
                Loot::Pigman => self.entity_drop_stack(e, crate::item::ItemStack::new(266, 1, 0), 0.0),
                // SkeletonEntity.dropRareItem: a skull for a wither skeleton only (none exists)
                Loot::Skeleton => {}
                // SkeletonEntity.dropRareItem of a wither skeleton: a skull of damage 1 (dropItem(stack, 0))
                Loot::WitherSkeleton => self.entity_drop_stack(e, crate::item::ItemStack::new(397, 1, 1), 0.0),
                _ => {}
            }
        }
    }

    /// The end of `die`, after the death status and a horse's inventory: with a table (ST-6) its `final` pools (the creeper's music disc), else
    /// the 1.6.4 code. (Not gated by `doMobLoot` or a baby, as in 1.6.4.)
    pub(super) fn living_death_final(&mut self, e: &EntityBase, l: &mut LivingBase, table: Option<&crate::loot::LootHandle>, attacker: Option<Attacker>, by_player: bool, looting: i32) {
        let skeleton = |w: &Self, a: Option<Attacker>| a.is_some_and(|a| matches!(w.entity_or_ghost(a.id), Some(Entity::PathMob(m)) if m.kind == MobKind::Skeleton));
        let Some(h) = table else {
            if matches!(l.loot, Loot::Creeper) && skeleton(self, attacker) {
                let id = 2256 + l.random.next_int_bounded(2267 - 2256 + 1);
                self.entity_drop_stack(e, crate::item::ItemStack::new(id, 1, 0), 0.0);
            }
            return;
        };
        if !h.has_stage(mc_content::loot::Stage::Final) {
            return;
        }
        let mut ctx = Self::drop_context(e, l, by_player, looting);
        ctx.killed_by_skeleton = skeleton(self, attacker);
        let (stacks, _) = h.mob_roll(Some(mc_content::loot::Stage::Final), &l.random, &ctx);
        for s in stacks {
            self.entity_drop_stack(e, s, 0.0);
        }
    }

    /// `MobEntity.dropEquipment(hitByPlayer, lootingLevel)`: each piece of equipment, when a player hit the mob (no
    /// drop chance above 1), with `nextFloat() - looting * 0.01F < chance` (0.085 by default) is dropped (`dropItem(stack, 0.0F)`), a
    /// damageable one worn down first: `maxDamage - nextInt(nextInt(max(maxDamage - 25, 1)) + 1)`, clamped to
    /// 1 .. maxDamage - 25.
    fn living_drop_equipment(&mut self, e: &EntityBase, l: &mut LivingBase, hit_by_player: bool, looting: i32) {
        for slot in 0..5 {
            let Some(mut st) = l.equipment[slot].clone() else { continue };
            let chance = l.drop_chances[slot];
            let fixed = chance > 1.0f32;
            if (hit_by_player || fixed) && l.random.next_float() - looting as f32 * 0.01f32 < chance {
                if !fixed && st.max_damage() > 0 {
                    let hi = (st.max_damage() - 25).max(1);
                    let mut d = st.max_damage() - l.random.next_int_bounded(l.random.next_int_bounded(hi) + 1);
                    if d > hi {
                        d = hi;
                    }
                    if d < 1 {
                        d = 1;
                    }
                    st.metadata = d;
                    // the dropped stack is the very object in the equipment slot: the damage shows there too (and the
                    // equipment sync of the next ticks sends it)
                    if let Some(eq) = l.equipment[slot].as_mut() {
                        eq.metadata = d;
                    }
                }
                self.entity_drop_stack(e, st, 0.0);
            }
        }
    }

    /// Whether the entity is alive (`isAlive`: in the world, not removed, health above 0 for living ones).
    pub(super) fn entity_alive(&self, id: u64) -> bool {
        match self.entity_or_ghost(id) {
            Some(Entity::Player(p)) => !p.base.removed && p.living.health > 0.0,
            Some(Entity::PathMob(m)) => !m.base.removed && m.living.health > 0.0,
            Some(Entity::Bat(b)) => !b.base.removed && b.living.health > 0.0,
            Some(other) => !other.base().removed,
            None => false,
        }
    }

    /// `AnimalEntity.takeDamage`'s own part after a fall's damage (flagged by `living_take_fall_damage`): the flee cooldown, no
    /// walk target, out of love. Vanilla resets it inside the move that fell, so the animal's love tick (the hearts' draws)
    /// that follows sees 0. Only an animal acts on the flag; another mob's flag is just cleared.
    pub(super) fn animal_fall_reset(kind: MobKind, l: &mut LivingBase, in_love: &mut i32, fast_cooldown: &mut i32, m: &mut MobBase) {
        if std::mem::take(&mut l.animal_fall_hit)
            && matches!(kind, MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::Chicken | MobKind::MushroomCow | MobKind::Wolf | MobKind::Horse | MobKind::Ocelot)
        {
            *fast_cooldown = 60;
            m.walk_target = None;
            *in_love = 0;
        }
    }

    /// `LivingEntity.takeFallDamage(distance)`: no rider, no jump boost; `ceil(distance - 3)` damage of source FALL
    /// (bypasses armor); the fall sound before, the landing block's step sound after.
    pub(super) fn living_take_fall_damage(&mut self, e: &mut EntityBase, l: &mut LivingBase, distance: f32) {
        if l.horse.is_some() {
            self.horse_take_fall_damage(e, l, distance);
            return;
        }
        // Entity.takeFallDamage: the rider takes the fall first
        if let Some(r) = e.rider.filter(|_| !self.remote_mob_move) {
            self.rider_take_fall_damage(r, distance);
        }
        let boost = l.effect_amplifier(super::effects::JUMP_BOOST).map_or(0.0f32, |a| (a + 1) as f32);
        let d = crate::math_helper::ceil_f(distance - 3.0f32 - boost);
        if d > 0 {
            if l.sends_sounds {
                self.living_sound(e, if d > 4 { "damage.fallbig" } else { "damage.fallsmall" }, 1.0f32, 1.0f32);
            }
            l.damage_flags = crate::entity::DamageFlags::FALL;
            // AnimalEntity.takeDamage: an invulnerable entity returns before its reset
            l.animal_fall_hit = !e.invulnerable;
            Self::living_take_damage(self, e, l, d as f32, true, false, None);
            // the landing block's step sound (half volume, 0.75 pitch)
            let id = self.get_block(floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
            if id > 0 && l.sends_sounds {
                let s = crate::bp_ext::bed::sounds_of(self.backports, id);
                self.living_sound(e, s.step_sound, s.volume * 0.5f32, s.pitch * 0.75f32);
            }
        }
        if let Some(fuse) = l.creeper_fuse.as_mut() {
            // CreeperEntity.takeFallDamage: the fall feeds the fuse, at most fuseTime - 5
            *fuse = (*fuse as f32 + distance * 1.5f32) as i32;
            if *fuse > 30 - 5 {
                *fuse = 30 - 5;
            }
        }
        // PigEntity.takeFallDamage: after the super's, a fall of more than 5 with a player on its back is the "flyPig" achievement
        if matches!(l.loot, crate::entity::Loot::Pig { .. }) && distance > 5.0f32 && !self.remote_mob_move {
            if let Some(r) = e.rider.filter(|r| matches!(self.entity_map.get(r), Some(Entity::Player(_)))) {
                self.entity_notify(EntityEvent::Stat { player: r, stat: 5242880 + 15, amount: 1 });
            }
        }
    }

    /// `LivingEntity.applyDamage`: armor (bypassed), resistance (a mob has none here), the enchantment protection of the
    /// equipment (D197: the static Random is drawn for every damage above 0); absorption first, then health (clamped).
    #[allow(clippy::too_many_arguments)]
    fn living_apply_damage(w: &mut World, l: &mut LivingBase, flags: crate::entity::DamageFlags, mut damage: f32, bypasses_armor: bool, from_self: bool, ticks: i32, attacker: Option<Attacker>) {
        if !bypasses_armor {
            // getDamageAfterArmor: (25 - armor) / 25 (no armor items to damage)
            let f = damage * (25 - super::protection::mob_armor_protection(l)) as f32;
            damage = f / 25.0f32;
        }
        if damage <= 0.0 {
            damage = 0.0;
        } else {
            damage = w.damage_after_protection(&l.equipment, flags, damage);
        }
        // WitchEntity.getDamageAfterEffectsAndEnchantments: its own damage is 0, magic damage 0.15 times
        let magic = std::mem::take(&mut l.damage_magic);
        if l.is_witch {
            if from_self {
                damage = 0.0;
            }
            if magic {
                damage = (damage as f64 * 0.15) as f32;
            }
        }
        let rest = (damage - l.absorption).max(0.0);
        l.absorption = (l.absorption - (damage - rest)).max(0.0);
        if rest != 0.0 {
            let h = l.health;
            l.set_health(crate::math_helper::clamp_f(h - rest, 0.0, l.max_health));
            // getDamageTracker().recordDamage(source, health, damage)
            l.record_damage(ticks, attacker.map(|a| (a.id, a.player)), rest);
            l.absorption = (l.absorption - rest).max(0.0);
        }
    }

    /// `LivingEntity.tickPostDeath`: after 20 ticks the experience when a player hit it (orbs at the entity), removed,
    /// 20 particles' draws.
    pub(super) fn living_tick_post_death(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        self.living_tick_post_death_xp(e, l, true)
    }

    /// `LivingEntity.tickPostDeath`; `mob_xp` false for a player, whose experience is `player_death_xp`'s (`getXpDrop`).
    pub(super) fn living_tick_post_death_xp(&mut self, e: &mut EntityBase, l: &mut LivingBase, mob_xp: bool) {
        if l.dragon.is_some() {
            // EnderDragonEntity.tickPostDeath
            return self.dragon_tick_post_death(e, l);
        }
        // RAGDOLL V2 (not vanilla; the set is empty unless a ragdoll shows this body): the body stays after its experience, until released
        if l.death_ticks >= 20 && self.ragdoll_hold.contains(&e.id) {
            return;
        }
        l.death_ticks += 1;
        if l.death_ticks == 20 {
            // (`bp_baby_zombies`: a zombie-type baby gives experience as an adult; the child's factor is on the base, before the equipment bonus)
            if mob_xp && !l.minion && l.player_hit_timer > 0 && (!l.baby || crate::bp_ext::baby::drops_as_adult(self.backports, l)) && self.game_rules.get_bool("doMobLoot") {
                // (ST-6) the table's experience, else the mob's own
                let table_xp = self.mob_table_xp(e, l);
                let base = table_xp.unwrap_or(l.xp_drop);
                let own = if l.baby { crate::bp_ext::baby::child_xp(base) } else { base };
                let mut xp = match own {
                    _ if table_xp.is_some() => own,
                    -1 => 1 + self.random.next_int_bounded(3),
                    // MobEntity.getXpDrop: 1 .. 3 more for every piece of equipment that is not a sure drop
                    n if n > 0 => {
                        let mut v = n;
                        for slot in 0..5 {
                            if l.equipment[slot].is_some() && l.drop_chances[slot] <= 1.0f32 {
                                v += 1 + l.random.next_int_bounded(3);
                            }
                        }
                        v
                    }
                    n => n,
                };
                while xp > 0 {
                    let r = crate::entity::XpOrbEntity::round_size(xp);
                    xp -= r;
                    let o = crate::entity::XpOrbEntity::new(e.x, e.y, e.z, r, self.entity_randoms);
                    self.add_entity(Entity::XpOrb(o));
                }
            }
            if self.ragdoll_hold.contains(&e.id) {
                return;
            }
            // SlimeEntity.remove(): a big slime that died splits (2 to 4 half-size slimes), then Entity.remove()
            if let Loot::Slime { size } | Loot::MagmaCube { size } = l.loot {
                if size > 1 && l.health <= 0.0 {
                    self.slime_split(e, l, size, matches!(l.loot, Loot::MagmaCube { .. }));
                }
            }
            e.removed = true;
            if !mob_xp && self.log_changes && !self.is_multiplayer {
                // a server's player: `PlayerEntity.remove()` closes the menus (their drops draw from the player's Random) BEFORE the puffs'
                // draws: the server does that in between (`player_finish_removal`)
                self.pending_player_puffs = Some((e.id, (e.x, e.y, e.z), e.width, e.height));
                return;
            }
            // the 20 `explode` puffs of the body going (a client shows them: the sandbox's own world, a server's client)
            let puffs = super::client_ticks::death_puffs((e.x, e.y, e.z), e.width, e.height, &l.random);
            if self.log_client_particles || self.is_multiplayer {
                self.client_particles.extend(puffs);
            }
        }
    }

    /// `Entity.isInLava`.
    pub(super) fn is_in_lava(&mut self, e: &EntityBase) -> bool {
        if e.lava_blind {
            return false;
        }
        let b = e.shape.grown(-0.1f32 as f64, -0.4f32 as f64, -0.1f32 as f64);
        self.contains_material_pub(&b, Material::Lava)
    }

    /// `Entity.isInWall`: any of 8 points around the eyes in a solid block.
    pub(super) fn is_in_wall(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        self.is_in_wall_eyes(e, e.y + l.eye_height(e) as f64)
    }

    /// `Entity.isInWall` for eyes at `eye_y`.
    pub(super) fn is_in_wall_eyes(&mut self, e: &EntityBase, eye_y: f64) -> bool {
        // (SRV-ENT-PERF: a point's offset in an axis takes one of two values, so each axis is computed (and floored) twice, not eight times; the points
        // mostly fall into one or two cells; a cell asked before answered "not solid" (a solid one ended the loop), and a read changes nothing, so it is
        // not asked again)
        let side = |b: i32| (b as f32 - 0.5f32) * e.width * 0.8f32;
        let fx = [floor_d(e.x + side(0) as f64), floor_d(e.x + side(1) as f64)];
        let fz = [floor_d(e.z + side(0) as f64), floor_d(e.z + side(1) as f64)];
        let fy = [floor_d(eye_y + ((0.0f32 - 0.5f32) * 0.1f32) as f64), floor_d(eye_y + ((1.0f32 - 0.5f32) * 0.1f32) as f64)];
        let mut seen = [(0i32, 0i32, 0i32); 8];
        let mut n = 0;
        for k in 0..8usize {
            let c = (fx[k & 1], fy[(k >> 1) & 1], fz[(k >> 2) & 1]);
            if seen[..n].contains(&c) {
                continue;
            }
            if self.is_solid_block(c.0, c.1, c.2) {
                return true;
            }
            seen[n] = c;
            n += 1;
        }
        false
    }

    /// `Entity.isSubmergedIn(WATER)`: the eyes below the water surface of their block.
    pub(super) fn is_submerged_in_water(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        self.is_submerged_in_water_eyes(e, e.y + l.eye_height(e) as f64)
    }

    /// `Entity.isSubmergedIn(WATER)` for eyes at `eyes`.
    pub(super) fn is_submerged_in_water_eyes(&mut self, e: &EntityBase, eyes: f64) -> bool {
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
    pub(super) fn living_mob_tick(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        ai: impl FnOnce(&mut World, &mut EntityBase, &mut LivingBase),
    ) {
        self.living_mob_tick_pt(e, l, None, ai);
    }

    /// `living_mob_tick`; a player's `moveRelative` (`PlayerEntity`: flying, the speed attribute, sneaking on a ladder) when
    /// `pt` is given.
    pub(super) fn living_mob_tick_pt(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        pt: Option<super::PlayerTravel>,
        ai: impl FnOnce(&mut World, &mut EntityBase, &mut LivingBase),
    ) {
        if l.jumping_cooldown > 0 {
            l.jumping_cooldown -= 1;
        }
        // (PlayerEntity.isDead: health 0 or asleep)
        // (HorseBaseEntity.isDead() replaces the health check: a dead horse keeps its AI while it is not eating or rearing)
        let dead = if l.horse.is_some() { l.movement_blocked } else { l.health <= 0.0 || l.sleeping };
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
            if l.in_water || self.is_in_lava(e) {
                e.velocity_y += 0.04f32 as f64;
            } else if e.on_ground && l.jumping_cooldown == 0 {
                // jump: the jump boost lifts it by (amplifier + 1) * 0.1F; sprinting pushes along the yaw
                e.velocity_y = 0.42f32 as f64;
                if let Some(amp) = l.effect_amplifier(super::effects::JUMP_BOOST) {
                    e.velocity_y += ((amp + 1) as f32 * 0.1f32) as f64;
                }
                if l.magma_jump_size > 0 {
                    // MagmaCubeEntity.jump(): velocityY = 0.42F + size * 0.1F, nothing else
                    e.velocity_y = (0.42f32 + l.magma_jump_size as f32 * 0.1f32) as f64;
                } else if e.sprinting {
                    let a = e.yaw * (std::f64::consts::PI / 180.0) as f32;
                    e.velocity_x -= (sin(a) * 0.2f32) as f64;
                    e.velocity_z += (cos(a) * 0.2f32) as f64;
                }
                e.velocity_dirty = true;
                l.jumping_cooldown = 10;
            }
        } else {
            l.jumping_cooldown = 0;
        }
        l.sideways_speed *= 0.98f32;
        l.forward_speed *= 0.98f32;
        l.rotation_speed *= 0.9f32;
        let (s, f) = (l.sideways_speed, l.forward_speed);
        if l.water_mob {
            // SquidEntity.moveRelative: just move
            self.living_move(e, l);
        } else if l.flying_mob {
            self.flying_move_relative(e, l, s, f);
        } else if l.horse.as_ref().is_some_and(|h| h.flag(4)) && e.rider.is_some() {
            // HorseBaseEntity.moveRelative with a rider and a saddle
            self.horse_ridden_travel(e, l);
        } else {
            if l.horse.is_some() {
                // HorseBaseEntity.moveRelative without: the step height and the air speed are the plain ones
                e.step_height = 0.5f32;
                l.speed_in_air = 0.02f32;
            }
            self.living_travel(e, l, s, f, pt);
        }
        // (a mob that touched an end portal block in its move is in the destination from there on: its pushes are made there,
        // by `World::end_portal_tail`)
        if l.pushes && e.pending_dimension.is_none() {
            self.push_away_colliding(e, l);
        }
    }

    /// `LivingEntity.pushAwayCollidingEntities`: every pushable entity in the box grown by 0.2 sideways is pushed
    /// (`Entity.push`: apart by 0.05 over the larger axis distance, both ways).
    pub(super) fn push_away_colliding(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        // ENT-COLLIDE: with no minecart ever listed, none in flight and no spectator, the box query and the pushes are fused
        if self.push_fused && !self.minecart_listed && self.carts_in_flight.is_empty() && !self.has_spectator() {
            // DORMANT-MOBS: a crammed mob scans every 2nd / 4th tick with the push 2 / 4 times as strong (`world/dormant.rs`); `push_ctx` is None
            // (period 1, scale 1: the plain push) unless `animal_tick` of a mob set it
            let Some(ctx) = self.push_ctx else {
                self.push_away_fused(e, l, 1.0);
                return;
            };
            let period = if ctx.cap { super::dormant::push_period(ctx.crowd) } else { 1 };
            if period > 1 && e.ticks.wrapping_add(e.id as i32).rem_euclid(period) != 0 {
                self.mob_perf_stats.push_skips += 1;
                return;
            }
            self.mob_perf_stats.push_scans += 1;
            let n = self.push_away_fused(e, l, if period > 1 { period as f64 } else { 1.0 });
            self.push_ctx = Some(super::dormant::PushCtx { crowd: n.min(255) as u8, scanned: true, ..ctx });
            return;
        }
        let g = 0.2f32 as f64;
        // (`is_pushable`: a mob, a player, a minecart or a boat)
        let pushable = section_class::PLAYER | section_class::MOB | section_class::BOAT | section_class::MINECART;
        for id in self.entities_in_box_of(Some(e.id), &e.shape.grown(g, 0.0, g), pushable) {
            let Some(other) = self.entity_map.get_mut(&id) else { continue };
            if !other.is_pushable() {
                continue;
            }
            if matches!(other, Entity::Minecart(_)) {
                // MinecartEntity.push(entity)
                self.minecart_push_living(id, e, l.is_iron_golem || e.portal_player || l.minion);
                continue;
            }
            // IronGolemEntity.pushAway(entity): a monster in the way is attacked now and then
            if l.is_iron_golem && matches!(other, Entity::PathMob(o) if super::targets::is_monster_kind(o.kind) && !o.living.minion) && l.random.next_int_bounded(20) == 0 {
                l.push_attack_target = Some(id);
            }
            let o = other.base_mut();
            // other.push(e): not between a rider and its vehicle
            if e.rider == Some(id) || e.vehicle == Some(id) {
                continue;
            }
            Self::push_apart(e, o, 1.0);
        }
    }

    /// `Entity.push(entity)` of a pusher `e` and another entity `o` (both ways), the arithmetic of both [`World::push_away_colliding`] paths.
    #[inline]
    fn push_apart(e: &mut EntityBase, o: &mut EntityBase, scale: f64) {
        let mut dx = e.x - o.x;
        let mut dz = e.z - o.z;
        let mut d = crate::math_helper::abs_max(dx, dz);
        if d >= 0.01f32 as f64 {
            d = sqrt_d(d) as f64;
            let nx = dx / d;
            let nz = dz / d;
            let mut f = 1.0 / d;
            if f > 1.0 {
                f = 1.0;
            }
            dx = nx * f;
            dz = nz * f;
            dx *= 0.05f32 as f64;
            dz *= 0.05f32 as f64;
            dx *= (1.0f32 - 0.0f32) as f64;
            dz *= (1.0f32 - 0.0f32) as f64;
            if scale != 1.0 {
                // (DORMANT-MOBS' crowd push cap only)
                dx *= scale;
                dz *= scale;
            }
            // addVelocity (both ways) marks the velocity dirty
            // (`addVelocity(-dx, 0.0, -dz)`: the `+= 0.0` turns a -0.0 y velocity into +0.0 - D180)
            o.velocity_x += -dx;
            o.velocity_y += 0.0;
            o.velocity_z += -dz;
            o.velocity_dirty = true;
            e.velocity_x += dx;
            e.velocity_y += 0.0;
            e.velocity_z += dz;
            e.velocity_dirty = true;
        }
    }

    /// ENT-COLLIDE: [`World::push_away_colliding`] with the box query and the pushes in one walk over the chunk lists. The plain path
    /// collects every entity whose box meets the area (`entities_in_box_scan`: one `entity_map` lookup each, in the lists' order), then looks
    /// each id up again to push it; in a crowded cell that is two lookups and a growing vector for each of the n - 1 neighbours of each
    /// of n mobs. Here the lookup, the box test, the `isPushable` test and the push happen at the one visit.
    ///
    /// The same pushes in the same order, because (1) the visit order is the scan's (chunk x, z, section, list order, the same class mask);
    /// (2) a push changes velocities only, never a box or a list, so a later entry meets the area exactly as in the collected list;
    /// (3) the pusher `e` is the working copy, not in the map or the lists' lookups (`except`), and its own box does not change here;
    /// (4) the scan's other contributions cannot occur: no minecart was ever listed (`minecart_listed`; its push is `minecart_push_living`,
    /// which needs the whole world), none is in flight (`carts_in_flight`, the only entries the scan finds outside the map), a dragon's parts
    /// are not in the map (their ids were skipped by the push loop), and with no spectator the query's last filter keeps everything. The
    /// caller checks 4; an entry that is not in the map is skipped, as there. A boat is pushed like a mob, as in the plain path.
    fn push_away_fused(&mut self, e: &mut EntityBase, l: &mut LivingBase, scale: f64) -> u32 {
        let mut pushed = 0u32;
        let g = 0.2f32 as f64;
        let pushable = section_class::PLAYER | section_class::MOB | section_class::BOAT | section_class::MINECART;
        let b = e.shape.grown(g, 0.0, g);
        let e_id = e.id;
        let (map_len, map_cap) = (self.entity_map.len(), self.entity_map.capacity());
        let (x0, x1, z0, z1, y0, y1) = Self::box_section_range(&b);
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(s) = self.entity_sections.get(&(cx, cz)) else { continue };
                if !s.has_any(pushable) || !self.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                for cy in y0 as usize..=y1 as usize {
                    if !s.has(cy, pushable) {
                        continue;
                    }
                    // (the table lookups run 4 entries ahead of the visits, so their cache misses overlap: a mob sits behind a box
                    // (`Entity::PathMob(Box<PathMob>)`) and a lookup done where the entry is used is a dependent chain of misses)
                    let list = &s[cy];
                    let mut ring: [(u64, *mut Entity); 8] = [(0, std::ptr::null_mut()); 8];
                    for j in 0..list.len().min(4) {
                        ring[j & 7] = Self::push_lookup(&mut self.entity_map, list[j], pushable, e_id);
                    }
                    for i in 0..list.len() {
                        if i + 4 < list.len() {
                            ring[(i + 4) & 7] = Self::push_lookup(&mut self.entity_map, list[i + 4], pushable, e_id);
                        }
                        let (id, ptr) = ring[i & 7];
                        if ptr.is_null() {
                            continue;
                        }
                        // (checked builds: the slot is still where `get_mut` put it, and the table did not grow, shrink or move)
                        debug_assert!(
                            self.entity_map.len() == map_len && self.entity_map.capacity() == map_cap && self.entity_map.get(&id).is_some_and(|x| std::ptr::eq(x, ptr)),
                            "the crowd push: the entity table changed between a lookup and its visit"
                        );
                        // SAFETY: `ptr` is the map's slot of `id` from `push_lookup`'s `get_mut`, at most 4 entries ago. (1) The table cannot move or
                        // reallocate in between: the only code that runs is more lookups (`get_mut` probes, it never inserts or removes), the
                        // visits (`push_apart` changes velocities in place, `is_monster_kind` is pure) and the pusher's Random; nothing here has
                        // `&mut self.entity_map` but the lookup call itself. (2) No aliasing: no `&` / `&mut` into the table is live across
                        // iterations (the lookups return the raw pointer only, and each visit makes its one `&mut` here and ends with it),
                        // and the pusher's own entry is never looked up. A repeated id in a list would only revisit the same slot, one `&mut` at a
                        // time. The `debug_assert` above checks the slot, the length and the capacity on every visit of a checked build.
                        let other = unsafe { &mut *ptr };
                        // (the mob, by far the commonest entry: its box, `isPushable` and the push without the generic matches)
                        if let Entity::PathMob(o) = other {
                            if !o.base.shape.intersects(&b) || o.base.removed || (o.living.horse.is_some() && o.base.rider.is_some()) || o.vox_asleep() {
                                continue;
                            }
                            if l.is_iron_golem && super::targets::is_monster_kind(o.kind) && !o.living.minion && l.random.next_int_bounded(20) == 0 {
                                l.push_attack_target = Some(id);
                            }
                            if e.rider == Some(id) || e.vehicle == Some(id) {
                                continue;
                            }
                            pushed += 1;
                            Self::push_apart(e, &mut o.base, scale);
                            continue;
                        }
                        if !other.base().shape.intersects(&b) || !other.is_pushable() {
                            continue;
                        }
                        // (no minecart exists here: `has_vehicles`)
                        debug_assert!(!matches!(other, Entity::Minecart(_)), "a minecart with has_vehicles false");
                        // IronGolemEntity.pushAway(entity): a monster in the way is attacked now and then
                        if l.is_iron_golem && matches!(other, Entity::PathMob(o) if super::targets::is_monster_kind(o.kind) && !o.living.minion) && l.random.next_int_bounded(20) == 0 {
                            l.push_attack_target = Some(id);
                        }
                        let o = other.base_mut();
                        // other.push(e): not between a rider and its vehicle
                        if e.rider == Some(id) || e.vehicle == Some(id) {
                            continue;
                        }
                        pushed += 1;
                        Self::push_apart(e, o, scale);
                    }
                }
            }
        }
        pushed
    }

    /// [`World::push_away_fused`]'s lookup of one list entry: the map's slot of an entry the push visits (a pushable class that is not the pusher and is in
    /// the map), else null; the mob's box is prefetched. The slot is a raw pointer so that the lookup can run a few entries ahead of the visit (a `&mut` per
    /// outstanding entry cannot be held); the caller visits it before anything changes the table (see the SAFETY note there).
    #[inline(always)]
    fn push_lookup(map: &mut crate::pos_hash::PosMap<u64, Entity>, en: super::entities::SectionEntry, pushable: u8, e_id: u64) -> (u64, *mut Entity) {
        if en.class & pushable == 0 || en.id == e_id {
            return (0, std::ptr::null_mut());
        }
        match map.get_mut(&en.id) {
            Some(other) => {
                if let Entity::PathMob(o) = &*other {
                    prefetch_read(&o.base.shape);
                }
                (en.id, other as *mut Entity)
            }
            None => (0, std::ptr::null_mut()),
        }
    }

    /// `Entity.updateVelocity(sideways, forwards, scale)`.
    pub(super) fn update_velocity(e: &mut EntityBase, mut sideways: f32, mut forwards: f32, scale: f32) {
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
    pub(super) fn ground_friction(&mut self, e: &EntityBase) -> f32 {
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
    pub(super) fn is_climbing(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        // HorseBaseEntity.isClimbing: never
        if l.horse.is_some() {
            return false;
        }
        if l.climbs_walls {
            return l.climbing_wall;
        }
        let id = self.get_block(floor_d(e.x), floor_d(e.shape.min_y), floor_d(e.z));
        id == 65 || id == 106
    }

    /// `LivingEntity.moveRelative` (travel), for an entity with the new AI (`aiEnabled`), not a player.
    pub(super) fn living_travel(&mut self, e: &mut EntityBase, l: &mut LivingBase, sideways: f32, forwards: f32, pt: Option<super::PlayerTravel>) {
        match pt {
            // PlayerEntity.moveRelative: flying (no vehicle) uses the fly speed in the air and damps vertical speed by 0.6
            Some(p) if p.flying => {
                let vy = e.velocity_y;
                let air = l.speed_in_air;
                l.speed_in_air = p.fly_speed;
                self.living_travel_inner(e, l, sideways, forwards, pt);
                e.velocity_y = vy * 0.6;
                l.speed_in_air = air;
            }
            _ => self.living_travel_inner(e, l, sideways, forwards, pt),
        }
    }

    fn living_travel_inner(&mut self, e: &mut EntityBase, l: &mut LivingBase, sideways: f32, forwards: f32, pt: Option<super::PlayerTravel>) {
        let flying = pt.is_some_and(|p| p.flying);
        if (!l.in_water || flying) && !(!self.is_in_lava(e) || flying) {
            // lava: slow, no friction table
            let y0 = e.y;
            Self::update_velocity(e, sideways, forwards, 0.02f32);
            self.living_move(e, l);
            e.velocity_x *= 0.5;
            e.velocity_y *= 0.5;
            e.velocity_z *= 0.5;
            e.velocity_y -= 0.02;
            if e.colliding_horizontally {
                let dy = e.velocity_y + 0.6f32 as f64 - e.y + y0;
                if self.can_move(e, e.velocity_x, dy, e.velocity_z) {
                    e.velocity_y = 0.3f32 as f64;
                }
            }
        } else if !l.in_water || flying {
            let f = self.ground_friction(e);
            let accel = 0.16277136f32 / (f * f * f);
            // getSpeed(): the player's attribute, the AI's speed, or 0.1F for the old AI
            let base_speed = match pt {
                Some(p) => p.speed,
                None if l.ai_enabled => l.speed,
                None => 0.1f32,
            };
            let speed = if e.on_ground { base_speed * accel } else { l.speed_in_air };
            Self::update_velocity(e, sideways, forwards, speed);
            let friction = self.ground_friction(e);
            if self.is_climbing(e, l) {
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
                // a sneaking player holds on to the ladder
                if e.sneaking && pt.is_some() && e.velocity_y < 0.0 {
                    e.velocity_y = 0.0;
                }
            }
            self.living_move(e, l);
            if e.colliding_horizontally && self.is_climbing(e, l) {
                e.velocity_y = 0.2;
            }
            if self.is_multiplayer && !self.chunks.contains_key(&((e.x as i32) >> 4, (e.z as i32) >> 4)) {
                // the client, in a chunk that has not arrived (`EmptyChunk`, not `loaded`): a slow sink instead of gravity; none at the
                // bottom of the world (vanilla's literal 0; a deep world's lower bound)
                e.velocity_y = if e.y > self.min_y() as f64 { -0.1 } else { 0.0 };
            } else {
                e.velocity_y -= 0.08;
            }
            e.velocity_y *= 0.98f32 as f64;
            e.velocity_x *= friction as f64;
            e.velocity_z *= friction as f64;
        } else {
            let y0 = e.y;
            Self::update_velocity(e, sideways, forwards, if l.ai_enabled { 0.04f32 } else { 0.02f32 });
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

    /// `Entity.move(velocity)` for a living entity: the collisions; `LivingEntity.checkFallDamage` (unless a bat's
    /// override: the water check, `onFallenOn`, then the entity's: fall damage - none for a chicken); step sounds for
    /// those that make steps (the swim sound's 2 floats in water, `onSteppedOn`); block collisions and fire. Damage on
    /// the way is not ported.
    /// `LivingEntity.checkFallDamage(dy, onGround)`: water collisions when not in water, then `Entity.checkFallDamage`
    /// (`takeFallDamage` on landing - nothing for a chicken - and the distance reset, or the distance grown).
    pub(super) fn living_check_fall_damage(&mut self, e: &mut EntityBase, l: &mut LivingBase, dy: f64) {
        let in_water = if l.water_mob { self.squid_is_in_water(e) } else { l.in_water };
        if !in_water {
            self.living_check_water(e, l);
        }
        if e.on_ground && e.fall_distance > 0.0 {
            let (x, y, z, id) = self.block_under_feet_at(e);
            if id > 0 {
                self.block_fallen_on(id, x, y, z, false, e.fall_distance);
            }
        }
        if e.on_ground {
            if e.fall_distance > 0.0 {
                if l.fall_damage {
                    self.living_take_fall_damage(e, l, e.fall_distance);
                }
                e.fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            e.fall_distance = (e.fall_distance as f64 - dy) as f32;
        }
    }

    pub(super) fn living_move(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        let (vx, vy, vz) = (e.velocity_x, e.velocity_y, e.velocity_z);
        self.living_move_by(e, l, vx, vy, vz);
    }

    /// `Entity.move(dx, dy, dz)` of a living entity.
    pub(super) fn living_move_by(&mut self, e: &mut EntityBase, l: &mut LivingBase, vx: f64, vy: f64, vz: f64) {
        if l.client_fall {
            e.landed_fall = 0.0;
        }
        if e.no_clip {
            Self::move_no_clip(e, vx, vy, vz);
            return;
        }
        assert!(l.armor >= 0);
        let (x0, y0, z0) = (e.x, e.y, e.z);
        let m = self.move_collide(e, vx, vy, vz);
        // (a client's copy of a mob the server runs - `remote_mob_move` - goes on as the original's does: `takeDamage` is false there, the
        // sounds and particles are the client's own, and the block changes are the server's)
        if l.checks_fall {
            self.living_check_fall_damage(e, l, m.dy);
        } else if l.client_fall {
            // the client's own player: `LivingEntity.checkFallDamage` up to the sounds (the game plays them from `landed_fall`; the damage is the server's)
            if !l.in_water {
                self.living_check_water(e, l);
            }
            Self::entity_check_fall(e, m.dy);
        }
        Self::move_zero_velocity(e, &m);
        // (`this.makesSteps() && !var20 && this.vehicle == null`: a sneaking player on the ground makes no walk distance - the view
        // bobbing's phase stands still - and no step sound)
        if l.makes_steps && !m.sneak_edge && e.vehicle.is_none() {
            let (dx, mut dy, dz) = (e.x - x0, e.y - y0, e.z - z0);
            let id = self.block_under_feet(e);
            if id != 65 {
                dy = 0.0;
            }
            e.walk_distance = (e.walk_distance as f64 + sqrt_d(dx * dx + dz * dz) as f64 * 0.6) as f32;
            e.distance_moved = (e.distance_moved as f64 + sqrt_d(dx * dx + dy * dy + dz * dz) as f64 * 0.6) as f32;
            if e.distance_moved > e.blocks_walked_on as f32 && id > 0 {
                e.blocks_walked_on = e.distance_moved as i32 + 1;
                if l.in_water {
                    let mut v = sqrt_d(e.velocity_x * e.velocity_x * 0.2f32 as f64 + e.velocity_y * e.velocity_y + e.velocity_z * e.velocity_z * 0.2f32 as f64) * 0.35f32;
                    if v > 1.0f32 {
                        v = 1.0f32;
                    }
                    let pitch = 1.0f32 + (l.random.next_float() - l.random.next_float()) * 0.4f32;
                    if l.sends_sounds {
                        self.living_sound(e, "liquid.swim", v, pitch);
                    }
                }
                // playStepSound: the kind's, or the block's (snow on top; not for liquids); onSteppedOn
                if l.sends_sounds {
                    match l.step_sound {
                        Some(name) => self.living_sound(e, name, l.step_volume, 1.0f32),
                        None => {
                            let (x, y, z) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
                            let b = block::by_id(id).expect("registered");
                            let snow = self.get_block(x, y + 1, z) == 78;
                            let s = if snow { crate::bp_ext::bed::sounds_of(self.backports, 78) } else { crate::bp_ext::bed::sounds_of(self.backports, id) };
                            if snow || !b.material.props().liquid {
                                if let Some(h) = l.horse.as_mut() {
                                    let ty = h.htype;
                                    if e.rider.is_some() && ty != 1 && ty != 2 {
                                        // HorseBaseEntity.playStepSound with a rider: the gallop after five steps
                                        h.sound_ticks += 1;
                                        let st = h.sound_ticks;
                                        if st > 5 && st % 3 == 0 {
                                            self.living_sound(e, "mob.horse.gallop", s.volume * 0.15f32, s.pitch);
                                            if ty == 0 && l.random.next_int_bounded(10) == 0 {
                                                self.living_sound(e, "mob.horse.breathe", s.volume * 0.6f32, s.pitch);
                                            }
                                        } else if st <= 5 {
                                            self.living_sound(e, "mob.horse.wood", s.volume * 0.15f32, s.pitch);
                                        }
                                    } else {
                                        // wood sounds are soft, the rest wooden
                                        let name = if s.key == "wood" { "mob.horse.soft" } else { "mob.horse.wood" };
                                        self.living_sound(e, name, s.volume * 0.15f32, s.pitch);
                                    }
                                } else {
                                    self.living_sound(e, s.step_sound, s.volume * 0.15f32, s.pitch);
                                }
                            }
                        }
                    }
                }
                // RedstoneOreBlock.onSteppedOn: interact (the particles' draws, unlit ore lights); the other blocks' is a
                // no-op (stairs pass it to their base block)
                if id == 73 || id == 74 {
                    let (x, y, z) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
                    self.redstone_ore_interact(x, y, z);
                }
            }
        }
        let fire_protection = if l.hazard_ops.is_some() { l.fire_protection } else { super::protection::highest_level(&l.equipment, 1) };
        let (damage, contact, wet) = self.move_tail_collide(e, l.in_water);
        let damage = if self.remote_mob_move { Vec::new() } else { damage };
        // cactus (CACTUS) and fire (IN_FIRE): armor applies
        if let Some(ops) = l.hazard_ops.as_mut() {
            // a player: the damage is taken by the player code (`player_drain_hazards`), in order
            let fizz = Self::move_tail_fire(e, contact, wet, fire_protection);
            ops.extend(damage);
            if fizz {
                ops.push(crate::entity::HazardOp::Fizz);
            }
            return;
        }
        for op in damage {
            if op == crate::entity::HazardOp::EndPortal {
                // (`Entity.changeDimension` does nothing for an entity that is removed already: the old object of a transfer, in the rest of its tick)
                if e.removed {
                    continue;
                }
                if l.minion {
                    // VOX-CLERIC-SUMMON (audit 1124 M1): no minion crosses, it poofs
                    self.vox_minion_portal_poof(e);
                    continue;
                }
                // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1): the mob's tick ends in `animal_tick`
                e.pending_dimension = Some(if self.dimension == 1 { 0 } else { 1 });
                self.end_portal_snapshot = Some((e.clone(), l.clone()));
                continue;
            }
            if op == crate::entity::HazardOp::Portal {
                // PortalBlock.onEntityCollision on a mob: with the cooldown running it is renewed; without, the mob is in the
                // portal and its next base tick changes its dimension
                e.on_portal_block_collision(l.last_x, l.last_z);
                continue;
            }
            if op == crate::entity::HazardOp::Fire {
                l.damage_flags = crate::entity::DamageFlags::FIRE;
            }
            Self::living_take_damage(self, e, l, 1.0, false, false, None);
        }
        // (Entity.move: the damage of what it touched came first; a mob that died of it dropped by the fire timer it had then)
        let fizz = Self::move_tail_fire(e, contact, wet, fire_protection);
        if fizz {
            let pitch = 1.6f32 + (l.random.next_float() - l.random.next_float()) * 0.4f32;
            if l.sends_sounds {
                self.living_sound(e, "random.fizz", 0.7f32, pitch);
            }
        }
    }

    /// `Entity.playSound(name, volume, pitch)` of a mob: `World.playSound(entity, ...)`, heard by every player.
    /// A player's own sounds (`PlayerEntity.playSound`: `World.playSound(PlayerEntity, ...)`) go to the others only.
    pub(super) fn living_sound(&mut self, e: &EntityBase, name: &'static str, volume: f32, pitch: f32) {
        if self.remote_mob_move {
            // a client's `World.playSound(entity, ...)` only calls the event listeners, and `WorldRenderer.playSound(String, ...)` is empty:
            // what is heard is the server's packet 62 (only `ClientWorld.playSound(..., ignoreDistance)` makes noise)
            return;
        }
        let (x, y, z) = (e.x, e.y - e.eye_height as f64, e.z);
        let except = (self.player_ids.contains(&e.id) || self.limbo_player_ids.contains(&e.id)).then_some(e.network_id);
        self.entity_notify(EntityEvent::Sound { name, x, y, z, volume, pitch, except });
    }

    /// The block under an entity's feet (`y - 0.2 - yOffset`), or the fence / wall / gate below an air block there.
    pub(super) fn block_under_feet(&mut self, e: &EntityBase) -> i32 {
        self.block_under_feet_at(e).3
    }

    /// The block under the feet as `LivingEntity.checkFallDamage` finds it: (x, y, z, id); an air block over a fence, wall
    /// or fence gate (render types 11, 32, 21) gives the one below, at the position of the air.
    pub(super) fn block_under_feet_at(&mut self, e: &EntityBase) -> (i32, i32, i32, i32) {
        let (x, y, z) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
        let mut id = self.get_block(x, y, z);
        if id == 0 {
            let below = self.get_block(x, y - 1, z);
            let rt = if below > 0 { block::by_id(below).expect("registered").render_type } else { -1 };
            if rt == 11 || rt == 32 || rt == 21 {
                id = below;
            }
        }
        (x, y, z, id)
    }

    /// `Block.onFallenOn(world, x, y, z, entity, fallDistance)`: only farmland overrides it. `FarmlandBlock.onFallenOn`
    /// (server side): `World.random.nextFloat() < fallDistance - 0.5F` turns it into dirt (`setBlock`, flags 3); a mob
    /// needs the mobGriefing rule, after the draw.
    pub(super) fn block_fallen_on(&mut self, id: i32, x: i32, y: i32, z: i32, is_player: bool, fall_distance: f32) {
        // (FarmlandBlock.onFallenOn: `!world.isMultiplayer`)
        if id != 60 || self.remote_mob_move {
            return;
        }
        if self.random.next_float() < fall_distance - 0.5f32 {
            if !is_player && !self.mob_griefing {
                return;
            }
            self.set_block_with_metadata(x, y, z, 3, 0, 3);
        }
    }

    /// `Entity.canMove(dx, dy, dz)`: the box moved is free of collisions and liquid.
    pub(super) fn can_move(&mut self, e: &EntityBase, dx: f64, dy: f64, dz: f64) -> bool {
        let b = e.shape.moved(dx, dy, dz);
        let mut boxes = std::mem::take(&mut self.collide_buf);
        boxes.clear();
        self.get_collisions_into(None, &b, &mut boxes);
        let free = boxes.is_empty();
        self.collide_buf = boxes;
        free && !self.contains_liquid(&b)
    }

    /// The rest of `LivingEntity.tick` after `mobTick`: walk progress, body yaw (`MobEntity.bodyMovement`: the body
    /// control, for the new AI), the angles' wrap.
    pub(super) fn living_tick_rest(&mut self, e: &mut EntityBase, l: &mut LivingBase, mob: Option<&mut MobBase>) {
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
            Some(m) if l.ai_enabled => {
                m.body_control_tick(e, l);
                movement
            }
            _ => {
                assert!(!l.ai_enabled, "bodyMovement without a mob is not ported");
                // LivingEntity.bodyMovement(yaw, movement)
                let d = wrap_degrees_f(body - l.body_yaw);
                l.body_yaw += d * 0.3f32;
                let mut turn = wrap_degrees_f(e.yaw - l.body_yaw);
                let flip = turn < -90.0f32 || turn >= 90.0f32;
                if turn < -75.0f32 {
                    turn = -75.0f32;
                }
                if turn >= 75.0f32 {
                    turn = 75.0f32;
                }
                l.body_yaw = e.yaw - turn;
                if turn * turn > 2500.0f32 {
                    l.body_yaw += turn * 0.2f32;
                }
                if flip {
                    -movement
                } else {
                    movement
                }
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

    /// `MobEntity.checkDespawn()`: persistent mobs reset the counter; else with a player online: too far (128) and
    /// allowed to: removed; after 600 ticks away a 1 in 800 chance (drawn from the mob's Random) when further than 32;
    /// within 32 the counter resets.
    pub(super) fn check_despawn(&mut self, e: &mut EntityBase, l: &mut LivingBase) {
        if l.wither.is_some() {
            // WitherEntity.checkDespawn: farFromPlayerTicks = 0, nothing else
            l.far_from_player_ticks = 0;
            return;
        }
        if l.persistent {
            l.far_from_player_ticks = 0;
            return;
        }
        // World.getNearestPlayer(entity, -1): the closest player, the first of equals
        let mut best: Option<f64> = None;
        for &(px, py, pz) in &self.players {
            let (dx, dy, dz) = (px - e.x, py - e.y, pz - e.z);
            let d = dx * dx + dy * dy + dz * dz;
            if best.is_none_or(|b| d < b) {
                best = Some(d);
            }
        }
        if let Some(d) = best {
            if l.can_despawn && d > 16384.0 {
                e.removed = true;
            }
            if l.far_from_player_ticks > 600 && l.random.next_int_bounded(800) == 0 && d > 1024.0 && l.can_despawn {
                e.removed = true;
            } else if d < 1024.0 {
                l.far_from_player_ticks = 0;
            }
        }
    }

    /// `MobEntity.serverTickAi` with no goals, no path and no players: the counters, then the move / look / jump
    /// controls.
    fn mob_server_tick_ai(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase) {
        l.far_from_player_ticks += 1;
        self.check_despawn(e, l);
        // sensing cleared; the two goal selectors only count their ticks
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
            let takeoff = EntityEvent::WorldEvent { event: 1015, x: e.x as i32, y: self.path_trunc(e.y), z: e.z as i32, data: 0, except: None };
            if !self.is_solid_block(floor_d(e.x), self.path_trunc(e.y) + 1, floor_d(e.z)) {
                *roosting = false;
                self.entity_notify(takeoff);
            } else {
                if l.random.next_int_bounded(200) == 0 {
                    l.head_yaw = l.random.next_int_bounded(360) as f32;
                }
                if self.nearest_player(e.x, e.y, e.z, 4.0).is_some() {
                    *roosting = false;
                    self.entity_notify(takeoff);
                }
            }
        } else {
            if let Some((hx, hy, hz)) = *hang {
                if self.get_block(hx, hy, hz) != 0 || hy < self.bounds.min_y + 1 {
                    *hang = None;
                }
            }
            // (`(int) posY`: a floor in a world with rows below 0, DEEP-AUDIT)
            let (bx, by, bz) = (e.x as i32, self.path_trunc(e.y), e.z as i32);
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
            if l.random.next_int_bounded(100) == 0 && self.is_solid_block(floor_d(e.x), self.path_trunc(e.y) + 1, floor_d(e.z)) {
                *roosting = true;
            }
        }
    }

    /// `World.containsLiquid(box)`: any liquid block in the box's blocks (one more below a negative minimum).
    pub(super) fn contains_liquid_pub(&mut self, b: &crate::entity::Aabb) -> bool {
        self.contains_liquid(b)
    }

    pub(super) fn contains_liquid(&mut self, b: &crate::entity::Aabb) -> bool {
        let (mut x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (mut y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (mut z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if b.min_x < 0.0 {
            x0 -= 1;
        }
        // (DEEP-ENTITIES: the quirk is for the void under a vanilla world; in a world with a Deep the row under a box below 0 is a row of the swimmer's
        // own water and the way out of it onto a ledge was closed)
        if b.min_y < 0.0 && self.bounds.is_vanilla() {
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
pub(super) fn clamp_and_wrap(from: f32, to: f32, max: f32) -> f32 {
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

impl World {
    /// `MobEntity.playAmbientSound()`: nothing for a mob without an ambient sound; else the sound at `getSoundVolume()`
    /// and `getSoundPitch()` (not a baby: 1.0, a baby 1.5), the pitch drawn from the entity's Random.
    /// `MobEntity.baseTick`'s ambient sound: the delay counts up, the draw is made, and the sound plays unless `quiet` (a villager asleep in its bed).
    pub(in crate::world) fn mob_ambient_tick(&mut self, c: &mut PathMob, quiet: bool) {
        if c.living.is_alive(&c.base) {
            let delay = c.mob.ambient_sound_delay;
            c.mob.ambient_sound_delay += 1;
            if c.living.random.next_int_bounded(1000) < delay {
                c.mob.ambient_sound_delay = -c.living.ambient_interval;
                if !quiet {
                    self.mob_play_ambient_sound(c);
                }
            }
        }
    }

    pub(super) fn mob_play_ambient_sound(&mut self, c: &mut PathMob) {
        if !c.living.has_ambient_sound {
            return;
        }
        // (a client's horse: `setEating` and `updateAnger` are `!isMultiplayer`, the draws are not)
        let horse_before = if self.remote_mob_move { c.living.horse.clone() } else { None };
        let idle = match c.living.variant.as_ref().filter(|t| t.active).map(|t| t.idle) {
            Some(crate::variants::SoundChoice::Named(n)) => Some(n),
            _ => None,
        };
        let (name, volume) = match c.kind {
            // (ST-5) a variant's own idle sound
            _ if idle.is_some() => (idle.unwrap_or("none"), 1.0f32),
            MobKind::Pig => ("mob.pig.say", 1.0f32),
            MobKind::Cow | MobKind::MushroomCow => ("mob.cow.say", 0.4f32),
            MobKind::Wolf => (Self::wolf_ambient_sound(&c.tame, &c.living), 0.4f32),
            MobKind::Horse => (Self::horse_ambient_sound(&mut c.living), 0.8f32),
            MobKind::Sheep => ("mob.sheep.say", 1.0f32),
            MobKind::Chicken => ("mob.chicken.say", 1.0f32),
            MobKind::Zombie => ("mob.zombie.say", 1.0f32),
            MobKind::ZombiePigman => ("mob.zombiepig.zpig", 1.0f32),
            MobKind::Skeleton => ("mob.skeleton.say", 1.0f32),
            MobKind::Spider | MobKind::CaveSpider => ("mob.spider.say", 1.0f32),
            MobKind::Silverfish => ("mob.silverfish.say", 1.0f32),
            MobKind::Witch => ("mob.witch.idle", 1.0f32),
            MobKind::Ocelot => (Self::ocelot_ambient_sound(c), 0.4f32),
            MobKind::Enderman => (if c.living.ender_angry { "mob.endermen.scream" } else { "mob.endermen.idle" }, 1.0f32),
            MobKind::Villager => (if c.vil.customer.is_some() { "mob.villager.haggle" } else { "mob.villager.idle" }, 1.0f32),
            // GolemEntity.getAmbientSound: the string "none"
            MobKind::IronGolem | MobKind::SnowGolem => ("none", 1.0f32),
            MobKind::Ghast => ("mob.ghast.moan", 10.0f32),
            MobKind::Blaze => ("mob.blaze.breathe", 1.0f32),
            MobKind::EnderDragon => ("mob.enderdragon.growl", 5.0f32),
            MobKind::Wither => ("mob.wither.idle", 1.0f32),
            MobKind::Creeper | MobKind::Squid | MobKind::Slime | MobKind::MagmaCube => unreachable!("no ambient sound"),
        };
        let pitch = (c.living.random.next_float() - c.living.random.next_float()) * 0.2f32 + if c.living.baby { 1.5f32 } else { 1.0f32 };
        let (x, y, z) = (c.base.x, c.base.y - c.base.eye_height as f64, c.base.z);
        if horse_before.is_some() {
            c.living.horse = horse_before;
        }
        if self.remote_mob_move {
            // silent on a client (`playLivingSound` -> `World.playSound(entity, ...)`: its listener is empty); the draws above are made
            return;
        }
        // (VOX-SND: with the overhaul on, a baby villager's voice is the Children slider's; off, the name stays vanilla's for the oracle)
        self.entity_notify(EntityEvent::Sound { name: crate::villager_sound::child_voice(name, c.living.baby && self.vox.is_some()), x, y, z, volume, pitch, except: None });
    }

    /// `new <Kind>Entity(world)` at a position (`setPosition`): the living constructor's `Math.random()` (D73); the
    /// kind's size, attributes and goals; a chicken's egg cooldown from the entity's Random; the navigation swims
    /// (`SwimGoal`) and, but for chickens, floats.
    pub fn new_animal(&mut self, kind: MobKind, x: f64, y: f64, z: f64) -> PathMob {
        let mut base = EntityBase::new();
        let f1 = (self.math_random.next_double() + 1.0) as f32 * 0.01f32;
        base.set_position(base.x, base.y, base.z);
        let f2 = self.math_random.next_double() as f32 * 12398.0f32;
        base.yaw = (self.math_random.next_double() * PI_F * 2.0) as f32;
        base.step_height = 0.5;
        let (health, speed, w, h) = match kind {
            MobKind::Chicken => (4.0, 0.25, 0.3, 0.7),
            MobKind::Pig => (10.0, 0.25, 0.9, 0.9),
            MobKind::Cow | MobKind::MushroomCow => (10.0, 0.2f32 as f64, 0.9, 1.3),
            MobKind::Sheep => (8.0, 0.23f32 as f64, 0.9, 1.3),
            MobKind::Wolf => (8.0, 0.3f32 as f64, 0.6, 0.8),
            MobKind::Horse => (53.0, 0.225f32 as f64, 1.4, 1.6),
            MobKind::Zombie => (20.0, 0.23f32 as f64, 0.6, 1.8),
            MobKind::ZombiePigman => (20.0, 0.5, 0.6, 1.8),
            MobKind::Skeleton | MobKind::Creeper => (20.0, 0.25, 0.6, 1.8),
            MobKind::Spider => (16.0, 0.8f32 as f64, 1.4, 0.9),
            // CaveSpiderEntity.initAttributes: 12 health (the spider's speed), setSize(0.7F, 0.5F)
            MobKind::CaveSpider => (12.0, 0.8f32 as f64, 0.7, 0.5),
            // SilverfishEntity.initAttributes: 8 health, speed 0.6F (attack damage 1)
            MobKind::Silverfish => (8.0, 0.6f32 as f64, 0.3, 0.7),
            // WitchEntity.initAttributes: 26 health, speed 0.25
            MobKind::Witch => (26.0, 0.25, 0.6, 1.8),
            // OcelotEntity.initAttributes: 10 health, speed 0.3F
            MobKind::Ocelot => (10.0, 0.3f32 as f64, 0.6, 0.8),
            MobKind::Squid => (10.0, 0.1f32 as f64, 0.95, 0.95),
            // the slime's real health and size are set below from its Random (size 1 here)
            MobKind::Slime => (1.0, 0.1f32 as f64, 0.6, 0.6),
            // MagmaCubeEntity.initAttributes: the movement speed 0.2F
            MobKind::MagmaCube => (1.0, 0.2f32 as f64, 0.6, 0.6),
            // GhastEntity.initAttributes: 10 health; the old AI's movement speed 0.1F
            MobKind::Ghast => (10.0, 0.1f32 as f64, 4.0, 4.0),
            MobKind::Blaze => (20.0, 0.1f32 as f64, 0.6, 1.8),
            // EnderDragonEntity.initAttributes: 200 health; the old AI's movement speed 0.1F
            MobKind::EnderDragon => (200.0, 0.1f32 as f64, 16.0, 8.0),
            MobKind::Enderman => (40.0, 0.3f32 as f64, 0.6, 2.9),
            MobKind::Villager => (20.0, 0.5, 0.6, 1.8),
            MobKind::IronGolem => (100.0, 0.25, 1.4, 2.9),
            MobKind::SnowGolem => (4.0, 0.2f32 as f64, 0.4, 1.8),
            // WitherEntity.initAttributes: 300 health, speed 0.6F, follow range 40; setSize(0.9F, 4.0F)
            MobKind::Wither => (300.0, 0.6f32 as f64, 0.9, 4.0),
        };
        let mut living = LivingBase::new(health, base.yaw, f1, f2, self.entity_randoms);
        living.mob_type = crate::bp_ext::stats::mob_type_of_kind(kind);
        living.movement_speed = speed;
        let monster = matches!(kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Slime | MobKind::MagmaCube | MobKind::Enderman | MobKind::Ghast | MobKind::Blaze | MobKind::Wither);
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube | MobKind::Enderman | MobKind::ZombiePigman | MobKind::Ghast | MobKind::Blaze | MobKind::EnderDragon) {
            living.ai_enabled = false;
        }
        if kind == MobKind::EnderDragon {
            // EnderDragonEntity(): noClip, immuneToFire, targetY 100; its state and its seven parts
            base.no_clip = true;
            base.immune_to_fire = true;
            living.dragon = Some(Box::new(crate::entity::DragonState::new_seeded(self.entity_randoms)));
            living.fall_damage = false;
            living.checks_fall = false;
        }
        if kind == MobKind::Wither {
            // WitherEntity(): immuneToFire, armour 4 (`getArmorProtection`), takeFallDamage and addStatusEffect do nothing
            base.immune_to_fire = true;
            // (onCobwebCollision does nothing)
            base.ignores_cobweb = true;
            living.armor = 4;
            living.wither = Some(Box::default());
        }
        if kind == MobKind::ZombiePigman {
            // ZombiePigmanEntity(): immuneToFire
            base.immune_to_fire = true;
        }
        if kind == MobKind::MagmaCube {
            // MagmaCubeEntity(): immuneToFire; isInLava() is false
            base.immune_to_fire = true;
            base.lava_blind = true;
        }
        if matches!(kind, MobKind::Ghast | MobKind::Blaze) {
            // GhastEntity() / BlazeEntity(): immuneToFire
            base.immune_to_fire = true;
        }
        if kind == MobKind::Ghast {
            // FlyingMobEntity: its own moveRelative, no checkFallDamage
            living.flying_mob = true;
            living.checks_fall = false;
        }
        if kind == MobKind::Enderman {
            base.step_height = 1.0;
            living.is_enderman = true;
        }
        if kind == MobKind::Squid {
            living.ai_enabled = false;
            living.water_mob = true;
            living.has_ambient_sound = false;
            living.makes_steps = false;
        }
        if matches!(kind, MobKind::Spider | MobKind::CaveSpider) {
            living.ai_enabled = false;
            living.climbs_walls = true;
            base.ignores_cobweb = true;
        }
        if kind == MobKind::Silverfish {
            // SilverfishEntity.makesSteps() is false; the old AI
            living.ai_enabled = false;
            living.makes_steps = false;
        }
        living.ambient_interval = if monster || matches!(kind, MobKind::Villager | MobKind::EnderDragon) { 80 } else { 120 };
        living.sends_sounds = true;
        let (hurt, death, volume) = match kind {
            MobKind::Pig => (Some("mob.pig.say"), Some("mob.pig.death"), 1.0f32),
            MobKind::Cow | MobKind::MushroomCow => (Some("mob.cow.hurt"), Some("mob.cow.hurt"), 0.4f32),
            MobKind::Wolf => (Some("mob.wolf.hurt"), Some("mob.wolf.death"), 0.4f32),
            // (the names are the horse's own, by type: see living_take_damage_from)
            MobKind::Horse => (Some("mob.horse.hit"), Some("mob.horse.death"), 0.8f32),
            MobKind::Sheep => (Some("mob.sheep.say"), Some("mob.sheep.say"), 1.0f32),
            MobKind::Chicken => (Some("mob.chicken.hurt"), Some("mob.chicken.hurt"), 1.0f32),
            MobKind::Zombie => (Some("mob.zombie.hurt"), Some("mob.zombie.death"), 1.0f32),
            MobKind::ZombiePigman => (Some("mob.zombiepig.zpighurt"), Some("mob.zombiepig.zpigdeath"), 1.0f32),
            MobKind::Skeleton => (Some("mob.skeleton.hurt"), Some("mob.skeleton.death"), 1.0f32),
            MobKind::Spider | MobKind::CaveSpider => (Some("mob.spider.say"), Some("mob.spider.death"), 1.0f32),
            MobKind::Silverfish => (Some("mob.silverfish.hit"), Some("mob.silverfish.kill"), 1.0f32),
            MobKind::Witch => (Some("mob.witch.hurt"), Some("mob.witch.death"), 1.0f32),
            // OcelotEntity: "mob.cat.hitt" both ways, getSoundVolume() 0.4F
            MobKind::Ocelot => (Some("mob.cat.hitt"), Some("mob.cat.hitt"), 0.4f32),
            MobKind::Creeper => (Some("mob.creeper.say"), Some("mob.creeper.death"), 1.0f32),
            MobKind::Squid => (None, None, 0.4f32),
            MobKind::Slime | MobKind::MagmaCube => (Some("mob.slime.small"), Some("mob.slime.small"), 0.4f32),
            MobKind::Ghast => (Some("mob.ghast.scream"), Some("mob.ghast.death"), 10.0f32),
            MobKind::Blaze => (Some("mob.blaze.hit"), Some("mob.blaze.death"), 1.0f32),
            // (getDeathSound is LivingEntity's "damage.hit"; getSoundVolume 5)
            MobKind::EnderDragon => (Some("mob.enderdragon.hit"), Some("damage.hit"), 5.0f32),
            MobKind::Enderman => (Some("mob.endermen.hit"), Some("mob.endermen.death"), 1.0f32),
            MobKind::Villager => (Some("mob.villager.hit"), Some("mob.villager.death"), 1.0f32),
            MobKind::IronGolem => (Some("mob.irongolem.hit"), Some("mob.irongolem.death"), 1.0f32),
            // (GolemEntity's sounds are the string "none", which is sent all the same)
            MobKind::SnowGolem => (Some("none"), Some("none"), 1.0f32),
            MobKind::Wither => (Some("mob.wither.hurt"), Some("mob.wither.death"), 1.0f32),
        };
        living.hurt_sound = hurt;
        living.death_sound = death;
        living.sound_volume = volume;
        // getXpDrop: animals and squid 1 + nextInt(3) (World.random), monsters 5
        living.xp_drop = if monster {
            5
        } else if matches!(kind, MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem) {
            // a villager or a golem is no AnimalEntity: MobEntity.xpDrop stays 0
            0
        } else {
            -1
        };
        living.step_sound = match kind {
            MobKind::Pig => Some("mob.pig.step"),
            MobKind::Cow | MobKind::MushroomCow => Some("mob.cow.step"),
            MobKind::Wolf => Some("mob.wolf.step"),
            MobKind::Horse => None,
            MobKind::Sheep => Some("mob.sheep.step"),
            MobKind::Chicken => Some("mob.chicken.step"),
            MobKind::Zombie | MobKind::ZombiePigman => Some("mob.zombie.step"),
            MobKind::Skeleton => Some("mob.skeleton.step"),
            MobKind::Spider | MobKind::CaveSpider => Some("mob.spider.step"),
            MobKind::Silverfish => Some("mob.silverfish.step"),
            MobKind::Witch | MobKind::Ocelot => None,
            MobKind::Creeper | MobKind::Squid | MobKind::Slime | MobKind::MagmaCube | MobKind::Ghast | MobKind::Blaze | MobKind::Enderman | MobKind::Villager | MobKind::SnowGolem | MobKind::EnderDragon | MobKind::Wither => None,
            MobKind::IronGolem => Some("mob.irongolem.walk"),
        };
        if kind == MobKind::IronGolem {
            living.step_volume = 1.0f32;
            living.is_iron_golem = true;
        }
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            living.has_ambient_sound = false;
        }
        if kind == MobKind::Creeper {
            living.creeper_fuse = Some(0);
            living.has_ambient_sound = false;
        }
        if matches!(kind, MobKind::Zombie | MobKind::ZombiePigman) {
            // ZombieEntity.initAttributes (before the living constructor's Math.random): the reinforcements chance
            living.reinforcements = living.random.next_double() * 0.1f32 as f64;
            living.armor = 2;
            if kind == MobKind::ZombiePigman {
                // ZombiePigmanEntity.initAttributes: the chance is set to 0 (after the draw), speed 0.5, attack damage 5
                living.reinforcements = 0.0;
            }
        }
        base.set_size(w, h);
        living.loot = match kind {
            MobKind::Chicken => Loot::Chicken,
            MobKind::Pig => Loot::Pig { saddled: false },
            MobKind::Cow | MobKind::MushroomCow => Loot::Cow,
            MobKind::Wolf => Loot::None,
            MobKind::Horse => Loot::Horse,
            MobKind::Sheep => Loot::Sheep { sheared: false, color: 0 },
            MobKind::Zombie => Loot::Zombie,
            MobKind::ZombiePigman => Loot::Pigman,
            MobKind::Skeleton => Loot::Skeleton,
            MobKind::Creeper => Loot::Creeper,
            MobKind::Spider | MobKind::CaveSpider => Loot::Spider,
            MobKind::Ocelot => Loot::None,
            MobKind::Silverfish => Loot::Silverfish,
            MobKind::Witch => Loot::Witch,
            MobKind::Squid => Loot::Squid,
            MobKind::Slime => Loot::Slime { size: 1 },
            MobKind::MagmaCube => Loot::MagmaCube { size: 1 },
            MobKind::Ghast => Loot::Ghast,
            MobKind::Blaze => Loot::Blaze,
            MobKind::EnderDragon => Loot::EnderDragon,
            MobKind::Enderman => Loot::Enderman,
            MobKind::Villager => Loot::None,
            MobKind::IronGolem => Loot::IronGolem,
            MobKind::SnowGolem => Loot::SnowGolem,
            MobKind::Wither => Loot::Wither,
        };
        if kind == MobKind::Blaze {
            // BlazeEntity: xpDrop 10
            living.xp_drop = 10;
        }
        if kind == MobKind::Wither {
            // WitherEntity: xpDrop 50
            living.xp_drop = 50;
        }
        if monster && !matches!(kind, MobKind::Slime | MobKind::MagmaCube | MobKind::Ghast) {
            // MonsterEntity registers the attack damage (2); the zombie raises it to 3 and the follow range to 40
            living.attack_damage = Some(match kind {
                MobKind::Zombie => 3.0,
                MobKind::ZombiePigman => 5.0,
                MobKind::Enderman => 7.0,
                // BlazeEntity.initAttributes: 6
                MobKind::Blaze => 6.0,
                MobKind::Silverfish => 1.0,
                _ => 2.0,
            });
        }
        if matches!(kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Wither) {
            living.follow_base = 40.0;
        }
        // (ChickenEntity, GolemEntity and MagmaCubeEntity.takeFallDamage do nothing)
        living.fall_damage = !matches!(kind, MobKind::Chicken | MobKind::IronGolem | MobKind::SnowGolem | MobKind::MagmaCube | MobKind::Ghast | MobKind::Blaze | MobKind::Wither);
        // AnimalEntity.canDespawn() is false (a horse is an AnimalEntity too), so are a villager's and a golem's
        living.can_despawn = !matches!(kind, MobKind::Chicken | MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::MushroomCow | MobKind::Horse | MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem);
        if kind == MobKind::Horse {
            living.horse = Some(crate::entity::HorseState::default());
            living.ambient_interval = 400;
        }
        if kind == MobKind::Villager {
            living.is_villager = true;
        }
        if kind == MobKind::Witch {
            living.is_witch = true;
        }
        if kind == MobKind::Ocelot {
            // OcelotEntity.takeFallDamage does nothing; takeDamage stops the sitting
            living.is_ocelot = true;
            living.fall_damage = false;
        }
        if kind == MobKind::Wolf {
            // WolfEntity: getEyeHeight() = height * 0.8F; takeDamage resets the sit goal and halves foreign damage
            living.eye_factor = 0.8f32;
            living.is_wolf = true;
            living.can_despawn = false;
        }
        let mut lay_egg_cooldown = 0;
        if kind == MobKind::Chicken {
            lay_egg_cooldown = living.random.next_int_bounded(6000) + 6000;
        }
        let mut slime = crate::entity::SlimeState::default();
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            // SlimeEntity(): size 1 << nextInt(3), eyeHeight 0, jumpTimer nextInt(20) + 10, setSize(size)
            let size = 1 << living.random.next_int_bounded(3);
            base.eye_height = 0.0;
            slime.jump_timer = living.random.next_int_bounded(20) + 10;
            slime.size = size;
            base.set_size(0.6f32 * size as f32, 0.6f32 * size as f32);
            living.max_health = (size * size) as f32;
            living.health = living.max_health;
            living.xp_drop = size;
            living.loot = Loot::Slime { size };
            Self::slime_sounds(&mut living, size);
            if kind == MobKind::MagmaCube {
                slime.magma = true;
                living.magma_jump_size = size;
                living.armor = size * 3;
                living.loot = Loot::MagmaCube { size };
            }
        }
        let mut squid = crate::entity::SquidState::default();
        if kind == MobKind::Squid {
            // SquidEntity(): tentacleSpeed = 1.0F / (nextFloat() + 1.0F) * 0.2F
            squid.tentacle_speed = 1.0f32 / (living.random.next_float() + 1.0f32) * 0.2f32;
        }
        let mut nav = Navigation::new();
        nav.can_float = !matches!(kind, MobKind::Chicken) && !monster;
        nav.can_open_doors = matches!(kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Villager);
        nav.can_swim = true;
        let melee = |target_type: Option<TargetKind>, speed: f64, pause_when_idle: bool| Goal::MeleeAttack {
            target_type,
            speed,
            pause_when_idle,
            attack_cooldown: 0,
            update_countdown: 0,
            path: None,
        };
        let wander = |speed| Goal::WanderAround { speed, target: (0.0, 0.0, 0.0) };
        let look_around = || Goal::LookAround { dx: 0.0, dz: 0.0, time: 0 };
        let goals: Vec<(i32, Goal)> = match kind {
            MobKind::Chicken => vec![
                (0, Goal::Swim),
                (1, Goal::EscapeDanger { speed: 1.4, target: (0.0, 0.0, 0.0) }),
                (2, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                (3, Goal::Tempt { delay: 0, speed: 1.0, item: 295, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }),
                (4, Goal::FollowParent { speed: 1.1, parent: None, delay: 0 }),
                (5, wander(1.0)),
                (6, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (7, look_around()),
            ],
            MobKind::Pig => vec![
                (0, Goal::Swim),
                (1, Goal::EscapeDanger { speed: 1.25, target: (0.0, 0.0, 0.0) }),
                (2, Goal::PlayerControl { speed: 0.0, moving: false, moving_ticks: 0, max_moving_ticks: 0 }),
                (3, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                (4, Goal::Tempt { delay: 0, speed: 1.2, item: 398, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }),
                (4, Goal::Tempt { delay: 0, speed: 1.2, item: 391, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }),
                (5, Goal::FollowParent { speed: 1.1, parent: None, delay: 0 }),
                (6, wander(1.0)),
                (7, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (8, look_around()),
            ],
            MobKind::Cow | MobKind::MushroomCow => vec![
                (0, Goal::Swim),
                (1, Goal::EscapeDanger { speed: 2.0, target: (0.0, 0.0, 0.0) }),
                (2, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                (3, Goal::Tempt { delay: 0, speed: 1.25, item: 296, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }),
                (4, Goal::FollowParent { speed: 1.25, parent: None, delay: 0 }),
                (5, wander(1.0)),
                (6, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (7, look_around()),
            ],
            MobKind::Sheep => vec![
                (0, Goal::Swim),
                (1, Goal::EscapeDanger { speed: 1.25, target: (0.0, 0.0, 0.0) }),
                (2, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                (3, Goal::Tempt { delay: 0, speed: 1.1, item: 296, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }),
                (4, Goal::FollowParent { speed: 1.1, parent: None, delay: 0 }),
                (5, Goal::EatGrass { timer: 0 }),
                (6, wander(1.0)),
                (7, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (8, look_around()),
            ],
            // WolfEntity: the sit goal is a field of the tameable entity, added second
            MobKind::Wolf => vec![
                (1, Goal::Swim),
                (2, Goal::Sit),
                (3, Goal::Pounce { speed: 0.4f32, target: None }),
                (4, melee(None, 1.0, true)),
                (5, Goal::FollowOwner { speed: 1.0, min_distance: 10.0, max_distance: 2.0, owner: None, update_timer: 0, in_water: false }),
                (6, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                (7, wander(1.0)),
                (8, Goal::WolfBeg { distance: 8.0, player: None, timer: 0 }),
                (9, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (9, look_around()),
            ],
            MobKind::Horse => {
                let mut v = vec![
                    (0, Goal::Swim),
                    (1, Goal::EscapeDanger { speed: 1.2, target: (0.0, 0.0, 0.0) }),
                    (1, Goal::HorseBond { target: (0.0, 0.0, 0.0) }),
                    (2, Goal::AnimalBreed { speed: 1.0, mate: None, timer: 0 }),
                ];
                if self.backports.is(mc_backports::Feature::Tempt) {
                    // bp_tempt: modern's horses follow a golden carrot or apple (bp_ext::tempt)
                    for item in crate::bp_ext::tempt::HORSE_ITEMS {
                        v.push((crate::bp_ext::tempt::HORSE_PRIORITY, Goal::Tempt { delay: 0, speed: crate::bp_ext::tempt::HORSE_SPEED, item, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: false, look: (0.0, 0.0) }));
                    }
                }
                v.extend([
                (4, Goal::FollowParent { speed: 1.0, parent: None, delay: 0 }),
                (6, wander(0.7)),
                (7, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (8, look_around()),
                ]);
                v
            }
            // the spider uses the old AI: no goals
            MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Squid | MobKind::Slime | MobKind::MagmaCube | MobKind::Enderman | MobKind::Ghast | MobKind::Blaze | MobKind::EnderDragon => Vec::new(),
            MobKind::Witch => vec![
                (1, Goal::Swim),
                (2, Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: 1.0, seen_target_ticks: 0, min_cooldown: 60, max_cooldown: 60, attack_range: 10.0 }),
                (2, wander(1.0)),
                (3, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (3, look_around()),
            ],
            // OcelotEntity: the sit goal is a field of the tameable entity, added second
            MobKind::Ocelot => vec![
                (1, Goal::Swim),
                (2, Goal::Sit),
                (3, Goal::Tempt { delay: 0, speed: 0.6, item: 349, player: None, target: (0.0, 0.0, 0.0), active: false, in_water: false, scared: true, look: (0.0, 0.0) }),
                (4, Goal::FleeZombie { class: crate::entity::FleeClass::Player, range: 16.0, slow: 0.8, fast: 1.33, target: None, path: None }),
                (5, Goal::FollowOwner { speed: 1.0, min_distance: 10.0, max_distance: 5.0, owner: None, update_timer: 0, in_water: false }),
                (6, Goal::OcelotSitOnBlock { speed: 1.33, timer: 0, sitting_timer: 0, max_stay_time: 0, target: (0, 0, 0) }),
                (7, Goal::Pounce { speed: 0.3f32, target: None }),
                (8, Goal::CatAttack { target: None, cooldown: 0 }),
                (9, Goal::AnimalBreed { speed: 0.8, mate: None, timer: 0 }),
                (10, wander(0.8)),
                (11, Goal::LookAtPlayer { range: 10.0, target: None, look_time: 0 }),
            ],
            MobKind::IronGolem => vec![
                (1, melee(None, 1.0, true)),
                (2, Goal::MoveTowardsTarget { speed: 0.9, max_distance: 32.0, target: None, pos: (0.0, 0.0, 0.0) }),
                (3, Goal::WanderThroughVillageAtNight { speed: 0.6, friendly: true, path: None, next_door: None, visited: Vec::new() }),
                (4, Goal::WanderThroughVillage { speed: 1.0, target: (0.0, 0.0, 0.0) }),
                (5, Goal::IronGolemLook { villager: None, countdown: 0 }),
                (6, wander(0.6)),
                (7, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (8, look_around()),
            ],
            MobKind::SnowGolem => vec![
                (1, Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: 1.25, seen_target_ticks: 0, min_cooldown: 20, max_cooldown: 20, attack_range: 10.0 }),
                (2, wander(1.0)),
                (3, Goal::LookAtPlayer { range: 6.0, target: None, look_time: 0 }),
                (4, look_around()),
            ],
            // WitherEntity: swim, the ranged attack (speed 1.0, a skull every 40 ticks within 20), wander, look at players, look around
            MobKind::Wither => vec![
                (0, Goal::Swim),
                (2, Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: 1.0, seen_target_ticks: 0, min_cooldown: 40, max_cooldown: 40, attack_range: 20.0 }),
                (5, wander(1.0)),
                (6, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (7, look_around()),
            ],
            MobKind::Villager => vec![
                (0, Goal::Swim),
                (1, Goal::FleeZombie { class: crate::entity::FleeClass::Zombie, range: 8.0, slow: 0.6, fast: 0.6, target: None, path: None }),
                (1, Goal::StopFollowingCustomer),
                (1, Goal::LookAtEntity { class: crate::entity::LookClass::Customer, range: 8.0, chance: 0.02, controls: 2, target: None, look_time: 0 }),
                (2, Goal::StayIndoors { door: None, x: -1, y: -1 }),
                (3, Goal::RestrictOpenDoor { door: None }),
                (4, Goal::LongDoorInteract { should_close: true, ticks_left: 0, door: (0, 0, 0), should_stop: false, offset_x: 0.0, offset_z: 0.0 }),
                (5, Goal::WanderThroughVillage { speed: 0.6, target: (0.0, 0.0, 0.0) }),
                (6, Goal::VillagerMating { mate: None, village: None, breed_timer: 0 }),
                (7, Goal::FollowGolem { golem: None, golem_looking_ticks: 0, following: false }),
                (8, Goal::FormCaravan { speed: 0.32, target: None, countdown: 0 }),
                (9, Goal::LookAtEntity { class: crate::entity::LookClass::Player, range: 3.0, chance: 1.0, controls: 3, target: None, look_time: 0 }),
                (9, Goal::LookAtEntity { class: crate::entity::LookClass::Villager, range: 5.0, chance: 0.02, controls: 3, target: None, look_time: 0 }),
                (9, wander(0.6)),
                (10, Goal::LookAtEntity { class: crate::entity::LookClass::Mob, range: 8.0, chance: 0.02, controls: 2, target: None, look_time: 0 }),
            ],
            // the pigman has no goals in use: its AI is the old one (`aiEnabled()` is false)
            MobKind::ZombiePigman => Vec::new(),
            // (its target goals - revenge, players, villagers - never start without players or attackers)
            MobKind::Zombie => vec![
                (0, Goal::Swim),
                (1, Goal::BreakDoor { door: (0, 0, 0), should_stop: false, offset_x: 0.0, offset_z: 0.0, break_progress: 0, previous_break_progress: -1 }),
                (2, melee(Some(TargetKind::Player), 1.0, false)),
                (3, melee(Some(TargetKind::Villager), 1.0, true)),
                (4, Goal::WanderThroughVillage { speed: 1.0, target: (0.0, 0.0, 0.0) }),
                (5, Goal::WanderThroughVillageAtNight { speed: 1.0, friendly: false, path: None, next_door: None, visited: Vec::new() }),
                (6, wander(1.0)),
                (7, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (7, look_around()),
            ],
            // the constructor's updateAttackType (nothing in hand) appends the melee attack goal last; a bow given
            // with `mob_set_equipment` swaps it for the projectile attack goal
            MobKind::Skeleton => vec![
                (1, Goal::Swim),
                (2, Goal::AvoidSunlight),
                (3, Goal::EscapeSunlight { target: (0.0, 0.0, 0.0) }),
                (5, wander(1.0)),
                (6, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (6, look_around()),
                (4, melee(Some(TargetKind::Player), 1.2, false)),
            ],
            MobKind::Creeper => vec![
                (1, Goal::Swim),
                (2, Goal::CreeperIgnite { target: None }),
                (3, Goal::FleeZombie { class: crate::entity::FleeClass::Ocelot, range: 6.0, slow: 1.0, fast: 1.2, target: None, path: None }),
                (4, melee(None, 1.0, false)),
                (5, wander(0.8)),
                (6, Goal::LookAtPlayer { range: 8.0, target: None, look_time: 0 }),
                (6, look_around()),
            ],
        };
        // the target goals (`TargetSelector`): zombie revenge (calling the others), players, villagers; skeleton revenge and
        // players; creeper players and revenge
        let revenge = |call_others| TargetGoal::Revenge { call_others, last_attacked_time: 0, time_without_visibility: 0 };
        let active = |kind, check_visibility| TargetGoal::ActiveTarget { kind, chance: 0, check_visibility, target: None, time_without_visibility: 0 };
        let targets: Vec<(i32, TargetGoal)> = match kind {
            MobKind::Zombie => vec![(1, revenge(true)), (2, active(TargetKind::Player, true)), (2, active(TargetKind::Villager, false))],
            MobKind::Skeleton => vec![(1, revenge(false)), (2, active(TargetKind::Player, true))],
            MobKind::Creeper => vec![(1, active(TargetKind::Player, true)), (2, revenge(false))],
            MobKind::Witch => vec![(1, revenge(false)), (2, active(TargetKind::Player, true))],
            MobKind::Ocelot => vec![(1, TargetGoal::UntamedActiveTarget { kind: TargetKind::Chicken, chance: 750, check_visibility: false, target: None, time_without_visibility: 0 })],
            MobKind::IronGolem => vec![
                (1, TargetGoal::TrackIronGolem { target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 }),
                (2, revenge(false)),
                (3, TargetGoal::ActiveMonster { check_visibility: false, check_can_navigate: true, target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 }),
            ],
            MobKind::SnowGolem => vec![(1, TargetGoal::ActiveMonster { check_visibility: true, check_can_navigate: false, target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 })],
            MobKind::Wither => vec![(1, revenge(false)), (2, TargetGoal::ActiveNonUndead { target: None, time_without_visibility: 0 })],
            MobKind::Wolf => vec![
                (1, TargetGoal::AttackWithOwner { last_time: 0, target: None, time_without_visibility: 0 }),
                (2, TargetGoal::OwnerHurt { last_time: 0, target: None, time_without_visibility: 0 }),
                (3, revenge(true)),
                (4, TargetGoal::UntamedActiveTarget { kind: TargetKind::Sheep, chance: 200, check_visibility: false, target: None, time_without_visibility: 0 }),
            ],
            _ => Vec::new(),
        };
        base.set_position(x, y, z);
        PathMob {
            kind,
            base,
            living,
            mob: MobBase::default(),
            nav: nav.into(),
            mv: MoveControl::default(),
            look: LookControl::default(),
            goals: GoalSelector { goals, active: Vec::new(), ticks: 0 }.into(),
            targets: TargetSelector { goals: targets, active: Vec::new(), ticks: 0 }.into(),
            flap_progress: 0.0,
            flap_speed: 0.0,
            last_flap_speed: 0.0,
            last_flap_progress: 0.0,
            flapping: 1.0,
            lay_egg_cooldown,
            age: 0,
            in_love: 0,
            breeding_ticks: 0,
            eat_grass_timer: 0,
            old_path: None,
            fast_movement_cooldown: 0,
            squid,
            slime,
            ender: crate::entity::EnderState::default(),
            pigman: crate::entity::PigmanState::default(),
            ghast: crate::entity::GhastState::default(),
            blaze: crate::entity::BlazeState::default(),
            skeleton_type: 0,
            creeper_powered: false,
            creeper_fuse_time: 30,
            creeper_radius: 3,
            zombie_baby: false,
            zombie_villager: false,
            zombie_conversion: -1,
            tame: crate::entity::TameState::default(),
            vil: crate::village::VillagerState::default(),
            silverfish_delay: 0,
            witch: crate::entity::WitchState::default(),
            dmd: None,
        }
    }

    /// `MobEntity.setEquipment(slot, item)`; a skeleton's held item (`SkeletonEntity.setEquipment`) then runs
    /// `updateAttackType`: the melee and projectile attack goals are removed and the one for the item in hand (a bow:
    /// `ProjectileAttackGoal(this, 1.0, 20, 60, 15.0F)`, else `MeleeAttackGoal(this, PlayerEntity.class, 1.2, false)`)
    /// is added at priority 4, last in the list.
    pub fn mob_set_equipment(m: &mut PathMob, slot: usize, item: Option<crate::item::ItemStack>) {
        m.living.equipment[slot] = item;
        if m.kind == MobKind::Skeleton && slot == 0 {
            Self::skeleton_update_attack_type(&mut m.goals, &mut m.nav, m.living.equipment[0].as_ref());
        }
    }

    /// `SkeletonEntity.updateAttackType`: `removeGoal(melee)` and `removeGoal(range)` (every entry of the goal; an active one
    /// is stopped first, in list order: the melee goal clears the path, the projectile goal its target and timers), then
    /// `addGoal(4, ...)` for the item in hand. The active list keeps its order, its indices follow the removals.
    pub fn skeleton_update_attack_type(g: &mut crate::entity::GoalSelector, nav: &mut Navigation, hand: Option<&crate::item::ItemStack>) {
        let mut removed = Vec::new();
        for i in 0..g.goals.len() {
            if matches!(g.goals[i].1, Goal::MeleeAttack { .. } | Goal::ProjectileAttack { .. }) {
                removed.push(i);
            }
        }
        for &i in &removed {
            if g.active.contains(&i) {
                match &mut g.goals[i].1 {
                    Goal::MeleeAttack { .. } => nav.path = None,
                    Goal::ProjectileAttack { target, ticks_until_next_attack, seen_target_ticks, .. } => {
                        *target = None;
                        *seen_target_ticks = 0;
                        *ticks_until_next_attack = -1;
                    }
                    _ => unreachable!(),
                }
                g.active.retain(|&a| a != i);
            }
        }
        for a in g.active.iter_mut() {
            *a -= removed.iter().filter(|&&r| r < *a).count();
        }
        let mut idx = 0;
        g.goals.retain(|_| {
            let keep = !removed.contains(&idx);
            idx += 1;
            keep
        });
        if hand.is_some_and(|s| s.id == 261) {
            g.goals.push((4, Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: 1.0, seen_target_ticks: 0, min_cooldown: 20, max_cooldown: 60, attack_range: 15.0 }));
        } else {
            g.goals.push((4, Goal::MeleeAttack { target_type: Some(TargetKind::Player), speed: 1.2, pause_when_idle: false, attack_cooldown: 0, update_countdown: 0, path: None }));
        }
    }

    /// `NaturalSpawner.populateChunk`'s spawn of one animal: constructed, placed with the yaw, added to the world, then
    /// `initialize` (`MobEntity`: a follow-range bonus from the mob's own Random; a sheep's colour was drawn already).
    pub fn population_spawn(&mut self, name: &str, x: f64, y: f64, z: f64, yaw: f32, sheep_color: i32) {
        if !self.populate_entities {
            return;
        }
        let kind = match name {
            "Sheep" => MobKind::Sheep,
            "Pig" => MobKind::Pig,
            "Chicken" => MobKind::Chicken,
            "Cow" => MobKind::Cow,
            "MushroomCow" => MobKind::MushroomCow,
            "Wolf" => MobKind::Wolf,
            "EntityHorse" => MobKind::Horse,
            // vanilla constructs whatever class a list holds; our lists only carry animals (config validation, `creature_entries_in`),
            // so any other name is a stale config: skip it rather than take the server down
            _ => return,
        };
        let mut m = self.new_animal(kind, x, y, z);
        Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        if kind == MobKind::Horse {
            // addEntity, then initialize (the group's data shared)
            let id = self.add_entity_id(crate::entity::Entity::PathMob(Box::new(m))).expect("the horse was added");
            self.initialize_horse(id);
            return;
        }
        if kind == MobKind::Sheep {
            m.living.loot = Loot::Sheep { sheared: false, color: sheep_color };
        }
        // initialize(): followRange.addModifier("Random spawn bonus", nextGaussian * 0.05, operation 1)
        let g = m.living.random.next_gaussian();
        let amount = g * 0.05;
        m.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount, operation: 1, id: (0, 0) });
        self.add_entity(crate::entity::Entity::PathMob(Box::new(m)));
    }

    /// `new ChickenEntity(world)` at a position.
    pub fn new_chicken(&mut self, x: f64, y: f64, z: f64) -> PathMob {
        self.new_animal(MobKind::Chicken, x, y, z)
    }

    /// An animal's tick (`LivingEntity.tick` with the kind's `mobTick`).
    pub(super) fn animal_tick(&mut self, c: &mut PathMob) {
        // (VOX: a villager lying in its bed stays exactly where the sleep goal put it: the gravity, the buoyancy and the pushes of the tick's move leave no trace)
        let pinned = c.vox_asleep().then_some((c.base.x, c.base.y, c.base.z));
        self.animal_tick_inner(c);
        if let Some((x, y, z)) = pinned {
            if c.vox_asleep() {
                c.base.set_position(x, y, z);
                (c.base.velocity_x, c.base.velocity_y, c.base.velocity_z) = (0.0, 0.0, 0.0);
                c.base.velocity_dirty = false;
            }
        }
        if let Some(to) = c.base.pending_dimension.take() {
            // Entity.changeDimension(1) from the end portal block it touched in its move (any kind: the monsters, golems, squids,
            // ghasts and slimes return early from the tick): the mob as it is now goes over
            let mut old = c.clone();
            if let Some((b, l)) = self.end_portal_snapshot.take() {
                (old.base, old.living) = (b, l);
            }
            old.base.dimension = to;
            old.base.pending_dimension = None;
            self.push_transfer(Entity::PathMob(Box::new(old)), to);
            c.base.removed = true;
        }
    }

    fn animal_tick_inner(&mut self, c: &mut PathMob) {
        let slime_was_on_ground = c.base.on_ground;
        if matches!(c.kind, MobKind::Slime | MobKind::MagmaCube) {
            Self::slime_stretch_pre(&mut c.slime);
        }
        if c.kind == MobKind::Silverfish {
            // SilverfishEntity.tick: bodyYaw = yaw before the tick
            c.living.body_yaw = c.base.yaw;
        }
        if let Some(h) = c.living.horse.as_mut() {
            h.ridden = c.base.rider.is_some();
        }
        if !self.portal_resume {
            if c.kind == MobKind::Zombie {
                // ZombieEntity.tick: a converting zombie counts down (before Entity.tick)
                self.zombie_tick_conversion(c);
            }
            // SlimeEntity.tick: peaceful removes it, and the ground contact before the tick decides the landing
            if matches!(c.kind, MobKind::Slime | MobKind::MagmaCube) && self.difficulty == 0 && c.slime.size > 0 {
                c.base.removed = true;
            }
            if let Some(mut fuse) = c.living.creeper_fuse {
                // CreeperEntity.tick: the fuse follows the direction the ignite goal set (the hiss at the start)
                if c.living.is_alive(&c.base) {
                    // CreeperEntity.tick: `lastFuse = fuse` first
                    c.living.creeper_last_fuse = fuse;
                    let dir = c.living.creeper_dir;
                    if dir > 0 && fuse == 0 {
                        self.living_sound(&c.base, "random.fuse", 1.0f32, 0.5f32);
                    }
                    fuse += dir;
                    if fuse < 0 {
                        fuse = 0;
                    }
                    if fuse >= c.creeper_fuse_time {
                        fuse = c.creeper_fuse_time;
                        let griefing = self.mob_griefing;
                        let radius = if c.creeper_powered { c.creeper_radius * 2 } else { c.creeper_radius };
                        let (x, y, z, id) = (c.base.x, c.base.y, c.base.z, c.base.id);
                        // Dynamic Mob Difficulty: a high-level target's creeper blows a little harder (vanilla's power when off)
                        let power = crate::world::dmd::blast_power(radius, c.dmd.map_or(0.0, |s| s.blast_bonus));
                        // VOX-THREATS hook 4: a siege's sapper blows its planned, recorded breach; any other creeper is vanilla
                        if !(self.vox.is_some() && self.vox_sapper_blast_by(id, x, y, z)) {
                            self.explosion_drop_all_next = self.backports.is(mc_backports::Feature::ExplosionDrops);
                            // VOX-GUARD-DEFEND-2 hook 2: a creeper blowing in a village with a guard near records the blocks it destroys (the masons rebuild them)
                            let recording = griefing && self.vox.is_some() && self.vox_menace_blast_begin(x, y, z);
                            self.explode_ext(Some(id), x, y, z, power, griefing);
                            if recording {
                                self.vox_menace_blast_end();
                            }
                        }
                        c.base.removed = true;
                    }
                    c.living.creeper_fuse = Some(fuse);
                }
            }
            if c.kind == MobKind::ZombiePigman {
                self.pigman_tick_pre(c);
            }
        }
        let breath_before = c.living.breath;
        c.living.view_attack_target = c.mob.attack_target;
        c.living.view_walk_target = c.mob.walk_target;
        // (VOX: a villager lying in its bed does not suffocate, as a sleeping player does not: its eyes are in the ceiling of a 2-high room)
        let vox_sleeping = c.kind == MobKind::Villager && c.vil.vox.as_deref().is_some_and(|v| v.flags & crate::vox_ext::types::flag::SLEEPING_NOW != 0);
        c.living.sleeping = vox_sleeping;
        // (VOX: a sleeper is pinned in its bed: the flow of water does not push it, and it pushes nobody)
        let push_off = self.liquid_push_off;
        self.liquid_push_off = push_off || vox_sleeping;
        self.living_base_tick(&mut c.base, &mut c.living, None);
        self.liquid_push_off = push_off;
        c.living.sleeping = false;
        if c.kind == MobKind::Villager {
            c.living.pushes = !vox_sleeping;
        }
        // AnimalEntity.takeDamage in the base tick (fire, lava, void, a wall, drowning, poison) or from outside the tick: the reset
        // is made before the AI sees the love timer
        Self::animal_fall_reset(c.kind, &mut c.living, &mut c.in_love, &mut c.fast_movement_cooldown, &mut c.mob);
        self.portal_resume = false;
        if let Some(to) = c.base.pending_dimension.take() {
            // Entity.changeDimension(to): `dimension` is the destination at once; the entity leaves this world (removed). The
            // rest of its tick would run in the destination (and be thrown away with the old object): it is not run.
            let mut old = c.clone();
            old.base.dimension = to;
            self.push_transfer(Entity::PathMob(Box::new(old)), to);
            c.base.removed = true;
            return;
        }
        // MobEntity.baseTick: the ambient sound (its pitch is drawn only if there is one: a creeper has none)
        // (VOX, playtest 1115 V6: a villager asleep in its bed makes no idle sound; the draw and the delay run as ever)
        self.mob_ambient_tick(c, vox_sleeping);
        if c.living.water_mob {
            // WaterMobEntity.baseTick: out of water the air runs down from the value before the tick
            if c.living.is_alive(&c.base) && !self.squid_is_in_water(&mut c.base) {
                c.living.breath = breath_before - 1;
                if c.living.breath == -20 {
                    c.living.breath = 0;
                    Self::living_take_damage(self, &mut c.base, &mut c.living, 2.0, true, true, None);
                }
            } else {
                c.living.breath = 300;
            }
        }
        Self::living_stuck_arrows_tick(&mut c.living);
        let zombie = matches!(c.kind, MobKind::Zombie | MobKind::ZombiePigman);
        self.living_sync_equipment(&c.base, &mut c.living, zombie);
        let kind = c.kind;
        match kind {
            MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton => self.zombie_mob_tick_head(&mut c.base, &mut c.living, true),
            // BlazeEntity.mobTick, then MonsterEntity.mobTick's head (getBrightness is 1.0F)
            MobKind::Blaze => {
                self.blaze_mob_tick_pre(c);
                self.zombie_mob_tick_head_ex(&mut c.base, &mut c.living, false, true);
            }
            MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish => self.zombie_mob_tick_head(&mut c.base, &mut c.living, false),
            // WitherEntity.mobTick before super.mobTick (the climb, the yaw), then MonsterEntity.mobTick's head
            MobKind::Wither => {
                self.wither_mob_tick_pre(c);
                self.zombie_mob_tick_head(&mut c.base, &mut c.living, false);
            }
            // WitchEntity.mobTick, then MonsterEntity.mobTick
            MobKind::Witch => {
                self.witch_mob_tick(c);
                self.zombie_mob_tick_head(&mut c.base, &mut c.living, false);
            }
            MobKind::Enderman => {
                // EndermanEntity.mobTick, then MonsterEntity.mobTick
                self.enderman_mob_tick(&mut c.base, &mut c.living, &mut c.mob, &mut c.ender);
                self.zombie_mob_tick_head(&mut c.base, &mut c.living, false);
            }
            _ => {}
        }
        if kind == MobKind::Zombie {
            // ZombieEntity.canDespawn: not while converting
            c.living.can_despawn = c.zombie_conversion < 0;
        }
        if matches!(kind, MobKind::Wolf | MobKind::Ocelot) {
            // WolfEntity / OcelotEntity.canDespawn: untamed and older than 2400 ticks
            c.living.can_despawn = !c.tame.tamed && c.base.ticks > 2400;
        }
        if kind == MobKind::Horse {
            // HorseBaseEntity.mobTick's first draw, and isDead() (movement blocked) while eating hay or rearing
            Self::horse_mob_tick_pre(&mut c.living);
            c.living.movement_blocked = c.living.horse.as_ref().expect("a horse").movement_blocked();
        }
        if kind == MobKind::EnderDragon {
            // EnderDragonEntity.mobTick replaces LivingEntity's whole update
            self.dragon_mob_tick(c);
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            return;
        }
        if c.dmd.is_none() {
            c.dmd = self.dmd_state_for(c.kind, c.skeleton_type);
        }
        let PathMob { base, living, mob, nav, mv, look, goals, targets, age, in_love, eat_grass_timer, old_path, fast_movement_cooldown, squid, slime, ender, pigman, ghast, blaze, tame, vil, silverfish_delay, witch, dmd, .. } = c;
        let witch_aggressive = &witch.aggressive;
        // DORMANT-MOBS: the crowd count of the last push scan goes in, this tick's comes out (an iron golem's push draws a Random: never capped)
        self.push_ctx = (kind != MobKind::IronGolem && (self.mob_perf.push_cap || self.mob_perf.dormant)).then_some(super::dormant::PushCtx { cap: self.mob_perf.push_cap, crowd: mob.crowd, scanned: false });
        self.living_mob_tick(base, living, |w, e, l| {
          (|| {
            if l.water_mob {
                // SquidEntity.aiTick (ending with checkDespawn), then headYaw = yaw
                Self::squid_ai_tick(l, squid);
                w.check_despawn(e, l);
                l.head_yaw = e.yaw;
                return;
            }
            if !l.ai_enabled {
                // LivingEntity.mobTick's old AI: aiTick(), then headYaw = yaw
                if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
                    w.slime_ai_tick(e, l, mob, slime);
                } else if kind == MobKind::Ghast {
                    w.ghast_ai_tick(e, l, ghast);
                } else {
                    let hunter = w.hunt_begin(e, l, kind);
                    w.old_ai_tick(e, l, mob, kind, ender, pigman, silverfish_delay, blaze, old_path, fast_movement_cooldown, dmd);
                    if hunter {
                        w.hunt_end();
                    }
                    if kind == MobKind::Silverfish {
                        w.silverfish_ai_tick_post(e, l, mob, silverfish_delay, old_path);
                    }
                }
                l.head_yaw = e.yaw;
                return;
            }
            if kind == MobKind::Sheep {
                // SheepEntity.serverTickAi: the eat-grass goal's timer first
                *eat_grass_timer = goals.goals.iter().find_map(|(_, g)| match g {
                    Goal::EatGrass { timer } => Some(*timer),
                    _ => None,
                }).expect("a sheep eats grass");
            }
            let mut ax = AnimalCtx { kind, age: *age, in_love: *in_love, attack_target: None, safe_fall: 3, tame: std::mem::take(tame), vil: std::mem::take(vil), witch_aggressive: *witch_aggressive, dmd: if dmd.is_some() { dmd.take() } else { None }, hunter: false, hunt_cd: std::cell::Cell::new(mob.hunt_cd) };
            if kind == MobKind::Wither {
                w.wither_server_tick_ai(e, l, mob, nav, mv, look, goals, targets, &mut ax);
            } else {
                // DEEP-HUNT: a hunter's searches in this tick reach further and stop at a budget
                ax.hunter = w.hunt_begin(e, l, kind);
                // VOX-COMBAT (item 20): a guard's long detection range is its path range too: its searches stop at a node budget
                let guard_budget = !ax.hunter && kind == MobKind::Villager && w.vox.is_some() && l.follow_range() > super::vox::combat::BUDGET_ABOVE;
                if guard_budget {
                    w.path_budget = super::vox::combat::GUARD_PATH_BUDGET;
                }
                w.animal_server_tick_ai(e, l, mob, nav, mv, look, goals, targets, &mut ax);
                if guard_budget {
                    w.path_budget = 0;
                }
                if ax.hunter {
                    w.hunt_end();
                    mob.hunt_cd = ax.hunt_cd.get();
                }
            }
            *age = ax.age;
            *in_love = ax.in_love;
            *tame = ax.tame;
            *vil = ax.vil;
            if ax.dmd.is_some() {
                *dmd = ax.dmd;
            }
          })();
            // the targets a zombie's `takeDamage` reads (a fall in the move that follows), as the AI left them
            l.view_attack_target = mob.attack_target;
            l.view_walk_target = mob.walk_target;
        });
        if let Some(ctx) = self.push_ctx.take() {
            if ctx.scanned {
                mob.crowd = ctx.crowd;
            }
        }
        Self::animal_fall_reset(kind, living, in_love, fast_movement_cooldown, mob);
        if kind == MobKind::Wither {
            // WitherEntity.mobTick after super.mobTick
            self.wither_mob_tick_post(c);
        }
        if c.living.pickup_loot {
            self.mob_loot_pickup(c);
        }
        if let Some(t) = c.living.push_attack_target.take() {
            // IronGolemEntity.pushAway: setAttackTarget(the monster)
            c.mob.attack_target = Some(t);
        }
        if kind == MobKind::IronGolem || kind == MobKind::SnowGolem {
            if kind == MobKind::IronGolem {
                self.iron_golem_mob_tick(c);
            } else {
                self.snow_golem_mob_tick(c);
            }
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            return;
        }
        if kind == MobKind::Squid {
            self.squid_mob_tick(&mut c.base, &mut c.living, &mut c.squid);
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            return;
        }
        if kind == MobKind::Ghast {
            // (a MobEntity, not a MonsterEntity: peaceful is handled in aiTick)
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            return;
        }
        if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            let (b, l, s) = (&mut c.base, &mut c.living, &mut c.slime);
            self.slime_landing(b, l, s, slime_was_on_ground);
            return;
        }
        if matches!(kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Enderman | MobKind::Blaze | MobKind::Wither) {
            self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
            self.path_mob_update_leash_status(c);
            // MonsterEntity.tick: peaceful removes monsters
            if self.difficulty == 0 {
                c.base.removed = true;
            }
            if matches!(kind, MobKind::Spider | MobKind::CaveSpider) {
                // SpiderEntity.tick: setClimbingWall(collidingHorizontally)
                c.living.climbing_wall = c.base.colliding_horizontally;
            }
            return;
        }
        // PassiveEntity.mobTick: the age counts towards 0; AnimalEntity.mobTick: love (its hearts' draws every 10 ticks)
        if c.age != 0 {
            let a = if c.age < 0 { c.age + 1 } else { c.age - 1 };
            let PathMob { base, living, age, .. } = &mut *c;
            self.set_breeding_age(base, living, kind, age, a);
        }
        if c.age != 0 {
            c.in_love = 0;
        }
        if c.in_love > 0 {
            c.in_love -= 1;
            if c.in_love % 10 == 0 {
                let r = &c.living.random;
                r.next_gaussian();
                r.next_gaussian();
                r.next_gaussian();
                r.next_float();
                r.next_float();
                r.next_float();
            }
        } else {
            c.breeding_ticks = 0;
        }
        if c.kind == MobKind::Horse {
            let age = c.age;
            let PathMob { base, living, .. } = &mut *c;
            self.horse_mob_tick_post(base, living, age);
        }
        if c.kind == MobKind::Wolf {
            // WolfEntity.mobTick: a wet wolf on the ground starts shaking (hasPath() is the old AI's path: none)
            if c.tame.wet && !c.tame.shaking && c.base.on_ground {
                c.tame.shaking = true;
                c.tame.shake_progress = 0.0;
                c.tame.last_shake_progress = 0.0;
                self.entity_notify(EntityEvent::Status { entity: c.base.network_id, status: 8 });
            }
        }
        if c.kind == MobKind::Chicken {
            // ChickenEntity.mobTick
            c.last_flap_progress = c.flap_progress;
            c.last_flap_speed = c.flap_speed;
            c.flap_speed = (c.flap_speed as f64 + (if c.base.on_ground { -1 } else { 4 }) as f64 * 0.3) as f32;
            if c.flap_speed < 0.0 {
                c.flap_speed = 0.0;
            }
            if c.flap_speed > 1.0 {
                c.flap_speed = 1.0;
            }
            if !c.base.on_ground && c.flapping < 1.0 {
                c.flapping = 1.0;
            }
            c.flapping = (c.flapping as f64 * 0.9) as f32;
            if !c.base.on_ground && c.base.velocity_y < 0.0 {
                c.base.velocity_y *= 0.6;
            }
            c.flap_progress += c.flapping * 2.0f32;
            // !isBaby() && --layEggCooldown <= 0: the plop, an egg (dropItem(EGG.id, 1): offset 0), the next wait
            if c.age >= 0 {
                c.lay_egg_cooldown -= 1;
                if c.lay_egg_cooldown <= 0 {
                    let pitch = (c.living.random.next_float() - c.living.random.next_float()) * 0.2f32 + 1.0f32;
                    self.living_sound(&c.base, "mob.chicken.plop", 1.0f32, pitch);
                    self.entity_drop_stack(&c.base, crate::item::ItemStack::new(344, 1, 0), 0.0);
                    c.lay_egg_cooldown = c.living.random.next_int_bounded(6000) + 6000;
                }
            }
        }
        self.living_tick_rest(&mut c.base, &mut c.living, Some(&mut c.mob));
        self.path_mob_update_leash_status(c);
        if c.kind == MobKind::Wolf {
            self.wolf_tick_tail(&mut c.base, &mut c.living, &mut c.tame);
        }
        if c.kind == MobKind::Horse {
            Self::horse_tick_tail(&mut c.living, false);
        }
    }

    /// `die` -> `dropItems(hitByPlayer, looting)` of the kind (burning: cooked meat).
    pub(super) fn living_drops(&mut self, e: &EntityBase, l: &LivingBase, by_player: bool, looting: i32) {
        let r = &l.random;
        // (ST-6) a content pack's table for this mob's drops, instead of the 1.6.4 code below
        if let Some(h) = crate::loot::vanilla::entity_table_id(&l.loot).and_then(|id| self.loot_table(id)) {
            let ctx = Self::drop_context(e, l, by_player, looting);
            for d in h.mob_roll(Some(mc_content::loot::Stage::Drops), r, &ctx).0 {
                self.entity_drop_stack(e, d, 0.0);
            }
            return;
        }
        let burning = e.on_fire_timer > 0;
        let mut drops: Vec<crate::item::ItemStack> = Vec::new();
        match l.loot {
            Loot::None | Loot::EnderDragon | Loot::Silverfish => {}
            Loot::Witch => {
                // WitchEntity.dropItems: nextInt(3) + 1 rolls, each a count nextInt(3) and an item of the table
                const WITCH_LOOT: [i32; 8] = [348, 353, 331, 375, 374, 289, 280, 280];
                let rolls = r.next_int_bounded(3) + 1;
                for _ in 0..rolls {
                    let mut count = r.next_int_bounded(3);
                    let item = WITCH_LOOT[r.next_int_bounded(8) as usize];
                    if looting > 0 {
                        count += r.next_int_bounded(looting + 1);
                    }
                    for _ in 0..count {
                        drops.push(crate::item::ItemStack::new(item, 1, 0));
                    }
                }
            }
            Loot::Chicken => {
                let n = r.next_int_bounded(3) + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(288, 1, 0));
                }
                drops.push(crate::item::ItemStack::new(if burning { 366 } else { 365 }, 1, 0));
            }
            Loot::Pig { saddled } => {
                let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(if burning { 320 } else { 319 }, 1, 0));
                }
                if saddled {
                    drops.push(crate::item::ItemStack::new(329, 1, 0));
                }
            }
            Loot::Cow => {
                let n = r.next_int_bounded(3) + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(334, 1, 0));
                }
                let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(if burning { 364 } else { 363 }, 1, 0));
                }
            }
            Loot::Sheep { sheared, color } => {
                if !sheared {
                    drops.push(crate::item::ItemStack::new(35, 1, color));
                }
            }
            Loot::Zombie => {
                let mut n = r.next_int_bounded(3);
                if looting > 0 {
                    n += r.next_int_bounded(looting + 1);
                }
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(367, 1, 0));
                }
            }
            Loot::Pigman => {
                // ZombiePigmanEntity.dropItems: rotten flesh, then gold nuggets
                let n = r.next_int_bounded(2 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(367, 1, 0));
                }
                let n = r.next_int_bounded(2 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(371, 1, 0));
                }
            }
            Loot::Skeleton => {
                let n = r.next_int_bounded(3 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(262, 1, 0));
                }
                let n = r.next_int_bounded(3 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(352, 1, 0));
                }
            }
            Loot::Creeper => {
                let mut n = r.next_int_bounded(3);
                if looting > 0 {
                    n += r.next_int_bounded(looting + 1);
                }
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(289, 1, 0));
                }
            }
            Loot::Squid => {
                let n = r.next_int_bounded(3 + looting) + 1;
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(351, 1, 0));
                }
            }
            Loot::Spider => {
                let mut n = r.next_int_bounded(3);
                if looting > 0 {
                    n += r.next_int_bounded(looting + 1);
                }
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(287, 1, 0));
                }
                // SpiderEntity.dropItems: a player kill: a spider eye on 1 in 3, or the second roll nextInt(1 + looting) > 0
                if by_player && (r.next_int_bounded(3) == 0 || r.next_int_bounded(1 + looting) > 0) {
                    drops.push(crate::item::ItemStack::new(375, 1, 0));
                }
            }
            Loot::Slime { size: slime_size } => {
                // getDropItem: slimeballs for a size 1 slime, else 0 (no draw)
                if slime_size == 1 {
                    let mut n = r.next_int_bounded(3);
                    if looting > 0 {
                        n += r.next_int_bounded(looting + 1);
                    }
                    for _ in 0..n {
                        drops.push(crate::item::ItemStack::new(341, 1, 0));
                    }
                }
            }
            Loot::WitherSkeleton => {
                // SkeletonEntity.dropItems of type 1: nextInt(3 + looting) - 1 coal, then nextInt(3 + looting) bones
                let n = r.next_int_bounded(3 + looting) - 1;
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(263, 1, 0));
                }
                let n = r.next_int_bounded(3 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(352, 1, 0));
                }
            }
            Loot::Ghast => {
                // GhastEntity.dropItems: nextInt(2) + nextInt(1 + looting) ghast tears, nextInt(3) + nextInt(1 + looting) gunpowder
                let n = r.next_int_bounded(2) + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(370, 1, 0));
                }
                let n = r.next_int_bounded(3) + r.next_int_bounded(1 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(289, 1, 0));
                }
            }
            Loot::Blaze => {
                // BlazeEntity.dropItems: only when a player hit it: nextInt(2 + looting) blaze rods
                if by_player {
                    let n = r.next_int_bounded(2 + looting);
                    for _ in 0..n {
                        drops.push(crate::item::ItemStack::new(369, 1, 0));
                    }
                }
            }
            Loot::MagmaCube { size } => {
                // MagmaCubeEntity.dropItems: nextInt(4) - 2 (+ nextInt(looting + 1)) magma cream, only above size 1
                if size > 1 {
                    let mut n = r.next_int_bounded(4) - 2;
                    if looting > 0 {
                        n += r.next_int_bounded(looting + 1);
                    }
                    for _ in 0..n {
                        drops.push(crate::item::ItemStack::new(378, 1, 0));
                    }
                }
            }
            Loot::Horse => {
                // MobEntity.dropItems: getDropItem draws (nextInt(4)), then nextInt(3) of them
                let h = l.horse.as_ref().expect("a horse");
                let roll = r.next_int_bounded(4) == 0;
                let id = match h.htype {
                    4 => 352,
                    3 => {
                        if roll {
                            0
                        } else {
                            367
                        }
                    }
                    _ => 334,
                };
                if id > 0 {
                    let mut n = r.next_int_bounded(3);
                    if looting > 0 {
                        n += r.next_int_bounded(looting + 1);
                    }
                    for _ in 0..n {
                        drops.push(crate::item::ItemStack::new(id, 1, 0));
                    }
                }
            }
            Loot::Enderman => {
                let n = r.next_int_bounded(2 + looting);
                for _ in 0..n {
                    drops.push(crate::item::ItemStack::new(368, 1, 0));
                }
            }
            Loot::IronGolem => {
                for _ in 0..r.next_int_bounded(3) {
                    drops.push(crate::item::ItemStack::new(38, 1, 0));
                }
                for _ in 0..3 + r.next_int_bounded(3) {
                    drops.push(crate::item::ItemStack::new(265, 1, 0));
                }
            }
            Loot::SnowGolem => {
                for _ in 0..r.next_int_bounded(16) {
                    drops.push(crate::item::ItemStack::new(332, 1, 0));
                }
            }
            // WitherEntity.dropItems: dropItem(NETHER_STAR.id, 1)
            Loot::Wither => drops.push(crate::item::ItemStack::new(399, 1, 0)),
        }
        // (each drop is made as its kind computes it: the item entities follow the draws above, which no other
        // Random interleaves)
        for d in drops {
            self.entity_drop_stack(e, d, 0.0);
        }
    }

    /// `SquidEntity.isInWater()`: a liquid-drag query on the box grown by -0.6 below (it pushes the squid with the flow).
    pub(super) fn squid_is_in_water(&mut self, e: &mut EntityBase) -> bool {
        let b = e.shape.grown(0.0, -0.6f32 as f64, 0.0);
        self.apply_liquid_drag_pub(&b, Material::Water, e)
    }

    /// `SquidEntity.aiTick` (no super call): the counter; far from players the target is zero, else a new random
    /// heading on 1 tick in 50, when out of water or without a target.
    fn squid_ai_tick(l: &mut LivingBase, s: &mut crate::entity::SquidState) {
        l.far_from_player_ticks += 1;
        if l.far_from_player_ticks > 100 {
            s.target_x = 0.0;
            s.target_y = 0.0;
            s.target_z = 0.0;
        } else if l.random.next_int_bounded(50) == 0 || !l.in_water || s.target_x == 0.0 && s.target_y == 0.0 && s.target_z == 0.0 {
            let a = l.random.next_float() * std::f32::consts::PI * 2.0f32;
            s.target_x = cos(a) * 0.2f32;
            s.target_y = -0.1f32 + l.random.next_float() * 0.2f32;
            s.target_z = sin(a) * 0.2f32;
        }
    }

    /// `SquidEntity.mobTick` after `super.mobTick()`: the tentacle cycle, then in water the velocity is the target times
    /// the pulse speed and the body turns after it, else the squid sinks.
    fn squid_mob_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, s: &mut crate::entity::SquidState) {
        self.squid_mob_tick_on(e, l, s, false);
    }

    /// `SquidEntity.mobTick` of a client's squid (`world.isMultiplayer`): the same tentacle cycle and body angles, from the velocity
    /// the server's packets gave it; the velocity itself is not set here.
    pub fn squid_client_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, s: &mut crate::entity::SquidState) {
        self.squid_mob_tick_on(e, l, s, true);
    }

    fn squid_mob_tick_on(&mut self, e: &mut EntityBase, l: &mut LivingBase, s: &mut crate::entity::SquidState, multiplayer: bool) {
        const PI32: f32 = std::f32::consts::PI;
        const TAU32: f32 = (std::f64::consts::PI * 2.0) as f32;
        s.last_body_pitch = s.body_pitch;
        s.last_body_roll = s.body_roll;
        s.last_tentacle_movement = s.tentacle_movement;
        s.last_tentacle_rotation = s.tentacle_rotation;
        s.tentacle_movement += s.tentacle_speed;
        if s.tentacle_movement > TAU32 {
            s.tentacle_movement -= TAU32;
            if l.random.next_int_bounded(10) == 0 {
                s.tentacle_speed = 1.0f32 / (l.random.next_float() + 1.0f32) * 0.2f32;
            }
        }
        if self.squid_is_in_water(e) {
            if s.tentacle_movement < PI32 {
                let f = s.tentacle_movement / PI32;
                s.tentacle_rotation = sin(f * f * PI32) * PI32 * 0.25f32;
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
            if !multiplayer {
                e.velocity_x = (s.target_x * s.speed) as f64;
                e.velocity_y = (s.target_y * s.speed) as f64;
                e.velocity_z = (s.target_z * s.speed) as f64;
            }
            let h = sqrt_d(e.velocity_x * e.velocity_x + e.velocity_z * e.velocity_z);
            l.body_yaw += (-(mc_jvm::strict_trig::atan2(e.velocity_x, e.velocity_z) as f32) * 180.0f32 / PI32 - l.body_yaw) * 0.1f32;
            e.yaw = l.body_yaw;
            s.body_roll += PI32 * s.rotation_speed * 1.5f32;
            s.body_pitch += (-(mc_jvm::strict_trig::atan2(h as f64, e.velocity_y) as f32) * 180.0f32 / PI32 - s.body_pitch) * 0.1f32;
        } else {
            s.tentacle_rotation = crate::math_helper::abs_f(sin(s.tentacle_movement)) * PI32 * 0.25f32;
            if !multiplayer {
                e.velocity_x = 0.0;
                e.velocity_y -= 0.08;
                e.velocity_y *= 0.98f32 as f64;
                e.velocity_z = 0.0;
            }
            s.body_pitch = (s.body_pitch as f64 + (-90.0f32 - s.body_pitch) as f64 * 0.02) as f32;
        }
    }

    /// `MobEntity.serverTickAi` for an animal: the goal selector, the navigation, the controls.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn animal_server_tick_ai(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        m: &mut MobBase,
        nav: &mut Navigation,
        mv: &mut MoveControl,
        look: &mut LookControl,
        g: &mut GoalSelector,
        ts: &mut TargetSelector,
        ax: &mut AnimalCtx,
    ) {
        l.far_from_player_ticks += 1;
        self.check_despawn(e, l);
        // sensing: the visibility cache is cleared; the target selector, then the goals
        // (cleared in place: the mob's list keeps its room for the next tick's answers)
        if let Some(v) = self.mob_visibility.get_mut(&e.id) {
            v.clear();
        }
        m.target_selector_ticks += 1;
        if ax.hunter && ax.hunt_cd.get() > 0 {
            ax.hunt_cd.set(ax.hunt_cd.get() - 1);
        }
        // DORMANT-MOBS: a stuck, crammed mob sleeps through the target selector and every goal but the idle looks (`world/dormant.rs`)
        let asleep = self.mob_perf.dormant && self.dormant_asleep(e, l, m, nav, g, ax);
        // Dynamic Mob Difficulty: the bonuses of the target the mob has now, and again for the one it picks (design 2.1)
        if let Some(st) = ax.dmd.as_mut() {
            self.dmd_reconcile(l, st, m.attack_target);
        }
        if !asleep {
            self.target_selector_tick(e, l, m, nav, ax, ts);
        }
        if ax.kind == MobKind::Villager && self.vox.is_some() {
            // VOX A3-2b: a patrol follower fights what its leader gave it, inside the leash
            self.vox_patrol_target_hook(e, l, m, ax);
            // VOX-FIGHT-RB1: a guard's target beyond the leash is let go (`combat.rs`)
            self.vox_fight_leash_hook(e, m, ax);
        }
        if let Some(st) = ax.dmd.as_mut() {
            self.dmd_reconcile(l, st, m.attack_target);
        }
        // Dynamic Mob Difficulty: the out-of-sight count and the pings of a tracked target (design 4.2)
        if let Some(mut st) = ax.dmd {
            Self::dmd_cooldown_tick(&mut st);
            self.dmd_sight_tick(e, l, &mut st, m.attack_target);
            ax.dmd = Some(st);
        }
        ax.attack_target = m.attack_target;
        ax.safe_fall = self.mob_safe_fall(l, m.attack_target);
        if ax.kind == MobKind::Villager && self.vox.is_some() {
            // VOX: the schedule goal joins the villager's goals
            self.vox_ensure_goal(g);
            self.vox_ensure_guard(g, ts, ax);
            self.vox_archer_tick(e, l, g, ax);
            // VOX-TACTICS hook 1: the guard's stance for this fight (`vox/tactics.rs`)
            self.vox_tactics_tick(e, l, ax);
            if self.vox.as_ref().is_some_and(|v| v.cfg.parts.hostile) {
                self.vox_ensure_bandit(g, ts, ax);
            }
            self.vox_ensure_damage(l, ax);
            self.vox_guard_range(e, l, ax);
            // (review 1124 #4: a guard with no target whose schedule goal does not run - no place free, a customer - still steps out of a lit fuse)
            if ax.attack_target.is_none() && !g.active.iter().any(|&i| matches!(g.goals[i].1, Goal::VoxSchedule { .. })) {
                self.vox_fuse_step_out(e, l, nav, ax);
            }
            // VOX AI-7: a villager inside a fence keeps the gates (also in vanilla wander)
            let errand = ax.vil.vox_errand;
            self.vox_gate_pass_tick(e, nav, errand);
        }
        self.goal_selector_tick(e, l, m, nav, look, g, ax, asleep);
        // Dynamic Mob Difficulty: the parkour leap (design 4.3) steers the mob itself while it runs, the navigation stands by
        let leaping = match ax.dmd.as_mut() {
            Some(st) => self.dmd_parkour_tick(e, l, nav, mv, st, m.attack_target),
            None => false,
        };
        // VOX-COMBAT (item 19): a guard whose path runs through a door another guard is passing waits behind it (single file)
        let queued = !leaping && ax.kind == MobKind::Villager && self.vox.is_some() && self.vox_door_queue(e, nav, ax);
        if !leaping && !queued {
            self.nav_tick(e, l, nav, mv);
        }
        if ax.kind == MobKind::Villager {
            // VillagerEntity.mobAiTick (it extends PassiveEntity: no AnimalEntity.mobAiTick)
            self.villager_ai_tick(e, l, ax);
        } else if ax.kind == MobKind::IronGolem {
            self.golem_ai_tick(e, l, ax);
        } else if ax.kind == MobKind::Wolf {
            // WolfEntity.mobAiTick (no super call): the health copy in the synced data
            ax.tame.health_data = l.health;
        } else if ax.kind == MobKind::Ocelot {
            // OcelotEntity.mobAiTick (no super call): sneaking and sprinting follow the movement control's speed
            Self::ocelot_ai_tick(e, l, mv);
        } else if ax.age != 0 {
            // AnimalEntity.mobAiTick
            ax.in_love = 0;
        }
        let yaw0 = e.yaw;
        Self::move_control_tick(e, l, mv, l.speed_attribute(), &mut m.jump_active);
        if ax.kind == MobKind::Villager && self.vox.is_some() {
            // VOX-FIGHT-POLISH: a guard's walk out of a creeper's way faces the creeper (strafe); else no sideways speed, as vanilla never gives a villager one
            self.vox_strafe(e, l, yaw0, (mv.x, mv.z));
        }
        Self::look_control_tick(e, l, look, nav.is_done());
        l.jumping = m.jump_active;
        m.jump_active = false;
        if self.mob_perf.dormant && !asleep {
            self.dormant_after_ai(e, l, m, nav, g, ax);
        }
    }

    /// `GoalSelector.tick`: every third tick each goal is re-checked in order (an active one kept if it may still
    /// run and continues, else stopped; then started if it may run and `canStart`), otherwise only the active goals'
    /// `shouldContinue`; then the new goals start and the active ones tick, in activation order.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn goal_selector_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, nav: &mut Navigation, look: &mut LookControl, g: &mut GoalSelector, ax: &mut AnimalCtx, idle_only: bool) {
        let mut to_start = Vec::new();
        let t = g.ticks;
        g.ticks += 1;
        if t % 3 == 0 {
            for i in 0..g.goals.len() {
                // (DORMANT-MOBS: a sleeping mob has nothing but idle looks active and only those are re-checked)
                if idle_only && !matches!(g.goals[i].1, Goal::LookAround { .. }) {
                    continue;
                }
                if let Some(pos) = g.active.iter().position(|&a| a == i) {
                    if Self::goal_can_use(g, i) && self.goal_should_continue(e, l, nav, &mut g.goals[i].1, ax) {
                        continue;
                    }
                    self.goal_stop_any(e, &mut g.goals[i].1, nav, ax);
                    g.active.remove(pos);
                }
                if Self::goal_can_use(g, i) && self.goal_can_start(e, l, nav, &mut g.goals[i].1, ax) {
                    to_start.push(i);
                    g.active.push(i);
                }
            }
        } else {
            let mut k = 0;
            while k < g.active.len() {
                let i = g.active[k];
                if !self.goal_should_continue(e, l, nav, &mut g.goals[i].1, ax) {
                    self.goal_stop_any(e, &mut g.goals[i].1, nav, ax);
                    g.active.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        for i in to_start {
            self.goal_start(e, l, nav, &mut g.goals[i].1, ax);
        }
        // (the loop below never changes `g.active`: indexed, no copy of the list per tick)
        for k in 0..g.active.len() {
            let i = g.active[k];
            match &mut g.goals[i].1 {
                Goal::Swim => {
                    if l.random.next_float() < 0.8f32 {
                        m.jump_active = true;
                    }
                }
                Goal::AnimalBreed { speed, mate, timer } => {
                    let id = mate.expect("active with a mate");
                    let (x, y, z, min_y, eye) = match self.entity_or_ghost(id) {
                        Some(Entity::PathMob(o)) => (o.base.x, o.base.y, o.base.z, o.base.shape.min_y, o.living.eye_height(&o.base)),
                        _ => panic!("a mate that was never in the world"),
                    };
                    // setLookatValues(mate, 10, 40); moveTo(mate) every tick; after 60 ticks within 3 the child
                    look.look_at(x, y + eye as f64, z, 10.0, ax.pitch_speed());
                    let s = *speed;
                    self.nav_move_to_entity(e, l, nav, (x, min_y, z), s, ax.safe_fall);
                    *timer += 1;
                    let (dx, dy, dz) = (e.x - x, e.y - y, e.z - z);
                    if *timer >= 60 && dx * dx + dy * dy + dz * dz < 9.0 {
                        self.animal_breed(e, l, ax, id);
                    }
                }
                Goal::FollowParent { speed, parent, delay } => {
                    *delay -= 1;
                    if *delay <= 0 {
                        *delay = 10;
                        let id = parent.expect("active with a parent");
                        let o = self.entity_or_ghost(id).expect("the parent").base();
                        let target = (o.x, o.shape.min_y, o.z);
                        let s = *speed;
                        self.nav_move_to_entity(e, l, nav, target, s, ax.safe_fall);
                    }
                }
                Goal::LookAtPlayer { target, look_time, .. } => {
                    let (x, y, z, _) = self.player_state(target.expect("active with a target"));
                    look.look_at(x, y + 1.62f32 as f64, z, 10.0, ax.pitch_speed());
                    *look_time -= 1;
                }
                Goal::Tempt { player, speed, .. } => {
                    // setLookatValues(player, 30, 40): a living entity's eyes; within 2.5 the navigation stops
                    let (x, y, z, min_y) = self.player_state(player.expect("active with a player"));
                    look.look_at(x, y + 1.62f32 as f64, z, 30.0, ax.pitch_speed());
                    let (dx, dy, dz) = (e.x - x, e.y - y, e.z - z);
                    if dx * dx + dy * dy + dz * dz < 6.25 {
                        nav.path = None;
                    } else {
                        let s = *speed;
                        self.nav_move_to_entity(e, l, nav, (x, min_y, z), s, ax.safe_fall);
                    }
                }
                Goal::MeleeAttack { .. } if idle_only => {
                    // DORMANT-MOBS: asleep behind a crowd: the goal's look at the target, none of its re-search or attack (a player or the target within
                    // the wake radius, far past the reach, wakes the mob)
                    if let Some((tx, ty, tz, eye, ..)) = m.attack_target.and_then(|t| self.target_body(t)) {
                        look.look_at(tx, ty + eye as f64, tz, 30.0, 30.0);
                    }
                }
                Goal::MeleeAttack { speed, pause_when_idle, attack_cooldown, update_countdown, .. } => {
                    let t = m.attack_target.expect("active with a target");
                    let (tx, ty, tz, eye, min_y, tw) = self.target_body(t).expect("an alive target has a body");
                    // setLookatValues(target, 30, 30): a living entity's eyes
                    look.look_at(tx, ty + eye as f64, tz, 30.0, 30.0);
                    let (pause, s) = (*pause_when_idle, *speed);
                    let hunt_gate = if ax.hunter { self.hunt_gate(e, l, &ax.hunt_cd, t) } else { super::deep_hunt::HuntGate::Vanilla };
                    let dmd_ai = if ax.hunter { None } else { self.dmd_ai_cfg(ax.dmd.as_ref()) };
                    if ax.kind == MobKind::Villager && self.vox_tactics_move(e, l, nav, ax) {
                        // VOX-TACTICS hook 3: a guard holding a place does not chase (it still strikes within reach, below)
                    } else if hunt_gate != super::deep_hunt::HuntGate::Vanilla {
                        // DEEP-HUNT: the target is far or out of sight: re-plan on the cadence, no Random draw
                        if hunt_gate == super::deep_hunt::HuntGate::Replan {
                            self.nav_move_to_entity(e, l, nav, (tx, min_y, tz), s, ax.safe_fall);
                        }
                    } else if let Some(cfg) = dmd_ai {
                        // DMD-AI: pursue on the cadence to the approach point (or where the target was last seen), then wait there facing it
                        let sees = self.mob_can_see_cached(e, l, t);
                        let safe_fall = ax.safe_fall;
                        let st = ax.dmd.as_mut().expect("the setting came from the state");
                        let aim = Self::dmd_aim_point(st, sees, (tx, min_y, tz));
                        self.dmd_pursue_nav(e, l, nav, st, cfg, aim, s, safe_fall);
                    } else if pause || self.mob_can_see_cached(e, l, t) {
                        *update_countdown -= 1;
                        if *update_countdown <= 0 {
                            *update_countdown = 4 + l.random.next_int_bounded(7);
                            self.nav_move_to_entity(e, l, nav, (tx, min_y, tz), s, ax.safe_fall);
                        }
                    } else if let Some(ping) = ax.dmd.as_ref().filter(|st| st.ping_due).and_then(|st| st.pinging()) {
                        // Dynamic Mob Difficulty: a fresh ping re-paths at once (no countdown, no vanilla Random draw)
                        self.nav_move_to_entity(e, l, nav, ping, s, ax.safe_fall);
                    }
                    *attack_cooldown = (*attack_cooldown - 1).max(0);
                    let w = e.width;
                    let reach = (w * 2.0f32 * (w * 2.0f32) + tw) as f64;
                    let (dx, dy, dz) = (e.x - tx, e.y - min_y, e.z - tz);
                    if !(dx * dx + dy * dy + dz * dz > reach) && *attack_cooldown <= 0 {
                        *attack_cooldown = 20;
                        if l.equipment[0].is_some() {
                            // swingArm: the animation goes to the trackers
                            if !l.arm_swinging || l.arm_swinging_ticks >= l.arm_swing_duration() / 2 || l.arm_swinging_ticks < 0 {
                                l.arm_swinging_ticks = -1;
                                l.arm_swinging = true;
                                self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
                            }
                        }
                        if ax.kind == MobKind::Wolf {
                            let tame = ax.tame.clone();
                            self.wolf_try_damage(e, &tame, t);
                        } else if ax.kind == MobKind::IronGolem {
                            self.iron_golem_try_damage(e, l, ax, t);
                        } else if ax.kind == MobKind::Villager {
                            // VOX: a guard or a bandit (a villager is no monster: its own hit)
                            self.vox_villager_try_damage(e, l, t);
                        } else {
                            self.monster_try_damage(e, l, &mut super::reinforce::MonsterParts::goal(m), ax.kind, t);
                        }
                    } else if *attack_cooldown <= 0 && ax.kind == MobKind::Villager && self.vox.is_some() {
                        // VOX-GUARD-FIGHT-3 (P19-V1): a guard whose target is out of reach strikes a monster that is in reach on its way
                        if let Some(o) = self.vox_guard_reach_strike(e, l, ax, t, (w * 2.0f32 * (w * 2.0f32)) as f64) {
                            *attack_cooldown = 20;
                            if !l.arm_swinging || l.arm_swinging_ticks >= l.arm_swing_duration() / 2 || l.arm_swinging_ticks < 0 {
                                l.arm_swinging_ticks = -1;
                                l.arm_swinging = true;
                                self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
                            }
                            self.vox_villager_try_damage(e, l, o);
                        }
                    }
                }
                Goal::FollowOwner { .. } | Goal::WolfBeg { .. } => {
                    self.pets_goal_tick(e, l, nav, look, &mut g.goals[i].1, ax);
                }
                Goal::OcelotSitOnBlock { .. } | Goal::CatAttack { .. } => {
                    self.ocelot_goal_tick(e, l, nav, look, &mut g.goals[i].1, ax);
                }
                Goal::PlayerControl { .. } => self.player_control_tick(e, l, m, &mut g.goals[i].1),
                Goal::HorseBond { .. } => self.horse_bond_tick(e, l),
                Goal::ProjectileAttack { target, ticks_until_next_attack, speed, seen_target_ticks, min_cooldown, max_cooldown, attack_range } => {
                    let t = target.expect("active with a target");
                    // (a target of the world the mob was just carried out of through a portal: that tick shoots at nothing, the copy of the mob
                    // that stays has no target)
                    let Some((tx, ty, tz, eye, min_y, _)) = self.target_body(t) else { continue };
                    let (dx, dy, dz) = (e.x - tx, e.y - min_y, e.z - tz);
                    let d = dx * dx + dy * dy + dz * dz;
                    let sees = self.mob_can_see_cached(e, l, t);
                    if sees {
                        *seen_target_ticks += 1;
                    } else {
                        *seen_target_ticks = 0;
                    }
                    let range_sq = (*attack_range * *attack_range) as f64;
                    // Dynamic Mob Difficulty: the improved aim follows the target's walk (a skeleton of an unlocked target only)
                    if let Some(st) = ax.dmd.as_mut().filter(|st| st.aim) {
                        st.aim_observe(tx, tz, self.time);
                    }
                    if ax.kind == MobKind::Villager && self.vox_tactics_move(e, l, nav, ax) {
                        // VOX-TACTICS hook 2: a guard holding a place does not walk at its target
                    } else if !(d > range_sq) && (*seen_target_ticks >= 20 || (ax.kind == MobKind::Villager && sees)) {
                        // (VOX H3: a guard that has its target in range and in sight stands and shoots at once: the skeleton's 20 ticks of advance would walk it into sword range
                        // before the first arrow)
                        nav.path = None;
                    } else if let Some(cfg) = if ax.hunter { None } else { self.dmd_ai_cfg(ax.dmd.as_ref()) } {
                        // DMD-AI: on the cadence, to the approach point (or where the target was last seen), not a search every tick
                        let s = *speed;
                        let safe_fall = ax.safe_fall;
                        let st = ax.dmd.as_mut().expect("the setting came from the state");
                        let aim = Self::dmd_aim_point(st, sees, (tx, min_y, tz));
                        self.dmd_pursue_nav(e, l, nav, st, cfg, aim, s, safe_fall);
                    } else {
                        let s = *speed;
                        // Dynamic Mob Difficulty: past vanilla's window a tracked target is approached at its last ping
                        let aim = ax.dmd.as_ref().and_then(|s| s.pinging()).unwrap_or((tx, min_y, tz));
                        // DEEP-HUNT: a hunter (a skeleton) re-plans towards a far or unseen target on the cadence, not every tick
                        if !ax.hunter || self.hunt_gate(e, l, &ax.hunt_cd, t) != super::deep_hunt::HuntGate::Hold {
                            self.nav_move_to_entity(e, l, nav, aim, s, ax.safe_fall);
                        }
                    }
                    look.look_at(tx, ty + eye as f64, tz, 30.0, 30.0);
                    // Dynamic Mob Difficulty: the next arrow of a running burst, before the reload countdown (design 4.5)
                    if let Some(st) = ax.dmd.as_mut().filter(|st| st.burst_left > 0) {
                        let in_range = !(d > range_sq) && sees;
                        if let Some(scales) = self.dmd_burst_step(st, in_range) {
                            let power = (sqrt_d(d) / *attack_range).max(0.1f32).min(1.0f32);
                            let arrow_bonus = Some(st.arrow_bonus).filter(|b| *b != 0.0);
                            let arrow_speed = st.arrow_speed;
                            let aim = ax.dmd.as_ref().and_then(|st| self.dmd_aim_info(st));
                            self.skeleton_ranged_attack(e, l, t, power, arrow_bonus, Some(scales), aim, arrow_speed);
                        }
                    }
                    *ticks_until_next_attack -= 1;
                    if *ticks_until_next_attack == 0 {
                        if d > range_sq || !sees {
                            continue;
                        }
                        let f = sqrt_d(d) / *attack_range;
                        let power = f.max(0.1f32).min(1.0f32);
                        if ax.kind == MobKind::SnowGolem {
                            self.snow_golem_ranged_attack(e, l, t);
                        } else if ax.kind == MobKind::Witch {
                            self.witch_ranged_attack(e, l, ax.witch_aggressive, t);
                        } else if ax.kind == MobKind::Wither {
                            self.wither_ranged_attack(e, l, t);
                        } else if ax.kind == MobKind::Villager {
                            // VOX A5-9: a guard archer's arrow from its post store
                            self.vox_guard_shoot(e, l, ax, t, power);
                        } else {
                            let arrow_bonus = ax.dmd.map(|s| s.arrow_bonus).filter(|b| *b != 0.0);
                            let aim = ax.dmd.as_ref().and_then(|st| self.dmd_aim_info(st));
                            self.skeleton_ranged_attack(e, l, t, power, arrow_bonus, None, aim, ax.dmd.map_or(1.0, |s| s.arrow_speed));
                        }
                        *ticks_until_next_attack = crate::math_helper::floor_f(f * (*max_cooldown - *min_cooldown) as f32 + *min_cooldown as f32);
                        if let Some(st) = ax.dmd.as_mut().filter(|st| st.burst) {
                            *ticks_until_next_attack += self.dmd_burst_start(st);
                        }
                    } else if *ticks_until_next_attack < 0 {
                        let f = sqrt_d(d) / *attack_range;
                        *ticks_until_next_attack = crate::math_helper::floor_f(f * (*max_cooldown - *min_cooldown) as f32 + *min_cooldown as f32);
                    }
                }
                // CreeperIgniteGoal.tick: no target, farther than 7 or out of sight burns the fuse down, else up
                Goal::CreeperIgnite { target } => match *target {
                    None => l.creeper_dir = -1,
                    Some(t) => {
                        let (tx, ty, tz, ..) = self.target_body(t).expect("the target of a creeper that was never in the world");
                        let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
                        l.creeper_dir = if dx * dx + dy * dy + dz * dz > 49.0 || !self.mob_can_see_cached(e, l, t) { -1 } else { 1 };
                        // Dynamic Mob Difficulty: a burning fuse may lunge at the target (design 4.4)
                        if l.creeper_dir == 1 {
                            if let Some(st) = ax.dmd.as_mut().filter(|st| st.lunge) {
                                self.dmd_creeper_lunge(e, l, st, (tx, tz));
                            }
                        }
                    }
                },
                Goal::BreakDoor { .. } => self.break_door_tick(e, l, &mut g.goals[i].1),
                Goal::LookAround { dx, dz, time } => {
                    *time -= 1;
                    let eye = l.eye_height(e) as f64;
                    look.look_at(e.x + *dx, e.y + eye, e.z + *dz, 10.0, ax.pitch_speed());
                }
                Goal::EatGrass { timer } => {
                    *timer = (*timer - 1).max(0);
                    if *timer == 4 {
                        let (x, y, z) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
                        if self.get_block(x, y, z) == 31 {
                            self.grass_eaten += 1;
                            // World.breakBlock(x, y, z, false): the break event (id + (meta << 12)), no drops
                            let meta = self.get_block_metadata(x, y, z);
                            self.do_event(None, 2001, x, y, z, 31 + (meta << 12));
                            self.set_block_with_metadata(x, y, z, 0, 0, 3);
                            self.sheep_on_eating_grass(e, l, ax);
                        } else if self.get_block(x, y - 1, z) == 2 {
                            self.grass_eaten += 1;
                            // doEvent(2001, x, y - 1, z, GRASS.id); grass to dirt (flags 2)
                            self.do_event(None, 2001, x, y - 1, z, 2);
                            self.set_block_with_metadata(x, y - 1, z, 3, 0, 2);
                            self.sheep_on_eating_grass(e, l, ax);
                        }
                    }
                }
                other => {
                    if other.is_villager() {
                        self.vil_goal_tick(e, l, nav, look, other, ax);
                    }
                }
            }
        }
    }

    /// `Goal.stop()`: the villager's goals run theirs on the world.
    fn goal_stop_any(&mut self, e: &EntityBase, goal: &mut Goal, nav: &mut Navigation, ax: &mut AnimalCtx) {
        if let Goal::BreakDoor { door, .. } = goal {
            // stop(): the cracks go
            self.entity_notify(EntityEvent::MiningProgress { id: e.network_id, x: door.0, y: door.1, z: door.2, progress: -1 });
            return;
        }
        if goal.is_villager() {
            self.vil_goal_stop(e, goal, nav, ax);
        } else {
            Self::goal_stop(goal, nav, ax);
        }
    }

    /// `CreeperIgniteGoal.canStart`: the fuse already burns up, or the attack target is within 3 blocks (squared 9).
    fn creeper_ignite_can_start(&mut self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) -> bool {
        if l.creeper_dir > 0 {
            return true;
        }
        let Some(t) = ax.attack_target else { return false };
        let (tx, ty, tz, ..) = self.target_body(t).expect("the target of a creeper that was never in the world");
        let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
        dx * dx + dy * dy + dz * dz < 9.0
    }

    /// `TemptGoal.canStart`: after the delay, the nearest player within 10 holding the item.
    fn tempt_can_start(&mut self, e: &EntityBase, goal: &mut Goal) -> bool {
        let Goal::Tempt { delay, item, player, .. } = goal else { unreachable!() };
        if self.backports.is(mc_backports::Feature::Tempt) {
            // bp_tempt (bp_ext::tempt): no pause after the goal ended, and the nearest player *holding* the food, not the nearest player
            *delay = 0;
            let b = self.backports;
            let mut best = f64::MAX;
            *player = None;
            for &id in &self.player_ids {
                let Some(Entity::Player(p)) = self.entity_map.get(&id) else { continue };
                if p.base.removed || p.living.health <= 0.0 || !p.equipment(0).is_some_and(|s| crate::bp_ext::tempt::accepts(b, *item, s.id)) {
                    continue;
                }
                let (dx, dy, dz) = (p.base.x - e.x, p.base.y - e.y, p.base.z - e.z);
                let d = dx * dx + dy * dy + dz * dz;
                if d < 100.0 && d < best {
                    best = d;
                    *player = Some(id);
                }
            }
            return player.is_some();
        }
        if *delay > 0 {
            *delay -= 1;
            return false;
        }
        *player = self.nearest_player(e.x, e.y, e.z, 10.0);
        let Some(id) = *player else { return false };
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) => p.equipment(0).is_some_and(|s| s.id == *item),
            _ => false,
        }
    }

    /// A player's x, y, z and box bottom (the one in the world; the goals keep players by id).
    pub(super) fn player_state(&self, id: u64) -> (f64, f64, f64, f64) {
        match self.entity_or_ghost(id) {
            Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z, p.base.shape.min_y),
            _ => panic!("a goal following a player that was never in the world"),
        }
    }

    /// The player's position if it is alive (`isAlive`: not removed, health above 0).
    pub(super) fn living_player(&self, id: u64) -> Option<(f64, f64, f64)> {
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) if !p.base.removed && p.living.health > 0.0 => Some((p.base.x, p.base.y, p.base.z)),
            _ => None,
        }
    }

    /// `SheepEntity.onEatingGrass`: the wool grows back; a lamb grows by 60 seconds.
    fn sheep_on_eating_grass(&mut self, e: &mut EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        if let Loot::Sheep { sheared, .. } = &mut l.loot {
            *sheared = false;
        }
        if l.baby {
            // growUp(60): at most 0
            let a = (ax.age + 60 * 20).min(0);
            self.set_breeding_age(e, l, ax.kind, &mut ax.age, a);
        }
    }

    /// `PassiveEntity.setBreedingAge(age)`: synced data 12, and the size (half while a baby); growing moves the box
    /// back by the width it gained (`Entity.setSize`, after the first tick).
    pub(super) fn set_breeding_age(&mut self, e: &mut EntityBase, l: &mut LivingBase, kind: MobKind, age: &mut i32, new: i32) {
        *age = new;
        l.baby = new < 0;
        let (w, h) = animal_size(kind);
        let mut scale = if l.baby { 0.5f32 } else { 1.0f32 };
        if kind == MobKind::Horse && l.baby {
            // HorseBaseEntity.getSize(): a foal grows with its age
            scale = 0.5f32 + (-24000 - new) as f32 / -24000.0f32 * 0.5f32;
        }
        let old = e.width;
        // (ST-5) a variant's scale stays on a growing animal
        let scale = scale * l.variant.as_ref().filter(|t| t.active).map_or(1.0f32, |t| t.scale);
        e.set_size(w * scale, h * scale);
        if e.width > old && !e.first_tick {
            let d = (old - e.width) as f64;
            self.living_move_by(e, l, d, 0.0, d);
        }
    }

    /// `AnimalBreedGoal.findMate`: the nearest of its kind in love within 8 (`canBreedWith`; strictly nearer wins).
    fn find_mate(&mut self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) -> Option<u64> {
        let kind = ax.kind;
        let b = e.shape.grown(8.0, 8.0, 8.0);
        let mut best = f64::MAX;
        let mut found = None;
        for id in self.entities_in_box_of(Some(e.id), &b, section_class::MOB) {
            let Some(Entity::PathMob(o)) = self.entity_map.get(&id) else { continue };
            if o.kind != kind {
                continue;
            }
            // HorseBaseEntity.canBreedWith: both can breed (tame adults of full health), the same type or a horse and a donkey;
            // neither needs to be in love here (the one that looks is)
            if kind == MobKind::Horse {
                if !Self::horse_can_breed_with(e, l, ax.age, o) {
                    continue;
                }
            } else if o.in_love <= 0 {
                continue;
            }
            // WolfEntity.canBreedWith: both tamed, the other not sitting
            if kind == MobKind::Wolf && (!ax.tame.tamed || !o.tame.tamed || o.tame.sitting) {
                continue;
            }
            // OcelotEntity.canBreedWith: both tamed
            if kind == MobKind::Ocelot && (!ax.tame.tamed || !o.tame.tamed) {
                continue;
            }
            let (dx, dy, dz) = (e.x - o.base.x, e.y - o.base.y, e.z - o.base.z);
            let d = dx * dx + dy * dy + dz * dz;
            if d < best {
                best = d;
                found = Some(id);
            }
        }
        found
    }

    /// `PassiveEntity.makeChild(mate)` of an animal kind (the child is not placed or added): a horse's foal from both
    /// parents (`horse_make_child`), a new kind otherwise; a villager's `initialize(null)`; a wolf's and an ocelot's owner
    /// and tame state; a sheep's colour mixed from both parents' dyes (the parent's Random for the fallback). `l` is the
    /// parent's living state (its Random draws), `tame` its tameable state, `mate` the other parent (the parent itself for
    /// a spawn egg).
    pub(super) fn animal_make_child(&mut self, kind: MobKind, l: &mut LivingBase, tame: &crate::entity::TameState, mate: &PathMob) -> PathMob {
        let mut child = if kind == MobKind::Horse {
            self.horse_make_child(l, mate)
        } else {
            self.new_animal(kind, 0.0, 0.0, 0.0)
        };
        if kind == MobKind::Villager {
            // VillagerEntity.makeChild: initialize(null)
            self.initialize_kind(&mut child);
        }
        if kind == MobKind::Wolf && !tame.owner.trim().is_empty() {
            // WolfEntity.makeChild: the owner's name, tamed
            child.tame.owner = tame.owner.clone();
            child.tame.set_tamed(true);
            child.living.max_health = 20.0;
        }
        if kind == MobKind::Ocelot && tame.tamed {
            // OcelotEntity.makeChild: the owner's name, tamed, the same skin
            child.tame.owner = tame.owner.clone();
            child.tame.set_tamed(true);
            child.tame.variant = tame.variant;
        }
        if kind == MobKind::Sheep {
            let color = |l: &Loot| match l {
                Loot::Sheep { color, .. } => *color,
                _ => unreachable!(),
            };
            let mine = 15 - color(&l.loot);
            let theirs = 15 - color(&mate.living.loot);
            let grid = [Some(crate::item::ItemStack::new(351, 1, mine)), Some(crate::item::ItemStack::new(351, 1, theirs))];
            let mixed = crate::crafting::result_with(&crate::crafting::Grid { width: 2, height: 1, items: &grid }, self.backports);
            let dye = match mixed {
                Some(r) if r.id == 351 => r.metadata,
                _ => {
                    if self.random.next_boolean() {
                        mine
                    } else {
                        theirs
                    }
                }
            };
            child.living.loot = Loot::Sheep { sheared: false, color: 15 - dye };
        }
        child
    }

    /// `AnimalBreedGoal.breed`: the child (`makeChild`: a lamb's colour mixes its parents' dyes), both parents 6000
    /// and out of love, the child -24000 at the animal's position, the hearts' draws (the animal's Random) and an orb
    /// of 1 to 7.
    fn animal_breed(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, mate: u64) {
        let Some(Entity::PathMob(mate_mob)) = self.entity_or_ghost(mate).cloned() else { panic!("the mate of an animal was never in the world") };
        let mut child = self.animal_make_child(ax.kind, l, &ax.tame, &mate_mob);
        ax.age = 6000;
        l.baby = false;
        if let Some(Entity::PathMob(o)) = self.entity_or_ghost_mut(mate) {
            o.age = 6000;
            o.living.baby = false;
        }
        ax.in_love = 0;
        if let Some(Entity::PathMob(o)) = self.entity_or_ghost_mut(mate) {
            o.in_love = 0;
        }
        let PathMob { base, living, age, kind, .. } = &mut child;
        let k = *kind;
        self.set_breeding_age(base, living, k, age, -24000);
        Self::set_position_and_angles(&mut child.base, &mut child.living, e.x, e.y, e.z, 0.0, 0.0);
        if self.vox.is_some() {
            // VOX (alpha 2, E3): a baby of a pair a villager set in love is a kept animal
            self.vox_pens_on_baby(&mut ax.vil, mate, &mut child);
        }
        self.add_entity(Entity::PathMob(Box::new(child)));
        for _ in 0..7 {
            l.random.next_gaussian();
            l.random.next_gaussian();
            l.random.next_gaussian();
            l.random.next_float();
            l.random.next_float();
            l.random.next_float();
        }
        let xp = l.random.next_int_bounded(7) + 1;
        let o = crate::entity::XpOrbEntity::new(e.x, e.y, e.z, xp, self.entity_randoms);
        self.add_entity(Entity::XpOrb(o));
    }

    /// `GoalSelector.canUse`: no active goal of lower or equal priority shares a control bit (the higher ones can
    /// all be stopped).
    fn goal_can_use(g: &GoalSelector, i: usize) -> bool {
        let (p, ref goal) = g.goals[i];
        let c = goal.controls();
        if c == 0 {
            // (no control bit: nothing can share one)
            return true;
        }
        // (only the active goals can block: the same test as over all goals with `active.contains`, in the few active ones' order)
        for &j in &g.active {
            if j != i {
                let Some((pj, gj)) = g.goals.get(j) else { continue };
                if p >= *pj && c & gj.controls() != 0 {
                    return false;
                }
            }
        }
        true
    }

    fn goal_can_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &Navigation, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::Swim => l.in_water || self.is_in_lava(e),
            Goal::HorseBond { target } => self.horse_bond_can_start(e, l, target),
            Goal::Sit | Goal::Pounce { .. } | Goal::FollowOwner { .. } | Goal::WolfBeg { .. } => self.pets_goal_can_start(e, l, goal, ax),
            // no attacker (damage never has one here); burning: a spot within 5 x 4 favoured by the kind
            Goal::EscapeDanger { target, .. } => {
                if l.attacker.is_none() && e.on_fire_timer <= 0 {
                    return false;
                }
                let Some((x, y, z)) = self.target_finder(e, l, 5, 4, |w, x, y, z| w.animal_pathfinding_favor(x, y, z)) else {
                    return false;
                };
                *target = (x as f64, y as f64, z as f64);
                true
            }
            // no rider; not in love; an adult
            // a player rides it and holds a carrot on a stick (or the boost runs)
            Goal::PlayerControl { moving, .. } => self.player_control_can_start(e, l, *moving),
            Goal::AnimalBreed { mate, .. } => {
                if ax.in_love <= 0 {
                    return false;
                }
                *mate = self.find_mate(e, l, ax);
                mate.is_some()
            }
            // a child: the nearest adult of its kind within 8 x 4 (the last of equals), unless within 3
            Goal::FollowParent { parent, .. } => {
                if ax.age >= 0 {
                    return false;
                }
                let b = e.shape.grown(8.0, 4.0, 8.0);
                let mut best = f64::MAX;
                let mut found = None;
                for id in self.entities_in_box_of(Some(e.id), &b, section_class::MOB) {
                    let Some(Entity::PathMob(o)) = self.entity_map.get(&id) else { continue };
                    // getEntitiesOfType(childAnimal.getClass()): isAssignableFrom - a calf also finds the adult mooshrooms (a subclass)
                    if !(o.kind == ax.kind || (ax.kind == MobKind::Cow && o.kind == MobKind::MushroomCow)) || o.age < 0 {
                        continue;
                    }
                    let (dx, dy, dz) = (e.x - o.base.x, e.y - o.base.y, e.z - o.base.z);
                    let d = dx * dx + dy * dy + dz * dz;
                    if !(d > best) {
                        best = d;
                        found = Some(id);
                    }
                }
                if found.is_none() || best < 9.0 {
                    return false;
                }
                *parent = found;
                true
            }
            Goal::Tempt { .. } => self.tempt_can_start(e, goal),
            Goal::WanderAround { target, .. } => {
                if l.far_from_player_ticks >= 100 {
                    return false;
                }
                if l.random.next_int_bounded(120) != 0 {
                    return false;
                }
                // (the wither is a MonsterEntity too: 0.5F - brightness)
                let monster = matches!(l.loot, Loot::Zombie | Loot::Skeleton | Loot::WitherSkeleton | Loot::Creeper | Loot::Witch) || ax.kind == MobKind::Wither;
                // (a villager or a golem is no AnimalEntity: PathFinderMobEntity.getPathfindingFavor is 0)
                let villager = matches!(ax.kind, MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem);
                let restriction = Some(&ax.vil);
                let Some((x, y, z)) = self.target_finder_ext(e, l, restriction, 10, 7, None, |w, x, y, z| {
                    if villager {
                        0.0f32
                    } else if monster {
                        w.monster_pathfinding_favor(x, y, z)
                    } else {
                        w.animal_pathfinding_favor(x, y, z)
                    }
                }) else {
                    return false;
                };
                *target = (x as f64, y as f64, z as f64);
                true
            }
            // the chance, then the nearest player within the range (no attack target here)
            Goal::LookAtPlayer { range, target, .. } => {
                if l.random.next_float() >= 0.02f32 {
                    return false;
                }
                *target = self.nearest_player(e.x, e.y, e.z, *range as f64);
                target.is_some()
            }
            Goal::LookAround { .. } => l.random.next_float() < 0.02f32,
            Goal::BreakDoor { .. } => self.break_door_can_start(e, nav, goal),
            // MeleeAttackGoal.canStart: an alive attack target of the goal's class, and a path to it
            Goal::MeleeAttack { target_type, path, .. } => {
                let Some(t) = ax.attack_target else { return false };
                if !self.entity_alive(t) {
                    return false;
                }
                let assignable = match (*target_type, self.entity_map.get(&t)) {
                    (None, _) | (Some(TargetKind::Player), Some(Entity::Player(_))) => true,
                    (Some(TargetKind::Villager), Some(Entity::PathMob(v))) => v.kind == MobKind::Villager,
                    _ => false,
                };
                if !assignable {
                    return false;
                }
                let (tx, _, tz, _, min_y, _) = self.target_body(t).expect("an alive target has a body");
                // Dynamic Mob Difficulty: past vanilla's window a tracked target is approached at its last ping, not its position
                let aim = ax.dmd.as_ref().and_then(|s| s.pinging()).unwrap_or((tx, min_y, tz));
                // DEEP-HUNT: a hunter searches for a far or unseen target on its re-plan cadence only
                if ax.hunter && self.hunt_gate(e, l, &ax.hunt_cd, t) == super::deep_hunt::HuntGate::Hold {
                    return false;
                }
                // DMD-AI: the search ends at the approach point; no way at all is no reason not to go (the goal then waits facing the target)
                if let Some(cfg) = if ax.hunter { None } else { self.dmd_ai_cfg(ax.dmd.as_ref()) } {
                    let aim = match ax.dmd.as_ref() {
                        Some(st) if !self.mob_can_see_cached(e, l, t) => Self::dmd_aim_unseen(st, (tx, min_y, tz)),
                        _ => (tx, min_y, tz),
                    };
                    let range = l.follow_range() as f32;
                    self.dmd_search_on(cfg, range);
                    *path = self.nav_find_path_entity(e, l, nav, aim, ax.safe_fall);
                    self.dmd_search_off();
                    return true;
                }
                *path = self.nav_find_path_entity(e, l, nav, aim, ax.safe_fall);
                // VOX-GUARD-FIGHT-3 (P19-V1, review R1): a guard's attack goal starts on its target, path or not (the schedule goal no longer walks it away from the
                // monster it fights; the target goal lets a target with no way to it go, `vox_guard_target_keep`)
                path.is_some() || (ax.kind == MobKind::Villager && self.vox.is_some() && super::vox::combat::is_guard(ax))
            }
            // ProjectileAttackGoal.canStart: the attack target, kept as the goal's own
            Goal::ProjectileAttack { target, .. } => {
                let Some(t) = ax.attack_target else { return false };
                // VOX A5-9: a guard archer shoots only while its post store holds a bow and an arrow
                if ax.kind == MobKind::Villager && !Self::vox_is_archer(ax) {
                    return false;
                }
                *target = Some(t);
                true
            }
            // CreeperIgniteGoal.canStart: already igniting, or a target within 3 blocks
            Goal::CreeperIgnite { .. } => self.creeper_ignite_can_start(e, l, ax),
            Goal::OcelotSitOnBlock { .. } | Goal::CatAttack { .. } => self.ocelot_goal_can_start(e, goal, l, ax),
            Goal::FleeZombie { .. }
            | Goal::StopFollowingCustomer
            | Goal::StayIndoors { .. }
            | Goal::RestrictOpenDoor { .. }
            | Goal::LongDoorInteract { .. }
            | Goal::WanderThroughVillage { .. }
            | Goal::WanderThroughVillageAtNight { .. }
            | Goal::VillagerMating { .. }
            | Goal::FollowGolem { .. }
            | Goal::MoveTowardsTarget { .. }
            | Goal::IronGolemLook { .. }
            | Goal::FormCaravan { .. }
            | Goal::VoxSchedule { .. }
            | Goal::LookAtEntity { .. } => self.vil_goal_can_start(e, l, nav, goal, ax),
            Goal::AvoidSunlight => self.ambient_darkness < 4,
            // EscapeSunlightGoal: sunny, burning, under the open sky; a shaded spot the mob favours (10 tries)
            Goal::EscapeSunlight { target } => {
                if self.ambient_darkness >= 4 || e.on_fire_timer <= 0 {
                    return false;
                }
                if !self.has_sky_access(floor_d(e.x), self.path_trunc(e.shape.min_y), floor_d(e.z)) {
                    return false;
                }
                for _ in 0..10 {
                    let x = floor_d(e.x + l.random.next_int_bounded(20) as f64 - 10.0);
                    let y = floor_d(e.shape.min_y + l.random.next_int_bounded(6) as f64 - 3.0);
                    let z = floor_d(e.z + l.random.next_int_bounded(20) as f64 - 10.0);
                    if !self.has_sky_access(x, y, z) && self.monster_pathfinding_favor(x, y, z) < 0.0 {
                        *target = (x as f64, y as f64, z as f64);
                        // (`getVec3dPool().create(x, y, z)`)
                        self.vec3_pool.create_n(1);
                        return true;
                    }
                }
                false
            }
            Goal::EatGrass { .. } => {
                // a baby 1 in 50, else 1 in 1000
                if l.random.next_int_bounded(if l.baby { 50 } else { 1000 }) != 0 {
                    return false;
                }
                let (x, y, z) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
                if self.get_block(x, y, z) == 31 && self.get_block_metadata(x, y, z) == 1 {
                    true
                } else {
                    self.get_block(x, y - 1, z) == 2
                }
            }
        }
    }

    fn goal_should_continue(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &Navigation, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        match goal {
            // MeleeAttackGoal.shouldContinue: the target lives; a goal that does not pause when idle needs a path left
            // (isValidGoalTarget: no restriction)
            Goal::MeleeAttack { pause_when_idle, .. } => {
                let Some(t) = ax.attack_target else { return false };
                if !self.entity_alive(t) {
                    return false;
                }
                if *pause_when_idle {
                    let (tx, ty, tz, ..) = self.target_body(t).expect("an alive target has a body");
                    // (VOX-FIGHT-RB1: a guard's leash is `vox_fight_leash_hook`'s: its attack goal runs while it has a target)
                    (self.vox.is_some() && super::vox::combat::is_guard(ax)) || self.vox_goal_target_ok(ax, floor_d(tx), floor_d(ty), floor_d(tz))
                } else {
                    // (DMD-AI: a mob waiting at the approach point goes on while it has the target)
                    !nav.is_done() || (!ax.hunter && self.dmd_ai_cfg(ax.dmd.as_ref()).is_some())
                }
            }
            // ProjectileAttackGoal.shouldContinue: canStart() (taking a new attack target) or the navigation runs on
            Goal::ProjectileAttack { target, .. } => {
                if ax.kind == MobKind::Villager && !Self::vox_is_archer(ax) {
                    return false;
                }
                if let Some(t) = ax.attack_target {
                    *target = Some(t);
                    return true;
                }
                !nav.is_done()
            }
            Goal::AnimalBreed { mate, timer, .. } => {
                let m = mate.expect("started with a mate");
                self.entity_alive(m) && matches!(self.entity_or_ghost(m), Some(Entity::PathMob(o)) if o.in_love > 0) && *timer < 60
            }
            Goal::FollowParent { parent, .. } => {
                let p = parent.expect("started with a parent");
                if !self.entity_alive(p) {
                    return false;
                }
                let o = self.entity_or_ghost(p).expect("the parent").base();
                let (dx, dy, dz) = (e.x - o.x, e.y - o.y, e.z - o.z);
                let d = dx * dx + dy * dy + dz * dz;
                !(d < 9.0) && !(d > 256.0)
            }
            // scared by movement: the player must keep still and look the same way while within 6 blocks; then canStart again
            Goal::Tempt { player, target, look, scared, .. } => {
                if *scared {
                    let pid = player.expect("started with a player");
                    let (px, py, pz, ppitch, pyaw) = match self.entity_or_ghost(pid) {
                        Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z, p.living.pitch, p.base.yaw),
                        _ => panic!("a goal following a player that was never in the world"),
                    };
                    let (dx, dy, dz) = (e.x - px, e.y - py, e.z - pz);
                    if dx * dx + dy * dy + dz * dz < 36.0 {
                        let (tx, ty, tz) = (px - target.0, py - target.1, pz - target.2);
                        if tx * tx + ty * ty + tz * tz > 0.010000000000000002 {
                            return false;
                        }
                        if (ppitch as f64 - look.0).abs() > 5.0 || (pyaw as f64 - look.1).abs() > 5.0 {
                            return false;
                        }
                    } else {
                        *target = (px, py, pz);
                    }
                    *look = (ppitch as f64, pyaw as f64);
                }
                self.tempt_can_start(e, goal)
            }
            Goal::OcelotSitOnBlock { .. } | Goal::CatAttack { .. } => self.ocelot_goal_should_continue(e, goal, nav, ax),
            Goal::LookAtPlayer { range, target, look_time } => {
                let Some(t) = self.living_player(target.expect("started with a target")) else { return false };
                let (dx, dy, dz) = (e.x - t.0, e.y - t.1, e.z - t.2);
                if dx * dx + dy * dy + dz * dz > (*range * *range) as f64 {
                    return false;
                }
                *look_time > 0
            }
            Goal::Swim => l.in_water || self.is_in_lava(e),
            Goal::PlayerControl { moving, .. } => self.player_control_can_start(e, l, *moving),
            Goal::HorseBond { .. } => !nav.is_done() && e.rider.is_some(),
            Goal::Sit | Goal::Pounce { .. } | Goal::FollowOwner { .. } | Goal::WolfBeg { .. } => self.pets_goal_should_continue(e, l, nav, goal, ax),
            // Goal.shouldContinue: canStart again
            Goal::CreeperIgnite { .. } => self.creeper_ignite_can_start(e, l, ax),
            Goal::EscapeDanger { .. } => !nav.is_done(),
            Goal::WanderAround { .. } => !nav.is_done(),
            Goal::LookAround { time, .. } => *time >= 0,
            Goal::EatGrass { timer } => *timer > 0,
            Goal::AvoidSunlight => self.ambient_darkness < 4,
            Goal::EscapeSunlight { .. } => !nav.is_done(),
            Goal::BreakDoor { .. } => self.break_door_should_continue(e, goal),
            other if other.is_villager() => self.vil_goal_should_continue(e, l, nav, other, ax),
            other => unreachable!("{other:?} is never active"),
        }
    }

    fn goal_stop(goal: &mut Goal, nav: &mut Navigation, ax: &mut AnimalCtx) {
        match goal {
            Goal::Sit | Goal::FollowOwner { .. } | Goal::WolfBeg { .. } => Self::pets_goal_stop(goal, nav, ax),
            Goal::OcelotSitOnBlock { .. } | Goal::CatAttack { .. } => Self::ocelot_goal_stop(goal, nav, ax),
            Goal::AnimalBreed { mate, timer, .. } => {
                *mate = None;
                *timer = 0;
            }
            Goal::FollowParent { parent, .. } => *parent = None,
            Goal::PlayerControl { speed, moving, .. } => {
                *moving = false;
                *speed = 0.0;
            }
            Goal::Tempt { delay, player, active, in_water, .. } => {
                *player = None;
                nav.path = None;
                *delay = 100;
                *active = false;
                nav.can_float = *in_water;
            }
            Goal::LookAtPlayer { target, .. } => *target = None,
            Goal::CreeperIgnite { target } => *target = None,
            Goal::EatGrass { timer } => *timer = 0,
            Goal::AvoidSunlight => nav.avoid_sunlight = false,
            Goal::MeleeAttack { .. } => nav.path = None,
            Goal::ProjectileAttack { target, ticks_until_next_attack, seen_target_ticks, .. } => {
                if let Some(st) = ax.dmd.as_mut() {
                    st.reset_burst();
                }
                *target = None;
                *seen_target_ticks = 0;
                *ticks_until_next_attack = -1;
            }
            _ => {}
        }
    }

    fn goal_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::Sit | Goal::Pounce { .. } | Goal::FollowOwner { .. } | Goal::WolfBeg { .. } => self.pets_goal_start(e, l, nav, goal, ax),
            Goal::OcelotSitOnBlock { .. } => self.ocelot_goal_start(e, l, nav, goal, ax),
            Goal::CatAttack { .. } => {}
            Goal::AnimalBreed { .. } => {}
            Goal::PlayerControl { speed, .. } => *speed = 0.0,
            Goal::HorseBond { target } => {
                let (x, y, z) = *target;
                self.nav_move_to(e, l, nav, x, y, z, 1.2, ax.safe_fall);
            }
            Goal::FollowParent { delay, .. } => *delay = 0,
            Goal::Tempt { player, target, active, in_water, .. } => {
                let (x, y, z, _) = self.player_state(player.expect("started with a player"));
                *target = (x, y, z);
                *active = true;
                *in_water = nav.can_float;
                nav.can_float = false;
            }
            Goal::LookAtPlayer { look_time, .. } => *look_time = 40 + l.random.next_int_bounded(40),
            Goal::Swim => {}
            Goal::EscapeDanger { speed, target } => {
                let ((x, y, z), s) = (*target, *speed);
                self.nav_move_to(e, l, nav, x, y, z, s, ax.safe_fall);
            }
            Goal::WanderAround { speed, target } => {
                let ((x, y, z), s) = (*target, *speed);
                self.nav_move_to(e, l, nav, x, y, z, s, ax.safe_fall);
            }
            Goal::LookAround { dx, dz, time } => {
                let a = std::f64::consts::PI * 2.0 * l.random.next_double();
                // Math.cos / Math.sin: fdlibm here (the JVM's intrinsics may differ by an ulp)
                *dx = mc_jvm::java_math::cos(a);
                *dz = mc_jvm::java_math::sin(a);
                *time = 20 + l.random.next_int_bounded(20);
            }
            Goal::AvoidSunlight => nav.avoid_sunlight = true,
            Goal::BreakDoor { door, should_stop, offset_x, offset_z, break_progress, .. } => {
                // AbstractDoorInteractGoal.start, then the progress
                *should_stop = false;
                *offset_x = ((door.0 as f32 + 0.5f32) as f64 - e.x) as f32;
                *offset_z = ((door.2 as f32 + 0.5f32) as f64 - e.z) as f32;
                *break_progress = 0;
            }
            Goal::MeleeAttack { speed, update_countdown, path, .. } => {
                // (no path: DMD-AI starts the goal to wait at the approach point)
                if let Some(p) = path.clone() {
                    let s = *speed;
                    self.nav_move_along(e, l, nav, p, s);
                }
                *update_countdown = 0;
            }
            Goal::ProjectileAttack { .. } => {}
            // navigation.stop(), the attack target
            Goal::CreeperIgnite { target } => {
                nav.path = None;
                *target = ax.attack_target;
            }
            Goal::EscapeSunlight { target } => {
                let (x, y, z) = *target;
                self.nav_move_to(e, l, nav, x, y, z, 1.0, ax.safe_fall);
            }
            Goal::EatGrass { timer } => {
                *timer = 40;
                // doEntityEvent(mob, 10): the eating animation; the navigation stops
                self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 10 });
                nav.path = None;
            }
            other if other.is_villager() => self.vil_goal_start(e, l, nav, other, ax),
            other => unreachable!("{other:?} never starts"),
        }
    }

    /// `MonsterEntity.getPathfindingFavor`: 0.5 - the brightness (dark places).
    pub(super) fn monster_pathfinding_favor(&mut self, x: i32, y: i32, z: i32) -> f32 {
        let b = self.get_raw_brightness(x, y, z);
        0.5f32 - self.brightness_table(b)
    }

    /// `getPathfindingFavor` of a monster kind: a silverfish prefers the spot above stone.
    pub(super) fn monster_pathfinding_favor_for(&mut self, kind: MobKind, x: i32, y: i32, z: i32) -> f32 {
        if kind == MobKind::Silverfish && self.get_block(x, y - 1, z) == 1 {
            10.0
        } else {
            self.monster_pathfinding_favor(x, y, z)
        }
    }

    /// `Entity.getBrightness(1.0F)`: the brightness at 0.66 of the box's height (0 in an unloaded chunk).
    pub(super) fn entity_brightness(&mut self, e: &EntityBase) -> f32 {
        let (x, z) = (floor_d(e.x), floor_d(e.z));
        if !self.is_chunk_loaded_at(x >> 4, z >> 4) {
            return 0.0;
        }
        let h = (e.shape.max_y - e.shape.min_y) * 0.66;
        let y = floor_d(e.y - e.eye_height as f64 + h);
        let b = self.get_raw_brightness(x, y, z);
        self.brightness_table(b)
    }

    /// `dimension.brightnessTable[level]`: the Nether's has an ambient light of 0.1, the others of 0.
    pub(super) fn brightness_table(&self, level: i32) -> f32 {
        let ambient = if self.dimension == -1 { 0.1f32 } else { 0.0f32 };
        let f = 1.0f32 - level as f32 / 15.0f32;
        (1.0f32 - f) / (f * 3.0f32 + 1.0f32) * (1.0f32 - ambient) + ambient
    }

    /// The start of a monster's `mobTick`: for zombies and skeletons (`burns`) the daylight burning (sunny, not a baby: brighter
    /// than 0.5, `nextFloat() * 30 < (b - 0.4) * 2`, under the open sky, no helmet: on fire for 8 seconds), then
    /// `MonsterEntity.mobTick`'s arm swing (none) and, brighter than 0.5, `farFromPlayerTicks += 2`.
    fn zombie_mob_tick_head(&mut self, e: &mut EntityBase, l: &mut LivingBase, burns: bool) {
        self.zombie_mob_tick_head_ex(e, l, burns, false);
    }

    /// [`World::zombie_mob_tick_head`]; `full_bright`: `getBrightness(1.0F)` is 1 (a blaze's override).
    pub(super) fn zombie_mob_tick_head_ex(&mut self, e: &mut EntityBase, l: &mut LivingBase, burns: bool, full_bright: bool) {
        // (ST-5) a variant can burn in daylight or not, whatever its base mob does
        let burns = match l.variant.as_ref().filter(|t| t.active).map(|t| t.daylight) {
            Some(mc_content::entities::Daylight::Burns) => true,
            Some(mc_content::entities::Daylight::Safe) => false,
            _ => burns,
        };
        // (VOX-CLERIC-SUMMON: a spectral minion never burns in daylight)
        let burns = burns && !l.minion;
        if burns && !l.baby && self.ambient_darkness < 4 {
            let b = self.entity_brightness(e);
            if b > 0.5f32
                && l.random.next_float() * 30.0f32 < (b - 0.4f32) * 2.0f32
                && self.has_sky_access(floor_d(e.x), floor_d(e.y), floor_d(e.z))
            {
                // a helmet takes `nextInt(2)` damage when damageable (broken: onBrokenItem, the slot emptied) and
                // stops the burning
                let mut burn = true;
                if let Some(h) = l.equipment[4].as_mut() {
                    if h.max_damage() > 0 {
                        // ItemStack.setDamage clamps at 0
                        h.metadata = (h.metadata + l.random.next_int_bounded(2)).max(0);
                        if h.metadata >= h.max_damage() {
                            // LivingEntity.onBrokenItem: the sound (World.random), five particles (the mob's Random
                            // three times and Math.random once each; the particles are the client's)
                            let pitch = 0.8f32 + self.random.next_float() * 0.4f32;
                            self.living_sound(e, "random.break", 0.8f32, pitch);
                            for _ in 0..5 {
                                l.random.next_float();
                                self.math_random.next_double();
                                l.random.next_float();
                                l.random.next_float();
                            }
                            l.equipment[4] = None;
                        }
                    }
                    burn = false;
                }
                if burn {
                    // setOnFireFor(8): ProtectionEnchantment.modifyOnFireTimer, the highest fire protection (1) of
                    // the equipment
                    let level = l.equipment.iter().map(|s| super::monsters::ench_level(s.as_ref(), 1)).max().unwrap_or(0);
                    let mut ticks = 160;
                    if level > 0 {
                        ticks -= (ticks as f32 * (level as f32 * 0.15f32)).floor() as i32;
                    }
                    if e.on_fire_timer < ticks {
                        e.on_fire_timer = ticks;
                    }
                }
            }
        }
        // updateArmSwing
        let duration = l.arm_swing_duration();
        if l.arm_swinging {
            l.arm_swinging_ticks += 1;
            if l.arm_swinging_ticks >= duration {
                l.arm_swinging_ticks = 0;
                l.arm_swinging = false;
            }
        } else {
            l.arm_swinging_ticks = 0;
        }
        l.attack_animation_progress = l.arm_swinging_ticks as f32 / duration as f32;
        if full_bright || self.entity_brightness(e) > 0.5f32 {
            l.far_from_player_ticks += 2;
        }
    }

    /// `AnimalEntity.getPathfindingFavor`: 10 above grass, else the brightness - 0.5.
    pub(super) fn animal_pathfinding_favor(&mut self, x: i32, y: i32, z: i32) -> f32 {
        if self.get_block(x, y - 1, z) == 2 {
            10.0
        } else {
            let b = self.get_raw_brightness(x, y, z);
            self.brightness_table(b) - 0.5f32
        }
    }
}

/// A cache hint for the read of `p` soon (x86-64 only; nothing elsewhere).
#[inline(always)]
fn prefetch_read<T>(p: &T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a prefetch never faults and reads nothing the program can see.
    unsafe {
        std::arch::x86_64::_mm_prefetch(p as *const T as *const i8, std::arch::x86_64::_MM_HINT_T0);
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = p;
}
