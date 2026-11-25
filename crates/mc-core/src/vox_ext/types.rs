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
    /// A bandit of a hostile village (alpha 2, E5): no trades, no needs, attacks players. Never a normal villager's profession.
    Bandit = 16,
    /// The village's Consul (plan section 6).
    Consul = 17,
}

/// The block ids that are not backport blocks: the brewing stand and the cauldron (1.6.4's own).
pub const BREWING_STAND: u16 = 117;
pub const CAULDRON: u16 = 118;
/// The enchanting table: the librarian's workstation (plan 7).
pub const ENCHANTING_TABLE: u16 = 116;

impl Prof {
    /// Every profession, in id order.
    pub const ALL: [Prof; 18] = [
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
        Prof::Bandit,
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
            Prof::Unemployed | Prof::Nitwit | Prof::Bandit => return None,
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
            Prof::Unemployed | Prof::Nitwit | Prof::Consul | Prof::Bandit => 5,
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
            Prof::Bandit => "Bandit",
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

/// The activity byte of a villager (metadata index 18, `VoxVillager::activity`): what the client animates. The schedule owns 0..=5 (`world/vox/show.rs`
/// `schedule_activity` never overwrites a higher one); the event code (E4, E1) sets 6..=11 and clears them itself.
pub mod act {
    pub const IDLE: u8 = 0;
    pub const WORK: u8 = 1;
    pub const GATHER: u8 = 2;
    pub const MEAL: u8 = 3;
    pub const SLEEP: u8 = 4;
    pub const SIT: u8 = 5;
    pub const MOURN: u8 = 6;
    pub const CELEBRATE: u8 = 7;
    pub const MARCH: u8 = 8;
    pub const RING: u8 = 9;
    pub const THROW: u8 = 10;
    pub const SURRENDER: u8 = 11;
    /// The highest valid code.
    pub const MAX: u8 = 11;
}

/// The intent byte of a villager (metadata index 20, `VoxVillager::intent`; AI-4): where the walk it is on leads, for the client's body language only (head, gait,
/// the item in the hand). Bit 7 ([`NOD`]) is the short nod on arrival. Runtime, never saved; an old client ignores the index.
pub mod intent {
    pub const NONE: u8 = 0;
    pub const TO_WORK: u8 = 1;
    pub const TO_MEET: u8 = 2;
    pub const TO_BED: u8 = 3;
    pub const CARRYING: u8 = 4;
    pub const TO_FIELD: u8 = 5;
    pub const ON_WATCH: u8 = 6;
    pub const TO_POST: u8 = 7;
    pub const SHELTER: u8 = 8;
    pub const ALARM: u8 = 9;
    /// The highest valid code (without the nod bit).
    pub const MAX: u8 = 9;
    /// Set for a few ticks when the villager arrives at its place: the client nods.
    pub const NOD: u8 = 0x80;
}

/// Guard ranks (`VoxGuardState::rank`; metadata index 17 carries it in 2 bits).
pub mod rank {
    pub const NONE: u8 = 0;
    pub const LEGIONARY: u8 = 1;
    pub const OPTIO: u8 = 2;
    pub const CENTURION: u8 = 3;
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
    /// The butcher slaughtered today (cleared at the dawn: once a day, however often its pen goal restarts).
    pub const SLAUGHTERED: i32 = 1 << 21;
    /// Alpha 3 (A3-2a): the villager was woken in the night (a hit) and stays up till dawn; it gave up the walk to its bed / workstation / bell today.
    /// All four are cleared at the dawn evaluation.
    pub const WOKEN: i32 = 1 << 22;
    pub const UNREACH_BED: i32 = 1 << 23;
    pub const UNREACH_JOB: i32 = 1 << 24;
    pub const UNREACH_BELL: i32 = 1 << 25;
    /// Alpha 4 (A4-2): the villager reached / lost a level at today's dawn and the show waits for a player within 24 blocks (cleared at the next dawn evaluation).
    pub const LEVEL_UP_SHOW: i32 = 1 << 26;
    pub const LEVEL_DOWN_SHOW: i32 = 1 << 27;
    /// Alpha 4 (A4-4): the villager is on a work visit and carries the goods of its trade (a runtime bit: the goal's stop clears it, never saved).
    pub const CARRY: i32 = 1 << 28;
    /// Alpha 5 (A5-0): the villager was handed food today (a hand-out gives at most one item per receiver per day), and the carrier made today's delivery walk.
    /// Both are cleared at the dawn evaluation.
    pub const FED: i32 = 1 << 29;
    pub const DELIVERED: i32 = 1 << 30;
    /// Alpha 5 (A5-9): a guard on duty with a bow and an arrow in its post store (a runtime bit the archer check keeps; the ranged goal ends when it drops; never saved).
    pub const ARCHER: i32 = 1 << 12;
    /// H2 (F7): the guard was on duty in the night that ends at the next dawn (saved; the dawn applies the night's wear and clears it).
    pub const NIGHT_DUTY: i32 = 1 << 13;
    /// VOX-GUARD fix (playtest 0.7.16 item 9): a guard that has an attack target now (a runtime bit for the clients, metadata index 17 bit 17: the attacking arms; never saved).
    pub const FIGHTING_NOW: i32 = 1 << 14;
    /// VOX-CLERIC-SUMMON: a master cleric is casting its summon (a runtime bit for the clients, metadata index 17 bit 18: the arms raised; never saved).
    pub const CASTING_NOW: i32 = 1 << 15;
    /// VOX places P4: the villager is below half its health (a runtime bit `attend.rs` keeps every 20 ticks; a hurt villager stays away from gatherings and goes home; never saved).
    pub const HURT_NOW: i32 = 1 << 16;
}

/// A guard's duty state (`VoxVillager::duty`, `Vox.Duty`): `off -> gearing (at the post) -> on -> ungearing (at the post) -> off` (ALPHA5 1.2).
pub mod duty {
    pub const OFF: u8 = 0;
    pub const GEARING: u8 = 1;
    pub const ON: u8 = 2;
    pub const UNGEARING: u8 = 3;
    /// The highest valid code (a saved value above it reads as off).
    pub const MAX: u8 = 3;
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
    /// Alpha 2 (E1): the rank ([`rank`]), the merit (kills and nights), the kills of each of the last 3 nights (the form; index 0 is the latest), the
    /// patrol it belongs to (0 none; ids are 1-based, see [`Patrol::id`]) and whether the King set it to garrison (never patrols).
    pub rank: u8,
    pub merit: u16,
    pub form: [u8; 3],
    pub patrol: u8,
    pub garrison: bool,
    /// The world day it became a guard (ties of the rank order: the oldest first).
    pub hired: i64,
    /// Alpha 2 (E2): the barracks bed it is billeted in.
    pub billet: Option<[i32; 3]>,
    /// A3-2b (user's Q1 decision): the consecutive dawns without a kill, and whether a kill happened since the last dawn (`guards.rs` `vox_guard_dawn`).
    pub dry: u8,
    pub killed: bool,
}

impl VoxGuardState {
    /// The form: kills of the last 3 nights added up.
    pub fn form_sum(&self) -> i32 {
        self.form.iter().map(|f| *f as i32).sum()
    }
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
    /// Alpha 2: what the client animates ([`act`]); runtime, never saved (rebuilt by the schedule and the events).
    pub activity: u8,
    /// AI-4: where the current walk leads ([`intent`]) and the ticks left of the arrival nod; runtime, never saved.
    pub intent: u8,
    pub nod: u8,
    /// The world day it last moved house (E3: at most one move per 2 days; -1 never).
    pub moved_day: i64,
    /// A bandit of a hostile village (E5; `prof` is [`Prof::Bandit`] unless it is a bandit guard, which is a guard with this flag).
    pub bandit: bool,
    /// Alpha 5 (A5-0, `Vox` V4): the trade XP (`Xp`), the guard's duty state ([`duty`]; `Duty`), the stack a carrier holds on a delivery walk (`Carry`) and where it
    /// takes it (`To`). All four are saved; a V3 record loads with `xp` converted from its `progress`, no duty, nothing carried.
    pub xp: i32,
    pub duty: u8,
    pub carry: Option<ItemStack>,
    pub to: Option<[i32; 3]>,
    /// H2 (`Vox` V5, `Walks`): the delivery walks started today (cleared at the dawn evaluation; `u8::MAX`: nothing left to carry today).
    pub walks: u8,
    /// K1 (children, `vox_ext::kids`; runtime, never saved): a child's growth rate in twentieths of a tick per tick (`kids::GROW_UNKNOWN`: not known yet, rebuilt at
    /// the next check; a grown villager that still holds a rate grew up in this session and picks its trade) and the village's share of it (`kids::village_points`).
    pub kid_grow: u8,
    pub kid_vill: u8,
    /// VOX fisher (`Vox` V6, `Fish` / `FishDay`): the fish caught with the rod on the day `fish_day` (`world/vox/fisher.rs`); the station's production makes up
    /// only the rest of the day's catch. Saved, so a reload in the middle of the fishing gives no second catch.
    pub fish: u8,
    pub fish_day: i64,
    /// VOX cleric summon (`Vox` V7, `Summon`): the world time a master cleric may conjure minions again (0: ready). Saved with the cleric, so a reload (or a chunk that
    /// unloads) does not reset the cooldown (`world/vox/minions.rs`).
    pub summon_cd: i64,
    /// VOX fisher: the bobber the villager shows ([`super::fishing::pack`], metadata index 21); runtime, never saved (a loaded fisherman casts again).
    pub hook: i32,
    /// The client's tick (`Entity.ticks`) at which `hook` last changed, for the flight of the cast and the reel. Client only: the server never reads it.
    pub hook_tick: i32,
    /// The fixed look the server sent (metadata 19, a byte of the uuid hash): picks the face, so it survives a chunk reload and a restart. Client-side only, never saved; `None`: no server value.
    pub look: Option<u8>,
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
            version: crate::world::vox::nbt::VERSION as u8,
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
            activity: 0,
            intent: 0,
            nod: 0,
            moved_day: -1,
            bandit: false,
            xp: 0,
            duty: duty::OFF,
            carry: None,
            to: None,
            walks: 0,
            kid_grow: crate::vox_ext::kids::GROW_UNKNOWN,
            kid_vill: 0,
            fish: 0,
            fish_day: -1,
            summon_cd: 0,
            hook: 0,
            hook_tick: 0,
            look: None,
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
    /// Alpha 2 (E1): the patrol groups, and the share of the ring sectors covered tonight (0..=100).
    pub patrols: Vec<Patrol>,
    pub coverage: u8,
    /// Alpha 2 (E4): the tier ([`tier`]), the dawns in a row below it, the dawns in a row at festival happiness, the days of the last feast and festival
    /// (0: never; day 0 never has one), the world time the feast's leisure bonus ends, and the next re-roll draws the rare roll twice.
    pub tier: u8,
    pub tier_low: u8,
    pub h_streak: u8,
    pub last_feast: i64,
    pub last_festival: i64,
    pub feast_until: i64,
    pub extra_rare: bool,
    /// A promotion happened at the last dawn (the ceremony at the next gather), a villager died (the funeral at the next gather).
    pub rank_changed: bool,
    pub funeral_due: bool,
    /// Alpha 2 (E5): a hostile (bandit) village, the bandit guards still alive (counted down on every death, unloaded ones too), the vault's chest
    /// (empty until the conquest) and the bell chests (E3; up to 2).
    pub hostile: bool,
    pub bandit_guards: i32,
    pub vault: Option<BlockPos>,
    pub bell_chests: Vec<BlockPos>,
    /// Runtime, rebuilt at each dawn (never saved): the forge quality 0..=3 of the best armorer and weaponsmith (E2), the beds of the barracks (E2),
    /// the distinct professions and the best leatherworker level (E0, village pass), the food points and kinds in the bell chests (E3).
    pub forge_armour: u8,
    pub forge_weapon: u8,
    /// Alpha 5 (A5-1, runtime): the `beats::uuid_hash` of the village's adult guards at the last dawn, sorted: the day and night watch rota ranks over it (`work::on_watch`).
    pub guard_watch: Vec<u64>,
    /// Alpha 5 (A5-3, runtime, rebuilt at each dawn): the `beats::uuid_hash` of the unemployed adults the village uses as porters (`porter.max-per-village`, sorted),
    /// the percent of production it loses for its missing essential links (`work::production_loss_pct`; 0 with `vox-village-work` off) and the part of its adults
    /// that went unfed (what the Food link reads).
    pub porters: Vec<u64>,
    pub prod_loss: u8,
    pub unfed_pct: u8,
    pub barracks_beds: i32,
    pub professions: i32,
    pub clothing_level: i32,
    pub bell_food: i32,
    pub bell_food_kinds: i32,
    /// Alpha 4 (A4-1): what the last dawn counted for the happiness (runtime, never saved; `None` until the first dawn after a load): the Ledger splits the
    /// happiness into its parts and inputs from it.
    pub happy_input: Option<super::happiness::HappyInput>,
    /// Alpha 4 (A4-2): the chronicle (the last 64 events, oldest first; saved) and a wedding waiting for the next gather (saved).
    pub chronicle: Vec<super::chronicle::Row>,
    pub wedding_due: bool,
    /// Threats (`vox_ext/threat`, THREATS.md): the running threat, the director's clock and the damage ledger the masons repair from (saved).
    pub threat: super::threat::ThreatState,
    /// Moments (`vox_ext/moments.rs`): the due moment, the answered threat and the harvest mark (saved, key `Life`), and the players whose help in a threat
    /// earns a short discount at this village's traders (saved, key `Defend`; pruned at the dawn).
    pub life: super::moments::VillageLife,
    pub defenders: Vec<super::moments::Defender>,
}

/// One patrol group of a village (alpha 2, E1; saved in `mcrs_villages.dat`). Members are the guards whose `VoxGuardState::patrol` equals the id.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Patrol {
    /// 1-based, unique in the village.
    pub id: u8,
    /// "I Century", "II Century", ... or a King's name.
    pub name: String,
    /// The ring sector a King pinned it to (-1: none), and tonight's sector (-1: none).
    pub pin: i8,
    pub sector: i8,
    /// The cleric (UUID) that supports it tonight, if any (E2).
    pub cleric: Option<(i64, i64)>,
}

/// The village tiers (`VoxVillage::tier`).
pub mod tier {
    pub const HAMLET: u8 = 0;
    pub const VILLAGE: u8 = 1;
    pub const TOWN: u8 = 2;
    pub const CITY: u8 = 3;

    pub fn name(t: u8) -> &'static str {
        match t {
            HAMLET => "Hamlet",
            VILLAGE => "Village",
            TOWN => "Town",
            _ => "City",
        }
    }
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
