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

#[derive(Default)]
struct State {
    guards: Option<GuardsInfo>,
    titles: Vec<String>,
    active: bool,
    trader: Option<Trader>,
    needs: Option<NeedsInfo>,
    village: Option<VillageInfo>,
    open_ledger: bool,
    outbox: Vec<Vec<u8>>,
}

static STATE: Mutex<State> = Mutex::new(State { guards: None, titles: Vec::new(), active: false, trader: None, needs: None, village: None, open_ledger: false, outbox: Vec::new() });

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
    });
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
            s.trader = Some(Trader { window: i32::from(window), entity, prof, level, offers });
        }
        ch::Message::Needs { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond } => {
            s.needs = Some(NeedsInfo { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond });
        }
        ch::Message::VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers } => {
            // (the answer to an edit refreshes the open screen; a new village opens it)
            s.open_ledger = true;
            s.village = Some(VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers });
        }
        ch::Message::Guards { village, coverage, tier, sectors, patrols, guards } => s.guards = Some(GuardsInfo { village, coverage, tier, sectors, patrols, guards }),
        ch::Message::Title { kind, tier, name } => {
            if s.titles.len() < 8 {
                s.titles.push(crate::vox_show::title_text(kind, tier, &name));
            }
        }
        ch::Message::Pick { .. } | ch::Message::VillageEdit { .. } | ch::Message::Inspect { .. } | ch::Message::PatrolEdit { .. } => {}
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
        7 => "Work (advanced)",
        8 => "Morale",
        9 => "Patrol way out",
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
}
