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

impl World {
    /// Walks a VOX mob towards `to` (feet position); true when a path was started. False also when the walk is given up (see `vox_walk_gave_up`).
    pub(in crate::world) fn vox_walk_to(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), speed: f64, safe_fall: i32) -> bool {
        let d2 = (to.0 - e.x).powi(2) + (to.1 - e.y).powi(2) + (to.2 - e.z).powi(2);
        if !self.vox_walk_track(e.id, to, d2) {
            nav.path = None;
            return false;
        }
        if self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)).is_some_and(|w| self.time < w.retry) {
            return false;
        }
        let ok = self.vox_walk_path(e, l, nav, to, d2, speed, safe_fall);
        if !ok {
            let now = self.time;
            if let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) {
                w.retry = now + RETRY;
            }
        }
        ok
    }

    /// The path search of `vox_walk_to`: direct within the follow range, else a step towards the target.
    #[allow(clippy::too_many_arguments)]
    fn vox_walk_path(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), d2: f64, speed: f64, safe_fall: i32) -> bool {
        let lim = (l.follow_range() - 2.0).max(1.0);
        if d2 <= lim * lim {
            return self.nav_move_to(e, l, nav, to.0, to.1, to.2, speed, safe_fall);
        }
        // a step: the best of the target finder's candidates in the half plane towards the target
        let so = (to.0 - e.x, to.1 - e.y, to.2 - e.z);
        let found = self.target_finder_ext(e, l, None, 14, 3, Some(so), |w, x, y, z| {
            let d = (to.0 - (x as f64 + 0.5)).powi(2) + (to.1 - y as f64).powi(2) + (to.2 - (z as f64 + 0.5)).powi(2);
            -(d as f32) - if w.vox_step_cell_ok(x, y, z) { 0.0 } else { NOT_STANDABLE }
        });
        let Some((x, y, z)) = found else { return false };
        self.nav_move_to(e, l, nav, x as f64 + 0.5, y as f64, z as f64 + 0.5, speed, safe_fall)
    }

    /// Whether the villager's current walk was given up (`walk.giveup` ticks without getting closer).
    pub(in crate::world) fn vox_walk_gave_up(&self, id: u64) -> bool {
        self.vox.as_ref().and_then(|v| v.rt.walks.get(&id)).is_some_and(|w| w.gave_up)
    }

    /// Records the progress of a walk; false when it is (or just was) given up.
    fn vox_walk_track(&mut self, id: u64, to: (f64, f64, f64), d2: f64) -> bool {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return true };
        let giveup = vox.cfg.walk_giveup as i64;
        let cell = (floor_d(to.0), floor_d(to.1), floor_d(to.2));
        let fresh = VoxWalk { to: cell, best: d2, since: now, seen: now, retry: 0, gave_up: false };
        let w = vox.rt.walks.entry(id).or_insert_with(|| fresh.clone());
        if w.to != cell || now - w.seen > STALE || now < w.since {
            *w = fresh;
        }
        w.seen = now;
        if d2 + PROGRESS < w.best {
            w.best = d2;
            w.since = now;
        } else if now - w.since >= giveup {
            w.gave_up = true;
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
