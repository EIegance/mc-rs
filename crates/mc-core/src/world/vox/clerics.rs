//! VOX cleric magic (alpha 2, package E2): day defence splashes and the night support of a patrol (`vox_cleric_magic`, `docs/extensions/villagers/ALPHA2.md` E2).
//! The potions are vanilla splash potion entities thrown with the witch's throw math (`world/witch.rs`); there are no ingredients (user round 17).
//!
//! The cleric decides every 10 ticks (`vox_cleric_tick`). Tonight's patrol place is worked out from the village's state alone (every cleric of the village
//! computes the same list, see `vox_ext::cleric::pick_clerics`, and writes it to `Patrol::cleric`); a cleric with a place sets a runtime bit in its `flags`
//! that `vox_cleric_support_pick` reads (the pick has no entity at hand).

use super::super::ai::Navigation;
use super::schedule::vox_mut;
use super::*;
use crate::entity::{ThrownEntity, ThrownKind};
use crate::vox_ext::cleric::{self, Candidate, Kind, NightCds, NightFacts, Splash};
use crate::vox_ext::types::flag;

/// The runtime bit of `VoxVillager::flags`: this cleric walks with a patrol tonight (cleared by the cleric's own decision tick, never judged by the dawn).
const SUPPORT: i32 = 1 << 20;
/// Instant health, regeneration (`world::effects`).
const REGENERATION: i32 = 10;
/// The decision interval in ticks.
const EVERY: i64 = 10;

/// One guard of a patrol as the cleric sees it.
struct Member {
    id: u64,
    pos: (f64, f64, f64),
    yaw: f32,
    ratio: f32,
    regen: bool,
    engaged: bool,
    rank: u8,
    merit: u16,
}

/// The leader of a patrol: the highest rank, then merit, then the lowest entity id.
fn leader_of(m: &[Member]) -> Option<&Member> {
    m.iter().max_by(|a, b| a.rank.cmp(&b.rank).then(a.merit.cmp(&b.merit)).then(b.id.cmp(&a.id)))
}

/// Where a cleric stands for a leader: three blocks behind it by its facing, on the far side from a hostile within 4 blocks.
fn slot_for(leader: (f64, f64, f64), yaw: f32, hostile: Option<(f64, f64)>) -> (f64, f64) {
    let (dx, dz) = match hostile {
        Some((hx, hz)) => {
            let (ax, az) = (leader.0 - hx, leader.2 - hz);
            let len = (ax * ax + az * az).sqrt().max(1e-6);
            (ax / len, az / len)
        }
        None => {
            let r = (yaw as f64).to_radians();
            (r.sin(), -r.cos())
        }
    };
    (leader.0 + dx * 3.0, leader.2 + dz * 3.0)
}

impl World {
    /// Every tick of a cleric villager while `vox_cleric_magic` is on (called from `vox_villager_tick`): the day splashes (slowness / weakness / regeneration)
    /// and, at night, the support splashes of its patrol. Cooldowns live in `VoxWorld.rt.cleric_cd`.
    pub(in crate::world) fn vox_cleric_tick(&mut self, cfg: &std::sync::Arc<VoxConfig>, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        if ax.age < 0 || ax.vil.customer.is_some() || (self.time + e.id as i64) % EVERY != 0 {
            return;
        }
        let Some(level) = ax.vil.vox.as_ref().map(|v| v.level) else { return };
        let tod = (self.day_time % 24000) as i32;
        let night = cfg.parts.patrols_on() && tod >= cfg.guard_patrol_start && tod < cfg.guard_patrol_end && cleric::night_eligible(level, cfg);
        let place = if night { self.vox_cleric_place(cfg, e, ax) } else { None };
        let had = ax.vil.vox.as_ref().is_some_and(|v| v.flags & SUPPORT != 0);
        if had != place.is_some() {
            let v = vox_mut(ax);
            if place.is_some() {
                v.flags |= SUPPORT;
            } else {
                v.flags &= !SUPPORT;
            }
        }
        match place {
            Some(pid) => self.vox_cleric_night(cfg, e, l, level, pid),
            None => self.vox_cleric_day(cfg, e, l, level),
        }
    }

    /// The patrol (id) this cleric supports tonight, if any: the village's L4+ clerics with a job site are ranked (level, then nearest the bell) and take the
    /// patrols in order, one each. Writes the result to `Patrol::cleric`.
    fn vox_cleric_place(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &AnimalCtx) -> Option<u8> {
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let vi = self.vox_village_at(ex, ey, ez)?;
        let rec = self.vox.as_ref()?.villages.get(vi)?;
        if rec.patrols.is_empty() {
            return None;
        }
        let (center, radius, n) = (rec.center, rec.radius.max(16), rec.patrols.len());
        let ids = self.vox_villagers_near(center.0 as f64, center.1 as f64, center.2 as f64, (radius + 16) as f64, 32.0);
        let mut cands = Vec::new();
        let mut uuids = std::collections::HashMap::new();
        for id in ids {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if v.prof != Prof::Cleric || m.age < 0 || v.job.is_none() {
                continue;
            }
            let bell = v.bell.map_or(center, |b| (b[0], b[1], b[2]));
            let d = ((m.base.x - bell.0 as f64).powi(2) + (m.base.z - bell.2 as f64).powi(2)).sqrt();
            cands.push(Candidate { id, level: v.level, bell_dist: d });
            uuids.insert(id, m.base.uuid);
        }
        // (this cleric is out of the map while it ticks: add it)
        if ax.vil.vox.as_ref().is_some_and(|v| v.job.is_some()) {
            let bell = ax.vil.vox.as_ref().and_then(|v| v.bell).map_or(center, |b| (b[0], b[1], b[2]));
            let d = ((e.x - bell.0 as f64).powi(2) + (e.z - bell.2 as f64).powi(2)).sqrt();
            if !cands.iter().any(|c| c.id == e.id) {
                cands.push(Candidate { id: e.id, level: ax.vil.vox.as_ref().map_or(1, |v| v.level), bell_dist: d });
            }
            uuids.insert(e.id, e.uuid);
        }
        let chosen = cleric::pick_clerics(&cands, n, cfg);
        let rec = self.vox.as_mut()?.villages.get_mut(vi)?;
        for (i, p) in rec.patrols.iter_mut().enumerate() {
            let want = chosen.get(i).and_then(|id| uuids.get(id).copied());
            if p.cleric != want {
                p.cleric = want;
            }
        }
        let i = chosen.iter().position(|&id| id == e.id)?;
        rec.patrols.get(i).map(|p| p.id)
    }

    /// The schedule override of a night cleric (called from `vox_override_pick`; needs `vox_patrols` and `vox_cleric_magic`): `Some((PHASE_SUPPORT, anchor))` when
    /// it walks with a patrol tonight (the anchor is the bell, or the village home, so it stays stable while the cleric follows the leader in the tick).
    pub(in crate::world) fn vox_cleric_support_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        if v.flags & SUPPORT == 0 || tod < cfg.guard_patrol_start || tod >= cfg.guard_patrol_end || !cleric::night_eligible(v.level, cfg) {
            return None;
        }
        let anchor = match v.bell {
            Some(b) => (b[0], b[1], b[2]),
            None if ax.vil.home_radius >= 0.0 => ax.vil.home,
            None => return None,
        };
        Some((super::schedule::PHASE_SUPPORT, anchor))
    }

    /// The goal tick of `PHASE_SUPPORT` (`spot` and `timer` are the goal's two scratch fields): the cleric walks to its slot behind the patrol's leader (the far
    /// side when a hostile is within 4 blocks of the leader); the night counts as slept.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_cleric_support_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        ax: &mut AnimalCtx,
        _target: (i32, i32, i32),
        spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
            vox_mut(ax).flags |= flag::SLEPT;
        }
        *timer -= 1;
        if *timer > 0 {
            return;
        }
        *timer = 10;
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let Some(pid) = self.vox_cleric_patrol_id(e, (ex, ey, ez)) else { return };
        let members = self.vox_patrol_members(e.x, e.y, e.z, pid);
        let Some(lead) = leader_of(&members) else { return };
        let lpos = lead.pos;
        let hostile = self.vox_hostile_near(lpos, 4.0).map(|(x, _, z)| (x, z));
        let (sx, sz) = slot_for(lpos, lead.yaw, hostile);
        let dist = ((e.x - sx).powi(2) + (e.z - sz).powi(2)).sqrt();
        if dist > 2.0 {
            let speed = if dist > cfg.cleric_night_speed_distance as f64 / 2.0 { 0.8 } else { 0.6 };
            let y = lpos.1.floor();
            if self.vox_walk_to(e, l, nav, (sx, y, sz), speed, ax.safe_fall) {
                *spot = Some((sx.floor() as i32, y as i32, sz.floor() as i32));
            }
        } else {
            *spot = None;
        }
    }

    /// The id of the patrol of the village around `cell` that names this cleric.
    fn vox_cleric_patrol_id(&mut self, e: &EntityBase, cell: (i32, i32, i32)) -> Option<u8> {
        let vi = self.vox_village_at(cell.0, cell.1, cell.2)?;
        self.vox.as_ref()?.villages.get(vi)?.patrols.iter().find(|p| p.cleric == Some(e.uuid)).map(|p| p.id)
    }

    /// The adult guards of patrol `pid` within 48 blocks of a point.
    fn vox_patrol_members(&self, x: f64, y: f64, z: f64, pid: u8) -> Vec<Member> {
        let mut out = Vec::new();
        for id in self.vox_villagers_near(x, y, z, 48.0, 24.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(g) = m.vil.vox.as_deref().and_then(|v| v.guard.as_ref()) else { continue };
            if g.patrol != pid || m.age < 0 || m.living.health <= 0.0 {
                continue;
            }
            out.push(Member {
                id,
                pos: (m.base.x, m.base.y, m.base.z),
                yaw: m.base.yaw,
                ratio: m.living.health / m.living.max_health.max(1.0),
                regen: m.living.has_effect(REGENERATION),
                engaged: m.mob.attack_target.is_some(),
                rank: g.rank,
                merit: g.merit,
            });
        }
        out
    }

    /// The position of the nearest hostile monster within `r` blocks (and 4 high) of a point.
    pub(in crate::world) fn vox_hostile_near(&self, p: (f64, f64, f64), r: f64) -> Option<(f64, f64, f64)> {
        self.vox_hostile_id_near(p, r).map(|(_, pos)| pos)
    }

    fn vox_hostile_id_near(&self, p: (f64, f64, f64), r: f64) -> Option<(u64, (f64, f64, f64))> {
        let b = Aabb::new(p.0 - r, p.1 - 4.0, p.2 - r, p.0 + r, p.1 + 4.0, p.2 + r);
        let ids = self.entities_in_box_of_by(None, &b, section_class::MONSTER, |e| matches!(e, Entity::PathMob(m) if super::super::targets::is_monster_kind(m.kind)));
        ids.into_iter()
            .filter_map(|id| match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) if m.living.health > 0.0 => Some((id, (m.base.x, m.base.y, m.base.z))),
                _ => None,
            })
            .filter(|(_, q)| (q.0 - p.0).powi(2) + (q.2 - p.2).powi(2) <= r * r)
            .min_by(|a, b| {
                let d = |q: &(f64, f64, f64)| (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2) + (q.2 - p.2).powi(2);
                d(&a.1).total_cmp(&d(&b.1)).then(a.0.cmp(&b.0))
            })
    }

    /// The cooldown time of a kind (0: ready).
    fn vox_cleric_cd(&self, id: u64, k: Kind) -> i64 {
        self.vox.as_ref().and_then(|w| w.rt.cleric_cd.get(&cleric::cd_key(id, k))).copied().unwrap_or(0)
    }

    fn vox_cleric_set_cd(&mut self, id: u64, k: Kind, until: i64) {
        if let Some(w) = self.vox.as_mut() {
            w.rt.cleric_cd.insert(cleric::cd_key(id, k), until);
        }
    }

    /// The day magic (L2+): a hostile within the range in the village gets slowness (L2-3) or weakness (L4+); a villager below 75 % health gets
    /// regeneration (II at L5). Cooldowns shrink by 10 % per level above 1.
    fn vox_cleric_day(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, level: i32) {
        if level < cfg.cleric_day_min_level {
            return;
        }
        let now = self.time;
        let (defence_ready, regen_ready) = (now >= self.vox_cleric_cd(e.id, Kind::DayDefence), now >= self.vox_cleric_cd(e.id, Kind::DayRegen));
        if !defence_ready && !regen_ready {
            return;
        }
        let (ex, ey, ez) = Self::vox_cell_of(e);
        if self.vox_village_at(ex, ey, ez).is_none() {
            return;
        }
        let range = cfg.cleric_day_range as f64;
        if defence_ready {
            if let (Some(sp), Some((target, _))) = (cleric::day_defence(level, cfg), self.vox_hostile_id_near((e.x, e.y, e.z), range)) {
                self.vox_cleric_throw(e, l, target, sp.meta());
                self.vox_cleric_set_cd(e.id, Kind::DayDefence, now + cleric::scaled_cooldown(cfg.cleric_day_cooldown, level, cfg.cleric_cooldown_per_level));
                return;
            }
        }
        if regen_ready {
            let hurt = self
                .vox_villagers_near(e.x, e.y, e.z, range, 4.0)
                .into_iter()
                .filter(|&id| id != e.id)
                .find(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if m.living.health > 0.0 && f64::from(m.living.health / m.living.max_health.max(1.0)) <= cfg.cleric_heal_below && !m.living.has_effect(REGENERATION)));
            if let (Some(target), Some(sp)) = (hurt, cleric::day_heal(level, cfg)) {
                self.vox_cleric_throw(e, l, target, sp.meta());
                self.vox_cleric_set_cd(e.id, Kind::DayRegen, now + cleric::scaled_cooldown(cfg.cleric_heal_cooldown, level, cfg.cleric_cooldown_per_level));
            }
        }
    }

    /// The night support of patrol `pid`: the splash by priority (`cleric::night_pick`) at the member or the leader it fits.
    fn vox_cleric_night(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, level: i32, pid: u8) {
        let now = self.time;
        let cd = |w: &World, k| w.vox_cleric_cd(e.id, k);
        let cds = NightCds { global: cd(self, Kind::Global), heal: cd(self, Kind::NightHeal), regen: cd(self, Kind::NightRegen), strength: cd(self, Kind::NightStrength), speed: cd(self, Kind::NightSpeed) };
        if now < cds.global {
            return;
        }
        let members = self.vox_patrol_members(e.x, e.y, e.z, pid);
        let Some(lead) = leader_of(&members) else { return };
        let weakest = |below: f64, need_no_regen: bool| {
            members
                .iter()
                .filter(|m| (m.ratio as f64) < below && !(need_no_regen && m.regen))
                .min_by(|a, b| a.ratio.total_cmp(&b.ratio).then(a.id.cmp(&b.id)))
                .map(|m| m.id)
        };
        let low = weakest(cfg.cleric_night_heal_below, false);
        let hurt = weakest(cfg.cleric_night_regen_below, true);
        let far = (lead.pos.0 - e.x).powi(2) + (lead.pos.2 - e.z).powi(2) > (cfg.cleric_night_speed_distance as f64).powi(2);
        let facts = NightFacts { level, now, low_member: low.is_some(), hurt_member: hurt.is_some(), engaged: lead.engaged, far, cds };
        let Some((sp, kind, cooldown)) = cleric::night_pick(&facts, cfg) else { return };
        let target = match sp {
            Splash::Heal(_) => low,
            Splash::Regen(_) => hurt,
            _ => Some(lead.id),
        };
        let Some(target) = target else { return };
        self.vox_cleric_throw(e, l, target, sp.meta());
        self.vox_cleric_set_cd(e.id, Kind::Global, now + cfg.cleric_night_cooldown as i64);
        self.vox_cleric_set_cd(e.id, kind, now + cooldown);
    }

    /// Throws a splash potion of damage value `meta` at an entity with the witch's math (`witch_ranged_attack`: 0.75 fast, spread 8, a lob that grows with the
    /// distance).
    fn vox_cleric_throw(&mut self, e: &EntityBase, l: &mut LivingBase, target: u64, meta: i32) {
        let Some((tx, ty, tz, eye, ..)) = self.target_body(target) else { return };
        let (tvx, tvz) = match self.entity_map.get(&target) {
            Some(Entity::PathMob(m)) => (m.base.velocity_x, m.base.velocity_z),
            _ => (0.0, 0.0),
        };
        let mut t = ThrownEntity::new(ThrownKind::Potion, 0.0, 0.0, 0.0, self.entity_randoms);
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (e.yaw, l.pitch);
        t.thrower = Some(e.id);
        t.base.yaw = yaw;
        t.pitch = pitch;
        let x = e.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        let y = e.y + l.eye_height(e) as f64 - 0.1f32 as f64;
        let z = e.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        t.potion = meta;
        let (dx, dy, dz) = (tx + tvx - e.x, ty + eye as f64 - 1.1f32 as f64 - e.y, tz + tvz - e.z);
        let f = crate::math_helper::sqrt_d(dx * dx + dz * dz);
        t.dispense(dx, dy + (f * 0.2f32) as f64, dz, 0.75f32, 8.0f32);
        self.add_entity(Entity::Thrown(t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: u64, rank: u8, merit: u16) -> Member {
        Member { id, pos: (0.0, 0.0, 0.0), yaw: 0.0, ratio: 1.0, regen: false, engaged: false, rank, merit }
    }

    #[test]
    fn the_leader_is_the_highest_rank_then_merit_then_the_lowest_id() {
        let v = [m(5, 1, 100), m(3, 3, 0), m(4, 3, 10), m(2, 3, 10)];
        assert_eq!(leader_of(&v).map(|x| x.id), Some(2));
        assert!(leader_of(&[]).is_none());
    }

    #[test]
    fn the_slot_is_behind_the_leader_and_flips_away_from_a_hostile() {
        // yaw 0 faces +z: three blocks behind is -z
        let (x, z) = slot_for((10.0, 64.0, 10.0), 0.0, None);
        assert!((x - 10.0).abs() < 1e-9 && (z - 7.0).abs() < 1e-9);
        // a hostile at +x of the leader: the cleric stands on the -x side
        let (x, z) = slot_for((10.0, 64.0, 10.0), 0.0, Some((12.0, 10.0)));
        assert!((x - 7.0).abs() < 1e-9 && (z - 10.0).abs() < 1e-9);
    }
}
