//! VOX-CLERIC-SUMMON (user 2026-11-23, `docs/extensions/villagers/CLERIC-SUMMON.md`): a master cleric conjures spectral minions in a village fight (`vox_cleric_summon`).
//!
//! * WHEN: a master (level 5) cleric inside a village, while guards of that village fight a hostile mob or a siege is on, with a hostile within 28 blocks but none
//!   closer than 6 (the cleric casts from a safe distance: arms raised, particles, a sound; the villagers' own flee goals do the keeping away). One cast per 60 s.
//! * WHICH: two minions, three against a crowd of six or more, mixed by the threat ([`mix`]): zombie brutes against a melee crowd, skeleton archers against skeletons
//!   or enemies up high, a spider against fast runners.
//! * WHAT: the real mob kind with `LivingBase::minion` set: half the health, no drops or XP, no daylight burning, no pickup, not a monster for any scan (no guard, golem
//!   or alarm sees it), not counted for the mob caps, never saved (a chunk save skips it). It lives 30 s, or ends 3 s after nothing is left to fight (poof particles).
//! * TARGETS: its vanilla target goals are removed; every 10 ticks this module picks the nearest hostile mob, else a player on the village's aggressor list (a
//!   stranger that hit a villager or guard, `archers::vox_aggressor_active`). Never a villager, a guard, a golem, another minion or an innocent player.
//!
//! Nothing here runs with `vox-cleric-summon` off: the cleric hook is gated by the switch and the minion pass returns at once on an empty list.

use super::*;
use crate::entity::{Goal, PathMob, TargetSelector};
use crate::vox_ext::threat::Act;
use crate::vox_ext::types::flag;
use std::collections::HashMap;

/// The level of a master cleric (the top villager level).
pub const MASTER_LEVEL: i32 = 5;
/// A minion lives this many ticks (30 s).
pub const LIFETIME: i64 = 600;
/// A cleric casts again this many ticks after a conjuring (60 s).
pub const COOLDOWN: i64 = 1200;
/// The cast lasts this many ticks (arms raised, particles) before the minions appear.
pub const CAST_TICKS: i64 = 30;
/// A minion with nothing to fight for this many ticks (3 s) is gone.
pub const IDLE_END: i64 = 60;
/// The decision interval of a cleric and of the minion pass.
const EVERY: i64 = 10;
/// The cleric casts only with a hostile within this many blocks, none closer than [`SAFE_MIN`].
pub const ENEMY_RANGE: f64 = 28.0;
pub const SAFE_MIN: f64 = 6.0;
/// A minion looks for a target this far round it.
const SEEK: f64 = 20.0;
/// A hostile counts for the village when it is within this many blocks of the village's edge.
const EDGE: i32 = 24;

/// The kinds of minion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinionKind {
    /// A zombie brute: the melee for a crowd.
    Brute,
    /// A skeleton archer: for skeletons and enemies up high.
    Archer,
    /// A spider: for fast runners.
    Spider,
}

impl MinionKind {
    fn mob(self) -> MobKind {
        match self {
            MinionKind::Brute => MobKind::Zombie,
            MinionKind::Archer => MobKind::Skeleton,
            MinionKind::Spider => MobKind::Spider,
        }
    }
}

/// What the cleric sees of the hostiles round it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Threat {
    pub enemies: u32,
    /// Zombies, creepers, spiders and the like (the ones that come to melee).
    pub melee: u32,
    pub skeletons: u32,
    /// Hostiles three or more blocks above the cleric (a roof, a hill, a tower).
    pub high: u32,
    /// Spiders, silverfish and baby zombies.
    pub runners: u32,
}

/// The minions for a threat: two (three against six or more hostiles), an archer for skeletons or enemies up high, a spider for fast runners, a brute against a melee
/// crowd (three or more) and for the rest.
pub fn mix(t: &Threat) -> Vec<MinionKind> {
    let n = if t.enemies >= 6 { 3 } else { 2 };
    let mut out = Vec::with_capacity(3);
    if t.skeletons + t.high > 0 {
        out.push(MinionKind::Archer);
    }
    if t.runners > 0 {
        out.push(MinionKind::Spider);
    }
    if t.melee >= 3 {
        out.push(MinionKind::Brute);
    }
    while out.len() < n {
        out.push(MinionKind::Brute);
    }
    out.truncate(n);
    out
}

/// One live minion.
#[derive(Clone, Copy, Debug)]
pub struct Minion {
    /// The cleric that conjured it (entity id).
    pub owner: u64,
    /// The centre of the village it fights for.
    pub centre: (i32, i32, i32),
    /// The world time it is gone.
    pub expiry: i64,
    /// Since when it has had nothing to fight.
    pub idle_since: Option<i64>,
}

/// The minions and casts of a world (never saved).
#[derive(Clone, Debug, Default)]
pub struct MinionRt {
    pub live: HashMap<u64, Minion>,
    /// The world time each cleric (by UUID: a chunk that unloads and loads again gives the cleric a new entity id, not a new cooldown; audit 1124 S4) may cast again.
    pub cd: HashMap<(i64, i64), i64>,
    /// The world time each casting cleric (entity id) is done.
    pub casting: HashMap<u64, i64>,
}

/// A hostile mob a minion may fight (and a guard may be fighting): a living monster that is no minion, no enderman and no pigman (neutral until hit).
pub(super) fn is_enemy(m: &PathMob) -> bool {
    !m.base.removed
        && m.living.health > 0.0
        && !m.living.minion
        && super::super::targets::is_monster_kind(m.kind)
        && !matches!(m.kind, MobKind::Enderman | MobKind::ZombiePigman)
}

/// A hostile mob the minion of kind `of` may fight: [`is_enemy`], and no creeper for a melee minion (it would turn on the minion and blow up in the village; audit 1124 S2).
fn minion_foe(of: MobKind, m: &PathMob) -> bool {
    is_enemy(m) && (m.kind != MobKind::Creeper || of == MobKind::Skeleton)
}

/// What the cleric found: the village, the hostiles and where the nearest one is.
struct Scene {
    centre: (i32, i32, i32),
    threat: Threat,
    nearest: (f64, f64),
}

impl World {
    /// Every 10th tick of a cleric (called from `vox_villager_tick` with `vox-cleric-summon` on): a master cleric in a village fight casts, and a cast that is done
    /// conjures the minions.
    pub(in crate::world) fn vox_cleric_summon_tick(&mut self, _cfg: &std::sync::Arc<VoxConfig>, e: &EntityBase, ax: &mut AnimalCtx) {
        if (self.time + e.id as i64) % EVERY != 0 {
            return;
        }
        if ax.age < 0 || ax.vil.customer.is_some() {
            // (trading or a child: a cast in progress ends, the arms come down)
            if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::CASTING_NOW != 0) {
                self.vox_cast_end(e, ax);
            }
            return;
        }
        let Some((level, bandit, flags)) = ax.vil.vox.as_ref().map(|v| (v.level, v.bandit, v.flags)) else { return };
        let casting = flags & flag::CASTING_NOW != 0;
        if level < MASTER_LEVEL || bandit {
            if casting {
                self.vox_cast_end(e, ax);
            }
            return;
        }
        let now = self.time;
        let until = self.vox.as_ref().and_then(|v| v.rt.minions.casting.get(&e.id).copied());
        let ready = self.vox.as_ref().is_some_and(|v| v.rt.minions.cd.get(&e.uuid).is_none_or(|&t| now >= t));
        if until.is_none() && !ready {
            if casting {
                self.vox_cast_end(e, ax);
            }
            return;
        }
        let Some(sc) = self.vox_summon_scene(e) else {
            if casting || until.is_some() {
                self.vox_cast_end(e, ax);
            }
            return;
        };
        match until {
            None => {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.minions.casting.insert(e.id, now + CAST_TICKS);
                }
                super::schedule::vox_mut(ax).flags |= flag::CASTING_NOW;
                self.vox_cast_fx(e, "mob.witch.idle", 1.2);
            }
            Some(t) if now < t => self.vox_cast_fx(e, "", 1.0),
            Some(_) => {
                self.vox_cast_end(e, ax);
                let kinds = mix(&sc.threat);
                self.vox_conjure(e, &sc, &kinds);
                if let Some(v) = self.vox.as_mut() {
                    v.rt.minions.cd.insert(e.uuid, now + COOLDOWN);
                }
            }
        }
    }

    /// The cast is over (done or broken off): the arms come down.
    pub(in crate::world) fn vox_cast_end(&mut self, e: &EntityBase, ax: &mut AnimalCtx) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.minions.casting.remove(&e.id);
        }
        if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::CASTING_NOW != 0) {
            super::schedule::vox_mut(ax).flags &= !flag::CASTING_NOW;
        }
    }

    /// The sparks of the cast over the cleric's head (and a sound when `sound` is not empty).
    fn vox_cast_fx(&mut self, e: &EntityBase, sound: &'static str, pitch: f32) {
        self.entity_notify(crate::world::EntityEvent::Particle { name: "witchMagic", x: e.x, y: e.y + 1.9, z: e.z, ox: 0.35, oy: 0.35, oz: 0.35, speed: 0.1, count: 8 });
        if !sound.is_empty() {
            self.entity_notify(crate::world::EntityEvent::Sound { name: sound, x: e.x, y: e.y, z: e.z, volume: 1.0, pitch, except: None });
        }
    }

    /// Whether a village fight is on round the cleric and what it is made of: a hostile within 28 blocks (none within 6) that is near the village, and guards of the
    /// village fighting hostiles or a siege on.
    fn vox_summon_scene(&mut self, e: &EntityBase) -> Option<Scene> {
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let vi = self.vox_village_at(ex, ey, ez)?;
        let rec = self.vox.as_ref()?.villages.get(vi)?;
        let (centre, radius, siege) = (rec.center, rec.radius.max(16), rec.threat.act == Act::Strike);
        let near = self.vox_enemies_near((e.x, e.y, e.z), ENEMY_RANGE);
        let &(nid, nd2) = near.first()?;
        if nd2 < SAFE_MIN * SAFE_MIN {
            return None;
        }
        let Some(Entity::PathMob(nm)) = self.entity_map.get(&nid) else { return None };
        let reach = f64::from(radius + EDGE);
        if (nm.base.x - f64::from(centre.0)).powi(2) + (nm.base.z - f64::from(centre.2)).powi(2) > reach * reach {
            return None;
        }
        if !siege && !self.vox_guards_fighting(centre, radius) {
            return None;
        }
        let mut t = Threat::default();
        for &(id, _) in &near {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            t.enemies += 1;
            match m.kind {
                MobKind::Skeleton => t.skeletons += 1,
                MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish => t.runners += 1,
                MobKind::Zombie if m.living.baby => t.runners += 1,
                _ => {}
            }
            if matches!(m.kind, MobKind::Zombie | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish) {
                t.melee += 1;
            }
            if m.base.y >= e.y + 3.0 {
                t.high += 1;
            }
        }
        Some(Scene { centre, threat: t, nearest: (nm.base.x, nm.base.z) })
    }

    /// The hostile mobs within `r` blocks of a point (and 8 high), nearest first (squared distance, then id).
    fn vox_enemies_near(&self, p: (f64, f64, f64), r: f64) -> Vec<(u64, f64)> {
        let b = Aabb::new(p.0 - r, p.1 - 8.0, p.2 - r, p.0 + r, p.1 + 8.0, p.2 + r);
        let ids = self.entities_in_box_of_by(None, &b, section_class::MONSTER, |e| matches!(e, Entity::PathMob(m) if is_enemy(m)));
        let mut out: Vec<(u64, f64)> = ids
            .into_iter()
            .filter_map(|id| match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) => Some((id, (m.base.x - p.0).powi(2) + (m.base.z - p.2).powi(2))),
                _ => None,
            })
            .filter(|(_, d2)| *d2 <= r * r)
            .collect();
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }

    /// Whether a guard of the village (centre, radius) has a hostile mob as its target now.
    fn vox_guards_fighting(&self, centre: (i32, i32, i32), radius: i32) -> bool {
        let r = f64::from(radius.max(16) + 16);
        self.vox_villagers_near(f64::from(centre.0), f64::from(centre.1), f64::from(centre.2), r, 24.0).into_iter().any(|id| {
            let Some(Entity::PathMob(g)) = self.entity_map.get(&id) else { return false };
            let Some(v) = g.vil.vox.as_deref() else { return false };
            if v.guard.is_none() || v.bandit || g.living.health <= 0.0 {
                return false;
            }
            matches!(g.mob.attack_target.and_then(|t| self.entity_map.get(&t)), Some(Entity::PathMob(m)) if is_enemy(m))
        })
    }

    /// The first free standing cell of a column near `y`: air with air above and something under it (`None` when unloaded or nowhere).
    fn vox_minion_ground(&mut self, x: i32, y: i32, z: i32) -> Option<i32> {
        for dy in (-4..=2).rev() {
            let fy = y + dy;
            if self.vox_block(x, fy, z) == 0 && self.vox_block(x, fy + 1, z) == 0 && self.vox_block(x, fy - 1, z) != 0 {
                return Some(fy);
            }
        }
        None
    }

    /// The minions appear in a row in front of the cleric, towards the nearest hostile (a poof of portal sparks), and fight for `scene`'s village.
    fn vox_conjure(&mut self, e: &EntityBase, sc: &Scene, kinds: &[MinionKind]) {
        let (dx, dz) = (sc.nearest.0 - e.x, sc.nearest.1 - e.z);
        let len = (dx * dx + dz * dz).sqrt().max(1e-6);
        let (fx, fz) = (dx / len, dz / len);
        let (px, pz) = (-fz, fx);
        let yaw = (fz.atan2(fx).to_degrees() - 90.0) as f32;
        let n = kinds.len();
        for (i, &k) in kinds.iter().enumerate() {
            let lateral = (i as f64 - (n as f64 - 1.0) / 2.0) * 1.6;
            let (x, z) = (e.x + fx * 2.5 + px * lateral, e.z + fz * 2.5 + pz * lateral);
            let Some(y) = self.vox_minion_ground(crate::math_helper::floor_d(x), crate::math_helper::floor_d(e.y), crate::math_helper::floor_d(z)) else { continue };
            let m = self.vox_minion_build(k, (x, f64::from(y), z), yaw);
            let Some(id) = self.add_entity_id(Entity::PathMob(Box::new(m))) else { continue };
            if let Some(v) = self.vox.as_mut() {
                v.rt.minions.live.insert(id, Minion { owner: e.id, centre: sc.centre, expiry: self.time + LIFETIME, idle_since: None });
            }
            self.entity_notify(crate::world::EntityEvent::Particle { name: "portal", x, y: f64::from(y) + 1.0, z, ox: 0.3, oy: 0.6, oz: 0.3, speed: 0.4, count: 16 });
        }
        self.entity_notify(crate::world::EntityEvent::Sound { name: "mob.endermen.portal", x: e.x, y: e.y, z: e.z, volume: 0.8, pitch: 1.3, except: None });
    }

    /// A spectral minion of kind `k`: half health, no pickup, no vanilla targets, the goals of its kind without the village-walking and sun-fleeing ones, its melee
    /// attack on any target; a skeleton with a bow.
    pub(in crate::world) fn vox_minion_build(&mut self, k: MinionKind, at: (f64, f64, f64), yaw: f32) -> PathMob {
        let mut m = self.new_animal(k.mob(), at.0, at.1, at.2);
        World::set_position_and_angles(&mut m.base, &mut m.living, at.0, at.1, at.2, yaw, 0.0);
        m.living.head_yaw = yaw;
        m.living.body_yaw = yaw;
        m.living.minion = true;
        m.living.reinforcements = 0.0;
        // (a persistent mob is no despawn candidate and no mob-cap count: the vanilla rules for a named or leashed mob)
        m.living.persistent = true;
        m.living.can_despawn = false;
        m.living.pickup_loot = false;
        let half = (m.living.max_health * 0.5).max(1.0);
        m.living.max_health = half;
        m.living.health = half;
        if k == MinionKind::Archer {
            World::mob_set_equipment(&mut m, 0, Some(ItemStack::new(261, 1, 0)));
        }
        m.living.drop_chances = [0.0; 5];
        m.goals.goals.retain(|(_, g)| !matches!(g, Goal::BreakDoor { .. } | Goal::WanderThroughVillage { .. } | Goal::WanderThroughVillageAtNight { .. } | Goal::AvoidSunlight | Goal::EscapeSunlight { .. }));
        for (_, g) in m.goals.goals.iter_mut() {
            if let Goal::MeleeAttack { target_type, .. } = g {
                *target_type = None;
            }
        }
        *m.targets = TargetSelector::default();
        m.mob.attack_target = None;
        m
    }

    /// Every 10th tick: the minions' targets and their end. Empty list: nothing.
    pub(in crate::world) fn vox_minions_tick(&mut self) {
        let now = self.time;
        if now % EVERY != 0 {
            return;
        }
        if now % 200 == 0 {
            // (a cleric that died or went with its chunk keeps no cooldown or cast)
            let map = &self.entity_map;
            if let Some(v) = self.vox.as_mut() {
                // (a cooldown runs out by the clock, not with the cleric's chunk)
                v.rt.minions.cd.retain(|_, t| *t > now);
                v.rt.minions.casting.retain(|id, _| map.contains_key(id));
            }
        }
        let Some(vox) = self.vox.as_ref() else { return };
        if vox.rt.minions.live.is_empty() {
            return;
        }
        let mut ids: Vec<u64> = vox.rt.minions.live.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let Some(st) = self.vox.as_ref().and_then(|v| v.rt.minions.live.get(&id).copied()) else { continue };
            let pos = match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) if m.living.minion && !m.base.removed && m.living.health > 0.0 => (m.base.x, m.base.y, m.base.z),
                _ => {
                    // (it fell, or its chunk went)
                    if let Some(v) = self.vox.as_mut() {
                        v.rt.minions.live.remove(&id);
                    }
                    continue;
                }
            };
            if now >= st.expiry {
                self.vox_minion_poof(id);
                continue;
            }
            let target = self.vox_minion_pick(id, pos, st.centre);
            self.vox_minion_aim(id, target);
            let gone = match (target, st.idle_since) {
                (Some(_), _) => {
                    self.vox_minion_idle(id, None);
                    false
                }
                (None, None) => {
                    self.vox_minion_idle(id, Some(now));
                    false
                }
                (None, Some(since)) => now - since >= IDLE_END,
            };
            if gone {
                self.vox_minion_poof(id);
            }
        }
    }

    fn vox_minion_idle(&mut self, id: u64, since: Option<i64>) {
        if let Some(m) = self.vox.as_mut().and_then(|v| v.rt.minions.live.get_mut(&id)) {
            m.idle_since = since;
        }
    }

    /// The target of a minion: the one it has while it is still a hostile mob (or a listed aggressor) within reach, else the nearest hostile mob, else the nearest
    /// player on the aggressor list of its village. Never a villager, a guard, a golem, another minion or an innocent player.
    pub(in crate::world) fn vox_minion_pick(&self, id: u64, pos: (f64, f64, f64), centre: (i32, i32, i32)) -> Option<u64> {
        let cur = match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => {
                if matches!(m.kind, MobKind::Spider | MobKind::CaveSpider) {
                    m.mob.walk_target
                } else {
                    m.mob.attack_target
                }
            }
            _ => None,
        };
        let of = match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => m.kind,
            _ => return None,
        };
        let within = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.2 - pos.2).powi(2) <= (SEEK + 4.0) * (SEEK + 4.0);
        // (audit 1124 S3: a minion fights what threatens its village - a hostile near the village's edge - and does not chase mobs out into the wild)
        let reach = f64::from(self.vox.as_ref().and_then(|v| v.villages.iter().find(|r| r.center == centre)).map_or(16, |r| r.radius.max(16)) + EDGE);
        let for_village = |m: &PathMob| minion_foe(of, m) && (m.base.x - f64::from(centre.0)).powi(2) + (m.base.z - f64::from(centre.2)).powi(2) <= reach * reach;
        if let Some(t) = cur {
            match self.entity_map.get(&t) {
                Some(Entity::PathMob(m)) if for_village(m) && within((m.base.x, m.base.y, m.base.z)) => return Some(t),
                Some(Entity::Player(p)) if !p.base.removed && p.living.health > 0.0 && !p.is_spectator() && !p.abilities.invulnerable && self.vox_aggressor_active(t, centre) && within((p.base.x, p.base.y, p.base.z)) => return Some(t),
                _ => {}
            }
        }
        if let Some(&(t, _)) = self.vox_enemies_near(pos, SEEK).iter().find(|(t, _)| matches!(self.entity_map.get(t), Some(Entity::PathMob(m)) if for_village(m))) {
            return Some(t);
        }
        let vox = self.vox.as_ref()?;
        let mut best: Option<(f64, u64)> = None;
        for (pid, c) in vox.rt.aggressors.keys() {
            if *c != centre || !self.vox_aggressor_active(*pid, centre) {
                continue;
            }
            let Some(Entity::Player(p)) = self.entity_map.get(pid) else { continue };
            if p.base.removed || p.living.health <= 0.0 || p.is_spectator() || p.abilities.invulnerable {
                continue;
            }
            let d2 = (p.base.x - pos.0).powi(2) + (p.base.z - pos.2).powi(2);
            if d2 <= SEEK * SEEK && best.is_none_or(|(bd, bid)| d2 < bd || (d2 == bd && *pid < bid)) {
                best = Some((d2, *pid));
            }
        }
        best.map(|b| b.1)
    }

    /// Sets the target the minion's own AI works on: a spider's old AI has its `walk_target`, the others the goals' `attack_target`.
    fn vox_minion_aim(&mut self, id: u64, target: Option<u64>) {
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) else { return };
        if matches!(m.kind, MobKind::Spider | MobKind::CaveSpider) {
            if m.mob.walk_target != target {
                m.mob.walk_target = target;
            }
        } else if m.mob.attack_target != target {
            m.mob.attack_target = target;
        }
    }

    /// A minion in a portal (its own tick, `e` taken out of the map): it is gone in a puff of smoke, nothing crosses (audit 1124 M1).
    pub(in crate::world) fn vox_minion_portal_poof(&mut self, e: &mut EntityBase) {
        e.removed = true;
        if let Some(v) = self.vox.as_mut() {
            v.rt.minions.live.remove(&e.id);
        }
        let (x, y, z) = (e.x, e.y, e.z);
        self.entity_notify(crate::world::EntityEvent::Particle { name: "cloud", x, y: y + 1.0, z, ox: 0.3, oy: 0.5, oz: 0.3, speed: 0.05, count: 14 });
        self.entity_notify(crate::world::EntityEvent::Sound { name: "random.fizz", x, y, z, volume: 0.6, pitch: 1.4, except: None });
    }

    /// The end of a minion that was not killed: a puff of smoke and it is gone.
    pub(in crate::world) fn vox_minion_poof(&mut self, id: u64) {
        let at = match self.entity_map.get_mut(&id) {
            Some(Entity::PathMob(m)) => {
                m.base.removed = true;
                Some((m.base.x, m.base.y, m.base.z))
            }
            _ => None,
        };
        if let Some(v) = self.vox.as_mut() {
            v.rt.minions.live.remove(&id);
        }
        if let Some((x, y, z)) = at {
            self.entity_notify(crate::world::EntityEvent::Particle { name: "cloud", x, y: y + 1.0, z, ox: 0.3, oy: 0.5, oz: 0.3, speed: 0.05, count: 14 });
            self.entity_notify(crate::world::EntityEvent::Sound { name: "random.fizz", x, y, z, volume: 0.6, pitch: 1.4, except: None });
        }
    }
}
