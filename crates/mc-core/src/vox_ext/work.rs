//! VOX alpha 5 (A5-0, `docs/extensions/villagers/ALPHA5.md`, "a village that works"): the shared data types and pure rules the later slices build on. Nothing in here
//! touches a world: the stores' record, the guards' watch rotation, the gear sets and their wear, the moon week, the duty of the day, the essential roles and the
//! production they cost, trade XP, the meeting area's range. The slices that use them gate on `cfg.parts.work` (`vox-village-work`), `guards` and `levels`.

use super::config::VoxConfig;
use super::types::{Prof, VoxVillager};
use crate::item::ItemStack;

// ---- trade XP (A5-6) ------------------------------------------------------------------------------------------------------------------------------------

/// The XP a villager needs in total to reach `level` (1..=5; level 1 needs none).
pub fn level_xp(cfg: &VoxConfig, level: i32) -> i32 {
    match level {
        2 => cfg.levels_xp_2,
        3 => cfg.levels_xp_3,
        4 => cfg.levels_xp_4,
        l if l >= 5 => cfg.levels_xp_5,
        _ => 0,
    }
}

/// The XP one use of a trade of `tier` (1..=5, clamped) gives.
pub fn trade_xp(cfg: &VoxConfig, tier: i32) -> i32 {
    match tier.clamp(1, 5) {
        1 => cfg.levels_trade_xp_1,
        2 => cfg.levels_trade_xp_2,
        3 => cfg.levels_trade_xp_3,
        4 => cfg.levels_trade_xp_4,
        _ => cfg.levels_trade_xp_5,
    }
}

/// The XP a V3 villager (which has only `progress` in good days towards the next level) starts with: `thr(L) + progress / days(L + 1) x (thr(L + 1) - thr(L))`,
/// with the default thresholds and days (the record carries no config). Level 5 is at its threshold.
pub fn xp_from_progress(level: i32, progress: f32) -> i32 {
    let c = VoxConfig::default();
    let level = level.clamp(1, 5);
    if level >= 5 {
        return level_xp(&c, 5);
    }
    let (lo, hi) = (level_xp(&c, level), level_xp(&c, level + 1));
    let days = c.days_for_level(level + 1).max(1) as f32;
    lo + ((progress / days).clamp(0.0, 1.0) * (hi - lo) as f32) as i32
}

// ---- stores (A5-3) --------------------------------------------------------------------------------------------------------------------------------------

/// One workstation's villager-only store (`Stores` of `mcrs_villages.dat`): up to `stores.slots` stacks. Not a block entity: no chunk-format change, and nothing
/// lets a player open or take from it (they read it through the Stores message). `prof` is the profession's id as saved (kept verbatim if this build lacks it),
/// `fill` the composter's compost fill (farmers).
#[derive(Clone, Debug, Default)]
pub struct Store {
    pub prof: u8,
    pub items: Vec<ItemStack>,
    pub fill: u8,
}

fn max_stack(id: i32) -> i32 {
    crate::item::by_id(id).map_or(64, |p| p.max_stack_size.max(1))
}

impl Store {
    pub fn new(prof: u8) -> Self {
        Store { prof, ..Default::default() }
    }

    /// How many of `id`/`damage` the store holds.
    pub fn count(&self, id: i32, damage: i32) -> i32 {
        self.items.iter().filter(|s| s.id == id && s.metadata == damage).map(|s| s.size).sum()
    }

    /// Puts `stack` in, topping up stacks of the same item first and then taking a free slot while there are fewer than `slots`; returns how many did not fit.
    /// Tagged stacks and damaged tools (maximum stack 1) never merge.
    pub fn put(&mut self, slots: usize, stack: &ItemStack) -> i32 {
        let mut left = stack.size.max(0);
        if left == 0 {
            return 0;
        }
        let max = max_stack(stack.id);
        if stack.nbt.is_none() {
            for s in self.items.iter_mut().filter(|s| s.id == stack.id && s.metadata == stack.metadata && s.nbt.is_none() && s.size < max) {
                let add = (max - s.size).min(left);
                s.size += add;
                left -= add;
                if left == 0 {
                    return 0;
                }
            }
        }
        while left > 0 && self.items.len() < slots {
            let add = max.min(left);
            let mut n = stack.copy();
            n.size = add;
            self.items.push(n);
            left -= add;
        }
        left
    }

    /// Takes up to `n` of `id`/`damage` (the last stacks first); returns how many came out.
    pub fn take(&mut self, id: i32, damage: i32, n: i32) -> i32 {
        let mut want = n.max(0);
        let mut got = 0;
        for s in self.items.iter_mut().rev().filter(|s| s.id == id && s.metadata == damage) {
            let t = s.size.min(want);
            s.size -= t;
            want -= t;
            got += t;
            if want == 0 {
                break;
            }
        }
        self.items.retain(|s| s.size > 0);
        got
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ---- the moon week (A5-1, A5-4) -------------------------------------------------------------------------------------------------------------------------

/// The moon phase of the night that follows day `day` (0 the full moon .. 4 the new moon, 1.6.4's `getMoonPhase`: `(time / 24000) % 8`).
pub fn moon_phase(day: i64) -> u8 {
    day.rem_euclid(8) as u8
}

/// What kind of day it is (ALPHA5 user answers: a rest day at the new moon, a doubled watch at the full moon).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayKind {
    Ordinary,
    /// The new moon: work ends at `moon.rest-work-end`, the gathering is long, the children play all afternoon.
    Rest,
    /// The full moon: every guard with morale is on duty at night, the villagers go home `moon.full-early-home` early, the guards sleep to `moon.full-sleep-until`.
    FullMoon,
}

pub fn day_kind(cfg: &VoxConfig, day: i64) -> DayKind {
    match moon_phase(day) {
        0 if cfg.moon_full_watch => DayKind::FullMoon,
        4 if cfg.moon_rest_day => DayKind::Rest,
        _ => DayKind::Ordinary,
    }
}

// ---- the guards' watches (A5-1) -------------------------------------------------------------------------------------------------------------------------

/// How many of `guards` are on duty: `duty.day-watch-share` percent by day, `duty.night-watch-share` at night, `duty.full-moon-share` on a full-moon night
/// (rounded up, at least one while the share is above 0). A village below `duty.min-guards-for-rota` has no rota: every guard is on duty, as before. At night there
/// are never fewer than by day (the config rule `day <= night <= full moon` guarantees it).
pub fn watch_count(cfg: &VoxConfig, guards: usize, night: bool, kind: DayKind) -> usize {
    if guards < cfg.duty_min_guards_for_rota as usize {
        return guards;
    }
    let share = match (night, kind) {
        (true, DayKind::FullMoon) => cfg.duty_full_moon_share,
        (true, _) => cfg.duty_night_watch_share,
        (false, _) => cfg.duty_day_watch_share,
    };
    if share <= 0 {
        return 0;
    }
    (guards * share as usize).div_ceil(100).clamp(1, guards)
}

/// Whether guard `idx` of the village is on watch today: the guards are ordered by `mix(uuid hash, day)`, so a different third (or two thirds) stands watch each day,
/// and the first `watch_count` of that order are on duty. `uuid_hashes` are all the village's guards (`beats::uuid_hash` of their uuids). The night watch always
/// holds the day watch's guards of the same day (one order for both).
pub fn on_watch(cfg: &VoxConfig, uuid_hashes: &[u64], idx: usize, day: i64, night: bool, kind: DayKind) -> bool {
    on_watch_n(uuid_hashes, idx, day, watch_count(cfg, uuid_hashes.len(), night, kind))
}

/// [`on_watch`] with the number of guards on duty given (the guard shifts rank their day watch alone).
pub fn on_watch_n(uuid_hashes: &[u64], idx: usize, day: i64, n: usize) -> bool {
    let Some(&mine) = uuid_hashes.get(idx) else { return false };
    let key = |h: u64| super::beats::mix(h, (day as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let my = (key(mine), idx);
    uuid_hashes.iter().enumerate().filter(|(i, h)| (key(**h), *i) < my).count() < n
}

// ---- gear sets with durability (A5-1, A5-3) -------------------------------------------------------------------------------------------------------------------

/// The five places a guard's gear goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GearSlot {
    Helmet,
    Chest,
    Legs,
    Boots,
    Weapon,
}

impl GearSlot {
    pub const ALL: [GearSlot; 5] = [GearSlot::Helmet, GearSlot::Chest, GearSlot::Legs, GearSlot::Boots, GearSlot::Weapon];
}

/// One piece of a set: its slot, its tier (0 leather / stone .. as `types::tier`) and its wear in points of `gear.durability`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GearPiece {
    pub slot: GearSlot,
    pub tier: i32,
    pub wear: i32,
}

impl GearPiece {
    pub fn new(slot: GearSlot, tier: i32) -> Self {
        GearPiece { slot, tier, wear: 0 }
    }

    /// The condition in percent (100 new, 0 worn out).
    pub fn condition_pct(&self, cfg: &VoxConfig) -> i32 {
        let full = cfg.gear_durability.max(1);
        ((full - self.wear.clamp(0, full)) * 100) / full
    }

    pub fn is_worn_out(&self, cfg: &VoxConfig) -> bool {
        self.wear >= cfg.gear_durability
    }

    /// The piece goes back to a smith for repair (`gear.repair-below`).
    pub fn needs_repair(&self, cfg: &VoxConfig) -> bool {
        self.condition_pct(cfg) < cfg.gear_repair_below
    }

    pub fn wear_by(&mut self, cfg: &VoxConfig, points: i32) {
        self.wear = (self.wear + points.max(0)).min(cfg.gear_durability);
    }

    /// A smith's day of repair (`gear.repair-per-day` points).
    pub fn repair_day(&mut self, cfg: &VoxConfig) {
        self.wear = (self.wear - cfg.gear_repair_per_day).max(0);
    }

    /// The vanilla `Damage` of the real item for a piece of `max_damage` durability (0 for an item that cannot be damaged).
    pub fn item_damage(&self, cfg: &VoxConfig, max_damage: i32) -> i32 {
        (i64::from(self.wear.clamp(0, cfg.gear_durability)) * i64::from(max_damage) / i64::from(cfg.gear_durability.max(1))) as i32
    }
}

/// A guard's gear: at most one piece per slot (what its post store hands out and what it wears while on duty).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GearSet {
    pub pieces: [Option<GearPiece>; 5],
}

impl GearSet {
    pub fn get(&self, slot: GearSlot) -> Option<&GearPiece> {
        self.pieces[slot as usize].as_ref()
    }

    pub fn set(&mut self, p: GearPiece) {
        self.pieces[p.slot as usize] = Some(p);
    }

    pub fn len(&self) -> usize {
        self.pieces.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The slots that are empty (what a smith makes next) and the pieces that need repair, in slot order.
    pub fn missing(&self) -> Vec<GearSlot> {
        GearSlot::ALL.into_iter().filter(|s| self.get(*s).is_none()).collect()
    }

    pub fn worn(&self, cfg: &VoxConfig) -> Vec<GearSlot> {
        GearSlot::ALL.into_iter().filter(|s| self.get(*s).is_some_and(|p| p.needs_repair(cfg))).collect()
    }

    /// A night on duty (and every hit) wears each piece.
    pub fn wear_all(&mut self, cfg: &VoxConfig, points: i32) {
        for p in self.pieces.iter_mut().flatten() {
            p.wear_by(cfg, points);
        }
    }
}

// ---- the duty of the day (A5-3, A5-4) -------------------------------------------------------------------------------------------------------------------

/// What a villager does inside the work phase today, a hash of (uuid, day): the ALPHA5 / village-life review's duties. Never saved; the `WORKED` flag is never
/// withheld for it and a duty never creates a need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayDuty {
    /// Plain work at the job site.
    None,
    /// Carry what the store holds to its receiver (food to the stalls, gear to a post); a porter does the same for others.
    Delivery,
    /// The farmer carries feed to a pen.
    FeedRun,
    /// A shepherd or leatherworker fits one villager.
    Fitting,
    /// The toolsmith's round to one worker.
    ToolRound,
    /// The mason walks the walls.
    WallWalk,
    /// The Consul's round of villagers with unmet needs.
    Rounds,
    /// The librarian reads to the children at the gathering.
    Reading,
    /// A child follows a worker to learn its trade.
    Shadow,
}

/// The duty of the day of a villager of profession `prof` (`child`: a baby villager; `uh` the `beats::uuid_hash`).
pub fn duty_of_day(prof: Prof, child: bool, uh: u64, day: i64) -> DayDuty {
    let h = super::beats::mix(uh, (day as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    let odd = h & 1 == 1;
    if child {
        // (a child follows a worker on about every second day; the others it plays)
        return if odd { DayDuty::Shadow } else { DayDuty::None };
    }
    match prof {
        Prof::Farmer => {
            if odd {
                DayDuty::FeedRun
            } else {
                DayDuty::Delivery
            }
        }
        Prof::Fisherman | Prof::Butcher | Prof::Armorer | Prof::Weaponsmith | Prof::Fletcher => DayDuty::Delivery,
        Prof::Shepherd | Prof::Leatherworker => {
            if odd {
                DayDuty::Fitting
            } else {
                DayDuty::Delivery
            }
        }
        Prof::Toolsmith => DayDuty::ToolRound,
        Prof::Mason => DayDuty::WallWalk,
        Prof::Librarian => DayDuty::Reading,
        Prof::Consul => DayDuty::Rounds,
        // a porter carries the deliveries of others
        Prof::Unemployed => DayDuty::Delivery,
        _ => DayDuty::None,
    }
}

/// An unemployed villager is a porter; a nitwit never is (it has its own profession and its leisure).
pub fn is_porter(prof: Prof) -> bool {
    prof == Prof::Unemployed
}

/// A Master (level 5) acts as an elder: a shorter day (`elder.work-end`) and a seat at the gathering. There is no ageing.
pub fn is_elder(v: &VoxVillager) -> bool {
    is_elder_at(v.prof, v.level)
}

/// [`is_elder`] for a profession and level.
pub fn is_elder_at(prof: Prof, level: i32) -> bool {
    level >= 5 && !matches!(prof, Prof::Unemployed | Prof::Nitwit | Prof::Bandit)
}

/// The age a baby villager starts at (negative ticks until it grows up): `growth.baby-ticks`, longer than most mobs' 24000.
pub fn baby_growth_age(cfg: &VoxConfig) -> i32 {
    -cfg.growth_baby_ticks
}

// ---- essential roles (A5-3, A5-4, A5-5) -----------------------------------------------------------------------------------------------------------------

/// A link a village can lack, by importance: the food chain (an unfed village) costs the most, no guards some, no mason next to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Food,
    Guards,
    Mason,
    /// Any other profession missing.
    Other,
}

/// The link a profession stands for when the village has none of it (`Other` for the rest).
pub fn link_of(prof: Prof) -> Link {
    match prof {
        Prof::Farmer | Prof::Butcher | Prof::Fisherman => Link::Food,
        Prof::Guard => Link::Guards,
        Prof::Mason => Link::Mason,
        _ => Link::Other,
    }
}

/// Percent of production the village loses while `link` is missing.
pub fn link_loss_pct(cfg: &VoxConfig, link: Link) -> i32 {
    match link {
        Link::Food => cfg.essentials_food_loss,
        Link::Guards => cfg.essentials_guard_loss,
        Link::Mason => cfg.essentials_mason_loss,
        Link::Other => cfg.essentials_other_loss,
    }
}

/// The production a village loses for all its `missing` links together, capped at `essentials.max-loss` (0..=100).
pub fn production_loss_pct(cfg: &VoxConfig, missing: &[Link]) -> i32 {
    missing.iter().map(|l| link_loss_pct(cfg, *l)).sum::<i32>().clamp(0, cfg.essentials_max_loss)
}

/// A work output of `base` units scaled by the loss (`pct` percent lost), rounded down.
pub fn after_loss(base: i32, pct: i32) -> i32 {
    base.max(0) * (100 - pct.clamp(0, 100)) / 100
}

// ---- the meeting area and its groups (A5-4) -------------------------------------------------------------------------------------------------------------

/// Whether `cell` is inside the range the meeting area is flooded in around the heart block: within `plaza.radius` horizontally and `plaza.vertical` up or down.
/// (Being open walkable ground is the flood's test, A5-4.)
pub fn in_plaza_range(cfg: &VoxConfig, heart: (i32, i32, i32), cell: (i32, i32, i32)) -> bool {
    in_plaza_radius(cfg, cfg.plaza_radius, heart, cell)
}

/// [`in_plaza_range`] with the radius of one village's area (VOX-LIFE-2: the area grows with the crowd, see `plaza_scale`).
pub fn in_plaza_radius(cfg: &VoxConfig, radius: i32, heart: (i32, i32, i32), cell: (i32, i32, i32)) -> bool {
    let (dx, dz) = (i64::from(cell.0 - heart.0), i64::from(cell.2 - heart.2));
    let r = i64::from(radius);
    dx * dx + dz * dz <= r * r && (cell.1 - heart.1).abs() <= cfg.plaza_vertical
}

/// How many blocks round the bell nobody stands in the meeting area (VOX-LIFE-2): 2 in an area of the settings' radius (alpha 5), growing with a crowd's wider area,
/// so the crowd keeps a clear ring round the bell (3 to 6 blocks, a third of the radius).
pub fn plaza_keep_out(cfg: &VoxConfig, radius: i32) -> i32 {
    if radius <= cfg.plaza_radius {
        2
    } else {
        (radius / 3).clamp(3, 6)
    }
}

/// Open cells a gatherer gets in the meeting area (a group of 3 on a spot with 3 blocks of air round it is about 10 cells; the houses take the rest of the disc).
pub const CELLS_PER_GATHERER: f64 = 12.0;

/// The size of a village's meeting area for `gatherers` adults (VOX-LIFE-2, playtest 0717 item 18): `(radius, max cells, max spots, spot spacing)`. The settings are the
/// minimum (what a small village gets: unchanged); a crowd gets about [`CELLS_PER_GATHERER`] cells each (the village's houses take a good part of the disc), so the
/// radius grows with the square root of the count, up to 32; the cell cap follows the disc, the spot cap is two spots a group, and a crowd of more than 24 keeps its
/// groups 4 blocks apart.
pub fn plaza_scale(cfg: &VoxConfig, gatherers: usize) -> (i32, i32, i32, i32) {
    let need = (gatherers as f64 * CELLS_PER_GATHERER / std::f64::consts::PI).sqrt().ceil() as i32;
    let radius = cfg.plaza_radius.max(need).min(32);
    let disc = (f64::from(radius) * f64::from(radius) * std::f64::consts::PI) as i32;
    let groups = (gatherers / cfg.plaza_group_size.max(1) as usize).max(1) as i32;
    let cells = cfg.plaza_max_cells.max(disc).min(4096);
    let spots = cfg.plaza_max_spots.max(groups * 2).min(160);
    let gap = if gatherers > 24 { cfg.plaza_spot_spacing.max(4) } else { cfg.plaza_spot_spacing };
    (radius, cells, spots, gap)
}

/// The group of a gatherer today: `hash(uuid, day) % max(1, gatherers / plaza.group-size)`. No Random draw.
pub fn gather_group(cfg: &VoxConfig, uh: u64, day: i64, gatherers: usize) -> usize {
    let groups = (gatherers / cfg.plaza_group_size.max(1) as usize).max(1);
    (super::beats::mix(uh, (day as u64).wrapping_mul(0xA24B_AED4_963E_E407)) % groups as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn vox_a5_xp_thresholds_and_the_v3_progress_conversion() {
        let c = cfg();
        assert_eq!((level_xp(&c, 1), level_xp(&c, 2), level_xp(&c, 5)), (0, 10, 250));
        assert_eq!((trade_xp(&c, 1), trade_xp(&c, 5), trade_xp(&c, 99)), (2, 20, 20));
        // a V3 villager at level 2 with 1 of 2 good days towards level 3: halfway between 10 and 70
        assert_eq!(xp_from_progress(2, 1.0), 10 + 30);
        assert_eq!((xp_from_progress(1, 0.0), xp_from_progress(1, 99.0)), (0, 10));
        assert_eq!(xp_from_progress(5, 3.0), 250);
        assert_eq!(xp_from_progress(9, f32::NAN), 250, "an out of range level is a Master");
    }

    #[test]
    fn vox_a5_a_store_stacks_limits_slots_and_loses_nothing_it_returns() {
        let mut s = Store::new(1);
        // wheat (296) stacks to 64: 100 into 2 slots, the rest of 200 does not fit in 2 slots
        assert_eq!(s.put(2, &ItemStack::new(296, 100, 0)), 0);
        assert_eq!((s.items.len(), s.count(296, 0)), (2, 100));
        assert_eq!(s.put(2, &ItemStack::new(296, 100, 0)), 100 - 28, "128 fit in all, 100 + 28");
        assert_eq!(s.count(296, 0), 128);
        // a different item finds no slot
        assert_eq!(s.put(2, &ItemStack::new(297, 5, 0)), 5);
        // take across stacks, the empty ones go
        assert_eq!(s.take(296, 0, 70), 70);
        assert_eq!((s.count(296, 0), s.items.len()), (58, 1));
        assert_eq!(s.take(296, 0, 999), 58);
        assert!(s.is_empty());
        assert_eq!(s.take(296, 0, 1), 0, "an empty store gives nothing and does not panic");
        assert_eq!(s.put(0, &ItemStack::new(296, 1, 0)), 1, "no slots");
        assert_eq!(s.put(9, &ItemStack::new(296, 0, 0)), 0);
        // damaged tools do not merge (maximum stack 1): a sword (267) per slot
        let mut t = Store::new(9);
        assert_eq!(t.put(9, &ItemStack::new(267, 1, 10)), 0);
        assert_eq!(t.put(9, &ItemStack::new(267, 1, 10)), 0);
        assert_eq!(t.items.len(), 2);
        assert_eq!((t.count(267, 10), t.count(267, 0)), (2, 0));
        // an unregistered item id does not panic
        assert_eq!(Store::new(0).put(9, &ItemStack::new(31000, 3, 0)), 0);
    }

    #[test]
    fn vox_a5_the_moon_week_has_a_rest_day_and_a_watch_night() {
        let c = cfg();
        assert_eq!((moon_phase(0), moon_phase(8), moon_phase(-1), moon_phase(-8)), (0, 0, 7, 0));
        let kinds: Vec<DayKind> = (0..8).map(|d| day_kind(&c, d)).collect();
        assert_eq!(kinds.iter().filter(|k| **k == DayKind::Rest).count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == DayKind::FullMoon).count(), 1);
        assert_eq!((kinds[0], kinds[4]), (DayKind::FullMoon, DayKind::Rest));
        let off = VoxConfig { moon_rest_day: false, moon_full_watch: false, ..cfg() };
        assert!((0..16).all(|d| day_kind(&off, d) == DayKind::Ordinary));
    }

    #[test]
    fn vox_a5_more_guards_are_on_watch_at_night_than_by_day() {
        let c = cfg();
        for guards in 0..=40usize {
            let (d, n, f) = (watch_count(&c, guards, false, DayKind::Ordinary), watch_count(&c, guards, true, DayKind::Ordinary), watch_count(&c, guards, true, DayKind::FullMoon));
            assert!(d <= n && n <= f && f <= guards, "{guards}: {d} {n} {f}");
            if guards >= 3 {
                assert!(d >= 1, "a village with a rota always has a day watch ({guards})");
                assert!(n > d || guards == 3 && n >= d, "{guards}: {d} {n}");
            }
        }
        // the whole village is on duty on a full-moon night, and below the rota minimum always
        assert_eq!(watch_count(&c, 9, true, DayKind::FullMoon), 9);
        assert_eq!((watch_count(&c, 2, false, DayKind::Ordinary), watch_count(&c, 0, true, DayKind::Ordinary)), (2, 0));
        assert_eq!((watch_count(&c, 9, false, DayKind::Ordinary), watch_count(&c, 9, true, DayKind::Ordinary)), (3, 7));
    }

    #[test]
    fn vox_a5_the_rota_rotates_and_the_night_watch_holds_the_day_watch() {
        let c = cfg();
        let hashes: Vec<u64> = (0..9u64).map(|i| super::super::beats::uuid_hash((i as i64 * 7919, i as i64 * 104729 + 3))).collect();
        let mut seen_on_day = vec![0; hashes.len()];
        for day in 0..30i64 {
            let day_on: Vec<usize> = (0..hashes.len()).filter(|i| on_watch(&c, &hashes, *i, day, false, DayKind::Ordinary)).collect();
            let night_on: Vec<usize> = (0..hashes.len()).filter(|i| on_watch(&c, &hashes, *i, day, true, DayKind::Ordinary)).collect();
            assert_eq!((day_on.len(), night_on.len()), (3, 7), "day {day}");
            assert!(day_on.iter().all(|i| night_on.contains(i)), "the night watch holds the day watch on day {day}");
            for i in day_on {
                seen_on_day[i] += 1;
            }
        }
        // 30 days x 3 of 9: everybody stands the day watch now and then (it rotates)
        assert!(seen_on_day.iter().all(|n| *n > 0), "{seen_on_day:?}");
        // an out-of-range guard is not on watch; a lone guard (no rota) always is
        assert!(!on_watch(&c, &hashes, 99, 1, true, DayKind::Ordinary));
        assert!(on_watch(&c, &hashes[..1], 0, 5, false, DayKind::Ordinary));
        assert!(!on_watch(&c, &[], 0, 5, false, DayKind::Ordinary));
    }

    #[test]
    fn vox_a5_gear_wears_goes_back_for_repair_and_a_set_knows_what_it_lacks() {
        let c = cfg();
        let mut p = GearPiece::new(GearSlot::Chest, 2);
        assert_eq!((p.condition_pct(&c), p.needs_repair(&c), p.is_worn_out(&c)), (100, false, false));
        for _ in 0..13 {
            p.wear_by(&c, c.gear_wear_night);
        }
        // 13 nights x 6 of 100: 78 worn, 22 % left, below 30 %
        assert_eq!((p.wear, p.condition_pct(&c), p.needs_repair(&c)), (78, 22, true));
        p.repair_day(&c);
        assert_eq!((p.wear, p.needs_repair(&c)), (38, false));
        p.wear_by(&c, 10_000);
        assert!(p.is_worn_out(&c) && p.condition_pct(&c) == 0, "wear stops at worn out");
        p.repair_day(&c);
        p.repair_day(&c);
        p.repair_day(&c);
        assert_eq!(p.wear, 0, "repair never goes below new");
        // the real item's Damage follows the wear (a 240-durability iron chestplate at 50 wear of 100)
        p.wear = 50;
        assert_eq!(p.item_damage(&c, 240), 120);
        assert_eq!(p.item_damage(&c, 0), 0);
        let mut set = GearSet::default();
        assert!(set.is_empty());
        assert_eq!(set.missing().len(), 5);
        set.set(GearPiece::new(GearSlot::Helmet, 1));
        set.set(GearPiece { slot: GearSlot::Weapon, tier: 2, wear: 80 });
        assert_eq!((set.len(), set.missing().len()), (2, 3));
        assert_eq!(set.worn(&c), vec![GearSlot::Weapon]);
        set.wear_all(&c, 5);
        assert_eq!((set.get(GearSlot::Helmet).unwrap().wear, set.get(GearSlot::Weapon).unwrap().wear), (5, 85));
    }

    #[test]
    fn vox_a5_porters_are_unemployed_never_nitwits_and_masters_are_elders() {
        assert!(is_porter(Prof::Unemployed) && !is_porter(Prof::Nitwit) && !is_porter(Prof::Farmer));
        let mut v = VoxVillager { prof: Prof::Librarian, level: 5, ..VoxVillager::fresh(1) };
        assert!(is_elder(&v));
        v.level = 4;
        assert!(!is_elder(&v));
        v.prof = Prof::Nitwit;
        v.level = 5;
        assert!(!is_elder(&v), "a nitwit is no Master");
        // babies grow up slower than most mobs' 24000 ticks
        assert!(-baby_growth_age(&cfg()) > 24000);
    }

    #[test]
    fn vox_a5_every_role_has_a_duty_of_the_day_and_children_shadow_workers() {
        let uh = super::super::beats::uuid_hash((11, 22));
        for p in Prof::ALL {
            for day in 0..16 {
                // never a panic; a child always shadows
                let _ = duty_of_day(p, false, uh, day);
                assert!(matches!(duty_of_day(p, true, uh, day), DayDuty::Shadow | DayDuty::None));
            }
        }
        // the farmer alternates between a delivery and a feed run by the hash of the day
        let farm: std::collections::BTreeSet<_> = (0..64).map(|d| format!("{:?}", duty_of_day(Prof::Farmer, false, uh, d))).collect();
        assert_eq!(farm.len(), 2);
        assert_eq!(duty_of_day(Prof::Unemployed, false, uh, 3), DayDuty::Delivery);
        assert_eq!(duty_of_day(Prof::Nitwit, false, uh, 3), DayDuty::None);
        assert_eq!(duty_of_day(Prof::Consul, false, uh, 3), DayDuty::Rounds);
    }

    #[test]
    fn vox_a5_essential_roles_cost_in_proportion_to_their_importance() {
        let c = cfg();
        let (food, guards, mason, other) = (link_loss_pct(&c, Link::Food), link_loss_pct(&c, Link::Guards), link_loss_pct(&c, Link::Mason), link_loss_pct(&c, Link::Other));
        assert!(food > guards && guards > other && other > mason, "{food} {guards} {other} {mason}");
        assert_eq!((link_of(Prof::Farmer), link_of(Prof::Butcher), link_of(Prof::Fisherman), link_of(Prof::Guard), link_of(Prof::Mason), link_of(Prof::Cleric)), (Link::Food, Link::Food, Link::Food, Link::Guards, Link::Mason, Link::Other));
        assert_eq!(production_loss_pct(&c, &[]), 0);
        assert_eq!(production_loss_pct(&c, &[Link::Mason]), mason);
        assert_eq!(production_loss_pct(&c, &[Link::Food, Link::Guards]), food + guards);
        assert_eq!(production_loss_pct(&c, &[Link::Food; 9]), c.essentials_max_loss, "all together are capped");
        assert_eq!((after_loss(10, 40), after_loss(10, 0), after_loss(10, 100), after_loss(-3, 10), after_loss(10, 250)), (6, 10, 0, 0, 0));
    }

    #[test]
    fn vox_a5_the_meeting_area_is_open_ground_within_ten_blocks_of_the_heart() {
        let c = cfg();
        let heart = (100, 64, 100);
        assert!(in_plaza_range(&c, heart, (110, 64, 100)) && in_plaza_range(&c, heart, (107, 66, 107)));
        assert!(!in_plaza_range(&c, heart, (111, 64, 100)) && !in_plaza_range(&c, heart, (108, 64, 108)), "outside the radius");
        assert!(!in_plaza_range(&c, heart, (100, 67, 100)) && in_plaza_range(&c, heart, (100, 62, 100)), "y +-2 only");
        // groups: 0 gatherers and 1 give group 0, 30 gatherers spread over 10 groups
        assert_eq!((gather_group(&c, 5, 3, 0), gather_group(&c, 5, 3, 1)), (0, 0));
        let g: std::collections::BTreeSet<usize> = (0..300u64).map(|i| gather_group(&c, super::super::beats::uuid_hash((i as i64, 7)), 3, 30)).collect();
        assert_eq!(g.len(), 10);
        assert_eq!(gather_group(&c, 5, 3, 30), gather_group(&c, 5, 3, 30), "stable");
    }
}
