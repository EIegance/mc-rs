//! VOX AI-5 (M6 of `U:/mcwt/reports/vox-ai-fable.md`, finding F8): stand cells and giving way.
//!
//! **Stand cells.** Villagers sent to the same place (the bell at a gathering or a meal, a station, a door, a spot of the meeting area) each claim a cell of
//! their own near it instead of all walking onto the first side of the block: beside a block the free side nearest the walker, then a free diagonal, then a
//! cell two blocks out (`vox_stand_beside`); around a bell a ring 2..=4 blocks out, the cells with an even x + z first so nobody stands shoulder to shoulder
//! (`vox_stand_ring`). A claim is made when the goal starts (`vox_goto`), refreshed by the running goal every 20 ticks, released when the goal stops; one not
//! refreshed for `STAND_TTL` ticks is free (a villager that died or was unloaded).
//!
//! **Giving way.** Checked on the 40-tick progress beat of a walk (`walk.rs` `vox_walk_to`), so there is no per-tick query: a walker whose path runs but that
//! has not moved a block since the last beat, with a villager in contact ahead of it (`CONTACT`), is in a crowd. Against another walker the uuid hashes decide
//! once and for all: the lower goes on, the higher steps off the line between them and waits `YIELD_BASE + hash % YIELD_SPREAD` ticks. A villager standing
//! (its VOX goal at its place) is nudged: on its own next tick it steps aside, waits `ASIDE_TICKS` and steps back (`vox_crowd_tick`). A stander that does not
//! move (not a VOX goal, asleep, seated, a guard at its post) is stepped around. The roles never swap, so two villagers cannot push each other to and fro.
//!
//! Cost: one map lookup per goal start (a held claim), a short sorted candidate list when a claim is new, a `vox_villagers_near` of 1.25 blocks per stuck
//! walker per beat. Runtime only, never saved.

use super::super::ai::Navigation;
use super::rules;
use super::*;
use crate::vox_ext::beats as b;
use std::collections::HashMap;

/// Ticks a claim lives without a refresh.
pub const STAND_TTL: i64 = 100;
/// Entries of the claim table above which the stale ones are dropped (at most once per tick).
const KEEP: usize = 512;
/// The ring around a bell: from `RING_MIN` to `RING_MAX` blocks out (Chebyshev), at most `RING_MAX2` squared blocks from the bell block (every cell then lies
/// within the gathering's reach of 5 blocks, `schedule.rs` `vox_goal_tick`).
pub const RING_MIN: i32 = 2;
pub const RING_MAX: i32 = 4;
pub const RING_MAX2: i32 = 20;
/// The extra cost (blocks) of a ring further out, and of a cell whose x + z is odd (taken after the even cells).
const RING_COST: f64 = 3.0;
const ODD_COST: f64 = 6.0;
/// A villager this close (blocks, horizontally; 1 vertically) ahead of a walker is in its way.
pub const CONTACT: f64 = 1.25;
/// A villager whose VOX walk was asked for this few ticks ago is walking (the walks are checked every 40 ticks).
const WALK_SEEN: i64 = 41;
/// Ticks a nudge waits for the stander's tick.
const NUDGE_TTL: i64 = 20;
/// A nudged stander stays aside this many ticks after the nudge before it steps back; the whole step aside ends after `ASIDE_MAX` ticks at the latest.
pub const ASIDE_TICKS: i64 = 40;
const ASIDE_MAX: i64 = 120;
/// The walk speed of a step aside.
const ASIDE_SPEED: f64 = 0.55;
/// A walker that steps off the line: ticks for the step, then the wait of a yielding walker (`YIELD_BASE + hash % YIELD_SPREAD`).
pub const STEP_TICKS: i64 = 15;
pub const YIELD_BASE: i64 = 15;
pub const YIELD_SPREAD: u64 = 15;

/// A nudged villager's step aside: the wait ends at `until`, the whole step at `end`; where it stood; whether it is walking back.
#[derive(Clone, Copy, Debug)]
pub struct Aside {
    pub until: i64,
    pub end: i64,
    pub back: (f64, f64, f64),
    pub returning: bool,
}

/// A block cell (x, y, z).
pub type Cell = (i32, i32, i32);

/// The claims and the giving way (runtime only).
#[derive(Clone, Debug, Default)]
pub struct StandRt {
    /// cell -> (villager entity id, world time of the last refresh).
    pub cells: HashMap<Cell, (u64, i64)>,
    /// villager -> (the target its claim is for, the claimed cell).
    pub of: HashMap<u64, (Cell, Cell)>,
    /// stander -> (world time of the nudge, where the walker stood (x, z)).
    pub nudge: HashMap<u64, (i64, (f64, f64))>,
    /// The standers stepping aside.
    pub aside: HashMap<u64, Aside>,
    /// The heart floor of a bell (`vox_bell_floor`), by bell cell, with the day it was found on.
    pub floors: HashMap<Cell, (Cell, i64)>,
    pruned: i64,
}

/// The villager in a walker's way (`World::vox_blocker`).
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Blocker {
    pub id: u64,
    pub x: f64,
    pub z: f64,
    pub hash: u64,
    /// It follows a path of its own.
    pub walking: bool,
    /// It runs the VOX schedule goal (it reads a nudge).
    pub vox: bool,
    /// It is already making way (a step aside, a yield).
    pub moving_aside: bool,
}

/// The rank of a villager in giving way (the same hash as its beats and friends).
pub fn rank_of(e: &EntityBase) -> u64 {
    b::uuid_hash(rules::vox_key(e))
}

/// The candidate offsets around a bell, cheapest first for a walker at `(x, z)`: (cost, dx, dz).
pub fn ring_order(c: (i32, i32, i32), x: f64, z: f64) -> Vec<(f64, i32, i32)> {
    let mut out = Vec::with_capacity(64);
    for dx in -RING_MAX..=RING_MAX {
        for dz in -RING_MAX..=RING_MAX {
            let r = dx.abs().max(dz.abs());
            if r < RING_MIN || dx * dx + dz * dz > RING_MAX2 {
                continue;
            }
            let d = ((f64::from(c.0 + dx) + 0.5 - x).powi(2) + (f64::from(c.2 + dz) + 0.5 - z).powi(2)).sqrt();
            let odd = (dx + dz) & 1 != 0;
            out.push((d + RING_COST * f64::from(r - RING_MIN) + if odd { ODD_COST } else { 0.0 }, dx, dz));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    out
}

/// The candidate offsets beside a block, in tiers: the four sides, the four diagonals, the ring two blocks out; nearest to `(x, z)` first in each tier.
pub fn beside_order(p: (i32, i32, i32), x: f64, z: f64) -> Vec<(i32, i32)> {
    let mut out: Vec<(u8, f64, i32, i32)> = Vec::with_capacity(24);
    for dx in -2..=2i32 {
        for dz in -2..=2i32 {
            let r = dx.abs().max(dz.abs());
            if r == 0 {
                continue;
            }
            let tier = if r == 2 { 2 } else if dx != 0 && dz != 0 { 1 } else { 0 };
            let d = (f64::from(p.0 + dx) + 0.5 - x).powi(2) + (f64::from(p.2 + dz) + 0.5 - z).powi(2);
            out.push((tier, d, dx, dz));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    out.into_iter().map(|(_, _, dx, dz)| (dx, dz)).collect()
}

impl World {
    /// Whether `cell` is free for villager `id`: nobody's, its own, or a claim gone stale.
    pub(in crate::world) fn vox_stand_free(&self, id: u64, cell: (i32, i32, i32)) -> bool {
        let Some(v) = self.vox.as_ref() else { return true };
        v.rt.stand.cells.get(&cell).is_none_or(|&(o, t)| o == id || self.time - t > STAND_TTL)
    }

    /// The cell villager `id` holds, if any.
    pub(in crate::world) fn vox_stand_of(&self, id: u64) -> Option<(i32, i32, i32)> {
        let s = &self.vox.as_ref()?.rt.stand;
        let (_, c) = *s.of.get(&id)?;
        s.cells.get(&c).filter(|o| o.0 == id).map(|_| c)
    }

    /// Villager `id` claims `cell` for `target` (its earlier claim is let go).
    fn stand_take(&mut self, id: u64, target: (i32, i32, i32), cell: (i32, i32, i32)) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.stand;
        if let Some(&(_, old)) = s.of.get(&id) {
            if old != cell && s.cells.get(&old).is_some_and(|o| o.0 == id) {
                s.cells.remove(&old);
            }
        }
        s.cells.insert(cell, (id, now));
        s.of.insert(id, (target, cell));
        if (s.cells.len() > KEEP || s.of.len() > KEEP) && s.pruned != now {
            s.pruned = now;
            s.cells.retain(|_, c| now - c.1 <= STAND_TTL);
            let cells = &s.cells;
            s.of.retain(|id, c| cells.get(&c.1).is_some_and(|o| o.0 == *id));
        }
    }

    /// The claim villager `id` holds for `target`, refreshed; `None` when it has none, another villager took it after it went stale, or the cell is no
    /// longer standable (a block was put there).
    fn stand_held(&mut self, id: u64, target: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let now = self.time;
        let (t, c) = *self.vox.as_ref()?.rt.stand.of.get(&id)?;
        if t != target || !self.vox_stand_free(id, c) || !self.vox_step_cell_ok(c.0, c.1, c.2) {
            return None;
        }
        self.vox.as_mut()?.rt.stand.cells.insert(c, (id, now));
        Some(c)
    }

    /// Keeps the villager's claim alive (the running goal, every 20 ticks).
    pub(in crate::world) fn vox_stand_refresh(&mut self, id: u64) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.stand;
        if let Some(&(_, c)) = s.of.get(&id) {
            if let Some(o) = s.cells.get_mut(&c) {
                if o.0 == id {
                    o.1 = now;
                }
            }
        }
    }

    /// Lets go of the villager's claim and ends its step aside (the goal stopped).
    pub(in crate::world) fn vox_stand_release(&mut self, id: u64) {
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.stand;
        if let Some((_, c)) = s.of.remove(&id) {
            if s.cells.get(&c).is_some_and(|o| o.0 == id) {
                s.cells.remove(&c);
            }
        }
        s.aside.remove(&id);
        s.nudge.remove(&id);
    }

    /// Claims exactly `cell` for its own target when it is free (a spot of the meeting area: the plaza picked it).
    pub(in crate::world) fn vox_stand_cell(&mut self, id: u64, cell: (i32, i32, i32)) -> bool {
        if !self.vox_stand_free(id, cell) {
            return false;
        }
        self.stand_take(id, cell, cell);
        true
    }

    /// The cell a villager walks to for a block it stands beside (a station, a beat's place): the claim it holds, else the first free standable cell of
    /// `beside_order`; with every one taken the plain `vox_approach` (unclaimed, the old behaviour).
    pub(in crate::world) fn vox_stand_beside(&mut self, e: &EntityBase, p: (i32, i32, i32)) -> (i32, i32, i32) {
        if let Some(c) = self.stand_held(e.id, p) {
            return c;
        }
        for (dx, dz) in beside_order(p, e.x, e.z) {
            for dy in [0, -1, 1] {
                let c = (p.0 + dx, p.1 + dy, p.2 + dz);
                if !self.vox_step_cell_ok(c.0, c.1, c.2) {
                    continue;
                }
                if self.vox_stand_free(e.id, c) {
                    self.stand_take(e.id, p, c);
                    return c;
                }
                // (taken: the cells above and below that column are not standable beside it)
                break;
            }
        }
        self.vox_approach(p)
    }

    /// The cell a villager walks to at a gathering or a meal: the claim it holds, else the cheapest free cell of the ring around `c` (`ring_order`); with the
    /// ring full, `c` itself (the old walk to the bell).
    pub(in crate::world) fn vox_stand_ring(&mut self, e: &EntityBase, c: (i32, i32, i32)) -> (i32, i32, i32) {
        if let Some(h) = self.stand_held(e.id, c) {
            return h;
        }
        if let Some(r) = self.stand_ring_pick(e, c, None) {
            return r;
        }
        // (VOX-BELL-SPREAD, audit F2: the ring is full: the nearest free cell a little further out, never the bell block itself)
        self.stand_far_pick(e, c).unwrap_or(c)
    }

    /// A free standable cell 5..=8 blocks from `c` (the ring is full), the cheapest for the walker; claimed.
    fn stand_far_pick(&mut self, e: &EntityBase, c: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let mut cand: Vec<(f64, i32, i32)> = Vec::new();
        for dx in -8..=8i32 {
            for dz in -8..=8i32 {
                let r = dx.abs().max(dz.abs());
                if r <= RING_MAX || (dx + dz) & 1 != 0 || dx * dx + dz * dz > 64 {
                    continue;
                }
                let d = ((f64::from(c.0 + dx) + 0.5 - e.x).powi(2) + (f64::from(c.2 + dz) + 0.5 - e.z).powi(2)).sqrt();
                cand.push((d, dx, dz));
            }
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (_, dx, dz) in cand {
            for dy in [0, -1, 1] {
                let cell = (c.0 + dx, c.1 + dy, c.2 + dz);
                if !self.vox_step_cell_ok(cell.0, cell.1, cell.2) {
                    continue;
                }
                if self.vox_stand_free(e.id, cell) {
                    self.stand_take(e.id, c, cell);
                    return Some(cell);
                }
                break;
            }
        }
        None
    }

    /// A move inside the crowd: the cheapest free ring cell for where the villager stands now, other than its own (claimed). `None`: nothing free.
    pub(in crate::world) fn vox_stand_shuffle(&mut self, e: &EntityBase, c: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let own = self.vox_stand_of(e.id);
        self.stand_ring_pick(e, c, own)
    }

    fn stand_ring_pick(&mut self, e: &EntityBase, c: (i32, i32, i32), not: Option<(i32, i32, i32)>) -> Option<(i32, i32, i32)> {
        for (_, dx, dz) in ring_order(c, e.x, e.z) {
            if not.is_some_and(|n| n.0 == c.0 + dx && n.2 == c.2 + dz) {
                continue;
            }
            for dy in [0, -1, 1] {
                let cell = (c.0 + dx, c.1 + dy, c.2 + dz);
                if !self.vox_step_cell_ok(cell.0, cell.1, cell.2) {
                    continue;
                }
                if self.vox_stand_free(e.id, cell) {
                    self.stand_take(e.id, c, cell);
                    return Some(cell);
                }
                break;
            }
        }
        None
    }

    /// The villager in contact ahead of a walker (nearest first): ahead is the half plane towards the next nodes of its path.
    pub(in crate::world) fn vox_blocker(&self, e: &EntityBase, nav: &Navigation) -> Option<Blocker> {
        let p = nav.path.as_ref().filter(|p| !p.is_done() && p.len() > 0)?;
        let (nx, _, nz) = p.pos(e.width, (p.current + 1).min(p.len() - 1));
        let (fx, fz) = (nx - e.x, nz - e.z);
        let now = self.time;
        let vox = self.vox.as_ref()?;
        let mut best: Option<(f64, Blocker)> = None;
        // (`vox_villagers_near` without the list: the same villagers in the same order)
        let b = Aabb::new(e.x - CONTACT, e.y - 1.0, e.z - CONTACT, e.x + CONTACT, e.y + 1.0, e.z + CONTACT);
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            let Entity::PathMob(m) = en else { return };
            if m.kind != MobKind::Villager || id == e.id {
                return;
            }
            let (ox, oz) = (m.base.x - e.x, m.base.z - e.z);
            let d = ox * ox + oz * oz;
            if d > CONTACT * CONTACT || ox * fx + oz * fz <= 0.0 {
                return;
            }
            if best.as_ref().is_some_and(|b| b.0 <= d) {
                return;
            }
            let running = m.vil.vox.is_some() && m.goals.active.iter().any(|&i| matches!(m.goals.goals.get(i), Some((_, crate::entity::Goal::VoxSchedule { .. }))));
            let moving_aside = vox.rt.stand.aside.contains_key(&id) || vox.rt.walks.get(&id).is_some_and(|w| w.yield_until > now);
            // (walking: a path of its own, or a VOX walk asked for on its last beat - a walker whose path the vanilla stuck check just dropped is no stander)
            let walk = vox.rt.walks.get(&id).is_some_and(|w| now - w.seen <= WALK_SEEN && !w.gave_up);
            best = Some((d, Blocker { id, x: m.base.x, z: m.base.z, hash: rank_of(&m.base), walking: !m.nav.is_done() || walk, vox: running, moving_aside }));
        });
        best.map(|b| b.1)
    }

    /// Asks a standing villager to step aside for a walker at `from` (it reads the nudge on its own tick).
    pub(in crate::world) fn vox_nudge(&mut self, id: u64, from: (f64, f64)) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.stand;
        // (a stander unloaded or killed while nudged or aside never ends its entry itself: the early-out of `vox_crowd_tick` needs the tables emptied; both
        // stay small)
        s.nudge.retain(|_, n| now - n.0 <= NUDGE_TTL);
        s.aside.retain(|_, a| now < a.end);
        s.nudge.insert(id, (now, from));
    }

    /// A cell to step to off the line from `from` (the other villager) through the villager: to the side (the side its hash says first), further to the side,
    /// back and to the side, straight back. Standable, not claimed by another villager, nobody standing in it.
    pub(in crate::world) fn vox_aside_cell(&mut self, e: &EntityBase, from: (f64, f64)) -> Option<(i32, i32, i32)> {
        let (mut ux, mut uz) = (e.x - from.0, e.z - from.1);
        let len = (ux * ux + uz * uz).sqrt();
        if len < 0.01 {
            (ux, uz) = (1.0, 0.0);
        } else {
            (ux, uz) = (ux / len, uz / len);
        }
        let s = if rank_of(e) & 1 == 0 { 1.0 } else { -1.0 };
        let (px, pz) = (-uz * s, ux * s);
        let (ex, ey, ez) = Self::vox_cell_of(e);
        // (along the line, across it)
        const TRY: [(f64, f64); 10] = [(0.0, 1.0), (0.0, -1.0), (0.0, 2.0), (0.0, -2.0), (1.0, 1.0), (1.0, -1.0), (1.0, 2.0), (1.0, -2.0), (1.0, 0.0), (2.0, 0.0)];
        for (a, c) in TRY {
            let (x, z) = (floor_d(e.x + a * ux + c * px), floor_d(e.z + a * uz + c * pz));
            if (x, z) == (ex, ez) {
                continue;
            }
            // (level or one down: a villager making way does not climb onto a block, a station or a bed)
            for dy in [0, -1] {
                let y = ey + dy;
                if !self.vox_step_cell_ok(x, y, z) {
                    continue;
                }
                if self.vox_stand_free(e.id, (x, y, z)) && self.vox_villagers_near(f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5, 0.45, 1.0).iter().all(|&o| o == e.id) {
                    return Some((x, y, z));
                }
                break;
            }
        }
        None
    }

    /// The stander's side of giving way, first thing in `vox_goal_tick`: a nudge makes it step off the walker's line, wait there until `ASIDE_TICKS` after the
    /// nudge and step back to where it stood. True while that runs (the phase's own tick waits). `holds`: a villager that does not move for anyone (asleep,
    /// seated, a guard at its post) drops the nudge.
    pub(in crate::world) fn vox_crowd_tick(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, holds: bool, safe_fall: i32) -> bool {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return false };
        let s = &mut vox.rt.stand;
        if s.nudge.is_empty() && s.aside.is_empty() {
            return false;
        }
        if let Some(a) = s.aside.get(&e.id).copied() {
            if now >= a.end || (a.returning && nav.is_done()) {
                s.aside.remove(&e.id);
                return false;
            }
            if !a.returning && now >= a.until && nav.is_done() {
                let ok = self.nav_move_to(e, l, nav, a.back.0, a.back.1, a.back.2, ASIDE_SPEED, safe_fall);
                let Some(s) = self.vox.as_mut().map(|v| &mut v.rt.stand) else { return false };
                if !ok {
                    s.aside.remove(&e.id);
                    return false;
                }
                if let Some(a) = s.aside.get_mut(&e.id) {
                    a.returning = true;
                }
            }
            return true;
        }
        let Some((t, from)) = s.nudge.remove(&e.id) else { return false };
        if holds || now - t > NUDGE_TTL || !nav.is_done() {
            return false;
        }
        let Some(cell) = self.vox_aside_cell(e, from) else { return false };
        if !self.nav_move_to(e, l, nav, f64::from(cell.0) + 0.5, f64::from(cell.1), f64::from(cell.2) + 0.5, ASIDE_SPEED, safe_fall) {
            return false;
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.stand.aside.insert(e.id, Aside { until: t + ASIDE_TICKS, end: now + ASIDE_MAX, back: (e.x, e.y, e.z), returning: false });
        }
        true
    }
}
