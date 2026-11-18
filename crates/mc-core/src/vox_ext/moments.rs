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
    /// A threat was beaten off with nobody lost: the evening feast of thanks at the bell (the celebrate pose, the food of the trade in the hand, one rocket;
    /// no gifts, user 2026-11-17).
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

/// The help a player gave in a threat buys better prices at that village for a short while (user 2026-11-17): every threat mob the player kills is worth
/// [`KILL_PCT`] percent off, and a kill that saved a villager (one stood within [`SAVE_RANGE`] blocks of the mob) [`SAVE_PCT`] more, together at most
/// [`DEFENDER_MAX_PCT`]. The discount lasts through the day after the last kill ([`DEFENDER_DAYS`]: one to two days).
pub const KILL_PCT: i32 = 2;
pub const SAVE_PCT: i32 = 4;
pub const DEFENDER_MAX_PCT: i32 = 20;
pub const DEFENDER_DAYS: i64 = 1;
pub const SAVE_RANGE: f64 = 8.0;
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

/// What a threat cost a village.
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

/// A moment that waits for its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub kind: u8,
    /// The last day it may still start.
    pub until_day: i64,
    /// The villager (UUID) the moment is about (the new master), (0, 0) for none. A UUID, not an entity id: the due moment is saved with the village.
    pub star: (i64, i64),
}

/// A player who helped in a threat at a village: the discount of their prices there (saved with the village, key `Defend`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defender {
    /// The player's name (compared without case, like the Ledger's lists).
    pub name: String,
    /// The last day the discount counts.
    pub until_day: i64,
    /// The discount in percent (1..=[`DEFENDER_MAX_PCT`]).
    pub pct: i32,
}

/// The price multiplier of `name` at a village with these defenders on `day` (1.0: no discount).
pub fn defender_mult(list: &[Defender], name: &str, day: i64) -> f64 {
    list.iter().find(|d| d.until_day >= day && d.until_day <= day + DEFENDER_DAYS && d.name.eq_ignore_ascii_case(name)).map_or(1.0, |d| 1.0 - f64::from(d.pct.clamp(0, DEFENDER_MAX_PCT)) / 100.0)
}

/// A player's help on `day`: a kill (`saved`: a villager stood near the mob). The discount builds up while the last one still counts, else it starts over.
pub fn note_help(list: &mut Vec<Defender>, name: &str, day: i64, saved: bool) {
    let add = KILL_PCT + if saved { SAVE_PCT } else { 0 };
    let until_day = day + DEFENDER_DAYS;
    match list.iter_mut().find(|d| d.name.eq_ignore_ascii_case(name)) {
        Some(d) => {
            d.pct = if d.until_day >= day { (d.pct + add).min(DEFENDER_MAX_PCT) } else { add };
            d.until_day = until_day;
        }
        None => list.push(Defender { name: name.to_string(), until_day, pct: add }),
    }
}

/// The dawn of `day`: a discount that ran out is forgotten.
pub fn prune_defenders(list: &mut Vec<Defender>, day: i64) {
    // (M1: a discount further out than a kill can give is from before a `/time set` back)
    list.retain(|d| d.until_day >= day && d.until_day <= day + DEFENDER_DAYS);
}

/// The waiting moments of a village (`VoxVillage::life`, saved as the int array `Life`, written only when not default): the due moment, the `ThreatState::day`
/// of the threat whose end was already answered and the food points of the bell chests at the last rest day. A due PUDDLES is never saved (now or never).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VillageLife {
    /// The due moment: one at a time, the higher [`priority`] stays.
    pub due: Option<Due>,
    pub seen_threat: Option<i64>,
    pub harvest: Option<i32>,
}

fn wide(lo: i32, hi: i32) -> i64 {
    (lo as u32 as i64) | (i64::from(hi) << 32)
}

fn split(v: i64) -> [i32; 2] {
    [v as i32, (v >> 32) as i32]
}

const LIFE_VERSION: i32 = 1;
const LIFE_INTS: usize = 14;

impl VillageLife {
    /// A moment becomes due; a waiting one of a higher priority stays. Returns whether it was taken.
    pub fn offer(&mut self, d: Due) -> bool {
        if self.due.is_some_and(|cur| priority(cur.kind) > priority(d.kind)) {
            return false;
        }
        self.due = Some(d);
        true
    }

    /// The dawn of `day`: what waited too long is forgotten.
    pub fn expire(&mut self, day: i64) {
        if self.due.is_some_and(|d| d.until_day < day || d.until_day > day + KEEP_DAYS) {
            self.due = None;
        }
    }

    /// The saved form (`None`: nothing worth saving).
    pub fn encode(&self) -> Option<Vec<i32>> {
        let me = VillageLife { due: self.due.filter(|d| d.kind != kind::PUDDLES), ..*self };
        if me == VillageLife::default() {
            return None;
        }
        let d = me.due.unwrap_or(Due { kind: 0, until_day: 0, star: (0, 0) });
        let (u, a, b) = (split(d.until_day), split(d.star.0), split(d.star.1));
        let (sf, s) = (me.seen_threat.is_some() as i32, split(me.seen_threat.unwrap_or(0)));
        Some(vec![LIFE_VERSION, i32::from(d.kind), u[0], u[1], a[0], a[1], b[0], b[1], sf, s[0], s[1], me.harvest.is_some() as i32, me.harvest.unwrap_or(0), 0])
    }

    /// Reads [`VillageLife::encode`]'s form; anything unknown or short gives the default.
    pub fn decode(a: &[i32]) -> VillageLife {
        if a.len() < LIFE_INTS || a[0] != LIFE_VERSION {
            return VillageLife::default();
        }
        let k = a[1].clamp(0, 255) as u8;
        let due = (k != 0 && is_moment(k) && k != kind::PUDDLES).then(|| Due { kind: k, until_day: wide(a[2], a[3]), star: (wide(a[4], a[5]), wide(a[6], a[7])) });
        VillageLife { due, seen_threat: (a[8] != 0).then(|| wide(a[9], a[10])), harvest: (a[11] != 0).then_some(a[12]) }
    }
}

/// The runtime state of the moments (`VoxRuntime::life`; never saved: a reload forgets the rain mark and the step counters of a running moment).
#[derive(Clone, Debug, Default)]
pub struct LifeRt {
    /// The running moment's star (village id -> entity id; resolved from the due moment's UUID when it starts).
    pub star: HashMap<i32, u64>,
    /// Raining at the last look (`None`: never looked; the first look only remembers).
    pub rain: Option<bool>,
    /// The stepped actions of the running moment (village id -> (done, the time of the last)).
    pub steps: HashMap<i32, (i32, i64)>,
}

impl LifeRt {
    /// The due moment of a village starts: its step counter starts over and `star` (the entity id of the villager it is about, 0 for none) is kept.
    pub fn begin(&mut self, vid: i32, star: u64) {
        self.steps.remove(&vid);
        if star != 0 {
            self.star.insert(vid, star);
        } else {
            self.star.remove(&vid);
        }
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
        let mut rt = VillageLife::default();
        let due = |kind| Due { kind, until_day: 5, star: (0, 0) };
        assert!(rt.offer(due(kind::PUDDLES)));
        assert!(rt.offer(due(kind::THANKS)));
        assert!(!rt.offer(due(kind::HARVEST)), "the feast of thanks stays");
        assert!(rt.offer(due(kind::VIGIL)));
        let mut other = VillageLife::default();
        assert!(other.offer(due(kind::PUDDLES)), "another village is its own");
        assert_eq!(rt.due.map(|d| d.kind), Some(kind::VIGIL));
        rt.expire(5);
        assert!(rt.due.is_some(), "its last day");
        rt.expire(6);
        assert!(rt.due.is_none() && other.due.is_some());
    }

    #[test]
    fn a_begun_moment_starts_its_steps_over_and_keeps_its_star() {
        let mut rt = LifeRt::default();
        rt.steps.insert(1, (2, 100));
        rt.begin(1, 42);
        assert_eq!((rt.star.get(&1), rt.steps.get(&1)), (Some(&42), None));
        rt.begin(1, 0);
        assert!(!rt.star.contains_key(&1));
    }

    #[test]
    fn steps_are_spaced_and_capped() {
        let mut rt = LifeRt::default();
        assert_eq!(rt.step(1, 1000, 60, 2), Some(0));
        assert_eq!(rt.step(1, 1030, 60, 2), None, "too soon");
        assert_eq!(rt.step(1, 1060, 60, 2), Some(1));
        assert_eq!(rt.step(1, 2000, 60, 2), None, "capped");
        assert_eq!(rt.step(2, 2000, 60, 1), Some(0), "another village is its own");
    }

    #[test]
    fn the_waiting_moments_survive_a_save_but_a_puddle_never_does() {
        let l = VillageLife { due: Some(Due { kind: kind::MASTER, until_day: (1 << 33) + 3, star: (-5, 1 << 40) }), seen_threat: Some(-1), harvest: Some(77) };
        assert_eq!(VillageLife::decode(&l.encode().expect("saved")), l);
        let only = VillageLife { harvest: Some(0), ..Default::default() };
        assert_eq!(VillageLife::decode(&only.encode().expect("saved")), only);
        assert_eq!(VillageLife::default().encode(), None, "default: no key");
        let puddles = VillageLife { due: Some(Due { kind: kind::PUDDLES, until_day: 4, star: (0, 0) }), ..Default::default() };
        assert_eq!(puddles.encode(), None, "now or never");
        assert_eq!(VillageLife::decode(&[]), VillageLife::default());
        assert_eq!(VillageLife::decode(&[9; 14]), VillageLife::default(), "an unknown version");
        let mut bad = l.encode().expect("saved");
        bad[1] = 200;
        assert_eq!(VillageLife::decode(&bad).due, None, "an unknown kind");
    }

    #[test]
    fn help_in_a_threat_builds_a_short_discount_that_is_capped_and_runs_out() {
        let mut list = Vec::new();
        assert_eq!(defender_mult(&list, "Alex", 5), 1.0);
        note_help(&mut list, "Alex", 5, false);
        assert!((defender_mult(&list, "alex", 5) - 0.98).abs() < 1e-9, "a plain kill: 2 %");
        note_help(&mut list, "Alex", 5, true);
        assert!((defender_mult(&list, "Alex", 5) - 0.92).abs() < 1e-9, "a kill that saved a villager: 6 % more");
        for _ in 0..10 {
            note_help(&mut list, "Alex", 5, true);
        }
        assert!((defender_mult(&list, "Alex", 6) - 0.80).abs() < 1e-9, "at most 20 %, through the day after");
        assert_eq!(defender_mult(&list, "Alex", 7), 1.0, "two days at most");
        assert_eq!(defender_mult(&list, "Steve", 5), 1.0);
        // a later threat starts over
        note_help(&mut list, "Alex", 9, false);
        assert_eq!((list.len(), list[0].pct, list[0].until_day), (1, KILL_PCT, 9 + DEFENDER_DAYS));
        prune_defenders(&mut list, 10);
        assert_eq!(list.len(), 1);
        prune_defenders(&mut list, 11);
        assert!(list.is_empty());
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
            assert!(is_moment_item(feast_item(*p)));
        }
    }
}
