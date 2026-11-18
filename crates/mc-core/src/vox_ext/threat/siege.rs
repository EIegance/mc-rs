//! VOX village threats: the LOGISTICS of a siege (pure rules, no world access). `docs/extensions/villagers/THREATS.md` sections 12-16.
//!
//! Status: written on `vox-siege`, NOT compiled, NOT run. The world side is `world/vox/threat/siege.rs`.
//!
//! * the PLAN ([`plan`]): where the horde gathers (one side, a feint, a pincer, a loose ring), in how many waves, when it routs, and the one
//!   "moment" a siege may have. It is a pure function of (seed, village, day) and the stored assessment, so it is never saved: the live siege,
//!   a reload in the middle of the night and the off-screen fight all read the same plan;
//! * the fair-spawn rules ([`in_view`], [`LIGHT_MAX`]) and the formation slots ([`slot`]);
//! * who a siege mob goes for ([`Focus`], [`hunter_pct`], the peel rules): players are neither ignored nor chased by everyone;
//! * the SIEGE WORKS ([`Works`]): the ramp's dirt. It is NOT in the village's damage ledger (the masons never see it): it is the horde's own
//!   list, saved with the threat record, and it crumbles by itself when the siege is over.
//!
//! Nothing here draws a Random: every choice is a hash of (seed, village, day) or an order.

use super::super::hostile::hash;
use super::{Assault, Defences, Entry};

const SALT_SHAPE: u64 = 0x51E6_0001;
const SALT_WAVES: u64 = 0x51E6_0002;
const SALT_MOMENT: u64 = 0x51E6_0003;
const SALT_FOCUS: u64 = 0x51E6_0004;

/// A muster cell brighter than this (block light: torches, lava, glowstone) is skipped while a darker one exists. Lighting the fields pushes the
/// muster away; it never cancels a siege (the darkest cell is taken when all are lit).
pub const LIGHT_MAX: i32 = 7;
/// A threat mob never appears within this of a player, nor inside a player's view cone ([`VIEW_COS`]) up to [`VIEW_RANGE`].
pub const NEAR_PLAYER: f64 = 24.0;
pub const VIEW_RANGE: f64 = 80.0;
/// cos of the half angle of the view cone (70 degrees: a little wider than the screen).
pub const VIEW_COS: f64 = 0.342;
/// A spawn whose muster is watched is moved this far further out (and walks in); watched there too, it waits.
pub const SPAWN_BACK: i32 = 16;
/// The horde withdraws at this time of day, before the sun (the strike's window ends at 23 000).
pub const WITHDRAW_TOD: i64 = 22_500;
/// A steered mob turns on a player within this; a peeled mob goes back to its objective when its player is further than the leash.
pub const PEEL_RANGE: f64 = 6.0;
pub const LEASH: f64 = 20.0;
/// A sapper left over at the end vanishes only when no player is within this.
pub const VANISH_RANGE: f64 = 32.0;

/// How the horde is laid out around the village.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    /// Everything from one side.
    #[default]
    Column = 0,
    /// A walled village: the main force at its one entry, and a quarter of the plain zombies showing themselves at another side of the wall
    /// (they draw guards, then walk round to the entry).
    Feint = 1,
    /// An open village: two groups from two sides.
    Pincer = 2,
    /// An open village and a big horde: three groups, a loose ring.
    Ring = 3,
}

/// The one dynamic moment a siege may have (one siege in three).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Moment {
    #[default]
    None = 0,
    /// When the horde turns back, two or three zombies that are inside fight on to the end.
    Rearguard = 1,
    /// The last wave (and the witch) comes from a flank instead of the muster side (open villages only).
    LateFlank = 2,
}

/// One muster group: its direction from the centre (0..16, 0 = north, clockwise), its share of the plain mobs in percent, and whether it is the feint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Group {
    pub side16: u8,
    pub share: u8,
    pub feint: bool,
}

/// The siege's plan. `Copy`, never saved: `plan` gives the same one for the same (seed, village, day, side, assessment).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Plan {
    pub shape: Shape,
    pub groups: [Group; 3],
    pub n_groups: u8,
    /// The waves' shares of the points in percent (they sum to 100), and the ticks between two waves.
    pub waves: [u8; 3],
    pub n_waves: u8,
    pub wave_gap: i32,
    /// The horde routs when this percent of the whole planned horde is dead.
    pub rout_pct: u8,
    pub moment: Moment,
    /// How long the feint group shows itself at its side of the wall before it walks round (ticks from the strike).
    pub feint_ticks: i32,
    /// Dirt the rampers carry in all: the ramp's blocks and half again (a player who digs the ramp away makes them run out).
    pub supply: u8,
    /// The off-screen fight's pressure in percent of the points (a feint or a pincer against few guards helps the horde a little; a ring spreads thin).
    pub pressure_pct: i32,
}

/// The part a mob plays in the formation (the world side maps its roles onto these).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Plain zombies: the front.
    Line,
    /// Rampers and sappers: they work the entry, always in the main group, never distracted.
    Works,
    /// Skeletons: behind the line; they hold back until the entry is open (no shooting over walls).
    Ranged,
    /// Spiders: over the wall, from a flank when there is one.
    Climber,
    Witch,
}

fn rot(side16: u8, by: i32) -> u8 {
    (side16 as i32 + by).rem_euclid(16) as u8
}

/// The plan of the siege of `day` on `village`, coming from compass side `side` (0..8), for the stored assessment.
pub fn plan(seed: i64, village: i32, day: i64, side: u8, a: &Assault, d: &Defences) -> Plan {
    let h = hash(seed, SALT_SHAPE, village as i64, day, 0);
    let hw = hash(seed, SALT_WAVES, village as i64, day, 0);
    let hm = hash(seed, SALT_MOMENT, village as i64, day, 0);
    let count = a.count();
    let ground = a.zombies + a.skeletons;
    let open = a.entry == Entry::Open;
    let main = (side % 8) * 2;
    // a flank is 3..=5 sixteenths round (68..112 degrees), left or right
    let turn = (3 + (h >> 8) % 3) as i32 * if (h >> 16).is_multiple_of(2) { 1 } else { -1 };
    let r = h % 100;
    let shape = if count < 8 || a.entry == Entry::Hold {
        Shape::Column
    } else if open {
        if r < 45 {
            Shape::Pincer
        } else if r < 70 && count >= 14 {
            Shape::Ring
        } else {
            Shape::Column
        }
    } else if r < 40 && ground >= 8 {
        Shape::Feint
    } else {
        Shape::Column
    };
    let mut groups = [Group::default(); 3];
    // (an open village's muster drifts a sixteenth either way; a walled one faces its entry)
    let drift = if open { ((h >> 24) % 3) as i32 - 1 } else { 0 };
    groups[0] = Group { side16: rot(main, drift), share: 100, feint: false };
    let mut n_groups = 1u8;
    match shape {
        Shape::Column => {}
        Shape::Feint => {
            groups[0].share = 75;
            groups[1] = Group { side16: rot(main, turn), share: 25, feint: true };
            n_groups = 2;
        }
        Shape::Pincer => {
            groups[0].share = 60;
            groups[1] = Group { side16: rot(main, turn + turn.signum()), share: 40, feint: false };
            n_groups = 2;
        }
        Shape::Ring => {
            groups[0].share = 40;
            groups[1] = Group { side16: rot(main, 5), share: 30, feint: false };
            groups[2] = Group { side16: rot(main, -5), share: 30, feint: false };
            n_groups = 3;
        }
    }
    let (waves, n_waves): ([u8; 3], u8) = if count < 8 {
        ([100, 0, 0], 1)
    } else if count < 16 {
        ([[60, 40, 0], [50, 50, 0]][(hw % 2) as usize], 2)
    } else {
        ([[50, 30, 20], [40, 35, 25], [34, 33, 33]][(hw % 3) as usize], 3)
    };
    let mut moment = match hm % 6 {
        0 => Moment::Rearguard,
        1 => Moment::LateFlank,
        _ => Moment::None,
    };
    if moment == Moment::LateFlank && (!open || n_waves < 2) {
        moment = Moment::Rearguard;
    }
    if moment == Moment::Rearguard && a.zombies < 4 {
        moment = Moment::None;
    }
    if moment == Moment::LateFlank && shape == Shape::Column {
        // the flank the last wave comes from: a group with no share of its own
        groups[1] = Group { side16: rot(main, turn), share: 0, feint: false };
        n_groups = 2;
    }
    let few_guards = d.guards < 6;
    let pressure_pct = match shape {
        Shape::Column => 100,
        Shape::Feint | Shape::Pincer => {
            if few_guards {
                110
            } else {
                95
            }
        }
        Shape::Ring => {
            if d.guards < 4 {
                105
            } else {
                90
            }
        }
    };
    Plan {
        shape,
        groups,
        n_groups,
        waves,
        n_waves,
        wave_gap: 900 + ((hw >> 8) % 5) as i32 * 150,
        rout_pct: 60 + ((hm >> 8) % 5) as u8 * 5,
        moment,
        feint_ticks: 600 + ((h >> 32) % 4) as i32 * 200,
        supply: a.ramp_blocks.saturating_add(a.ramp_blocks / 2),
        pressure_pct,
    }
}

impl Plan {
    fn n(&self) -> usize {
        (self.n_waves as usize).clamp(1, 3)
    }

    /// The share of the points that waves 0..=`wave` bring, in percent.
    pub fn cum_share(&self, wave: usize) -> i32 {
        self.waves.iter().take(wave.min(self.n() - 1) + 1).map(|&s| s as i32).sum()
    }

    /// The wave that is due `elapsed` ticks into the strike.
    pub fn wave_at(&self, elapsed: i64) -> usize {
        ((elapsed.max(0) / self.wave_gap.max(1) as i64) as usize).min(self.n() - 1)
    }

    fn upto(&self, points: i32, wave: usize) -> i32 {
        if wave + 1 >= self.n() {
            points
        } else {
            (points * self.cum_share(wave) + 99) / 100
        }
    }

    /// The points that may have been spawned by now (`spent` = the points spawned so far, read from the record: a reload does not restart the
    /// waves). The tell musters the first wave only; in the strike each wave comes at its time, or at once when the field is empty (the
    /// defenders won fast: the next wave does not keep them waiting).
    pub fn allowed_points(&self, points: i32, elapsed: i64, strike: bool, field_empty: bool, spent: i32) -> i32 {
        let mut w = if strike { self.wave_at(elapsed) } else { 0 };
        if strike && field_empty && spent >= self.upto(points, w) && w + 1 < self.n() {
            w += 1;
        }
        self.upto(points, w)
    }

    /// The wave a mob spawned after `spent` points belongs to.
    pub fn wave_of(&self, points: i32, spent: i32) -> usize {
        (0..self.n()).find(|&w| spent < self.upto(points, w)).unwrap_or(self.n() - 1)
    }

    /// The muster group of the next mob of `class` in `wave`. `assigned`: the plain mobs each group got so far. Rampers and sappers are always
    /// with the main group (the ground force has ONE entry); the feint is plain zombies only; spiders take the flank when there is one.
    pub fn group_for(&self, class: Class, wave: usize, assigned: &[i32; 3]) -> usize {
        let n = (self.n_groups as usize).clamp(1, 3);
        if n == 1 || class == Class::Works {
            return 0;
        }
        let late = self.moment == Moment::LateFlank && self.n() > 1 && wave + 1 == self.n();
        if late && class != Class::Climber {
            return n - 1;
        }
        match class {
            Class::Climber => n - 1,
            Class::Witch => 0,
            Class::Ranged if self.shape == Shape::Feint => 0,
            _ => {
                let total: i32 = assigned.iter().take(n).sum();
                (0..n).max_by_key(|&g| (self.groups[g].share as i32 * (total + 1) - assigned[g] * 100, -(g as i32))).unwrap_or(0)
            }
        }
    }

    /// Whether the horde routs: `dead` of the `total` planned mobs.
    pub fn routed(&self, dead: i32, total: i32) -> bool {
        total > 0 && dead * 100 >= self.rout_pct as i32 * total
    }
}

/// Where the `n`-th waiting mob of a class stands relative to the wait point: (blocks back from the wall, blocks sideways). Zombies in ranks
/// of five at the front, skeletons in ranks behind them, the witch at the rear.
pub fn slot(class: Class, n: i32) -> (i32, i32) {
    let n = n.max(0);
    let rank = |base: i32| (base + (n / 5) * 2, (n % 5 - 2) * 2);
    match class {
        Class::Line => rank(0),
        Class::Ranged => rank(4),
        Class::Witch => (8, (n % 3 - 1) * 2),
        Class::Works | Class::Climber => (0, 0),
    }
}

/// Whether a mob appearing in `cell` would be seen popping in by a player at `p` looking along `yaw` (degrees, 0 = south, the vanilla yaw):
/// within [`NEAR_PLAYER`] in any direction, or inside the view cone within [`VIEW_RANGE`]. No line of sight is traced: a hill in between
/// only makes the rule stricter than it needs to be.
pub fn in_view(p: [f64; 3], yaw: f32, cell: [i32; 3]) -> bool {
    let (dx, dz) = (cell[0] as f64 + 0.5 - p[0], cell[2] as f64 + 0.5 - p[2]);
    let d = (dx * dx + dz * dz).sqrt();
    if d <= NEAR_PLAYER {
        return true;
    }
    if d > VIEW_RANGE {
        return false;
    }
    let a = (yaw as f64).to_radians();
    let (lx, lz) = (-a.sin(), a.cos());
    (dx * lx + dz * lz) / d >= VIEW_COS
}

// ---------------------------------------------------------------- who they go for

/// What a siege mob goes for once it is inside (or peeled off).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Focus {
    /// The village: villagers and guards, doors, the way to the bell. It does not pick players as targets; it hits back at whoever hit it.
    #[default]
    Raider = 0,
    /// The vanilla set of its kind: players first.
    Hunter = 1,
}

/// The percent of the plain mobs that are hunters: a quarter with one player there, 10 more per further player, at most 45; a flank group
/// (the feint, the second arm of a pincer) 15 more: flankers go for whoever comes out to meet them. With no player near it does not matter (a
/// hunter then takes villagers, as vanilla zombies do).
pub fn hunter_pct(players: i32, flank: bool) -> i32 {
    (25 + 10 * (players - 1).clamp(0, 2) + if flank { 15 } else { 0 }).min(60)
}

/// The focus of the `idx`-th spawned mob: spiders and witches are hunters (their vanilla nature), rampers and sappers never; of the rest
/// exactly `pct` percent, spread evenly through the spawn order (the hash only shifts where the first hunter falls).
pub fn focus(seed: i64, village: i32, day: i64, idx: i32, class: Class, pct: i32) -> Focus {
    match class {
        Class::Works => Focus::Raider,
        Class::Climber | Class::Witch => Focus::Hunter,
        Class::Line | Class::Ranged => {
            let i = idx.max(0) + (hash(seed, SALT_FOCUS, village as i64, day, 0) % 4) as i32;
            if (i + 1) * pct / 100 > i * pct / 100 {
                Focus::Hunter
            } else {
                Focus::Raider
            }
        }
    }
}

/// How many steered mobs may be peeled off the march by players standing near at once: a quarter of the horde per player (two at least), never
/// more than half of it. The rest keep to the objective.
pub fn peel_cap(alive: i32, players: i32) -> i32 {
    ((alive / 4).max(2) * players.max(1)).min((alive / 2).max(1))
}

/// Whether a steered mob turns on a player now. A mob a player HIT always turns (it is never a free kill); one a player merely stands near
/// turns while the cap has room and it is not working at the entry. Rampers and sappers never turn (a sapper has its own rule: it lights).
pub fn should_peel(class: Class, working: bool, hit_by_player: bool, player_near: bool, peeled: i32, cap: i32) -> bool {
    if class == Class::Works {
        return false;
    }
    hit_by_player || (player_near && !working && peeled < cap)
}

/// What becomes of a mob that is left when the siege is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// An ordinary monster again (zombies and skeletons burn at sunrise, spiders calm down, a witch stays a witch).
    Ordinary,
    /// A sapper nobody is near: it is removed (an ordinary creeper inside the walls would be a blast nobody rebuilds).
    Vanish,
    /// A sapper a player can see: it stays harmless (no fuse goal), walks off and may despawn.
    WalkOff,
}

pub fn straggler(class: Class, sapper: bool, player_dist: Option<f64>) -> Fate {
    if !sapper || class != Class::Works {
        Fate::Ordinary
    } else if player_dist.is_some_and(|d| d <= VANISH_RANGE) {
        Fate::WalkOff
    } else {
        Fate::Vanish
    }
}

// ---------------------------------------------------------------- the siege works (ramp dirt)

/// Work cells one village may hold (a ramp stands at most `damage::MAX_RAMP` = 10 blocks).
pub const MAX_WORKS: usize = 16;
/// One block of a finished siege's works crumbles per this many ticks while a player is near; with nobody near they all go at once.
pub const CRUMBLE_TICKS: i64 = 100;
pub const CRUMBLE_WATCH: f64 = 64.0;

const DIRT: i32 = 3;
const GRASS: i32 = 2;

/// Whether the block in a work cell is still the horde's dirt (dirt, or the grass it grew into).
pub fn ours(id: i32) -> bool {
    id == DIRT || id == GRASS
}

/// The blocks the horde ADDED (the ramp). Not the damage ledger: masons never repair these, nothing here expires into the world. A cell
/// leaves the list only when its block is gone (crumbled, dug by a player) or is somebody else's block now.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Works {
    /// In the order they were placed.
    pub cells: Vec<[i32; 3]>,
    /// The day of the siege they belong to, and the dirt placed in that siege (against the plan's supply).
    pub day: i64,
    pub placed: i32,
    /// Runtime only (not saved): the tick the last block crumbled.
    pub crumbled_at: i64,
}

impl Works {
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn has(&self, pos: [i32; 3]) -> bool {
        self.cells.contains(&pos)
    }

    /// Records a block that is ABOUT to be placed in the siege of `day`. `false` (the caller then places nothing): the ramp stands at its
    /// size (`standing`), the supply is used up, the list is full, or an older siege's works are still there.
    pub fn place(&mut self, pos: [i32; 3], day: i64, standing: usize, supply: i32) -> bool {
        if self.day != day {
            if !self.cells.is_empty() {
                return false;
            }
            self.day = day;
            self.placed = 0;
        }
        if self.has(pos) {
            return true;
        }
        if self.cells.len() >= standing.min(MAX_WORKS) || self.placed >= supply {
            return false;
        }
        self.cells.push(pos);
        self.placed += 1;
        true
    }

    pub fn remove(&mut self, pos: [i32; 3]) -> bool {
        let n = self.cells.len();
        self.cells.retain(|c| *c != pos);
        n != self.cells.len()
    }

    /// The next block to crumble: the highest, the last placed among those.
    pub fn next_crumble(&self) -> Option<[i32; 3]> {
        self.cells.iter().enumerate().max_by_key(|(i, c)| (c[1], *i)).map(|(_, c)| *c)
    }

    /// Whether the supply of the siege of `day` is used up.
    pub fn out_of_dirt(&self, day: i64, supply: i32) -> bool {
        self.day == day && self.placed >= supply
    }

    /// The saved form, appended after the ledger in the `Threat` int array: count, placed, day (2 ints), then 3 ints per cell. An empty list
    /// writes nothing (and an absent tail reads as empty).
    pub fn encode_into(&self, o: &mut Vec<i32>) {
        if self.cells.is_empty() {
            return;
        }
        o.extend_from_slice(&[self.cells.len() as i32, self.placed, self.day as i32, (self.day >> 32) as i32]);
        for c in &self.cells {
            o.extend_from_slice(c);
        }
    }

    pub fn decode(a: &[i32]) -> Works {
        if a.len() < 4 {
            return Works::default();
        }
        let n = a[0].clamp(0, MAX_WORKS as i32) as usize;
        let cells: Vec<[i32; 3]> = a[4..].as_chunks::<3>().0.iter().take(n).map(|c| [c[0], c[1], c[2]]).collect();
        if cells.is_empty() {
            return Works::default();
        }
        Works { cells, placed: a[1].max(0), day: (a[2] as u32 as i64) | ((a[3] as i64) << 32), crumbled_at: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(count: i32) -> Assault {
        Assault { zombies: count - count / 6, skeletons: count / 6, entry: Entry::Open, live: 12, ..Default::default() }
    }

    fn walled(count: i32, entry: Entry) -> Assault {
        Assault { zombies: count - 2, skeletons: 2, entry, live: 12, ramp_blocks: 6, ..Default::default() }
    }

    fn guards(n: i32) -> Defences {
        Defences { guards: n, ..Default::default() }
    }

    #[test]
    fn the_plan_is_the_same_for_the_same_night_and_differs_between_nights() {
        let a = open(24);
        let mut seen = std::collections::HashSet::new();
        for day in 0..64 {
            let p = plan(7, 3, day, (day % 8) as u8, &a, &guards(4));
            assert_eq!(p, plan(7, 3, day, (day % 8) as u8, &a, &guards(4)));
            seen.insert((p.shape as u8, p.n_waves, p.waves, p.moment as u8, p.rout_pct));
            assert_eq!(p.waves.iter().map(|&w| w as i32).sum::<i32>(), 100);
            assert_eq!((0..p.n_groups as usize).map(|g| p.groups[g].share as i32).sum::<i32>(), 100);
            assert!((60..=80).contains(&p.rout_pct) && (900..=1500).contains(&p.wave_gap));
        }
        assert!(seen.len() >= 8, "sieges differ: {}", seen.len());
    }

    #[test]
    fn a_walled_village_is_never_surrounded_and_a_small_horde_comes_as_one() {
        let mut feints = 0;
        for day in 0..200 {
            for entry in [Entry::Gate, Entry::Ramp, Entry::Breach, Entry::WeakWall, Entry::Gap] {
                let p = plan(1, 9, day, 2, &walled(20, entry), &guards(4));
                assert!(matches!(p.shape, Shape::Column | Shape::Feint), "{p:?}");
                assert_eq!(p.groups[0].side16, 4, "the main force musters facing its entry");
                assert_ne!(p.moment, Moment::LateFlank);
                feints += (p.shape == Shape::Feint) as i32;
                if p.shape == Shape::Feint {
                    let turn = (p.groups[1].side16 as i32 - 4).rem_euclid(16);
                    assert!(p.groups[1].feint && ((3..=5).contains(&turn) || (11..=13).contains(&turn)));
                }
            }
            assert_eq!(plan(1, 9, day, 2, &walled(20, Entry::Hold), &guards(4)).shape, Shape::Column);
            let small = plan(1, 9, day, 2, &open(6), &guards(4));
            assert_eq!((small.shape, small.n_waves), (Shape::Column, 1));
            assert_ne!(plan(1, 9, day, 2, &open(10), &guards(4)).shape, Shape::Ring, "a ring needs a big horde");
        }
        assert!(feints > 200 && feints < 600, "{feints}");
    }

    #[test]
    fn the_waves_come_in_order_and_bring_everything() {
        for day in 0..40 {
            let p = plan(5, 1, day, 0, &open(30), &guards(4));
            let points = 37;
            let mut last = 0;
            for t in (0..6000).step_by(20) {
                let now = p.allowed_points(points, t, true, false, last);
                assert!(now >= last);
                last = now;
            }
            assert_eq!(last, points, "the last wave brings the rest");
            // the tell musters the first wave only
            assert_eq!(p.allowed_points(points, 0, false, true, 0), (points * p.waves[0] as i32 + 99) / 100);
            // an empty field calls the next wave early, one wave at a time
            let first = p.allowed_points(points, 0, true, false, 0);
            let early = p.allowed_points(points, 0, true, true, first);
            assert!(early > first && early <= points);
            assert_eq!(p.allowed_points(points, 0, true, true, first - 1), first, "not before this wave is all out");
            assert_eq!(p.wave_of(points, 0), 0);
            assert_eq!(p.wave_of(points, points - 1), p.n_waves as usize - 1);
        }
    }

    #[test]
    fn groups_fill_by_their_shares_and_the_works_stay_with_the_main_force() {
        let p = Plan { shape: Shape::Ring, n_groups: 3, groups: [Group { side16: 0, share: 40, feint: false }, Group { side16: 5, share: 30, feint: false }, Group { side16: 11, share: 30, feint: false }], n_waves: 1, waves: [100, 0, 0], ..Default::default() };
        let mut got = [0; 3];
        for _ in 0..20 {
            let g = p.group_for(Class::Line, 0, &got);
            got[g] += 1;
        }
        assert_eq!(got, [8, 6, 6]);
        assert_eq!(p.group_for(Class::Works, 0, &got), 0);
        assert_eq!(p.group_for(Class::Climber, 0, &got), 2);
        let feint = Plan { shape: Shape::Feint, n_groups: 2, groups: [Group { side16: 0, share: 75, feint: false }, Group { side16: 4, share: 25, feint: true }, Group::default()], n_waves: 2, waves: [60, 40, 0], ..Default::default() };
        assert_eq!(feint.group_for(Class::Ranged, 0, &[0, 0, 0]), 0, "no skeletons in the feint");
        assert_eq!(feint.group_for(Class::Witch, 1, &[0, 0, 0]), 0);
        let late = Plan { moment: Moment::LateFlank, n_groups: 2, groups: [Group { side16: 0, share: 100, feint: false }, Group { side16: 4, share: 0, feint: false }, Group::default()], n_waves: 2, waves: [60, 40, 0], ..Default::default() };
        assert_eq!(late.group_for(Class::Line, 0, &[3, 0, 0]), 0);
        assert_eq!(late.group_for(Class::Line, 1, &[3, 0, 0]), 1, "the last wave comes from the flank");
        assert_eq!(late.group_for(Class::Witch, 1, &[3, 0, 0]), 1);
    }

    #[test]
    fn a_spawn_is_never_in_a_players_face() {
        let p = [0.5, 64.0, 0.5];
        // yaw 0 looks south (+z)
        assert!(in_view(p, 0.0, [0, 64, 60]));
        assert!(!in_view(p, 0.0, [0, 64, -60]), "behind the player");
        assert!(in_view(p, 0.0, [0, 64, -20]), "but never this near, wherever he looks");
        assert!(!in_view(p, 0.0, [0, 64, 90]), "beyond the range mobs are drawn at");
        assert!(in_view(p, 90.0, [-60, 64, 0]), "yaw 90 looks west");
        assert!(!in_view(p, 90.0, [60, 64, 0]));
    }

    #[test]
    fn the_rout_and_the_slots() {
        let p = Plan { rout_pct: 70, ..Default::default() };
        assert!(!p.routed(13, 20) && p.routed(14, 20) && !p.routed(0, 0));
        assert_eq!(slot(Class::Line, 2), (0, 0));
        assert_eq!(slot(Class::Line, 5), (2, -4));
        assert!(slot(Class::Ranged, 0).0 >= 4 && slot(Class::Witch, 0).0 > slot(Class::Ranged, 4).0);
    }

    #[test]
    fn a_quarter_hunt_the_player_and_the_rest_raid() {
        for day in 0..30 {
            let pct = hunter_pct(1, false);
            let hunters = (0..40).filter(|&i| focus(2, 1, day, i, Class::Line, pct) == Focus::Hunter).count();
            assert_eq!(hunters, 10, "exactly a quarter of 40");
            // never a long run without one: the player is not ignored
            let first = (0..40).position(|i| focus(2, 1, day, i, Class::Line, pct) == Focus::Hunter).unwrap();
            assert!(first < 4);
        }
        assert_eq!((hunter_pct(1, false), hunter_pct(2, false), hunter_pct(9, false), hunter_pct(1, true), hunter_pct(9, true)), (25, 35, 45, 40, 60));
        assert_eq!(focus(2, 1, 1, 0, Class::Works, 100), Focus::Raider);
        assert_eq!(focus(2, 1, 1, 0, Class::Climber, 0), Focus::Hunter);
    }

    #[test]
    fn the_peel_is_capped_but_a_hit_mob_always_turns() {
        assert_eq!((peel_cap(20, 1), peel_cap(20, 2), peel_cap(20, 5), peel_cap(4, 1), peel_cap(1, 1)), (5, 10, 10, 2, 1));
        assert!(should_peel(Class::Line, false, false, true, 4, 5));
        assert!(!should_peel(Class::Line, false, false, true, 5, 5), "the rest keep to the objective");
        assert!(should_peel(Class::Line, true, true, false, 9, 5), "hit: always");
        assert!(!should_peel(Class::Line, true, false, true, 0, 5), "the crew at the gate works on");
        assert!(!should_peel(Class::Works, false, true, true, 0, 5), "rampers and sappers never");
        assert_eq!(straggler(Class::Works, true, None), Fate::Vanish);
        assert_eq!(straggler(Class::Works, true, Some(10.0)), Fate::WalkOff);
        assert_eq!(straggler(Class::Works, false, None), Fate::Ordinary, "a ramper is a zombie: it burns");
        assert_eq!(straggler(Class::Witch, false, None), Fate::Ordinary);
    }

    #[test]
    fn the_works_are_capped_supplied_and_saved() {
        let mut w = Works::default();
        assert!(w.place([0, 64, 0], 20, 3, 4) && w.place([1, 64, 0], 20, 3, 4) && w.place([0, 65, 0], 20, 3, 4));
        assert!(!w.place([2, 64, 0], 20, 3, 4), "the ramp's size");
        assert!(w.place([0, 64, 0], 20, 3, 4), "a cell already ours");
        assert_eq!(w.next_crumble(), Some([0, 65, 0]), "top down");
        // a player digs one away: it is placed again, until the dirt runs out
        assert!(w.remove([0, 65, 0]) && w.place([0, 65, 0], 20, 3, 4));
        assert!(w.remove([0, 65, 0]) && !w.place([0, 65, 0], 20, 3, 4) && w.out_of_dirt(20, 4));
        // an older siege's works block a new ramp until they are gone
        assert!(!w.place([9, 64, 9], 21, 3, 4));
        let mut o = Vec::new();
        w.encode_into(&mut o);
        assert_eq!(Works::decode(&o), w);
        assert_eq!(Works::decode(&[]), Works::default());
        assert_eq!(Works::decode(&[5, 1, 20]), Works::default(), "a short tail");
        w.remove([0, 64, 0]);
        w.remove([1, 64, 0]);
        assert!(w.is_empty() && w.place([9, 64, 9], 21, 3, 4) && w.placed == 1);
        let mut empty = Vec::new();
        Works::default().encode_into(&mut empty);
        assert!(empty.is_empty());
        assert!(ours(3) && ours(2) && !ours(0) && !ours(4));
    }
}
