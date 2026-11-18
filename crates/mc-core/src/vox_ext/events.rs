//! VOX alpha 2, package E4: pure rules (no world access): the event director's priority, the feast and festival rules, the funeral, the alarm bell, the tiers.
//! The world side (`world/vox/{events,tiers,show,clothing}.rs`) gathers the inputs and applies the results. Spec: `docs/extensions/villagers/ALPHA2.md` E4.

use super::config::VoxConfig;
use super::types::{tier, Mourning};

/// The major event a village holds on a day (at most one; the order of the variants is the priority: first wins).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Major {
    None,
    Funeral,
    Promotion,
    Wedding,
    Feast,
    Festival,
}

/// The show kinds of `VoxRuntime::show` (kind 0 is none).
pub mod show_kind {
    pub const FUNERAL: u8 = 1;
    pub const PROMOTION: u8 = 2;
    pub const FEAST: u8 = 3;
    pub const FESTIVAL: u8 = 4;
    pub const ALARM: u8 = 5;
    /// A gather a player called by ringing a bell by day (`world/vox/bell.rs`).
    pub const CALL: u8 = 6;
    /// A4-2: the wedding of the pair that bred (at the village square, at the gather).
    pub const WEDDING: u8 = 7;
}

impl Major {
    /// The show kind of the event (0 for none).
    pub fn show(self) -> u8 {
        match self {
            Major::None => 0,
            Major::Funeral => show_kind::FUNERAL,
            Major::Promotion => show_kind::PROMOTION,
            Major::Wedding => show_kind::WEDDING,
            Major::Feast => show_kind::FEAST,
            Major::Festival => show_kind::FESTIVAL,
        }
    }
}

/// What the director weighs at a dawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct DirectorInput {
    pub funeral_due: bool,
    pub rank_changed: bool,
    pub wedding_due: bool,
    pub feast_ok: bool,
    pub festival_ok: bool,
}

/// Funeral > promotion > wedding > feast > festival, at most one per day.
pub fn pick_major(i: DirectorInput) -> Major {
    if i.funeral_due {
        Major::Funeral
    } else if i.rank_changed {
        Major::Promotion
    } else if i.wedding_due {
        Major::Wedding
    } else if i.feast_ok {
        Major::Feast
    } else if i.festival_ok {
        Major::Festival
    } else {
        Major::None
    }
}

/// A feast is possible: Town or better, the bell chest holds enough food of enough kinds, and the last one is `events.feast-interval` days ago (`last` 0: never).
pub fn feast_ok(tier_now: u8, bell_food: i32, bell_kinds: i32, day: i64, last: i64, cfg: &VoxConfig) -> bool {
    tier_now >= tier::TOWN && bell_food >= cfg.events_feast_food && bell_kinds >= cfg.events_feast_kinds && (last <= 0 || day - last >= cfg.events_feast_interval as i64)
}

/// The dawns in a row at festival happiness after this dawn.
pub fn next_streak(happiness: i32, streak: u8, cfg: &VoxConfig) -> u8 {
    if happiness >= cfg.events_festival_happiness {
        streak.saturating_add(1)
    } else {
        0
    }
}

/// A festival is possible: Town or better, the streak is long enough, and the last one is `events.festival-interval` days ago.
pub fn festival_ok(tier_now: u8, streak: u8, day: i64, last: i64, cfg: &VoxConfig) -> bool {
    tier_now >= tier::TOWN && streak as i32 >= cfg.events_festival_streak && (last <= 0 || day - last >= cfg.events_festival_interval as i64)
}

/// The food points a feast takes out of the bell chests (a quarter by default, rounded down).
pub fn feast_take(total_points: i32, cfg: &VoxConfig) -> i32 {
    ((total_points.max(0) as f64) * cfg.events_feast_take).floor() as i32
}

/// The time of day window a show of `kind` runs in (`[from, to)`): funeral and promotion at the gather, the feast in the evening, the festival from
/// the long gather to a little after dusk (its fireworks).
pub fn window(kind: u8, cfg: &VoxConfig) -> (i32, i32) {
    match kind {
        show_kind::FUNERAL | show_kind::PROMOTION | show_kind::WEDDING => (cfg.schedule_gather_start, cfg.schedule_meal_start),
        show_kind::FEAST => (cfg.schedule_meal_start, 13_500),
        show_kind::FESTIVAL => (5_500, 11_500),
        show_kind::CALL => (0, 13_000),
        // VOX-MOMENTS hook 4
        k if super::moments::is_moment(k) => super::moments::window(k, cfg),
        _ => (0, 0),
    }
}

/// The time of day the fireworks of a show start (0: from the start of the window) and how many there are.
pub fn fireworks(kind: u8) -> (i32, i32) {
    match kind {
        show_kind::PROMOTION => (0, 1),
        show_kind::FEAST => (12_500, 2),
        show_kind::FESTIVAL => (11_000, 4),
        _ => (0, 0),
    }
}

/// A stepped action that repeats every `per` ticks, `max` times (tolls of the bell, rockets, rings): `state` packs the steps done (bits 0..8), a flag byte
/// (bits 8..16, the caller's) and the time bucket of the last step (bits 16..31). Returns the new state when a step is due at `now`.
pub fn step_due(state: i32, now: i64, per: i64, max: i32) -> Option<i32> {
    let done = state & 0xFF;
    if done >= max {
        return None;
    }
    let bucket = ((now / per.max(1)) & 0x3FFF) as i32 + 1;
    if (state >> 16) & 0x7FFF == bucket {
        return None;
    }
    Some((state & 0xFF00) | (bucket << 16) | (done + 1))
}

/// The steps done of a packed state.
pub fn steps_done(state: i32) -> i32 {
    state & 0xFF
}

/// The flag byte of a packed state.
pub fn state_flags(state: i32) -> i32 {
    (state >> 8) & 0xFF
}

/// A packed state with the flag byte set.
pub fn with_flags(state: i32, flags: i32) -> i32 {
    (state & !0xFF00) | ((flags & 0xFF) << 8)
}

/// The time the mourning entry `m` was opened at (an entry lasts `mourn.days`, a guard's half entry 3 days).
pub fn mourning_start(m: &Mourning, cfg: &VoxConfig) -> i64 {
    let days = if m.guard { 3.min(cfg.mourn_days) } else { cfg.mourn_days } as i64;
    m.until - days * 24_000
}

/// The start of the newest open mourning at `now`, if one was opened within the last day (a funeral is due).
pub fn funeral_start(entries: &[Mourning], now: i64, cfg: &VoxConfig) -> Option<i64> {
    entries.iter().filter(|m| m.until > now).map(|m| mourning_start(m, cfg)).filter(|s| *s > now - 24_400 && *s <= now).max()
}

/// A cleric reached the bell: the newest open mourning ends `events.funeral-saved-days` days earlier (never before `now`). Returns whether one was shortened.
pub fn funeral_shorten(entries: &mut [Mourning], now: i64, cfg: &VoxConfig) -> bool {
    if cfg.events_funeral_saved_days <= 0 {
        return false;
    }
    let Some(m) = entries.iter_mut().filter(|m| m.until > now).max_by_key(|m| m.until) else { return false };
    m.until = (m.until - cfg.events_funeral_saved_days as i64 * 24_000).max(now);
    true
}

/// The alarm state (`end`, `may ring from`) after a look at the village: `hostile` is a hostile within the village radius. Returns the new state and whether
/// the alarm just rang (a start: not already active and past the cooldown).
pub fn alarm_update(state: Option<(i64, i64)>, hostile: bool, now: i64, cfg: &VoxConfig) -> (Option<(i64, i64)>, bool) {
    if !hostile {
        return (state, false);
    }
    let end = now + cfg.events_alarm_end as i64;
    let cooldown = cfg.events_alarm_cooldown as i64;
    match state {
        Some((e, _)) if now < e => (Some((end, end + cooldown)), false),
        Some((_, may)) if now < may => (state, false),
        _ => (Some((end, end + cooldown)), true),
    }
}

/// Whether the alarm is ringing at `now`.
pub fn alarm_active(state: Option<(i64, i64)>, now: i64) -> bool {
    state.is_some_and(|(end, _)| now < end)
}

/// The adults, distinct professions, happiness, Ledger and patrols a tier is judged on.
#[derive(Clone, Copy, Debug, Default)]
pub struct TierInput {
    pub adults: i32,
    pub professions: i32,
    pub happiness: i32,
    pub ledger: bool,
    pub patrols: i32,
}

/// The tier the village qualifies for now (the best one whose conditions all hold).
pub fn tier_raw(i: TierInput, cfg: &VoxConfig) -> u8 {
    if i.adults >= cfg.tier_city_adults && i.professions >= cfg.tier_city_professions && i.patrols >= cfg.tier_city_patrols && i.happiness >= cfg.tier_city_happiness {
        tier::CITY
    } else if i.adults >= cfg.tier_town_adults && i.professions >= cfg.tier_town_professions && i.ledger && i.happiness >= cfg.tier_town_happiness {
        tier::TOWN
    } else if i.adults >= cfg.tier_village_adults {
        tier::VILLAGE
    } else {
        tier::HAMLET
    }
}

/// The tier after a dawn and the dawns in a row below it: up at once, down one step after `tier.down-dawns` dawns below. Returns (tier, dawns below).
pub fn tier_next(cur: u8, low: u8, raw: u8, cfg: &VoxConfig) -> (u8, u8) {
    if raw > cur {
        (raw, 0)
    } else if raw < cur {
        let low = low.saturating_add(1);
        if low as i32 >= cfg.tier_down_dawns {
            (cur - 1, 0)
        } else {
            (cur, low)
        }
    } else {
        (cur, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn the_director_picks_by_priority() {
        let all = DirectorInput { funeral_due: true, rank_changed: true, wedding_due: true, feast_ok: true, festival_ok: true };
        assert_eq!(pick_major(all), Major::Funeral);
        assert_eq!(pick_major(DirectorInput { funeral_due: false, ..all }), Major::Promotion);
        assert_eq!(pick_major(DirectorInput { funeral_due: false, rank_changed: false, ..all }), Major::Wedding);
        assert_eq!(pick_major(DirectorInput { funeral_due: false, rank_changed: false, wedding_due: false, ..all }), Major::Feast);
        assert_eq!(pick_major(DirectorInput { feast_ok: false, funeral_due: false, rank_changed: false, wedding_due: false, festival_ok: true }), Major::Festival);
        assert_eq!(pick_major(DirectorInput::default()), Major::None);
    }

    #[test]
    fn feast_needs_a_town_food_kinds_and_the_interval() {
        let c = cfg();
        assert!(feast_ok(tier::TOWN, 60, 3, 20, 0, &c));
        assert!(!feast_ok(tier::VILLAGE, 60, 3, 20, 0, &c));
        assert!(!feast_ok(tier::TOWN, 59, 3, 20, 0, &c));
        assert!(!feast_ok(tier::TOWN, 60, 2, 20, 0, &c));
        assert!(!feast_ok(tier::TOWN, 60, 3, 20, 13, &c), "7 days after the last");
        assert!(feast_ok(tier::TOWN, 60, 3, 21, 13, &c), "8 days after the last");
        assert_eq!(feast_take(80, &c), 20);
        assert_eq!(feast_take(7, &c), 1);
        assert_eq!(feast_take(0, &c), 0);
    }

    #[test]
    fn the_festival_needs_three_happy_dawns_in_a_row() {
        let c = cfg();
        let mut s = 0;
        for _ in 0..2 {
            s = next_streak(80, s, &c);
        }
        assert!(!festival_ok(tier::TOWN, s, 30, 0, &c));
        s = next_streak(80, s, &c);
        assert!(festival_ok(tier::TOWN, s, 30, 0, &c));
        assert!(!festival_ok(tier::TOWN, s, 30, 20, &c), "10 days apart");
        assert!(festival_ok(tier::TOWN, s, 36, 20, &c));
        assert!(!festival_ok(tier::VILLAGE, s, 30, 0, &c));
        assert_eq!(next_streak(74, s, &c), 0, "one unhappy dawn breaks it");
    }

    #[test]
    fn a_cleric_at_the_bell_ends_the_newest_mourning_one_day_earlier() {
        let c = cfg();
        let mut list = vec![Mourning { until: 10 * 24_000, uuid_most: 1, uuid_least: 1, guard: false }, Mourning { until: 13 * 24_000, uuid_most: 2, uuid_least: 2, guard: false }];
        assert!(funeral_shorten(&mut list, 7 * 24_000, &c));
        assert_eq!((list[0].until, list[1].until), (10 * 24_000, 12 * 24_000));
        // never into the past, and nothing to shorten when none is open
        let mut one = vec![Mourning { until: 7 * 24_000 + 100, uuid_most: 1, uuid_least: 1, guard: false }];
        assert!(funeral_shorten(&mut one, 7 * 24_000, &c));
        assert_eq!(one[0].until, 7 * 24_000);
        assert!(!funeral_shorten(&mut [], 0, &c));
        assert!(!funeral_shorten(&mut one, 7 * 24_000, &c));
    }

    #[test]
    fn a_funeral_is_due_for_a_death_of_the_last_day() {
        let c = cfg();
        let now = 40 * 24_000;
        let fresh = Mourning { until: now - 1_000 + c.mourn_days as i64 * 24_000, uuid_most: 1, uuid_least: 1, guard: false };
        let old = Mourning { until: now - 3 * 24_000 + c.mourn_days as i64 * 24_000, uuid_most: 2, uuid_least: 2, guard: false };
        assert_eq!(funeral_start(&[fresh], now, &c), Some(now - 1_000));
        assert_eq!(funeral_start(&[old], now, &c), None);
        assert_eq!(funeral_start(&[], now, &c), None);
    }

    #[test]
    fn the_steps_are_spaced_and_capped() {
        // 3 tolls, 40 ticks apart: a second look in the same bucket does nothing
        let mut st = 0;
        let mut rung = 0;
        for now in 1_000..1_400i64 {
            if let Some(n) = step_due(st, now, 40, 3) {
                st = n;
                rung += 1;
            }
        }
        assert_eq!(rung, 3);
        assert_eq!(steps_done(st), 3);
        // the caller's flag byte survives a step
        let f = with_flags(0, 1);
        let n = step_due(f, 80, 40, 3).expect("due");
        assert_eq!(state_flags(n), 1);
        assert_eq!(steps_done(n), 1);
    }

    #[test]
    fn the_alarm_rings_once_per_cooldown_and_ends_after_the_last_hostile() {
        let c = cfg();
        let (s, rang) = alarm_update(None, true, 1_000, &c);
        assert!(rang && alarm_active(s, 1_100));
        // a hostile still there extends it, without a second ring
        let (s, rang) = alarm_update(s, true, 1_150, &c);
        assert!(!rang);
        assert!(alarm_active(s, 1_340) && !alarm_active(s, 1_350));
        // after the end the cooldown holds a new ring back
        let (s2, rang) = alarm_update(s, true, 1_400, &c);
        assert!(!rang && s2 == s);
        let (_, rang) = alarm_update(s, true, 1_350 + 1_200, &c);
        assert!(rang);
        // no hostile: nothing changes
        assert_eq!(alarm_update(None, false, 5, &c), (None, false));
    }

    #[test]
    fn tiers_follow_the_thresholds_and_drop_only_after_three_dawns() {
        let c = cfg();
        let t = |adults, professions, happiness, ledger, patrols| tier_raw(TierInput { adults, professions, happiness, ledger, patrols }, &c);
        assert_eq!(t(9, 12, 90, true, 3), tier::HAMLET);
        assert_eq!(t(10, 0, 0, false, 0), tier::VILLAGE);
        assert_eq!(t(20, 6, 50, true, 0), tier::TOWN);
        assert_eq!(t(20, 6, 50, false, 0), tier::VILLAGE, "a Town needs a Ledger");
        assert_eq!(t(20, 5, 50, true, 0), tier::VILLAGE);
        assert_eq!(t(20, 6, 49, true, 0), tier::VILLAGE);
        assert_eq!(t(35, 10, 70, false, 2), tier::CITY);
        assert_eq!(t(35, 10, 70, true, 1), tier::TOWN);
        // up at once; down one step after 3 dawns below; a good dawn resets the count
        assert_eq!(tier_next(tier::VILLAGE, 0, tier::TOWN, &c), (tier::TOWN, 0));
        let (mut cur, mut low) = (tier::TOWN, 0);
        for _ in 0..2 {
            (cur, low) = tier_next(cur, low, tier::VILLAGE, &c);
        }
        assert_eq!((cur, low), (tier::TOWN, 2));
        assert_eq!(tier_next(cur, low, tier::TOWN, &c), (tier::TOWN, 0));
        assert_eq!(tier_next(cur, low, tier::VILLAGE, &c), (tier::VILLAGE, 0));
    }
}
