//! VOX-GUARD-TACTICS (user 2026-11-21; audit `vox-gap-audit-1121.md` W4, slices 4 and 5): the fights that never ended. Overhaul only (`self.vox` is `None` otherwise and nothing
//! here is reached); no setting, the numbers are the constants below.
//!
//! - **A line of sight for the archer.** An archer guard (a bow kit) on a creeper, or on a target no guard can walk to (a skeleton on a hill, across water: the archer takes
//!   it without the path check, `combat.rs`), that it cannot see walks to a cell that has the line: a bounded search of the cells around it, at least [`KEEP_AWAY`] from
//!   every creeper (out of the blast range) and at most [`SHOOT_FROM`] from the target. With the line and the range it stands and shoots, it does not chase.
//! - **Cover for the swordsman.** A guard without a bow that found a skeleton it cannot walk to ([`super::combat`]'s path verdict) and that sees it takes a cell the skeleton
//!   cannot see (the search of the archer, turned round), else it stands by the nearest villager; it holds the cell while the skeleton lives ([`COVER_KEEP`] after the last look).
//!
//! Cost: one bounded search (at most [`MAX_TRACES`] ray traces) per guard and target, then none for [`RETRY`] ticks; the cover is looked for only by a guard with an unreachable
//! skeleton on record. No Random draw anywhere.

use super::super::ai::Navigation;
use super::*;
use crate::vox_ext::types::flag;
use std::collections::{HashMap, HashSet};

/// The cells of the search lie within this many blocks of the guard (the other bound: the target's range).
pub const SEARCH_RADIUS: i32 = 10;
/// VOX-FIGHT-POLISH: an archer's walk with its creeper within this many blocks faces the creeper (strafe: it does not turn its back on it).
pub const FACE_NEAR: f64 = 8.0;
/// VOX-FIGHT-POLISH: a swordsman holds this many blocks (flat) from a skeleton it cannot reach, on the skeleton's way to the village (out of its 15-block arrows and its
/// 16-block hold on a target); the stand cell is looked for within `HOLD_SEARCH` of that point.
pub const HOLD_OUT: f64 = 17.0;
pub const HOLD_SEARCH: i32 = 3;
/// A vantage cell is at most this far (horizontal) from the target (the bow's reach less a margin), and at least this far from every creeper.
pub const SHOOT_FROM: f64 = 18.0;
pub const KEEP_AWAY: f64 = super::menace::KEEP + 1.5;
/// Ray traces one search makes at most.
pub const MAX_TRACES: u32 = 400;
/// A vantage cell is kept this many ticks; a search that found none is not repeated for `RETRY` ticks.
pub const GO_KEEP: i64 = 80;
pub const RETRY: i64 = 40;
/// VOX-FIGHT-RB1: searches from a vantage cell without a line, a fight (a new target starts the count again).
pub const RESEARCH: u8 = 2;
/// A guard this close (horizontal) to its cell is there.
pub const ARRIVE: f64 = 1.2;
/// A guard farther than this from a target it cannot see walks towards it first (the centre of the search moves to a point this far from the target).
pub const APPROACH: f64 = 26.0;
/// The cover cell is held this many ticks after the skeleton was last on record; skeletons farther than `COVER_RANGE` are not looked at.
pub const COVER_KEEP: i64 = 60;
pub const COVER_RANGE: f64 = 18.0;
pub const COVER_SEARCH: i32 = 12;
/// A villager within this many blocks is the guard's company when no cover cell is found.
pub const COMPANY_RANGE: f64 = 16.0;
/// A lingering monster alerts the guards of the village it is within `ALERT_MARGIN` blocks of the radius of, every `ALERT_EVERY` ticks.
pub const ALERT_MARGIN: i32 = 8;
pub const ALERT_EVERY: i64 = 100;
/// The distance from a creeper at which the guards gather for its alert (the blast range is `menace::KEEP`).
pub const STANDOFF: f64 = 9.0;
/// A monster within a village this many ticks (30 s) alerts its guards.
pub const LINGER: i64 = 600;
/// The stall of a guard under a target out of its reach (see `vox_vantage_above_stall`).
pub const ABOVE_NEAR: f64 = 4.0;
pub const ABOVE_DY: f64 = 2.5;
pub const ABOVE_TICKS: i64 = 60;
pub const ABOVE_SHUN: i64 = 400;
/// The eye height of a villager.
const EYE: f64 = 1.62;

/// One archer's walk to a cell with a line of sight: `(target, cell, until)`; `cell == None`: the search found none (do not search again before `until`).
pub type Go = (u64, Option<[i32; 3]>, i64);

/// `VoxRuntime.vantage` (never saved).
#[derive(Clone, Debug, Default)]
pub struct VantageRt {
    /// (archer, target): the archer took the target although no guard can walk to it: it shoots it from where it has a line.
    pub shoot_only: HashSet<(u64, u64)>,
    /// Swordsman -> (its cover cell, until).
    pub cover: HashMap<u64, ([i32; 3], i64)>,
    /// Creeper -> the world time of its last alert.
    pub alerted: HashMap<u64, i64>,
    /// Monster -> the world time it was first seen within a village.
    pub lingering: HashMap<u64, i64>,
    /// Guard -> (its target, since when it stands under it).
    pub above: HashMap<u64, (u64, i64)>,
    /// What the tests read: vantage walks found, cover cells taken.
    pub vantage_found: u64,
    pub cover_taken: u64,
}

/// The cell `STANDOFF` blocks from a monster at `pos` on the side of the village's heart `ce` (the heart itself when the monster is closer): where the guards gather for its alert.
fn standoff(ce: (i32, i32, i32), pos: [f64; 3], y: i32) -> (i32, i32, i32) {
    let (dx, dz) = (f64::from(ce.0) - pos[0], f64::from(ce.2) - pos[2]);
    let d = dx.hypot(dz);
    if d <= STANDOFF {
        (ce.0, y, ce.2)
    } else {
        (floor_d(pos[0] + dx / d * STANDOFF), y, floor_d(pos[2] + dz / d * STANDOFF))
    }
}

fn horiz(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// The offsets of the search in the order of their distance (squared, then x, then z), within `r` blocks: the nearest cell that qualifies wins.
fn offsets(r: i32) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = (-r..=r).flat_map(|x| (-r..=r).map(move |z| (x, z))).filter(|(x, z)| x * x + z * z <= r * r).collect();
    v.sort_by_key(|(x, z)| (x * x + z * z, *x, *z));
    v
}

impl World {
    /// A monster that has stayed within a village's radius (+ `ALERT_MARGIN`) for `LINGER` ticks alerts its guards (every `ALERT_EVERY` ticks, looked at every 100th tick): a patrol
    /// out holds to its leash and leaves a monster standing at the village's edge to nobody (a spider outside the leader's reach stayed alive for the whole night). Ranged monsters
    /// (a ranged monster is gathered against `STANDOFF` blocks off, on the side of the heart), endermen and creepers (above) are left out.
    pub(in crate::world) fn vox_vantage_linger_alert(&mut self) {
        let now = self.time;
        if now % 100 != 0 || !self.vox_menace_on() || self.villages.list.is_empty() {
            return;
        }
        let mut seen: HashMap<u64, i64> = HashMap::new();
        let mut due: Vec<(usize, (i32, i32, i32))> = Vec::new();
        for &a in &self.villages.list {
            let v = &self.villages.arena[a];
            let (c, r) = (v.center, f64::from(v.radius.max(16) + ALERT_MARGIN));
            if !self.is_chunk_loaded_at(c.0 >> 4, c.2 >> 4) {
                continue;
            }
            let b = Aabb::new(f64::from(c.0) - r, f64::from(c.1) - 16.0, f64::from(c.2) - r, f64::from(c.0) + r, f64::from(c.1) + 16.0, f64::from(c.2) + r);
            let prev = self.vox.as_ref().map(|v| &v.rt.vantage.lingering);
            self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.base.removed || m.living.health <= 0.0 || !super::super::targets::is_monster_kind(m.kind) || matches!(m.kind, MobKind::Enderman | MobKind::Creeper) {
                    return;
                }
                if (m.base.x - f64::from(c.0)).hypot(m.base.z - f64::from(c.2)) > r {
                    return;
                }
                let first = prev.and_then(|p| p.get(&id)).copied().unwrap_or(now);
                seen.insert(id, first);
                if now - first >= LINGER {
                    let y = floor_d(m.base.y);
                    due.push((a, if matches!(m.kind, MobKind::Skeleton | MobKind::Witch) { standoff(c, [m.base.x, m.base.y, m.base.z], y) } else { (floor_d(m.base.x), y, floor_d(m.base.z)) }));
                }
            });
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.vantage.lingering = seen;
        }
        for (a, cell) in due {
            self.vox_guard_alert(a, cell);
        }
    }

    /// A guard standing within `ABOVE_NEAR` blocks (horizontal) of its target, which is `ABOVE_DY`+ blocks above its feet, for `ABOVE_TICKS`: the path check of the pick lets a goal end
    /// within a block and a half of its target whatever the height, so a swordsman (or an archer inside its sword range) stood at the foot of the hill hitting air for the rest of the night.
    /// `None`: not stalled. `Some(true)`: a swordsman gives the target up (it is not picked for `ABOVE_SHUN` ticks and is recorded as unreachable: `cover`). `Some(false)`: an archer keeps it
    /// and shoots it from a cell 4+ blocks away (`vox_vantage_mark`).
    pub(in crate::world) fn vox_vantage_above_stall(&mut self, e: &EntityBase, ax: &AnimalCtx, t: u64) -> Option<bool> {
        if !self.vox_menace_on() || ax.kind != MobKind::Villager {
            return None;
        }
        let (tx, _, tz, _, min_y, _) = self.target_body(t)?;
        let near = horiz((e.x, e.z), (tx, tz)) <= ABOVE_NEAR && min_y - e.y >= ABOVE_DY;
        let now = self.time;
        let rt = &mut self.vox.as_mut()?.rt.vantage;
        if !near {
            if !rt.above.is_empty() {
                rt.above.remove(&e.id);
            }
            return None;
        }
        let since = match rt.above.get(&e.id) {
            Some((tt, s)) if *tt == t => *s,
            _ => {
                if rt.above.len() > 64 {
                    rt.above.retain(|_, (_, s)| now - *s < 10 * ABOVE_TICKS);
                }
                rt.above.insert(e.id, (t, now));
                now
            }
        };
        if now - since < ABOVE_TICKS {
            return None;
        }
        rt.above.remove(&e.id);
        if Self::vox_vantage_archer(ax) {
            self.vox_vantage_mark(e.id, t);
            return Some(false);
        }
        let c = &mut self.vox.as_mut()?.rt.combat;
        c.unreach.insert((e.id, t), (now + ABOVE_SHUN, [tx, min_y, tz], [e.x, e.y, e.z]));
        c.shun.insert((e.id, t), now + ABOVE_SHUN);
        Some(true)
    }

    /// Whether the guard `ax` is a guard of the overhaul with a bow kit.
    fn vox_vantage_archer(ax: &AnimalCtx) -> bool {
        ax.kind == MobKind::Villager && ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit && v.flags & flag::ARCHER != 0)
    }

    /// An unobstructed line between two points (the eyes).
    fn vox_vantage_line(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        self.vec3_pool.create_n(2);
        self.ray_trace(from, to).is_none()
    }

    /// The archer `a` took `t` without the path check: it shoots it from where it has a line (`vox_bow_now`, the pursuit hook).
    pub(in crate::world) fn vox_vantage_marked(&self, a: u64, t: u64) -> bool {
        self.vox.as_ref().is_some_and(|v| !v.rt.vantage.shoot_only.is_empty() && v.rt.vantage.shoot_only.contains(&(a, t)))
    }

    /// A target an archer takes although no guard can walk to it (a path verdict of 2, in the bow's reach): the pick of `combat.rs`; the archer shoots it from where it has a line.
    pub(in crate::world) fn vox_vantage_mark(&mut self, a: u64, t: u64) {
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.vantage.shoot_only;
        if s.len() > 64 {
            s.clear();
        }
        s.insert((a, t));
    }

    /// Whether the archer `a` has a walk to a line of sight on `t` running (the target is not let go of while it walks, `vox_guard_target_keep`).
    pub(in crate::world) fn vox_vantage_walking(&self, a: u64, t: u64) -> bool {
        let now = self.time;
        self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&a)).and_then(|f| f.go).is_some_and(|g| g.0 == t && g.1.is_some() && g.2 > now)
    }

    /// The search for archer `e`: a standable cell near it (or near the point of the approach) with a line to the target and the bow's range, out of every creeper's blast range.
    /// `None`: no such cell within the bounds.
    /// `skip`: a cell the archer stands on and found no line from (VOX-FIGHT-RB1: the search from there looks past it).
    fn vox_vantage_search(&mut self, e: &EntityBase, t: u64, from_creeper: bool, skip: Option<[i32; 3]>) -> Option<[i32; 3]> {
        let (tx, ty, tz, eye, min_y, _) = self.target_body(t)?;
        let target_eye = (tx, ty + f64::from(eye), tz);
        let d = horiz((e.x, e.z), (tx, tz));
        // (far away: the search runs round the point `APPROACH` blocks from the target on the way to it)
        let (cx, cz) = if d > APPROACH { (tx + (e.x - tx) * (APPROACH - 4.0) / d, tz + (e.z - tz) * (APPROACH - 4.0) / d) } else { (e.x, e.z) };
        let (cx, cz) = (floor_d(cx), floor_d(cz));
        let fy = floor_d(e.y);
        let creepers: Vec<[f64; 3]> = self.vox.as_ref().map_or_else(Vec::new, |v| v.rt.menace.creepers.iter().map(|c| c.pos).collect());
        let min_d = if from_creeper { KEEP_AWAY } else { 4.0 };
        let mut traces = 0;
        for (ox, oz) in offsets(SEARCH_RADIUS) {
            let (x, z) = (cx + ox, cz + oz);
            let (px, pz) = (f64::from(x) + 0.5, f64::from(z) + 0.5);
            let dt = horiz((px, pz), (tx, tz));
            if dt < min_d || dt > SHOOT_FROM || (ty - min_y).abs() > 64.0 {
                continue;
            }
            if creepers.iter().any(|c| horiz((px, pz), (c[0], c[2])) < super::menace::KEEP + 1.0) {
                continue;
            }
            if skip.is_some_and(|s| (s[0] - x).abs() <= 1 && (s[2] - z).abs() <= 1) {
                continue;
            }
            for dy in [0, -1, 1, -2, 2] {
                if !self.vox_step_cell_ok(x, fy + dy, z) {
                    continue;
                }
                traces += 1;
                if self.vox_vantage_line((px, f64::from(fy + dy) + EYE, pz), target_eye) {
                    return Some([x, fy + dy, z]);
                }
                break;
            }
            if traces >= MAX_TRACES {
                break;
            }
        }
        None
    }

    /// The vantage walk of archer `e` on `t` (`None`: none to be had). One search per `RETRY` ticks.
    fn vox_vantage_cell(&mut self, e: &EntityBase, t: u64, from_creeper: bool) -> Option<[i32; 3]> {
        let now = self.time;
        if let Some((gt, cell, until)) = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).and_then(|f| f.go) {
            if gt == t && until > now {
                return cell;
            }
        }
        let cell = self.vox_vantage_search(e, t, from_creeper, None);
        let Some(vox) = self.vox.as_mut() else { return cell };
        // (VOX-FIGHT-RB1: the walk is part of the guard's fight record)
        let f = vox.rt.tactics.fights.entry(e.id).or_default();
        f.go = Some((t, cell, now + if cell.is_some() { GO_KEEP } else { RETRY }));
        f.seen = now;
        if cell.is_some() {
            vox.rt.vantage.vantage_found += 1;
        }
        cell
    }

    /// The pick of an archer (`combat.rs`): a creeper it cannot see from here is its target when a cell with a line exists (the walk is started by the pursuit hook).
    pub(in crate::world) fn vox_vantage_pickable(&mut self, e: &EntityBase, ax: &AnimalCtx, t: u64, dist: f64) -> bool {
        if !self.vox_menace_on() || !Self::vox_vantage_archer(ax) || dist > super::archers::RANGE_MAX + 6.0 {
            return false;
        }
        if !matches!(self.entity_map.get(&t), Some(Entity::PathMob(o)) if o.kind == MobKind::Creeper) {
            return false;
        }
        self.vox_vantage_cell(e, t, true).is_some()
    }

    /// The pursuit hook of the attack goals (`tactics.rs` `vox_tactics_move`, after the creeper back-off): an archer on a creeper or on a target only it can shoot. With the line and
    /// the range it stands (the goal shoots); without, it walks to a cell that has the line. `true` when it moved or stands (the goal's own chase is skipped).
    pub(in crate::world) fn vox_vantage_move(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        if !self.vox_menace_on() || !Self::vox_vantage_archer(ax) {
            return false;
        }
        let Some(t) = ax.attack_target else { return false };
        let creeper = match self.entity_map.get(&t) {
            Some(Entity::PathMob(o)) => o.kind == MobKind::Creeper,
            _ => return false,
        };
        if !creeper && !self.vox_vantage_marked(e.id, t) {
            return false;
        }
        let Some((tx, _, tz, _, min_y, _)) = self.target_body(t) else { return false };
        let sees = self.mob_can_see_cached(e, l, t);
        let dist = ((e.x - tx).powi(2) + (e.y - min_y).powi(2) + (e.z - tz).powi(2)).sqrt();
        if sees && dist <= super::archers::RANGE_MAX - 1.0 && dist > super::archers::MELEE_RANGE {
            // (the line and the range: it stands and shoots)
            nav.path = None;
            return true;
        }
        let Some(cell) = self.vox_vantage_cell(e, t, creeper) else { return false };
        let to = (f64::from(cell[0]) + 0.5, f64::from(cell[1]), f64::from(cell[2]) + 0.5);
        if horiz((e.x, e.z), (to.0, to.2)) <= ARRIVE && (e.y - to.1).abs() < 1.5 {
            // (there and still no line. VOX-FIGHT-RB1: the Vantage intent holds: the archer looks for another cell from here at once, up to `RESEARCH` times
            // a fight, rather than leaving the walk to the chase, which took it under the ledge to shoot steeply; then it looks again after the retry pause)
            nav.path = None;
            let now = self.time;
            let tries = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).map_or(RESEARCH, |f| f.vantage_tries);
            let next = if tries < RESEARCH { self.vox_vantage_search(e, t, creeper, Some(cell)) } else { None };
            if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
                f.vantage_tries = f.vantage_tries.saturating_add(1);
                if let Some(g) = f.go.as_mut() {
                    (g.1, g.2) = match next {
                        Some(c) => (Some(c), now + GO_KEEP),
                        None => (None, now + RETRY),
                    };
                }
            }
            return true;
        }
        if creeper && dist <= FACE_NEAR {
            // (VOX-FIGHT-POLISH: a walk with a creeper this near faces it)
            self.vox_face(e.id, tx, tz);
        }
        if !self.vox_walk_to(e, l, nav, to, super::guards::COMBAT_SPEED, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
            let now = self.time;
            if let Some(g) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)).and_then(|f| f.go.as_mut()) {
                g.1 = None;
                g.2 = now + RETRY;
            }
            return false;
        }
        true
    }

    // ---------------------------------------------------------------- cover

    /// The skeletons guard `e` found no way to (its path verdicts of the last `UNREACH_TICKS`): their eye points.
    fn vox_cover_threats(&self, e: &EntityBase) -> Vec<(f64, f64, f64)> {
        let now = self.time;
        let Some(v) = self.vox.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        for ((g, m), u) in &v.rt.combat.unreach {
            if *g != e.id || u.0 <= now {
                continue;
            }
            let Some(Entity::PathMob(o)) = self.entity_map.get(m) else { continue };
            if o.kind != MobKind::Skeleton || o.base.removed || o.living.health <= 0.0 {
                continue;
            }
            if horiz((e.x, e.z), (o.base.x, o.base.z)) > COVER_RANGE {
                continue;
            }
            out.push((o.base.x, o.base.y + f64::from(o.living.eye_height(&o.base)), o.base.z));
        }
        out
    }

    /// The pick of a guard without a target (`guards.rs`): a swordsman with an unreachable skeleton on record stands where the skeleton cannot see it. `None`: nothing to take cover from.
    pub(in crate::world) fn vox_cover_cell(&mut self, e: &EntityBase, ax: &AnimalCtx) -> Option<(i32, i32, i32)> {
        if !self.vox_menace_on() || ax.kind != MobKind::Villager {
            return None;
        }
        let rt = self.vox.as_ref().map(|v| &v.rt.vantage)?;
        let held = rt.cover.get(&e.id).copied();
        let on = ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit && v.flags & flag::ARCHER == 0);
        if !on || (held.is_none() && self.vox.as_ref().is_some_and(|v| v.rt.combat.unreach.is_empty())) {
            return None;
        }
        let now = self.time;
        let threats = self.vox_cover_threats(e);
        if threats.is_empty() {
            return held.filter(|h| h.1 > now).map(|h| (h.0[0], h.0[1], h.0[2]));
        }
        let eye = |c: [i32; 3]| (f64::from(c[0]) + 0.5, f64::from(c[1]) + EYE, f64::from(c[2]) + 0.5);
        let hidden = |w: &mut World, c: [i32; 3]| threats.iter().all(|t| !w.vox_vantage_line(*t, eye(c)));
        let own = [floor_d(e.x), floor_d(e.y), floor_d(e.z)];
        // (VOX-FIGHT-POLISH, A8c: the hold of review slice 4 - between the skeleton and the village, just out of its range - before any cover in its range)
        if let Some(cell) = self.vox_cover_hold(e, ax, &threats) {
            let vox = self.vox.as_mut()?;
            if held.is_none_or(|h| h.0 != cell || h.1 <= now) {
                vox.rt.vantage.cover_taken += 1;
            }
            vox.rt.vantage.cover.insert(e.id, (cell, now + COVER_KEEP));
            return Some((cell[0], cell[1], cell[2]));
        }
        // (a cell kept while the skeleton is on record and hides the guard still; the cell it stands in when that hides it)
        let cell = if let Some(h) = held.filter(|h| h.1 > now && hidden(self, h.0)) {
            Some(h.0)
        } else if hidden(self, own) {
            Some(own)
        } else {
            let mut found = None;
            let fy = own[1];
            let mut traces = 0;
            'search: for (ox, oz) in offsets(COVER_SEARCH) {
                let (x, z) = (own[0] + ox, own[2] + oz);
                for dy in [0, -1, 1, -2, 2] {
                    if !self.vox_step_cell_ok(x, fy + dy, z) {
                        continue;
                    }
                    traces += 1;
                    if hidden(self, [x, fy + dy, z]) {
                        found = Some([x, fy + dy, z]);
                        break 'search;
                    }
                    break;
                }
                if traces >= MAX_TRACES {
                    break;
                }
            }
            found.or_else(|| self.vox_cover_company(e))
        };
        let cell = cell?;
        let vox = self.vox.as_mut()?;
        let rt = &mut vox.rt.vantage;
        if rt.cover.len() > 128 {
            rt.cover.retain(|_, c| c.1 > now);
        }
        if held.is_none_or(|h| h.0 != cell || h.1 <= now) {
            rt.cover_taken += 1;
        }
        rt.cover.insert(e.id, (cell, now + COVER_KEEP));
        Some((cell[0], cell[1], cell[2]))
    }

    /// VOX-FIGHT-POLISH (A8c; review slice 4: "a hold between it and the villagers"): the cell [`HOLD_OUT`] blocks from the nearest skeleton (`threats`: their eyes)
    /// on its way to the guard's village centre, out of every skeleton's range (its arrows reach 15, it keeps a target 16): the guard waits there, in sight of it and
    /// between it and the village, instead of in cover in its range. `None`: no village record, the skeleton at the centre, or no standable cell near the point.
    fn vox_cover_hold(&mut self, e: &EntityBase, ax: &AnimalCtx, threats: &[(f64, f64, f64)]) -> Option<[i32; 3]> {
        // (VOX-FIGHT-POLISH2: also in a village with a bow guard - the archer shoots it while the swordsman waits out of its range, not in cover within it:
        // A8b idle 2005 -> 0, A8a 746 -> 15, the clear times as before. `HOLD_KIT` off: the old near cover with a bow guard on the board)
        if !super::combat::ab::on(super::combat::ab::HOLD)
            || (!super::combat::ab::on(super::combat::ab::HOLD_KIT) && self.vox_board_of(e.id).is_some_and(|b| b.guards.iter().any(|g| g.kit)))
        {
            return None;
        }
        let ri = self.vox_guard_rec(ax)?;
        let c = self.vox.as_ref()?.villages.get(ri)?.center;
        let (cx, cz) = (f64::from(c.0) + 0.5, f64::from(c.2) + 0.5);
        let t = threats.iter().min_by(|a, b| horiz((e.x, e.z), (a.0, a.2)).total_cmp(&horiz((e.x, e.z), (b.0, b.2))))?;
        let d = horiz((cx, cz), (t.0, t.2));
        if d < 1.0 {
            return None;
        }
        let (px, pz) = (t.0 + (cx - t.0) / d * HOLD_OUT, t.2 + (cz - t.2) / d * HOLD_OUT);
        let fy = floor_d(e.y);
        for (ox, oz) in offsets(HOLD_SEARCH) {
            let (x, z) = (floor_d(px) + ox, floor_d(pz) + oz);
            let out = |q: &(f64, f64, f64)| horiz((f64::from(x) + 0.5, f64::from(z) + 0.5), (q.0, q.2)) >= HOLD_OUT - 0.5;
            if !threats.iter().all(out) {
                continue;
            }
            for dy in [0, -1, 1, -2, 2] {
                if self.vox_step_cell_ok(x, fy + dy, z) {
                    return Some([x, fy + dy, z]);
                }
            }
        }
        None
    }

    /// No cover to be had: the cell of the nearest villager (not a guard) within `COMPANY_RANGE`; the guard stands with it.
    fn vox_cover_company(&self, e: &EntityBase) -> Option<[i32; 3]> {
        let b = e.shape.grown(COMPANY_RANGE, 4.0, COMPANY_RANGE);
        let mut best: Option<(f64, [i32; 3])> = None;
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            let Entity::PathMob(o) = en else { return };
            if id == e.id || o.base.removed || o.living.health <= 0.0 || o.kind != MobKind::Villager || o.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard || v.bandit) {
                return;
            }
            let d = (o.base.x - e.x).powi(2) + (o.base.z - e.z).powi(2);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, [floor_d(o.base.x), floor_d(o.base.y), floor_d(o.base.z)]));
            }
        });
        best.map(|b| b.1)
    }
}
