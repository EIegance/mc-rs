//! VOX children (K1-K3; design `vox-children-design.md` of 2026-11-17 with the user's answers): the pure rules. `world/vox/kids.rs` (aging, the child's meal,
//! the bed room of a birth, the trade at grow-up) and `world/vox/kids_play.rs` (the play) apply them. Everything is under `vox-village-work`; with it off the
//! alpha-4 child runs as before, and with the overhaul off none of this is reached. No `Random` draw: every choice is a hash; nothing new is saved.
//!
//! * **Aging (K1).** No stages: a child is a child until its vanilla `Age` (saved, synced) reaches 0. It starts at `-growth.baby-ticks` (54000) and the vanilla
//!   tick adds 1 a tick; every [`CHECK_TICKS`] the child's age is pulled back by [`pull_back`] of its rate `g` (twentieths of a tick per tick): `g` 20 is 45 min of
//!   play, 10 is 90 min, 0 is a pause. The rate is [`growth_rate`] of the meals the child missed and the village ([`village_points`]): food weighs most.
//! * **Meals.** A child eats at the evening meal (the bell chest, else an adult of the family near it). The meals missed in a row (0..=2) live in two bits of
//!   `flags_prev` ([`MISSED_SHIFT`]), counted at the child's dawn ([`dawn_missed`]): one missed is the 90-min pace, two is the pause, one meal restores the pace.
//! * **Beds.** Children sleep in the family's bed; a birth needs one more free bed than there are children around (each child holds one for when it grows up).
//! * **Trade (K2).** At grow-up: the village's most-needed role with a free station, else any free station ([`pick_station`]). Shadowing a worker is a show only
//!   (the child holds a [`token_of`] the trade).
//! * **Play (K3).** Tag with a chaser, hide and seek, chasing chickens, snow fights without a snowball, bed jumping at wake, a hungry child waiting at its bed.

use super::types::flag;
use super::work::{link_of, Link};
use super::Prof;
use std::collections::HashMap;

// ---- K1: aging ------------------------------------------------------------------------------------------------------------------------------------------

/// `VoxVillager::kid_grow` before the first check after a load or a birth: the rate is rebuilt then.
pub const GROW_UNKNOWN: u8 = u8::MAX;
/// The full pace (the vanilla tick's own: 45 min from `-54000`).
pub const GROW_FULL: u8 = 20;
/// The pace of a hungry child (missed its last meal): 90 min.
pub const GROW_HUNGRY: u8 = 10;
/// The pace of a fed child in a village with nothing going for it; the village adds up to [`VILLAGE_MAX`] (`13 + 7 = 20`).
pub const GROW_FED: u8 = 13;
pub const VILLAGE_MAX: u8 = 7;
/// The ticks between two pull-backs of a child's age (staggered by the entity id).
pub const CHECK_TICKS: i64 = 20;
/// The ticks between two tries of a child's evening meal (while it has not eaten).
pub const MEAL_TICKS: i64 = 100;
/// The meals a child missed in a row (0..=2) in `VoxVillager::flags_prev` (bits 14 and 15; an adult's dawn overwrites `flags_prev`, so they go with childhood).
pub const MISSED_SHIFT: i32 = 14;
pub const MISSED_MASK: i32 = 3 << MISSED_SHIFT;
/// The size of an adult villager: the box a child must have room for before it grows up.
pub const ADULT_WIDTH: f64 = 0.6;
pub const ADULT_HEIGHT: f64 = 1.8;

/// The village's part of a fed child's pace: its food, mood, essential links and guard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VillageFx {
    /// The part of its adults that went unfed at the last dawn (`VoxVillage::unfed_pct`).
    pub unfed_pct: u8,
    pub happiness: i32,
    /// The production lost for missing essential links (`VoxVillage::prod_loss`).
    pub prod_loss: u8,
    /// Guards enough for its adults (1 in 12), or the guards part is off.
    pub guarded: bool,
}

/// The village's points, 0..=[`VILLAGE_MAX`]: everybody fed 3 (a few unfed 1), happiness 50 / 75 one / two, no missing link 1, guarded 1.
pub fn village_points(f: &VillageFx) -> u8 {
    let food = match f.unfed_pct {
        0 => 3,
        1..=24 => 1,
        _ => 0,
    };
    let mood = if f.happiness >= 75 {
        2
    } else if f.happiness >= 50 {
        1
    } else {
        0
    };
    (food + mood + u8::from(f.prod_loss == 0) + u8::from(f.guarded)).min(VILLAGE_MAX)
}

/// A child's growth rate (twentieths of a tick per tick) from the meals it missed in a row and its village's points: fed `13 + village` (45-64 min), hungry
/// [`GROW_HUNGRY`] (90 min), starving (2 missed) 0.
pub fn growth_rate(missed: u8, village: u8) -> u8 {
    match missed {
        0 => (GROW_FED + village.min(VILLAGE_MAX)).min(GROW_FULL),
        1 => GROW_HUNGRY,
        _ => 0,
    }
}

/// What a check takes back from the age: the vanilla tick added [`CHECK_TICKS`], the child keeps `g` of each 20.
pub fn pull_back(g: u8) -> i32 {
    if g == GROW_UNKNOWN {
        return 0;
    }
    (CHECK_TICKS as i32) * i32::from(GROW_FULL - g.min(GROW_FULL)) / i32::from(GROW_FULL)
}

/// The ticks of play a childhood of `baby_ticks` lasts at rate `g` (`None`: paused).
pub fn childhood_ticks(baby_ticks: i32, g: u8) -> Option<i64> {
    (g > 0 && g != GROW_UNKNOWN).then(|| i64::from(baby_ticks) * i64::from(GROW_FULL) / i64::from(g.min(GROW_FULL)))
}

/// The meals missed in a row stored in `flags_prev`.
pub fn missed_of(flags_prev: i32) -> u8 {
    ((flags_prev & MISSED_MASK) >> MISSED_SHIFT) as u8
}

/// `flags_prev` with the meals missed in a row set to `m` (at most 2).
pub fn with_missed(flags_prev: i32, m: u8) -> i32 {
    (flags_prev & !MISSED_MASK) | (i32::from(m.min(2)) << MISSED_SHIFT)
}

/// The meals missed in a row at a child's dawn: 0 when it ate last evening (or never sat a meal yet: a newborn or a child of an older world), else one more.
pub fn dawn_missed(ate: bool, before: u8, ever_sat: bool) -> u8 {
    if ate || !ever_sat {
        0
    } else {
        (before + 1).min(2)
    }
}

/// K3: whether the child sat the evening meal of its previous evaluation day (`meal_day` is the day of its last meal try, -1 when it never sat one).
pub fn sat_last_meal(meal_day: i64, prev_eval_day: i64) -> bool {
    meal_day >= 0 && meal_day >= prev_eval_day
}

/// The meals missed in a row now: none once it ate today, else what its dawn counted.
pub fn missed_now(flags: i32, flags_prev: i32) -> u8 {
    if flags & flag::ATE != 0 {
        0
    } else {
        missed_of(flags_prev)
    }
}

/// A hungry child (it missed its last meal and has not eaten since): it does not play, it waits at its bed.
pub fn is_hungry(flags: i32, flags_prev: i32) -> bool {
    missed_now(flags, flags_prev) >= 1
}

// ---- K2: the trade at grow-up ---------------------------------------------------------------------------------------------------------------------------

/// What a village lacks, for the trade of a child that grows up: the professions of its adults (bit = `Prof::id`), the part of them unfed, whether guards count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gaps {
    pub profs: u32,
    pub unfed_pct: u8,
    pub guards_on: bool,
}

impl Gaps {
    fn has(&self, p: Prof) -> bool {
        self.profs & (1 << p.id()) != 0
    }

    /// The food link is missing: no food role at all, or half the adults went unfed.
    pub fn food_missing(&self) -> bool {
        ![Prof::Farmer, Prof::Butcher, Prof::Fisherman].iter().any(|p| self.has(*p)) || self.unfed_pct >= 50
    }
}

/// How much the village needs one more villager of `p` (the user's importance weights): the food link missing 6 (a food role it has none of while fed 2),
/// no guards 4, any other missing profession 2, no mason 1; a profession it has, 0. The Consul, unemployed, nitwit and bandit are never needed.
pub fn need(p: Prof, g: &Gaps) -> i32 {
    if matches!(p, Prof::Unemployed | Prof::Nitwit | Prof::Bandit | Prof::Consul) {
        return 0;
    }
    let have = g.has(p);
    match link_of(p) {
        Link::Food if g.food_missing() => 6,
        Link::Guards if !have && g.guards_on => 4,
        Link::Guards => 0,
        Link::Mason if !have => 1,
        _ if !have => 2,
        _ => 0,
    }
}

/// The station a villager that just grew up claims among the free ones (`cands`, nearest first): the most-needed profession's nearest; when nothing is needed,
/// the nearest of all (any free station at once). `None` without a free station.
pub fn pick_station(cands: &[(Prof, [i32; 3])], g: &Gaps) -> Option<[i32; 3]> {
    let mut best: Option<(i32, [i32; 3])> = None;
    for (p, pos) in cands {
        let n = need(*p, g);
        if best.is_none_or(|(b, _)| n > b) {
            best = Some((n, *pos));
        }
    }
    best.map(|(_, pos)| pos)
}

/// The token of the trade a shadowing child holds (equipment slot 0): wheat, raw fish, wool, a feather, a book, paper, a glass bottle, an iron ingot, raw pork,
/// leather, clay. `None` for a guard (the child stays clear of the post) and the professions without a station.
pub fn token_of(p: Prof) -> Option<i32> {
    Some(match p {
        Prof::Farmer => 296,
        Prof::Fisherman => 349,
        Prof::Shepherd => 35,
        Prof::Fletcher => 288,
        Prof::Librarian => 340,
        Prof::Cartographer => 339,
        Prof::Cleric => 374,
        Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith => 265,
        Prof::Butcher => 319,
        Prof::Leatherworker => 334,
        Prof::Mason => 337,
        _ => return None,
    })
}

/// The ticks a token or a snowball stays in the hand after the beat that shows it last refreshed it.
pub const HOLD_TICKS: i64 = 20;
/// A snowball (the snow fight's hand item; no snowball entity is ever made).
pub const SNOWBALL: i32 = 332;

// ---- K3: play -------------------------------------------------------------------------------------------------------------------------------------------

/// The beat kinds of the children's play (`beats::Cur::kind`; above the kinds of `vox_ext::beats`, which stop at 10): `world/vox/kids_play.rs` ticks them.
pub const K_TAG: u8 = 20;
pub const K_HIDE: u8 = 21;
pub const K_SEEK: u8 = 22;
pub const K_CHICK: u8 = 23;
pub const K_SNOW: u8 = 24;
pub const K_JUMP: u8 = 25;
pub const K_HUNGRY: u8 = 26;

/// Whether a beat kind is one of the children's play (ticked by `vox_kid_beat_tick`).
pub fn is_kid_kind(kind: u8) -> bool {
    (K_TAG..=K_HUNGRY).contains(&kind)
}

/// The key salts of the children's beats (distinct from the alpha-3 child keys).
pub const SALT_PLAY: u64 = 0x4B1D_5A11_0000_0001;
pub const SALT_JUMP: u64 = 0x4B1D_5A11_0000_0002;
pub const SALT_HUNGRY: u64 = 0x4B1D_5A11_0000_0003;

/// The first ticks of a child's day (its own clock) it jumps on the family's bed.
pub const JUMP_WINDOW: i32 = 600;
/// The ticks between two bed jumps.
pub const JUMP_TICKS: i64 = 12;
/// The children that play at one place in one hop (the rest wander as vanilla does).
pub const PLAY_CAP: u8 = 8;
/// A game lasts this many hops (`beats.child-hop-ticks` each): hide and seek is counting, seeking and running home.
pub const ROUND_HOPS: u64 = 3;
/// The reach of a chaser looking for a child to chase, of a child looking for a chicken, of a snow thrower looking for a target.
pub const TAG_REACH: f64 = 12.0;
pub const CHICKEN_REACH: f64 = 16.0;
pub const SNOW_REACH: f64 = 10.0;
/// The ticks between two snow throws, and the distance a chaser has caught its runner at (squared).
pub const THROW_TICKS: i64 = 30;
pub const CAUGHT_D2: f64 = 2.25;
/// The ticks between two re-paths of a chase (the runner moves).
pub const CHASE_REPATH: i32 = 20;

/// The game of a round (`rh`: the pack's hash of the round): hide and seek 1 in 3, chasing chickens 1 in 4, else tag; in snow tag and chickens are a snow fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KidGame {
    Tag,
    Hide,
    Chickens,
    Snow,
}

pub fn game_of(rh: u64, snowy: bool) -> KidGame {
    match (rh >> 17) % 12 {
        0..=3 => KidGame::Hide,
        _ if snowy => KidGame::Snow,
        4..=6 => KidGame::Chickens,
        _ => KidGame::Tag,
    }
}

/// Whether the child with uuid hash `uh` is the chaser of a tag hop or the seeker of a hide-and-seek round (`h`: the hop's or the round's hash): 1 in 4.
pub fn is_it(uh: u64, h: u64) -> bool {
    super::beats::mix(uh, h).is_multiple_of(4)
}

/// The child's own delay on the pack's hop clock (0..=10 ticks): a pack's children do not all search a path on the same tick.
pub fn stagger(uh: u64) -> i32 {
    ((uh >> 7) % 11) as i32
}

/// The bed jumps of a child's morning: 3..=5.
pub fn jumps(uh: u64, day: i64) -> u8 {
    3 + (super::beats::mix(uh, day as u64 ^ SALT_JUMP) % 3) as u8
}

/// The runtime of the children's beats (`VoxRuntime::kids`; caches, never saved).
#[derive(Clone, Debug, Default)]
pub struct KidsRt {
    /// The entity a chaser runs after, a child the chickens' chaser follows, a snow thrower aims at (by the chaser's entity id).
    pub chase: HashMap<u64, u64>,
    /// The children at play per place and hop ((anchor, hash of day and hop) -> count): the cap.
    pub play: HashMap<([i32; 3], u64), u8>,
    /// The bed jumps a child made in the beat of `key` (id -> (key, jumps)).
    pub jumps: HashMap<u64, (u64, u8)>,
    /// The item a child holds and the world time it holds it until (id -> (item, until)).
    pub held: HashMap<u64, (i32, i64)>,
}

impl KidsRt {
    /// Drops a map grown past [`super::beats::KEEP`] (they are caches, rebuilt on use).
    pub fn prune(&mut self) {
        let keep = super::beats::KEEP;
        if self.chase.len() > keep {
            self.chase.clear();
        }
        if self.play.len() > keep {
            self.play.clear();
        }
        if self.jumps.len() > keep {
            self.jumps.clear();
        }
        if self.held.len() > keep {
            self.held.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 1200;

    fn good() -> VillageFx {
        VillageFx { unfed_pct: 0, happiness: 80, prod_loss: 0, guarded: true }
    }

    #[test]
    fn k1_a_fed_child_in_a_good_village_grows_up_in_45_minutes_and_a_hungry_one_in_90() {
        let baby = crate::vox_ext::VoxConfig::default().growth_baby_ticks;
        assert_eq!(baby, 54000, "the full pace is 45 min of play");
        let g = growth_rate(0, village_points(&good()));
        assert_eq!(g, GROW_FULL);
        assert_eq!(childhood_ticks(baby, g), Some(45 * MIN));
        assert_eq!(childhood_ticks(baby, growth_rate(1, village_points(&good()))), Some(90 * MIN), "hungry: the 90-min pace, whatever the village");
        assert_eq!(growth_rate(2, VILLAGE_MAX), 0, "starving: paused after 2 missed meals");
        assert_eq!(childhood_ticks(baby, 0), None);
    }

    #[test]
    fn k1_every_fed_child_grows_up_within_45_to_90_minutes_and_food_weighs_most() {
        let baby = 54000;
        for unfed in [0u8, 10, 60] {
            for happiness in [0, 50, 90] {
                for prod_loss in [0u8, 20] {
                    for guarded in [false, true] {
                        let f = VillageFx { unfed_pct: unfed, happiness, prod_loss, guarded };
                        for missed in 0..=1 {
                            let t = childhood_ticks(baby, growth_rate(missed, village_points(&f))).expect("not paused");
                            assert!((45 * MIN..=90 * MIN).contains(&t), "{f:?} missed {missed}: {t}");
                        }
                    }
                }
            }
        }
        // the child's own meal is worth more than all of the village together
        let worst_fed = growth_rate(0, village_points(&VillageFx { unfed_pct: 90, happiness: 0, prod_loss: 50, guarded: false }));
        let best_hungry = growth_rate(1, VILLAGE_MAX);
        assert!(worst_fed > best_hungry, "{worst_fed} vs {best_hungry}");
        // and the village's own food is its biggest part
        let fed_village = village_points(&VillageFx { unfed_pct: 0, happiness: 0, prod_loss: 1, guarded: false });
        let happy_village = village_points(&VillageFx { unfed_pct: 60, happiness: 100, prod_loss: 1, guarded: false });
        assert!(fed_village > happy_village);
    }

    #[test]
    fn k1_the_pull_back_keeps_g_twentieths_of_the_vanilla_ticks() {
        assert_eq!(pull_back(20), 0);
        assert_eq!(pull_back(10), 10);
        assert_eq!(pull_back(0), 20, "paused: the age stands still");
        assert_eq!(pull_back(GROW_UNKNOWN), 0, "an unknown rate never pulls back");
        for g in 0..=20u8 {
            assert_eq!(CHECK_TICKS as i32 - pull_back(g), i32::from(g));
        }
    }

    #[test]
    fn k1_missed_meals_count_at_dawn_pause_after_two_and_one_meal_restores_the_pace() {
        // a newborn (born fed) and a child of an older world (never sat a meal) start at 0
        assert_eq!(dawn_missed(true, 0, false), 0);
        assert_eq!(dawn_missed(false, 0, false), 0);
        // one evening without food: hungry; two: starving; it stays at 2
        assert_eq!(dawn_missed(false, 0, true), 1);
        assert_eq!(dawn_missed(false, 1, true), 2);
        assert_eq!(dawn_missed(false, 2, true), 2);
        // one meal and it is back to 0
        assert_eq!(dawn_missed(true, 2, true), 0);
        // K3: the meal of the previous evaluation day, not any meal ever
        assert!(sat_last_meal(5, 5) && sat_last_meal(0, -1) && !sat_last_meal(4, 5) && !sat_last_meal(-1, -1) && !sat_last_meal(-1, 5));
        // the two bits round-trip and leave the rest of flags_prev alone
        let prev = flag::ATE | flag::SLEPT;
        for m in 0..=2 {
            let p = with_missed(prev, m);
            assert_eq!(missed_of(p), m);
            assert_eq!(p & !MISSED_MASK, prev);
        }
        assert_eq!(missed_of(with_missed(0, 9)), 2);
        // eaten today: not hungry whatever the dawn counted
        assert!(is_hungry(0, with_missed(0, 1)));
        assert!(!is_hungry(flag::ATE, with_missed(0, 2)));
        assert!(!is_hungry(0, with_missed(0, 0)));
        assert_eq!(MISSED_MASK & (flag::SLEPT | flag::WORKED | flag::MET | flag::ATE | flag::NIGHT_DUTY | flag::ARCHER), 0, "bits of their own");
    }

    #[test]
    fn k2_the_most_needed_trade_with_a_free_station_wins_else_the_nearest() {
        let lect = [1, 61, 1];
        let comp = [9, 61, 9];
        let post = [12, 61, 0];
        let stone = [14, 61, 3];
        let cands = [(Prof::Librarian, lect), (Prof::Farmer, comp), (Prof::Guard, post), (Prof::Mason, stone)];
        let lib = 1 << Prof::Librarian.id();
        // no food role: the farmer's composter, though the lectern is nearer
        assert_eq!(pick_station(&cands, &Gaps { profs: lib, unfed_pct: 0, guards_on: true }), Some(comp));
        // fed, with a farmer: no guards is next
        let fed = lib | 1 << Prof::Farmer.id();
        assert_eq!(pick_station(&cands, &Gaps { profs: fed, unfed_pct: 0, guards_on: true }), Some(post));
        // a farmer whose village goes hungry: food again
        assert_eq!(pick_station(&cands, &Gaps { profs: fed | 1 << Prof::Guard.id(), unfed_pct: 60, guards_on: true }), Some(comp));
        // everything there: any free station at once (the nearest)
        let all = fed | 1 << Prof::Guard.id() | 1 << Prof::Mason.id();
        assert_eq!(pick_station(&cands, &Gaps { profs: all, unfed_pct: 0, guards_on: true }), Some(lect));
        // the needed trade has no free station: any free one
        assert_eq!(pick_station(&[(Prof::Librarian, lect)], &Gaps { profs: lib, unfed_pct: 0, guards_on: true }), Some(lect));
        assert_eq!(pick_station(&[], &Gaps::default()), None);
        // guards off: no guard need
        assert_eq!(need(Prof::Guard, &Gaps { profs: fed, unfed_pct: 0, guards_on: false }), 0);
        // the weights: food 6 > guards 4 > another missing trade 2 > mason 1
        let none = Gaps { profs: 0, unfed_pct: 0, guards_on: true };
        assert_eq!((need(Prof::Fisherman, &none), need(Prof::Guard, &none), need(Prof::Cleric, &none), need(Prof::Mason, &none)), (6, 4, 2, 1));
        assert_eq!(need(Prof::Consul, &none), 0);
    }

    #[test]
    fn k2_every_trade_with_a_station_but_the_guard_has_a_token() {
        for p in Prof::ALL {
            if p.workstation().is_some() && p != Prof::Guard && p != Prof::Consul {
                assert!(token_of(p).is_some(), "{p:?}");
            }
        }
        assert_eq!(token_of(Prof::Guard), None);
        assert_eq!(token_of(Prof::Nitwit), None);
    }

    #[test]
    fn k3_games_shares_chasers_stagger_and_jumps() {
        let mut n = [0u32; 4];
        let mut snow = [0u32; 4];
        for i in 0..12000u64 {
            let rh = super::super::beats::mix(i, 77);
            let g = game_of(rh, false);
            n[g as usize] += 1;
            snow[game_of(rh, true) as usize] += 1;
        }
        // hide and seek about 1 round in 3, chickens 1 in 4, tag the rest; no snow fight without snow
        assert!((3600..4400).contains(&n[KidGame::Hide as usize]), "{n:?}");
        assert!((2600..3400).contains(&n[KidGame::Chickens as usize]), "{n:?}");
        assert_eq!(n[KidGame::Snow as usize], 0);
        assert_eq!(snow[KidGame::Hide as usize], n[KidGame::Hide as usize], "snow keeps hide and seek");
        assert_eq!(snow[KidGame::Tag as usize] + snow[KidGame::Chickens as usize], 0, "in snow tag and chickens are a snow fight");
        let its = (0..4000u64).filter(|u| is_it(super::super::beats::mix(*u, 5), 99)).count();
        assert!((800..1200).contains(&its), "about 1 in 4 chase: {its}");
        for u in 0..500u64 {
            let uh = super::super::beats::mix(u, 3);
            assert!((0..=10).contains(&stagger(uh)));
            assert!((3..=5).contains(&jumps(uh, u as i64)));
        }
        for k in [K_TAG, K_HIDE, K_SEEK, K_CHICK, K_SNOW, K_JUMP, K_HUNGRY] {
            assert!(is_kid_kind(k));
        }
        use super::super::beats as bt;
        for k in [bt::K_WORK, bt::K_SIT, bt::K_WATCH, bt::K_PLAY, bt::K_BED, bt::K_SHELTER, bt::K_HOME, bt::K_GATE, bt::K_DOOR, bt::K_VISIT] {
            assert!(!is_kid_kind(k), "{k}");
        }
    }
}
