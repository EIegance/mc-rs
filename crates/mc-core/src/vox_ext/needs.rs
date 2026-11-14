//! VOX needs scoring (plan 1.3 and 1.4, the user's round 2/3/10 and the balance review of round 14): pure functions from COUNTS to need reports.
//! The dawn job (WP-C) does the scans (room flood, decor, work area, walk graph) and the AI sets the runtime flags; this module judges them.
//!
//! Round 14 changes folded in: the six decor categories (lighting and window are one), a category in a shared room counts only with 1 item
//! per 4 beds; work-area counts are divided among the villagers that claim the same need (per-claimant: 6 / 15 bookshelves per librarian);
//! a runtime flag set on 1 of the last 2 days counts (the caller ORs the two days' flags).

use super::config::VoxConfig;
use super::types::{Need, NeedReport, NeedState, Prof};

/// The hint codes of the needs panel; the same numbers as `mc_net::vox_channel::hint` (mc-net depends on mc-core, so they are mirrored).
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

// ---------------------------------------------------------------------------------------------------------------------------------------
// home: space and decor
// ---------------------------------------------------------------------------------------------------------------------------------------

/// What the room flood from a bed head found (plan 1.3): cells with 3 passable blocks above the floor, cells with 2, the beds whose head lies
/// in the room, and whether the flood overflowed (more than `needs.home-flood-cap` cells) or met an uncovered cell (no roof within 8 blocks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoomScan {
    pub cells3: i32,
    pub cells2: i32,
    pub beds: i32,
    pub overflow: bool,
    pub uncovered: bool,
}

/// The space result of a room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    /// The bed is not in a room (the flood overflowed or reached an uncovered cell).
    NotARoom,
    /// Effective floor cells per bed (3-high cells + 0.5 x 2-high cells, over the beds in the room).
    Cells(f64),
}

/// Effective cells per bed; `NotARoom` for an overflowing or uncovered flood.
pub fn room_space(r: &RoomScan, cfg: &VoxConfig) -> Space {
    if r.overflow || r.uncovered || r.cells3 + r.cells2 > cfg.needs_home_flood_cap {
        return Space::NotARoom;
    }
    let eff = r.cells3 as f64 + cfg.needs_home_two_high_weight * r.cells2 as f64;
    Space::Cells(eff / r.beds.max(1) as f64)
}

/// The decor categories of a room (round 14: six; lighting and windows are one category). The counts are the items of each category in the
/// room, its walls and its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecorCounts {
    pub carpet: i32,
    pub flower_pot: i32,
    /// Paintings and item frames holding an item.
    pub picture: i32,
    /// A window (glass, pane) in a wall, or a light source in the room or its walls.
    pub window_or_light: i32,
    /// Stairs, slabs, fences, trapdoors, chests, crafting tables.
    pub furniture: i32,
    /// A jukebox or a note block.
    pub music: i32,
}

/// How many decor categories count: each once, however many blocks it has, and in a room shared by `beds` beds only with at least one item per
/// 4 beds (more adds nothing, so spam is not rewarded and a dormitory needs a few more items).
pub fn decor_categories(d: &DecorCounts, beds: i32) -> i32 {
    let need = ((beds.max(1) + 3) / 4).max(1);
    [d.carpet, d.flower_pot, d.picture, d.window_or_light, d.furniture, d.music].iter().filter(|&&n| n >= need).count() as i32
}

/// Whether a home is "well decorated" (toward happiness): `needs.home-decor-well` categories (4 of 6).
pub fn well_decorated(categories: i32, cfg: &VoxConfig) -> bool {
    categories >= cfg.needs_home_decor_well
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// role: the work area around the workstation
// ---------------------------------------------------------------------------------------------------------------------------------------

/// The counts of the work area of a workstation (plan 1.4; S = 11x5x11, L = 17x5x17, animals within 16 horizontally and +-4 vertically).
/// The countable resources are SHARED by every villager that claims the same need: [`role_check`] divides them by `claimants`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaCounts {
    pub farmland: i32,
    pub planted: i32,
    pub crop_kinds: i32,
    /// Water source blocks in L.
    pub water: i32,
    pub sheep: i32,
    pub sheep_colours: i32,
    pub chickens: i32,
    /// A chest holding gravel or flint in S (fletcher advanced).
    pub flint_chest: bool,
    pub bookshelves: i32,
    pub item_frames: i32,
    pub map_frames: i32,
    pub cauldron: bool,
    /// Nether wart on soul sand in L.
    pub nether_wart: i32,
    pub anvils: i32,
    pub furnaces: i32,
    /// Any chest in S (a mixed-use chest; alpha 2: no longer a smith's supply chest).
    pub chest: bool,
    pub animals: i32,
    pub animal_kinds: i32,
    pub cows_horses: i32,
    /// Guards: the village has an exit, the post is in the main walkable component, the guard is billeted in a barracks (alpha 2, replaces the armoury chest).
    pub village_exit: bool,
    pub post_in_main: bool,
    pub billeted: bool,
    /// The guard's morale (0..=100).
    pub guard_morale: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleTier {
    Basic,
    Advanced,
}

/// The result of a role check: whether it is met, and the first shortfall as `have` against `want` (a missing facility is 0 against 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleCheck {
    pub ok: bool,
    pub have: i32,
    pub want: i32,
}

/// Checks one tier of the role of `prof` against the work area, with the countable resources divided among `claimants` villagers that claim
/// the same need (at least 1). A profession without a role (the nitwit, the unemployed, the Consul) is always met.
pub fn role_check(prof: Prof, tier: RoleTier, a: &AreaCounts, claimants: i32, cfg: &VoxConfig) -> RoleCheck {
    let div = claimants.max(1);
    let adv = tier == RoleTier::Advanced;
    // the requirements in order: (have, want); the first shortfall is reported
    let mut reqs: Vec<(i32, i32)> = Vec::new();
    let flag = |b: bool| (b as i32, 1);
    match prof {
        Prof::Farmer => {
            reqs.push((a.farmland / div, if adv { cfg.role_farmer_farmland_adv } else { cfg.role_farmer_farmland }));
            reqs.push((a.planted / div, cfg.role_farmer_planted));
            if adv {
                reqs.push((a.crop_kinds, cfg.role_farmer_crop_kinds_adv));
                reqs.push(flag(a.chest));
            }
        }
        Prof::Fisherman => {
            reqs.push((a.water / div, if adv { cfg.role_fisherman_water_adv } else { cfg.role_fisherman_water }));
            if adv {
                reqs.push(flag(a.chest));
            }
        }
        Prof::Shepherd => {
            reqs.push((a.sheep / div, if adv { cfg.role_shepherd_sheep_adv } else { cfg.role_shepherd_sheep }));
            if adv {
                reqs.push((a.sheep_colours, cfg.role_shepherd_colours_adv));
            }
        }
        Prof::Fletcher => {
            reqs.push((a.chickens / div, if adv { cfg.role_fletcher_chickens_adv } else { cfg.role_fletcher_chickens }));
            if adv {
                reqs.push(flag(a.flint_chest));
            }
        }
        Prof::Librarian => {
            // the workstation is the enchanting table, so the advanced tier asks for the shelves and a chest (round 14)
            reqs.push((a.bookshelves / div, if adv { cfg.role_librarian_shelves_adv } else { cfg.role_librarian_shelves }));
            if adv {
                reqs.push(flag(a.chest));
            }
        }
        Prof::Cartographer => {
            if adv {
                reqs.push((a.map_frames / div, cfg.role_cartographer_frames_adv));
            } else {
                reqs.push((a.item_frames / div, cfg.role_cartographer_frames));
            }
        }
        Prof::Cleric => {
            reqs.push(flag(a.cauldron));
            if adv {
                reqs.push((a.nether_wart / div, cfg.role_cleric_wart_adv));
            }
        }
        Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith => {
            reqs.push((a.anvils / div, 1));
            reqs.push((a.furnaces / div, if adv { cfg.role_smith_furnaces_adv } else { 1 }));
            if adv {
                // alpha 2 (round 17): a water source for the quench (Q2 forge) replaces the supply chest
                reqs.push((a.water.min(1), 1));
            }
        }
        Prof::Butcher => {
            reqs.push((a.animals / div, if adv { cfg.role_butcher_animals_adv } else { cfg.role_butcher_animals }));
            if adv {
                reqs.push((a.animal_kinds, cfg.role_butcher_kinds_adv));
            }
        }
        Prof::Leatherworker => {
            reqs.push((a.cows_horses / div, if adv { cfg.role_leatherworker_animals_adv } else { cfg.role_leatherworker_animals }));
            if adv {
                reqs.push(flag(a.chest));
            }
        }
        Prof::Mason => {
            reqs.push((a.furnaces / div, if adv { cfg.role_mason_furnaces_adv } else { 1 }));
            if adv {
                reqs.push((a.water.min(1), 1));
            }
        }
        Prof::Guard => {
            reqs.push(flag(a.village_exit));
            reqs.push(flag(a.post_in_main));
            reqs.push((a.guard_morale, if adv { cfg.role_guard_morale_adv } else { cfg.role_guard_morale }));
            if adv {
                reqs.push(flag(a.billeted));
            }
        }
        Prof::Unemployed | Prof::Nitwit | Prof::Consul | Prof::Bandit => {}
    }
    match reqs.iter().find(|(have, want)| have < want) {
        Some(&(have, want)) => RoleCheck { ok: false, have, want },
        None => RoleCheck { ok: true, have: 0, want: 0 },
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the report of one villager
// ---------------------------------------------------------------------------------------------------------------------------------------

/// Everything the dawn job and the AI know about one villager (plan 1.3). The flags are the runtime flags OR-ed over the last two days.
#[derive(Clone, Copy, Debug, Default)]
pub struct NeedFacts {
    pub has_bed: bool,
    pub slept: bool,
    pub room: RoomScan,
    pub decor: DecorCounts,
    pub ate: bool,
    /// Reached the bell in gather time with `needs.social-villagers` others within `needs.social-radius`.
    pub met: bool,
    /// Other claimed beds within `needs.social-beds-radius`.
    pub beds_near: i32,
    /// The bed, the job site and the bell lie in one walkable component of enough cells.
    pub freedom_ok: bool,
    pub has_workstation: bool,
    /// Reached its workstation during work time on any day of the cycle.
    pub worked: bool,
    pub area: AreaCounts,
    /// Villagers claiming the same need around the same workstation (itself included).
    pub claimants: i32,
    /// A living parent, child or sibling in the village (bonus only).
    pub family: bool,
}

fn rep(need: Need, met: bool, hint_unmet: u8, have: i32, want: i32) -> NeedReport {
    if met {
        NeedReport { need, state: NeedState::Met, hint: hint::NONE, have: 0, want: 0 }
    } else {
        NeedReport { need, state: NeedState::Unmet, hint: hint_unmet, have: have.clamp(0, i16::MAX as i32) as i16, want: want.clamp(0, i16::MAX as i32) as i16 }
    }
}

fn na(need: Need) -> NeedReport {
    NeedReport { need, state: NeedState::NotApplicable, hint: hint::NONE, have: 0, want: 0 }
}

/// Every need a profession can have, in panel order (the guard has its own role needs; the Family bonus is always listed).
pub fn panel_needs(prof: Prof) -> Vec<Need> {
    let mut v = vec![Need::HomeBed, Need::HomeSpace, Need::HomeDecor, Need::Food, Need::Social, Need::Freedom];
    if prof == Prof::Guard {
        v.extend([Need::GuardOutside, Need::GuardMorale, Need::RoleAdvanced]);
    } else {
        v.extend([Need::RoleBasic, Need::RoleAdvanced]);
    }
    v.push(Need::Family);
    v
}

/// The needs required to reach AND keep `level` (plan 1.5, cumulative); the villager happiness gate of level 5 is not a need.
pub fn needs_for_level(prof: Prof, level: i32) -> Vec<Need> {
    if !super::prof::trades(prof) || level < 2 {
        return Vec::new();
    }
    let mut v = vec![Need::HomeBed, Need::HomeSpace, Need::Food];
    if prof == Prof::Guard {
        v.extend([Need::GuardOutside, Need::GuardMorale]);
    } else {
        v.push(Need::RoleBasic);
    }
    if level >= 3 {
        v.extend([Need::Social, Need::Freedom]);
    }
    if level >= 4 {
        v.extend([Need::HomeDecor, Need::RoleAdvanced]);
    }
    v
}

/// Scores one villager: one report per [`panel_needs`] row. A villager without trades (a nitwit, an unemployed one, the Consul) has no role rows
/// ([`NeedState::NotApplicable`]); the nitwit needs no role and so no work flag.
pub fn score(prof: Prof, f: &NeedFacts, cfg: &VoxConfig) -> Vec<NeedReport> {
    let roles = super::prof::trades(prof);
    panel_needs(prof)
        .into_iter()
        .map(|need| match need {
            Need::HomeBed => rep(need, f.has_bed && f.slept, hint::NO_BED, 0, 0),
            Need::HomeSpace => {
                if !f.has_bed {
                    return rep(need, false, hint::NO_BED, 0, 0);
                }
                match room_space(&f.room, cfg) {
                    Space::NotARoom => rep(need, false, hint::NOT_IN_ROOM, 0, 0),
                    Space::Cells(c) => rep(need, c >= cfg.needs_home_min_space, hint::HOME_TOO_SMALL, c.floor() as i32, cfg.needs_home_min_space as i32),
                }
            }
            Need::HomeDecor => {
                if !f.has_bed {
                    return rep(need, false, hint::NO_BED, 0, 0);
                }
                let cats = decor_categories(&f.decor, f.room.beds);
                rep(need, cats >= cfg.needs_home_decor_min, hint::NOT_ENOUGH_DECOR, cats, cfg.needs_home_decor_min)
            }
            Need::Food => rep(need, f.ate, hint::NO_FOOD, 0, 0),
            Need::Social => {
                if !f.met {
                    rep(need, false, hint::NOT_AT_BELL, 0, 0)
                } else {
                    rep(need, f.beds_near >= cfg.needs_social_beds, hint::FEW_BEDS, f.beds_near, cfg.needs_social_beds)
                }
            }
            Need::Freedom => rep(need, f.freedom_ok, hint::NO_WAY_OUT, 0, 0),
            Need::RoleBasic | Need::RoleAdvanced => {
                if !roles {
                    return na(need);
                }
                if !f.has_workstation {
                    return rep(need, false, hint::NO_WORKSTATION, 0, 0);
                }
                let tier = if need == Need::RoleBasic { RoleTier::Basic } else { RoleTier::Advanced };
                let c = role_check(prof, tier, &f.area, f.claimants, cfg);
                if !c.ok {
                    let h = if prof == Prof::Guard { hint::GUARD_MORALE_LOW } else { hint::WORK_AREA_TOO_SMALL };
                    return rep(need, false, h, c.have, c.want);
                }
                // the area is fine; it counts only when the villager actually went to work
                rep(need, f.worked, hint::COULD_NOT_REACH_WORKSTATION, 0, 0)
            }
            Need::GuardOutside => {
                if prof != Prof::Guard {
                    return na(need);
                }
                rep(need, f.area.village_exit && f.area.post_in_main, hint::NO_WAY_OUT, 0, 0)
            }
            Need::GuardMorale => {
                if prof != Prof::Guard {
                    return na(need);
                }
                rep(need, f.area.guard_morale >= cfg.role_guard_morale, hint::GUARD_MORALE_LOW, f.area.guard_morale, cfg.role_guard_morale)
            }
            Need::Family => rep(need, f.family, hint::NONE, 0, 0),
        })
        .collect()
}

/// Whether every need required at `level` is met in the reports (a not-applicable row counts as met).
pub fn needs_met(prof: Prof, level: i32, reports: &[NeedReport]) -> bool {
    needs_for_level(prof, level).iter().all(|n| reports.iter().any(|r| r.need == *n && matches!(r.state, NeedState::Met | NeedState::NotApplicable)))
}

/// Marks the unmet needs of the CURRENT level as warnings once the villager has a bad day behind it (the panel's "2 days left").
pub fn mark_warnings(prof: Prof, level: i32, bad_days: i32, reports: &mut [NeedReport]) {
    if bad_days < 1 {
        return;
    }
    let req = needs_for_level(prof, level);
    for r in reports.iter_mut() {
        if r.state == NeedState::Unmet && req.contains(&r.need) {
            r.state = NeedState::Warn;
        }
    }
}

/// The need bits of `VoxVillager::need_bits` (bit n: need n met).
pub fn need_bits(reports: &[NeedReport]) -> i32 {
    reports.iter().filter(|r| r.state == NeedState::Met).fold(0, |b, r| b | (1 << r.need as u8))
}

/// The share of the needs required for its next level (or its current one at level 5) a villager meets, 0..=1: the input of the happiness
/// average. A level-1 villager with no requirement for level 2 is not applicable: the caller leaves such villagers out of the average.
pub fn needs_share(prof: Prof, level: i32, reports: &[NeedReport]) -> Option<f64> {
    let target = if level >= 5 { 5 } else { level + 1 };
    let req = needs_for_level(prof, target);
    if req.is_empty() {
        return None;
    }
    let met = req.iter().filter(|n| reports.iter().any(|r| r.need == **n && matches!(r.state, NeedState::Met))).count();
    Some(met as f64 / req.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn room_space_score() {
        let c = cfg();
        let sp = |cells3, cells2, beds, overflow, uncovered| room_space(&RoomScan { cells3, cells2, beds, overflow, uncovered }, &c);
        assert_eq!(sp(12, 0, 1, false, false), Space::Cells(12.0));
        assert_eq!(sp(0, 24, 1, false, false), Space::Cells(12.0));
        assert_eq!(sp(12, 0, 2, false, false), Space::Cells(6.0));
        assert_eq!(sp(257, 0, 1, false, false), Space::NotARoom, "over the flood cap");
        assert_eq!(sp(10, 0, 1, true, false), Space::NotARoom);
        assert_eq!(sp(10, 0, 1, false, true), Space::NotARoom, "an uncovered cell: not in a room");
        assert_eq!(sp(12, 0, 0, false, false), Space::Cells(12.0), "no beds counted never divides by zero");
    }

    #[test]
    fn decor_counts_categories_once() {
        let carpets = DecorCounts { carpet: 50, ..Default::default() };
        assert_eq!(decor_categories(&carpets, 1), 1);
        let pair = DecorCounts { carpet: 1, flower_pot: 1, ..Default::default() };
        assert_eq!(decor_categories(&pair, 1), 2);
        let four = DecorCounts { carpet: 1, flower_pot: 1, picture: 1, window_or_light: 1, ..Default::default() };
        assert_eq!(decor_categories(&four, 1), 4);
        assert!(well_decorated(4, &cfg()) && !well_decorated(3, &cfg()));
        // a dormitory of 8 beds needs 2 items of a category before it counts
        assert_eq!(decor_categories(&four, 8), 0);
        let dorm = DecorCounts { carpet: 2, flower_pot: 2, picture: 1, ..Default::default() };
        assert_eq!(decor_categories(&dorm, 8), 2);
        assert_eq!(decor_categories(&dorm, 4), 3);
    }

    fn area_librarian(shelves: i32) -> AreaCounts {
        AreaCounts { bookshelves: shelves, ..Default::default() }
    }

    #[test]
    fn work_area_is_divided_among_claimants() {
        let c = cfg();
        assert_eq!(c.role_librarian_shelves, 6);
        assert!(role_check(Prof::Librarian, RoleTier::Basic, &area_librarian(6), 1, &c).ok);
        // 4 librarians around 20 shelves: 5 each, short of 6
        let r = role_check(Prof::Librarian, RoleTier::Basic, &area_librarian(20), 4, &c);
        assert_eq!((r.ok, r.have, r.want), (false, 5, 6));
        assert!(role_check(Prof::Librarian, RoleTier::Basic, &area_librarian(24), 4, &c).ok);
        // advanced: 15 per librarian and a chest
        let adv = |shelves, chest| role_check(Prof::Librarian, RoleTier::Advanced, &AreaCounts { bookshelves: shelves, chest, ..Default::default() }, 1, &c);
        assert!(adv(15, true).ok);
        assert_eq!((adv(15, false).ok, adv(15, false).want), (false, 1));
        assert!(!adv(14, true).ok);
    }

    #[test]
    fn roles_of_the_other_professions() {
        let c = cfg();
        let farm = AreaCounts { farmland: 24, planted: 16, ..Default::default() };
        assert!(role_check(Prof::Farmer, RoleTier::Basic, &farm, 1, &c).ok);
        assert!(!role_check(Prof::Farmer, RoleTier::Advanced, &farm, 1, &c).ok);
        let farm_adv = AreaCounts { farmland: 48, planted: 20, crop_kinds: 2, chest: true, ..Default::default() };
        assert!(role_check(Prof::Farmer, RoleTier::Advanced, &farm_adv, 1, &c).ok);
        let smith = AreaCounts { anvils: 1, furnaces: 1, ..Default::default() };
        assert!(role_check(Prof::Armorer, RoleTier::Basic, &smith, 1, &c).ok);
        assert!(!role_check(Prof::Armorer, RoleTier::Basic, &smith, 2, &c).ok, "one anvil does not serve two smiths");
        let smith_adv = AreaCounts { anvils: 1, furnaces: 3, water: 2, ..Default::default() };
        assert!(role_check(Prof::Toolsmith, RoleTier::Advanced, &smith_adv, 1, &c).ok);
        assert!(!role_check(Prof::Toolsmith, RoleTier::Advanced, &AreaCounts { water: 0, chest: true, ..smith_adv }, 1, &c).ok, "a chest no longer serves; the quench water does");
        let herd = AreaCounts { sheep: 8, sheep_colours: 3, ..Default::default() };
        assert!(role_check(Prof::Shepherd, RoleTier::Advanced, &herd, 1, &c).ok);
        assert!(!role_check(Prof::Shepherd, RoleTier::Advanced, &AreaCounts { sheep_colours: 2, ..herd }, 1, &c).ok);
        let guard = AreaCounts { village_exit: true, post_in_main: true, guard_morale: 30, ..Default::default() };
        assert!(role_check(Prof::Guard, RoleTier::Basic, &guard, 1, &c).ok);
        assert!(!role_check(Prof::Guard, RoleTier::Basic, &AreaCounts { guard_morale: 29, ..guard }, 1, &c).ok);
        assert!(!role_check(Prof::Guard, RoleTier::Advanced, &AreaCounts { guard_morale: 60, ..guard }, 1, &c).ok, "needs a billet");
        assert!(role_check(Prof::Guard, RoleTier::Advanced, &AreaCounts { guard_morale: 60, billeted: true, ..guard }, 1, &c).ok);
        assert!(role_check(Prof::Nitwit, RoleTier::Advanced, &AreaCounts::default(), 1, &c).ok);
        assert!(role_check(Prof::Mason, RoleTier::Basic, &smith, 1, &c).ok);
    }

    fn good_facts() -> NeedFacts {
        NeedFacts {
            has_bed: true,
            slept: true,
            room: RoomScan { cells3: 12, cells2: 0, beds: 1, ..Default::default() },
            decor: DecorCounts { carpet: 1, flower_pot: 1, ..Default::default() },
            ate: true,
            met: true,
            beds_near: 2,
            freedom_ok: true,
            has_workstation: true,
            worked: true,
            area: AreaCounts { bookshelves: 6, ..Default::default() },
            claimants: 1,
            family: false,
        }
    }

    fn state_of(reports: &[NeedReport], need: Need) -> NeedReport {
        *reports.iter().find(|r| r.need == need).expect("a row")
    }

    #[test]
    fn scoring_reads_the_facts_into_states_and_hints() {
        let c = cfg();
        let mut f = good_facts();
        let r = score(Prof::Librarian, &f, &c);
        assert!(r.iter().filter(|r| r.need != Need::RoleAdvanced && r.need != Need::Family).all(|r| r.state == NeedState::Met), "{r:?}");
        assert_eq!(state_of(&r, Need::RoleAdvanced).state, NeedState::Unmet);
        assert!(needs_met(Prof::Librarian, 3, &r) && !needs_met(Prof::Librarian, 4, &r));
        // a small room names the numbers
        f.room.cells3 = 9;
        let r = score(Prof::Librarian, &f, &c);
        let s = state_of(&r, Need::HomeSpace);
        assert_eq!((s.state, s.hint, s.have, s.want), (NeedState::Unmet, hint::HOME_TOO_SMALL, 9, 12));
        // carpets alone are one category
        f = good_facts();
        f.decor = DecorCounts { carpet: 50, ..Default::default() };
        let d = state_of(&score(Prof::Farmer, &f, &c), Need::HomeDecor);
        assert_eq!((d.state, d.hint, d.have, d.want), (NeedState::Unmet, hint::NOT_ENOUGH_DECOR, 1, 2));
        // a role that exists but was never visited
        f = good_facts();
        f.worked = false;
        let r = state_of(&score(Prof::Librarian, &f, &c), Need::RoleBasic);
        assert_eq!((r.state, r.hint), (NeedState::Unmet, hint::COULD_NOT_REACH_WORKSTATION));
        // no workstation
        f.has_workstation = false;
        assert_eq!(state_of(&score(Prof::Librarian, &f, &c), Need::RoleBasic).hint, hint::NO_WORKSTATION);
        // no bed: the home rows say so
        f = good_facts();
        f.has_bed = false;
        let r = score(Prof::Librarian, &f, &c);
        assert!([Need::HomeBed, Need::HomeSpace, Need::HomeDecor].iter().all(|n| state_of(&r, *n).hint == hint::NO_BED));
        // not enough beds nearby vs not at the bell
        f = good_facts();
        f.beds_near = 1;
        assert_eq!(state_of(&score(Prof::Farmer, &f, &c), Need::Social).hint, hint::FEW_BEDS);
        f.met = false;
        assert_eq!(state_of(&score(Prof::Farmer, &f, &c), Need::Social).hint, hint::NOT_AT_BELL);
    }

    #[test]
    fn a_trapped_villager_fails_freedom_and_a_guard_has_its_own_rows() {
        let c = cfg();
        let mut f = good_facts();
        f.freedom_ok = false;
        assert_eq!(state_of(&score(Prof::Farmer, &f, &c), Need::Freedom).hint, hint::NO_WAY_OUT);
        let g = score(Prof::Guard, &good_facts(), &c);
        assert!(g.iter().all(|r| r.need != Need::RoleBasic));
        let mut gf = good_facts();
        gf.area = AreaCounts { village_exit: false, post_in_main: true, guard_morale: 50, ..Default::default() };
        let r = score(Prof::Guard, &gf, &c);
        assert_eq!(state_of(&r, Need::GuardOutside).hint, hint::NO_WAY_OUT);
        assert_eq!(state_of(&r, Need::GuardMorale).state, NeedState::Met);
        assert!(!needs_met(Prof::Guard, 2, &r));
    }

    #[test]
    fn a_nitwit_has_no_role_rows_and_no_levels() {
        let c = cfg();
        let r = score(Prof::Nitwit, &good_facts(), &c);
        assert_eq!(state_of(&r, Need::RoleBasic).state, NeedState::NotApplicable);
        assert!(needs_for_level(Prof::Nitwit, 5).is_empty());
        assert!(needs_for_level(Prof::Farmer, 1).is_empty());
        assert_eq!(needs_share(Prof::Nitwit, 1, &r), None);
    }

    #[test]
    fn the_needs_grow_by_level() {
        let len = |l| needs_for_level(Prof::Farmer, l).len();
        assert_eq!([len(1), len(2), len(3), len(4), len(5)], [0, 4, 6, 8, 8]);
        assert!(needs_for_level(Prof::Farmer, 4).contains(&Need::RoleAdvanced));
        assert!(!needs_for_level(Prof::Farmer, 3).contains(&Need::HomeDecor));
    }

    #[test]
    fn warnings_mark_only_the_current_levels_unmet_needs() {
        let c = cfg();
        let mut f = good_facts();
        f.ate = false; // food: required at level 2
        f.decor = DecorCounts::default(); // decor: only required from level 4
        let mut r = score(Prof::Farmer, &f, &c);
        mark_warnings(Prof::Farmer, 3, 0, &mut r);
        assert_eq!(state_of(&r, Need::Food).state, NeedState::Unmet, "no bad day yet: no warning");
        mark_warnings(Prof::Farmer, 3, 1, &mut r);
        assert_eq!(state_of(&r, Need::Food).state, NeedState::Warn);
        assert_eq!(state_of(&r, Need::HomeDecor).state, NeedState::Unmet, "not required at level 3");
    }

    #[test]
    fn needs_share_and_bits() {
        let c = cfg();
        let r = score(Prof::Librarian, &good_facts(), &c);
        // next level 4 needs 8: the advanced role is missing
        let share = needs_share(Prof::Librarian, 3, &r).expect("a share");
        assert!((share - 7.0 / 8.0).abs() < 1e-9, "{share}");
        let bits = need_bits(&r);
        assert!(bits & (1 << Need::HomeBed as u8) != 0 && bits & (1 << Need::RoleAdvanced as u8) == 0);
    }
}
