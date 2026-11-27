//! VOX patrol groups (alpha 2, package E1, `vox_patrols`): the forming and ranking at the muster, the sectors and the coverage at dusk, the overtake at dawn,
//! the marching group (a leader that hunts, followers that hold their slots), the spawn refusal, the Ledger's edits. Pure rules are in `vox_ext/ranks.rs`.
//! Every entry is only called with `vox_patrols` (and `vox_guards`) on; with it off the guards behave as in alpha 1 (`guards.rs`).

use super::super::ai::Navigation;
use super::guards::{damage_of, health_of, new_guard};
use super::schedule::vox_mut;
use super::*;
use crate::entity::{MobBase, PathMob};
use crate::vox_ext::ranks::{self, Form, Member};
use crate::vox_ext::types::{act, flag, rank, Patrol, VoxGuardState};
use std::sync::Arc;

/// A guard of a village as the patrol code and the Guards tab see it.
#[derive(Clone, Debug)]
pub struct GuardInfo {
    pub eid: u64,
    pub nid: i32,
    pub uuid: (i64, i64),
    pub pos: (f64, f64, f64),
    pub yaw: f32,
    /// Health as a share of the maximum.
    pub frac: f32,
    pub level: i32,
    /// The guard's own post (its claimed workstation; the store of its gear).
    pub job: Option<[i32; 3]>,
    pub g: VoxGuardState,
}

/// Whether a guard goes out tonight: enough morale and not set to garrison.
pub fn eligible(cfg: &VoxConfig, g: &VoxGuardState) -> bool {
    !g.garrison && g.morale >= cfg.patrol_morale_min
}

/// H4: the half sizes (horizontal, vertical) of the box around a patrol's leader whose members form its list (the alpha-2 group range).
const SQUAD_RANGE_H: f64 = 40.0;
const SQUAD_RANGE_V: f64 = 24.0;
/// H4: a follower farther than this from its slot hurries (`SLOT_HURRY_SPEED` instead of `SLOT_SPEED`), so the wedge closes up on the march.
const SLOT_HURRY_DIST: f64 = 4.0;
const SLOT_SPEED: f64 = 0.6;
const SLOT_HURRY_SPEED: f64 = 0.7;
/// H4: the patrols' records are pruned of the lists older than a day when there are more than this many.
const SQUADS_KEEP: usize = 256;

/// H4: whether a villager marches with patrol `key` (VOX village id, patrol id) tonight: an adult guard of that patrol and village (`home`: the VOX village id
/// it marches for, [`World::vox_squad_home`]), no bandit, alive and out tonight ([`eligible`]). The leader is kept while this holds (a leader below its retreat
/// line stays the leader and takes the group home).
fn squad_fit(cfg: &VoxConfig, v: Option<&VoxVillager>, age: i32, health: f32, home: Option<i32>, key: (i32, u8)) -> bool {
    let Some(v) = v else { return false };
    v.prof == Prof::Guard && !v.bandit && age >= 0 && health > 0.0 && home == Some(key.0) && v.guard.as_ref().is_some_and(|g| g.patrol == key.1 && eligible(cfg, g))
}

/// A candidate of an election: (entity id, (rank, merit, UUID), position, yaw).
type Candidate = (u64, (u8, u16, (i64, i64)), Pos3, f32);

/// A position (x, y, z) and an elected leader: (entity id, UUID, position, yaw).
type Pos3 = (f64, f64, f64);
type Elected = (u64, (i64, i64), Pos3, f32);

/// Whether time of day `t` lies in `[start, end)`, a window that may wrap past midnight.
fn in_window(t: i32, start: i32, end: i32) -> bool {
    if start <= end {
        (start..end).contains(&t)
    } else {
        t >= start || t < end
    }
}

/// The health and melee bonus of a rank (Optio and Centurion; user round 14).
pub fn rank_bonus(cfg: &VoxConfig, r: u8) -> (i32, f64) {
    match r {
        rank::OPTIO => (cfg.rank_optio_health, cfg.rank_optio_damage),
        rank::CENTURION => (cfg.rank_centurion_health, cfg.rank_centurion_damage),
        _ => (0, 0.0),
    }
}

/// The guard's base melee damage with its rank (without the Centurion's aura).
pub fn rank_damage(cfg: &VoxConfig, level: i32, g: &VoxGuardState) -> f64 {
    damage_of(cfg, level, g.weapon_tier, g.morale) + rank_bonus(cfg, g.rank).1
}

/// Sets the maximum health and melee damage of a guard from its level, gear, morale and rank (a rank's health is given at once: the bonus is healed in).
pub fn apply_rank_stats(cfg: &VoxConfig, v: &VoxVillager, l: &mut LivingBase) {
    let Some(g) = v.guard.as_ref() else { return };
    let max = health_of(cfg, v.level) + rank_bonus(cfg, g.rank).0 as f32;
    if (l.max_health - max).abs() > f32::EPSILON {
        if max > l.max_health {
            l.health += max - l.max_health;
        }
        l.max_health = max;
        l.max_health_dirty = true;
    }
    l.health = l.health.min(max);
    l.attack_damage = Some(super::guards::guard_damage(cfg, v, l));
}

/// What a marching guard knows of its group (H4: the patrol's member list around its leader, itself included; see `World::vox_squad_refresh`).
struct Squad {
    leader_is_me: bool,
    leader: (f64, f64, f64),
    yaw: f32,
    /// The slot among the followers, best first.
    slot: usize,
    size: usize,
    retreated: usize,
    leader_retreats: bool,
    aura: bool,
}

impl World {
    /// The village record nearest to a point within its radius + 32 (a guard belongs to it).
    fn vox_guard_village(&self, x: f64, z: f64) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        vox.villages
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let (dx, dz) = (x - f64::from(v.center.0), z - f64::from(v.center.2));
                let lim = f64::from(v.radius.max(16) + 32);
                let d2 = dx * dx + dz * dz;
                (d2 <= lim * lim).then_some((i, d2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The VOX village id guard `id` marches for: the one its village's muster gave it, else (a reload in the middle of the night) the village record nearest to
    /// where it stands. `None`: no village record is near.
    fn vox_squad_home(&self, id: u64, x: f64, z: f64) -> Option<i32> {
        let vox = self.vox.as_ref()?;
        vox.rt.squad_home.get(&id).copied().or_else(|| self.vox_guard_village(x, z).and_then(|i| vox.villages.get(i)).map(|r| r.id))
    }

    /// [`squad_fit`] of a loaded villager `m` (entity id `id`) for patrol `key`.
    fn vox_squad_fit(&self, cfg: &VoxConfig, id: u64, m: &PathMob, key: (i32, u8)) -> bool {
        squad_fit(cfg, m.vil.vox.as_deref(), m.age, m.living.health, self.vox_squad_home(id, m.base.x, m.base.z), key)
    }

    /// The (loaded, adult, non-bandit) guards of village record `vi`, in entity id order.
    pub fn vox_guards_of(&self, vi: usize) -> Vec<GuardInfo> {
        let mut out = Vec::new();
        self.vox_guards_walk(Some(vi), |_, g| out.push(g));
        out.sort_by_key(|g| g.eid);
        out
    }

    /// (VOXA-2 F3) The guards of every village record from ONE entity pass: bucket `vi` equals `vox_guards_of(vi)` (the same filter, each guard's record found once).
    pub(in crate::world) fn vox_guards_by_record(&self) -> std::collections::HashMap<usize, Vec<GuardInfo>> {
        let mut out: std::collections::HashMap<usize, Vec<GuardInfo>> = std::collections::HashMap::new();
        self.vox_guards_walk(None, |vi, g| out.entry(vi).or_default().push(g));
        for b in out.values_mut() {
            b.sort_by_key(|g| g.eid);
        }
        out
    }

    /// The walk of [`Self::vox_guards_of`] / [`Self::vox_guards_by_record`]: each loaded adult non-bandit guard with its record (`only`: just that record).
    fn vox_guards_walk(&self, only: Option<usize>, mut push: impl FnMut(usize, GuardInfo)) {
        let Some(vox) = self.vox.as_ref() else { return };
        let day = self.day_time / 24000;
        for (&id, e) in self.entity_map.iter() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.age < 0 {
                continue;
            }
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if v.prof != Prof::Guard || v.bandit {
                continue;
            }
            let Some(vi) = self.vox_guard_village(m.base.x, m.base.z) else { continue };
            if only.is_some_and(|o| o != vi) {
                continue;
            }
            push(vi, GuardInfo {
                eid: id,
                nid: m.base.network_id,
                uuid: m.base.uuid,
                pos: (m.base.x, m.base.y, m.base.z),
                yaw: m.base.yaw,
                frac: m.living.health / m.living.max_health.max(1.0),
                level: v.level,
                job: v.job,
                g: v.guard.clone().unwrap_or_else(|| new_guard(&vox.cfg, day)),
            });
        }
    }

    /// `vox_guards_of(vi).any(|g| g.g.patrol == patrol && g.g.rank == rank::OPTIO)` without building the list (SRV-TICK-PKG3 finding 10: a hunting spot pick asked
    /// this per guard; the list clones every guard's record and sorts them, the answer needs neither): the same walk, the same filter, stopping at the first Optio.
    fn vox_patrol_has_optio(&self, vi: usize, patrol: u8) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        for e in self.entity_map.values() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.age < 0 {
                continue;
            }
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if v.prof != Prof::Guard || v.bandit {
                continue;
            }
            let hit = match v.guard.as_ref() {
                Some(g) => g.patrol == patrol && g.rank == rank::OPTIO,
                None => {
                    let g = new_guard(&vox.cfg, self.day_time / 24000);
                    g.patrol == patrol && g.rank == rank::OPTIO
                }
            };
            if hit && self.vox_guard_village(m.base.x, m.base.z) == Some(vi) {
                return true;
            }
        }
        false
    }

    /// Changes a loaded guard's record (and its living stats) in place.
    fn vox_with_guard(&mut self, eid: u64, f: impl FnOnce(&mut VoxVillager, &mut LivingBase)) {
        let Some(vox) = self.vox.as_ref() else { return };
        let (cfg, day) = (vox.cfg.clone(), self.day_time / 24000);
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&eid) else { return };
        let Some(arc) = m.vil.vox.as_mut() else { return };
        let v = Arc::make_mut(arc);
        if v.guard.is_none() {
            v.guard = Some(new_guard(&cfg, day));
        }
        f(v, &mut m.living);
    }

    /// The village dawn slot (E1; runs when `vox_patrols` is on): overtake swaps, `rank_changed`, the form rolls over to the next night, the rank stats are
    /// set (after the gear), tonight's coverage is cleared (`VoxWorld.rt.covered_chunks`).
    pub(in crate::world) fn vox_patrols_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, _day: i64) {
        let guards = self.vox_guards_of(vi);
        // the overtake, patrol by patrol
        let mut ranks_now: std::collections::HashMap<u64, u8> = guards.iter().map(|g| (g.eid, g.g.rank)).collect();
        let mut changed = false;
        let ids: std::collections::BTreeSet<u8> = guards.iter().filter(|g| g.g.patrol != 0).map(|g| g.g.patrol).collect();
        for q in ids {
            let members: Vec<Form> = guards.iter().filter(|g| g.g.patrol == q).map(|g| Form { key: g.eid, rank: g.g.rank, form: g.g.form_sum(), merit: g.g.merit }).collect();
            for (key, r) in ranks::overtake(cfg, &members) {
                ranks_now.insert(key, r);
                changed = true;
            }
        }
        for g in &guards {
            let r = ranks_now[&g.eid];
            let cfg = cfg.clone();
            self.vox_with_guard(g.eid, |v, l| {
                let gs = v.guard.as_mut().expect("a guard");
                gs.rank = r;
                // tonight's kills move to the past; the night to come starts at 0
                gs.form = [0, gs.form[0], gs.form[1]];
                apply_rank_stats(&cfg, v, l);
            });
        }
        let Some(vox) = self.vox.as_mut() else { return };
        if changed {
            vox.villages[vi].rank_changed = true;
        }
        // tonight's coverage ends
        // (exactly the chunks the dusk flagged: the vanilla radius may have changed since)
        if vox.rt.covered_by.remove(&vi).is_some() {
            vox.rt.rebuild_covered();
        }
    }

    /// Called once per village when the time of day passes `patrol.muster-start` (12000): the patrols form (memberships persist, the ranks are filled) and the
    /// guards head for the bell. Only with `vox_patrols`.
    #[cfg(test)]
    pub(in crate::world) fn vox_patrols_muster(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize) {
        let guards = self.vox_guards_of(vi);
        self.vox_patrols_muster_with(cfg, vi, guards);
    }

    /// The muster of every village record (one entity pass for all of them), and the daily prune of the id maps ([`Self::vox_rt_prune_ids`]).
    pub(in crate::world) fn vox_patrols_muster_all(&mut self, cfg: &std::sync::Arc<VoxConfig>) {
        self.vox_rt_prune_ids();
        let mut by = self.vox_guards_by_record();
        let n = self.vox.as_ref().map_or(0, |v| v.villages.len());
        for vi in 0..n {
            let guards = by.remove(&vi).unwrap_or_default();
            self.vox_patrols_muster_with(cfg, vi, guards);
        }
    }

    /// The dusk of every village record (one entity pass for all of them).
    pub(in crate::world) fn vox_patrols_dusk_all(&mut self, cfg: &std::sync::Arc<VoxConfig>) {
        let mut by = self.vox_guards_by_record();
        let n = self.vox.as_ref().map_or(0, |v| v.villages.len());
        for vi in 0..n {
            let guards = by.remove(&vi).unwrap_or_default();
            self.vox_patrols_dusk_with(cfg, vi, guards);
        }
    }

    /// (VOXA-2 F4) Once a day: the entity-id maps that only a gone entity's own end removed (`squad_home`, `next_goto`, the masons' `quota`) keep the ids still loaded.
    pub(in crate::world) fn vox_rt_prune_ids(&mut self) {
        let day = self.day_time / 24000;
        let Self { vox, entity_map, .. } = self;
        let Some(vox) = vox.as_mut() else { return };
        vox.rt.squad_home.retain(|id, _| entity_map.contains_key(id));
        vox.rt.next_goto.retain(|id, _| entity_map.contains_key(id));
        vox.rt.threat.quota.retain(|id, (d, _)| *d == day && entity_map.contains_key(id));
    }

    fn vox_patrols_muster_with(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, guards: Vec<GuardInfo>) {
        if guards.is_empty() {
            return;
        }
        // the guard shifts (`shifts.rs`): only the night watch goes out in a patrol; the day watch rests tonight (a full-moon night has no shifts)
        let (day, tod) = (self.day_time / 24000, (self.day_time % 24000) as i32);
        let watch: Vec<u64> = self.vox.as_ref().map_or_else(Vec::new, |v| v.villages[vi].guard_watch.clone());
        let members: Vec<Member> = guards
            .iter()
            .filter(|g| eligible(cfg, &g.g) && super::shifts::is_night_watch(cfg, day, tod, &watch, crate::vox_ext::beats::uuid_hash(g.uuid)))
            .map(|g| Member { key: g.eid, patrol: g.g.patrol, rank: g.g.rank, merit: g.g.merit, hired: g.g.hired, uuid: g.uuid })
            .collect();
        let assigns = ranks::form(cfg, &members);
        let mut promoted = false;
        for g in &guards {
            // a guard that stays at the post (low morale, garrison) belongs to no patrol
            let (patrol, rk) = assigns.iter().find(|a| a.key == g.eid).map_or((0, rank::NONE), |a| (a.patrol, a.rank));
            if (g.g.patrol, g.g.rank) == (patrol, rk) {
                continue;
            }
            promoted |= g.g.rank >= rank::LEGIONARY && rk > g.g.rank;
            let cfg = cfg.clone();
            self.vox_with_guard(g.eid, |v, l| {
                let gs = v.guard.as_mut().expect("a guard");
                (gs.patrol, gs.rank) = (patrol, rk);
                apply_rank_stats(&cfg, v, l);
            });
        }
        let p = assigns.iter().map(|a| a.patrol).max().unwrap_or(0);
        // H4: tonight's patrols elect their leaders afresh at their first step (the records of last night are dropped: the Centurion leads at the bell)
        let Some(vox) = self.vox.as_mut() else { return };
        let vid = vox.villages[vi].id;
        vox.rt.squads.retain(|k, _| k.0 != vid);
        for g in &guards {
            vox.rt.squad_home.insert(g.eid, vid);
        }
        let rec = &mut vox.villages[vi];
        rec.patrols.retain(|q| q.id <= p);
        for id in 1..=p {
            if !rec.patrols.iter().any(|q| q.id == id) {
                rec.patrols.push(Patrol { id, name: ranks::century_name(id), pin: -1, sector: -1, cleric: None });
            }
        }
        rec.patrols.sort_by_key(|q| q.id);
        rec.rank_changed |= promoted;
        // playtest 0.7.16 item 5: one gear post per patrol: the post of its best-ranked member that has one (the Centurion's, else the Optio's ...); the patrol puts its
        // gear on together there (`duty.rs` `vox_gear_spot`); each guard's own post stays the store of its gear
        vox.rt.patrol_post.retain(|k, _| k.0 != vid);
        for q in 1..=p {
            let best = guards
                .iter()
                .filter(|g| assigns.iter().any(|a| a.key == g.eid && a.patrol == q))
                .filter_map(|g| g.job.map(|j| (assigns.iter().find(|a| a.key == g.eid).map_or(0, |a| a.rank), std::cmp::Reverse(g.eid), j)))
                .max();
            if let Some((_, _, j)) = best {
                vox.rt.patrol_post.insert((vid, q), j);
            }
        }
    }

    /// Called once per village when the time of day passes `guard.patrol-start` (13000): sectors are assigned, `coverage` set, the band's chunks flagged. Only with `vox_patrols`.
    pub(in crate::world) fn vox_patrols_dusk(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize) {
        let guards = self.vox_guards_of(vi);
        self.vox_patrols_dusk_with(cfg, vi, guards);
    }

    fn vox_patrols_dusk_with(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, guards: Vec<GuardInfo>) {
        let night = self.day_time / 24000;
        let Some(vox) = self.vox.as_mut() else { return };
        let Some(rec) = vox.villages.get_mut(vi) else { return };
        let radius = rec.radius.max(16);
        let s_n = ranks::sector_count(cfg, radius);
        let size_of = |id: u8| guards.iter().filter(|g| g.g.patrol == id && eligible(cfg, &g.g)).count();
        let out: Vec<usize> = rec.patrols.iter().map(|q| size_of(q.id)).collect();
        let rows: Vec<(u8, usize, i8)> = rec.patrols.iter().zip(&out).filter(|(_, &n)| n > 0).map(|(q, &n)| (q.id, n, q.pin)).collect();
        let sectors = ranks::assign_sectors(&rows, s_n, night);
        for q in rec.patrols.iter_mut() {
            q.sector = rows.iter().position(|r| r.0 == q.id).map_or(-1, |k| sectors[k]);
        }
        let mut covered: Vec<i8> = sectors.iter().copied().filter(|&s| s >= 0).collect();
        covered.sort_unstable();
        covered.dedup();
        rec.coverage = (covered.len() * 100 / s_n).min(100) as u8;
        let c = rec.center;
        let mut chunks = Vec::new();
        for s in covered {
            chunks.extend(ranks::band_chunks((c.0, c.2), radius, cfg.patrol_band_width, s as usize, s_n));
        }
        vox.rt.covered_by.insert(vi, chunks);
        vox.rt.rebuild_covered();
    }

    /// The spawner asks before a hostile spawn attempt at a position: true refuses it (hash of the position and the world time, never the world `Random`).
    /// Must stay a cheap `false` when nothing is flagged (`rt.covered_chunks` empty).
    pub(in crate::world) fn vox_patrols_spawn_refused(&self, x: i32, y: i32, z: i32) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        vox.rt.covered_chunks.contains(&(x >> 4, z >> 4)) && (ranks::spawn_hash(x, y, z, self.time) % 100) < vox.cfg.patrol_spawn_refuse.clamp(0, 100) as u32
    }

    /// The kills a guard made since its last tick (`raw` = kills + 1000 per witch): merit, form and morale (the night's cap), and the members of its patrol
    /// within 16 blocks get merit and morale for the group kill. Called by the VOX tick instead of the alpha-1 morale line when `vox_patrols` is on.
    pub(in crate::world) fn vox_guard_kills_credit(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, raw: i32) {
        let (n, witches) = (raw % 1000, raw / 1000);
        let Some(patrol) = ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).map(|g| g.patrol) else { return };
        let merit = (n - witches) * cfg.merit_kill + witches * cfg.merit_witch_kill;
        {
            let v = vox_mut(ax);
            let Some(g) = v.guard.as_mut() else { return };
            // the night's cap on the morale of own kills (the form counts the night's own kills)
            let cap_kills = ((cfg.morale_night_cap - i32::from(g.form[0]) * cfg.morale_kill).max(0) / cfg.morale_kill.max(1)).min(n);
            g.morale = (g.morale + cap_kills * cfg.morale_kill).min(100);
            g.merit = (i32::from(g.merit) + merit).clamp(0, i32::from(u16::MAX)) as u16;
            g.form[0] = (i32::from(g.form[0]) + n).min(255) as u8;
            g.killed |= n > 0;
        }
        if patrol == 0 {
            return;
        }
        let r = f64::from(cfg.merit_group_radius);
        for id in self.vox_villagers_near(e.x, e.y, e.z, r, r) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) else { continue };
            let (dx, dz) = (m.base.x - e.x, m.base.z - e.z);
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let Some(arc) = m.vil.vox.as_mut() else { continue };
            if !arc.guard.as_ref().is_some_and(|g| g.patrol == patrol) {
                continue;
            }
            let g = Arc::make_mut(arc).guard.as_mut().expect("a guard");
            g.merit = (i32::from(g.merit) + n * cfg.merit_kill).clamp(0, i32::from(u16::MAX)) as u16;
            g.morale = (g.morale + n * cfg.morale_group_kill).min(100);
            g.killed |= n > 0;
        }
    }

    /// H4 (F8, #16): keeps the record of guard `e`'s patrol fresh (`VoxRuntime::squads`). The leader is kept while it is fit ([`squad_fit`]: alive, out
    /// tonight, of the patrol); a patrol without a fit leader elects one over all its loaded members by rank and merit ([`Self::vox_squad_elect`]): distance
    /// plays no part, so a straggler regroups on the real leader instead of leading itself (#12). The member list, the one villager query of a step, is
    /// rebuilt around the leader once a step (`patrol.leader-scan`) by the first member that asks; every other member reads it (no query per guard).
    fn vox_squad_refresh(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) {
        let Some(patrol) = ax.vil.vox.as_deref().and_then(|v| v.guard.as_ref()).map(|g| g.patrol).filter(|p| *p != 0) else { return };
        let Some(home) = self.vox_squad_home(e.id, e.x, e.z) else { return };
        if let Some(v) = self.vox.as_mut() {
            v.rt.squad_home.entry(e.id).or_insert(home);
        }
        let key = (home, patrol);
        let now = self.time;
        let step = i64::from(cfg.patrol_leader_scan.max(1));
        let me_fit = squad_fit(cfg, ax.vil.vox.as_deref(), ax.age, l.health, Some(home), key);
        let Some(vox) = self.vox.as_ref() else { return };
        let (kept, fresh) = match vox.rt.squads.get(&key) {
            Some(s) => (Some((s.leader, s.leader_uuid)), now >= s.built && now - s.built < step),
            None => (None, false),
        };
        // where the kept leader stands, while it is still fit
        let kept_at = kept.and_then(|(id, _)| {
            if id == e.id {
                return me_fit.then_some((e.x, e.y, e.z));
            }
            match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) if self.vox_squad_fit(cfg, id, m, key) => Some((m.base.x, m.base.y, m.base.z)),
                _ => None,
            }
        });
        if fresh && kept_at.is_some() {
            return;
        }
        let (leader, uuid, at, yaw) = match (kept, kept_at) {
            (Some((id, u)), Some(p)) => (id, u, p, 0.0),
            // (nobody of the patrol is fit: no record is written, `vox_squad` finds none and the guard hunts alone; a guard that is not fit does not elect)
            _ if !me_fit => return,
            _ => match self.vox_squad_elect(cfg, e, l, ax, key) {
                Some(x) => x,
                None => return,
            },
        };
        let in_box = |p: (f64, f64, f64)| (p.0 - at.0).abs() <= SQUAD_RANGE_H && (p.1 - at.1).abs() <= SQUAD_RANGE_V && (p.2 - at.2).abs() <= SQUAD_RANGE_H;
        // (the guard that asks is a husk in the map while it ticks, and out of the map in the tests: it is added by hand, never twice)
        let mut members: Vec<u64> = self
            .vox_villagers_near(at.0, at.1, at.2, SQUAD_RANGE_H, SQUAD_RANGE_V)
            .into_iter()
            .filter(|&id| id != e.id && matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if self.vox_squad_fit(cfg, id, m, key)))
            .collect();
        if me_fit && in_box((e.x, e.y, e.z)) {
            members.push(e.id);
        }
        members.push(leader);
        members.sort_unstable();
        members.dedup();
        let Some(w) = self.vox.as_mut() else { return };
        w.rt.squad_queries += 1;
        if w.rt.squads.len() > SQUADS_KEEP {
            w.rt.squads.retain(|_, s| now - s.built < 24000);
        }
        let s = w.rt.squads.entry(key).or_insert_with(|| crate::vox_ext::SquadRt { heading: yaw, last: (at.0, at.2), ..Default::default() });
        if s.leader != leader || s.leader_uuid != uuid {
            // a new leader: the patrol keeps the way it marched; the heading follows the new leader's steps from where it stands
            (s.leader, s.leader_uuid, s.last) = (leader, uuid, (at.0, at.2));
        }
        s.members = members;
        s.built = now;
    }

    /// H4: the election of patrol `key` over all its loaded fit members wherever they stand (one pass over the entity map, only when the patrol has no fit
    /// leader: its first step of a night, after the leader's death, after a load): the best rank, then merit, then UUID (`ranks::leader`). The leader's
    /// (entity id, UUID, position, yaw); the yaw is the first heading of a new record (until the leader's first step).
    fn vox_squad_elect(&self, cfg: &VoxConfig, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx, key: (i32, u8)) -> Option<Elected> {
        // (id, (rank, merit, uuid), position, yaw)
        let mut c: Vec<Candidate> = Vec::new();
        if squad_fit(cfg, ax.vil.vox.as_deref(), ax.age, l.health, Some(key.0), key) {
            let g = ax.vil.vox.as_deref().and_then(|v| v.guard.as_ref())?;
            c.push((e.id, (g.rank, g.merit, e.uuid), (e.x, e.y, e.z), e.yaw));
        }
        for (&id, en) in self.entity_map.iter() {
            let Entity::PathMob(m) = en else { continue };
            if id == e.id || m.kind != MobKind::Villager || !self.vox_squad_fit(cfg, id, m, key) {
                continue;
            }
            let Some(g) = m.vil.vox.as_deref().and_then(|v| v.guard.as_ref()) else { continue };
            c.push((id, (g.rank, g.merit, m.base.uuid), (m.base.x, m.base.y, m.base.z), m.base.yaw));
        }
        let i = ranks::leader(&c.iter().map(|r| r.1).collect::<Vec<_>>())?;
        let (id, (_, _, uuid), pos, yaw) = c[i];
        Some((id, uuid, pos, yaw))
    }

    /// H4 (F8, #11): the leader's note of a step: the patrol's heading follows its movement since the last note that moved it (`ranks::heading_step`).
    fn vox_squad_note(&mut self, e: &EntityBase, ax: &AnimalCtx) {
        let Some(patrol) = ax.vil.vox.as_deref().and_then(|v| v.guard.as_ref()).map(|g| g.patrol).filter(|p| *p != 0) else { return };
        let Some(home) = self.vox_squad_home(e.id, e.x, e.z) else { return };
        let Some(s) = self.vox.as_mut().and_then(|w| w.rt.squads.get_mut(&(home, patrol))) else { return };
        if s.leader != e.id {
            return;
        }
        if let Some(h) = ranks::heading_step(s.last, (e.x, e.z)) {
            s.heading = h;
            s.last = (e.x, e.z);
        }
    }

    /// What the guard knows of its group: the leader, its slot, the retreats, the aura. H4: read from the patrol's record ([`Self::vox_squad_refresh`] runs
    /// first): the members are its list, read live by id (no query); a guard outside the list (a straggler) still has the patrol's leader and walks to it.
    fn vox_squad(&self, cfg: &VoxConfig, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) -> Option<Squad> {
        struct Row {
            id: u64,
            me: bool,
            rank: u8,
            merit: u16,
            uuid: (i64, i64),
            pos: (f64, f64, f64),
            frac: f32,
        }
        let g = ax.vil.vox.as_deref()?.guard.as_ref()?;
        if g.patrol == 0 {
            return None;
        }
        let key = (self.vox_squad_home(e.id, e.x, e.z)?, g.patrol);
        let s = self.vox.as_ref()?.rt.squads.get(&key)?;
        let row_of = |id: u64, m: &PathMob| -> Option<Row> {
            if !self.vox_squad_fit(cfg, id, m, key) {
                return None;
            }
            let og = m.vil.vox.as_deref()?.guard.as_ref()?;
            Some(Row { id, me: false, rank: og.rank, merit: og.merit, uuid: m.base.uuid, pos: (m.base.x, m.base.y, m.base.z), frac: m.living.health / m.living.max_health.max(1.0) })
        };
        let mut rows = vec![Row { id: e.id, me: true, rank: g.rank, merit: g.merit, uuid: e.uuid, pos: (e.x, e.y, e.z), frac: l.health / l.max_health.max(1.0) }];
        for &id in &s.members {
            if id == e.id {
                continue;
            }
            if let Some(Entity::PathMob(m)) = self.entity_map.get(&id) {
                rows.extend(row_of(id, m));
            }
        }
        let li = match rows.iter().position(|r| r.id == s.leader) {
            Some(i) => i,
            None => match self.entity_map.get(&s.leader) {
                Some(Entity::PathMob(m)) if row_of(s.leader, m).is_some() => {
                    rows.extend(row_of(s.leader, m));
                    rows.len() - 1
                }
                // (the leader fell since the list was built: the best of the list until the next refresh)
                _ => ranks::leader(&rows.iter().map(|r| (r.rank, r.merit, r.uuid)).collect::<Vec<_>>())?,
            },
        };
        let mut followers: Vec<usize> = (0..rows.len()).filter(|&i| i != li).collect();
        followers.sort_by(|&a, &b| rows[b].rank.cmp(&rows[a].rank).then(rows[b].merit.cmp(&rows[a].merit)).then(rows[a].uuid.cmp(&rows[b].uuid)).then(rows[a].id.cmp(&rows[b].id)));
        let slot = followers.iter().position(|&i| rows[i].me).unwrap_or(0);
        let thr = |r: &Row| if r.rank == rank::CENTURION { cfg.rank_aura_retreat } else { cfg.guard_go_home_health };
        let ar = f64::from(cfg.rank_aura_radius);
        let aura = rows.iter().any(|r| {
            let (dx, dz) = (r.pos.0 - e.x, r.pos.2 - e.z);
            r.rank == rank::CENTURION && dx * dx + dz * dz <= ar * ar
        });
        let lead = &rows[li];
        Some(Squad {
            leader_is_me: lead.me,
            leader: lead.pos,
            // H4 (#11): the wedge follows the march (the leader's movement), not where the leader looks
            yaw: s.heading,
            slot,
            size: rows.len(),
            retreated: rows.iter().filter(|r| f64::from(r.frac) < thr(r)).count(),
            leader_retreats: f64::from(lead.frac) < thr(lead),
            aura,
        })
    }

    /// One step of a guard of a patrol (every 20 ticks, staggered by the entity id; the rest of the time it keeps walking): retreat when hurt, else the leader
    /// hunts (the patrol's sector) or waits at the bell while the others hold their slots behind it.
    #[allow(clippy::too_many_arguments)]
    fn vox_group_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, centre: (i32, i32, i32), muster: bool, seat: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        if !muster && ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
            // a guard that patrols the night has not slept: the night counts as its rest
            vox_mut(ax).flags |= flag::SLEPT;
        }
        // (a step is `patrol.leader-scan` ticks, 20 by default: the leader's scan, the retreat and the slots all run on it)
        let step = i64::from(cfg.patrol_leader_scan.max(1));
        if (self.time + e.id as i64) % step != 0 {
            return;
        }
        // H4 (#15): the band's coverage is runtime only: after a load in the night (or a clock set into it) it is gone until the next dusk. The first patrol
        // step of a guard of a village without an entry, inside the patrol window, runs the dusk again: the same sectors (by the night), the same chunks. The
        // dusk always writes an entry (an empty one too), so this runs once per village and night.
        if !muster && in_window(self.day_time.rem_euclid(24000) as i32, cfg.guard_patrol_start, cfg.guard_patrol_end) {
            if let Some(vi) = self.vox_guard_village(e.x, e.z) {
                if self.vox.as_ref().is_some_and(|w| !w.rt.covered_by.contains_key(&vi)) {
                    if let Some(c) = self.vox.as_ref().map(|w| w.cfg.clone()) {
                        self.vox_patrols_dusk(&c, vi);
                    }
                }
            }
        }
        // H4 (F8): the patrol's record (leader, member list) is refreshed once a step for the whole patrol; every member reads it in `vox_squad`
        self.vox_squad_refresh(cfg, e, l, ax);
        let Some(sq) = self.vox_squad(cfg, e, l, ax) else {
            if !muster {
                self.vox_hunt_step(cfg, e, l, nav, ax, centre, spot, timer, step as i32, 0);
            }
            return;
        };
        // the leader's movement turns the patrol's heading
        if sq.leader_is_me {
            self.vox_squad_note(e, ax);
        }
        // the aura: x1.1 damage within 12 blocks of the Centurion; its retreat line is lower
        if let Some(g) = ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()) {
            let level = ax.vil.vox.as_ref().map_or(1, |v| v.level);
            l.attack_damage = Some(rank_damage(cfg, level, g) * if sq.aura { cfg.rank_aura_damage } else { 1.0 });
        }
        super::show::set_activity(ax, act::MARCH);
        let frac = f64::from(l.health / l.max_health.max(1.0));
        let thr = if sq.aura { cfg.rank_aura_retreat } else { cfg.guard_go_home_health };
        let half = sq.size >= 2 && sq.retreated * 2 >= sq.size;
        if !muster && (frac < thr || (sq.leader_retreats || half) && sq.size >= 2) {
            // home: the member alone, or the whole group when the leader falls low or half of it retreated
            if *spot != Some(centre) {
                *spot = Some(centre);
                *timer = 24000;
                self.vox_walk_to(e, l, nav, (f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5), 0.6, ax.safe_fall);
            }
            return;
        }
        if *spot == Some(centre) {
            *spot = None;
            *timer = 0;
        }
        // (VOX places P6: a muster with a seat of the heart: every member stands on its own seat, the Centurion too; nobody walks into the bell's cell)
        if muster && seat != centre {
            let (dx, dz) = (e.x - (f64::from(seat.0) + 0.5), e.z - (f64::from(seat.2) + 0.5));
            if dx * dx + dz * dz > 1.0 && nav.is_done() {
                // (audit S2, review R6: a seat the walk gave up (walled in, fenced round) is lost: the guard takes another outer seat of the heart; the goal's refresh hands the new
                // cell to the walk)
                if !self.vox_walk_to(e, l, nav, (f64::from(seat.0) + 0.5, f64::from(seat.1), f64::from(seat.2) + 0.5), 0.6, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    let _ = self.place_shuffle(e);
                }
            }
            return;
        }
        if sq.leader_is_me {
            if muster {
                let (dx, dz) = (e.x - (f64::from(centre.0) + 0.5), e.z - (f64::from(centre.2) + 0.5));
                if dx * dx + dz * dz > 9.0 && nav.is_done() {
                    self.vox_walk_to(e, l, nav, (f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5), 0.6, ax.safe_fall);
                }
            } else {
                let patrol = ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).map_or(0, |g| g.patrol);
                // A3-2b: the leader hands the hostiles near it to its members (a wider look while it hunts)
                let range = f64::from(if spot.is_some() { cfg.guard_hunt_radius_active } else { cfg.guard_hunt_radius });
                self.vox_leader_scan(cfg, e.id, (e.x, e.y, e.z), patrol, range);
                self.vox_hunt_step(cfg, e, l, nav, ax, centre, spot, timer, step as i32, patrol);
            }
            return;
        }
        // a follower: its slot behind the leader; far from the leader: path to it (to the bell while mustering)
        let (ox, oz) = ranks::slot_offset(sq.slot, sq.yaw);
        let (sx, sz) = (sq.leader.0 + ox, sq.leader.2 + oz);
        let d_leader = ((e.x - sq.leader.0).powi(2) + (e.z - sq.leader.2).powi(2)).sqrt();
        let d_slot = ((e.x - sx).powi(2) + (e.z - sz).powi(2)).sqrt();
        if d_leader > f64::from(cfg.patrol_regroup_distance) {
            let (tx, ty, tz) = if muster { (f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5) } else { sq.leader };
            self.vox_walk_to(e, l, nav, (tx, ty, tz), 0.6, ax.safe_fall);
        } else if d_slot > f64::from(cfg.patrol_slot_slack) {
            // (H4: a follower well off its slot hurries a little, so the wedge closes up on the march)
            self.vox_walk_to(e, l, nav, (sx, sq.leader.1, sz), if d_slot > SLOT_HURRY_DIST { SLOT_HURRY_SPEED } else { SLOT_SPEED }, ax.safe_fall);
        }
    }

    /// The goal tick of `PHASE_MUSTER` (walk to the bell, line up behind the Centurion; `spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_muster_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, target: (i32, i32, i32), goto: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        self.vox_group_tick(cfg, e, l, nav, ax, target, true, goto, spot, timer);
    }

    /// The patrol of a guard of a group (plan 1.8 with GUARDS B): only the leader hunts; see [`Self::vox_group_tick`]. A guard in no patrol patrols alone (alpha 1).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_patrol_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, center: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        if cfg.parts.patrols_on() && ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).is_some_and(|g| g.patrol != 0) {
            self.vox_group_tick(cfg, e, l, nav, ax, center, false, center, spot, timer);
            return;
        }
        if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
            // a guard that patrols the night has not slept: the night counts as its rest
            vox_mut(ax).flags |= flag::SLEPT;
        }
        self.vox_hunt_step(cfg, e, l, nav, ax, center, spot, timer, 1, 0);
    }

    /// The hunting spot of a patrol (plan 1.8): every `guard-patrol-interval` ticks a spot in the ring around the village where the block light is low, in the
    /// patrol's sector when `patrol` is not 0, then the walk there; back to the centre beyond `go-home-distance`. `dt` ticks passed since the last call.
    /// A3-2b: a spot is within `guard.path-max` of the guard (`patrol.path-max-optio` while an Optio of the patrol is alive); the walk is given up after
    /// `walk.giveup` ticks without reaching it; a pick that finds no spot waits 40 ticks before it tries 8 candidates again (`timer` is the walk's budget, the
    /// stay at the spot, or that wait).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_hunt_step(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, center: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32, dt: i32, patrol: u8) {
        *timer -= dt;
        let vi = self.vox_village_at(center.0, center.1, center.2);
        let radius = vi.and_then(|i| self.vox.as_ref().map(|v| v.villages[i].radius)).unwrap_or(32).max(16);
        let far = {
            let (dx, dz) = (e.x - center.0 as f64, e.z - center.2 as f64);
            (dx * dx + dz * dz).sqrt()
        };
        if far > (radius + cfg.guard_go_home_distance) as f64 {
            *spot = None;
            *timer = 0;
            if nav.is_done() {
                self.vox_walk_to(e, l, nav, (center.0 as f64 + 0.5, center.1 as f64, center.2 as f64 + 0.5), 0.6, ax.safe_fall);
            }
            return;
        }
        match *spot {
            Some(s) if *timer > 0 => {
                // on the way (a far spot is walked in steps: the walk repeats when the path is done), or at the spot for the rest of the interval
                let (dx, dz) = (e.x - (f64::from(s.0) + 0.5), e.z - (f64::from(s.2) + 0.5));
                if dx * dx + dz * dz <= 9.0 {
                    *timer = (*timer).min(cfg.guard_patrol_interval);
                } else if nav.is_done() {
                    self.vox_walk_to(e, l, nav, (f64::from(s.0) + 0.5, f64::from(s.1), f64::from(s.2) + 0.5), 0.6, ax.safe_fall);
                }
                return;
            }
            // the wait after a failed pick
            None if *timer > 0 => return,
            _ => {}
        }
        // the patrol's sector tonight (an arc of the ring), if any
        let arc = (patrol != 0)
            .then(|| vi.and_then(|i| self.vox.as_ref()?.villages[i].patrols.iter().find(|q| q.id == patrol).map(|q| q.sector)))
            .flatten()
            .filter(|&s| s >= 0)
            .map(|s| ranks::sector_arc(s as usize, ranks::sector_count(cfg, radius)));
        let optio = patrol != 0 && vi.is_some_and(|i| self.vox_patrol_has_optio(i, patrol));
        let cap = if optio { cfg.patrol_path_max_optio } else { cfg.guard_path_max };
        for _ in 0..8 {
            let f = l.random.next_float() as f64;
            let ang = match arc {
                Some((a, b)) => a + f * (b - a),
                None => f * std::f64::consts::TAU,
            };
            let d = radius as f64 + l.random.next_float() as f64 * cfg.guard_ring_margin as f64;
            let (x, z) = (center.0 + (ang.cos() * d) as i32, center.2 + (ang.sin() * d) as i32);
            let mut found = None;
            for dy in (-8..=8).rev() {
                let y = center.1 + dy;
                let (below, feet, head) = (self.vox_block(x, y - 1, z), self.vox_block(x, y, z), self.vox_block(x, y + 1, z));
                if below > 0 && crate::block::by_id(below).is_some_and(|b| b.is_solid) && feet == 0 && head == 0 {
                    found = Some(y);
                    break;
                }
            }
            let Some(y) = found else { continue };
            if self.block_light_at(x, y, z) >= cfg.guard_light_max {
                continue;
            }
            // (the straight line is the shortest a path can be)
            let (dx, dz) = (f64::from(x) + 0.5 - e.x, f64::from(z) + 0.5 - e.z);
            if dx * dx + dz * dz > f64::from(cap) * f64::from(cap) {
                continue;
            }
            if self.vox_walk_to(e, l, nav, (x as f64 + 0.5, y as f64, z as f64 + 0.5), 0.6, ax.safe_fall) {
                if nav.path.as_ref().is_some_and(|p| p.length > cap) {
                    nav.path = None;
                    continue;
                }
                *spot = Some((x, y, z));
                *timer = cfg.walk_giveup.max(1);
                return;
            }
        }
        // no spot: stand, and try again in 40 ticks
        *spot = None;
        *timer = 40;
    }

    /// A3-2b, the leader's scan (every `patrol.leader-scan` ticks): each hostile within `patrol.leash` of the leader goes to the nearest free member of the
    /// patrol within 40 blocks (`rt.assign`, member -> hostile); stale entries (a dead or gone member or hostile, a hostile beyond the leash) are dropped first.
    /// `range` is the look around the leader (`guard.hunt-radius`, `guard.hunt-radius-active` while hunting); only hostiles inside the leash are handed out.
    /// Returns the number of new assignments.
    pub(in crate::world) fn vox_leader_scan(&mut self, cfg: &VoxConfig, lid: u64, pos: (f64, f64, f64), patrol: u8, range: f64) -> usize {
        if patrol == 0 || !cfg.parts.patrols_on() {
            return 0;
        }
        let at = |w: &World, id: u64| -> Option<(f64, f64, f64)> {
            match w.entity_map.get(&id) {
                Some(Entity::PathMob(m)) if m.living.health > 0.0 => Some((m.base.x, m.base.y, m.base.z)),
                _ => None,
            }
        };
        // the stale entries: only this leader's (the others are the other patrols'); a gone member or leader's entry is anyone's to drop
        let stale: Vec<u64> = {
            let Some(vox) = self.vox.as_ref() else { return 0 };
            vox.rt
                .assign
                .iter()
                .filter(|&(&k, &t)| {
                    let owner = vox.rt.assign_owner.get(&k).copied().unwrap_or(lid);
                    k == lid || at(self, k).is_none() || (owner != lid && at(self, owner).is_none()) || (owner == lid && !at(self, t).is_some_and(|p| ranks::within_leash(pos, p, cfg.patrol_leash)))
                })
                .map(|(&k, _)| k)
                .collect()
        };
        if let Some(vox) = self.vox.as_mut() {
            for k in stale {
                vox.rt.assign.remove(&k);
                vox.rt.assign_owner.remove(&k);
            }
        }
        let Some(my_village) = self.vox_squad_home(lid, pos.0, pos.2) else { return 0 };
        // the free members of the patrol (H4: the patrol's member list while this leader's record is fresh, else one villager query)
        let step = i64::from(cfg.patrol_leader_scan.max(1));
        let now = self.time;
        let cached = self.vox.as_ref().and_then(|v| v.rt.squads.get(&(my_village, patrol))).filter(|s| s.leader == lid && now >= s.built && now - s.built < step).map(|s| s.members.clone());
        let near = match cached {
            Some(ids) => ids,
            None => {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.squad_queries += 1;
                }
                self.vox_villagers_near(pos.0, pos.1, pos.2, SQUAD_RANGE_H, SQUAD_RANGE_V)
            }
        };
        let mut members: Vec<(u64, (f64, f64, f64))> = Vec::new();
        for id in near {
            if id == lid || self.vox.as_ref().is_none_or(|v| v.rt.assign.contains_key(&id)) {
                continue;
            }
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            let Some(g) = v.guard.as_ref() else { continue };
            if v.prof != Prof::Guard || v.bandit || m.age < 0 || g.patrol != patrol || self.vox_squad_home(id, m.base.x, m.base.z) != Some(my_village) || !eligible(cfg, g) || m.living.health <= 0.0 {
                continue;
            }
            members.push((id, (m.base.x, m.base.y, m.base.z)));
        }
        if members.is_empty() {
            return 0;
        }
        members.sort_by_key(|m| m.0);
        // the hostiles inside the leash that nobody has yet
        let r = range.max(f64::from(cfg.patrol_leash));
        let b = Aabb::new(pos.0 - r, pos.1 - 6.0, pos.2 - r, pos.0 + r, pos.1 + 6.0, pos.2 + r);
        let ids = self.entities_in_box_of_by(None, &b, section_class::MONSTER, |en| {
            matches!(en, Entity::PathMob(m) if super::super::targets::is_monster_kind(m.kind) && !matches!(m.kind, MobKind::Creeper | MobKind::Enderman) && m.living.health > 0.0)
        });
        let mut hostiles: Vec<(u64, (f64, f64, f64))> = Vec::new();
        for id in ids {
            if self.vox.as_ref().is_none_or(|v| v.rt.assign.values().any(|&t| t == id)) {
                continue;
            }
            let Some(p) = at(self, id) else { continue };
            if ranks::within_leash(pos, p, cfg.patrol_leash) {
                hostiles.push((id, p));
            }
        }
        let d2 = |p: (f64, f64, f64)| (p.0 - pos.0).powi(2) + (p.1 - pos.1).powi(2) + (p.2 - pos.2).powi(2);
        hostiles.sort_by(|a, b| d2(a.1).total_cmp(&d2(b.1)).then(a.0.cmp(&b.0)));
        let given = ranks::assign_nearest(&hostiles, &members);
        let Some(vox) = self.vox.as_mut() else { return 0 };
        for &(m, h) in &given {
            vox.rt.assign.insert(m, h);
            vox.rt.assign_owner.insert(m, lid);
        }
        given.len()
    }

    /// A3-2b, after the target selector of a villager (hook in `mobs.rs`): a patrol follower's target is the one the leader gave it, and it drops any target
    /// more than `patrol.leash` blocks from the leader (the selector picks within 16 blocks of the follower alone). Every 4 ticks, only for a guard of a patrol
    /// with a target or an assignment; the leader is not leashed. A guard of no patrol and a villager are untouched.
    pub(in crate::world) fn vox_patrol_target_hook(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, ax: &AnimalCtx) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.patrols_on() {
            return;
        }
        let assigned = vox.rt.assign.get(&e.id).copied();
        if m.attack_target.is_none() && assigned.is_none() {
            if !vox.rt.leash_ok.is_empty() {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.leash_ok.remove(&e.id);
                }
            }
            return;
        }
        // every 4 ticks, and at once for a target the leash check has not passed yet (the selector re-picks a hostile beyond the leash: no drift out of it)
        let fresh = m.attack_target.is_some_and(|t| vox.rt.leash_ok.get(&e.id) != Some(&t));
        if !fresh && (self.time + e.id as i64) % 4 != 0 {
            return;
        }
        if !ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit && v.guard.as_ref().is_some_and(|g| g.patrol != 0)) {
            return;
        }
        // VOX-COMBAT: under an alert the patrol defends the village, each guard by its own choice (no leash, no assignment)
        if self.vox_guard_alerted(ax).is_some() {
            if self.vox.as_ref().is_some_and(|v| v.rt.assign.contains_key(&e.id)) {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.assign.remove(&e.id);
                    v.rt.assign_owner.remove(&e.id);
                }
            }
            return;
        }
        let cfg = vox.cfg.clone();
        self.vox_squad_refresh(&cfg, e, l, ax);
        let Some(sq) = self.vox_squad(&cfg, e, l, ax) else { return };
        let forget = |w: &mut World| {
            if let Some(v) = w.vox.as_mut() {
                v.rt.assign.remove(&e.id);
                v.rt.assign_owner.remove(&e.id);
            }
        };
        if sq.leader_is_me {
            forget(self);
            // VOX-FIGHT-RB1: a fighting leader goes on handing the hostiles near it to its members (the hand-out is in the patrol phase of the schedule goal,
            // which yields to a guard with a target)
            if m.attack_target.is_some() && ax.vil.vox.as_deref().is_some_and(|v| self.vox_out_on_patrol(&cfg, v)) {
                let patrol = ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).map_or(0, |g| g.patrol);
                self.vox_leader_scan(&cfg, e.id, (e.x, e.y, e.z), patrol, f64::from(cfg.guard_hunt_radius));
            }
            return;
        }
        let at = |w: &World, id: u64| -> Option<(f64, f64, f64)> {
            match w.entity_map.get(&id) {
                Some(Entity::PathMob(t)) if t.living.health > 0.0 => Some((t.base.x, t.base.y, t.base.z)),
                _ => None,
            }
        };
        if let Some(t) = m.attack_target {
            if at(self, t).is_some_and(|p| !ranks::within_leash(sq.leader, p, cfg.patrol_leash)) {
                m.attack_target = None;
                // (VOX-COMBAT item 22: not picked again at once, the selector takes another: no target flicker at the leash)
                self.vox_guard_shun(e.id, t);
                if assigned == Some(t) {
                    forget(self);
                }
            } else if let Some(v) = self.vox.as_mut() {
                v.rt.leash_ok.insert(e.id, t);
            }
        }
        if let Some(t) = assigned.filter(|_| self.vox.as_ref().is_some_and(|v| v.rt.assign.contains_key(&e.id))) {
            match at(self, t) {
                Some(p) if ranks::within_leash(sq.leader, p, cfg.patrol_leash) => {
                    if m.attack_target != Some(t) {
                        m.attack_target = Some(t);
                    }
                }
                _ => forget(self),
            }
        }
    }

    /// A King's edit of the Guards tab (`PatrolEdit`, validated by the caller: village exists, the player is a King): `op` 0 move guard `nid` to `patrol`, 1 pin
    /// `patrol` to `sector` (-1 unpin), 2 garrison on (`patrol` 1) or off (0) for the guard, 3 rename `patrol`. A moved guard is a Legionary unless it fills a vacancy.
    pub fn vox_patrol_edit_apply(&mut self, vi: usize, op: u8, nid: i32, patrol: u8, sector: i8, name: &str) -> Result<(), &'static str> {
        let Some(vox) = self.vox.as_ref() else { return Err("Guard patrols are off.") };
        let cfg = vox.cfg.clone();
        if !cfg.parts.patrols_on() {
            return Err("Guard patrols are off.");
        }
        let Some(rec) = vox.villages.get(vi) else { return Err("No such village.") };
        let patrols: Vec<u8> = rec.patrols.iter().map(|q| q.id).collect();
        let s_n = ranks::sector_count(&cfg, rec.radius.max(16));
        match op {
            0 | 2 => {
                let guards = self.vox_guards_of(vi);
                let Some(g) = guards.iter().find(|g| g.nid == nid) else { return Err("That guard is not here.") };
                let eid = g.eid;
                match op {
                    0 => {
                        if !patrols.contains(&patrol) {
                            return Err("There is no such patrol.");
                        }
                        // a vacancy of the new patrol (no Centurion, no Optio) is filled by the guard
                        let others: Vec<&GuardInfo> = guards.iter().filter(|o| o.g.patrol == patrol && o.eid != eid).collect();
                        let rk = if !others.iter().any(|o| o.g.rank == rank::CENTURION) && !others.is_empty() {
                            rank::CENTURION
                        } else if !others.iter().any(|o| o.g.rank == rank::OPTIO) && !others.is_empty() {
                            rank::OPTIO
                        } else {
                            rank::LEGIONARY
                        };
                        self.vox_with_guard(eid, |v, l| {
                            let gs = v.guard.as_mut().expect("a guard");
                            (gs.patrol, gs.rank, gs.garrison) = (patrol, rk, false);
                            apply_rank_stats(&cfg, v, l);
                        });
                    }
                    _ => {
                        let on = patrol != 0;
                        self.vox_with_guard(eid, |v, l| {
                            let gs = v.guard.as_mut().expect("a guard");
                            gs.garrison = on;
                            if on {
                                (gs.patrol, gs.rank) = (0, rank::NONE);
                            }
                            apply_rank_stats(&cfg, v, l);
                        });
                    }
                }
                Ok(())
            }
            1 => {
                if sector >= s_n as i8 || sector < -1 {
                    return Err("There is no such sector.");
                }
                let rec = &mut self.vox.as_mut().expect("on").villages[vi];
                let Some(q) = rec.patrols.iter_mut().find(|q| q.id == patrol) else { return Err("There is no such patrol.") };
                q.pin = sector;
                Ok(())
            }
            3 => {
                let clean: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(24).collect();
                if clean.is_empty() {
                    return Err("A patrol needs a name.");
                }
                let rec = &mut self.vox.as_mut().expect("on").villages[vi];
                let Some(q) = rec.patrols.iter_mut().find(|q| q.id == patrol) else { return Err("There is no such patrol.") };
                q.name = clean;
                Ok(())
            }
            _ => Err("Unknown edit."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::PathMob;

    #[test]
    fn eligibility_needs_morale_and_no_garrison() {
        let c = VoxConfig::default();
        let mut g = new_guard(&c, 0);
        assert!(eligible(&c, &g));
        g.garrison = true;
        assert!(!eligible(&c, &g));
        g.garrison = false;
        g.morale = c.patrol_morale_min - 1;
        assert!(!eligible(&c, &g));
    }

    #[test]
    fn rank_bonuses_follow_the_users_numbers() {
        let c = VoxConfig::default();
        assert_eq!(rank_bonus(&c, rank::LEGIONARY), (0, 0.0));
        assert_eq!(rank_bonus(&c, rank::OPTIO), (2, 0.5));
        assert_eq!(rank_bonus(&c, rank::CENTURION), (4, 1.0));
    }

    fn town(n: usize) -> (World, Vec<u64>) {
        let mut w = World::new(true);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        let cfg = Arc::new(VoxConfig::default());
        let mut vw = crate::vox_ext::VoxWorld::new(cfg.clone());
        vw.villages.push(VoxVillage { id: 1, radius: 20, ..Default::default() });
        w.vox = Some(Box::new(vw));
        let mut ids = Vec::new();
        for i in 0..n {
            let mut m = w.new_villager(0, 1.5 + i as f64, 61.0, 2.5);
            World::set_position_and_angles(&mut m.base, &mut m.living, 1.5 + i as f64, 61.0, 2.5, 0.0, 0.0);
            let mut v = VoxVillager::fresh(-1);
            v.prof = Prof::Guard;
            v.guard = Some(new_guard(&cfg, i as i64));
            m.vil.vox = Some(super::share(v));
            w.add_loaded_entity(Entity::PathMob(Box::new(m)));
            ids.push(w.next_entity_id);
        }
        (w, ids)
    }

    #[test]
    fn seven_guards_form_two_patrols_each_with_one_centurion_and_the_band_refuses_half_the_spawns() {
        let (mut w, ids) = town(7);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        assert_eq!(gs.len(), 7);
        for q in [1u8, 2] {
            let m: Vec<_> = gs.iter().filter(|g| g.g.patrol == q).collect();
            assert!(m.len() == 4 || m.len() == 3, "{}", m.len());
            assert_eq!(m.iter().filter(|g| g.g.rank == rank::CENTURION).count(), 1);
            assert_eq!(m.iter().filter(|g| g.g.rank == rank::OPTIO).count(), 1);
        }
        assert_eq!(w.vox.as_ref().unwrap().villages[0].patrols.len(), 2);
        assert_eq!(w.vox.as_ref().unwrap().villages[0].patrols[1].name, "II Century");
        // a Centurion has +4 health
        let c = gs.iter().find(|g| g.g.rank == rank::CENTURION).unwrap();
        let Some(Entity::PathMob(m)) = w.entity_map.get(&c.eid) else { panic!() };
        assert_eq!(m.living.max_health as i32, health_of(&cfg, 1) as i32 + 4);
        // dusk: two patrols take two of the four sectors
        w.vox_patrols_dusk(&cfg, 0);
        assert_eq!(w.vox.as_ref().unwrap().villages[0].coverage, 50);
        let covered = w.vox.as_ref().unwrap().rt.covered_chunks.clone();
        assert!(!covered.is_empty());
        let inside = *covered.iter().next().unwrap();
        let refused = (0..2000).filter(|&t| {
            w.time = t;
            w.vox_patrols_spawn_refused(inside.0 * 16 + 3, 64, inside.1 * 16 + 5)
        });
        let n = refused.count();
        assert!((800..1200).contains(&n), "{n}");
        w.time = 5;
        assert!(!w.vox_patrols_spawn_refused(0, 64, 0), "the village itself is no band");
        // dawn clears the coverage and rolls the form over
        w.vox_with_guard(ids[0], |v, _| v.guard.as_mut().unwrap().form = [3, 1, 0]);
        w.vox_patrols_dawn(&cfg, 0, 1);
        assert!(w.vox.as_ref().unwrap().rt.covered_chunks.is_empty());
        let g = w.vox_guards_of(0).into_iter().find(|g| g.eid == ids[0]).unwrap();
        assert_eq!(g.g.form, [0, 3, 1]);
    }

    #[test]
    fn the_dawn_removes_exactly_the_chunks_the_dusk_flagged_and_the_end_of_the_patrols_clears_the_rest() {
        let (mut w, _) = town(7);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        w.vox_patrols_dusk(&cfg, 0);
        assert!(!w.vox.as_ref().unwrap().rt.covered_chunks.is_empty());
        // the vanilla radius changed in the night (a door was found): the old recomputation would have left chunks flagged
        w.vox.as_mut().unwrap().villages[0].radius = 90;
        w.vox_patrols_dawn(&cfg, 0, 1);
        assert!(w.vox.as_ref().unwrap().rt.covered_chunks.is_empty(), "nothing stays flagged");
        // a village whose dawn never runs: the clock passing `guard.patrol-end` clears the set
        w.vox_patrols_dusk(&cfg, 0);
        assert!(!w.vox.as_ref().unwrap().rt.covered_chunks.is_empty());
        w.vox.as_mut().unwrap().rt.clear_covered();
        assert!(w.vox.as_ref().unwrap().rt.covered_chunks.is_empty() && w.vox.as_ref().unwrap().rt.covered_by.is_empty());
    }

    #[test]
    fn an_empty_village_and_a_lone_guard_do_not_crash_and_the_edits_work() {
        let (mut w, ids) = town(0);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        w.vox_patrols_dusk(&cfg, 0);
        w.vox_patrols_dawn(&cfg, 0, 1);
        assert!(ids.is_empty() && !w.vox_patrols_spawn_refused(0, 64, 0));
        let (mut w, ids) = town(1);
        w.vox_patrols_muster(&cfg, 0);
        let g = w.vox_guards_of(0).pop().unwrap();
        assert_eq!((g.g.patrol, g.g.rank), (1, rank::LEGIONARY));
        let nid = g.nid;
        assert!(w.vox_patrol_edit_apply(0, 3, 0, 1, 0, "  The Wall ").is_ok());
        assert_eq!(w.vox.as_ref().unwrap().villages[0].patrols[0].name, "The Wall");
        assert!(w.vox_patrol_edit_apply(0, 1, 0, 1, 2, "").is_ok());
        assert_eq!(w.vox.as_ref().unwrap().villages[0].patrols[0].pin, 2);
        assert!(w.vox_patrol_edit_apply(0, 1, 0, 1, 9, "").is_err());
        assert!(w.vox_patrol_edit_apply(0, 0, nid, 7, 0, "").is_err());
        assert!(w.vox_patrol_edit_apply(0, 2, nid, 1, 0, "").is_ok());
        let g = w.vox_guards_of(0).pop().unwrap();
        assert!(g.g.garrison && g.g.patrol == 0 && !eligible(&cfg, &g.g));
        let _ = ids;
    }

    fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
        let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added")
    }

    fn ctx(m: &PathMob) -> AnimalCtx {
        AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil: m.vil.clone(), witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
    }

    /// Runs the post-selector hook for guard `id` with `target` as its attack target (the guard is out of the map as it is while it ticks); returns what it keeps.
    fn hook(w: &mut World, id: u64, target: Option<u64>) -> Option<u64> {
        w.time = 400 - (id % 4) as i64;
        let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("a guard") };
        m.mob.attack_target = target;
        let ax = ctx(&m);
        w.vox_patrol_target_hook(&m.base, &m.living, &mut m.mob, &ax);
        let kept = m.mob.attack_target;
        w.entity_map.insert(id, Entity::PathMob(m));
        kept
    }

    #[test]
    fn a_follower_drops_a_zombie_14_blocks_out_and_keeps_one_10_blocks_out() {
        let (mut w, _) = town(3);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        let leader = gs.iter().find(|g| g.g.rank == rank::CENTURION).expect("a Centurion").clone();
        let follower = gs.iter().find(|g| g.g.rank != rank::CENTURION).expect("a follower").eid;
        let far = zombie_at(&mut w, leader.pos.0 + 14.0, leader.pos.2);
        let near = zombie_at(&mut w, leader.pos.0 + 10.0, leader.pos.2);
        assert_eq!(hook(&mut w, follower, Some(far)), None, "beyond the leash");
        assert_eq!(hook(&mut w, follower, Some(near)), Some(near), "inside the leash");
        // the leader is not leashed; a guard with nothing to drop is left alone
        assert_eq!(hook(&mut w, leader.eid, Some(far)), Some(far));
        assert_eq!(hook(&mut w, follower, None), None);
        // an assignment of a hostile that ran beyond the leash is forgotten
        w.vox.as_mut().unwrap().rt.assign.insert(follower, far);
        assert_eq!(hook(&mut w, follower, None), None);
        assert!(w.vox.as_ref().unwrap().rt.assign.is_empty());
    }

    #[test]
    fn the_leader_hands_a_zombie_to_the_nearest_free_member_who_then_attacks_it() {
        let (mut w, _) = town(3);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        let leader = gs.iter().find(|g| g.g.rank == rank::CENTURION).expect("a Centurion").clone();
        let mut followers: Vec<&GuardInfo> = gs.iter().filter(|g| g.g.rank != rank::CENTURION).collect();
        // (the guards stand in a row along x, z the same: the largest x is nearest to a zombie out east)
        followers.sort_by(|a, b| b.pos.0.total_cmp(&a.pos.0));
        let patrol = leader.g.patrol;
        let z1 = zombie_at(&mut w, 6.5, 2.5);
        assert_eq!(w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0), 1);
        assert_eq!(w.vox.as_ref().unwrap().rt.assign.get(&followers[0].eid), Some(&z1));
        assert_eq!(w.vox.as_ref().unwrap().rt.assign.len(), 1);
        // nothing new on the next scan; a zombie 14 blocks out is beyond the leash
        let _far = zombie_at(&mut w, leader.pos.0 + 14.0, 2.5);
        assert_eq!(w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 24.0), 0);
        // the second zombie goes to the other free member
        let z2 = zombie_at(&mut w, 6.5, 3.5);
        assert_eq!(w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0), 1);
        assert_eq!(w.vox.as_ref().unwrap().rt.assign.get(&followers[1].eid), Some(&z2));
        // a third finds nobody free
        let _z3 = zombie_at(&mut w, 6.5, 4.5);
        assert_eq!(w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0), 0);
        // the member attacks what it was given
        assert_eq!(hook(&mut w, followers[0].eid, None), Some(z1));
        // a dead target frees its member at the next scan
        if let Some(Entity::PathMob(z)) = w.entity_map.get_mut(&z1) {
            z.living.health = 0.0;
        }
        w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0);
        assert!(!w.vox.as_ref().unwrap().rt.assign.values().any(|&t| t == z1));
        // a guard of no patrol and a village without guards do no harm
        assert_eq!(w.vox_leader_scan(&cfg, leader.eid, leader.pos, 0, 16.0), 0);
    }

    #[test]
    fn a_leaders_scan_keeps_the_other_patrols_assignments_and_recruits_only_its_own_village() {
        let (mut w, _) = town(3);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        let leader = gs.iter().find(|g| g.g.rank == rank::CENTURION).expect("a Centurion").clone();
        let followers: Vec<u64> = gs.iter().filter(|g| g.g.rank != rank::CENTURION).map(|g| g.eid).collect();
        let patrol = leader.g.patrol;
        // another patrol's member (its leader is some other live mob) is after a hostile 30 blocks from this leader: not this scan's to drop
        let other_leader = zombie_at(&mut w, 40.5, 40.5);
        let far = zombie_at(&mut w, leader.pos.0 + 30.0, leader.pos.2);
        {
            let vox = w.vox.as_mut().unwrap();
            vox.rt.assign.insert(followers[0], far);
            vox.rt.assign_owner.insert(followers[0], other_leader);
        }
        w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0);
        assert_eq!(w.vox.as_ref().unwrap().rt.assign.get(&followers[0]), Some(&far), "the other leader's entry stays");
        // an own entry beyond the leash is still dropped
        {
            let vox = w.vox.as_mut().unwrap();
            vox.rt.assign_owner.insert(followers[0], leader.eid);
        }
        w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0);
        assert!(!w.vox.as_ref().unwrap().rt.assign.contains_key(&followers[0]));
        // a guard of another village with the same patrol number is not recruited
        for &f in &followers[1..] {
            w.vox.as_mut().unwrap().rt.squad_home.insert(f, 7);
        }
        let z = zombie_at(&mut w, 6.5, 2.5);
        w.vox_leader_scan(&cfg, leader.eid, leader.pos, patrol, 16.0);
        let a = &w.vox.as_ref().unwrap().rt.assign;
        assert_eq!(a.get(&followers[0]), Some(&z));
        assert!(followers[1..].iter().all(|f| !a.contains_key(f)), "{a:?}");
    }

    #[test]
    fn a_hostile_beyond_the_leash_is_dropped_at_once_off_the_four_tick_beat() {
        let (mut w, _) = town(3);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        let leader = gs.iter().find(|g| g.g.rank == rank::CENTURION).expect("a Centurion").clone();
        let follower = gs.iter().find(|g| g.g.rank != rank::CENTURION).expect("a follower").eid;
        let far = zombie_at(&mut w, leader.pos.0 + 14.0, leader.pos.2);
        let near = zombie_at(&mut w, leader.pos.0 + 6.0, leader.pos.2);
        let off_beat = |w: &mut World, t: Option<u64>| {
            w.time = 401 - (follower % 4) as i64;
            let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&follower) else { panic!("a guard") };
            m.mob.attack_target = t;
            let ax = ctx(&m);
            w.vox_patrol_target_hook(&m.base, &m.living, &mut m.mob, &ax);
            let kept = m.mob.attack_target;
            w.entity_map.insert(follower, Entity::PathMob(m));
            kept
        };
        assert_eq!(off_beat(&mut w, Some(far)), None, "a new target beyond the leash goes on the very tick");
        assert_eq!(hook(&mut w, follower, Some(near)), Some(near));
        assert_eq!(off_beat(&mut w, Some(near)), Some(near), "a passed target is checked again on the beat");
    }

    fn solo_guard(w: &mut World, x: f64, z: f64) -> PathMob {
        let mut m = w.new_villager(0, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        m.base.on_ground = true;
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        m.vil.vox = Some(super::share(v));
        m
    }

    #[test]
    fn a_solo_guard_without_a_spot_tries_8_candidates_per_40_ticks() {
        // (empty chunks: no candidate has ground under it)
        let (mut w, _) = town(0);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let mut m = solo_guard(&mut w, 1.5, 2.5);
        let mut ax = ctx(&m);
        let mut nav = Navigation::new();
        let (mut spot, mut timer) = (None, 0);
        let want = m.living.random.clone();
        for _ in 0..16 {
            want.next_float();
        }
        for _ in 0..40 {
            w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 61, 0), &mut spot, &mut timer, 1, 0);
        }
        assert!(spot.is_none());
        assert_eq!(m.living.random.clone().next_float(), want.next_float(), "8 candidates (2 draws each) in 40 ticks");
        // the 41st tick tries again
        w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 61, 0), &mut spot, &mut timer, 1, 0);
        for _ in 0..15 {
            want.next_float();
        }
        assert_eq!(m.living.random.next_float(), want.next_float(), "8 more candidates at the 41st tick");
    }

    /// A flat stone floor (y 0..=3) over chunks -2..=2 and a VOX world; no vanilla village is registered, so a hunt step takes the ring radius 32.
    fn flat_town(path_max: i32) -> (World, Arc<VoxConfig>) {
        let mut w = World::new(true);
        for cx in -5..=5 {
            for cz in -5..=5 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        for x in -32..48 {
            for z in -32..48 {
                let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
                let s = c.sections[0].get_or_insert_with(|| Box::new(crate::chunk::Section::new(0, true)));
                for y in 0..=3 {
                    s.set_block(x & 15, y, z & 15, 1);
                }
            }
        }
        let cfg = Arc::new(VoxConfig { guard_ring_margin: 1, guard_path_max: path_max, ..Default::default() });
        w.vox = Some(Box::new(crate::vox_ext::VoxWorld::new(cfg.clone())));
        (w, cfg)
    }

    /// A guard standing on the floor of [`flat_town`] with a long follow range (the vanilla villager's 16 would not reach the ring).
    fn floor_guard(w: &mut World, x: f64, z: f64) -> PathMob {
        let mut m = w.new_villager(0, x, 4.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 4.0, z, 0.0, 0.0);
        m.base.on_ground = true;
        m.living.follow_base = 40.0;
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        m.vil.vox = Some(super::share(v));
        m
    }

    #[test]
    fn a_hunt_spot_is_walked_to_given_up_after_the_timeout_and_a_spot_beyond_the_path_cap_is_refused() {
        let (mut w, cfg) = flat_town(256);
        let mut m = floor_guard(&mut w, 0.5, 0.5);
        let mut ax = ctx(&m);
        let mut nav = Navigation::new();
        let (mut spot, mut timer) = (None, 0);
        // a spot on the ring (32 blocks out) is found and walked to
        w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 4, 0), &mut spot, &mut timer, 1, 0);
        let s = spot.expect("a spot");
        assert!(nav.path.is_some() && timer == cfg.walk_giveup);
        // standing at it, the rest of the interval is the stay
        m.base.x = f64::from(s.0) + 0.5;
        m.base.z = f64::from(s.2) + 0.5;
        w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 4, 0), &mut spot, &mut timer, 1, 0);
        assert_eq!((spot, timer), (Some(s), cfg.guard_patrol_interval));
        // a walk that does not arrive in `walk.giveup` ticks is abandoned for a new spot
        m.base.x = 0.5;
        m.base.z = 0.5;
        spot = Some((0, 4, 0));
        timer = cfg.walk_giveup;
        w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 4, 0), &mut spot, &mut timer, cfg.walk_giveup, 0);
        assert!(spot.is_some() && spot != Some((0, 4, 0)) && timer == cfg.walk_giveup, "{spot:?} {timer}");
        // the same ring with a path cap of 8: every spot is 32 blocks away, none is taken, and the next try is 40 ticks later
        let (mut w, cfg) = flat_town(8);
        let mut m = floor_guard(&mut w, 0.5, 0.5);
        let mut ax = ctx(&m);
        let (mut spot, mut timer) = (None, 0);
        w.vox_hunt_step(&cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 4, 0), &mut spot, &mut timer, 1, 0);
        assert_eq!((spot, timer), (None, 40));
    }

    // ---- H4 (review 2026-11-16, F8): the patrol's record, its leader, its heading, its member list, the coverage after a load ----

    /// One tick of the patrol goal (`vox_patrol_tick`) for guard `id` at world time `t`, the guard out of the map as in the tests above and its VOX state
    /// written back. The hunt spot it chose this tick (a fresh goal's scratch each call: only a leader's hunt sets one).
    fn patrol_tick(w: &mut World, cfg: &VoxConfig, id: u64, t: i64) -> Option<(i32, i32, i32)> {
        w.time = t;
        let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("a guard") };
        let mut ax = ctx(&m);
        let mut nav = Navigation::new();
        let (mut spot, mut timer) = (None, 0);
        w.vox_patrol_tick(cfg, &m.base, &mut m.living, &mut nav, &mut ax, (0, 61, 0), &mut spot, &mut timer);
        m.vil = ax.vil;
        w.entity_map.insert(id, Entity::PathMob(m));
        spot
    }

    /// Ticks `ticks` world ticks from `from` for the guards `ids` (each takes its step once in 20 ticks); the hunt spot of each guard at its last step.
    fn march(w: &mut World, ids: &[u64], from: i64, ticks: i64) -> std::collections::HashMap<u64, Option<(i32, i32, i32)>> {
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let mut spots = std::collections::HashMap::new();
        for t in from..from + ticks {
            for &id in ids {
                let s = patrol_tick(w, &cfg, id, t);
                if (t + id as i64) % i64::from(cfg.patrol_leader_scan.max(1)) == 0 {
                    spots.insert(id, s);
                }
            }
        }
        spots
    }

    /// What guard `id` knows of its patrol now (the record refreshed first, as the goal does).
    fn squad_of(w: &mut World, id: u64) -> Squad {
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let Some(Entity::PathMob(m)) = w.entity_map.remove(&id) else { panic!("a guard") };
        let ax = ctx(&m);
        w.vox_squad_refresh(&cfg, &m.base, &m.living, &ax);
        let sq = w.vox_squad(&cfg, &m.base, &m.living, &ax).expect("a patrol");
        w.entity_map.insert(id, Entity::PathMob(m));
        sq
    }

    /// Where a follower's slot is.
    fn slot_at(sq: &Squad) -> (f64, f64) {
        let (ox, oz) = ranks::slot_offset(sq.slot, sq.yaw);
        (sq.leader.0 + ox, sq.leader.2 + oz)
    }

    fn pos_of(w: &World, id: u64) -> (f64, f64, f64) {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("a guard") };
        (m.base.x, m.base.y, m.base.z)
    }

    /// Four guards mustered into one patrol (the record's key is `(1, patrol)`: the id of the test village, `town`): the ids, the
    /// Centurion, the Optio, the patrol id.
    fn one_patrol() -> (World, Vec<u64>, u64, u64, u8) {
        let (mut w, ids) = town(4);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let gs = w.vox_guards_of(0);
        assert!(gs.iter().all(|g| g.g.patrol == gs[0].g.patrol), "one patrol of four");
        let centurion = gs.iter().find(|g| g.g.rank == rank::CENTURION).expect("a Centurion").eid;
        let optio = gs.iter().find(|g| g.g.rank == rank::OPTIO).expect("an Optio").eid;
        (w, ids, centurion, optio, gs[0].g.patrol)
    }

    #[test]
    fn a_leader_that_turns_its_head_moves_no_slot_and_its_march_turns_the_wedge() {
        let (mut w, ids, leader, _, patrol) = one_patrol();
        let followers: Vec<u64> = ids.iter().copied().filter(|&i| i != leader).collect();
        march(&mut w, &ids, 400, 20);
        assert_eq!(w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].leader, leader);
        let before: Vec<(f64, f64)> = followers.iter().map(|&f| slot_at(&squad_of(&mut w, f))).collect();
        // the leader looks behind itself (a sound, a fight), standing where it stood
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&leader) {
            m.base.yaw += 180.0;
            m.living.head_yaw += 180.0;
        }
        march(&mut w, &ids, 420, 20);
        let after: Vec<(f64, f64)> = followers.iter().map(|&f| slot_at(&squad_of(&mut w, f))).collect();
        assert_eq!(before, after, "the slots follow the march, not the look");
        // the leader walks 3 blocks east: the heading turns to -90 (east) and every slot lies west of it
        let lx = match w.entity_map.get_mut(&leader) {
            Some(Entity::PathMob(m)) => {
                m.base.x += 3.0;
                m.base.x
            }
            _ => panic!("the leader"),
        };
        march(&mut w, &ids, 440, 20);
        let h = w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].heading;
        assert!((h + 90.0).abs() < 0.01, "{h}");
        for &f in &followers {
            let (sx, _) = slot_at(&squad_of(&mut w, f));
            assert!(sx < lx, "a slot behind the march: {sx} < {lx}");
        }
    }

    #[test]
    fn a_straggler_50_blocks_out_regroups_on_the_real_leader_and_neither_leads_nor_hunts() {
        let (mut w, ids, leader, optio, patrol) = one_patrol();
        let straggler = *ids.iter().find(|&&i| i != leader && i != optio).expect("a Legionary");
        // 40 east and 30 south of where it stood: 50 blocks from the patrol
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&straggler) {
            m.base.x += 40.0;
            m.base.z += 30.0;
        }
        let spots = march(&mut w, &ids, 400, 20);
        assert_eq!(w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].leader, leader, "the Centurion leads, wherever the straggler stands");
        let sq = squad_of(&mut w, straggler);
        assert!(!sq.leader_is_me, "a straggler never leads itself");
        assert_eq!(spots[&straggler], None, "it does not hunt");
        let lp = pos_of(&w, leader);
        let to = w.vox.as_ref().unwrap().rt.walks.get(&straggler).map(|x| x.to);
        assert_eq!(to, Some((floor_d(lp.0), floor_d(lp.1), floor_d(lp.2))), "it walks to the leader");
    }

    #[test]
    fn the_leader_dies_the_optio_leads_at_once_and_the_slots_refill() {
        let (mut w, ids, leader, optio, patrol) = one_patrol();
        let legionaries: Vec<u64> = ids.iter().copied().filter(|&i| i != leader && i != optio).collect();
        march(&mut w, &ids, 400, 20);
        let mut slots: Vec<usize> = legionaries.iter().map(|&l| squad_of(&mut w, l).slot).collect();
        slots.sort_unstable();
        assert_eq!(slots, vec![1, 2], "the Optio holds slot 0");
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&leader) {
            m.living.health = 0.0;
        }
        // the very next member to ask (here inside the record's step) elects again: the Optio, by rank
        let sq = squad_of(&mut w, legionaries[0]);
        assert_eq!(sq.leader, pos_of(&w, optio));
        assert_eq!(w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].leader, optio);
        let alive: Vec<u64> = ids.iter().copied().filter(|&i| i != leader).collect();
        march(&mut w, &alive, 420, 20);
        assert!(squad_of(&mut w, optio).leader_is_me);
        let mut slots: Vec<usize> = legionaries.iter().map(|&l| squad_of(&mut w, l).slot).collect();
        slots.sort_unstable();
        assert_eq!(slots, vec![0, 1], "the slots close up");
    }

    #[test]
    fn a_leader_below_its_retreat_line_keeps_the_lead_and_takes_the_group_home() {
        let (mut w, ids, leader, optio, patrol) = one_patrol();
        march(&mut w, &ids, 400, 20);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&leader) {
            m.living.health = m.living.max_health * 0.1;
        }
        let sq = squad_of(&mut w, optio);
        assert!(sq.leader_retreats && !sq.leader_is_me, "the group follows its hurt leader home (alpha 2)");
        assert_eq!(w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].leader, leader);
    }

    #[test]
    fn a_patrol_makes_one_member_query_a_step_not_one_per_guard() {
        let (mut w, ids) = town(12);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        let patrols: std::collections::BTreeSet<u8> = w.vox_guards_of(0).iter().map(|g| g.g.patrol).collect();
        assert_eq!(patrols.len(), 2, "two patrols of six");
        w.vox.as_mut().unwrap().rt.squad_queries = 0;
        march(&mut w, &ids, 400, 200);
        // 2 patrols x 10 steps; the old code made one per guard and step plus one per leader scan: 12 x 10 + 2 x 10 = 140
        let q = w.vox.as_ref().unwrap().rt.squad_queries;
        assert!((18..=22).contains(&q), "{q}");
        // and every guard still knows its leader
        for &id in &ids {
            let sq = squad_of(&mut w, id);
            assert!(sq.size == 6, "{}", sq.size);
        }
    }

    #[test]
    fn a_load_in_the_night_restores_the_band_within_one_step_and_a_load_by_day_does_not() {
        let (mut w, ids) = town(7);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.day_time = 15000;
        w.vox_patrols_muster(&cfg, 0);
        w.vox_patrols_dusk(&cfg, 0);
        let covered = w.vox.as_ref().unwrap().rt.covered_chunks.clone();
        assert!(!covered.is_empty());
        // a load: the runtime starts empty, nothing is refused
        w.vox.as_mut().unwrap().rt = Default::default();
        assert!(w.vox.as_ref().unwrap().rt.covered_chunks.is_empty());
        march(&mut w, &ids, 400, 20);
        assert_eq!(w.vox.as_ref().unwrap().rt.covered_chunks, covered, "the same band as the dusk's");
        let inside = *covered.iter().next().unwrap();
        let refused = (0..200).filter(|&t| {
            w.time = t;
            w.vox_patrols_spawn_refused(inside.0 * 16 + 3, 64, inside.1 * 16 + 5)
        });
        assert!(refused.count() > 0);
        // the dusk ran once: an entry stays, the next steps do not run it again
        assert!(w.vox.as_ref().unwrap().rt.covered_by.contains_key(&0));
        // by day the band stays empty
        w.day_time = 5000;
        w.vox.as_mut().unwrap().rt = Default::default();
        march(&mut w, &ids, 600, 20);
        assert!(w.vox.as_ref().unwrap().rt.covered_chunks.is_empty() && w.vox.as_ref().unwrap().rt.covered_by.is_empty());
    }

    #[test]
    fn with_the_patrols_off_no_record_is_kept() {
        let (mut w, ids, _, _, _) = one_patrol();
        let off = VoxConfig { parts: crate::vox_ext::VoxParts { patrols: false, ..Default::default() }, ..VoxConfig::default() };
        for t in 400..440 {
            for &id in &ids {
                patrol_tick(&mut w, &off, id, t);
            }
        }
        let rt = &w.vox.as_ref().unwrap().rt;
        assert!(rt.squads.is_empty() && rt.squad_queries == 0);
    }

    #[test]
    fn a_reload_in_the_middle_of_the_night_finds_each_guards_village_again() {
        let (mut w, ids, leader, _, patrol) = one_patrol();
        assert!(ids.iter().all(|id| w.vox.as_ref().unwrap().rt.squad_home.get(id) == Some(&1)), "the muster names the village");
        // a load: the runtime is empty; the first step of each guard takes the village record it stands in
        w.vox.as_mut().unwrap().rt.squad_home.clear();
        w.vox.as_mut().unwrap().rt.squads.clear();
        march(&mut w, &ids, 400, 20);
        let rt = &w.vox.as_ref().unwrap().rt;
        assert!(ids.iter().all(|id| rt.squad_home.get(id) == Some(&1)));
        assert_eq!(rt.squads[&(1, patrol)].leader, leader);
        assert_eq!(rt.squads.len(), 1, "one record for the one patrol of the one village");
    }

    #[test]
    fn the_muster_drops_last_nights_records() {
        let (mut w, ids, leader, optio, patrol) = one_patrol();
        march(&mut w, &ids, 400, 20);
        // a night in which the Optio came to lead (the Centurion was away): its record names the Optio
        w.vox.as_mut().unwrap().rt.squads.get_mut(&(1, patrol)).unwrap().leader = optio;
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        assert!(w.vox.as_ref().unwrap().rt.squads.is_empty());
        march(&mut w, &ids, 420, 20);
        assert_eq!(w.vox.as_ref().unwrap().rt.squads[&(1, patrol)].leader, leader, "the Centurion leads at the bell");
    }

    /// The hunting pick's old question, through the full guard list.
    fn optio_by_list(w: &World, vi: usize, patrol: u8) -> bool {
        w.vox_guards_of(vi).iter().any(|g| g.g.patrol == patrol && g.g.rank == rank::OPTIO)
    }

    /// SRV-TICK-PKG3 finding 10: `vox_patrol_has_optio` answers what the guard list answers, for every patrol and village, with the Optio demoted, away, a
    /// bandit or a child, and for a guard with no record (it reads as a fresh one).
    #[test]
    fn the_optio_check_equals_the_guard_list() {
        let (mut w, ids) = town(7);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        assert_eq!(new_guard(&cfg, 3).patrol, 0, "a record-less guard belongs to no patrol");
        w.vox_patrols_muster(&cfg, 0);
        let same = |w: &World, what: &str| {
            for vi in 0..3 {
                for patrol in 0..5u8 {
                    assert_eq!(w.vox_patrol_has_optio(vi, patrol), optio_by_list(w, vi, patrol), "{what}: village {vi} patrol {patrol}");
                }
            }
        };
        same(&w, "mustered");
        assert!(w.vox_patrol_has_optio(0, 1) && w.vox_patrol_has_optio(0, 2), "both patrols have their Optio");
        assert!(!w.vox_patrol_has_optio(0, 3) && !w.vox_patrol_has_optio(1, 1));
        let optio1 = w.vox_guards_of(0).into_iter().find(|g| g.g.patrol == 1 && g.g.rank == rank::OPTIO).unwrap().eid;
        let edit = |w: &mut World, id: u64, f: &dyn Fn(&mut crate::entity::PathMob)| {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                f(m);
            }
        };
        edit(&mut w, optio1, &|m| m.vil.vox.as_mut().map(Arc::make_mut).unwrap().bandit = true);
        same(&w, "bandit");
        assert!(!w.vox_patrol_has_optio(0, 1));
        edit(&mut w, optio1, &|m| {
            m.vil.vox.as_mut().map(Arc::make_mut).unwrap().bandit = false;
            m.age = -10;
        });
        same(&w, "child");
        edit(&mut w, optio1, &|m| {
            m.age = 0;
            m.base.x += 500.0;
        });
        same(&w, "away");
        edit(&mut w, optio1, &|m| {
            m.base.x -= 500.0;
            m.vil.vox.as_mut().map(Arc::make_mut).unwrap().guard = None;
        });
        same(&w, "no record");
        for id in ids {
            edit(&mut w, id, &|m| m.vil.vox.as_mut().map(Arc::make_mut).unwrap().guard.as_mut().map_or((), |g| g.rank = rank::LEGIONARY));
        }
        same(&w, "demoted");
        assert!(!w.vox_patrol_has_optio(0, 1) && !w.vox_patrol_has_optio(0, 2));
        w.vox = None;
        assert!(!w.vox_patrol_has_optio(0, 1));
    }

    /// SRV-TICK-PKG3 finding 10, the cost (env `PKG3_BENCH=1`; panics with the result line): one pick's question in a world of 4 000 entities with 40 guards.
    #[test]
    fn pkg3_optio_bench() {
        if std::env::var_os("PKG3_BENCH").is_none() {
            return;
        }
        use crate::world::vox::eval::dawn_bench::hw;
        let (mut w, _ids) = town(40);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        w.vox_patrols_muster(&cfg, 0);
        for i in 0..4000 {
            let (x, z) = (-30.0 + f64::from(i % 60), -30.0 + f64::from(i / 60 % 60));
            let m = w.new_animal(MobKind::Cow, x, 61.0, z);
            w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        }
        let mut sink = 0usize;
        let mut measure = |f: &dyn Fn(&World) -> bool| -> u64 {
            let a = hw::instructions().unwrap_or(0);
            for _ in 0..50 {
                sink += usize::from(f(&w));
            }
            (hw::instructions().unwrap_or(0) - a) / 50
        };
        // (an Optio of patrol 1 exists; patrol 5 has none: the full walk)
        let old_hit = measure(&|w| optio_by_list(w, 0, 1));
        let new_hit = measure(&|w| w.vox_patrol_has_optio(0, 1));
        let old_miss = measure(&|w| optio_by_list(w, 0, 5));
        let new_miss = measure(&|w| w.vox_patrol_has_optio(0, 5));
        // finding 9, the floor: one block-write hook with VOX on and nothing listed (no ledger, works, scaffold, store, POI list): what a tighter early-out could save at most
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            w.observers_saw(i % 60 - 30, 64, i / 60 % 60 - 30);
        }
        let hook = (hw::instructions().unwrap_or(0) - a) / 20_000;
        // (the same with the POI index holding the 25 chunks' lists, as in a played world; and the lookup alone, SipHash map against the chunk-position hasher)
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.vox.as_mut().unwrap().poi.chunks.insert((cx, cz), Vec::new());
            }
        }
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            w.observers_saw(i % 60 - 30, 64, i / 60 % 60 - 30);
        }
        let hook_listed = (hw::instructions().unwrap_or(0) - a) / 20_000;
        let sip: std::collections::HashMap<(i32, i32), u8> = (-2..=2).flat_map(|x| (-2..=2).map(move |z| ((x, z), 0u8))).collect();
        let pos: crate::pos_hash::ChunkMap<u8> = sip.clone().into_iter().collect();
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            sink += usize::from(sip.contains_key(&(i % 5 - 2, i / 5 % 5 - 2)));
        }
        let look_sip = (hw::instructions().unwrap_or(0) - a) / 20_000;
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            sink += usize::from(pos.contains_key(&(i % 5 - 2, i / 5 % 5 - 2)));
        }
        let look_pos = (hw::instructions().unwrap_or(0) - a) / 20_000;
        // (the stores' key: a cell, `[i32; 3]`, looked up by every block write once a village has a store)
        let sip3: std::collections::HashMap<[i32; 3], u8> = (0..30).map(|i| ([i, 64, -i], 0u8)).collect();
        let pos3: crate::pos_hash::PosMap<[i32; 3], u8> = sip3.clone().into_iter().collect();
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            sink += usize::from(sip3.contains_key(&[i % 64, 64, i / 64 % 64]));
        }
        let cell_sip = (hw::instructions().unwrap_or(0) - a) / 20_000;
        let a = hw::instructions().unwrap_or(0);
        for i in 0..20_000 {
            sink += usize::from(pos3.contains_key(&[i % 64, 64, i / 64 % 64]));
        }
        let cell_pos = (hw::instructions().unwrap_or(0) - a) / 20_000;
        panic!("PKG3 finding 10 (instructions per question, 4040 entities, 40 guards): optio found {old_hit} -> {new_hit}, none {old_miss} -> {new_miss} ({sink}); finding 9: block-write hook {hook} instr (nothing listed), {hook_listed} (25 POI lists, new hasher); one chunk lookup {look_sip} (SipHash) -> {look_pos}; one cell lookup (stores) {cell_sip} -> {cell_pos}");
    }

    /// VOXA-2: three records (the third empty), three guards in the first and two in the second.
    fn three_records() -> (World, Vec<u64>) {
        let (mut w, ids) = town(5);
        for &id in &ids[3..] {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                m.base.x += 200.0;
            }
        }
        let vox = w.vox.as_mut().unwrap();
        vox.villages[0].center = (0, 64, 0);
        vox.villages.push(VoxVillage { id: 2, center: (203, 64, 2), radius: 20, ..Default::default() });
        vox.villages.push(VoxVillage { id: 3, center: (-300, 64, 2), radius: 20, ..Default::default() });
        (w, ids)
    }

    fn summary(w: &World, vi: usize) -> Vec<(u64, i32, [u8; 2])> {
        w.vox_guards_of(vi).iter().map(|g| (g.eid, g.nid, [g.g.patrol, g.g.rank])).collect()
    }

    #[test]
    fn voxa2_bucketed_guards_equal_the_per_record_lists() {
        let (w, _) = three_records();
        let by = w.vox_guards_by_record();
        for vi in 0..3 {
            let got: Vec<_> = by.get(&vi).map_or_else(Vec::new, |b| b.iter().map(|g| (g.eid, g.nid, [g.g.patrol, g.g.rank])).collect());
            assert_eq!(got, summary(&w, vi), "record {vi}");
        }
        assert_eq!((by[&0].len(), by[&1].len(), by.get(&2).map_or(0, Vec::len)), (3, 2, 0));
    }

    #[test]
    fn voxa2_the_muster_forms_the_same_patrols() {
        let (mut w, ids) = three_records();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        for vi in 0..3 {
            w.vox_patrols_muster(&cfg, vi);
        }
        let old: Vec<_> = (0..3).map(|vi| summary(&w, vi)).collect();
        let old_patrols: Vec<_> = w.vox.as_ref().unwrap().villages.iter().map(|r| r.patrols.iter().map(|q| q.id).collect::<Vec<_>>()).collect();
        assert!(old[0].iter().any(|g| g.2[0] > 0) && old[1].iter().any(|g| g.2[0] > 0), "both villages form a patrol");
        // back to the unmustered state, then the one-pass muster
        for &id in &ids {
            w.vox_with_guard(id, |v, _| {
                let gs = v.guard.as_mut().unwrap();
                (gs.patrol, gs.rank) = (0, rank::NONE);
            });
        }
        for r in w.vox.as_mut().unwrap().villages.iter_mut() {
            r.patrols.clear();
        }
        w.vox_patrols_muster_all(&cfg);
        assert_eq!((0..3).map(|vi| summary(&w, vi)).collect::<Vec<_>>(), old);
        let new_patrols: Vec<_> = w.vox.as_ref().unwrap().villages.iter().map(|r| r.patrols.iter().map(|q| q.id).collect::<Vec<_>>()).collect();
        assert_eq!(new_patrols, old_patrols);
    }

    #[test]
    fn voxa2_gone_guards_leave_the_id_maps() {
        let (mut w, ids) = three_records();
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        {
            let rt = &mut w.vox.as_mut().unwrap().rt;
            for dead in [9_990u64, 9_991, 9_992] {
                rt.squad_home.insert(dead, 1);
                rt.next_goto.insert(dead, (0, (0, 0, 0)));
                rt.threat.quota.insert(dead, (0, 1));
            }
            rt.next_goto.insert(ids[0], (0, (0, 0, 0)));
            rt.threat.quota.insert(ids[0], (0, 1));
            rt.threat.quota.insert(ids[1], (5, 1));
        }
        w.vox_patrols_muster_all(&cfg);
        let rt = &w.vox.as_ref().unwrap().rt;
        assert!([9_990u64, 9_991, 9_992].iter().all(|d| !rt.squad_home.contains_key(d) && !rt.next_goto.contains_key(d) && !rt.threat.quota.contains_key(d)));
        assert!(rt.next_goto.contains_key(&ids[0]) && rt.threat.quota.contains_key(&ids[0]), "a loaded id keeps its entries");
        assert!(!rt.threat.quota.contains_key(&ids[1]), "a quota of another day goes");
        assert!(ids.iter().all(|i| rt.squad_home.contains_key(i)), "the muster names the guards' village");
    }
}
