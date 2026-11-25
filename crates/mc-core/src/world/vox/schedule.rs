//! VOX schedule goals (plan 1.2): the one goal `Goal::VoxSchedule` walks a villager to where its day says it should be (work at the claimed
//! workstation, gather at the bell, the evening meal, sleep at the claimed bed) and runs what it does there: the flags the dawn job reads, the farmer's
//! harvest, sharing, breeding. Priority 2 of the villager's goals (in front of the vanilla stay-indoors, which a bedless villager still runs).

use super::places::{AnchorKey, Ask, Claim, Kind, Prio};
use super::plaza::plaza_key;
use super::rules::{self, Activity};
use super::walk::unreach;
use super::*;
use crate::chunk::BlockPos;
use crate::entity::Goal;
use crate::math_helper::floor_d;
use crate::vox_ext::types::flag;
use std::sync::Arc;
use super::super::ai::{LookControl, Navigation};

pub const PHASE_NONE: u8 = 0;
pub const PHASE_WORK: u8 = 1;
pub const PHASE_GATHER: u8 = 2;
pub const PHASE_MEAL: u8 = 3;
pub const PHASE_SLEEP: u8 = 4;
/// Walking to a provisional job claim.
pub const PHASE_CLAIM: u8 = 5;
/// A guard's night patrol.
pub const PHASE_PATROL: u8 = 6;
/// Alpha 2 phases: each one's goal tick is a hook of its package (the picks are in `vox_override_pick`; the target must stay stable, the goal restarts when it changes).
/// 7 a night cleric with its patrol (E2 `vox_cleric_support_tick`), 8 the muster at the bell (E1 `vox_muster_tick`), 9 an event (alarm, funeral; E4
/// `vox_event_tick`), 10 a breeding walk to the animals (E3 `vox_pen_goal_tick`), 11 a walk to the bell chest (E3 `vox_chest_tick`).
pub const PHASE_SUPPORT: u8 = 7;
pub const PHASE_MUSTER: u8 = 8;
pub const PHASE_EVENT: u8 = 9;
pub const PHASE_PEN: u8 = 10;
pub const PHASE_CHEST: u8 = 11;
/// A bandit guard holding its post in front of the vault door (A3-5 `vox_bandit_pick`, `world/vox/hostile.rs`).
pub const PHASE_POST: u8 = 12;
/// Alpha 3 (A3-6): a beat of the village day (`beats.rs`): a work visit, the nitwit's loafing, a child's play or bed. The target is the beat's own.
pub const PHASE_BEAT: u8 = 13;
/// Alpha 5 (A5-0 contract; each goal tick is a hook of its slice, nothing picks them yet): 14 a delivery walk (A5-3 `vox_deliver_tick`), 15 standing in the meeting area
/// with a group (A5-4 `vox_plaza_tick`), 16 a farmer tending the next field cell (A5-5 `vox_farm_goal_tick`).
pub const PHASE_DELIVER: u8 = 14;
pub const PHASE_PLAZA: u8 = 15;
pub const PHASE_FARM: u8 = 16;
/// Alpha 5 (A5-1): a guard's gear visit at its post (`duty.rs`): the walk to the post, then `duty.gear-ticks` ticks of putting the gear on or off.
pub const PHASE_GEAR: u8 = 17;
/// VOX fisher: a fisherman at (or on its way to) its fishing spot on the shore (`fisher.rs` `vox_fish_goal_tick`); the target is the cell it stands on.
pub const PHASE_FISH: u8 = 19;
/// VOX-THREATS: a mason's repair of a threat's damage (`threat.rs`): the walk to the damaged cell, then the work pose for `damage::PLACE_TICKS`.
pub const PHASE_REPAIR: u8 = 18;
/// Playtest 0.7.16 item 6: a guard answering an attack on its village (`guards.rs` `vox_alert_pick`): it walks at combat speed to the cell of the attack and stands there
/// (its target goals do the rest); the target is the alert's cell.
pub const PHASE_ALERT: u8 = 20;

/// AI-5 (M6): a walker within this many blocks of its stand cell has arrived (work); one stuck short of it for `WORK_STUCK` ticks within the old reach of
/// the station works from where it stands; a gatherer at its cell steps to another free cell of the ring about once in `20 * SHUFFLE` ticks.
const STAND_REACH: f64 = 1.5;
const WORK_STUCK: i64 = 100;
const SHUFFLE: i32 = 20;

/// The middle of a cell's floor (x and z).
fn cx_of(c: (i32, i32, i32)) -> f64 {
    c.0 as f64 + 0.5
}
fn cz_of(c: (i32, i32, i32)) -> f64 {
    c.2 as f64 + 0.5
}

pub(in crate::world) fn dist2(e: &EntityBase, x: f64, y: f64, z: f64) -> f64 {
    let (dx, dy, dz) = (e.x - x, e.y - y, e.z - z);
    dx * dx + dy * dy + dz * dz
}

/// The state of a villager that VOX changes (a copy-on-write of the shared record).
pub(in crate::world) fn vox_mut(ax: &mut AnimalCtx) -> &mut VoxVillager {
    Arc::make_mut(ax.vil.vox.as_mut().expect("a VOX villager"))
}

impl World {
    /// Gives a villager the VOX goal when it lacks it (a villager made before the switch, or loaded from a save).
    pub(in crate::world) fn vox_ensure_goal(&self, g: &mut crate::entity::GoalSelector) {
        // (the goal is appended, so from the back it is found at once; `any` does not care for the order)
        if g.goals.iter().rev().any(|(_, goal)| matches!(goal, Goal::VoxSchedule { .. })) {
            return;
        }
        // appended: the indices of the goals that run stay valid; the priority puts it above the vanilla stay-indoors (2 is shared: the earlier
        // listed goal wins a tie, so 1 would beat the flight from zombies; keep 2 and let the guard below decide)
        g.goals.push((2, Goal::VoxSchedule { phase: PHASE_NONE, target: (0, 0, 0), goto: (0, 0, 0), repath: 0, crop: None, task: 0 }));
    }

    /// What the villager should be doing now and where: (phase, block).
    fn vox_pick(&mut self, e: &EntityBase, ax: &AnimalCtx, running: u8) -> (u8, (i32, i32, i32)) {
        // (review R4, claim on commit: the pick only looks at the places it asks for; the goal that starts on its answer claims the seat (`vox_goto`), so a pick that
        // a beat or a duty overrides never takes a seat, nor lets the running goal's seat go)
        let was = self.vox.as_mut().map(|v| std::mem::replace(&mut v.rt.places.probe, true));
        let r = self.vox_pick_inner(e, ax, running);
        // VOX-GUARD-DEFEND-2 hook 3: nobody goes into a house with a monster in it or at its door
        let r = if self.vox.as_ref().is_some_and(|v| !v.rt.menace.houses.is_empty()) { self.vox_menace_house_filter(e, ax, r) } else { r };
        if let (Some(v), Some(was)) = (self.vox.as_mut(), was) {
            v.rt.places.probe = was;
        }
        r
    }

    fn vox_pick_inner(&mut self, e: &EntityBase, ax: &AnimalCtx, running: u8) -> (u8, (i32, i32, i32)) {
        let none = (PHASE_NONE, (0, 0, 0));
        let Some(vox) = self.vox.as_ref() else { return none };
        let cfg = vox.cfg.clone();
        let Some(v) = ax.vil.vox.as_deref() else { return none };
        if ax.vil.customer.is_some() {
            return none;
        }
        let tod = (self.day_time % 24000) as i32;
        if ax.age < 0 {
            // alpha 3 (A3-6, `vox_village_life`): a child's bed and play windows
            if !cfg.parts.village_life {
                return none;
            }
            // alpha 5 (A5-6): the moon week bends the children's day too, and on a shadow day a child follows a worker
            let cst = self.vox_child_st(&cfg, (tod + rules::offset_of(rules::vox_key(e), cfg.schedule_offset)).rem_euclid(24000));
            // K1 (audit 2026-11-18): a child joins the village's events (the puddles at the bell, the feast, the vigil) and goes to bed at the siege alarm; a birth pick
            // (an adult's) is not for a child
            if let Some(r) = self.vox_events_pick(&cfg, e, v, ax, tod) {
                if matches!(r.0, PHASE_EVENT | PHASE_SLEEP) && !(r.0 == PHASE_EVENT && self.vox_unreach_mask(e.id) & unreach::bit(unreach::EVENT) != 0) {
                    return r;
                }
            }
            if cfg.parts.work {
                if let Some(p) = self.vox_child_shadow(&cfg, e, cst) {
                    return p;
                }
                // K3 (children, `kids_play.rs`): the bed jumps at wake, the hungry wait and the games of the play windows
                if let Some(p) = self.vox_kid_pick(&cfg, e, v, cst, tod) {
                    return p;
                }
            }
            return self.vox_beat_child(&cfg, e, cst, tod);
        }
        if v.prof == Prof::Guard {
            // (a guard off duty has no pick of its own: it lives the plain villager day below)
            if let Some(r) = self.vox_guard_pick(&cfg, e, v, ax, tod) {
                return r;
            }
        }
        if v.prof == Prof::Bandit {
            return self.vox_bandit_pick(e, v);
        }
        if let Some(r) = self.vox_override_pick(&cfg, v, ax, tod, e, running) {
            return r;
        }
        // alpha 3 (`vox_village_life`): each villager's day is shifted by its own offset of up to `schedule.offset` ticks (a stable hash of its uuid)
        let st = if cfg.parts.village_life { (tod + rules::offset_of(rules::vox_key(e), cfg.schedule_offset)).rem_euclid(24000) } else { tod };
        // alpha 5 (A5-6): the profession's hours, an elder's short day and the moon week move the villager's clock in the village's frame (a no-op without `vox-village-work`)
        let st = self.vox_frame_st(&cfg, v, st);
        // a target the villager gave up today (`walk.giveup`) is not tried again until the dawn evaluation
        // (AI-1: each kind of target has its own expiry, `walk.rs` `unreach`)
        let blocked = self.vox_unreach_mask(e.id);
        let mut act = rules::activity(&cfg, st);
        // VOX places P6: the hurt rest at home through the work hours (`attend.rs`)
        if let Some(r) = self.vox_sick_pick(&cfg, v, act, blocked) {
            return r;
        }
        let mut base = self.vox_activity_pick(&cfg, e, v, ax, act, blocked, none);
        // AI-3 (M4): a walk that cannot end before the activity does is not started: the next activity's target is picked now (a villager far from the bell with
        // 100 ticks of the gathering left goes on to the meal, or home, instead of walking there and turning round)
        for _ in 0..2 {
            let Some(end) = rules::window_end(&cfg, act) else { break };
            if base.0 == PHASE_NONE || !rules::eta_skip(dist2(e, base.1 .0 as f64 + 0.5, base.1 .1 as f64, base.1 .2 as f64 + 0.5).sqrt(), end - st, rules::PACE * self.vox_pace(e, ax) / 0.6) {
                break;
            }
            act = rules::next_activity(act);
            base = self.vox_activity_pick(&cfg, e, v, ax, act, blocked, none);
        }
        // alpha 3 (A3-6): the work visits and the nitwit's loafing (`beats.rs`)
        if cfg.parts.village_life {
            let picked = self.vox_beat_adult(&cfg, e, v, st, base);
            // alpha 5 (A5-6): the duty of the day (a round or a fitting in the last slot of the work window)
            self.vox_duty_visit(&cfg, e, v, st, picked)
        } else {
            base
        }
    }

    /// The plain pick of an activity of the day's schedule (before the beats and duties).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn vox_activity_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, act: Activity, blocked: u8, none: (u8, (i32, i32, i32))) -> (u8, (i32, i32, i32)) {
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        let meet = |ax: &AnimalCtx| -> Option<(i32, i32, i32)> {
            if let Some(b) = v.bell {
                return Some(pos(b));
            }
            (ax.vil.home_radius >= 0.0).then_some(ax.vil.home)
        };
        let reach = |kind: u8, r: (u8, (i32, i32, i32))| if blocked & unreach::bit(kind) != 0 { none } else { r };
        // VOX places P4 (user: gatherings are attended "most, by need"): the hurt go home, the villager with urgent work keeps at it (`attend.rs`)
        if matches!(act, Activity::Meal | Activity::Gather) {
            let kind = if act == Activity::Meal { super::attend::Gathering::Meal } else { super::attend::Gathering::Gather };
            match self.vox_attend(cfg, e, v, kind) {
                // (review R1: the hurt still have their dinner, at home: the meal phase at the bed eats from the pocket and the station's store, as a villager that gave up
                // its spot does; without a bed it comes to the meal)
                Some(super::attend::Away::Home) if act == Activity::Meal => {
                    if let Some(b) = v.bed {
                        return reach(unreach::MEAL, (PHASE_MEAL, pos(b)));
                    }
                }
                Some(super::attend::Away::Home) => return v.bed.filter(|_| blocked & unreach::bit(unreach::EVENT) == 0).map_or(none, |b| (PHASE_EVENT, pos(b))),
                Some(super::attend::Away::Busy) => return self.vox_activity_pick(cfg, e, v, ax, Activity::Work, blocked, none),
                None => {}
            }
        }
        match act {
            Activity::Wander => none,
            Activity::Sleep if v.flags & flag::WOKEN != 0 => none,
            Activity::Sleep => v.bed.map_or(none, |b| reach(unreach::BED, (PHASE_SLEEP, pos(b)))),
            // alpha 5 (A5-4) + VOX-LIFE (playtest 0716 item 15): the gather and the meal are held on the spots of the meeting area, in groups; only a village without
            // an area (no open ground round the bell, `vox-village-work` off) walks to the heart block as in alpha 4. A spot the villager gave up is no reason to go to the bell.
            Activity::Meal => meet(ax).map_or(none, |m| reach(unreach::MEAL, self.vox_meet_pick(cfg, e, v, PHASE_MEAL, m, blocked, none))),
            Activity::Gather => meet(ax).map_or(none, |m| reach(unreach::GATHER, self.vox_meet_pick(cfg, e, v, PHASE_GATHER, m, blocked, none))),
            // VOX-THREATS hook 8: a mason repairs a threat's damage before its own work (no materials, its time)
            Activity::Work if v.prof == Prof::Mason && cfg.parts.village_life && blocked & unreach::bit(unreach::JOB) == 0 && self.vox_threat_repair_wanted(e, ax) => {
                self.vox_threat_repair_pick(e, ax).unwrap_or_else(|| v.job.map_or(none, |j| (PHASE_WORK, pos(j))))
            }
            Activity::Work => match (v.prof, v.job) {
                (Prof::Nitwit, _) | (_, None) => none,
                // alpha 5: a guard off duty does not stand at its post (the post is a brief visit)
                (Prof::Guard, _) if cfg.parts.work && cfg.parts.guards => none,
                (Prof::Unemployed, Some(j)) => reach(unreach::JOB, (PHASE_CLAIM, pos(j))),
                // alpha 5 (A5-5): a farmer tends its fields (`farm.rs`) while its list has work, else it works at the composter
                (Prof::Farmer, Some(j)) if cfg.parts.work && self.vox_farm_wanted(e.id) => reach(unreach::JOB, (PHASE_FARM, pos(j))),
                // (VOX fisher: a fisherman fishes from its spot on the shore until the day's catch is in; without a spot it works at its station as before)
                (Prof::Fisherman, Some(j)) if cfg.parts.work => match self.vox_fish_pick(cfg, e, v, j) {
                    Some(spot) => (PHASE_FISH, spot),
                    None => reach(unreach::JOB, (PHASE_WORK, pos(j))),
                },
                (_, Some(j)) => reach(unreach::JOB, (PHASE_WORK, pos(j))),
            },
        }
    }

    /// The pick of the gather and of the meal (`phase` is the alpha-4 phase, `heart` its target): the villager's place in the meeting area, or the alpha-4 walk to the
    /// heart block when the village has no area.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn vox_meet_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, phase: u8, heart: (i32, i32, i32), blocked: u8, none: (u8, (i32, i32, i32))) -> (u8, (i32, i32, i32)) {
        if cfg.parts.work && v.bell.is_some() {
            if blocked & unreach::bit(unreach::SPOT) != 0 {
                // (review: a villager that gave up its spot still has its dinner, at home: the meal takes the pocket and the station store; only the gather is skipped)
                if phase == PHASE_MEAL {
                    return v.bed.map_or((phase, heart), |b| (PHASE_MEAL, (b[0], b[1], b[2])));
                }
                return none;
            }
            // (VOX-BELL-SPREAD, user: gatherings are attended "most, by need": a villager in the middle of a work visit with the goods of its trade is busy with urgent work and
            // stays at it; the others come, a crowd past the seats of the area stays at its own place)
            if phase == PHASE_GATHER && v.flags & flag::CARRY != 0 {
                return none;
            }
            if let Some(r) = self.vox_plaza_gather(cfg, e, v) {
                // (VOX-BELL-SPREAD: the area has no free seat: the villager stays with its own schedule instead of piling up)
                return if r.0 == PHASE_NONE { none } else { r };
            }
        }
        // (no area: the alpha-4 walk to a cell of the ring round the heart block; a full ring is the villager's own day, never the bell itself)
        match self.vox_ring_claim(e, heart) {
            Claim::Seat { .. } | Claim::Queue { .. } => (phase, heart),
            _ => none,
        }
    }

    /// The overrides of the day's schedule that the alpha-2 packages add, first match wins: an event (alarm, funeral), a night cleric with its patrol, the walk
    /// to the bell chest, a pen's breeding walk. Each is a no-op (`None`) with its switch off.
    fn vox_override_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, tod: i32, e: &EntityBase, running: u8) -> Option<(u8, (i32, i32, i32))> {
        // VOX-THREATS hook 7: the Consul's run to the bell, a villager's flight home from a threat it sees, the look-around after a false ring
        if cfg.parts.village_life {
            if let Some(r) = self.vox_threat_pick(v, ax, e) {
                return Some(r);
            }
            // VOX-SCAFFOLD hook 3: a mason up on its pillar stays on its job until it is down (the flight above is let through: the rescue)
            if v.prof == Prof::Mason {
                if let Some(r) = self.vox_scaffold_override(e) {
                    return Some(r);
                }
            }
        }
        if cfg.parts.village_life {
            if let Some(r) = self.vox_events_pick(cfg, e, v, ax, tod) {
                // (P2-7: a show walk that was given up is not asked for again until its wait is over)
                if !(r.0 == PHASE_EVENT && self.vox_unreach_mask(e.id) & unreach::bit(unreach::EVENT) != 0) {
                    return Some(r);
                }
            }
        }
        if cfg.parts.work {
            // alpha 5 (A5-3): a delivery walk (a smith's piece to a guard post, food to the larder); a carrier goes on with it
            if let Some(r) = self.vox_deliver_pick(cfg, v, ax, e, tod, running) {
                return Some(r);
            }
        }
        if v.prof == Prof::Cleric && cfg.parts.cleric_magic && cfg.parts.patrols_on() {
            if let Some(r) = self.vox_cleric_support_pick(cfg, v, ax, tod) {
                return Some(r);
            }
        }
        if cfg.parts.village_life {
            // L9: the chest check (a chest read, the deposit split) at most once per 20 ticks of a villager that is not on its way to the chest already
            // (a running goal re-picks every 10 ticks)
            if running != PHASE_NONE || (self.time + e.id as i64) % 20 == 0 {
                if let Some(r) = self.vox_chest_pick(cfg, v, ax, tod) {
                    // (VOX places P2: two seats at the chest and three waiting cells; with them all taken, or after a wait that gave up, the villager keeps its own day)
                    if self.vox_unreach_mask(e.id) & unreach::bit(unreach::OTHER) == 0 {
                        if let Claim::Seat { .. } | Claim::Queue { .. } = self.vox_chest_claim(e, v.bell, [r.1 .0, r.1 .1, r.1 .2], Prio::Need) {
                            return Some(r);
                        }
                    }
                }
            }
            if let Some(r) = self.vox_pens_pick(cfg, v, ax, tod) {
                return Some(r);
            }
        }
        None
    }

    /// A standable cell beside a solid block (the villager walks there, not into the block).
    pub(in crate::world) fn vox_approach(&mut self, p: (i32, i32, i32)) -> (i32, i32, i32) {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for dy in [0, -1, 1] {
                let (x, y, z) = (p.0 + dx, p.1 + dy, p.2 + dz);
                let (below, feet, head) = (self.vox_block(x, y - 1, z), self.vox_block(x, y, z), self.vox_block(x, y + 1, z));
                if below > 0 && crate::block::by_id(below).is_some_and(|b| b.is_solid) && feet == 0 && head == 0 {
                    return (x, y, z);
                }
            }
        }
        p
    }

    /// The heart floor of a bell (VOX-BELL-SPREAD, audit F1): the bell itself when a villager can stand beside it (`vox_approach`), else, for a bell hung so that
    /// villagers walk under it (a gallows, a tower, a well roof), the standable cell nearest to it, scanned 0..=6 blocks down and 0..=3 out. The gathering's ring, the meeting
    /// area's flood and the standing places are made round it. Found once a day per bell.
    pub(in crate::world) fn vox_bell_floor(&mut self, p: (i32, i32, i32)) -> (i32, i32, i32) {
        let day = self.day_time / 24000;
        if let Some(&(f, d)) = self.vox.as_ref().and_then(|v| v.rt.stand.floors.get(&p)) {
            if d == day {
                return f;
            }
        }
        let mut found = p;
        if self.vox_approach(p) == p {
            'scan: for r in 0..=3i32 {
                for dy in 0..=6i32 {
                    for dx in -r..=r {
                        for dz in -r..=r {
                            if dx.abs().max(dz.abs()) != r {
                                continue;
                            }
                            let c = (p.0 + dx, p.1 - dy, p.2 + dz);
                            if (dx, dy, dz) != (0, 0, 0) && self.vox_step_cell_ok(c.0, c.1, c.2) {
                                found = c;
                                break 'scan;
                            }
                        }
                    }
                }
            }
        }
        if let Some(v) = self.vox.as_mut() {
            v.rt.stand.floors.insert(p, (found, day));
        }
        found
    }

    /// The cell a phase walks to for its target: the target itself for the phases that stand at it, else a seat of the place the target belongs to (VOX places P2,
    /// `places.rs`): a cell of the ring round the bell for a gathering or a meal, a cell beside the station of a work or a claim, the cell its pick claimed at the chest, the
    /// beat's own place (`beats.rs` `vox_beat_goto`). `None`: the place is full (or not built yet this tick): the goal does not start, the villager keeps its own day. The bed
    /// keeps its plain approach (the sleeper lies down by the head); nobody is ever sent to the anchor block itself.
    pub(in crate::world) fn vox_goto(&mut self, e: &EntityBase, ax: &AnimalCtx, p: u8, t: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let at = |c: [i32; 3]| Some((c[0], c[1], c[2]));
        match p {
            // (review R1/R8: the meal at home (the hurt, a villager that gave up its spot) is eaten beside the bed, never at a ring of seats round it)
            PHASE_MEAL if ax.vil.vox.as_deref().and_then(|v| v.bed).is_some_and(|b| (b[0], b[1], b[2]) == t) => Some(self.vox_approach(t)),
            PHASE_GATHER | PHASE_MEAL => match self.vox_ring_claim(e, t) {
                Claim::Seat { cell, .. } | Claim::Queue { cell, .. } => at(cell),
                _ => None,
            },
            // (review R4: the pick only looked at the seat; the goal that starts on it claims it now)
            PHASE_PLAZA => self.place_commit(e.id, [t.0, t.1, t.2]).map(|c| (c[0], c[1], c[2])),
            PHASE_CHEST => match self.place_of(e.id) {
                Some((k, Claim::Seat { cell, .. } | Claim::Queue { cell, .. })) if k.kind == Kind::Chest => at(cell),
                _ => match self.vox_chest_claim(e, ax.vil.vox.as_deref().and_then(|v| v.bell), [t.0, t.1, t.2], Prio::Need) {
                    Claim::Seat { cell, .. } | Claim::Queue { cell, .. } => at(cell),
                    _ => None,
                },
            },
            PHASE_EVENT => self.vox_event_goto(e, ax, t),
            // (VOX places P6: the muster line-up at the own bell stands on the heart's outer seats, like the garrison)
            PHASE_MUSTER => self.vox_event_goto_as(e, ax, t, true),
            PHASE_PATROL | PHASE_SUPPORT | PHASE_PEN | PHASE_POST | PHASE_DELIVER | PHASE_FARM | PHASE_FISH | PHASE_REPAIR | PHASE_ALERT => Some(t),
            PHASE_SLEEP => Some(self.vox_approach(t)),
            PHASE_BEAT => self.vox_beat_goto(e, ax, t),
            // (a work, a claim or a gear visit: the owner's cell beside the station, nearest to the walker)
            _ => {
                let bell = ax.vil.vox.as_deref().and_then(|v| v.bell);
                let vk = bell.map_or(i32::MIN, plaza_key);
                let ask = Ask { near: Some((e.x, e.z)), heart: bell, ..Ask::default() };
                match self.place_ask(vk, e.id, AnchorKey { kind: Kind::Station, at: [t.0, t.1, t.2] }, Prio::Owner, 0, 0, ask) {
                    Claim::Seat { cell, .. } => at(cell),
                    _ => None,
                }
            }
        }
    }

    /// The ring round a bell for a gathering or a meal of a village with no meeting area (`places.rs` `Kind::Ring`): a seat or `Full`.
    pub(in crate::world) fn vox_ring_claim(&mut self, e: &EntityBase, heart: (i32, i32, i32)) -> Claim {
        let at = [heart.0, heart.1, heart.2];
        self.place_ask(plaza_key(at), e.id, AnchorKey { kind: Kind::Ring, at }, Prio::Social, 0, 0, Ask { near: Some((e.x, e.z)), ..Ask::default() })
    }

    pub(in crate::world) fn vox_goal_can_start(&mut self, e: &EntityBase, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        if self.vox.is_none() || self.vox_fighting(ax) {
            return false;
        }
        let (p, t) = self.vox_pick(e, ax, PHASE_NONE);
        if p == PHASE_NONE {
            return false;
        }
        let Some(goto) = self.vox_goto(e, ax, p, t) else { return false };
        if let Goal::VoxSchedule { phase, target, goto: g, repath, crop, task } = goal {
            (*phase, *target, *g, *repath, *crop, *task) = (p, t, goto, 0, None, 0);
        }
        true
    }

    /// VOX-FIGHT-RB1 (review R1): a guard with a target is the fight record's: the schedule goal neither starts nor runs on for it, so nothing walks it away from (or
    /// turns it from) the monster it fights; the attack goal starts on the target, path or not.
    pub(in crate::world) fn vox_fighting(&self, ax: &AnimalCtx) -> bool {
        ax.attack_target.is_some() && super::combat::is_guard(ax) && self.vox.as_ref().is_some_and(|v| v.cfg.parts.guards)
    }

    pub(in crate::world) fn vox_goal_continue(&mut self, e: &EntityBase, goal: &Goal, ax: &AnimalCtx) -> bool {
        let Goal::VoxSchedule { phase, target, task, .. } = goal else { return false };
        if self.vox_fighting(ax) {
            return false;
        }
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return false };
        // the pick runs every 10 ticks (the goal's own tick counter), at once while an alarm rings; the night look of the alarm still runs on its beat
        if *task % 10 != 0 {
            if cfg.parts.village_life {
                let _ = self.vox_events_night_look(&cfg, ax, (self.day_time % 24000) as i32);
            }
            if !self.vox_alarm_of(ax) {
                return true;
            }
        }
        let (p, t) = self.vox_pick(e, ax, *phase);
        // (audit S4: the gathering's seat that was lost (a wedding took it, it ran out, the dawn wiped it): the pick only looks, so it answers the same cell while it is free: the
        // goal takes it again, or ends when another villager has it by now)
        if *phase == PHASE_PLAZA && self.place_of(e.id).is_none() && !(p == *phase && t == *target && self.place_commit(e.id, [t.0, t.1, t.2]).is_some()) {
            return false;
        }
        if p == *phase && t == *target {
            return true;
        }
        // AI-3 (M4): a less urgent pick does not replace a running phase whose commitment lasts (an alarm, class 0, always cuts in)
        let carrying = ax.vil.vox.as_deref().is_some_and(|v| v.carry.is_some());
        if rules::keep_running(*phase, p, *task, carrying) {
            return true;
        }
        // (the next goal that walks to the same cell keeps the path: see `vox_goal_stop`)
        // (no place for it: the goal ends and the villager keeps its own day)
        if let Some(next) = self.vox_goto(e, ax, p, t) {
            let now = self.time;
            if let Some(v) = self.vox.as_mut() {
                v.rt.next_goto.insert(e.id, (now, next));
            }
        }
        false
    }

    pub(in crate::world) fn vox_goal_stop(&mut self, id: u64, goal: &mut Goal, nav: &mut Navigation, ax: &mut AnimalCtx) {
        // AI-3 (M4): the path is kept when the pick that replaced this goal walks to the same cell (the new goal goes on along it); else it is dropped
        let next = self.vox.as_mut().and_then(|v| v.rt.next_goto.remove(&id));
        let keep = matches!(goal, Goal::VoxSchedule { goto, .. } if next == Some((self.time, *goto)));
        if let Goal::VoxSchedule { phase, crop, .. } = goal {
            *phase = PHASE_NONE;
            *crop = None;
        }
        // G4 (audit 2026-11-18): a farmer interrupted on its way to a field cell lets the claim go (another farmer would skip the cell for 400 ticks)
        if let Some(w) = self.vox.as_mut().filter(|w| !w.rt.field_claims.is_empty()) {
            w.rt.field_claims.retain(|_, (owner, _)| *owner != id);
        }
        if !keep {
            nav.path = None;
            // (AI-5: the step aside ends)
            self.vox_aside_end(id);
            // (VOX places: its seat is free for the next villager; a pick that walks on to the same cell keeps it)
            self.place_release(id);
        }
        // (AI-2: the errand is over: the vanilla night door rule applies again. AI-7: the walker keeps its gates until it is outside the fence: `vox_gate_pass_tick`)
        ax.vil.vox_errand = false;
        // (AI-4: the walk's intent and the nod end with the goal)
        if ax.vil.vox.as_deref().is_some_and(|v| v.intent != 0 || v.nod != 0) {
            let v = vox_mut(ax);
            (v.intent, v.nod) = (0, 0);
        }
        // (A5-5: a keeper's hand goes empty with its walk to the pen)
        ax.vil.vox_feed = false;
        // (VOX fisher: the line comes in with the goal; the spot is kept, the next visit walks there again)
        self.vox_fish_stop(id, ax);
        // (A4-4: the goods of a work visit are put away)
        if ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::CARRY != 0) {
            vox_mut(ax).flags &= !flag::CARRY;
        }
        // (the end of the sleep phase: dawn, an alarm, a flight: up and out of the bed)
        self.vox_wake(ax);
        super::show::set_activity(ax, crate::vox_ext::types::act::IDLE);
        // (the march of a guard is kept against the schedule's writes: its goal clears it when it stops)
        if ax.vil.vox.as_deref().is_some_and(|v| v.activity == crate::vox_ext::types::act::MARCH) {
            super::show::set_event_activity(ax, crate::vox_ext::types::act::IDLE);
        }
    }

    pub(in crate::world) fn vox_goal_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, goal: &mut Goal, ax: &mut AnimalCtx) {
        let Goal::VoxSchedule { phase, target, goto, repath, crop, task } = goal else { return };
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        *task += 1;
        // VOX-GUARD-FIGHT-3 (P19-V2, user 2026-11-22): a guard with no target steps out of a creeper's blast range by the plain navigation (the villager walk's path
        // budget and retry pause left it standing in the blast); VOX-FIGHT-RB1: and holds its watch after a fight (the fight record's idle executor)
        if self.vox_fight_idle_tick(e, l, nav, look, ax) {
            return;
        }
        // VOX-SCAFFOLD hook 3: a goal that is not the repair while the mason's pillar job runs: off the pillar, safely
        if *phase != PHASE_REPAIR && self.vox.as_ref().is_some_and(|v| !v.rt.threat.scaf.jobs.is_empty()) {
            self.vox_scaffold_rescue(e);
        }
        // (AI-7: a closed gate among the next two cells of the path is opened)
        self.vox_gate_walk(e, nav);
        // AI-5 (M6, `stand.rs`): the stand cell is held while the goal runs; a villager a walker nudged steps aside first (the phase waits for it)
        if *task % 20 == 0 {
            // (VOX places: the seat is held while the goal runs; one the owner took, or that ran out, is simply lost: the next pick asks again)
            if matches!(*phase, PHASE_PLAZA) {
                let _ = self.place_refresh(e.id);
            } else if let Some((held, _)) = self.place_of(e.id) {
                // (a queued villager may now have a seat, a villager an owner sent away takes another one; the chest has its own tick. A pick that another phase's goal
                // overrode may have claimed a seat of its own kind meanwhile, the gather's heart seat: that is not this goal's place, it claims its own again)
                let own_bell = ax.vil.vox.as_deref().and_then(|v| v.bell).is_some_and(|b| (b[0], b[1], b[2]) == *target);
                let mine = match *phase {
                    PHASE_GATHER | PHASE_MEAL => held.kind == Kind::Ring,
                    // (VOX places P3: the show's seat at the own bell: the heart, the rope, the wedding pair's front, the ring of a village with no area)
                    PHASE_EVENT | PHASE_MUSTER => own_bell && matches!(held.kind, Kind::Heart | Kind::Rope | Kind::Front | Kind::Ring),
                    PHASE_BEAT => matches!(held.kind, Kind::Station | Kind::Spot | Kind::Door | Kind::BedFoot),
                    PHASE_WORK | PHASE_CLAIM | PHASE_GEAR => held.kind == Kind::Station,
                    _ => true,
                };
                let refreshed = if mine { self.place_refresh(e.id) } else { None };
                let moved = match refreshed {
                    Some(Claim::Seat { cell, .. } | Claim::Queue { cell, .. }) => Some((cell[0], cell[1], cell[2])),
                    _ => self.vox_goto(&*e, &*ax, *phase, *target),
                };
                // (only the phases whose `goto` is the seat: the chest and the delivery keep their own state in the goal's fields)
                if let Some(c) = moved.filter(|c| c != goto && matches!(*phase, PHASE_WORK | PHASE_CLAIM | PHASE_GEAR | PHASE_BEAT | PHASE_GATHER | PHASE_MEAL | PHASE_EVENT | PHASE_MUSTER)) {
                    *goto = c;
                    *repath = 0;
                    *crop = None;
                }
            } else if matches!(*phase, PHASE_EVENT | PHASE_MUSTER) {
                // (the seat of a show that the owner took, or that ran out: another one, or the villager stands where it is; audit S2: the muster's seat too)
                if let Some(c) = self.vox_goto(&*e, &*ax, *phase, *target).filter(|c| c != goto) {
                    *goto = c;
                    *repath = 0;
                    *crop = None;
                }
            }
        }
        let holds = matches!(*phase, PHASE_SLEEP | PHASE_POST | PHASE_PATROL | PHASE_MUSTER)
            || ax.vil.vox.as_deref().is_some_and(|v| matches!(v.activity, crate::vox_ext::types::act::SLEEP | crate::vox_ext::types::act::SIT));
        if self.vox_crowd_tick(e, l, nav, holds, ax.safe_fall) {
            super::show::set_activity(ax, crate::vox_ext::types::act::IDLE);
            return;
        }
        // (VOX-BELL-SPREAD, audit F4: a gathering or a meal looks at its own cell's side, not at the bell block)
        let face = match *phase {
            PHASE_GATHER | PHASE_MEAL => *goto,
            // (VOX places P3: a show on a seat looks where the seat says, `events.rs` `vox_event_tick` keeps it in `crop`)
            PHASE_EVENT if *goto != *target => (*crop).unwrap_or(*goto),
            _ => *target,
        };
        self.vox_intent_tick(e, nav, look, ax, *phase, face);
        let (tx, ty, tz) = *target;
        match *phase {
            PHASE_PATROL => {
                self.vox_patrol_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_SUPPORT => {
                self.vox_cleric_support_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_MUSTER => {
                self.vox_muster_tick(&cfg, e, l, nav, ax, (tx, ty, tz), *goto, crop, repath);
                return;
            }
            PHASE_EVENT => {
                self.vox_event_tick(&cfg, e, l, nav, ax, (tx, ty, tz), goto, crop, repath);
                return;
            }
            PHASE_PEN => {
                self.vox_pen_goal_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_CHEST => {
                self.vox_chest_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_BEAT => {
                self.vox_beat_tick(e, l, nav, look, ax, (tx, ty, tz), *goto, repath, *task);
                return;
            }
            PHASE_DELIVER => {
                self.vox_deliver_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_PLAZA => {
                // (VOX places P4: a triggered move to the next seat along: the goal goes on with the new seat)
                if let Some(c) = self.vox_plaza_tick(&cfg, e, l, nav, look, ax, (tx, ty, tz), crop, repath) {
                    (*target, *goto) = (c, c);
                    (*repath, *crop) = (0, None);
                }
                return;
            }
            PHASE_FARM => {
                self.vox_farm_goal_tick(&cfg, e, l, nav, look, ax, (tx, ty, tz), crop, repath);
                return;
            }
            PHASE_FISH => {
                self.vox_fish_goal_tick(&cfg, e, l, nav, look, ax, (tx, ty, tz));
                return;
            }
            // VOX-THREATS hook 8b: the mason at a damaged cell
            PHASE_REPAIR => {
                self.vox_threat_repair_tick(e, l, nav, look, ax, (tx, ty, tz), crop, repath);
                return;
            }
            _ => {}
        }
        let reach = match *phase {
            PHASE_WORK => 4.0,
            PHASE_GEAR => 2.5,
            PHASE_CLAIM => cfg.jobs_final_distance as f64 + 0.5,
            PHASE_POST => 1.5,
            PHASE_ALERT => 3.0,
            _ => 5.0,
        };
        // (a sleeper walks up to its bed: within 1.5 blocks of the head it lies down)
        let near = if *phase == PHASE_SLEEP {
            self.vox_bed_near(e, (tx, ty, tz), nav.is_done() && *task > 20)
        } else if *phase == PHASE_WORK && *goto != *target {
            // AI-5 (M6): at work is at the own stand cell (not 4 blocks of the station, through a wall); a walker stuck short of its cell within the old
            // reach works from there once its walk has made no progress for `WORK_STUCK` ticks
            dist2(e, cx_of(*goto), goto.1 as f64, cz_of(*goto)) <= STAND_REACH * STAND_REACH
                || (dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= reach * reach && nav.is_done() && self.vox_walk_idle(e.id) >= WORK_STUCK)
        } else if *phase == PHASE_GEAR && self.vox_guard_alerted(ax).is_some() {
            // (item 6: a guard woken by an attack puts its gear on where it stands: the gear is a record in the post's store, not a place)
            true
        } else {
            dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= reach * reach
        };
        let was_idle = ax.vil.vox.as_deref().is_some_and(|v| v.activity == crate::vox_ext::types::act::IDLE);
        // (guard shifts, `shifts.rs`: an ungeared guard at its post in the rest window naps there, seated)
        let nap = near && *phase == PHASE_POST && ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && v.duty == crate::vox_ext::types::duty::OFF);
        let shown = if nap { crate::vox_ext::types::act::SIT } else { super::show::phase_activity(*phase) };
        super::show::set_activity(ax, if near { shown } else { crate::vox_ext::types::act::IDLE });
        if near && was_idle && shown != crate::vox_ext::types::act::IDLE {
            Self::vox_intent_arrived(ax);
        }
        if !near {
            *repath -= 1;
            if *repath <= 0 || nav.is_done() {
                *repath = 40;
                let (gx, gy, gz) = *goto;
                // (given up after `walk.giveup` ticks without getting closer: not tried again today, the dawn evaluation shows why)
                if !self.vox_walk_to(e, l, nav, (gx as f64 + 0.5, gy as f64, gz as f64 + 0.5), if *phase == PHASE_ALERT { super::guards::COMBAT_SPEED } else { self.vox_pace(e, ax) }, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    // (review R6: a seat that another villager blocks costs that seat only: the goal walks on to another seat of the same place)
                    if matches!(*phase, PHASE_WORK | PHASE_CLAIM | PHASE_GEAR | PHASE_BEAT | PHASE_GATHER | PHASE_MEAL) && *goto != *target {
                        if let Some(c) = self.vox_walk_reseat(&*e) {
                            *goto = (c[0], c[1], c[2]);
                            (*repath, *crop) = (0, None);
                            return;
                        }
                    }
                    // (the flag is the dawn report's hint; the pick reads the expiring per-kind table)
                    let (bit, kind) = match *phase {
                        PHASE_SLEEP => (flag::UNREACH_BED, unreach::BED),
                        PHASE_WORK | PHASE_CLAIM | PHASE_GEAR => (flag::UNREACH_JOB, unreach::JOB),
                        PHASE_MEAL => (flag::UNREACH_BELL, unreach::MEAL),
                        PHASE_GATHER => (flag::UNREACH_BELL, unreach::GATHER),
                        // (review: a guard giving up an alert walk is no "cannot reach the bell" in the dawn report)
                        PHASE_ALERT => (0, unreach::OTHER),
                        _ =>(flag::UNREACH_BELL, unreach::OTHER),
                    };
                    vox_mut(ax).flags |= bit;
                    self.vox_unreach_set(e.id, kind);
                    if *phase == PHASE_GEAR {
                        // (the gear visit is done where the guard stands)
                        self.vox_duty_gave_up(&cfg, e, l, ax);
                    }
                }
            }
            return;
        }
        if *phase != PHASE_SLEEP {
            look.look_at(tx as f64 + 0.5, ty as f64 + 0.5, tz as f64 + 0.5, 10.0, 30.0);
            // VOX-DOOR-WARDEN hook: a warden at its door looks out of the house, not at the cell it stands in
            if *phase == PHASE_POST {
                if let Some(p) = self.vox_warden_gaze(e) {
                    look.look_at(p.0, p.1, p.2, 10.0, 30.0);
                }
            }
        }
        let tod = (self.day_time % 24000) as i32;
        let day = self.day_time / 24000;
        match *phase {
            PHASE_SLEEP => {
                nav.path = None;
                // (a late riser still in bed after the clock turned is the dawn's, not a new night: the evaluation has cleared the flag)
                if tod >= 6000 && ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
                    vox_mut(ax).flags |= flag::SLEPT;
                }
                if !self.vox_sleep_tick(e, l, ax, (tx, ty, tz)) {
                    // (broken bed, woken: standing, not drawn lying)
                    super::show::set_activity(ax, crate::vox_ext::types::act::IDLE);
                }
            }
            PHASE_CLAIM => {
                nav.path = None;
                self.vox_finalize_job(ax, (tx, ty, tz), day);
            }
            PHASE_WORK => {
                if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::WORKED == 0) {
                    vox_mut(ax).flags |= flag::WORKED;
                }
                let prof = ax.vil.vox.as_ref().map_or(Prof::Unemployed, |v| v.prof);
                if prof == Prof::Farmer {
                    self.vox_farm_tick(&cfg, e, l, nav, ax, (tx, ty, tz), crop, *task);
                    if cfg.parts.work && *task % 100 == 50 {
                        self.vox_work_produce(&cfg, e, ax, day);
                    }
                } else if *task % 100 == 0 {
                    self.vox_produce(&cfg, e, ax, day);
                }
            }
            PHASE_GEAR => {
                if self.vox_gear_visit_tick(&cfg, e, l, nav, ax, (tx, ty, tz), repath) {
                    // (the visit ended: the pick is asked at the next check, it decides what comes next)
                    *task = (*task / 10 + 1) * 10;
                }
            }
            PHASE_GATHER | PHASE_MEAL => {
                if *task % 20 == 0 && ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::MET == 0) {
                    // (A5-4: inside the meeting area is "met", no entity query; without an area the alpha-4 count of the neighbours)
                    let met = match self.vox_plaza_met(&cfg, e, ax) {
                        Some(inside) => inside,
                        None => self.vox_villagers_near(e.x, e.y, e.z, 6.0, 3.0).len() as i32 >= cfg.needs_social_villagers,
                    };
                    if met {
                        vox_mut(ax).flags |= flag::MET;
                    }
                }
                if *task % 40 == 0 {
                    if *phase == PHASE_MEAL || tod >= cfg.schedule_meal_start {
                        self.vox_meal(&cfg, e, ax, (tx, ty, tz), day);
                    } else {
                        self.vox_deposit(&cfg, ax, (tx, ty, tz));
                    }
                }
                if *task % 100 == 50 {
                    self.vox_share(&cfg, e, ax);
                    self.vox_try_breed(&cfg, e, l, ax, day);
                }
                // alpha 5 (A5-6): an elder has its seat at the gathering (the librarian on its reading day sits to read): no loitering
                let seated = *phase == PHASE_GATHER && ax.vil.vox.as_deref().is_some_and(|v| self.vox_gather_seat(&cfg, e, v));
                if seated {
                    super::show::set_activity(ax, crate::vox_ext::types::act::SIT);
                }
                // loiter around the bell
                if !seated && !(*phase == PHASE_GATHER && self.vox_beat_friend(&cfg, e, l, nav, ax)) && nav.is_done() && l.random.next_int_bounded(20) == 0 {
                    if *goto != *target {
                        // AI-5 (M6): back to the own cell of the ring (after a friend's visit, a step aside); at it, now and then a step to the nearest free
                        // cell of the ring, instead of the random loiter that piled the gatherers onto each other
                        let away = dist2(e, cx_of(*goto), goto.1 as f64, cz_of(*goto)) > 0.5;
                        if away || l.random.next_int_bounded(SHUFFLE) == 0 {
                            let to = if away { Some(*goto) } else { self.place_shuffle(e).map(|c| (c[0], c[1], c[2])) };
                            if let Some(c) = to {
                                *goto = c;
                                if !self.nav_move_to(e, l, nav, cx_of(c), c.1 as f64, cz_of(c), 0.5, ax.safe_fall) {
                                    // (a cell it cannot reach: the next free one, walked to at a later loiter)
                                    if let Some(n) = self.place_shuffle(e) {
                                        *goto = (n[0], n[1], n[2]);
                                    }
                                }
                            }
                        }
                    } else if let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 4, 2, None, |_w, _x, _y, _z| 0.0f32) {
                        self.nav_move_to(e, l, nav, x as f64, y as f64, z as f64, 0.5, ax.safe_fall);
                    }
                }
            }
            _ => {}
        }
    }

    /// A provisional claim becomes the profession once the villager stands at the workstation (plan 1.1).
    fn vox_finalize_job(&mut self, ax: &mut AnimalCtx, job: (i32, i32, i32), day: i64) {
        let id = self.vox_block(job.0, job.1, job.2);
        let Some(p) = (id >= 0).then(|| Prof::for_workstation(id as u16)).flatten() else { return };
        let ledger = (p == Prof::Consul).then_some(BlockPos { x: job.0, y: job.1, z: job.2 });
        let cfg = self.vox.as_ref().map(|w| w.cfg.clone());
        let v = vox_mut(ax);
        if v.prof != Prof::Unemployed || v.job != Some([job.0, job.1, job.2]) {
            return;
        }
        v.prof = p;
        if p == Prof::Guard && v.guard.is_none() {
            v.guard = cfg.clone().map(|c| super::guards::new_guard(&c, day));
        }
        if p == Prof::Guard && cfg.as_ref().is_some_and(|c| c.parts.work) {
            // alpha 5: the free starter kit goes into the new post's store when the guard is hired
            self.vox_post_seed([job.0, job.1, job.2], None, false);
        }
        v.cycle = -1;
        let _ = day;
        // VOX-JOBLESS: it changes clothes (the profession's 1.6.4 look; the metadata update goes to the clients)
        ax.vil.profession = p.family();
        if let Some(pos) = ledger {
            let at = (job.0, job.1, job.2);
            self.vox_set_ledger(at, pos);
        }
    }

    /// The farmer's work (plan 1.12): harvest a ripe crop within the large box of the composter and replant it from the inventory.
    #[allow(clippy::too_many_arguments)]
    fn vox_farm_tick(&mut self, cfg: &VoxConfig, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, job: (i32, i32, i32), crop: &mut Option<(i32, i32, i32)>, task: i32) {
        if cfg.parts.work {
            // alpha 5 (A5-5): the field phase (`farm.rs`) tends the fields; at the composter the farmer only works
            return;
        }
        if let Some((cx, cy, cz)) = *crop {
            if dist2(e, cx as f64 + 0.5, cy as f64, cz as f64 + 0.5) <= 6.25 {
                *crop = None;
                let id = self.vox_block(cx, cy, cz);
                if matches!(id, 59 | 141 | 142) && self.get_block_metadata(cx, cy, cz) >= 7 {
                    self.set_block_with_metadata(cx, cy, cz, 0, 0, 3);
                    let (seed, item) = match id {
                        59 => (295, 296),
                        141 => (391, 391),
                        _ => (392, 392),
                    };
                    let n = 1 + l.random.next_int_bounded(2);
                    let extra = l.random.next_int_bounded(3);
                    let v = vox_mut(ax);
                    add_item(cfg, &mut v.inventory, ItemStack::new(item, n, 0));
                    if id == 59 {
                        add_item(cfg, &mut v.inventory, ItemStack::new(295, extra, 0));
                    }
                    // replant from the inventory
                    if take_item(&mut v.inventory, seed, 1) {
                        self.set_block_with_metadata(cx, cy, cz, id, 0, 3);
                    }
                }
            } else if nav.is_done() {
                self.vox_walk_to(e, l, nav, (cx as f64 + 0.5, cy as f64, cz as f64 + 0.5), 0.6, ax.safe_fall);
            }
            return;
        }
        if task % 20 != 0 {
            return;
        }
        let r = cfg.role_large_radius;
        for _ in 0..24 {
            let x = job.0 + l.random.next_int_bounded(2 * r + 1) - r;
            let z = job.2 + l.random.next_int_bounded(2 * r + 1) - r;
            let y = job.1 + l.random.next_int_bounded(3) - 1;
            let id = self.vox_block(x, y, z);
            if matches!(id, 59 | 141 | 142) && self.get_block_metadata(x, y, z) >= 7 {
                *crop = Some((x, y, z));
                break;
            }
        }
    }

    /// Daily production of the food roles (plan 1.12 with round 17): a fisherman whose water exists brings fish, a butcher's pen is handled at dawn.
    fn vox_produce(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, day: i64) {
        if cfg.parts.work {
            // alpha 5 (A5-3): the producers store what they make (`stores.rs`)
            self.vox_work_produce(cfg, e, ax, day);
            return;
        }
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if v.work_day == day || v.prof != Prof::Fisherman || v.flags & flag::WORKED == 0 {
            return;
        }
        // only with the basic role met at the last dawn
        if !v.report.iter().any(|r| r.need == Need::RoleBasic && r.state == NeedState::Met) {
            return;
        }
        let v = vox_mut(ax);
        v.work_day = day;
        // alpha 2 (`vox_village_life`): `1 + level` cooked fish; alpha 1: 3
        let n = if cfg.parts.village_life { 1 + v.level.max(1) } else { 3 };
        add_item(cfg, &mut v.inventory, ItemStack::new(350, n, 0));
    }

    /// Villagers within a box (not the one that asks: it is out of the map while it ticks).
    pub(in crate::world) fn vox_villagers_near(&self, x: f64, y: f64, z: f64, rh: f64, rv: f64) -> Vec<u64> {
        let b = Aabb::new(x - rh, y - rv, z - rh, x + rh, y + rv, z + rh);
        self.entities_in_box_of_by(None, &b, section_class::MOB, |e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager))
    }

    pub(in crate::world) fn vox_cell_of(e: &EntityBase) -> (i32, i32, i32) {
        (floor_d(e.x), floor_d(e.y), floor_d(e.z))
    }
}

/// Puts a stack into an 8-slot inventory (stacks of 64); returns what did not fit.
pub fn add_item(cfg: &VoxConfig, inv: &mut Vec<ItemStack>, mut s: ItemStack) -> i32 {
    for slot in inv.iter_mut() {
        if s.size <= 0 {
            break;
        }
        if slot.id == s.id && slot.metadata == s.metadata && slot.size < 64 {
            let n = (64 - slot.size).min(s.size);
            slot.size += n;
            s.size -= n;
        }
    }
    while s.size > 0 && (inv.len() as i32) < cfg.food_inventory_slots {
        let n = s.size.min(64);
        inv.push(ItemStack::new(s.id, n, s.metadata));
        s.size -= n;
    }
    s.size.max(0)
}

/// Takes `n` of an item out of the inventory; false (and nothing taken) when there is not enough.
pub fn take_item(inv: &mut Vec<ItemStack>, id: i32, n: i32) -> bool {
    if inv.iter().filter(|s| s.id == id).map(|s| s.size).sum::<i32>() < n {
        return false;
    }
    let mut left = n;
    for s in inv.iter_mut().filter(|s| s.id == id) {
        let k = left.min(s.size);
        s.size -= k;
        left -= k;
    }
    inv.retain(|s| s.size > 0);
    true
}

/// The count of an item in the inventory.
pub fn count_item(inv: &[ItemStack], id: i32) -> i32 {
    inv.iter().filter(|s| s.id == id).map(|s| s.size).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inventory_stacks_and_overflows() {
        let cfg = VoxConfig::default();
        let mut inv = Vec::new();
        assert_eq!(add_item(&cfg, &mut inv, ItemStack::new(297, 70, 0)), 0);
        assert_eq!(inv.len(), 2);
        assert_eq!(count_item(&inv, 297), 70);
        assert!(take_item(&mut inv, 297, 66));
        assert_eq!(count_item(&inv, 297), 4);
        assert!(!take_item(&mut inv, 297, 5));
        assert_eq!(count_item(&inv, 297), 4);
        // a full inventory of different items keeps the rest out
        let mut full = Vec::new();
        for i in 0..cfg.food_inventory_slots {
            full.push(ItemStack::new(1000 + i, 1, 0));
        }
        assert_eq!(add_item(&cfg, &mut full, ItemStack::new(297, 3, 0)), 3);
    }
}
