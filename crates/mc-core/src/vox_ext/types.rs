//! VOX data types (`docs/extensions/villagers/PLAN.md` 2.1 and 2.2): the profession table, the needs, the per-villager and per-village state
//! (the shapes of the `Vox` entity compound and of `mcrs_villages.dat`). Pure data, no world access; WP-A/C fill in the behaviour.

use crate::chunk::BlockPos;
use crate::item::ItemStack;
use mc_backports::ids;

/// The profession of a villager under VOX (plan 1.1; the id is what the `Vox.Prof` byte and the entity metadata carry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Prof {
    Unemployed = 0,
    Farmer = 1,
    Fisherman = 2,
    Shepherd = 3,
    Fletcher = 4,
    Librarian = 5,
    Cartographer = 6,
    Cleric = 7,
    Armorer = 8,
    Weaponsmith = 9,
    Toolsmith = 10,
    Butcher = 11,
    Leatherworker = 12,
    Mason = 13,
    Nitwit = 14,
    Guard = 15,
    /// The village's Consul (plan section 6; id 16 is kept for the alpha-2 bandit).
    Consul = 17,
}

/// The block ids that are not backport blocks: the brewing stand and the cauldron (1.6.4's own).
pub const BREWING_STAND: u16 = 117;
pub const CAULDRON: u16 = 118;
/// The enchanting table: the librarian's workstation (plan 7).
pub const ENCHANTING_TABLE: u16 = 116;

impl Prof {
    /// Every profession, in id order.
    pub const ALL: [Prof; 17] = [
        Prof::Unemployed,
        Prof::Farmer,
        Prof::Fisherman,
        Prof::Shepherd,
        Prof::Fletcher,
        Prof::Librarian,
        Prof::Cartographer,
        Prof::Cleric,
        Prof::Armorer,
        Prof::Weaponsmith,
        Prof::Toolsmith,
        Prof::Butcher,
        Prof::Leatherworker,
        Prof::Mason,
        Prof::Nitwit,
        Prof::Guard,
        Prof::Consul,
    ];

    pub fn id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Prof> {
        Prof::ALL.iter().copied().find(|p| p.id() == id)
    }

    /// The workstation block (the job site) of the profession; none for the unemployed and the nitwit.
    pub fn workstation(self) -> Option<u16> {
        Some(match self {
            Prof::Unemployed | Prof::Nitwit => return None,
            Prof::Farmer => ids::COMPOSTER,
            Prof::Fisherman => ids::BARREL,
            Prof::Shepherd => ids::LOOM,
            Prof::Fletcher => ids::FLETCHING_TABLE,
            Prof::Librarian => ENCHANTING_TABLE,
            Prof::Cartographer => ids::CARTOGRAPHY_TABLE,
            Prof::Cleric => BREWING_STAND,
            Prof::Armorer => ids::KILN,
            Prof::Weaponsmith => ids::GRINDSTONE,
            Prof::Toolsmith => ids::SMITHING_TABLE,
            Prof::Butcher => ids::BUTCHER_BLOCK,
            Prof::Leatherworker => CAULDRON,
            Prof::Mason => ids::STONECUTTER,
            Prof::Guard => ids::GUARD_POST,
            Prof::Consul => ids::LEDGER,
        })
    }

    /// The profession whose job site is this block.
    pub fn for_workstation(block: u16) -> Option<Prof> {
        Prof::ALL.iter().copied().find(|p| p.workstation() == Some(block))
    }

    /// The 1.6.4 `Profession` int (the family; 5 is the generic one of the unemployed and the nitwit).
    pub fn family(self) -> i32 {
        match self {
            Prof::Unemployed | Prof::Nitwit | Prof::Consul => 5,
            Prof::Farmer | Prof::Fisherman | Prof::Shepherd | Prof::Fletcher => 0,
            Prof::Librarian | Prof::Cartographer => 1,
            Prof::Cleric => 2,
            Prof::Armorer | Prof::Weaponsmith | Prof::Toolsmith | Prof::Mason | Prof::Guard => 3,
            Prof::Butcher | Prof::Leatherworker => 4,
        }
    }

    /// The English name (the trading screen's title: "Journeyman Librarian").
    pub fn name(self) -> &'static str {
        match self {
            Prof::Unemployed => "Unemployed",
            Prof::Farmer => "Farmer",
            Prof::Fisherman => "Fisherman",
            Prof::Shepherd => "Shepherd",
            Prof::Fletcher => "Fletcher",
            Prof::Librarian => "Librarian",
            Prof::Cartographer => "Cartographer",
            Prof::Cleric => "Cleric",
            Prof::Armorer => "Armorer",
            Prof::Weaponsmith => "Weaponsmith",
            Prof::Toolsmith => "Toolsmith",
            Prof::Butcher => "Butcher",
            Prof::Leatherworker => "Leatherworker",
            Prof::Mason => "Mason",
            Prof::Nitwit => "Nitwit",
            Prof::Guard => "Guard",
            Prof::Consul => "Consul",
        }
    }
}

/// The English names of the five levels.
pub const LEVEL_NAMES: [&str; 5] = ["Novice", "Apprentice", "Journeyman", "Expert", "Master"];

/// One need of a villager (plan 1.3); the `u8` is the code of the `MCRS|Vox` Needs message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Need {
    HomeBed = 0,
    HomeSpace = 1,
    HomeDecor = 2,
    Food = 3,
    Social = 4,
    Freedom = 5,
    RoleBasic = 6,
    RoleAdvanced = 7,
    GuardMorale = 8,
    GuardOutside = 9,
    Family = 10,
}

impl Need {
    pub const ALL: [Need; 11] = [
        Need::HomeBed,
        Need::HomeSpace,
        Need::HomeDecor,
        Need::Food,
        Need::Social,
        Need::Freedom,
        Need::RoleBasic,
        Need::RoleAdvanced,
        Need::GuardMorale,
        Need::GuardOutside,
        Need::Family,
    ];

    pub fn from_code(c: u8) -> Option<Need> {
        Need::ALL.get(c as usize).copied()
    }
}

/// How a need stands (the `state` byte of a Needs row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NeedState {
    Met = 0,
    Unmet = 1,
    /// Does not apply to this villager (a nitwit has no role).
    NotApplicable = 2,
    /// Unmet, and the villager is about to lose a level.
    Warn = 3,
}

impl NeedState {
    pub fn from_code(c: u8) -> Option<NeedState> {
        Some(match c {
            0 => NeedState::Met,
            1 => NeedState::Unmet,
            2 => NeedState::NotApplicable,
            3 => NeedState::Warn,
            _ => return None,
        })
    }
}

/// One row of the needs panel: the need, its state, the hint code (a table in `mc-net`'s `vox_channel`), and what the villager has against what
/// it wants (floor cells, bookshelves, ...; 0 and 0 when the hint has no numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeedReport {
    pub need: Need,
    pub state: NeedState,
    pub hint: u8,
    pub have: i16,
    pub want: i16,
}

/// The bits of [`VoxVillager::flags`] (the runtime flags the AI sets during the day, judged at dawn).
pub mod flag {
    pub const SLEPT: i32 = 1;
    pub const WORKED: i32 = 2;
    pub const MET: i32 = 4;
    pub const ATE: i32 = 8;
    /// Runtime bits for the clients (metadata index 17): the villager is asleep in its bed now, and is angry (a bad day, a player within 16 blocks).
    pub const SLEEPING_NOW: i32 = 16;
    pub const ANGRY_NOW: i32 = 32;
}

/// One offer of a VOX trader (`Vox.Offers`): the payment slots, the result, the uses so far and the stock, and the level tier it came from.
#[derive(Clone, Debug)]
pub struct VoxOffer {
    pub a: ItemStack,
    pub b: Option<ItemStack>,
    pub r: ItemStack,
    pub uses: i32,
    pub max: i32,
    pub tier: u8,
}

/// A guard's extra state (`Vox.Guard`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct VoxGuardState {
    pub morale: i32,
    pub armour_tier: i32,
    pub weapon_tier: i32,
    /// The loot the guard's kills filled (item names).
    pub loot: Vec<String>,
}

/// The `Vox` compound of a villager entity, and of a zombie villager (plan 2.2).
#[derive(Clone, Debug)]
pub struct VoxVillager {
    /// Save version (`V`).
    pub version: u8,
    pub prof: Prof,
    /// The 1.6.4 family it was converted from (`Fam`), or its profession's family.
    pub family: i32,
    pub level: i32,
    /// Progress towards the next level, in good days.
    pub progress: f32,
    /// Bad days in a row.
    pub bad_days: i32,
    /// The profession is locked (level 2 or a first trade).
    pub locked: bool,
    pub job: Option<[i32; 3]>,
    pub bed: Option<[i32; 3]>,
    /// The 8-slot inventory.
    pub inventory: Vec<ItemStack>,
    /// [`flag`] bits.
    pub flags: i32,
    /// The offer cycle the offers were rolled for.
    pub cycle: i32,
    pub offers: Vec<VoxOffer>,
    /// The last needs report as bits (bit n: need n met).
    pub need_bits: i32,
    pub guard: Option<VoxGuardState>,
    /// The day number of the last dawn evaluation (-1: none).
    pub eval_day: i64,
    /// The world time a provisional job claim was made.
    pub claim_time: i64,
    /// The bell it meets at (a cache the claim pass refreshes).
    pub bell: Option<[i32; 3]>,
    /// The UUID of the villager a zombie villager was (a cure removes that mourning entry); (0, 0) otherwise.
    pub origin_uuid: (i64, i64),
    /// The flags of the day before (a flag set on either of the last two days counts, balance review 5).
    pub flags_prev: i32,
    /// The latest needs report (the Needs message and the Ledger list read it; not saved, rebuilt at dawn).
    pub report: Vec<NeedReport>,
    /// The day the evening meal was eaten, and the food points eaten that evening.
    pub meal_day: i64,
    pub meal_points: i32,
    /// The day of its last breeding (a villager breeds at most once a day).
    pub bred_day: i64,
    /// The day it last produced (a fisherman's catch).
    pub work_day: i64,
}

impl VoxVillager {
    /// The state of a villager seen for the first time under VOX (plan 1.13): unemployed, level 1, of the given 1.6.4 family.
    /// Whether a villager of this family may claim the workstation of `p` (a family of -1: born or spawned under VOX, no limit; the Consul's
    /// Ledger is any unemployed villager's).
    pub fn allows(&self, p: Prof) -> bool {
        self.family < 0 || p == Prof::Consul || p.family() == self.family
    }

    pub fn fresh(family: i32) -> Self {
        VoxVillager {
            version: 1,
            prof: Prof::Unemployed,
            family,
            level: 1,
            progress: 0.0,
            bad_days: 0,
            locked: false,
            job: None,
            bed: None,
            inventory: Vec::new(),
            flags: 0,
            cycle: -1,
            offers: Vec::new(),
            need_bits: 0,
            guard: None,
            eval_day: -1,
            claim_time: 0,
            bell: None,
            origin_uuid: (0, 0),
            flags_prev: 0,
            report: Vec::new(),
            meal_day: -1,
            meal_points: 0,
            bred_day: -1,
            work_day: -1,
        }
    }
}

/// One mourning entry of a village (plan 1.11): until when, and the dead villager's UUID (a cured zombie villager removes it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mourning {
    pub until: i64,
    pub uuid_most: i64,
    pub uuid_least: i64,
    /// A guard killed on patrol: half the mourning (-15 % for 3 days, user round 14).
    pub guard: bool,
}

/// One entry of `mcrs_villages.dat` (plan 2.2).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct VoxVillage {
    pub id: i32,
    pub supply_iron: i32,
    pub supply_diamond: i32,
    /// Happiness 0..=100 as of the last dawn.
    pub happiness: i32,
    pub mourning: Vec<Mourning>,
    pub last_day: i64,
    pub last_cycle: i32,
    /// The village's name (empty: unnamed), shown on entering, in the Ledger UI and on maps (plan section 6).
    pub name: String,
    /// The kingdom the village belongs to (plan 6.1).
    pub kingdom: Option<KingdomId>,
    /// The Kings: they edit the village (rename, manage Kings and members). The first claimer of the Ledger is the first King.
    pub kings: Vec<String>,
    /// The members (player names); members and strangers can view. Strangers pay the stranger fee.
    pub members: Vec<String>,
    /// The Ledger block of the village, when it has a valid one; without it everyone is a stranger.
    pub ledger: Option<BlockPos>,
    /// The vanilla village's centre and radius as of the last look (how a record is matched to a village: nearest centre within radius + 16).
    pub center: (i32, i32, i32),
    pub radius: i32,
    /// Adult villagers and guards counted at the last dawn (runtime; the Master level reads the guard ratio).
    pub adults: i32,
    pub guards: i32,
    /// The best armorer and weaponsmith level of the village at the last dawn (runtime; the guards' gear tier).
    pub smith_armour: i32,
    pub smith_weapon: i32,
    /// The mean guard morale at the last dawn (runtime).
    pub guard_morale: i32,
    /// Only Kings add members (a stranger's join is refused); a King sets it at the Ledger. Default off: anyone joins (user round 14).
    pub invite_only: bool,
}

/// The id of a kingdom in `mcrs_villages.dat`.
pub type KingdomId = i32;

/// A group of villages under one name (plan 6.1: an empire); stored in `mcrs_villages.dat` next to the villages.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Kingdom {
    pub id: KingdomId,
    pub name: String,
    pub kings: Vec<String>,
}
