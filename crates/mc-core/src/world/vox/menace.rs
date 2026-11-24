//! VOX-GUARD-DEFEND-2 (user 2026-11-21): what the guard fight still lost villagers to. Overhaul only (`self.vox` is `None` otherwise, nothing here is reached); no setting
//! (`docs/extensions/villagers/GUARDS-DESIGN.md` section 11, `docs/decisions/pending/vox-guard-defend-2.md`).
//!
//! 1. **Creepers.** Archer guards (a bow kit in the post store) take a creeper as a target and shoot it (`combat.rs` `vox_guard_cands`, `targets.rs` `track_can_target`, `archers.rs`
//!    `vox_bow_now`: at any range, never the sword). Every other guard never runs up to one. VOX-GUARD-FIGHT-3 (playtest 0.7.19 P19-V5, user 2026-11-22): a creeper is a constraint on
//!    a fighting guard's place, never a reason to stop fighting: every guard steps out of a lit fuse ([`KEEP_HISS`], straight back, one cell for the whole fuse) and comes back
//!    ([`World::vox_menace_backoff`] in the pursuit hooks of the attack goals); a guard with no target also keeps [`KEEP`] from an unlit one (`tactics.rs` `vox_fight_idle_tick`).
//!    A villager flees a hissing creeper, or one that hunts a villager (`villagers.rs` `FleeZombie`, [`World::vox_menace_flee_creepers`]).
//! 2. **The crater.** A creeper that blows inside a village with a guard of the village near records the blocks it destroys in the village's damage ledger (the sapper's
//!    machinery: `vox_ext/threat/damage.rs`, the masons rebuild them over the next work windows for nothing but their time), but only the blocks of the village's buildings
//!    ([`STRUCT_RADIUS`] of a registered door), never a protected block, at most the ledger's caps. A recorded block drops nothing (the ledger is where it is). Everything else is
//!    the vanilla blast (`explosion.rs` `explosion_damage_blocks`, `mobs.rs` the fuse).
//! 3. **A hostile in a house.** A door-registered house with a monster inside or at its door is *infested*: no villager's pick goes into it (the destination moves to the bell,
//!    `schedule.rs` `vox_pick`, and the vanilla `StayIndoors` skips its door), the village's guards are alerted to it and its monsters come first in a guard's choice
//!    (`combat.rs`, a child's bonus).
//!
//! 4. **House safety** (VOX-HOUSE-SAFETY, `docs/decisions/pending/vox-house-safety.md`). A villager in (or bound for) an infested house goes to the nearest *safe* house of its
//!    village ([`World::vox_menace_refuge`]: a door whose room has no monster in it or at its door, none within [`REFUGE_MONSTER`] of its inside point), never to the bell while the
//!    alarm rings, and still out of the house when the bell is blocked. A zombie breaking a village door alerts the guards at once ([`World::vox_menace_door_break`], hook in
//!    `zombies.rs` `break_door_tick`). A villager cornered by a house monster ([`World::vox_menace_cornered_tick`]): an adult strikes it with the item in its hand (1 damage,
//!    knockback, one swing per [`SWING_EVERY`] ticks), a child goes to the far side / upstairs ([`World::vox_menace_far_cell`]), and the two nearest free guards answer the house
//!    first, whatever other side the alert is split over ([`World::vox_menace_dispatch`]).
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
/// VOX-FIGHT-POLISH (A6, P19-V2): a creeper that hunts a guard without a bow kit (nobody of the guard's may strike it) is shaken off: the guard backs off while it is
/// within this many blocks, past the creeper's follow range (16), so the creeper lets it go instead of driving it round the village; then it holds out there.
pub const KEEP_HUNTED: f64 = 18.0;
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

/// A refuge house has no monster within this many blocks of its inside point (or [`REFUGE_DOOR`] of its door).
pub const REFUGE_MONSTER: f64 = 7.0;
pub const REFUGE_DOOR: f64 = 4.0;
/// How far from the villager a refuge door may be, and the ticks a chosen refuge (or far-side cell) is kept.
pub const REFUGE_RANGE: f64 = 56.0;
pub const REFUGE_KEEP: i64 = 100;
pub const FAR_KEEP: i64 = 40;
/// A monster this close (horizontal) to a villager is within its reach; it must have been so for `CORNER_TICKS` ticks (a villager with a way out is far away by then) before it
/// strikes, and strikes once in `SWING_EVERY` ticks for `SWING_DAMAGE`.
pub const CORNER_REACH: f64 = 1.9;
pub const CORNER_TICKS: i64 = 8;
/// A knockback that throws the villager out of reach for up to this many ticks does not restart the count.
pub const CORNER_GRACE: i64 = 40;
pub const SWING_EVERY: i64 = 30;
pub const SWING_DAMAGE: f32 = 1.0;
/// The item of a swing stays in the hand this many ticks after it.
pub const SWING_HELD: i64 = 14;
/// A child answers a monster within this many blocks by going to the far side (when the monster stands between it and the door).
pub const CHILD_FEAR: f64 = 7.0;
/// Free guards sent first to a house alert, and how long such an answer holds (renewed by the next alert).
pub const ANSWERERS: usize = 2;
/// A house alert is answered first only when a villager (no guard) is within this many blocks of the monster's cell.
pub const PROTECT: f64 = 8.0;
pub const ANSWER_KEEP: i64 = HOUSE_ALERT_EVERY * 2;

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
    /// Tests only (the A/B of VOX-HOUSE-SAFETY's parts): no first answer of the two nearest guards / no refuge (the vanilla flight and the bell instead).
    pub no_answer: bool,
    pub no_refuge: bool,
    pub creepers: Vec<Creeper>,
    pub houses: Vec<House>,
    /// The monsters inside or at an infested house.
    pub house_mobs: HashSet<u64>,
    pub blast: Option<Blast>,
    /// House door -> the world time of its last alert.
    pub alerted: HashMap<[i32; 3], i64>,
    /// What the tests read: blocks recorded from creeper blasts, back-off steps taken, villager picks moved out of a house.
    pub recorded: u64,
    pub backoffs: u64,
    pub diverted: u64,
    /// VOX-HOUSE-SAFETY: villager -> (its refuge cell, until); child -> (its far-side cell, until); door -> world time of its last door-break alert; guard -> (the house cell it
    /// answers, until); villager -> (first, last) tick a house monster was within reach; villager -> its last swing; and the counters the tests read.
    pub refuge: HashMap<u64, ([i32; 3], i64)>,
    pub far: HashMap<u64, ([i32; 3], i64)>,
    pub door_alerted: HashMap<[i32; 3], i64>,
    pub answer: HashMap<u64, ((i32, i32, i32), i64)>,
    pub reach: HashMap<u64, (i64, i64)>,
    pub swung: HashMap<u64, i64>,
    pub refuged: u64,
    pub door_breaks: u64,
    pub swings: u64,
    pub fled_far: u64,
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
        if now % SCAN_EVERY != 0 {
            return;
        }
        if !self.vox_menace_on() {
            // (review 1124 #6: no scan, no boards)
            if let Some(v) = self.vox.as_mut() {
                v.rt.combat.boards.clear();
            }
            return;
        }
        let mut creepers: Vec<Creeper> = Vec::new();
        let mut houses: Vec<House> = Vec::new();
        let mut mobs: HashSet<u64> = HashSet::new();
        let mut alerts: Vec<Alert> = Vec::new();
        // (VOX-FIGHT-RB23: each village's monsters, for its threat board)
        let board = super::combat::ab::on(super::combat::ab::BOARD);
        let mut board_mons: Vec<super::board::VillageMons> = Vec::new();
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
            let mut bm: Vec<super::board::Mon> = Vec::new();
            self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
                let Entity::PathMob(m) = en else { return };
                if m.base.removed || m.living.health <= 0.0 || !super::super::targets::is_monster_kind(m.kind) || m.kind == MobKind::Enderman {
                    return;
                }
                let p = [m.base.x, m.base.y, m.base.z];
                if board {
                    bm.push((id, p, m.kind, m.mob.attack_target));
                }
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
            if !bm.is_empty() {
                board_mons.push((a, b, bm));
            }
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
            self.vox_menace_dispatch(a, cell);
        }
        if board {
            self.vox_board_build(board_mons, None);
        }
    }

    // ---------------------------------------------------------------- 1. creepers

    /// Whether the guard `ax` takes creepers as targets: an archer (a bow kit) of the overhaul.
    pub(in crate::world) fn vox_menace_shoots_creepers(&self, ax: &AnimalCtx) -> bool {
        self.vox_menace_on() && ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit && v.flags & crate::vox_ext::types::flag::ARCHER != 0)
    }

    /// The nearest creeper of a village that a guard at `p` must keep out of the blast range of: `(creeper, horizontal distance)`. `lit_only` (a fighting guard, P19-V5): only a
    /// lit fuse counts. The creepers are the scan's; their place and fuse are read now (the scan is up to `SCAN_EVERY` ticks old).
    /// VOX-FIGHT-POLISH: `shaker`: a guard (no bow kit, no target) that keeps [`KEEP_HUNTED`] from a creeper hunting it.
    fn vox_menace_near_creeper(&self, p: [f64; 3], lit_only: bool, shaker: Option<u64>) -> Option<(Creeper, f64)> {
        let m = &self.vox.as_ref()?.rt.menace;
        m.creepers
            .iter()
            .filter_map(|c| match self.entity_map.get(&c.id) {
                Some(Entity::PathMob(o)) if !o.base.removed && o.living.health > 0.0 => {
                    Some((Creeper { pos: [o.base.x, o.base.y, o.base.z], hiss: o.living.creeper_dir > 0, ..*c }, shaker.is_some() && o.mob.attack_target == shaker))
                }
                _ => None,
            })
            .filter(|(c, _)| (c.pos[1] - p[1]).abs() <= 5.0 && (c.hiss || !lit_only))
            .map(|(c, me)| (c, horiz(c.pos, p), me))
            .filter(|(c, d, me)| *d < if c.hiss { KEEP_HISS } else if *me { KEEP_HUNTED } else { KEEP })
            .map(|(c, d, _)| (c, d))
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
        if let Some((cell, until)) = self.vox.as_ref().and_then(|v| v.rt.tactics.fights.get(&e.id)).and_then(|f| f.back) {
            // (one cell for the whole fuse, straight back: a cell picked anew every few ticks from the side turns was an orbit, review R4)
            if until > now && horiz(c.pos, [f64::from(cell[0]) + 0.5, f64::from(cell[1]), f64::from(cell[2]) + 0.5]) >= horiz(c.pos, [e.x, e.y, e.z]) {
                return Some(cell);
            }
        }
        let cell = self.vox_menace_clear_cell([e.x, e.y, e.z], c.pos)?;
        if let Some(v) = self.vox.as_mut() {
            // (VOX-FIGHT-RB1: the step-out is part of the guard's fight record)
            let f = v.rt.tactics.fights.entry(e.id).or_default();
            f.back = Some((cell, now + BACK_KEEP_TICKS));
            f.seen = now;
            v.rt.menace.backoffs += 1;
        }
        Some(cell)
    }

    /// The `Evade` intent of a guard's fight record (`tactics.rs`: the pursuit hook of the attack goals with `lit_only`, the idle executor without): a guard within blast
    /// range of a creeper walks away from it instead of fighting on. `Some(the creeper's feet)` when it moved (the goal's own chase is skipped; it still looks at its target,
    /// strikes and shoots from where it is).
    pub(in crate::world) fn vox_menace_backoff(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx, lit_only: bool) -> Option<[f64; 3]> {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.menace.creepers.is_empty()) || !self.vox_menace_on() {
            return None;
        }
        // (VOX-FIGHT-POLISH: a guard with no target and no bow kit shakes off a creeper that hunts it)
        let shaker = (!lit_only && !self.vox_menace_shoots_creepers(ax) && super::combat::ab::on(super::combat::ab::SHAKE)).then_some(e.id);
        let (c, _) = self.vox_menace_near_creeper([e.x, e.y, e.z], lit_only, shaker)?;
        let cell = self.vox_menace_back_cell(e, &c)?;
        let to = (f64::from(cell[0]) + 0.5, f64::from(cell[1]), f64::from(cell[2]) + 0.5);
        // (P19-V2: the step out is the plain navigation to the cell, not the villager walk: its path budget and retry pause left a guard standing at a lit fuse)
        let going = nav.path.as_ref().is_some_and(|p| p.length > 0 && p.nodes.get(p.length as usize - 1) == Some(&(cell[0], cell[1], cell[2])));
        if !going && !self.nav_move_to(e, l, nav, to.0, to.1, to.2, super::guards::COMBAT_SPEED, ax.safe_fall) {
            if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
                f.back = None;
            }
            return None;
        }
        let now = self.time;
        let shake = shaker.is_some() && !c.hiss && self.vox_menace_hunts(c.id) == Some(e.id);
        if let Some(f) = self.vox.as_mut().and_then(|v| v.rt.tactics.fights.get_mut(&e.id)) {
            f.intent = super::tactics::Intent::Evade;
            f.shake |= shake;
            f.face = Some(([c.pos[0], c.pos[2]], now));
        }
        Some(c.pos)
    }

    /// The entity creeper `id` hunts.
    fn vox_menace_hunts(&self, id: u64) -> Option<u64> {
        match self.entity_map.get(&id) {
            Some(Entity::PathMob(o)) => o.mob.attack_target,
            _ => None,
        }
    }

    /// The nearest live creeper within `r` blocks (horizontal; 5 up or down) of `p` that hunts nobody: its feet (VOX-FIGHT-RB1: the hold of a guard that stepped out of
    /// its range; a creeper that hunts walks in, the guard keeps backing off instead).
    pub(in crate::world) fn vox_menace_creeper_within(&self, p: [f64; 3], r: f64) -> Option<[f64; 3]> {
        let m = &self.vox.as_ref()?.rt.menace;
        m.creepers
            .iter()
            .filter_map(|c| match self.entity_map.get(&c.id) {
                Some(Entity::PathMob(o)) if !o.base.removed && o.living.health > 0.0 && o.mob.attack_target.is_none() => Some([o.base.x, o.base.y, o.base.z]),
                _ => None,
            })
            .filter(|c| (c[1] - p[1]).abs() <= 5.0 && horiz(*c, p) < r)
            .min_by(|a, b| horiz(*a, p).total_cmp(&horiz(*b, p)))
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

    /// `vox_pick`'s filter: a villager (no guard, no bandit) whose pick leads into an infested house, or that stands in one, goes to the nearest safe house instead (VOX-HOUSE-SAFETY);
    /// a child that a monster has cornered goes to the far side; with no safe house the bell, by a quiet day only (never while the alarm rings), and nobody if there is none.
    pub(in crate::world) fn vox_menace_house_filter(&mut self, e: &EntityBase, ax: &AnimalCtx, r: (u8, (i32, i32, i32))) -> (u8, (i32, i32, i32)) {
        let none = (super::schedule::PHASE_NONE, (0, 0, 0));
        let Some(v) = ax.vil.vox.as_deref() else { return r };
        if matches!(v.prof, Prof::Guard | Prof::Bandit) {
            return r;
        }
        // (the pick leads in, or the villager is in already: it comes out)
        let here = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        let inside = self.vox_menace_house_blocked(here);
        if !(inside || (r.0 != super::schedule::PHASE_NONE && self.vox_menace_house_blocked(r.1))) {
            return r;
        }
        let Some(cfg) = self.vox.as_ref().map(|w| w.cfg.clone()) else { return r };
        if let Some(w) = self.vox.as_mut() {
            w.rt.menace.diverted += 1;
        }
        // a child with a monster between it and the door: the far side of the house, upstairs if there is one
        if inside && ax.age < 0 {
            if let Some(c) = self.vox_menace_far_cell(e) {
                return (super::schedule::PHASE_EVENT, c);
            }
        }
        let alarm = self.vox_alarm_here(ax);
        // a villager inside, or the alarm, or one on its way to the refuge it was given (it left the house: its bed is still in the infested one): the nearest safe house first
        let sticky = self.vox.as_ref().and_then(|w| w.rt.menace.refuge.get(&e.id)).is_some_and(|(_, until)| *until > self.time);
        if inside || alarm || sticky {
            if let Some(c) = self.vox_menace_refuge(e, ax) {
                return (super::schedule::PHASE_EVENT, c);
            }
        }
        let heart = v.bell.map(|b| (b[0], b[1], b[2])).or_else(|| (ax.vil.home_radius >= 0.0).then_some(ax.vil.home));
        match heart {
            Some(h) if !alarm && !self.vox_menace_house_blocked(h) => self.vox_meet_pick(&cfg, e, v, super::schedule::PHASE_GATHER, h, 0, none),
            _ => none,
        }
    }

    // ---------------------------------------------------------------- 4. house safety

    /// The positions of the monsters within `r` blocks of `p` (a box query).
    fn vox_menace_monsters_near(&self, p: [f64; 3], r: f64) -> Vec<[f64; 3]> {
        let b = Aabb::new(p[0] - r, p[1] - 12.0, p[2] - r, p[0] + r, p[1] + 12.0, p[2] + r);
        let mut out = Vec::new();
        self.for_each_in_box_of(&b, section_class::MONSTER, |_, en| {
            if let Entity::PathMob(m) = en {
                if !m.base.removed && m.living.health > 0.0 && super::super::targets::is_monster_kind(m.kind) && m.kind != MobKind::Enderman {
                    out.push([m.base.x, m.base.y, m.base.z]);
                }
            }
        });
        out
    }

    /// The cell inside the nearest safe house of the villager's village (the one chosen is kept [`REFUGE_KEEP`] ticks): a registered door whose house is not infested, with no monster
    /// within [`REFUGE_MONSTER`] of its inside point or [`REFUGE_DOOR`] of the door itself. `None`: there is none in reach.
    pub(in crate::world) fn vox_menace_refuge(&mut self, e: &EntityBase, ax: &AnimalCtx) -> Option<(i32, i32, i32)> {
        let now = self.time;
        if self.vox.as_ref()?.rt.menace.no_refuge {
            return None;
        }
        if let Some(&(c, until)) = self.vox.as_ref()?.rt.menace.refuge.get(&e.id) {
            let cell = (c[0], c[1], c[2]);
            if until > now && !self.vox_menace_house_blocked(cell) {
                // (kept while the pick still comes here: the walk and the wait in the refuge last as long as the infestation)
                if let Some(v) = self.vox.as_mut() {
                    v.rt.menace.refuge.insert(e.id, (c, now + REFUGE_KEEP));
                }
                return Some(cell);
            }
        }
        let a = ax.vil.village?;
        let mons = self.vox_menace_monsters_near([e.x, e.y, e.z], REFUGE_RANGE);
        let p = [e.x, e.y, e.z];
        let mut cands: Vec<(f64, [i32; 3], [f64; 3])> = Vec::new();
        {
            let m = &self.vox.as_ref()?.rt.menace;
            for &d in &self.villages.arena.get(a)?.doors {
                let Some(dr) = self.villages.doors.get(d) else { continue };
                let key = [dr.x, dr.y, dr.z];
                let inside = inside_of(dr.x, dr.y, dr.z, dr.indoors_offset_x, dr.indoors_offset_z);
                let dc = [f64::from(dr.x) + 0.5, f64::from(dr.y), f64::from(dr.z) + 0.5];
                let dist = horiz(p, inside);
                if dist > REFUGE_RANGE || (inside[1] - p[1]).abs() > 12.0 || m.houses.iter().any(|h| h.door == key) {
                    continue;
                }
                let near = |q: &[f64; 3]| ((q[1] - inside[1]).abs() <= HOUSE_DY + 1.0) && (horiz(*q, inside) < REFUGE_MONSTER || horiz(*q, dc) < REFUGE_DOOR);
                if mons.iter().any(near) {
                    continue;
                }
                cands.push((dist, key, inside));
            }
        }
        cands.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        for (_, key, inside) in cands {
            let (x, z) = (floor_d(inside[0]), floor_d(inside[2]));
            if self.vox_menace_house_blocked((x, key[1], z)) {
                continue;
            }
            for dy in [0, -1, 1] {
                if self.vox_step_cell_ok(x, key[1] + dy, z) {
                    if let Some(v) = self.vox.as_mut() {
                        v.rt.menace.refuge.insert(e.id, ([x, key[1] + dy, z], now + REFUGE_KEEP));
                        v.rt.menace.refuged += 1;
                        if v.rt.menace.refuge.len() > 256 {
                            v.rt.menace.refuge.retain(|_, (_, u)| *u > now);
                        }
                    }
                    return Some((x, key[1] + dy, z));
                }
            }
        }
        None
    }

    /// Whether the vanilla flight from a zombie (`villagers.rs` `FleeZombie`, a higher priority than the schedule goal: while it runs the pick is never made) gives way to the
    /// house's own answer for a villager standing in an infested house: an adult with the way out free (the monster is not nearer the door than it is) that has a safe house to
    /// go to, a child that has a far side to go to. With the monster between it and the door, or nowhere to go, the villager flees as in vanilla.
    pub(in crate::world) fn vox_menace_flee_yields(&mut self, e: &EntityBase, ax: &AnimalCtx) -> bool {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.menace.houses.is_empty() && !v.rt.menace.house_mobs.is_empty()) || !self.vox_menace_on() {
            return false;
        }
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        if matches!(v.prof, Prof::Guard | Prof::Bandit) {
            return false;
        }
        let here = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        if !self.vox_menace_house_blocked(here) {
            return false;
        }
        if ax.age < 0 {
            return self.vox_menace_far_cell(e).is_some();
        }
        let p = [e.x, e.y, e.z];
        let Some((_, mp, _)) = self.vox_menace_house_mob_near(p, 12.0) else { return false };
        let Some(h) = self.vox.as_ref().and_then(|v| v.rt.menace.houses.iter().filter(|h| horiz(h.inside, p) <= HOUSE_ZONE && (h.inside[1] - p[1]).abs() <= HOUSE_DY).min_by(|a, b| horiz(a.inside, p).total_cmp(&horiz(b.inside, p))).copied()) else { return false };
        let dc = [f64::from(h.door[0]) + 0.5, f64::from(h.door[1]), f64::from(h.door[2]) + 0.5];
        horiz(p, dc) <= horiz(mp, dc) && self.vox_menace_refuge(e, ax).is_some()
    }

    /// The nearest monster of an infested house to `p` (horizontal distance), if one is within `r`.
    fn vox_menace_house_mob_near(&self, p: [f64; 3], r: f64) -> Option<(u64, [f64; 3], f64)> {
        let m = &self.vox.as_ref()?.rt.menace;
        m.house_mobs
            .iter()
            .filter_map(|id| match self.entity_map.get(id) {
                Some(Entity::PathMob(o)) if !o.base.removed && o.living.health > 0.0 => Some((*id, [o.base.x, o.base.y, o.base.z])),
                _ => None,
            })
            .map(|(id, q)| (id, q, horiz(p, q)))
            .filter(|(_, q, d)| *d <= r && (q[1] - p[1]).abs() <= HOUSE_DY)
            .min_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)))
    }

    /// The far-side cell of a child in an infested house with the monster between it and the door: a standable cell of the house's zone (upstairs counts extra) as far as
    /// possible from the monster, kept [`FAR_KEEP`] ticks. `None`: no monster near, the way out is free (the refuge), or no cell.
    pub(in crate::world) fn vox_menace_far_cell(&mut self, e: &EntityBase) -> Option<(i32, i32, i32)> {
        let now = self.time;
        let p = [e.x, e.y, e.z];
        let (_, mp, md) = self.vox_menace_house_mob_near(p, CHILD_FEAR)?;
        let h = self.vox.as_ref()?.rt.menace.houses.iter().filter(|h| horiz(h.inside, p) <= HOUSE_ZONE && (h.inside[1] - p[1]).abs() <= HOUSE_DY).min_by(|a, b| horiz(a.inside, p).total_cmp(&horiz(b.inside, p))).copied()?;
        let dc = [f64::from(h.door[0]) + 0.5, f64::from(h.door[1]), f64::from(h.door[2]) + 0.5];
        // (the way out is free when the child is nearer the door than the monster is)
        if horiz(p, dc) <= horiz(mp, dc) {
            return None;
        }
        if let Some(&(c, until)) = self.vox.as_ref()?.rt.menace.far.get(&e.id) {
            if until > now {
                return Some((c[0], c[1], c[2]));
            }
        }
        let (fx, fy, fz) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        let mut cands: Vec<(f64, i32, i32, i32)> = Vec::new();
        for dx in -6..=6 {
            for dz in -6..=6 {
                for dy in [-1, 0, 1, 2, 3] {
                    let (x, y, z) = (fx + dx, fy + dy, fz + dz);
                    let q = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
                    if horiz(h.inside, q) > HOUSE_ZONE || (q[1] - h.inside[1]).abs() > HOUSE_DY {
                        continue;
                    }
                    let d = horiz(mp, q);
                    if d < md + 1.0 {
                        continue;
                    }
                    cands.push((d + 1.5 * (q[1] - mp[1]).max(0.0), x, y, z));
                }
            }
        }
        cands.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2, a.3).cmp(&(b.1, b.2, b.3))));
        for (_, x, y, z) in cands.into_iter().take(200) {
            if self.vox_step_cell_ok(x, y, z) {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.menace.far.insert(e.id, ([x, y, z], now + FAR_KEEP));
                    v.rt.menace.fled_far += 1;
                    if v.rt.menace.far.len() > 256 {
                        v.rt.menace.far.retain(|_, (_, u)| *u > now);
                    }
                }
                return Some((x, y, z));
            }
        }
        None
    }

    /// The per-tick look of a villager at a monster of an infested house (`eval.rs` `vox_villager_tick`): an adult that has had one within reach for [`CORNER_TICKS`] ticks without
    /// getting away is cornered and strikes it with the item in its hand (its trade's tool; a stick without one): the arm swing, [`SWING_DAMAGE`] and the knockback, once in
    /// [`SWING_EVERY`] ticks. A child, a guard and a bandit never do. Nothing runs without an infested house.
    pub(in crate::world) fn vox_menace_cornered_tick(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &AnimalCtx) {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.menace.house_mobs.is_empty() || !v.rt.menace.swung.is_empty() || !v.rt.menace.reach.is_empty()) || !self.vox_menace_on() {
            return;
        }
        let now = self.time;
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if ax.age < 0 || matches!(v.prof, Prof::Guard | Prof::Bandit) {
            return;
        }
        let prof = v.prof;
        let tool = || ItemStack::new(super::show::held_item(prof).unwrap_or(280), 1, 0);
        // (the item of a swing stays in the hand a moment: the show of the work puts it away every 10 ticks)
        let last = self.vox.as_ref().and_then(|w| w.rt.menace.swung.get(&e.id).copied());
        if last.is_some_and(|t| now - t < SWING_HELD) && l.equipment[0].is_none() {
            l.equipment[0] = Some(tool());
            l.drop_chances[0] = 0.0;
        }
        let Some((target, _, _)) = self.vox_menace_house_mob_near([e.x, e.y, e.z], CORNER_REACH) else {
            if let Some(w) = self.vox.as_mut() {
                if w.rt.menace.reach.get(&e.id).is_some_and(|r| now - r.1 > CORNER_GRACE) {
                    w.rt.menace.reach.remove(&e.id);
                }
                if last.is_some_and(|t| now - t >= SWING_EVERY * 4) {
                    w.rt.menace.swung.remove(&e.id);
                }
            }
            return;
        };
        let Some(w) = self.vox.as_mut() else { return };
        let r = w.rt.menace.reach.entry(e.id).or_insert((now, now));
        if now - r.1 > CORNER_GRACE {
            r.0 = now;
        }
        r.1 = now;
        let since = r.0;
        if now - since < CORNER_TICKS || last.is_some_and(|t| now - t < SWING_EVERY) {
            return;
        }
        if l.equipment[0].is_none() {
            l.equipment[0] = Some(tool());
            l.drop_chances[0] = 0.0;
        }
        if !l.arm_swinging || l.arm_swinging_ticks >= l.arm_swing_duration() / 2 || l.arm_swinging_ticks < 0 {
            l.arm_swinging_ticks = -1;
            l.arm_swinging = true;
            self.entity_notify(EntityEvent::Animation { entity: e.network_id, action: 1 });
        }
        let attacker = super::super::mobs::Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true, looting: 0 };
        self.mob_deal_damage(attacker, target, SWING_DAMAGE);
        if let Some(w) = self.vox.as_mut() {
            let m = &mut w.rt.menace;
            if m.swung.len() > 256 {
                m.swung.retain(|_, t| now - *t < SWING_EVERY * 4);
            }
            if m.reach.len() > 256 {
                m.reach.retain(|_, t| now - t.1 < 600);
            }
            m.swung.insert(e.id, now);
            m.swings += 1;
        }
    }

    /// Whether a villager that is no guard (nor a bandit) stands within [`PROTECT`] blocks of `p` (a box query).
    fn vox_menace_villager_near(&self, p: [f64; 3]) -> bool {
        let b = Aabb::new(p[0] - PROTECT, p[1] - HOUSE_DY, p[2] - PROTECT, p[0] + PROTECT, p[1] + HOUSE_DY, p[2] + PROTECT);
        let mut found = false;
        self.for_each_in_box_of(&b, section_class::MOB, |_, en| {
            if let Entity::PathMob(m) = en {
                if m.kind == MobKind::Villager && !m.base.removed && m.living.health > 0.0 && m.vil.vox.as_deref().is_some_and(|v| v.prof != Prof::Guard && !v.bandit) {
                    found |= horiz([m.base.x, m.base.y, m.base.z], p) <= PROTECT && (m.base.y - p[1]).abs() <= HOUSE_DY;
                }
            }
        });
        found
    }

    /// The two nearest free guards (an adult guard of the village on duty, with no target) answer the house at `cell` first, whatever other side of the village the alert is split
    /// over (`guards.rs` `vox_guard_pick`: the answer comes before the alert's own cell). Called with each house alert and each door-break alert.
    pub(in crate::world) fn vox_menace_dispatch(&mut self, arena: usize, cell: (i32, i32, i32)) {
        let now = self.time;
        let Some(vox) = self.vox.as_ref() else { return };
        if vox.rt.menace.no_answer {
            return;
        }
        let cfg = &vox.cfg;
        let Some(vil) = self.villages.arena.get(arena) else { return };
        let (c, r) = (vil.center, f64::from(vil.radius.max(16)) + 24.0);
        let b = Aabb::new(f64::from(c.0) - r, f64::from(c.1) - 24.0, f64::from(c.2) - r, f64::from(c.0) + r, f64::from(c.1) + 24.0, f64::from(c.2) + r);
        let target = [f64::from(cell.0) + 0.5, f64::from(cell.1), f64::from(cell.2) + 0.5];
        // (they come to the doorstep, two cells outside the nearest door: a guard rushing into the room meets the villagers fleeing out of it in the doorway)
        let go = match self.villages.nearest_door(arena, cell.0, cell.1, cell.2).and_then(|d| self.villages.doors.get(d)) {
            Some(dr) if horiz([f64::from(dr.x) + 0.5, f64::from(dr.y), f64::from(dr.z) + 0.5], target) <= 10.0 => (dr.x - 2 * dr.indoors_offset_x, dr.y, dr.z - 2 * dr.indoors_offset_z),
            _ => cell,
        };
        let mut free: Vec<(f64, u64)> = Vec::new();
        // (somebody to protect: a villager that is no guard within `PROTECT` blocks of the cell; an empty house is the guards' ordinary alert)
        let mut someone = false;
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            let Entity::PathMob(m) = en else { return };
            if m.kind != MobKind::Villager || m.base.removed || m.living.health <= 0.0 {
                return;
            }
            let Some(v) = m.vil.vox.as_deref() else { return };
            if v.prof != Prof::Guard && !v.bandit {
                let p = [m.base.x, m.base.y, m.base.z];
                someone |= horiz(p, target) <= PROTECT && (p[1] - target[1]).abs() <= HOUSE_DY;
            }
            if m.age < 0 || m.vil.village != Some(arena) || m.mob.attack_target.is_some() || v.prof != Prof::Guard || v.bandit {
                return;
            }
            // (armed: on duty, or no duty system)
            if super::duty::duty_applies(cfg, v) && v.duty != crate::vox_ext::types::duty::ON {
                return;
            }
            free.push((horiz([m.base.x, m.base.y, m.base.z], target), id));
        });
        if !someone {
            return;
        }
        free.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some(vox) = self.vox.as_mut() else { return };
        let m = &mut vox.rt.menace;
        if m.answer.len() > 64 {
            m.answer.retain(|_, (_, u)| *u > now);
        }
        // (the guards that answer already keep it; the nearest fill up to ANSWERERS)
        let have: Vec<u64> = m.answer.iter().filter(|(_, (_, u))| *u > now).map(|(id, _)| *id).collect();
        let mut n = 0;
        for (_, id) in free.iter().filter(|(_, id)| have.contains(id)) {
            m.answer.insert(*id, (go, now + ANSWER_KEEP));
            n += 1;
        }
        for (_, id) in &free {
            if n >= ANSWERERS {
                break;
            }
            if !have.contains(id) {
                m.answer.insert(*id, (go, now + ANSWER_KEEP));
                n += 1;
            }
        }
    }

    /// The house cell guard `id` answers now (`vox_guard_pick`, before the alert's own cell).
    pub(in crate::world) fn vox_menace_answer_cell(&self, e: &EntityBase) -> Option<(i32, i32, i32)> {
        let id = e.id;
        let m = &self.vox.as_ref()?.rt.menace;
        if m.answer.is_empty() || m.off {
            return None;
        }
        // (it ends with the infestation: no house with a monster in it, and no door hammered within the keep)
        let open = !m.houses.is_empty() || m.door_alerted.values().any(|t| self.time >= *t && self.time - *t < ANSWER_KEEP);
        // (at the doorstep it has answered: its own alert pick and its target goals go on from there)
        m.answer.get(&id).filter(|(c, until)| *until > self.time && open && horiz([e.x, e.y, e.z], [f64::from(c.0) + 0.5, f64::from(c.1), f64::from(c.2) + 0.5]) > 3.0).map(|(c, _)| *c)
    }

    /// A monster is breaking the door at `door` (`zombies.rs` `break_door_tick`, every 20th tick of its hammering): a village door alerts the guards of its village at the mob's cell
    /// (once in [`HOUSE_ALERT_EVERY`] ticks per door) and the two nearest free guards answer it first.
    pub(in crate::world) fn vox_menace_door_break(&mut self, mob: [f64; 3], door: (i32, i32, i32)) {
        if !self.vox_menace_on() {
            return;
        }
        let Some(d) = self.villages.find_door(door.0, door.1, door.2) else { return };
        let Some(a) = self.villages.list.iter().copied().find(|&v| self.villages.arena[v].doors.contains(&d)) else { return };
        let dr = &self.villages.doors[d];
        let key = [dr.x, dr.y, dr.z];
        let now = self.time;
        // (a hammered door with nobody behind it is no alarm: a villager that is no guard within PROTECT blocks of the door's inside point)
        let inside = inside_of(key[0], key[1], key[2], self.villages.doors[d].indoors_offset_x, self.villages.doors[d].indoors_offset_z);
        if !self.vox_menace_villager_near(inside) {
            return;
        }
        let Some(vox) = self.vox.as_mut() else { return };
        let m = &mut vox.rt.menace;
        if m.door_alerted.get(&key).is_some_and(|t| now >= *t && now - *t < HOUSE_ALERT_EVERY) {
            return;
        }
        if m.door_alerted.len() > 64 {
            m.door_alerted.retain(|_, t| now - *t < HOUSE_ALERT_EVERY);
        }
        m.door_alerted.insert(key, now);
        m.door_breaks += 1;
        let cell = (floor_d(mob[0]), floor_d(mob[1]), floor_d(mob[2]));
        self.vox_guard_alert(a, cell);
        self.vox_menace_dispatch(a, cell);
    }
}
