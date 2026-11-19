//! VOX balcony (user 2026-11-19: "villager pathing can get confused by a fenced balcony ... can't find their way to work"): the detour of a stuck long walk.
//!
//! A long walk (`walk.rs`) goes in steps towards the target: the standable cell nearest to it, within 14 blocks. In a two-storey house with the front door on the
//! far side, that cell is on a fenced balcony (or at the inner side of the wall): the path to it exists, the walker arrives, and every further step is the same
//! cell. Nothing gets it out (the exit is behind it, the stair is out of the step window), so it stood there until the give-up.
//!
//! When a walk has made no progress for a sixth of `walk.giveup` (stage 1 of the stuck ladder), the walker's cell is a dead end. A breadth-first search over the
//! cells a villager can walk (a step up or down of 1, doors and fence gates open, a fence, a wall and a fence top never walked on: no jumping fences) from its
//! cell finds the reached cell nearest to the target outside the dead ends, and the way to it (through the house, down the stair, out of the real door) becomes
//! the walk's route: a waypoint about every [`LEG`] cells, one path search each. Dead ends stay in the walk (`VoxWalk::dead`): no step is taken to a cell near
//! one, so the walker does not walk back to the balcony. A walker within [`FAR`] blocks of its target is at its last approach and gets no detour. A search that finds nothing closer (a sealed room, a walled target) changes nothing: the walk gives up
//! as before. At most [`MAX_DETOURS`] per walk; a walk that is not stuck never gets here, so its path searches are the old ones.

use super::*;
use crate::pos_hash::PosMap;
use std::collections::VecDeque;

/// Cells the search visits at most.
const CAP: usize = 2500;
/// The search stays this far (blocks, each horizontal axis) from the walker's cell, and 12 vertically.
const REACH: i32 = 40;
/// Cells between two waypoints of the route.
const LEG: usize = 8;
/// A dead end reaches this far horizontally (Chebyshev) and [`DEAD_Y`] vertically.
pub const DEAD_R: i32 = 4;
const DEAD_Y: i32 = 2;
/// Detours of one walk.
const MAX_DETOURS: u8 = 3;
/// A walker nearer than this to its target (blocks) is at its last approach (a crowded doorstep, a cell behind a wall), no dead end of a long walk: no detour.
const FAR: f64 = 8.0;
/// Dead ends one walk remembers.
const MAX_DEAD: usize = 6;
/// A route is dropped after this many ticks (a waypoint that cannot be reached must not hold the walk).
const ROUTE_TICKS: i64 = 900;
/// Failed leg searches in a row that end a route.
const MAX_FAILS: u8 = 5;
/// A waypoint within this horizontal distance and 1.5 vertically is reached.
const REACHED: f64 = 1.5;

/// Tests: the world of the thread runs the old walk (the "before" picture of the balcony screenshots).
#[cfg(test)]
thread_local! {
    pub static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `c` lies in a dead end of the list.
pub fn in_dead(dead: &[(i32, i32, i32)], c: (i32, i32, i32)) -> bool {
    dead.iter().any(|d| (d.0 - c.0).abs() <= DEAD_R && (d.2 - c.2).abs() <= DEAD_R && (d.1 - c.1).abs() <= DEAD_Y)
}

impl World {
    /// A cell a villager of a walk passes through: a fence gate counts as open (its path search does).
    fn vox_detour_pass(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get_block(x, y, z) == 107 || self.vox_cell_pass(x, y, z)
    }

    /// The cell the walker would stand in after a step from `c` to the side `(dx, dz)`: level, up one or down one; None when it cannot.
    fn vox_detour_next(&mut self, c: (i32, i32, i32), dx: i32, dz: i32) -> Option<(i32, i32, i32)> {
        let (nx, nz) = (c.0 + dx, c.2 + dz);
        if !self.chunks.contains_key(&(nx >> 4, nz >> 4)) {
            return None;
        }
        for dy in [0, 1, -1] {
            let ny = c.1 + dy;
            if dy == 1 && !self.vox_cell_pass(c.0, c.1 + 2, c.2) {
                continue;
            }
            // (a step down: the walker goes level first, its head passes over the cell it steps to)
            if dy == -1 && !self.vox_cell_pass(nx, ny + 2, nz) {
                continue;
            }
            // (the feet and the head free, a floor that is no fence under them; a gate is passed, never stood on)
            if self.vox_detour_pass(nx, ny, nz) && self.vox_detour_pass(nx, ny + 1, nz) && !self.vox_cell_pass(nx, ny - 1, nz) && !matches!(self.get_block(nx, ny - 1, nz), 85 | 107 | 113 | 139) {
                return Some((nx, ny, nz));
            }
        }
        None
    }

    /// The route (waypoints, in order) from `start` to the reached cell nearest to `to` that is not in a dead end, if that cell is closer to `to` than `from_d2`
    /// (squared) by more than a block; None otherwise.
    pub(in crate::world) fn vox_detour_route(&mut self, start: (i32, i32, i32), to: (f64, f64, f64), from_d2: f64, dead: &[(i32, i32, i32)]) -> Option<Vec<(i32, i32, i32)>> {
        let mut parent: PosMap<(i32, i32, i32), (i32, i32, i32)> = PosMap::default();
        parent.reserve(CAP);
        parent.insert(start, start);
        let mut queue = VecDeque::new();
        queue.push_back(start);
        let (mut best, mut best_d2) = (None, f64::MAX);
        while let Some(c) = queue.pop_front() {
            if !in_dead(dead, c) {
                let d2 = (to.0 - (f64::from(c.0) + 0.5)).powi(2) + (to.1 - f64::from(c.1)).powi(2) + (to.2 - (f64::from(c.2) + 0.5)).powi(2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = Some(c);
                }
            }
            if parent.len() >= CAP {
                break;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let Some(n) = self.vox_detour_next(c, dx, dz) else { continue };
                if parent.contains_key(&n) || (n.0 - start.0).abs() > REACH || (n.2 - start.2).abs() > REACH || (n.1 - start.1).abs() > 12 {
                    continue;
                }
                parent.insert(n, c);
                queue.push_back(n);
            }
        }
        let goal = best?;
        if best_d2 + 1.0 >= from_d2 || goal == start {
            return None;
        }
        let mut chain = vec![goal];
        let mut c = goal;
        while let Some(&p) = parent.get(&c) {
            if p == c {
                break;
            }
            chain.push(p);
            c = p;
        }
        // (start first, the goal last; the start itself is no waypoint)
        chain.reverse();
        let n = chain.len();
        let mut route: Vec<(i32, i32, i32)> = (LEG..n).step_by(LEG).map(|i| chain[i]).collect();
        if route.last() != Some(&goal) {
            route.push(goal);
        }
        Some(route)
    }

    /// The walker (`id`, feet at `(x, y, z)`) is stuck on its walk (stage 1 or 2 of the ladder): plans the detour once per stage. True when a route was set (the
    /// caller then walks its first leg).
    pub(in crate::world) fn vox_detour_plan(&mut self, e: &EntityBase, to: (f64, f64, f64), d2: f64) -> bool {
        #[cfg(test)]
        if OFF.with(std::cell::Cell::get) {
            return false;
        }
        if d2 <= FAR * FAR {
            return false;
        }
        let now = self.time;
        let Some(w) = self.vox.as_ref().and_then(|v| v.rt.walks.get(&e.id)) else { return false };
        if w.detours >= MAX_DETOURS || !w.route.is_empty() {
            return false;
        }
        let mut dead = w.dead.clone();
        let start = (floor_d(e.x), floor_d(e.shape.min_y + 0.5), floor_d(e.z));
        // (the walker's own cell is a dead end whatever the search finds: the next step is not taken back to it)
        if !in_dead(&dead, start) {
            if dead.len() >= MAX_DEAD {
                dead.remove(0);
            }
            dead.push(start);
        }
        let route = self.vox_detour_route(start, to, d2, &dead);
        let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id)) else { return false };
        w.detours += 1;
        w.dead = dead;
        match route {
            Some(r) => {
                w.route = r;
                w.route_until = now + ROUTE_TICKS;
                w.since = now;
                true
            }
            None => false,
        }
    }

    /// The next waypoint of the walk's route (the ones the walker has reached are dropped); None without a route. The route ends with a fresh progress clock: the
    /// way to the cell nearest the target led away from the target, which the clock would not take for progress.
    pub(in crate::world) fn vox_route_leg(&mut self, e: &EntityBase) -> Option<(i32, i32, i32)> {
        let now = self.time;
        let w = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&e.id))?;
        if w.route.is_empty() {
            return None;
        }
        while let Some(&c) = w.route.first() {
            let near = (e.x - (f64::from(c.0) + 0.5)).abs() <= REACHED && (e.z - (f64::from(c.2) + 0.5)).abs() <= REACHED && (e.shape.min_y - f64::from(c.1)).abs() <= 1.5;
            if !near && now < w.route_until {
                return Some(c);
            }
            w.route.remove(0);
        }
        w.best = f64::MAX;
        w.since = now;
        None
    }

    /// A leg's path search failed: true while the route is kept (the caller backs off and asks again), false when it was dropped after [`MAX_FAILS`] failures in a row.
    pub(in crate::world) fn vox_route_failed(&mut self, id: u64) -> bool {
        let now = self.time;
        let Some(w) = self.vox.as_mut().and_then(|v| v.rt.walks.get_mut(&id)) else { return false };
        w.route_fails += 1;
        if w.route_fails < MAX_FAILS {
            return true;
        }
        w.route.clear();
        w.route_fails = 0;
        w.best = f64::MAX;
        w.since = now;
        false
    }
}
