//! VOX-SCAFFOLD, the world side. Rules and the saved list: `vox_ext/threat/scaffold.rs`. Design: `docs/extensions/villagers/THREATS.md`.
//!
//! No settings (a part of the masons' repair, `parts.village_life`). With the overhaul off nothing here is reached. Nothing draws a Random.
//!
//! The hooks in shared files, each marked `VOX-SCAFFOLD`:
//!  1. `threat.rs` `vox_threat_repair_tick`: first thing, `vox_scaffold_tick` (the mason's whole scaffold life: walk to the column, hop and place,
//!     work from the top, take it away top-down, climb out of a pit; `Normal` = the plain repair).
//!  2. `threat.rs` `vox_threat_repair_wanted` / `vox_threat_repair_pick`: a village with a scaffold list wants a mason even with an empty ledger
//!     (`vox_scaffold_pick`: the highest free block).
//!  3. `schedule.rs` `vox_override_pick`: a mason up on its pillar stays on its job (`vox_scaffold_override`); `vox_goal_tick`: a goal that is not the
//!     repair while a pillar job runs puts the mason safely on the ground (`vox_scaffold_rescue`).
//!  4. `threat.rs` `vox_threat_block_changed`: a block somebody else wrote into a scaffold cell (`vox_scaffold_block_changed`).
//!  5. `threat.rs` `vox_scaffold_prune` (every 20 ticks): `vox_scaffold_stale_tick`, the cleanup nobody is doing: a list in a village with no mason,
//!     or a cell no pillar can be planned for, crumbles top-down (the dirt slumps away, sound and particles). Nothing is ever left behind.

use super::super::ai::{LookControl, Navigation};
use super::schedule::{dist2, PHASE_REPAIR};
use super::threat::repair_reach2;
use super::walk::unreach;
use super::*;
use crate::vox_ext::threat::scaffold as sc;
use crate::vox_ext::types::act;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// To the foot of the column.
    Walk,
    /// Hop and place, one block per hop.
    Build,
    /// On top: the repair (or the removal) is done from here.
    Work,
    /// Take the block under the feet away, one at a time.
    Down,
    /// An escape: off the pillar, out of the pit.
    Out,
}

/// One mason's pillar (runtime; the blocks are on the village's saved list from the moment each is placed).
#[derive(Clone, Copy, Debug)]
pub struct Job {
    /// The cell the mason works at from the top (repair or removal); meaningless for an escape.
    pub target: [i32; 3],
    /// The column: x, the ground feet cell's y, z. The first block goes into this cell.
    pub col: [i32; 3],
    pub want: i32,
    pub placed: i32,
    pub phase: Phase,
    pub last_hop: i64,
    pub hopped: bool,
    pub since: i64,
    pub touched: i64,
    /// An escape from a pit: the cell to walk to at the top.
    pub exit: Option<[i32; 3]>,
}

/// The scaffold's runtime (`ThreatRt::scaf`, never saved).
#[derive(Clone, Debug, Default)]
pub struct ScafRt {
    pub jobs: HashMap<u64, Job>,
    /// The tick a mason was first seen at the bottom of a pit.
    pub stuck: HashMap<u64, i64>,
    /// The scaffold's own block write is running (the block-write hook does not take it for somebody else's).
    pub own: bool,
    /// Per recorded cell: how many pillar plans failed for it (a failure counts once per `FAIL_GAP`) and the tick of the last one.
    pub fails: HashMap<[i32; 3], (u8, i64)>,
    /// Per village id: the tick its list was first seen with no adult mason in the loaded village (reset when one is seen).
    pub unattended: HashMap<i32, i64>,
    /// Per village id: the tick of its last crumbled block.
    pub crumbled_at: HashMap<i32, i64>,
}

/// What the scaffold wants of the mason's tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Not the scaffold's business: the plain repair goes on.
    Normal,
    /// Busy this tick (stand still, work pose).
    Busy,
    /// Walk to this feet position.
    Walk((f64, f64, f64)),
    /// Work pose at the cell (look, arm swing).
    Pose([i32; 3]),
}

fn in_reach(e: &EntityBase, t: [i32; 3]) -> bool {
    dist2(e, f64::from(t[0]) + 0.5, f64::from(t[1]) + 0.5, f64::from(t[2]) + 0.5) <= repair_reach2(e.y, t[1])
}

fn solid_wall(id: i32) -> bool {
    id > 0 && !super::scan::is_door_like(id) && crate::block::by_id(id).is_some_and(|b| b.is_solid)
}

/// A repair from the top of the pillar is given up after this many ticks of the job (the mason comes down: it must sleep at night).
const WORK_CAP_TICKS: i64 = 1200;
const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

impl World {
    // ---------------------------------------------------------------- the lists

    fn scaf_has(&self, ri: usize, p: [i32; 3]) -> bool {
        self.vox.as_ref().and_then(|v| v.villages.get(ri)).is_some_and(|r| r.threat.scaffold.has(p))
    }

    fn scaf_ledger_has(&self, ri: usize, p: [i32; 3]) -> bool {
        self.vox.as_ref().and_then(|v| v.villages.get(ri)).is_some_and(|r| r.threat.ledger.has(p))
    }

    fn scaf_forget(&mut self, p: [i32; 3]) {
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.scaf.fails.remove(&p);
            for r in v.villages.iter_mut() {
                r.threat.scaffold.remove(p);
            }
        }
    }

    /// No pillar could be planned for this cell (twice): the masons leave it alone, it crumbles (`vox_scaffold_stale_tick`).
    fn scaf_failed(&self, p: [i32; 3]) -> bool {
        self.vox.as_ref().is_some_and(|v| v.rt.threat.scaf.fails.get(&p).is_some_and(|(n, _)| *n >= sc::FAIL_MAX))
    }

    /// A failed attempt at a recorded cell (a plan with no column, a walk given up): counted at most once per `FAIL_GAP`.
    pub(in crate::world) fn vox_scaffold_note_fail(&mut self, p: [i32; 3]) {
        let now = self.time;
        if !self.scaf_listed(p) {
            return;
        }
        if let Some(v) = self.vox.as_deref_mut() {
            let f = v.rt.threat.scaf.fails.entry(p).or_insert((0, 0));
            if f.0 == 0 || now - f.1 >= sc::FAIL_GAP {
                *f = (f.0.saturating_add(1), now);
            }
        }
    }

    fn scaf_listed(&self, p: [i32; 3]) -> bool {
        self.vox.as_ref().is_some_and(|v| v.villages.iter().any(|r| r.threat.scaffold.has(p)))
    }

    /// Hook 2: the village's list holds a cell the masons can still work on (one not given up).
    pub(in crate::world) fn vox_scaffold_wanted(&self, ri: usize) -> bool {
        self.vox.as_ref().and_then(|v| v.villages.get(ri)).is_some_and(|r| r.threat.scaffold.cells.iter().any(|c| !self.scaf_failed(*c)))
    }

    /// A block of the scaffold's own: written with the block-write hook told it is ours.
    fn scaf_write(&mut self, p: [i32; 3], id: i32) {
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.scaf.own = true;
        }
        self.set_block_with_metadata(p[0], p[1], p[2], id, 0, 3);
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.scaf.own = false;
        }
    }

    fn scaf_sound(&mut self, p: [i32; 3]) {
        self.entity_notify(EntityEvent::Sound { name: crate::villager_sound::tagged(crate::villager_sound::Kind::Work, "dig.gravel"), x: f64::from(p[0]) + 0.5, y: f64::from(p[1]) + 0.5, z: f64::from(p[2]) + 0.5, volume: 1.0, pitch: 0.9, except: None });
    }

    /// Hook 4: a block was written at (x, y, z). A scaffold cell that no longer holds dirt is somebody else's now (the player broke it or built
    /// there): forgotten, never touched again. Cost: one empty-list check per village per block write.
    pub(in crate::world) fn vox_scaffold_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let Some(vox) = self.vox.as_deref() else { return };
        if vox.rt.threat.scaf.own || vox.villages.iter().all(|r| r.threat.scaffold.is_empty()) {
            return;
        }
        if !vox.villages.iter().any(|r| r.threat.scaffold.has([x, y, z])) {
            return;
        }
        if !sc::is_scaffold_block(self.get_block(x, y, z)) {
            self.scaf_forget([x, y, z]);
        }
    }

    /// The cells of the live pillar jobs (their masons are at work on them: no other mason takes them away).
    fn scaf_owned(&self, p: [i32; 3]) -> bool {
        let now = self.time;
        self.vox.as_ref().is_some_and(|v| {
            v.rt.threat.scaf.jobs.values().any(|j| now - j.touched < sc::JOB_DEAD_TICKS && j.col[0] == p[0] && j.col[2] == p[2] && p[1] >= j.col[1] && p[1] < j.col[1] + j.want)
        })
    }

    fn scaf_hostile(&self, e: &EntityBase) -> bool {
        self.vox_hostile_near((e.x, e.y, e.z), sc::SAFE_RANGE).is_some()
    }

    // ---------------------------------------------------------------- the pick

    /// Hook 2: the scaffold's pick: the highest block of the village's list that no mason works on, nothing above it (top-down), no other mason's
    /// claim on it. Its claim is the mason's for the next `CLAIM_TICKS`.
    pub(in crate::world) fn vox_scaffold_pick(&mut self, e: &EntityBase, ax: &AnimalCtx) -> Option<(u8, (i32, i32, i32))> {
        let now = self.time;
        let ri = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a))?;
        let cells = self.vox.as_ref()?.villages.get(ri)?.threat.scaffold.cells.clone();
        let vox = self.vox.as_ref()?;
        let claims = &vox.rt.threat.claims;
        let claimed = |p: [i32; 3]| claims.get(&p).is_some_and(|(m, until)| *m != e.id && *until > now);
        let skip = |p: [i32; 3]| claimed(p) || cells.contains(&[p[0], p[1] + 1, p[2]]) || self.scaf_owned(p) || self.scaf_failed(p);
        let pos = vox.villages[ri].threat.scaffold.top(&skip)?;
        let vox = self.vox.as_deref_mut()?;
        let rt = &mut vox.rt.threat;
        rt.claims.retain(|p, (m, _)| *m != e.id || *p == pos);
        rt.claims.insert(pos, (e.id, now + damage_claim()));
        Some((PHASE_REPAIR, (pos[0], pos[1], pos[2])))
    }

    /// Hook 3: a mason on its pillar stays on its job, whatever the day's schedule says (the alarm's flight is above this: see the rescue). When
    /// its target is done and another recorded cell is in reach from up here, it goes on with that one.
    pub(in crate::world) fn vox_scaffold_override(&mut self, e: &EntityBase) -> Option<(u8, (i32, i32, i32))> {
        let now = self.time;
        let j = match self.vox.as_ref()?.rt.threat.scaf.jobs.get(&e.id) {
            Some(j) => *j,
            // (L2: a mason with no job - the job is not saved, or was pruned - standing on a listed scaffold block comes down: the descent job)
            None => return self.scaf_resume_descent(e),
        };
        if j.exit.is_some() || j.placed == 0 || !matches!(j.phase, Phase::Build | Phase::Work | Phase::Down) {
            return None;
        }
        let ri = self.vox.as_ref()?.villages.iter().position(|r| r.threat.scaffold.has([j.col[0], j.col[1], j.col[2]]))?;
        let mut t = j.target;
        // (a mason already on its way down goes on down: no new target from up here, or the work phase and the descent would take turns for ever)
        if !self.scaf_target_valid(ri, t) && j.phase != Phase::Down && !self.scaf_hostile(e) {
            if let Some(alt) = self.scaf_alt_target(e, ri) {
                t = alt;
                if let Some(v) = self.vox.as_deref_mut() {
                    v.rt.threat.claims.retain(|p, (m, _)| *m != e.id || *p == alt);
                    v.rt.threat.claims.insert(alt, (e.id, now + damage_claim()));
                    if let Some(jj) = v.rt.threat.scaf.jobs.get_mut(&e.id) {
                        jj.target = alt;
                        jj.phase = if jj.placed >= jj.want { Phase::Work } else { jj.phase };
                    }
                    if let Some(r) = v.villages.get_mut(ri) {
                        r.threat.ledger.set_state(alt, crate::vox_ext::threat::damage::State::InRepair);
                    }
                }
            }
        }
        Some((PHASE_REPAIR, (t[0], t[1], t[2])))
    }

    /// L2: the descent of a mason that stands on a listed scaffold block with no job (after a reload or a chunk unload): a `Down` job on the column under it.
    fn scaf_resume_descent(&mut self, e: &EntityBase) -> Option<(u8, (i32, i32, i32))> {
        if !e.on_ground {
            return None;
        }
        let now = self.time;
        let under = [floor_d(e.x), floor_d(e.y + 1e-3) - 1, floor_d(e.z)];
        if !sc::is_scaffold_block(self.vox_block(under[0], under[1], under[2])) {
            return None;
        }
        let vox = self.vox.as_ref()?;
        let rec = vox.villages.iter().find(|r| r.threat.scaffold.has(under))?;
        // (the column: the listed cells down to the lowest, the ground feet cell of the pillar)
        let mut low = under[1];
        while rec.threat.scaffold.has([under[0], low - 1, under[2]]) {
            low -= 1;
        }
        let height = under[1] - low + 1;
        let job = Job { target: under, col: [under[0], low, under[2]], want: height, placed: height, phase: Phase::Down, last_hop: now, hopped: false, since: now, touched: now, exit: None };
        self.vox.as_deref_mut()?.rt.threat.scaf.jobs.insert(e.id, job);
        Some((PHASE_REPAIR, (under[0], under[1], under[2])))
    }

    fn scaf_target_valid(&mut self, ri: usize, t: [i32; 3]) -> bool {
        self.scaf_ledger_has(ri, t) || (self.scaf_has(ri, t) && sc::is_scaffold_block(self.vox_block(t[0], t[1], t[2])))
    }

    /// Another recorded cell of the village within reach of a mason standing where it is, that no other mason holds and whose footing is not
    /// waiting for a repair of its own; else (the repairs come first) a block of the village's scaffold list in reach: the old pillar's blocks
    /// come away from up here, top-down, so an abandoned pillar costs one pillar of the mason's own, not one per block.
    fn scaf_alt_target(&mut self, e: &EntityBase, ri: usize) -> Option<[i32; 3]> {
        if let Some(p) = self.scaf_alt_repair(e, ri) {
            return Some(p);
        }
        let now = self.time;
        let cells = self.vox.as_ref()?.villages.get(ri)?.threat.scaffold.cells.clone();
        let claims = &self.vox.as_ref()?.rt.threat.claims;
        let claimed = |p: [i32; 3]| claims.get(&p).is_some_and(|(m, until)| *m != e.id && *until > now);
        let skip = |p: [i32; 3]| claimed(p) || cells.contains(&[p[0], p[1] + 1, p[2]]) || !in_reach(e, p) || self.scaf_owned(p);
        let p = self.vox.as_ref()?.villages[ri].threat.scaffold.top(&skip)?;
        sc::is_scaffold_block(self.vox_block(p[0], p[1], p[2])).then_some(p)
    }

    fn scaf_alt_repair(&mut self, e: &EntityBase, ri: usize) -> Option<[i32; 3]> {
        let now = self.time;
        let mut cells: Vec<[i32; 3]> = {
            let vox = self.vox.as_ref()?;
            let rec = vox.villages.get(ri)?;
            rec.threat.ledger.entries.iter().map(|en| en.pos).filter(|p| !vox.rt.threat.claims.get(p).is_some_and(|(m, until)| *m != e.id && *until > now)).collect()
        };
        cells.retain(|p| in_reach(e, *p));
        cells.sort_by_key(|p| (p[1], *p));
        for p in cells {
            let below = [p[0], p[1] - 1, p[2]];
            if self.scaf_ledger_has(ri, below) && crate::vox_ext::threat::damage::junk(self.vox_block(below[0], below[1], below[2])) {
                continue;
            }
            return Some(p);
        }
        None
    }

    // ---------------------------------------------------------------- the plan

    /// The column for a mason that cannot reach `t` from the ground: beside `t` (one or two cells off), on plain ground inside the village if any,
    /// the fewest blocks that bring `t` into the repair reach, never over a field, road, door, bed or workstation, never in a recorded cell,
    /// never beside a column of another job. Returns (the ground feet cell, the blocks to place).
    fn scaf_plan(&mut self, e: &EntityBase, ri: usize, t: [i32; 3]) -> Option<([i32; 3], i32)> {
        let (center, radius) = {
            let r = self.vox.as_ref()?.villages.get(ri)?;
            (r.center, r.radius)
        };
        type Pick = (([i32; 3], i32), (u8, i32, i32, i64));
        let mut best: Option<Pick> = None;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1), (2, 0), (-2, 0), (0, 2), (0, -2)] {
            let (cx, cz) = (t[0] + dx, t[2] + dz);
            if self.scaf_ledger_has(ri, [cx, t[1], cz]) || !sc::cell_free(self.vox_block(cx, t[1], cz)) {
                continue;
            }
            // the ground: the first block that is not free going down from the target's level
            let mut gy = None;
            for y in (t[1] - sc::MAX_H - 2..t[1]).rev() {
                let id = self.vox_block(cx, y, cz);
                if id < 0 {
                    break;
                }
                if sc::cell_free(id) {
                    continue;
                }
                if sc::ground_ok(id) {
                    gy = Some(y + 1);
                }
                break;
            }
            let Some(gy) = gy else { continue };
            if (1..=2).any(|k| self.scaf_ledger_has(ri, [cx, gy + k - 1, cz])) || self.scaf_has(ri, [cx, gy, cz]) {
                continue;
            }
            // no door or gate beside the foot of the column
            let door_near = (-1..=1).any(|ddx: i32| (-1..=1).any(|ddz: i32| (0..2).any(|dy| super::scan::is_door_like(self.vox_block(cx + ddx, gy + dy, cz + ddz)))));
            if door_near {
                continue;
            }
            let mut want = None;
            for k in 1..=sc::MAX_H {
                let feet = gy + k;
                if !(gy..=feet + 1).all(|y| sc::cell_free(self.vox_block(cx, y, cz))) {
                    break;
                }
                let (ddx, ddz, dy) = (f64::from(dx), f64::from(dz), f64::from(feet) - (f64::from(t[1]) + 0.5));
                if ddx * ddx + ddz * ddz + dy * dy <= repair_reach2(f64::from(feet), t[1]) {
                    want = Some(k);
                    break;
                }
            }
            let Some(want) = want else { continue };
            let inside = (cx - center.0).pow(2) + (cz - center.2).pow(2) <= radius * radius;
            let key = (u8::from(!inside), want, dx.abs() + dz.abs(), (dist2(e, f64::from(cx) + 0.5, e.y, f64::from(cz) + 0.5) * 16.0) as i64);
            if best.as_ref().is_none_or(|(_, k)| key < *k) {
                best = Some((([cx, gy, cz], want), key));
            }
        }
        best.map(|(p, _)| p)
    }

    /// The mason stands at the bottom of a pit it cannot climb out of (walls two high on all four sides, open above) for `STUCK_TICKS`: the
    /// pillar that gets it out (the fewest blocks that bring its feet level with a way out) and where it steps out.
    fn scaf_pit(&mut self, e: &EntityBase, ri: usize) -> Option<Job> {
        let now = self.time;
        let (x, y, z) = (floor_d(e.x), floor_d(e.y + 1e-3), floor_d(e.z));
        let enclosed = e.on_ground
            && SIDES.iter().all(|&(dx, dz)| solid_wall(self.vox_block(x + dx, y, z + dz)) && solid_wall(self.vox_block(x + dx, y + 1, z + dz)))
            && (1..=3).all(|dy| super::scan::passable(self.vox_block(x, y + dy, z)));
        let v = self.vox.as_deref_mut()?;
        if !enclosed {
            v.rt.threat.scaf.stuck.remove(&e.id);
            return None;
        }
        let first = *v.rt.threat.scaf.stuck.entry(e.id).or_insert(now);
        if now - first < sc::STUCK_TICKS {
            return None;
        }
        for k in 1..=sc::MAX_H {
            let feet = y + k;
            if (0..=k + 2).any(|dy| (dy > 0 && !sc::cell_free(self.vox_block(x, y + dy, z))) || self.scaf_ledger_has(ri, [x, y + dy, z])) {
                return None;
            }
            for (dx, dz) in SIDES {
                let (nx, nz) = (x + dx, z + dz);
                if solid_wall(self.vox_block(nx, feet - 1, nz)) && super::scan::passable(self.vox_block(nx, feet, nz)) && super::scan::passable(self.vox_block(nx, feet + 1, nz)) {
                    return Some(Job { target: [x, y, z], col: [x, y, z], want: k, placed: 0, phase: Phase::Build, last_hop: 0, hopped: false, since: now, touched: now, exit: Some([nx, feet, nz]) });
                }
            }
        }
        None
    }

    // ---------------------------------------------------------------- the tick

    /// Hook 1: the scaffold's part of the repair tick. `true`: handled (the repair code does not run this tick).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_scaffold_tick(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        look: &mut LookControl,
        ax: &mut AnimalCtx,
        pos: [i32; 3],
        stand: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) -> bool {
        let ri = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a));
        match self.vox_scaffold_step(e, ri, pos, stand) {
            Step::Normal => false,
            Step::Busy => {
                nav.path = None;
                look.look_at(f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 0.5, f64::from(pos[2]) + 0.5, 10.0, 30.0);
                super::show::set_activity(ax, act::WORK);
                true
            }
            Step::Pose(t) => {
                nav.path = None;
                look.look_at(f64::from(t[0]) + 0.5, f64::from(t[1]) + 0.5, f64::from(t[2]) + 0.5, 10.0, 30.0);
                super::show::set_activity(ax, act::WORK);
                if self.time % 10 == 0 {
                    self.entity_notify(EntityEvent::Swing { entity: e.network_id });
                }
                true
            }
            Step::Walk(p) => {
                *timer -= 1;
                if *timer <= 0 || nav.is_done() {
                    *timer = 40;
                    if !self.vox_walk_to(e, l, nav, p, self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                        self.vox_scaffold_note_fail(pos);
                        self.vox_scaffold_drop(e.id);
                        self.vox_unreach_set(e.id, unreach::JOB);
                        if let Some(v) = self.vox.as_mut() {
                            v.rt.threat.claims.remove(&pos);
                        }
                    }
                }
                super::show::set_activity(ax, act::IDLE);
                true
            }
        }
    }

    pub(in crate::world) fn vox_scaffold_drop(&mut self, id: u64) {
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.scaf.jobs.remove(&id);
            v.rt.threat.scaf.stuck.remove(&id);
        }
    }

    /// The state machine of one mason on one target, one tick. Reads and writes the world and the mason's body (position, velocity); never its
    /// navigation (the wrapper walks). Tests drive it directly with a hand-made physics.
    pub(in crate::world) fn vox_scaffold_step(&mut self, e: &mut EntityBase, ri: Option<usize>, pos: [i32; 3], stand: &mut Option<(i32, i32, i32)>) -> Step {
        let Some(ri) = ri else { return Step::Normal };
        let now = self.time;
        let job = self.vox.as_ref().and_then(|v| v.rt.threat.scaf.jobs.get(&e.id).copied());
        let Some(mut j) = job else {
            return self.scaf_start(e, ri, pos, stand);
        };
        j.touched = now;
        let step = self.scaf_run(e, ri, &mut j, pos);
        if let Some(v) = self.vox.as_deref_mut() {
            if v.rt.threat.scaf.jobs.contains_key(&e.id) {
                v.rt.threat.scaf.jobs.insert(e.id, j);
            }
        }
        step
    }

    /// No job yet: the work at a block in reach, an escape from a pit, or a column to build.
    fn scaf_start(&mut self, e: &mut EntityBase, ri: usize, pos: [i32; 3], stand: &mut Option<(i32, i32, i32)>) -> Step {
        let now = self.time;
        let cleanup = self.scaf_has(ri, pos);
        if in_reach(e, pos) {
            if let Some(v) = self.vox.as_deref_mut() {
                v.rt.threat.scaf.stuck.remove(&e.id);
            }
            return if cleanup { self.scaf_break(e, ri, pos) } else { Step::Normal };
        }
        if let Some(j) = self.scaf_pit(e, ri) {
            if let Some(v) = self.vox.as_deref_mut() {
                v.rt.threat.scaf.jobs.insert(e.id, j);
                v.rt.threat.scaf.stuck.remove(&e.id);
            }
            return Step::Busy;
        }
        // (still in a pit, its 60 ticks not up: the plain walk keeps trying; no column elsewhere is built from the bottom of a pit)
        if self.vox.as_ref().is_some_and(|v| v.rt.threat.scaf.stuck.contains_key(&e.id)) {
            return Step::Normal;
        }
        // a stand on the ground that brings the cell into reach: the plain repair (or removal) from there
        let s = match *stand {
            Some(s) => s,
            None => {
                let s = self.vox_threat_repair_stand(e, (pos[0], pos[1], pos[2]), Some(ri));
                *stand = Some(s);
                s
            }
        };
        let (sx, sy, sz) = (f64::from(s.0) + 0.5, f64::from(s.1), f64::from(s.2) + 0.5);
        let d2 = (sx - f64::from(pos[0]) - 0.5).powi(2) + (sy - f64::from(pos[1]) - 0.5).powi(2) + (sz - f64::from(pos[2]) - 0.5).powi(2);
        // (the stand rule's last resort is the target cell itself: a two-high hole is "standable" and is no stand at all)
        // (nor is a stand on top of the wall, more than a step above the mason's own ground: the stand rule's "one above" for a hole in the ground)
        let reachable = s != (pos[0], pos[1], pos[2]) && s.1 <= floor_d(e.y + 1e-3) + 1;
        if reachable && self.vox_step_cell_ok(s.0, s.1, s.2) && d2 <= repair_reach2(sy, pos[1]) {
            return Step::Normal;
        }
        if !e.on_ground || self.scaf_hostile(e) {
            return Step::Normal;
        }
        let Some((col, want)) = self.scaf_plan(e, ri, pos) else {
            // (no column anywhere: counted, after two such tries the masons leave the cell and it crumbles)
            if cleanup {
                self.vox_scaffold_note_fail(pos);
            }
            return Step::Normal;
        };
        let j = Job { target: pos, col, want, placed: 0, phase: Phase::Walk, last_hop: 0, hopped: false, since: now, touched: now, exit: None };
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.scaf.jobs.insert(e.id, j);
        }
        Step::Busy
    }

    fn scaf_run(&mut self, e: &mut EntityBase, ri: usize, j: &mut Job, pos: [i32; 3]) -> Step {
        let now = self.time;
        let id = e.id;
        let escape = j.exit.is_some();
        let (cx, gy, cz) = (j.col[0], j.col[1], j.col[2]);
        let on_col = (e.x - (f64::from(cx) + 0.5)).abs() < 0.9 && (e.z - (f64::from(cz) + 0.5)).abs() < 0.9;
        // a pillar job follows its target while it builds; another target is for the next pick (the override)
        if !escape && matches!(j.phase, Phase::Walk | Phase::Build | Phase::Work) && j.target != pos {
            if j.phase == Phase::Work && in_reach(e, pos) && self.scaf_target_valid(ri, pos) {
                j.target = pos;
            } else if j.phase != Phase::Walk {
                j.phase = Phase::Down;
            }
        }
        match j.phase {
            Phase::Walk => {
                if now - j.since > 600 || !self.scaf_target_valid(ri, j.target) {
                    if now - j.since > 600 {
                        self.vox_scaffold_note_fail(j.target);
                    }
                    self.vox_scaffold_drop(id);
                    return Step::Normal;
                }
                if on_col && e.on_ground && (e.y - f64::from(gy)).abs() < 0.6 {
                    j.phase = Phase::Build;
                    return Step::Busy;
                }
                Step::Walk((f64::from(cx) + 0.5, f64::from(gy), f64::from(cz) + 0.5))
            }
            Phase::Build => {
                if !escape && (!self.scaf_target_valid(ri, j.target) || (now + id as i64) % 10 == 0 && self.scaf_hostile(e)) {
                    j.phase = Phase::Down;
                    return Step::Busy;
                }
                if j.placed >= j.want {
                    j.phase = if escape { Phase::Out } else { Phase::Work };
                    return Step::Busy;
                }
                let cell = [cx, gy + j.placed, cz];
                self.scaf_centre(e, cx, cz);
                e.fall_distance = 0.0;
                if !j.hopped {
                    if !e.on_ground {
                        return Step::Busy;
                    }
                    if (e.y - f64::from(cell[1])).abs() > 0.4 || !on_col {
                        // not where the column says: pushed away or fell
                        j.phase = if escape { Phase::Out } else { Phase::Down };
                        return Step::Busy;
                    }
                    if now - j.last_hop >= sc::HOP_TICKS {
                        e.velocity_y = 0.42;
                        j.hopped = true;
                        j.last_hop = now;
                    }
                    return Step::Busy;
                }
                // in the air: once the feet are above the cell, the block goes under them
                if e.y >= f64::from(cell[1]) + 1.0 + 1e-3 {
                    if !sc::cell_free(self.vox_block(cell[0], cell[1], cell[2])) || self.scaf_ledger_has(ri, cell) {
                        j.phase = if escape { Phase::Out } else { Phase::Down };
                        return Step::Busy;
                    }
                    let body = Aabb::new(f64::from(cell[0]), f64::from(cell[1]), f64::from(cell[2]), f64::from(cell[0] + 1), f64::from(cell[1] + 1), f64::from(cell[2] + 1));
                    if !self.entities_in_box_of(Some(id), &body, crate::world::entities::section_class::PLAYER | crate::world::entities::section_class::MOB).is_empty() {
                        return Step::Busy;
                    }
                    let listed = self.vox.as_deref_mut().and_then(|v| v.villages.get_mut(ri)).is_some_and(|r| r.threat.scaffold.add(cell));
                    if !listed {
                        j.phase = if escape { Phase::Out } else { Phase::Down };
                        return Step::Busy;
                    }
                    self.scaf_write(cell, 3);
                    self.scaf_sound(cell);
                    self.entity_notify(EntityEvent::Swing { entity: e.network_id });
                    j.placed += 1;
                    j.hopped = false;
                } else if e.on_ground && now - j.last_hop > 8 {
                    // the hop did not lift it (a ceiling): try again
                    j.hopped = false;
                }
                Step::Busy
            }
            Phase::Work => {
                // (review: the repair from the top cannot take for ever: after 1200 ticks of the job the mason comes down, so it can sleep)
                if !self.scaf_target_valid(ri, j.target) || !in_reach(e, j.target) || self.scaf_hostile(e) || now - j.since > WORK_CAP_TICKS {
                    j.phase = Phase::Down;
                    return Step::Busy;
                }
                e.fall_distance = 0.0;
                self.scaf_centre(e, cx, cz);
                if self.scaf_has(ri, j.target) {
                    return self.scaf_break(e, ri, j.target);
                }
                Step::Normal
            }
            Phase::Down => {
                if !on_col && e.on_ground {
                    self.vox_scaffold_drop(id);
                    return Step::Normal;
                }
                if !e.on_ground {
                    return Step::Busy;
                }
                let fast = self.scaf_hostile(e);
                let gap = if fast { sc::DOWN_FAST_TICKS } else { sc::DOWN_TICKS };
                let under = [cx, floor_d(e.y + 1e-3) - 1, cz];
                if under[1] < gy {
                    self.vox_scaffold_drop(id);
                    return Step::Normal;
                }
                if now - j.last_hop < gap {
                    return Step::Busy;
                }
                j.last_hop = now;
                let here = self.vox_block(under[0], under[1], under[2]);
                if self.scaf_has(ri, under) && sc::is_scaffold_block(here) {
                    self.scaf_take(under);
                    self.entity_notify(EntityEvent::Swing { entity: e.network_id });
                    return Step::Busy;
                }
                // standing on something that is not ours: the ground, or a block somebody put under the scaffold
                if e.y > f64::from(gy) + 0.6 {
                    self.vox_scaffold_rescue_job(e, j);
                }
                self.vox_scaffold_drop(id);
                Step::Normal
            }
            Phase::Out => {
                let Some(x) = j.exit else { return Step::Normal };
                let near = (e.x - (f64::from(x[0]) + 0.5)).abs() < 0.7 && (e.z - (f64::from(x[2]) + 0.5)).abs() < 0.7;
                if near || now - j.since > 400 {
                    self.vox_scaffold_drop(id);
                    return Step::Normal;
                }
                Step::Walk((f64::from(x[0]) + 0.5, f64::from(x[1]), f64::from(x[2]) + 0.5))
            }
        }
    }

    /// Keeps a mason on the column: a gentle push to its centre.
    fn scaf_centre(&mut self, e: &mut EntityBase, cx: i32, cz: i32) {
        e.velocity_x = ((f64::from(cx) + 0.5 - e.x) * 0.5).clamp(-0.1, 0.1);
        e.velocity_z = ((f64::from(cz) + 0.5 - e.z) * 0.5).clamp(-0.1, 0.1);
    }

    /// Takes a scaffold block away (no drop), forgets it.
    fn scaf_take(&mut self, p: [i32; 3]) {
        let id = self.vox_block(p[0], p[1], p[2]);
        self.scaf_forget(p);
        if sc::is_scaffold_block(id) {
            self.scaf_write(p, 0);
            self.entity_notify(EntityEvent::WorldEvent { event: 2001, x: p[0], y: p[1], z: p[2], data: id, except: None });
        }
    }

    /// The work at a scaffold block in reach: the arm swings, then the block goes (a player's build on top of it is never touched: the block
    /// stays and leaves the list).
    fn scaf_break(&mut self, e: &EntityBase, ri: usize, pos: [i32; 3]) -> Step {
        let now = self.time;
        let started = match self.vox.as_deref_mut() {
            Some(v) => *v.rt.threat.work_from.entry(e.id).or_insert(now),
            None => return Step::Normal,
        };
        if now - started < sc::BREAK_TICKS {
            return Step::Pose(pos);
        }
        let above = self.vox_block(pos[0], pos[1] + 1, pos[2]);
        if above < 0 {
            return Step::Pose(pos);
        }
        if solid_wall(above) && !self.scaf_has(ri, [pos[0], pos[1] + 1, pos[2]]) {
            self.scaf_forget(pos);
        } else {
            self.scaf_take(pos);
        }
        if let Some(v) = self.vox.as_deref_mut() {
            v.rt.threat.work_from.remove(&e.id);
            v.rt.threat.claims.remove(&pos);
        }
        Step::Busy
    }

    // ---------------------------------------------------------------- the rescue

    /// Hook 3: a mason whose goal is not the repair while its pillar job runs (an alarm, a flight): off the pillar at once, safely, and the job
    /// is over; its blocks stay on the village's list for any mason.
    pub(in crate::world) fn vox_scaffold_rescue(&mut self, e: &mut EntityBase) {
        let Some(mut j) = self.vox.as_ref().and_then(|v| v.rt.threat.scaf.jobs.get(&e.id).copied()) else { return };
        if j.exit.is_none() {
            self.vox_scaffold_rescue_job(e, &mut j);
        }
        self.vox_scaffold_drop(e.id);
    }

    fn vox_scaffold_rescue_job(&mut self, e: &mut EntityBase, j: &mut Job) {
        let (cx, gy, cz) = (j.col[0], j.col[1], j.col[2]);
        let near = (e.x - (f64::from(cx) + 0.5)).abs() < 1.2 && (e.z - (f64::from(cz) + 0.5)).abs() < 1.2;
        if !near || e.y <= f64::from(gy) + 0.6 {
            return;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            if self.vox_step_cell_ok(cx + dx, gy, cz + dz) {
                e.set_position(f64::from(cx + dx) + 0.5, f64::from(gy), f64::from(cz + dz) + 0.5);
                e.velocity_x = 0.0;
                e.velocity_y = 0.0;
                e.velocity_z = 0.0;
                e.fall_distance = 0.0;
                return;
            }
        }
    }

    /// Hook 5 (every 20 ticks): the cleanup nobody is doing. In a loaded village a recorded block crumbles away (top-down, one per `CRUMBLE_GAP`, the
    /// break sound and particles, no drop) when the village has had no adult mason for `NO_MASON_TICKS`, or when no mason could be planned a pillar
    /// to it (`FAIL_MAX` tries). A block somebody built on is forgotten and kept, as everywhere. An unloaded village or chunk waits.
    /// Cost with no scaffold anywhere: one empty check per village.
    pub(in crate::world) fn vox_scaffold_stale_tick(&mut self) {
        let now = self.time;
        let Some(vox) = self.vox.as_ref() else { return };
        if vox.villages.iter().all(|r| r.threat.scaffold.is_empty()) {
            let s = &vox.rt.threat.scaf;
            if !s.unattended.is_empty() || !s.fails.is_empty() || !s.crumbled_at.is_empty() {
                if let Some(v) = self.vox.as_deref_mut() {
                    v.rt.threat.scaf.unattended.clear();
                    v.rt.threat.scaf.fails.clear();
                    v.rt.threat.scaf.crumbled_at.clear();
                }
            }
            return;
        }
        for vi in 0..vox.villages.len() {
            let Some((vid, center, radius, cells)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|r| (r.id, r.center, r.radius, r.threat.scaffold.cells.clone())) else { break };
            if cells.is_empty() {
                if let Some(v) = self.vox.as_deref_mut() {
                    v.rt.threat.scaf.unattended.remove(&vid);
                }
                continue;
            }
            if !self.vox_threat_loaded(vi) {
                continue;
            }
            let mut masons = 0;
            self.vox_villagers_in(center, radius, |m| {
                if m.age >= 0 && !m.base.removed && m.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Mason) {
                    masons += 1;
                }
            });
            let Some(vox) = self.vox.as_deref_mut() else { return };
            let rt = &mut vox.rt.threat.scaf;
            let since = if masons > 0 {
                rt.unattended.remove(&vid);
                now
            } else {
                *rt.unattended.entry(vid).or_insert(now)
            };
            let no_mason = masons == 0 && now - since >= sc::NO_MASON_TICKS;
            if rt.crumbled_at.get(&vid).is_some_and(|t| now - *t < sc::CRUMBLE_GAP) {
                continue;
            }
            let loaded: std::collections::HashSet<[i32; 3]> = cells.iter().copied().filter(|c| self.chunks.contains_key(&(c[0] >> 4, c[2] >> 4))).collect();
            let skip = |p: [i32; 3]| cells.contains(&[p[0], p[1] + 1, p[2]]) || !loaded.contains(&p) || self.scaf_owned(p) || !(no_mason || self.scaf_failed(p));
            let Some(p) = self.vox.as_ref().and_then(|v| v.villages[vi].threat.scaffold.top(&skip)) else { continue };
            if let Some(v) = self.vox.as_deref_mut() {
                v.rt.threat.scaf.crumbled_at.insert(vid, now);
                v.rt.threat.claims.remove(&p);
            }
            let above = self.vox_block(p[0], p[1] + 1, p[2]);
            if above < 0 {
                continue;
            }
            if solid_wall(above) {
                // (somebody built on top of it: the block stays, as a mason's own removal would leave it)
                self.scaf_forget(p);
            } else {
                self.scaf_take(p);
            }
        }
    }

    /// Dead jobs (the mason died or left for good) are forgotten; their blocks wait on the list.
    pub(in crate::world) fn vox_scaffold_prune(&mut self) {
        self.vox_scaffold_stale_tick();
        let now = self.time;
        if let Some(v) = self.vox.as_deref_mut() {
            let s = &mut v.rt.threat.scaf;
            if !s.jobs.is_empty() {
                s.jobs.retain(|_, j| now - j.touched < sc::JOB_DEAD_TICKS);
            }
            if !s.stuck.is_empty() {
                s.stuck.retain(|_, t| now - *t < sc::JOB_DEAD_TICKS);
            }
        }
    }
}

fn damage_claim() -> i64 {
    crate::vox_ext::threat::damage::CLAIM_TICKS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::threat::damage;
    use crate::vox_ext::types::tier;
    use crate::vox_ext::{VoxVillage, VoxWorld};
    use std::sync::Arc;

    /// Stone up to y 63 (feet at 64) with a layer of grass (id 2) on top at y 63; a VOX town at (8, 64, 8) radius 16.
    fn world() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..63 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
                blocks[bx << 11 | bz << 7 | 63] = 2;
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(crate::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut vox = VoxWorld::new(Arc::new(VoxConfig::default()));
        vox.villages.push(VoxVillage { id: 1, center: (8, 64, 8), radius: 16, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() });
        w.vox = Some(Box::new(vox));
        w.time = 1_000;
        w.day_time = 24_000 * 20 + 100;
        w
    }

    fn rec(w: &World) -> &VoxVillage {
        &w.vox.as_ref().expect("VOX").villages[0]
    }

    fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32) {
        w.set_block_with_metadata(x, y, z, id, 0, 3);
    }

    /// A mason (a pig's body: the step machine only reads the body) at (x, 64, z) with an id that is not in the world's map.
    fn mason(w: &mut World, x: f64, z: f64) -> EntityBase {
        let mut e = w.new_animal(MobKind::Pig, x, 64.0, z).base;
        e.id = 77;
        e.on_ground = true;
        e
    }

    /// A hand-made physics for one tick: a hop lifts the body above the cell it started in, else it falls to the first solid block.
    fn phys(w: &mut World, e: &mut EntityBase) {
        if e.velocity_y > 0.0 {
            e.y += 1.2;
            e.velocity_y = 0.0;
            e.on_ground = false;
            return;
        }
        let (x, z) = (floor_d(e.x), floor_d(e.z));
        let mut y = floor_d(e.y + 1e-3);
        while y > 1 && w.get_block(x, y - 1, z) <= 0 {
            y -= 1;
        }
        e.y = f64::from(y);
        e.on_ground = true;
    }

    /// A wall 8 high along z = 0 (y 64..=71), x 0..10, with a hole at (5, 70, 0): the mason cannot reach it from the ground.
    fn tall_wall(w: &mut World) {
        for x in 0..10 {
            for y in 64..72 {
                put(w, x, y, 0, 98);
            }
        }
        assert!(w.vox_threat_break(0, 5, 70, 0, damage::Cause::Beaten));
    }

    fn pillar_blocks(w: &mut World) -> usize {
        (64..80).filter(|&y| w.get_block(5, y, 2) == 3 || w.get_block(5, y, -1) == 3 || w.get_block(4, y, 1) == 3 || w.get_block(6, y, 1) == 3 || w.get_block(5, y, 1) == 3).count()
    }

    /// Runs the step machine: `Walk` is a teleport to the walk's end, `Normal` in the work phase does the repair (what the plain code does after
    /// its work time). Returns the ticks used.
    fn run(w: &mut World, e: &mut EntityBase, target: [i32; 3], max: i64) -> i64 {
        let mut stand = None;
        for i in 0..max {
            w.time += 1;
            let step = w.vox_scaffold_step(e, Some(0), target, &mut stand);
            match step {
                Step::Walk(p) => {
                    e.set_position(p.0, p.1, p.2);
                    e.on_ground = true;
                }
                Step::Normal => {
                    let en = rec(w).threat.ledger.entries.iter().find(|en| en.pos == target).copied();
                    match en {
                        Some(en) if w.vox.as_ref().unwrap().rt.threat.scaf.jobs.contains_key(&e.id) => {
                            assert!(w.vox_threat_repair_do(0, en), "repaired from the top");
                        }
                        _ => return i,
                    }
                }
                Step::Busy | Step::Pose(_) => {}
            }
            phys(w, e);
        }
        max
    }

    #[test]
    fn a_hole_seven_high_is_repaired_from_a_dirt_pillar_and_the_scaffold_is_gone() {
        let mut w = world();
        tall_wall(&mut w);
        let mut e = mason(&mut w, 5.5, 3.5);
        let target = [5, 70, 0];
        assert!(!super::in_reach(&e, target));
        let used = run(&mut w, &mut e, target, 4_000);
        assert!(used < 4_000, "the job ends");
        assert_eq!(w.get_block(5, 70, 0), 98, "the hole is repaired");
        assert!(rec(&w).threat.ledger.is_empty());
        assert!(rec(&w).threat.scaffold.is_empty(), "every block taken away: {:?}", rec(&w).threat.scaffold.cells);
        assert_eq!(pillar_blocks(&mut w), 0, "no dirt left in the world");
        assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
        assert!(e.y < 64.5 && e.on_ground, "back on the ground: {}", e.y);
    }

    #[test]
    fn the_pillar_is_built_beside_the_wall_on_the_village_side_with_the_fewest_blocks() {
        let mut w = world();
        tall_wall(&mut w);
        let e = mason(&mut w, 5.5, 3.5);
        let (col, want) = w.scaf_plan(&e, 0, [5, 70, 0]).expect("a column");
        assert_eq!(col[1], 64, "on the ground");
        assert!((1..=sc::MAX_H).contains(&want));
        assert!((col[0] - 5).abs() + col[2].abs() <= 2, "beside the hole's column: {col:?}");
        // a wall too tall for any pillar: no plan, the plain give-up
        for y in 72..90 {
            put(&mut w, 5, y, 0, 98);
        }
        assert!(w.vox_threat_break(0, 5, 88, 0, damage::Cause::Beaten));
        assert!(w.scaf_plan(&e, 0, [5, 88, 0]).is_none());
    }

    #[test]
    fn no_pillar_over_a_field_a_road_or_beside_a_door() {
        let mut w = world();
        tall_wall(&mut w);
        let e = mason(&mut w, 5.5, 3.5);
        // every ground cell of both sides is a field: no column
        for x in 2..9 {
            for z in -3..4 {
                put(&mut w, x, 63, z, 60);
            }
        }
        assert!(w.scaf_plan(&e, 0, [5, 70, 0]).is_none());
        for x in 2..9 {
            for z in -3..4 {
                put(&mut w, x, 63, z, 13);
            }
        }
        assert!(w.scaf_plan(&e, 0, [5, 70, 0]).is_none(), "a road");
        for x in 2..9 {
            for z in -3..4 {
                put(&mut w, x, 63, z, 2);
            }
        }
        assert!(w.scaf_plan(&e, 0, [5, 70, 0]).is_some());
        // a door at the foot of every candidate column
        for x in 2..9 {
            for z in [-2, -1, 1, 2] {
                put(&mut w, x, 64, z, 107);
            }
        }
        assert!(w.scaf_plan(&e, 0, [5, 70, 0]).is_none(), "doors in the way");
    }

    #[test]
    fn a_mason_does_not_build_while_a_hostile_is_near() {
        let mut w = world();
        tall_wall(&mut w);
        let mut e = mason(&mut w, 5.5, 3.5);
        w.entities_ticked = true;
        let z = w.new_animal(MobKind::Zombie, 9.5, 64.0, 9.5);
        w.add_entity_id(Entity::PathMob(Box::new(z))).unwrap();
        let mut stand = None;
        assert_eq!(w.vox_scaffold_step(&mut e, Some(0), [5, 70, 0], &mut stand), Step::Normal, "no job: the plain repair gives up as before");
        assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
        assert!(rec(&w).threat.scaffold.is_empty());
    }

    #[test]
    fn a_mason_in_a_pit_places_dirt_under_itself_to_climb_out_and_the_dirt_is_cleaned_after() {
        let mut w = world();
        // a pit 3 deep (y 61..=63 dug out at (5, z 5)), the mason at the bottom; the target is far away (a hole it cannot reach)
        for y in 61..64 {
            put(&mut w, 5, y, 5, 0);
        }
        let mut e = w.new_animal(MobKind::Pig, 5.5, 61.0, 5.5).base;
        e.id = 77;
        e.on_ground = true;
        let target = [30, 64, 30];
        put(&mut w, 30, 64, 30, 98);
        assert!(w.vox_threat_break(0, 30, 64, 30, damage::Cause::Blast));
        let mut stand = None;
        let mut out = None;
        for i in 0..2_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                out = Some((i, p));
                break;
            }
            phys(&mut w, &mut e);
        }
        let (i, p) = out.expect("it climbs out");
        assert!(i >= sc::STUCK_TICKS, "not at once: it first tries to walk");
        assert!(p.1 >= 63.0, "the way out is level with the ground: {p:?}");
        assert_eq!(rec(&w).threat.scaffold.cells.len(), 3, "the blocks of the climb are on the list: {:?}", rec(&w).threat.scaffold.cells);
        // later the village's masons take it away: top-down, from the edge (a player-style removal in reach)
        e.set_position(p.0, p.1, p.2);
        e.on_ground = true;
        let cell = rec(&w).threat.scaffold.top(&|_| false).unwrap();
        assert_eq!(cell, [5, 63, 5], "the top of the pillar first");
        for _ in 0..3 {
            let top = rec(&w).threat.scaffold.top(&|_| false).unwrap();
            let mut s = None;
            for _ in 0..(sc::BREAK_TICKS + 2) {
                w.time += 1;
                w.vox_scaffold_step(&mut e, Some(0), top, &mut s);
            }
        }
        assert!(rec(&w).threat.scaffold.is_empty());
        assert_eq!((61..64).map(|y| w.get_block(5, y, 5)).collect::<Vec<_>>(), vec![0, 0, 0], "the pit is a pit again");
    }

    #[test]
    fn a_mason_stands_still_in_a_one_deep_dip_and_in_a_house() {
        let mut w = world();
        // one block deep: it steps out; a roofed one-cell room: no pit job
        put(&mut w, 5, 63, 5, 0);
        let mut e = w.new_animal(MobKind::Pig, 5.5, 63.0, 5.5).base;
        e.id = 77;
        e.on_ground = true;
        assert!(w.scaf_pit(&e, 0).is_none());
        w.time += 10_000;
        assert!(w.scaf_pit(&e, 0).is_none());
        for (x, z) in [(4, 5), (6, 5), (5, 4), (5, 6)] {
            for y in 63..65 {
                put(&mut w, x, y, z, 4);
            }
        }
        put(&mut w, 5, 65, 5, 4);
        w.time += 10_000;
        assert!(w.scaf_pit(&e, 0).is_none(), "first sight");
        w.time += 10_000;
        assert!(w.scaf_pit(&e, 0).is_none(), "a roof: no head room to hop");
    }

    #[test]
    fn the_list_survives_a_save_and_another_mason_cleans_up_after_a_reload() {
        let mut w = world();
        tall_wall(&mut w);
        let mut e = mason(&mut w, 5.5, 3.5);
        let target = [5, 70, 0];
        // build until the pillar stands (the job is in its work phase), then the world is saved and loaded: no runtime, the list and the blocks stay
        let mut stand = None;
        for _ in 0..2_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                e.set_position(p.0, p.1, p.2);
                e.on_ground = true;
            }
            phys(&mut w, &mut e);
            if w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).is_some_and(|j| j.phase == Phase::Work) {
                break;
            }
        }
        let n = rec(&w).threat.scaffold.cells.len();
        assert!(n >= 3, "a pillar stands: {n}");
        let saved = rec(&w).threat.encode();
        let loaded = crate::vox_ext::threat::ThreatState::decode(&saved);
        assert_eq!(loaded.scaffold, rec(&w).threat.scaffold);
        w.vox.as_mut().unwrap().villages[0].threat = loaded;
        w.vox.as_mut().unwrap().rt.threat.scaf = ScafRt::default();
        assert_eq!(w.get_block(5, 64, 1).max(w.get_block(5, 64, -1)).max(w.get_block(4, 64, 1)).max(w.get_block(6, 64, 1)), 3, "the dirt is still there");
        // another mason (id 78) cleans up: the pick, then the plain removal top-down
        clean(&mut w, 78);
        assert!(rec(&w).threat.scaffold.is_empty());
        assert_eq!(pillar_blocks(&mut w), 0);
    }

    /// Review (LOW): a repair from the top that never finishes ends after `WORK_CAP_TICKS` of the job: the mason comes down (and can sleep).
    #[test]
    fn a_repair_from_the_top_is_given_up_after_the_cap() {
        let mut w = world();
        tall_wall(&mut w);
        let mut e = mason(&mut w, 5.5, 3.5);
        let target = [5, 70, 0];
        let mut stand = None;
        let mut up = false;
        for _ in 0..2_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                e.set_position(p.0, p.1, p.2);
                e.on_ground = true;
            }
            phys(&mut w, &mut e);
            if w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).is_some_and(|j| j.phase == Phase::Work) {
                up = true;
                break;
            }
        }
        assert!(up, "the pillar stands");
        w.time += WORK_CAP_TICKS + 1;
        let _ = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand);
        let ph = w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).map(|j| j.phase);
        assert!(matches!(ph, Some(Phase::Down) | None), "down after the cap: {ph:?}");
    }

    /// A mason `id` takes the village's whole scaffold away: the highest free block, its work (a pillar of its own if it is out of reach).
    fn clean(w: &mut World, id: u64) {
        let mut m = mason(w, 5.5, 4.5);
        m.id = id;
        for _ in 0..40 {
            let Some(top) = rec(w).threat.scaffold.top(&|p| rec(w).threat.scaffold.has([p[0], p[1] + 1, p[2]])) else { return };
            let used = run_clean(w, &mut m, top);
            assert!(used < 3_000, "the cleanup of {top:?} ends");
        }
        panic!("the cleanup did not end: {:?}", rec(w).threat.scaffold.cells);
    }

    fn run_clean(w: &mut World, e: &mut EntityBase, target: [i32; 3]) -> i64 {
        let mut stand = None;
        for i in 0..3_000 {
            w.time += 1;
            match w.vox_scaffold_step(e, Some(0), target, &mut stand) {
                Step::Walk(p) => {
                    e.set_position(p.0, p.1, p.2);
                    e.on_ground = true;
                }
                Step::Normal if !w.vox.as_ref().unwrap().rt.threat.scaf.jobs.contains_key(&e.id) && !rec(w).threat.scaffold.has(target) => return i,
                Step::Normal => {
                    // out of reach and no column: step up to the block (what a path would do on the ground)
                    e.set_position(f64::from(target[0]) + 1.5, 64.0, f64::from(target[2]) + 0.5);
                }
                _ => {}
            }
            phys(w, e);
            if !rec(w).threat.scaffold.has(target) && !w.vox.as_ref().unwrap().rt.threat.scaf.jobs.contains_key(&e.id) {
                return i;
            }
        }
        3_000
    }

    #[test]
    fn a_block_the_player_put_on_a_scaffold_spot_is_kept() {
        let mut w = world();
        // a short pillar by hand: three dirt blocks on the list
        for y in 64..67 {
            assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([4, y, 4]));
            w.scaf_write([4, y, 4], 3);
        }
        // the player replaces the middle one with stone, breaks the bottom one, puts a torch on the top one's side: only the stone and the break matter
        put(&mut w, 4, 65, 4, 98);
        put(&mut w, 4, 64, 4, 0);
        assert_eq!(rec(&w).threat.scaffold.cells, vec![[4, 66, 4]], "forgotten: the player's block and the broken one");
        // the dirt on top of the player's stone is taken away (it is still scaffold); the stone stays
        let mut m = mason(&mut w, 4.5, 6.5);
        clean_one(&mut w, &mut m, [4, 66, 4]);
        assert_eq!(w.get_block(4, 66, 4), 0);
        assert_eq!(w.get_block(4, 65, 4), 98, "the player's stone is never removed");
        // a player's build on the TOP of a scaffold block keeps that block as well
        assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([7, 64, 7]));
        w.scaf_write([7, 64, 7], 3);
        put(&mut w, 7, 65, 7, 5);
        clean_one(&mut w, &mut m, [7, 64, 7]);
        assert_eq!((w.get_block(7, 64, 7), w.get_block(7, 65, 7)), (3, 5), "the player's planks stand on it: nothing is taken");
        assert!(rec(&w).threat.scaffold.is_empty());
    }

    fn clean_one(w: &mut World, m: &mut EntityBase, p: [i32; 3]) {
        let mut stand = None;
        for _ in 0..200 {
            w.time += 1;
            w.vox_scaffold_step(m, Some(0), p, &mut stand);
            if !rec(w).threat.scaffold.has(p) {
                return;
            }
        }
        panic!("not cleaned");
    }

    #[test]
    fn a_job_abandoned_on_the_pillar_puts_the_mason_on_the_ground_and_another_mason_cleans_up() {
        let mut w = world();
        tall_wall(&mut w);
        let mut e = mason(&mut w, 5.5, 3.5);
        let target = [5, 70, 0];
        let mut stand = None;
        for _ in 0..2_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                e.set_position(p.0, p.1, p.2);
                e.on_ground = true;
            }
            phys(&mut w, &mut e);
            if w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).is_some_and(|j| j.placed >= 3) {
                break;
            }
        }
        assert!(e.y > 66.0, "on the pillar");
        // an alarm: the goal is not the repair any more
        w.vox_scaffold_rescue(&mut e);
        assert!(e.y <= 64.01 && e.on_ground, "safely down: {}", e.y);
        assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
        assert!(rec(&w).threat.scaffold.cells.len() >= 3, "the blocks stay on the list");
        // the dead job's cells are free for any mason after the job's time
        w.time += sc::JOB_DEAD_TICKS + 1;
        clean(&mut w, 99);
        assert!(rec(&w).threat.scaffold.is_empty());
        assert_eq!(pillar_blocks(&mut w), 0);
    }

    #[test]
    fn a_mason_up_on_its_pillar_stays_on_its_goal_and_goes_on_with_another_cell_in_reach() {
        let mut w = world();
        tall_wall(&mut w);
        assert!(w.vox_threat_break(0, 6, 70, 0, damage::Cause::Beaten));
        let mut e = mason(&mut w, 5.5, 3.5);
        let target = [5, 70, 0];
        let mut stand = None;
        for _ in 0..2_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                e.set_position(p.0, p.1, p.2);
                e.on_ground = true;
            }
            phys(&mut w, &mut e);
            if w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).is_some_and(|j| j.phase == Phase::Work) {
                break;
            }
        }
        assert_eq!(w.vox_scaffold_override(&e), Some((PHASE_REPAIR, (5, 70, 0))), "up on the pillar: the job goes on");
        let en = rec(&w).threat.ledger.entries.iter().find(|en| en.pos == target).copied().unwrap();
        assert!(w.vox_threat_repair_do(0, en));
        assert_eq!(w.vox_scaffold_override(&e), Some((PHASE_REPAIR, (6, 70, 0))), "the next hole is in reach from up here");
        assert_eq!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs[&e.id].target, [6, 70, 0]);
        // the other mason (id 5) is not given a job it does not have
        let other = w.new_animal(MobKind::Pig, 5.5, 64.0, 3.5).base;
        assert!(w.vox_scaffold_override(&other).is_none());
    }

    #[test]
    fn the_hook_and_the_pick_do_nothing_without_a_scaffold_and_the_overhaul_off() {
        let mut w = world();
        w.vox_scaffold_block_changed(1, 64, 1);
        w.vox_scaffold_prune();
        w.vox = None;
        w.vox_scaffold_block_changed(1, 64, 1);
        w.vox_scaffold_prune();
        let e = w.new_animal(MobKind::Pig, 5.5, 64.0, 3.5).base;
        assert!(w.vox_scaffold_override(&e).is_none());
        let mut e = e;
        w.vox_scaffold_rescue(&mut e);
    }

    // ---------------------------------------------------------------- round 2: the cleanup of an abandoned pillar

    /// The arena village of `world()` (the pick maps an arena to the record) and the context of a villager of it.
    fn village_ctx(w: &mut World) -> AnimalCtx {
        let a = w.villages.new_village();
        w.villages.list.push(a);
        w.villages.arena[a].center = (8, 64, 8);
        w.villages.arena[a].radius = 16;
        let m = w.new_villager(0, 5.5, 64.0, 4.5);
        let mut vil = m.vil.clone();
        vil.village = Some(a);
        AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
    }

    /// A VOX mason villager standing at (x, 64, z) (an entity of the world: the stale tick counts masons).
    fn mason_entity(w: &mut World, x: f64, z: f64) -> u64 {
        let mut m = w.new_villager(0, x, 64.0, z);
        let mut v = crate::vox_ext::VoxVillager::fresh(0);
        v.prof = Prof::Mason;
        m.vil.vox = Some(share(v));
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        w.next_entity_id
    }

    /// The cleaner mason `e` as the schedule drives it: the override (up on a pillar), else its claimed cell, else the pick; the step machine; the
    /// plain walk is a step to the ground stand when that brings the cell into reach. Returns the ticks used (`ticks`: the list is not empty yet).
    fn drive(w: &mut World, e: &mut EntityBase, ax: &AnimalCtx, ticks: i64, most: &mut usize) -> i64 {
        let mut goal: Option<[i32; 3]> = None;
        let mut stand = None;
        for i in 0..ticks {
            if rec(w).threat.scaffold.is_empty() && !w.vox.as_ref().unwrap().rt.threat.scaf.jobs.contains_key(&e.id) {
                return i;
            }
            w.time += 1;
            goal = match w.vox_scaffold_override(e) {
                Some((_, t)) => Some([t.0, t.1, t.2]),
                None => match goal {
                    Some(g) if w.scaf_listed(g) => Some(g),
                    _ => w.vox_scaffold_pick(e, ax).map(|(_, t)| [t.0, t.1, t.2]),
                },
            };
            if let Some(pos) = goal {
                match w.vox_scaffold_step(e, Some(0), pos, &mut stand) {
                    Step::Walk(p) => {
                        e.set_position(p.0, p.1, p.2);
                        e.on_ground = true;
                    }
                    Step::Normal if !w.vox.as_ref().unwrap().rt.threat.scaf.jobs.contains_key(&e.id) => {
                        if let Some(s) = stand {
                            let old = (e.x, e.y, e.z);
                            e.set_position(f64::from(s.0) + 0.5, f64::from(s.1), f64::from(s.2) + 0.5);
                            if !in_reach(e, pos) {
                                e.set_position(old.0, old.1, old.2);
                            }
                        }
                    }
                    _ => {}
                }
            }
            phys(w, e);
            *most = (*most).max(rec(w).threat.scaffold.cells.len());
        }
        ticks
    }

    /// The stage of the first mason's job when its job is abandoned.
    #[derive(Clone, Copy, Debug)]
    enum Stage {
        Building,
        Working,
        Descending,
    }

    /// Mason 77 builds its pillar towards the hole at (5, 70, 0) up to `stage`; returns its body.
    fn build_until(w: &mut World, stage: Stage) -> EntityBase {
        tall_wall(w);
        let mut e = mason(w, 5.5, 3.5);
        let target = [5, 70, 0];
        let mut stand = None;
        for _ in 0..3_000 {
            w.time += 1;
            if let Step::Walk(p) = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand) {
                e.set_position(p.0, p.1, p.2);
                e.on_ground = true;
            }
            phys(w, &mut e);
            let j = w.vox.as_ref().unwrap().rt.threat.scaf.jobs.get(&e.id).copied();
            let Some(j) = j else { continue };
            match stage {
                Stage::Building if j.placed >= 3 && j.phase == Phase::Build => break,
                Stage::Working if j.phase == Phase::Work => break,
                Stage::Descending if j.phase == Phase::Work => {
                    // the work is given up (the cap): the descent starts and takes its first block
                    w.time += WORK_CAP_TICKS + 1;
                    for _ in 0..40 {
                        w.time += 1;
                        let _ = w.vox_scaffold_step(&mut e, Some(0), target, &mut stand);
                        phys(w, &mut e);
                        if rec(w).threat.scaffold.cells.len() < j.want as usize {
                            return e;
                        }
                    }
                    panic!("no descent");
                }
                _ => {}
            }
        }
        assert!(e.y > 65.0, "up on the pillar ({stage:?}): {}", e.y);
        e
    }

    /// How the first mason's job ends.
    #[derive(Clone, Copy, Debug)]
    enum Ending {
        /// A goal that is not the repair (an alarm, the day's schedule, a flight): `vox_scaffold_rescue`. A siege's start is this too.
        JobChange,
        /// The world is saved and loaded: the runtime is gone, the mason is on the ground.
        Reload,
        /// The mason dies on the pillar: nobody drops its job, it is pruned when dead.
        Death,
    }

    #[test]
    fn an_abandoned_pillar_is_taken_away_by_another_mason_whatever_stage_and_ending() {
        for stage in [Stage::Building, Stage::Working, Stage::Descending] {
            for ending in [Ending::JobChange, Ending::Reload, Ending::Death] {
                let mut w = world();
                let mut e = build_until(&mut w, stage);
                let listed = rec(&w).threat.scaffold.cells.len();
                assert!(listed >= 2, "{stage:?}/{ending:?}: a pillar stands ({listed})");
                match ending {
                    Ending::JobChange => w.vox_scaffold_rescue(&mut e),
                    Ending::Reload => {
                        let saved = rec(&w).threat.encode();
                        w.vox.as_mut().unwrap().villages[0].threat = crate::vox_ext::threat::ThreatState::decode(&saved);
                        w.vox.as_mut().unwrap().rt.threat.scaf = ScafRt::default();
                    }
                    Ending::Death => {
                        w.time += sc::JOB_DEAD_TICKS + 5;
                        w.vox_scaffold_prune();
                    }
                }
                // (the repair of the hole was done by somebody else)
                put(&mut w, 5, 70, 0, 98);
                assert!(rec(&w).threat.ledger.is_empty());
                w.time += sc::JOB_DEAD_TICKS + 1;
                w.vox_scaffold_prune();
                assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty(), "{stage:?}/{ending:?}: no job left");
                let ax = village_ctx(&mut w);
                let mut m = mason(&mut w, 5.5, 4.5);
                m.id = 99;
                let used = drive(&mut w, &mut m, &ax, 6_000, &mut 0);
                assert!(used < 6_000, "{stage:?}/{ending:?}: the pillar is gone in time: {:?}", rec(&w).threat.scaffold.cells);
                assert_eq!(pillar_blocks(&mut w), 0, "{stage:?}/{ending:?}: no dirt in the world");
                assert!(m.y < 64.5 && m.on_ground, "{stage:?}/{ending:?}: the cleaner is back on the ground: {}", m.y);
                assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
                assert_eq!(w.get_block(5, 70, 0), 98);
            }
        }
    }

    #[test]
    fn the_cleaner_of_a_tall_pillar_builds_one_pillar_of_its_own_not_one_per_block() {
        let mut w = world();
        // a hand-made 8-high pillar on the list, the highest block above the ground reach
        for y in 64..72 {
            assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([5, y, 5]));
            w.scaf_write([5, y, 5], 3);
        }
        let ax = village_ctx(&mut w);
        let mut m = mason(&mut w, 8.5, 4.5);
        m.id = 99;
        let mut most = 0;
        let used = drive(&mut w, &mut m, &ax, 6_000, &mut most);
        assert!(used < 6_000);
        assert!(rec(&w).threat.scaffold.is_empty(), "the pillar is gone: {:?}", rec(&w).threat.scaffold.cells);
        // 8 old blocks plus at most one pillar of 6 of its own (a block per hop): never the O(h^2) dirt of a pillar per block
        assert!(most <= 8 + 6, "the list never held more than the old pillar and one new one: {most}");
        assert_eq!(pillar_blocks(&mut w), 0);
    }

    #[test]
    fn a_village_without_a_mason_loses_its_scaffold_top_down_after_the_wait() {
        let mut w = world();
        for y in 64..68 {
            assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([4, y, 4]));
            w.scaf_write([4, y, 4], 3);
        }
        let t0 = w.time;
        w.vox_scaffold_stale_tick();
        w.time = t0 + sc::NO_MASON_TICKS - 1;
        w.vox_scaffold_stale_tick();
        assert_eq!(rec(&w).threat.scaffold.cells.len(), 4, "not before the wait is over");
        let mut order = Vec::new();
        for _ in 0..4 {
            w.time += sc::CRUMBLE_GAP;
            let before = rec(&w).threat.scaffold.cells.clone();
            w.vox_scaffold_stale_tick();
            // (twice in the same tick: one block per gap)
            w.vox_scaffold_stale_tick();
            let after = &rec(&w).threat.scaffold.cells;
            assert_eq!(after.len(), before.len() - 1, "one block per gap");
            order.push(before.into_iter().find(|c| !after.contains(c)).unwrap()[1]);
        }
        assert_eq!(order, vec![67, 66, 65, 64], "top-down");
        assert_eq!(pillar_blocks_at(&mut w, 4, 4), 0, "the dirt is gone from the world");
        w.vox_scaffold_stale_tick();
        let s = &w.vox.as_ref().unwrap().rt.threat.scaf;
        assert!(s.unattended.is_empty() && s.fails.is_empty() && s.crumbled_at.is_empty(), "the runtime is cleared");
    }

    fn pillar_blocks_at(w: &mut World, x: i32, z: i32) -> usize {
        (60..80).filter(|&y| w.get_block(x, y, z) == 3).count()
    }

    #[test]
    fn a_village_with_a_mason_keeps_its_scaffold_for_him_and_the_wait_starts_when_he_is_gone() {
        let mut w = world();
        for y in 64..67 {
            assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([4, y, 4]));
            w.scaf_write([4, y, 4], 3);
        }
        let id = mason_entity(&mut w, 9.5, 9.5);
        for _ in 0..10 {
            w.time += 2 * sc::NO_MASON_TICKS;
            w.vox_scaffold_stale_tick();
        }
        assert_eq!(rec(&w).threat.scaffold.cells.len(), 3, "a mason lives here: his to clean");
        assert!(w.remove_entity_now(id).is_some());
        w.vox_scaffold_stale_tick();
        w.time += sc::NO_MASON_TICKS - 1;
        w.vox_scaffold_stale_tick();
        assert_eq!(rec(&w).threat.scaffold.cells.len(), 3, "the wait starts when the last mason is gone");
        w.time += 1;
        w.vox_scaffold_stale_tick();
        assert_eq!(rec(&w).threat.scaffold.cells.len(), 2, "then it goes");
    }

    #[test]
    fn the_crumble_never_takes_a_player_block_and_waits_for_an_unloaded_chunk() {
        let mut w = world();
        // a pillar of 3; the player puts planks on the top one, stone in the middle one
        for y in 64..67 {
            assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([4, y, 4]));
            w.scaf_write([4, y, 4], 3);
        }
        put(&mut w, 4, 65, 4, 98);
        put(&mut w, 4, 67, 4, 5);
        assert_eq!(rec(&w).threat.scaffold.cells, vec![[4, 64, 4], [4, 66, 4]], "the player's stone is forgotten");
        // an unloaded chunk (far away): its cell is not touched, nor forgotten
        assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([200, 64, 200]));
        w.vox_scaffold_stale_tick();
        w.time += sc::NO_MASON_TICKS;
        for _ in 0..6 {
            w.time += sc::CRUMBLE_GAP;
            w.vox_scaffold_stale_tick();
        }
        assert_eq!((w.get_block(4, 64, 4), w.get_block(4, 65, 4), w.get_block(4, 66, 4), w.get_block(4, 67, 4)), (3, 98, 3, 5), "a block the player built on stays");
        assert_eq!(rec(&w).threat.scaffold.cells, vec![[200, 64, 200]], "both were let go (the player built on them), the far cell waits");
    }

    #[test]
    fn a_cell_no_pillar_reaches_is_given_up_after_two_tries_and_crumbles_even_with_a_mason_in_town() {
        let mut w = world();
        mason_entity(&mut w, 9.5, 9.5);
        // fields all round: no column can be planned for a floating block high above them
        for x in -8..24 {
            for z in -8..24 {
                put(&mut w, x, 63, z, 60);
            }
        }
        assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add([8, 70, 8]));
        w.scaf_write([8, 70, 8], 3);
        let ax = village_ctx(&mut w);
        let mut m = mason(&mut w, 5.5, 4.5);
        m.id = 99;
        let e = w.new_animal(MobKind::Pig, 5.5, 64.0, 4.5).base;
        assert!(w.vox_scaffold_wanted(0));
        drive(&mut w, &mut m, &ax, 100, &mut 0);
        assert!(!w.scaf_failed([8, 70, 8]), "one try is not enough");
        w.vox_scaffold_stale_tick();
        assert_eq!(w.get_block(8, 70, 8), 3, "a first failure crumbles nothing");
        drive(&mut w, &mut m, &ax, 2 * sc::FAIL_GAP, &mut 0);
        assert!(w.scaf_failed([8, 70, 8]), "two tries are");
        assert!(!w.vox_scaffold_wanted(0), "no mason is called for it any more");
        w.vox.as_deref_mut().unwrap().rt.threat.claims.clear();
        assert!(w.vox_scaffold_pick(&e, &ax).is_none());
        w.time += sc::CRUMBLE_GAP;
        w.vox_scaffold_stale_tick();
        assert_eq!(w.get_block(8, 70, 8), 0, "the dirt slumps away");
        assert!(rec(&w).threat.scaffold.is_empty());
    }

    /// A mason up on its pillar with its target done, and a recorded block beside it in reach: what the override returns (with or without a zombie).
    fn override_with_another_block(zombie: bool) -> (Option<[i32; 3]>, [i32; 3], [i32; 3]) {
        let mut w = world();
        let e = build_until(&mut w, Stage::Working);
        put(&mut w, 5, 70, 0, 98);
        let j = w.vox.as_ref().unwrap().rt.threat.scaf.jobs[&e.id];
        let beside = [floor_d(e.x) + 1, floor_d(e.y + 1e-3), floor_d(e.z)];
        assert!(w.vox.as_deref_mut().unwrap().villages[0].threat.scaffold.add(beside));
        w.scaf_write(beside, 3);
        if zombie {
            let z = w.new_animal(MobKind::Zombie, 9.5, 64.0, 9.5);
            w.entities_ticked = true;
            w.add_entity_id(Entity::PathMob(Box::new(z))).unwrap();
        }
        (w.vox_scaffold_override(&e).map(|(_, t)| [t.0, t.1, t.2]), j.target, beside)
    }

    #[test]
    fn a_mason_on_its_pillar_goes_on_with_a_scaffold_block_in_reach_but_not_while_a_hostile_is_near() {
        let (r, _, beside) = override_with_another_block(false);
        assert_eq!(r, Some(beside), "the old pillar's block in reach is the next work");
        let (r, old, _) = override_with_another_block(true);
        assert_eq!(r, Some(old), "no new target with a monster near: it comes down");
    }

    /// Audit L2: the world is saved and loaded while a mason stands on top of its pillar (the job is runtime only): it comes down by itself, taking the blocks away.
    #[test]
    fn a_mason_left_on_a_pillar_top_by_a_reload_comes_down() {
        for stage in [Stage::Building, Stage::Working] {
            let mut w = world();
            let mut e = build_until(&mut w, stage);
            let listed = rec(&w).threat.scaffold.cells.len();
            assert!(listed >= 2 && e.y > 65.0, "{stage:?}: up on a pillar of {listed}: {}", e.y);
            // (landed on the top block: a saved game has the mason standing)
            phys(&mut w, &mut e);
            let saved = rec(&w).threat.encode();
            w.vox.as_mut().unwrap().villages[0].threat = crate::vox_ext::threat::ThreatState::decode(&saved);
            w.vox.as_mut().unwrap().rt.threat.scaf = ScafRt::default();
            assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
            let ax = village_ctx(&mut w);
            let used = drive(&mut w, &mut e, &ax, 6_000, &mut 0);
            assert!(rec(&w).threat.scaffold.cells.is_empty(), "{stage:?}: the pillar is gone ({used} ticks): y {} left {:?}", e.y, rec(&w).threat.scaffold.cells);
            assert!(e.y < 64.5 && e.on_ground, "{stage:?}: back on the ground: {}", e.y);
            assert_eq!(pillar_blocks(&mut w), 0, "{stage:?}: no dirt left in the world");
            // (the finished job of a mason on the ground is pruned like any)
            w.time += sc::JOB_DEAD_TICKS + 1;
            w.vox_scaffold_prune();
            assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
        }
    }

    /// The same mason on the ground, or on a block that is not on the village's list: no job is made for it.
    #[test]
    fn a_mason_on_the_ground_gets_no_descent_job() {
        let mut w = world();
        tall_wall(&mut w);
        let e = mason(&mut w, 5.5, 3.5);
        assert!(w.vox_scaffold_override(&e).is_none());
        assert!(w.vox.as_ref().unwrap().rt.threat.scaf.jobs.is_empty());
    }
}
