//! What the trading screen and the Ledger UI show (plan 2.3 and 2.4), derived from the stored state: the packed villager metadata (index 17), the title
//! ("Journeyman Librarian"), the days to the next level, and the needs rows with their states. Pure functions over [`VoxVillager`]; no world access.

use super::types::{flag, Need, NeedState, Prof, VoxVillage, VoxVillager, LEVEL_NAMES};
use super::VoxConfig;

/// The bits of the villager metadata index 17 (`int` = prof | level << 8 | sleeping << 12 | angry << 13 | rank << 14 (2 bits) | bandit << 16 | fighting << 17).
pub const META_INDEX: u8 = 17;
/// Metadata index 18 (a byte): the villager's activity ([`super::types::act`]).
pub const META_ACTIVITY: u8 = 18;
/// Alpha 5 (A5-0): metadata index 19 (a byte): the villager's look, a hash of its uuid. The client picks `look % faces` of the face pool (A5-8), so a face is stable
/// and new face files only widen the pool. Always sent for a VOX villager.
pub const META_LOOK: u8 = 19;
/// AI-4: metadata index 20 (a byte): the villager's intent ([`super::types::intent`], bit 7 the arrival nod). Only a VOX villager has it; a client that does not
/// know the index ignores it.
pub const META_INTENT: u8 = 20;
/// VOX fisher: metadata index 21 (an int): the bobber of a fishing villager ([`super::fishing::pack`]: the stage, the stance, the hook's place). Only a VOX villager
/// has it; a client that does not know the index stores it and draws no bobber.
pub const META_HOOK: u8 = 21;
const SLEEPING: i32 = 1 << 12;
const ANGRY: i32 = 1 << 13;
const RANK_SHIFT: i32 = 14;
const BANDIT: i32 = 1 << 16;
const FIGHT: i32 = 1 << 17;
const CAST: i32 = 1 << 18;

/// The value of metadata index 17 without rank and bandit.
pub fn pack_meta(prof: Prof, level: i32, sleeping: bool, angry: bool) -> i32 {
    pack_meta_ex(prof, level, sleeping, angry, 0, false)
}

/// The value of metadata index 17 (`rank`: 0 none, 1 Legionary, 2 Optio, 3 Centurion).
pub fn pack_meta_ex(prof: Prof, level: i32, sleeping: bool, angry: bool, rank: u8, bandit: bool) -> i32 {
    pack_meta_full(prof, level, sleeping, angry, rank, bandit, false)
}

/// The same with the fight bit (a guard with an attack target: the clients draw the attacking arms).
pub fn pack_meta_full(prof: Prof, level: i32, sleeping: bool, angry: bool, rank: u8, bandit: bool, fighting: bool) -> i32 {
    i32::from(prof.id())
        | (level.clamp(1, 5) << 8)
        | if sleeping { SLEEPING } else { 0 }
        | if angry { ANGRY } else { 0 }
        | (i32::from(rank.min(3)) << RANK_SHIFT)
        | if bandit { BANDIT } else { 0 }
        | if fighting { FIGHT } else { 0 }
}

/// The value of metadata index 17 of a villager with overhaul state.
pub fn villager_meta(v: &VoxVillager) -> i32 {
    let rank = v.guard.as_ref().map_or(0, |g| g.rank);
    pack_meta_full(v.prof, v.level, v.flags & flag::SLEEPING_NOW != 0, v.flags & flag::ANGRY_NOW != 0, rank, v.bandit, v.flags & flag::FIGHTING_NOW != 0)
        | if v.flags & flag::CASTING_NOW != 0 { CAST } else { 0 }
}

/// The value of metadata index 19: a byte of the hash of the villager's uuid.
pub fn villager_look(uuid: (i64, i64)) -> i8 {
    (super::beats::uuid_hash(uuid) >> 24) as u8 as i8
}

/// The value of metadata index 18.
pub fn villager_activity(v: &VoxVillager) -> i8 {
    v.activity.min(super::types::act::MAX) as i8
}

/// The value of metadata index 20: the intent with the nod bit while the nod runs.
pub fn villager_intent(v: &VoxVillager) -> i8 {
    (v.intent.min(super::types::intent::MAX) | if v.nod > 0 { super::types::intent::NOD } else { 0 }) as i8
}

/// The value of metadata index 21.
pub fn villager_hook(v: &VoxVillager) -> i32 {
    v.hook
}

/// What metadata index 17 says, all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    pub prof: u8,
    pub level: u8,
    pub sleeping: bool,
    pub angry: bool,
    pub rank: u8,
    pub bandit: bool,
    /// A guard with an attack target (bit 17).
    pub fighting: bool,
    /// A master cleric casting its summon (bit 18).
    pub casting: bool,
}

pub fn unpack_meta_ex(v: i32) -> Meta {
    Meta { prof: (v & 0xFF) as u8, level: ((v >> 8) & 0xF) as u8, sleeping: v & SLEEPING != 0, angry: v & ANGRY != 0, rank: ((v >> RANK_SHIFT) & 3) as u8, bandit: v & BANDIT != 0, fighting: v & FIGHT != 0, casting: v & CAST != 0 }
}

/// What metadata index 17 says: the profession id, the level (1 to 5; 0 only when the byte was never set), sleeping, angry.
pub fn unpack_meta(v: i32) -> (u8, u8, bool, bool) {
    ((v & 0xFF) as u8, ((v >> 8) & 0xF) as u8, v & SLEEPING != 0, v & ANGRY != 0)
}

/// The title of a trader or villager row: "Journeyman Librarian"; the Consul, the nitwit and the unemployed have no level in their title.
pub fn title(prof: Prof, level: i32) -> String {
    match prof {
        Prof::Unemployed | Prof::Nitwit | Prof::Consul | Prof::Bandit => prof.name().to_string(),
        _ => format!("{} {}", LEVEL_NAMES[(level.clamp(1, 5) - 1) as usize], prof.name()),
    }
}

/// The good days a villager of `level` needs to reach the next one (`levels.days.N`), 0 at the top.
pub fn days_to_reach(cfg: &VoxConfig, next_level: i32) -> i32 {
    match next_level {
        2 => cfg.levels_days_2,
        3 => cfg.levels_days_3,
        4 => cfg.levels_days_4,
        5 => cfg.levels_days_5,
        _ => 0,
    }
}

/// The days the villager still needs for the next level at full speed (the progress is in good days), 0 at level 5.
pub fn days_next(cfg: &VoxConfig, v: &VoxVillager) -> u8 {
    if v.level >= 5 || v.level < 1 {
        return 0;
    }
    let left = days_to_reach(cfg, v.level + 1) as f32 - v.progress;
    left.ceil().clamp(1.0, 255.0) as u8
}

/// The days left before the villager loses a level, when it is on a bad streak (`levels.bad-days` in a row), else 0.
pub fn days_to_decay(cfg: &VoxConfig, v: &VoxVillager) -> u8 {
    if v.bad_days <= 0 || v.level <= 1 {
        return 0;
    }
    (cfg.levels_bad_days - v.bad_days).clamp(0, 255) as u8
}

/// Whether the need is one this villager can have at all (a nitwit has no role, an unemployed one no advanced role, only guards have morale and
/// outside access).
pub fn need_applies(prof: Prof, need: Need) -> bool {
    match need {
        Need::GuardMorale | Need::GuardOutside => prof == Prof::Guard,
        // (an unemployed villager shows its basic role need unmet: "needs a workstation")
        Need::RoleBasic => prof != Prof::Nitwit,
        Need::RoleAdvanced => !matches!(prof, Prof::Unemployed | Prof::Nitwit),
        _ => true,
    }
}

/// The rows of the needs panel before the hints: each need with its state from the last report (`need_bits`: bit n set means need n was met). An unmet
/// need of a villager one bad day from losing a level is a warning.
pub fn need_states(cfg: &VoxConfig, v: &VoxVillager) -> Vec<(Need, NeedState)> {
    let about_to_drop = v.level > 1 && v.bad_days >= cfg.levels_bad_days - 1;
    Need::ALL
        .iter()
        .map(|&n| {
            let state = if !need_applies(v.prof, n) {
                NeedState::NotApplicable
            } else if v.need_bits & (1 << n as u8) != 0 {
                NeedState::Met
            } else if about_to_drop {
                NeedState::Warn
            } else {
                NeedState::Unmet
            };
            (n, state)
        })
        .collect()
}

/// The need bits of a report: bit n set when need n is met (not-applicable needs count as met).
pub fn bits_of(states: &[(Need, NeedState)]) -> i32 {
    states.iter().filter(|(_, s)| matches!(s, NeedState::Met | NeedState::NotApplicable)).fold(0, |b, (n, _)| b | 1 << *n as u8)
}

/// Whether the villager slept, worked, met and ate in the day just over (the four flags of the AI).
pub fn day_flags(v: &VoxVillager) -> [bool; 4] {
    [v.flags & flag::SLEPT != 0, v.flags & flag::WORKED != 0, v.flags & flag::MET != 0, v.flags & flag::ATE != 0]
}

/// The ticks of an in-game day.
pub const DAY_TICKS: i64 = 24000;

/// The village-wide numbers of the Needs and VillageInfo messages (percent values are deltas: +26 means 26 % dearer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VillageStats {
    pub happiness: u8,
    pub population: i16,
    pub size_pct: i16,
    pub happy_pct: i16,
    pub mourn_pct: u8,
    pub mourn_days: u8,
    pub days_to_reroll: u8,
    /// The guards' average morale, -1 without guards.
    pub guard_morale: i8,
}

/// The village numbers for the UI (plan 1.6, 1.7, 1.11): `adults` is the count of adult villagers, `guard_morales` the morale of each guard, `now` the
/// world time in ticks (a mourning entry's `until` is a world time too).
pub fn village_stats(cfg: &VoxConfig, v: &VoxVillage, adults: i32, guard_morales: &[i32], now: i64) -> VillageStats {
    let h = v.happiness.clamp(0, 100);
    let size = (cfg.size_per_adult * f64::from((adults - cfg.size_free_adults).max(0))).min(cfg.size_cap);
    let price_happy = cfg.happy_price_base - cfg.happy_price_slope * f64::from(h) / 100.0;
    let live: Vec<i64> = v.mourning.iter().filter(|m| m.until > now).map(|m| m.until).collect();
    let mourn_pct = (super::happiness::mourning_factor(&v.mourning, now, cfg) * 100.0).round().clamp(0.0, 100.0) as u8;
    let mourn_days = live.iter().max().map_or(0, |u| ((u - now + DAY_TICKS - 1) / DAY_TICKS).clamp(1, 255)) as u8;
    let cycle = i64::from(cfg.economy_cycle_days.max(1));
    let day = now.max(0) / DAY_TICKS;
    let guard_morale = if guard_morales.is_empty() { -1 } else { (guard_morales.iter().sum::<i32>() / guard_morales.len() as i32).clamp(0, 100) as i8 };
    VillageStats {
        happiness: h as u8,
        population: adults.clamp(0, i32::from(i16::MAX)) as i16,
        size_pct: (size * 100.0).round() as i16,
        happy_pct: ((price_happy - 1.0) * 100.0).round() as i16,
        mourn_pct,
        mourn_days,
        days_to_reroll: (cycle - day % cycle) as u8,
        guard_morale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(prof: Prof, level: i32) -> VoxVillager {
        VoxVillager { prof, level, ..VoxVillager::fresh(1) }
    }

    #[test]
    fn the_metadata_round_trips() {
        for p in Prof::ALL {
            for level in 1..=5 {
                for (s, a) in [(false, false), (true, false), (false, true), (true, true)] {
                    let m = pack_meta(p, level, s, a);
                    assert_eq!(unpack_meta(m), (p.id(), level as u8, s, a));
                }
            }
        }
        assert_eq!(pack_meta(Prof::Librarian, 3, false, false), 5 | 3 << 8);
        assert_eq!(unpack_meta(0), (0, 0, false, false), "an unset index reads as nothing");
    }

    #[test]
    fn titles() {
        assert_eq!(title(Prof::Librarian, 3), "Journeyman Librarian");
        assert_eq!(title(Prof::Guard, 1), "Novice Guard");
        assert_eq!(title(Prof::Consul, 5), "Consul");
        assert_eq!(title(Prof::Farmer, 99), "Master Farmer");
    }

    #[test]
    fn days_to_the_next_level_and_to_decay() {
        let cfg = VoxConfig::default();
        let mut a = v(Prof::Farmer, 2);
        a.progress = 0.5;
        assert_eq!(days_next(&cfg, &a), 2, "3 days for level 3, half a day done");
        assert_eq!(days_next(&cfg, &v(Prof::Farmer, 5)), 0);
        assert_eq!(days_next(&cfg, &v(Prof::Farmer, 1)), 1);
        let mut b = v(Prof::Farmer, 3);
        assert_eq!(days_to_decay(&cfg, &b), 0);
        b.bad_days = 1;
        assert_eq!(days_to_decay(&cfg, &b), 2);
        b.level = 1;
        assert_eq!(days_to_decay(&cfg, &b), 0, "never below level 1");
    }

    #[test]
    fn need_rows_follow_the_bits_and_the_profession() {
        let cfg = VoxConfig::default();
        let mut a = v(Prof::Nitwit, 1);
        a.need_bits = 1 << Need::HomeBed as u8;
        let rows = need_states(&cfg, &a);
        assert_eq!(rows.len(), Need::ALL.len());
        let st = |n: Need| rows.iter().find(|r| r.0 == n).unwrap().1;
        assert_eq!((st(Need::HomeBed), st(Need::Food), st(Need::RoleBasic), st(Need::GuardMorale)), (NeedState::Met, NeedState::Unmet, NeedState::NotApplicable, NeedState::NotApplicable));
        let mut g = v(Prof::Guard, 3);
        g.bad_days = cfg.levels_bad_days - 1;
        assert_eq!(need_states(&cfg, &g).iter().find(|r| r.0 == Need::GuardMorale).unwrap().1, NeedState::Warn);
        // the bits of a report come back out
        let states = need_states(&cfg, &a);
        assert_eq!(bits_of(&states) & 1, 1);
    }

    #[test]
    fn village_numbers_for_the_ui() {
        use super::super::types::Mourning;
        let cfg = VoxConfig::default();
        let mut village = VoxVillage { happiness: 50, ..Default::default() };
        let quiet = village_stats(&cfg, &village, 8, &[], 0);
        assert_eq!((quiet.size_pct, quiet.mourn_pct, quiet.mourn_days, quiet.guard_morale), (0, 0, 0, -1));
        assert_eq!(quiet.happy_pct, -5, "1.10 - 0.30 x 0.5 = 0.95");
        assert_eq!(quiet.days_to_reroll, 2);
        // 20 adults: 10 over the free 10, +2 % each; 100 adults: capped
        assert_eq!(village_stats(&cfg, &village, 20, &[], 24000).size_pct, 20);
        assert_eq!(village_stats(&cfg, &village, 100, &[], 0).size_pct, 50);
        assert_eq!(village_stats(&cfg, &village, 20, &[], 24000).days_to_reroll, 1, "day 1 of the cycle 0..2");
        // two live entries stack, an old one counts for nothing
        village.mourning = vec![Mourning { until: 100_000, uuid_most: 0, uuid_least: 1, guard: false }, Mourning { until: 60_000, uuid_most: 0, uuid_least: 2, guard: false }, Mourning { until: 10, uuid_most: 0, uuid_least: 3, guard: false }];
        let m = village_stats(&cfg, &village, 12, &[40, 60, 51], 24_000);
        assert_eq!((m.mourn_pct, m.mourn_days, m.guard_morale), (60, 4, 50));
        village.happiness = 400;
        assert_eq!(village_stats(&cfg, &village, 0, &[], 0).happiness, 100);
    }

    #[test]
    fn an_empty_villager_does_not_panic() {
        let cfg = VoxConfig::default();
        let a = VoxVillager::fresh(0);
        assert_eq!(days_next(&cfg, &a), 1);
        assert_eq!(day_flags(&a), [false; 4]);
        let mut z = a.clone();
        z.level = 0;
        assert_eq!(days_next(&cfg, &z), 0);
    }
}
