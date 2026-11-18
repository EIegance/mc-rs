//! VOX village-life moments (`docs/extensions/villagers/MOMENTS.md`): occasional scenes at the bell, each triggered by real state and told only by what
//! the villagers do (pose, the thing in the hand, where they stand). Pure rules here; the world side is `world/vox/moments.rs`.
//!
//! A moment is a show kind above the alpha-2 ones (`events::show_kind`), so it runs on the existing gather machinery (`PHASE_EVENT`, the walk to the
//! bell, a player within `events.show-range`). It never takes a day's major event away: a moment is *due* and starts in its own window once the
//! village's show slot is free. No new setting: everything is under `events.moments` (and `vox-village-life`).
//!
//! NOT COMPILED YET (written code-only, 2026-11-17).

use super::config::VoxConfig;
use super::threat::Kind as ThreatKind;
use super::types::{act, Prof};
use std::collections::HashMap;

/// The show kinds of the moments (`VoxRuntime::show`; 1..=7 are `events::show_kind`).
pub mod kind {
    /// A threat was beaten off with nobody lost: the evening feast of thanks at the bell (food in the hands, two rockets, up to [`super::GIFTS`] gifts).
    pub const THANKS: u8 = 8;
    /// A threat cost lives: the vigil at dusk (mourning pose, a torch in the hand, three low tolls).
    pub const VIGIL: u8 = 9;
    /// The rest day of the moon week after a week that filled the bell chests: the harvest dance in the gather.
    pub const HARVEST: u8 = 10;
    /// The rain stopped by day: the children run to the bell and jump about for a little while.
    pub const PUDDLES: u8 = 11;
    /// A villager reached the top level at this dawn: it shows its craft at the bell in the gather and the others cheer.
    pub const MASTER: u8 = 12;
}

/// The gifts of one feast of thanks, at most (one per villager).
pub const GIFTS: usize = 3;
/// The ticks the children play after the rain.
pub const PUDDLES_TICKS: i64 = 900;
/// The top level (`world/vox/rules.rs`).
pub const TOP_LEVEL: i32 = 5;
/// A due moment waits this many days for a free show slot and a player, then it is forgotten.
pub const KEEP_DAYS: i64 = 2;
/// The torch of the vigil.
pub const VIGIL_ITEM: i32 = 50;

pub fn is_moment(k: u8) -> bool {
    (kind::THANKS..=kind::MASTER).contains(&k)
}

/// The time of day window of a moment (`events::window` hands the moment kinds here).
pub fn window(k: u8, cfg: &VoxConfig) -> (i32, i32) {
    match k {
        kind::THANKS => (cfg.schedule_meal_start, 13_500),
        kind::VIGIL => (cfg.schedule_meal_start, 13_000),
        kind::HARVEST | kind::MASTER => (cfg.schedule_gather_start, cfg.schedule_meal_start),
        // (the show's own end, `PUDDLES_TICKS` after the rain, is the real limit)
        kind::PUDDLES => (500, 11_500),
        _ => (0, 0),
    }
}

/// Which due moment wins the slot when two wait (higher first): the aftermath of a threat before the calendar, the children last.
pub fn priority(k: u8) -> u8 {
    match k {
        kind::VIGIL => 5,
        kind::THANKS => 4,
        kind::MASTER => 3,
        kind::HARVEST => 2,
        kind::PUDDLES => 1,
        _ => 0,
    }
}

/// Who walks to the bell for a moment: the guards never (`vox_events_guard_pick` has no moment), the puddles are the children's, the rest is for everyone.
pub fn joins(k: u8, age: i32, prof: Prof) -> bool {
    if matches!(prof, Prof::Guard | Prof::Bandit) {
        return false;
    }
    match k {
        kind::PUDDLES => age < 0,
        _ => true,
    }
}

/// What a threat cost a village (the live losses plus the off-screen ones that still wait for the chunks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Toll {
    pub villagers: i32,
    pub guards: i32,
    pub livestock: i32,
    /// Broken blocks the masons still have to repair.
    pub blocks: i32,
}

/// How the village takes the end of a threat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Nobody died and little broke: the feast of thanks.
    Thanks,
    /// Nobody died, but the pens or the walls paid: a plain day, no feast (the masons at the wall are the scene).
    Subdued,
    /// Somebody died: the vigil (the funeral of each death is the existing major event; the vigil is the evening after).
    Grief,
}

/// Livestock lost / blocks broken from which a defended threat is no reason to feast.
pub const SUBDUED_LIVESTOCK: i32 = 3;
pub const SUBDUED_BLOCKS: i32 = 12;

/// `None`: there was no threat.
pub fn mood(threat: ThreatKind, t: Toll) -> Option<Mood> {
    if threat == ThreatKind::None {
        return None;
    }
    Some(if t.villagers + t.guards > 0 {
        Mood::Grief
    } else if t.livestock >= SUBDUED_LIVESTOCK || t.blocks >= SUBDUED_BLOCKS {
        Mood::Subdued
    } else {
        Mood::Thanks
    })
}

/// The moment of a mood (a subdued village has none).
pub fn moment_of(m: Mood) -> Option<u8> {
    match m {
        Mood::Thanks => Some(kind::THANKS),
        Mood::Grief => Some(kind::VIGIL),
        Mood::Subdued => None,
    }
}

/// The week was a good one: the bell chests hold clearly more food points than at the last rest day, and at least two per adult.
pub fn harvest_good(prev_food: i32, food: i32, adults: i32) -> bool {
    food >= prev_food + prev_food / 4 + 8 && food >= adults.max(1) * 2
}

/// The rain stopped by day (`was` / `is`: raining at the last look and now).
pub fn rain_broke(was: bool, is: bool, tod: i32, cfg: &VoxConfig) -> bool {
    let (from, to) = window(kind::PUDDLES, cfg);
    was && !is && tod >= from && tod < to - PUDDLES_TICKS as i32
}

/// What a villager holds at a feast or the harvest dance: the food of its trade, bread for the farmer and most others, an apple or a cookie for a few.
pub fn feast_item(p: Prof) -> i32 {
    match p {
        Prof::Butcher => 320,
        Prof::Fisherman => 350,
        Prof::Shepherd | Prof::Leatherworker => 260,
        Prof::Librarian | Prof::Cartographer => 357,
        _ => 297,
    }
}

/// The items a moment puts in a hand (`show.rs` `is_show_item` asks: they are put away again, never dropped).
pub fn is_moment_item(id: i32) -> bool {
    matches!(id, 260 | 297 | 320 | 350 | 357 | VIGIL_ITEM)
}

/// The hand of a villager in a moment (`show.rs` `tick_held` asks first): `carry` is the runtime `flag::CARRY` bit the moment's tick sets at the bell (the
/// goal's stop clears it). `None`: not in a moment, the usual rules.
pub fn held(activity: u8, carry: bool, p: Prof) -> Option<i32> {
    match (carry, activity) {
        (true, act::CELEBRATE) => Some(feast_item(p)),
        (true, act::MOURN) => Some(VIGIL_ITEM),
        _ => None,
    }
}

/// The gift a villager of a profession hands a player at the feast of thanks (item id, count): something of its trade, small.
pub fn gift(p: Prof) -> (i32, i32) {
    match p {
        Prof::Farmer => (297, 3),
        Prof::Butcher => (320, 2),
        Prof::Fisherman => (350, 2),
        Prof::Fletcher => (262, 8),
        Prof::Librarian => (340, 1),
        Prof::Cartographer => (339, 3),
        Prof::Shepherd => (35, 2),
        Prof::Leatherworker => (334, 2),
        Prof::Mason => (336, 4),
        Prof::Consul => (388, 1),
        _ => (260, 1),
    }
}

/// A moment that waits for its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub kind: u8,
    /// The last day it may still start.
    pub until_day: i64,
    /// The villager (entity id) the moment is about (the new master), 0 for none.
    pub star: u64,
}

/// The runtime state of the moments (`VoxRuntime::life`; never saved: a reload forgets a due moment, the harvest mark and the rain mark).
#[derive(Clone, Debug, Default)]
pub struct LifeRt {
    /// The due moment of each village (by village id): one at a time, the higher [`priority`] stays.
    pub due: HashMap<i32, Due>,
    /// The running moment's star (village id -> entity id).
    pub star: HashMap<i32, u64>,
    /// The `ThreatState::day` of the threat whose end was already answered.
    pub seen_threat: HashMap<i32, i64>,
    /// The food points of the bell chests at the last rest day.
    pub harvest: HashMap<i32, i32>,
    /// Raining at the last look (`None`: never looked; the first look only remembers).
    pub rain: Option<bool>,
    /// The stepped actions of the running moment (village id -> (done, the time of the last)).
    pub steps: HashMap<i32, (i32, i64)>,
    /// The villagers (entity ids) that gave their gift at the running feast.
    pub gifted: HashMap<i32, Vec<u64>>,
}

impl LifeRt {
    /// A moment becomes due; a waiting one of a higher priority stays. Returns whether it was taken.
    pub fn offer(&mut self, vid: i32, d: Due) -> bool {
        if self.due.get(&vid).is_some_and(|cur| priority(cur.kind) > priority(d.kind)) {
            return false;
        }
        self.due.insert(vid, d);
        true
    }

    /// The dawn of `day`: what waited too long is forgotten.
    pub fn expire(&mut self, vid: i32, day: i64) {
        if self.due.get(&vid).is_some_and(|d| d.until_day < day) {
            self.due.remove(&vid);
        }
    }

    /// The due moment of a village starts: its step counter, gift list and star start over.
    pub fn begin(&mut self, vid: i32) -> Option<Due> {
        let d = self.due.remove(&vid)?;
        self.steps.remove(&vid);
        self.gifted.remove(&vid);
        if d.star != 0 {
            self.star.insert(vid, d.star);
        } else {
            self.star.remove(&vid);
        }
        Some(d)
    }

    /// A stepped action (a toll, a rocket) that repeats every `per` ticks, `max` times: the index of the step that is due now.
    pub fn step(&mut self, vid: i32, now: i64, per: i64, max: i32) -> Option<i32> {
        let s = self.steps.entry(vid).or_insert((0, i64::MIN / 2));
        if s.0 >= max || now - s.1 < per {
            return None;
        }
        *s = (s.0 + 1, now);
        Some(s.0 - 1)
    }

    /// May `id` give a gift at the feast of village `vid`? Marks it when yes.
    pub fn take_gift(&mut self, vid: i32, id: u64) -> bool {
        let g = self.gifted.entry(vid).or_default();
        if g.len() >= GIFTS || g.contains(&id) {
            return false;
        }
        g.push(id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn the_mood_after_a_threat_follows_the_losses() {
        let none = Toll::default();
        assert_eq!(mood(ThreatKind::None, none), None);
        assert_eq!(mood(ThreatKind::Siege, none), Some(Mood::Thanks));
        assert_eq!(mood(ThreatKind::Siege, Toll { blocks: SUBDUED_BLOCKS - 1, livestock: SUBDUED_LIVESTOCK - 1, ..none }), Some(Mood::Thanks));
        assert_eq!(mood(ThreatKind::Wolves, Toll { livestock: SUBDUED_LIVESTOCK, ..none }), Some(Mood::Subdued));
        assert_eq!(mood(ThreatKind::Siege, Toll { blocks: SUBDUED_BLOCKS, ..none }), Some(Mood::Subdued));
        assert_eq!(mood(ThreatKind::Siege, Toll { guards: 1, ..none }), Some(Mood::Grief));
        assert_eq!(mood(ThreatKind::Siege, Toll { villagers: 1, blocks: 40, ..none }), Some(Mood::Grief));
        assert_eq!((moment_of(Mood::Thanks), moment_of(Mood::Grief), moment_of(Mood::Subdued)), (Some(kind::THANKS), Some(kind::VIGIL), None));
    }

    #[test]
    fn every_moment_has_a_window_a_priority_and_is_no_alpha_2_show() {
        let c = cfg();
        for k in kind::THANKS..=kind::MASTER {
            let (from, to) = window(k, &c);
            assert!(is_moment(k) && from < to && priority(k) > 0, "kind {k}");
        }
        for k in 0..kind::THANKS {
            assert!(!is_moment(k) && window(k, &c) == (0, 0));
        }
        assert!(!is_moment(kind::MASTER + 1));
    }

    #[test]
    fn the_vigil_outranks_the_feast_and_the_children_wait_for_everything() {
        let mut rt = LifeRt::default();
        let due = |kind| Due { kind, until_day: 5, star: 0 };
        assert!(rt.offer(1, due(kind::PUDDLES)));
        assert!(rt.offer(1, due(kind::THANKS)));
        assert!(!rt.offer(1, due(kind::HARVEST)), "the feast of thanks stays");
        assert!(rt.offer(1, due(kind::VIGIL)));
        assert!(rt.offer(2, due(kind::PUDDLES)), "another village is its own");
        assert_eq!(rt.due[&1].kind, kind::VIGIL);
        rt.expire(1, 5);
        assert!(rt.due.contains_key(&1), "its last day");
        rt.expire(1, 6);
        assert!(!rt.due.contains_key(&1) && rt.due.contains_key(&2));
    }

    #[test]
    fn a_begun_moment_starts_its_steps_and_gifts_over_and_keeps_its_star() {
        let mut rt = LifeRt::default();
        rt.steps.insert(1, (2, 100));
        rt.gifted.insert(1, vec![7]);
        rt.offer(1, Due { kind: kind::MASTER, until_day: 3, star: 42 });
        assert_eq!(rt.begin(1).map(|d| d.kind), Some(kind::MASTER));
        assert_eq!((rt.star.get(&1), rt.steps.get(&1), rt.gifted.get(&1)), (Some(&42), None, None));
        assert_eq!(rt.begin(1), None);
        rt.offer(1, Due { kind: kind::THANKS, until_day: 3, star: 0 });
        rt.begin(1);
        assert!(!rt.star.contains_key(&1));
    }

    #[test]
    fn steps_are_spaced_and_capped_and_gifts_are_one_each_up_to_three() {
        let mut rt = LifeRt::default();
        assert_eq!(rt.step(1, 1000, 60, 2), Some(0));
        assert_eq!(rt.step(1, 1030, 60, 2), None, "too soon");
        assert_eq!(rt.step(1, 1060, 60, 2), Some(1));
        assert_eq!(rt.step(1, 2000, 60, 2), None, "capped");
        assert!(rt.take_gift(1, 10) && !rt.take_gift(1, 10));
        assert!(rt.take_gift(1, 11) && rt.take_gift(1, 12));
        assert!(!rt.take_gift(1, 13), "three gifts a feast");
        assert!(rt.take_gift(2, 13));
    }

    #[test]
    fn a_good_week_fills_the_chests_and_the_rain_has_to_stop_by_day() {
        assert!(!harvest_good(100, 110, 10), "a tenth more is an ordinary week");
        assert!(harvest_good(100, 133, 10));
        assert!(!harvest_good(0, 8, 10), "8 points do not feed 10");
        assert!(harvest_good(0, 20, 10));
        let c = cfg();
        assert!(rain_broke(true, false, 6000, &c));
        assert!(!rain_broke(false, false, 6000, &c) && !rain_broke(true, true, 6000, &c));
        assert!(!rain_broke(true, false, 13_000, &c), "at night the children sleep");
        assert!(!rain_broke(true, false, 11_000, &c), "too late to play");
    }

    #[test]
    fn who_comes_and_what_is_in_the_hand() {
        assert!(joins(kind::PUDDLES, -100, Prof::Unemployed) && !joins(kind::PUDDLES, 0, Prof::Farmer));
        assert!(joins(kind::THANKS, 0, Prof::Farmer) && joins(kind::THANKS, -1, Prof::Unemployed));
        assert!(!joins(kind::THANKS, 0, Prof::Guard) && !joins(kind::VIGIL, 0, Prof::Bandit));
        assert_eq!(held(act::CELEBRATE, true, Prof::Farmer), Some(297));
        assert_eq!(held(act::CELEBRATE, true, Prof::Butcher), Some(320));
        assert_eq!(held(act::MOURN, true, Prof::Farmer), Some(VIGIL_ITEM));
        assert_eq!(held(act::CELEBRATE, false, Prof::Farmer), None, "an alpha-2 feast or festival is as it was");
        assert_eq!(held(act::MOURN, false, Prof::Farmer), None, "a funeral is as it was");
        assert_eq!(held(act::GATHER, true, Prof::Farmer), None);
        for p in Prof::ALL.iter() {
            let (id, n) = gift(*p);
            assert!(id > 0 && (1..=8).contains(&n));
            assert!(is_moment_item(feast_item(*p)));
        }
    }
}
