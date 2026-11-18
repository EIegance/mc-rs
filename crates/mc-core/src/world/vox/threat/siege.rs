//! VOX village threats: the siege's LOGISTICS, the world side. Rules: `vox_ext/threat/siege.rs` (pure). Design: THREATS.md sections 12-16.
//!
//! Status: written on `vox-siege`, NOT compiled, NOT run.
//!
//! A child module of `world/vox/threat.rs` (it uses that file's private helpers). Its hooks there are each marked `VOX-SIEGE hook`:
//!  a. `vox_threat_setup`: the plan and the groups' muster points (`vox_siege_setup`).
//!  b. `vox_threat_spawn_wave`: waves, groups and the fair spawn cell (`vox_siege_spawn_wave`).
//!  c. `vox_threat_steer`: the peel on a player, the feint, the formation at the wait point (`vox_siege_steer`).
//!  d. `vox_threat_siege_tick`: the leash of peeled mobs, the rout and the withdrawal before dawn (`vox_siege_step`).
//!  e. `vox_threat_retreat`: the rearguard; `vox_threat_finish`: a left-over sapper (`vox_siege_straggler`), the runtime's end.
//!  f. `vox_threat_release`: the mob's focus (`apply_focus`).
//!  g. `vox_threat_ramp_place` and the ramp's work step: the siege works instead of the ledger (`vox_siege_ramp_place`, `vox_siege_ramp_rewind`).
//!  h. `vox_threat_block_changed`: a block written into a work cell (`vox_siege_block_changed`); `vox_threat_tick`: the crumbling
//!     (`vox_siege_works_tick`).
//!  i. `vox_threat_offscreen`: the plan's pressure.
//!
//! Nothing here draws a Random. Only mobs in `ThreatRt::mobs` are touched: every other monster is vanilla.

use super::*;
use crate::entity::{TargetGoal, TargetKind};
use crate::vox_ext::threat::siege as sg;

/// One siege mob's place in the plan (runtime).
#[derive(Clone, Copy, Debug, Default)]
pub struct SiegeMob {
    pub group: u8,
    /// Its number within its role (its formation slot).
    pub slot: u8,
    pub focus: sg::Focus,
}

/// A live siege's logistics (`ThreatRt::siege`, by village id; never saved: the plan is recomputed, the rest starts again after a reload).
#[derive(Clone, Debug, Default)]
pub struct SiegeRt {
    pub plan: sg::Plan,
    /// The groups' muster points, and where a feint group shows itself.
    pub musters: [Option<[i32; 3]>; 3],
    pub stands: [Option<[i32; 3]>; 3],
    /// Plain mobs given to each group so far.
    pub assigned: [i32; 3],
    pub mobs: HashMap<u64, SiegeMob>,
    /// Steered mobs that turned on a player (mob, player): they go back to the objective when the player is beyond the leash.
    pub peeled: HashMap<u64, u64>,
}

pub fn class_of(r: Role) -> sg::Class {
    match r {
        Role::Zombie | Role::Wolf => sg::Class::Line,
        Role::Ramper | Role::Sapper => sg::Class::Works,
        Role::Skeleton => sg::Class::Ranged,
        Role::Spider => sg::Class::Climber,
        Role::Witch => sg::Class::Witch,
    }
}

/// Shapes a released siege mob's vanilla target set by its focus. Every siege mob: its revenge no longer calls the others (one hit must
/// not turn the whole horde on the player). A raider: no player target goal (it still hits back through its revenge goal); a raider
/// skeleton gets a villager target instead, or it would have nothing to shoot at inside. Spiders (old AI) and witches are left as they are.
pub fn apply_focus(m: &mut PathMob, f: sg::Focus) {
    for (_, g) in m.targets.goals.iter_mut() {
        if let TargetGoal::Revenge { call_others, .. } = g {
            *call_others = false;
        }
    }
    if f != sg::Focus::Raider || !matches!(m.kind, MobKind::Zombie | MobKind::Skeleton) {
        return;
    }
    m.targets.goals.retain(|(_, g)| !matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Player, .. }));
    let villagers = m.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Villager, .. }));
    if !villagers {
        m.targets.goals.push((2, TargetGoal::ActiveTarget { kind: TargetKind::Villager, chance: 0, check_visibility: true, target: None, time_without_visibility: 0 }));
    }
    m.targets.active.clear();
}

impl World {
    /// Whether a mob appearing in `cell` would pop in for some player (`sg::in_view`).
    fn vox_siege_seen(&self, cell: [i32; 3]) -> bool {
        self.player_ids.iter().any(|id| match self.entity_map.get(id) {
            Some(Entity::Player(p)) => sg::in_view([p.base.x, p.base.y, p.base.z], p.base.yaw, cell),
            _ => false,
        })
    }

    /// Players within `r` blocks (flat) of (x, z).
    fn vox_siege_players(&self, x: f64, z: f64, r: f64) -> i32 {
        self.player_ids
            .iter()
            .filter(|id| match self.entity_map.get(*id) {
                Some(Entity::Player(p)) => (p.base.x - x).powi(2) + (p.base.z - z).powi(2) <= r * r,
                _ => false,
            })
            .count() as i32
    }

    /// A muster cell for a group in direction `s16`: outside the ring (24-40 blocks, else 8-20), loaded, standable, not inside another
    /// village, the first that is dark enough (`sg::LIGHT_MAX`); the direction may slip a sixteenth either way. When every cell is lit the
    /// darkest is taken: light moves a muster, it never cancels a siege. Cost: at most 27 ground searches, once per group per siege.
    fn vox_siege_muster(&mut self, c: (i32, i32, i32), radius: i32, s16: u8, vid: i32) -> Option<[i32; 3]> {
        let others: Vec<(i32, i32, i64)> = self
            .vox
            .as_ref()
            .map(|v| v.villages.iter().filter(|r| r.id != vid).map(|r| (r.center.0, r.center.2, i64::from(r.radius.max(16) + 8))).collect())
            .unwrap_or_default();
        let mut best: Option<(i32, [i32; 3])> = None;
        for j in [0u8, 1, 15] {
            let (fx, fz) = dir_of((s16 + j) % 16);
            for (from, to) in [MUSTER_FAR, MUSTER_NEAR] {
                let mut d = radius + to;
                while d >= radius + from {
                    let (x, z) = (c.0 + (fx * f64::from(d)).round() as i32, c.2 + (fz * f64::from(d)).round() as i32);
                    d -= 4;
                    let Some(y) = self.vox_threat_ground(x, z, c.1) else { continue };
                    if others.iter().any(|&(ox, oz, r)| i64::from(x - ox).pow(2) + i64::from(z - oz).pow(2) <= r * r) {
                        continue;
                    }
                    let light = self.block_light_at(x, y, z);
                    if light <= sg::LIGHT_MAX {
                        return Some([x, y, z]);
                    }
                    if best.is_none_or(|(l, _)| light < l) {
                        best = Some((light, [x, y, z]));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Hook a: the plan of this siege (pure: the same after a reload) and its groups' muster points. The main group's muster becomes the
    /// threat's anchor (what the watch looks for).
    pub(super) fn vox_siege_setup(&mut self, vi: usize, live: &mut Live) {
        let seed = self.vox_threat_seed();
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (vid, c, radius) = (rec.id, rec.center, rec.radius.max(16));
        let plan = sg::plan(seed, vid, rec.threat.day, rec.threat.side, &rec.threat.assault, &rec.threat.defences.unwrap_or_default());
        let mut rt = SiegeRt { plan, ..Default::default() };
        for g in 0..(plan.n_groups as usize).clamp(1, 3) {
            let s16 = plan.groups[g].side16;
            rt.musters[g] = self.vox_siege_muster(c, radius, s16, vid);
            if plan.groups[g].feint {
                // (the feint shows itself 6 blocks outside the ring on its side)
                let (fx, fz) = dir_of(s16);
                let (x, z) = (c.0 + (fx * f64::from(radius + 6)).round() as i32, c.2 + (fz * f64::from(radius + 6)).round() as i32);
                rt.stands[g] = self.vox_threat_ground(x, z, c.1).map(|y| [x, y, z]);
            }
        }
        match rt.musters[0] {
            Some(m) => live.anchor = m,
            None => rt.musters[0] = Some(live.anchor),
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.threat.siege.insert(vid, rt);
        }
    }

    /// Hook b: the siege's spawn step. `false`: no siege plan here (the caller's plain step runs). Mobs come in the plan's waves (the tell
    /// musters the first wave), each to its group's muster point, and never where a player would see one appear: a watched muster is fed
    /// from 16, 32 or 48 blocks further out (the mob walks in); when all of those are watched the tell waits, and the strike takes the
    /// furthest one that is not near a player (a siege cannot be stared away).
    pub(super) fn vox_siege_spawn_wave(&mut self, vi: usize, vid: i32, alive: i32, strike: bool) -> bool {
        let seed = self.vox_threat_seed();
        let Some(vox) = self.vox.as_ref() else { return false };
        let (Some(rec), Some(live)) = (vox.villages.get(vi), vox.rt.threat.live.get(&vid)) else { return false };
        let Some(mut rt) = vox.rt.threat.siege.get(&vid).cloned() else { return false };
        if live.kind != Kind::Siege {
            return false;
        }
        if live.retreat {
            return true;
        }
        let (a, points, mut left, day, c) = (rec.threat.assault, rec.threat.points, rec.threat.points_left, rec.threat.day, rec.center);
        let radius = rec.radius.max(16);
        let (anchor, objective, mut spawned) = (live.anchor, live.objective, live.spawned);
        let elapsed = if strike { self.day_time.rem_euclid(24000) - SIEGE_STRIKE_TOD } else { 0 };
        let plan = rt.plan;
        let allowed = plan.allowed_points(points, elapsed, strike, alive == 0, points - left);
        let players = self.vox_siege_players(f64::from(c.0), f64::from(c.2), f64::from(radius + 64));
        let now = self.time;
        let (mut n, mut k) = (alive, 0);
        while left > 0 && n < a.live.max(1) && k < SPAWN_PER_STEP && points - left < allowed {
            let Some(role) = next_role(&a, &spawned, strike) else { break };
            if role.cost() > left {
                break;
            }
            let class = class_of(role);
            let g = plan.group_for(class, plan.wave_of(points, points - left), &rt.assigned);
            let muster = rt.musters[g].unwrap_or(anchor);
            let Some(cell) = self.vox_siege_spawn_cell(c, muster, strike) else { break };
            let idx: i32 = spawned.iter().sum();
            let Some(id) = self.vox_threat_spawn(vid, role, cell, objective, idx) else { break };
            if cell != muster {
                self.vox_threat_walk(id, muster, 0.8, now, false);
            }
            let focus = sg::focus(seed, vid, day, idx, class, sg::hunter_pct(players, g > 0));
            rt.mobs.insert(id, SiegeMob { group: g as u8, slot: spawned[role as usize].clamp(0, 255) as u8, focus });
            if matches!(class, sg::Class::Line | sg::Class::Ranged) {
                rt.assigned[g] += 1;
            }
            spawned[role as usize] += 1;
            left -= role.cost();
            n += 1;
            k += 1;
        }
        if let Some(v) = self.vox.as_mut() {
            v.villages[vi].threat.points_left = left;
            if let Some(l) = v.rt.threat.live.get_mut(&vid) {
                l.spawned = spawned;
            }
            v.rt.threat.siege.insert(vid, rt);
        }
        true
    }

    /// Where the next mob of a group appears: its muster cell, or further out along the same line when a player would see it appear.
    fn vox_siege_spawn_cell(&mut self, c: (i32, i32, i32), muster: [i32; 3], strike: bool) -> Option<[i32; 3]> {
        if !self.vox_siege_seen(muster) {
            return Some(muster);
        }
        let (dx, dz) = (f64::from(muster[0] - c.0), f64::from(muster[2] - c.2));
        let d = (dx * dx + dz * dz).sqrt().max(1.0);
        let mut last = None;
        for k in 1..=3 {
            let back = f64::from(sg::SPAWN_BACK * k);
            let (x, z) = (muster[0] + (dx / d * back).round() as i32, muster[2] + (dz / d * back).round() as i32);
            let Some(y) = self.vox_threat_ground(x, z, muster[1]) else { continue };
            if !self.vox_siege_seen([x, y, z]) {
                return Some([x, y, z]);
            }
            last = Some([x, y, z]);
        }
        // every cell is watched: the tell waits; the strike takes the furthest, unless a player stands right there
        last.filter(|l| strike && self.nearest_player(f64::from(l[0]) + 0.5, f64::from(l[1]), f64::from(l[2]) + 0.5, sg::NEAR_PLAYER).is_none())
    }

    /// The focus a released mob gets: a peeled mob hunts; else what it was given at its spawn. `None`: not a siege mob (wolves, plain threats).
    pub(super) fn vox_siege_focus_of(&self, id: u64) -> Option<sg::Focus> {
        let rt = &self.vox.as_ref()?.rt.threat;
        let vid = rt.mobs.get(&id)?.vid;
        let s = rt.siege.get(&vid)?;
        if s.peeled.contains_key(&id) {
            return Some(sg::Focus::Hunter);
        }
        s.mobs.get(&id).map(|m| m.focus)
    }

    /// Hook c: what the siege's logistics do with a steered mob this step; `false`: nothing, the entry's plain steering runs.
    /// 1. The peel: a mob a player hit, or (while the cap has room) one a player stands next to, turns on that player. The crew beating the
    ///    gate works on unless hit; rampers and sappers never turn.
    /// 2. The feint group stands at its own side of the wall for the plan's time, then joins the main force.
    /// 3. The support (skeletons, the witch; the zombies too while a sapper walks at the wall) waits in ranks, not in one heap.
    pub(super) fn vox_siege_steer(&mut self, live: &Live, id: u64, mr: MobRt, p: [f64; 3], now: i64) -> bool {
        let Some(rt) = self.vox.as_ref().and_then(|v| v.rt.threat.siege.get(&mr.vid)) else { return false };
        let Some(sm) = rt.mobs.get(&id).copied() else { return false };
        let g = (sm.group as usize).min(2);
        let (plan, stand, peeled) = (rt.plan, rt.stands[g], rt.peeled.len() as i32);
        let class = class_of(mr.role);
        if matches!(class, sg::Class::Works | sg::Class::Climber) {
            return false;
        }
        let near = self.nearest_player(p[0], p[1], p[2], sg::PEEL_RANGE);
        let hit = match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => m.living.attacker.filter(|a| match self.entity_map.get(a) {
                Some(Entity::Player(pl)) => (pl.base.x - p[0]).powi(2) + (pl.base.z - p[2]).powi(2) <= sg::LEASH * sg::LEASH,
                _ => false,
            }),
            _ => None,
        };
        if hit.is_some() || near.is_some() {
            let working = !live.opened
                && class == sg::Class::Line
                && matches!(live.entry, Entry::Gate | Entry::Door | Entry::WeakWall)
                && live.work.get(live.done).is_some_and(|c| d2p(p, *c) <= (WORK_REACH + 1.0).powi(2));
            let cap = sg::peel_cap(live.positions.len() as i32, self.vox_siege_players(p[0], p[2], 32.0));
            if sg::should_peel(class, working, hit.is_some(), near.is_some(), peeled, cap) {
                if let Some(t) = hit.or(near) {
                    if let Some(r) = self.vox.as_mut().and_then(|v| v.rt.threat.siege.get_mut(&mr.vid)) {
                        r.peeled.insert(id, t);
                    }
                    self.vox_threat_release(id, None);
                    self.vox_threat_with_mob(id, |_, m| m.mob.attack_target = Some(t));
                    return true;
                }
            }
        }
        if plan.groups[g].feint && !live.opened {
            let elapsed = self.day_time.rem_euclid(24000) - SIEGE_STRIKE_TOD;
            if let Some(s) = stand.filter(|_| elapsed < i64::from(plan.feint_ticks)) {
                if d2p(p, s) > 4.0 {
                    self.vox_threat_walk(id, s, 1.0, now, true);
                }
                return true;
            }
        }
        let waits = !live.opened
            && !matches!(live.entry, Entry::Open | Entry::Gap)
            && (matches!(class, sg::Class::Ranged | sg::Class::Witch) || (class == sg::Class::Line && live.entry == Entry::Breach));
        let o = live.probe.out;
        if !waits || o == (0, 0) {
            return false;
        }
        let (back, lat) = sg::slot(class, i32::from(sm.slot));
        let (x, z) = (live.wait[0] + o.0 * back - o.1 * lat, live.wait[2] + o.1 * back + o.0 * lat);
        if (p[0] - (f64::from(x) + 0.5)).powi(2) + (p[2] - (f64::from(z) + 0.5)).powi(2) > 4.0 {
            let y = self.vox_threat_ground(x, z, live.wait[1]).unwrap_or(live.wait[1]);
            self.vox_threat_walk(id, [x, y, z], 1.0, now, true);
        }
        true
    }

    /// Hook d: once per strike step. The leash: a peeled mob whose player is gone or beyond `sg::LEASH` is steered again (nobody kites the
    /// horde away from the village); once the entry is open a peeled mob is simply inside business. Returns whether the horde turns back
    /// now: the plan's share of it is dead, or it is time to withdraw before the sun.
    pub(super) fn vox_siege_step(&mut self, vi: usize, vid: i32, alive: &[(u64, MobRt, [f64; 3])]) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        let (Some(rec), Some(live), Some(rt)) = (vox.villages.get(vi), vox.rt.threat.live.get(&vid), vox.rt.threat.siege.get(&vid)) else { return false };
        let (plan, total, spawned) = (rt.plan, rec.threat.assault.count(), live.spawned.iter().sum::<i32>());
        let open = live.opened || live.entry == Entry::Open;
        let mut peeled: Vec<(u64, u64)> = rt.peeled.iter().map(|(m, p)| (*m, *p)).collect();
        peeled.sort_unstable();
        for (id, player) in peeled {
            let pos = alive.iter().find(|a| a.0 == id).map(|a| a.2);
            let far = match (pos, self.entity_map.get(&player)) {
                (Some(p), Some(Entity::Player(pl))) if !pl.base.removed => (pl.base.x - p[0]).powi(2) + (pl.base.z - p[2]).powi(2) > sg::LEASH * sg::LEASH,
                _ => true,
            };
            if pos.is_some() && !open && !far {
                continue;
            }
            if pos.is_some() && !open {
                self.vox_threat_with_mob(id, |_, m| strip(m));
                if let Some(r) = self.vox.as_mut().and_then(|v| v.rt.threat.mobs.get_mut(&id)) {
                    r.released = false;
                }
            }
            if let Some(r) = self.vox.as_mut().and_then(|v| v.rt.threat.siege.get_mut(&vid)) {
                r.peeled.remove(&id);
            }
        }
        // (`spawned` is this session's count: after a reload in the middle of the night the rout counts from the reload on)
        self.day_time.rem_euclid(24000) >= sg::WITHDRAW_TOD || plan.routed(spawned - alive.len() as i32, total)
    }

    /// Hook e: the rearguard moment: the two (three of a horde of 12 or more) lowest-numbered zombies that are inside do not turn back.
    pub(super) fn vox_siege_rearguard(&self, vid: i32) -> Vec<u64> {
        let Some(rt) = self.vox.as_ref().map(|v| &v.rt.threat) else { return Vec::new() };
        if rt.siege.get(&vid).is_none_or(|s| s.plan.moment != sg::Moment::Rearguard) {
            return Vec::new();
        }
        let n = rt.mobs.values().filter(|m| m.vid == vid).count();
        let mut ids: Vec<u64> = rt.mobs.iter().filter(|(_, m)| m.vid == vid && m.released && m.role == Role::Zombie).map(|(i, _)| *i).collect();
        ids.sort_unstable();
        ids.truncate(2 + (n >= 12) as usize);
        ids
    }

    /// Hook e: a sapper that is left when the threat ends never becomes an ordinary creeper (its blast would be one nobody rebuilds):
    /// with no player near it is removed, else it stays harmless, walks off towards the muster and may despawn. `true`: handled (the
    /// caller does not release it). Everything else: `false` (an ordinary monster again).
    pub(super) fn vox_siege_straggler(&mut self, id: u64) -> bool {
        let Some(mr) = self.vox.as_ref().and_then(|v| v.rt.threat.mobs.get(&id)).copied() else { return false };
        if mr.role != Role::Sapper {
            return false;
        }
        let Some(p) = (match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => Some([m.base.x, m.base.y, m.base.z]),
            _ => None,
        }) else {
            return false;
        };
        let near = self.nearest_player(p[0], p[1], p[2], sg::VANISH_RANGE).map(|_| 0.0);
        match sg::straggler(sg::Class::Works, true, near) {
            sg::Fate::Ordinary => false,
            sg::Fate::Vanish => {
                if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
                    m.base.removed = true;
                }
                true
            }
            sg::Fate::WalkOff => {
                let anchor = self.vox.as_ref().and_then(|v| v.rt.threat.live.get(&mr.vid)).map(|l| l.anchor);
                let now = self.time;
                self.vox_threat_with_mob(id, |_, m| {
                    m.living.can_despawn = true;
                    m.living.creeper_dir = -1;
                });
                if let Some(a) = anchor {
                    self.vox_threat_walk(id, a, 1.0, now, false);
                }
                true
            }
        }
    }

    // ---------------------------------------------------------------- the siege works (ramp dirt)

    /// Hook g: a ramper places one block of the ramp. It is recorded in the village's siege WORKS, never in the damage ledger. `false`:
    /// the cell is not free, the ramp stands at its size, the rampers' dirt is used up, or an older siege's works are still there.
    pub(super) fn vox_siege_ramp_place(&mut self, vi: usize, x: i32, y: i32, z: i32) -> bool {
        if !damage::junk(self.vox_block(x, y, z)) {
            return false;
        }
        let seed = self.vox_threat_seed();
        let Some(vox) = self.vox.as_deref_mut() else { return false };
        let Some(rec) = vox.villages.get_mut(vi) else { return false };
        let vid = rec.id;
        let t = &mut rec.threat;
        let standing = (t.assault.ramp_blocks as usize).clamp(1, damage::MAX_RAMP);
        let supply = i32::from(sg::plan(seed, vid, t.day, t.side, &t.assault, &t.defences.unwrap_or_default()).supply.max(1));
        if t.ledger.has([x, y, z]) || !t.works.place([x, y, z], t.day, standing, supply) {
            return false;
        }
        vox.rt.threat.works_cells = None;
        self.set_block_with_metadata(x, y, z, 3, 0, 3);
        true
    }

    /// Hook g: the ramp's next cell to fill: the first of its cells (bottom layer first) that is not standing. A block a player dug out of
    /// the ramp is so placed again, while the dirt lasts.
    pub(super) fn vox_siege_ramp_rewind(&mut self, work: &[[i32; 3]]) -> usize {
        work.iter().position(|c| !blocking(self.vox_block(c[0], c[1], c[2]))).unwrap_or(work.len())
    }

    /// Hook h: a block was written at (x, y, z). A work cell that no longer holds the horde's dirt (a player dug it, or built something
    /// else there) leaves the works: the cell is the player's. Cost: one set lookup per block write (the set is empty with no works).
    pub(super) fn vox_siege_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let Some(vox) = self.vox.as_deref_mut() else { return };
        if vox.rt.threat.works_cells.is_none() {
            let s: HashSet<[i32; 3]> = vox.villages.iter().flat_map(|r| r.threat.works.cells.iter().copied()).collect();
            vox.rt.threat.works_cells = Some(s);
        }
        if !vox.rt.threat.works_cells.as_ref().is_some_and(|s| s.contains(&[x, y, z])) {
            return;
        }
        if sg::ours(self.get_block(x, y, z)) {
            return;
        }
        let Some(vox) = self.vox.as_deref_mut() else { return };
        for rec in vox.villages.iter_mut() {
            rec.threat.works.remove([x, y, z]);
        }
        vox.rt.threat.works_cells = None;
    }

    /// Hook h: every 20th tick. The works of a siege that is over (ended, routed, withdrawn, or of an earlier day) crumble: top down, no
    /// drops, one block per `sg::CRUMBLE_TICKS` with the break particles while a player is within `sg::CRUMBLE_WATCH`, all at once when
    /// nobody is. A cell in an unloaded chunk waits in the list: it is never forgotten, so no dirt is left behind by mistake.
    /// Cost with no works anywhere: one empty-vector check per village.
    pub(super) fn vox_siege_works_tick(&mut self, day: i64, now: i64) {
        let Some(vox) = self.vox.as_ref() else { return };
        let mut due = Vec::new();
        for (i, r) in vox.villages.iter().enumerate() {
            let t = &r.threat;
            if t.works.is_empty() {
                continue;
            }
            let active = t.kind == Kind::Siege && matches!(t.act, Act::Tell | Act::Strike) && t.day == day && t.works.day == t.day && !vox.rt.threat.live.get(&r.id).is_some_and(|l| l.retreat);
            if !active {
                due.push(i);
            }
        }
        for vi in due {
            loop {
                let Some((pos, last)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).and_then(|r| r.threat.works.next_crumble().map(|p| (p, r.threat.works.crumbled_at))) else { break };
                let id = self.vox_block(pos[0], pos[1], pos[2]);
                if id < 0 {
                    break;
                }
                let watched = self.nearest_player(f64::from(pos[0]) + 0.5, f64::from(pos[1]), f64::from(pos[2]) + 0.5, sg::CRUMBLE_WATCH).is_some();
                if watched && last != 0 && (now - last).abs() < sg::CRUMBLE_TICKS {
                    break;
                }
                if let Some(v) = self.vox.as_deref_mut() {
                    let w = &mut v.villages[vi].threat.works;
                    w.remove(pos);
                    w.crumbled_at = now;
                    v.rt.threat.works_cells = None;
                }
                if sg::ours(id) {
                    self.set_block_with_metadata(pos[0], pos[1], pos[2], 0, 0, 3);
                    self.entity_notify(EntityEvent::WorldEvent { event: 2001, x: pos[0], y: pos[1], z: pos[2], data: id, except: None });
                }
                if watched {
                    break;
                }
            }
        }
    }

    /// Hook i: the pressure of the siege's plan for the off-screen fight (100 for anything but a siege).
    pub(super) fn vox_siege_pressure(&self, vi: usize) -> i32 {
        let seed = self.vox_threat_seed();
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return 100 };
        let t = &rec.threat;
        if t.kind != Kind::Siege {
            return 100;
        }
        sg::plan(seed, rec.id, t.day, t.side, &t.assault, &t.defences.unwrap_or_default()).pressure_pct
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::types::tier;
    use crate::vox_ext::{VoxVillage, VoxWorld};
    use std::sync::Arc;

    /// Stone up to y 63 (feet at 64) over chunks -8..=8, a VOX town at (8, 64, 8) with radius 16 (as `threat.rs`'s tests, a wider floor).
    fn world() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -8..=8 {
            for cz in -8..=8 {
                w.insert_chunk(crate::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut vox = VoxWorld::new(Arc::new(VoxConfig::default()));
        vox.villages.push(VoxVillage { id: 1, center: (8, 64, 8), radius: 16, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() });
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w.day_time = 24_000 * 20 + SIEGE_MUSTER_TOD;
        w
    }

    fn siege(w: &mut World, a: th::Assault, side: u8) {
        let t = &mut w.vox.as_mut().unwrap().villages[0].threat;
        *t = t.next(Kind::Siege, 20, side, a);
        (t.born_day, t.last_end_day) = (1, 12);
    }

    fn rec(w: &World) -> &VoxVillage {
        &w.vox.as_ref().unwrap().villages[0]
    }

    fn player(w: &mut World, x: f64, z: f64, yaw: f32) -> u64 {
        let mut p = w.new_server_player("siege", (0, 64, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, x, 64.0, z, yaw, 0.0);
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((x, 64.0, z));
        id
    }

    fn mob_pos(w: &World, id: u64) -> [f64; 3] {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("no mob") };
        [m.base.x, m.base.y, m.base.z]
    }

    #[test]
    fn ramp_dirt_goes_to_the_works_never_to_the_ledger_and_crumbles_after_the_siege() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 8, rampers: 2, entry: Entry::Ramp, ramp_blocks: 3, live: 8, ..Default::default() }, 0);
        w.vox.as_mut().unwrap().villages[0].threat.act = Act::Strike;
        for (x, y) in [(0, 64), (1, 64), (0, 65)] {
            assert!(w.vox_threat_ramp_place(0, x, y, 0));
        }
        assert!(!w.vox_threat_ramp_place(0, 2, 64, 0), "the ramp's size");
        assert!(rec(&w).threat.ledger.is_empty(), "the masons never see the ramp");
        assert_eq!(rec(&w).threat.works.cells.len(), 3);
        // while the siege runs nothing crumbles
        w.vox_siege_works_tick(20, w.time);
        assert_eq!(w.get_block(0, 65, 0), 3);
        // the siege is over; a player watches: one block per CRUMBLE_TICKS, top down, no drops
        w.vox.as_mut().unwrap().villages[0].threat.act = Act::Aftermath;
        player(&mut w, 4.5, 4.5, 0.0);
        w.vox_siege_works_tick(20, w.time);
        assert_eq!((w.get_block(0, 65, 0), w.get_block(0, 64, 0), w.get_block(1, 64, 0)), (0, 3, 3));
        w.time += 20;
        w.vox_siege_works_tick(20, w.time);
        assert_eq!(rec(&w).threat.works.cells.len(), 2, "not yet");
        w.time += sg::CRUMBLE_TICKS;
        w.vox_siege_works_tick(20, w.time);
        w.time += sg::CRUMBLE_TICKS;
        w.vox_siege_works_tick(20, w.time);
        assert!(rec(&w).threat.works.is_empty());
        assert_eq!((w.get_block(0, 64, 0), w.get_block(1, 64, 0)), (0, 0));
        assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Item(_))), "no drops");
    }

    #[test]
    fn unwatched_works_go_at_once_and_grass_is_still_the_hordes() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 8, rampers: 2, entry: Entry::Ramp, ramp_blocks: 3, live: 8, ..Default::default() }, 0);
        assert!(w.vox_threat_ramp_place(0, 0, 64, 0) && w.vox_threat_ramp_place(0, 1, 64, 0));
        // the dirt grew grass: still the horde's (the block-write hook does not take it for a player's block)
        w.set_block_with_metadata(1, 64, 0, 2, 0, 3);
        assert_eq!(rec(&w).threat.works.cells.len(), 2);
        // the threat record moved on to a later day with the works still standing (nobody was there)
        w.vox.as_mut().unwrap().villages[0].threat.act = Act::Idle;
        w.vox_siege_works_tick(23, w.time);
        assert!(rec(&w).threat.works.is_empty());
        assert_eq!((w.get_block(0, 64, 0), w.get_block(1, 64, 0)), (0, 0));
    }

    #[test]
    fn a_player_digging_the_ramp_makes_the_rampers_run_out_of_dirt_and_a_players_block_wins() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 8, rampers: 2, entry: Entry::Ramp, ramp_blocks: 2, live: 8, ..Default::default() }, 0);
        // supply: 2 + 1
        assert!(w.vox_threat_ramp_place(0, 0, 64, 0) && w.vox_threat_ramp_place(0, 1, 64, 0));
        let work = [[0, 64, 0], [1, 64, 0]];
        assert_eq!(w.vox_siege_ramp_rewind(&work), 2);
        w.set_block_with_metadata(0, 64, 0, 0, 0, 3);
        assert_eq!(rec(&w).threat.works.cells, vec![[1, 64, 0]], "the dug cell left the works");
        assert_eq!(w.vox_siege_ramp_rewind(&work), 0, "it is placed again");
        assert!(w.vox_threat_ramp_place(0, 0, 64, 0));
        w.set_block_with_metadata(0, 64, 0, 0, 0, 3);
        assert!(!w.vox_threat_ramp_place(0, 0, 64, 0), "out of dirt: the horde holds");
        // the player puts cobble into the other cell: it is the player's, it never crumbles
        w.set_block_with_metadata(1, 64, 0, 4, 0, 3);
        assert!(rec(&w).threat.works.is_empty());
        w.vox.as_mut().unwrap().villages[0].threat.act = Act::Aftermath;
        w.vox_siege_works_tick(20, w.time);
        assert_eq!(w.get_block(1, 64, 0), 4);
    }

    #[test]
    fn the_works_survive_a_save_and_the_threats_reset() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 8, rampers: 2, entry: Entry::Ramp, ramp_blocks: 3, live: 8, ..Default::default() }, 0);
        assert!(w.vox_threat_ramp_place(0, 0, 64, 0));
        assert!(w.vox_threat_break(0, 5, 63, 5, damage::Cause::Beaten));
        let t = rec(&w).threat.clone();
        assert_eq!(th::ThreatState::decode(&t.encode()), t);
        assert_eq!(t.ended(21).works, t.works, "like the ledger, the works outlive the threat");
        // an older save (no tail) reads as no works
        let mut old = t.clone();
        old.works = Default::default();
        assert_eq!(th::ThreatState::decode(&old.encode()).works, sg::Works::default());
    }

    #[test]
    fn the_muster_avoids_light_and_nobody_appears_in_a_players_face() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 6, entry: Entry::Open, live: 8, ..Default::default() }, 0);
        // a torch on the far muster cell (north, 40 outside the ring): the muster moves to a dark cell
        let far = [8, 64, 8 - 16 - 40];
        w.set_block_with_metadata(far[0], far[1], far[2], 50, 5, 3);
        let m = w.vox_siege_muster((8, 64, 8), 16, 0, 1).expect("a muster");
        assert!(w.block_light_at(m[0], m[1], m[2]) <= sg::LIGHT_MAX && m[2] < 8 - 16 - 8, "{m:?}");
        // a player on the north edge looking north (yaw 180) watches the muster: the tell feeds it from further out
        player(&mut w, 8.5, -8.0, 180.0);
        w.vox_threat_tell_tick(0);
        let ids: Vec<u64> = w.vox.as_ref().unwrap().rt.threat.mobs.keys().copied().collect();
        for id in &ids {
            let p = mob_pos(&w, *id);
            assert!(!sg::in_view([8.5, 64.0, -8.0], 180.0, [p[0].floor() as i32, 64, p[2].floor() as i32]), "{p:?}");
        }
        // looking away (south): they come at the muster itself
        let pid = w.player_ids[0];
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
            p.base.yaw = 0.0;
        }
        let anchor = w.vox.as_ref().unwrap().rt.threat.live[&1].anchor;
        if !sg::in_view([8.5, 64.0, -8.0], 0.0, anchor) {
            let before = ids.len();
            w.time += 20;
            w.vox_threat_tell_tick(0);
            assert!(w.vox.as_ref().unwrap().rt.threat.mobs.len() > before, "unwatched: they gather at the muster");
        }
    }

    #[test]
    fn the_tell_musters_the_first_wave_and_groups_stand_apart() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 20, skeletons: 2, entry: Entry::Open, live: 24, ..Default::default() }, 2);
        for _ in 0..20 {
            w.time += 20;
            w.vox_threat_tell_tick(0);
        }
        let rt = &w.vox.as_ref().unwrap().rt.threat;
        let s = rt.siege.get(&1).expect("the siege's plan");
        let t = &rec(&w).threat;
        assert_eq!(t.points - t.points_left, s.plan.allowed_points(t.points, 0, false, false, 0), "the first wave only");
        for g in 1..s.plan.n_groups as usize {
            let (a, b) = (s.musters[0].unwrap(), s.musters[g].unwrap());
            assert!((a[0] - b[0]).pow(2) + (a[2] - b[2]).pow(2) > 20 * 20, "{a:?} {b:?}");
        }
        assert!(s.mobs.len() == rt.mobs.len() && s.mobs.values().all(|m| (m.group as usize) < s.plan.n_groups as usize));
    }

    #[test]
    fn a_raider_ignores_the_player_a_hunter_does_not_and_nobody_calls_the_horde() {
        let mut w = world();
        let player_goal = |m: &PathMob| m.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Player, .. }));
        let calls = |m: &PathMob| m.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::Revenge { call_others: true, .. }));
        let mut z = w.new_animal(MobKind::Zombie, 0.5, 64.0, 0.5);
        assert!(player_goal(&z), "vanilla");
        apply_focus(&mut z, sg::Focus::Raider);
        assert!(!player_goal(&z) && !calls(&z));
        assert!(z.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::Revenge { .. })), "it still hits back");
        assert!(z.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Villager, .. })));
        let mut h = w.new_animal(MobKind::Zombie, 0.5, 64.0, 0.5);
        apply_focus(&mut h, sg::Focus::Hunter);
        assert!(player_goal(&h) && !calls(&h));
        let mut s = w.new_animal(MobKind::Skeleton, 0.5, 64.0, 0.5);
        apply_focus(&mut s, sg::Focus::Raider);
        assert!(!player_goal(&s) && s.targets.goals.iter().any(|(_, g)| matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Villager, .. })));
    }

    #[test]
    fn a_player_in_the_way_peels_a_few_off_and_the_leash_brings_them_back() {
        let mut w = world();
        // (the entry is made a hold below: the horde stays steered, as before a wall)
        siege(&mut w, th::Assault { zombies: 12, entry: Entry::Open, live: 24, ..Default::default() }, 0);
        w.vox_threat_tell_tick(0);
        w.time += 20;
        w.vox_threat_tell_tick(0);
        let ids: Vec<u64> = {
            let mut v: Vec<u64> = w.vox.as_ref().unwrap().rt.threat.mobs.keys().copied().collect();
            v.sort_unstable();
            v
        };
        assert!(ids.len() >= 6, "{}", ids.len());
        let alive = w.vox_threat_census(1);
        w.vox.as_mut().unwrap().rt.threat.live.get_mut(&1).unwrap().entry = Entry::Hold;
        let live = w.vox.as_ref().unwrap().rt.threat.live[&1].clone();
        // the player walks into the muster
        let at = mob_pos(&w, ids[0]);
        let pid = player(&mut w, at[0] + 1.0, at[2] + 1.0, 0.0);
        let cap = sg::peel_cap(alive.len() as i32, 1);
        for &(id, mr, p) in &alive {
            w.vox_siege_steer(&live, id, mr, p, w.time);
        }
        let peeled = w.vox.as_ref().unwrap().rt.threat.siege[&1].peeled.clone();
        assert!(!peeled.is_empty() && peeled.len() as i32 <= cap, "{} of cap {cap}", peeled.len());
        for id in peeled.keys() {
            let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { panic!() };
            assert_eq!(m.mob.attack_target, Some(pid));
            assert!(w.vox.as_ref().unwrap().rt.threat.mobs[id].released);
        }
        // the player runs: beyond the leash they are steered again, with no goals but swimming
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
            p.base.set_position(at[0] + 60.0, 64.0, at[2]);
        }
        let alive = w.vox_threat_census(1);
        assert!(!w.vox_siege_step(0, 1, &alive), "no rout: nobody died");
        assert!(w.vox.as_ref().unwrap().rt.threat.siege[&1].peeled.is_empty());
        for id in peeled.keys() {
            let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { panic!() };
            assert!(m.goals.goals.iter().all(|(_, g)| matches!(g, Goal::Swim)));
            assert!(!w.vox.as_ref().unwrap().rt.threat.mobs[id].released);
        }
    }

    #[test]
    fn the_horde_withdraws_before_the_sun_and_routs_on_its_losses() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 6, entry: Entry::Open, live: 24, ..Default::default() }, 0);
        w.vox_threat_tell_tick(0);
        w.time += 20;
        w.vox_threat_tell_tick(0);
        let alive = w.vox_threat_census(1);
        assert_eq!(alive.len(), 6);
        assert!(!w.vox_siege_step(0, 1, &alive));
        let rout = w.vox.as_ref().unwrap().rt.threat.siege[&1].plan.rout_pct as usize;
        let dead = (rout * 6).div_ceil(100);
        assert!(w.vox_siege_step(0, 1, &alive[dead..]), "{dead} of 6 dead is a rout");
        assert!(!w.vox_siege_step(0, 1, &alive[dead - 1..]));
        w.day_time = 24_000 * 20 + sg::WITHDRAW_TOD;
        assert!(w.vox_siege_step(0, 1, &alive), "time to go");
    }

    #[test]
    fn a_left_over_sapper_never_becomes_an_ordinary_creeper() {
        let mut w = world();
        siege(&mut w, th::Assault { zombies: 4, creepers: 1, entry: Entry::Open, live: 24, ..Default::default() }, 0);
        let id = w.vox_threat_spawn(1, Role::Sapper, [8, 64, -40], [8, 64, 8], 0).expect("a sapper");
        assert!(w.vox_siege_straggler(id));
        assert!(matches!(w.entity_map.get(&id), Some(Entity::PathMob(m)) if m.base.removed), "nobody near: gone");
        let id = w.vox_threat_spawn(1, Role::Sapper, [8, 64, -40], [8, 64, 8], 1).expect("a sapper");
        player(&mut w, 8.5, -30.0, 0.0);
        assert!(w.vox_siege_straggler(id));
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        assert!(!m.base.removed && m.living.can_despawn && m.goals.goals.iter().all(|(_, g)| matches!(g, Goal::Swim)), "seen: harmless, walking off");
        let z = w.vox_threat_spawn(1, Role::Zombie, [8, 64, -40], [8, 64, 8], 2).expect("a zombie");
        assert!(!w.vox_siege_straggler(z), "a zombie is an ordinary monster again");
    }
}
