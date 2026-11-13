//! VOX levels, progress and decay (plan 1.5, user rounds 2, 7, 9, 14). Pure: the dawn job feeds one [`DayInput`] per villager.
//!
//! - A good day (every need of the NEXT level met, the current ones held) adds `1 x (1 - mourning)` progress; the level comes at
//!   `levels.days.N` progress. Happiness does not speed it up (round 7).
//! - A bad day (a need of the CURRENT level unmet): the first is a warning only (balance review), from the second on progress halves; the
//!   third in a row takes a level (never below 1) and resets progress. Any good day resets the count.
//! - Without needs for the next level progress holds; the level stays while the current level's needs hold.
//! - Master (level 5) also needs the village happiness (reach `levels.happiness-l5`, keep 15 less: one siege night must not drop every Master) and
//!   the guard cover of round 14 (1 guard per 12 villagers, average morale >= 30).

use super::config::VoxConfig;
use super::needs;
use super::prof;
use super::types::{NeedReport, Prof, VoxVillager};

/// The happiness a Master may lose before the level goes: keep = reach - this.
pub const L5_KEEP_MARGIN: i32 = 15;

/// What happened at a dawn evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelEvent {
    /// Nothing changed (progress may have moved).
    None,
    /// The villager reached this level: it gets that level's offers.
    Up(i32),
    /// The villager lost a level: the offers of the higher level go.
    Down(i32),
    /// A bad day: this many days are left before a level is lost.
    Bad { days_left: i32 },
}

/// The verdict of a dawn for one villager.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayInput {
    /// Every need required for the CURRENT level is met (and the Master gate holds at level 5).
    pub current_met: bool,
    /// Every need required for the NEXT level is met (and the Master gate holds when the next level is 5); false at level 5.
    pub next_met: bool,
    /// The mourning production loss (0.0 ..= 0.6).
    pub mourning: f64,
}

/// The Master gate: happiness at or above the reach value (to reach) or the keep value (to keep), and the guards' cover.
pub fn master_gate(happiness: i32, guards_ok: bool, keeping: bool, cfg: &VoxConfig) -> bool {
    let need = if keeping { cfg.levels_happiness_l5 - L5_KEEP_MARGIN } else { cfg.levels_happiness_l5 };
    guards_ok && happiness >= need
}

/// Builds the day's verdict from the needs reports and the village state.
pub fn day_input(p: Prof, level: i32, reports: &[NeedReport], happiness: i32, guards_ok: bool, mourning: f64, cfg: &VoxConfig) -> DayInput {
    let current_met = needs::needs_met(p, level, reports) && (level < 5 || master_gate(happiness, guards_ok, true, cfg));
    let next = level + 1;
    let next_met = level < 5 && needs::needs_met(p, next, reports) && (next < 5 || master_gate(happiness, guards_ok, false, cfg));
    DayInput { current_met, next_met, mourning }
}

/// Days left before the villager loses a level (3 - bad days in a row), when it has a bad day behind it.
pub fn days_left(v: &VoxVillager, cfg: &VoxConfig) -> Option<i32> {
    (v.level > 1 && v.bad_days > 0).then(|| (cfg.levels_bad_days - v.bad_days).max(0))
}

/// Applies one dawn to a villager. A villager without levels (unemployed, nitwit, Consul) is left alone.
pub fn eval_day(v: &mut VoxVillager, d: &DayInput, cfg: &VoxConfig) -> LevelEvent {
    if !prof::trades(v.prof) {
        return LevelEvent::None;
    }
    if v.level > 1 && !d.current_met {
        v.bad_days += 1;
        if v.bad_days >= cfg.levels_bad_days {
            v.level = (v.level - 1).max(1);
            v.progress = 0.0;
            v.bad_days = 0;
            return LevelEvent::Down(v.level);
        }
        if v.bad_days >= 2 && cfg.levels_bad_day_halves {
            v.progress /= 2.0;
        }
        return LevelEvent::Bad { days_left: cfg.levels_bad_days - v.bad_days };
    }
    v.bad_days = 0;
    if v.level < 5 && d.next_met {
        v.progress += (1.0 - d.mourning) as f32;
        if v.progress + 1e-6 >= cfg.days_for_level(v.level + 1) as f32 {
            v.level += 1;
            v.progress = 0.0;
            return LevelEvent::Up(v.level);
        }
    }
    LevelEvent::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::types::Need;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    fn villager(level: i32, progress: f32) -> VoxVillager {
        VoxVillager { prof: Prof::Farmer, level, progress, ..VoxVillager::fresh(0) }
    }

    fn good(mourning: f64) -> DayInput {
        DayInput { current_met: true, next_met: true, mourning }
    }

    const BAD: DayInput = DayInput { current_met: false, next_met: false, mourning: 0.0 };

    #[test]
    fn level_progress_and_decay() {
        let c = cfg();
        // L1 + one good day = L2 (1 day)
        let mut v = villager(1, 0.0);
        assert_eq!(eval_day(&mut v, &good(0.0), &c), LevelEvent::Up(2));
        // L2 needs two good days for L3
        let mut v = villager(2, 0.0);
        assert_eq!(eval_day(&mut v, &good(0.0), &c), LevelEvent::None);
        assert_eq!(eval_day(&mut v, &good(0.0), &c), LevelEvent::Up(3));
        assert_eq!((v.level, v.progress), (3, 0.0));
        // mourning 0.3: 0.7 then 1.4
        let mut v = villager(1, 0.0);
        assert_eq!(eval_day(&mut v, &good(0.3), &c), LevelEvent::None);
        assert!((v.progress - 0.7).abs() < 1e-5);
        assert_eq!(eval_day(&mut v, &good(0.3), &c), LevelEvent::Up(2));
        // L3: three bad days = L2, progress 0
        let mut v = villager(3, 1.0);
        assert_eq!(eval_day(&mut v, &BAD, &c), LevelEvent::Bad { days_left: 2 });
        assert_eq!(v.progress, 1.0, "the first bad day is a warning only");
        assert_eq!(eval_day(&mut v, &BAD, &c), LevelEvent::Bad { days_left: 1 });
        assert_eq!(v.progress, 0.5, "from the second bad day progress halves");
        assert_eq!(eval_day(&mut v, &BAD, &c), LevelEvent::Down(2));
        assert_eq!((v.level, v.progress, v.bad_days), (2, 0.0, 0));
        // two bad days and a good one: the count resets
        let mut v = villager(3, 0.0);
        eval_day(&mut v, &BAD, &c);
        eval_day(&mut v, &BAD, &c);
        eval_day(&mut v, &good(0.0), &c);
        assert_eq!((v.level, v.bad_days), (3, 0));
        // level 1 can never lose
        let mut v = villager(1, 0.0);
        for _ in 0..4 {
            eval_day(&mut v, &BAD, &c);
        }
        assert_eq!((v.level, v.bad_days), (1, 0));
        // L4 at progress 2 + one bad day: a warning only, 2 more... the second bad day halves
        let mut v = villager(4, 2.0);
        eval_day(&mut v, &BAD, &c);
        assert_eq!(v.progress, 2.0);
        eval_day(&mut v, &BAD, &c);
        assert_eq!(v.progress, 1.0);
    }

    #[test]
    fn progress_holds_when_the_next_level_is_out_of_reach_and_stops_at_five() {
        let c = cfg();
        let mut v = villager(2, 1.0);
        let hold = DayInput { current_met: true, next_met: false, mourning: 0.0 };
        assert_eq!(eval_day(&mut v, &hold, &c), LevelEvent::None);
        assert_eq!(v.progress, 1.0);
        let mut m = villager(5, 0.0);
        assert_eq!(eval_day(&mut m, &DayInput { current_met: true, next_met: false, mourning: 0.0 }, &c), LevelEvent::None);
        assert_eq!(m.level, 5);
        // the days per level follow the config: L5 needs 5 good days from L4
        let mut v = villager(4, 0.0);
        for i in 0..5 {
            let ev = eval_day(&mut v, &good(0.0), &c);
            assert_eq!(ev == LevelEvent::Up(5), i == 4, "day {i}");
        }
    }

    #[test]
    fn a_villager_without_levels_is_left_alone() {
        let c = cfg();
        for p in [Prof::Unemployed, Prof::Nitwit, Prof::Consul] {
            let mut v = VoxVillager { prof: p, ..VoxVillager::fresh(5) };
            assert_eq!(eval_day(&mut v, &good(0.0), &c), LevelEvent::None);
            assert_eq!((v.level, v.progress), (1, 0.0));
        }
    }

    #[test]
    fn the_master_gate_reaches_at_sixty_and_keeps_at_forty_five() {
        let c = cfg();
        assert!(master_gate(60, true, false, &c) && !master_gate(59, true, false, &c));
        assert!(master_gate(45, true, true, &c) && !master_gate(44, true, true, &c));
        assert!(!master_gate(90, false, true, &c), "no guard cover, no Master");
    }

    fn all_met() -> Vec<NeedReport> {
        let st = crate::vox_ext::types::NeedState::Met;
        Need::ALL.iter().map(|&need| NeedReport { need, state: st, hint: 0, have: 0, want: 0 }).collect()
    }

    #[test]
    fn day_input_combines_needs_and_the_master_gate() {
        let c = cfg();
        let r = all_met();
        // level 4 -> 5 needs happiness 60 and guards
        assert!(day_input(Prof::Farmer, 4, &r, 60, true, 0.0, &c).next_met);
        assert!(!day_input(Prof::Farmer, 4, &r, 59, true, 0.0, &c).next_met);
        assert!(!day_input(Prof::Farmer, 4, &r, 90, false, 0.0, &c).next_met);
        // a Master keeps the level at 45
        assert!(day_input(Prof::Farmer, 5, &r, 45, true, 0.0, &c).current_met);
        assert!(!day_input(Prof::Farmer, 5, &r, 44, true, 0.0, &c).current_met);
        assert!(!day_input(Prof::Farmer, 5, &r, 90, true, 0.0, &c).next_met, "nothing above 5");
        // a missing report is an unmet need (never a free level)
        let none: Vec<NeedReport> = Vec::new();
        let d = day_input(Prof::Farmer, 2, &none, 50, true, 0.0, &c);
        assert!(!d.current_met);
    }

    #[test]
    fn the_warning_counts_the_days_left() {
        let c = cfg();
        let mut v = villager(3, 0.0);
        assert_eq!(days_left(&v, &c), None);
        eval_day(&mut v, &BAD, &c);
        assert_eq!(days_left(&v, &c), Some(2));
        eval_day(&mut v, &BAD, &c);
        assert_eq!(days_left(&v, &c), Some(1));
    }
}
