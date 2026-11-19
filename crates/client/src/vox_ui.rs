//! VOX (the Balanced Villager Overhaul, `docs/extensions/villagers/PLAN.md` 2.3, 2.4, 6): the client's side of `MCRS|Vox`. Process-wide like `my_art` (one connection, one
//! screen at a time): the connection's handler feeds [`on_message`], the trading screen (`container_screens::trade_vox`) and the Ledger screen (`vox_ledger_screen`) read
//! what arrived, and what they ask for ([`pick`], [`edit`], [`inspect`]) waits in an outbox the connection sends ([`take_outbox`]). Nothing here is reached without the
//! server's Hello ([`active`]): a vanilla server (or one with the overhaul off) never sends it, and the vanilla trading screen stays.

use mc_core::item::ItemStack;
use mc_core::vox_ext::types::Prof;
use mc_net::vox_channel as ch;
use std::sync::Mutex;

/// One offer of the trading screen.
#[derive(Clone, Debug)]
pub struct Offer {
    pub a: ItemStack,
    pub b: Option<ItemStack>,
    pub r: ItemStack,
    pub uses: i32,
    pub max: i32,
    pub tier: u8,
}

impl Offer {
    pub fn sold_out(&self) -> bool {
        self.uses >= self.max
    }

    pub fn stock_left(&self) -> i32 {
        (self.max - self.uses).max(0)
    }
}

/// The offers of the open trader window.
#[derive(Clone, Debug, Default)]
pub struct Trader {
    pub window: i32,
    pub entity: i32,
    pub prof: u8,
    pub level: u8,
    pub offers: Vec<Offer>,
    /// Alpha 4 (A4-1): how each offer's price is made up (the Price message; one row per offer, same order); `None` when the server sent none.
    pub price: Option<PriceInfo>,
}

/// The Price message of the open trade window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceInfo {
    pub parts: ch::PriceParts,
    pub rows: Vec<ch::PriceRow>,
}

/// The Happy message: the happiness split and the inputs behind it (alpha 4, A4-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HappyInfo {
    pub village: i32,
    pub needs: u8,
    pub needs_max: u8,
    pub safety: u8,
    pub leisure: u8,
    pub rows: Vec<ch::HappyRow>,
}

impl HappyInfo {
    pub fn total(&self) -> i32 {
        i32::from(self.needs) + i32::from(self.safety) + i32::from(self.leisure)
    }
}

/// The needs panel of a villager and the village's numbers (the Needs message).
#[derive(Clone, Debug)]
pub struct NeedsInfo {
    pub entity: i32,
    pub progress: f32,
    pub days_next: u8,
    pub bad_days: u8,
    pub needs: Vec<ch::NeedRow>,
    /// 255: the villager's village has no record (the village block is not shown).
    pub happiness: u8,
    pub size_pct: i16,
    pub happy_pct: i16,
    pub mourn_pct: u8,
    pub mourn_days: u8,
    pub days_to_reroll: u8,
    pub supply_iron: i16,
    pub supply_diamond: i16,
}

/// The Ledger UI's village (the VillageInfo message).
#[derive(Clone, Debug, Default)]
pub struct VillageInfo {
    pub village: i32,
    pub role: u8,
    pub name: String,
    pub kingdom: String,
    pub kings: Vec<String>,
    pub members: Vec<String>,
    pub ledger: Option<[i32; 3]>,
    pub invite_only: bool,
    pub happiness: u8,
    pub population: i16,
    pub size_pct: i16,
    pub mourn_pct: u8,
    pub mourn_days: u8,
    pub guard_morale: i8,
    pub villagers: Vec<ch::VillagerRow>,
}

impl VillageInfo {
    pub fn is_king(&self) -> bool {
        self.role == ch::ROLE_KING
    }
}

/// The setup status of a Ledger that belongs to no village yet (the SetupStatus message).
#[derive(Clone, Debug, PartialEq)]
pub struct SetupInfo {
    pub pos: [i32; 3],
    pub inside: bool,
    pub village: i32,
    pub name: String,
    pub distance: i16,
    pub radius: i16,
    pub room: u8,
    pub floor: i16,
    pub consul: u8,
    pub free: i16,
}

/// The Ledger's Guards tab (the Guards message, alpha 2): the village's tier and coverage, its patrols and its guards.
#[derive(Clone, Debug, Default)]
pub struct GuardsInfo {
    pub village: i32,
    pub coverage: u8,
    pub tier: u8,
    /// The number of ring sectors of the village (counted from east towards south, as the server does).
    pub sectors: u8,
    pub patrols: Vec<ch::PatrolRow>,
    pub guards: Vec<ch::GuardRow>,
}

/// The Progress message of the open trader window (alpha 5, A5-7): the villager's trade XP between its level's bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressInfo {
    pub window: i32,
    pub entity: i32,
    pub xp: i32,
    pub from: i32,
    pub to: i32,
    /// The XP is full but a need of the next level is unmet: the bar shows a lock.
    pub locked: bool,
    pub needs: Vec<ch::ProgressNeed>,
}

impl ProgressInfo {
    /// How far the bar is filled, 0 to 1 (1 when the level has no further XP).
    pub fn fraction(&self) -> f32 {
        let span = self.to - self.from;
        if span <= 0 {
            1.0
        } else {
            ((self.xp - self.from) as f32 / span as f32).clamp(0.0, 1.0)
        }
    }
}

/// The last Stores message (alpha 5, A5-7): the village's workstation stores (the Economy tab) or the open trader's own station store (the trade screen's Village tab).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoresInfo {
    pub village: i32,
    pub stores: Vec<ch::StoreRow>,
}

#[derive(Default)]
struct State {
    progress: Option<ProgressInfo>,
    stores: Option<StoresInfo>,
    guards: Option<GuardsInfo>,
    titles: Vec<String>,
    active: bool,
    trader: Option<Trader>,
    needs: Option<NeedsInfo>,
    happy: Option<HappyInfo>,
    /// The last History message: (village, the chronicle, oldest first).
    history: Option<(i32, Vec<ch::HistoryRow>)>,
    ui_flags: u8,
    village: Option<VillageInfo>,
    open_ledger: bool,
    /// Whether a Ledger screen is on the screen stack (the game sets it every frame): a VillageRefresh only updates an open one.
    ledger_open: bool,
    /// The last SetupStatus (a VillageInfo clears it: the Ledger is set up), and whether it is new and the setup screen is to open.
    setup: Option<SetupInfo>,
    open_setup: bool,
    /// VOX-UI: the last Station message, and whether its screen is to open.
    station: Option<StationInfo>,
    open_station: bool,
    outbox: Vec<Vec<u8>>,
}

static STATE: Mutex<State> = Mutex::new(State { progress: None, stores: None, guards: None, titles: Vec::new(), active: false, trader: None, needs: None, happy: None, history: None, ui_flags: 0, village: None, open_ledger: false, ledger_open: false, setup: None, open_setup: false, station: None, open_station: false, outbox: Vec::new() });

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

/// A new connection (or a world change): everything the last one said is forgotten.
pub fn new_connection() {
    with(|s| *s = State::default());
}

/// Whether the server said Hello: it has the overhaul on and this client has the 1.14 style screens.
pub fn active() -> bool {
    with(|s| s.active)
}

/// The Offers of the trader window that is open (or was opened last).
pub fn trader() -> Option<Trader> {
    with(|s| s.trader.clone())
}

/// The last Needs message.
pub fn needs() -> Option<NeedsInfo> {
    with(|s| s.needs.clone())
}

/// The trading screen closed: its offers and needs are forgotten (the next window gets its own).
pub fn clear_trade() {
    with(|s| {
        s.trader = None;
        s.needs = None;
        s.happy = None;
        s.progress = None;
        s.stores = None;
    });
}

/// The last Progress message (the XP bar of the open trader window).
pub fn progress() -> Option<ProgressInfo> {
    with(|s| s.progress.clone())
}

/// The last Stores message.
pub fn stores() -> Option<StoresInfo> {
    with(|s| s.stores.clone())
}

/// The Ledger's Economy tab asks for the village's stores (the server answers for the village whose Ledger UI is open).
pub fn ask_stores() {
    queue(&ch::Message::Ask { what: ch::ask::STORES });
}

/// Whether the server has the need tooltips on (its `Ui` message; none from an older server).
pub fn need_hints_on() -> bool {
    with(|s| s.ui_flags & ch::ui::NEED_HINTS != 0)
}

/// Whether the server runs the Village Work switch (the Economy tab and the station store make sense; none from an older server).
pub fn village_work_on() -> bool {
    with(|s| s.ui_flags & ch::ui::VILLAGE_WORK != 0)
}

/// The last Happy message (the happiness split of the village the last Ledger or trade window was about).
pub fn happy() -> Option<HappyInfo> {
    with(|s| s.happy.clone())
}

/// The last History message of the village `village` (its chronicle, oldest first); `None` when the server sent none for it (older server, `events.chronicle` off).
pub fn history(village: i32) -> Option<Vec<ch::HistoryRow>> {
    with(|s| s.history.as_ref().filter(|(v, _)| *v == village).map(|(_, r)| r.clone()))
}

/// The line of a chronicle row: "Day 41: a Journeyman Farmer died (zombie)". Never names the village's heart or a villager.
pub fn history_text(r: &ch::HistoryRow) -> String {
    use ch::history as h;
    use mc_core::vox_ext::chronicle as c;
    use mc_core::vox_ext::types::{tier, LEVEL_NAMES};
    let article = |s: &str| if s.starts_with(['A', 'E', 'I', 'O', 'U']) { format!("an {s}") } else { format!("a {s}") };
    let prof = Prof::from_id(r.arg).filter(|p| *p != Prof::Unemployed).map(|p| p.name());
    let level = |l: u8| LEVEL_NAMES.get(usize::from(l).wrapping_sub(1)).copied().unwrap_or("Novice");
    let what = match r.kind {
        h::DEATH => {
            let row = c::Row { day: r.day, kind: r.kind, arg: r.arg, arg2: r.arg2 };
            let who = match (prof, c::death_level(&row)) {
                (Some(p), l @ 1..=5) => format!("{} {p}", level(l)),
                (Some(p), _) => p.to_string(),
                _ => "villager".to_string(),
            };
            let by = match c::death_cause(&row) {
                c::cause::ZOMBIE => " (zombie)",
                c::cause::PLAYER => " (a player)",
                c::cause::FALL => " (a fall)",
                c::cause::FIRE => " (fire)",
                c::cause::DROWNING => " (drowning)",
                _ => "",
            };
            format!("{} died{by}", article(&who))
        }
        h::TIER => format!("now {}", article(tier::name(r.arg))),
        h::WEDDING => "a wedding".to_string(),
        h::BIRTH => "a child was born".to_string(),
        h::LEVEL_UP => format!("{} reached {}", article(prof.unwrap_or("villager")), level(r.arg2)),
        h::LEVEL_DOWN => format!("{} fell back to {}", article(prof.unwrap_or("villager")), level(r.arg2.saturating_sub(1).max(1))),
        h::FUNERAL => "a funeral".to_string(),
        h::FEAST => "a feast".to_string(),
        h::FESTIVAL => "a festival".to_string(),
        h::CONQUEST => "a hostile village was conquered".to_string(),
        _ => "something happened".to_string(),
    };
    format!("Day {}: {what}", r.day)
}

/// The last VillageInfo.
pub fn village() -> Option<VillageInfo> {
    with(|s| s.village.clone())
}

/// The last Guards message (the Ledger's Guards tab).
pub fn guards() -> Option<GuardsInfo> {
    with(|s| s.guards.clone())
}

/// The screen titles that arrived (tier-up, conquest) and have not been shown yet.
pub fn take_titles() -> Vec<String> {
    with(|s| std::mem::take(&mut s.titles))
}

/// Sends a message built by a screen (the Guards tab's edits).
pub fn send(m: &ch::Message) {
    queue(m);
}

/// Whether a VillageInfo arrived that the game should show as the Ledger screen (taken once).
pub fn take_open_ledger() -> bool {
    with(|s| std::mem::take(&mut s.open_ledger))
}

/// The game says whether a Ledger screen is open (every frame). A VillageRefresh (an edit's answer, somebody else's edit) updates the village only while one is, and
/// never opens one: an answer that comes in after Esc is dropped.
pub fn set_ledger_open(open: bool) {
    with(|s| s.ledger_open = open);
}

/// The setup status of the Ledger the setup screen shows (None: none yet, or the Ledger has been set up since).
pub fn setup() -> Option<SetupInfo> {
    with(|s| s.setup.clone())
}

/// Whether a SetupStatus arrived that the game should show as the setup screen (taken once).
pub fn take_open_setup() -> bool {
    with(|s| std::mem::take(&mut s.open_setup))
}

/// VOX-UI: the workstation screen's data (the Station message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StationInfo {
    pub pos: [i32; 3],
    pub prof: u8,
    /// The villager working there: (level, trade XP).
    pub worker: Option<(u8, i32)>,
    pub unknown: bool,
    pub store: Vec<ch::StoreItem>,
    pub reqs: Vec<ch::StationReq>,
}

/// The last Station message.
pub fn station() -> Option<StationInfo> {
    with(|s| s.station.clone())
}

/// Whether a Station message arrived that the game should show as the workstation screen (taken once).
pub fn take_open_station() -> bool {
    with(|s| std::mem::take(&mut s.open_station))
}

/// Whether the server answers a right-click on a function-less workstation with its screen (its `Ui` flag): the client then takes such a click as the block's
/// use and places nothing in its own world.
pub fn station_screens() -> bool {
    with(|s| s.active && s.ui_flags & ch::ui::STATION != 0)
}

/// VOX-UI menu scenes: the workstation screen's data without a server.
pub fn scene_station(info: StationInfo) {
    with(|s| s.station = Some(info));
}

/// The setup screen closed: its status is forgotten (a late answer is dropped, the next use of a Ledger opens the screen again).
pub fn clear_setup() {
    with(|s| s.setup = None);
}

/// The open setup screen asks the server for a fresh status of the Ledger at `pos`.
pub fn ask_setup(pos: [i32; 3]) {
    queue(&ch::Message::SetupAsk { x: pos[0], y: pos[1], z: pos[2] });
}

/// The messages to send now (the connection writes them as `MCRS|Vox` payloads).
pub fn take_outbox() -> Vec<Vec<u8>> {
    with(|s| std::mem::take(&mut s.outbox))
}

fn queue(m: &ch::Message) {
    if let Ok(d) = ch::encode(m) {
        with(|s| {
            if s.outbox.len() < 64 {
                s.outbox.push(d);
            }
        });
    }
}

/// Click-to-fill: the offer `index` of the window.
pub fn pick(window: i32, index: usize) {
    queue(&pick_message(window, index));
}

/// The Pick message of offer `index` (an index past a byte is clamped; the server ignores an offer it does not have).
pub fn pick_message(window: i32, index: usize) -> ch::Message {
    ch::Message::Pick { window: window as i8, offer: index.min(255) as u8 }
}

/// A Ledger edit (`ch::EDIT_*`).
pub fn edit(village: i32, op: u8, text: &str) {
    queue(&ch::Message::VillageEdit { village, op, text: text.to_string() });
}

/// Asks for the needs of a villager of the Ledger's list.
pub fn inspect(entity: i32) {
    queue(&ch::Message::Inspect { entity });
}

fn stack_of(s: &ch::WireSlot) -> Option<ItemStack> {
    if s.is_empty() {
        return None;
    }
    let bytes = s.to_vanilla();
    let item = mc_net::In::new(&bytes).item().ok()?;
    crate::net_client::entities::stack_of(&item)
}

/// A message of the server. Anything that does not decode is ignored (the screens then show the vanilla list).
pub fn on_message(data: &[u8]) {
    let Ok(m) = ch::decode(data) else { return };
    with(|s| match m {
        ch::Message::Hello { .. } => s.active = true,
        ch::Message::Offers { window, entity, prof, level, offers } => {
            let offers = offers
                .iter()
                .filter_map(|o| Some(Offer { a: stack_of(&o.a)?, b: stack_of(&o.b), r: stack_of(&o.r)?, uses: i32::from(o.uses), max: i32::from(o.max), tier: o.tier }))
                .collect();
            // (a refresh of the same window keeps its XP bar, store and village split; another window's or villager's are dropped: the village tab of a trader outside any
            // village is sent no Happy and no Stores, and must not show the last Ledger's)
            if s.trader.as_ref().is_none_or(|t| t.window != i32::from(window) || t.entity != entity) {
                s.happy = None;
                s.progress = None;
                s.stores = None;
            }
            if s.progress.as_ref().is_some_and(|p| p.entity != entity) {
                s.progress = None;
                s.stores = None;
            }
            s.trader = Some(Trader { window: i32::from(window), entity, prof, level, offers, price: None });
        }
        ch::Message::Needs { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond } => {
            s.needs = Some(NeedsInfo { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond });
        }
        ch::Message::VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers } => {
            // (the answer to an edit refreshes the open screen; a new village opens it)
            s.open_ledger = true;
            s.setup = None;
            s.village = Some(VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers });
        }
        ch::Message::VillageRefresh(info) => {
            // (sync audit 1116: only an open Ledger of this very village is updated, and none is opened)
            if let ch::Message::VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers } = *info {
                if s.ledger_open && s.village.as_ref().is_some_and(|v| v.village == village) {
                    s.village = Some(VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers });
                }
            }
        }
        ch::Message::Ui { flags } => s.ui_flags = flags,
        ch::Message::SetupStatus { x, y, z, reply, inside, village, name, distance, radius, room, floor, consul, free } => {
            // (the Ledger was used: the screen opens. The answer to an ask only refreshes the open screen's Ledger: one that arrives after the screen closed is dropped)
            let pos = [x, y, z];
            if reply && s.setup.as_ref().is_none_or(|o| o.pos != pos) {
                return;
            }
            s.open_setup = !reply;
            s.setup = Some(SetupInfo { pos, inside, village, name, distance, radius, room, floor, consul, free });
        }
        ch::Message::History { village, rows } => s.history = Some((village, rows)),
        ch::Message::Happy { village, needs, needs_max, safety, leisure, rows } => s.happy = Some(HappyInfo { village, needs, needs_max, safety, leisure, rows }),
        ch::Message::Price { window, entity, parts, rows } => {
            // (only for the window it was sent for, and only when it has one row for each offer the screen shows)
            if let Some(t) = s.trader.as_mut().filter(|t| t.window == i32::from(window) && t.entity == entity && t.offers.len() == rows.len()) {
                t.price = Some(PriceInfo { parts, rows });
            }
        }
        ch::Message::Guards { village, coverage, tier, sectors, patrols, guards } => s.guards = Some(GuardsInfo { village, coverage, tier, sectors, patrols, guards }),
        ch::Message::Title { kind, tier, name } => {
            if s.titles.len() < 8 {
                s.titles.push(crate::vox_show::title_text(kind, tier, &name));
            }
        }
        ch::Message::Progress { window, entity, xp, from, to, locked, needs } => s.progress = Some(ProgressInfo { window: i32::from(window), entity, xp, from, to, locked, needs }),
        ch::Message::Stores { village, stores } => s.stores = Some(StoresInfo { village, stores }),
        // (VOX-UI: a right-click on a workstation: its screen opens)
        ch::Message::Station { x, y, z, prof, worker_level, worker_xp, unknown, store, reqs } => {
            s.station = Some(StationInfo { pos: [x, y, z], prof, worker: (worker_level > 0).then_some((worker_level, worker_xp)), unknown, store, reqs });
            s.open_station = true;
        }
        // (Ask is the client's own request)
        ch::Message::Pick { .. } | ch::Message::VillageEdit { .. } | ch::Message::Inspect { .. } | ch::Message::PatrolEdit { .. } | ch::Message::SetupAsk { .. } | ch::Message::Ask { .. } => {}
    });
}

/// The short name of a need (the panel's row).
pub fn need_name(code: u8) -> &'static str {
    match code {
        0 => "Bed",
        1 => "Space",
        2 => "Decor",
        3 => "Food",
        4 => "Company",
        5 => "Freedom",
        6 => "Work",
        7 => "Advanced work",
        8 => "Morale",
        9 => "Way out",
        10 => "Family",
        _ => "?",
    }
}

/// The hint line of a needs row, in vanilla's wording ("Home too small: 9/12 floor per bed").
pub fn hint_text(row: &ch::NeedRow) -> String {
    let numbers = |text: &str| if row.want > 0 { format!("{text}: {}/{}", row.have, row.want) } else { text.to_string() };
    match row.hint {
        ch::hint::NONE => String::new(),
        ch::hint::NO_BED => "No bed of its own".to_string(),
        ch::hint::HOME_TOO_SMALL => numbers("Home too small"),
        ch::hint::NOT_IN_ROOM => "Its bed is not in a room".to_string(),
        ch::hint::NOT_ENOUGH_DECOR => numbers("Home needs more decoration"),
        ch::hint::NO_FOOD => numbers("Not enough food"),
        ch::hint::NOT_AT_BELL => "Couldn't reach the bell".to_string(),
        ch::hint::FEW_BEDS => "No spare bed for a family".to_string(),
        ch::hint::NO_WAY_OUT => "No way out of the village".to_string(),
        ch::hint::NO_WORKSTATION => "Needs a workstation".to_string(),
        ch::hint::WORK_AREA_TOO_SMALL => numbers("Work area lacks what the job needs"),
        ch::hint::COULD_NOT_REACH_WORKSTATION => "Couldn't reach its workstation".to_string(),
        ch::hint::GUARD_MORALE_LOW => "Morale is low: guards need to hunt".to_string(),
        ch::hint::LEVEL_WARNING => match row.have {
            1 => "Warning: 1 day before losing a level".to_string(),
            n => format!("Warning: {n} days before losing a level"),
        },
        // (alpha 2)
        ch::hint::BARRACKS => numbers("No barracks bed (a roofed room with beds)"),
        ch::hint::FORGE => "No forge nearby (an anvil and a furnace)".to_string(),
        ch::hint::BELL_CHEST => "No chest with food by the bell".to_string(),
        ch::hint::COULD_NOT_REACH_BED => "Couldn't reach its bed".to_string(),
        _ => "Not met".to_string(),
    }
}

/// What to do about a need that is not met, in vanilla's plain wording (the tooltip's second line; the exact numbers come from the hint).
pub fn need_fix(code: u8) -> &'static str {
    match code {
        0 => "Give it a bed of its own: place a free bed in a roofed room.",
        1 => "Give its home more floor: about 12 floor cells per bed (3 by 4, 3 high).",
        2 => "Decorate its home: carpets, pots, paintings, windows, lights, furniture, a jukebox.",
        3 => "Put more food in its reach: bread, meat, fish, vegetables or a chest at the bell.",
        4 => "Let it meet others: other villagers near the bell at gathering time, and other beds close by.",
        5 => "Open a way between its bed, workstation and the bell: no walled-in house.",
        6 => "Give it a workstation within reach and what its job wants in the work area.",
        7 => "Improve its work area: more of what the job needs, and a better workstation.",
        8 => "Keep the guards fed and safe: kill hostile mobs near the village at night.",
        9 => "Leave a way out of the village for the patrol.",
        10 => "Add spare beds in the village so the families can grow.",
        _ => "",
    }
}

/// The tooltip of a need mark: the need's name with its state, what is missing (the villager's own hint when the server has told it) and how to fix it.
/// `row` is the villager's Needs row, when the Needs message of that villager is here; `met` is what the mark shows. Colours are vanilla's text codes.
pub fn need_tooltip(code: u8, met: bool, row: Option<&ch::NeedRow>) -> Vec<String> {
    let name = need_name(code);
    let warn = row.is_some_and(|r| r.state == 3);
    let mut lines = vec![if met && !warn {
        format!("\u{a7}a{name}: met")
    } else if warn {
        format!("\u{a7}6{name}: at risk")
    } else {
        format!("\u{a7}c{name}: missing")
    }];
    if let Some(r) = row {
        let hint = hint_text(r);
        if !hint.is_empty() {
            lines.push(format!("\u{a7}7{hint}"));
        }
    }
    if !met || warn {
        let fix = need_fix(code);
        if !fix.is_empty() {
            lines.push(format!("\u{a7}7{fix}"));
        }
    }
    lines
}

/// The text of one input of the happiness and whether it is where it should be.
pub fn happy_row_text(r: &ch::HappyRow) -> (String, bool) {
    use ch::happy_input as i;
    let yes = |b: i16| if b > 0 { "yes" } else { "no" };
    let (have, want) = (r.have, r.want);
    match r.input {
        i::NEEDS_MET => (format!("Needs met: {have} %"), have >= want),
        i::GUARDS => (format!("Guards: {have} of {want} wanted"), have >= want),
        i::GUARD_MORALE => (format!("Guard morale: {have} ({want} wanted)"), have >= want),
        i::GOLEM => (format!("Iron golem (no guards): {}", yes(have)), have >= want),
        i::COVERAGE => (format!("Patrol coverage: {have} %"), have >= want),
        i::ATTACKS => (format!("Attacks on villagers: {have}"), have == 0),
        i::MOURNING => (format!("Mourning: {have}"), have == 0),
        i::BELL => (format!("Bell reachable: {}", yes(have)), have >= want),
        i::DECORATED_HOMES => (format!("Well-decorated homes: {have} %"), have >= want),
        i::JUKEBOX => (format!("Jukebox played: {}", yes(have)), have >= want),
        i::GARDEN => (format!("Flowers by the bell: {have} of {want}"), have >= want),
        i::FAMILIES => (format!("Families: {have} of {want}"), have >= want),
        i::NITWITS => (format!("Nitwits at the bell: {have} of {want}"), have >= want),
        i::CLOTHING => (format!("Leatherworker level: {have} of {want}"), have >= want),
        i::FEAST => (format!("Feast: {}", yes(have)), have >= want),
        _ => ("?".to_string(), true),
    }
}

/// The tooltip of the happiness line: each part with its points, under it the inputs (green where they are as wanted, red where they are not).
pub fn happy_tooltip(h: &HappyInfo) -> Vec<String> {
    let mut lines = Vec::new();
    for (part, name, points, max) in [(ch::part::NEEDS, "Needs", h.needs, h.needs_max), (ch::part::SAFETY, "Safety", h.safety, 25), (ch::part::LEISURE, "Leisure", h.leisure, 25)] {
        lines.push(format!("\u{a7}e{name} {points}/{max}"));
        for r in h.rows.iter().filter(|r| r.part == part) {
            let (text, ok) = happy_row_text(r);
            lines.push(format!("{}{text}", if ok { "\u{a7}a" } else { "\u{a7}c" }));
        }
    }
    lines
}

/// The steps of a price as `(label, tenths)`: the base, then every factor that changed it, so the tenths add up to the price the offer asks (x10).
pub fn price_steps(parts: &ch::PriceParts, r: &ch::PriceRow) -> Vec<(String, i32)> {
    let mut v = vec![("Base".to_string(), i32::from(r.base) * 10)];
    let pay_fee = parts.who != ch::who::MEMBER;
    let fee_label = match parts.who {
        ch::who::NO_LEDGER => format!("Stranger fee, no Ledger ({:+} %)", parts.stranger_pct),
        ch::who::NO_VILLAGE => format!("Stranger fee, no village ({:+} %)", parts.stranger_pct),
        _ => format!("Stranger fee ({:+} %)", parts.stranger_pct),
    };
    let steps = [
        (format!("Village size ({:+} %)", parts.size_pct), i32::from(r.size)),
        (format!("Happiness ({:+} %)", parts.happy_pct), i32::from(r.happy)),
        ("Price limit".to_string(), i32::from(r.clamp)),
        (if pay_fee { fee_label } else { "Rounding".to_string() }, i32::from(r.stranger)),
        // (audit M2) a defender's discount after the fee, carrying the rounding when it is there
        (format!("Defender discount ({:+} %)", parts.defender_pct), i32::from(r.defender)),
    ];
    v.extend(steps.into_iter().filter(|(_, t)| *t != 0));
    v
}

/// A tenth value as "12" or "1.2" (signed when `signed`).
fn tenths(t: i32, signed: bool) -> String {
    let sign = if t < 0 { "-" } else if signed { "+" } else { "" };
    let a = t.abs();
    if a % 10 == 0 { format!("{sign}{}", a / 10) } else { format!("{sign}{}.{}", a / 10, a % 10) }
}

/// The price tooltip lines of an offer: what the player pays (or gets), then the steps and the total.
pub fn price_lines(parts: &ch::PriceParts, r: &ch::PriceRow) -> Vec<String> {
    let head = match r.mode {
        ch::price_mode::BUY => format!("\u{a7}7You give {} for 1 emerald", r.shown),
        ch::price_mode::SCALED => format!("\u{a7}7You get {}", r.shown),
        _ => format!("\u{a7}7Price: {}", r.shown),
    };
    let mut lines = vec![head];
    for (i, (label, t)) in price_steps(parts, r).iter().enumerate() {
        lines.push(format!("\u{a7}8  {} {label}", tenths(*t, i > 0)));
    }
    lines
}

/// The tier word of the Ledger's header ("Town"); empty when the Guards message of this village has not arrived.
pub fn tier_word(village: i32) -> &'static str {
    guards().filter(|g| g.village == village).map_or("", |g| mc_core::vox_ext::types::tier::name(g.tier))
}

/// The name of a guard rank.
pub fn rank_name(rank: u8) -> &'static str {
    match rank {
        3 => "Centurion",
        2 => "Optio",
        1 => "Legionary",
        _ => "Recruit",
    }
}

/// "Journeyman Librarian".
pub fn title(prof: u8, level: u8) -> String {
    Prof::from_id(prof).map_or_else(|| "Villager".to_string(), |p| mc_core::vox_ext::view::title(p, i32::from(level)))
}

/// The line under the title: when the next level comes, or the warning of losing one.
pub fn progress_line(n: &NeedsInfo, level: u8) -> String {
    if n.bad_days > 0 && level > 1 {
        let left = n.needs.iter().find(|r| r.hint == ch::hint::LEVEL_WARNING).map_or(0, |r| r.have);
        return if left > 0 { format!("{left} day{} left before losing a level", if left == 1 { "" } else { "s" }) } else { "Unmet needs".to_string() };
    }
    if level >= 5 {
        return "Highest level".to_string();
    }
    if n.days_next == 0 {
        return String::new();
    }
    format!("Next level in {} day{}", n.days_next, if n.days_next == 1 { "" } else { "s" })
}

/// The needs of a Ledger row's bit field, as (name, met) pairs for the needs the villager can have (a row only says met or not).
pub fn bits_met(bits: u16, code: u8) -> bool {
    bits & (1 << code) != 0
}

/// A sample village in the state (`--open vox:ledger[:tab]`, `--open vox:setup`: the screens drawn without a server, for screenshots). Prof ids: 1 farmer, 5 librarian, 8
/// weaponsmith, 15 guard; the need bits have a few unmet.
pub fn install_demo() {
    let row = |entity, prof, level, days_next, bad_days, need_bits| ch::VillagerRow { entity, prof, level, days_next, bad_days, need_bits };
    let all = 0b111_1111_1111u16;
    let villagers = vec![
        row(1, 1, 3, 2, 0, all),
        row(2, 5, 2, 4, 0, all & !0b100),
        row(3, 8, 4, 1, 2, all & !0b1011),
        row(4, 15, 2, 0, 0, all & !0b1_0000_0000),
        row(5, 3, 1, 3, 0, all & !0b110000),
        row(6, 2, 5, 0, 0, all),
        row(7, 6, 1, 1, 0, 0b101),
        row(8, 4, 2, 2, 0, all),
    ];
    let happy = HappyInfo {
        village: 1,
        needs: 34,
        needs_max: 50,
        safety: 17,
        leisure: 11,
        rows: vec![
            ch::HappyRow { part: ch::part::NEEDS, input: ch::happy_input::NEEDS_MET, have: 68, want: 100 },
            ch::HappyRow { part: ch::part::SAFETY, input: ch::happy_input::GUARDS, have: 4, want: 6 },
            ch::HappyRow { part: ch::part::SAFETY, input: ch::happy_input::COVERAGE, have: 80, want: 100 },
            ch::HappyRow { part: ch::part::SAFETY, input: ch::happy_input::ATTACKS, have: 0, want: 0 },
            ch::HappyRow { part: ch::part::LEISURE, input: ch::happy_input::BELL, have: 1, want: 1 },
            ch::HappyRow { part: ch::part::LEISURE, input: ch::happy_input::JUKEBOX, have: 0, want: 1 },
            ch::HappyRow { part: ch::part::LEISURE, input: ch::happy_input::GARDEN, have: 3, want: 6 },
        ],
    };
    let guards = GuardsInfo {
        village: 1,
        coverage: 80,
        tier: 1,
        sectors: 4,
        patrols: vec![ch::PatrolRow { id: 1, name: "I Century".into(), pin: 0, sector: 2 }],
        guards: vec![
            ch::GuardRow { entity: 4, rank: 3, merit: 120, form: 2, morale: 74, patrol: 1, level: 3, armour: 2, weapon: 2, billeted: true },
            ch::GuardRow { entity: 9, rank: 1, merit: 12, form: 0, morale: 60, patrol: 1, level: 1, armour: 0, weapon: 0, billeted: false },
        ],
    };
    let history = (1..=14).map(|d| ch::HistoryRow { day: d * 3, kind: if d % 3 == 0 { ch::history::BIRTH } else { ch::history::LEVEL_UP }, arg: 5, arg2: 2 }).collect();
    let stores = vec![
        ch::StoreRow { x: 4, y: 64, z: 3, prof: 1, carrying: true, items: vec![ch::StoreItem { item: 297, damage: 0, count: 12 }, ch::StoreItem { item: 296, damage: 0, count: 40 }] },
        ch::StoreRow { x: 8, y: 64, z: -2, prof: 8, carrying: false, items: vec![ch::StoreItem { item: 307, damage: 0, count: 1 }, ch::StoreItem { item: 267, damage: 0, count: 1 }] },
        ch::StoreRow { x: -5, y: 64, z: 9, prof: 5, carrying: false, items: vec![] },
    ];
    with(|s| {
        s.active = true;
        s.ui_flags = ch::ui::NEED_HINTS | ch::ui::HAPPY_PARTS | ch::ui::PRICE | ch::ui::VILLAGE_WORK;
        s.village = Some(VillageInfo {
            village: 1,
            role: ch::ROLE_KING,
            name: "Oakvale".into(),
            kingdom: "Westmark".into(),
            kings: vec!["Alex".into(), "Steve".into()],
            members: vec!["Herobrine".into(), "Notch".into(), "Jeb".into()],
            ledger: Some([12, 64, -3]),
            invite_only: false,
            happiness: 62,
            population: 24,
            size_pct: 8,
            mourn_pct: 20,
            mourn_days: 3,
            guard_morale: 74,
            villagers,
        });
        s.happy = Some(happy);
        s.guards = Some(guards);
        s.history = Some((1, history));
        s.stores = Some(StoresInfo { village: 1, stores });
        s.setup = Some(SetupInfo { pos: [12, 64, -3], inside: true, village: 1, name: "Oakvale".into(), distance: 14, radius: 24, room: ch::setup_room::TOO_SMALL, floor: 31, consul: ch::setup_consul::FREE, free: 2 });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is process-wide: the tests that touch it take turns.
    static LOCK: Mutex<()> = Mutex::new(());

    fn row(hint: u8, have: i16, want: i16) -> ch::NeedRow {
        ch::NeedRow { need: 1, state: 1, hint, have, want }
    }

    #[test]
    fn hints_read_like_the_plan() {
        assert_eq!(hint_text(&row(ch::hint::HOME_TOO_SMALL, 9, 12)), "Home too small: 9/12");
        assert_eq!(hint_text(&row(ch::hint::HOME_TOO_SMALL, 0, 0)), "Home too small");
        assert_eq!(hint_text(&row(ch::hint::NO_WORKSTATION, 0, 0)), "Needs a workstation");
        assert_eq!(hint_text(&row(ch::hint::LEVEL_WARNING, 2, 0)), "Warning: 2 days before losing a level");
        assert_eq!(hint_text(&row(ch::hint::NONE, 0, 0)), "");
        assert_eq!(hint_text(&row(200, 0, 0)), "Not met");
    }

    #[test]
    fn the_chronicle_reads_like_the_proposal_and_never_names_the_heart() {
        use ch::history as h;
        let row = |kind, arg, arg2| ch::HistoryRow { day: 41, kind, arg, arg2 };
        assert_eq!(history_text(&row(h::DEATH, 1, 1 | (3 << 4))), "Day 41: a Journeyman Farmer died (zombie)");
        assert_eq!(history_text(&row(h::DEATH, 5, 0)), "Day 41: a Librarian died");
        assert_eq!(history_text(&row(h::DEATH, 0, 0)), "Day 41: a villager died");
        assert_eq!(history_text(&row(h::TIER, 2, 0)), "Day 41: now a Town");
        assert_eq!(history_text(&row(h::TIER, 0, 0)), "Day 41: now a Hamlet");
        assert_eq!(history_text(&row(h::WEDDING, 0, 0)), "Day 41: a wedding");
        assert_eq!(history_text(&row(h::LEVEL_UP, 1, 4)), "Day 41: a Farmer reached Expert");
        assert_eq!(history_text(&row(h::LEVEL_DOWN, 8, 3)), "Day 41: an Armorer fell back to Apprentice");
        for k in 0..=12u8 {
            let t = history_text(&row(k, 1, 0)).to_lowercase();
            assert!(t.starts_with("day 41: ") && !t.contains("bell"), "{t}");
        }
    }

    fn sample_happy() -> HappyInfo {
        HappyInfo {
            village: 3,
            needs: 38,
            needs_max: 50,
            safety: 15,
            leisure: 9,
            rows: vec![
                ch::HappyRow { part: ch::part::NEEDS, input: ch::happy_input::NEEDS_MET, have: 76, want: 100 },
                ch::HappyRow { part: ch::part::SAFETY, input: ch::happy_input::GUARDS, have: 2, want: 3 },
                ch::HappyRow { part: ch::part::SAFETY, input: ch::happy_input::ATTACKS, have: 0, want: 0 },
                ch::HappyRow { part: ch::part::LEISURE, input: ch::happy_input::JUKEBOX, have: 0, want: 1 },
            ],
        }
    }

    #[test]
    fn the_happiness_line_names_its_three_parts_and_they_add_up() {
        let h = sample_happy();
        assert_eq!(h.total(), 62);
        let tip = happy_tooltip(&h);
        assert_eq!(tip[0], "\u{a7}eNeeds 38/50");
        assert!(tip.contains(&"\u{a7}cGuards: 2 of 3 wanted".to_string()), "{tip:?}");
        assert!(tip.contains(&"\u{a7}aAttacks on villagers: 0".to_string()));
        assert!(tip.contains(&"\u{a7}cJukebox played: no".to_string()));
        assert!(tip.contains(&"\u{a7}eLeisure 9/25".to_string()));
        // every input code has a text
        for code in 0..=14u8 {
            assert_ne!(happy_row_text(&ch::HappyRow { part: 0, input: code, have: 1, want: 1 }).0, "?", "{code}");
        }
    }

    #[test]
    fn a_need_tooltip_says_the_state_what_is_missing_and_how_to_fix_it() {
        // met: one line
        assert_eq!(need_tooltip(0, true, None), vec!["\u{a7}aBed: met".to_string()]);
        // missing, no hint known (a villager of the list): the name and the fix
        let t = need_tooltip(3, false, None);
        assert_eq!(t[0], "\u{a7}cFood: missing");
        assert!(t[1].contains("more food"), "{t:?}");
        assert_eq!(t.len(), 2);
        // missing with the villager's own hint: state, hint, fix
        let r = ch::NeedRow { need: 1, state: 1, hint: ch::hint::HOME_TOO_SMALL, have: 9, want: 12 };
        let t = need_tooltip(1, false, Some(&r));
        assert_eq!(&t[..2], &["\u{a7}cSpace: missing".to_string(), "\u{a7}7Home too small: 9/12".to_string()]);
        assert_eq!(t.len(), 3);
        // a warning is "at risk" even though the need still counts as met
        let w = ch::NeedRow { need: 3, state: 3, hint: ch::hint::LEVEL_WARNING, have: 2, want: 0 };
        let t = need_tooltip(3, true, Some(&w));
        assert_eq!(t[0], "\u{a7}6Food: at risk");
        assert!(t[1].contains("2 days before losing a level"));
        // every need has a fix text
        for code in 0..=10u8 {
            assert!(!need_fix(code).is_empty(), "{code}");
        }
    }

    #[test]
    fn the_price_steps_add_up_to_the_price() {
        let parts = ch::PriceParts { who: ch::who::STRANGER, size_pct: 20, happy_pct: -5, clamp_pct: 0, stranger_pct: 50, defender_pct: 0 };
        let r = ch::PriceRow { mode: ch::price_mode::SELL, base: 10, size: 20, happy: -6, clamp: 0, stranger: 56, defender: 0, shown: 17 };
        let steps = price_steps(&parts, &r);
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), i32::from(r.shown) * 10);
        let lines = price_lines(&parts, &r);
        assert_eq!(lines[0], "\u{a7}7Price: 17");
        assert_eq!(lines[1], "\u{a7}8  10 Base");
        assert_eq!(lines[2], "\u{a7}8  +2 Village size (+20 %)");
        assert_eq!(lines[3], "\u{a7}8  -0.6 Happiness (-5 %)");
        assert_eq!(lines[4], "\u{a7}8  +5.6 Stranger fee (+50 %)");
        // a member pays no fee: the last step is the rounding, and only when there is one
        let m = ch::PriceParts { who: ch::who::MEMBER, size_pct: 0, happy_pct: -10, clamp_pct: 0, stranger_pct: 0, defender_pct: 0 };
        let r = ch::PriceRow { mode: ch::price_mode::SELL, base: 4, size: 0, happy: -4, clamp: 0, stranger: 4, defender: 0, shown: 4 };
        let steps = price_steps(&m, &r);
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), 40);
        assert_eq!(steps.last().map(|s| s.0.as_str()), Some("Rounding"));
        assert!(!steps.iter().any(|s| s.0.contains("Stranger")));
        let none = ch::PriceRow { mode: ch::price_mode::BUY, base: 12, size: 0, happy: 0, clamp: 0, stranger: 0, defender: 0, shown: 12 };
        assert_eq!(price_lines(&m, &none), vec!["\u{a7}7You give 12 for 1 emerald".to_string(), "\u{a7}8  12 Base".to_string()]);
        // a defender's discount (audit M2): the fee reads +50 %, the discount is its own line; a member sees no negative "Rounding"
        let d = ch::PriceParts { defender_pct: -20, ..parts };
        let r = ch::PriceRow { mode: ch::price_mode::SELL, base: 10, size: 20, happy: -6, clamp: 0, stranger: 57, defender: -31, shown: 14 };
        let steps = price_steps(&d, &r);
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), 140);
        assert_eq!(steps[steps.len() - 2], ("Stranger fee (+50 %)".to_string(), 57));
        assert_eq!(steps.last(), Some(&("Defender discount (-20 %)".to_string(), -31)));
        let dm = ch::PriceParts { defender_pct: -20, ..m };
        let r = ch::PriceRow { mode: ch::price_mode::SELL, base: 10, size: 20, happy: -6, clamp: 0, stranger: 0, defender: -24, shown: 9 };
        let steps = price_steps(&dm, &r);
        assert!(!steps.iter().any(|s| s.0 == "Rounding"), "{steps:?}");
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), 90);
    }

    #[test]
    fn a_price_message_attaches_to_its_window_only() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        let slot = |id| ch::WireSlot::new(id, 1, 0);
        let offers = |n: usize| (0..n).map(|_| ch::OfferRow { a: slot(388), b: ch::WireSlot::empty(), r: slot(297), uses: 0, max: 4, tier: 1 }).collect::<Vec<_>>();
        on_message(&ch::encode(&ch::Message::Offers { window: 4, entity: 9, prof: 1, level: 1, offers: offers(2) }).unwrap());
        let parts = ch::PriceParts::default();
        let row = ch::PriceRow { base: 1, shown: 1, ..Default::default() };
        // a Price for another window, or with a wrong number of rows, is dropped
        on_message(&ch::encode(&ch::Message::Price { window: 5, entity: 9, parts, rows: vec![row; 2] }).unwrap());
        on_message(&ch::encode(&ch::Message::Price { window: 4, entity: 9, parts, rows: vec![row; 3] }).unwrap());
        assert!(trader().unwrap().price.is_none());
        on_message(&ch::encode(&ch::Message::Price { window: 4, entity: 9, parts, rows: vec![row; 2] }).unwrap());
        assert_eq!(trader().unwrap().price.unwrap().rows.len(), 2);
        // new Offers forget the old breakdown; closing the window forgets the happiness split
        on_message(&ch::encode(&ch::Message::Offers { window: 4, entity: 9, prof: 1, level: 1, offers: offers(2) }).unwrap());
        assert!(trader().unwrap().price.is_none());
        assert!(!need_hints_on(), "an older server sends no Ui message: no tooltips");
        on_message(&ch::encode(&ch::Message::Ui { flags: ch::ui::NEED_HINTS }).unwrap());
        assert!(need_hints_on());
        on_message(&ch::encode(&ch::Message::Happy { village: 1, needs: 1, needs_max: 50, safety: 2, leisure: 3, rows: vec![] }).unwrap());
        assert_eq!(happy().unwrap().total(), 6);
        clear_trade();
        assert!(happy().is_none() && trader().is_none());
        new_connection();
    }

    #[test]
    fn titles_and_progress() {
        assert_eq!(title(5, 3), "Journeyman Librarian");
        assert_eq!(title(17, 1), "Consul");
        assert_eq!(title(99, 1), "Villager");
        let mut n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 50, size_pct: 0, happy_pct: 0, mourn_pct: 0, mourn_days: 0, days_to_reroll: 1, supply_iron: 0, supply_diamond: 0 };
        assert_eq!(progress_line(&n, 2), "Next level in 2 days");
        n.days_next = 1;
        assert_eq!(progress_line(&n, 2), "Next level in 1 day");
        assert_eq!(progress_line(&n, 5), "Highest level");
        n.bad_days = 1;
        n.needs.push(row(ch::hint::LEVEL_WARNING, 2, 0));
        assert_eq!(progress_line(&n, 3), "2 days left before losing a level");
    }

    #[test]
    fn a_hello_activates_and_a_new_connection_forgets() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        assert!(!active());
        on_message(&ch::encode(&ch::Message::Hello { parts: 15 }).unwrap());
        assert!(active());
        // garbage is ignored
        on_message(&[1, 2, 3]);
        on_message(&[]);
        assert!(active());
        pick(3, 4);
        edit(9, ch::EDIT_JOIN, "");
        let out = take_outbox();
        assert_eq!(out.len(), 2);
        assert_eq!(ch::decode(&out[0]).unwrap(), ch::Message::Pick { window: 3, offer: 4 });
        assert!(take_outbox().is_empty());
        new_connection();
        assert!(!active());
    }

    #[test]
    fn a_setup_status_opens_the_setup_screen_once_and_a_village_info_ends_it() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        let status = |floor: i16, reply: bool| ch::Message::SetupStatus {
            x: 4,
            y: 64,
            z: -9,
            reply,
            inside: true,
            village: -1,
            name: String::new(),
            distance: 3,
            radius: 20,
            room: ch::setup_room::TOO_SMALL,
            floor,
            consul: ch::setup_consul::NONE,
            free: 0,
        };
        // an answer with no screen open is dropped
        on_message(&ch::encode(&status(28, true)).unwrap());
        assert!(!take_open_setup() && setup().is_none());
        on_message(&ch::encode(&status(30, false)).unwrap());
        assert!(take_open_setup());
        // the live refresh of the same Ledger does not open another screen, and carries the new numbers
        on_message(&ch::encode(&status(36, true)).unwrap());
        assert!(!take_open_setup());
        // VOX-UI: a Station message opens the workstation screen once; the server's Ui flag says whether a station click is the block's use
        assert!(!station_screens());
        on_message(&ch::encode(&ch::Message::Station { x: 1, y: 2, z: 3, prof: 1, worker_level: 0, worker_xp: 0, unknown: false, store: vec![], reqs: vec![ch::StationReq { level: 2, kind: 2, have: 1, want: 16 }] }).unwrap());
        assert!(take_open_station() && !take_open_station());
        let st = station().unwrap();
        assert_eq!((st.pos, st.worker, st.reqs.len()), ([1, 2, 3], None, 1));
        on_message(&ch::encode(&ch::Message::Ui { flags: ch::ui::STATION }).unwrap());
        assert_eq!(station_screens(), active(), "only with the Hello too");
        assert_eq!(setup().map(|s| (s.pos, s.floor)), Some(([4, 64, -9], 36)));
        // the screen asks with the Ledger's position
        ask_setup([4, 64, -9]);
        assert_eq!(ch::decode(&take_outbox()[0]).unwrap(), ch::Message::SetupAsk { x: 4, y: 64, z: -9 });
        // the Ledger is set up: the village's own screen follows and the setup is over
        on_message(&ch::encode(&ch::Message::VillageInfo { village: 2, role: ch::ROLE_KING, name: String::new(), kingdom: String::new(), kings: vec![], members: vec![], ledger: Some([4, 64, -9]), invite_only: false, happiness: 50, population: 1, size_pct: 0, mourn_pct: 0, mourn_days: 0, guard_morale: -1, villagers: vec![] }).unwrap());
        assert!(setup().is_none() && take_open_ledger());
        new_connection();
    }

    #[test]
    fn a_village_info_opens_the_ledger_once() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        let m = ch::Message::VillageInfo {
            village: 2,
            role: ch::ROLE_KING,
            name: "Oakvale".into(),
            kingdom: String::new(),
            kings: vec!["Steve".into()],
            members: vec![],
            ledger: Some([1, 2, 3]),
            invite_only: true,
            happiness: 60,
            population: 12,
            size_pct: 4,
            mourn_pct: 0,
            mourn_days: 0,
            guard_morale: -1,
            villagers: vec![],
        };
        on_message(&ch::encode(&m).unwrap());
        assert!(take_open_ledger());
        assert!(!take_open_ledger());
        let v = village().unwrap();
        assert!(v.is_king() && v.invite_only);
        new_connection();
    }

    fn info(village: i32, name: &str, role: u8) -> ch::Message {
        ch::Message::VillageInfo {
            village,
            role,
            name: name.into(),
            kingdom: String::new(),
            kings: vec![],
            members: vec![],
            ledger: Some([1, 2, 3]),
            invite_only: false,
            happiness: 60,
            population: 12,
            size_pct: 4,
            mourn_pct: 0,
            mourn_days: 0,
            guard_morale: -1,
            villagers: vec![],
        }
    }

    fn refresh(m: ch::Message) {
        on_message(&ch::encode(&ch::Message::VillageRefresh(Box::new(m))).unwrap());
    }

    /// Sync audit 1116 #2 and #3: a refresh updates the open Ledger of its village (the role too: a demoted King loses the King view), never opens one, and is dropped after
    /// Esc, for another village, or with no village shown.
    #[test]
    fn a_village_refresh_updates_an_open_ledger_and_never_opens_one() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        // no Ledger was ever shown: dropped
        set_ledger_open(true);
        refresh(info(2, "Nowhere", ch::ROLE_KING));
        assert!(village().is_none() && !take_open_ledger());
        // the Ledger opens (a VillageInfo), then another player's edit changes it
        on_message(&ch::encode(&info(2, "Oakvale", ch::ROLE_KING)).unwrap());
        assert!(take_open_ledger());
        refresh(info(2, "Steveton", ch::ROLE_KING));
        assert_eq!(village().map(|v| v.name), Some("Steveton".to_string()));
        assert!(!take_open_ledger(), "a refresh opens no screen");
        // demoted by the other King
        refresh(info(2, "Steveton", ch::ROLE_STRANGER));
        assert!(!village().unwrap().is_king());
        // another village's refresh does not touch this one
        refresh(info(3, "Other", ch::ROLE_KING));
        assert_eq!(village().map(|v| (v.village, v.name)), Some((2, "Steveton".to_string())));
        // Esc: the answer of an edit that arrives afterwards neither reopens the screen nor changes what it showed
        set_ledger_open(false);
        refresh(info(2, "Late", ch::ROLE_KING));
        assert!(!take_open_ledger());
        assert_eq!(village().map(|v| v.name), Some("Steveton".to_string()));
        new_connection();
    }

    /// Sync audit 1116 #4: the Village tab of a trader outside any village (no Happy, no Stores for it) shows nothing of the village of the last Ledger or trader; a refresh of
    /// the same window keeps them.
    #[test]
    fn the_village_tab_of_a_new_trade_window_starts_empty() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        new_connection();
        let slot = |id| ch::WireSlot::new(id, 1, 0);
        let offers = || vec![ch::OfferRow { a: slot(388), b: ch::WireSlot::empty(), r: slot(297), uses: 0, max: 4, tier: 1 }];
        let send = |window: i8, entity: i32| on_message(&ch::encode(&ch::Message::Offers { window, entity, prof: 1, level: 1, offers: offers() }).unwrap());
        // the Ledger of village A was open: its happiness split stays in the state
        on_message(&ch::encode(&ch::Message::Happy { village: 1, needs: 1, needs_max: 50, safety: 2, leisure: 3, rows: vec![] }).unwrap());
        on_message(&ch::encode(&ch::Message::Stores { village: 1, stores: vec![] }).unwrap());
        send(4, 9);
        assert!(happy().is_none() && stores().is_none(), "a trader outside a village is sent neither");
        // the trader's own village: its messages follow the Offers
        on_message(&ch::encode(&ch::Message::Happy { village: 2, needs: 4, needs_max: 50, safety: 2, leisure: 3, rows: vec![] }).unwrap());
        on_message(&ch::encode(&ch::Message::Stores { village: 2, stores: vec![] }).unwrap());
        send(4, 9);
        assert!(happy().is_some() && stores().is_some(), "the same window refreshed after a trade keeps them");
        // another window of another villager
        send(5, 10);
        assert!(happy().is_none() && stores().is_none());
        new_connection();
    }
}
