//! The wither (`WitherEntity`, `WitherSkullEntity`, `SkullBlock.trySpawn`), bug-for-bug: building it from soul sand and three
//! wither skeleton skulls (both orientations, the cleared blocks, the entity facing the right way, the 120 particles' draws
//! from `World.random`), the 220 ticks of invulnerability (the health ramp, the explosion at the end and its global event),
//! the three heads (their targets in synced data 17 to 19, the side heads' angles, the skulls they shoot), the movement of
//! `mobTick`, the block breaking after it was hurt, the armour at half health, its damage rules (`takeDamage`), the skull's
//! hit (8 damage, the wither effect, the explosion) and the draws of the particles' arguments.
//!
//! Not ported (panics): a wither skull without a shooter hitting something; a skull hitting an entity that `mob_deal_damage`
//! cannot hurt.
// Java's `!(a > b)` is true for NaN: the negated comparisons are deliberate
#![allow(clippy::neg_cmp_op_on_partial_ord)]
#![allow(clippy::too_many_arguments)]

use super::ai::{LookControl, MoveControl, Navigation};
use super::mobs::{AnimalCtx, Attacker};
use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::{Entity, EntityBase, FireballEntity, GoalSelector, LivingBase, MobBase, MobKind, PathMob, TargetSelector};
use crate::math_helper::{cos, floor_d, next_double, sin, sqrt_d, wrap_degrees_f};

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `isSkull(world, x, y, z, 1)` of `SkullBlock`: a skull block whose block entity is a wither skeleton skull.
    fn is_wither_skull_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.get_block(x, y, z) != 144 {
            return false;
        }
        matches!(self.get_block_entity(x, y, z), Some(BlockEntity::Skull { skull_type: 1, .. }))
    }

    /// `SkullBlock.trySpawn(world, x, y, z, skull)` for a wither skeleton skull just placed at (x, y, z): the soul sand T along z
    /// (the skull in the middle, `x` the column) or along x, then the skulls' no-drop mark, the ten blocks cleared, the wither
    /// summoned and the 120 particles' draws.
    pub(super) fn skull_try_spawn(&mut self, x: i32, y: i32, z: i32) {
        const SOUL_SAND: i32 = 88;
        for dz in -2..=0 {
            if self.get_block(x, y - 1, z + dz) == SOUL_SAND
                && self.get_block(x, y - 1, z + dz + 1) == SOUL_SAND
                && self.get_block(x, y - 2, z + dz + 1) == SOUL_SAND
                && self.get_block(x, y - 1, z + dz + 2) == SOUL_SAND
                && self.is_wither_skull_at(x, y, z + dz)
                && self.is_wither_skull_at(x, y, z + dz + 1)
                && self.is_wither_skull_at(x, y, z + dz + 2)
            {
                self.set_block_metadata(x, y, z + dz, 8, 2);
                self.set_block_metadata(x, y, z + dz + 1, 8, 2);
                self.set_block_metadata(x, y, z + dz + 2, 8, 2);
                self.set_block_with_metadata(x, y, z + dz, 0, 0, 2);
                self.set_block_with_metadata(x, y, z + dz + 1, 0, 0, 2);
                self.set_block_with_metadata(x, y, z + dz + 2, 0, 0, 2);
                self.set_block_with_metadata(x, y - 1, z + dz, 0, 0, 2);
                self.set_block_with_metadata(x, y - 1, z + dz + 1, 0, 0, 2);
                self.set_block_with_metadata(x, y - 1, z + dz + 2, 0, 0, 2);
                self.set_block_with_metadata(x, y - 2, z + dz + 1, 0, 0, 2);
                let (px, py, pz) = (x as f64 + 0.5, y as f64 - 1.45, (z + dz) as f64 + 1.5);
                self.summon_wither(px, py, pz, 90.0f32, Some(90.0f32));
                for _ in 0..120 {
                    // addParticle("snowballpoof", x + nextDouble(), y - 2 + nextDouble() * 3.9, z + dz + 1 + nextDouble(), 0, 0, 0)
                    self.random.next_double();
                    self.random.next_double();
                    self.random.next_double();
                }
                for (bx, by, bz) in [(x, y, z + dz), (x, y, z + dz + 1), (x, y, z + dz + 2), (x, y - 1, z + dz), (x, y - 1, z + dz + 1), (x, y - 1, z + dz + 2), (x, y - 2, z + dz + 1)] {
                    self.update_neighbors(bx, by, bz, 0);
                }
                return;
            }
        }
        for dx in -2..=0 {
            if self.get_block(x + dx, y - 1, z) == SOUL_SAND
                && self.get_block(x + dx + 1, y - 1, z) == SOUL_SAND
                && self.get_block(x + dx + 1, y - 2, z) == SOUL_SAND
                && self.get_block(x + dx + 2, y - 1, z) == SOUL_SAND
                && self.is_wither_skull_at(x + dx, y, z)
                && self.is_wither_skull_at(x + dx + 1, y, z)
                && self.is_wither_skull_at(x + dx + 2, y, z)
            {
                self.set_block_metadata(x + dx, y, z, 8, 2);
                self.set_block_metadata(x + dx + 1, y, z, 8, 2);
                self.set_block_metadata(x + dx + 2, y, z, 8, 2);
                self.set_block_with_metadata(x + dx, y, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx + 1, y, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx + 2, y, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx, y - 1, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx + 1, y - 1, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx + 2, y - 1, z, 0, 0, 2);
                self.set_block_with_metadata(x + dx + 1, y - 2, z, 0, 0, 2);
                let (px, py, pz) = ((x + dx) as f64 + 1.5, y as f64 - 1.45, z as f64 + 0.5);
                self.summon_wither(px, py, pz, 0.0f32, None);
                for _ in 0..120 {
                    self.random.next_double();
                    self.random.next_double();
                    self.random.next_double();
                }
                for (bx, by, bz) in [(x + dx, y, z), (x + dx + 1, y, z), (x + dx + 2, y, z), (x + dx, y - 1, z), (x + dx + 1, y - 1, z), (x + dx + 2, y - 1, z), (x + dx + 1, y - 2, z)] {
                    self.update_neighbors(bx, by, bz, 0);
                }
                return;
            }
        }
    }

    /// `new WitherEntity(world)`, `setPositionAndAngles(x, y, z, yaw, 0)`, `bodyYaw` (when given), `onSummoned()` (220 ticks
    /// invulnerable, a third of the health), `addEntity`.
    pub fn summon_wither(&mut self, x: f64, y: f64, z: f64, yaw: f32, body_yaw: Option<f32>) -> Option<u64> {
        let mut m = self.new_animal(MobKind::Wither, x, y, z);
        Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        if let Some(b) = body_yaw {
            m.living.body_yaw = b;
        }
        let w = m.living.wither.as_mut().expect("a wither");
        w.invulnerability = 220;
        m.living.health = m.living.max_health / 3.0f32;
        self.add_entity_id(Entity::PathMob(Box::new(m)))
    }

    /// The world id of the entity with a network id (`World.getEntity(networkId)`).
    pub(super) fn entity_id_by_network_id(&self, nid: i32) -> Option<u64> {
        self.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| *id)
    }

    /// `WitherEntity.isAtHalfHealth()`.
    fn wither_half_health(l: &LivingBase) -> bool {
        l.health <= l.max_health / 2.0f32
    }

    /// `getHeadX(i)` / `getHeadZ(i)` (`sin` selects z).
    fn wither_head_xz(e: &EntityBase, l: &LivingBase, head: i32, z: bool) -> f64 {
        if head <= 0 {
            return if z { e.z } else { e.x };
        }
        let a = (l.body_yaw + (180 * (head - 1)) as f32) / 180.0f32 * std::f32::consts::PI;
        if z {
            e.z + sin(a) as f64 * 1.3
        } else {
            e.x + cos(a) as f64 * 1.3
        }
    }

    /// `getHeadY(i)`.
    fn wither_head_y(e: &EntityBase, head: i32) -> f64 {
        if head <= 0 {
            e.y + 3.0
        } else {
            e.y + 2.2
        }
    }

    /// `getNextAngle(prev, desired, maxDelta)`.
    fn wither_next_angle(prev: f32, desired: f32, max_delta: f32) -> f32 {
        let mut d = wrap_degrees_f(desired - prev);
        if d > max_delta {
            d = max_delta;
        }
        if d < -max_delta {
            d = -max_delta;
        }
        prev + d
    }

    /// `WitherEntity.UNDEAD_FILTER` on a living entity of the map: a living entity that is not undead.
    fn wither_filter(&self, id: u64) -> bool {
        match self.entity_map.get(&id) {
            Some(Entity::Player(_)) | Some(Entity::Bat(_)) => true,
            Some(Entity::PathMob(m)) => !m.living.is_undead(),
            _ => false,
        }
    }

    /// `WitherEntity.mobTick()` before `super.mobTick()`: the vertical damping, the climb and the pull towards the first head's
    /// target, the yaw along the horizontal velocity.
    pub(super) fn wither_mob_tick_pre(&mut self, c: &mut PathMob) {
        let (e, l) = (&mut c.base, &mut c.living);
        e.velocity_y *= 0.6f32 as f64;
        let tracked0 = l.wither.as_ref().expect("a wither").tracked[0];
        if tracked0 > 0 {
            if let Some(tid) = self.entity_id_by_network_id(tracked0) {
                let tb = self.entity_map[&tid].base().clone();
                if e.y < tb.y || !Self::wither_half_health(l) && e.y < tb.y + 5.0 {
                    if e.velocity_y < 0.0 {
                        e.velocity_y = 0.0;
                    }
                    e.velocity_y += (0.5 - e.velocity_y) * 0.6f32 as f64;
                }
                let dx = tb.x - e.x;
                let dz = tb.z - e.z;
                let d2 = dx * dx + dz * dz;
                if d2 > 9.0 {
                    let d = sqrt_d(d2) as f64;
                    e.velocity_x += (dx / d * 0.5 - e.velocity_x) * 0.6f32 as f64;
                    e.velocity_z += (dz / d * 0.5 - e.velocity_z) * 0.6f32 as f64;
                }
            }
        }
        if e.velocity_x * e.velocity_x + e.velocity_z * e.velocity_z > 0.05f32 as f64 {
            e.yaw = (mc_jvm::strict_trig::atan2(e.velocity_z, e.velocity_x) as f32) * (180.0f32 / std::f32::consts::PI) - 90.0f32;
        }
    }

    /// `WitherEntity.mobTick()` after `super.mobTick()`: the side heads' angles follow their targets (or the body), the
    /// particles' arguments draw (smoke at the heads, the half health spell, the summoning spell).
    pub(super) fn wither_mob_tick_post(&mut self, c: &mut PathMob) {
        let (e, l) = (&mut c.base, &mut c.living);
        let w = l.wither.as_mut().expect("a wither");
        for i in 0..2 {
            w.prev_side_head_yaws[i] = w.side_head_yaws[i];
            w.prev_side_head_pitches[i] = w.side_head_pitches[i];
        }
        let tracked = w.tracked;
        let body_yaw = l.body_yaw;
        for i in 0..2usize {
            let nid = tracked[i + 1];
            let target = if nid > 0 { self.entity_id_by_network_id(nid) } else { None };
            let target = target.and_then(|t| self.target_body(t));
            if let Some((tx, ty, tz, eye, ..)) = target {
                let hx = Self::wither_head_xz(e, l, i as i32 + 1, false);
                let hy = Self::wither_head_y(e, i as i32 + 1);
                let hz = Self::wither_head_xz(e, l, i as i32 + 1, true);
                let dx = tx - hx;
                let dy = ty + eye as f64 - hy;
                let dz = tz - hz;
                let h = sqrt_d(dx * dx + dz * dz) as f64;
                let yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / PI_F) as f32 - 90.0f32;
                let pitch = (-(mc_jvm::strict_trig::atan2(dy, h) * 180.0 / PI_F)) as f32;
                let w = l.wither.as_mut().expect("a wither");
                w.side_head_pitches[i] = Self::wither_next_angle(w.side_head_pitches[i], pitch, 40.0f32);
                w.side_head_yaws[i] = Self::wither_next_angle(w.side_head_yaws[i], yaw, 10.0f32);
            } else {
                let w = l.wither.as_mut().expect("a wither");
                w.side_head_yaws[i] = Self::wither_next_angle(w.side_head_yaws[i], body_yaw, 10.0f32);
            }
        }
        self.wither_particles(e, l);
    }

    /// The particles of `WitherEntity.mobTick()`: at each of the three heads a `smoke` puff (a gaussian * 0.3F off the head on each axis), at
    /// half health or less a `mobSpell` there as well one tick in four (`world.random.nextInt(4)`, the colour 0.7 / 0.7 / 0.5), and while it is
    /// summoned (invulnerable) three `mobSpell` (0.7 / 0.7 / 0.9) around the body (a gaussian, `nextFloat() * 3.3F` up, a gaussian). The server
    /// draws them and a world no listener shows them in forgets them; a client's ([`World::client_particle`]) shows them.
    pub(super) fn wither_particles(&mut self, e: &EntityBase, l: &mut LivingBase) {
        let half = Self::wither_half_health(l);
        let k = 0.3f32 as f64;
        for head in 0..3 {
            let (hx, hy, hz) = (Self::wither_head_xz(e, l, head, false), Self::wither_head_y(e, head), Self::wither_head_xz(e, l, head, true));
            let r = &l.random;
            let pos = (hx + r.next_gaussian() * k, hy + r.next_gaussian() * k, hz + r.next_gaussian() * k);
            self.client_particle(super::client_ticks::ClientParticle { name: "smoke".into(), pos, vel: (0.0, 0.0, 0.0) });
            if half && self.random.next_int_bounded(4) == 0 {
                let r = &l.random;
                let pos = (hx + r.next_gaussian() * k, hy + r.next_gaussian() * k, hz + r.next_gaussian() * k);
                self.client_particle(super::client_ticks::ClientParticle { name: "mobSpell".into(), pos, vel: (0.7f32 as f64, 0.7f32 as f64, 0.5) });
            }
        }
        if l.wither.as_ref().expect("a wither").invulnerability > 0 {
            for _ in 0..3 {
                let r = &l.random;
                let x = e.x + r.next_gaussian() * 1.0;
                let y = e.y + (r.next_float() * 3.3f32) as f64;
                let z = e.z + r.next_gaussian() * 1.0;
                self.client_particle(super::client_ticks::ClientParticle { name: "mobSpell".into(), pos: (x, y, z), vel: (0.7f32 as f64, 0.7f32 as f64, 0.9f32 as f64) });
            }
        }
    }

    /// `WitherEntity.serverTickAi()`: while summoned (invulnerable) only the countdown, the heal and the explosion at the end; else
    /// `MobEntity.serverTickAi`, the side heads' skulls and targets, the first head's target, the block breaking, the regeneration.
    pub(super) fn wither_server_tick_ai(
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
        let invul = l.wither.as_ref().expect("a wither").invulnerability;
        if invul > 0 {
            let t = invul - 1;
            if t <= 0 {
                let griefing = self.mob_griefing;
                let (id, x, y, z) = (e.id, e.x, e.y + l.eye_height(e) as f64, e.z);
                self.explode_full(Some(id), x, y, z, 7.0f32, griefing, false);
                self.entity_notify(EntityEvent::GlobalEvent { event: 1013, x: e.x as i32, y: self.path_trunc(e.y), z: e.z as i32, data: 0 });
            }
            l.wither.as_mut().expect("a wither").invulnerability = t;
            if e.ticks % 10 == 0 {
                Self::living_heal(l, 10.0f32);
            }
            return;
        }
        self.animal_server_tick_ai(e, l, m, nav, mv, look, g, ts, ax);
        for h in 1..3usize {
            let cd = l.wither.as_ref().expect("a wither").skull_cooldowns[h - 1];
            if e.ticks >= cd {
                l.wither.as_mut().expect("a wither").skull_cooldowns[h - 1] = e.ticks + 10 + l.random.next_int_bounded(10);
                if self.difficulty >= 2 {
                    let w = l.wither.as_mut().expect("a wither");
                    let old = w.charged_skull_cooldowns[h - 1];
                    w.charged_skull_cooldowns[h - 1] += 1;
                    if old > 15 {
                        let (r, vr) = (10.0f32 as f64, 5.0f32 as f64);
                        let tx = next_double(&l.random, e.x - r, e.x + r);
                        let ty = next_double(&l.random, e.y - vr, e.y + vr);
                        let tz = next_double(&l.random, e.z - r, e.z + r);
                        self.wither_shoot_skull_at_pos(e, l, h as i32 + 1, tx, ty, tz, true);
                        l.wither.as_mut().expect("a wither").charged_skull_cooldowns[h - 1] = 0;
                    }
                }
                let tid = l.wither.as_ref().expect("a wither").tracked[h];
                if tid > 0 {
                    let target = self.entity_id_by_network_id(tid);
                    let ok = target.is_some_and(|t| {
                        let tb = self.entity_map[&t].base();
                        let (dx, dy, dz) = (e.x - tb.x, e.y - tb.y, e.z - tb.z);
                        self.entity_alive(t) && !(dx * dx + dy * dy + dz * dz > 900.0)
                    }) && self.mob_can_see(e, l, target.expect("a target"));
                    if ok {
                        self.wither_shoot_skull_at(e, l, h as i32 + 1, target.expect("a target"));
                        let w = l.wither.as_mut().expect("a wither");
                        w.skull_cooldowns[h - 1] = e.ticks + 40 + l.random.next_int_bounded(20);
                        w.charged_skull_cooldowns[h - 1] = 0;
                    } else {
                        l.wither.as_mut().expect("a wither").tracked[h] = 0;
                    }
                } else {
                    let b = e.shape.grown(20.0, 8.0, 20.0);
                    let mut list: Vec<u64> = self.entities_in_box(None, &b).into_iter().filter(|&i| self.wither_filter(i)).collect();
                    let mut tries = 0;
                    while tries < 10 && !list.is_empty() {
                        let k = l.random.next_int_bounded(list.len() as i32) as usize;
                        let cand = list[k];
                        if cand != e.id && self.entity_alive(cand) && self.mob_can_see(e, l, cand) {
                            let nid = self.entity_map[&cand].base().network_id;
                            match self.entity_map.get(&cand) {
                                Some(Entity::Player(p)) => {
                                    if !p.abilities.invulnerable {
                                        l.wither.as_mut().expect("a wither").tracked[h] = nid;
                                    }
                                }
                                _ => l.wither.as_mut().expect("a wither").tracked[h] = nid,
                            }
                            break;
                        }
                        list.remove(k);
                        tries += 1;
                    }
                }
            }
        }
        let t0 = match m.attack_target {
            Some(t) => self.entity_map.get(&t).map_or(0, |x| x.base().network_id),
            None => 0,
        };
        l.wither.as_mut().expect("a wither").tracked[0] = t0;
        let bbc = l.wither.as_ref().expect("a wither").block_breaking_cooldown;
        if bbc > 0 {
            let n = bbc - 1;
            l.wither.as_mut().expect("a wither").block_breaking_cooldown = n;
            if n == 0 && self.mob_griefing {
                let (fy, fx, fz) = (floor_d(e.y), floor_d(e.x), floor_d(e.z));
                let mut broke = false;
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        for dy in 0..=3 {
                            let (bx, by, bz) = (fx + dx, fy + dy, fz + dz);
                            let id = self.get_block(bx, by, bz);
                            if id > 0 && id != 7 && id != 119 && id != 120 && !crate::fallback::is_placeholder_block(id) {
                                let b = self.wither_break_block(bx, by, bz);
                                broke = b || broke;
                            }
                        }
                    }
                }
                if broke {
                    self.do_event(None, 1012, e.x as i32, self.path_trunc(e.y), e.z as i32, 0);
                }
            }
        }
        if e.ticks % 20 == 0 {
            Self::living_heal(l, 1.0f32);
        }
    }

    /// `World.breakBlock(x, y, z, true)`.
    fn wither_break_block(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id > 0 {
            let meta = self.get_block_metadata(x, y, z);
            self.do_event(None, 2001, x, y, z, id + (meta << 12));
            self.drop_items(x, y, z, id, meta);
            self.set_block_with_metadata(x, y, z, 0, 0, 3)
        } else {
            false
        }
    }

    /// `WitherEntity.doRangedAttack(target, range)`: `shootSkullAt(0, target)`.
    pub(super) fn wither_ranged_attack(&mut self, e: &mut EntityBase, l: &mut LivingBase, target: u64) {
        self.wither_shoot_skull_at(e, l, 0, target);
    }

    /// `shootSkullAt(head, target)`: the target's position at half its eye height; the first head's skull is charged one time in
    /// a thousand (the draw only for it).
    fn wither_shoot_skull_at(&mut self, e: &mut EntityBase, l: &mut LivingBase, head: i32, target: u64) {
        let (tx, ty, tz, eye, ..) = self.target_body(target).expect("a skull's target that left the world is not ported");
        let (px, py, pz) = (tx, ty + eye as f64 * 0.5, tz);
        let charged = head == 0 && l.random.next_float() < 0.001f32;
        self.wither_shoot_skull_at_pos(e, l, head, px, py, pz, charged);
    }

    /// `shootSkullAt(head, x, y, z, charged)`: the world event 1014, the skull from the head's position aimed at the point.
    fn wither_shoot_skull_at_pos(&mut self, e: &mut EntityBase, l: &mut LivingBase, head: i32, tx: f64, ty: f64, tz: f64, charged: bool) {
        self.do_event(None, 1014, e.x as i32, self.path_trunc(e.y), e.z as i32, 0);
        let hx = Self::wither_head_xz(e, l, head, false);
        let hy = Self::wither_head_y(e, head);
        let hz = Self::wither_head_xz(e, l, head, true);
        let mut f = self.new_fireball_by_mob(false, e, l.pitch, tx - hx, ty - hy, tz - hz);
        f.wither = true;
        f.base.set_size(0.3125f32, 0.3125f32);
        if charged {
            f.charged = true;
        }
        f.base.y = hy;
        f.base.x = hx;
        f.base.z = hz;
        self.add_entity(Entity::Fireball(f));
    }

    /// `WitherSkullEntity.onHit(hit)` (server side): 8 damage as the shooter's mob attack (the shooter heals 5 when it kills), the
    /// wither effect on a living victim on normal and hard, the explosion of power 1 and the end of the skull.
    pub(super) fn wither_skull_on_hit(&mut self, f: &mut FireballEntity, hit: Option<u64>) {
        // A part of the ender dragon: `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)` is always
        // true, so the shooter never heals (`!hit.entity.isAlive()`: a part is never removed); the part is no `LivingEntity` (no wither
        // effect). Only a source whose attacker is a player goes on to hurt the dragon (`DamageSource.mob(player)`; the shooterless
        // skull's `DamageSource.MAGIC` has no attacker).
        if let Some((did, k)) = hit.and_then(super::dragon::dragon_part_of) {
            let (source, amount) = match f.shooter {
                None => (super::dragon::DragonDamage::Other, 5.0f32),
                Some(sid) => match self.entity_map.get(&sid) {
                    Some(Entity::Player(sp)) => {
                        (super::dragon::DragonDamage::Player(Attacker { id: sid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: 0 }), 8.0f32)
                    }
                    Some(Entity::PathMob(_)) => (super::dragon::DragonDamage::Other, 8.0f32),
                    // (NP3, D: only a wither shoots a skull, and `ProjectileEntity.tick` removes a skull whose shooter is removed, so a
                    // hit always finds its shooter in the world; a player shoots one only in a probe)
                    other => panic!("a wither skull whose shooter is {other:?} hitting an ender dragon part is not ported"),
                },
            };
            self.dragon_part_take_damage(did, k, source, amount);
        } else if let Some(hid) = hit {
            match f.shooter {
                // `hit.takeDamage(DamageSource.mob(shooter), 8.0F) && !hit.isAlive()` heals the shooter by 5 (a skull whose shooter
                // was removed is removed itself in `ProjectileEntity.tick`, so the shooter is in the world here)
                Some(sid) => {
                    let attacker = match self.entity_map.get(&sid) {
                        Some(Entity::PathMob(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },
                        // (NP3, D: as above)
                        other => panic!("a wither skull whose shooter is {other:?} is not ported"),
                    };
                    if self.mob_deal_damage(attacker, hid, 8.0f32) && !self.entity_alive(hid) {
                        if let Some(Entity::PathMob(sm)) = self.entity_map.get_mut(&sid) {
                            Self::living_heal(&mut sm.living, 5.0f32);
                        }
                    }
                }
                // `hit.takeDamage(DamageSource.MAGIC, 5.0F)`: a skull with no shooter (it is not saved with its chunk, so a skull in
                // flight when the chunk unloaded has none after the reload)
                None => {
                    self.magic_deal_damage(hid, 5.0f32);
                }
            }
            let duration = match self.difficulty {
                2 => 10,
                3 => 40,
                _ => 0,
            };
            if duration > 0 {
                self.entity_add_effect_by_id(hid, crate::entity::EffectInstance::new(20, 20 * duration, 1));
            }
        }
        let griefing = self.mob_griefing;
        self.explode_skull(f.base.id, f.base.x, f.base.y, f.base.z, 1.0f32, griefing, f.charged);
        f.base.removed = true;
    }

    /// `Entity.takeDamage(DamageSource.MAGIC, amount)` for any target: the player's damage (bypasses armour, no exhaustion), a mob's
    /// own `takeDamage` chain with no attacker (magic damage: a witch takes 0.15 times), a bat, a crystal (it explodes), a vehicle or
    /// a hanging entity (no player: nothing breaks at once), a falling block or a primed TNT (`markDamaged`, false). False if nothing
    /// was taken.
    pub(super) fn magic_deal_damage(&mut self, target: u64, amount: f32) -> bool {
        match self.entity_map.get(&target) {
            Some(Entity::Player(pl)) => {
                let mut p = pl.clone();
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Magic, amount);
                self.entity_map.insert(target, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(_)) => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&target) else { unreachable!() };
                m.living.damage_magic = true;
                let hit = self.pathmob_take_damage_src(&mut m, None, amount, true);
                m.living.damage_magic = false;
                self.entity_map.insert(target, Entity::PathMob(m));
                hit
            }
            Some(Entity::Bat(_)) => {
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&target) else { unreachable!() };
                b.living.damage_magic = true;
                let hit = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, true, false, Some(&mut b.roosting), None);
                b.living.damage_magic = false;
                self.entity_map.insert(target, Entity::Bat(b));
                hit
            }
            Some(Entity::Crystal(_)) => self.crystal_take_damage(target),
            Some(Entity::Minecart(_)) => {
                let Some(Entity::Minecart(mut m)) = self.entity_map.get(&target).cloned() else { unreachable!() };
                let hit = self.minecart_take_damage(&mut m, amount, None);
                self.entity_map.insert(target, Entity::Minecart(m));
                hit
            }
            Some(Entity::Boat(_)) => {
                let Some(Entity::Boat(mut b)) = self.entity_map.get(&target).cloned() else { unreachable!() };
                let hit = self.boat_take_damage(&mut b, amount, None);
                self.entity_map.insert(target, Entity::Boat(b));
                hit
            }
            Some(Entity::Hanging(_)) => {
                let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = self.hanging_take_damage(&mut h, None);
                self.entity_map.insert(target, Entity::Hanging(h));
                hit
            }
            Some(Entity::FallingBlock(_)) | Some(Entity::PrimedTnt(_)) => {
                let b = self.entity_map.get_mut(&target).expect("entity").base_mut();
                if !b.invulnerable {
                    b.damaged = true;
                }
                false
            }
            // ProjectileEntity.takeDamage(MAGIC, amount) of a ghast's fireball: marked damaged; the source has no attacker, so false
            // (a small fireball and a skull refuse; neither collides)
            Some(Entity::Fireball(_)) => {
                let Some(Entity::Fireball(f)) = self.entity_map.get_mut(&target) else { unreachable!() };
                Self::fireball_take_damage(f, None, 0)
            }
            // (the rest has no collision box, so no skull hits it; the target is in the map: the skull's hit found it there)
            other => panic!("magic damage to {other:?} is not ported"),
        }
    }

    /// `LivingEntity.addStatusEffect(instance)` of a living entity in the map (not the wither's, which refuses all).
    pub(super) fn entity_add_effect_by_id(&mut self, id: u64, inst: crate::entity::EffectInstance) {
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) => {
                let mut p = p.clone();
                self.player_add_effect(&mut p, inst);
                self.entity_map.insert(id, Entity::Player(p));
            }
            Some(Entity::PathMob(m)) if m.kind != MobKind::Wither => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                self.mob_add_effect(&mut m.living, inst);
                self.entity_map.insert(id, Entity::PathMob(m));
            }
            Some(Entity::Bat(_)) => {
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                self.mob_add_effect(&mut b.living, inst);
                self.entity_map.insert(id, Entity::Bat(b));
            }
            _ => {}
        }
    }

    /// `WitherEntity.takeDamage(source, amount)`'s refusals and bookkeeping, before the rest of the chain: false when the damage
    /// is refused (the entity is invulnerable, drowning, still being summoned, an arrow at half health, a non-player undead
    /// attacker); else the block breaking countdown starts and the charged skull counters grow.
    pub(super) fn wither_take_damage_gate(&mut self, e: &EntityBase, l: &mut LivingBase, drown: bool, arrow: bool, attacker: Option<Attacker>) -> bool {
        if e.invulnerable {
            return false;
        }
        if drown {
            return false;
        }
        if l.wither.as_ref().expect("a wither").invulnerability > 0 {
            return false;
        }
        if Self::wither_half_health(l) && arrow {
            return false;
        }
        if let Some(a) = attacker {
            // (`entity instanceof LivingEntity`: a shooterless arrow or fireball is its own attacker and is no living entity)
            if !a.player && a.living {
                // a living, non-player attacker of the same mob type (undead) is refused; the wither itself is undead
                let undead = if a.id == e.id {
                    true
                } else {
                    match self.entity_or_ghost(a.id) {
                        Some(Entity::PathMob(m)) => m.living.is_undead(),
                        Some(Entity::Bat(_)) | Some(Entity::Player(_)) => false,
                        other => panic!("a wither hurt by {other:?} is not ported"),
                    }
                };
                if undead {
                    return false;
                }
            }
        }
        let w = l.wither.as_mut().expect("a wither");
        if w.block_breaking_cooldown <= 0 {
            w.block_breaking_cooldown = 20;
        }
        for c in w.charged_skull_cooldowns.iter_mut() {
            *c += 3;
        }
        true
    }
}
