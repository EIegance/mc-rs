//! VOX-RALLY (the "dynamic moments" of `docs/extensions/villagers/MOMENTS.md`, user 2026-11-21): visible behaviour only (no text, no GUI), part of the overhaul's guards, no
//! setting of its own (`self.vox` is `None` with the overhaul off, nothing here is reached; no Random draw: the rolls are hashes, `beats::mix`).
//!
//! 1. **Rally.** A guard that takes `Stance::StandGround` (`tactics.rs`) against a monster with a villager within [`RALLY_VILLAGERS`] of it: up to [`RALLY_MAX`] free guards of
//!    the same village within [`RALLY_RANGE`] of it (never against a creeper: the side cells are inside its blast) walk to a cell at its side ([`side_offsets`]: beside it, a step behind) and stand there until the stand ends (at most
//!    [`RALLY_TICKS`]); their own target goals take the monster when it comes. One rally per stand. A guard that is no free guard (a target, a stand or wall of its own, a
//!    door warden, a retreat from a creeper, a patrol out at night) is never called.
//! 2. **Victory pose.** A guard kills a monster (`mobs.rs` -> `guards.rs` `vox_guard_kill_by`): [`SALUTE_WAIT`] ticks later, when no monster is within [`SALUTE_CLEAR`] of it,
//!    it has no new target, its village is off the cooldown ([`SALUTE_COOLDOWN`]) and the roll ([`salute_roll`]: [`SALUTE_PERCENT`] %) says so, it and up to
//!    [`SALUTE_MAX`] - 1 free guards of the village within [`SALUTE_RANGE`] hold the fighting arms for [`SALUTE_TICKS`] ticks (`FIGHTING_NOW`, the flag the clients draw the
//!    attacking arms from, `guards.rs` `vox_guard_range`). The pose moves nobody and takes nothing from the guard: a guard with a target is "fighting" anyway.
//!
//! Cost: with no stand, no join, no pose and no kill waiting: three emptiness checks every 10th tick. A stand costs one box query per 10 ticks until a rally is made.
//!
//! Hooks in shared files (each marked `VOX-RALLY hook`): `guards.rs` (`vox_guard_pick`: the cell; `vox_guard_kill_by`: the kill; `vox_guard_range`: the pose), `village_data.rs`
//! `vox_tick` (the 10-tick step), `mobs.rs` (`vox_guard_range` gets the entity), `vox_ext/mod.rs` (`VoxRuntime.rally`), `vox/mod.rs` (`pub mod rally`).
//!
//! NOT COMPILED YET (written code-only, 2026-11-21).

use super::tactics::{self, Fight, Stance};
use super::warden::on_duty_guard;
use super::*;
use crate::vox_ext::beats::mix;
use std::collections::HashMap;

/// Ticks between two steps of this file.
pub const SCAN_EVERY: i64 = 10;
/// Free guards within this many blocks of the standing guard are called, at most `RALLY_MAX` of them.
pub const RALLY_RANGE: f64 = 24.0;
pub const RALLY_MAX: usize = 2;
/// The monster is "near villagers" with a villager (no guard) within this many blocks of it.
pub const RALLY_VILLAGERS: f64 = 14.0;
/// A join lasts this long at most (a stand ends sooner: `StandGround` is 80 to 140 ticks).
pub const RALLY_TICKS: i64 = 160;
/// How far beside the standing guard a joiner stands.
pub const RALLY_SIDE: f64 = 2.0;
/// The pose: ticks after the kill, how long it is held, the monster-free radius, the radius of the guards that join in, the cooldown per village, the percent of the
/// victories that get one and the most guards in it.
pub const SALUTE_WAIT: i64 = 20;
pub const SALUTE_TICKS: i64 = 20;
pub const SALUTE_CLEAR: f64 = 16.0;
pub const SALUTE_RANGE: f64 = 16.0;
pub const SALUTE_COOLDOWN: i64 = 2400;
pub const SALUTE_PERCENT: u64 = 50;
pub const SALUTE_MAX: usize = 4;
/// Kills waiting for their pose at most (the oldest goes first).
pub const WON_MAX: usize = 8;

/// A guard's join: it stands at `cell` beside `leader` until `until`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    pub leader: u64,
    pub cell: [i32; 3],
    pub until: i64,
}

/// `VoxRuntime.rally` (never saved).
#[derive(Clone, Debug, Default)]
pub struct RallyRt {
    /// The A/B switch of the tests: nothing here runs.
    pub off: bool,
    /// Guard (entity id) -> the join.
    pub joined: HashMap<u64, Join>,
    /// Leader -> the `since` of the stand it rallied for (one rally per stand).
    pub done: HashMap<u64, i64>,
    /// Guard -> the world time its pose ends.
    pub pose: HashMap<u64, i64>,
    /// Kills waiting for their pose: (the killing guard, the world time the check is due).
    pub won: Vec<(u64, i64)>,
    /// Village id -> no pose before this world time.
    pub salute_at: HashMap<i32, i64>,
    /// What the tests read: guards that joined, guards that posed.
    pub rallied: u64,
    pub saluted: u64,
}

fn horiz(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// The unit direction from `from` to `to` (the same point: east).
pub fn unit(from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let (dx, dz) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dz);
    if len < 1.0e-6 {
        (1.0, 0.0)
    } else {
        (dx / len, dz / len)
    }
}

/// The offsets (x, z) from a standing guard that faces `dir` (unit) where a joiner on `side` (1.0 left, -1.0 right) may stand, best first: beside it, a step behind, close behind.
pub fn side_offsets(dir: (f64, f64), side: f64) -> [(f64, f64); 3] {
    let perp = (-dir.1 * side, dir.0 * side);
    [
        (perp.0 * RALLY_SIDE, perp.1 * RALLY_SIDE),
        (perp.0 * RALLY_SIDE - dir.0, perp.1 * RALLY_SIDE - dir.1),
        (perp.0 * 1.2 - dir.0 * 1.5, perp.1 * 1.2 - dir.1 * 1.5),
    ]
}

/// Whether the victory of `killer`, checked at world time `due`, gets its pose (a hash: the same victory always answers the same).
pub fn salute_roll(killer: u64, due: i64) -> bool {
    mix(killer, due as u64) % 100 < SALUTE_PERCENT
}

/// Out with its patrol at night (the patrol's leader rules its place; `tactics.rs` `vox_tactics_sit`).
fn on_patrol(cfg: &VoxConfig, v: &VoxVillager, tod: i32) -> bool {
    cfg.parts.patrols_on() && v.guard.as_ref().is_some_and(|g| g.patrol != 0 && !g.garrison) && tod >= cfg.guard_patrol_start && tod < cfg.guard_patrol_end
}

impl World {
    /// A living mob of the entity map.
    fn vox_rally_mob(&self, id: u64) -> Option<&crate::entity::PathMob> {
        match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) if !m.base.removed && m.living.health > 0.0 => Some(&**m),
            _ => None,
        }
    }

    /// The 10-tick step (`village_data.rs` `vox_tick`): the joins that ended, the new rallies, the poses that are due.
    pub(in crate::world) fn vox_rally_tick(&mut self) {
        let now = self.time;
        if now % SCAN_EVERY != 0 {
            return;
        }
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.guards || vox.rt.rally.off {
            return;
        }
        let rt = &vox.rt.rally;
        if vox.rt.tactics.fights.is_empty() && rt.joined.is_empty() && rt.pose.is_empty() && rt.won.is_empty() && rt.done.is_empty() {
            return;
        }
        self.vox_rally_expire(now);
        self.vox_rally_join(now);
        self.vox_salute_check(now);
    }

    /// Joins whose leader no longer stands (or died, or the time is up), poses that ended, rallies of stands that are gone.
    fn vox_rally_expire(&mut self, now: i64) {
        let Some(vox) = self.vox.as_ref() else { return };
        let stale: Vec<u64> = vox
            .rt
            .rally
            .joined
            .iter()
            .filter(|(_, j)| {
                j.until <= now
                    || !vox.rt.tactics.fights.get(&j.leader).is_some_and(|t| t.stance == Stance::StandGround && now - t.seen <= 2 * tactics::BEAT)
                    || self.vox_rally_mob(j.leader).is_none()
            })
            .map(|(g, _)| *g)
            .collect();
        let Some(vox) = self.vox.as_mut() else { return };
        let rt = &mut vox.rt;
        let (rally, tact) = (&mut rt.rally, &rt.tactics);
        for g in stale {
            rally.joined.remove(&g);
        }
        rally.done.retain(|l, _| tact.fights.contains_key(l));
        rally.pose.retain(|_, until| *until > now);
    }

    /// The cell beside the standing guard at `lpos` (facing `dir`) a joiner on `side` stands in: the first of `side_offsets` with a standable cell at about the leader's height.
    fn vox_rally_side_cell(&mut self, lpos: [f64; 3], dir: (f64, f64), side: f64) -> Option<[i32; 3]> {
        let fy = floor_d(lpos[1]);
        for (ox, oz) in side_offsets(dir, side) {
            let (x, z) = (floor_d(lpos[0] + ox), floor_d(lpos[2] + oz));
            for dy in [0, -1, 1] {
                if self.vox_step_cell_ok(x, fy + dy, z) {
                    return Some([x, fy + dy, z]);
                }
            }
        }
        None
    }

    /// New rallies: every guard standing its ground (not rallied for this stand yet) with a monster near villagers calls the free guards within range.
    fn vox_rally_join(&mut self, now: i64) {
        let Some(vox) = self.vox.as_ref() else { return };
        let cfg = vox.cfg.clone();
        let mut leaders: Vec<(u64, Fight)> = vox
            .rt
            .tactics
            .fights
            .iter()
            .filter(|(id, t)| {
                t.stance == Stance::StandGround
                    && t.until > now
                    && now - t.seen <= 2 * tactics::BEAT
                    && vox.rt.rally.done.get(*id) != Some(&t.since)
                    && !vox.rt.rally.joined.contains_key(*id)
            })
            .map(|(id, t)| (*id, *t))
            .collect();
        leaders.sort_by_key(|l| l.0);
        leaders.truncate(4);
        let tod = (self.day_time % 24000) as i32;
        for (lid, t) in leaders {
            let (Some(lm), Some(tm)) = (self.vox_rally_mob(lid), self.vox_rally_mob(t.target)) else { continue };
            // (an archer stands against a creeper: nobody is called to stand two blocks from it, inside its blast)
            if tm.kind == MobKind::Creeper {
                self.vox_rally_tried(lid, t.since);
                continue;
            }
            let lpos = [lm.base.x, lm.base.y, lm.base.z];
            let tpos = [tm.base.x, tm.base.y, tm.base.z];
            let lvil = lm.vil.village;
            let b = Aabb::new(lpos[0] - RALLY_RANGE, lpos[1] - 8.0, lpos[2] - RALLY_RANGE, lpos[0] + RALLY_RANGE, lpos[1] + 8.0, lpos[2] + RALLY_RANGE);
            let mut near_villager = false;
            let mut cands: Vec<(u64, f64)> = Vec::new();
            self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.kind != MobKind::Villager || m.base.removed || m.living.health <= 0.0 || id == lid {
                    return;
                }
                let Some(v) = m.vil.vox.as_deref() else { return };
                let p = (m.base.x, m.base.z);
                if matches!(v.prof, Prof::Guard | Prof::Bandit) || v.bandit {
                    let d = horiz(p, (lpos[0], lpos[2]));
                    if on_duty_guard(&cfg, v) && m.mob.attack_target.is_none() && m.vil.village == lvil && !on_patrol(&cfg, v, tod) && d <= RALLY_RANGE && (m.base.y - lpos[1]).abs() <= 8.0 {
                        cands.push((id, d));
                    }
                } else if horiz(p, (tpos[0], tpos[2])) <= RALLY_VILLAGERS {
                    near_villager = true;
                }
            });
            // (one try per stand: a stand nobody is called to is not scanned again every 10 ticks, and does not hold a place of the four)
            if !near_villager {
                self.vox_rally_tried(lid, t.since);
                continue;
            }
            cands.retain(|c| self.vox_warden_free(c.0));
            cands.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
            cands.truncate(RALLY_MAX);
            let dir = unit((lpos[0], lpos[2]), (tpos[0], tpos[2]));
            let until = (now + RALLY_TICKS).min(t.until);
            let mut n = 0u64;
            for (k, (gid, _)) in cands.iter().enumerate() {
                let side = if k % 2 == 0 { 1.0 } else { -1.0 };
                let Some(cell) = self.vox_rally_side_cell(lpos, dir, side) else { continue };
                if let Some(vox) = self.vox.as_mut() {
                    vox.rt.rally.joined.insert(*gid, Join { leader: lid, cell, until });
                }
                n += 1;
            }
            self.vox_rally_tried(lid, t.since);
            if n > 0 {
                if let Some(vox) = self.vox.as_mut() {
                    vox.rt.rally.rallied += n;
                }
            }
        }
    }

    /// The stand of leader `lid` that began at `since` had its one try.
    fn vox_rally_tried(&mut self, lid: u64, since: i64) {
        if let Some(vox) = self.vox.as_mut() {
            vox.rt.rally.done.insert(lid, since);
        }
    }

    /// The pick of a joined guard (`guards.rs` `vox_guard_pick`): its cell beside the leader. `None` for every other guard.
    pub(in crate::world) fn vox_rally_cell(&self, id: u64) -> Option<(i32, i32, i32)> {
        let vox = self.vox.as_ref().filter(|v| !v.rt.rally.joined.is_empty())?;
        let j = vox.rt.rally.joined.get(&id).filter(|j| j.until > self.time)?;
        Some((j.cell[0], j.cell[1], j.cell[2]))
    }

    /// Whether guard `id` holds the victory pose now (`guards.rs` `vox_guard_range`: the fighting-arms bit).
    pub(in crate::world) fn vox_rally_posing(&self, id: u64) -> bool {
        self.vox.as_ref().filter(|v| !v.rt.rally.pose.is_empty()).is_some_and(|v| v.rt.rally.pose.get(&id).is_some_and(|until| self.time < *until))
    }

    /// A guard killed a monster (`guards.rs` `vox_guard_kill_by`, which `mobs.rs` calls for every mob killer): its victory is looked at `SALUTE_WAIT` ticks later.
    pub(in crate::world) fn vox_rally_kill(&mut self, killer: u64) {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        if !vox.cfg.parts.guards || vox.rt.rally.off {
            return;
        }
        let won = &mut vox.rt.rally.won;
        won.retain(|k| k.0 != killer);
        if won.len() >= WON_MAX {
            won.remove(0);
        }
        won.push((killer, now + SALUTE_WAIT));
    }

    /// The id of the VOX village whose area (radius + 16) holds the point `p`.
    fn vox_rally_village_at(&self, p: [f64; 3]) -> Option<i32> {
        let vox = self.vox.as_ref()?;
        vox.villages.iter().find(|r| horiz((p[0], p[2]), (f64::from(r.center.0), f64::from(r.center.2))) <= f64::from(r.radius.max(16) + 16)).map(|r| r.id)
    }

    /// The kills that are due: the pose, when the fight is over (no monster near, the guard free), the village is off the cooldown and the roll says so.
    fn vox_salute_check(&mut self, now: i64) {
        let Some(vox) = self.vox.as_ref() else { return };
        if vox.rt.rally.won.is_empty() {
            return;
        }
        let cfg = vox.cfg.clone();
        let due: Vec<(u64, i64)> = vox.rt.rally.won.iter().filter(|k| k.1 <= now).copied().collect();
        if due.is_empty() {
            return;
        }
        if let Some(vox) = self.vox.as_mut() {
            vox.rt.rally.won.retain(|k| k.1 > now);
        }
        for (killer, at) in due {
            if !salute_roll(killer, at) {
                continue;
            }
            let Some(km) = self.vox_rally_mob(killer) else { continue };
            let kpos = [km.base.x, km.base.y, km.base.z];
            // (a guard that has a new target is in the next fight: no pose)
            if km.mob.attack_target.is_some() || !km.vil.vox.as_deref().is_some_and(|v| on_duty_guard(&cfg, v)) {
                continue;
            }
            let lvil = km.vil.village;
            let Some(vid) = self.vox_rally_village_at(kpos) else { continue };
            if self.vox.as_ref().is_some_and(|v| v.rt.rally.salute_at.get(&vid).is_some_and(|until| *until > now)) {
                continue;
            }
            let k2 = (kpos[0], kpos[2]);
            // a monster near: the fight is not over
            let mut threat = false;
            let bm = Aabb::new(kpos[0] - SALUTE_CLEAR, kpos[1] - 8.0, kpos[2] - SALUTE_CLEAR, kpos[0] + SALUTE_CLEAR, kpos[1] + 8.0, kpos[2] + SALUTE_CLEAR);
            self.for_each_in_box_of(&bm, section_class::MONSTER, |_, en| {
                if let Entity::PathMob(m) = en {
                    if !m.base.removed && m.living.health > 0.0 && super::super::targets::is_monster_kind(m.kind) && horiz((m.base.x, m.base.z), k2) <= SALUTE_CLEAR {
                        threat = true;
                    }
                }
            });
            if threat {
                continue;
            }
            // the guards that join in: free ones of its village near it
            let mut crew: Vec<(u64, f64)> = Vec::new();
            let bg = Aabb::new(kpos[0] - SALUTE_RANGE, kpos[1] - 8.0, kpos[2] - SALUTE_RANGE, kpos[0] + SALUTE_RANGE, kpos[1] + 8.0, kpos[2] + SALUTE_RANGE);
            self.for_each_in_box_of(&bg, section_class::MOB, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.kind != MobKind::Villager || m.base.removed || m.living.health <= 0.0 || id == killer || m.mob.attack_target.is_some() || m.vil.village != lvil {
                    return;
                }
                let d = horiz((m.base.x, m.base.z), k2);
                if d <= SALUTE_RANGE && m.vil.vox.as_deref().is_some_and(|v| on_duty_guard(&cfg, v)) {
                    crew.push((id, d));
                }
            });
            crew.retain(|c| !self.vox_is_warden(c.0));
            crew.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
            crew.truncate(SALUTE_MAX - 1);
            let Some(vox) = self.vox.as_mut() else { return };
            let rally = &mut vox.rt.rally;
            for id in std::iter::once(killer).chain(crew.iter().map(|c| c.0)) {
                rally.pose.insert(id, now + SALUTE_TICKS);
                rally.saluted += 1;
            }
            rally.salute_at.insert(vid, now + SALUTE_COOLDOWN);
        }
    }
}
