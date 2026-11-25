//! VOX guard combat (user playtest of 0.7.17, items 17 and 19-22; branch vox-guard-combat; `docs/extensions/villagers/GUARDS-DESIGN.md` section 10). Consts in code,
//! no setting: everything here runs only for a guard of the villager overhaul (`vox-guards`); with the overhaul off `self.vox` is `None` and nothing is called.
//!
//! - **Gear commitment** (item 17): a guard that just put its gear on or took it off keeps that state [`GEAR_COMMIT`] ticks (an alert or the alarm may still arm it at
//!   once), never takes it off while it has a target or its village is alert, and its duty is decided by its own village record (by its post and bell when the vanilla
//!   village lookup lost it at the edge: the cause of the on/off loop).
//! - **Detection** (item 20): [`detect_range`] by level, 24 blocks at Novice to 64 at Master, vertical a quarter of it; beyond [`SENSE_THROUGH_WALLS`] a monster must be
//!   in sight to be picked or kept.
//! - **Target spreading** (item 21): a guard counts the guards on each monster in range and takes one that has fewer than its share ([`caps`], by the monster's
//!   threat: 2 melee + 1 archer per zombie), the ones near villagers (children most) first; over the share it hands over to a monster nobody has.
//! - **Focus** (item 22): a guard hit by a second monster keeps the one it is striking ([`FOCUS_REACH`]); a target dropped by the patrol leash is not picked again at
//!   once ([`SHUN_TICKS`]), so the leash no longer makes the target (and the look) flicker.
//! - **Alert sides**: an alert keeps up to [`ALERT_CELLS`] attack cells of a village; each guard answers one (the nearest, weighed by the guards already going) and keeps it.
//! - **Doors in single file** (item 19): a guard whose path runs through a door cell claims it; another guard waits behind until the first is through (the patrol's
//!   leader goes first), at most [`DOOR_WAIT_MAX`] ticks.

use super::super::ai::Navigation;
use crate::entity::MobBase;
use super::*;
use std::collections::HashMap;

/// Ticks a guard keeps its gear state after a change (item 17's hysteresis).
pub const GEAR_COMMIT: i64 = 400;
/// The detection range of a Novice (level 1) and of a Master (level 5) on duty (item 20, the user's answer); linear between.
pub const DETECT_MIN: f64 = 24.0;
pub const DETECT_MAX: f64 = 64.0;
/// A monster this close is sensed through walls; further away it must be in sight.
pub const SENSE_THROUGH_WALLS: f64 = 8.0;
/// Ticks a guard keeps a target it cannot see (beyond `SENSE_THROUGH_WALLS`).
pub const BLIND_KEEP: i32 = 60;
/// A guard striking its target within this many blocks does not turn to a second attacker.
pub const FOCUS_REACH: f64 = 3.0;
/// The blocks a monster near a villager (a child) gains in a guard's choice; "near" is within `GUARD_RADIUS`.
pub const NEAR_VILLAGER_BONUS: f64 = 8.0;
pub const NEAR_CHILD_BONUS: f64 = 12.0;
pub const GUARD_RADIUS: f64 = 6.0;
/// The blocks a monster near a villager gains when no guard fights it yet.
pub const UNGUARDED_BONUS: f64 = 32.0;
/// The cost (blocks) of a monster that already has its share of guards.
pub const FULL_COST: f64 = 1000.0;
/// A guard on a monster over its share looks for a free one this often (ticks), unless it is striking it.
pub const SPREAD_EVERY: i64 = 20;
/// Ticks a target dropped by the patrol leash stays out of the guard's choice.
pub const SHUN_TICKS: i64 = 100;
/// Attack cells an alert keeps per village; two attacks closer than `ALERT_MERGE` blocks are one cell; a guard counts this many blocks per guard already going.
pub const ALERT_CELLS: usize = 4;
pub const ALERT_MERGE: i32 = 12;
pub const ALERT_SPREAD_COST: f64 = 12.0;
/// A guard whose follow range (its detection range) is above `BUDGET_ABOVE` blocks searches its paths with at most `GUARD_PATH_BUDGET` node expansions (then the
/// node nearest the goal so far: the deep hunt's rule).
pub const BUDGET_ABOVE: f64 = 32.0;
pub const GUARD_PATH_BUDGET: u32 = 1500;
/// The path searches one target pick of a guard makes at most (each unreachable candidate costs one).
pub const MAX_PATH_CHECKS: u32 = 3;
/// Door queue: the longest wait, how far ahead on the path a door is looked for, and when a passer has cleared it.
pub const DOOR_WAIT_MAX: i64 = 80;
pub const DOOR_LOOKAHEAD: usize = 3;
pub const DOOR_CLEAR: f64 = 1.6;
/// VOX-FIGHT-RB1: a guard this many blocks nearer a door than the guard that claimed it takes the claim.
pub const DOOR_NEARER: f64 = 1.0;
/// Ticks a guard remembers that a monster has no path to it (M1: no new search meanwhile), while the monster has moved less than `UNREACH_MON_MOVE` and the guard less
/// than `UNREACH_GUARD_MOVE` blocks; a monster closer than `UNREACH_MIN_DIST` (in melee reach: its path changes with every step) is searched again at each pick.
pub const UNREACH_TICKS: i64 = 40;
pub const UNREACH_MON_MOVE: f64 = 2.0;
pub const UNREACH_GUARD_MOVE: f64 = 3.0;
pub const UNREACH_MIN_DIST: f64 = 4.0;
/// VOX-FIGHT-RB23B: how long a guard's failed search on a monster that stays put keeps the board's assignment of it from skipping the guard's sight check.
pub const UNREACH_TRIED: i64 = 600;
/// A guard of the overhaul takes monsters up to this many blocks (horizontal) beyond its village record's radius (H1; vanilla: 0.6 x the village radius).
pub const HOME_MARGIN: i32 = 16;
/// VOX-FIGHT-RB1: a target taken within the leash is kept (and chased) up to this many blocks past it, so a monster at the edge is not let go and taken again every
/// few steps.
pub const LEASH_SLACK: i32 = 8;
/// A door claim not refreshed for this many ticks is free (the passer died or turned away).
pub const DOOR_TTL: i64 = 10;
/// D1 (vox-guard-defend): after a guard turned on an attacker it keeps that target at least this many ticks against a second blow (no ping-pong between two attackers).
pub const SWITCH_COMMIT: i64 = 30;
/// D1: a target with at most this many of the guard's blows of health left, within `DYING_REACH`, is finished first.
pub const DYING_HITS: f64 = 1.5;
pub const DYING_REACH: f64 = 4.0;
/// D1: a target that is striking a villager (a child) within this many blocks of it is kept while the guard is within `PROTECT_REACH` of it.
pub const PROTECT_NEAR: f64 = 4.0;
pub const PROTECT_REACH: f64 = 8.0;
/// D1: a hit guard's attacker stays its target against the spread hand-over for this many ticks.
pub const HIT_STICKY: i64 = 100;
/// D1: a monster that hit a villager counts as "at the villagers" for the guards' choice this many ticks (the nearest free guards take it).
pub const PULL_TICKS: i64 = 100;
/// VOX-GUARD-FIGHT-3 (P19-V1, review R2): a monster within `CONTACT` blocks that is after this guard is `CONTACT_BONUS` blocks cheaper: the guard fights what is on it,
/// not one at the back of the crowd.
pub const CONTACT: f64 = 3.0;
pub const CONTACT_BONUS: f64 = 48.0;
/// P19-V2 / V3 (user 2026-11-22: every guard with a bow from the fletcher shoots creepers and what only a bow can reach): such a monster with no bow on it yet is this many
/// blocks cheaper for a guard with a bow kit, which hands its own target over for it (`vox_guard_spread_keep`).
pub const BOW_FIRST_BONUS: f64 = 24.0;
/// VOX-FIGHT-RB23 (review 4.3, slice 2, the `Contact` rule): a guard fights the monster at its feet (its target within `CONTACT_HOLD` blocks, level) until it is dead or
/// further than that; a blow from a monster within [`CONTACT`] turns a guard whose target is not at its feet; a blow from further away turns nobody that has a target
/// (the assignment's business). This one rule replaces the revenge special cases (commitment window, nearly dead, protecting, unreachable attacker, the sticky attacker).
pub const CONTACT_HOLD: f64 = 4.0;
/// The height difference within which a monster counts as level with the guard (in contact).
pub const CONTACT_DY: f64 = 2.5;
/// VOX-FIGHT-RB23B: the strike in reach takes a monster within this angle (radians) of the guard's look: the one in its way, not one beside it.
pub const STRIKE_CONE: f64 = std::f64::consts::FRAC_PI_4;

/// VOX-FIGHT-RB23: a test-only A/B switch of the combat rebuild's new logic, per thread (the fight bench runs each scene on its own thread: `FIGHT_AB=<mask>` on
/// `voxfight_bench_table` prints every scene with the masked parts off beside the row with them on). Outside the tests every part is always on.
pub mod ab {
    /// Slice 2: the `Contact` rule in place of the revenge special cases.
    pub const CONTACT: u32 = 1;
    /// Slice 3: the village threat board (assignment by arrival time, shares counted from the board, bow-only threats to a bow guard).
    pub const BOARD: u32 = 2;
    /// Slice 2: the strike in reach at every ready blow, in front of the guard (before: every 4th tick, all round).
    pub const STRIKE: u32 = 4;
    /// VOX-FIGHT-POLISH: the `Receive` intent (a melee monster walks into the guard's blow).
    pub const RECEIVE: u32 = 8;
    /// VOX-FIGHT-POLISH: a walk away from a creeper faces it (strafe).
    pub const STRAFE: u32 = 16;
    /// VOX-FIGHT-POLISH: a creeper that hunts a guard with no bow kit is shaken off past its follow range.
    pub const SHAKE: u32 = 32;
    /// VOX-FIGHT-POLISH: a swordsman holds out of an unreachable skeleton's range on its way to the village (before: cover in its range).
    pub const HOLD: u32 = 64;
    /// VOX-FIGHT-POLISH: no path verdict from a guard off the ground (vanilla finds no path for a mob in the air: a knock-back or the spawn tick read as
    /// "unreachable", which dropped targets and made the board move guards).
    pub const AIR: u32 = 128;
    /// VOX-FIGHT-POLISH: the board reads a guard's detection range from its record, not its follow range of the moment.
    pub const RANGE: u32 = 512;
    /// VOX-FIGHT-POLISH: a guard standing in a doorway (fighting there, so holding no claim) keeps it: the next one waits.
    pub const DOORWAY: u32 = 2048;
    /// VOX-FIGHT-POLISH2: the hold out of an unreachable skeleton's range also with a bow guard on the board (before: cover within its range).
    pub const HOLD_KIT: u32 = 4096;
    /// VOX-FIGHT-POLISH2: a creeper is no crowd for the `Receive` intent (it strikes no blow; the guard keeps out of its range anyway).
    pub const CROWD_MELEE: u32 = 8192;

    #[cfg(test)]
    thread_local! {
        /// The parts switched off on this thread.
        pub static OFF: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// Whether the part `bit` runs.
    #[cfg(test)]
    pub fn on(bit: u32) -> bool {
        OFF.with(|o| o.get() & bit == 0)
    }

    #[cfg(not(test))]
    #[inline(always)]
    pub fn on(_bit: u32) -> bool {
        true
    }

    #[cfg(test)]
    thread_local! {
        /// The bench's debug log (`FIGHT_PICK`): lines the scene trace takes.
        pub static LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A line for the bench's trace (tests only, with `FIGHT_PICK` set).
    #[cfg(test)]
    pub fn log(f: impl FnOnce() -> String) {
        if std::env::var("FIGHT_PICK").is_ok() {
            LOG.with(|l| {
                let mut l = l.borrow_mut();
                if l.len() < 40 {
                    l.push(f());
                }
            });
        }
    }

    #[cfg(not(test))]
    #[inline(always)]
    pub fn log(_f: impl FnOnce() -> String) {}
}

/// The detection range (blocks) of a guard of `level` on duty.
pub fn detect_range(level: i32) -> f64 {
    (DETECT_MIN + (DETECT_MAX - DETECT_MIN) * f64::from((level - 1).clamp(0, 4)) / 4.0).clamp(DETECT_MIN, DETECT_MAX)
}

/// The vertical half-height of the detection box: proportional to the range (vanilla: 4 for 16).
pub fn detect_vertical(range: f64) -> f64 {
    (range / 4.0).max(4.0)
}

/// How many guards one monster is worth: 2 for a witch or a blaze, 1 for the common ones.
pub fn threat_of(kind: MobKind) -> u32 {
    match kind {
        MobKind::Witch | MobKind::Blaze => 2,
        _ => 1,
    }
}

/// The share of one monster: (melee guards, archers).
pub fn caps(kind: MobKind) -> (u32, u32) {
    // (VOX-GUARD-DEFEND-2: a creeper is shot, never fought in melee: two archers on it)
    if kind == MobKind::Creeper {
        return (0, 2);
    }
    let t = threat_of(kind);
    (2 * t, t)
}

/// An attack cell of an alert: (ends at, the cell).
pub type AlertCell = (i64, (i32, i32, i32));
/// A guard answering an alert: (village id, the cell, when it chose).
pub type Goer = (i32, (i32, i32, i32), i64);

/// A path verdict of a guard on a monster: (until, the monster's position, the guard's position).
pub type Unreach = (i64, [f64; 3], [f64; 3]);

/// The runtime of this file (`VoxRuntime.combat`; never saved).
#[derive(Clone, Debug, Default)]
pub struct CombatRt {
    /// Guard -> the world time of its last gear change.
    pub gear_changed: HashMap<u64, i64>,
    /// Village id -> its alert's attack cells (ends at, cell).
    pub alert_cells: HashMap<i32, Vec<AlertCell>>,
    /// Guard -> (village id, the cell it answers, when it chose).
    pub alert_goers: HashMap<u64, Goer>,
    /// Door cell -> (the guard passing it, last refresh).
    pub doors: HashMap<(i32, i32, i32), (u64, i64)>,
    /// Guard -> (the door it waits at, since).
    pub door_wait: HashMap<u64, ((i32, i32, i32), i64)>,
    /// (guard, monster) -> until: a target the patrol leash dropped.
    pub shun: HashMap<(u64, u64), i64>,
    /// (guard, monster) -> (until, the monster's position, the guard's position): the monster had no path to it at the last search (M1); valid while neither has moved on.
    pub unreach: HashMap<(u64, u64), Unreach>,
    /// Guard -> the world time it last turned on an attacker (the commitment window of D1).
    pub switched: HashMap<u64, i64>,
    /// Monster -> until: it hit a villager (the guards' choice counts it as at the villagers).
    pub hit_villager: HashMap<u64, i64>,
    /// Retargets on a hit so far (the tests read it).
    pub retargets: u64,
    /// Path searches of the guards' picks and spread checks so far (the tests read it).
    pub searches: u64,
    /// Hand-overs so far (a guard let its target go for another): the tests read it.
    pub handovers: u64,
    /// Spread checks so far (the tests read it).
    pub checks: u64,
    /// VOX-FIGHT-RB23: the village threat boards (`board.rs`), rebuilt by the menace scan.
    pub boards: Vec<super::board::Board>,
    /// The world time the boards were last built.
    pub boards_at: i64,
    /// Board refreshes outside the menace scan so far (the tests read it).
    pub refreshes: u64,
}

/// A monster in a guard's box: (id, position, kind, its own target).
type Mon = (u64, (f64, f64, f64), MobKind, Option<u64>);

/// One candidate of a guard's choice.
#[derive(Clone, Copy, Debug)]
pub struct Cand {
    pub id: u64,
    pub dist: f64,
    pub melee: u32,
    pub archers: u32,
    pub caps: (u32, u32),
    pub near_villager: bool,
    pub near_child: bool,
    /// A creeper (its share is archers only, whatever the guard holds).
    pub creeper: bool,
    /// After this guard, within `CONTACT` blocks.
    pub contact: bool,
    /// For a guard with a bow kit: a creeper, or a monster a swordsman found no way to, that no bow is on yet.
    pub bow_first: bool,
    /// VOX-FIGHT-RB23: the village board assigns this monster to the guard.
    pub assigned: bool,
}

/// The cost of a candidate for a guard (`archer`: it fights with the bow): the distance, less the villagers' bonus, plus `FULL_COST` when the monster has its share.
pub fn cost(c: &Cand, archer: bool) -> f64 {
    let full = !c.assigned && if archer || c.creeper { c.archers >= c.caps.1 } else { c.melee >= c.caps.0 };
    let bonus = if c.near_child {
        NEAR_CHILD_BONUS
    } else if c.near_villager {
        NEAR_VILLAGER_BONUS
    } else {
        0.0
    };
    // (a monster at the villagers that no guard fights yet comes first: the guards spread over the sides of the village)
    let alone = if bonus > 0.0 && c.melee + c.archers == 0 { UNGUARDED_BONUS } else { 0.0 };
    let contact = if c.contact { CONTACT_BONUS } else { 0.0 };
    let bow = if c.bow_first { BOW_FIRST_BONUS } else { 0.0 };
    let assigned = if c.assigned { super::board::ASSIGNED_BONUS } else { 0.0 };
    c.dist - bonus - alone - contact - bow - assigned + if full { FULL_COST } else { 0.0 }
}

/// The order a guard tries its candidates in: cheapest first, ties by id.
pub fn order(cands: &mut [Cand], archer: bool) {
    cands.sort_by(|a, b| cost(a, archer).total_cmp(&cost(b, archer)).then(a.id.cmp(&b.id)));
}

/// The attack cell a guard answers: the one with the least distance plus `ALERT_SPREAD_COST` per guard already going there (ties: the first cell).
pub fn pick_cell(pos: (f64, f64), cells: &[(i32, i32, i32)], goers: &[usize]) -> Option<usize> {
    (0..cells.len()).min_by(|&a, &b| {
        let c = |i: usize| {
            let (dx, dz) = (f64::from(cells[i].0) + 0.5 - pos.0, f64::from(cells[i].2) + 0.5 - pos.1);
            (dx * dx + dz * dz).sqrt() + ALERT_SPREAD_COST * goers.get(i).copied().unwrap_or(0) as f64
        };
        c(a).total_cmp(&c(b)).then(a.cmp(&b))
    })
}

/// Whether the guard `v` fights with the bow now (the hand shows it).
fn is_archer(l: &LivingBase) -> bool {
    l.equipment[0].as_ref().is_some_and(|s| s.id == super::fletcher::BOW)
}

/// A guard of the overhaul (not a bandit).
pub(in crate::world) fn is_guard(ax: &AnimalCtx) -> bool {
    ax.kind == MobKind::Villager && ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit)
}

impl World {
    /// The village record of a guard: the vanilla lookup's, else the record around its post or its bell (a guard at the edge of the village, or out on its
    /// rounds, keeps its own village's watch and alert: item 17).
    pub(in crate::world) fn vox_guard_rec(&self, ax: &AnimalCtx) -> Option<usize> {
        if let Some(ri) = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)) {
            return Some(ri);
        }
        let v = ax.vil.vox.as_deref().filter(|v| v.prof == Prof::Guard)?;
        let p = v.job.or(v.bell)?;
        let vox = self.vox.as_ref()?;
        vox.villages.iter().position(|r| {
            let (dx, dz) = (i64::from(p[0] - r.center.0), i64::from(p[2] - r.center.2));
            let lim = i64::from(r.radius + 16);
            dx * dx + dz * dz <= lim * lim
        })
    }

    /// Item 17: whether a guard's gear change from `on` to `want` may start now: arming for an alert always may; otherwise not within `GEAR_COMMIT` ticks of the last
    /// change, and taking the gear off waits while the guard has a target or its village is alert.
    pub(in crate::world) fn vox_gear_change_allowed(&self, e: &EntityBase, ax: &AnimalCtx, on: bool, want: bool, alerted: bool) -> bool {
        if on == want {
            return true;
        }
        if want && alerted {
            return true;
        }
        if !want && (ax.attack_target.is_some() || alerted) {
            return false;
        }
        let last = self.vox.as_ref().and_then(|v| v.rt.combat.gear_changed.get(&e.id).copied());
        last.is_none_or(|t| self.time - t >= GEAR_COMMIT || self.time < t)
    }

    /// The gear state just changed (`duty.rs`): the commitment starts.
    pub(in crate::world) fn vox_gear_changed(&mut self, id: u64) {
        let now = self.time;
        if let Some(v) = self.vox.as_mut() {
            let m = &mut v.rt.combat.gear_changed;
            if m.len() > 512 {
                m.retain(|_, t| now - *t < GEAR_COMMIT);
            }
            m.insert(id, now);
        }
    }

    /// A new attack cell of village `vid`'s alert (`guards.rs` `vox_guard_alert`).
    pub(in crate::world) fn vox_alert_cell_add(&mut self, vid: i32, until: i64, cell: (i32, i32, i32)) {
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        let cells = vox.rt.combat.alert_cells.entry(vid).or_default();
        cells.retain(|c| c.0 > now);
        let near = |c: &(i32, i32, i32)| (c.0 - cell.0).abs() <= ALERT_MERGE && (c.2 - cell.2).abs() <= ALERT_MERGE;
        if let Some(c) = cells.iter_mut().find(|c| near(&c.1)) {
            // (the same side: the alert there lasts; the cell stays where it was, so the guards going there keep their walk)
            c.0 = until;
            return;
        }
        if cells.len() >= ALERT_CELLS {
            // (the oldest side gives way)
            if let Some(i) = (0..cells.len()).min_by_key(|&i| cells[i].0) {
                cells.remove(i);
            }
        }
        cells.push((until, cell));
    }

    /// The attack cell guard `e` of village `vid` answers (`fallback`: the alert's latest cell): the one it chose while that is still alert, else a new choice.
    pub(in crate::world) fn vox_alert_cell_for(&mut self, e: &EntityBase, vid: i32, fallback: (i32, i32, i32)) -> (i32, i32, i32) {
        let now = self.time;
        let em = &self.entity_map;
        let Some(vox) = self.vox.as_mut() else { return fallback };
        let rt = &mut vox.rt.combat;
        let cells: Vec<(i32, i32, i32)> = rt.alert_cells.get(&vid).map(|c| c.iter().filter(|c| c.0 > now).map(|c| c.1).collect()).unwrap_or_default();
        if cells.len() <= 1 {
            return cells.first().copied().unwrap_or(fallback);
        }
        if let Some(&(v, c, _)) = rt.alert_goers.get(&e.id) {
            if v == vid && cells.contains(&c) {
                return c;
            }
        }
        if rt.alert_goers.len() > 256 {
            rt.alert_goers.retain(|_, g| now - g.2 < 1200);
        }
        let goers: Vec<usize> = cells.iter().map(|c| rt.alert_goers.iter().filter(|(id, g)| **id != e.id && g.0 == vid && g.1 == *c && matches!(em.get(id), Some(Entity::PathMob(o)) if !o.base.removed && o.living.health > 0.0)).count()).collect();
        let i = pick_cell((e.x, e.z), &cells, &goers).unwrap_or(0);
        rt.alert_goers.insert(e.id, (vid, cells[i], now));
        cells[i]
    }

    /// Item 20/21: the target of a guard's monster goal (`targets.rs`, `ActiveMonster.canStart` for a guard): the monsters in its detection box (in sight beyond
    /// `SENSE_THROUGH_WALLS`, not shunned), in the order of [`cost`]; the first that passes the vanilla target checks (reach by path included).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_guard_target_pick(
        &mut self,
        e: &EntityBase,
        l: &mut LivingBase,
        m: &MobBase,
        nav: &Navigation,
        ax: &AnimalCtx,
        nav_flag: &mut i32,
        nav_cooldown: &mut i32,
    ) -> Option<u64> {
        let kit = self.vox_menace_shoots_creepers(ax);
        // (VOX-FIGHT-RB23: a guard on no board yet - the monsters came since the last scan - has the boards built now, once a tick at most)
        // (review 1124 #1: only for a guard the build takes in - on duty or fighting, not out on patrol, not a follower, not a warden - and at most once a
        // scan period: a quiet village's guards are on no board, and their picks had the whole world's boards rebuilt about every tick)
        if ab::on(ab::BOARD) && self.vox_board_of(e.id).is_none() && self.vox_board_takes(e, m, ax) && self.vox.as_ref().is_some_and(|v| self.time - v.rt.combat.boards_at >= super::menace::SCAN_EVERY) {
            self.vox_board_refresh((e.id, l.follow_range()));
        }
        let mut cands = self.vox_guard_cands(e, l, kit)?;
        let archer = is_archer(l);
        order(&mut cands, archer);
        // (VOX-FIGHT-RB23: the board's assignment is tried first, unless a monster after this guard is at its feet)
        if let Some(i) = cands.iter().position(|c| c.assigned).filter(|_| !cands[0].contact) {
            let a = cands.remove(i);
            cands.insert(0, a);
        }
        // (each candidate has its own path verdict - one unreachable monster must not turn the reachable ones down - and a pick makes at most MAX_PATH_CHECKS searches)
        let mut searches = 0;
        for c in cands {
            // (VOX-GUARD-DEFEND-2: a monster inside an infested house is known from the village's scan: no sight needed)
            // (VOX-FIGHT-RB23: the board's assignment needs no sight: the village's scan knows where it is. RB23B: unless this guard already found no way to it
            // where it stands: then, as before the board, it looks again once it sees it - a swordsman in cover from a ledge skeleton searched every 40 ticks)
            let far = c.dist > SENSE_THROUGH_WALLS && !(c.assigned && !self.vox_unreach_tried(e.id, c.id)) && !self.vox_menace_house_mob(c.id);
            if far && !self.mob_can_see_cached(e, l, c.id) {
                // (VOX-GUARD-TACTICS: an archer takes a creeper it cannot see from here when a cell with a line of sight exists)
                if !(kit && self.vox_vantage_pickable(e, ax, c.id, c.dist)) {
                    continue;
                }
            }
            // (review 1124 #2: the board's bow pull beyond this guard's range - user 2026-11-23, the nearest bow guard at any distance - is taken without a path
            // search, which cannot reach that far: the vantage walk brings the guard over and the target goal keeps it while the board does)
            if c.assigned && kit && c.dist > l.follow_range() {
                self.vox_vantage_mark(e.id, c.id);
                (*nav_flag, *nav_cooldown) = (1, 0);
                return Some(c.id);
            }
            let (mut flag, mut cooldown) = (0, 0);
            let ok = self.track_can_target(e, l, m, nav, ax, Some(c.id), false, Some((&mut flag, &mut cooldown)));
            ab::log(|| format!("pick t{} g{} c{} d{:.1} as{} ok{ok} fl{flag}", self.time, e.id, c.id, c.dist, c.assigned));
            if ok {
                (*nav_flag, *nav_cooldown) = (flag, cooldown);
                return Some(c.id);
            }
            // (VOX-GUARD-TACTICS: no guard can walk to it, an archer shoots it: a skeleton on a hill or across water; every other check of the pick passes)
            // (P19-V3: at any distance of its detection: a far bow guard walks to a cell with a line within the bow's reach, `vantage.rs`)
            if flag == 2 && kit && self.vox_menace_on() && self.mob_can_see_cached(e, l, c.id) && self.track_can_target(e, l, m, nav, ax, Some(c.id), false, None) {
                self.vox_vantage_mark(e.id, c.id);
                (*nav_flag, *nav_cooldown) = (1, cooldown);
                return Some(c.id);
            }
            // (a fresh state that ends with a cooldown set means the candidate got as far as the path search)
            if cooldown > 0 {
                self.vox_unreach_note(e, c.id, c.dist, flag);
                searches += 1;
                if searches >= MAX_PATH_CHECKS {
                    break;
                }
            }
        }
        None
    }

    /// H1: `PathFinderMobEntity.isValidGoalTarget` for a guard of the overhaul: the vanilla home (0.6 x the village radius around the centre, 3D) is a
    /// leash that kept guards from monsters at the edge; a guard takes what is within its village record's radius + `HOME_MARGIN` (horizontal). Anyone else, or a guard
    /// without a record: the vanilla check.
    pub(in crate::world) fn vox_goal_target_ok(&self, ax: &AnimalCtx, x: i32, y: i32, z: i32) -> bool {
        self.vox_goal_target_within(ax, x, y, z, 0)
    }

    /// VOX-FIGHT-RB1: the leash of a target already taken (the attack goal's run, the target goal's keep): [`LEASH_SLACK`] blocks past the leash of the choice.
    pub(in crate::world) fn vox_goal_target_kept(&self, ax: &AnimalCtx, x: i32, y: i32, z: i32) -> bool {
        self.vox_goal_target_within(ax, x, y, z, LEASH_SLACK)
    }

    fn vox_goal_target_within(&self, ax: &AnimalCtx, x: i32, y: i32, z: i32, slack: i32) -> bool {
        if self.vox.is_some() && is_guard(ax) {
            if let Some(r) = self.vox_guard_rec(ax).and_then(|ri| self.vox.as_ref().and_then(|v| v.villages.get(ri))) {
                let (dx, dz) = (i64::from(x - r.center.0), i64::from(z - r.center.2));
                let lim = i64::from(r.radius + HOME_MARGIN + slack);
                return dx * dx + dz * dz <= lim * lim;
            }
        }
        ax.vil.is_valid_goal_target(x, y, z)
    }

    /// VOX-FIGHT-POLISH: a path search of guard `e` now says something (it stands on the ground or swims: vanilla `canNavigate`).
    fn vox_may_search(&mut self, e: &EntityBase, l: &LivingBase, nav: &Navigation) -> bool {
        !ab::on(ab::AIR) || self.nav_can_update(e, l, nav)
    }

    /// Review 1124 #1: guard `e` is one the board build takes in (`vox_board_build`: on duty or fighting, not out on patrol, no patrol assignment, no door warden).
    fn vox_board_takes(&self, e: &EntityBase, m: &MobBase, ax: &AnimalCtx) -> bool {
        let (Some(v), Some(vox)) = (ax.vil.vox.as_deref(), self.vox.as_ref()) else { return false };
        (v.duty == crate::vox_ext::types::duty::ON || m.attack_target.is_some()) && !self.vox_out_on_patrol(&vox.cfg, v) && !vox.rt.assign.contains_key(&e.id) && !self.vox_is_warden(e.id)
    }

    /// VOX-FIGHT-RB23B: guard `g` found no path to monster `t` within the last [`UNREACH_TRIED`] ticks, and `t` has not moved `UNREACH_MON_MOVE` since.
    fn vox_unreach_tried(&self, g: u64, t: u64) -> bool {
        let Some(Entity::PathMob(o)) = self.entity_map.get(&t) else { return false };
        let now = self.time;
        self.vox.as_ref().and_then(|v| v.rt.combat.unreach.get(&(g, t))).is_some_and(|c| {
            c.0 > now - UNREACH_TRIED && (c.1[0] - o.base.x).powi(2) + (c.1[1] - o.base.y).powi(2) + (c.1[2] - o.base.z).powi(2) <= UNREACH_MON_MOVE * UNREACH_MON_MOVE
        })
    }

    /// M1: the path verdict of a search for guard `g` on monster `t` (`flag` 2: no path): remembered `UNREACH_TICKS`.
    fn vox_unreach_note(&mut self, e: &EntityBase, t: u64, dist: f64, flag: i32) {
        let now = self.time;
        let mon = match self.entity_map.get(&t) {
            Some(Entity::PathMob(o)) => [o.base.x, o.base.y, o.base.z],
            _ => return,
        };
        let Some(v) = self.vox.as_mut() else { return };
        v.rt.combat.searches += 1;
        // (VOX-FIGHT-POLISH: off the ground no search finds a path - vanilla `canNavigate` - so a failed one says nothing about the way: no verdict)
        if flag == 2 && dist >= UNREACH_MIN_DIST && (e.on_ground || !ab::on(ab::AIR)) {
            let u = &mut v.rt.combat.unreach;
            if u.len() > 256 {
                u.retain(|_, c| c.0 > now);
            }
            u.insert((e.id, t), (now + UNREACH_TICKS, mon, [e.x, e.y, e.z]));
        }
    }

    /// The candidates of guard `e`: the monsters (creepers only for an archer, not endermen) in its detection box with the guards already on each and the villagers near each.
    /// One entity query. `None`: no monster at all.
    fn vox_guard_cands(&self, e: &EntityBase, l: &LivingBase, creepers: bool) -> Option<Vec<Cand>> {
        if let Some(b) = self.vox_board_of(e.id) {
            return self.vox_board_cands(b, e, l, creepers);
        }
        let range = l.follow_range();
        let b = e.shape.grown(range, detect_vertical(range), range);
        let now = self.time;
        let shun = self.vox.as_ref().map(|v| &v.rt.combat.shun);
        let pulled = self.vox.as_ref().map(|v| &v.rt.combat.hit_villager);
        let unreach = self.vox.as_ref().map(|v| &v.rt.combat.unreach);
        // (P19-V3: the monsters some guard found no way to: a guard with a bow takes them first)
        let no_way: Vec<u64> = if creepers { unreach.map_or_else(Vec::new, |u| u.iter().filter(|(_, c)| c.0 > now).map(|((_, m), _)| *m).collect()) } else { Vec::new() };
        let d2 = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
        let mut mons: Vec<Mon> = Vec::new();
        // (SRV-PERF-4: the monsters first, by the monster bit of the section lists alone: a box without one - most of the time - ends here, without a walk of the villagers in it.
        // The villagers are walked by a second query; each query keeps the list order of its own entries, which is all either result depends on)
        self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
            if id == e.id {
                return;
            }
            let Entity::PathMob(o) = en else { return };
            if o.base.removed || o.living.health <= 0.0 || !super::super::targets::is_monster_kind(o.kind) {
                return;
            }
            if matches!(o.kind, MobKind::Enderman) || (o.kind == MobKind::Creeper && !creepers) || shun.is_some_and(|s| s.get(&(e.id, id)).is_some_and(|t| *t > now)) || unreach.is_some_and(|s| s.get(&(e.id, id)).is_some_and(|c| c.0 > now && d2(c.1, [o.base.x, o.base.y, o.base.z]) <= UNREACH_MON_MOVE * UNREACH_MON_MOVE && d2(c.2, [e.x, e.y, e.z]) <= UNREACH_GUARD_MOVE * UNREACH_GUARD_MOVE)) {
                return;
            }
            mons.push((id, (o.base.x, o.base.y, o.base.z), o.kind, o.mob.attack_target));
        });
        if mons.is_empty() {
            return None;
        }
        // (the guards already on each target: a handful of targets, so a list, not a hash map)
        let mut on: Vec<(u64, (u32, u32))> = Vec::new();
        let mut folk: Vec<(u64, (f64, f64, f64), bool)> = Vec::new();
        // (`entities_in_box_of` without the list of ids and the lookup of each: the same entities in the same order; only mobs are looked at, no spectator is one)
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            if id == e.id {
                return;
            }
            let Entity::PathMob(o) = en else { return };
            if o.base.removed || o.living.health <= 0.0 || o.kind != MobKind::Villager {
                return;
            }
            match o.vil.vox.as_deref() {
                Some(v) if v.prof == Prof::Guard && !v.bandit => {
                    if let Some(t) = o.mob.attack_target {
                        let i = match on.iter().position(|(k, _)| *k == t) {
                            Some(i) => i,
                            None => {
                                on.push((t, (0, 0)));
                                on.len() - 1
                            }
                        };
                        let c = &mut on[i].1;
                        if is_archer(&o.living) {
                            c.1 += 1;
                        } else {
                            c.0 += 1;
                        }
                    }
                }
                Some(v) if v.bandit => {}
                _ => folk.push((id, (o.base.x, o.base.y, o.base.z), o.age < 0)),
            }
        });
        let r2 = GUARD_RADIUS * GUARD_RADIUS;
        Some(
            mons.into_iter()
                .map(|(id, p, kind, hunts)| {
                    let (dx, dy, dz) = (p.0 - e.x, p.1 - e.y, p.2 - e.z);
                    // (near a villager, or after one: its target)
                    let near = |child: bool| folk.iter().any(|(f, q, c)| (!child || *c) && (Some(*f) == hunts || ((q.0 - p.0).powi(2) + (q.2 - p.2).powi(2) <= r2 && (q.1 - p.1).abs() < 3.0)));
                    let (melee, archers) = on.iter().find(|(k, _)| *k == id).map(|(_, c)| *c).unwrap_or_default();
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                    let creeper = kind == MobKind::Creeper;
                    let bow_first = creepers && archers == 0 && (creeper || no_way.contains(&id));
                    Cand {
                        id,
                        dist,
                        melee,
                        archers,
                        caps: caps(kind),
                        near_villager: near(false) || pulled.is_some_and(|h| h.get(&id).is_some_and(|u| *u > now)),
                        near_child: near(true) || self.vox_menace_house_mob(id),
                        creeper,
                        contact: hunts == Some(e.id) && dist <= CONTACT,
                        bow_first,
                        assigned: false,
                    }
                })
                .collect(),
        )
    }

    /// VOX-FIGHT-RB23: [`Self::vox_guard_cands`] from the village board `b` (no entity query): its threats in the guard's detection box (the one assigned to it at any
    /// distance), the shares counted from the board, the places read now.
    fn vox_board_cands(&self, b: &super::board::Board, e: &EntityBase, l: &LivingBase, creepers: bool) -> Option<Vec<Cand>> {
        let range = l.follow_range();
        let vr = detect_vertical(range);
        let now = self.time;
        let combat = &self.vox.as_ref()?.rt.combat;
        let mine = b.assigned(e.id);
        let d2 = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
        let mut out = Vec::new();
        for t in &b.threats {
            let Some(Entity::PathMob(o)) = self.entity_map.get(&t.id) else { continue };
            if o.base.removed || o.living.health <= 0.0 || (t.kind == MobKind::Creeper && !creepers) {
                continue;
            }
            let p = [o.base.x, o.base.y, o.base.z];
            let assigned = mine == Some(t.id);
            let (dx, dy, dz) = (p[0] - e.x, p[1] - e.y, p[2] - e.z);
            if !assigned && (dx.abs() > range || dz.abs() > range || dy.abs() > vr) {
                continue;
            }
            if combat.shun.get(&(e.id, t.id)).is_some_and(|u| *u > now)
                || combat.unreach.get(&(e.id, t.id)).is_some_and(|c| c.0 > now && d2(c.1, p) <= UNREACH_MON_MOVE * UNREACH_MON_MOVE && d2(c.2, [e.x, e.y, e.z]) <= UNREACH_GUARD_MOVE * UNREACH_GUARD_MOVE)
            {
                continue;
            }
            let (melee, archers) = b.on(t, e.id);
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            let creeper = t.kind == MobKind::Creeper;
            out.push(Cand {
                id: t.id,
                dist,
                melee,
                archers,
                caps: caps(t.kind),
                near_villager: t.near_villager,
                near_child: t.near_child,
                creeper,
                contact: o.mob.attack_target == Some(e.id) && dist <= CONTACT,
                bow_first: creepers && archers == 0 && (creeper || t.bow_only),
                assigned,
            });
        }
        (!out.is_empty()).then_some(out)
    }

    /// Item 20-22: whether a guard keeps its monster target (`targets.rs`, `ActiveMonster.shouldContinue` for a guard; the vanilla checks ran before and passed):
    /// beyond `SENSE_THROUGH_WALLS` a target out of sight is kept `BLIND_KEEP` ticks; every `SPREAD_EVERY` ticks a guard not striking its target, on a monster
    /// over its share (and not striking it), lets it go when a monster with room is in range, and a guard that shares its target with another lets it go for a
    /// monster at the villagers that nobody fights (the selector then picks that one in the same pass).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_guard_target_keep(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, blind: &mut i32) -> bool {
        let Some(t) = m.attack_target else { return false };
        let Some((tx, ty, tz, ..)) = self.target_body(t) else { return false };
        // (audit 1124 M2: creepers never get the sword. A guard that has no bow kit any more - out of arrows, off duty - lets a creeper target go; the menace code then keeps it
        // out of the blast range, a lit fuse included)
        if matches!(self.entity_map.get(&t), Some(Entity::PathMob(o)) if o.kind == MobKind::Creeper) && !self.vox_menace_shoots_creepers(ax) {
            return false;
        }
        let d = ((e.x - tx).powi(2) + (e.y - ty).powi(2) + (e.z - tz).powi(2)).sqrt();
        // VOX-GUARD-TACTICS: a swordsman under a target 3 blocks above it for 60 ticks gives it up; an archer shoots it from further away
        if self.vox_vantage_above_stall(e, ax, t) == Some(true) {
            return false;
        }
        if d > SENSE_THROUGH_WALLS && !self.vox_menace_house_mob(t) {
            if self.mob_can_see_cached(e, l, t) || self.vox_vantage_walking(e.id, t) {
                *blind = 0;
            } else {
                *blind += 1;
                if *blind > BLIND_KEEP {
                    return false;
                }
            }
        } else {
            *blind = 0;
        }
        if (self.time + e.id as i64) % SPREAD_EVERY != 0 {
            return true;
        }
        if ab::on(ab::CONTACT) {
            // (VOX-FIGHT-RB23, the `Contact` rule: the monster at the guard's feet is fought until it is dead or `CONTACT_HOLD` away; nothing hands it over)
            if (tx - e.x).hypot(tz - e.z) <= CONTACT_HOLD && (ty - e.y).abs() < CONTACT_DY {
                return true;
            }
        } else if l.attacker == Some(t) && i64::from(e.ticks - l.last_attacked_time) < HIT_STICKY {
            // (D1: what has just hit the guard is not handed over)
            return true;
        }
        // (a patrol follower fights what its leader gave it: the leader's assignment is spread already, `patrols.rs`)
        if self.vox.as_ref().is_some_and(|v| v.rt.assign.contains_key(&e.id)) {
            return true;
        }
        // (P19-V1, review R1: a swordsman whose chase found no path to a target it cannot strike lets it go; the pick then takes one it can reach)
        if !is_archer(l) && nav.path.is_none() && d > CONTACT && !self.vox_vantage_marked(e.id, t) && self.vox_may_search(e, l, nav) {
            let (mut flag, mut cooldown) = (0, 0);
            if !self.track_can_target(e, l, m, nav, ax, Some(t), false, Some((&mut flag, &mut cooldown))) && flag == 2 {
                self.vox_unreach_note(e, t, d, flag);
                return false;
            }
        }
        // (VOX-FIGHT-RB23: the board assigns this guard another monster: it hands its target over; the pick takes the assigned one first. Only when the board
        // knew this target: one taken since - a blow, the pick - waits for the next board)
        let board = self.vox_board_of(e.id).and_then(|b| b.assigned(e.id).map(|a| (a, b.guards.iter().find(|g| g.id == e.id).and_then(|g| g.target))));
        if let Some((a, known)) = board {
            // (review 1124 #5: and only to one the pick would take - not one this guard found no way to and cannot see: it dropped its fight every 20 ticks)
            if a != t && known == Some(t) && self.entity_alive(a) && (!self.vox_unreach_tried(e.id, a) || self.mob_can_see_cached(e, l, a)) {
                if let Some(v) = self.vox.as_mut() {
                    v.rt.combat.handovers += 1;
                }
                return false;
            }
            return true;
        }
        let keep = self.vox_guard_spread_keep(e, l, m, nav, ax, t, d);
        if !keep {
            if let Some(v) = self.vox.as_mut() {
                v.rt.combat.handovers += 1;
            }
        }
        keep
    }

    /// The spread part of [`Self::vox_guard_target_keep`]: `false` to hand the target `t` (at `d` blocks) over.
    #[allow(clippy::too_many_arguments)]
    fn vox_guard_spread_keep(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, t: u64, d: f64) -> bool {
        if let Some(v) = self.vox.as_mut() {
            v.rt.combat.checks += 1;
        }
        let Some(cands) = self.vox_guard_cands(e, l, self.vox_menace_shoots_creepers(ax)) else { return true };
        let archer = is_archer(l);
        let Some(mine) = cands.iter().find(|c| c.id == t) else { return true };
        // (the counts are the other guards': the guard itself is not in the query. Over the share: the others fill it already)
        let over = if archer { mine.archers >= mine.caps.1 } else { mine.melee >= mine.caps.0 };
        // a monster at the villagers that nobody fights, while another guard has this one: one guard peels off to it
        let shared = mine.melee + mine.archers >= 1;
        let seen = |w: &mut World, l: &mut LivingBase, c: &Cand| c.dist <= SENSE_THROUGH_WALLS || w.vox_menace_house_mob(c.id) || w.mob_can_see_cached(e, l, c.id);
        if shared {
            // (L1: only a monster that the pick would take counts: the same checks - sight, home, path - and at most MAX_PATH_CHECKS searches)
            let mut searches = 0;
            for c in cands.iter().filter(|c| c.id != t && c.melee + c.archers == 0 && (c.near_villager || c.near_child)) {
                if !seen(self, l, c) {
                    continue;
                }
                let (mut flag, mut cooldown) = (0, 0);
                if self.track_can_target(e, l, m, nav, ax, Some(c.id), false, Some((&mut flag, &mut cooldown))) {
                    return false;
                }
                if cooldown > 0 {
                    self.vox_unreach_note(e, c.id, c.dist, flag);
                    searches += 1;
                    if searches >= MAX_PATH_CHECKS {
                        break;
                    }
                }
            }
        }
        // (P19-V2 / V3: a guard with a bow kit, not striking, leaves its target for a creeper or a monster only a bow reaches that no bow is on)
        if d > FOCUS_REACH && !mine.bow_first && cands.iter().any(|c| c.id != t && c.bow_first && c.dist <= super::archers::RANGE_MAX && seen(self, l, c)) {
            return false;
        }
        // (striking its own target, a guard does not hand it over for a free one elsewhere)
        if !over || d <= FOCUS_REACH {
            return true;
        }
        for c in cands.iter().filter(|c| c.id != t && (if archer { c.archers < c.caps.1 } else { c.melee < c.caps.0 })) {
            if seen(self, l, c) {
                return false;
            }
        }
        true
    }

    /// VOX-FIGHT-RB1 (review R1; after the target selector and the patrol hook, `mobs.rs`): a guard's target beyond the leash of a taken target
    /// ([`Self::vox_goal_target_kept`]) is let go, whoever set it. The attack goal of a guard runs while it has a target (no leash check of its own), so the guard
    /// never stands with a target nothing acts on, and the schedule goal (which yields to a guard with a target) takes it back at once. A patrol follower's target
    /// from its leader, and the target of a patrol out at night, are the patrol leash's (`patrols.rs`).
    pub(in crate::world) fn vox_fight_leash_hook(&mut self, e: &EntityBase, m: &mut MobBase, ax: &AnimalCtx) {
        let Some(t) = m.attack_target else { return };
        let Some(vox) = self.vox.as_ref() else { return };
        if !is_guard(ax) || vox.rt.assign.get(&e.id) == Some(&t) {
            return;
        }
        // (a patrol out at night fights inside its own leash, round its leader: `patrols.rs`)
        let cfg = vox.cfg.clone();
        if ax.vil.vox.as_deref().is_some_and(|v| self.vox_out_on_patrol(&cfg, v)) {
            return;
        }
        let Some((tx, ty, tz, ..)) = self.target_body(t) else { return };
        if !self.vox_goal_target_kept(ax, floor_d(tx), floor_d(ty), floor_d(tz)) {
            m.attack_target = None;
        }
    }

    /// D1 (vox-guard-defend, playtest 0.7.18: "villagers need to be able to change targets based on if they were just hit"): whether a guard hit by `attacker` keeps its
    /// current target instead of turning on the attacker. It turns, unless: it turned on a blow less than `SWITCH_COMMIT` ticks ago (no ping-pong); its target is
    /// nearly dead and at its feet (it finishes it: item 22); its target is striking a villager next to it, with the guard close; or the attacker cannot be reached
    /// by a guard that has no bow (the path verdict of the pick: it would stand under a skeleton on a hill while the zombie at its back hits it).
    pub(in crate::world) fn vox_guard_keeps_focus(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, attacker: Option<u64>) -> bool {
        let Some(cur) = m.attack_target.filter(|t| Some(*t) != attacker) else { return false };
        let Some(Entity::PathMob(o)) = self.entity_map.get(&cur) else { return false };
        if o.base.removed || o.living.health <= 0.0 {
            return false;
        }
        if ab::on(ab::CONTACT) {
            return self.vox_contact_keeps(e, (o.base.x, o.base.y, o.base.z), attacker);
        }
        let now = self.time;
        if self.vox.as_ref().is_some_and(|v| v.rt.combat.switched.get(&e.id).is_some_and(|t| now - *t < SWITCH_COMMIT)) {
            return true;
        }
        let d = ((o.base.x - e.x).powi(2) + (o.base.z - e.z).powi(2)).sqrt();
        let level = (o.base.y - e.y).abs() < 2.5;
        let blow = l.attack_damage.unwrap_or(2.0).max(1.0);
        if d <= DYING_REACH && level && f64::from(o.living.health) <= blow * DYING_HITS {
            return true;
        }
        // (the target is on a villager, or a child, next to it)
        if d <= PROTECT_REACH {
            if let Some(Entity::PathMob(v)) = o.mob.attack_target.filter(|v| *v != e.id).and_then(|v| self.entity_map.get(&v)) {
                if v.kind == MobKind::Villager && v.living.health > 0.0 && ((v.base.x - o.base.x).powi(2) + (v.base.z - o.base.z).powi(2)).sqrt() <= PROTECT_NEAR {
                    return true;
                }
            }
        }
        // (an attacker that cannot be reached, and that the guard cannot shoot: not worth turning for)
        if let Some(a) = attacker {
            if !is_archer(l) && self.vox_attacker_unreachable(e, l, m, nav, ax, a) {
                return true;
            }
        }
        false
    }

    /// VOX-FIGHT-RB23 (the `Contact` rule): whether a guard whose target stands at `cur` keeps it against a blow from `attacker`: a target in contact (within
    /// [`CONTACT`], level) is fought on; else the guard turns on an attacker in contact, and keeps its target against one further away. (RB23B: kept within
    /// `CONTACT`, not `CONTACT_HOLD`: a lone guard in a crowd held a zombie knocked out of its reach while two others struck it; A2 kills 7 -> 8.)
    fn vox_contact_keeps(&self, e: &EntityBase, cur: (f64, f64, f64), attacker: Option<u64>) -> bool {
        let at_feet = |p: (f64, f64, f64), r: f64| (p.0 - e.x).hypot(p.2 - e.z) <= r && (p.1 - e.y).abs() < CONTACT_DY;
        let Some((ax_, ay, az, ..)) = attacker.and_then(|a| self.target_body(a)) else { return true };
        let hit_at_feet = at_feet((ax_, ay, az), CONTACT);
        if at_feet(cur, CONTACT) {
            return true;
        }
        !hit_at_feet
    }

    /// D1: whether the path search of the pick finds no way to `a` (one search per call; a hit is rare). A mob close by (within 4 blocks) always counts as reachable.
    fn vox_attacker_unreachable(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, a: u64) -> bool {
        let Some((tx, ty, tz, ..)) = self.target_body(a) else { return false };
        if (tx - e.x).abs() < 4.0 && (tz - e.z).abs() < 4.0 && (ty - e.y).abs() < 3.0 || !self.vox_may_search(e, l, nav) {
            return false;
        }
        let (mut flag, mut cooldown) = (0, 0);
        let ok = self.track_can_target(e, l, m, nav, ax, Some(a), false, Some((&mut flag, &mut cooldown)));
        !ok && flag == 2
    }

    /// D1: a guard turned on `attacker` (from `prev`): the commitment window starts.
    pub(in crate::world) fn vox_guard_retargeted(&mut self, id: u64, prev: Option<u64>, attacker: Option<u64>) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let c = &mut v.rt.combat;
        if ab::on(ab::CONTACT) {
            // (the `Contact` rule needs no commitment window)
            if prev.is_some() && prev != attacker {
                c.retargets += 1;
            }
            return;
        }
        if c.switched.len() > 256 {
            c.switched.retain(|_, t| now - *t < SWITCH_COMMIT);
        }
        c.switched.insert(id, now);
        if prev.is_some() && prev != attacker {
            c.retargets += 1;
        }
    }

    /// D1: a monster hit a villager: the guards' choice counts it as at the villagers for `PULL_TICKS` (the nearest free guards take it first).
    pub(in crate::world) fn vox_monster_hit_villager(&mut self, monster: u64) {
        let now = self.time;
        let Some(v) = self.vox.as_mut() else { return };
        let h = &mut v.rt.combat.hit_villager;
        if h.len() > 256 {
            h.retain(|_, u| *u > now);
        }
        h.insert(monster, now + PULL_TICKS);
    }

    /// The patrol leash dropped guard `id`'s target `t` (`patrols.rs`): it is not picked again for `SHUN_TICKS`.
    pub(in crate::world) fn vox_guard_shun(&mut self, id: u64, t: u64) {
        let now = self.time;
        if let Some(v) = self.vox.as_mut() {
            let s = &mut v.rt.combat.shun;
            if s.len() > 256 {
                s.retain(|_, u| *u > now);
            }
            s.insert((id, t), now + SHUN_TICKS);
        }
    }

    /// P19-V1 (review R2, "strike what is in reach"): a guard whose target is out of its reach, with its blow ready, strikes the weakest monster within its reach instead
    /// (no creeper: user 2026-11-22, never the sword; no enderman). `reach2` is the melee goal's squared reach less the target's width. Looked at every 4th tick.
    pub(in crate::world) fn vox_guard_reach_strike(&self, e: &EntityBase, l: &LivingBase, ax: &AnimalCtx, target: u64, reach2: f64) -> Option<u64> {
        // (VOX-FIGHT-RB23, review 4.4: at every ready blow, what is in front of the guard; before, every 4th tick, all round)
        let every = ab::on(ab::STRIKE);
        if !is_guard(ax) || !self.vox_menace_on() || (!every && (self.time + e.id as i64) % 4 != 0) {
            return None;
        }
        let yaw = f64::from(l.head_yaw).to_radians();
        let (fx, fz) = (-yaw.sin(), yaw.cos());
        let b = e.shape.grown(2.5, 1.5, 2.5);
        let mut best: Option<(f32, u64)> = None;
        self.for_each_in_box_of(&b, section_class::MONSTER, |id, en| {
            let Entity::PathMob(o) = en else { return };
            if id == target || o.base.removed || o.living.health <= 0.0 || !super::super::targets::is_monster_kind(o.kind) || matches!(o.kind, MobKind::Creeper | MobKind::Enderman) {
                return;
            }
            let (dx, dy, dz) = (e.x - o.base.x, e.y - o.base.y, e.z - o.base.z);
            if dx * dx + dy * dy + dz * dz > reach2 + f64::from(o.base.width) {
                return;
            }
            // (in front: within `STRIKE_CONE` of the look; `d` points from the monster to the guard. RB23B: 45 degrees, not 90: a guard on its way struck the
            // zombies beside it, which turned on it, and it on them - the siege's switches 0.112/s, A2 7 -> 9 kills)
            if every && -dx * fx - dz * fz < STRIKE_CONE.cos() * dx.hypot(dz) {
                return;
            }
            if best.is_none_or(|(h, i)| o.living.health < h || (o.living.health == h && id < i)) {
                best = Some((o.living.health, id));
            }
        });
        best.map(|b| b.1)
    }

    /// Item 19: the door queue of a guard, before its navigation tick (`mobs.rs`). `true`: it waits this tick (the navigation does not move it). A guard whose path
    /// runs through a door cell within the next `DOOR_LOOKAHEAD` nodes claims the door; a door claimed by another guard that is not through yet makes it wait behind
    /// (the patrol's leader may take the claim from a guard that has not reached the door). The claim is let go once the guard is `DOOR_CLEAR` past it.
    pub(in crate::world) fn vox_door_queue(&mut self, e: &EntityBase, nav: &Navigation, ax: &AnimalCtx) -> bool {
        if !is_guard(ax) {
            return false;
        }
        let now = self.time;
        let door = nav.path.as_ref().and_then(|p| {
            let from = p.current;
            let to = (from + DOOR_LOOKAHEAD).min(p.length.max(0) as usize);
            p.nodes.get(from..to)?.iter().copied().find(|&(x, y, z)| self.vox_door_cell(x, y, z))
        });
        // (VOX-FIGHT-POLISH: a fighting guard finds another guard standing in that doorway - it fights there, still, so its claim lapsed: A10's two in one door)
        let taken = door.is_some_and(|d| ab::on(ab::DOORWAY) && ax.attack_target.is_some() && self.vox_doorway_taken(e.id, d));
        let Some(vox) = self.vox.as_mut() else { return false };
        let rt = &mut vox.rt.combat;
        if rt.doors.is_empty() && door.is_none() && rt.door_wait.is_empty() {
            return false;
        }
        // (the claims of this guard on doors it is through, or that went stale, are let go)
        let (x, y, z) = (e.x, e.y, e.z);
        rt.doors.retain(|c, (owner, seen)| {
            if *owner != e.id {
                return now - *seen <= DOOR_TTL;
            }
            // (its own claim: held while the door is ahead on its path or the guard is in the doorway)
            let dist2 = (f64::from(c.0) + 0.5 - x).powi(2) + (f64::from(c.2) + 0.5 - z).powi(2);
            // (a guard standing at the door - posted, napping - with no walk ahead of it does not hold it)
            let moving = nav.path.as_ref().is_some_and(|p| !p.is_done());
            if Some(*c) == door || (moving && dist2 <= DOOR_CLEAR * DOOR_CLEAR && (f64::from(c.1) - y).abs() <= 2.0) {
                *seen = now;
                return true;
            }
            false
        });
        if rt.door_wait.len() > 64 {
            // (waits of guards that died or unloaded at a door)
            rt.door_wait.retain(|_, (_, s)| now - *s < 4 * DOOR_WAIT_MAX);
        }
        let Some(d) = door else {
            rt.door_wait.remove(&e.id);
            return false;
        };
        let rank = ax.vil.vox.as_deref().and_then(|v| v.guard.as_ref()).map_or(0, |g| g.rank);
        if taken {
            let since = match rt.door_wait.get(&e.id) {
                Some((c, s)) if *c == d => *s,
                _ => {
                    rt.door_wait.insert(e.id, (d, now));
                    now
                }
            };
            if now - since < DOOR_WAIT_MAX {
                return true;
            }
        }
        match rt.doors.get(&d).copied() {
            None => {
                rt.doors.insert(d, (e.id, now));
                rt.door_wait.remove(&e.id);
                false
            }
            Some((owner, _)) if owner == e.id => {
                rt.doors.insert(d, (e.id, now));
                false
            }
            Some((owner, _)) => {
                let since = match rt.door_wait.get(&e.id) {
                    Some((c, s)) if *c == d => *s,
                    _ => {
                        rt.door_wait.insert(e.id, (d, now));
                        now
                    }
                };
                // (a wait too long: the guard goes anyway, as before)
                if now - since >= DOOR_WAIT_MAX {
                    return false;
                }
                // (the higher rank - the patrol's leader - goes first: it takes the claim of a guard that has not reached the door yet. VOX-FIGHT-RB1: so does a
                // guard clearly nearer the door than the claimer: the first to claim is not always the first there, and the two jammed in front of it)
                let nearer = self.vox_door_nearer(e, owner, d);
                if (rank > self.vox_guard_rank(owner) || nearer) && !self.vox_door_reached(owner, d) {
                    let rt = &mut self.vox.as_mut().expect("vox").rt.combat;
                    rt.doors.insert(d, (e.id, now));
                    rt.door_wait.remove(&e.id);
                    return false;
                }
                true
            }
        }
    }

    /// VOX-FIGHT-POLISH: a guard other than `me` stands in door cell `d`.
    fn vox_doorway_taken(&self, me: u64, d: (i32, i32, i32)) -> bool {
        let b = Aabb::new(f64::from(d.0), f64::from(d.1), f64::from(d.2), f64::from(d.0) + 1.0, f64::from(d.1) + 2.0, f64::from(d.2) + 1.0);
        let mut taken = false;
        self.for_each_in_box_of(&b, section_class::MOB, |id, en| {
            if let Entity::PathMob(o) = en {
                taken |= id != me
                    && !o.base.removed
                    && o.kind == MobKind::Villager
                    && o.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Guard && !v.bandit)
                    && floor_d(o.base.x) == d.0
                    && floor_d(o.base.z) == d.2
                    && (floor_d(o.base.y) - d.1).abs() <= 1;
            }
        });
        taken
    }

    /// A wooden door (or a gate) at the cell.
    fn vox_door_cell(&self, x: i32, y: i32, z: i32) -> bool {
        (0..256).contains(&y) && self.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| matches!(c.get_block(x & 15, y, z & 15), 64 | 107))
    }

    /// The rank of guard `id` (0 for none).
    fn vox_guard_rank(&self, id: u64) -> u8 {
        match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => m.vil.vox.as_deref().and_then(|v| v.guard.as_ref()).map_or(0, |g| g.rank),
            _ => 0,
        }
    }

    /// Whether guard `id` is at (within a block of) the door cell `d`.
    /// VOX-FIGHT-RB1: guard `e` stands at least `DOOR_NEARER` blocks nearer the door cell `d` than guard `owner` (horizontal).
    fn vox_door_nearer(&self, e: &EntityBase, owner: u64, d: (i32, i32, i32)) -> bool {
        let at = |x: f64, z: f64| ((f64::from(d.0) + 0.5 - x).powi(2) + (f64::from(d.2) + 0.5 - z).powi(2)).sqrt();
        match self.entity_map.get(&owner) {
            Some(Entity::PathMob(m)) => at(e.x, e.z) + DOOR_NEARER <= at(m.base.x, m.base.z),
            _ => false,
        }
    }

    fn vox_door_reached(&self, id: u64, d: (i32, i32, i32)) -> bool {
        match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => (f64::from(d.0) + 0.5 - m.base.x).powi(2) + (f64::from(d.2) + 0.5 - m.base.z).powi(2) <= 1.0,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_runs_from_24_at_novice_to_64_at_master_with_a_proportional_height() {
        assert_eq!([1, 2, 3, 4, 5].map(detect_range), [24.0, 34.0, 44.0, 54.0, 64.0]);
        assert_eq!(detect_range(0), 24.0);
        assert_eq!(detect_range(9), 64.0);
        assert_eq!((detect_vertical(24.0), detect_vertical(64.0)), (6.0, 16.0));
    }

    fn cand(id: u64, dist: f64, melee: u32, archers: u32) -> Cand {
        Cand { id, dist, melee, archers, caps: caps(MobKind::Zombie), near_villager: false, near_child: false, creeper: false, contact: false, bow_first: false, assigned: false }
    }

    #[test]
    fn a_guard_takes_a_monster_with_room_and_the_one_near_a_child_first() {
        // zombie 1 is nearer but has its two swordsmen; zombie 2 has nobody
        let mut c = vec![cand(1, 5.0, 2, 0), cand(2, 15.0, 0, 0)];
        order(&mut c, false);
        assert_eq!(c[0].id, 2);
        // an archer still has room on zombie 1 (no archer yet)
        let mut c = vec![cand(1, 5.0, 2, 0), cand(2, 15.0, 0, 0)];
        order(&mut c, true);
        assert_eq!(c[0].id, 1);
        // a zombie by a child 14 blocks away before a lone one 5 blocks away
        let mut kid = cand(3, 14.0, 0, 0);
        kid.near_child = true;
        kid.near_villager = true;
        let mut c = vec![cand(1, 5.0, 0, 0), kid];
        order(&mut c, false);
        assert_eq!(c[0].id, 3);
        // all full: the nearest
        let mut c = vec![cand(1, 9.0, 2, 1), cand(2, 4.0, 3, 1)];
        order(&mut c, false);
        assert_eq!(c[0].id, 2);
        // the other side: a zombie at the villagers 15 blocks away that nobody fights before one 3 blocks away that a guard already has
        let mut far = cand(5, 15.0, 0, 0);
        far.near_villager = true;
        let mut near = cand(6, 3.0, 1, 0);
        near.near_villager = true;
        let mut c = vec![near, far];
        order(&mut c, false);
        assert_eq!(c[0].id, 5);
        // a witch is worth two zombies
        assert_eq!(caps(MobKind::Witch), (4, 2));
    }

    #[test]
    fn the_guards_split_over_the_attack_cells() {
        let cells = [(20, 61, 0), (-20, 61, 0)];
        // nobody going yet: the nearest side
        assert_eq!(pick_cell((5.0, 0.0), &cells, &[0, 0]), Some(0));
        // three already going east: a guard in the middle takes the west
        assert_eq!(pick_cell((2.0, 0.0), &cells, &[3, 0]), Some(1));
        assert_eq!(pick_cell((2.0, 0.0), &cells, &[]), Some(0));
        assert_eq!(pick_cell((2.0, 0.0), &[], &[]), None);
    }
}
