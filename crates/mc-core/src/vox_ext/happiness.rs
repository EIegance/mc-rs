//! VOX village happiness, its effects and mourning (plan 1.6, 1.11; user rounds 7 and 14). Pure functions: the world job (WP-C) gathers the inputs.
//!
//! - Happiness H (0..=100) = needs (50) + safety (25) + leisure (25).
//! - Effects: `stock_mult` (more stock), `price_happy` (better prices), `rare_chance` (more rare offers); never faster levelling.
//! - Mourning: each death opens an entry (7 days, -30 %, two stack). A guard killed on patrol opens a half entry (-15 % for 3 days, round 14).
//!   The clock is whatever the caller counts in (evaluated dawns, as the balance review proposes): `until` and `now` just share a unit.

use super::config::VoxConfig;
use super::types::Mourning;

/// The stock factor at happiness `h`: 0.75 at 0, 1.5 at 100.
pub fn stock_mult(h: i32, cfg: &VoxConfig) -> f64 {
    cfg.happy_stock_base + cfg.happy_stock_slope * h.clamp(0, 100) as f64 / 100.0
}

/// The happiness price factor: +10 % at H 0, -20 % at H 100.
pub fn price_happy(h: i32, cfg: &VoxConfig) -> f64 {
    cfg.happy_price_base - cfg.happy_price_slope * h.clamp(0, 100) as f64 / 100.0
}

/// The chance of a rare offer: 5 % at H 0, 25 % at H 100.
pub fn rare_chance(h: i32, cfg: &VoxConfig) -> f64 {
    cfg.happy_rare_base + cfg.happy_rare_slope * h.clamp(0, 100) as f64 / 100.0
}

/// The chance of a rare offer when a festival is remembered (`extra_rare`, E4): the rare roll is drawn twice, so `1 - (1 - p)^2`.
pub fn rare_chance_festival(h: i32, extra_rare: bool, cfg: &VoxConfig) -> f64 {
    let p = rare_chance(h, cfg);
    if extra_rare {
        1.0 - (1.0 - p) * (1.0 - p)
    } else {
        p
    }
}

/// How many mournings are open at `now`, as production loss (0.0 ..= penalty x max entries): a full entry costs `mourn.penalty`, a guard's
/// half entry half of it; at most `mourn.max-entries` full entries stack.
pub fn mourning_factor(entries: &[Mourning], now: i64, cfg: &VoxConfig) -> f64 {
    let open: f64 = entries.iter().filter(|m| m.until > now).map(|m| if m.guard { 0.5 } else { 1.0 }).sum();
    open.min(cfg.mourn_max_entries as f64) * cfg.mourn_penalty
}

/// The number of full mournings open at `now` (a guard's half entry counts 0.5, rounded up): the -5 safety each.
pub fn mourning_count(entries: &[Mourning], now: i64) -> i32 {
    let open: f64 = entries.iter().filter(|m| m.until > now).map(|m| if m.guard { 0.5 } else { 1.0 }).sum();
    open.ceil() as i32
}

/// Opens a mourning at world time `now` (ticks; every `now` of the mourning functions is a world time) for the death of `uuid`. A death while the entries are at their limit extends no timer and adds nothing (the
/// balance review: mourning cannot become permanent). `guard_on_patrol`: the half entry of 3 days. Returns whether an entry was added.
pub fn add_mourning(entries: &mut Vec<Mourning>, now: i64, uuid: (i64, i64), guard_on_patrol: bool, cfg: &VoxConfig) -> bool {
    entries.retain(|m| m.until > now);
    let open: f64 = entries.iter().map(|m| if m.guard { 0.5 } else { 1.0 }).sum();
    if open >= cfg.mourn_max_entries as f64 {
        return false;
    }
    let days = if guard_on_patrol { 3.min(cfg.mourn_days) } else { cfg.mourn_days };
    entries.push(Mourning { until: now + days as i64 * 24_000, uuid_most: uuid.0, uuid_least: uuid.1, guard: guard_on_patrol });
    true
}

/// Removes the entry of a dead villager that was cured (a zombie villager's stored UUID). Returns whether one was removed.
pub fn cure_mourning(entries: &mut Vec<Mourning>, uuid: (i64, i64)) -> bool {
    let before = entries.len();
    entries.retain(|m| (m.uuid_most, m.uuid_least) != uuid);
    entries.len() != before
}

/// The inputs of the happiness total, counted by the dawn job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HappyInput {
    /// Average over the adult villagers of (needs met / needs required for the next level, or for the current one at level 5), 0..=1.
    pub needs_avg: f64,
    pub adults: i32,
    pub guards: i32,
    /// The average morale of the guards (0 when there are none).
    pub guard_morale_avg: i32,
    pub has_golem: bool,
    /// Attacks on villagers (1.6.4 `attackers`) in the last 2 days.
    pub attacks: i32,
    /// Open mournings ([`mourning_count`]).
    pub mournings: i32,
    pub bell_reachable: bool,
    /// Homes with >= `needs.home-decor-well` categories / all homes, 0..=1.
    pub well_decorated_share: f64,
    pub jukebox_played: bool,
    /// Flowers within `happy.garden-radius` of the bell.
    pub garden_flowers: i32,
    pub families: i32,
    /// Nitwits at the bell (alpha 2; the room stays empty until then).
    pub nitwits_at_bell: i32,
    /// Alpha 2: the share of the ring sectors a patrol covered (0..=1; E1), the best leatherworker's level (clothing, E4), a feast is remembered (E4).
    pub patrol_coverage: f64,
    pub clothing_level: i32,
    pub feast: bool,
}

/// The parts of a happiness total (the panel shows the sum).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct HappyParts {
    pub needs: f64,
    pub safety: f64,
    pub leisure: f64,
}

impl HappyParts {
    pub fn total(&self) -> f64 {
        (self.needs + self.safety + self.leisure).clamp(0.0, 100.0)
    }

    /// The `u8` of the network and of `mcrs_villages.dat`: rounded half up (79.5 shows as 80).
    pub fn total_u8(&self) -> i32 {
        self.total().round() as i32
    }

    /// The three parts as whole numbers that add up to exactly [`total_u8`](Self::total_u8) (what the Ledger shows: "62 = 38 + 15 + 9"): each part
    /// rounded down, then the points that are left go to the parts with the largest fractions (the order needs, safety, leisure breaks a tie); a total
    /// that the clamp to 100 pulled below the sum takes the points back from the largest part.
    pub fn rounded(&self) -> (i32, i32, i32) {
        let raw = [self.needs.max(0.0), self.safety.max(0.0), self.leisure.max(0.0)];
        let mut v = raw.map(|x| x.floor() as i32);
        let target = self.total_u8();
        let mut left = target - v.iter().sum::<i32>();
        while left > 0 {
            let i = (0..3).max_by(|&a, &b| (raw[a] - v[a] as f64).partial_cmp(&(raw[b] - v[b] as f64)).unwrap_or(std::cmp::Ordering::Equal).then(b.cmp(&a))).unwrap_or(0);
            v[i] += 1;
            left -= 1;
        }
        while left < 0 {
            let i = (0..3).max_by_key(|&a| v[a]).unwrap_or(0);
            v[i] -= 1;
            left += 1;
        }
        (v[0], v[1], v[2])
    }
}

/// Which part of the happiness an input belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HappyPart {
    Needs,
    Safety,
    Leisure,
}

/// One input of the happiness (the Ledger lists them under the split).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HappyItem {
    NeedsMet,
    Guards,
    GuardMorale,
    Golem,
    Coverage,
    Attacks,
    Mourning,
    Bell,
    DecoratedHomes,
    Jukebox,
    Garden,
    Families,
    Nitwits,
    Clothing,
    Feast,
}

/// One input with what the village has and what it wants (percent for the shares, a count for the rest, 0 or 1 for a yes / no).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HappyLine {
    pub part: HappyPart,
    pub item: HappyItem,
    pub have: i32,
    pub want: i32,
}

/// The happiness with the inputs behind it: the parts, and one line per input that counts in this village (the morale line only with guards, the
/// golem line only without).
pub fn breakdown(i: &HappyInput, cfg: &VoxConfig) -> (HappyParts, Vec<HappyLine>) {
    let line = |part, item, have: i32, want: i32| HappyLine { part, item, have, want };
    let pct = |x: f64| (x.clamp(0.0, 1.0) * 100.0).round() as i32;
    let cap_count = |cap: i32, per: i32| if per > 0 { (cap + per - 1) / per } else { 0 };
    use HappyItem as It;
    use HappyPart as P;
    let mut v = vec![line(P::Needs, It::NeedsMet, pct(i.needs_avg), 100)];
    let want_guards = (i.adults.max(1) + cfg.happy_guards_per_villagers - 1) / cfg.happy_guards_per_villagers.max(1);
    v.push(line(P::Safety, It::Guards, i.guards, want_guards));
    if i.guards > 0 {
        v.push(line(P::Safety, It::GuardMorale, i.guard_morale_avg, cfg.happy_guard_morale_min));
    } else {
        v.push(line(P::Safety, It::Golem, i32::from(i.has_golem), 1));
    }
    v.push(line(P::Safety, It::Coverage, pct(i.patrol_coverage), 100));
    v.push(line(P::Safety, It::Attacks, i.attacks, 0));
    v.push(line(P::Safety, It::Mourning, i.mournings, 0));
    v.push(line(P::Leisure, It::Bell, i32::from(i.bell_reachable), 1));
    v.push(line(P::Leisure, It::DecoratedHomes, pct(i.well_decorated_share), 100));
    v.push(line(P::Leisure, It::Jukebox, i32::from(i.jukebox_played), 1));
    v.push(line(P::Leisure, It::Garden, i.garden_flowers, cfg.happy_garden_flowers));
    v.push(line(P::Leisure, It::Families, i.families, cap_count(cfg.happy_leisure_family_cap, cfg.happy_leisure_family)));
    v.push(line(P::Leisure, It::Nitwits, i.nitwits_at_bell, cap_count(cfg.happy_leisure_nitwit_cap, cfg.happy_leisure_nitwit)));
    v.push(line(P::Leisure, It::Clothing, i.clothing_level, cap_count(cfg.happy_leisure_clothing_cap, cfg.happy_leisure_clothing)));
    v.push(line(P::Leisure, It::Feast, i32::from(i.feast), 1));
    (happiness(i, cfg), v)
}

/// The safety part: base 10; guards +10 at >= 1 per 8 villagers (pro rata below), +5 for an average morale >= 40; no guards but a golem +5;
/// attacks -5 each (down to -10); mournings -5 each (down to -10). Clamped to 0..=25 (the penalties can take a village to 0, not below).
pub fn safety(i: &HappyInput, cfg: &VoxConfig) -> f64 {
    let mut s = cfg.happy_safety_base as f64;
    if i.guards > 0 {
        let share = (i.guards as f64 * cfg.happy_guards_per_villagers as f64 / i.adults.max(1) as f64).min(1.0);
        s += cfg.happy_safety_guards as f64 * share;
        if i.guard_morale_avg >= cfg.happy_guard_morale_min {
            s += cfg.happy_guard_morale_bonus as f64;
        }
    } else if i.has_golem {
        s += cfg.happy_golem_bonus as f64;
    }
    s += cfg.happy_safety_coverage as f64 * i.patrol_coverage.clamp(0.0, 1.0);
    s -= (i.attacks * cfg.happy_attack_penalty).min(cfg.happy_attack_penalty_cap) as f64;
    s -= (i.mournings * cfg.happy_mourn_penalty).min(cfg.happy_mourn_penalty_cap) as f64;
    s.clamp(0.0, 25.0)
}

/// The leisure part (max 25): the bell, well-decorated homes (+6 x share), a jukebox, a garden, families, nitwits at the bell.
pub fn leisure(i: &HappyInput, cfg: &VoxConfig) -> f64 {
    let mut l = 0.0;
    if i.bell_reachable {
        l += cfg.happy_leisure_bell as f64;
    }
    l += cfg.happy_leisure_homes as f64 * i.well_decorated_share.clamp(0.0, 1.0);
    if i.jukebox_played {
        l += cfg.happy_leisure_jukebox as f64;
    }
    if i.garden_flowers >= cfg.happy_garden_flowers {
        l += cfg.happy_leisure_garden as f64;
    }
    l += (i.families * cfg.happy_leisure_family).min(cfg.happy_leisure_family_cap) as f64;
    l += (i.nitwits_at_bell * cfg.happy_leisure_nitwit).min(cfg.happy_leisure_nitwit_cap) as f64;
    l += (i.clothing_level.max(0) * cfg.happy_leisure_clothing).min(cfg.happy_leisure_clothing_cap) as f64;
    if i.feast {
        l += cfg.happy_leisure_feast as f64;
    }
    l.min(25.0)
}

/// The happiness of a village.
pub fn happiness(i: &HappyInput, cfg: &VoxConfig) -> HappyParts {
    HappyParts { needs: cfg.happy_needs_max as f64 * i.needs_avg.clamp(0.0, 1.0), safety: safety(i, cfg), leisure: leisure(i, cfg) }
}

/// Whether the village meets the Master requirement of guards (round 14: 1 guard per 12 villagers with an average morale >= 30).
pub fn guards_cover_master(adults: i32, guards: i32, morale_avg: i32) -> bool {
    guards * 12 >= adults.max(1) && morale_avg >= 30
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn effects_follow_the_appendix_tables() {
        let c = cfg();
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        for (h, price, stock, rare) in [(0, 1.10, 0.75, 0.05), (25, 1.025, 0.9375, 0.10), (50, 0.95, 1.125, 0.15), (75, 0.875, 1.3125, 0.20)] {
            assert!(close(price_happy(h, &c), price), "price {h}");
            assert!(close(stock_mult(h, &c), stock), "stock {h}");
            assert!(close(rare_chance(h, &c), rare), "rare {h}");
        }
    }

    #[test]
    fn the_rounded_parts_add_up_to_the_shown_total() {
        let c = cfg();
        // 37.6 + 14.6 + 9.6 = 61.8 -> 62; floors 37 + 14 + 9 = 60, the two points go to the largest fractions
        let p = HappyParts { needs: 37.6, safety: 14.6, leisure: 9.6 };
        let (n, s, l) = p.rounded();
        assert_eq!(n + s + l, p.total_u8());
        assert_eq!((n, s, l), (38, 15, 9));
        // a sweep of inputs: the rounded parts always add up to the total
        for needs in 0..=10 {
            for guards in 0..4 {
                for flowers in [0, 8] {
                    let i = HappyInput { needs_avg: needs as f64 / 10.0 + 0.037, adults: 10 + needs, guards, guard_morale_avg: 30 + needs * 3, bell_reachable: needs % 2 == 0, well_decorated_share: needs as f64 / 7.0, garden_flowers: flowers, families: needs % 4, patrol_coverage: needs as f64 / 9.0, ..Default::default() };
                    let (parts, lines) = breakdown(&i, &c);
                    let (a, b, d) = parts.rounded();
                    assert_eq!(a + b + d, parts.total_u8(), "{i:?}");
                    assert!(a <= c.happy_needs_max && b <= 25 && d <= 25);
                    assert!(lines.len() <= 24);
                }
            }
        }
        // a total clamped to 100 (a config that lets the parts add up to more) is still met
        let big = HappyParts { needs: 70.0, safety: 25.0, leisure: 25.0 };
        let (a, b, d) = big.rounded();
        assert_eq!(a + b + d, 100);
    }

    #[test]
    fn the_breakdown_lists_the_inputs_with_have_and_want() {
        let c = cfg();
        let i = HappyInput { needs_avg: 0.76, adults: 17, guards: 2, guard_morale_avg: 41, attacks: 1, mournings: 1, bell_reachable: true, garden_flowers: 5, families: 2, ..Default::default() };
        let (parts, lines) = breakdown(&i, &c);
        assert_eq!(parts, happiness(&i, &c));
        let get = |item| lines.iter().find(|l| l.item == item).copied().unwrap();
        assert_eq!((get(HappyItem::NeedsMet).have, get(HappyItem::NeedsMet).want), (76, 100));
        // 17 adults at one guard per 8: 3 wanted
        assert_eq!((get(HappyItem::Guards).have, get(HappyItem::Guards).want), (2, 3));
        assert_eq!(get(HappyItem::GuardMorale).want, c.happy_guard_morale_min);
        assert!(lines.iter().all(|l| l.item != HappyItem::Golem), "guards present: no golem line");
        assert_eq!(get(HappyItem::Attacks).have, 1);
        assert_eq!(get(HappyItem::Garden).have, 5);
        // no guards: the golem line instead of the morale line
        let (_, none) = breakdown(&HappyInput { adults: 4, ..Default::default() }, &c);
        assert!(none.iter().any(|l| l.item == HappyItem::Golem) && none.iter().all(|l| l.item != HappyItem::GuardMorale));
        // an empty village does not divide by zero
        let (_, empty) = breakdown(&HappyInput::default(), &c);
        assert!(!empty.is_empty());
    }

    #[test]
    fn mourning_stacks_to_sixty_percent_and_expires() {
        const D: i64 = 24_000;
        let c = cfg();
        let mut list = Vec::new();
        assert_eq!(mourning_factor(&list, 0, &c), 0.0);
        assert!(add_mourning(&mut list, 0, (1, 1), false, &c));
        assert!((mourning_factor(&list, 3*D, &c) - 0.3).abs() < 1e-9);
        assert!(add_mourning(&mut list, 2*D, (2, 2), false, &c));
        assert!((mourning_factor(&list, 3*D, &c) - 0.6).abs() < 1e-9);
        // a third death while two are open adds nothing and extends no timer
        assert!(!add_mourning(&mut list, 3*D, (3, 3), false, &c));
        assert_eq!(list.len(), 2);
        // the first ends at day 7, the second at day 9
        assert!((mourning_factor(&list, 7*D, &c) - 0.3).abs() < 1e-9);
        assert_eq!(mourning_factor(&list, 9*D, &c), 0.0);
        // curing the zombie villager removes its entry
        assert!(cure_mourning(&mut list, (2, 2)) && !cure_mourning(&mut list, (2, 2)));
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn a_guard_killed_on_patrol_is_half_a_mourning_for_three_days() {
        const D: i64 = 24_000;
        let c = cfg();
        let mut list = Vec::new();
        assert!(add_mourning(&mut list, 10*D, (9, 9), true, &c));
        assert_eq!(list[0].until, 13 * D);
        assert!((mourning_factor(&list, 10*D, &c) - 0.15).abs() < 1e-9);
        assert_eq!(mourning_count(&list, 10*D), 1);
        assert_eq!(mourning_factor(&list, 13*D, &c), 0.0);
        // a half entry and a full one: 0.45
        add_mourning(&mut list, 10*D, (8, 8), false, &c);
        assert!((mourning_factor(&list, 11*D, &c) - 0.45).abs() < 1e-9);
        // two halves fill one slot's worth, a full one still fits (1.5 < 2), then 2.0 is full
        let mut l2 = Vec::new();
        for i in 0..3 {
            assert!(add_mourning(&mut l2, 0, (i, i), true, &c));
        }
        assert!((mourning_factor(&l2, D, &c) - 0.45).abs() < 1e-9);
    }

    #[test]
    fn happiness_total_the_worked_example() {
        let c = cfg();
        // 20 adults, 3 guards (>= 1 per 8: pro rata 3 x 8 / 20 = 1.0 -> capped), average morale 50, a bell, 50 % of the homes well decorated,
        // a jukebox, no garden, 2 families, needs 80 % met
        let i = HappyInput {
            needs_avg: 0.8,
            adults: 20,
            guards: 3,
            guard_morale_avg: 50,
            bell_reachable: true,
            well_decorated_share: 0.5,
            jukebox_played: true,
            families: 2,
            ..Default::default()
        };
        let p = happiness(&i, &c);
        assert_eq!(p.needs, 40.0);
        assert_eq!(p.safety, 25.0);
        assert_eq!(p.leisure, 5.0 + 3.0 + 4.0 + 2.0);
        assert_eq!(p.total(), 79.0);
        // the u8 rounds half up
        assert_eq!(HappyParts { needs: 40.0, safety: 25.0, leisure: 14.5 }.total_u8(), 80);
    }

    #[test]
    fn safety_penalties_are_capped_and_floored() {
        let c = cfg();
        // 3 attacks + 3 mournings: 10 - 10 - 10 floors at 0
        let i = HappyInput { attacks: 3, mournings: 3, adults: 10, ..Default::default() };
        assert_eq!(safety(&i, &c), 0.0);
        // no guards but a golem: 10 + 5
        let g = HappyInput { has_golem: true, adults: 10, ..Default::default() };
        assert_eq!(safety(&g, &c), 15.0);
        // one guard of 20 villagers: pro rata 8 / 20 x 10 = 4, no morale bonus below 40
        let one = HappyInput { guards: 1, adults: 20, guard_morale_avg: 30, ..Default::default() };
        assert_eq!(safety(&one, &c), 10.0 + 4.0);
        // zero villagers never divides by zero
        assert_eq!(safety(&HappyInput { guards: 2, ..Default::default() }, &c), 20.0);
    }

    #[test]
    fn leisure_caps_and_the_nitwit_room() {
        let c = cfg();
        let i = HappyInput { bell_reachable: true, well_decorated_share: 1.0, jukebox_played: true, garden_flowers: 8, families: 9, nitwits_at_bell: 9, ..Default::default() };
        assert_eq!(leisure(&i, &c), 25.0, "capped at the part's maximum");
        assert_eq!(leisure(&HappyInput::default(), &c), 0.0);
    }

    #[test]
    fn coverage_clothing_and_the_feast_feed_the_parts_and_the_caps_hold() {
        let c = cfg();
        let i = HappyInput { patrol_coverage: 1.0, clothing_level: 5, feast: true, adults: 10, ..Default::default() };
        assert_eq!(safety(&i, &c), 10.0 + 5.0);
        assert_eq!(leisure(&i, &c), 8.0 + 3.0, "clothing 2 x 5 is capped at 8");
        let max = HappyInput {
            needs_avg: 1.0,
            adults: 8,
            guards: 8,
            guard_morale_avg: 90,
            patrol_coverage: 1.0,
            bell_reachable: true,
            well_decorated_share: 1.0,
            jukebox_played: true,
            garden_flowers: 9,
            families: 9,
            nitwits_at_bell: 9,
            clothing_level: 5,
            feast: true,
            ..Default::default()
        };
        let p = happiness(&max, &c);
        assert_eq!((p.safety, p.leisure, p.total_u8()), (25.0, 25.0, 100));
        // no coverage, no clothing, no feast: the alpha-1 numbers
        assert_eq!(safety(&HappyInput { adults: 10, ..Default::default() }, &c), 10.0);
    }

    #[test]
    fn master_needs_a_guard_per_twelve_with_morale() {
        assert!(guards_cover_master(12, 1, 30));
        assert!(!guards_cover_master(13, 1, 30));
        assert!(!guards_cover_master(12, 1, 29));
        assert!(!guards_cover_master(5, 0, 50));
    }

    #[test]
    fn a_festival_draws_the_rare_roll_twice() {
        let c = cfg();
        for h in [0, 50, 100] {
            let p = rare_chance(h, &c);
            assert_eq!(rare_chance_festival(h, false, &c), p);
            assert!((rare_chance_festival(h, true, &c) - (1.0 - (1.0 - p) * (1.0 - p))).abs() < 1e-12);
            assert!(rare_chance_festival(h, true, &c) > p);
        }
    }

    #[test]
    fn the_parts_keep_their_caps_with_every_input_maxed() {
        let c = cfg();
        let max = HappyInput {
            needs_avg: 1.0,
            adults: 10,
            guards: 10,
            guard_morale_avg: 100,
            has_golem: true,
            bell_reachable: true,
            well_decorated_share: 1.0,
            jukebox_played: true,
            garden_flowers: 100,
            families: 100,
            nitwits_at_bell: 100,
            patrol_coverage: 1.0,
            clothing_level: 5,
            feast: true,
            ..Default::default()
        };
        let p = happiness(&max, &c);
        assert!(p.safety <= 25.0 && p.leisure <= 25.0 && p.needs <= 50.0, "{p:?}");
        assert!(p.total() <= 100.0);
        // the event inputs alone: nitwits +3 each up to +9, clothing +2 per level up to +8, the feast +3
        let ev = HappyInput { nitwits_at_bell: 5, clothing_level: 5, feast: true, ..Default::default() };
        assert_eq!(leisure(&ev, &c), 9.0 + 8.0 + 3.0);
        assert_eq!(leisure(&HappyInput { clothing_level: 2, ..Default::default() }, &c), 4.0);
    }
}
