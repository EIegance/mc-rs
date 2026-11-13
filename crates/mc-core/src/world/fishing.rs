//! `FishingBobberEntity` and `FishingRodItem` (the fishing rod, id 346), bug-for-bug: the cast (the thrower's
//! constructor and `thrown`), the tick (the thrower checks, a hooked entity, in-ground, `Entity.move` with its step
//! sounds, the water slices, the bite timer with the rain bonus and the splash), and `retrieve()` (pulling a hooked
//! entity, the raw fish and the experience orb, the rod's wear 1 / 2 / 3).
//!
//! Quirks kept: a bobber that hit a block never learns which one (`blockX / Y / Z` stay -1, `block` 0), so it sits in the
//! air where it was, "in the ground" for 1200 ticks; a bite needs `fishTravelTimer > 0` when the line is reeled in.
//!
//! A bobber that touches a nether portal changes dimension like a throwable (`Entity.changeDimension`): it has no registry key, so
//! no copy is made from NBT; the old object is added to the destination, ticks there once, and is removed.
//!
//! A thrower in another dimension is read from [`ForeignThrower`] (the server's snapshot).
//!
//! A bobber that touches an end portal block changes dimension the same way (`Entity.changeDimension(1)`: no copy; the old object is
//! added to the destination, placed there, and the rest of its tick runs there, see [`World::end_portal_tail`]).

use super::*;
use crate::entity::{Aabb, BobberEntity, Entity, ItemEntity, PlayerEntity, XpOrbEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, sqrt_d};

const FISHING_ROD: i32 = 346;
const RAW_FISH: i32 = 349;

impl World {
    /// `Entity.baseTick` of a bobber (as the throwable's, with the water splash's sound). `particles`: a client's `addParticle`
    /// calls of the entry burst (`checkWaterCollisions`: the bubbles, then the splash) are collected there.
    fn bobber_base_tick(&mut self, t: &mut BobberEntity, mut particles: Option<&mut Vec<super::client_ticks::ClientParticle>>) -> bool {
        if !self.portal_resume {
            t.last_pitch = t.pitch;
            t.last_yaw = t.base.yaw;
            if !self.empty_for_missing && Self::portal_step(&mut t.base, false, self.nether_allowed) {
                return true;
            }
        }
        let b = t.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&b, Material::Water, &mut t.base) {
            if !t.in_water && !t.base.first_tick {
                let v = &t.base;
                let sum = v.velocity_x * v.velocity_x * 0.2f32 as f64 + v.velocity_y * v.velocity_y + v.velocity_z * v.velocity_z * 0.2f32 as f64;
                let mut vol = sqrt_d(sum) * 0.2f32;
                if vol > 1.0f32 {
                    vol = 1.0f32;
                }
                let pitch = 1.0f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
                self.living_sound(&t.base, "liquid.splash", vol, pitch);
                let n = 1.0f32 + t.base.width * 20.0f32;
                let surface = floor_d(t.base.shape.min_y) as f32 + 1.0f32; // var2 + 1.0F
                let width = t.base.width;
                let mut k = 0;
                while (k as f32) < n {
                    // (the two offsets, then the velocity's draw inside the `addParticle` call)
                    let dx = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                    let dz = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                    let dvy = t.random.next_float() * 0.2f32;
                    if let Some(out) = particles.as_deref_mut() {
                        let v = &t.base;
                        out.push(super::client_ticks::ClientParticle {
                            name: "bubble".into(),
                            pos: (v.x + dx as f64, surface as f64, v.z + dz as f64),
                            vel: (v.velocity_x, v.velocity_y - dvy as f64, v.velocity_z),
                        });
                    }
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    let dx = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                    let dz = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                    if let Some(out) = particles.as_deref_mut() {
                        let v = &t.base;
                        out.push(super::client_ticks::ClientParticle {
                            name: "splash".into(),
                            pos: (v.x + dx as f64, surface as f64, v.z + dz as f64),
                            vel: (v.velocity_x, v.velocity_y, v.velocity_z),
                        });
                    }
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
        let lava_box = Aabb::new(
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
        if t.base.y < self.void_y() {
            // voidTick: remove()
            self.bobber_remove(t);
        }
        t.base.set_fire_flag(t.base.on_fire_timer > 0);
        t.base.first_tick = false;
        false
    }

    /// A bobber whose chunk unloaded: it leaves the world, the thrower's `fishingBobber` still names it. Kept for `retrieve()`; the ones
    /// nobody holds any more (the thrower here forgot it, or died as another object) are let go.
    pub(super) fn strand_bobber(&mut self, id: u64, b: &BobberEntity) {
        if b.base.removed {
            return;
        }
        let entity_map = &self.entity_map;
        self.stranded_bobbers.retain(|k, s| match entity_map.get(&s.thrower) {
            Some(Entity::Player(p)) => p.fish_hook == Some(*k),
            _ => true,
        });
        self.stranded_bobbers.insert(id, b.clone());
    }

    /// `FishingBobberEntity.remove()`: removed, and the thrower's `fishingBobber` cleared (unconditionally).
    pub(super) fn bobber_remove(&mut self, t: &mut BobberEntity) {
        t.base.removed = true;
        self.bobber_clear_thrower(t.thrower);
    }

    /// `thrower.fishingBobber = null`: the thrower of this world, or one in another dimension (the server clears it).
    fn bobber_clear_thrower(&mut self, thrower: u64) {
        if let Some(Entity::Player(p)) = self.entity_map.get_mut(&thrower) {
            p.fish_hook = None;
        } else if self.foreign_throwers.iter().any(|f| f.id == thrower) {
            self.foreign_hook_clears.push(thrower);
        }
    }

    /// A player as a bobber of another dimension reads its thrower.
    pub fn foreign_thrower_of(p: &PlayerEntity) -> ForeignThrower {
        let held = p.inventory.items[p.held_idx()].as_ref();
        ForeignThrower { id: p.base.id, pos: (p.base.x, p.base.y, p.base.z), alive: !p.base.removed && p.living.health > 0.0, holds_rod: held.is_some_and(|s| s.id == FISHING_ROD) }
    }

    /// `FishingBobberEntity.tick()` on the server.
    pub(super) fn bobber_tick(&mut self, t: &mut BobberEntity) {
        let (lx, lz) = (t.base.x, t.base.z);
        if self.bobber_base_tick(t, None) {
            // Entity.changeDimension: `World.removeEntity(this)` calls `FishingBobberEntity.remove()` (the thrower forgets its bobber),
            // then the bobber as it is now goes over (no registry key: no copy), this object is removed
            if !t.base.removed {
                self.bobber_clear_thrower(t.thrower);
                self.queue_dimension_change(Entity::Bobber(t.clone()));
            }
            t.base.removed = true;
            return;
        }
        self.portal_resume = false;
        // (lerpSteps is the client's interpolation: 0 here)
        // the thrower is gone, dead, holds no fishing rod, or is 32 blocks away
        let gone = match self.entity_map.get(&t.thrower) {
            Some(Entity::Player(p)) => {
                let held = p.inventory.items[p.held_idx()].as_ref();
                let (dx, dy, dz) = (t.base.x - p.base.x, t.base.y - p.base.y, t.base.z - p.base.z);
                // (isAlive: not removed and `getHealth() > 0.0F`)
                let alive = !p.base.removed && p.living.health > 0.0;
                !alive || held.is_none_or(|s| s.id != FISHING_ROD) || dx * dx + dy * dy + dz * dz > 1024.0
            }
            // a thrower in another dimension (the server's snapshot of it); none at all: gone
            _ => match self.foreign_throwers.iter().find(|f| f.id == t.thrower) {
                Some(f) => {
                    let (dx, dy, dz) = (t.base.x - f.pos.0, t.base.y - f.pos.1, t.base.z - f.pos.2);
                    !f.alive || !f.holds_rod || dx * dx + dy * dy + dz * dz > 1024.0
                }
                None => true,
            },
        };
        if gone {
            self.bobber_remove(t);
            return;
        }
        if let Some(h) = t.hooked_entity {
            // a hooked ender dragon part (`takeDamage` is true): it never gets `removed`, the bobber follows its box
            if super::dragon::dragon_part_of(h).is_some() {
                // (the dragon is gone - dead and buried, unloaded, in another world - and its parts are never `removed`: the part object keeps
                // its last box, and the bobber sits where it followed it last, until the thrower check removes it)
                let (Some((shape, (px, _, pz))), Some(height)) = (super::dragon::part_shape(self, h), super::dragon::part_height(self, h)) else { return };
                t.base.x = px;
                t.base.y = shape.min_y + height as f64 * 0.8;
                t.base.z = pz;
                return;
            }
            match self.entity_map.get(&h) {
                Some(e) if !e.base().removed => {
                    let b = e.base();
                    t.base.x = b.x;
                    t.base.y = b.shape.min_y + b.height as f64 * 0.8;
                    t.base.z = b.z;
                    return;
                }
                _ => t.hooked_entity = None,
            }
        }
        // `bp_fishing`: the modern hook's states, wobble and wait
        if self.modern_fishing() {
            self.bobber_modern_tick(t, true, lx, lz);
            return;
        }
        if t.shake > 0 {
            t.shake -= 1;
        }
        if t.in_ground {
            if self.get_block(t.block_x, t.block_y, t.block_z) == t.block {
                t.in_block_ticks += 1;
                if t.in_block_ticks == 1200 {
                    self.bobber_remove(t);
                }
                return;
            }
            t.in_ground = false;
            t.base.velocity_x *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_y *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_z *= (t.random.next_float() * 0.2f32) as f64;
            t.in_block_ticks = 0;
            t.in_air_ticks = 0;
        } else {
            t.in_air_ticks += 1;
        }
        let from = (t.base.x, t.base.y, t.base.z);
        let mut to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        self.vec3_pool.create_n(2);
        let block_hit = self.ray_trace(from, to);
        self.vec3_pool.create_n(2 + usize::from(block_hit.is_some()));
        if let Some(h) = &block_hit {
            to = h.point;
        }
        // the nearest entity the path clips (the thrower is passed by for its first 5 ticks)
        let area = t.base.shape.expanded(t.base.velocity_x, t.base.velocity_y, t.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = None;
        let mut best = 0.0f64;
        for id in self.entities_in_box(Some(t.base.id), &area) {
            // (an ender dragon's part: `EnderDragonPart.hasCollision()` is true, the box is its own)
            let shape = match super::dragon::part_shape(self, id) {
                Some((shape, _)) => shape,
                None => {
                    let e = &self.entity_map[&id];
                    // bp_rod_pull: a primed TNT can be hooked (modern: every entity a projectile can hit; 1.6.4's has no collision box to hit)
                    if !e.has_collision() && !(self.backports.is(mc_backports::Feature::RodPull) && matches!(e, Entity::PrimedTnt(_))) {
                        continue;
                    }
                    if id == t.thrower && t.in_air_ticks < 5 {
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
        if let Some(hid) = hit_entity {
            // (`new HitResult(entity)`)
            self.vec3_pool.create_n(1);
            // takeDamage(DamageSource.thrown(this, thrower), 0): hooked when it took the hit. (The bobber that is hit goes on with its
            // own tick: what the hit does to it - an ender crystal's blast pushes everything near, it included, and marks it damaged
            // - must reach this very object, not the map's copy of this tick's start: the copy is replaced by the current state for
            // the call and taken back.)
            self.entity_map.insert(t.base.id, Entity::Bobber(t.clone()));
            // (bp_rod_pull: a primed TNT is hooked whatever `takeDamage` says; it takes no damage from the hook)
            let tnt = self.backports.is(mc_backports::Feature::RodPull) && matches!(self.entity_map.get(&hid), Some(Entity::PrimedTnt(_)));
            let hooked = tnt || self.thrown_damage_entity(hid, Some(t.thrower), None, false);
            if let Some(Entity::Bobber(b)) = self.entity_map.get(&t.base.id) {
                *t = b.clone();
            }
            if hooked {
                t.hooked_entity = Some(hid);
            }
        } else if block_hit.is_some() {
            t.in_ground = true;
        }
        if t.in_ground {
            return;
        }
        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
        if self.bobber_move(t, vx, vy, vz, lx, lz) {
            // the end portal block: the rest of the tick is the destination's
            return;
        }
        self.bobber_after_move(t, None);
    }

    /// The rest of `FishingBobberEntity.tick` after `move`: the angles, the five water slices, the bite roll with its splash, the
    /// drag. `particles`: a client's `addParticle` calls (the bubbles and the splash of a bite) are collected there; a server draws
    /// the same floats and shows nothing.
    pub(super) fn bobber_after_move(&mut self, t: &mut BobberEntity, mut particles: Option<&mut Vec<super::client_ticks::ClientParticle>>) {
        let h = sqrt_d(t.base.velocity_x * t.base.velocity_x + t.base.velocity_z * t.base.velocity_z);
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        t.base.yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * 180.0 / pi_f) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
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
        let mut drag = 0.92f32; // var27
        if t.base.on_ground || t.base.colliding_horizontally {
            drag = 0.5f32;
        }
        let slices = 5;
        let mut wet = 0.0f64;
        for k in 0..slices {
            let s = t.base.shape;
            let y0 = s.min_y + (s.max_y - s.min_y) * k as f64 / slices as f64 - 0.125 + 0.125; // (var30 + 0)
            let y1 = s.min_y + (s.max_y - s.min_y) * (k + 1) as f64 / slices as f64 - 0.125 + 0.125;
            let slice = Aabb::new(s.min_x, y0, s.min_z, s.max_x, y1, s.max_z);
            if self.contains_liquid_material(&slice, Material::Water) {
                wet += 1.0 / slices as f64;
            }
        }
        if wet > 0.0 {
            if t.fish_travel_timer > 0 {
                t.fish_travel_timer -= 1;
            } else {
                let mut bound = 500;
                if self.is_raining_at(floor_d(t.base.x), floor_d(t.base.y) + 1, floor_d(t.base.z)) {
                    bound = 300;
                }
                if t.random.next_int_bounded(bound) == 0 {
                    // a bite: the timer, the dip, the splash (the sound's pitch, then the particles' draws)
                    t.fish_travel_timer = t.random.next_int_bounded(30) + 10;
                    t.base.velocity_y -= 0.2f32 as f64;
                    let pitch = 1.0f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
                    self.living_sound(&t.base, "random.splash", 0.25f32, pitch);
                    let n = 1.0f32 + t.base.width * 20.0f32;
                    let surface = floor_d(t.base.shape.min_y) as f32 + 1.0f32;
                    let width = t.base.width;
                    let mut k = 0;
                    while (k as f32) < n {
                        let dx = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                        let dz = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                        let dvy = t.random.next_float() * 0.2f32;
                        if let Some(out) = particles.as_deref_mut() {
                            let b = &t.base;
                            out.push(super::client_ticks::ClientParticle {
                                name: "bubble".into(),
                                pos: (b.x + dx as f64, surface as f64, b.z + dz as f64),
                                vel: (b.velocity_x, b.velocity_y - dvy as f64, b.velocity_z),
                            });
                        }
                        k += 1;
                    }
                    let mut k = 0;
                    while (k as f32) < n {
                        let dx = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                        let dz = (t.random.next_float() * 2.0f32 - 1.0f32) * width;
                        if let Some(out) = particles.as_deref_mut() {
                            let b = &t.base;
                            out.push(super::client_ticks::ClientParticle {
                                name: "splash".into(),
                                pos: (b.x + dx as f64, surface as f64, b.z + dz as f64),
                                vel: (b.velocity_x, b.velocity_y, b.velocity_z),
                            });
                        }
                        k += 1;
                    }
                }
            }
        }
        if t.fish_travel_timer > 0 {
            let a = t.random.next_float();
            let b = t.random.next_float();
            let c = t.random.next_float();
            t.base.velocity_y -= (a * b * c) as f64 * 0.2;
        }
        let lift = wet * 2.0 - 1.0;
        t.base.velocity_y += 0.04f32 as f64 * lift;
        if wet > 0.0 {
            drag = (drag as f64 * 0.9) as f32;
            t.base.velocity_y *= 0.8;
        }
        t.base.velocity_x *= drag as f64;
        t.base.velocity_y *= drag as f64;
        t.base.velocity_z *= drag as f64;
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        t.base.set_position(x, y, z);
    }

    /// `FishingBobberEntity.tick()` on a client (`world.isMultiplayer`): the thrower and hooked-entity checks are the server's, the
    /// bobber eases towards the position packets (`lerpSteps`), otherwise it flies and floats as on the server, with the entities
    /// the client knows (`others`: ids and boxes of those that `hasCollision()`; `takeDamage` of a client entity hooks nothing the
    /// client reads). The bubbles and the splash of a bite are returned; the sounds are a client's own and are not made.
    pub(super) fn bobber_client_tick(&mut self, t: &mut BobberEntity, others: &[(u64, Aabb)], out: &mut Vec<super::client_ticks::ClientParticle>) {
        let _ = self.bobber_base_tick(t, Some(&mut *out));
        if t.lerp_steps > 0 {
            let n = t.lerp_steps as f64;
            let (lx, ly, lz, lyaw, lpitch) = t.lerp;
            let x = t.base.x + (lx - t.base.x) / n;
            let y = t.base.y + (ly - t.base.y) / n;
            let z = t.base.z + (lz - t.base.z) / n;
            let dyaw = crate::math_helper::wrap_degrees_d(lyaw - t.base.yaw as f64);
            t.base.yaw = (t.base.yaw as f64 + dyaw / n) as f32;
            t.pitch = (t.pitch as f64 + (lpitch - t.pitch as f64) / n) as f32;
            t.lerp_steps -= 1;
            t.base.set_position(x, y, z);
            // setRotation(yaw, pitch): the angles modulo 360
            t.base.yaw %= 360.0;
            t.pitch %= 360.0;
            return;
        }
        // `bp_fishing`: the same flight and wobble as the server's modern hook (a hooked bobber is drawn on its entity)
        if self.modern_fishing() {
            if t.hooked_entity.is_none() {
                let (lx, lz) = (t.base.x, t.base.z);
                self.bobber_modern_tick(t, false, lx, lz);
            }
            return;
        }
        if t.shake > 0 {
            t.shake -= 1;
        }
        if t.in_ground {
            if self.get_block(t.block_x, t.block_y, t.block_z) == t.block {
                t.in_block_ticks += 1;
                if t.in_block_ticks == 1200 {
                    t.base.removed = true;
                }
                return;
            }
            t.in_ground = false;
            t.base.velocity_x *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_y *= (t.random.next_float() * 0.2f32) as f64;
            t.base.velocity_z *= (t.random.next_float() * 0.2f32) as f64;
            t.in_block_ticks = 0;
            t.in_air_ticks = 0;
        } else {
            t.in_air_ticks += 1;
        }
        let from = (t.base.x, t.base.y, t.base.z);
        let mut to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        let block_hit = self.ray_trace(from, to);
        if let Some(h) = &block_hit {
            to = h.point;
        }
        let area = t.base.shape.expanded(t.base.velocity_x, t.base.velocity_y, t.base.velocity_z).grown(1.0, 1.0, 1.0);
        let mut hit_entity = false;
        let mut best = 0.0f64;
        for (id, shape) in others {
            if *id == t.base.id || !shape.intersects(&area) {
                continue;
            }
            if *id == t.thrower && t.in_air_ticks < 5 {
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
        // an entity hit replaces the block hit; `takeDamage` hooks nothing on a client
        if !hit_entity && block_hit.is_some() {
            t.in_ground = true;
        }
        if t.in_ground {
            return;
        }
        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
        self.bobber_move(t, vx, vy, vz, t.base.x, t.base.z);
        self.bobber_after_move(t, Some(out));
    }

    /// `Entity.move(dx, dy, dz)` of a bobber (`makesSteps()` is true: the step distance, the swim sound in water, the
    /// block's step sound), then block collisions and fire. True when it touched an end portal block (the transfer is queued; the
    /// bobber is removed and its tick ends).
    pub(super) fn bobber_move(&mut self, t: &mut BobberEntity, dx: f64, dy: f64, dz: f64, lx: f64, lz: f64) -> bool {
        if t.base.no_clip {
            Self::move_no_clip(&mut t.base, dx, dy, dz);
            return false;
        }
        let (x0, y0, z0) = (t.base.x, t.base.y, t.base.z);
        let m = self.move_collide(&mut t.base, dx, dy, dz);
        Self::entity_check_fall(&mut t.base, m.dy);
        Self::move_zero_velocity(&mut t.base, &m);
        self.entity_steps(&mut t.base, t.in_water, &mut t.random, x0, y0, z0);
        let (damage, fizz) = self.move_tail(&mut t.base, t.in_water, 0);
        for op in damage {
            match op {
                // (a client only flags the portal; the server's dimension change is the server's)
                crate::entity::HazardOp::EndPortal if self.remote_mob_move => {}
                // PortalBlock.onEntityCollision: Entity.onPortalCollision (the dimension changes in the next base tick)
                crate::entity::HazardOp::Portal => t.base.on_portal_block_collision(lx, lz),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1): `World.removeEntity(this)` calls `remove()` (the
                    // thrower forgets its bobber), then the bobber as it is now goes over (no registry key: no copy); this object is removed
                    if !t.base.removed {
                        self.bobber_clear_thrower(t.thrower);
                        self.queue_end_portal_change(Entity::Bobber(t.clone()));
                    }
                    t.base.removed = true;
                    return true;
                }
                // takeDamage(CACTUS / FIRE, 1): Entity.takeDamage only marks it damaged
                _ => t.base.damaged |= !t.base.invulnerable,
            }
        }
        if fizz {
            let pitch = 1.6f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
            self.living_sound(&t.base, "random.fizz", 0.7f32, pitch);
        }
        false
    }

    /// `new FishingBobberEntity(world, thrower)`: at the thrower's feet plus 1.62 (`thrower.y + 1.62 - thrower.eyeHeight`),
    /// 0.16 back and 0.1 lower, aimed by the thrower's yaw and pitch at speed 0.4, then `thrown(.., 1.5F, 1.0F)` with the
    /// entity's Random. The entity takes the next entity seed (`World::add_entity` counts it).
    pub fn new_bobber_by(&self, p: &PlayerEntity) -> BobberEntity {
        let mut t = BobberEntity::new(p.base.id, p.base.network_id, self.entity_randoms);
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        t.base.yaw = yaw;
        t.pitch = pitch;
        let x = p.base.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        let y = p.base.y + 1.62 - p.base.eye_height as f64 - 0.1f32 as f64;
        let z = p.base.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        let var3 = 0.4f32;
        let vx = -crate::math_helper::sin(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vy = -crate::math_helper::sin(pitch / 180.0f32 * pi) * var3;
        t.thrown(vx as f64, vy as f64, vz as f64, 1.5f32, 1.0f32);
        t
    }

    /// `LivingEntity.swingArm()` of a player: the animation goes to the trackers (not to the player).
    fn player_swing_arm(&mut self, p: &mut PlayerEntity) {
        if !p.arm_swinging || p.arm_swinging_ticks >= p.living.arm_swing_duration() / 2 || p.arm_swinging_ticks < 0 {
            p.arm_swinging_ticks = -1;
            p.arm_swinging = true;
            self.entity_notify(EntityEvent::Swing { entity: p.base.network_id });
        }
    }

    /// `FishingRodItem.startUsing` through `ServerPlayerInteractionManager.useItem`: with no bobber out the rod is cast
    /// (the `random.bow` sound from the static Item.random, the bobber added); otherwise the line is reeled in and the rod
    /// takes the wear `retrieve()` returned; the arm swings either way. True when the stack changed (damage or size):
    /// `useItem` then stores it and the caller sends the menu again (an emptied stack leaves the slot first).
    pub fn player_use_fishing_rod(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let (old_size, old_damage) = {
            let s = p.inventory.items[sel].as_ref().expect("the held fishing rod");
            (s.size, s.metadata)
        };
        let foreign = self.foreign_reel.take();
        if let Some(bid) = p.fish_hook {
            // `FishingRodItem.startUsing`: `player.fishingBobber.retrieve()`, on the object the player holds, wherever it is: in this world, in
            // a chunk that unloaded since (never ticked again, still reachable), or in another dimension (`foreign_reel`: the server reeled it in
            // there and hands over the wear). A hook that names nothing cannot be reached in vanilla: it is dropped.
            let (damage, modern) = if let Some((wear, modern)) = foreign {
                p.fish_hook = None;
                (wear, modern)
            } else {
                let found = match self.entity_map.remove(&bid) {
                    Some(Entity::Bobber(b)) => Some((b, true)),
                    Some(other) => {
                        self.entity_map.insert(bid, other);
                        None
                    }
                    None => self.stranded_bobbers.remove(&bid).map(|b| (b, false)),
                };
                match found {
                    Some((mut b, in_map)) => {
                        let modern = b.modern.is_some();
                        let damage = self.bobber_retrieve(&mut b, p);
                        if in_map {
                            self.entity_map.insert(bid, Entity::Bobber(b));
                        }
                        (damage, modern)
                    }
                    None => {
                        p.fish_hook = None;
                        (0, false)
                    }
                }
            };
            if modern {
                // (`bp_fishing`: modern's `FISHING_BOBBER_RETRIEVE`, whatever the reel pulled in)
                let pitch = 0.4f32 / (self.random.next_float() * 0.4f32 + 0.8f32);
                let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
                self.entity_notify(EntityEvent::Sound { name: "bp.bobber.retrieve", x, y, z, volume: 1.0f32, pitch, except: None });
            }
            if self.take_damage_and_break(p, sel, damage) {
                self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + FISHING_ROD, amount: 1 });
            }
        } else {
            let modern = self.modern_fishing();
            let pitch = if modern {
                // (`bp_fishing`: modern's `FISHING_BOBBER_THROW`, with the world's Random)
                0.4f32 / (self.random.next_float() * 0.4f32 + 0.8f32)
            } else {
                let r = self.item_random.as_ref().expect("Item.random (unseeded, static) is not pinned");
                0.4f32 / (r.next_float() * 0.4f32 + 0.8f32)
            };
            let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
            self.entity_notify(EntityEvent::Sound { name: if modern { "bp.bobber.castfast" } else { "random.bow" }, x, y, z, volume: 0.5f32, pitch, except: None });
            let b = if modern { self.new_modern_bobber_by(p) } else { self.new_bobber_by(p) };
            let id = self.add_entity_id(Entity::Bobber(b)).expect("a fishing bobber that could not be added is not ported");
            p.fish_hook = Some(id);
        }
        self.player_swing_arm(p);
        let st = p.inventory.items[sel].as_mut().expect("the held fishing rod");
        let changed = st.size != old_size || st.metadata != old_damage;
        if st.size == 0 {
            p.inventory.items[sel] = None;
        }
        changed
    }

    /// `FishingBobberEntity.retrieve()`: pulls a hooked entity towards the thrower (3), or, when a fish was biting
    /// (`fishTravelTimer > 0`), adds a raw fish flying to the thrower and an experience orb (1 to 6) at the thrower, with
    /// the fish-caught statistic (1); 2 when the bobber sits in the ground. The bobber is removed.
    /// Pulls the entity `h` a bobber hooks towards the thrower: `bp_rod_pull`'s modern pull (`(thrower - hook) * 0.1`), else 1.6.4's with its lift. Modern
    /// fishing (`bp_fishing`) pulls the modern way too.
    pub(super) fn bobber_pull_hooked(&mut self, b: &BobberEntity, p: &mut PlayerEntity, h: u64) {
        let (dx, dy, dz) = (p.base.x - b.base.x, p.base.y - b.base.y, p.base.z - b.base.z);
        let d = sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
        // (a modern hook pulls the modern way whether or not `bp_rod_pull` is on)
        let backports = self.backports.with(mc_backports::Feature::RodPull, self.backports.is(mc_backports::Feature::RodPull) || b.modern.is_some());
        let target = if h == p.base.id { Some(&mut p.base) } else { self.entity_map.get_mut(&h).map(|e| e.base_mut()) };
        if let Some(e) = target {
            // bp_rod_pull (bp_ext::rod): modern's pull; 1.6.4's d * 0.1 with the lift when off
            let (px, py, pz) = crate::bp_ext::rod::pull(backports, dx, dy, dz, sqrt_d(d) as f64 * 0.08);
            e.velocity_x += px;
            e.velocity_y += py;
            e.velocity_z += pz;
        }
        if backports.is(mc_backports::Feature::RodPull) {
            // a hooked player's client moves itself: it needs the velocity (packet 28 to it and its trackers)
            match self.entity_map.get_mut(&h) {
                Some(Entity::Player(hp)) => hp.base.damaged = true,
                // a TNT's velocity goes to the clients now, not at its next tracker interval
                Some(Entity::PrimedTnt(t)) => t.base.velocity_dirty = true,
                // (a dropped item a modern hook caught: the same)
                Some(Entity::Item(i)) if b.modern.is_some() => i.base.velocity_dirty = true,
                _ => {}
            }
        }
    }

    pub fn bobber_retrieve(&mut self, b: &mut BobberEntity, p: &mut PlayerEntity) -> i32 {
        if b.modern.is_some() {
            return self.bobber_modern_retrieve(b, p);
        }
        let mut wear = 0;
        if let Some(h) = b.hooked_entity {
            self.bobber_pull_hooked(b, p, h);
            wear = 3;
        } else if b.fish_travel_timer > 0 {
            // (ST-6) a content pack's fishing table gives the catch; 1.6.4 always lands a raw fish
            let catch = match self.loot_table(crate::loot::vanilla::FISHING) {
                Some(h) => h.drops(&b.random, &crate::loot::Context { by_player: true, ..Default::default() }),
                None => vec![ItemStack::new(RAW_FISH, 1, 0)],
            };
            for stack in catch {
                let mut it = ItemEntity::new(b.base.x, b.base.y, b.base.z, stack);
                let (dx, dy, dz) = (p.base.x - b.base.x, p.base.y - b.base.y, p.base.z - b.base.z);
                let d = sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
                let k = 0.1;
                it.base.velocity_x = dx * k;
                it.base.velocity_y = dy * k + sqrt_d(d) as f64 * 0.08;
                it.base.velocity_z = dz * k;
                self.add_entity(Entity::Item(it));
            }
            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 2025, amount: 1 });
            let xp = b.random.next_int_bounded(6) + 1;
            let orb = XpOrbEntity::new(p.base.x, p.base.y + 0.5, p.base.z + 0.5, xp, self.entity_randoms);
            match self.foreign_spawns.as_mut() {
                // (the thrower's world is another one: `thrower.world.addEntity`, the server adds it there)
                Some(v) => v.push(Entity::XpOrb(orb)),
                None => {
                    self.add_entity(Entity::XpOrb(orb));
                }
            }
            wear = 1;
        }
        if b.in_ground {
            wear = 2;
        }
        // remove(), and the thrower's field
        b.base.removed = true;
        p.fish_hook = None;
        wear
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world with a player who holds a fishing rod (adventure mode: no search for a spot) and a bobber of his beside him.
    fn rig(rod: bool) -> (World, BobberEntity, u64) {
        let mut w = World::new(false);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        let mut p = w.new_server_player("a", (0, 64, 0), 0, 2);
        let slot = p.held_idx();
        p.inventory.items[slot] = rod.then(|| ItemStack::new(FISHING_ROD, 1, 0));
        let mut b = w.new_bobber_by(&p);
        b.base.set_position(p.base.x + 1.0, p.base.y, p.base.z);
        let (id, pid) = (b.base.id, p.base.id);
        p.fish_hook = Some(id);
        w.entity_map.insert(pid, Entity::Player(Box::new(p)));
        (w, b, pid)
    }

    /// `Entity.changeDimension` from the base tick: the bobber goes over (no copy is made from it), the thrower forgets it, this object
    /// is removed. Without the portal flag nothing of the kind happens.
    #[test]
    fn a_bobber_in_a_portal_goes_over_and_the_thrower_forgets_it() {
        let (mut w, mut b, pid) = rig(true);
        b.base.in_portal = true;
        w.bobber_tick(&mut b);
        assert!(b.base.removed);
        assert_eq!(w.pending_transfers.len(), 1);
        let (e, to) = &w.pending_transfers[0];
        assert!(matches!(e, Entity::Bobber(_)) && !e.base().removed);
        assert_eq!((*to, e.base().dimension), (-1, -1));
        let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("the thrower") };
        assert_eq!(p.fish_hook, None);
        // no portal: it flies on
        let (mut w, mut b, pid) = rig(true);
        w.bobber_tick(&mut b);
        assert!(!b.base.removed && w.pending_transfers.is_empty());
        let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("the thrower") };
        assert!(p.fish_hook.is_some());
    }

    /// The tail of the tick of a bobber that has gone over runs where it arrived (`resume_after_portal`): it flies on there.
    #[test]
    fn the_tail_of_a_bobber_that_went_over_runs() {
        let (mut w, b, _) = rig(true);
        let mut e = Entity::Bobber(b);
        w.resume_after_portal(&mut e);
        let Entity::Bobber(b) = e else { panic!() };
        assert_eq!(b.in_air_ticks, 1);
        assert!(!b.base.removed);
    }

    /// A thrower in another dimension is read from the server's snapshot: gone when he is dead, holds no rod, is more than 32 blocks
    /// away or is not known at all (then the bobber is removed; the player's hook is cleared by the server).
    #[test]
    fn a_thrower_in_another_dimension_is_read_from_the_snapshot() {
        let cases = [
            // (alive, holds_rod, distance, known, removed, hook cleared)
            (true, true, 5.0, true, false, false),
            (true, true, 33.0, true, true, true),
            (true, true, 31.9, true, false, false),
            (false, true, 5.0, true, true, true),
            (true, false, 5.0, true, true, true),
            (true, true, 5.0, false, true, false),
        ];
        for (alive, holds_rod, dist, known, removed, cleared) in cases {
            let (mut w, mut b, pid) = rig(true);
            // the thrower is somewhere else
            w.entity_map.remove(&pid);
            let (x, y, z) = (b.base.x - dist, b.base.y, b.base.z);
            if known {
                w.foreign_throwers.push(ForeignThrower { id: pid, pos: (x, y, z), alive, holds_rod });
            }
            w.bobber_tick(&mut b);
            assert_eq!(b.base.removed, removed, "alive {alive}, rod {holds_rod}, distance {dist}, known {known}");
            assert_eq!(w.foreign_hook_clears, if cleared { vec![pid] } else { vec![] }, "alive {alive}, rod {holds_rod}, distance {dist}, known {known}");
        }
    }

    /// What the server hands a bobber of another dimension about a player: the position, `!removed && health > 0`, a rod in the hand.
    #[test]
    fn a_player_as_a_foreign_thrower() {
        let (w, _, pid) = rig(true);
        let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("the thrower") };
        let mut p = (**p).clone();
        let f = World::foreign_thrower_of(&p);
        assert_eq!((f.id, f.pos, f.alive, f.holds_rod), (pid, (p.base.x, p.base.y, p.base.z), true, true));
        p.living.health = 0.0;
        assert!(!World::foreign_thrower_of(&p).alive);
        p.living.health = 20.0;
        p.base.removed = true;
        assert!(!World::foreign_thrower_of(&p).alive);
        p.base.removed = false;
        let slot = p.held_idx();
        p.inventory.items[slot] = Some(ItemStack::new(FISHING_ROD + 1, 1, 0));
        assert!(!World::foreign_thrower_of(&p).holds_rod);
        p.inventory.items[slot] = None;
        assert!(!World::foreign_thrower_of(&p).holds_rod);
    }

    /// A bobber hooked to a dragon part whose dragon is not in the world (dead and buried, unloaded, another dimension): the part is never
    /// `removed`, the bobber stays where it is and goes on to be checked against its thrower; no panic.
    #[test]
    fn a_bobber_hooked_to_a_part_of_a_gone_dragon_stays_put() {
        let (mut w, mut b, _) = rig(true);
        let (x, y, z) = (b.base.x, b.base.y, b.base.z);
        b.hooked_entity = Some((1u64 << 32) | 999);
        for _ in 0..3 {
            w.bobber_tick(&mut b);
        }
        assert!(!b.base.removed);
        assert_eq!((b.base.x, b.base.y, b.base.z), (x, y, z));
        assert_eq!(b.hooked_entity, Some((1u64 << 32) | 999));
        // the thrower check still applies: a rod put away removes it
        let pid = b.thrower;
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) else { panic!("the thrower") };
        let slot = p.held_idx();
        p.inventory.items[slot] = None;
        w.bobber_tick(&mut b);
        assert!(b.base.removed);
    }

    /// The bobber of a chunk that unloaded is not ticked again but the thrower holds it: using the rod reels it in (`retrieve()` on that
    /// object: a biting fish lands, the orb comes to the thrower, wear 1) instead of panicking.
    #[test]
    fn a_bobber_of_an_unloaded_chunk_is_reeled_in() {
        let (mut w, mut b, pid) = rig(true);
        b.fish_travel_timer = 5;
        let id = w.add_entity_id(Entity::Bobber(b)).expect("added");
        let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) else { panic!("the thrower") };
        p.fish_hook = Some(id);
        // its chunk unloads: the entity leaves at the next tickEntities
        w.entities_to_remove.push(id);
        w.tick_entities();
        assert!(!w.entity_map.contains_key(&id) && w.stranded_bobbers.contains_key(&id));
        let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the thrower") };
        assert_eq!(p.fish_hook, Some(id), "the thrower still names it");
        let changed = w.player_use_fishing_rod(&mut p);
        assert!(changed, "the rod took wear 1");
        assert_eq!(p.fish_hook, None);
        let slot = p.held_idx();
        assert_eq!(p.inventory.items[slot].as_ref().map(|s| s.metadata), Some(1));
        assert!(w.stranded_bobbers.is_empty());
        assert!(w.entity_map.values().any(|e| matches!(e, Entity::Item(_))), "the fish");
        assert!(w.entity_map.values().any(|e| matches!(e, Entity::XpOrb(_))), "the orb");
    }

    /// Where the bobber's chunk is not loaded the fish is refused (`World.addEntity`) but the orb and the wear are the same.
    #[test]
    fn a_stranded_bobber_in_an_unloaded_chunk_drops_no_fish() {
        let (mut w, mut b, pid) = rig(true);
        b.fish_travel_timer = 5;
        b.base.set_position(1000.5, 64.0, 1000.5);
        b.base.id = 777;
        w.strand_bobber(777, &b);
        let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the thrower") };
        p.fish_hook = Some(777);
        assert!(w.player_use_fishing_rod(&mut p));
        assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Item(_))));
        assert!(w.entity_map.values().any(|e| matches!(e, Entity::XpOrb(_))));
    }

    /// A hook that names no bobber anywhere (not reachable in vanilla) is dropped: no panic, no wear.
    #[test]
    fn a_hook_naming_nothing_is_dropped() {
        let (mut w, _b, pid) = rig(true);
        let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the thrower") };
        p.fish_hook = Some(4242);
        assert!(!w.player_use_fishing_rod(&mut p));
        assert_eq!(p.fish_hook, None);
    }
}
