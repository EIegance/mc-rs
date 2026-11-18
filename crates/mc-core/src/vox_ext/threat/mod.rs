//! VOX village threats: the pure rules (no world access). `docs/extensions/villagers/THREATS.md`.
//!
//! Status: written on `vox-threats`, NOT compiled, NOT run. The world side is `world/vox/threat.rs`.
//!
//! * the director: when a village gets a threat (random, uncommon, certain within one moon month) and which ([`roll`]);
//! * the pre-siege ASSESSMENT ([`assess`], user 2026-11-17): before a threat is sent it is judged against the village - its size and strength give
//!   the horde's size, its defences (wall cover, gaps, gates and doors, height, thickness, material) give the composition and the way in. A small
//!   village gets a small horde; a big wall gets mobs that try to get around it (ramping zombies, a sapper, climbing spiders). Every number is capped
//!   by the village's [`Scale`], so a small walled village still gets a small, beatable siege. The result is stored on the threat record: the
//!   live siege and the off-screen resolution use the same numbers;
//! * the creeper's balance ([`sapper`]), the loss caps ([`LossCaps`]) and the off-screen resolution of an unloaded village ([`resolve_offscreen`]);
//! * who knows (`aware`) and what broke and how it is repaired (`damage`).
//!
//! No settings (user 2026-11-16): every number is a `const` or a table here. Every choice is a hash of (seed, village, day): no draw from the
//! world's Random, and with the overhaul off nothing here is called.
//!
//! User decisions on stage 2 (2026-11-17): the ramp stays, balanced by village size and strength; hamlets are not immune (a walled hamlet can get
//! one small sapper); siege zombies break doors on every difficulty; NO witch at the well and no sickness (a witch is just one more enemy that may
//! join a siege); chests in a blast drop their contents and come back empty; unrepaired damage expires after 16 days.

pub mod aware;
pub mod damage;
// VOX-SIEGE: the siege's logistics (the plan, the fair-spawn and targeting rules, the siege works)
pub mod siege;

use super::hostile::hash;
use super::types::tier;

const SALT_ROLL: u64 = 0x7E47_0001;
const SALT_KIND: u64 = 0x7E47_0002;
const SALT_SIDE: u64 = 0x7E47_0003;
const SALT_PLAN: u64 = 0x7E47_0004;
const SALT_FIGHT: u64 = 0x7E47_0005;

/// Days of one moon month (the vanilla moon has 8 phases; day % 8 == 0 is the full moon, 4 the new moon).
pub const MOON_DAYS: i64 = 8;
/// Percent chance of a threat at the dawn of day n (1-based) since the last one ended. The last entry is 100: a village is never left alone for a whole
/// moon month (user 2026-11-17). Mean gap: about 6 days.
pub const CHANCE_BY_DAY: [u8; 8] = [0, 0, 4, 8, 12, 20, 35, 100];
/// A village record younger than this (days since its first dawn) is "young": a smaller horde and no sapper (a new village is not frustrated).
pub const YOUNG_DAYS: i64 = 16;
/// However strong the defences are, this percent of the assessed size still comes (a wall helps, it never makes a village immune).
pub const MIN_PRESSURE_PCT: i32 = 50;
/// Point costs of the attackers.
pub const COST_ZOMBIE: i32 = 1;
pub const COST_SKELETON: i32 = 2;
pub const COST_SPIDER: i32 = 2;
pub const COST_CREEPER: i32 = 4;
pub const COST_WITCH: i32 = 3;
/// Attackers alive at once in a loaded siege, at most (a village's own budget is [`Scale::live`]).
pub const LIVE_BUDGET: i32 = 24;
/// The highest wall any horde ramps (blocks).
pub const RAMP_MAX_HEIGHT: u8 = 4;

/// Which threat. Saved as its number (3 was the witch at the well, dropped 2026-11-17: a saved 3 reads as `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    None = 0,
    /// A night horde: zombies and skeletons, sometimes a witch; against a wall also climbing spiders, ramping zombies and (only here, as a planned
    /// act) sapper creepers.
    Siege = 1,
    /// A daytime pack of wild wolves at the pens (vanilla wolves, set on the livestock for the strike).
    Wolves = 2,
}

impl Kind {
    pub fn from_i32(v: i32) -> Kind {
        match v {
            1 => Kind::Siege,
            2 => Kind::Wolves,
            _ => Kind::None,
        }
    }
}

/// The acts of a threat. `Tell`: visible signs, nothing lost yet (the horde mustering at the tree line, the pack pacing at the fields). `Strike`: the
/// fight. `Aftermath`: until the off-screen results are applied (the repairs do not hold it: the ledger lives on beside the next threat).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Act {
    #[default]
    Idle = 0,
    Tell = 1,
    Strike = 2,
    Aftermath = 3,
}

impl Act {
    pub fn from_i32(v: i32) -> Act {
        match v {
            1 => Act::Tell,
            2 => Act::Strike,
            3 => Act::Aftermath,
            _ => Act::Idle,
        }
    }
}

/// How the horde gets in. One entry per siege: the whole ground force goes for it, so the defenders have one place to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Entry {
    /// No real wall (under half the ring closed): they walk in from their side.
    #[default]
    Open = 0,
    /// A gap in a wall that is otherwise closed: they walk in through it, in one file.
    Gap = 1,
    /// A fence gate or wooden door in the wall: zombies beat it down (siege zombies on every difficulty).
    Gate = 2,
    /// A house door that is part of the wall.
    Door = 3,
    /// Sealed, weak blocks (dirt, wood, glass, wool): zombies beat a 1 x 2 hole through the entry column. Slow and visible (the crack).
    WeakWall = 4,
    /// Sealed, strong and low enough for the village's ramp: zombies with dirt in the hand pile a stair against the wall and walk over it. The dirt
    /// is recorded as added blocks and the masons dig it away afterwards.
    Ramp = 5,
    /// Sealed and strong (thick or too high to ramp): a sapper walks at the wall section while the horde waits behind it.
    Breach = 6,
    /// No way in for this horde (a high strong wall and no sapper today): it stands at the wall till dawn; only the spiders climb. The wall won.
    Hold = 7,
}

impl Entry {
    pub fn from_i32(v: i32) -> Entry {
        match v {
            1 => Entry::Gap,
            2 => Entry::Gate,
            3 => Entry::Door,
            4 => Entry::WeakWall,
            5 => Entry::Ramp,
            6 => Entry::Breach,
            7 => Entry::Hold,
            _ => Entry::Open,
        }
    }
}

/// What a village's size allows a threat to be (the "balanced by village size and strength" table of THREATS.md section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Scale {
    /// Attackers alive at once.
    pub live: i32,
    /// Sappers at most (0: none, whatever the wall).
    pub sappers: i32,
    /// Blocks one sapper's blast may take, and its power x 10 (vanilla creeper: 30).
    pub breach_blocks: u8,
    pub sapper_power10: u8,
    /// Dirt blocks one ramp may use (a wall of height h needs h(h-1)/2) and blocks a weak wall may lose.
    pub ramp_blocks: u8,
    pub beaten_blocks: u8,
    /// Spiders at most, and the highest wall this horde ramps.
    pub spiders: i32,
    pub ramp_height: u8,
}

/// Dirt blocks a ramp against a wall of height `h` needs: a stair of h - 1 steps, one block wide (`h(h-1)/2`).
pub fn ramp_need(h: u8) -> u8 {
    let h = h.min(16);
    h * h.saturating_sub(1) / 2
}

/// The village's scale: by tier and adults; a young village gets the hamlet's ways in and no sapper.
pub fn scale(village_tier: u8, adults: i32, young: bool) -> Scale {
    let t = if young { tier::HAMLET } else { village_tier.min(tier::CITY) };
    let (sappers, breach_blocks, sapper_power10, beaten_blocks, spiders) = match t {
        tier::HAMLET => (1, 4, 15, 2, 1),
        tier::VILLAGE => (1, 8, 18, 4, 2),
        tier::TOWN => (1, 12, 20, 6, 4),
        _ => (2, 12, 20, 6, 6),
    };
    let ramp_blocks = (2 + adults.max(0) / 5).clamp(1, damage::MAX_RAMP as i32) as u8;
    let mut ramp_height = 1;
    while ramp_height < RAMP_MAX_HEIGHT && ramp_need(ramp_height + 1) <= ramp_blocks {
        ramp_height += 1;
    }
    Scale {
        live: (6 + adults.max(0) / 3).clamp(6, LIVE_BUDGET),
        sappers: if young { 0 } else { sappers },
        breach_blocks,
        sapper_power10,
        ramp_blocks,
        beaten_blocks,
        spiders,
        ramp_height,
    }
}

/// What the director knows about the village (the dawn job's counts, saved on the threat record for unloaded villages).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DirectorInput {
    pub tier: u8,
    pub adults: i32,
    pub guards: i32,
    /// Stock value 0..=100 (bell chests and stores).
    pub wealth: u8,
    /// Animals in the pens.
    pub livestock: i32,
    /// A hostile (bandit) village never gets a threat.
    pub hostile: bool,
    /// The record is younger than [`YOUNG_DAYS`].
    pub young: bool,
}

/// What the village has against a siege (measured once at the strike by `world/vox/threat.rs`: 16 ring probes and counts; the last measurement is
/// saved on the record for the off-screen fight of an unloaded village).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Defences {
    /// Percent of the 16 ring probes that are closed (a column at least 2 high between the outside and the centre), and the probes that are open
    /// (gaps) when at least half are closed.
    pub wall_pct: u8,
    pub gaps: u8,
    /// The wall at the entry column on the threat's side: its height, its thickness (blocks in a row along the probe) and whether its weakest block
    /// can be beaten through ([`damage::siege_ticks`] <= `damage::WEAK_TICKS`).
    pub wall_height: u8,
    pub wall_thick: u8,
    pub weak_wall: bool,
    /// A fence gate or door in the wall near the threat's side, and a house door that is part of the wall there.
    pub gate: bool,
    pub outer_doors: u8,
    pub guards: i32,
    pub archers: i32,
    pub high_posts: i32,
    /// The guards' gear tier 0..=3 and mean morale 0..=100.
    pub gear: u8,
    pub morale: u8,
}

fn b8(v: i32) -> i32 {
    v.clamp(0, 255)
}

impl Defences {
    pub fn walled(&self) -> bool {
        self.wall_pct >= 50
    }

    /// Three ints (saved on the threat record).
    pub fn pack(&self) -> [i32; 3] {
        [
            b8(self.wall_pct as i32) | b8(self.gaps as i32) << 8 | b8(self.wall_height as i32) << 16 | (self.wall_thick.min(15) as i32) << 24 | (self.weak_wall as i32) << 28 | (self.gate as i32) << 29,
            b8(self.outer_doors as i32) | b8(self.guards) << 8 | b8(self.archers) << 16 | b8(self.high_posts) << 24,
            b8(self.gear as i32) | b8(self.morale as i32) << 8,
        ]
    }

    pub fn unpack(a: [i32; 3]) -> Defences {
        Defences {
            wall_pct: (a[0] & 0xFF) as u8,
            gaps: ((a[0] >> 8) & 0xFF) as u8,
            wall_height: ((a[0] >> 16) & 0xFF) as u8,
            wall_thick: ((a[0] >> 24) & 15) as u8,
            weak_wall: (a[0] >> 28) & 1 != 0,
            gate: (a[0] >> 29) & 1 != 0,
            outer_doors: (a[1] & 0xFF) as u8,
            guards: a[1] >> 8 & 0xFF,
            archers: a[1] >> 16 & 0xFF,
            high_posts: a[1] >> 24 & 0xFF,
            gear: (a[2] & 0xFF) as u8,
            morale: ((a[2] >> 8) & 0xFF) as u8,
        }
    }
}

/// The judged threat: what is sent and how it gets in (stored on the record; the live siege spends it wave by wave, the off-screen fight reads it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Assault {
    pub zombies: i32,
    pub skeletons: i32,
    pub spiders: i32,
    /// Sappers (a creeper is never sent otherwise).
    pub creepers: i32,
    pub witches: i32,
    /// Wolves (the pack; a siege has none).
    pub wolves: i32,
    /// Of the zombies, the ones that carry dirt for the ramp (shown in the hand).
    pub rampers: i32,
    pub entry: Entry,
    /// The village's scale numbers this assault was judged with (copied so the live and the off-screen fight agree).
    pub live: i32,
    pub ramp_blocks: u8,
    pub breach_blocks: u8,
    pub beaten_blocks: u8,
    pub sapper_power10: u8,
}

impl Assault {
    pub fn points(&self) -> i32 {
        self.zombies * COST_ZOMBIE + self.skeletons * COST_SKELETON + self.spiders * COST_SPIDER + self.creepers * COST_CREEPER + self.witches * COST_WITCH + self.wolves
    }

    /// Mobs in total.
    pub fn count(&self) -> i32 {
        self.zombies + self.skeletons + self.spiders + self.creepers + self.witches + self.wolves
    }

    pub fn sapper_power(&self) -> f32 {
        self.sapper_power10 as f32 / 10.0
    }

    /// Four ints (saved on the threat record).
    pub fn pack(&self) -> [i32; 4] {
        [
            b8(self.zombies) | b8(self.skeletons) << 8 | b8(self.spiders) << 16 | b8(self.creepers) << 24,
            b8(self.witches) | b8(self.wolves) << 8 | b8(self.rampers) << 16 | (self.entry as i32) << 24,
            b8(self.live) | b8(self.ramp_blocks as i32) << 8 | b8(self.breach_blocks as i32) << 16 | b8(self.beaten_blocks as i32) << 24,
            b8(self.sapper_power10 as i32),
        ]
    }

    pub fn unpack(a: [i32; 4]) -> Assault {
        let b = |v: i32, s: i32| (v >> s) & 0xFF;
        Assault {
            zombies: b(a[0], 0),
            skeletons: b(a[0], 8),
            spiders: b(a[0], 16),
            creepers: b(a[0], 24),
            witches: b(a[1], 0),
            wolves: b(a[1], 8),
            rampers: b(a[1], 16),
            entry: Entry::from_i32(b(a[1], 24)),
            live: b(a[2], 0),
            ramp_blocks: b(a[2], 8) as u8,
            breach_blocks: b(a[2], 16) as u8,
            beaten_blocks: b(a[2], 24) as u8,
            sapper_power10: b(a[3], 0) as u8,
        }
    }
}

/// The threat state of one village (`VoxVillage::threat`; saved, see [`ThreatState::encode`]).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ThreatState {
    pub kind: Kind,
    pub act: Act,
    /// The day the running threat was rolled, the day the last one ended (the director's clock; 0: never), the record's first dawn (for
    /// [`YOUNG_DAYS`]) and the last dawn the director ran, plus one (0: never; a reload in the middle of a day does not run it twice).
    pub day: i64,
    pub last_end_day: i64,
    pub born_day: i64,
    pub dawn_day: i64,
    /// The compass side (0..8, 0 = north, clockwise) the threat comes from.
    pub side: u8,
    /// The assessment ([`assess`]): its points and its make-up. `points_left` is what a loaded strike has not spawned yet (a reload does not refill
    /// the horde).
    pub points: i32,
    pub points_left: i32,
    pub assault: Assault,
    /// The last measured defences (`None`: never measured; the off-screen fight then assumes an open village).
    pub defences: Option<Defences>,
    /// The village's masons, livestock and wealth at its last loaded dawn (the director and the off-screen credit of an unloaded village read them).
    pub masons: i32,
    pub livestock: i32,
    pub wealth: u8,
    /// Losses so far, against [`LossCaps`].
    pub lost_villagers: i32,
    pub lost_guards: i32,
    pub lost_livestock: i32,
    /// Off-screen results that wait for the chunks: villagers, guards and animals to remove, entry blocks to break (each applied and recorded on
    /// load).
    pub pending_villagers: i32,
    pub pending_guards: i32,
    pub pending_livestock: i32,
    pub pending_blocks: i32,
    /// The village's damage ledger: what threats broke and the masons still have to repair. It outlives the threat that filled it.
    pub ledger: damage::Ledger,
    /// VOX-SIEGE: the blocks the horde added (ramp dirt). Never in the ledger; they crumble when the siege is over and outlive the threat record's
    /// reset like the ledger does.
    pub works: siege::Works,
}

impl ThreatState {
    /// The state after a threat ended on `day`: the director's clock and the village's numbers stay, the threat goes.
    pub fn ended(&self, day: i64) -> ThreatState {
        ThreatState {
            last_end_day: day,
            born_day: self.born_day,
            dawn_day: self.dawn_day,
            defences: self.defences,
            masons: self.masons,
            livestock: self.livestock,
            wealth: self.wealth,
            ledger: self.ledger.clone(),
            works: self.works.clone(),
            ..Default::default()
        }
    }

    /// The state of a new threat (judged already).
    pub fn next(&self, kind: Kind, day: i64, side: u8, assault: Assault) -> ThreatState {
        let points = assault.points();
        ThreatState { kind, act: Act::Tell, day, side, points, points_left: points, assault, ..self.ended(self.last_end_day) }
    }
}

const SAVE_VERSION: i32 = 2;
const HEAD: usize = 28;

fn wide(lo: i32, hi: i32) -> i64 {
    (lo as u32 as i64) | ((hi as i64) << 32)
}

impl ThreatState {
    /// The saved form: one int array (`mcrs_villages.dat`, key `Threat` of the village; an absent key is `default()`). Days are split into two ints.
    pub fn encode(&self) -> Vec<i32> {
        let a = self.assault.pack();
        let d = self.defences.unwrap_or_default().pack();
        let mut o = vec![
            SAVE_VERSION,
            self.kind as i32,
            self.act as i32,
            self.day as i32,
            (self.day >> 32) as i32,
            self.last_end_day as i32,
            (self.last_end_day >> 32) as i32,
            self.born_day as i32,
            (self.born_day >> 32) as i32,
            self.dawn_day as i32,
            (self.dawn_day >> 32) as i32,
            self.side as i32,
            self.points,
            self.points_left,
            b8(self.lost_villagers) | b8(self.lost_guards) << 8 | b8(self.lost_livestock) << 16,
            b8(self.pending_villagers) | b8(self.pending_guards) << 8 | b8(self.pending_livestock) << 16,
            self.pending_blocks,
            a[0],
            a[1],
            a[2],
            a[3],
            self.defences.is_some() as i32,
            d[0],
            d[1],
            d[2],
            b8(self.masons) | b8(self.livestock) << 8 | (self.wealth as i32) << 16,
            0,
            0,
        ];
        debug_assert_eq!(o.len(), HEAD);
        self.ledger.encode_into(&mut o);
        // VOX-SIEGE: the siege works, a tail after the ledger (absent when empty)
        self.works.encode_into(&mut o);
        o
    }

    /// Reads [`ThreatState::encode`]'s form; anything unknown or short gives the default (no threat), never a panic. Version 1 (the stage-1 skeleton,
    /// never shipped) reads as the default too.
    pub fn decode(a: &[i32]) -> ThreatState {
        if a.len() < HEAD || a[0] != SAVE_VERSION {
            return ThreatState::default();
        }
        ThreatState {
            kind: Kind::from_i32(a[1]),
            act: Act::from_i32(a[2]),
            day: wide(a[3], a[4]),
            last_end_day: wide(a[5], a[6]),
            born_day: wide(a[7], a[8]),
            dawn_day: wide(a[9], a[10]),
            side: (a[11] & 7) as u8,
            points: a[12].max(0),
            points_left: a[13].max(0),
            lost_villagers: a[14] & 0xFF,
            lost_guards: (a[14] >> 8) & 0xFF,
            lost_livestock: (a[14] >> 16) & 0xFF,
            pending_villagers: a[15] & 0xFF,
            pending_guards: (a[15] >> 8) & 0xFF,
            pending_livestock: (a[15] >> 16) & 0xFF,
            pending_blocks: a[16].max(0),
            assault: Assault::unpack([a[17], a[18], a[19], a[20]]),
            defences: (a[21] != 0).then(|| Defences::unpack([a[22], a[23], a[24]])),
            masons: a[25] & 0xFF,
            livestock: (a[25] >> 8) & 0xFF,
            wealth: ((a[25] >> 16) & 0xFF).min(100) as u8,
            ledger: damage::Ledger::decode(&a[HEAD..]),
            works: siege::Works::decode(a.get(HEAD + damage::Ledger::saved_ints(&a[HEAD..])..).unwrap_or(&[])),
        }
    }
}

/// The director's roll at the dawn of `day`: `Kind::None`, or the threat that starts today. `last_end_day` is the day the last threat ended.
/// A village with a threat running (any act but `Idle`) is never asked. Players are not an input: a threat comes whether or not anyone is there.
pub fn roll(seed: i64, village: i32, day: i64, last_end_day: i64, i: &DirectorInput) -> Kind {
    if i.hostile || i.adults < 3 {
        return Kind::None;
    }
    let since = (day - last_end_day).clamp(1, CHANCE_BY_DAY.len() as i64) as usize;
    let chance = CHANCE_BY_DAY[since - 1] as u64;
    if hash(seed, SALT_ROLL, village as i64, day, 0) % 100 >= chance {
        return Kind::None;
    }
    let moon = day.rem_euclid(MOON_DAYS);
    // weights: the siege is always possible (more likely at the full moon); wolves need livestock and are a hamlet's usual threat
    let siege: u64 = (if i.tier == tier::HAMLET { 40 } else { 50 }) + (if moon == 0 { 40 } else { 0 });
    let wolves: u64 = if i.livestock < 2 {
        0
    } else if i.tier == tier::HAMLET {
        60
    } else {
        30
    };
    let pick = hash(seed, SALT_KIND, village as i64, day, 0) % (siege + wolves);
    if pick < siege {
        Kind::Siege
    } else {
        Kind::Wolves
    }
}

/// The side (0..8) a threat comes from.
pub fn side(seed: i64, village: i32, day: i64) -> u8 {
    (hash(seed, SALT_SIDE, village as i64, day, 0) % 8) as u8
}

/// The defenders' strength, in attack points x 10.
pub fn defence_power(d: &Defences) -> i32 {
    let per_guard = (4 + d.gear.min(3) as i32 * 2) * (50 + d.morale.min(100) as i32 / 2) / 100;
    let wall = d.wall_pct.min(100) as i32;
    d.guards.max(0) * per_guard * 2 + d.archers.max(0) * (6 + wall / 10) + d.high_posts.max(0) * 8 + wall / 2
}

/// The siege's SIZE in points before the wall's cut: mainly the village's size (3 + adults / 2, 4..=36), up to +25 % for wealth, and up to half
/// again for its strength (a strong garrison gets a fight worth having). A young village gets 60 % of it.
pub fn siege_size(i: &DirectorInput, d: &Defences) -> i32 {
    let base = (3 + i.adults.max(0) / 2).clamp(4, 36);
    let wealth = base * i.wealth.min(100) as i32 / 400;
    let strength = (defence_power(d) / 40).min(base / 2);
    let size = base + wealth + strength;
    if i.young {
        (size * 60 / 100).max(4)
    } else {
        size
    }
}

/// The pack's size: 3 + 1 per 6 animals, 3..=6 (a hamlet at most 4, a young village 3).
pub fn pack_size(i: &DirectorInput) -> i32 {
    let n = (3 + i.livestock.max(0) / 6).clamp(3, 6);
    if i.young {
        3
    } else if i.tier == tier::HAMLET {
        n.min(4)
    } else {
        n
    }
}

/// The pre-siege assessment (user 2026-11-17): before a threat is sent it is judged against the village.
/// * SIZE from the village's size and strength ([`siege_size`]); a wall then cuts what comes (up to 40 % for a full ring, 3 % per high post up to 4,
///   never below [`MIN_PRESSURE_PCT`]).
/// * COMPOSITION from the defences: an open village gets plain zombies and skeletons; a wall gets get-around mobs in proportion - spiders that
///   climb (more for a high wall), ramping zombies against a strong wall the horde can ramp, a sapper against a thick or high strong wall; gates,
///   doors and gaps are the way in when there is one.
/// * BALANCE: every count is capped by the village's [`Scale`]; there is always a way for a few to try (spiders, a sapper, the ramp), and a small
///   walled village gets a small, beatable siege.
pub fn assess(kind: Kind, i: &DirectorInput, d: &Defences, seed: i64, village: i32, day: i64) -> Assault {
    let sc = scale(i.tier, i.adults, i.young);
    let common = Assault { live: sc.live, ramp_blocks: 0, breach_blocks: sc.breach_blocks, beaten_blocks: sc.beaten_blocks, sapper_power10: sc.sapper_power10, ..Default::default() };
    match kind {
        Kind::None => Assault::default(),
        Kind::Wolves => Assault { wolves: pack_size(i), ..common },
        Kind::Siege => plan_siege(siege_size(i, d), d, &sc, i.tier, seed, village, day),
    }
}

/// The siege part of [`assess`]: `size` points against defences `d` at scale `sc`.
pub fn plan_siege(size: i32, d: &Defences, sc: &Scale, village_tier: u8, seed: i64, village: i32, day: i64) -> Assault {
    let walled = d.walled();
    let wall = d.wall_pct.min(100) as i32;
    let cut = if walled { wall * 40 / 100 + d.high_posts.clamp(0, 4) * 3 } else { 0 };
    let p = (size * (100 - cut) / 100).max(size * MIN_PRESSURE_PCT / 100).max(1);
    let h = hash(seed, SALT_PLAN, village as i64, day, 0);
    let strong_low = d.wall_height <= sc.ramp_height;
    let thick = d.wall_thick >= 2;
    // the way in
    let mut entry = if !walled {
        Entry::Open
    } else if d.gaps > 0 {
        Entry::Gap
    } else if d.gate {
        Entry::Gate
    } else if d.outer_doors > 0 {
        Entry::Door
    } else if d.weak_wall && 2 * d.wall_thick.max(1) <= sc.beaten_blocks {
        // (a weak wall thicker than this horde may beat through is treated as a strong one)
        Entry::WeakWall
    } else if strong_low && !(thick && h % 2 == 0) {
        Entry::Ramp
    } else {
        Entry::Breach
    };
    // the sappers: only for a strong sealed wall (and, rarely, a gate of a Town or larger); a hamlet's one small sapper comes one siege in three
    let mut creepers = sapper::count(entry, village_tier, sc.sappers, p, h >> 8);
    if entry == Entry::Breach && creepers == 0 {
        entry = if strong_low { Entry::Ramp } else { Entry::Hold };
    }
    let mut left = p - creepers * COST_CREEPER;
    // a witch may join a siege of a Village or larger (one siege in three, always at the new moon; two for a City at the new moon)
    let new_moon = day.rem_euclid(MOON_DAYS) == 4;
    let mut witches = if village_tier < tier::VILLAGE {
        0
    } else if new_moon {
        1 + (village_tier >= tier::CITY) as i32
    } else {
        ((h >> 16) % 3 == 0) as i32
    };
    witches = witches.min(left / 4 / COST_WITCH).max(0);
    left -= witches * COST_WITCH;
    let skeletons = (left * 15 / 100 / COST_SKELETON).max(0);
    left -= skeletons * COST_SKELETON;
    // the climbers: a share by the wall's height and thickness; the only way in when the horde holds at the wall
    let spider_pct = if !walled {
        0
    } else if entry == Entry::Hold {
        30
    } else {
        10 + 5 * (d.wall_height as i32 - 2).clamp(0, 4) + 5 * thick as i32
    };
    let spiders = (left * spider_pct / 100 / COST_SPIDER).clamp(0, sc.spiders);
    left -= spiders * COST_SPIDER;
    let zombies = left.max(0);
    if creepers > 0 && zombies + skeletons + spiders + witches == 0 {
        // a sapper never comes alone
        creepers = 0;
    }
    // (a breach keeps the scale's ramp capacity: when every sapper dies before the wall, `fallback_entry` and the live ramp read it)
    let ramp_blocks = match entry {
        Entry::Ramp => ramp_need(d.wall_height.max(2)).min(sc.ramp_blocks),
        Entry::Breach => sc.ramp_blocks,
        _ => 0,
    };
    let rampers = if entry == Entry::Ramp { zombies.min(2 + ramp_blocks as i32 / 3) } else { 0 };
    Assault {
        zombies,
        skeletons,
        spiders,
        creepers,
        witches,
        wolves: 0,
        rampers,
        entry,
        live: sc.live,
        ramp_blocks,
        breach_blocks: sc.breach_blocks,
        beaten_blocks: sc.beaten_blocks,
        sapper_power10: sc.sapper_power10,
    }
}

/// The creeper's balance. A creeper only ever comes as part of a siege's plan, as a SAPPER: it exists to open one wall section, not to kill
/// villagers. An ordinary wandering creeper is untouched vanilla (its explosion is not recorded and not rebuilt).
pub mod sapper {
    use super::{tier, Entry};

    /// Fuse ticks (vanilla: 30): a longer hiss to shoot it in. The power is the village's scale (1.5 a hamlet .. 2.0, vanilla 3.0).
    pub const FUSE: i32 = 45;
    /// Blocks one sapper may break at most (the scale gives less for small villages), and the percent of the blast damage a villager or guard takes.
    pub const MAX_BLOCKS: usize = 12;
    pub const VILLAGER_DAMAGE_PCT: i32 = 50;
    /// A sapper arms itself within this of the entry cell, or when a guard or player stands within `DISTRACT_RANGE` of it.
    pub const ARM_RANGE: f64 = 2.0;
    pub const DISTRACT_RANGE: f64 = 3.0;

    /// How many come: none against an open village, a gap, a weak wall, a ramp; against a gate or door one, only for a Town or larger and one siege
    /// in four; against a sealed strong wall up to the scale's `max` (a hamlet's single one only one siege in three). Never more than half the points.
    pub fn count(entry: Entry, village_tier: u8, max: i32, points: i32, h: u64) -> i32 {
        let n = match entry {
            Entry::Open | Entry::Gap | Entry::WeakWall | Entry::Ramp | Entry::Hold => 0,
            Entry::Gate | Entry::Door => (village_tier >= tier::TOWN && h % 4 == 0) as i32,
            Entry::Breach if village_tier == tier::HAMLET => (h % 3 == 0) as i32,
            Entry::Breach => max,
        };
        n.min(max).min(points / 2 / super::COST_CREEPER).max(0)
    }

    /// Whether a sapper lights its fuse now. Killed before that (archers on the wall shoot it first) there is no breach and the horde falls back on
    /// [`super::fallback_entry`].
    pub fn may_ignite(dist_to_entry: f64, blocker_dist: Option<f64>) -> bool {
        dist_to_entry <= ARM_RANGE || blocker_dist.is_some_and(|d| d <= DISTRACT_RANGE)
    }
}

/// What the horde does when every sapper died before the wall: ramp a wall it can ramp, else hold at it till dawn.
pub fn fallback_entry(d: &Defences, a: &Assault) -> Entry {
    if d.wall_height <= RAMP_MAX_HEIGHT && ramp_need(d.wall_height.max(2)) <= a.ramp_blocks.max(ramp_need(2)) {
        Entry::Ramp
    } else {
        Entry::Hold
    }
}

/// What one threat may take at most. "Capped losses, never a wipe" (user 2026-11-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LossCaps {
    pub villagers: i32,
    pub guards: i32,
    pub livestock: i32,
    pub blocks: usize,
}

/// A village below this many adults loses nobody to a threat.
pub const SAFE_ADULTS: i32 = 5;

impl LossCaps {
    pub fn of(kind: Kind, adults: i32, guards: i32, livestock: i32) -> LossCaps {
        let people = adults >= SAFE_ADULTS;
        match kind {
            Kind::None => LossCaps::default(),
            Kind::Siege => LossCaps {
                villagers: if people { ((adults - guards) / 8).clamp(0, 2) } else { 0 },
                guards: if people { (guards / 3).clamp(0, 2) } else { 0 },
                livestock: 0,
                blocks: damage::MAX_PER_EVENT,
            },
            Kind::Wolves => LossCaps { villagers: 0, guards: 0, livestock: (livestock / 2).clamp(0, 4), blocks: 0 },
        }
    }

    /// Whether the threat may still kill a villager (`guard` = a guard). The world side asks before a lethal hit of a threat mob lands: a refused
    /// hit leaves 1 HP and the victim flees (the vanilla panic), so a cap never looks like invulnerability in a fight that goes on.
    pub fn may_kill(&self, guard: bool, s: &ThreatState) -> bool {
        if guard {
            s.lost_guards < self.guards
        } else {
            s.lost_villagers < self.villagers
        }
    }

    /// The strike ends early (the horde breaks off towards its side, the pack runs) once every cap is used up and at least one was not zero.
    pub fn spent(&self, s: &ThreatState) -> bool {
        let any = self.villagers + self.guards + self.livestock > 0;
        any && s.lost_villagers >= self.villagers && s.lost_guards >= self.guards && s.lost_livestock >= self.livestock
    }
}

/// The result of a threat fought with nobody there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Outcome {
    /// 0 repelled at the wall, 1 held (they got to the entry), 2 breached, 3 overrun (everything up to the caps).
    pub grade: u8,
    pub villagers: i32,
    pub guards: i32,
    pub livestock: i32,
    /// Entry blocks to break when the chunks load (a gate, a door, a piece of wall): they go through the ledger like live damage.
    pub blocks: i32,
}

/// The off-screen fight of an unloaded village: the villagers "have the chance to defend themselves" (user 2026-11-17). Deterministic: the hash of
/// (seed, village, day) is the only luck, +-20. Losses never pass the caps. It reads the same assessment the live siege would have spent: walls count
/// in the smaller assault and in [`defence_power`]; a horde that holds at the wall never gets further than "held".
pub fn resolve_offscreen(kind: Kind, a: &Assault, d: &Defences, caps: &LossCaps, seed: i64, village: i32, day: i64) -> Outcome {
    resolve_offscreen_with(kind, a, d, caps, seed, village, day, 100)
}

/// VOX-SIEGE: [`resolve_offscreen`] with the siege plan's pressure (`siege::Plan::pressure_pct`: percent of the points that count).
#[allow(clippy::too_many_arguments)]
pub fn resolve_offscreen_with(kind: Kind, a: &Assault, d: &Defences, caps: &LossCaps, seed: i64, village: i32, day: i64, pressure_pct: i32) -> Outcome {
    let luck = (hash(seed, SALT_FIGHT, village as i64, day, kind as i64) % 41) as i32 - 20;
    match kind {
        Kind::None => Outcome::default(),
        Kind::Wolves => {
            // by day the guards are few: each one near the pens counts a lot, a fence does not (the pack comes by the gate side)
            let margin = a.wolves * 30 + luck - d.guards.min(4) * 25;
            let grade = (margin > 40) as u8 + (margin > 90) as u8;
            Outcome { grade, livestock: (caps.livestock * grade as i32 / 2).min(caps.livestock), ..Default::default() }
        }
        Kind::Siege => {
            let ratio = a.points() * pressure_pct.clamp(50, 150) / 100 * 400 / (defence_power(d) + 10) + luck;
            let mut grade: u8 = if ratio < 70 {
                0
            } else if ratio < 110 {
                1
            } else if ratio < 170 {
                2
            } else {
                3
            };
            if a.entry == Entry::Hold {
                grade = grade.min(1);
            }
            let walled = a.entry != Entry::Open;
            let (v, g) = match grade {
                0 => (0, 0),
                1 => (0, (luck > 5) as i32),
                2 => ((!walled) as i32, 1),
                _ => (caps.villagers, caps.guards),
            };
            let blocks = if grade == 0 {
                0
            } else {
                match a.entry {
                    Entry::Open | Entry::Gap | Entry::Ramp | Entry::Hold => 0,
                    Entry::Gate | Entry::Door => 1,
                    Entry::WeakWall if grade == 1 => (a.beaten_blocks as i32 / 2).max(1),
                    Entry::WeakWall => a.beaten_blocks as i32,
                    Entry::Breach => a.breach_blocks as i32 * a.creepers.max(1),
                }
            };
            Outcome { grade, villagers: v.min(caps.villagers), guards: g.min(caps.guards), livestock: 0, blocks: blocks.min(caps.blocks as i32) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn town() -> DirectorInput {
        DirectorInput { tier: tier::TOWN, adults: 24, guards: 6, wealth: 60, livestock: 8, hostile: false, young: false }
    }

    fn fort() -> Defences {
        Defences { wall_pct: 100, wall_height: 4, wall_thick: 1, gate: true, guards: 6, archers: 3, high_posts: 4, gear: 2, morale: 80, ..Default::default() }
    }

    fn sealed(height: u8, thick: u8) -> Defences {
        Defences { gate: false, wall_height: height, wall_thick: thick, ..fort() }
    }

    #[test]
    fn a_threat_is_certain_within_a_moon_month_and_never_in_the_first_two_days() {
        for seed in 0..50i64 {
            for village in 0..4 {
                let (mut last, mut day) = (10i64, 10i64);
                let mut gaps = Vec::new();
                while gaps.len() < 6 {
                    day += 1;
                    if roll(seed, village, day, last, &town()) != Kind::None {
                        gaps.push(day - last);
                        last = day;
                    }
                }
                assert!(gaps.iter().all(|&g| (3..=MOON_DAYS).contains(&g)), "{gaps:?}");
            }
        }
    }

    #[test]
    fn hostile_and_tiny_villages_get_none_and_wolves_need_livestock() {
        let hostile = DirectorInput { hostile: true, ..town() };
        let tiny = DirectorInput { adults: 2, ..town() };
        for day in 0..400 {
            assert_eq!(roll(1, 1, day, day - 8, &hostile), Kind::None);
            assert_eq!(roll(1, 1, day, day - 8, &tiny), Kind::None);
            assert_ne!(roll(1, 1, day, day - 8, &DirectorInput { livestock: 0, ..town() }), Kind::Wolves);
        }
    }

    #[test]
    fn both_kinds_turn_up_for_a_town_and_hamlets_get_sieges_too() {
        let mut seen = [false; 3];
        let mut hamlet = [false; 3];
        let h = DirectorInput { tier: tier::HAMLET, adults: 6, guards: 1, ..town() };
        for day in 0..400 {
            seen[roll(7, 3, day, day - 8, &town()) as usize] = true;
            hamlet[roll(7, 3, day, day - 8, &h) as usize] = true;
        }
        assert_eq!(seen, [false, true, true]);
        assert_eq!(hamlet, [false, true, true]);
    }

    #[test]
    fn the_scale_grows_with_the_village() {
        let (h, v, t, c) = (scale(tier::HAMLET, 6, false), scale(tier::VILLAGE, 14, false), scale(tier::TOWN, 28, false), scale(tier::CITY, 48, false));
        assert!(h.live < v.live && v.live < t.live && t.live <= c.live && c.live <= LIVE_BUDGET);
        assert!(h.breach_blocks < v.breach_blocks && v.breach_blocks < t.breach_blocks);
        assert!(h.sapper_power10 < t.sapper_power10 && t.sapper_power10 < 30, "always weaker than a vanilla creeper");
        assert!(h.ramp_height < c.ramp_height && c.ramp_height == RAMP_MAX_HEIGHT);
        assert_eq!((h.sappers, c.sappers), (1, 2));
        assert_eq!(scale(tier::CITY, 48, true).sappers, 0, "a young village never sees a sapper");
        for t in [h, v, t, c] {
            assert!(ramp_need(t.ramp_height) <= t.ramp_blocks);
        }
    }

    /// The five villages of the user's note (2026-11-17): an open hamlet, a walled hamlet, a big open town, a big walled city with a thick 6-high
    /// wall, a wall with one gate.
    #[test]
    fn the_assessment_of_representative_villages() {
        let ham = DirectorInput { tier: tier::HAMLET, adults: 6, guards: 1, wealth: 10, livestock: 3, hostile: false, young: false };
        let open_ham = Defences { guards: 1, gear: 1, morale: 60, ..Default::default() };
        let walled_ham = Defences { wall_pct: 100, wall_height: 3, wall_thick: 1, guards: 1, gear: 1, morale: 60, ..Default::default() };
        let big = DirectorInput { tier: tier::TOWN, adults: 36, guards: 8, wealth: 80, livestock: 12, hostile: false, young: false };
        let open_town = Defences { guards: 8, gear: 2, morale: 70, ..Default::default() };
        let city = DirectorInput { tier: tier::CITY, adults: 56, guards: 16, wealth: 90, livestock: 20, hostile: false, young: false };
        let city_wall = Defences { wall_pct: 100, wall_height: 6, wall_thick: 3, guards: 16, archers: 6, high_posts: 4, gear: 3, morale: 80, ..Default::default() };
        let gated = Defences { gate: true, ..city_wall };
        for day in 0..64 {
            let a = assess(Kind::Siege, &ham, &open_ham, 3, 1, day);
            assert_eq!(a.entry, Entry::Open);
            assert_eq!((a.spiders, a.creepers, a.rampers, a.witches), (0, 0, 0, 0), "an open hamlet: plain zombies and skeletons");
            assert!(a.points() <= 7 && a.count() <= 7, "a small village gets a small horde: {a:?}");

            let b = assess(Kind::Siege, &ham, &walled_ham, 3, 1, day);
            assert!(b.points() <= a.points(), "a wall never makes it bigger");
            assert!(matches!(b.entry, Entry::Breach | Entry::Hold | Entry::Ramp), "{b:?}");
            assert!(b.creepers <= 1 && b.spiders <= 1, "a walled hamlet: at most one small sapper and one climber: {b:?}");
            assert!(b.count() >= 1, "there is always someone who tries");

            let c = assess(Kind::Siege, &big, &open_town, 3, 1, day);
            assert_eq!((c.entry, c.spiders, c.creepers), (Entry::Open, 0, 0));
            assert!(c.points() > 3 * a.points() / 2 && c.points() <= 36 * 2, "{c:?}");

            let d = assess(Kind::Siege, &city, &city_wall, 3, 1, day);
            assert_eq!(d.entry, Entry::Breach, "a thick 6-high strong wall: the sappers");
            assert_eq!(d.creepers, 2);
            assert!(d.spiders >= 1 && d.spiders <= 6, "climbers in proportion, capped: {d:?}");
            assert_eq!(d.rampers, 0);
            assert!(d.points() < siege_size(&city, &city_wall), "the wall cut it");
            assert!(d.points() >= siege_size(&city, &city_wall) * MIN_PRESSURE_PCT / 100);

            let g = assess(Kind::Siege, &city, &gated, 3, 1, day);
            assert_eq!(g.entry, Entry::Gate, "a wall with one gate: the gate is the way in");
            assert!(g.creepers <= 1);
        }
    }

    #[test]
    fn a_low_strong_wall_is_ramped_by_a_village_that_can_and_held_by_one_that_cannot() {
        let v = DirectorInput { tier: tier::VILLAGE, adults: 14, guards: 3, ..town() };
        // a 4-high wall needs 6 blocks of ramp; a 14-adult village has 4: it cannot ramp it and sends its sapper (or holds)
        assert!(ramp_need(4) > scale(tier::VILLAGE, 14, false).ramp_blocks);
        let mut seen = (false, false);
        for day in 0..40 {
            let a = assess(Kind::Siege, &v, &sealed(2, 1), 1, 1, day);
            assert_eq!(a.entry, Entry::Ramp);
            assert_eq!(a.ramp_blocks, ramp_need(2));
            assert!(a.rampers >= 1 && a.rampers <= a.zombies);
            match assess(Kind::Siege, &v, &sealed(4, 1), 1, 1, day).entry {
                Entry::Breach => seen.0 = true,
                Entry::Hold => seen.1 = true,
                e => panic!("{e:?}"),
            }
        }
        assert!(seen.0, "the village's one sapper comes");
    }

    #[test]
    fn gaps_gates_doors_and_weak_walls_are_the_way_in() {
        let t = town();
        assert_eq!(assess(Kind::Siege, &t, &Defences { gaps: 2, wall_pct: 87, ..sealed(4, 1) }, 1, 1, 8).entry, Entry::Gap);
        assert_eq!(assess(Kind::Siege, &t, &Defences { outer_doors: 1, ..sealed(4, 1) }, 1, 1, 8).entry, Entry::Door);
        assert_eq!(assess(Kind::Siege, &t, &Defences { weak_wall: true, ..sealed(4, 1) }, 1, 1, 8).entry, Entry::WeakWall);
        assert_eq!(assess(Kind::Siege, &t, &Defences { wall_pct: 40, ..sealed(6, 3) }, 1, 1, 8).entry, Entry::Open);
    }

    #[test]
    fn a_young_village_gets_a_small_siege_and_no_sapper() {
        let y = DirectorInput { young: true, ..town() };
        for day in 0..32 {
            let a = assess(Kind::Siege, &y, &sealed(6, 3), 1, 1, day);
            assert_eq!(a.creepers, 0);
            assert_eq!(a.entry, Entry::Hold);
            assert!(a.points() < assess(Kind::Siege, &town(), &sealed(6, 3), 1, 1, day).points());
        }
        assert_eq!(pack_size(&y), 3);
    }

    #[test]
    fn sappers_are_few_and_only_for_a_wall() {
        for h in 0..64u64 {
            for e in [Entry::Open, Entry::Gap, Entry::WeakWall, Entry::Ramp, Entry::Hold] {
                assert_eq!(sapper::count(e, tier::CITY, 2, 40, h), 0);
            }
            assert_eq!(sapper::count(Entry::Breach, tier::VILLAGE, 1, 12, h), 1);
            assert_eq!(sapper::count(Entry::Breach, tier::CITY, 2, 40, h), 2);
            assert!(sapper::count(Entry::Breach, tier::HAMLET, 1, 12, h) <= 1);
            assert!(sapper::count(Entry::Gate, tier::TOWN, 1, 18, h) <= 1);
            assert_eq!(sapper::count(Entry::Gate, tier::VILLAGE, 1, 18, h), 0);
            assert_eq!(sapper::count(Entry::Breach, tier::VILLAGE, 1, 6, h), 0, "never more than half the points");
        }
        assert!((0..64u64).any(|h| sapper::count(Entry::Breach, tier::HAMLET, 1, 12, h) == 1), "hamlets are not immune");
        assert!(sapper::may_ignite(1.5, None) && !sapper::may_ignite(9.0, None) && sapper::may_ignite(9.0, Some(2.0)));
    }

    #[test]
    fn caps_never_wipe() {
        let small = LossCaps::of(Kind::Siege, 4, 1, 0);
        assert_eq!(small.villagers + small.guards, 0);
        let c = LossCaps::of(Kind::Siege, 40, 12, 0);
        assert_eq!((c.villagers, c.guards), (2, 2));
        let mut s = ThreatState::default();
        assert!(c.may_kill(false, &s) && !c.spent(&s));
        s.lost_villagers = 2;
        s.lost_guards = 2;
        assert!(!c.may_kill(false, &s) && !c.may_kill(true, &s) && c.spent(&s));
        assert_eq!(LossCaps::of(Kind::Wolves, 40, 12, 9), LossCaps { villagers: 0, guards: 0, livestock: 4, blocks: 0 });
    }

    #[test]
    fn offscreen_is_deterministic_capped_and_defences_matter() {
        let caps = LossCaps::of(Kind::Siege, 24, 6, 0);
        let weak = Defences { guards: 1, morale: 30, ..Default::default() };
        let strong = Defences { guards: 8, archers: 4, gear: 3, morale: 90, ..fort() };
        let (mut lw, mut ls) = (0, 0);
        for day in 0..200 {
            let aw = assess(Kind::Siege, &town(), &weak, 5, 1, day);
            let as_ = assess(Kind::Siege, &town(), &strong, 5, 1, day);
            let (a, b) = (resolve_offscreen(Kind::Siege, &aw, &weak, &caps, 5, 1, day), resolve_offscreen(Kind::Siege, &as_, &strong, &caps, 5, 1, day));
            assert_eq!(a, resolve_offscreen(Kind::Siege, &aw, &weak, &caps, 5, 1, day));
            assert!(a.villagers <= caps.villagers && a.guards <= caps.guards && b.villagers <= caps.villagers && b.guards <= caps.guards);
            assert!(b.blocks <= 1, "through the gate at most");
            lw += a.villagers + a.guards;
            ls += b.villagers + b.guards;
        }
        assert!(ls * 4 < lw, "strong {ls} weak {lw}");
        // a horde that holds at the wall never breaches
        let hold = Assault { zombies: 30, entry: Entry::Hold, ..Default::default() };
        for day in 0..50 {
            assert!(resolve_offscreen(Kind::Siege, &hold, &Defences::default(), &caps, 1, 1, day).grade <= 1);
        }
    }

    #[test]
    fn the_state_survives_a_save() {
        let a = assess(Kind::Siege, &town(), &sealed(4, 2), 1, 1, 8);
        let mut s = ThreatState { kind: Kind::Siege, act: Act::Strike, day: (1 << 33) + 5, last_end_day: 77, born_day: 3, dawn_day: (1 << 33) + 5, side: 6, ..Default::default() };
        s = ThreatState { points: a.points(), points_left: 7, assault: a, defences: Some(Defences { morale: 77, wall_thick: 3, gate: true, ..fort() }), masons: 2, livestock: 9, wealth: 55, ..s };
        s.lost_guards = 1;
        s.pending_blocks = 4;
        s.pending_livestock = 2;
        assert!(s.ledger.record(damage::Entry::broken([1, 64, -3], 5, 2, damage::Cause::Blast), 5, 120_000));
        assert_eq!(ThreatState::decode(&s.encode()), s);
        assert_eq!(ThreatState::decode(&[]), ThreatState::default());
        assert_eq!(ThreatState::decode(&[99, 1, 2]), ThreatState::default());
        // a new threat keeps the clock, the counts, the measurement and the ledger
        let n = s.ended(9).next(Kind::Wolves, 12, 1, Assault { wolves: 4, ..Default::default() });
        assert_eq!((n.last_end_day, n.born_day, n.masons, n.points, n.act), (9, 3, 2, 4, Act::Tell));
        assert_eq!(n.ledger, s.ledger);
        assert_eq!(n.defences, s.defences);
    }
}
