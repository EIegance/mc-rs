//! VOX alpha 5 (A5-6, `docs/extensions/villagers/ALPHA5.md` user answers and `docs/decisions/pending/village-life-review.md` 1, 3, 7): the shared day frame and what bends it.
//! One frame for everyone (wander, work, gather, meal, sleep: `schedule.*`); on top of it the profession's hours, an elder's short day, the moon week's rest day and
//! full-moon early night. Pure: a villager's own clock `st` goes in, the frame's clock comes out, and everything downstream (`rules::activity`, the beats) reads that.
//! Nothing is saved and nothing is random: the same ticks, the same day, the same answer.

use super::config::VoxConfig;
use super::types::Prof;
use super::work::{self, DayKind};

/// The ticks a profession's own day is moved by (positive: earlier). A fisherman is up first (`hours.early-start`), a librarian, cartographer or nitwit starts late
/// (`hours.late-start`); the whole day moves with the start, so the fisherman is also home early and the librarian up late.
pub fn hours_shift(cfg: &VoxConfig, prof: Prof) -> i32 {
    match prof {
        Prof::Fisherman => cfg.schedule_work_start - cfg.hours_early_start,
        Prof::Librarian | Prof::Cartographer | Prof::Nitwit => cfg.schedule_work_start - cfg.hours_late_start,
        _ => 0,
    }
}

/// The tick the work phase ends for a villager of `prof` / `level` on a day of `kind`: the gathering's start, earlier for an elder (`elder.work-end`) and on a rest day
/// (`moon.rest-work-end`). Never later than the village's gathering.
pub fn work_end(cfg: &VoxConfig, prof: Prof, level: i32, kind: DayKind) -> i32 {
    let mut end = cfg.schedule_gather_start;
    if kind == DayKind::Rest {
        end = end.min(cfg.moon_rest_work_end);
    }
    if work::is_elder_at(prof, level) {
        end = end.min(cfg.elder_work_end);
    }
    end.max(cfg.schedule_work_start)
}

/// The frame's clock for a villager whose own clock reads `st` (0..24000): its profession's hours, then the work phase cut short where it ends early (the gathering
/// starts at once), then, on the night of a full moon, the gathering, meal and sleep `moon.full-early-home` ticks earlier.
pub fn frame_time(cfg: &VoxConfig, prof: Prof, level: i32, kind: DayKind, st: i32) -> i32 {
    let mut t = (st + hours_shift(cfg, prof)).rem_euclid(24000);
    let end = work_end(cfg, prof, level, kind);
    if t >= end && t < cfg.schedule_gather_start {
        t = cfg.schedule_gather_start;
    }
    if kind == DayKind::FullMoon && t >= cfg.schedule_gather_start {
        t = (t + cfg.moon_full_early_home).min(23_999);
    }
    t
}

/// A child's clock on a rest day: the play windows run through the whole day (the gap between them is play too); on a full-moon night the children go to bed early with
/// everyone.
pub fn child_frame_time(cfg: &VoxConfig, kind: DayKind, st: i32) -> i32 {
    match kind {
        DayKind::Rest if st >= cfg.schedule_child_play1_end && st < cfg.schedule_child_play2_start => cfg.schedule_child_play2_start,
        DayKind::FullMoon if st >= cfg.schedule_gather_start => (st + cfg.moon_full_early_home).min(23_999),
        _ => st,
    }
}

/// Whether the guards still sleep at `tod` because last night was a full moon (`moon.full-sleep-until`): the night watch had them all on duty.
pub fn guards_sleep_in(cfg: &VoxConfig, day: i64, tod: i32) -> bool {
    work::day_kind(cfg, day - 1) == DayKind::FullMoon && tod < cfg.moon_full_sleep_until
}

#[cfg(test)]
mod tests {
    use super::super::types::VoxVillager;
    use super::super::work::{day_kind, DayKind::*};
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn a5_6_an_ordinary_farmer_lives_the_plain_frame() {
        let c = cfg();
        for st in (0..24000).step_by(50) {
            assert_eq!(frame_time(&c, Prof::Farmer, 1, Ordinary, st), st, "st {st}");
        }
    }

    #[test]
    fn a5_6_profession_hours_move_the_day() {
        let c = cfg();
        // the fisherman works from 500: its clock is 1500 ahead, so its 500 is the frame's 2000
        assert_eq!(hours_shift(&c, Prof::Fisherman), 1500);
        assert_eq!(frame_time(&c, Prof::Fisherman, 1, Ordinary, 500), c.schedule_work_start);
        // ... and it sleeps early: its 10500 is the frame's sleep start (12000)
        assert_eq!(frame_time(&c, Prof::Fisherman, 1, Ordinary, 10_500), c.schedule_sleep_start);
        // it is up before dawn: 22500 wraps to 0 (wander), not sleep
        assert_eq!(frame_time(&c, Prof::Fisherman, 1, Ordinary, 22_500), 0);
        // the librarian starts at 3000 and sleeps late; its small hours are still the night
        assert_eq!(frame_time(&c, Prof::Librarian, 1, Ordinary, 3000), c.schedule_work_start);
        assert_eq!(frame_time(&c, Prof::Librarian, 1, Ordinary, 100), 23_100, "asleep until 1000");
        // every result is a valid clock
        for p in Prof::ALL {
            for st in (0..24000).step_by(37) {
                for k in [Ordinary, Rest, FullMoon] {
                    assert!((0..24000).contains(&frame_time(&c, p, 5, k, st)));
                }
            }
        }
    }

    #[test]
    fn a5_6_a_master_is_an_elder_with_a_short_day() {
        let c = cfg();
        assert_eq!(work_end(&c, Prof::Farmer, 4, Ordinary), c.schedule_gather_start);
        assert_eq!(work_end(&c, Prof::Farmer, 5, Ordinary), c.elder_work_end);
        assert_eq!(frame_time(&c, Prof::Farmer, 5, Ordinary, 6999), 6999);
        assert_eq!(frame_time(&c, Prof::Farmer, 5, Ordinary, 7000), c.schedule_gather_start, "at 7000 the elder is at the gathering");
        // the unemployed and the nitwit are never elders
        assert_eq!(work_end(&c, Prof::Nitwit, 5, Ordinary), c.schedule_gather_start);
        let v = VoxVillager { prof: Prof::Mason, level: 5, ..VoxVillager::fresh(0) };
        assert!(work::is_elder(&v));
    }

    #[test]
    fn a5_6_the_moon_week_has_a_rest_day_and_an_early_full_moon_night() {
        let c = cfg();
        let rest = (0..8).find(|d| day_kind(&c, *d) == Rest).expect("a rest day");
        let full = (0..8).find(|d| day_kind(&c, *d) == FullMoon).expect("a full moon");
        assert_ne!(rest, full);
        // rest day: work ends at 6000, the gathering starts there and runs to the meal
        assert_eq!(frame_time(&c, Prof::Farmer, 1, Rest, 5999), 5999);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, Rest, 6000), c.schedule_gather_start);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, Rest, 8000), c.schedule_gather_start);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, Rest, 11_000), 11_000);
        // full moon: gathering, meal and sleep come 1000 earlier
        assert_eq!(frame_time(&c, Prof::Farmer, 1, FullMoon, 8000), 8000);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, FullMoon, c.schedule_gather_start), c.schedule_gather_start + 1000);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, FullMoon, c.schedule_sleep_start - 1000), c.schedule_sleep_start);
        assert_eq!(frame_time(&c, Prof::Farmer, 1, FullMoon, 23_900), 23_999, "never past the end of the day");
        // children: play all day on a rest day, bed early on a full moon
        assert_eq!(child_frame_time(&c, Rest, 8000), c.schedule_child_play2_start);
        assert_eq!(child_frame_time(&c, Rest, 2500), 2500);
        assert_eq!(child_frame_time(&c, FullMoon, c.schedule_sleep_start - 1000), c.schedule_sleep_start);
        assert_eq!(child_frame_time(&c, Ordinary, 8000), 8000);
        // the guards sleep in after a full moon, on the next day only
        assert!(guards_sleep_in(&c, full + 1, 6999) && !guards_sleep_in(&c, full + 1, 7000));
        assert!(!guards_sleep_in(&c, full, 3000) && !guards_sleep_in(&c, full + 2, 3000));
        // both off = the plain frame
        let off = VoxConfig { moon_rest_day: false, moon_full_watch: false, ..cfg() };
        for d in 0..16 {
            for st in (0..24000).step_by(100) {
                assert_eq!(frame_time(&off, Prof::Farmer, 1, day_kind(&off, d), st), st);
            }
        }
    }
}
