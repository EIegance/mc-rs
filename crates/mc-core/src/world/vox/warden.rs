//! VOX-DOOR-WARDEN (the "dynamic moments" of `docs/extensions/villagers/MOMENTS.md`, user 2026-11-21): while a village's alarm rings, one free guard plants itself in the
//! doorway of a house with children inside, faces out and holds it until the alarm ends. Visible behaviour only (no text, no GUI); part of the overhaul's guards, no setting
//! of its own (`self.vox` is `None` with the overhaul off, nothing here is reached; no Random draw anywhere).
//!
//! - **Who.** Per ringing village, every [`SCAN_EVERY`] ticks: each registered door (`indoors_offset` not 0) with a child (`age < 0`) on its inside is a *house*; each house
//!   without a warden gets the nearest *free* guard (on duty, no attack target, no stand or retreat running, not a rally member, not a warden already) within [`PICK_RANGE`].
//!   At most one warden per house, and at most half of the village's on-duty guards are wardens (the others stay free for the fight). Houses nearest to a monster first.
//! - **Where.** The door cell itself when a guard can stand there (solid below, a door or free air in the two cells), else the cell inside it; a guard that gave its walk
//!   to the door cell up (`unreach::OTHER`) stands inside it. The guard's pick is that cell (`PHASE_POST`), its head looks out ([`gaze_point`]).
//! - **Fight.** The attack goals run as before while the monster is within [`LEASH_TARGET`] of the door cell and the guard within [`LEASH_SELF`] of it; beyond that the guard
//!   goes back to (or holds) its cell instead of chasing ([`leash_pulls`]; a skeleton or a witch is not leashed: standing in front of it is no plan). A warden takes no
//!   stance of `tactics.rs` (no wall, no fall-back away from its door); the creeper step-out of `menace.rs` still comes first.
//! - **End.** The alarm ends, the village goes, the guard is gone for [`LOST_TICKS`], the door left the village's list, no child was inside for [`LOST_TICKS`], or no monster was
//!   within [`PICK_RANGE`] of the door for [`QUIET_TICKS`]: the warden is dropped and the guard's pick is its own again.
//!
//! Cost: with no alarm ringing and no warden: two emptiness checks every tick. While an alarm rings: two box queries (villagers, monsters) per ringing village every
//! [`SCAN_EVERY`] ticks and a map lookup per guard pick.
//!
//! Hooks in shared files (each marked `VOX-DOOR-WARDEN hook`): `guards.rs` `vox_guard_pick` (the cell), `tactics.rs` `vox_tactics_move` (the leash), `schedule.rs`
//! `vox_goal_tick` (the gaze), `village_data.rs` `vox_tick` (the scan), `vox_ext/mod.rs` (`VoxRuntime.warden`), `vox/mod.rs` (`pub mod warden`).
//!
//! NOT COMPILED YET (written code-only, 2026-11-21).

use super::super::ai::Navigation;
use super::*;
use crate::vox_ext::events as ev;
use crate::vox_ext::types::duty;

/// Ticks between two looks at a ringing village.
pub const SCAN_EVERY: i64 = 10;
/// A child counts as inside a house when it is past the door plane by this much and within `CHILD_ZONE` (horizontal) / `CHILD_DY` (vertical) of the point 2.5 blocks inside.
pub const CHILD_SIDE: f64 = 0.3;
pub const CHILD_ZONE: f64 = 5.5;
pub const CHILD_DY: f64 = 3.0;
/// The farthest a guard is called from to a door.
pub const PICK_RANGE: f64 = 48.0;
/// A warden does not chase a monster further than this from its cell, and walks back when it is this far from it.
pub const LEASH_TARGET: f64 = 6.0;
pub const LEASH_SELF: f64 = 7.0;
/// Ticks a warden whose guard is not found is kept.
pub const LOST_TICKS: i64 = 100;
/// Ticks a post is kept with no monster near its door (an alarm kept ringing by a monster far below or beyond the village must not pin a guard for good).
pub const QUIET_TICKS: i64 = 200;
/// How far out the warden's head looks, and the horizontal distance within which it counts as standing at its cell.
pub const GAZE: f64 = 8.0;
pub const AT_CELL: f64 = 2.0;
pub const ARRIVE: f64 = 1.0;

/// One warden: `guard` (entity id) holds the door `door` of village `vid`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warden {
    pub guard: u64,
    pub vid: i32,
    pub door: [i32; 3],
    /// The cell it stands in (the door's), and the one inside it that it uses once the walk to the first was given up.
    pub cell: [i32; 3],
    pub alt: [i32; 3],
    /// The unit direction out of the house (horizontal, x and z).
    pub out: (f64, f64),
    pub since: i64,
    pub seen: i64,
    /// The last scan that found a child inside the house, and the last one with a monster within [`PICK_RANGE`] of the door.
    pub child_seen: i64,
    pub monster_seen: i64,
}

/// `VoxRuntime.warden` (never saved).
#[derive(Clone, Debug, Default)]
pub struct WardenRt {
    /// The A/B switch of the tests: nothing here runs.
    pub off: bool,
    pub posts: Vec<Warden>,
    /// `(village id, door)` whose post ended because no monster came near: no new post there until one does (or the alarm ends).
    pub quiet: Vec<(i32, [i32; 3])>,
    /// `(village id, guard, door)` whose walk back to the door was given up: that guard is not picked for that door again until the village's alarm ends.
    pub gave_up: Vec<(i32, u64, [i32; 3])>,
    /// What the tests read: wardens set so far.
    pub set: u64,
}

/// A guard of the overhaul that is on duty (geared when the duty system runs) and no bandit.
pub(super) fn on_duty_guard(cfg: &VoxConfig, v: &VoxVillager) -> bool {
    v.prof == Prof::Guard && !v.bandit && (!super::duty::duty_applies(cfg, v) || v.duty == duty::ON)
}

fn horiz(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Whether the point `p` is on the inside of the house of `door` (`off`: its indoors offset): past the door plane and in the room.
pub fn inside_door(door: [i32; 3], off: (i32, i32), p: [f64; 3]) -> bool {
    let dc = (f64::from(door[0]) + 0.5, f64::from(door[2]) + 0.5);
    let inside = (dc.0 + f64::from(off.0) * 2.5, dc.1 + f64::from(off.1) * 2.5);
    let side = (p[0] - dc.0) * f64::from(off.0) + (p[2] - dc.1) * f64::from(off.1);
    side > CHILD_SIDE && horiz((p[0], p[2]), inside) <= CHILD_ZONE && (p[1] - f64::from(door[1])).abs() <= CHILD_DY
}

/// The point a warden standing in `cell` looks at: `GAZE` blocks out of the house, at eye height.
pub fn gaze_point(cell: [i32; 3], out: (f64, f64)) -> (f64, f64, f64) {
    (f64::from(cell[0]) + 0.5 + out.0 * GAZE, f64::from(cell[1]) + 1.62, f64::from(cell[2]) + 0.5 + out.1 * GAZE)
}

/// Whether a warden must not chase: the monster is further than `LEASH_TARGET` from the cell (it holds), or the guard is further than `LEASH_SELF` from it (it goes back).
pub fn leash_pulls(me: (f64, f64), target: (f64, f64), cell: (f64, f64)) -> bool {
    horiz(target, cell) > LEASH_TARGET || horiz(me, cell) > LEASH_SELF
}

/// The nearest of the free guards `(id, position)` within `PICK_RANGE` of `door` (the lower id on a tie).
pub fn pick_guard(free: &[(u64, [f64; 3])], door: [i32; 3]) -> Option<u64> {
    let dc = (f64::from(door[0]) + 0.5, f64::from(door[2]) + 0.5);
    free.iter()
        .map(|(id, p)| (*id, horiz((p[0], p[2]), dc)))
        .filter(|(_, d)| *d <= PICK_RANGE)
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(id, _)| id)
}

/// What one look at a village found.
#[derive(Default)]
struct Scan {
    /// On-duty guards of the village: (entity id, position, no attack target).
    guards: Vec<(u64, [f64; 3], bool)>,
    children: Vec<[f64; 3]>,
    monsters: Vec<[f64; 3]>,
}

impl World {
    /// The scan of the hook in `village_data.rs` `vox_tick` (every `SCAN_EVERY`th tick): wardens for the houses with children of the villages whose alarm rings, and the end
    /// of the wardens of the villages whose alarm stopped.
    pub(in crate::world) fn vox_warden_tick(&mut self) {
        let now = self.time;
        if now % SCAN_EVERY != 0 {
            return;
        }
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.guards {
            // (the posts of a switched-off part do not come back with it in the middle of an alarm)
            if let Some(vox) = self.vox.as_mut() {
                if !vox.rt.warden.posts.is_empty() || !vox.rt.warden.quiet.is_empty() || !vox.rt.warden.gave_up.is_empty() {
                    vox.rt.warden.posts.clear();
                    vox.rt.warden.quiet.clear();
                    vox.rt.warden.gave_up.clear();
                }
            }
            return;
        }
        if vox.rt.warden.off || (vox.rt.alarm.is_empty() && vox.rt.warden.posts.is_empty()) {
            return;
        }
        let cfg = vox.cfg.clone();
        // (arena index, village id, the alarm rings, centre, radius)
        type Vil = (usize, i32, bool, (i32, i32, i32), i32);
        let mut vils: Vec<Vil> = Vec::new();
        for &a in &self.villages.list {
            let Some(ri) = self.vox_rec_of_arena(a) else { continue };
            let rec = &vox.villages[ri];
            vils.push((a, rec.id, ev::alarm_active(vox.rt.alarm.get(&rec.id).copied(), now), rec.center, rec.radius));
        }
        let ringing: Vec<i32> = vils.iter().filter(|v| v.2).map(|v| v.1).collect();
        if let Some(vox) = self.vox.as_mut() {
            vox.rt.warden.posts.retain(|w| ringing.contains(&w.vid));
            vox.rt.warden.quiet.retain(|(v, _)| ringing.contains(v));
            vox.rt.warden.gave_up.retain(|(v, _, _)| ringing.contains(v));
        }
        for (a, vid, ring, c, r) in vils {
            if ring && self.is_chunk_loaded_at(c.0 >> 4, c.2 >> 4) {
                self.vox_warden_village(&cfg, a, vid, c, r, now);
            }
        }
    }

    /// One look at the ringing village `vid` (arena index `a`).
    fn vox_warden_village(&mut self, cfg: &VoxConfig, a: usize, vid: i32, c: (i32, i32, i32), r: i32, now: i64) {
        let ri = self.vox_rec_of_arena(a);
        let scan = self.vox_warden_scan(cfg, ri, c, r);
        let gave_up: Vec<(u64, [i32; 3])> = self.vox.as_ref().map(|v| v.rt.warden.gave_up.iter().filter(|g| g.0 == vid).map(|g| (g.1, g.2)).collect()).unwrap_or_default();
        let doors: Vec<([i32; 3], (i32, i32))> = self.villages.arena[a]
            .doors
            .iter()
            .filter_map(|&d| self.villages.doors.get(d))
            .filter(|d| (d.indoors_offset_x, d.indoors_offset_z) != (0, 0))
            .map(|d| ([d.x, d.y, d.z], (d.indoors_offset_x, d.indoors_offset_z)))
            .collect();
        // the guards found are alive and on duty: their wardens are kept, the others go after `LOST_TICKS`; a post also ends with its door, its child or its monsters
        {
            let Some(vox) = self.vox.as_mut() else { return };
            let posts = &mut vox.rt.warden.posts;
            for w in posts.iter_mut().filter(|w| w.vid == vid) {
                if scan.guards.iter().any(|g| g.0 == w.guard) {
                    w.seen = now;
                }
                if let Some((_, off)) = doors.iter().find(|d| d.0 == w.door) {
                    if scan.children.iter().any(|k| inside_door(w.door, *off, *k)) {
                        w.child_seen = now;
                    }
                }
                let dc = (f64::from(w.door[0]) + 0.5, f64::from(w.door[2]) + 0.5);
                if scan.monsters.iter().any(|m| horiz((m[0], m[2]), dc) <= PICK_RANGE) {
                    w.monster_seen = now;
                }
            }
            // (a monster at a quiet door again: it may get a post again)
            let near = |door: [i32; 3]| {
                let dc = (f64::from(door[0]) + 0.5, f64::from(door[2]) + 0.5);
                scan.monsters.iter().any(|m| horiz((m[0], m[2]), dc) <= PICK_RANGE)
            };
            vox.rt.warden.quiet.retain(|(v, d)| *v != vid || !near(*d));
            for w in posts.iter().filter(|w| w.vid == vid && now - w.monster_seen > QUIET_TICKS) {
                if !vox.rt.warden.quiet.contains(&(vid, w.door)) {
                    vox.rt.warden.quiet.push((vid, w.door));
                }
            }
            posts.retain(|w| {
                w.vid != vid || (now - w.seen <= LOST_TICKS && now - w.child_seen <= LOST_TICKS && now - w.monster_seen <= QUIET_TICKS && doors.iter().any(|d| d.0 == w.door))
            });
        }
        let have: Vec<[i32; 3]> = self.vox.as_ref().map(|v| v.rt.warden.posts.iter().filter(|w| w.vid == vid).map(|w| w.door).collect()).unwrap_or_default();
        let quiet: Vec<[i32; 3]> = self.vox.as_ref().map(|v| v.rt.warden.quiet.iter().filter(|q| q.0 == vid).map(|q| q.1).collect()).unwrap_or_default();
        // the houses with a child inside and no warden, the one nearest to a monster first
        let mut houses: Vec<([i32; 3], (i32, i32), f64)> = doors
            .iter()
            .filter(|(d, off)| !have.contains(d) && !quiet.contains(d) && scan.children.iter().any(|k| inside_door(*d, *off, *k)))
            .map(|(d, off)| {
                let dc = (f64::from(d[0]) + 0.5, f64::from(d[2]) + 0.5);
                let near = scan.monsters.iter().map(|m| horiz((m[0], m[2]), dc)).fold(f64::MAX, f64::min);
                (*d, *off, near)
            })
            .collect();
        houses.sort_by(|x, y| x.2.total_cmp(&y.2).then(x.0.cmp(&y.0)));
        // (half of the guards at most: the others are the fight)
        let max = scan.guards.len() / 2;
        let mut count = have.len();
        let mut taken: Vec<u64> = Vec::new();
        for (door, off, _) in houses {
            if count >= max {
                break;
            }
            let free: Vec<(u64, [f64; 3])> =
                scan.guards.iter().filter(|g| g.2 && !taken.contains(&g.0) && !gave_up.contains(&(g.0, door)) && self.vox_warden_free(g.0)).map(|g| (g.0, g.1)).collect();
            // (no free guard within range of this door: a farther house may still have one)
            let Some(guard) = pick_guard(&free, door) else { continue };
            let Some((cell, alt)) = self.vox_warden_cells(door, off) else { continue };
            let w = Warden { guard, vid, door, cell, alt, out: (-f64::from(off.0), -f64::from(off.1)), since: now, seen: now, child_seen: now, monster_seen: now };
            if let Some(vox) = self.vox.as_mut() {
                vox.rt.warden.posts.push(w);
                vox.rt.warden.set += 1;
            }
            taken.push(guard);
            count += 1;
        }
    }

    /// The villagers (children, on-duty guards) and monsters around a village (centre `c`, radius `r`).
    /// `ri`: the VOX record of the village: only its own guards count, and no patrol (a night patrol is out on its own errand).
    fn vox_warden_scan(&self, cfg: &VoxConfig, ri: Option<usize>, c: (i32, i32, i32), r: i32) -> Scan {
        let (cx, cy, cz) = (f64::from(c.0), f64::from(c.1), f64::from(c.2));
        let lim = f64::from(r.max(16)) + 16.0;
        let rr = lim + 8.0;
        let b = Aabb::new(cx - rr, cy - 12.0, cz - rr, cx + rr, cy + 12.0, cz + rr);
        let mut s = Scan::default();
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            let Entity::PathMob(m) = en else { return };
            if m.kind != MobKind::Villager || m.base.removed || m.living.health <= 0.0 {
                return;
            }
            let p = [m.base.x, m.base.y, m.base.z];
            if m.age < 0 {
                s.children.push(p);
            } else if horiz((p[0], p[2]), (cx, cz)) <= lim && m.vil.vox.as_deref().is_some_and(|v| on_duty_guard(cfg, v) && !self.vox_out_on_patrol(cfg, v))
                && ri.is_some()
                && self.vox_rec_of_villager(&m.vil) == ri
            {
                s.guards.push((id, p, m.mob.attack_target.is_none()));
            }
        });
        self.for_each_in_box_of(&b, section_class::MONSTER, |_, en| {
            let Entity::PathMob(m) = en else { return };
            if !m.base.removed && m.living.health > 0.0 && super::super::targets::is_monster_kind(m.kind) {
                s.monsters.push([m.base.x, m.base.y, m.base.z]);
            }
        });
        s
    }

    /// Whether guard `id` may become a warden or a rally member: no post, no join, no running stand or wall, no retreat from a creeper.
    pub(in crate::world) fn vox_warden_free(&self, id: u64) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        let now = self.time;
        !vox.rt.warden.posts.iter().any(|w| w.guard == id)
            && !vox.rt.assign.contains_key(&id)
            && !vox.rt.rally.joined.contains_key(&id)
            && !vox.rt.tactics.fights.get(&id).is_some_and(|t| t.stance.pins())
            && !vox.rt.tactics.fights.get(&id).and_then(|f| f.back).is_some_and(|(_, until)| until > now)
    }

    /// Whether guard `id` holds a door now.
    pub(in crate::world) fn vox_is_warden(&self, id: u64) -> bool {
        self.vox.as_ref().is_some_and(|v| v.rt.warden.posts.iter().any(|w| w.guard == id))
    }

    /// The cells a warden of `door` stands in: `(the door's cell, the cell inside it)`. A door cell a guard can stand in: solid below, a door or free air in the two cells.
    fn vox_warden_cells(&mut self, door: [i32; 3], off: (i32, i32)) -> Option<([i32; 3], [i32; 3])> {
        let alt = [door[0] + off.0, door[1], door[2] + off.1];
        let free = |id: i32| id == 0 || matches!(id, 64 | 71) || super::scan::passable(id);
        let (below, feet, head) = (self.vox_block(door[0], door[1] - 1, door[2]), self.vox_block(door[0], door[1], door[2]), self.vox_block(door[0], door[1] + 1, door[2]));
        let door_ok = below > 0 && crate::block::by_id(below).is_some_and(|b| b.is_solid) && free(feet) && free(head);
        let alt_ok = self.vox_step_cell_ok(alt[0], alt[1], alt[2]);
        match (door_ok, alt_ok) {
            (true, _) => Some((door, if alt_ok { alt } else { door })),
            (false, true) => Some((alt, alt)),
            _ => None,
        }
    }

    /// The cell `w` stands in now (the inner one once the walk to the door cell was given up).
    fn vox_warden_stand(&self, w: &Warden) -> [i32; 3] {
        if self.vox_unreach_mask(w.guard) & super::walk::unreach::bit(super::walk::unreach::OTHER) != 0 {
            w.alt
        } else {
            w.cell
        }
    }

    /// The pick of a warden (`guards.rs` `vox_guard_pick`): the cell it holds. `None` for every other guard.
    pub(in crate::world) fn vox_warden_cell(&self, id: u64) -> Option<(i32, i32, i32)> {
        let vox = self.vox.as_ref().filter(|v| !v.rt.warden.posts.is_empty())?;
        let w = vox.rt.warden.posts.iter().find(|w| w.guard == id)?;
        let c = self.vox_warden_stand(w);
        Some((c[0], c[1], c[2]))
    }

    /// The point a warden standing at its cell looks at (`schedule.rs` `vox_goal_tick`, after the goal's own look at its target cell). `None`: not a warden, or not there yet.
    pub(in crate::world) fn vox_warden_gaze(&self, e: &EntityBase) -> Option<(f64, f64, f64)> {
        let vox = self.vox.as_ref().filter(|v| !v.rt.warden.posts.is_empty())?;
        let w = vox.rt.warden.posts.iter().find(|w| w.guard == e.id)?;
        let c = self.vox_warden_stand(w);
        if horiz((e.x, e.z), (f64::from(c[0]) + 0.5, f64::from(c[2]) + 0.5)) > AT_CELL {
            return None;
        }
        Some(gaze_point(c, w.out))
    }

    /// Ends the post of guard `id`.
    fn vox_warden_release(&mut self, id: u64) {
        if let Some(vox) = self.vox.as_mut() {
            vox.rt.warden.posts.retain(|w| w.guard != id);
        }
    }

    /// The pursuit hook of the attack goals (`tactics.rs` `vox_tactics_move`): a warden does not chase a monster far from its door. `true` when it held or walked back
    /// (the goal's own chase is skipped; it still strikes within reach).
    pub(in crate::world) fn vox_warden_leash(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        let Some(w) = self.vox.as_ref().filter(|v| !v.rt.warden.posts.is_empty()).and_then(|v| v.rt.warden.posts.iter().find(|w| w.guard == e.id)).copied() else { return false };
        let Some(tid) = ax.attack_target else { return false };
        let Some((tx, _, tz, _, _, _)) = self.target_body(tid) else { return false };
        // (only a monster that walks at the door: a player is the plain fight, a shooter is not waited for)
        match self.entity_map.get(&tid) {
            Some(Entity::PathMob(m)) if !matches!(m.kind, MobKind::Skeleton | MobKind::Witch) => {}
            _ => return false,
        }
        let c = self.vox_warden_stand(&w);
        let cc = (f64::from(c[0]) + 0.5, f64::from(c[2]) + 0.5);
        if !leash_pulls((e.x, e.z), (tx, tz), cc) {
            return false;
        }
        if horiz((e.x, e.z), cc) <= ARRIVE && (e.y - f64::from(c[1])).abs() < 1.5 {
            nav.path = None;
            return true;
        }
        let to = (cc.0, f64::from(c[1]), cc.1);
        if !self.vox_walk_to(e, l, nav, to, super::guards::COMBAT_SPEED, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
            // no way back to the door: the plain fight, and no post (and not that door again for this guard while the alarm rings)
            if let Some(vox) = self.vox.as_mut() {
                if let Some(w) = vox.rt.warden.posts.iter().find(|p| p.guard == e.id).copied() {
                    if !vox.rt.warden.gave_up.contains(&(w.vid, e.id, w.door)) {
                        vox.rt.warden.gave_up.push((w.vid, e.id, w.door));
                    }
                }
            }
            self.vox_warden_release(e.id);
            return false;
        }
        true
    }
}
