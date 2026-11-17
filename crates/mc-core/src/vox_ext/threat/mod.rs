//! VOX village threats: the pure rules (no world access). `docs/extensions/villagers/THREATS.md`.
//!
//! Status: written on `vox-threats` (base `integ-b15c`), NOT compiled, NOT run. The world side is `world/vox/threat.rs`.
//!
//! * the director: when a village gets a threat (random, uncommon, certain within one moon month) and which ([`roll`], [`strength`]);
//! * the assault plan against the village's defences, the answer to "just wall it off" ([`plan_assault`]) and the creeper's balance ([`sapper`]);
//! * the loss caps ([`LossCaps`]) and the off-screen resolution of an unloaded village ([`resolve_offscreen`]);
//! * who knows (`aware`) and what broke and how it is repaired (`damage`).
//!
//! No settings (user 2026-11-16): every number is a `const` here. Every choice is a hash of (seed, village, day): no draw from the world's Random, so
//! the world plays the same whether a threat is rolled or not, and with the overhaul off nothing here is called.

pub mod aware;
pub mod damage;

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
/// However strong the defences are, this percent of the threat's strength still arrives (a wall helps, it never makes a village immune).
pub const MIN_PRESSURE_PCT: i32 = 50;
/// Point costs of the attackers.
pub const COST_ZOMBIE: i32 = 1;
pub const COST_SKELETON: i32 = 2;
pub const COST_SPIDER: i32 = 2;
pub const COST_CREEPER: i32 = 4;
/// Attackers alive at once in a loaded siege (the wave spawner refills up to this until the points are spent).
pub const LIVE_BUDGET: i32 = 24;
/// The highest wall the horde builds a ramp against (blocks).
pub const RAMP_MAX_HEIGHT: u8 = 4;

/// Which threat. Saved as its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    None = 0,
    /// A night horde: zombies and skeletons, against a wall also spiders and (only here, as a planned act) sapper creepers. Strikes at dusk of its day.
    Siege = 1,
    /// A daytime pack of wild wolves at the pens (vanilla wolves, angry at livestock for the strike).
    Wolves = 2,
    /// A vanilla witch that walks in at night and fouls the well: the village is sick until she is dead or the sickness runs out.
    Witch = 3,
}

impl Kind {
    pub fn from_i32(v: i32) -> Kind {
        match v {
            1 => Kind::Siege,
            2 => Kind::Wolves,
            3 => Kind::Witch,
            _ => Kind::None,
        }
    }
}

/// The acts of a threat. `Tell`: visible signs, nothing lost yet (the muster at the tree line, the pack pacing at the fields, the witch at the edge).
/// `Strike`: the fight. `Aftermath`: repairs (and the witch's sickness) until the damage ledger is empty.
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

/// The threat state of one village (`VoxVillage::threat`; saved, see [`ThreatState::encode`]).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ThreatState {
    pub kind: Kind,
    pub act: Act,
    /// The day the running threat was rolled, and the day the last one ended (the director's clock; 0: never).
    pub day: i64,
    pub last_end_day: i64,
    /// The compass side (0..8, 0 = north, clockwise) the threat comes from, and its strength in points.
    pub side: u8,
    pub points: i32,
    /// Points not yet spawned (a loaded strike spends them wave by wave; survives a save in the middle of a night).
    pub points_left: i32,
    /// Losses so far, against [`LossCaps`].
    pub lost_villagers: i32,
    pub lost_guards: i32,
    pub lost_livestock: i32,
    /// Off-screen results that wait for the chunks: villagers and guards to remove, entry blocks to break (each is applied and recorded on load).
    pub pending_villagers: i32,
    pub pending_guards: i32,
    pub pending_blocks: i32,
    /// The witch: the world day the well's sickness ends (0: the well is clean).
    pub sick_until_day: i64,
    /// The village's damage ledger: what threats broke and the masons still have to repair. It outlives the threat that filled it (a new
    /// threat keeps it; see [`ThreatState::next`]).
    pub ledger: damage::Ledger,
}

impl ThreatState {
    /// The state after a threat ended on `day`: everything fresh except the ledger.
    pub fn ended(&self, day: i64) -> ThreatState {
        ThreatState { last_end_day: day, ledger: self.ledger.clone(), ..Default::default() }
    }

    /// The state of a new threat: everything fresh except the ledger and the director's clock.
    pub fn next(&self, kind: Kind, day: i64, side: u8, points: i32) -> ThreatState {
        ThreatState { kind, act: Act::Tell, day, last_end_day: self.last_end_day, side, points, points_left: points, ledger: self.ledger.clone(), ..Default::default() }
    }
}

const SAVE_VERSION: i32 = 1;
const HEAD: usize = 15;

impl ThreatState {
    /// The saved form: one int array (`mcrs_villages.dat`, key `Threat` of the village; an absent key is `default()`). Days are split into two ints.
    pub fn encode(&self) -> Vec<i32> {
        let mut o = vec![
            SAVE_VERSION,
            self.kind as i32,
            self.act as i32,
            self.day as i32,
            (self.day >> 32) as i32,
            self.last_end_day as i32,
            (self.last_end_day >> 32) as i32,
            self.side as i32,
            self.points,
            self.points_left,
            (self.lost_villagers & 0xFF) | (self.lost_guards & 0xFF) << 8 | (self.lost_livestock & 0xFF) << 16,
            (self.pending_villagers & 0xFF) | (self.pending_guards & 0xFF) << 8,
            self.pending_blocks,
            self.sick_until_day as i32,
            (self.sick_until_day >> 32) as i32,
        ];
        debug_assert_eq!(o.len(), HEAD);
        self.ledger.encode_into(&mut o);
        o
    }

    /// Reads [`ThreatState::encode`]'s form; anything unknown or short gives the default (no threat), never a panic.
    pub fn decode(a: &[i32]) -> ThreatState {
        if a.len() < HEAD || a[0] != SAVE_VERSION {
            return ThreatState::default();
        }
        let wide = |lo: i32, hi: i32| (lo as u32 as i64) | ((hi as i64) << 32);
        ThreatState {
            kind: Kind::from_i32(a[1]),
            act: Act::from_i32(a[2]),
            day: wide(a[3], a[4]),
            last_end_day: wide(a[5], a[6]),
            side: (a[7] & 7) as u8,
            points: a[8].max(0),
            points_left: a[9].max(0),
            lost_villagers: a[10] & 0xFF,
            lost_guards: (a[10] >> 8) & 0xFF,
            lost_livestock: (a[10] >> 16) & 0xFF,
            pending_villagers: a[11] & 0xFF,
            pending_guards: (a[11] >> 8) & 0xFF,
            pending_blocks: a[12].max(0),
            sick_until_day: wide(a[13], a[14]),
            ledger: damage::Ledger::decode(&a[HEAD..]),
        }
    }
}

/// What the dawn job knows about the village when the director looks.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DirectorInput {
    pub tier: u8,
    pub adults: i32,
    pub guards: i32,
    /// Stock value 0..=100 (bell chests and stores; `world/vox/threat.rs` scales it).
    pub wealth: u8,
    /// Animals in the pens.
    pub livestock: i32,
    /// A hostile (bandit) village never gets a threat.
    pub hostile: bool,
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
    // weights: the siege is always possible; wolves need livestock; the witch needs a Village or larger. The moon leans the pick.
    let siege: u64 = (if i.tier == tier::HAMLET { 40 } else { 50 }) + (if moon == 0 { 40 } else { 0 });
    let wolves: u64 = if i.livestock < 2 {
        0
    } else if i.tier == tier::HAMLET {
        60
    } else {
        30
    };
    let witch: u64 = if i.tier < tier::VILLAGE {
        0
    } else if moon == 4 {
        50
    } else {
        20
    };
    let pick = hash(seed, SALT_KIND, village as i64, day, 0) % (siege + wolves + witch);
    if pick < siege {
        Kind::Siege
    } else if pick < siege + wolves {
        Kind::Wolves
    } else {
        Kind::Witch
    }
}

/// The side (0..8) a threat comes from.
pub fn side(seed: i64, village: i32, day: i64) -> u8 {
    (hash(seed, SALT_SIDE, village as i64, day, 0) % 8) as u8
}

/// The strength in points: by tier, up to +25 % for wealth. Hamlets get small threats.
pub fn strength(kind: Kind, i: &DirectorInput) -> i32 {
    let base = match (kind, i.tier) {
        (Kind::None, _) => 0,
        (Kind::Witch, _) => 1,
        (Kind::Wolves, t) => 3 + t as i32,
        (Kind::Siege, tier::HAMLET) => 6,
        (Kind::Siege, tier::VILLAGE) => 12,
        (Kind::Siege, tier::TOWN) => 18,
        (Kind::Siege, _) => 26,
    };
    if kind == Kind::Siege {
        base + base * i.wealth.min(100) as i32 / 400
    } else {
        base
    }
}

/// What the village has against a siege (measured at the dusk of the strike by `world/vox/threat.rs`, all cheap: ring probes and counts).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Defences {
    /// Percent of the 16 ring probes that are closed (a wall or fence at least 2 high between the outside and the bell), and the wall's height at
    /// the entry column on the threat's side.
    pub wall_pct: u8,
    pub wall_height: u8,
    /// The entry column is made of blocks the horde can beat through ([`damage::siege_ticks`] of its weakest block <= `damage::WEAK_TICKS`).
    pub weak_wall: bool,
    /// A gate in the wall (the gate index), and wooden doors a monster can walk up to from outside.
    pub gate: bool,
    pub outer_doors: u8,
    pub guards: i32,
    pub archers: i32,
    pub high_posts: i32,
    /// The guards' gear tier 0..=3 and mean morale 0..=100.
    pub gear: u8,
    pub morale: u8,
}

/// How the horde gets in. One entry per siege: the whole ground force goes for it, so the defenders have one place to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Entry {
    /// No real wall: they walk in from their side.
    #[default]
    Open,
    /// A fence gate or door in the wall: zombies break it (siege zombies break wooden doors and gates on every difficulty).
    Gate,
    /// A house door reachable from outside.
    Door,
    /// Sealed, weak blocks (dirt, wood, glass, wool): zombies beat a 1x2 hole through the entry column. Slow, visible (the crack animation).
    WeakWall,
    /// Sealed, strong, at most [`RAMP_MAX_HEIGHT`] high: zombies carrying dirt (in the hand) pile a ramp against the wall and walk over it. The dirt
    /// is recorded in the ledger as added blocks and the villagers dig it away afterwards.
    Ramp,
    /// Sealed and strong: a sapper (creeper) walks at the wall section while the horde waits behind it.
    Breach,
}

/// The assault the director sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Assault {
    pub zombies: i32,
    pub skeletons: i32,
    pub spiders: i32,
    pub creepers: i32,
    pub entry: Entry,
}

impl Assault {
    pub fn points(&self) -> i32 {
        self.zombies * COST_ZOMBIE + self.skeletons * COST_SKELETON + self.spiders * COST_SPIDER + self.creepers * COST_CREEPER
    }
}

/// The answer to walling (user 2026-11-17: no shooting over walls, no spawns inside; assume a lit, walled village). A wall is clearly worth
/// building, and never total immunity:
/// * it cuts the strength (40 % for a closed ring, 3 % more per high post up to 4, never below [`MIN_PRESSURE_PCT`]);
/// * it forces the whole ground force through ONE entry, where the guards stand on top and behind;
/// * the stronger the wall, the slower and smaller the way in: an open village is walked into; a gate or door is broken; a weak wall is beaten
///   through; a strong low wall is ramped; a strong wall may get a sapper. Spiders (they climb, vanilla) are a small share against a wall.
pub fn plan_assault(points: i32, d: &Defences, village_tier: u8, seed: i64, village: i32, day: i64) -> Assault {
    let wall = d.wall_pct.min(100) as i32;
    let walled = wall >= 50;
    let cut = wall * 40 / 100 + d.high_posts.clamp(0, 4) * 3;
    let p = (points * (100 - cut) / 100).max(points * MIN_PRESSURE_PCT / 100).max(0);
    let h = hash(seed, SALT_PLAN, village as i64, day, 0);
    let entry = if !walled {
        Entry::Open
    } else if d.gate {
        Entry::Gate
    } else if d.outer_doors > 0 {
        Entry::Door
    } else if d.weak_wall {
        Entry::WeakWall
    } else if village_tier >= tier::VILLAGE && (d.wall_height > RAMP_MAX_HEIGHT || h % 2 == 0) {
        Entry::Breach
    } else if d.wall_height <= RAMP_MAX_HEIGHT {
        Entry::Ramp
    } else {
        // a hamlet behind a high strong wall: the horde stands at the wall till dawn (spiders still climb). The wall won.
        Entry::WeakWall
    };
    let creepers = sapper::count(entry, village_tier, p, h >> 8);
    // a breach nobody can pay for is no breach
    let entry = if entry == Entry::Breach && creepers == 0 { fallback_entry(d) } else { entry };
    let mut left = p - creepers * COST_CREEPER;
    let skeletons = (left * 15 / 100 / COST_SKELETON).max(0);
    left -= skeletons * COST_SKELETON;
    let spiders = if walled { (left * if d.wall_height >= 3 { 20 } else { 10 } / 100 / COST_SPIDER).max(0) } else { 0 };
    left -= spiders * COST_SPIDER;
    Assault { zombies: left.max(0), skeletons, spiders, creepers, entry }
}

/// The creeper's balance. A creeper only ever comes as part of a siege's plan, as a SAPPER: it exists to open one wall section, not to kill
/// villagers. An ordinary wandering creeper is untouched vanilla (its explosion is not recorded and not rebuilt).
pub mod sapper {
    use super::{tier, Entry};

    /// Explosion power (vanilla creeper: 3.0) and fuse ticks (vanilla: 30): a smaller hole, and a longer hiss to shoot it in.
    pub const POWER: f32 = 2.0;
    pub const FUSE: i32 = 45;
    /// Blocks one sapper may break (the rest of the blast list is dropped), and the percent of the blast damage a villager or guard takes.
    pub const MAX_BLOCKS: usize = 12;
    pub const VILLAGER_DAMAGE_PCT: i32 = 50;
    /// A sapper ignores everyone further than this from it (it does not chase villagers through the streets).
    pub const DISTRACT_RANGE: f64 = 3.0;

    /// How many come: none against an open village, a weak wall or a ramp (nothing to open); against a gate or door one, only in a Town or larger
    /// and only one siege in four; one against a sealed strong wall, two for a City. Never more than half the points.
    pub fn count(entry: Entry, village_tier: u8, points: i32, h: u64) -> i32 {
        let n = match entry {
            Entry::Open | Entry::WeakWall | Entry::Ramp => 0,
            Entry::Gate | Entry::Door => (village_tier >= tier::TOWN && h % 4 == 0) as i32,
            Entry::Breach => 1 + (village_tier >= tier::CITY) as i32,
        };
        n.min(points / 2 / super::COST_CREEPER)
    }

    /// A sapper only arms itself at the wall's entry cell (within 2 blocks), or when a guard or player stands in its way within `DISTRACT_RANGE`.
    /// Killed before that (archers on the wall shoot it first: TACTICS stands against a creeper), there is no breach and the horde falls back on
    /// [`super::fallback_entry`].
    pub fn may_ignite(dist_to_entry: f64, blocker_dist: Option<f64>) -> bool {
        dist_to_entry <= 2.0 || blocker_dist.is_some_and(|d| d <= DISTRACT_RANGE)
    }
}

/// What the horde does when every sapper died before the wall: ramp a low wall, else stand at it till dawn.
pub fn fallback_entry(d: &Defences) -> Entry {
    if d.wall_height <= RAMP_MAX_HEIGHT {
        Entry::Ramp
    } else {
        Entry::WeakWall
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
            Kind::Witch => LossCaps { villagers: 0, guards: (guards > 3) as i32, livestock: 0, blocks: 0 },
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
    /// The witch reached the well.
    pub fouled: bool,
}

/// The defenders' strength, in attack points x 10.
pub fn defence_power(d: &Defences) -> i32 {
    let per_guard = (4 + d.gear.min(3) as i32 * 2) * (50 + d.morale.min(100) as i32 / 2) / 100;
    let wall = d.wall_pct.min(100) as i32;
    d.guards.max(0) * per_guard * 2 + d.archers.max(0) * (6 + wall / 10) + d.high_posts.max(0) * 8 + wall / 2
}

/// The off-screen fight of an unloaded village: the villagers "have the chance to defend themselves" (user 2026-11-17). Deterministic: the hash of
/// (seed, village, day) is the only luck, +-20. Losses never pass the caps. Walls count twice: in the smaller assault (`points` is the planned
/// assault's, after the cut) and in [`defence_power`]; and a breach behind a wall breaks more blocks but lets fewer through.
pub fn resolve_offscreen(kind: Kind, points: i32, d: &Defences, caps: &LossCaps, seed: i64, village: i32, day: i64) -> Outcome {
    let luck = (hash(seed, SALT_FIGHT, village as i64, day, kind as i64) % 41) as i32 - 20;
    match kind {
        Kind::None => Outcome::default(),
        Kind::Wolves => {
            // by day the guards are few: each one near the pens counts a lot, a fence does not (wolves are sent in through the gate side)
            let margin = points * 30 + luck - d.guards.min(4) * 25;
            let grade = (margin > 40) as u8 + (margin > 90) as u8;
            Outcome { grade, livestock: (caps.livestock * grade as i32 / 2).min(caps.livestock), ..Default::default() }
        }
        Kind::Witch => {
            // seen on the way in = driven off: watchers on high posts and guards make that likely; a wall alone does not (she walks in at the gate)
            let seen = d.high_posts.min(4) * 15 + d.guards.min(6) * 6 + luck;
            let fouled = seen < 50;
            Outcome { grade: if fouled { 2 } else { 0 }, fouled, ..Default::default() }
        }
        Kind::Siege => {
            let ratio = points * 400 / (defence_power(d) + 10) + luck;
            let grade: u8 = if ratio < 70 {
                0
            } else if ratio < 110 {
                1
            } else if ratio < 170 {
                2
            } else {
                3
            };
            let walled = d.wall_pct >= 50;
            let (v, g, b) = match grade {
                0 => (0, 0, 0),
                1 => (0, (luck > 5) as i32, if walled { 2 } else { 1 }),
                2 => (if walled { 0 } else { 1 }, 1, if walled { 6 } else { 3 }),
                _ => (caps.villagers, caps.guards, if walled { 12 } else { 6 }),
            };
            Outcome { grade, villagers: v.min(caps.villagers), guards: g.min(caps.guards), livestock: 0, blocks: b.min(caps.blocks as i32), fouled: false }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn town() -> DirectorInput {
        DirectorInput { tier: tier::TOWN, adults: 24, guards: 6, wealth: 60, livestock: 8, hostile: false }
    }

    fn fort() -> Defences {
        Defences { wall_pct: 100, wall_height: 4, gate: true, guards: 6, archers: 3, high_posts: 4, gear: 2, morale: 80, ..Default::default() }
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
    fn hostile_and_tiny_villages_get_none_and_hamlets_no_witch() {
        let hostile = DirectorInput { hostile: true, ..town() };
        let tiny = DirectorInput { adults: 2, ..town() };
        let hamlet = DirectorInput { tier: tier::HAMLET, adults: 6, guards: 1, ..town() };
        for day in 0..400 {
            assert_eq!(roll(1, 1, day, day - 8, &hostile), Kind::None);
            assert_eq!(roll(1, 1, day, day - 8, &tiny), Kind::None);
            assert_ne!(roll(1, 1, day, day - 8, &hamlet), Kind::Witch);
            assert_ne!(roll(1, 1, day, day - 8, &DirectorInput { livestock: 0, ..town() }), Kind::Wolves);
        }
    }

    #[test]
    fn every_kind_turns_up_for_a_town() {
        let mut seen = [false; 4];
        for day in 0..400 {
            seen[roll(7, 3, day, day - 8, &town()) as usize] = true;
        }
        assert_eq!(seen, [false, true, true, true]);
    }

    #[test]
    fn a_wall_helps_but_never_makes_immune() {
        let open = Defences { guards: 6, ..Default::default() };
        let (a, b) = (plan_assault(18, &open, tier::TOWN, 1, 1, 8), plan_assault(18, &fort(), tier::TOWN, 1, 1, 8));
        assert_eq!(a.entry, Entry::Open);
        assert_eq!((a.spiders, a.creepers), (0, 0));
        assert!(a.points() <= 18 && a.points() >= 16, "{a:?}");
        assert_eq!(b.entry, Entry::Gate);
        assert!(b.points() <= a.points() - 6 && b.points() >= 18 * MIN_PRESSURE_PCT / 100 - 1, "{b:?}");
        assert!(b.zombies >= 3, "{b:?}");
    }

    #[test]
    fn the_entry_follows_the_wall() {
        let sealed = Defences { gate: false, ..fort() };
        let entry = |d: &Defences, t: u8, day: i64| plan_assault(18, d, t, 1, 1, day).entry;
        assert_eq!(entry(&Defences { outer_doors: 1, ..sealed }, tier::TOWN, 8), Entry::Door);
        assert_eq!(entry(&Defences { weak_wall: true, ..sealed }, tier::TOWN, 8), Entry::WeakWall);
        // strong and low: a ramp or a sapper, by the day's hash; strong and high: always the sapper; a hamlet never sees a sapper
        let mut seen = (false, false);
        for day in 0..40 {
            match entry(&sealed, tier::TOWN, day) {
                Entry::Ramp => seen.0 = true,
                Entry::Breach => seen.1 = true,
                e => panic!("{e:?}"),
            }
            assert_eq!(entry(&Defences { wall_height: 6, ..sealed }, tier::TOWN, day), Entry::Breach);
            assert_eq!(plan_assault(18, &Defences { wall_height: 6, ..sealed }, tier::TOWN, 1, 1, day).creepers, 1);
            assert_eq!(entry(&sealed, tier::HAMLET, day), Entry::Ramp);
            assert_eq!(plan_assault(6, &Defences { wall_height: 6, ..sealed }, tier::HAMLET, 1, 1, day).creepers, 0);
        }
        assert_eq!(seen, (true, true));
    }

    #[test]
    fn sappers_are_few_and_only_for_a_wall() {
        for h in 0..64u64 {
            for e in [Entry::Open, Entry::WeakWall, Entry::Ramp] {
                assert_eq!(sapper::count(e, tier::CITY, 40, h), 0);
            }
            assert_eq!(sapper::count(Entry::Breach, tier::VILLAGE, 12, h), 1);
            assert_eq!(sapper::count(Entry::Breach, tier::CITY, 40, h), 2);
            assert!(sapper::count(Entry::Gate, tier::TOWN, 18, h) <= 1);
            assert_eq!(sapper::count(Entry::Gate, tier::VILLAGE, 18, h), 0);
            assert_eq!(sapper::count(Entry::Breach, tier::VILLAGE, 6, h), 0, "never more than half the points");
        }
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
            let pw = plan_assault(18, &weak, tier::TOWN, 5, 1, day).points();
            let ps = plan_assault(18, &strong, tier::TOWN, 5, 1, day).points();
            let (a, b) = (resolve_offscreen(Kind::Siege, pw, &weak, &caps, 5, 1, day), resolve_offscreen(Kind::Siege, ps, &strong, &caps, 5, 1, day));
            assert_eq!(a, resolve_offscreen(Kind::Siege, pw, &weak, &caps, 5, 1, day));
            assert!(a.villagers <= caps.villagers && a.guards <= caps.guards && b.villagers <= caps.villagers && b.guards <= caps.guards);
            lw += a.villagers + a.guards;
            ls += b.villagers + b.guards;
        }
        assert!(ls * 4 < lw, "strong {ls} weak {lw}");
    }

    #[test]
    fn the_state_survives_a_save() {
        let mut s = ThreatState { kind: Kind::Siege, act: Act::Strike, day: (1 << 33) + 5, last_end_day: 77, side: 6, points: 18, points_left: 7, ..Default::default() };
        s.lost_guards = 1;
        s.pending_blocks = 4;
        s.sick_until_day = 99;
        assert!(s.ledger.record(damage::Entry::broken([1, 64, -3], 5, 2, damage::Cause::Blast), 5, 120_000));
        assert_eq!(ThreatState::decode(&s.encode()), s);
        assert_eq!(ThreatState::decode(&[]), ThreatState::default());
        assert_eq!(ThreatState::decode(&[99, 1, 2]), ThreatState::default());
    }
}
