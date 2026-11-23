//! VOX-GUARD-DEFEND-2 (user 2026-11-21): what the guard fight still lost villagers to. Overhaul only (`self.vox` is `None` otherwise, nothing here is reached); no setting
//! (`docs/extensions/villagers/GUARDS-DESIGN.md` section 11, `docs/decisions/pending/vox-guard-defend-2.md`).
//!
//! 1. **Creepers.** Archer guards (a bow kit in the post store) take a creeper as a target and shoot it (`combat.rs` `vox_guard_cands`, `targets.rs` `track_can_target`, `archers.rs`
//!    `vox_bow_now`: at any range, never the sword). Every other guard never runs up to one. VOX-GUARD-FIGHT-3 (playtest 0.7.19 P19-V5, user 2026-11-22): a creeper is a constraint on
//!    a fighting guard's place, never a reason to stop fighting: every guard steps out of a lit fuse ([`KEEP_HISS`], straight back, one cell for the whole fuse) and comes back
//!    ([`World::vox_menace_backoff`] in the pursuit hooks of the attack goals); a guard with no target also keeps [`KEEP`] from an unlit one ([`World::vox_menace_guard_cell`]).
//!    A villager flees a hissing creeper, or one that hunts a villager (`villagers.rs` `FleeZombie`, [`World::vox_menace_flee_creepers`]).
//! 2. **The crater.** A creeper that blows inside a village with a guard of the village near records the blocks it destroys in the village's damage ledger (the sapper's
//!    machinery: `vox_ext/threat/damage.rs`, the masons rebuild them over the next work windows for nothing but their time), but only the blocks of the village's buildings
//!    ([`STRUCT_RADIUS`] of a registered door), never a protected block, at most the ledger's caps. A recorded block drops nothing (the ledger is where it is). Everything else is
//!    the vanilla blast (`explosion.rs` `explosion_damage_blocks`, `mobs.rs` the fuse).
//! 3. **A hostile in a house.** A door-registered house with a monster inside or at its door is *infested*: no villager's pick goes into it (the destination moves to the bell,
//!    `schedule.rs` `vox_pick`, and the vanilla `StayIndoors` skips its door), the village's guards are alerted to it and its monsters come first in a guard's choice
//!    (`combat.rs`, a child's bonus).
//!
//! Cost: one box query per loaded village every [`SCAN_EVERY`] ticks (monsters only, found by the section lists); nothing else runs while no creeper is in a village and no
//! house is infested (a map lookup and an emptiness check). No Random draw anywhere.

use super::super::ai::Navigation;
use super::*;
use crate::vox_ext::threat::damage;
use std::collections::{HashMap, HashSet};

/// Ticks between two looks at the villages' monsters.
pub const SCAN_EVERY: i64 = 10;
/// A guard keeps this far from a creeper (horizontal), and this far from one that hisses (the blast kills inside 6; the fuse is 30 ticks).
pub const KEEP: f64 = 6.5;
pub const KEEP_HISS: f64 = 9.0;
/// The distances a guard backs off by (tried in this order), and the ticks a retreat cell is kept.
pub const BACK_STEPS: [f64; 3] = [7.0, 5.0, 9.0];
pub const BACK_KEEP_TICKS: i64 = 30;
/// A retreat cell must be this much further from the creeper than the guard is.
pub const BACK_GAIN: f64 = 2.5;
/// A creeper blast is recorded when a guard of the village is within this many blocks of it.
pub const BLAST_GUARD: f64 = 24.0;
/// A block is part of a village structure when it is within this many blocks (horizontal) and `STRUCT_DY` (vertical) of a door of the village.
pub const STRUCT_RADIUS: f64 = 9.0;
pub const STRUCT_DY: i32 = 10;
/// A house is infested when a monster is within `HOUSE_INSIDE` of its interior point (2.5 blocks inside its door) or `HOUSE_DOOR` of its door; a villager's destination is in
/// the house when it is within `HOUSE_ZONE` of that point.
pub const HOUSE_INSIDE: f64 = 4.5;
pub const HOUSE_DOOR: f64 = 2.5;
pub const HOUSE_ZONE: f64 = 5.5;
pub const HOUSE_DY: f64 = 3.0;
/// How far past the door plane (toward the inside, blocks) a monster must be to count: in the doorway itself (`HOUSE_DOORWAY`) or in the room (`HOUSE_SIDE`).
pub const HOUSE_SIDE: f64 = 0.3;
pub const HOUSE_DOORWAY: f64 = -0.3;
/// Ticks between two alerts for one infested house.
pub const HOUSE_ALERT_EVERY: i64 = 100;

/// A village door: (its block, the interior point, the indoors offset).
type DoorPoint = ([i32; 3], [f64; 3], (f64, f64));

/// An infested house's alert: (the vanilla village, its door, the cell of the monster).
type Alert = (usize, [i32; 3], (i32, i32, i32));

/// A creeper in a village.
#[derive(Clone, Copy, Debug)]
pub struct Creeper {
    pub id: u64,
    pub pos: [f64; 3],
    /// Its fuse is burning.
    pub hiss: bool,
    /// It is after a villager (or a guard).
    pub hunts: bool,
}

/// A house with a monster in it or at its door.
#[derive(Clone, Copy, Debug)]
pub struct House {
    pub door: [i32; 3],
    /// The interior point (2.5 blocks inside the door) the zone is measured from.
    pub inside: [f64; 3],
}

/// The blast being recorded: the village record, and its doors (the structures).
#[derive(Clone, Debug, Default)]
pub struct Blast {
    pub vi: usize,
    pub doors: Vec<[i32; 3]>,
}

/// `VoxRuntime.menace` (never saved).
#[derive(Clone, Debug, Default)]
pub struct MenaceRt {
    /// The A/B switch of the tests: everything here behaves as before the change.
    pub off: bool,
    pub creepers: Vec<Creeper>,
    pub houses: Vec<House>,
    /// The monsters inside or at an infested house.
    pub house_mobs: HashSet<u64>,
    /// Guard -> (the cell it backs off to, until).
    pub back: HashMap<u64, ([i32; 3], i64)>,
    pub blast: Option<Blast>,
    /// House door -> the world time of its last alert.
    pub alerted: HashMap<[i32; 3], i64>,
    /// What the tests read: blocks recorded from creeper blasts, back-off steps taken, villager picks moved out of a house.
    pub recorded: u64,
    pub backoffs: u64,
    pub diverted: u64,
}

fn horiz(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The point 2.5 blocks inside a door.
fn inside_of(x: i32, y: i32, z: i32, ox: i32, oz: i32) -> [f64; 3] {
    [f64::from(x) + 0.5 + f64::from(ox) * 2.5, f64::from(y), f64::from(z) + 0.5 + f64::from(oz) * 2.5]
}

/// The unit direction away from `threat` (`from` itself is the zero vector: east), turned by `turn` radians.
pub fn away(from: (f64, f64), threat: (f64, f64), turn: f64) -> (f64, f64) {
    let (dx, dz) = (from.0 - threat.0, from.1 - threat.1);
    let len = dx.hypot(dz);
    let (ux, uz) = if len < 1.0e-6 { (1.0, 0.0) } else { (dx / len, dz / len) };
    (ux * turn.cos() - uz * turn.sin(), ux * turn.sin() + uz * turn.cos())
}

impl World {
    /// Whether the guards' creeper rules and the rest of this file are on (the overhaul's guards part, no A/B switch).
    pub(in crate::world) fn vox_menace_on(&self) -> bool {
        self.vox.as_ref().is_some_and(|v| v.cfg.parts.guards && !v.rt.menace.off)
    }

    /// The scan (`vox_tick`, every `SCAN_EVERY` ticks): the creepers in the villages, the infested houses and their alerts.
    pub(in crate::world) fn vox_menace_tick(&mut self) {
        let now = self.time;
        if now % SCAN_EVERY != 0 || !self.vox_menace_on() {
            return;
        }
        let mut creepers: Vec<Creeper> = Vec::new();
        let mut houses: Vec<House> = Vec::new();
        let mut mobs: HashSet<u64> = HashSet::new();
        let mut alerts: Vec<Alert> = Vec::new();
        for &a in &self.villages.list {
            let v = &self.villages.arena[a];
            let (c, r) = (v.center, f64::from(v.radius.max(16)));
            if !self.is_chunk_loaded_at(c.0 >> 4, c.2 >> 4) {
                continue;
            }
            // (VOX-GUARD-FIGHT-3: as far as a guard goes after a monster or is led by a creeper hunting it: its longest detection range)
            let (cx, cy, cz, rr) = (f64::from(c.0), f64::from(c.1), f64::from(c.2), r + super::combat::DETECT_MAX);
            let doors: Vec<DoorPoint> = v.doors.iter().filter_map(|&d| self.villages.doors.get(d)).map(|d| ([d.x, d.y, d.z], inside_of(d.x, d.y, d.z, d.indoors_offset_x, d.indoors_offset_z), (f64::from(d.indoors_offset_x), f64::from(d.indoors_offset_z)))).collect();
            let b = Aabb::new(cx - rr, cy - 24.0, cz - rr, cx + rr, cy + 24.0, cz + rr);
            let em = &self.entity_map;
            self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.base.removed || m.living.health <= 0.0 || !super::super::targets::is_monster_kind(m.kind) || m.kind == MobKind::Enderman {
                    return;
                }
                let p = [m.base.x, m.base.y, m.base.z];
                if m.kind == MobKind::Creeper {
                    let hiss = m.living.creeper_fuse.is_some() && m.living.creeper_dir > 0;
                    let hunts = m.mob.attack_target.is_some_and(|t| matches!(em.get(&t), Some(Entity::PathMob(o)) if o.kind == MobKind::Villager));
                    creepers.push(Creeper { id, pos: p, hiss, hunts });
                }
                for (door, inside, off) in &doors {
                    // (only a monster on the inside of the door plane: one outside a closed door or on an outer wall is no infestation, the villagers stay in their beds)
                    let dc = [f64::from(door[0]) + 0.5, f64::from(door[1]), f64::from(door[2]) + 0.5];
                    let side = (p[0] - dc[0]) * off.0 + (p[2] - dc[2]) * off.1;
                    let near_inside = side > HOUSE_SIDE && horiz(p, *inside) <= HOUSE_INSIDE && (p[1] - inside[1]).abs() <= HOUSE_DY;
                    let at_door = side > HOUSE_DOORWAY && horiz(p, dc) <= HOUSE_DOOR && (p[1] - dc[1]).abs() <= HOUSE_DY;
                    if near_inside || at_door {
                        if !houses.iter().any(|h| h.door == *door) {
                            houses.push(House { door: *door, inside: *inside });
                            alerts.push((a, *door, (floor_d(p[0]), floor_d(p[1]), floor_d(p[2]))));
                        }
                        mobs.insert(id);
                    }
                }
            });
        }
        creepers.sort_by_key(|c| c.id);
        creepers.dedup_by_key(|c| c.id);
        let mut due: Vec<(usize, (i32, i32, i32))> = Vec::new();
        {
            let Some(vox) = self.vox.as_mut() else { return };
            let m = &mut vox.rt.menace;
            m.creepers = creepers;
            m.houses = houses;
            m.house_mobs = mobs;
            if m.back.len() > 64 {
                m.back.retain(|_, (_, until)| *until > now);
            }
            let open: Vec<[i32; 3]> = m.houses.iter().map(|h| h.door).collect();
            m.alerted.retain(|d, _| open.contains(d));
            for (a, door, cell) in alerts {
                if m.alerted.get(&door).is_none_or(|t| now - *t >= HOUSE_ALERT_EVERY) {
                    m.alerted.insert(door, now);
                    due.push((a, cell));
                }
            }
        }
        for (a, cell) in due {
            self.vox_guard_alert(a, cell);
        }
    }

    // ---------------------------------------------------------------- 1. creepers

    /// Whether the guard `ax` takes creepers as targets: an archer (a bow kit) of the overhaul.
    pub(in crate::world) fn vox_menace_shoots_creepers(&self, ax: &AnimalCtx) -> bool {
        self.vox_menace_on() && ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit && v.flags & crate::vox_ext::types::flag::ARCHER != 0)
    }

    /// The nearest creeper of a village that a guard at `p` must keep out of the blast range of: `(creeper, horizontal distance)`. `lit_only` (a fighting guard, P19-V5): only a
    /// lit fuse counts. The creepers are the scan's; their place and fuse are read now (the scan is up to `SCAN_EVERY` ticks old).
    fn vox_menace_near_creeper(&self, p: [f64; 3], lit_only: bool) -> Option<(Creeper, f64)> {
        let m = &self.vox.as_ref()?.rt.menace;
        m.creepers
            .iter()
            .filter_map(|c| match self.entity_map.get(&c.id) {
                Some(Entity::PathMob(o)) if !o.base.removed && o.living.health > 0.0 => Some(Creeper { pos: [o.base.x, o.base.y, o.base.z], hiss: o.living.creeper_dir > 0, ..*c }),
                _ => None,
            })
            .filter(|c| (c.pos[1] - p[1]).abs() <= 5.0 && (c.hiss || !lit_only))
            .map(|c| (c, horiz(c.pos, p)))
            .filter(|(c, d)| *d < if c.hiss { KEEP_HISS } else { KEEP })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// A standable cell to back off to from the creeper at `threat`, further from it than `from` is by `BACK_GAIN`; the guard's feet cell level. `None`: boxed in.
    fn vox_menace_clear_cell(&mut self, from: [f64; 3], threat: [f64; 3]) -> Option<[i32; 3]> {
        let d0 = horiz(from, threat);
        let fy = floor_d(from[1]);
        for turn in [0.0, 0.7, -0.7, 1.4, -1.4, 2.1, -2.1, std::f64::consts::PI] {
            let dir = away((from[0], from[2]), (threat[0], threat[2]), turn);
            for step in BACK_STEPS {
                let (x, z) = (floor_d(from[0] + dir.0 * step), floor_d(from[2] + dir.1 * step));
                let (px, pz) = (f64::from(x) + 0.5, f64::from(z) + 0.5);
                if ((px - threat[0]).powi(2) + (pz - threat[2]).powi(2)).sqrt() < d0 + BACK_GAIN {
                    continue;
                }
                for dy in [0, -1, 1, -2, 2] {
                    if self.vox_step_cell_ok(x, fy + dy, z) {
                        return Some([x, fy + dy, z]);
                    }
                }
            }
        }
        None
    }

    /// The retreat cell of guard `e` from the creeper `c` (the cell kept `BACK_KEEP_TICKS`, so the guard walks one way).
    fn vox_menace_back_cell(&mut self, e: &EntityBase, c: &Creeper) -> Option<[i32; 3]> {
        let now = self.time;
        if let Some(&(cell, until)) = self.vox.as_ref().and_then(|v| v.rt.menace.back.get(&e.id)) {
            // (one cell for the whole fuse, straight back: a cell picked anew every few ticks from the side turns was an orbit, review R4)
            if until > now && horiz(c.pos, [f64::from(cell[0]) + 0.5, f64::from(cell[1]), f64::from(cell[2]) + 0.5]) >= horiz(c.pos, [e.x, e.y, e.z]) {
                return Some(cell);
            }
        }
        let cell = self.vox_menace_clear_cell([e.x, e.y, e.z], c.pos)?;
        if let Some(v) = self.vox.as_mut() {
            v.rt.menace.back.insert(e.id, (cell, now + BACK_KEEP_TICKS));
            v.rt.menace.backoffs += 1;
        }
        Some(cell)
    }

    /// The pursuit hook of the attack goals (`tactics.rs` `vox_tactics_move`): a guard within blast range of a creeper walks away from it instead of fighting on. `true` when it
    /// moved (the goal's own chase is skipped; it still strikes and shoots from where it is).
    pub(in crate::world) fn vox_menace_backoff(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.menace.creepers.is_empty()) || !self.vox_menace_on() {
            return false;
        }
        let Some((c, _)) = self.vox_menace_near_creeper([e.x, e.y, e.z], true) else { return false };
        let Some(cell) = self.vox_menace_back_cell(e, &c) else { return false };
        let to = (f64::from(cell[0]) + 0.5, f64::from(cell[1]), f64::from(cell[2]) + 0.5);
        // (P19-V2: the step out is the plain navigation to the cell, not the villager walk: its path budget and retry pause left a guard standing at a lit fuse)
        let going = nav.path.as_ref().is_some_and(|p| p.length > 0 && p.nodes.get(p.length as usize - 1) == Some(&(cell[0], cell[1], cell[2])));
        if !going && !self.nav_move_to(e, l, nav, to.0, to.1, to.2, super::guards::COMBAT_SPEED, ax.safe_fall) {
            if let Some(v) = self.vox.as_mut() {
                v.rt.menace.back.remove(&e.id);
            }
            return false;
        }
        true
    }

    /// The pick of a guard with no target (`guards.rs` `vox_guard_pick`): a creeper within blast range sends it to a cell out of it.
    pub(in crate::world) fn vox_menace_guard_cell(&mut self, e: &EntityBase) -> Option<(i32, i32, i32)> {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.menace.creepers.is_empty()) || !self.vox_menace_on() {
            return None;
        }
        let (c, _) = self.vox_menace_near_creeper([e.x, e.y, e.z], false)?;
        let cell = self.vox_menace_back_cell(e, &c)?;
        Some((cell[0], cell[1], cell[2]))
    }

    /// The creepers a villager flees (`villagers.rs`, the `FleeZombie` of the zombie class): a hissing one, or one that hunts a villager, within `range` of the villager.
    pub(in crate::world) fn vox_menace_flee_creepers(&self, e: &EntityBase, range: f64) -> Vec<u64> {
        if !self.vox_menace_on() {
            return Vec::new();
        }
        let Some(m) = self.vox.as_ref().map(|v| &v.rt.menace) else { return Vec::new() };
        m.creepers.iter().filter(|c| (c.hiss || c.hunts) && horiz(c.pos, [e.x, e.y, e.z]) <= range && (c.pos[1] - e.y).abs() <= 3.0).map(|c| c.id).collect()
    }

    // ---------------------------------------------------------------- 2. the crater

    /// A creeper blows at (x, y, z) (`mobs.rs`, before its vanilla explosion): inside a village with a guard of it near, the blocks the blast destroys are recorded
    /// (`vox_menace_blast_record`). `true`: the caller ends it with `vox_menace_blast_end`.
    pub(in crate::world) fn vox_menace_blast_begin(&mut self, x: f64, y: f64, z: f64) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        if !self.vox_menace_on() || !vox.cfg.parts.village_life {
            return false;
        }
        let Some(a) = self.villages.nearest_village(floor_d(x), floor_d(y), floor_d(z), 16) else { return false };
        let Some(vi) = self.vox_rec_of_arena(a) else { return false };
        let doors: Vec<[i32; 3]> = self.villages.arena[a].doors.iter().filter_map(|&d| self.villages.doors.get(d)).map(|d| [d.x, d.y, d.z]).collect();
        if doors.is_empty() {
            return false;
        }
        // a guard of the village (a fight is on) within BLAST_GUARD blocks
        let b = Aabb::new(x - BLAST_GUARD, y - 8.0, z - BLAST_GUARD, x + BLAST_GUARD, y + 8.0, z + BLAST_GUARD);
        let mut guard = false;
        self.for_each_in_box_of(&b, section_class::MOB, |_, en| {
            if let Entity::PathMob(m) = en {
                guard |= m.kind == MobKind::Villager && !m.base.removed && m.living.health > 0.0 && m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit);
            }
        });
        if !guard {
            return false;
        }
        // (nobody repairs without a mason: the blast is vanilla, its blocks drop)
        if !self.vox_menace_has_mason(vi) {
            return false;
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.menace.blast = Some(Blast { vi, doors });
        }
        true
    }

    /// Whether the village record `vi` has a mason: one alive within its radius (+8, as the dawn count), or the dawn count says so.
    fn vox_menace_has_mason(&self, vi: usize) -> bool {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return false };
        if rec.threat.masons > 0 {
            return true;
        }
        let (c, r) = (rec.center, f64::from(rec.radius.max(16) + 8));
        self.entity_map.values().any(|e| {
            let Entity::PathMob(m) = e else { return false };
            let (dx, dz) = (m.base.x - f64::from(c.0), m.base.z - f64::from(c.2));
            m.kind == MobKind::Villager && !m.base.removed && m.living.health > 0.0 && m.age >= 0 && dx * dx + dz * dz <= r * r && m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Mason)
        })
    }

    pub(in crate::world) fn vox_menace_blast_end(&mut self) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.menace.blast = None;
        }
    }

    /// The block `id`/`meta` at (x, y, z) is about to be destroyed by the blast (`explosion.rs`): records it. `true`: recorded, the caller drops no item (the ledger is where the
    /// block is). `false`: not a village structure, protected, the ledger's caps, an upper door half: vanilla.
    pub(in crate::world) fn vox_menace_blast_record(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        let Some(bl) = self.vox.as_ref().and_then(|v| v.rt.menace.blast.as_ref()) else { return false };
        let (vi, near) = (bl.vi, bl.doors.iter().any(|d| ((x - d[0]).pow(2) + (z - d[2]).pow(2)) as f64 <= STRUCT_RADIUS * STRUCT_RADIUS && (y - d[1]).abs() <= STRUCT_DY));
        if !near || damage::upper_door(id, meta) || matches!(id, 46 | 52) || damage::junk(id) || damage::protected(id, self.vox_threat_station(id, x, y, z)) {
            return false;
        }
        let hinge = matches!(id, 64 | 71) && self.get_block(x, y + 1, z) == id && self.get_block_metadata(x, y + 1, z) & 9 == 9;
        let (now, day) = (self.time, self.day_time / 24000);
        let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) else { return false };
        // (a cell still waiting for its repair keeps its first entry; what stands there now is not the original and drops as usual)
        if let Some(old) = rec.threat.ledger.entries.iter().find(|o| o.pos == [x, y, z]) {
            return old.id == id && old.meta == meta && !old.added;
        }
        let event = if rec.threat.act == crate::vox_ext::threat::Act::Idle { day } else { rec.threat.day };
        let mut e = damage::Entry::broken([x, y, z], id, meta, damage::Cause::Blast);
        e.hinge = hinge;
        if !rec.threat.ledger.record(e, event, now) {
            return false;
        }
        self.vox_threat_dirty();
        if let Some(v) = self.vox.as_mut() {
            v.rt.menace.recorded += 1;
        }
        true
    }

    // ---------------------------------------------------------------- 3. a hostile in a house

    /// Whether the cell is in a house with a monster inside or at its door.
    pub(in crate::world) fn vox_menace_house_blocked(&self, cell: (i32, i32, i32)) -> bool {
        let Some(m) = self.vox.as_ref().map(|v| &v.rt.menace) else { return false };
        m.houses.iter().any(|h| horiz(h.inside, [f64::from(cell.0) + 0.5, f64::from(cell.1), f64::from(cell.2) + 0.5]) <= HOUSE_ZONE && (f64::from(cell.1) - h.inside[1]).abs() <= HOUSE_DY)
    }

    /// Whether the vanilla village door `d` leads into an infested house (the `StayIndoors` goal skips it).
    pub(in crate::world) fn vox_menace_door_infested(&self, d: usize) -> bool {
        if !self.vox_menace_on() {
            return false;
        }
        let Some(dr) = self.villages.doors.get(d) else { return false };
        self.vox.as_ref().is_some_and(|v| v.rt.menace.houses.iter().any(|h| h.door == [dr.x, dr.y, dr.z]))
    }

    /// The monsters of an infested house come first in a guard's choice.
    pub(in crate::world) fn vox_menace_house_mob(&self, id: u64) -> bool {
        self.vox.as_ref().is_some_and(|v| v.rt.menace.house_mobs.contains(&id))
    }

    /// `vox_pick`'s filter: a villager (no guard, no bandit) whose pick leads into an infested house, or that stands in one, goes to the bell instead (nobody if there is none).
    pub(in crate::world) fn vox_menace_house_filter(&mut self, e: &EntityBase, ax: &AnimalCtx, r: (u8, (i32, i32, i32))) -> (u8, (i32, i32, i32)) {
        let none = (super::schedule::PHASE_NONE, (0, 0, 0));
        let Some(v) = ax.vil.vox.as_deref() else { return r };
        if matches!(v.prof, Prof::Guard | Prof::Bandit) {
            return r;
        }
        // (the pick leads in, or the villager is in already: it comes out)
        let here = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        if !(self.vox_menace_house_blocked(here) || (r.0 != super::schedule::PHASE_NONE && self.vox_menace_house_blocked(r.1))) {
            return r;
        }
        let Some(cfg) = self.vox.as_ref().map(|w| w.cfg.clone()) else { return r };
        if let Some(w) = self.vox.as_mut() {
            w.rt.menace.diverted += 1;
        }
        let heart = v.bell.map(|b| (b[0], b[1], b[2])).or_else(|| (ax.vil.home_radius >= 0.0).then_some(ax.vil.home));
        match heart {
            Some(h) if !self.vox_menace_house_blocked(h) => self.vox_meet_pick(&cfg, e, v, super::schedule::PHASE_GATHER, h, 0, none),
            _ => none,
        }
    }
}
