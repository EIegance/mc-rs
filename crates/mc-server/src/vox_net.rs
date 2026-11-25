//! The server's side of `MCRS|Vox` (see `mc_net::vox_channel`; the Balanced Villager Overhaul, `docs/extensions/villagers/PLAN.md` 2.3, 2.4 and 6): a Rust
//! client lists the channel in its `REGISTER`; a world with the overhaul on answers with `Hello`, and from then on the trading screen gets `Offers` and
//! `Needs` (after the vanilla `MC|TrList`, which a client with the channel ignores), a click on an offer is a `Pick` (the 1.14 click-to-fill), and the Ledger
//! (the block, or the Consul) shows the village (`VillageInfo`), where a King's `VillageEdit` is checked and applied. With the overhaul off the channel is
//! ignored altogether: not one byte is sent.

use mc_core::item::ItemStack;
use mc_core::village::TradeOffer;
use mc_core::vox_ext::explain::{self, Breakdown, Mode, PriceFactors, Who};
use mc_core::vox_ext::happiness::{self as happy, HappyItem, HappyPart};
use mc_core::vox_ext::ledger::{self, Edit, EditError, Role};
use mc_core::vox_ext::types::{Need, NeedState, Prof};
use mc_core::vox_ext::{view, VoxVillager};
use mc_core::world::vox_view::VillagerInfo;
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::packets_gen::ChatMessage;
use mc_net::vox_channel::{self as ch, Message};
use mc_net::JString;

use crate::Net;

/// How near (blocks) a player must be to a village's Ledger to edit it.
const EDIT_REACH: f64 = 48.0;
/// How near (blocks) a player must be to a Ledger to keep its setup screen fed.
const SETUP_REACH: f64 = 16.0;

/// The most often one player is shown the title of one village (ticks: 5 minutes).
pub const ENTER_COOLDOWN: i32 = 6000;
/// How often (ticks) the players' positions are matched to the villages.
const ENTER_PERIOD: i32 = 20;
/// Ticks between two reads of the saved players' spawn points (A4-6).
const SAVED_SPAWN_PERIOD: i32 = 1200;

/// The spawn point (`SpawnX/Y/Z`) of one player file; `None` when the file does not read or has no spawn.
fn read_spawn_of(path: &std::path::Path) -> Option<(i32, i32, i32)> {
    let root = std::fs::read(path).ok().and_then(|b| mc_core::nbt::read_compressed(&b).ok())?;
    let c = &root.compound;
    Some((c.get_int("SpawnX")?, c.get_int("SpawnY")?, c.get_int("SpawnZ")?))
}

/// The spawn points (`SpawnX/Y/Z`) of the player files in `dir`; a file that does not read is skipped (the uncached reference of [`SavedSpawnCache`]).
#[cfg(test)]
pub(crate) fn read_saved_spawns(dir: &std::path::Path) -> Vec<(i32, i32, i32)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "dat") {
            continue;
        }
        out.extend(read_spawn_of(&path));
    }
    out
}

/// A file's length, modification time and the spawn it held.
type CachedSpawn = (u64, std::time::SystemTime, Option<(i32, i32, i32)>);

/// SRV-TICK-PKG3 finding 6: the minute scan of `players/*.dat` re-reads (and inflates and parses) only the files whose length or modification time changed; the
/// server writes its own files at each save, so after the first pass only logouts change. A file modified less than [`FRESH`] before the scan is read again
/// (its time stamp may not have moved between two writes). The list is the same as reading every file, in directory order.
#[derive(Default)]
pub struct SavedSpawnCache {
    files: std::collections::HashMap<std::ffi::OsString, CachedSpawn>,
}

/// A file younger than this (relative to the scan) is never served from the cache.
const FRESH: std::time::Duration = std::time::Duration::from_secs(3);

impl SavedSpawnCache {
    pub(crate) fn read(&mut self, dir: &std::path::Path) -> Vec<(i32, i32, i32)> {
        let Ok(rd) = std::fs::read_dir(dir) else {
            self.files.clear();
            return Vec::new();
        };
        let now = std::time::SystemTime::now();
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "dat") {
                continue;
            }
            let name = e.file_name();
            let meta = std::fs::metadata(&path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
            let spawn = match (meta, self.files.get(&name)) {
                (Some((len, mt)), Some(&(l, t, sp))) if l == len && t == mt && now.duration_since(mt).is_ok_and(|d| d >= FRESH) => sp,
                (meta, _) => {
                    let sp = read_spawn_of(&path);
                    match meta {
                        Some((len, mt)) => {
                            self.files.insert(name.clone(), (len, mt, sp));
                        }
                        None => {
                            self.files.remove(&name);
                        }
                    }
                    sp
                }
            };
            seen.insert(name);
            out.extend(spawn);
        }
        self.files.retain(|k, _| seen.contains(k));
        out
    }
}

/// Per player (that listed `MCRS|Vox.Enter`): the village record it stood in at the last look and the tick each village's title was last shown.
#[derive(Clone, Debug, Default)]
pub struct EnterTracker {
    inside: Option<i32>,
    shown: std::collections::HashMap<i32, i32>,
}

impl EnterTracker {
    /// The player is now in village `village` (a record id) or in none, at tick `now`: whether to show the title. Only on entering (the change from outside or
    /// another village), and at most once per village per [`ENTER_COOLDOWN`] ticks.
    pub fn enter(&mut self, village: Option<i32>, now: i32) -> bool {
        if self.inside == village {
            return false;
        }
        self.inside = village;
        let Some(v) = village else { return false };
        if self.shown.get(&v).is_some_and(|&t| now.wrapping_sub(t) < ENTER_COOLDOWN) {
            return false;
        }
        self.shown.insert(v, now);
        true
    }
}

/// The village record (an index) a point is in: the nearest centre within the village's radius + 16 (horizontally).
pub fn village_at(villages: &[mc_core::vox_ext::types::VoxVillage], x: f64, z: f64) -> Option<usize> {
    villages
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let reach = f64::from((v.radius + 16).max(32));
            let (dx, dz) = (f64::from(v.center.0) + 0.5 - x, f64::from(v.center.2) + 0.5 - z);
            let d = dx * dx + dz * dz;
            (d <= reach * reach).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// An item stack on the wire.
pub fn wire_slot(s: &ItemStack) -> ch::WireSlot {
    let mut out = mc_net::Out::new();
    if out.item(&Some(crate::tracker::net_item(s))).is_err() {
        return ch::WireSlot::empty();
    }
    ch::WireSlot::from_vanilla(&out.buf).unwrap_or_else(ch::WireSlot::empty)
}

/// The Offers message of a trader menu: `window`, the villager's network id, and its offers (the tier from the overhaul's own list when it matches).
pub fn offers_message(window: i32, network_id: i32, vox: &VoxVillager, offers: &[TradeOffer]) -> Message {
    let rows = offers
        .iter()
        .take(ch::MAX_OFFERS)
        .enumerate()
        .map(|(i, o)| ch::OfferRow {
            a: wire_slot(&o.primary),
            b: o.secondary.as_ref().map_or_else(ch::WireSlot::empty, wire_slot),
            r: wire_slot(&o.result),
            uses: o.uses.clamp(0, i32::from(i16::MAX)) as i16,
            max: o.max_uses.clamp(0, i32::from(i16::MAX)) as i16,
            tier: if vox.offers.len() == offers.len() { vox.offers[i].tier } else { 0 },
        })
        .collect();
    Message::Offers { window: window as i8, entity: network_id, prof: vox.prof.id(), level: vox.level.clamp(0, 5) as u8, offers: rows }
}

/// The hint of an unmet need until the dawn job stores richer ones (the codes are `mc_net::vox_channel::hint`).
pub fn default_hint(need: Need, vox: &VoxVillager) -> u8 {
    match need {
        Need::HomeBed => ch::hint::NO_BED,
        Need::HomeSpace => ch::hint::HOME_TOO_SMALL,
        Need::HomeDecor => ch::hint::NOT_ENOUGH_DECOR,
        Need::Food => ch::hint::NO_FOOD,
        Need::Social => ch::hint::NOT_AT_BELL,
        Need::Freedom | Need::GuardOutside => ch::hint::NO_WAY_OUT,
        Need::RoleBasic if vox.job.is_none() => ch::hint::NO_WORKSTATION,
        Need::RoleBasic | Need::RoleAdvanced => ch::hint::WORK_AREA_TOO_SMALL,
        Need::GuardMorale => ch::hint::GUARD_MORALE_LOW,
        Need::Family => ch::hint::FEW_BEDS,
    }
}

/// The Needs message of a villager: its levelling, the rows of the panel (not-applicable needs left out) and the village's numbers (happiness 255 when
/// the villager's village has no record).
pub fn needs_message(world: &World, eid: u64, network_id: i32) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = world.vox_villager(eid)?;
    let rows: Vec<ch::NeedRow> = view::need_states(&vox.cfg, v)
        .into_iter()
        .filter(|(_, s)| *s != NeedState::NotApplicable)
        .take(ch::MAX_NEEDS)
        .map(|(n, s)| {
            let (hint, have) = match s {
                NeedState::Met => (ch::hint::NONE, 0),
                NeedState::Warn => (ch::hint::LEVEL_WARNING, i16::from(view::days_to_decay(&vox.cfg, v))),
                _ => (default_hint(n, v), 0),
            };
            ch::NeedRow { need: n as u8, state: s as u8, hint, have, want: 0 }
        })
        .collect();
    let (stats, supply) = match world.vox_village_of_villager(eid).and_then(|vi| world.vox_village_stats(vi).map(|s| (vi, s))) {
        Some((vi, (stats, _))) => (Some(stats), (vox.villages[vi].supply_iron, vox.villages[vi].supply_diamond)),
        None => (None, (0, 0)),
    };
    Some(Message::Needs {
        entity: network_id,
        progress: v.progress,
        days_next: view::days_next(&vox.cfg, v),
        bad_days: v.bad_days.clamp(0, 255) as u8,
        needs: rows,
        happiness: stats.map_or(255, |s| s.happiness),
        size_pct: stats.map_or(0, |s| s.size_pct),
        happy_pct: stats.map_or(0, |s| s.happy_pct),
        mourn_pct: stats.map_or(0, |s| s.mourn_pct),
        mourn_days: stats.map_or(0, |s| s.mourn_days),
        days_to_reroll: stats.map_or(0, |s| s.days_to_reroll),
        supply_iron: supply.0.clamp(0, i32::from(i16::MAX)) as i16,
        supply_diamond: supply.1.clamp(0, i32::from(i16::MAX)) as i16,
    })
}

/// The Progress message of a trader window (alpha 5, A5-7): the villager's trade XP, the bounds of its level, whether the bar is locked (the XP is full but a need of the
/// next level is unmet) and the unmet needs (`have`/`want` 0: the server has no counts for them).
pub fn progress_message(world: &World, eid: u64, window: i32, network_id: i32) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = world.vox_villager(eid)?;
    let level = v.level.clamp(1, 5);
    let (from, to) = (mc_core::vox_ext::work::level_xp(&vox.cfg, level), mc_core::vox_ext::work::level_xp(&vox.cfg, (level + 1).min(5)));
    let unmet: Vec<ch::ProgressNeed> = if level >= 5 {
        Vec::new()
    } else {
        view::need_states(&vox.cfg, v)
            .into_iter()
            .filter(|(_, s)| matches!(s, NeedState::Unmet | NeedState::Warn))
            .take(ch::MAX_PROGRESS_NEEDS)
            .map(|(n, _)| ch::ProgressNeed { need: n as u8, have: 0, want: 0 })
            .collect()
    };
    let locked = level < 5 && v.xp >= to && !unmet.is_empty();
    Some(Message::Progress { window: window as i8, entity: network_id, xp: v.xp.max(0), from, to, locked, needs: unmet })
}

/// The Stores message of village record `vi` (alpha 5, A5-7): the workstation stores inside it (read-only for the player), at most [`ch::MAX_STORES`], nearest the centre first.
pub fn stores_message(world: &World, vi: usize) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let rec = vox.villages.get(vi)?;
    let mut rows: Vec<(i64, ch::StoreRow)> = vox
        .stores
        .iter()
        .filter(|(p, _)| village_at(&vox.villages, f64::from(p[0]) + 0.5, f64::from(p[2]) + 0.5) == Some(vi))
        .map(|(p, s)| {
            let d = i64::from(p[0] - rec.center.0).pow(2) + i64::from(p[2] - rec.center.2).pow(2);
            let items = s.items.iter().take(ch::MAX_STORE_ITEMS).map(|i| ch::StoreItem { item: i.id as i16, damage: i.metadata as i16, count: i.size.clamp(0, 255) as u8 }).collect();
            (d, ch::StoreRow { x: p[0], y: p[1], z: p[2], prof: s.prof, carrying: false, items })
        })
        .collect();
    rows.sort_by_key(|(d, r)| (*d, r.x, r.y, r.z));
    Some(Message::Stores { village: rec.id, stores: rows.into_iter().take(ch::MAX_STORES).map(|(_, r)| r).collect() })
}

/// The Stores message with the one store of villager `eid`'s workstation (the trade screen's Village tab).
pub fn trader_store_message(world: &World, eid: u64) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = world.vox_villager(eid)?;
    let pos = v.job?;
    let village = world.vox_village_of_villager(eid).and_then(|vi| vox.villages.get(vi)).map_or(-1, |r| r.id);
    let rows = vox.stores.get(&pos).map(|s| ch::StoreRow { x: pos[0], y: pos[1], z: pos[2], prof: s.prof, carrying: false, items: s.items.iter().take(ch::MAX_STORE_ITEMS).map(|i| ch::StoreItem { item: i.id as i16, damage: i.metadata as i16, count: i.size.clamp(0, 255) as u8 }).collect() });
    Some(Message::Stores { village, stores: rows.into_iter().collect() })
}

/// VOX-UI: the Station message of the workstation at `pos` (its store, its villager, each level's requirements; `World::vox_station_view`). None when the block is no
/// station that opens the screen or the overhaul is off.
pub fn station_message(world: &mut World, pos: (i32, i32, i32)) -> Option<Message> {
    let v = world.vox_station_view([pos.0, pos.1, pos.2])?;
    let clamp16 = |n: i32| n.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    Some(Message::Station {
        x: pos.0,
        y: pos.1,
        z: pos.2,
        prof: v.prof,
        worker_level: v.worker.map_or(0, |w| w.0),
        worker_xp: v.worker.map_or(0, |w| w.1),
        unknown: v.unknown,
        store: v.store.iter().take(ch::MAX_STORE_ITEMS).map(|&(id, damage, count)| ch::StoreItem { item: id as i16, damage: damage as i16, count: count.clamp(0, 255) as u8 }).collect(),
        reqs: v.reqs.iter().take(ch::MAX_STATION_REQS).map(|r| ch::StationReq { level: r.level, kind: r.kind, have: clamp16(r.have), want: clamp16(r.want) }).collect(),
    })
}

/// The `Ui` flags of a server's alpha 4 explanation switches.
pub fn ui_flags(cfg: &mc_core::vox_ext::VoxConfig) -> u8 {
    (if cfg.ui_need_hints { ch::ui::NEED_HINTS } else { 0 }) | (if cfg.ui_happy_parts { ch::ui::HAPPY_PARTS } else { 0 }) | (if cfg.ui_price_breakdown { ch::ui::PRICE } else { 0 })
        | (if cfg.parts.work { ch::ui::VILLAGE_WORK } else { 0 })
}

/// The wire code of a happiness part.
fn part_code(p: HappyPart) -> u8 {
    match p {
        HappyPart::Needs => ch::part::NEEDS,
        HappyPart::Safety => ch::part::SAFETY,
        HappyPart::Leisure => ch::part::LEISURE,
    }
}

/// The wire code of a happiness input.
fn item_code(i: HappyItem) -> u8 {
    use ch::happy_input as h;
    match i {
        HappyItem::NeedsMet => h::NEEDS_MET,
        HappyItem::Guards => h::GUARDS,
        HappyItem::GuardMorale => h::GUARD_MORALE,
        HappyItem::Golem => h::GOLEM,
        HappyItem::Coverage => h::COVERAGE,
        HappyItem::Attacks => h::ATTACKS,
        HappyItem::Mourning => h::MOURNING,
        HappyItem::Bell => h::BELL,
        HappyItem::DecoratedHomes => h::DECORATED_HOMES,
        HappyItem::Jukebox => h::JUKEBOX,
        HappyItem::Garden => h::GARDEN,
        HappyItem::Families => h::FAMILIES,
        HappyItem::Nitwits => h::NITWITS,
        HappyItem::Clothing => h::CLOTHING,
        HappyItem::Feast => h::FEAST,
    }
}

/// The Happy message of a village record: the happiness split into its three whole-number parts (they add up to the record's happiness) and the inputs
/// behind them. `None` when the last dawn has not counted yet (a freshly loaded world), or `ui.happy-parts` is off.
pub fn happy_message_of(rec: &mc_core::vox_ext::VoxVillage, cfg: &mc_core::vox_ext::VoxConfig) -> Option<Message> {
    if !cfg.ui_happy_parts {
        return None;
    }
    let input = rec.happy_input.as_ref()?;
    let (parts, lines) = happy::breakdown(input, cfg);
    let (needs, safety, leisure) = parts.rounded();
    let rows = lines
        .iter()
        .take(ch::MAX_HAPPY_ROWS)
        .map(|l| ch::HappyRow { part: part_code(l.part), input: item_code(l.item), have: l.have.clamp(0, i32::from(i16::MAX)) as i16, want: l.want.clamp(0, i32::from(i16::MAX)) as i16 })
        .collect();
    Some(Message::Happy { village: rec.id, needs: needs as u8, needs_max: cfg.happy_needs_max.clamp(0, 100) as u8, safety: safety as u8, leisure: leisure as u8, rows })
}

/// The Happy message of village `vi`.
pub fn happy_message(world: &World, vi: usize) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    happy_message_of(vox.villages.get(vi)?, &vox.cfg)
}

/// The History message of a village record (alpha 4, A4-2): its chronicle, oldest first, as the wire rows. `None` with `events.chronicle` off (the client then has no History tab).
pub fn history_message_of(rec: &mc_core::vox_ext::VoxVillage, cfg: &mc_core::vox_ext::VoxConfig) -> Option<Message> {
    if !cfg.events_chronicle {
        return None;
    }
    let rows = rec.chronicle.iter().rev().take(ch::MAX_HISTORY).rev().map(|r| ch::HistoryRow { day: r.day, kind: r.kind, arg: r.arg, arg2: r.arg2 }).collect();
    Some(Message::History { village: rec.id, rows })
}

/// The History message of village `vi`.
pub fn history_message(world: &World, vi: usize) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    history_message_of(vox.villages.get(vi)?, &vox.cfg)
}

/// The Price message of a trade window: the factors and one breakdown per offer (the order of the Offers message). `None` when `ui.price-breakdown` is off.
pub fn price_message_of(window: i32, network_id: i32, f: &PriceFactors, rows: &[Breakdown], cfg: &mc_core::vox_ext::VoxConfig) -> Option<Message> {
    if !cfg.ui_price_breakdown {
        return None;
    }
    let who = match f.who {
        Who::Member => ch::who::MEMBER,
        Who::Stranger => ch::who::STRANGER,
        Who::NoLedger => ch::who::NO_LEDGER,
        Who::NoVillage => ch::who::NO_VILLAGE,
    };
    let parts = ch::PriceParts { who, size_pct: explain::pct(f.size) as i16, happy_pct: explain::pct(f.happy) as i16, clamp_pct: explain::pct(f.clamp) as i16, stranger_pct: explain::pct(f.stranger) as i16, defender_pct: explain::pct(f.defender) as i16 };
    let n = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    let rows = rows
        .iter()
        .take(ch::MAX_OFFERS)
        .map(|b| ch::PriceRow {
            mode: match b.mode {
                Mode::Sell => ch::price_mode::SELL,
                Mode::Buy => ch::price_mode::BUY,
                Mode::Scaled => ch::price_mode::SCALED,
            },
            base: n(b.base),
            size: n(b.steps[0]),
            happy: n(b.steps[1]),
            clamp: n(b.steps[2]),
            stranger: n(b.steps[3]),
            defender: n(b.steps[4]),
            shown: n(b.shown),
        })
        .collect();
    Some(Message::Price { window: window as i8, entity: network_id, parts, rows })
}

/// The Price message of the villager `eid`'s open trade window.
pub fn price_message(world: &World, eid: u64, window: i32, network_id: i32) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let (f, rows) = world.vox_price_breakdown(eid)?;
    price_message_of(window, network_id, &f, &rows, &vox.cfg)
}

/// The VillageInfo message of village `vi` for a player of that name.
pub fn village_info_message(world: &World, vi: usize, player: &str) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = vox.villages.get(vi)?;
    let (stats, villagers) = world.vox_village_stats(vi)?;
    let role = match ledger::role_of(v, player) {
        Role::Stranger => ch::ROLE_STRANGER,
        Role::Member => ch::ROLE_MEMBER,
        Role::King => ch::ROLE_KING,
    };
    let rows = villagers.iter().take(ch::MAX_VILLAGERS).map(|i: &VillagerInfo| villager_row(&vox.cfg, i)).collect();
    Some(Message::VillageInfo {
        village: v.id,
        role,
        name: v.name.clone(),
        kingdom: ledger::kingdom_name(vox, v),
        kings: v.kings.iter().take(ch::MAX_KINGS).cloned().collect(),
        members: v.members.iter().take(ch::MAX_MEMBERS).cloned().collect(),
        ledger: v.ledger.map(|l| [l.x, l.y, l.z]),
        invite_only: v.invite_only,
        happiness: stats.happiness,
        population: stats.population,
        size_pct: stats.size_pct,
        mourn_pct: stats.mourn_pct,
        mourn_days: stats.mourn_days,
        guard_morale: stats.guard_morale,
        villagers: rows,
    })
}

fn villager_row(cfg: &mc_core::vox_ext::VoxConfig, i: &VillagerInfo) -> ch::VillagerRow {
    let states = view::need_states(cfg, &i.vox);
    ch::VillagerRow {
        entity: i.network_id,
        prof: i.vox.prof.id(),
        level: i.vox.level.clamp(0, 5) as u8,
        days_next: view::days_next(cfg, &i.vox),
        bad_days: i.vox.bad_days.clamp(0, 255) as u8,
        need_bits: (view::bits_of(&states) & 0xFFFF) as u16,
    }
}

/// The edit a `VillageEdit` asks for (`None`: an operation this server does not know).
pub fn edit_of(op: u8, text: &str) -> Option<Edit> {
    let t = text.trim().to_string();
    Some(match op {
        ch::EDIT_RENAME => Edit::Rename(t),
        ch::EDIT_ADD_KING => Edit::AddKing(t),
        ch::EDIT_REMOVE_KING => Edit::RemoveKing(t),
        ch::EDIT_ADD_MEMBER => Edit::AddMember(t),
        ch::EDIT_REMOVE_MEMBER => Edit::RemoveMember(t),
        ch::EDIT_JOIN => Edit::Join,
        ch::EDIT_SET_KINGDOM => Edit::SetKingdom(t),
        ch::EDIT_INVITE_ONLY => Edit::InviteOnly(t == "1"),
        ch::EDIT_LEAVE => Edit::Leave,
        _ => return None,
    })
}

/// The SetupStatus message of a Ledger's setup status.
pub fn setup_message(s: &mc_core::vox_ext::ledger::LedgerSetup, pos: (i32, i32, i32), reply: bool) -> Message {
    use mc_core::vox_ext::ledger::{SetupConsul, SetupRoom};
    let room = match s.room {
        SetupRoom::Ok => ch::setup_room::OK,
        SetupRoom::TooSmall => ch::setup_room::TOO_SMALL,
        SetupRoom::Open => ch::setup_room::OPEN,
        SetupRoom::Unknown => ch::setup_room::UNKNOWN,
        SetupRoom::NoSpace => ch::setup_room::NO_SPACE,
    };
    let consul = match s.consul {
        SetupConsul::Claimed => ch::setup_consul::CLAIMED,
        SetupConsul::Free => ch::setup_consul::FREE,
        SetupConsul::None => ch::setup_consul::NONE,
    };
    let clamp = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    // (names are at most 24 characters in the records; the wire limit is 64 bytes)
    let name: String = s.village_name.chars().take(ledger::MAX_NAME_CHARS).collect();
    Message::SetupStatus {
        x: pos.0,
        y: pos.1,
        z: pos.2,
        reply,
        inside: s.inside,
        village: s.village_id,
        name,
        distance: clamp(s.distance),
        radius: clamp(s.radius),
        room,
        floor: clamp(s.floor),
        consul,
        free: clamp(s.free),
    }
}

/// The parts bits of Hello (bit 0 levels, 1 economy, 2 happiness, 3 guards, 4 patrols, 5 cleric magic, 6 village life, 7 hostile).
pub fn parts_bits(p: mc_core::vox_ext::VoxParts) -> u8 {
    p.bits()
}

impl Net {
    pub(crate) fn vox_send(&mut self, to: usize, m: &Message) {
        // (sync audit 1116 #7: a client below the ids level of an extension item is sent its stand-in here too, as in the vanilla `MC|TrList`)
        let owned;
        let m = if matches!(m, Message::Offers { .. } | Message::Stores { .. } | Message::Station { .. }) && self.fallback_sub_for(to) {
            let mut c = m.clone();
            stand_ins(&mut c, self.players[to].fb_level);
            owned = c;
            &owned
        } else {
            m
        };
        let Ok(data) = ch::encode(m) else { return };
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(to, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    pub(crate) fn vox_chat(&mut self, idx: usize, text: &str) {
        let json = crate::commands::Tx::lit(text).to_json();
        let tick = self.ticks;
        self.send_chat(idx, tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// `REGISTER` from player `idx`: a client that lists `MCRS|Vox`, in a world with the overhaul on, is sent the Hello, once.
    pub(crate) fn vox_register(&mut self, world: &World, idx: usize, data: Option<&[u8]>) {
        let Some(vox) = world.vox.as_ref() else { return };
        if self.players[idx].vox_registered || !data.is_some_and(ch::registers) {
            return;
        }
        self.players[idx].vox_registered = true;
        // (A3-4: the feature channel of Title kind 2; a client without it is never sent one)
        if ch::lists_enter(data.unwrap_or_default()) {
            self.players[idx].vox_enter = Some(EnterTracker::default());
        }
        // (2026-11-15: the Ledger setup screen; a client without it gets the chat line)
        self.players[idx].vox_setup = ch::lists_setup(data.unwrap_or_default());
        // (VOX-UI: the workstation screen; a client without it keeps the block's old behaviour, and its Ui flags do not say STATION)
        self.players[idx].vox_station = ch::lists_station(data.unwrap_or_default());
        self.vox_send(idx, &Message::Hello { parts: parts_bits(vox.cfg.parts) });
        let station = if self.players[idx].vox_station { ch::ui::STATION } else { 0 };
        self.vox_send(idx, &Message::Ui { flags: ui_flags(&vox.cfg) | station });
    }

    /// A trader menu was opened by player `idx` (window `window`): the Offers and the Needs of the villager, for a client that registered the channel.
    pub(crate) fn vox_trader_opened(&mut self, world: &World, idx: usize, window: i32, villager: u64, offers: &[TradeOffer]) {
        if !self.players[idx].vox_registered || world.vox.is_none() {
            return;
        }
        let (Some(vox), Some(nid)) = (world.vox_villager(villager), world.entity_map.get(&villager).map(|e| e.base().network_id)) else { return };
        let offers = offers_message(window, nid, vox, offers);
        self.vox_send(idx, &offers);
        if let Some(n) = needs_message(world, villager, nid) {
            self.vox_send(idx, &n);
        }
        // alpha 4 (A4-1): the price breakdown of the offers and the happiness split of the village on the Village tab
        if let Some(m) = price_message(world, villager, window, nid) {
            self.vox_send(idx, &m);
        }
        if let Some(m) = world.vox_village_of_villager(villager).and_then(|vi| happy_message(world, vi)) {
            self.vox_send(idx, &m);
        }
        // alpha 5 (A5-7): the XP bar of the level, and the station store of the Village tab
        if world.vox.as_ref().is_some_and(|v| v.cfg.parts.work) {
            if let Some(m) = progress_message(world, villager, window, nid) {
                self.vox_send(idx, &m);
            }
            if let Some(m) = trader_store_message(world, villager) {
                self.vox_send(idx, &m);
            }
        }
    }

    /// A trade went through (audit 1115 #7): the 1.14 trading screen is sent the offers again (their uses) and the price rows, so a sold-out row shows at once.
    pub(crate) fn vox_trade_refresh(&mut self, world: &mut World, idx: usize, villager: u64) {
        if !self.players[idx].vox_registered || world.vox.is_none() {
            return;
        }
        let window = self.players[idx].open_id;
        let offers = world.villager_get_offers(villager);
        let (Some(vox), Some(nid)) = (world.vox_villager(villager), world.entity_map.get(&villager).map(|e| e.base().network_id)) else { return };
        let m = offers_message(window, nid, vox, &offers);
        self.vox_send(idx, &m);
        if let Some(m) = price_message(world, villager, window, nid) {
            self.vox_send(idx, &m);
        }
        if world.vox.as_ref().is_some_and(|v| v.cfg.parts.work) {
            if let Some(m) = progress_message(world, villager, window, nid) {
                self.vox_send(idx, &m);
            }
        }
    }

    /// A right-click on a Consul: with the channel, the Ledger UI of its village opens instead of a trading window. True when it did.
    pub(crate) fn vox_consul_opens(&mut self, world: &World, idx: usize, villager: u64) -> bool {
        if !self.players[idx].vox_registered || world.vox_villager(villager).is_none_or(|v| v.prof != Prof::Consul) {
            return false;
        }
        match world.vox_village_of_villager(villager) {
            Some(vi) => self.vox_show_village(world, idx, vi),
            None => self.vox_chat(idx, "This village has no Ledger yet."),
        }
        true
    }

    /// The Ledger block was used: the Ledger UI of the village it belongs to.
    pub fn vox_open_ledger_block(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        if !self.players[idx].vox_registered {
            return;
        }
        match world.vox_village_with_ledger(pos.0, pos.1, pos.2) {
            Some(vi) => self.vox_show_village(world, idx, vi),
            // (2026-11-15: a Ledger that is not set up opens the setup screen for a client that has it, the chat line for any other)
            None if self.players[idx].vox_setup => self.vox_send_setup(world, idx, pos, false),
            None => self.vox_chat(idx, "This Ledger is not part of a village yet."),
        }
    }

    /// VOX-UI: whether a right-click on the block at (x, y, z) by player `idx` opens the workstation screen (the overhaul is on, the client listed the channel, the
    /// block is a station without a function of its own). Then the click is the block's use: nothing is placed.
    pub fn vox_station_takes(&self, world: &mut World, idx: usize, x: i32, y: i32, z: i32) -> bool {
        self.players[idx].vox_station && world.vox.is_some() && mc_core::vox_ext::station::opens_screen(world.get_block(x, y, z))
    }

    /// VOX-UI: the workstation screen of the station at `pos` to player `idx`.
    pub fn vox_open_station(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        // (review: the click is still the block's use, but the message (a village tally scan) is answered at most every 5 ticks per player)
        let now = world.time;
        if now.saturating_sub(self.players[idx].vox_station_at) < 5 && self.players[idx].vox_station_at <= now {
            return;
        }
        self.players[idx].vox_station_at = now;
        if let Some(m) = station_message(world, pos) {
            self.vox_send(idx, &m);
        }
    }

    /// The SetupStatus of the Ledger at `pos` to player `idx` (`reply`: the answer to a SetupAsk).
    fn vox_send_setup(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32), reply: bool) {
        if let Some(s) = world.vox_ledger_setup(pos) {
            let m = setup_message(&s, pos, reply);
            self.vox_send(idx, &m);
        }
    }

    /// SetupAsk: the open setup screen wants a fresh status. Answered for a Ledger block within reach that is still not set up (a set up one answers with the
    /// village's own UI, which replaces the setup screen); at most every 5 ticks per player.
    fn vox_setup_ask(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        let now = world.time;
        if !self.players[idx].vox_setup || now.saturating_sub(self.players[idx].vox_setup_at) < 5 {
            return;
        }
        let near = world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
            let b = p.base();
            let (dx, dy, dz) = (b.x - f64::from(pos.0), b.y - f64::from(pos.1), b.z - f64::from(pos.2));
            dx * dx + dy * dy + dz * dz <= SETUP_REACH * SETUP_REACH
        });
        if !near || world.get_block(pos.0, pos.1, pos.2) != i32::from(mc_backports::ids::LEDGER) {
            return;
        }
        self.players[idx].vox_setup_at = now;
        match world.vox_village_with_ledger(pos.0, pos.1, pos.2) {
            Some(vi) => self.vox_show_village(world, idx, vi),
            None => self.vox_send_setup(world, idx, pos, true),
        }
    }

    fn vox_show_village(&mut self, world: &World, idx: usize, vi: usize) {
        self.players[idx].vox_ledger_village = world.vox.as_ref().and_then(|v| v.villages.get(vi)).map_or(-1, |r| r.id);
        let name = self.players[idx].name.clone();
        if let Some(m) = village_info_message(world, vi, &name) {
            self.vox_send(idx, &m);
        }
        // alpha 4 (A4-1): the happiness split (the Overview line and its tooltip)
        if let Some(m) = happy_message(world, vi) {
            self.vox_send(idx, &m);
        }
        // alpha 4 (A4-2): the chronicle (the History tab)
        if let Some(m) = history_message(world, vi) {
            self.vox_send(idx, &m);
        }
        // alpha 2: the Guards tab's rows (E1; nothing without patrols)
        if let Some(m) = crate::vox_patrol_net::guards_message(world, vi) {
            self.vox_send(idx, &m);
        }
    }

    /// Sends the titles the world queued (a village's tier-up, a conquest) to the registered players within 64 blocks of the village.
    pub(crate) fn vox_flush_titles(&mut self, world: &mut World) {
        let Some(vox) = world.vox.as_mut() else { return };
        if vox.rt.titles.is_empty() {
            return;
        }
        let titles = std::mem::take(&mut vox.rt.titles);
        for (kind, tier, name, at) in titles {
            for idx in 0..self.players.len() {
                if !self.players[idx].vox_registered {
                    continue;
                }
                let near = world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
                    let (dx, dz) = (p.base().x - f64::from(at.0), p.base().z - f64::from(at.2));
                    dx * dx + dz * dz <= 64.0 * 64.0
                });
                if near {
                    self.vox_send(idx, &Message::Title { kind, tier, name: name.clone() });
                }
            }
        }
    }

    /// A3-4: the title of the village a player walks into (Title kind 2: name and tier), to a client that listed `MCRS|Vox.Enter`, at most once per village per 5
    /// minutes. Nothing with the overhaul or Village Life off, nothing for a player outside the overworld's villages.
    pub(crate) fn vox_enter_titles(&mut self, world: &World) {
        let Some(vox) = world.vox.as_ref() else { return };
        if !vox.cfg.parts.village_life || self.ticks.rem_euclid(ENTER_PERIOD) != 0 {
            return;
        }
        let now = self.ticks;
        for idx in 0..self.players.len() {
            if !self.players[idx].vox_registered || self.players[idx].vox_enter.is_none() {
                continue;
            }
            let at = world.entity_map.get(&self.players[idx].eid).and_then(|p| village_at(&vox.villages, p.base().x, p.base().z));
            let village = at.and_then(|i| vox.villages.get(i));
            let fire = self.players[idx].vox_enter.as_mut().is_some_and(|t| t.enter(village.map(|v| v.id), now));
            if let (true, Some(v)) = (fire, village) {
                self.vox_send(idx, &Message::Title { kind: ch::TITLE_ENTER, tier: v.tier, name: v.name.clone() });
            }
        }
    }

    /// A4-6: the spawn points of the saved players (`players/*.dat`, `SpawnX/Y/Z`) go to the world, so a villager never claims a bed a player who is away set
    /// the spawn point in. Read at the first tick and every minute; the online players are read by the world itself. Nothing with the overhaul off.
    pub(crate) fn vox_saved_spawns(&mut self, world: &mut World) {
        if world.vox.is_none() || self.ticks.rem_euclid(SAVED_SPAWN_PERIOD) != 0 {
            return;
        }
        let Some(dir) = self.player_dir.clone() else { return };
        // (SRV-SAVE-THREAD: the saved player files are on disk before they are read)
        crate::save_writer::drain_pending();
        let spawns = self.saved_spawns.read(&dir);
        world.vox_set_saved_spawns(spawns);
    }

    /// `MCRS|Vox` from player `idx`: a Pick, a VillageEdit or an Inspect. Anything that does not decode, comes from a player the Hello was never sent to, or
    /// from a world with the overhaul off is ignored.
    pub(crate) fn vox_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if world.vox.is_none() || !self.players[idx].vox_registered {
            return;
        }
        let Some(Ok(m)) = data.map(ch::decode) else { return };
        match m {
            Message::Pick { window, offer } => self.vox_pick(world, idx, window, offer),
            Message::Inspect { entity } => {
                // (audit 1115 #10: each Inspect scans the world's entities: at most one per 5 ticks per player)
                let now = world.time;
                if now.saturating_sub(self.players[idx].vox_inspect_at) < 5 {
                    return;
                }
                self.players[idx].vox_inspect_at = now;
                if let Some(eid) = world.vox_villager_by_network_id(entity) {
                    if self.vox_near(world, idx, eid) {
                        if let Some(n) = needs_message(world, eid, entity) {
                            self.vox_send(idx, &n);
                        }
                    }
                }
            }
            Message::SetupAsk { x, y, z } => self.vox_setup_ask(world, idx, (x, y, z)),
            Message::Ask { what } => self.vox_ask(world, idx, what),
            Message::VillageEdit { village, op, text } => self.vox_edit(world, idx, village, op, &text),
            Message::PatrolEdit { village, op, entity, patrol, sector, name } => self.vox_patrol_edit(world, idx, village, op, entity, patrol, sector, &name),
            _ => {}
        }
    }

    /// An Ask (alpha 5, A5-7): the stores of the village whose Ledger UI the player has open, at most one answer per 5 ticks (the Economy tab asks every few seconds).
    /// The trader's own store goes with the trade window's messages, not here.
    fn vox_ask(&mut self, world: &World, idx: usize, what: u8) {
        if what != ch::ask::STORES || !world.vox.as_ref().is_some_and(|v| v.cfg.parts.work) {
            return;
        }
        let now = world.time;
        if now.saturating_sub(self.players[idx].vox_ask_at) < 5 {
            return;
        }
        self.players[idx].vox_ask_at = now;
        let id = self.players[idx].vox_ledger_village;
        let Some(vi) = world.vox.as_ref().and_then(|v| v.villages.iter().position(|r| r.id == id)) else { return };
        if let Some(m) = stores_message(world, vi) {
            self.vox_send(idx, &m);
        }
    }

    /// Whether the player is within a Ledger UI's reach of the entity.
    pub(crate) fn vox_near(&self, world: &World, idx: usize, eid: u64) -> bool {
        let (Some(p), Some(e)) = (world.entity_map.get(&self.players[idx].eid), world.entity_map.get(&eid)) else { return false };
        let (dx, dz) = (p.base().x - e.base().x, p.base().z - e.base().z);
        dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH * 4.0
    }

    /// Pick: the offer's payments move from the inventory into the payment slots, when the player has that trade window open.
    fn vox_pick(&mut self, world: &mut World, idx: usize, window: i8, offer: u8) {
        if self.players[idx].open_id != i32::from(window) {
            return;
        }
        let eid = self.players[idx].eid;
        let open = matches!(world.entity_map.get(&eid), Some(mc_core::entity::Entity::Player(p)) if matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(mc_core::menu::MenuKind::Trade(_))));
        if open {
            self.with_menu(world, idx, |m| {
                m.trade_fill(offer as usize);
            });
        }
    }

    /// VillageEdit: the permission is checked by `ledger::apply_edit`; the answer is a fresh VillageInfo, and a chat line when the edit was refused.
    fn vox_edit(&mut self, world: &mut World, idx: usize, village: i32, op: u8, text: &str) {
        let Some(edit) = edit_of(op, text) else { return };
        let hardening = self.hardening;
        // (audit 1115 #4: every edit, refused ones too, answered with the village's whole state; packets audit 1125 S1: a short gap without the switch too)
        if self.ticks.wrapping_sub(self.players[idx].vox_edit_tick) < crate::hardening::gap(hardening, crate::hardening::VOX_EDIT_GAP) {
            return;
        }
        self.players[idx].vox_edit_tick = self.ticks;
        let Some(vox) = world.vox.as_mut() else { return };
        let Some(vi) = vox.villages.iter().position(|v| v.id == village) else { return };
        let name = self.players[idx].name.clone();
        let result = match vox.villages[vi].ledger {
            Some(l) => {
                let near = world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
                    let (dx, dz) = (p.base().x - f64::from(l.x), p.base().z - f64::from(l.z));
                    dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH
                });
                if near {
                    let vox = world.vox.as_mut().expect("the overhaul is on");
                    ledger::apply_edit_with(vox, vi, &name, &edit, hardening)
                } else {
                    Err(EditError::TooFar)
                }
            }
            None => ledger::apply_edit_with(vox, vi, &name, &edit, hardening),
        };
        if let Err(e) = result {
            self.vox_chat(idx, e.text());
        }
        // (sync audit 1116 #2: the answer, a refused edit's too, refreshes the sender and everybody else who has this village's Ledger open)
        self.vox_refresh_village(world, vi, idx);
    }

    /// The players a change of village `vi` is shown to: `sender` (whatever it has open: its screen drops what it does not show) and every other registered player whose
    /// Ledger UI is of this village and who is within reach of the Ledger.
    pub(crate) fn vox_viewers(&self, world: &World, vi: usize, sender: usize) -> Vec<usize> {
        let Some(rec) = world.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return Vec::new() };
        (0..self.players.len())
            .filter(|&i| {
                if i == sender {
                    return true;
                }
                let p = &self.players[i];
                p.vox_registered
                    && p.vox_ledger_village == rec.id
                    && rec.ledger.is_none_or(|l| {
                        world.entity_map.get(&p.eid).is_some_and(|e| {
                            let (dx, dz) = (e.base().x - f64::from(l.x), e.base().z - f64::from(l.z));
                            dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH
                        })
                    })
            })
            .collect()
    }

    /// A VillageRefresh of village `vi` to its viewers (each one's own role in it): an open Ledger of that village updates, none is opened.
    fn vox_refresh_village(&mut self, world: &World, vi: usize, sender: usize) {
        for i in self.vox_viewers(world, vi, sender) {
            if !self.players[i].vox_registered {
                continue;
            }
            let name = self.players[i].name.clone();
            if let Some(info) = village_info_message(world, vi, &name) {
                self.vox_send(i, &Message::VillageRefresh(Box::new(info)));
            }
        }
    }
}

/// Sync audit 1116 #7: the stand-ins of the extension items of an Offers or Stores message for a client of `level` (a hidden item is an empty slot, or leaves the store row).
fn stand_ins(m: &mut Message, level: u32) {
    use mc_core::fallback::{item_for, ItemFor};
    let sub = |id: i32, damage: i32| if crate::fallback_sub::item_may_change(id) { item_for(id, damage, level) } else { ItemFor::Same };
    let slot = |s: &mut ch::WireSlot| {
        if s.id < 0 {
            return;
        }
        match sub(i32::from(s.id), i32::from(s.damage)) {
            ItemFor::Same => {}
            ItemFor::As { id, damage, keep_tag } => {
                s.id = id as i16;
                s.damage = damage as i16;
                if !keep_tag {
                    s.tag = None;
                }
            }
            ItemFor::Hidden => *s = ch::WireSlot::empty(),
        }
    };
    match m {
        Message::Offers { offers, .. } => {
            for o in offers {
                slot(&mut o.a);
                slot(&mut o.b);
                slot(&mut o.r);
            }
        }
        // Finding 2 (compat audit 1120): the Station's store is a store row too (the same rule as the Stores).
        Message::Stores { stores, .. } => {
            for st in stores {
                store_items(&mut st.items, &sub);
            }
        }
        Message::Station { store, .. } => store_items(store, &sub),
        _ => {}
    }
}

/// The store items of a Stores row or a Station: a stand-in replaces the item, a hidden one leaves the row.
fn store_items(items: &mut Vec<ch::StoreItem>, sub: &dyn Fn(i32, i32) -> mc_core::fallback::ItemFor) {
    use mc_core::fallback::ItemFor;
    items.retain_mut(|i| match sub(i32::from(i.item), i32::from(i.damage)) {
        ItemFor::Same => true,
        ItemFor::As { id, damage, .. } => {
            i.item = id as i16;
            i.damage = damage as i16;
            true
        }
        ItemFor::Hidden => false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A4-6: the spawn points of the player files are read; a file without them, a broken file and other files are skipped.
    #[test]
    fn the_saved_spawns_are_read_from_the_player_files() {
        let dir = std::env::temp_dir().join(format!("vox-a46-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, spawn: Option<(i32, i32, i32)>| {
            let mut n = mc_core::nbt::NbtCompound::new();
            if let Some((x, y, z)) = spawn {
                n.put("SpawnX", mc_core::nbt::Nbt::Int(x));
                n.put("SpawnY", mc_core::nbt::Nbt::Int(y));
                n.put("SpawnZ", mc_core::nbt::Nbt::Int(z));
            }
            let raw = mc_core::nbt::write_ref(&JString::new(), &n).unwrap();
            std::fs::write(dir.join(name), mc_core::compression::gzip_compress(&raw)).unwrap();
        };
        write("steve.dat", Some((8, 61, 8)));
        write("alex.dat", None);
        std::fs::write(dir.join("bad.dat"), b"nope").unwrap();
        std::fs::write(dir.join("steve.achievements"), b"1").unwrap();
        assert_eq!(read_saved_spawns(&dir), vec![(8, 61, 8)]);
        assert!(read_saved_spawns(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SRV-TICK-PKG3 finding 6: the cached scan returns what reading every file returns, through new, changed, removed and broken files and a missing dir.
    #[test]
    fn the_saved_spawn_cache_equals_a_full_read() {
        let dir = std::env::temp_dir().join(format!("vox-pkg3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let write = |name: &str, spawn: Option<(i32, i32, i32)>, age: std::time::SystemTime| {
            let mut n = mc_core::nbt::NbtCompound::new();
            if let Some((x, y, z)) = spawn {
                n.put("SpawnX", mc_core::nbt::Nbt::Int(x));
                n.put("SpawnY", mc_core::nbt::Nbt::Int(y));
                n.put("SpawnZ", mc_core::nbt::Nbt::Int(z));
            }
            let raw = mc_core::nbt::write_ref(&JString::new(), &n).unwrap();
            let f = std::fs::File::create(dir.join(name)).unwrap();
            std::io::Write::write_all(&mut &f, &mc_core::compression::gzip_compress(&raw)).unwrap();
            f.set_modified(age).unwrap();
        };
        let sorted = |mut v: Vec<(i32, i32, i32)>| {
            v.sort();
            v
        };
        let mut cache = SavedSpawnCache::default();
        let check = |cache: &mut SavedSpawnCache, what: &str| {
            let a = cache.read(&dir);
            let b = read_saved_spawns(&dir);
            // (the same directory order: the two scans list the same directory)
            assert_eq!(a, b, "{what}");
            sorted(a)
        };
        write("a.dat", Some((1, 60, 1)), old);
        write("b.dat", Some((2, 61, 2)), old);
        write("c.dat", None, old);
        std::fs::write(dir.join("bad.dat"), b"nope").unwrap();
        std::fs::write(dir.join("a.achievements"), b"1").unwrap();
        assert_eq!(check(&mut cache, "first").len(), 2);
        assert_eq!(check(&mut cache, "again (all served from the cache)").len(), 2);
        // a file written again with another mtime is read again
        write("a.dat", Some((10, 70, 10)), old + std::time::Duration::from_secs(5));
        assert_eq!(check(&mut cache, "changed").first(), Some(&(2, 61, 2)));
        // a new file, a file that gets its spawn, a broken file that turns good
        write("d.dat", Some((4, 64, 4)), old);
        write("c.dat", Some((3, 63, 3)), old + std::time::Duration::from_secs(9));
        write("bad.dat", Some((5, 65, 5)), old);
        assert_eq!(check(&mut cache, "new + changed").len(), 5);
        // a file just written (younger than the cache's trust window) is never served stale
        write("b.dat", Some((20, 80, 20)), std::time::SystemTime::now());
        assert!(check(&mut cache, "fresh").contains(&(20, 80, 20)));
        write("b.dat", Some((21, 81, 21)), std::time::SystemTime::now());
        assert!(check(&mut cache, "fresh again").contains(&(21, 81, 21)));
        // a removed file goes; a missing dir is empty
        std::fs::remove_file(dir.join("d.dat")).unwrap();
        assert_eq!(check(&mut cache, "removed").len(), 4);
        assert!(cache.read(&dir.join("missing")).is_empty());
        assert!(cache.read(&dir).len() == 4, "the dir is back after a missing one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finding 2 (compat audit 1120): the Station's store gets the stand-ins as the Stores does; a current client keeps the real ids.
    #[test]
    fn the_station_store_comes_out_as_stand_ins_for_a_lower_level() {
        let ledger: i16 = 218;
        let station = || Message::Station { x: 0, y: 64, z: 0, prof: 1, worker_level: 1, worker_xp: 0, unknown: false, store: vec![ch::StoreItem { item: ledger, damage: 0, count: 3 }, ch::StoreItem { item: 388, damage: 0, count: 1 }], reqs: vec![] };
        let ids = |m: &Message| -> Vec<i16> {
            match m {
                Message::Station { store, .. } => store.iter().map(|i| i.item).collect(),
                _ => panic!(),
            }
        };
        let stand_in = i16::try_from(match mc_core::fallback::item_for(i32::from(ledger), 0, mc_core::fallback::VANILLA_LEVEL) {
            mc_core::fallback::ItemFor::As { id, .. } => id,
            _ => panic!("the Ledger item has a stand-in"),
        })
        .unwrap();
        assert_ne!(stand_in, ledger);
        let mut a = station();
        stand_ins(&mut a, mc_core::fallback::VANILLA_LEVEL);
        assert_eq!(ids(&a), vec![stand_in, 388]);
        let mut b = station();
        stand_ins(&mut b, mc_core::fallback::sub_ceiling());
        assert_eq!(ids(&b), vec![ledger, 388]);
    }

    /// Sync audit 1116 #7: a client below the level of an extension item is sent its stand-in in the Offers and the Stores; a current one, and vanilla ids, are not touched.
    #[test]
    fn extension_items_of_offers_and_stores_come_out_as_stand_ins_for_a_lower_level() {
        let ledger: i16 = 218;
        let mut o = TradeOffer::new(ItemStack::new(388, 3, 0), Some(ItemStack::new(i32::from(ledger), 1, 0)), ItemStack::new(i32::from(ledger), 2, 0));
        o.max_uses = 4;
        let offers = || offers_message(5, 77, &VoxVillager::fresh(3), std::slice::from_ref(&o));
        let store = || Message::Stores { village: 1, stores: vec![ch::StoreRow { x: 0, y: 64, z: 0, prof: 1, carrying: false, items: vec![ch::StoreItem { item: ledger, damage: 0, count: 3 }, ch::StoreItem { item: 388, damage: 0, count: 1 }] }] };
        let ids = |m: &Message| -> Vec<i16> {
            match m {
                Message::Offers { offers, .. } => offers.iter().flat_map(|o| [o.a.id, o.b.id, o.r.id]).collect(),
                Message::Stores { stores, .. } => stores.iter().flat_map(|r| r.items.iter().map(|i| i.item)).collect(),
                _ => panic!(),
            }
        };
        let (mut a, mut b) = (offers(), store());
        stand_ins(&mut a, mc_core::fallback::VANILLA_LEVEL);
        stand_ins(&mut b, mc_core::fallback::VANILLA_LEVEL);
        let stand_in = i16::try_from(match mc_core::fallback::item_for(i32::from(ledger), 0, mc_core::fallback::VANILLA_LEVEL) {
            mc_core::fallback::ItemFor::As { id, .. } => id,
            _ => panic!("the Ledger item has a stand-in"),
        })
        .unwrap();
        assert_ne!(stand_in, ledger);
        assert_eq!(ids(&a), vec![388, stand_in, stand_in]);
        assert_eq!(ids(&b), vec![stand_in, 388]);
        let (mut a, mut b) = (offers(), store());
        stand_ins(&mut a, mc_core::fallback::sub_ceiling());
        stand_ins(&mut b, mc_core::fallback::sub_ceiling());
        assert_eq!(ids(&a), vec![388, ledger, ledger]);
        assert_eq!(ids(&b), vec![ledger, 388]);
    }

    #[test]
    fn a_stack_goes_over_the_wire_and_back() {
        let s = ItemStack::new(388, 24, 0);
        assert_eq!(wire_slot(&s), ch::WireSlot::new(388, 24, 0));
    }

    #[test]
    fn offers_carry_stock_and_tier() {
        let mut o = TradeOffer::new(ItemStack::new(388, 3, 0), Some(ItemStack::new(265, 1, 0)), ItemStack::new(276, 1, 0));
        o.uses = 2;
        o.max_uses = 3;
        let mut v = VoxVillager::fresh(3);
        v.prof = Prof::Weaponsmith;
        v.level = 3;
        let Message::Offers { window, entity, prof, level, offers } = offers_message(5, 77, &v, &[o.clone(), o]) else { panic!() };
        assert_eq!((window, entity, prof, level, offers.len()), (5, 77, 9, 3, 2));
        assert_eq!((offers[0].uses, offers[0].max, offers[0].tier), (2, 3, 0));
        assert_eq!((offers[0].a.id, offers[0].b.id, offers[0].r.id), (388, 265, 276));
        // the whole message fits the channel
        assert!(ch::encode(&offers_message(5, 77, &v, &vec![TradeOffer::new(ItemStack::new(388, 1, 0), None, ItemStack::new(1, 1, 0)); 64])).is_ok());
    }

    #[test]
    fn an_edit_comes_out_of_the_wire_ops() {
        assert_eq!(edit_of(ch::EDIT_RENAME, "  Oakvale "), Some(Edit::Rename("Oakvale".into())));
        assert_eq!(edit_of(ch::EDIT_INVITE_ONLY, "1"), Some(Edit::InviteOnly(true)));
        assert_eq!(edit_of(ch::EDIT_INVITE_ONLY, "0"), Some(Edit::InviteOnly(false)));
        assert_eq!(edit_of(ch::EDIT_LEAVE, ""), Some(Edit::Leave));
        assert_eq!(edit_of(99, ""), None);
        assert_eq!(parts_bits(mc_core::vox_ext::VoxParts::default()), 0xFF);
    }

    #[test]
    fn the_enter_title_is_throttled_per_village() {
        let mut t = EnterTracker::default();
        // outside: nothing; entering: once; standing inside: nothing
        assert!(!t.enter(None, 0));
        assert!(t.enter(Some(1), 100));
        assert!(!t.enter(Some(1), 120));
        // leaving and coming back within 5 minutes: no second title
        assert!(!t.enter(None, 200));
        assert!(!t.enter(Some(1), 400));
        // another village has its own clock
        assert!(t.enter(Some(2), 500));
        assert!(!t.enter(Some(1), 600), "village 1 again, still within 5 minutes");
        // after 5 minutes: shown again
        assert!(!t.enter(None, 100 + ENTER_COOLDOWN));
        assert!(t.enter(Some(1), 100 + ENTER_COOLDOWN));
        // the tick counter wrapping never panics
        assert!(!t.enter(None, i32::MAX));
        let _ = t.enter(Some(2), i32::MIN);
    }

    #[test]
    fn a_point_is_in_the_nearest_village_within_its_radius() {
        use mc_core::vox_ext::types::VoxVillage;
        let mk = |id, x, z, radius| VoxVillage { id, center: (x, 64, z), radius, ..VoxVillage::default() };
        assert_eq!(village_at(&[], 0.0, 0.0), None, "no villages");
        let vs = [mk(1, 0, 0, 20), mk(2, 50, 0, 20)];
        assert_eq!(village_at(&vs, 10.0, 0.0), Some(0));
        assert_eq!(village_at(&vs, 45.0, 0.0), Some(1), "nearest centre");
        assert_eq!(village_at(&vs, 200.0, 0.0), None, "outside");
        // an unset radius still reaches 32 blocks
        assert_eq!(village_at(&[mk(3, 0, 0, 0)], 30.0, 0.0), Some(0));
    }

    #[test]
    fn the_stores_message_lists_the_stores_inside_the_village_only() {
        use mc_core::vox_ext::types::VoxVillage;
        let mut w = World::new(true);
        let mut vox = mc_core::vox_ext::VoxWorld::new(std::sync::Arc::new(mc_core::vox_ext::VoxConfig::default()));
        vox.villages.push(VoxVillage { id: 4, center: (0, 64, 0), radius: 20, ..VoxVillage::default() });
        vox.stores.insert([3, 64, 2], mc_core::vox_ext::work::Store { prof: 8, items: vec![ItemStack::new(297, 5, 0)], fill: 0 });
        vox.stores.insert([900, 64, 0], mc_core::vox_ext::work::Store::new(1));
        w.vox = Some(Box::new(vox));
        let Some(Message::Stores { village, stores }) = stores_message(&w, 0) else { panic!("a Stores message") };
        assert_eq!(village, 4);
        assert_eq!(stores.len(), 1, "the far store is not this village's");
        assert_eq!((stores[0].prof, stores[0].items.len(), stores[0].items[0].count), (8, 1, 5));
        assert!(ch::encode(&Message::Stores { village, stores }).is_ok());
        assert!(stores_message(&w, 5).is_none(), "no such record");
        assert!(stores_message(&World::new(true), 0).is_none(), "no overhaul");
    }

    #[test]
    fn the_history_message_carries_the_chronicle_and_its_kinds_match_the_wire_codes() {
        use mc_core::vox_ext::chronicle as c;
        assert_eq!(
            [c::kind::DEATH, c::kind::TIER, c::kind::WEDDING, c::kind::BIRTH, c::kind::LEVEL_UP, c::kind::LEVEL_DOWN, c::kind::FUNERAL, c::kind::FEAST, c::kind::FESTIVAL, c::kind::CONQUEST],
            [ch::history::DEATH, ch::history::TIER, ch::history::WEDDING, ch::history::BIRTH, ch::history::LEVEL_UP, ch::history::LEVEL_DOWN, ch::history::FUNERAL, ch::history::FEAST, ch::history::FESTIVAL, ch::history::CONQUEST]
        );
        let cfg = mc_core::vox_ext::VoxConfig::default();
        let mut rec = mc_core::vox_ext::VoxVillage { id: 7, ..Default::default() };
        assert_eq!(history_message_of(&rec, &cfg), Some(Message::History { village: 7, rows: vec![] }), "an empty chronicle still shows the tab");
        for d in 0..70 {
            c::push(&mut rec.chronicle, c::plain_row(d, c::kind::FEAST));
        }
        rec.chronicle.push(c::death_row(70, 1, 3, c::cause::ZOMBIE));
        let Some(Message::History { village, rows }) = history_message_of(&rec, &cfg) else { panic!("a History message") };
        assert_eq!((village, rows.len(), rows.last().map(|r| (r.day, r.kind, r.arg2))), (7, ch::MAX_HISTORY, Some((70, ch::history::DEATH, 1 | (3 << 4)))));
        assert!(ch::encode(&Message::History { village, rows }).is_ok());
        let off = mc_core::vox_ext::VoxConfig { events_chronicle: false, ..cfg };
        assert!(history_message_of(&rec, &off).is_none());
    }

    #[test]
    fn the_happy_message_splits_the_happiness_and_adds_up() {
        use mc_core::vox_ext::{VoxConfig, VoxVillage};
        let cfg = VoxConfig::default();
        let input = happy::HappyInput { needs_avg: 0.76, adults: 17, guards: 2, guard_morale_avg: 41, mournings: 1, bell_reachable: true, garden_flowers: 5, families: 2, ..Default::default() };
        let total = happy::happiness(&input, &cfg).total_u8();
        let rec = VoxVillage { id: 6, happiness: total, happy_input: Some(input), ..Default::default() };
        let Some(Message::Happy { village, needs, needs_max, safety, leisure, rows }) = happy_message_of(&rec, &cfg) else { panic!("a Happy message") };
        assert_eq!(village, 6);
        assert_eq!(i32::from(needs) + i32::from(safety) + i32::from(leisure), total, "the three parts are the shown happiness");
        assert!(needs <= needs_max && safety <= 25 && leisure <= 25);
        assert!(rows.iter().any(|r| r.input == ch::happy_input::GUARDS && (r.have, r.want) == (2, 3)));
        assert!(rows.len() <= ch::MAX_HAPPY_ROWS && ch::encode(&Message::Happy { village, needs, needs_max, safety, leisure, rows }).is_ok());
        // no count yet (a loaded world before its first dawn): no message; switched off: none either
        assert!(happy_message_of(&VoxVillage { id: 1, ..Default::default() }, &cfg).is_none());
        let off = VoxConfig { ui_happy_parts: false, ..VoxConfig::default() };
        assert!(happy_message_of(&rec, &off).is_none());
    }

    #[test]
    fn the_ui_flags_follow_the_three_switches() {
        let mut c = mc_core::vox_ext::VoxConfig::default();
        assert_eq!(ui_flags(&c), ch::ui::NEED_HINTS | ch::ui::HAPPY_PARTS | ch::ui::PRICE | ch::ui::VILLAGE_WORK);
        c.ui_need_hints = false;
        c.ui_price_breakdown = false;
        assert_eq!(ui_flags(&c), ch::ui::HAPPY_PARTS | ch::ui::VILLAGE_WORK);
        c.ui_happy_parts = false;
        assert_eq!(ui_flags(&c), ch::ui::VILLAGE_WORK);
        // the Village Work switch rides on the same flags byte (the Hello byte is full)
        c.parts.work = false;
        assert_eq!(ui_flags(&c), 0);
    }

    #[test]
    fn the_price_message_carries_the_breakdown_rows_in_order() {
        use mc_core::vox_ext::types::VoxOffer;
        let cfg = mc_core::vox_ext::VoxConfig::default();
        let f = explain::price_factors(20, 50, Who::Stranger, &cfg);
        let offers = [
            VoxOffer { a: ItemStack::new(388, 10, 0), b: None, r: ItemStack::new(297, 1, 0), uses: 0, max: 5, tier: 1 },
            VoxOffer { a: ItemStack::new(296, 20, 0), b: None, r: ItemStack::new(388, 1, 0), uses: 0, max: 5, tier: 1 },
        ];
        let rows = explain::breakdowns(&offers, &f);
        let Some(Message::Price { window, entity, parts, rows: out }) = price_message_of(3, 77, &f, &rows, &cfg) else { panic!("a Price message") };
        assert_eq!((window, entity, parts.who, parts.stranger_pct), (3, 77, ch::who::STRANGER, 50));
        assert_eq!((parts.size_pct, parts.happy_pct), (20, -5));
        assert_eq!(out.len(), 2);
        for (o, b) in out.iter().zip(&rows) {
            let sum = i32::from(o.base) * 10 + i32::from(o.size) + i32::from(o.happy) + i32::from(o.clamp) + i32::from(o.stranger) + i32::from(o.defender);
            assert_eq!(sum, i32::from(o.shown) * 10, "the wire row adds up");
            assert_eq!(i32::from(o.shown), b.shown);
        }
        assert_eq!((out[0].mode, out[1].mode), (ch::price_mode::SELL, ch::price_mode::BUY));
        let off = mc_core::vox_ext::VoxConfig { ui_price_breakdown: false, ..Default::default() };
        assert!(price_message_of(3, 77, &f, &rows, &off).is_none());
        // a defender's discount (audit M2): the fee still reads +50 %, the discount is its own step
        let d = f.with_defender(0.8);
        let rows = explain::breakdowns(&offers, &d);
        let Some(Message::Price { parts, rows: out, .. }) = price_message_of(3, 77, &d, &rows, &cfg) else { panic!("a Price message") };
        assert_eq!((parts.stranger_pct, parts.defender_pct), (50, -20));
        for o in &out {
            let sum = i32::from(o.base) * 10 + i32::from(o.size) + i32::from(o.happy) + i32::from(o.clamp) + i32::from(o.stranger) + i32::from(o.defender);
            assert_eq!(sum, i32::from(o.shown) * 10, "the wire row adds up with the discount");
        }
        assert!(out[0].defender < 0, "{:?}", out[0]);
    }

    #[test]
    fn every_need_has_a_hint() {
        let v = VoxVillager::fresh(0);
        for n in Need::ALL {
            assert_ne!(default_hint(n, &v), ch::hint::NONE, "{n:?}");
        }
        let mut w = v.clone();
        w.job = Some([1, 2, 3]);
        assert_eq!((default_hint(Need::RoleBasic, &v), default_hint(Need::RoleBasic, &w)), (ch::hint::NO_WORKSTATION, ch::hint::WORK_AREA_TOO_SMALL));
    }
}
