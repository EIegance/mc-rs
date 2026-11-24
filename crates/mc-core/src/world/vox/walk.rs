//! VOX walks (alpha 3, A3-2a, `docs/decisions/pending/vox-alpha3-audit.md` F2): the one entry every VOX goal walks through.
//!
//! Vanilla's path search only expands nodes within the mob's follow range (16 for a villager) of the target, so `nav_move_to` finds nothing for a bed, a
//! workstation or a bell 17+ blocks away. A target within follow range - 2 is walked to directly; a farther one in steps of the StayIndoors pattern
//! (`target_finder_ext(14, 3, towards)`, here favouring the standable cell closest to the target), one step per finished path. A walk that has not got closer
//! to its target for `walk.giveup` ticks is given up (`vox_walk_gave_up`; the schedule then marks the target unreachable for the day).

use super::super::ai::Navigation;
use super::*;
use crate::vox_ext::VoxWalk;

/// How much closer (squared blocks) a walk must get to count as progress.
const PROGRESS: f64 = 0.5;
/// A walk entry not called for this many ticks is a new walk.
const STALE: i64 = 200;
/// Entries of the table above which the old ones are dropped.
const KEEP: usize = 512;
/// Ticks a failed path search waits before the next.
const RETRY: i64 = 20;
/// The penalty (squared blocks) of a step cell that is not standable.
const NOT_STANDABLE: f32 = 20_000.0;
/// AI-1: the bonus (squared blocks) of a step cell on a road, the penalty of one off the walker's level (a roof, a pit).
const ROAD_BONUS: f32 = 36.0;
const OFF_LEVEL: f32 = 64.0;
/// AI-1: a cell no step is ever at (the empty slots of the failed ring).
const NO_CELL: (i32, i32, i32) = (i32::MIN, 0, 0);
/// AI-1: the reach (blocks) of a sidestep.
const SIDESTEP: i32 = 6;

/// AI-1: the target kinds a villager can give up, each with its own expiry (one blocked plaza spot no longer cancels the meal).
pub mod unreach {
    pub const BED: u8 = 0;
    pub const JOB: u8 = 1;
    pub const MEAL: u8 = 2;
    pub const GATHER: u8 = 3;
    /// A spot of the meeting area (the gather falls back to the heart block).
    pub const SPOT: u8 = 4;
    pub const OTHER: u8 = 5;
    /// A walk to the show at the bell (the event pick is left alone while it is given up).
    pub const EVENT: u8 = 6;
    pub const N: usize = 7;
    /// Ticks a given-up target of a kind is left alone (the first time; the second give-up of the day waits twice as long, from the third on until the dawn).
    pub const RETRY: i64 = 2400;
    /// The wait after the `n`-th earlier give-up of the same kind today.
    pub const fn retry(n: u8) -> i64 {
        match n {
            0 => RETRY,
            1 => 2 * RETRY,
            _ => 24_000,
        }
    }
    pub const fn bit(kind: u8) -> u8 {
        1 << kind
    }
}

/// AI-1: the stuck ladder from the ticks without progress (`giveup` = `walk.giveup`): 0 walking, 1 a sidestep to the one side, 2 the other side; the give-up
/// follows at `giveup` itself.
pub fn stage_of(idle: i64, giveup: i64) -> u8 {
    if idle < giveup / 6 {
        0
    } else if idle < giveup * 5 / 12 {
        1
    } else {
        2
    }
}

/// New path searches a village may start per tick (A4-5).
const PATH_BUDGET: u8 = 2;
/// Ticks a refused walker stays in the queue without asking again.
const QUEUE_STALE: i64 = 10;
/// VOX-LIFE F10: failed path searches in a row after which a walk gives its target up; how long (ticks) a given-up target stays unreachable for the other walkers;
/// the distance (blocks) within which a walker at its path end waits instead of searching again, and how long (ticks) it waits before it gives the target up.
const FAILS_GIVEUP: u8 = 4;
const BAD_TTL: i64 = 400;
const NEAR: f64 = 2.0;
const NEAR_GIVEUP: i64 = 200;
/// VOX-LIFE F10: the stuck back-off applies within this many blocks of the target only (farther, a stuck walker takes the detour of `detour.rs`, which needs its searches).
const STUCK_NEAR: f64 = 8.0;
/// Review R5: a target another walker gave up is given up at once only by a walker that starts within this many blocks of where that one gave up (the same blob).
const BAD_NEAR: f64 = 4.0;

/// The path budget of one village: the tick, the searches granted in it and the refused walkers (entity id, tick of the last ask) in the order of the first refusal.
#[derive(Clone, Debug, Default)]
pub struct VillageBudget {
    tick: i64,
    used: u8,
    queue: Vec<(u64, i64)>,
}

/// `VillageBudget` per VOX village id (runtime only).
#[derive(Clone, Debug, Default)]
pub struct PathBudgets {
    by_village: std::collections::HashMap<i32, VillageBudget>,
    /// AI-1: the path searches the VOX walks started (a counter for the benches and tests).
    pub searches: u64,
    /// VOX-LIFE F10: the target cells a walk gave up after failed searches, with the world time until which a new walk to them gives up at once and where (x, z) the walker
    /// that gave up stood (review R5: whether a cell can be reached depends on where the walk starts).
    bad: std::collections::HashMap<(i32, i32, i32), (i64, f64, f64)>,
}

impl PathBudgets {
    fn mark_bad(&mut self, cell: (i32, i32, i32), now: i64, at: (f64, f64)) {
        if self.bad.len() > 256 {
            self.bad.retain(|_, b| b.0 > now);
        }
        self.bad.insert(cell, (now + BAD_TTL, at.0, at.1));
    }
}

impl World {
    /// Walks a VOX mob towards `to` (feet position); true when a path was started or is kept running. False also when the walk is given up (see `vox_walk_gave_up`).
    ///
    /// AI-1: a path is kept until it ends (a caller's 40-tick timer is a progress check, not a search): a walker that moved at least a block since the last check
    /// keeps walking its path. A walker that did not move is stuck, and the ladder of `stage_of` steers its next search: a sidestep, the other side, the give-up.
    pub(in crate::world) fn vox_walk_to(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), speed: f64, safe_fall: i32) -> bool {
        let speed = self.vox_hurry(e.x, e.z, speed);
        let d2 = (to.0 - e.x).powi(2) + (to.1 - e.y).powi(2) + (to.2 - e.z).powi(2);
        if !self.vox_walk_track(e, to, d2) {
            nav.path = None;
            return false;
        }
        // AI-5 (M6, `stand.rs`): a walker giving way waits on its side cell (its walk's progress clock runs on: a wait is no progress)
        if self.vox_walk_yielding(e.id) {
            return true;
        }
        if self.vox_walk_keep(e, nav, speed) {
            return true;
        }
        if self.vox_crowd_stuck(e, l, nav, speed, safe_fall) {
            return true;
        }
        if self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)).is_some_and(|w| self.time < w.retry) {
            return false;
        }
        // VOX-LIFE F10: a target another walker found unreachable a moment ago, and a walker waiting at the end of a path that stopped short of its cell, search no more
        if let Some(r) = self.vox_walk_backoff(e, nav, to, d2) {
            return r;
        }
        if !self.vox_walk_grant(e.id, e.x, e.z) {
            return false;
        }
        let ok = self.vox_walk_path(e, l, nav, to, d2, speed, safe_fall);
        let now = self.time;
        let cell = (floor_d(to.0), floor_d(to.1), floor_d(to.2));
        if let Some(vox) = self.vox.as_mut() {
            if let Some(w) = vox.rt.walks.get_mut(&e.id) {
                w.has_path = ok;
                w.at = (e.x, e.z);
                w.searched = now;
                if d2 > NEAR * NEAR {
                    w.near_since = 0;
                }
                if ok {
                    w.fails = 0;
                    // (a search that starts with the walker at its path end, within 8 blocks of the target and no closer than 20 ticks ago finds the same end again: the next waits longer, 20, 40, 80, 160)
                    if now - w.since >= RETRY && d2 <= STUCK_NEAR * STUCK_NEAR {
                        w.stuck = w.stuck.saturating_add(1);
                        w.retry = now + (RETRY << (w.stuck - 1).min(3));
                    }
                } else {
                    // (the wait doubles with every failed search in a row: 20, 40, 80, 160 ticks; the 4th failure gives the target up)
                    w.fails = w.fails.saturating_add(1);
                    w.retry = now + (RETRY << (w.fails - 1).min(3));
                    if w.fails >= FAILS_GIVEUP {
                        w.gave_up = true;
                        vox.rt.path_budget.mark_bad(cell, now, (e.x, e.z));
                    }
                }
            }
        }
        ok
    }

    /// VOX-LIFE F10: `Some(answer)` when this call must not start a search. (1) A fresh walk to a cell that a walker of the village gave up on within `BAD_TTL` ticks is given
    /// up at once (the others of a blob do not each learn it again) - review R5: only by a walker within `BAD_NEAR` blocks of where that one gave up, and never while an
    /// alarm rings there (the refuge, the muster and the alert walks of a siege are each walker's own). (2) A walker at the end of its path, within `NEAR` blocks of the
    /// target but not on it, that searched less than `RETRY` ticks ago waits (the cell is taken, or the way ends short of it); after `NEAR_GIVEUP` ticks of that the target
    /// is given up, the caller takes another seat (`vox_walk_reseat`), and the cell is remembered as in (1).
    fn vox_walk_backoff(&mut self, e: &EntityBase, nav: &Navigation, to: (f64, f64, f64), d2: f64) -> Option<bool> {
        let now = self.time;
        let cell = (floor_d(to.0), floor_d(to.1), floor_d(to.2));
        let fresh = self.vox.as_ref()?.rt.walks.get(&e.id).is_some_and(|w| !w.has_path && w.searched == 0);
        let shared = fresh
            && self.vox.as_ref()?.rt.path_budget.bad.get(&cell).is_some_and(|&(until, bx, bz)| until > now && (e.x - bx).powi(2) + (e.z - bz).powi(2) <= BAD_NEAR * BAD_NEAR)
            && !self.vox_alarm_at(e.x, e.z);
        let vox = self.vox.as_mut()?;
        let w = vox.rt.walks.get_mut(&e.id)?;
        if shared {
            w.gave_up = true;
            return Some(false);
        }
        if w.has_path && nav.is_done() && d2 <= NEAR * NEAR && now - w.searched < RETRY {
            if w.near_since == 0 {
                w.near_since = now;
            }
            if now - w.near_since > NEAR_GIVEUP {
                w.gave_up = true;
                vox.rt.path_budget.mark_bad(cell, now, (e.x, e.z));
                return Some(false);
            }
            return Some(true);
        }
        None
    }

    /// AI-3: the villager's last walk went to `goto` and was seen a moment ago with a path running (a goal that replaced the walking one keeps it).
    pub(in crate::world) fn vox_walk_continues(&self, id: u64, goto: (i32, i32, i32)) -> bool {
        self.vox.as_ref().and_then(|v| v.rt.walks.get(&id)).is_some_and(|w| w.has_path && w.to == goto && self.time - w.seen <= 4)
    }

    /// AI-5 (M6): the walker gives way (`yield_until`): true while it waits; when the wait is over the walk searches a new path.
    fn vox_walk_yielding(&mut self, id: u64) -> bool {
        let now = self.time;
        let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&id)) else { return false };
        if w.yield_until == 0 {
            return false;
        }
        if now < w.yield_until {
            return true;
        }
        w.yield_until = 0;
        w.has_path = false;
        false
    }

    /// AI-5 (M6): the ticks the villager's current walk has gone without getting closer (0 without a walk).
    pub(in crate::world) fn vox_walk_idle(&self, id: u64) -> i64 {
        self.vox.as_ref().and_then(|v| v.rt.walks.get(&id)).map_or(0, |w| self.time - w.since)
    }

    /// AI-5 (M6): giving way, on the progress beat of a walk whose path runs but that has not moved a block since the last beat, with a villager in contact
    /// ahead (`stand.rs` `vox_blocker`). Against a walker the lower uuid hash goes on (its path is kept; past the first stage of the ladder the ladder of
    /// `stage_of` takes over), the higher steps off the line and waits. A standing villager running the VOX goal is nudged once (it steps aside on its own
    /// tick) while the walker keeps its path; one that did not move for the nudge, or that does not read nudges, is stepped around. True when handled.
    fn vox_crowd_stuck(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, speed: f64, safe_fall: i32) -> bool {
        use super::stand::{STEP_TICKS, YIELD_BASE, YIELD_SPREAD};
        let now = self.time;
        let giveup = self.vox.as_ref().map_or(600, |v| i64::from(v.cfg.walk_giveup));
        let Some(w) = self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)) else { return false };
        if !w.has_path || nav.is_done() || (e.x - w.at.0).powi(2) + (e.z - w.at.1).powi(2) >= 1.0 {
            return false;
        }
        let (idle, nudged) = (now - w.since, w.nudged);
        let Some(o) = self.vox_blocker(e, nav) else { return false };
        let me = super::stand::rank_of(e);
        let mut hold = |w: &mut World, nudged: u64| {
            if let Some(wk) = w.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
                wk.at = (e.x, e.z);
                wk.nudged = nudged;
            }
            nav.speed = speed;
            true
        };
        let wait = if o.moving_aside {
            // (it is making way already)
            return hold(self, 0);
        } else if o.walking && o.vox {
            if me < o.hash {
                if stage_of(idle, giveup) > 0 {
                    return false;
                }
                return hold(self, 0);
            }
            YIELD_BASE + (me % YIELD_SPREAD) as i64
        } else if o.vox && !o.walking && nudged != o.id {
            self.vox_nudge(o.id, (e.x, e.z));
            return hold(self, o.id);
        } else {
            // (it did not move for the nudge, or it does not read one: around it)
            0
        };
        let Some(cell) = self.vox_aside_cell(e, (o.x, o.z)) else { return false };
        if !self.nav_move_to(e, l, nav, f64::from(cell.0) + 0.5, f64::from(cell.1), f64::from(cell.2) + 0.5, speed, safe_fall) {
            return false;
        }
        if let Some(wk) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
            wk.yield_until = now + STEP_TICKS + wait;
            wk.at = (e.x, e.z);
            wk.nudged = 0;
        }
        true
    }

    /// AI-1: the walk's path is still running and the walker has moved: nothing to search.
    fn vox_walk_keep(&mut self, e: &EntityBase, nav: &mut Navigation, speed: f64) -> bool {
        let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) else { return false };
        if !w.has_path || nav.is_done() {
            return false;
        }
        if (e.x - w.at.0).powi(2) + (e.z - w.at.1).powi(2) < 1.0 {
            return false;
        }
        w.at = (e.x, e.z);
        nav.speed = speed;
        true
    }

    /// The path search of `vox_walk_to`: direct within the follow range, else a step towards the target. A stuck walker (`stage` 1 and 2) alternates a
    /// sidestep (6 blocks, to the one side, then the other) with the plain search.
    #[allow(clippy::too_many_arguments)]
    fn vox_walk_path(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), d2: f64, speed: f64, safe_fall: i32) -> bool {
        let now = self.time;
        let giveup = self.vox.as_ref().map_or(600, |v| i64::from(v.cfg.walk_giveup));
        let (stage, sidestepped, failed) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)).map_or((0, false, [NO_CELL; 4]), |w| {
            let r = (stage_of(now - w.since, giveup), w.sidestepped, w.failed);
            w.sidestepped = false;
            r
        });
        if let Some(v) = self.vox.as_mut() {
            v.rt.path_budget.searches += 1;
        }
        let so = (to.0 - e.x, to.1 - e.y, to.2 - e.z);
        // balcony: a walker stuck in a dead end (the nearest cell to the target that its steps found) is led to the real way out: the route of `detour.rs`
        if stage > 0 {
            self.vox_detour_plan(e, to, d2);
        }
        if let Some(c) = self.vox_route_leg(e) {
            let ok = self.nav_move_to(e, l, nav, f64::from(c.0) + 0.5, f64::from(c.1), f64::from(c.2) + 0.5, speed, safe_fall);
            if ok {
                if let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
                    w.route_fails = 0;
                }
                return true;
            }
            // (a search that finds nothing (the walker is in the air, a door is busy) is tried again after the back-off; a leg that keeps failing ends the route)
            if self.vox_route_failed(e.id) {
                return false;
            }
        }
        let dead = self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)).map(|w| w.dead.clone()).unwrap_or_default();
        if stage > 0 && !sidestepped {
            // (stage 1: the side the uuid says, stage 2: the other one; the half plane towards the target turned by a quarter)
            let key = super::rules::vox_key(e);
            let s = if (key.0 ^ key.1) & 1 == 0 { 1.0 } else { -1.0 } * if stage == 1 { 1.0 } else { -1.0 };
            let turned = (-s * so.2, so.1, s * so.0);
            let found = self.target_finder_ext(e, l, None, SIDESTEP, 3, Some(turned), |w, x, y, z| Self::vox_step_score(w, to, e.y, x, y, z, &failed, &dead));
            if let Some((x, y, z)) = found {
                if self.nav_move_to(e, l, nav, x as f64 + 0.5, y as f64, z as f64 + 0.5, speed, safe_fall) {
                    if let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
                        w.sidestepped = true;
                    }
                    return true;
                }
            }
        }
        let lim = (l.follow_range() - 2.0).max(1.0);
        if d2 <= lim * lim {
            return self.nav_move_to(e, l, nav, to.0, to.1, to.2, speed, safe_fall);
        }
        // a step: the best of the target finder's candidates in the half plane towards the target
        let found = self.target_finder_ext(e, l, None, 14, 3, Some(so), |w, x, y, z| Self::vox_step_score(w, to, e.y, x, y, z, &failed, &dead));
        let Some(cell) = found else { return false };
        let ok = self.nav_move_to(e, l, nav, cell.0 as f64 + 0.5, cell.1 as f64, cell.2 as f64 + 0.5, speed, safe_fall);
        // (a path that ends more than 3 blocks short of its cell is a dead end: the same cell is not picked again)
        let short = !ok || nav.path.as_ref().is_some_and(|p| {
            p.length > 0 && {
                let n = p.nodes[p.length as usize - 1];
                (n.0 - cell.0).abs() + (n.2 - cell.2).abs() > 3
            }
        });
        if short {
            if let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
                w.failed[w.failed_n as usize % 4] = cell;
                w.failed_n = w.failed_n.wrapping_add(1);
            }
        }
        ok
    }

    /// AI-1: the score of a step cell towards `to` (the best wins): closer to the target, on a road (gravel, cobble, planks, stone brick below), on the walker's
    /// level, not a cell a path already failed to reach, standable.
    #[allow(clippy::too_many_arguments)]
    fn vox_step_score(w: &mut World, to: (f64, f64, f64), feet_y: f64, x: i32, y: i32, z: i32, failed: &[(i32, i32, i32); 4], dead: &[(i32, i32, i32)]) -> f32 {
        let d = (to.0 - (x as f64 + 0.5)).powi(2) + (to.1 - y as f64).powi(2) + (to.2 - (z as f64 + 0.5)).powi(2);
        let road = matches!(w.vox_block(x, y - 1, z), 13 | 4 | 5 | 98);
        let level = (y - floor_d(feet_y)).abs() <= 1;
        -(d as f32) + if road { ROAD_BONUS } else { 0.0 } - if level { 0.0 } else { OFF_LEVEL } - if failed.contains(&(x, y, z)) || super::detour::in_dead(dead, (x, y, z)) { NOT_STANDABLE } else { 0.0 }
            - if w.vox_step_cell_ok(x, y, z) { 0.0 } else { NOT_STANDABLE }
    }

    /// AI-1: the walk speed with the hurry rules: running on the alarm of the village, a quicker walk in the rain (a pace of 0.7 or more is already hurried).
    fn vox_hurry(&self, x: f64, z: f64, base: f64) -> f64 {
        if self.vox.is_none() {
            return base;
        }
        if base >= 0.7 {
            return base;
        }
        super::rules::hurry(base, self.vox_alarm_at(x, z), self.is_raining())
    }

    /// AI-1 / AI-4 (M5): an alarm rings in the village (radius + 16) the position is in; an alarm elsewhere in the world does not count.
    pub(in crate::world) fn vox_alarm_at(&self, x: f64, z: f64) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        !vox.rt.alarm.is_empty()
            && vox.villages.iter().any(|r| {
                let lim = f64::from(r.radius.max(16) + 16);
                (x - f64::from(r.center.0)).powi(2) + (z - f64::from(r.center.2)).powi(2) <= lim * lim && crate::vox_ext::events::alarm_active(vox.rt.alarm.get(&r.id).copied(), self.time)
            })
    }

    /// AI-1: the villager gave up a target of `kind` (`unreach::*`): it is not picked again for `unreach::RETRY` ticks (the dawn evaluation clears it too).
    pub(in crate::world) fn vox_unreach_set(&mut self, id: u64, kind: u8) {
        let now = self.time;
        if let Some(v) = self.vox.as_mut() {
            // (P2-9: the entries of villagers that are gone, or whose waits ran out a day ago, are dropped; this runs at a give-up only, which is rare)
            v.rt.unreach.retain(|_, u| u.iter().any(|&t| t + 24_000 > now));
            let rt = &mut v.rt;
            rt.unreach_n.retain(|id, _| rt.unreach.contains_key(id));
            // (P2-6: a sealed bed is not tried every 2 minutes all night: 2400, then 4800, then until the dawn)
            let n = rt.unreach_n.entry(id).or_default();
            let until = now + unreach::retry(n[kind as usize]);
            n[kind as usize] = n[kind as usize].saturating_add(1);
            rt.unreach.entry(id).or_insert([0; unreach::N])[kind as usize] = until;
        }
    }

    /// AI-1: the kinds the villager has given up and not yet retried, as a bit mask (`unreach::bit`).
    pub(in crate::world) fn vox_unreach_mask(&self, id: u64) -> u8 {
        let Some(u) = self.vox.as_ref().and_then(|v| v.rt.unreach.get(&id)) else { return 0 };
        (0..unreach::N).filter(|&k| u[k] > self.time).fold(0, |m, k| m | 1 << k)
    }

    /// AI-1: forgets what the villager gave up (the dawn).
    pub(in crate::world) fn vox_unreach_clear(&mut self, id: u64) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.unreach.remove(&id);
            v.rt.unreach_n.remove(&id);
        }
    }

    /// The path budget (A4-5): at most `PATH_BUDGET` new searches per village per tick, in the order the walkers were first refused (a refused walker keeps
    /// walking its old path or waits, and asks again next tick; the wait is no lack of progress for the give-up). A walker outside every village is not limited.
    pub(in crate::world) fn vox_walk_grant(&mut self, id: u64, x: f64, z: f64) -> bool {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return true };
        let Some(vid) = vox.villages.iter().find(|r| {
            let lim = f64::from(r.radius.max(16) + 16);
            (x - f64::from(r.center.0)).powi(2) + (z - f64::from(r.center.2)).powi(2) <= lim * lim
        }).map(|r| r.id) else {
            return true;
        };
        let b = vox.rt.path_budget.by_village.entry(vid).or_default();
        if b.tick != now {
            b.tick = now;
            b.used = 0;
            b.queue.retain(|q| now - q.1 <= QUEUE_STALE);
        }
        let pos = b.queue.iter().position(|q| q.0 == id);
        if pos.unwrap_or(b.queue.len()) + usize::from(b.used) < usize::from(PATH_BUDGET) {
            b.used += 1;
            if let Some(p) = pos {
                b.queue.remove(p);
            }
            return true;
        }
        match pos {
            Some(p) => b.queue[p].1 = now,
            None => b.queue.push((id, now)),
        }
        if let Some(w) = vox.rt.walks.get_mut(&id) {
            w.since = now;
        }
        false
    }

    /// Whether the villager's current walk was given up (`walk.giveup` ticks without getting closer).
    pub(in crate::world) fn vox_walk_gave_up(&self, id: u64) -> bool {
        self.vox.as_ref().and_then(|v| v.rt.walks.get(&id)).is_some_and(|w| w.gave_up)
    }

    /// Review R6: a walk given up that came within `STUCK_NEAR` blocks of its seat (another villager stands on it, the way ends short of it) costs that seat only: the
    /// villager takes another seat of the same place (`place_shuffle`, the nearest free one). `Some(cell)`: the new seat, the caller walks there (a new walk); `None` (never
    /// near, no seat held, nothing else free): the caller gives the target up as before.
    pub(in crate::world) fn vox_walk_reseat(&mut self, e: &EntityBase) -> Option<super::places::PCell> {
        let near = self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)).is_some_and(|w| w.gave_up && w.best <= STUCK_NEAR * STUCK_NEAR);
        if !near {
            return None;
        }
        self.place_shuffle(e)
    }

    /// Records the progress of a walk; false when it is (or just was) given up.
    fn vox_walk_track(&mut self, e: &EntityBase, to: (f64, f64, f64), d2: f64) -> bool {
        let (id, now) = (e.id, self.time);
        let Some(vox) = self.vox.as_mut() else { return true };
        let giveup = vox.cfg.walk_giveup as i64;
        let cell = (floor_d(to.0), floor_d(to.1), floor_d(to.2));
        let fresh = VoxWalk { to: cell, best: d2, since: now, seen: now, failed: [NO_CELL; 4], ..Default::default() };
        let w = vox.rt.walks.entry(id).or_insert_with(|| fresh.clone());
        if w.to != cell || now - w.seen > STALE || now < w.since {
            *w = fresh;
        }
        w.seen = now;
        // (balcony: a walker on the detour route walks away from the target on purpose; the route expires on its own)
        if !w.route.is_empty() && now < w.route_until {
            w.since = now;
        } else if d2 + PROGRESS < w.best {
            w.best = d2;
            w.since = now;
            w.stuck = 0;
        } else if now - w.since >= giveup {
            w.gave_up = true;
            // (F10: the others walking to the same cell are not left to find that out one by one)
            vox.rt.path_budget.mark_bad(cell, now, (e.x, e.z));
        }
        let ok = !w.gave_up;
        // (at most once per tick: with more than KEEP walkers a prune per call would be quadratic)
        if vox.rt.walks.len() > KEEP && vox.rt.walks_pruned != now {
            vox.rt.walks_pruned = now;
            vox.rt.walks.retain(|_, w| now - w.seen <= STALE);
        }
        ok
    }

    /// A cell a villager can stand in: a solid block below, air at the feet and the head.
    pub(in crate::world) fn vox_step_cell_ok(&mut self, x: i32, y: i32, z: i32) -> bool {
        let (below, feet, head) = (self.vox_block(x, y - 1, z), self.vox_block(x, y, z), self.vox_block(x, y + 1, z));
        // (plants, flowers and snow layers are passable: a grassy village's cells are not all "blocked"; a cobweb, fire and a portal are not)
        let free = |id: i32| id == 0 || (super::scan::passable(id) && !matches!(id, 30 | 51 | 90));
        below > 0 && crate::block::by_id(below).is_some_and(|b| b.is_solid) && free(feet) && free(head)
    }
}
