//! The old AI of the monsters that do not use goals (D133): `PathFinderMobEntity.aiTick` (the walk target from
//! `findTarget`, its path, `targetInSight`, the wandering path, following a path) and `MobEntity.aiTick` (random turns,
//! looking at a player within 8), for spiders and endermen; the slime's own `aiTick` and landing; the enderman's
//! `mobTick` (carrying blocks, teleporting, hurt by rain) and stare.
//!
//! Not ported (panics): a spider's or enderman's target other than a player; an enderman hurt by a projectile or taking
//! damage from anything but water (`takeDamage` overrides), the slime's attack on a player (`onPlayerCollision`).
#![allow(clippy::manual_clamp, clippy::too_many_arguments, clippy::neg_cmp_op_on_partial_ord)]

use super::ai::{Navigation, Path};
use super::*;
use crate::entity::{EnderState, Entity, EntityBase, LivingBase, MobBase, MobKind, PathMob, SlimeState};
use crate::math_helper::{floor_d, sqrt_d, wrap_degrees_f};

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `World.getNearestPlayerToAttack(x, y, z, range)`: the closest player that is not invulnerable (creative) and alive;
    /// a sneaking one only within 0.8 of the range.
    pub(super) fn nearest_player_to_attack(&self, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        let mut best = -1.0f64;
        let mut found = None;
        for &id in &self.player_ids {
            let Some(Entity::Player(p)) = self.entity_map.get(&id) else { continue };
            if !p.abilities.invulnerable && !p.base.removed && p.living.health > 0.0 {
                let (dx, dy, dz) = (p.base.x - x, p.base.y - y, p.base.z - z);
                let d = dx * dx + dy * dy + dz * dz;
                let mut r = range;
                if p.base.sneaking {
                    r *= 0.8f32 as f64;
                }
                if (range < 0.0 || d < r * r) && (best == -1.0 || d < best) {
                    best = d;
                    found = Some(id);
                }
            }
        }
        found
    }

    /// `MobEntity.lookAt(target, maxYawChange, maxPitchChange)`.
    pub(super) fn mob_look_at(&mut self, e: &mut EntityBase, l: &mut LivingBase, target: u64, max_yaw: f32, max_pitch: f32) {
        let Some((tx, ty, tz, eye, min_y, _)) = self.target_body(target) else { return };
        let dx = tx - e.x;
        let dz = tz - e.z;
        let own_eye = e.y + l.eye_height(e) as f64;
        let dy = if self.target_is_living(target) {
            ty + eye as f64 - own_eye
        } else {
            let max = self.entity_or_ghost(target).expect("the target").base().shape.max_y;
            (min_y + max) / 2.0 - own_eye
        };
        let h = sqrt_d(dx * dx + dz * dz) as f64;
        let yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / PI_F) as f32 - 90.0f32;
        let pitch = (-(mc_jvm::strict_trig::atan2(dy, h) * 180.0 / PI_F)) as f32;
        l.pitch = super::mobs::clamp_and_wrap(l.pitch, pitch, max_pitch);
        e.yaw = super::mobs::clamp_and_wrap(e.yaw, yaw, max_yaw);
    }

    fn target_is_living(&self, id: u64) -> bool {
        matches!(self.entity_or_ghost(id), Some(Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)))
    }

    /// `World.findPath(entity, target, 16.0F, true, false, false, true)`.
    pub(super) fn old_path_to_entity(&mut self, e: &EntityBase, l: &LivingBase, target: u64) -> Option<Path> {
        self.old_path_to_entity_range(e, l, target, 16.0)
    }

    /// The same search with another range (Dynamic Mob Difficulty: 16 plus the detection bonus of the target's level).
    pub(super) fn old_path_to_entity_range(&mut self, e: &EntityBase, l: &LivingBase, target: u64, range: f32) -> Option<Path> {
        let (tx, _, tz, _, min_y, _) = self.target_body(target)?;
        // DEEP-HUNT: a hunting spider looks further (its search stops at a budget)
        let range = if self.hunting { range.max(super::deep_hunt::HUNT_PATH_RANGE) } else { range };
        let mut nav = Navigation::new();
        nav.can_swim = true;
        self.find_path_to_entity(e, l.in_water, &nav, (tx, min_y, tz), range, 3)
    }

    /// `getNearestPlayerToAttack` of the old AI's `findTarget`s: with the Dynamic Mob Difficulty detection bonus when `detect`.
    fn old_nearest_player(&self, detect: bool, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        if detect {
            self.dmd_nearest_player(x, y, z, range)
        } else {
            self.nearest_player_to_attack(x, y, z, range)
        }
    }

    /// `PathFinderMobEntity.findTarget()` of a spider or an enderman.
    fn old_find_target(&mut self, e: &EntityBase, l: &mut LivingBase, kind: MobKind, ender: &mut EnderState, pigman: &crate::entity::PigmanState, detect: bool) -> Option<u64> {
        // (ST-5) a passive or neutral variant never looks for a target of its own
        if l.variant.as_ref().is_some_and(|t| t.active && (t.ai == mc_content::entities::Ai::Passive || (t.ai == mc_content::entities::Ai::Neutral && kind != MobKind::ZombiePigman))) {
            return None;
        }
        match kind {
            // ZombiePigmanEntity.findTarget: nothing until it is angry, then MonsterEntity.findTarget
            MobKind::ZombiePigman => {
                if pigman.anger == 0 {
                    return None;
                }
                let p = self.old_nearest_player(detect, e.x, e.y, e.z, 16.0)?;
                if self.mob_can_see(e, l, p) {
                    Some(p)
                } else {
                    None
                }
            }
            // MonsterEntity.findTarget: the nearest player within 16 that it sees
            MobKind::Blaze => {
                let p = self.old_nearest_player(detect, e.x, e.y, e.z, 16.0)?;
                if self.mob_can_see(e, l, p) {
                    Some(p)
                } else {
                    None
                }
            }
            // (VOX-CLERIC-SUMMON: a spectral minion takes its target from its cleric's village, never a player of its own accord)
            MobKind::Spider | MobKind::CaveSpider if l.minion => None,
            MobKind::Spider | MobKind::CaveSpider => {
                // VOX-GUARD-FIGHT-3 (P19-V4): a spider of a village siege goes for the villagers and guards as a zombie does (a raider: only them; a hunter: after the players)
                let siege = if self.vox.is_some() { self.vox_siege_mob_focus(e.id) } else { None };
                if siege == Some(crate::vox_ext::threat::siege::Focus::Raider) {
                    return self.vox_siege_spider_villager(e, l);
                }
                let b = self.entity_brightness(e);
                let found = if b < 0.5f32 { self.old_nearest_player(detect, e.x, e.y, e.z, 16.0) } else { None };
                if found.is_none() && siege.is_some() {
                    return self.vox_siege_spider_villager(e, l);
                }
                // DEEP-HUNT: a spider in the Deep goes for a player in the Deep within 32, lit or not, in view or not
                if found.is_none() && self.hunting && (e.ticks.wrapping_add(e.id as i32) & 3) == 0 {
                    return self.deep_hunt_player(e.x, e.y, e.z, super::deep_hunt::HUNT_RANGE);
                }
                found
            }
            // SilverfishEntity.findTarget: the nearest player within 8 (no line of sight needed)
            MobKind::Silverfish => self.old_nearest_player(detect, e.x, e.y, e.z, 8.0),
            MobKind::Enderman => {
                let p = self.nearest_player_to_attack(e.x, e.y, e.z, 64.0)?;
                if self.enderman_looked_at_by(e, p) {
                    ender.attacked_by_player = true;
                    if ender.ticks_since_creepy_sound == 0 {
                        // world.playSound((Entity) player, "mob.endermen.stare", 1, 1): the cast picks the overload that
                        // excludes nobody; the position is the entity's (y less its eyeHeight field, 0 for a server player)
                        let Some(Entity::Player(pl)) = self.entity_map.get(&p) else { unreachable!() };
                        let (x, y, z) = (pl.base.x, pl.base.y - pl.base.eye_height as f64, pl.base.z);
                        self.entity_notify(EntityEvent::Sound { name: "mob.endermen.stare", x, y, z, volume: 1.0, pitch: 1.0, except: None });
                    }
                    let t = ender.ticks_since_creepy_sound;
                    ender.ticks_since_creepy_sound += 1;
                    if t == 5 {
                        ender.ticks_since_creepy_sound = 0;
                        l.set_ender_angry(true);
                        return Some(p);
                    }
                } else {
                    ender.ticks_since_creepy_sound = 0;
                }
                let _ = l;
                None
            }
            // (NP3, D: `old_ai_tick` runs for the kinds with `ai_enabled` false that are not slimes, ghasts or squids: the pigman, the
            // blaze, the spiders, the silverfish and the enderman, all above)
            other => panic!("the old AI's findTarget of a {other:?} is not ported"),
        }
    }

    /// `EndermanEntity.isLookedAtBy(player)`.
    fn enderman_looked_at_by(&mut self, e: &EntityBase, player: u64) -> bool {
        let Some(Entity::Player(p)) = self.entity_map.get(&player) else { return false };
        if p.equipment(4).is_some_and(|s| s.id == 86) {
            return false;
        }
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        let (px, py, pz) = (p.base.x, p.base.y, p.base.z);
        // (`getLookVector(1.0F)` and its `normalize`, the vector to the enderman and its `normalize`: four vectors from the pool)
        self.vec3_pool.create_n(4);
        let d2r = (std::f64::consts::PI / 180.0) as f32;
        let pi = std::f32::consts::PI;
        let c = crate::math_helper::cos(-yaw * d2r - pi);
        let s = crate::math_helper::sin(-yaw * d2r - pi);
        let cp = -crate::math_helper::cos(-pitch * d2r);
        let sp = crate::math_helper::sin(-pitch * d2r);
        let look = (( s * cp) as f64, sp as f64, (c * cp) as f64);
        let norm = |v: (f64, f64, f64)| {
            let len = sqrt_d(v.0 * v.0 + v.1 * v.1 + v.2 * v.2) as f64;
            if len < 1.0E-4 {
                (0.0, 0.0, 0.0)
            } else {
                (v.0 / len, v.1 / len, v.2 / len)
            }
        };
        let look = norm(look);
        let dir = (e.x - px, e.shape.min_y + (e.height / 2.0f32) as f64 - (py + 1.62f32 as f64), e.z - pz);
        let len = sqrt_d(dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2) as f64;
        let dir = norm(dir);
        let dot = look.0 * dir.0 + look.1 * dir.1 + look.2 * dir.2;
        if dot > 1.0 - 0.025 / len {
            // player.canSee(this)
            let from = (px, py + 1.62f32 as f64, pz);
            let to = (e.x, e.y + (e.height * 0.85f32) as f64, e.z);
            // (the two end points of `player.canSee(this)`)
            self.vec3_pool.create_n(2);
            self.ray_trace(from, to).is_none()
        } else {
            false
        }
    }

    /// `MonsterEntity.targetInSight(target, distance)` (and a spider's leap over it).
    #[allow(clippy::too_many_arguments)]
    fn old_target_in_sight(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, kind: MobKind, ender: &mut EnderState, pigman: &mut crate::entity::PigmanState, silverfish_delay: &mut i32, blaze: &mut crate::entity::BlazeState, stopped_moving: &mut bool, target: u64, distance: f32) {
        if kind == MobKind::Blaze {
            self.blaze_target_in_sight(e, l, m, blaze, stopped_moving, target, distance);
            return;
        }
        if kind == MobKind::Silverfish {
            // SilverfishEntity.targetInSight: within 1.2 and overlapping vertically
            let Some((_, _, _, _, t_min_y, _)) = self.target_body(target) else { return };
            let t_max_y = self.entity_or_ghost(target).expect("a target body").base().shape.max_y;
            if l.attack_timer <= 0 && distance < 1.2f32 && t_max_y > e.shape.min_y && t_min_y < e.shape.max_y {
                l.attack_timer = 20;
                self.monster_try_damage(e, l, &mut super::reinforce::MonsterParts { mob: &mut *m, ender: Some(&mut *ender), pigman: Some(&mut *pigman), silverfish_delay: Some(&mut *silverfish_delay) }, kind, target);
            }
            return;
        }
        if matches!(kind, MobKind::Spider | MobKind::CaveSpider) {
            let b = self.entity_brightness(e);
            // (DEEP-HUNT: a hunting spider does not lose interest in the light)
            if b > 0.5f32 && !self.hunting && !l.minion && l.random.next_int_bounded(100) == 0 {
                m.walk_target = None;
                return;
            }
            if distance > 2.0f32 && distance < 6.0f32 && l.random.next_int_bounded(10) == 0 {
                if e.on_ground {
                    let (tx, _, tz, ..) = self.target_body(target).expect("a target body");
                    let dx = tx - e.x;
                    let dz = tz - e.z;
                    let len = sqrt_d(dx * dx + dz * dz) as f64;
                    e.velocity_x = dx / len * 0.5 * 0.8f32 as f64 + e.velocity_x * 0.2f32 as f64;
                    e.velocity_z = dz / len * 0.5 * 0.8f32 as f64 + e.velocity_z * 0.2f32 as f64;
                    e.velocity_y = 0.4f32 as f64;
                }
                return;
            }
        }
        // MonsterEntity.targetInSight
        let Some((_, _, _, _, t_min_y, _)) = self.target_body(target) else { return };
        let t_max_y = self.entity_or_ghost(target).expect("a target body").base().shape.max_y;
        if l.attack_timer <= 0 && distance < 2.0f32 && t_max_y > e.shape.min_y && t_min_y < e.shape.max_y {
            l.attack_timer = 20;
            self.monster_try_damage(e, l, &mut super::reinforce::MonsterParts { mob: &mut *m, ender: Some(&mut *ender), pigman: Some(&mut *pigman), silverfish_delay: Some(&mut *silverfish_delay) }, kind, target);
        }
    }

    /// `PathFinderMobEntity.aiTick()` of a spider or an enderman.
    pub(super) fn old_ai_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, kind: MobKind, ender: &mut EnderState, pigman: &mut crate::entity::PigmanState, silverfish_delay: &mut i32, blaze: &mut crate::entity::BlazeState, path: &mut Option<Path>, fast_cooldown: &mut i32, dmd: &mut Option<crate::dmd_ext::DmdMobState>) {
        // Dynamic Mob Difficulty: the bonuses of the target the mob has now (a revenge target, an angry pigman), then of the one it finds
        if let Some(st) = dmd.as_mut() {
            self.dmd_reconcile(l, st, m.walk_target);
        }
        if *fast_cooldown > 0 {
            *fast_cooldown -= 1;
            assert!(*fast_cooldown != 0, "a fleeing mob's speed bonus ending is not ported");
        }
        // DEEP-HUNT: a hunting spider re-plans towards a far or unseen target on a cadence (the old AI searches every tick while it has no path)
        let hunting = self.hunting;
        if hunting && m.hunt_cd > 0 {
            m.hunt_cd -= 1;
        }
        // stoppedMoving = hasStoppedMoving() (false); a blaze's targetInSight sets it
        let mut stopped_moving = false;
        if m.walk_target.is_none() {
            // Dynamic Mob Difficulty (design 4.1): the search honours the detection bonus of each player's level
            let detect = self.dmd_detects(dmd.as_ref());
            m.walk_target = self.old_find_target(e, l, kind, ender, pigman, detect);
            if let Some(st) = dmd.as_mut() {
                self.dmd_reconcile(l, st, m.walk_target);
            }
            if let Some(t) = m.walk_target {
                let range = 16.0 + dmd.map_or(0.0, |s| s.detection) as f32;
                // DMD-AI: the first search of a pursuit is made in the approach mode (a hunting spider keeps its own)
                let ai = if hunting { None } else { self.dmd_ai_cfg(dmd.as_ref()) };
                *path = match (ai, dmd.as_mut()) {
                    (Some(cfg), Some(st)) => self.dmd_old_search(e, l, st, cfg, t, range),
                    _ => self.old_path_to_entity_range(e, l, t, range),
                };
                if hunting {
                    m.hunt_cd = super::deep_hunt::HUNT_REPLAN + (e.id & 7) as i32;
                }
            }
        } else if self.entity_alive(m.walk_target.expect("some")) {
            let t = m.walk_target.expect("some");
            let (tx, ty, tz, ..) = self.target_body(t).expect("an alive target has a body");
            let (dx, dy, dz) = ((e.x - tx) as f32, (e.y - ty) as f32, (e.z - tz) as f32);
            let distance = sqrt_d((dx * dx + dy * dy + dz * dz) as f64);
            if self.mob_can_see(e, l, t) {
                self.old_target_in_sight(e, l, m, kind, ender, pigman, silverfish_delay, blaze, &mut stopped_moving, t, distance);
            }
        } else {
            m.walk_target = None;
            if let Some(st) = dmd.as_mut() {
                self.dmd_reconcile(l, st, None);
            }
        }
        // DMD-AI (plan 2.1, 2.3): a mob with a target pursues on the cadence of its own stream and waits at the approach point (no 1 in 20 re-path,
        // no 1 in 100 drop, no random turns); `pursue` is the setting then
        let pursue = if hunting || stopped_moving || m.walk_target.is_none() { None } else { self.dmd_ai_cfg(dmd.as_ref()) };
        let walk_target = if pursue.is_some() {
            None
        } else {
            match m.walk_target {
                Some(t) if !stopped_moving && !(path.is_some() && l.random.next_int_bounded(20) != 0) => Some(t),
                _ => None,
            }
        };
        if let (Some(cfg), Some(t), Some(st)) = (pursue, m.walk_target, dmd.as_mut()) {
            self.dmd_old_pursue(e, l, st, cfg, t, 16.0 + st.detection as f32, path);
        } else if let Some(t) = walk_target {
            let mut cd = m.hunt_cd;
            if !hunting || self.hunt_gate_cd(e, l, &mut cd, t) != super::deep_hunt::HuntGate::Hold {
                *path = self.old_path_to_entity_range(e, l, t, 16.0 + dmd.map_or(0.0, |s| s.detection) as f32);
            }
            m.hunt_cd = cd;
        } else {
            // the wandering path: a new one on 1 tick in 180 (none yet) or 120, unless away from players for 100 ticks
            let rolled = !stopped_moving && ((path.is_none() && l.random.next_int_bounded(180) == 0) || l.random.next_int_bounded(120) == 0 || *fast_cooldown > 0);
            if rolled && l.far_from_player_ticks < 100 {
                self.old_ai_update_wandering_path(e, l, kind, path);
            }
        }
        let feet = floor_d(e.shape.min_y + 0.5);
        let in_water = l.in_water;
        let in_lava = self.is_in_lava(e);
        l.pitch = 0.0;
        if path.is_some() && (pursue.is_some() || l.random.next_int_bounded(100) != 0) {
            let width2 = (e.width * 2.0f32) as f64;
            let p = path.as_mut().expect("some");
            // (`path.getCurrentPos(this)`, again after each `advance()`: a vector from the pool each)
            self.vec3_pool.create_n(1);
            let mut cur = Some(p.pos(e.width, p.current));
            while let Some((cx, _cy, cz)) = cur {
                let (dx, dy, dz) = (cx - e.x, 0.0, cz - e.z);
                if !(dx * dx + dy * dy + dz * dz < width2 * width2) {
                    break;
                }
                p.current += 1;
                if p.is_done() {
                    cur = None;
                    *path = None;
                    break;
                }
                self.vec3_pool.create_n(1);
                cur = Some(p.pos(e.width, p.current));
            }
            l.jumping = false;
            if let Some((cx, cy, cz)) = cur {
                let dx = cx - e.x;
                let dz = cz - e.z;
                let dy = cy - feet as f64;
                let target = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / PI_F) as f32 - 90.0f32;
                let mut turn = wrap_degrees_f(target - e.yaw);
                l.forward_speed = l.speed_attribute() as f32;
                if turn > 30.0f32 {
                    turn = 30.0f32;
                }
                if turn < -30.0f32 {
                    turn = -30.0f32;
                }
                e.yaw += turn;
                if let (true, Some(t)) = (stopped_moving, m.walk_target) {
                    // strafing: face the target, move sideways and forwards by the angle between the two headings
                    let (tx, _, tz, ..) = self.target_body(t).expect("a target body");
                    let (dx, dz) = (tx - e.x, tz - e.z);
                    let before = e.yaw;
                    e.yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / PI_F) as f32 - 90.0f32;
                    let a = (before - e.yaw + 90.0f32) * std::f32::consts::PI / 180.0f32;
                    l.sideways_speed = -crate::math_helper::sin(a) * l.forward_speed * 1.0f32;
                    l.forward_speed = crate::math_helper::cos(a) * l.forward_speed * 1.0f32;
                }
                if dy > 0.0 {
                    l.jumping = true;
                }
            }
            if let Some(t) = m.walk_target {
                self.mob_look_at(e, l, t, 30.0, 30.0);
            }
            if e.colliding_horizontally && path.is_none() {
                l.jumping = true;
            }
            if l.random.next_float() < 0.8f32 && (in_water || in_lava) {
                l.jumping = true;
            }
        } else if let (Some(_), Some(t)) = (pursue, m.walk_target) {
            self.dmd_old_hold(e, l, t);
            *path = None;
        } else {
            self.mob_ai_tick(e, l, m, if kind == MobKind::Slime { 0.0 } else { 40.0 });
            *path = None;
        }
    }

    /// `MobEntity.aiTick()` (with `LivingEntity.aiTick`'s counter): the despawn check, a look at a player within 8 or a
    /// random turn.
    pub(super) fn mob_ai_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, pitch_speed: f32) {
        l.far_from_player_ticks += 1;
        l.sideways_speed = 0.0;
        l.forward_speed = 0.0;
        self.check_despawn(e, l);
        let range = 8.0f32;
        if l.random.next_float() < 0.02f32 {
            match self.nearest_player(e.x, e.y, e.z, range as f64) {
                Some(p) => {
                    m.look_target = Some(p);
                    m.look_timer = 10 + l.random.next_int_bounded(20);
                }
                None => l.rotation_speed = (l.random.next_float() - 0.5f32) * 20.0f32,
            }
        }
        if let Some(t) = m.look_target {
            self.mob_look_at(e, l, t, 10.0, pitch_speed);
            let timer = m.look_timer;
            m.look_timer -= 1;
            let gone = match self.entity_map.get(&t) {
                Some(o) => {
                    let b = o.base();
                    let (dx, dy, dz) = (b.x - e.x, b.y - e.y, b.z - e.z);
                    b.removed || dx * dx + dy * dy + dz * dz > (range * range) as f64
                }
                None => true,
            };
            if timer <= 0 || gone {
                m.look_target = None;
            }
        } else {
            if l.random.next_float() < 0.05f32 {
                l.rotation_speed = (l.random.next_float() - 0.5f32) * 20.0f32;
            }
            e.yaw += l.rotation_speed;
            l.pitch = 0.0;
        }
        let in_water = l.in_water;
        let in_lava = self.is_in_lava(e);
        if in_water || in_lava {
            l.jumping = l.random.next_float() < 0.8f32;
        }
    }

    /// [`World::old_ai_update_wandering_path`] for the silverfish's hiding code.
    pub(super) fn old_ai_update_wandering_path_pub(&mut self, e: &mut EntityBase, l: &mut LivingBase, kind: MobKind, path: &mut Option<Path>) {
        self.old_ai_update_wandering_path(e, l, kind, path);
    }

    /// `PathFinderMobEntity.updateWanderingPath`: 10 random spots within 6 (x, z) and 3 (y), the most favoured (strictly
    /// better), a path to it of range 10 (doors passable, not floating, swimming).
    fn old_ai_update_wandering_path(&mut self, e: &mut EntityBase, l: &mut LivingBase, kind: MobKind, path: &mut Option<Path>) {
        let mut found = None;
        let mut best = -99999.0f32;
        for _ in 0..10 {
            let x = floor_d(e.x + l.random.next_int_bounded(13) as f64 - 6.0);
            let y = floor_d(e.y + l.random.next_int_bounded(7) as f64 - 3.0);
            let z = floor_d(e.z + l.random.next_int_bounded(13) as f64 - 6.0);
            // MonsterEntity.getPathfindingFavor: 0.5 - brightness (a silverfish prefers the spot above stone)
            let f = if kind == MobKind::Silverfish && self.get_block(x, y - 1, z) == 1 { 10.0f32 } else { self.monster_pathfinding_favor(x, y, z) };
            if f > best {
                best = f;
                found = Some((x, y, z));
            }
        }
        if let Some((x, y, z)) = found {
            let mut nav = Navigation::new();
            nav.can_swim = true;
            *path = self.find_path_to(e, l.in_water, &nav, x, y, z, 10.0, 3);
        }
    }

    /// `getSoundName()` of a slime or a magma cube.
    fn slime_sound_name(s: &SlimeState) -> &'static str {
        match (s.magma, s.size > 1) {
            (false, true) => "mob.slime.big",
            (false, false) => "mob.slime.small",
            (true, true) => "mob.magmacube.big",
            (true, false) => "mob.magmacube.small",
        }
    }

    /// `SlimeEntity.aiTick()`.
    pub(super) fn slime_ai_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, s: &mut SlimeState) {
        // (MobEntity.aiTick is not called: the counter is not advanced)
        self.check_despawn(e, l);
        let player = self.nearest_player_to_attack(e.x, e.y, e.z, 16.0);
        if let Some(p) = player {
            self.mob_look_at(e, l, p, 10.0, 20.0);
        }
        let _ = m;
        let jump = e.on_ground && {
            let t = s.jump_timer;
            s.jump_timer -= 1;
            t <= 0
        };
        if jump {
            // getTicksUntilNextJump(): a magma cube's is four times the slime's
            s.jump_timer = l.random.next_int_bounded(20) + 10;
            if s.magma {
                s.jump_timer *= 4;
            }
            if player.is_some() {
                s.jump_timer /= 3;
            }
            l.jumping = true;
            if s.size > 0 {
                let name = Self::slime_sound_name(s);
                let pitch = ((l.random.next_float() - l.random.next_float()) * 0.2f32 + 1.0f32) * 0.8f32;
                self.living_sound(e, name, 0.4f32 * s.size as f32, pitch);
            }
            l.sideways_speed = 1.0f32 - l.random.next_float() * 2.0f32;
            l.forward_speed = s.size as f32; // 1 * getSize()
        } else {
            l.jumping = false;
            if e.on_ground {
                l.sideways_speed = 0.0;
                l.forward_speed = 0.0;
            }
        }
    }

    /// The landing of `SlimeEntity.tick()` after `super.tick()` (`was_on_ground` from before it): the particles' draws
    /// and the landing sound of a big slime.
    pub(super) fn slime_landing(&mut self, e: &mut EntityBase, l: &mut LivingBase, s: &mut SlimeState, was_on_ground: bool) {
        if e.on_ground && !was_on_ground {
            let size = s.size;
            // `addParticle(getParticleType(), x + sin(a) * size * 0.5F * r, minY, z + cos(a) * size * 0.5F * r, 0, 0, 0)`, size * 8 times: a
            // slime's own "slime", a magma cube's "flame" (a client shows them)
            for _ in 0..size * 8 {
                let a = l.random.next_float() * std::f32::consts::PI * 2.0f32;
                let r = l.random.next_float() * 0.5f32 + 0.5f32;
                let dx = crate::math_helper::sin(a) * size as f32 * 0.5f32 * r;
                let dz = crate::math_helper::cos(a) * size as f32 * 0.5f32 * r;
                self.client_particle(super::client_ticks::ClientParticle {
                    name: if s.magma { "flame" } else { "slime" }.into(),
                    pos: (e.x + dx as f64, e.shape.min_y, e.z + dz as f64),
                    vel: (0.0, 0.0, 0.0),
                });
            }
            // makesLandSound(): size above 2; a magma cube always
            if size > 2 || s.magma {
                let name = Self::slime_sound_name(s);
                let pitch = ((l.random.next_float() - l.random.next_float()) * 0.2f32 + 1.0f32) / 0.8f32;
                self.living_sound(e, name, 0.4f32 * size as f32, pitch);
            }
            s.target_stretch = -0.5f32;
        } else if !e.on_ground && was_on_ground {
            s.target_stretch = 1.0f32;
        }
        // updateStretch()
        s.target_stretch *= 0.6f32;
    }

    /// The start of `SlimeEntity.tick()`: the stretch eases to its target, and `lastStretch` is the new value (so the renderer's
    /// interpolation between the two is constant - the original's own quirk).
    pub(super) fn slime_stretch_pre(s: &mut SlimeState) {
        s.stretch += (s.target_stretch - s.stretch) * 0.5f32;
        s.last_stretch = s.stretch;
    }

    /// `ZombiePigmanEntity.tick()` before `super.tick()`: the attacking speed boost (operation 0, 0.45) follows the walk
    /// target; the angry sound plays when its delay runs out.
    pub(super) fn pigman_tick_pre(&mut self, c: &mut PathMob) {
        const PIGMAN_BOOST_ID: (i64, i64) = (0x49455A497EC545BAu64 as i64, 0xB8863B90B23A1718u64 as i64);
        let (l, m) = (&mut c.living, &c.mob);
        if c.pigman.last_target != m.walk_target {
            l.speed_mods.retain(|x| x.id != PIGMAN_BOOST_ID);
            if m.walk_target.is_some() {
                l.speed_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Attacking speed boost"), amount: 0.45, operation: 0, id: PIGMAN_BOOST_ID });
            }
            l.speed_dirty = true;
        }
        c.pigman.last_target = m.walk_target;
        if c.pigman.sound_delay > 0 {
            c.pigman.sound_delay -= 1;
            if c.pigman.sound_delay == 0 {
                let r = &c.living.random;
                let pitch = ((r.next_float() - r.next_float()) * 0.2f32 + 1.0f32) * 1.8f32;
                // (getSoundVolume() * 2.0F; not a baby's pitch: the pitch above is the call's own)
                self.living_sound(&c.base, "mob.zombiepig.zpigangry", 1.0f32 * 2.0f32, pitch);
            }
        }
    }

    /// `ZombiePigmanEntity.getAngryTo(target)`: it walks to the target, angry for 400 to 799 ticks, the sound after a delay.
    pub(super) fn pigman_get_angry(c: &mut PathMob, target: u64) {
        Self::pigman_get_angry_parts(&mut c.living, &mut c.mob, &mut c.pigman, target);
    }

    /// [`World::pigman_get_angry`] on the parts of the pigman.
    pub(super) fn pigman_get_angry_parts(l: &mut LivingBase, mob: &mut MobBase, pigman: &mut crate::entity::PigmanState, target: u64) {
        mob.walk_target = Some(target);
        pigman.anger = 400 + l.random.next_int_bounded(400);
        pigman.sound_delay = l.random.next_int_bounded(40);
    }

    /// `ZombiePigmanEntity.takeDamage` before `super.takeDamage`: a player attacker angers every pigman within 32 blocks
    /// of this one (in the world's entity lists; each draws its own Random), then this one.
    pub(super) fn pigman_anger_around(&mut self, c: &mut PathMob, attacker: u64) {
        self.pigman_anger_around_parts(&c.base, &mut c.living, &mut c.mob, &mut c.pigman, attacker);
    }

    /// [`World::pigman_anger_around`] on the parts of the pigman (a pigman that is being ticked, hurt by a player's thorns).
    pub(super) fn pigman_anger_around_parts(&mut self, e: &EntityBase, l: &mut LivingBase, mob: &mut MobBase, pigman: &mut crate::entity::PigmanState, attacker: u64) {
        let grown = e.shape.grown(32.0, 32.0, 32.0);
        let ids: Vec<u64> = self
            .entity_order
            .iter()
            .copied()
            .filter(|id| *id != e.id)
            .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(o)) if o.kind == MobKind::ZombiePigman && o.base.in_chunk && o.base.shape.intersects(&grown)))
            .collect();
        for id in ids {
            if let Some(Entity::PathMob(o)) = self.entity_map.get_mut(&id) {
                Self::pigman_get_angry(o, attacker);
            }
        }
        Self::pigman_get_angry_parts(l, mob, pigman, attacker);
    }

    /// `Entity.isInWaterOrRain()`.
    pub(super) fn entity_in_water_or_rain(&mut self, e: &EntityBase, l: &LivingBase) -> bool {
        l.in_water || self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z)) || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z))
    }

    /// `EndermanEntity.mobTick()` up to its `super.mobTick()` call.
    pub(super) fn enderman_mob_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, s: &mut EnderState) {
        let in_water_or_rain = |w: &mut World, e: &EntityBase, l: &LivingBase| w.entity_in_water_or_rain(e, l);
        if in_water_or_rain(self, e, l) {
            self.enderman_take_drowning(e, l, m);
        }
        if s.last_target != m.walk_target {
            // the attacking speed boost (operation 0, 6.2F) follows the target
            l.speed_mods.retain(|x| x.id != ENDER_BOOST_ID);
            if m.walk_target.is_some() {
                l.speed_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Attacking speed boost"), amount: 6.2f32 as f64, operation: 0, id: ENDER_BOOST_ID });
            }
            l.speed_dirty = true;
        }
        s.last_target = m.walk_target;
        // (the extension `enderman-griefing` off: no block is taken or put down, and no draw is made for it, as with mobGriefing off)
        if self.mob_griefing && self.enderman_griefing {
            if s.carried_block == 0 {
                if l.random.next_int_bounded(20) == 0 {
                    let x = floor_d(e.x - 2.0 + l.random.next_double() * 4.0);
                    let y = floor_d(e.y + l.random.next_double() * 3.0);
                    let z = floor_d(e.z - 2.0 + l.random.next_double() * 4.0);
                    let id = self.get_block(x, y, z);
                    if matches!(id, 2 | 3 | 12 | 13 | 37 | 38 | 39 | 40 | 46 | 81 | 82 | 86 | 103 | 110) {
                        s.carried_block = id;
                        s.carried_meta = self.get_block_metadata(x, y, z);
                        self.set_block_with_metadata(x, y, z, 0, 0, 3);
                    }
                }
            } else if l.random.next_int_bounded(2000) == 0 {
                let x = floor_d(e.x - 1.0 + l.random.next_double() * 2.0);
                let y = floor_d(e.y + l.random.next_double() * 2.0);
                let z = floor_d(e.z - 1.0 + l.random.next_double() * 2.0);
                let here = self.get_block(x, y, z);
                let below = self.get_block(x, y - 1, z);
                if here == 0 && below > 0 && block::by_id(below).is_some_and(|b| b.is_cube) {
                    self.set_block_with_metadata(x, y, z, s.carried_block, s.carried_meta, 3);
                    s.carried_block = 0;
                }
            }
        }
        // two portal particles: their twelve draws
        for _ in 0..2 {
            for _ in 0..6 {
                let _ = l.random.next_double();
            }
        }
        if self.ambient_darkness < 4 {
            let b = self.entity_brightness(e);
            if b > 0.5f32
                && self.has_sky_access(floor_d(e.x), floor_d(e.y), floor_d(e.z))
                && l.random.next_float() * 30.0f32 < (b - 0.4f32) * 2.0f32
            {
                m.walk_target = None;
                l.set_ender_angry(false);
                s.attacked_by_player = false;
                self.enderman_teleport(e, l);
            }
        }
        if in_water_or_rain(self, e, l) || e.on_fire_timer > 0 {
            m.walk_target = None;
            l.set_ender_angry(false);
            s.attacked_by_player = false;
            self.enderman_teleport(e, l);
        }
        if l.ender_angry && !s.attacked_by_player && l.random.next_int_bounded(100) == 0 {
            l.set_ender_angry(false);
        }
        l.jumping = false;
        if let Some(t) = m.walk_target {
            self.mob_look_at(e, l, t, 100.0, 100.0);
        }
        if !e.removed && l.health > 0.0 {
            if let Some(t) = m.walk_target {
                let is_player = matches!(self.entity_or_ghost(t), Some(Entity::Player(_)));
                let (dx, dy, dz) = {
                    let b = self.entity_or_ghost(t).unwrap_or_else(|| panic!("an enderman's walk target that was never in the world")).base();
                    (b.x - e.x, b.y - e.y, b.z - e.z)
                };
                let d2 = dx * dx + dy * dy + dz * dz;
                if is_player && self.enderman_looked_at_by(e, t) {
                    if d2 < 16.0 {
                        self.enderman_teleport(e, l);
                    }
                    s.target_far_away_ticks = 0;
                } else if d2 > 256.0 && {
                    let n = s.target_far_away_ticks;
                    s.target_far_away_ticks += 1;
                    n >= 30
                } && self.enderman_teleport_to_entity(e, l, t)
                {
                    s.target_far_away_ticks = 0;
                }
            } else {
                l.set_ender_angry(false);
                s.target_far_away_ticks = 0;
            }
        }
    }

    /// `takeDamage(DamageSource.DROWN, 1.0F)` of an enderman: `setAngry(true)`, then `MonsterEntity.takeDamage` (a hit
    /// clears the walk target: the source has no attacker).
    pub(super) fn enderman_take_drowning(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase) {
        l.set_ender_angry(true);
        if Self::living_take_damage(self, e, l, 1.0, true, true, None) {
            m.walk_target = None;
        }
    }

    /// `EndermanEntity.teleport()`: a random spot within 32 horizontally and vertically.
    pub(super) fn enderman_teleport(&mut self, e: &mut EntityBase, l: &mut LivingBase) -> bool {
        let x = e.x + (l.random.next_double() - 0.5) * 64.0;
        let y = e.y + (l.random.next_int_bounded(64) - 32) as f64;
        let z = e.z + (l.random.next_double() - 0.5) * 64.0;
        self.enderman_teleport_to(e, l, x, y, z)
    }

    /// `EndermanEntity.teleportTo(target)`: 16 blocks from the target along the line from it, jittered.
    fn enderman_teleport_to_entity(&mut self, e: &mut EntityBase, l: &mut LivingBase, target: u64) -> bool {
        let (tx, ty, tz, eye, ..) = self.target_body(target).expect("a target body");
        let _ = eye;
        // Vec3d(this.x - target.x, this.shape.minY + this.height / 2.0F - target.y + target.getEyeHeight(), this.z - target.z)
        let v = (e.x - tx, e.shape.min_y + (e.height / 2.0f32) as f64 - ty + eye as f64, e.z - tz);
        let len = sqrt_d(v.0 * v.0 + v.1 * v.1 + v.2 * v.2) as f64;
        let v = if len < 1.0E-4 { (0.0, 0.0, 0.0) } else { (v.0 / len, v.1 / len, v.2 / len) };
        let r = 16.0;
        let x = e.x + (l.random.next_double() - 0.5) * 8.0 - v.0 * r;
        let y = e.y + (l.random.next_int_bounded(16) - 8) as f64 - v.1 * r;
        let z = e.z + (l.random.next_double() - 0.5) * 8.0 - v.2 * r;
        self.enderman_teleport_to(e, l, x, y, z)
    }

    /// `EndermanEntity.teleportTo(x, y, z)`: sinks to a solid block below; the new spot must be free of collisions and
    /// liquid, else the enderman stays; 128 particle steps (their draws) and the portal sounds.
    fn enderman_teleport_to(&mut self, e: &mut EntityBase, l: &mut LivingBase, x: f64, y: f64, z: f64) -> bool {
        let (ox, oy, oz) = (e.x, e.y, e.z);
        e.x = x;
        e.y = y;
        e.z = z;
        let mut ok = false;
        let bx = floor_d(e.x);
        let mut by = floor_d(e.y);
        let bz = floor_d(e.z);
        // World.isChunkLoaded(x, y, z): false for a y outside the world
        if self.is_chunk_loaded_at(bx >> 4, bz >> 4) && self.bounds.contains_y(by) {
            let mut solid = false;
            while !solid && by > self.bounds.min_y {
                let id = self.get_block(bx, by - 1, bz);
                if id != 0 && block::by_id(id).is_some_and(|b| b.material.props().blocks_movement) {
                    solid = true;
                } else {
                    e.y -= 1.0;
                    by -= 1;
                }
            }
            if solid {
                e.set_position(e.x, e.y, e.z);
                let shape = e.shape;
                if self.get_collisions(&shape).is_empty() && !self.contains_liquid_pub(&shape) {
                    ok = true;
                }
            }
        }
        if !ok {
            e.set_position(ox, oy, oz);
            return false;
        }
        // the trail of 128 portal particles from the old spot to the new one: a client shows them, a server only draws their numbers
        for i in 0..128 {
            let t = i as f64 / (128 - 1) as f64;
            let r = &l.random;
            let vx = (r.next_float() - 0.5f32) * 0.2f32;
            let vy = (r.next_float() - 0.5f32) * 0.2f32;
            let vz = (r.next_float() - 0.5f32) * 0.2f32;
            let px = ox + (e.x - ox) * t + (r.next_double() - 0.5) * e.width as f64 * 2.0;
            let py = oy + (e.y - oy) * t + r.next_double() * e.height as f64;
            let pz = oz + (e.z - oz) * t + (r.next_double() - 0.5) * e.width as f64 * 2.0;
            if self.remote_mob_move {
                self.remote_particles.push(super::client_ticks::ClientParticle { name: "portal".into(), pos: (px, py, pz), vel: (vx as f64, vy as f64, vz as f64) });
            }
        }
        // (`world.playSound(oldX, oldY, oldZ, ...)` and the entity's own at the new place: both silent on a client, whose listener is empty)
        if !self.remote_mob_move {
            self.entity_notify(EntityEvent::Sound { name: "mob.endermen.portal", x: ox, y: oy, z: oz, volume: 1.0, pitch: 1.0, except: None });
        }
        self.living_sound(e, "mob.endermen.portal", 1.0, 1.0);
        true
    }
}

/// `ATTACK_SPEED_BOOST_UUID` = 020E0DFB-87AE-4653-9556-831010E291A0.
const ENDER_BOOST_ID: (i64, i64) = (0x020E_0DFB_87AE_4653_u64 as i64, 0x9556_8310_10E2_91A0_u64 as i64);
