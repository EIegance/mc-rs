//! VOX WP-C1: the pure rules the world runtime applies (levels and decay, happiness, mourning, food points, the schedule). No world access.
//! Plan sections 1.2, 1.5, 1.6, 1.11, 1.12. (WP-A's own `vox_ext/{needs,levels,happiness}.rs` are the final home of the shared rules; these are the
//! runtime's version, small enough to merge.)

use crate::vox_ext::{Need, VoxConfig, VoxVillage};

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

/// The production penalty of the village's open mourning entries at world time `now` (plan 1.11): `mourn_penalty` each, at most
/// `mourn_max_entries`.
pub fn mourning_factor(cfg: &VoxConfig, v: &VoxVillage, now: i64) -> f64 {
    let open = v.mourning.iter().filter(|m| m.until > now).count() as i32;
    (open.min(cfg.mourn_max_entries) as f64 * cfg.mourn_penalty).min(0.99)
}

/// What the happiness formula reads (plan 1.6).
#[derive(Clone, Copy, Debug, Default)]
pub struct HappyIn {
    /// The average over adult villagers of needs met / needs required for their next level, 0..=1.
    pub needs_ratio: f64,
    pub adults: i32,
    pub guards: i32,
    pub guard_morale_avg: i32,
    pub golems: i32,
    pub mourning_entries: i32,
    pub attacks: i32,
    pub bell_reachable: bool,
    /// The share of homes that are well decorated, 0..=1.
    pub decorated_share: f64,
    pub families: i32,
    pub nitwits_at_bell: i32,
    pub jukebox: bool,
    pub garden: bool,
}

/// Village happiness 0..=100 (plan 1.6).
pub fn happiness(cfg: &VoxConfig, h: &HappyIn) -> i32 {
    let needs = cfg.happy_needs_max as f64 * h.needs_ratio.clamp(0.0, 1.0);
    let mut safety = cfg.happy_safety_base as f64;
    if h.guards > 0 && h.adults > 0 {
        let want = (h.adults as f64 / cfg.happy_guards_per_villagers as f64).max(1.0);
        safety += cfg.happy_safety_guards as f64 * (h.guards as f64 / want).min(1.0);
        if h.guard_morale_avg >= cfg.happy_guard_morale_min {
            safety += cfg.happy_guard_morale_bonus as f64;
        }
    } else if h.golems > 0 {
        safety += cfg.happy_golem_bonus as f64;
    }
    safety -= (h.attacks * cfg.happy_attack_penalty).min(cfg.happy_attack_penalty_cap) as f64;
    safety -= (h.mourning_entries * cfg.happy_mourn_penalty).min(cfg.happy_mourn_penalty_cap) as f64;
    let safety = safety.clamp(0.0, 25.0);
    let mut leisure = 0.0;
    if h.bell_reachable {
        leisure += cfg.happy_leisure_bell as f64;
    }
    leisure += cfg.happy_leisure_homes as f64 * h.decorated_share.clamp(0.0, 1.0);
    if h.jukebox {
        leisure += cfg.happy_leisure_jukebox as f64;
    }
    if h.garden {
        leisure += cfg.happy_leisure_garden as f64;
    }
    leisure += (h.families * cfg.happy_leisure_family).min(cfg.happy_leisure_family_cap) as f64;
    leisure += (h.nitwits_at_bell * cfg.happy_leisure_nitwit).min(cfg.happy_leisure_nitwit_cap) as f64;
    (needs + safety + leisure.min(25.0)).round().clamp(0.0, 100.0) as i32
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
        let c = cfg();
        let best = HappyIn { needs_ratio: 1.0, adults: 12, guards: 3, guard_morale_avg: 60, bell_reachable: true, decorated_share: 1.0, families: 5, ..Default::default() };
        assert!(happiness(&c, &best) <= 100);
        assert!(happiness(&c, &best) >= 80);
        let worst = HappyIn { mourning_entries: 5, attacks: 5, ..Default::default() };
        assert!(happiness(&c, &worst) < 15);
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
}
