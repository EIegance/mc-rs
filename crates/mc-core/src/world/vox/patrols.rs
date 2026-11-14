//! VOX patrol groups (alpha 2, package E1, `vox_patrols`): the forming and ranking at the muster, the sectors and the coverage at dusk, the overtake at dawn,
//! the marching group (a leader that hunts, followers that hold their slots), the spawn refusal, the Ledger's edits. Pure rules are in `vox_ext/ranks.rs`.
//! Every entry is only called with `vox_patrols` (and `vox_guards`) on; with it off the guards behave as in alpha 1 (`guards.rs`).

use super::super::ai::Navigation;
use super::guards::{damage_of, health_of, new_guard};
use super::schedule::vox_mut;
use super::*;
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
    pub g: VoxGuardState,
}

/// Whether a guard goes out tonight: enough morale and not set to garrison.
pub fn eligible(cfg: &VoxConfig, g: &VoxGuardState) -> bool {
    !g.garrison && g.morale >= cfg.patrol_morale_min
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
    l.attack_damage = Some(rank_damage(cfg, v.level, g));
}

/// What a marching guard knows of its group (the guards of its patrol within 40 blocks that are out tonight, itself included).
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

    /// The (loaded, adult, non-bandit) guards of village record `vi`, in entity id order.
    pub fn vox_guards_of(&self, vi: usize) -> Vec<GuardInfo> {
        let Some(vox) = self.vox.as_ref() else { return Vec::new() };
        let day = self.day_time / 24000;
        let mut out = Vec::new();
        for (&id, e) in self.entity_map.iter() {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.age < 0 {
                continue;
            }
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if v.prof != Prof::Guard || v.bandit || self.vox_guard_village(m.base.x, m.base.z) != Some(vi) {
                continue;
            }
            out.push(GuardInfo {
                eid: id,
                nid: m.base.network_id,
                uuid: m.base.uuid,
                pos: (m.base.x, m.base.y, m.base.z),
                yaw: m.base.yaw,
                frac: m.living.health / m.living.max_health.max(1.0),
                level: v.level,
                g: v.guard.clone().unwrap_or_else(|| new_guard(&vox.cfg, day)),
            });
        }
        out.sort_by_key(|g| g.eid);
        out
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
    pub(in crate::world) fn vox_patrols_muster(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize) {
        let guards = self.vox_guards_of(vi);
        if guards.is_empty() {
            return;
        }
        let members: Vec<Member> = guards
            .iter()
            .filter(|g| eligible(cfg, &g.g))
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
        let Some(vox) = self.vox.as_mut() else { return };
        let rec = &mut vox.villages[vi];
        rec.patrols.retain(|q| q.id <= p);
        for id in 1..=p {
            if !rec.patrols.iter().any(|q| q.id == id) {
                rec.patrols.push(Patrol { id, name: ranks::century_name(id), pin: -1, sector: -1, cleric: None });
            }
        }
        rec.patrols.sort_by_key(|q| q.id);
        rec.rank_changed |= promoted;
    }

    /// Called once per village when the time of day passes `guard.patrol-start` (13000): sectors are assigned, `coverage` set, the band's chunks flagged. Only with `vox_patrols`.
    pub(in crate::world) fn vox_patrols_dusk(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize) {
        let guards = self.vox_guards_of(vi);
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
        }
    }

    /// What the guard knows of its group: the leader, its slot, the retreats, the aura.
    fn vox_squad(&self, cfg: &VoxConfig, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx) -> Option<Squad> {
        struct Row {
            me: bool,
            rank: u8,
            merit: u16,
            uuid: (i64, i64),
            pos: (f64, f64, f64),
            yaw: f32,
            frac: f32,
        }
        let g = ax.vil.vox.as_deref()?.guard.as_ref()?;
        if g.patrol == 0 {
            return None;
        }
        let mut rows = vec![Row { me: true, rank: g.rank, merit: g.merit, uuid: e.uuid, pos: (e.x, e.y, e.z), yaw: e.yaw, frac: l.health / l.max_health.max(1.0) }];
        for id in self.vox_villagers_near(e.x, e.y, e.z, 40.0, 24.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            let Some(og) = v.guard.as_ref() else { continue };
            if v.prof != Prof::Guard || v.bandit || m.age < 0 || og.patrol != g.patrol || !eligible(cfg, og) {
                continue;
            }
            rows.push(Row { me: false, rank: og.rank, merit: og.merit, uuid: m.base.uuid, pos: (m.base.x, m.base.y, m.base.z), yaw: m.base.yaw, frac: m.living.health / m.living.max_health.max(1.0) });
        }
        let li = ranks::leader(&rows.iter().map(|r| (r.rank, r.merit, r.uuid)).collect::<Vec<_>>())?;
        let mut followers: Vec<usize> = (0..rows.len()).filter(|&i| i != li).collect();
        followers.sort_by(|&a, &b| rows[b].rank.cmp(&rows[a].rank).then(rows[b].merit.cmp(&rows[a].merit)).then(rows[a].uuid.cmp(&rows[b].uuid)));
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
            yaw: lead.yaw,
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
    fn vox_group_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, centre: (i32, i32, i32), muster: bool, spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        if !muster && ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
            // a guard that patrols the night has not slept: the night counts as its rest
            vox_mut(ax).flags |= flag::SLEPT;
        }
        if (self.time + e.id as i64) % 20 != 0 {
            return;
        }
        let Some(sq) = self.vox_squad(cfg, e, l, ax) else {
            if !muster {
                self.vox_hunt_step(cfg, e, l, nav, ax, centre, spot, timer, 20, 0);
            }
            return;
        };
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
                self.nav_move_to(e, l, nav, f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5, 0.6, ax.safe_fall);
            }
            return;
        }
        if *spot == Some(centre) {
            *spot = None;
            *timer = 0;
        }
        if sq.leader_is_me {
            if muster {
                let (dx, dz) = (e.x - (f64::from(centre.0) + 0.5), e.z - (f64::from(centre.2) + 0.5));
                if dx * dx + dz * dz > 9.0 && nav.is_done() {
                    self.nav_move_to(e, l, nav, f64::from(centre.0) + 0.5, f64::from(centre.1), f64::from(centre.2) + 0.5, 0.6, ax.safe_fall);
                }
            } else {
                let patrol = ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).map_or(0, |g| g.patrol);
                self.vox_hunt_step(cfg, e, l, nav, ax, centre, spot, timer, 20, patrol);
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
            self.nav_move_to(e, l, nav, tx, ty, tz, 0.6, ax.safe_fall);
        } else if d_slot > f64::from(cfg.patrol_slot_slack) {
            self.nav_move_to(e, l, nav, sx, sq.leader.1, sz, 0.6, ax.safe_fall);
        }
    }

    /// The goal tick of `PHASE_MUSTER` (walk to the bell, line up behind the Centurion; `spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_muster_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, target: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        self.vox_group_tick(cfg, e, l, nav, ax, target, true, spot, timer);
    }

    /// The patrol of a guard of a group (plan 1.8 with GUARDS B): only the leader hunts; see [`Self::vox_group_tick`]. A guard in no patrol patrols alone (alpha 1).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_patrol_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, center: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        if cfg.parts.patrols_on() && ax.vil.vox.as_ref().and_then(|v| v.guard.as_ref()).is_some_and(|g| g.patrol != 0) {
            self.vox_group_tick(cfg, e, l, nav, ax, center, false, spot, timer);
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
            if nav.is_done() {
                self.nav_move_to(e, l, nav, center.0 as f64 + 0.5, center.1 as f64, center.2 as f64 + 0.5, 0.6, ax.safe_fall);
            }
            return;
        }
        if spot.is_some() && *timer > 0 {
            return;
        }
        // the patrol's sector tonight (an arc of the ring), if any
        let arc = (patrol != 0)
            .then(|| vi.and_then(|i| self.vox.as_ref()?.villages[i].patrols.iter().find(|q| q.id == patrol).map(|q| q.sector)))
            .flatten()
            .filter(|&s| s >= 0)
            .map(|s| ranks::sector_arc(s as usize, ranks::sector_count(cfg, radius)));
        *timer = cfg.guard_patrol_interval;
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
            if self.nav_move_to(e, l, nav, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.6, ax.safe_fall) {
                *spot = Some((x, y, z));
                return;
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
            w.add_loaded_entity(Entity::PathMob(m));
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
}
