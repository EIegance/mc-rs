//! `bp_fishing` (BP-6): the modern fishing hook on a world. The numbers and the states are in [`crate::bp_ext::fishing`]; this is the tick (the server's and
//! a client's prediction of it), the cast and the catch. With the switch off none of it runs and the bobber is `fishing.rs`'s, 1.6.4's.
//!
//! The server draws every random of the wait and the bite (`catchingFish`); a client runs the same flight and wobble without them. Like modern, both
//! seed the bobber's Random every tick from its network id and the world's time, so the wobble's floats are the same on both sides (the wobble's draws
//! come before the server's), and the server tells its clients when the fish bites (`MCRS|Bite`) so they pull the bobber down too.

use super::*;
use crate::bp_ext::fishing::{self as fx, HookState, ModernHook, WaterCell};
use crate::entity::{BobberEntity, Entity, ItemEntity, PlayerEntity, XpOrbEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, sqrt_d};
use mc_backports::Feature;

const RAW_FISH: i32 = 349;
const PI: f32 = std::f32::consts::PI;

impl World {
    /// Whether this world's bobbers are modern ones.
    pub fn modern_fishing(&self) -> bool {
        self.backports.is(Feature::Fishing)
    }

    /// `FishingRodItem.use` for a modern world: the bobber `new FishingHook(player, level, luck, lureSpeed)` with the rod's enchantments, at the player's eye,
    /// leaving at modern's speed in the look direction.
    pub(super) fn new_modern_bobber_by(&self, p: &PlayerEntity) -> BobberEntity {
        let mut t = BobberEntity::new(p.base.id, p.base.network_id, self.entity_randoms);
        let (luck, lure) = if self.backports.is(Feature::FishingEnchants) {
            p.inventory.items[p.selected_slot as usize].as_ref().map_or((0, 0), |s| (fx::level_on(s, fx::LUCK_OF_THE_SEA), fx::level_on(s, fx::LURE)))
        } else {
            (0, 0)
        };
        t.modern = Some(ModernHook::new(luck, lure));
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        let k = 0.017453292f32;
        let f2 = crate::math_helper::cos(-yaw * k - PI);
        let f3 = crate::math_helper::sin(-yaw * k - PI);
        let x = p.base.x - (f3 * 0.3f32) as f64;
        let y = p.base.y + 1.62 - p.base.eye_height as f64;
        let z = p.base.z - (f2 * 0.3f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        let (vx, vy, vz) = fx::cast_velocity(&t.random, yaw, pitch);
        t.base.velocity_x = vx;
        t.base.velocity_y = vy;
        t.base.velocity_z = vz;
        let h = (vx * vx + vz * vz).sqrt();
        let pi_f = (std::f64::consts::PI as f32) as f64;
        t.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * 180.0 / pi_f) as f32;
        t.pitch = (mc_jvm::strict_trig::atan2(vy, h) * 180.0 / pi_f) as f32;
        t.last_yaw = t.base.yaw;
        t.last_pitch = t.pitch;
        t
    }

    /// The kind of the cell of the open water check.
    fn water_cell(&mut self, x: i32, y: i32, z: i32) -> WaterCell {
        match self.get_block(x, y, z) {
            // air, a lily pad
            0 | 111 => WaterCell::Above,
            // a water source (still water, or flowing water with the level of a source) has no collision box
            8 | 9 if self.get_block_metadata(x, y, z) == 0 => WaterCell::Inside,
            _ => WaterCell::Invalid,
        }
    }

    /// The water of the cell a hook is in: `Some(height)` when it is water (modern `FluidState.getHeight`), else `None`.
    fn hook_water_height(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        if !matches!(self.get_block(x, y, z), 8 | 9) {
            return None;
        }
        let above = matches!(self.get_block(x, y + 1, z), 8 | 9);
        Some(fx::water_height(self.get_block_metadata(x, y, z), above))
    }

    /// `FishingHook.tick()` after the checks the 1.6.4 tick shares (the portal, the thrower, a hooked entity): the states, the wobble, the wait and the
    /// move. `server`: the world is the server's (the bite and the hook on an entity are its work). `lx`, `lz`: where the tick began (the portal block).
    pub(super) fn bobber_modern_tick(&mut self, t: &mut BobberEntity, server: bool, lx: f64, lz: f64) {
        let mut m = t.modern.clone().unwrap_or_default();
        self.bobber_modern_inner(t, &mut m, server, lx, lz);
        t.modern = Some(m);
    }

    fn bobber_modern_inner(&mut self, t: &mut BobberEntity, m: &mut ModernHook, server: bool, lx: f64, lz: f64) {
        // (modern seeds the Random with the entity and the game time, so a client's wobble matches the server's)
        t.random.set_seed((t.base.network_id as i64).wrapping_mul(0x5DEE_CE66D) ^ self.time);
        if t.hooked_entity.is_some() {
            m.state = HookState::HookedInEntity;
            return;
        }
        if m.state == HookState::HookedInEntity {
            m.state = HookState::Flying;
        }
        if t.base.on_ground {
            m.life += 1;
            if m.life >= 1200 {
                if server {
                    self.bobber_remove(t);
                } else {
                    t.base.removed = true;
                }
                return;
            }
        } else {
            m.life = 0;
        }
        t.in_air_ticks += 1;
        let (bx, by, bz) = (floor_d(t.base.x), floor_d(t.base.y), floor_d(t.base.z));
        let water = self.hook_water_height(bx, by, bz);
        let height = water.unwrap_or(0.0);
        let in_water = height > 0.0;
        match m.state {
            HookState::Flying => {
                if in_water {
                    t.base.velocity_x *= 0.3;
                    t.base.velocity_y *= 0.2;
                    t.base.velocity_z *= 0.3;
                    m.state = HookState::Bobbing;
                    return;
                }
                self.bobber_modern_hit(t, server);
            }
            HookState::HookedInEntity => return,
            HookState::Bobbing => {
                m.bite_age = if m.biting { m.bite_age + 1 } else { 0 };
                let mut d0 = t.base.y + t.base.velocity_y - by as f64 - height;
                if d0.abs() < 0.01 {
                    d0 += d0.signum() * 0.1;
                }
                t.base.velocity_x *= 0.9;
                t.base.velocity_y -= d0 * t.random.next_float() as f64 * 0.2;
                t.base.velocity_z *= 0.9;
                if server {
                    if m.nibble > 0 || m.time_until_hooked > 0 {
                        m.open_water = m.open_water && m.out_of_water_time < 10 && fx::open_water((bx, by, bz), |x, y, z| self.water_cell(x, y, z));
                    } else {
                        m.open_water = true;
                    }
                }
                if in_water {
                    m.out_of_water_time = (m.out_of_water_time - 1).max(0);
                    if m.biting {
                        let a = t.random.next_float() as f64;
                        let b = t.random.next_float() as f64;
                        t.base.velocity_y += -0.1 * a * b;
                    }
                    if server {
                        self.bobber_catching_fish(t, m, bx, by, bz);
                    }
                } else {
                    m.out_of_water_time = (m.out_of_water_time + 1).min(10);
                }
            }
        }
        if water.is_none() {
            t.base.velocity_y -= 0.03;
        }
        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
        if self.bobber_move(t, vx, vy, vz, lx, lz) {
            return;
        }
        // updateRotation: the angles follow the velocity
        let h = sqrt_d(t.base.velocity_x * t.base.velocity_x + t.base.velocity_z * t.base.velocity_z);
        let pi_f = (std::f64::consts::PI as f32) as f64;
        t.last_yaw = t.base.yaw;
        t.last_pitch = t.pitch;
        let want_yaw = (mc_jvm::strict_trig::atan2(t.base.velocity_x, t.base.velocity_z) * 180.0 / pi_f) as f32;
        let want_pitch = (mc_jvm::strict_trig::atan2(t.base.velocity_y, h as f64) * 180.0 / pi_f) as f32;
        let wrap = |old: f32, new: f32| -> f32 {
            let mut new = new;
            while new - old < -180.0 {
                new += 360.0;
            }
            while new - old >= 180.0 {
                new -= 360.0;
            }
            old + (new - old) * 0.2
        };
        t.base.yaw = wrap(t.base.yaw, want_yaw);
        t.pitch = wrap(t.pitch, want_pitch);
        if m.state == HookState::Flying && (t.base.on_ground || t.base.colliding_horizontally) {
            t.base.velocity_x = 0.0;
            t.base.velocity_y = 0.0;
            t.base.velocity_z = 0.0;
        }
        t.base.velocity_x *= 0.92;
        t.base.velocity_y *= 0.92;
        t.base.velocity_z *= 0.92;
        let (x, y, z) = (t.base.x, t.base.y, t.base.z);
        t.base.set_position(x, y, z);
    }

    /// `FishingHook.checkCollision()` of a flying hook: a block it would pass through stops it at the block (its speed becomes the distance); the server's
    /// hook catches an entity it would pass through (modern `onHitEntity`: no damage, it only hooks it). Living entities, items and primed TNT can be hooked;
    /// the thrower not in the first 5 ticks.
    fn bobber_modern_hit(&mut self, t: &mut BobberEntity, server: bool) {
        let from = (t.base.x, t.base.y, t.base.z);
        let mut to = (t.base.x + t.base.velocity_x, t.base.y + t.base.velocity_y, t.base.z + t.base.velocity_z);
        let block_hit = self.ray_trace(from, to);
        if let Some(h) = &block_hit {
            to = h.point;
        }
        let mut hooked = None;
        if server {
            let area = t.base.shape.expanded(t.base.velocity_x, t.base.velocity_y, t.base.velocity_z).grown(1.0, 1.0, 1.0);
            let mut best = f64::MAX;
            for id in self.entities_in_box(Some(t.base.id), &area) {
                let shape = match super::dragon::part_shape(self, id) {
                    Some((shape, _)) => shape,
                    None => {
                        let Some(e) = self.entity_map.get(&id) else { continue };
                        if !(e.has_collision() || matches!(e, Entity::Item(_) | Entity::PrimedTnt(_))) || e.base().removed {
                            continue;
                        }
                        if id == t.thrower && t.in_air_ticks < 5 {
                            continue;
                        }
                        e.base().shape
                    }
                };
                let g = 0.3f32 as f64;
                if let Some(p) = shape.grown(g, g, g).clip(from, to) {
                    let d = ((p.0 - from.0).powi(2) + (p.1 - from.1).powi(2) + (p.2 - from.2).powi(2)).sqrt();
                    if d < best {
                        best = d;
                        hooked = Some(id);
                    }
                }
            }
        }
        if let Some(id) = hooked {
            t.hooked_entity = Some(id);
            return;
        }
        if let Some(h) = block_hit {
            // onHitBlock: `setDeltaMovement(getDeltaMovement().normalize().scale(distanceTo))`
            let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
            let len = (vx * vx + vy * vy + vz * vz).sqrt();
            let dist = ((h.point.0 - from.0).powi(2) + (h.point.1 - from.1).powi(2) + (h.point.2 - from.2).powi(2)).sqrt();
            if len > 0.0 {
                t.base.velocity_x = vx / len * dist;
                t.base.velocity_y = vy / len * dist;
                t.base.velocity_z = vz / len * dist;
            }
        }
    }

    /// A particle packet for the players near (modern `ServerLevel.sendParticles`): `count` 0 is one particle at the place with the offsets times
    /// `speed` as its velocity; above 0 that many, scattered by the offsets with a speed of `speed`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_particles(&mut self, name: &'static str, x: f64, y: f64, z: f64, count: i32, ox: f32, oy: f32, oz: f32, speed: f32) {
        self.entity_notify(EntityEvent::Particle { name, x, y, z, ox, oy, oz, speed, count });
    }

    /// `FishingHook.catchingFish(pos)` on the server: the wait for a fish, its swim to the bobber with the trail of water drops, and the bite.
    fn bobber_catching_fish(&mut self, t: &mut BobberEntity, m: &mut ModernHook, bx: i32, by: i32, bz: i32) {
        let above = (bx, by + 1, bz);
        let r = &t.random;
        let i = fx::wait_speed(r, |rain| if rain { self.is_raining_at(above.0, above.1, above.2) } else { self.has_sky_access(above.0, above.1, above.2) });
        let deg = PI / 180.0;
        if m.nibble > 0 {
            m.nibble -= 1;
            if m.nibble <= 0 {
                m.time_until_lured = 0;
                m.time_until_hooked = 0;
                m.biting = false;
            }
        } else if m.time_until_hooked > 0 {
            m.time_until_hooked -= i;
            if m.time_until_hooked > 0 {
                m.fish_angle += fx::triangle(r, 0.0, 9.188) as f32;
                let f = m.fish_angle * deg;
                let (f1, f2) = (crate::math_helper::sin(f), crate::math_helper::cos(f));
                let d0 = t.base.x + (f1 * m.time_until_hooked as f32 * fx::FISH_BLOCKS_PER_TICK) as f64;
                let d1 = (floor_d(t.base.y) as f32 + 1.0f32) as f64;
                let d2 = t.base.z + (f2 * m.time_until_hooked as f32 * fx::FISH_BLOCKS_PER_TICK) as f64;
                if matches!(self.get_block(floor_d(d0), floor_d(d1 - 1.0), floor_d(d2)), 8 | 9) {
                    if r.next_float() < 0.15f32 {
                        self.send_particles("bubble", d0, d1 - 0.1, d2, 1, f1, 0.1, f2, 0.0);
                    }
                    let (f3, f4) = (f1 * 0.04f32, f2 * 0.04f32);
                    self.send_particles("wake", d0, d1, d2, 0, f4, 0.01, -f3, 1.0);
                    self.send_particles("wake", d0, d1, d2, 0, -f4, 0.01, f3, 1.0);
                }
                // the wake behind the fish, all the way to the bobber (no random draws: the wait's and the bite's are as they were)
                for (tx, tz) in fx::trail_points(t.base.x, t.base.z, d0, d2) {
                    if matches!(self.get_block(floor_d(tx), floor_d(d1 - 1.0), floor_d(tz)), 8 | 9) {
                        self.send_particles("wake", tx, d1, tz, 0, 0.0, 0.01, 0.0, 1.0);
                    }
                }
            } else {
                let pitch = 1.0f32 + (r.next_float() - r.next_float()) * 0.4f32;
                self.living_sound(&t.base, "random.splash", 0.25f32, pitch);
                let d3 = t.base.y + 0.5;
                let w = t.base.width;
                let n = (1.0f32 + w * 20.0f32) as i32;
                self.send_particles("bubble", t.base.x, d3, t.base.z, n, w, 0.0, w, 0.2);
                self.send_particles("wake", t.base.x, d3, t.base.z, n, w, 0.0, w, 0.2);
                m.nibble = crate::math_helper::next_int(r, 20, 40);
                m.biting = true;
            }
        } else if m.time_until_lured > 0 {
            m.time_until_lured -= i;
            let chance = fx::lure_splash_chance(m.time_until_lured);
            if r.next_float() < chance {
                let f6 = fx::next_float_between(r, 0.0, 360.0) * deg;
                let f7 = fx::next_float_between(r, 25.0, 60.0);
                let d4 = t.base.x + (crate::math_helper::sin(f6) * f7) as f64 * 0.1;
                let d5 = (floor_d(t.base.y) as f32 + 1.0f32) as f64;
                let d6 = t.base.z + (crate::math_helper::cos(f6) * f7) as f64 * 0.1;
                if matches!(self.get_block(floor_d(d4), floor_d(d5 - 1.0), floor_d(d6)), 8 | 9) {
                    let n = 2 + r.next_int_bounded(2);
                    self.send_particles("splash", d4, d5, d6, n, 0.1, 0.0, 0.1, 0.0);
                }
            }
            if m.time_until_lured <= 0 {
                m.fish_angle = fx::next_float_between(r, 0.0, 360.0);
                m.time_until_hooked = crate::math_helper::next_int(r, 20, 80);
            }
        } else {
            m.time_until_lured = fx::initial_wait(r, m.lure);
        }
    }

    /// The loot table of a catch: a content pack's `gameplay/fishing`, else (`bp_fishing`) modern's `gameplay/fishing_modern` (a pack's replacement of it, or
    /// the built-in one). `None` is 1.6.4's: one raw fish.
    pub fn fishing_loot(&self) -> Option<crate::loot::LootHandle> {
        use crate::loot::{vanilla, LootHandle};
        if let Some(h) = self.loot_table(vanilla::FISHING) {
            return Some(h);
        }
        if !self.modern_fishing() {
            return None;
        }
        match &self.loot {
            Some(r) => r.override_for(vanilla::FISHING_MODERN).or_else(|| vanilla::default(vanilla::FISHING_MODERN)).map(|t| LootHandle::new(t, Some(r.clone()))),
            None => vanilla::default(vanilla::FISHING_MODERN).map(|t| LootHandle::new(t, None)),
        }
    }

    /// `FishingHook.retrieve(rod)` for a modern hook: pulling a hooked entity (wear 5, an item 3), or, while a fish bites (`nibble > 0`), the catch of the table
    /// flying to the thrower with 1 to 6 experience (wear 1); 2 when the hook lay on the ground. Returns the wear.
    pub(super) fn bobber_modern_retrieve(&mut self, b: &mut BobberEntity, p: &mut PlayerEntity) -> i32 {
        let mut wear = 0;
        let m = b.modern.clone().unwrap_or_default();
        if let Some(h) = b.hooked_entity {
            self.bobber_pull_hooked(b, p, h);
            wear = if matches!(self.entity_map.get(&h), Some(Entity::Item(_))) { 3 } else { 5 };
        } else if m.nibble > 0 {
            let ctx = crate::loot::Context { by_player: true, luck: m.luck as f32, open_water: m.open_water, ..Default::default() };
            let catch = match self.fishing_loot() {
                Some(h) => h.drops(&b.random, &ctx),
                None => vec![ItemStack::new(RAW_FISH, 1, 0)],
            };
            for stack in catch {
                let fish = stack.id == RAW_FISH;
                let mut it = ItemEntity::new(b.base.x, b.base.y, b.base.z, stack);
                let (dx, dy, dz) = (p.base.x - b.base.x, p.base.y - b.base.y, p.base.z - b.base.z);
                let d = sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
                it.base.velocity_x = dx * 0.1;
                it.base.velocity_y = dy * 0.1 + sqrt_d(d) as f64 * 0.08;
                it.base.velocity_z = dz * 0.1;
                self.add_entity(Entity::Item(it));
                if fish {
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 2025, amount: 1 });
                }
            }
            let xp = b.random.next_int_bounded(6) + 1;
            let orb = XpOrbEntity::new(p.base.x, p.base.y + 0.5, p.base.z + 0.5, xp, self.entity_randoms);
            self.add_entity(Entity::XpOrb(orb));
            wear = 1;
        }
        if b.base.on_ground {
            wear = 2;
        }
        b.base.removed = true;
        p.fish_hook = None;
        wear
    }
}
