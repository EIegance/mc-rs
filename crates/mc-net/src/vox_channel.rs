//! `MCRS|Vox`: the plugin channel (packet 250, extension, not a vanilla one) of the Balanced Villager Overhaul (`docs/extensions/villagers/PLAN.md`
//! 2.3). Same convention as `MCRS|Ench`: a Rust client lists it in its `REGISTER` message; the server (with `villager-overhaul` on) answers with
//! `Hello`; vanilla clients never register and never see a byte.
//!
//! Every message is `[VERSION][kind][body]`. A slot is `[i16 id]` (-1: empty) and, for a stack, `[i8 count][i16 damage][i16 nbt len]` (-1: no tag)
//! and the tag's bytes (the vanilla slot's gzip NBT).
//!
//! | dir | kind | body |
//! |---|---|---|
//! | S2C | 0 Hello | `[u8 parts bits]` (bit 0 levels, 1 economy, 2 happiness, 3 guards, 4 patrols, 5 cleric magic, 6 village life, 7 hostile) |
//! | S2C | 1 Offers | `[window i8][entity i32][prof u8][level u8][count u8]{slot A, slot B, slot R, uses i16, max i16, tier u8}` |
//! | S2C | 2 Needs | `[entity i32][prog f32][days_next u8][bad u8][n u8]{need u8, state u8, hint u8, have i16, want i16}[H u8][size_pct i16][happy_pct i16][mourn_pct u8][mourn_days u8][days_to_reroll u8][supply iron i16, diamond i16]` |
//! | C2S | 3 Pick | `[window i8][offer u8]` (click-to-fill: the server moves the payment from the inventory into slots 0 and 1) |
//! | S2C | 4 VillageInfo | the Ledger UI (plan section 6.1): `[village i32][role u8 (0 stranger, 1 member, 2 king)][name str][kingdom str (empty: none)][k u8]{king str}[n u8]{member str}[has_ledger u8]{x i32, y i32, z i32}[invite_only u8][H u8][population i16][size_pct i16][mourn_pct u8][mourn_days u8][guard_morale i8 (-1: no guards)][m u8]{entity i32, prof u8, level u8, days_next u8, bad u8, need_bits u16}` |
//! | C2S | 5 VillageEdit | `[village i32][op u8][text str]`: op 0 rename, 1 add a King, 2 remove a King, 3 add a member, 4 remove a member, 5 join (the sender becomes a member; the first claimer of the Ledger becomes King), 6 set the kingdom by name (empty: create or leave), 7 invite-only on (text `1`) or off (`0`), 8 leave (the sender stops being a member); the server checks the permission, then answers with a fresh VillageInfo |
//! | C2S | 6 Inspect | `[entity i32]`: the Ledger UI asks for the Needs of one villager of its list (the server answers with a Needs message) |
//! | S2C | 7 Guards | the Ledger's Guards tab (alpha 2): `[village i32][coverage u8][tier u8][sectors u8][p u8]{id u8, name str, pin i8, sector i8}[g u8]{entity i32, rank u8, merit u16, form u8, morale u8, patrol u8, level u8, armour u8, weapon u8, billeted u8}`; sent on opening the Ledger and after every PatrolEdit |
//! | C2S | 8 PatrolEdit | `[village i32][op u8][entity i32][patrol u8][sector i8][name str]`: op 0 move the guard `entity` to `patrol`, 1 pin `patrol` to `sector` (-1 unpin), 2 garrison on (`patrol` 1) or off (0) for the guard `entity`, 3 rename `patrol` to `name`; Kings only; the server answers with a fresh Guards |
//! | S2C | 10 Happy | alpha 4 (A4-1): the happiness split `[village i32][needs u8][needs_max u8][safety u8][leisure u8][n u8]{part u8, input u8, have i16, want i16}`; the three parts add up to the village's H; sent after VillageInfo (and after a Needs) when `ui.happy-parts` is on and the village has a report |
//! | S2C | 11 Price | alpha 4 (A4-1): the price breakdown of the trade window `[window i8][entity i32][who u8][size_pct i16][happy_pct i16][clamp_pct i16][stranger_pct i16][n u8]{mode u8, base i16, size i16, happy i16, clamp i16, stranger i16, shown i16}` then, only with a defender's discount, `[defender_pct i16]{defender i16}` (one per row; an older decoder fails this message alone) (steps in tenths, one row per offer, in the order of Offers); sent after Offers when `ui.price-breakdown` is on |
//! | S2C | 12 History | alpha 4 (A4-2 fills it, A4-1 draws nothing yet): the chronicle `[village i32][n u8]{day i32, kind u8, arg u8, arg2 u8}`, at most [`MAX_HISTORY`] rows, oldest first |
//! | S2C | 13 Ui | alpha 4 (A4-1): `[flags u8]` (see [`ui`]): which of the alpha 4 explanations the server has on; sent right after Hello |
//! | S2C | 14 SetupStatus | the setup screen of a Ledger that belongs to no village yet (2026-11-15), only to a client that listed [`SETUP_CHANNEL`]: `[x i32][y i32][z i32][reply u8 (1: the answer to a SetupAsk, which only refreshes an open screen; 0: the Ledger was used, opens the screen)][inside u8][village i32 (-1: no record)][name str][distance i16 (-1: no village)][radius i16][room u8 (see [`setup_room`])][floor i16][consul u8 (see [`setup_consul`])][free i16]`; resent as the answer to every SetupAsk |
//! | C2S | 15 SetupAsk | `[x i32][y i32][z i32]`: the open setup screen asks for a fresh SetupStatus (about once a second); the server answers only for a Ledger block within reach |
//! | S2C | 19 VillageRefresh | sync audit 1116: the VillageInfo body under kind 19; the client applies it only while a Ledger of that village is open and never opens one |
//! | S2C | 20 Station | VOX-UI: the workstation screen (only to a client that listed [`STATION_CHANNEL`]); see [`KIND_STATION`] |
//! | S2C | 9 Title | a screen title (alpha 2): `[kind u8 (0 tier-up, 1 conquest, 2 enter)][tier u8][name str]`; kind 2 only to a client that listed [`ENTER_CHANNEL`] |
//!
//! A `str` is `[u16 len][UTF-8]`.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Vox";
/// The channel a client uses to announce the channels it listens on.
pub const REGISTER: &str = "REGISTER";
/// The feature channel a client lists in its `REGISTER` (besides [`CHANNEL`]) when it understands Title kind 2; a client without it is never sent one.
pub const ENTER_CHANNEL: &str = "MCRS|Vox.Enter";
/// The payload format.
pub const VERSION: u8 = 1;
/// A payload over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// The most offers and the most needs rows a message carries.
pub const MAX_OFFERS: usize = 64;
pub const MAX_NEEDS: usize = 16;
/// The longest slot tag a message carries.
pub const MAX_TAG: usize = 4096;

pub const KIND_HELLO: u8 = 0;
pub const KIND_OFFERS: u8 = 1;
pub const KIND_NEEDS: u8 = 2;
pub const KIND_PICK: u8 = 3;
pub const KIND_VILLAGE_INFO: u8 = 4;
pub const KIND_VILLAGE_EDIT: u8 = 5;
pub const KIND_INSPECT: u8 = 6;
pub const KIND_GUARDS: u8 = 7;
pub const KIND_PATROL_EDIT: u8 = 8;
pub const KIND_TITLE: u8 = 9;
pub const KIND_HAPPY: u8 = 10;
pub const KIND_PRICE: u8 = 11;
pub const KIND_HISTORY: u8 = 12;
pub const KIND_UI: u8 = 13;
pub const KIND_SETUP_STATUS: u8 = 14;
pub const KIND_SETUP_ASK: u8 = 15;
/// Alpha 5 (A5-0, COMPAT 38): the trade XP bar of the open trade window (S2C), the villager-only stores of a village or of the open trader's station (S2C), and
/// the client's request for them (C2S). A client or server from before does not know the kinds: its decoder returns `Kind` and it ignores the message.
pub const KIND_PROGRESS: u8 = 16;
pub const KIND_STORES: u8 = 17;
pub const KIND_ASK: u8 = 18;
/// Sync audit 1116 (S2C): the body of a VillageInfo, pushed to every player whose Ledger of that village is open after somebody's edit; the client applies it only
/// to an open Ledger of that village and never opens one. A client from before does not know the kind and ignores it (no COMPAT bump).
pub const KIND_VILLAGE_REFRESH: u8 = 19;
/// Most stores of one Stores message, most item stacks of one store, most needs of a Progress message.
pub const MAX_STORES: usize = 64;
pub const MAX_STORE_ITEMS: usize = 9;
pub const MAX_PROGRESS_NEEDS: usize = 16;

/// The feature channel of the Ledger setup screen: a client that lists it in its `REGISTER` is sent a SetupStatus when it uses a Ledger that is not set up
/// (any other client gets the chat line it always got).
pub const SETUP_CHANNEL: &str = "MCRS|Vox.Setup";

/// `SetupStatus.room` (mirrors `mc_core::vox_ext::ledger::SetupRoom`).
pub mod setup_room {
    pub const OK: u8 = 0;
    pub const TOO_SMALL: u8 = 1;
    pub const OPEN: u8 = 2;
    pub const UNKNOWN: u8 = 3;
    pub const NO_SPACE: u8 = 4;
}

/// `SetupStatus.consul` (mirrors `mc_core::vox_ext::ledger::SetupConsul`).
pub mod setup_consul {
    pub const CLAIMED: u8 = 0;
    pub const FREE: u8 = 1;
    pub const NONE: u8 = 2;
}

/// The PatrolEdit ops.
pub const PATROL_MOVE: u8 = 0;
pub const PATROL_PIN: u8 = 1;
pub const PATROL_GARRISON: u8 = 2;
pub const PATROL_RENAME: u8 = 3;

/// The Title kinds.
pub const TITLE_TIER_UP: u8 = 0;
pub const TITLE_CONQUEST: u8 = 1;
/// A3-4: a player entered a village (the name and the tier); sent only to a client that listed [`ENTER_CHANNEL`] (an older client would read it as a tier-up).
pub const TITLE_ENTER: u8 = 2;

pub const MAX_GUARDS: usize = 128;
/// The most rows of a Happy, a Price and a History message.
pub const MAX_HAPPY_ROWS: usize = 24;
pub const MAX_HISTORY: usize = 64;

/// `Ui.flags`: the alpha 4 explanations the server has on (a client without the message shows none).
pub mod ui {
    /// Hovering a need mark says what is missing and how to fix it (`ui.need-hints`).
    pub const NEED_HINTS: u8 = 1;
    /// The Happy message follows the Ledger and the trade window (`ui.happy-parts`).
    pub const HAPPY_PARTS: u8 = 2;
    /// The Price message follows the Offers (`ui.price-breakdown`).
    pub const PRICE: u8 = 4;
    /// Alpha 5: the server runs `vox-village-work` (the Economy tab and the Village tab's store make sense; the Hello byte has no room for it).
    pub const VILLAGE_WORK: u8 = 8;
    /// VOX-UI: this server answers a right-click on a function-less workstation with the Station message (only for a client that listed [`super::STATION_CHANNEL`]),
    /// so such a click is the block's use, not a placement.
    pub const STATION: u8 = 16;
}

/// VOX-UI (playtest 0.7.16): a client that lists this channel shows the workstation screen; the server sends the Station message (kind [`KIND_STATION`]) only to such a client.
pub const STATION_CHANNEL: &str = "MCRS|Vox.Station";
/// The Station message: `[x i32][y i32][z i32][prof u8][worker_level u8 (0: nobody works here)][worker_xp i32][unknown u8][n u8]{item i16, damage i16, count u8}[r u8]{level u8, kind u8, have i16, want i16}`.
pub const KIND_STATION: u8 = 20;
pub const MAX_STATION_REQS: usize = 48;

/// One requirement row of the Station message (the codes are `mc_core::vox_ext::station::req`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StationReq {
    pub level: u8,
    pub kind: u8,
    pub have: i16,
    pub want: i16,
}

/// Whether a `REGISTER` message lists [`STATION_CHANNEL`] (the client draws the workstation screen).
pub fn lists_station(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == STATION_CHANNEL.as_bytes())
}

/// `Ask.what`: which Stores message the client wants.
pub mod ask {
    /// The stores of the village of the open Ledger.
    pub const STORES: u8 = 0;
    /// The station store of the open trader.
    pub const TRADER: u8 = 1;
}

/// `HappyRow.part`: which of the three happiness parts an input belongs to.
pub mod part {
    pub const NEEDS: u8 = 0;
    pub const SAFETY: u8 = 1;
    pub const LEISURE: u8 = 2;
}

/// `HappyRow.input` codes (the client keeps the English text). `have` / `want` as the comment says; every input is one row, met or not.
pub mod happy_input {
    /// Needs: the share of needs met, in percent (have), 100 (want).
    pub const NEEDS_MET: u8 = 0;
    /// Safety: guards (have) against the guards the village needs for the full bonus (want).
    pub const GUARDS: u8 = 1;
    /// Safety: the guards' average morale (have) against the morale that earns the bonus (want); only with guards.
    pub const GUARD_MORALE: u8 = 2;
    /// Safety: a golem stands (have 0 or 1) when there are no guards (want 1).
    pub const GOLEM: u8 = 3;
    /// Safety: the share of the ring a patrol covered, percent (have, want 100).
    pub const COVERAGE: u8 = 4;
    /// Safety: attacks on villagers in the last days (have; want 0).
    pub const ATTACKS: u8 = 5;
    /// Safety: open mournings (have; want 0).
    pub const MOURNING: u8 = 6;
    /// Leisure: the bell can be reached (have 0 or 1; want 1).
    pub const BELL: u8 = 7;
    /// Leisure: homes decorated well enough, percent (have, want 100).
    pub const DECORATED_HOMES: u8 = 8;
    /// Leisure: a jukebox was played (have 0 or 1; want 1).
    pub const JUKEBOX: u8 = 9;
    /// Leisure: flowers around the bell (have, want).
    pub const GARDEN: u8 = 10;
    /// Leisure: families (have, want = the most that count).
    pub const FAMILIES: u8 = 11;
    /// Leisure: nitwits at the bell (have, want = the most that count).
    pub const NITWITS: u8 = 12;
    /// Leisure: the best leatherworker's level (have, want = the level at which the bonus is full).
    pub const CLOTHING: u8 = 13;
    /// Leisure: a feast is remembered (have 0 or 1; want 1).
    pub const FEAST: u8 = 14;
}

/// `PriceParts.who`: whose price it is.
pub mod who {
    /// A member or King of the village's Ledger: no fee.
    pub const MEMBER: u8 = 0;
    /// A stranger of a village with a Ledger: the fee.
    pub const STRANGER: u8 = 1;
    /// A village without a Ledger: everyone pays the fee.
    pub const NO_LEDGER: u8 = 2;
    /// A villager outside any village.
    pub const NO_VILLAGE: u8 = 3;
}

/// `PriceRow.mode`.
pub mod price_mode {
    /// A villager sells: the player pays emeralds (`base`, the steps and `shown` are in emeralds).
    pub const SELL: u8 = 0;
    /// A villager buys: the player gives items for one emerald (`base`, steps, `shown` in items).
    pub const BUY: u8 = 1;
    /// A cheap sell whose emerald price stays and the amount of the result changes (the items the player gets).
    pub const SCALED: u8 = 2;
}

/// `HistoryRow.kind` codes (A4-2 fills them).
pub mod history {
    /// A villager died (arg: profession id, arg2: 0 other, 1 zombie, 2 player, 3 fall, 4 fire or lava, 5 drowning).
    pub const DEATH: u8 = 0;
    /// The village became a tier (arg).
    pub const TIER: u8 = 1;
    pub const WEDDING: u8 = 2;
    pub const BIRTH: u8 = 3;
    /// A villager reached a level (arg: profession id, arg2: level); level down is kind 5.
    pub const LEVEL_UP: u8 = 4;
    pub const LEVEL_DOWN: u8 = 5;
    pub const FUNERAL: u8 = 6;
    pub const FEAST: u8 = 7;
    pub const FESTIVAL: u8 = 8;
    pub const CONQUEST: u8 = 9;
}
pub const MAX_PATROLS: usize = 32;

/// The operations of a VillageEdit.
pub const EDIT_RENAME: u8 = 0;
pub const EDIT_ADD_KING: u8 = 1;
pub const EDIT_REMOVE_KING: u8 = 2;
pub const EDIT_ADD_MEMBER: u8 = 3;
pub const EDIT_REMOVE_MEMBER: u8 = 4;
pub const EDIT_JOIN: u8 = 5;
pub const EDIT_SET_KINGDOM: u8 = 6;
pub const EDIT_INVITE_ONLY: u8 = 7;
pub const EDIT_LEAVE: u8 = 8;
/// `VillageInfo.role`.
pub const ROLE_STRANGER: u8 = 0;
pub const ROLE_MEMBER: u8 = 1;
pub const ROLE_KING: u8 = 2;
/// The longest village, kingdom and player name (bytes) and the most Kings, members and villager rows a message carries.
pub const MAX_NAME: usize = 64;
pub const MAX_KINGS: usize = 32;
pub const MAX_MEMBERS: usize = 64;
pub const MAX_VILLAGERS: usize = 128;

/// Hint codes of a Needs row (the client keeps the English text, vanilla-style wording). 0 means no hint; WP-A and WP-C add codes at the end.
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
    /// Alpha 2: the guards' barracks (beds, roof, floor), the smiths' forge, the bell chest.
    pub const BARRACKS: u8 = 14;
    pub const FORGE: u8 = 15;
    pub const BELL_CHEST: u8 = 16;
    /// Alpha 3: the villager gave up the walk to its bed.
    pub const COULD_NOT_REACH_BED: u8 = 17;
}

/// The `REGISTER` message that announces this channel alone.
pub fn register_payload() -> Vec<u8> {
    CHANNEL.as_bytes().to_vec()
}

/// Whether a `REGISTER` message lists this channel.
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// Whether a `REGISTER` message lists [`SETUP_CHANNEL`] (the client draws the Ledger setup screen).
pub fn lists_setup(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == SETUP_CHANNEL.as_bytes())
}

/// Whether a `REGISTER` message lists [`ENTER_CHANNEL`] (the client understands Title kind 2).
pub fn lists_enter(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == ENTER_CHANNEL.as_bytes())
}

/// An item stack on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WireSlot {
    /// The item id; -1 is an empty slot.
    pub id: i16,
    pub count: i8,
    pub damage: i16,
    /// The tag's bytes (gzip NBT as in a vanilla slot), if any.
    pub tag: Option<Vec<u8>>,
}

impl WireSlot {
    pub fn empty() -> Self {
        WireSlot { id: -1, count: 0, damage: 0, tag: None }
    }

    pub fn new(id: i16, count: i8, damage: i16) -> Self {
        WireSlot { id, count, damage, tag: None }
    }

    pub fn is_empty(&self) -> bool {
        self.id < 0
    }
}

impl WireSlot {
    /// The slot as the vanilla slot codec writes it (`[i16 id]`, `[i8 count][i16 damage][i16 nbt len][nbt]`): the layout is the same, so a stack the
    /// game writes with `Out.item` converts without knowing the item.
    pub fn from_vanilla(data: &[u8]) -> Option<WireSlot> {
        let id = i16::from_be_bytes([*data.first()?, *data.get(1)?]);
        if id < 0 {
            return Some(WireSlot::empty());
        }
        let count = *data.get(2)? as i8;
        let damage = i16::from_be_bytes([*data.get(3)?, *data.get(4)?]);
        let len = i16::from_be_bytes([*data.get(5)?, *data.get(6)?]);
        let tag = if len < 0 { None } else { Some(data.get(7..7 + len as usize)?.to_vec()) };
        Some(WireSlot { id, count, damage, tag })
    }

    /// The bytes of a vanilla slot (see [`WireSlot::from_vanilla`]).
    pub fn to_vanilla(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.id.to_be_bytes());
        if self.id >= 0 {
            out.push(self.count as u8);
            out.extend_from_slice(&self.damage.to_be_bytes());
            match &self.tag {
                None => out.extend_from_slice(&(-1i16).to_be_bytes()),
                Some(t) => {
                    out.extend_from_slice(&(t.len() as i16).to_be_bytes());
                    out.extend_from_slice(t);
                }
            }
        }
        out
    }
}

/// One offer of an Offers message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferRow {
    pub a: WireSlot,
    /// The second payment slot; an empty slot when the offer has one payment.
    pub b: WireSlot,
    pub r: WireSlot,
    pub uses: i16,
    pub max: i16,
    pub tier: u8,
}

/// One row of the needs panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeedRow {
    pub need: u8,
    /// 0 met, 1 unmet, 2 not applicable, 3 warning (`mc_core::vox_ext::NeedState`).
    pub state: u8,
    pub hint: u8,
    pub have: i16,
    pub want: i16,
}

/// One villager of the Consul UI's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VillagerRow {
    pub entity: i32,
    pub prof: u8,
    pub level: u8,
    pub days_next: u8,
    pub bad_days: u8,
    /// Bit n: need n (`mc_core::vox_ext::Need`) is met.
    pub need_bits: u16,
}

/// One patrol of a Guards message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatrolRow {
    pub id: u8,
    pub name: String,
    /// The sector a King pinned it to (-1: none) and tonight's sector (-1: none).
    pub pin: i8,
    pub sector: i8,
}

/// One guard of a Guards message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardRow {
    pub entity: i32,
    /// 0 none, 1 Legionary, 2 Optio, 3 Centurion.
    pub rank: u8,
    pub merit: u16,
    /// The kills of the last three nights added up.
    pub form: u8,
    pub morale: u8,
    /// 0: in no patrol.
    pub patrol: u8,
    pub level: u8,
    pub armour: u8,
    pub weapon: u8,
    pub billeted: bool,
}

/// One input row of a Happy message ([`happy_input`] codes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HappyRow {
    /// [`part`].
    pub part: u8,
    pub input: u8,
    pub have: i16,
    pub want: i16,
}

/// The header of a Price message: whose price it is and the percent of each factor (size, happiness, the clamp that held the product between
/// `price.min` and `price.max`, the stranger fee), each relative to the step before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PriceParts {
    /// [`who`].
    pub who: u8,
    pub size_pct: i16,
    pub happy_pct: i16,
    pub clamp_pct: i16,
    pub stranger_pct: i16,
    /// The defender's discount (0: none; on the wire only when a part of it is not 0).
    pub defender_pct: i16,
}

/// The breakdown of one offer's price. `base` is in whole units, the steps in tenths of a unit; `base * 10 + size + happy + clamp + stranger + defender` is
/// the unrounded total and `shown` is what the offer asks for (the total rounded, with the offer's own limits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PriceRow {
    /// [`price_mode`].
    pub mode: u8,
    pub base: i16,
    pub size: i16,
    pub happy: i16,
    pub clamp: i16,
    pub stranger: i16,
    /// The defender's discount step (0: none), after the fee.
    pub defender: i16,
    pub shown: i16,
}

/// One line of the chronicle ([`history`] codes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    pub day: i32,
    pub kind: u8,
    pub arg: u8,
    pub arg2: u8,
}

/// One requirement of a Progress message (the level's needs: `need` is a `mc_core::vox_ext::Need` code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressNeed {
    pub need: u8,
    pub have: i16,
    pub want: i16,
}

/// One stack of a store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreItem {
    pub item: i16,
    pub damage: i16,
    pub count: u8,
}

/// One workstation store of a Stores message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreRow {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// The profession of the workstation (`mc_core::vox_ext::Prof` id).
    pub prof: u8,
    /// A carrier is on its way with a delivery from this store.
    pub carrying: bool,
    pub items: Vec<StoreItem>,
}

/// A decoded message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Hello { parts: u8 },
    Offers { window: i8, entity: i32, prof: u8, level: u8, offers: Vec<OfferRow> },
    Needs {
        entity: i32,
        progress: f32,
        days_next: u8,
        bad_days: u8,
        needs: Vec<NeedRow>,
        happiness: u8,
        size_pct: i16,
        happy_pct: i16,
        mourn_pct: u8,
        mourn_days: u8,
        days_to_reroll: u8,
        supply_iron: i16,
        supply_diamond: i16,
    },
    Pick { window: i8, offer: u8 },
    VillageInfo {
        village: i32,
        /// [`ROLE_STRANGER`], [`ROLE_MEMBER`] or [`ROLE_KING`] (only Kings edit).
        role: u8,
        name: String,
        /// The kingdom's name; empty without one.
        kingdom: String,
        kings: Vec<String>,
        members: Vec<String>,
        ledger: Option<[i32; 3]>,
        /// Only Kings add members (a stranger's Join is refused).
        invite_only: bool,
        happiness: u8,
        population: i16,
        size_pct: i16,
        mourn_pct: u8,
        mourn_days: u8,
        /// The guards' average morale, -1 without guards.
        guard_morale: i8,
        villagers: Vec<VillagerRow>,
    },
    VillageEdit { village: i32, op: u8, text: String },
    Inspect { entity: i32 },
    Guards { village: i32, coverage: u8, tier: u8, sectors: u8, patrols: Vec<PatrolRow>, guards: Vec<GuardRow> },
    PatrolEdit { village: i32, op: u8, entity: i32, patrol: u8, sector: i8, name: String },
    Title { kind: u8, tier: u8, name: String },
    /// Alpha 4 (A4-1): the happiness split. The parts add up to the village's happiness.
    Happy { village: i32, needs: u8, needs_max: u8, safety: u8, leisure: u8, rows: Vec<HappyRow> },
    /// Alpha 4 (A4-1): the price breakdown of the open trade window, one row per offer of the Offers message.
    Price { window: i8, entity: i32, parts: PriceParts, rows: Vec<PriceRow> },
    /// Alpha 4 (A4-1): the explanations the server has on ([`ui`] flags).
    Ui { flags: u8 },
    /// 2026-11-15: the setup status of a Ledger that belongs to no village yet.
    SetupStatus { x: i32, y: i32, z: i32, reply: bool, inside: bool, village: i32, name: String, distance: i16, radius: i16, room: u8, floor: i16, consul: u8, free: i16 },
    /// 2026-11-15: the open setup screen asks for a fresh status.
    SetupAsk { x: i32, y: i32, z: i32 },
    /// Alpha 4 (A4-2 fills it): the village chronicle, oldest first.
    History { village: i32, rows: Vec<HistoryRow> },
    /// Alpha 5 (A5-6/A5-7): the XP bar of the open trade window: the villager's XP, the thresholds of its level (`from`) and the next (`to`), whether the next level
    /// is locked by the village's buildings, and the level's needs.
    Progress { window: i8, entity: i32, xp: i32, from: i32, to: i32, locked: bool, needs: Vec<ProgressNeed> },
    /// Alpha 5 (A5-3/A5-7): the stores of a village (read-only for the player).
    Stores { village: i32, stores: Vec<StoreRow> },
    /// Alpha 5: the client asks for a Stores message ([`ask`] codes).
    Ask { what: u8 },
    /// Sync audit 1116: a [`Message::VillageInfo`] (always that variant inside) that refreshes an open Ledger and never opens one.
    VillageRefresh(Box<Message>),
    /// VOX-UI: the workstation screen of the station at (x, y, z): its villager (level 0: nobody), its store and each level's requirements ([`KIND_STATION`]).
    Station { x: i32, y: i32, z: i32, prof: u8, worker_level: u8, worker_xp: i32, unknown: bool, store: Vec<StoreItem>, reqs: Vec<StationReq> },
}

/// Why a payload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoxError {
    TooBig,
    /// An unknown VERSION (the receiver behaves as if the extension were off).
    Version(u8),
    /// The payload ends early, or has bytes left over.
    Length,
    Kind(u8),
    /// A count above the limits.
    Count,
    /// A text too long, or not UTF-8.
    Text,
}

fn put_slot(out: &mut Vec<u8>, s: &WireSlot) -> Result<(), VoxError> {
    out.extend_from_slice(&s.id.to_be_bytes());
    if s.id < 0 {
        return Ok(());
    }
    out.push(s.count as u8);
    out.extend_from_slice(&s.damage.to_be_bytes());
    match &s.tag {
        None => out.extend_from_slice(&(-1i16).to_be_bytes()),
        Some(t) => {
            if t.len() > MAX_TAG {
                return Err(VoxError::TooBig);
            }
            out.extend_from_slice(&(t.len() as i16).to_be_bytes());
            out.extend_from_slice(t);
        }
    }
    Ok(())
}

fn put_str(out: &mut Vec<u8>, s: &str) -> Result<(), VoxError> {
    if s.len() > MAX_NAME {
        return Err(VoxError::Text);
    }
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

/// The bytes of a message (`[VERSION][kind][body]`).
pub fn encode(m: &Message) -> Result<Vec<u8>, VoxError> {
    let mut out = vec![VERSION];
    match m {
        Message::Hello { parts } => {
            out.push(KIND_HELLO);
            out.push(*parts);
        }
        Message::Offers { window, entity, prof, level, offers } => {
            if offers.len() > MAX_OFFERS {
                return Err(VoxError::Count);
            }
            out.push(KIND_OFFERS);
            out.push(*window as u8);
            out.extend_from_slice(&entity.to_be_bytes());
            out.push(*prof);
            out.push(*level);
            out.push(offers.len() as u8);
            for o in offers {
                put_slot(&mut out, &o.a)?;
                put_slot(&mut out, &o.b)?;
                put_slot(&mut out, &o.r)?;
                out.extend_from_slice(&o.uses.to_be_bytes());
                out.extend_from_slice(&o.max.to_be_bytes());
                out.push(o.tier);
            }
        }
        Message::Needs { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond } => {
            if needs.len() > MAX_NEEDS {
                return Err(VoxError::Count);
            }
            out.push(KIND_NEEDS);
            out.extend_from_slice(&entity.to_be_bytes());
            out.extend_from_slice(&progress.to_be_bytes());
            out.push(*days_next);
            out.push(*bad_days);
            out.push(needs.len() as u8);
            for n in needs {
                out.extend_from_slice(&[n.need, n.state, n.hint]);
                out.extend_from_slice(&n.have.to_be_bytes());
                out.extend_from_slice(&n.want.to_be_bytes());
            }
            out.push(*happiness);
            out.extend_from_slice(&size_pct.to_be_bytes());
            out.extend_from_slice(&happy_pct.to_be_bytes());
            out.extend_from_slice(&[*mourn_pct, *mourn_days, *days_to_reroll]);
            out.extend_from_slice(&supply_iron.to_be_bytes());
            out.extend_from_slice(&supply_diamond.to_be_bytes());
        }
        Message::Pick { window, offer } => {
            out.push(KIND_PICK);
            out.push(*window as u8);
            out.push(*offer);
        }
        Message::VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers } => {
            if kings.len() > MAX_KINGS || members.len() > MAX_MEMBERS || villagers.len() > MAX_VILLAGERS {
                return Err(VoxError::Count);
            }
            out.push(KIND_VILLAGE_INFO);
            out.extend_from_slice(&village.to_be_bytes());
            out.push(*role);
            put_str(&mut out, name)?;
            put_str(&mut out, kingdom)?;
            out.push(kings.len() as u8);
            for g in kings {
                put_str(&mut out, g)?;
            }
            out.push(members.len() as u8);
            for g in members {
                put_str(&mut out, g)?;
            }
            match ledger {
                None => out.push(0),
                Some(p) => {
                    out.push(1);
                    for c in p {
                        out.extend_from_slice(&c.to_be_bytes());
                    }
                }
            }
            out.push(u8::from(*invite_only));
            out.push(*happiness);
            out.extend_from_slice(&population.to_be_bytes());
            out.extend_from_slice(&size_pct.to_be_bytes());
            out.extend_from_slice(&[*mourn_pct, *mourn_days, *guard_morale as u8]);
            out.push(villagers.len() as u8);
            for v in villagers {
                out.extend_from_slice(&v.entity.to_be_bytes());
                out.extend_from_slice(&[v.prof, v.level, v.days_next, v.bad_days]);
                out.extend_from_slice(&v.need_bits.to_be_bytes());
            }
        }
        Message::Inspect { entity } => {
            out.push(KIND_INSPECT);
            out.extend_from_slice(&entity.to_be_bytes());
        }
        Message::Guards { village, coverage, tier, sectors, patrols, guards } => {
            if patrols.len() > MAX_PATROLS || guards.len() > MAX_GUARDS {
                return Err(VoxError::Count);
            }
            out.push(KIND_GUARDS);
            out.extend_from_slice(&village.to_be_bytes());
            out.extend_from_slice(&[*coverage, *tier, *sectors, patrols.len() as u8]);
            for p in patrols {
                out.push(p.id);
                put_str(&mut out, &p.name)?;
                out.extend_from_slice(&[p.pin as u8, p.sector as u8]);
            }
            out.push(guards.len() as u8);
            for g in guards {
                out.extend_from_slice(&g.entity.to_be_bytes());
                out.push(g.rank);
                out.extend_from_slice(&g.merit.to_be_bytes());
                out.extend_from_slice(&[g.form, g.morale, g.patrol, g.level, g.armour, g.weapon, u8::from(g.billeted)]);
            }
        }
        Message::PatrolEdit { village, op, entity, patrol, sector, name } => {
            out.push(KIND_PATROL_EDIT);
            out.extend_from_slice(&village.to_be_bytes());
            out.push(*op);
            out.extend_from_slice(&entity.to_be_bytes());
            out.extend_from_slice(&[*patrol, *sector as u8]);
            put_str(&mut out, name)?;
        }
        Message::Title { kind, tier, name } => {
            out.push(KIND_TITLE);
            out.extend_from_slice(&[*kind, *tier]);
            put_str(&mut out, name)?;
        }
        Message::Happy { village, needs, needs_max, safety, leisure, rows } => {
            if rows.len() > MAX_HAPPY_ROWS {
                return Err(VoxError::Count);
            }
            out.push(KIND_HAPPY);
            out.extend_from_slice(&village.to_be_bytes());
            out.extend_from_slice(&[*needs, *needs_max, *safety, *leisure, rows.len() as u8]);
            for r in rows {
                out.extend_from_slice(&[r.part, r.input]);
                out.extend_from_slice(&r.have.to_be_bytes());
                out.extend_from_slice(&r.want.to_be_bytes());
            }
        }
        Message::Price { window, entity, parts, rows } => {
            if rows.len() > MAX_OFFERS {
                return Err(VoxError::Count);
            }
            out.push(KIND_PRICE);
            out.push(*window as u8);
            out.extend_from_slice(&entity.to_be_bytes());
            out.push(parts.who);
            for v in [parts.size_pct, parts.happy_pct, parts.clamp_pct, parts.stranger_pct] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            out.push(rows.len() as u8);
            for r in rows {
                out.push(r.mode);
                for v in [r.base, r.size, r.happy, r.clamp, r.stranger, r.shown] {
                    out.extend_from_slice(&v.to_be_bytes());
                }
            }
            // (audit M2) the defender's discount as an optional tail: a price without one is the old message, byte for byte
            if parts.defender_pct != 0 || rows.iter().any(|r| r.defender != 0) {
                out.extend_from_slice(&parts.defender_pct.to_be_bytes());
                for r in rows {
                    out.extend_from_slice(&r.defender.to_be_bytes());
                }
            }
        }
        Message::Ui { flags } => {
            out.push(KIND_UI);
            out.push(*flags);
        }
        Message::SetupStatus { x, y, z, reply, inside, village, name, distance, radius, room, floor, consul, free } => {
            out.push(KIND_SETUP_STATUS);
            for v in [x, y, z] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            out.push(u8::from(*reply));
            out.push(u8::from(*inside));
            out.extend_from_slice(&village.to_be_bytes());
            put_str(&mut out, name)?;
            out.extend_from_slice(&distance.to_be_bytes());
            out.extend_from_slice(&radius.to_be_bytes());
            out.push(*room);
            out.extend_from_slice(&floor.to_be_bytes());
            out.push(*consul);
            out.extend_from_slice(&free.to_be_bytes());
        }
        Message::SetupAsk { x, y, z } => {
            out.push(KIND_SETUP_ASK);
            for v in [x, y, z] {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        Message::History { village, rows } => {
            if rows.len() > MAX_HISTORY {
                return Err(VoxError::Count);
            }
            out.push(KIND_HISTORY);
            out.extend_from_slice(&village.to_be_bytes());
            out.push(rows.len() as u8);
            for r in rows {
                out.extend_from_slice(&r.day.to_be_bytes());
                out.extend_from_slice(&[r.kind, r.arg, r.arg2]);
            }
        }
        Message::Progress { window, entity, xp, from, to, locked, needs } => {
            if needs.len() > MAX_PROGRESS_NEEDS {
                return Err(VoxError::Count);
            }
            out.push(KIND_PROGRESS);
            out.push(*window as u8);
            for v in [entity, xp, from, to] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            out.push(u8::from(*locked));
            out.push(needs.len() as u8);
            for n in needs {
                out.push(n.need);
                out.extend_from_slice(&n.have.to_be_bytes());
                out.extend_from_slice(&n.want.to_be_bytes());
            }
        }
        Message::Stores { village, stores } => {
            if stores.len() > MAX_STORES || stores.iter().any(|s| s.items.len() > MAX_STORE_ITEMS) {
                return Err(VoxError::Count);
            }
            out.push(KIND_STORES);
            out.extend_from_slice(&village.to_be_bytes());
            out.push(stores.len() as u8);
            for s in stores {
                for v in [s.x, s.y, s.z] {
                    out.extend_from_slice(&v.to_be_bytes());
                }
                out.push(s.prof);
                out.push(u8::from(s.carrying));
                out.push(s.items.len() as u8);
                for i in &s.items {
                    out.extend_from_slice(&i.item.to_be_bytes());
                    out.extend_from_slice(&i.damage.to_be_bytes());
                    out.push(i.count);
                }
            }
        }
        Message::Ask { what } => {
            out.push(KIND_ASK);
            out.push(*what);
        }
        Message::Station { x, y, z, prof, worker_level, worker_xp, unknown, store, reqs } => {
            if store.len() > MAX_STORE_ITEMS || reqs.len() > MAX_STATION_REQS {
                return Err(VoxError::Count);
            }
            out.push(KIND_STATION);
            for v in [x, y, z] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            out.push(*prof);
            out.push(*worker_level);
            out.extend_from_slice(&worker_xp.to_be_bytes());
            out.push(u8::from(*unknown));
            out.push(store.len() as u8);
            for i in store {
                out.extend_from_slice(&i.item.to_be_bytes());
                out.extend_from_slice(&i.damage.to_be_bytes());
                out.push(i.count);
            }
            out.push(reqs.len() as u8);
            for q in reqs {
                out.push(q.level);
                out.push(q.kind);
                out.extend_from_slice(&q.have.to_be_bytes());
                out.extend_from_slice(&q.want.to_be_bytes());
            }
        }
        Message::VillageRefresh(info) => {
            if !matches!(**info, Message::VillageInfo { .. }) {
                return Err(VoxError::Kind(KIND_VILLAGE_REFRESH));
            }
            // the VillageInfo body under kind 19
            out = encode(info)?;
            out[1] = KIND_VILLAGE_REFRESH;
        }
        Message::VillageEdit { village, op, text } => {
            out.push(KIND_VILLAGE_EDIT);
            out.extend_from_slice(&village.to_be_bytes());
            out.push(*op);
            put_str(&mut out, text)?;
        }
    }
    if out.len() > MAX_PAYLOAD {
        return Err(VoxError::TooBig);
    }
    Ok(out)
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], VoxError> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.data.len()).ok_or(VoxError::Length)?;
        let s = &self.data[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, VoxError> {
        Ok(self.take(1)?[0])
    }

    fn i16(&mut self) -> Result<i16, VoxError> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32, VoxError> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32, VoxError> {
        let b = self.take(4)?;
        Ok(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn string(&mut self) -> Result<String, VoxError> {
        let len = u16::from_be_bytes([self.u8()?, self.u8()?]) as usize;
        if len > MAX_NAME {
            return Err(VoxError::Text);
        }
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| VoxError::Text)
    }

    fn slot(&mut self) -> Result<WireSlot, VoxError> {
        let id = self.i16()?;
        if id < 0 {
            return Ok(WireSlot::empty());
        }
        let count = self.u8()? as i8;
        let damage = self.i16()?;
        let len = self.i16()?;
        let tag = if len < 0 {
            None
        } else if len as usize > MAX_TAG {
            return Err(VoxError::TooBig);
        } else {
            Some(self.take(len as usize)?.to_vec())
        };
        Ok(WireSlot { id, count, damage, tag })
    }
}

/// Decodes a payload. The whole payload must be used.
pub fn decode(data: &[u8]) -> Result<Message, VoxError> {
    if data.len() > MAX_PAYLOAD {
        return Err(VoxError::TooBig);
    }
    let mut r = Reader { data, at: 0 };
    let version = r.u8()?;
    if version != VERSION {
        return Err(VoxError::Version(version));
    }
    let kind = r.u8()?;
    let m = match kind {
        KIND_HELLO => Message::Hello { parts: r.u8()? },
        KIND_OFFERS => {
            let window = r.u8()? as i8;
            let entity = r.i32()?;
            let prof = r.u8()?;
            let level = r.u8()?;
            let n = r.u8()? as usize;
            if n > MAX_OFFERS {
                return Err(VoxError::Count);
            }
            let mut offers = Vec::with_capacity(n);
            for _ in 0..n {
                let a = r.slot()?;
                let b = r.slot()?;
                let res = r.slot()?;
                let uses = r.i16()?;
                let max = r.i16()?;
                let tier = r.u8()?;
                offers.push(OfferRow { a, b, r: res, uses, max, tier });
            }
            Message::Offers { window, entity, prof, level, offers }
        }
        KIND_NEEDS => {
            let entity = r.i32()?;
            let progress = r.f32()?;
            let days_next = r.u8()?;
            let bad_days = r.u8()?;
            let n = r.u8()? as usize;
            if n > MAX_NEEDS {
                return Err(VoxError::Count);
            }
            let mut needs = Vec::with_capacity(n);
            for _ in 0..n {
                let need = r.u8()?;
                let state = r.u8()?;
                let hint = r.u8()?;
                let have = r.i16()?;
                let want = r.i16()?;
                needs.push(NeedRow { need, state, hint, have, want });
            }
            let happiness = r.u8()?;
            let size_pct = r.i16()?;
            let happy_pct = r.i16()?;
            let mourn_pct = r.u8()?;
            let mourn_days = r.u8()?;
            let days_to_reroll = r.u8()?;
            let supply_iron = r.i16()?;
            let supply_diamond = r.i16()?;
            Message::Needs { entity, progress, days_next, bad_days, needs, happiness, size_pct, happy_pct, mourn_pct, mourn_days, days_to_reroll, supply_iron, supply_diamond }
        }
        KIND_PICK => Message::Pick { window: r.u8()? as i8, offer: r.u8()? },
        KIND_VILLAGE_INFO | KIND_VILLAGE_REFRESH => {
            let village = r.i32()?;
            let role = r.u8()?;
            let name = r.string()?;
            let kingdom = r.string()?;
            let n = r.u8()? as usize;
            if n > MAX_KINGS {
                return Err(VoxError::Count);
            }
            let mut kings = Vec::with_capacity(n);
            for _ in 0..n {
                kings.push(r.string()?);
            }
            let n = r.u8()? as usize;
            if n > MAX_MEMBERS {
                return Err(VoxError::Count);
            }
            let mut members = Vec::with_capacity(n);
            for _ in 0..n {
                members.push(r.string()?);
            }
            let ledger = if r.u8()? != 0 { Some([r.i32()?, r.i32()?, r.i32()?]) } else { None };
            let invite_only = r.u8()? != 0;
            let happiness = r.u8()?;
            let population = r.i16()?;
            let size_pct = r.i16()?;
            let mourn_pct = r.u8()?;
            let mourn_days = r.u8()?;
            let guard_morale = r.u8()? as i8;
            let m = r.u8()? as usize;
            if m > MAX_VILLAGERS {
                return Err(VoxError::Count);
            }
            let mut villagers = Vec::with_capacity(m);
            for _ in 0..m {
                let entity = r.i32()?;
                let (prof, level, days_next, bad_days) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
                let need_bits = u16::from_be_bytes([r.u8()?, r.u8()?]);
                villagers.push(VillagerRow { entity, prof, level, days_next, bad_days, need_bits });
            }
            let info = Message::VillageInfo { village, role, name, kingdom, kings, members, ledger, invite_only, happiness, population, size_pct, mourn_pct, mourn_days, guard_morale, villagers };
            if kind == KIND_VILLAGE_REFRESH {
                Message::VillageRefresh(Box::new(info))
            } else {
                info
            }
        }
        KIND_INSPECT => Message::Inspect { entity: r.i32()? },
        KIND_GUARDS => {
            let village = r.i32()?;
            let (coverage, tier, sectors) = (r.u8()?, r.u8()?, r.u8()?);
            let n = r.u8()? as usize;
            if n > MAX_PATROLS {
                return Err(VoxError::Count);
            }
            let mut patrols = Vec::with_capacity(n);
            for _ in 0..n {
                let id = r.u8()?;
                let name = r.string()?;
                patrols.push(PatrolRow { id, name, pin: r.u8()? as i8, sector: r.u8()? as i8 });
            }
            let m = r.u8()? as usize;
            if m > MAX_GUARDS {
                return Err(VoxError::Count);
            }
            let mut guards = Vec::with_capacity(m);
            for _ in 0..m {
                let entity = r.i32()?;
                let rank = r.u8()?;
                let merit = u16::from_be_bytes([r.u8()?, r.u8()?]);
                guards.push(GuardRow { entity, rank, merit, form: r.u8()?, morale: r.u8()?, patrol: r.u8()?, level: r.u8()?, armour: r.u8()?, weapon: r.u8()?, billeted: r.u8()? != 0 });
            }
            Message::Guards { village, coverage, tier, sectors, patrols, guards }
        }
        KIND_PATROL_EDIT => Message::PatrolEdit { village: r.i32()?, op: r.u8()?, entity: r.i32()?, patrol: r.u8()?, sector: r.u8()? as i8, name: r.string()? },
        KIND_TITLE => Message::Title { kind: r.u8()?, tier: r.u8()?, name: r.string()? },
        KIND_HAPPY => {
            let village = r.i32()?;
            let (needs, needs_max, safety, leisure) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
            let n = r.u8()? as usize;
            if n > MAX_HAPPY_ROWS {
                return Err(VoxError::Count);
            }
            let mut rows = Vec::with_capacity(n);
            for _ in 0..n {
                rows.push(HappyRow { part: r.u8()?, input: r.u8()?, have: r.i16()?, want: r.i16()? });
            }
            Message::Happy { village, needs, needs_max, safety, leisure, rows }
        }
        KIND_PRICE => {
            let window = r.u8()? as i8;
            let entity = r.i32()?;
            let mut parts = PriceParts { who: r.u8()?, size_pct: r.i16()?, happy_pct: r.i16()?, clamp_pct: r.i16()?, stranger_pct: r.i16()?, defender_pct: 0 };
            let n = r.u8()? as usize;
            if n > MAX_OFFERS {
                return Err(VoxError::Count);
            }
            let mut rows = Vec::with_capacity(n);
            for _ in 0..n {
                rows.push(PriceRow { mode: r.u8()?, base: r.i16()?, size: r.i16()?, happy: r.i16()?, clamp: r.i16()?, stranger: r.i16()?, defender: 0, shown: r.i16()? });
            }
            if r.at < r.data.len() {
                parts.defender_pct = r.i16()?;
                for row in &mut rows {
                    row.defender = r.i16()?;
                }
            }
            Message::Price { window, entity, parts, rows }
        }
        KIND_UI => Message::Ui { flags: r.u8()? },
        KIND_SETUP_STATUS => Message::SetupStatus {
            x: r.i32()?,
            y: r.i32()?,
            z: r.i32()?,
            reply: r.u8()? != 0,
            inside: r.u8()? != 0,
            village: r.i32()?,
            name: r.string()?,
            distance: r.i16()?,
            radius: r.i16()?,
            room: r.u8()?,
            floor: r.i16()?,
            consul: r.u8()?,
            free: r.i16()?,
        },
        KIND_SETUP_ASK => Message::SetupAsk { x: r.i32()?, y: r.i32()?, z: r.i32()? },
        KIND_HISTORY => {
            let village = r.i32()?;
            let n = r.u8()? as usize;
            if n > MAX_HISTORY {
                return Err(VoxError::Count);
            }
            let mut rows = Vec::with_capacity(n);
            for _ in 0..n {
                rows.push(HistoryRow { day: r.i32()?, kind: r.u8()?, arg: r.u8()?, arg2: r.u8()? });
            }
            Message::History { village, rows }
        }
        KIND_PROGRESS => {
            let (window, entity, xp, from, to, locked) = (r.u8()? as i8, r.i32()?, r.i32()?, r.i32()?, r.i32()?, r.u8()? != 0);
            let n = r.u8()? as usize;
            if n > MAX_PROGRESS_NEEDS {
                return Err(VoxError::Count);
            }
            let mut needs = Vec::with_capacity(n);
            for _ in 0..n {
                needs.push(ProgressNeed { need: r.u8()?, have: r.i16()?, want: r.i16()? });
            }
            Message::Progress { window, entity, xp, from, to, locked, needs }
        }
        KIND_STORES => {
            let village = r.i32()?;
            let n = r.u8()? as usize;
            if n > MAX_STORES {
                return Err(VoxError::Count);
            }
            let mut stores = Vec::with_capacity(n);
            for _ in 0..n {
                let (x, y, z, prof, carrying) = (r.i32()?, r.i32()?, r.i32()?, r.u8()?, r.u8()? != 0);
                let k = r.u8()? as usize;
                if k > MAX_STORE_ITEMS {
                    return Err(VoxError::Count);
                }
                let mut items = Vec::with_capacity(k);
                for _ in 0..k {
                    items.push(StoreItem { item: r.i16()?, damage: r.i16()?, count: r.u8()? });
                }
                stores.push(StoreRow { x, y, z, prof, carrying, items });
            }
            Message::Stores { village, stores }
        }
        KIND_ASK => Message::Ask { what: r.u8()? },
        KIND_STATION => {
            let (x, y, z, prof, worker_level, worker_xp, unknown) = (r.i32()?, r.i32()?, r.i32()?, r.u8()?, r.u8()?, r.i32()?, r.u8()? != 0);
            let n = r.u8()? as usize;
            if n > MAX_STORE_ITEMS {
                return Err(VoxError::Count);
            }
            let mut store = Vec::with_capacity(n);
            for _ in 0..n {
                store.push(StoreItem { item: r.i16()?, damage: r.i16()?, count: r.u8()? });
            }
            let k = r.u8()? as usize;
            if k > MAX_STATION_REQS {
                return Err(VoxError::Count);
            }
            let mut reqs = Vec::with_capacity(k);
            for _ in 0..k {
                reqs.push(StationReq { level: r.u8()?, kind: r.u8()?, have: r.i16()?, want: r.i16()? });
            }
            Message::Station { x, y, z, prof, worker_level, worker_xp, unknown, store, reqs }
        }
        KIND_VILLAGE_EDIT => Message::VillageEdit { village: r.i32()?, op: r.u8()?, text: r.string()? },
        k => return Err(VoxError::Kind(k)),
    };
    if r.at != data.len() {
        return Err(VoxError::Length);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Message> {
        let book = WireSlot { id: 403, count: 1, damage: 0, tag: Some(vec![1, 2, 3, 4, 5]) };
        vec![
            Message::Hello { parts: 0b1111 },
            Message::Offers {
                window: 7,
                entity: 123_456,
                prof: 5,
                level: 3,
                offers: vec![
                    OfferRow { a: WireSlot::new(388, 34, 0), b: book.clone(), r: WireSlot::new(1, 1, 0), uses: 1, max: 3, tier: 2 },
                    OfferRow { a: WireSlot::new(296, 20, 0), b: WireSlot::empty(), r: book, uses: 0, max: 16, tier: 0 },
                ],
            },
            Message::Offers { window: -1, entity: -5, prof: 0, level: 1, offers: vec![] },
            Message::Needs {
                entity: -2,
                progress: 1.5,
                days_next: 2,
                bad_days: 1,
                needs: vec![
                    NeedRow { need: 0, state: 0, hint: hint::NONE, have: 0, want: 0 },
                    NeedRow { need: 1, state: 1, hint: hint::HOME_TOO_SMALL, have: 9, want: 12 },
                    NeedRow { need: 6, state: 3, hint: hint::LEVEL_WARNING, have: -1, want: 2 },
                ],
                happiness: 64,
                size_pct: 20,
                happy_pct: -5,
                mourn_pct: 30,
                mourn_days: 5,
                days_to_reroll: 1,
                supply_iron: 24,
                supply_diamond: 3,
            },
            Message::Pick { window: 3, offer: 12 },
            Message::VillageInfo {
                village: 4,
                role: ROLE_KING,
                name: "Oakvale".to_string(),
                kingdom: "Westmark".to_string(),
                kings: vec!["Steve".to_string()],
                members: vec!["Alex".to_string(), "Sam".to_string()],
                ledger: Some([-120, 64, 33]),
                invite_only: true,
                happiness: 72,
                population: 23,
                size_pct: 26,
                mourn_pct: 30,
                mourn_days: 4,
                guard_morale: -1,
                villagers: vec![
                    VillagerRow { entity: 9, prof: 5, level: 3, days_next: 2, bad_days: 0, need_bits: 0b0011_1111 },
                    VillagerRow { entity: -3, prof: 17, level: 1, days_next: 0, bad_days: 2, need_bits: 0 },
                ],
            },
            Message::VillageInfo {
                village: 0,
                role: ROLE_STRANGER,
                name: String::new(),
                kingdom: String::new(),
                kings: vec![],
                members: vec![],
                ledger: None,
                invite_only: false,
                happiness: 0,
                population: 0,
                size_pct: 0,
                mourn_pct: 0,
                mourn_days: 0,
                guard_morale: 55,
                villagers: vec![],
            },
            Message::VillageEdit { village: 4, op: EDIT_RENAME, text: "New Oakvale".to_string() },
            Message::VillageEdit { village: 4, op: EDIT_ADD_MEMBER, text: "Steve".to_string() },
            Message::VillageEdit { village: 4, op: EDIT_JOIN, text: String::new() },
            Message::VillageEdit { village: 4, op: EDIT_SET_KINGDOM, text: "Westmark".to_string() },
            Message::VillageEdit { village: 4, op: EDIT_INVITE_ONLY, text: "1".to_string() },
            Message::VillageEdit { village: 4, op: EDIT_LEAVE, text: String::new() },
            Message::Inspect { entity: -77 },
            Message::Happy {
                village: 3,
                needs: 38,
                needs_max: 50,
                safety: 15,
                leisure: 9,
                rows: vec![HappyRow { part: part::SAFETY, input: happy_input::GUARDS, have: 2, want: 3 }, HappyRow { part: part::LEISURE, input: happy_input::JUKEBOX, have: 0, want: 1 }],
            },
            Message::Price {
                window: 4,
                entity: 99,
                parts: PriceParts { who: who::STRANGER, size_pct: 10, happy_pct: -12, clamp_pct: 0, stranger_pct: 50, defender_pct: 0 },
                rows: vec![PriceRow { mode: price_mode::SELL, base: 12, size: 12, happy: -14, clamp: 0, stranger: 59, defender: 0, shown: 18 }],
            },
            Message::Ui { flags: ui::NEED_HINTS | ui::PRICE },
            Message::SetupStatus { x: -5, y: 64, z: 300, reply: true, inside: true, village: 7, name: "Oakvale".into(), distance: 12, radius: 20, room: setup_room::TOO_SMALL, floor: 31, consul: setup_consul::FREE, free: 2 },
            Message::SetupStatus { x: 1, y: 2, z: 3, reply: false, inside: false, village: -1, name: String::new(), distance: -1, radius: 0, room: setup_room::OPEN, floor: 0, consul: setup_consul::NONE, free: 0 },
            Message::SetupAsk { x: -5, y: 64, z: 300 },
            Message::History { village: 3, rows: vec![HistoryRow { day: 41, kind: history::DEATH, arg: 3, arg2: 1 }, HistoryRow { day: 43, kind: history::TIER, arg: 2, arg2: 0 }] },
            Message::Progress { window: 6, entity: 77, xp: 82, from: 70, to: 150, locked: true, needs: vec![ProgressNeed { need: 3, have: 12, want: 20 }, ProgressNeed { need: 4, have: 1, want: 1 }] },
            Message::Progress { window: -1, entity: -5, xp: 0, from: 0, to: 10, locked: false, needs: vec![] },
            Message::Stores {
                village: 4,
                stores: vec![
                    StoreRow { x: -3, y: 64, z: 90, prof: 8, carrying: true, items: vec![StoreItem { item: 306, damage: 12, count: 1 }, StoreItem { item: 297, damage: 0, count: 64 }] },
                    StoreRow { x: 1, y: 70, z: 2, prof: 1, carrying: false, items: vec![] },
                ],
            },
            Message::Stores { village: 0, stores: vec![] },
            Message::Ask { what: ask::STORES },
            Message::Ask { what: ask::TRADER },
            Message::Station {
                x: -7,
                y: 64,
                z: 1200,
                prof: 1,
                worker_level: 2,
                worker_xp: 34,
                unknown: true,
                store: vec![StoreItem { item: 296, damage: 0, count: 64 }],
                reqs: vec![StationReq { level: 2, kind: 2, have: 12, want: 16 }, StationReq { level: 5, kind: 1, have: -1, want: 60 }],
            },
            Message::Station { x: 0, y: 0, z: 0, prof: 15, worker_level: 0, worker_xp: 0, unknown: false, store: vec![], reqs: vec![] },
        ]
    }

    #[test]
    fn every_message_round_trips() {
        for m in samples() {
            let bytes = encode(&m).unwrap();
            assert_eq!(bytes[0], VERSION);
            assert_eq!(decode(&bytes).unwrap(), m, "{m:?}");
        }
    }

    /// Sync audit 1116: kind 19 carries a VillageInfo body, round-trips, refuses any other inner message and an old decoder meets it as an unknown kind.
    #[test]
    fn a_village_refresh_is_a_village_info_under_kind_19() {
        let info = samples().into_iter().find(|m| matches!(m, Message::VillageInfo { .. })).unwrap();
        let r = Message::VillageRefresh(Box::new(info.clone()));
        let bytes = encode(&r).unwrap();
        assert_eq!(bytes[1], KIND_VILLAGE_REFRESH);
        assert_eq!(KIND_VILLAGE_REFRESH, 19);
        assert_eq!(&bytes[2..], &encode(&info).unwrap()[2..]);
        assert_eq!(decode(&bytes).unwrap(), r);
        assert_eq!(decode(&encode(&info).unwrap()).unwrap(), info);
        assert!(encode(&Message::VillageRefresh(Box::new(Message::Hello { parts: 1 }))).is_err());
        for cut in 2..bytes.len() {
            assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn the_alpha_4_messages_refuse_too_many_rows_and_cut_payloads() {
        let rows = vec![HappyRow { part: 0, input: 0, have: 0, want: 0 }; MAX_HAPPY_ROWS + 1];
        assert_eq!(encode(&Message::Happy { village: 1, needs: 0, needs_max: 50, safety: 0, leisure: 0, rows }), Err(VoxError::Count));
        let rows = vec![HistoryRow { day: 0, kind: 0, arg: 0, arg2: 0 }; MAX_HISTORY + 1];
        assert_eq!(encode(&Message::History { village: 1, rows }), Err(VoxError::Count));
        for m in samples().into_iter().filter(|m| matches!(m, Message::Happy { .. } | Message::Price { .. } | Message::History { .. } | Message::Ui { .. } | Message::SetupStatus { .. } | Message::SetupAsk { .. })) {
            let ok = encode(&m).unwrap();
            for cut in 2..ok.len() {
                assert!(decode(&ok[..cut]).is_err(), "{m:?} cut at {cut}");
            }
        }
    }

    #[test]
    fn a_defenders_discount_rides_as_a_tail_and_a_price_without_one_is_the_old_message() {
        let parts = PriceParts { who: who::STRANGER, size_pct: 10, happy_pct: -12, clamp_pct: 0, stranger_pct: 50, defender_pct: -20 };
        let row = PriceRow { mode: price_mode::SELL, base: 12, size: 12, happy: -14, clamp: 0, stranger: 89, defender: -30, shown: 18 };
        let m = Message::Price { window: 4, entity: 99, parts, rows: vec![row, PriceRow { defender: -2, ..row }] };
        let bytes = encode(&m).unwrap();
        assert_eq!(decode(&bytes), Ok(m.clone()));
        // a half tail is refused, a tail with a row missing too
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode(&bytes[..bytes.len() - 2]).is_err());
        // without a discount: no tail (the bytes an older client reads), and the decoder reads that as no discount
        let plain = Message::Price { window: 4, entity: 99, parts: PriceParts { defender_pct: 0, ..parts }, rows: vec![PriceRow { defender: 0, ..row }] };
        let old = encode(&plain).unwrap();
        assert_eq!(old.len(), 2 + 1 + 4 + 1 + 8 + 1 + 13);
        assert_eq!(decode(&old), Ok(plain));
    }

    #[test]
    fn the_vox_alpha_5_messages_have_their_kinds_limits_and_cut_payloads() {
        // the next free kinds after the setup screen's; an older decoder meets them as unknown kinds and ignores the message
        assert_eq!([KIND_PROGRESS, KIND_STORES, KIND_ASK], [16, 17, 18]);
        let item = StoreItem { item: 1, damage: 0, count: 1 };
        let row = |n: usize| StoreRow { x: 0, y: 0, z: 0, prof: 0, carrying: false, items: vec![item; n] };
        assert_eq!(encode(&Message::Stores { village: 1, stores: vec![row(MAX_STORE_ITEMS + 1)] }), Err(VoxError::Count));
        assert_eq!(encode(&Message::Stores { village: 1, stores: vec![row(0); MAX_STORES + 1] }), Err(VoxError::Count));
        assert!(encode(&Message::Stores { village: 1, stores: vec![row(MAX_STORE_ITEMS); MAX_STORES] }).is_ok(), "a full message fits the payload limit");
        let need = ProgressNeed { need: 0, have: 0, want: 0 };
        assert_eq!(encode(&Message::Progress { window: 1, entity: 1, xp: 0, from: 0, to: 1, locked: false, needs: vec![need; MAX_PROGRESS_NEEDS + 1] }), Err(VoxError::Count));
        // a count above the limit on the wire is refused before anything is allocated
        let mut many = vec![VERSION, KIND_STORES, 0, 0, 0, 1, (MAX_STORES + 1) as u8];
        many.extend(vec![0xFFu8; 32]);
        assert_eq!(decode(&many), Err(VoxError::Count));
        for m in samples().into_iter().filter(|m| matches!(m, Message::Progress { .. } | Message::Stores { .. } | Message::Ask { .. })) {
            let ok = encode(&m).unwrap();
            for cut in 2..ok.len() {
                assert!(decode(&ok[..cut]).is_err(), "{m:?} cut at {cut}");
            }
            let mut more = ok.clone();
            more.push(0);
            assert_eq!(decode(&more), Err(VoxError::Length), "leftover bytes");
        }
    }

    #[test]
    fn a_slot_converts_to_and_from_the_vanilla_layout() {
        let book = WireSlot { id: 403, count: 1, damage: 0, tag: Some(vec![31, 139, 8, 0]) };
        for s in [WireSlot::empty(), WireSlot::new(388, 24, 0), book] {
            let bytes = s.to_vanilla();
            assert_eq!(WireSlot::from_vanilla(&bytes), Some(s.clone()));
            for cut in 0..bytes.len() {
                assert!(WireSlot::from_vanilla(&bytes[..cut]).is_none() || cut == 2 && s.id < 0, "cut {cut}");
            }
        }
        assert_eq!(WireSlot::new(1, 2, 3).to_vanilla(), vec![0, 1, 2, 0, 3, 0xFF, 0xFF]);
    }

    #[test]
    fn a_bad_payload_is_refused_not_misread() {
        let ok = encode(&samples()[1]).unwrap();
        assert_eq!(decode(&[]), Err(VoxError::Length));
        assert_eq!(decode(&[9, KIND_HELLO, 1]), Err(VoxError::Version(9)));
        assert_eq!(decode(&[VERSION, 77]), Err(VoxError::Kind(77)));
        assert_eq!(decode(&[VERSION, KIND_HELLO]), Err(VoxError::Length));
        assert_eq!(decode(&[VERSION, KIND_HELLO, 1, 0]), Err(VoxError::Length), "leftover bytes");
        for cut in 2..ok.len() {
            assert!(decode(&ok[..cut]).is_err(), "cut at {cut}");
        }
        assert_eq!(decode(&vec![0u8; MAX_PAYLOAD + 1]), Err(VoxError::TooBig));
        // a count above the limit
        let mut many = vec![VERSION, KIND_OFFERS, 0, 0, 0, 0, 0, 5, 1, (MAX_OFFERS + 1) as u8];
        many.extend(vec![0xFFu8; 64]);
        assert_eq!(decode(&many), Err(VoxError::Count));
    }

    #[test]
    fn village_texts_are_limited_and_must_be_utf8() {
        let long = Message::VillageEdit { village: 1, op: EDIT_RENAME, text: "x".repeat(MAX_NAME + 1) };
        assert_eq!(encode(&long), Err(VoxError::Text));
        let mut bad = vec![VERSION, KIND_VILLAGE_EDIT, 0, 0, 0, 1, EDIT_RENAME, 0, 2, 0xFF, 0xFE];
        assert_eq!(decode(&bad), Err(VoxError::Text));
        bad[8] = 200;
        assert_eq!(decode(&bad), Err(VoxError::Text), "a length above the limit");
    }

    #[test]
    fn the_register_message_names_the_channel() {
        assert!(CHANNEL.len() <= 20);
        assert!(registers(&register_payload()));
        assert!(registers(b"MCRS|Ench\0MCRS|Vox"));
        assert!(!registers(b"MCRS|Ench"));
        // the enter feature is a channel of its own: an older client never lists it
        assert!(ENTER_CHANNEL.len() <= 20);
        assert!(lists_enter(b"MCRS|Vox MCRS|Vox.Enter") && !lists_enter(&register_payload()) && !lists_enter(b"MCRS|Vox.EnterX"));
    }

    #[test]
    fn the_setup_screen_is_a_channel_of_its_own() {
        assert!(SETUP_CHANNEL.len() <= 20);
        assert!(lists_setup(b"MCRS|Vox MCRS|Vox.Setup") && !lists_setup(&register_payload()) && !lists_setup(b"MCRS|Vox.SetupX") && !lists_setup(b"MCRS|Vox.Enter"));
        // an older client's decoder meets the new kinds as an unknown kind (it ignores the message)
        let bytes = encode(&Message::SetupAsk { x: 1, y: 2, z: 3 }).unwrap();
        assert_eq!(&bytes[..2], &[VERSION, KIND_SETUP_ASK]);
        assert_eq!(decode(&[VERSION, 99]), Err(VoxError::Kind(99)));
    }

    #[test]
    fn title_kind_2_round_trips() {
        let m = Message::Title { kind: TITLE_ENTER, tier: 3, name: "Oakham".into() };
        let bytes = encode(&m).expect("encodes");
        assert_eq!(&bytes[..3], &[VERSION, KIND_TITLE, TITLE_ENTER]);
        assert_eq!(decode(&bytes), Ok(m));
        let unnamed = Message::Title { kind: TITLE_ENTER, tier: 0, name: String::new() };
        assert_eq!(decode(&encode(&unnamed).expect("encodes")), Ok(unnamed));
    }

    #[test]
    fn the_alpha_2_messages_round_trip() {
        let g = Message::Guards {
            village: 7,
            coverage: 75,
            tier: 2,
            sectors: 8,
            patrols: vec![PatrolRow { id: 1, name: "I Century".into(), pin: -1, sector: 3 }, PatrolRow { id: 2, name: "II Century".into(), pin: 2, sector: -1 }],
            guards: vec![GuardRow { entity: 41, rank: 3, merit: 300, form: 6, morale: 80, patrol: 1, level: 4, armour: 2, weapon: 2, billeted: true }, GuardRow { entity: 42, rank: 0, merit: 0, form: 0, morale: 30, patrol: 0, level: 1, armour: 0, weapon: 0, billeted: false }],
        };
        let e = Message::PatrolEdit { village: 7, op: PATROL_PIN, entity: 41, patrol: 2, sector: -1, name: String::new() };
        let t = Message::Title { kind: TITLE_TIER_UP, tier: 2, name: "Oakham".into() };
        for m in [g, e, t, Message::Hello { parts: 0xFF }] {
            assert_eq!(decode(&encode(&m).expect("encodes")), Ok(m));
        }
        // limits and truncation are refused, never a panic
        let too_many = Message::Guards { village: 1, coverage: 0, tier: 0, sectors: 4, patrols: Vec::new(), guards: vec![GuardRow { entity: 1, rank: 0, merit: 0, form: 0, morale: 0, patrol: 0, level: 1, armour: 0, weapon: 0, billeted: false }; MAX_GUARDS + 1] };
        assert_eq!(encode(&too_many), Err(VoxError::Count));
        let bytes = encode(&Message::Title { kind: 1, tier: 0, name: "Vale".into() }).expect("encodes");
        assert_eq!(decode(&bytes[..bytes.len() - 1]), Err(VoxError::Length));
        // the kinds do not collide with the alpha-1 ones
        assert_eq!([KIND_INSPECT, KIND_GUARDS, KIND_PATROL_EDIT, KIND_TITLE], [6, 7, 8, 9]);
    }
}
