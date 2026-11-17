//! VOX WP-C1: the pure rules the world runtime applies (levels and decay, happiness, mourning, food points, the schedule). No world access.
//! Plan sections 1.2, 1.5, 1.6, 1.11, 1.12. (WP-A's own `vox_ext/{needs,levels,happiness}.rs` are the final home of the shared rules; these are the
//! runtime's version, small enough to merge.)

use crate::vox_ext::work::level_xp;
use crate::vox_ext::{Need, Prof, VoxConfig, VoxVillage};

/// The hint codes of `mc_net::vox_channel::hint` (mc-core does not depend on mc-net).
pub mod hint {
    pub const NONE: u8 = 0;
    pub const NO_BED: u8 = 1;
    pub const HOME_TOO_SMALL: u8 = 2;
    pub const NOT_IN_ROOM: u8 = 3;
    pub const NOT_ENOUGH_DECOR: u8 = 4;
    pub const NO_FOOD: u8 = 5;
    pub const NOT_AT_BELL: u8 = 6;
    pub const FEW_BEDS: u8 = 7;
    pub const NO_WAY_OUT: u8 = 8;
    pub const NO_WORKSTATION: u8 = 9;
    pub const WORK_AREA_TOO_SMALL: u8 = 10;
    pub const COULD_NOT_REACH_WORKSTATION: u8 = 11;
    pub const GUARD_MORALE_LOW: u8 = 12;
    pub const LEVEL_WARNING: u8 = 13;
    /// Alpha 3: the villager gave up the walk to its bed.
    pub const COULD_NOT_REACH_BED: u8 = 17;
}

pub const fn bit(n: Need) -> u32 {
    1 << (n as u8)
}

/// The needs a villager must have met to HAVE `level` (plan 1.5): the table's cumulative column.
pub const fn required_mask(level: i32) -> u32 {
    let l2 = bit(Need::HomeBed) | bit(Need::HomeSpace) | bit(Need::Food) | bit(Need::RoleBasic);
    let l3 = l2 | bit(Need::Social) | bit(Need::Freedom);
    let l4 = l3 | bit(Need::HomeDecor) | bit(Need::RoleAdvanced);
    match level {
        ..=1 => 0,
        2 => l2,
        3 => l3,
        _ => l4,
    }
}

/// The part of a villager's record the level rules change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelState {
    pub level: i32,
    pub progress: f32,
    pub bad_days: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Hold,
    Good,
    Bad,
    LevelUp,
    LevelDown,
}

/// The conditions outside the villager's own needs: the village happiness, whether the village keeps enough guards (the Master's), the mourning
/// penalty (0..=0.6).
#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub happiness: i32,
    pub guards_ok: bool,
    pub mourning: f64,
}

/// One dawn of plan 1.5. `met` has a bit per met need ([`bit`]). A level is kept while its needs hold; the next one needs its own for
/// `levels_days_N` good days. Balance review 5: reach L5 at happiness `levels_happiness_l5`, keep it at 45; the first bad day only warns, the
/// next ones halve the progress.
pub fn level_step(cfg: &VoxConfig, st: &mut LevelState, met: u32, cx: &Context) -> Outcome {
    let keep = required_mask(st.level);
    let keep_ok = met & keep == keep && (st.level < 5 || (cx.happiness >= (cfg.levels_happiness_l5 - 15).max(0) && cx.guards_ok));
    if st.level >= 2 && !keep_ok {
        st.bad_days += 1;
        if st.bad_days >= 2 && cfg.levels_bad_day_halves {
            st.progress *= 0.5;
        }
        if st.bad_days >= cfg.levels_bad_days {
            st.level -= 1;
            st.progress = 0.0;
            st.bad_days = 0;
            return Outcome::LevelDown;
        }
        return Outcome::Bad;
    }
    st.bad_days = 0;
    if st.level >= 5 {
        return Outcome::Hold;
    }
    let next = st.level + 1;
    let next_need = required_mask(next);
    let next_ok = met & next_need == next_need && (next < 5 || (cx.happiness >= cfg.levels_happiness_l5 && cx.guards_ok));
    if !next_ok {
        return Outcome::Hold;
    }
    st.progress += (1.0 - cx.mourning) as f32;
    if st.progress + 1e-4 >= days_for(cfg, next) as f32 {
        st.level = next;
        st.progress = 0.0;
        return Outcome::LevelUp;
    }
    Outcome::Good
}

/// The good days to reach `level` from the one below.
pub fn days_for(cfg: &VoxConfig, level: i32) -> i32 {
    match level {
        ..=2 => cfg.levels_days_2,
        3 => cfg.levels_days_3,
        4 => cfg.levels_days_4,
        _ => cfg.levels_days_5,
    }
}

// ---- alpha 5 (A5-6): trade XP gates the levels -------------------------------------------------------------------------------------------------------------

/// Whether the villager levels by trade XP (`levels.trade-xp` under the work switch and the levels part): its profession trades. A Consul, a nitwit and an unemployed
/// villager have no trades and keep the good-day progress (user: "trades only", the building requirement unlocks each level).
pub fn xp_mode(cfg: &VoxConfig, prof: Prof) -> bool {
    cfg.parts.levels && cfg.parts.work && cfg.levels_trade_xp && crate::vox_ext::prof::trades(prof)
}

/// `xp` after `gain` more, held at the next level's threshold (the bar shows full and locked until the building catches up) and never below the level's own.
pub fn add_xp(cfg: &VoxConfig, level: i32, xp: i32, gain: i32) -> i32 {
    let level = level.clamp(1, 5);
    (xp.max(level_xp(cfg, level)).saturating_add(gain.max(0))).min(level_xp(cfg, (level + 1).min(5)))
}

/// Raises the level once when the XP has reached the next threshold AND the next level's needs were met at the last dawn (`met`, the cached report: no scan). The
/// Master's gate (happiness, guards) counts as at the dawn. True when the level rose.
pub fn xp_level_up(cfg: &VoxConfig, st: &mut LevelState, xp: i32, met: u32, cx: &Context) -> bool {
    if st.level >= 5 {
        return false;
    }
    let next = st.level + 1;
    let need = required_mask(next);
    let ok = met & need == need && (next < 5 || (cx.happiness >= cfg.levels_happiness_l5 && cx.guards_ok));
    if !ok || xp < level_xp(cfg, next) {
        return false;
    }
    st.level = next;
    st.progress = 0.0;
    st.bad_days = 0;
    true
}

/// The Ledger's old progress number (good days towards the next level) for a villager on XP: the share of the bar filled, in the next level's days. Display only.
pub fn xp_as_progress(cfg: &VoxConfig, level: i32, xp: i32) -> f32 {
    if level >= 5 {
        return 0.0;
    }
    let (lo, hi) = (level_xp(cfg, level), level_xp(cfg, level + 1));
    let frac = if hi > lo { ((xp - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0) } else { 0.0 };
    frac * days_for(cfg, level + 1) as f32
}

/// One dawn of a villager on trade XP: the keep rule and the bad days are the plan's ([`level_step`]); a bad day from the second on halves the XP earned above the
/// level's threshold; three take a level and the XP falls to the lower level's threshold. The level rises when [`xp_level_up`] says so (building after trading ends here).
pub fn level_step_xp(cfg: &VoxConfig, st: &mut LevelState, xp: &mut i32, met: u32, cx: &Context) -> Outcome {
    *xp = (*xp).max(level_xp(cfg, st.level));
    let keep = required_mask(st.level);
    let keep_ok = met & keep == keep && (st.level < 5 || (cx.happiness >= (cfg.levels_happiness_l5 - 15).max(0) && cx.guards_ok));
    let out = if st.level >= 2 && !keep_ok {
        st.bad_days += 1;
        if st.bad_days >= 2 && cfg.levels_bad_day_halves {
            let lo = level_xp(cfg, st.level);
            *xp = lo + (*xp - lo) / 2;
        }
        if st.bad_days >= cfg.levels_bad_days {
            st.level -= 1;
            st.bad_days = 0;
            *xp = level_xp(cfg, st.level);
            Outcome::LevelDown
        } else {
            Outcome::Bad
        }
    } else {
        st.bad_days = 0;
        if xp_level_up(cfg, st, *xp, met, cx) {
            Outcome::LevelUp
        } else {
            Outcome::Hold
        }
    };
    st.progress = xp_as_progress(cfg, st.level, *xp);
    out
}

/// The production penalty of the village's open mourning entries at world time `now` (plan 1.11): `mourn_penalty` each, at most
/// `mourn_max_entries`.
pub fn mourning_factor(cfg: &VoxConfig, v: &VoxVillage, now: i64) -> f64 {
    let open = v.mourning.iter().filter(|m| m.until > now).count() as i32;
    (open.min(cfg.mourn_max_entries) as f64 * cfg.mourn_penalty).min(0.99)
}

/// The price multiplier of happiness (plan 1.6): +10 % at 0, -20 % at 100.
pub fn price_happy(cfg: &VoxConfig, h: i32) -> f64 {
    cfg.happy_price_base - cfg.happy_price_slope * h as f64 / 100.0
}

/// The food points of an item (plan 1.12); 0 for anything a villager does not eat.
pub fn food_points(cfg: &VoxConfig, item: i32) -> i32 {
    match item {
        297 => cfg.food_points_bread,
        391 => cfg.food_points_carrot,
        392 => cfg.food_points_potato,
        393 => cfg.food_points_baked_potato,
        _ => 0,
    }
}

/// The evening ration of a villager (plan 1.3).
pub fn ration(cfg: &VoxConfig, nitwit: bool, child: bool) -> i32 {
    if nitwit {
        cfg.needs_food_nitwit
    } else if child {
        cfg.needs_food_child
    } else {
        cfg.needs_food_adult
    }
}

/// What a villager does at a time of day (plan 1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Wander,
    Work,
    Gather,
    Meal,
    Sleep,
}

/// The identity a villager's own hashes (day shift, beats, friends) are taken from: its uuid, and its entity id while the uuid is zero (a spawned or bred villager
/// has none: the uuids are random in the original and kept zero here, so every villager of a town had the same shift and the same beats: the whole town
/// gathered, ate and went to bed in the same tick).
pub fn vox_key(e: &crate::entity::EntityBase) -> (i64, i64) {
    if e.uuid == (0, 0) {
        (e.id as i64 ^ 0x1D8E_4E27, 0x5851_F42D)
    } else {
        e.uuid
    }
}

/// A villager's own shift of the day (alpha 3, G10): `-offset..=offset` ticks from a stable hash of its uuid.
pub fn offset_of(uuid: (i64, i64), offset: i32) -> i32 {
    if offset <= 0 {
        return 0;
    }
    let mut h = (uuid.0 as u64) ^ (uuid.1 as u64).rotate_left(29);
    h = (h ^ (h >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 29;
    (h % (2 * offset as u64 + 1)) as i32 - offset
}

/// AI-1: a walk pace with the hurry rules: running on the alarm (0.85), a quicker walk in the rain (+0.1); a pace of 0.7 or more is already hurried.
pub fn hurry(base: f64, alarm: bool, rain: bool) -> f64 {
    if base >= 0.7 {
        base
    } else if alarm {
        0.85
    } else if rain {
        base + 0.1
    } else {
        base
    }
}

/// Ticks into an activity window after which a villager still on its way is late.
pub const LATE_AFTER: i32 = 400;

/// AI-1: whether a villager whose own clock reads `st` is late: its activity began `LATE_AFTER` ticks ago or more (it walks a quicker 0.7).
pub fn late(cfg: &VoxConfig, st: i32) -> bool {
    let start = match activity(cfg, st) {
        Activity::Wander => return false,
        Activity::Work => cfg.schedule_work_start,
        Activity::Gather => cfg.schedule_gather_start,
        Activity::Meal => cfg.schedule_meal_start,
        Activity::Sleep => cfg.schedule_sleep_start,
    };
    st - start >= LATE_AFTER
}

pub fn activity(cfg: &VoxConfig, tod: i32) -> Activity {
    if tod >= cfg.schedule_sleep_start {
        Activity::Sleep
    } else if tod >= cfg.schedule_meal_start {
        Activity::Meal
    } else if tod >= cfg.schedule_gather_start {
        Activity::Gather
    } else if tod >= cfg.schedule_work_start {
        Activity::Work
    } else {
        Activity::Wander
    }
}

/// AI-3: how urgent a phase is (lower wins): an event or muster 0, the guards' duties and a gear visit 1, sleep and a meal 2, a delivery 3, a work visit 4, the rest 5.
pub fn class(phase: u8) -> u8 {
    use super::schedule::*;
    match phase {
        PHASE_EVENT | PHASE_MUSTER => 0,
        PHASE_GEAR | PHASE_PATROL | PHASE_SUPPORT | PHASE_POST => 1,
        PHASE_SLEEP | PHASE_MEAL => 2,
        PHASE_DELIVER => 3,
        PHASE_WORK | PHASE_FARM | PHASE_CLAIM | PHASE_PEN | PHASE_CHEST => 4,
        _ => 5,
    }
}

/// AI-3: the goal ticks a running phase is kept against a less urgent pick: a delivery with the stack in hand until the hand-over, a plaza group 200, a work
/// visit 400 (not a farm visit), the rest none.
pub fn commit_ticks(phase: u8, carrying: bool) -> i32 {
    use super::schedule::*;
    match phase {
        PHASE_DELIVER if carrying => i32::MAX,
        PHASE_PLAZA => 200,
        // (a farm visit has none: the field phase ends into the plain work phase when its list is empty)
        PHASE_WORK => 400,
        _ => 0,
    }
}

/// AI-3: whether a running phase is kept against the new pick `(p, t)`: only a different phase that is not more urgent is held off, and only while the commitment
/// lasts (`task` = the goal ticks so far). No pick at all (a customer, the end of the day) and a retarget inside the phase are never held off.
pub fn keep_running(running: u8, p: u8, task: i32, carrying: bool) -> bool {
    use super::schedule::PHASE_NONE;
    p != PHASE_NONE && p != running && class(p) >= class(running) && task < commit_ticks(running, carrying)
}

/// AI-3: the blocks a villager walks per tick at the schedule pace (0.6), measured in `day_tests` (flat ground).
pub const PACE: f64 = 0.2;

/// AI-3: the walk to a target `dist` blocks away takes longer than the `left` ticks of the activity: the villager picks the next activity's target now.
pub fn eta_skip(dist: f64, left: i32, pace: f64) -> bool {
    pace > 0.0 && dist / pace > f64::from(left)
}

/// AI-3: the tick (own clock) an activity ends, `None` for the ones that never give way (sleep, the morning wander).
pub fn window_end(cfg: &VoxConfig, act: Activity) -> Option<i32> {
    match act {
        Activity::Work => Some(cfg.schedule_gather_start),
        Activity::Gather => Some(cfg.schedule_meal_start),
        Activity::Meal => Some(cfg.schedule_sleep_start),
        Activity::Wander | Activity::Sleep => None,
    }
}

/// AI-3: the activity after `act`.
pub fn next_activity(act: Activity) -> Activity {
    match act {
        Activity::Work => Activity::Gather,
        Activity::Gather => Activity::Meal,
        _ => Activity::Sleep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }
    const ALL: u32 = u32::MAX;

    #[test]
    fn a_villager_with_every_need_climbs_on_the_good_days_of_the_table() {
        let c = cfg();
        let mut st = LevelState { level: 1, progress: 0.0, bad_days: 0 };
        let cx = Context { happiness: 80, guards_ok: true, mourning: 0.0 };
        let mut days = 0;
        while st.level < 5 && days < 40 {
            level_step(&c, &mut st, ALL, &cx);
            days += 1;
        }
        assert_eq!(st.level, 5);
        assert_eq!(days, c.levels_days_2 + c.levels_days_3 + c.levels_days_4 + c.levels_days_5);
    }

    #[test]
    fn three_bad_days_cost_a_level_and_a_good_day_resets_the_count() {
        let c = cfg();
        let mut st = LevelState { level: 3, progress: 1.0, bad_days: 0 };
        let cx = Context { happiness: 50, guards_ok: true, mourning: 0.0 };
        let none = 0u32;
        assert_eq!(level_step(&c, &mut st, none, &cx), Outcome::Bad);
        assert_eq!(level_step(&c, &mut st, none, &cx), Outcome::Bad);
        assert_eq!(st.bad_days, 2);
        // a good day (every need of level 3 met, the next ones not): hold, count reset
        assert_eq!(level_step(&c, &mut st, required_mask(3), &cx), Outcome::Hold);
        assert_eq!(st.bad_days, 0);
        for _ in 0..c.levels_bad_days - 1 {
            level_step(&c, &mut st, none, &cx);
        }
        assert_eq!(level_step(&c, &mut st, none, &cx), Outcome::LevelDown);
        assert_eq!((st.level, st.bad_days), (2, 0));
        // never below 1: level 1 has no needs
        let mut low = LevelState { level: 1, progress: 0.0, bad_days: 0 };
        assert_eq!(level_step(&c, &mut low, none, &cx), Outcome::Hold);
    }

    #[test]
    fn master_needs_happiness_and_guards_and_keeps_at_45() {
        let c = cfg();
        let mut st = LevelState { level: 4, progress: 4.0, bad_days: 0 };
        let sad = Context { happiness: 40, guards_ok: true, mourning: 0.0 };
        assert_eq!(level_step(&c, &mut st, ALL, &sad), Outcome::Hold);
        let unguarded = Context { happiness: 90, guards_ok: false, mourning: 0.0 };
        assert_eq!(level_step(&c, &mut st, ALL, &unguarded), Outcome::Hold);
        let ok = Context { happiness: 90, guards_ok: true, mourning: 0.0 };
        st.progress = c.levels_days_5 as f32 - 1.0;
        assert_eq!(level_step(&c, &mut st, ALL, &ok), Outcome::LevelUp);
        // a Master keeps at 45 (60 - 15), loses at 44
        let keep = Context { happiness: 45, guards_ok: true, mourning: 0.0 };
        assert_eq!(level_step(&c, &mut st, ALL, &keep), Outcome::Hold);
        let low = Context { happiness: 44, guards_ok: true, mourning: 0.0 };
        assert_eq!(level_step(&c, &mut st, ALL, &low), Outcome::Bad);
    }

    #[test]
    fn mourning_slows_progress() {
        let c = cfg();
        let mut st = LevelState { level: 1, progress: 0.0, bad_days: 0 };
        let cx = Context { happiness: 50, guards_ok: true, mourning: 0.3 };
        level_step(&c, &mut st, ALL, &cx);
        assert!((st.progress - 0.7).abs() < 1e-5);
    }

    #[test]
    fn happiness_is_bounded_and_prices_follow_the_slope() {
        use crate::vox_ext::happiness::{happiness, HappyInput};
        let c = cfg();
        let best = HappyInput { needs_avg: 1.0, adults: 12, guards: 3, guard_morale_avg: 60, bell_reachable: true, well_decorated_share: 1.0, families: 5, ..Default::default() };
        assert!(happiness(&best, &c).total_u8() <= 100);
        assert!(happiness(&best, &c).total_u8() >= 80);
        let worst = HappyInput { mournings: 5, attacks: 5, ..Default::default() };
        assert!(happiness(&worst, &c).total_u8() < 15);
        assert!((price_happy(&c, 0) - 1.10).abs() < 1e-9 && (price_happy(&c, 100) - 0.80).abs() < 1e-9);
    }

    #[test]
    fn the_day_is_the_plans_schedule() {
        let c = cfg();
        assert_eq!(activity(&c, 500), Activity::Wander);
        assert_eq!(activity(&c, 5000), Activity::Work);
        assert_eq!(activity(&c, 9500), Activity::Gather);
        assert_eq!(activity(&c, 11500), Activity::Meal);
        assert_eq!(activity(&c, 15000), Activity::Sleep);
    }

    #[test]
    fn mourning_entries_stack_to_the_cap_and_expire() {
        let c = cfg();
        let m = |until| crate::vox_ext::types::Mourning { until, uuid_most: 0, uuid_least: 0, guard: false };
        let v = VoxVillage { mourning: vec![m(100), m(100), m(100), m(5)], ..Default::default() };
        assert!((mourning_factor(&c, &v, 50) - 0.6).abs() < 1e-9);
        assert!((mourning_factor(&c, &v, 200)).abs() < 1e-9);
    }

    #[test]
    fn a5_6_xp_gates_the_level_and_building_unlocks_it() {
        let c = cfg();
        let cx = Context { happiness: 80, guards_ok: true, mourning: 0.0 };
        // trades only: good days alone never move a villager on XP
        let mut st = LevelState { level: 1, progress: 0.0, bad_days: 0 };
        let mut xp = 0;
        for _ in 0..30 {
            assert_eq!(level_step_xp(&c, &mut st, &mut xp, ALL, &cx), Outcome::Hold);
        }
        assert_eq!((st.level, xp), (1, 0));
        // XP at the threshold with the needs met: up at once; without the needs: held full (locked), up at the dawn after building
        xp = add_xp(&c, 1, 0, 10);
        assert_eq!(xp, 10);
        let l2 = required_mask(2);
        assert!(!xp_level_up(&c, &mut st, xp, l2 & !bit(Need::Food), &cx));
        assert_eq!(st.level, 1);
        assert_eq!(level_step_xp(&c, &mut st, &mut xp, l2, &cx), Outcome::LevelUp);
        assert_eq!(st.level, 2);
        // XP is held at the next threshold: 500 xp of trades does not jump two levels
        assert_eq!(add_xp(&c, 2, xp, 500), 70);
        assert_eq!(add_xp(&c, 5, 250, 20), 250);
    }

    #[test]
    fn a5_6_decay_drops_the_xp_to_the_lower_threshold() {
        let c = cfg();
        let cx = Context { happiness: 80, guards_ok: true, mourning: 0.0 };
        let mut st = LevelState { level: 3, progress: 0.0, bad_days: 0 };
        let mut xp = 120;
        assert_eq!(level_step_xp(&c, &mut st, &mut xp, 0, &cx), Outcome::Bad);
        assert_eq!(xp, 120, "the first bad day only warns");
        assert_eq!(level_step_xp(&c, &mut st, &mut xp, 0, &cx), Outcome::Bad);
        assert_eq!(xp, 70 + 25, "the second halves what was earned above the threshold");
        assert_eq!(level_step_xp(&c, &mut st, &mut xp, 0, &cx), Outcome::LevelDown);
        assert_eq!((st.level, xp), (2, 10));
        // a villager saved below its level's threshold is lifted to it, never the other way
        let mut st = LevelState { level: 4, progress: 0.0, bad_days: 0 };
        let mut xp = 0;
        level_step_xp(&c, &mut st, &mut xp, ALL, &cx);
        assert_eq!(xp, 150);
        // the Ledger's number follows the bar
        assert!((xp_as_progress(&c, 2, 40) - 0.5 * days_for(&c, 3) as f32).abs() < 1e-5);
        assert_eq!(xp_as_progress(&c, 5, 250), 0.0);
    }

    #[test]
    fn ai3_the_classes_order_the_phases_and_the_commitments_hold_a_running_one() {
        use super::super::schedule::*;
        assert!(class(PHASE_EVENT) < class(PHASE_DELIVER) && class(PHASE_MUSTER) == 0);
        assert!(class(PHASE_MEAL) < class(PHASE_DELIVER) && class(PHASE_DELIVER) < class(PHASE_WORK) && class(PHASE_WORK) < class(PHASE_GATHER));
        assert_eq!(commit_ticks(PHASE_DELIVER, true), i32::MAX);
        assert_eq!((commit_ticks(PHASE_DELIVER, false), commit_ticks(PHASE_PLAZA, false), commit_ticks(PHASE_WORK, false), commit_ticks(PHASE_MEAL, true)), (0, 200, 400, 0));
        assert_eq!(commit_ticks(PHASE_FARM, false), 0);
        // a work visit holds off the gathering for 400 ticks, never an alarm, a retarget or the end of the pick
        assert!(keep_running(PHASE_WORK, PHASE_GATHER, 399, false));
        assert!(!keep_running(PHASE_WORK, PHASE_GATHER, 400, false));
        assert!(!keep_running(PHASE_WORK, PHASE_EVENT, 0, false));
        assert!(!keep_running(PHASE_WORK, PHASE_WORK, 0, false));
        assert!(!keep_running(PHASE_WORK, PHASE_NONE, 0, false));
        // the stack in hand is kept against the gathering and a work visit, not against a more urgent meal or sleep
        assert!(keep_running(PHASE_DELIVER, PHASE_GATHER, 5000, true));
        assert!(keep_running(PHASE_DELIVER, PHASE_WORK, 5000, true));
        assert!(!keep_running(PHASE_DELIVER, PHASE_MEAL, 5000, true));
        assert!(!keep_running(PHASE_DELIVER, PHASE_GATHER, 5000, false));
    }

    #[test]
    fn ai3_a_walk_longer_than_the_window_is_skipped() {
        assert!(eta_skip(80.0, 100, PACE));
        assert!(!eta_skip(10.0, 100, PACE));
        assert!(!eta_skip(80.0, 400, PACE));
        assert!(!eta_skip(0.0, 0, PACE));
        assert!(!eta_skip(80.0, 0, 0.0), "no pace, no rule");
        let c = cfg();
        assert_eq!(window_end(&c, Activity::Gather), Some(c.schedule_meal_start));
        assert_eq!(window_end(&c, Activity::Sleep), None);
        assert_eq!(next_activity(Activity::Gather), Activity::Meal);
    }
}
