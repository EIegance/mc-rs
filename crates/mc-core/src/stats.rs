//! `net.minecraft.stat`: the statistics and achievements (`Stats`, `Stat`, `Achievements`, `AchievementStat`, `PlayerStats` and
//! its file format). The server sends every non-local statistic as packet 200; the client keeps them (`PlayerStats`), its own
//! local ones (distances, jumps, minutes played, `openInventory`) come from its player. The tables here are the ones the A1 slice
//! verified against the original server (`oracle_statcraft`: `Stats.ALL` and the four per-id arrays after `mergeBlockStats`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// `Stats.mergeBlockStats(stats)`'s pairs, in order.
pub const MERGES: [(usize, usize); 12] = [(9, 8), (11, 11), (91, 86), (62, 61), (74, 73), (94, 93), (76, 75), (40, 39), (43, 44), (125, 126), (2, 3), (60, 3)];

/// The blocks that `disableStats()` (in `Block`'s table or their constructors: crops).
const NO_STATS: [i32; 23] = [7, 8, 9, 10, 11, 26, 51, 52, 55, 59, 63, 64, 68, 71, 83, 92, 93, 94, 96, 141, 142, 149, 150];

/// The id bases of the per-id statistics.
pub const BLOCKS_MINED_BASE: i32 = 16777216;
pub const ITEMS_CRAFTED_BASE: i32 = 16842752;
pub const ITEMS_USED_BASE: i32 = 16908288;
pub const ITEMS_BROKEN_BASE: i32 = 16973824;
/// `AchievementStat`: `5242880 + id`.
pub const ACHIEVEMENT_BASE: i32 = 5242880;

// ---- the general statistics (`DistanceStat`s, registered in `GENERAL` in this order)

pub const GAMES_STARTED: i32 = 1000;
pub const WORLDS_CREATED: i32 = 1001;
pub const WORLDS_LOADED: i32 = 1002;
pub const MULTIPLAYER_GAMES_JOINED: i32 = 1003;
pub const GAMES_LEFT: i32 = 1004;
pub const MINUTES_PLAYED: i32 = 1100;
pub const CM_WALKED: i32 = 2000;
pub const CM_SWUM: i32 = 2001;
pub const CM_FALLEN: i32 = 2002;
pub const CM_CLIMB: i32 = 2003;
pub const CM_FLOWN: i32 = 2004;
pub const CM_DIVEN: i32 = 2005;
pub const CM_MINECART: i32 = 2006;
pub const CM_SAILED: i32 = 2007;
pub const CM_PIG: i32 = 2008;
pub const JUMPS: i32 = 2010;
pub const DROPS: i32 = 2011;
pub const DAMAGE_DEALT: i32 = 2020;
pub const DAMAGE_TAKEN: i32 = 2021;
pub const DEATHS: i32 = 2022;
pub const MOBS_KILLED: i32 = 2023;
pub const PLAYERS_KILLED: i32 = 2024;
pub const FISH_CAUGHT: i32 = 2025;

/// How a statistic prints its value (`Stat.NUMBER_FORMATTER` ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formatter {
    Number,
    Time,
    Distance,
    DivideByTen,
}

/// A `DistanceStat`: (id, language key, formatter). All of them are local except the last six (damage ... fish caught).
pub struct General {
    pub id: i32,
    pub key: &'static str,
    pub formatter: Formatter,
    pub local: bool,
}

const fn g(id: i32, key: &'static str, formatter: Formatter, local: bool) -> General {
    General { id, key, formatter, local }
}

/// `Stats.GENERAL`.
pub const GENERAL: [General; 23] = [
    g(GAMES_STARTED, "stat.startGame", Formatter::Number, true),
    g(WORLDS_CREATED, "stat.createWorld", Formatter::Number, true),
    g(WORLDS_LOADED, "stat.loadWorld", Formatter::Number, true),
    g(MULTIPLAYER_GAMES_JOINED, "stat.joinMultiplayer", Formatter::Number, true),
    g(GAMES_LEFT, "stat.leaveGame", Formatter::Number, true),
    g(MINUTES_PLAYED, "stat.playOneMinute", Formatter::Time, true),
    g(CM_WALKED, "stat.walkOneCm", Formatter::Distance, true),
    g(CM_SWUM, "stat.swimOneCm", Formatter::Distance, true),
    g(CM_FALLEN, "stat.fallOneCm", Formatter::Distance, true),
    g(CM_CLIMB, "stat.climbOneCm", Formatter::Distance, true),
    g(CM_FLOWN, "stat.flyOneCm", Formatter::Distance, true),
    g(CM_DIVEN, "stat.diveOneCm", Formatter::Distance, true),
    g(CM_MINECART, "stat.minecartOneCm", Formatter::Distance, true),
    g(CM_SAILED, "stat.boatOneCm", Formatter::Distance, true),
    g(CM_PIG, "stat.pigOneCm", Formatter::Distance, true),
    g(JUMPS, "stat.jump", Formatter::Number, true),
    g(DROPS, "stat.drop", Formatter::Number, true),
    g(DAMAGE_DEALT, "stat.damageDealt", Formatter::DivideByTen, false),
    g(DAMAGE_TAKEN, "stat.damageTaken", Formatter::DivideByTen, false),
    g(DEATHS, "stat.deaths", Formatter::Number, false),
    g(MOBS_KILLED, "stat.mobKills", Formatter::Number, false),
    g(PLAYERS_KILLED, "stat.playerKills", Formatter::Number, false),
    g(FISH_CAUGHT, "stat.fishCaught", Formatter::Number, false),
];

// ---- the achievements

/// An `AchievementStat`. `parent` is an index into [`ACHIEVEMENTS`].
pub struct Achievement {
    pub index: usize,
    pub name: &'static str,
    pub column: i32,
    pub row: i32,
    pub icon: i32,
    pub parent: Option<usize>,
    pub challenge: bool,
    pub local: bool,
}

const fn a(index: usize, name: &'static str, column: i32, row: i32, icon: i32, parent: Option<usize>, challenge: bool) -> Achievement {
    Achievement { index, name, column, row, icon, parent, challenge, local: index == 0 }
}

/// `Achievements.ALL` (the id of achievement `n` is `5242880 + n`).
pub const ACHIEVEMENTS: [Achievement; 27] = [
    a(0, "openInventory", 0, 0, 340, None, false),
    a(1, "mineWood", 2, 1, 17, Some(0), false),
    a(2, "buildWorkBench", 4, -1, 58, Some(1), false),
    a(3, "buildPickaxe", 4, 2, 270, Some(2), false),
    a(4, "buildFurnace", 3, 4, 61, Some(3), false),
    a(5, "acquireIron", 1, 4, 265, Some(4), false),
    a(6, "buildHoe", 2, -3, 290, Some(2), false),
    a(7, "makeBread", -1, -3, 297, Some(6), false),
    a(8, "bakeCake", 0, -5, 354, Some(6), false),
    a(9, "buildBetterPickaxe", 6, 2, 274, Some(3), false),
    a(10, "cookFish", 2, 6, 350, Some(4), false),
    a(11, "onARail", 2, 3, 66, Some(5), true),
    a(12, "buildSword", 6, -1, 268, Some(2), false),
    a(13, "killEnemy", 8, -1, 352, Some(12), false),
    a(14, "killCow", 7, -3, 334, Some(12), false),
    a(15, "flyPig", 8, -4, 329, Some(14), true),
    a(16, "snipeSkeleton", 7, 0, 261, Some(13), true),
    a(17, "diamonds", -1, 5, 264, Some(5), false),
    a(18, "portal", -1, 7, 49, Some(17), false),
    a(19, "ghast", -4, 8, 370, Some(18), true),
    a(20, "blazeRod", 0, 9, 369, Some(18), false),
    a(21, "potion", 2, 8, 373, Some(20), false),
    a(22, "theEnd", 3, 10, 381, Some(20), true),
    a(23, "theEnd2", 4, 13, 122, Some(22), true),
    a(24, "enchantments", -4, 4, 116, Some(17), false),
    a(25, "overkill", -4, 1, 276, Some(24), true),
    a(26, "bookcase", -3, 6, 47, Some(24), false),
];

/// `Achievements.minColumn / minRow / maxColumn / maxRow` (they start at 0 and grow with each achievement).
pub fn achievement_bounds() -> (i32, i32, i32, i32) {
    let mut b = (0, 0, 0, 0);
    for a in &ACHIEVEMENTS {
        b.0 = b.0.min(a.column);
        b.1 = b.1.min(a.row);
        b.2 = b.2.max(a.column);
        b.3 = b.3.max(a.row);
    }
    b
}

impl Achievement {
    /// The statistic id (`5242880 + id`).
    pub fn id(&self) -> i32 {
        ACHIEVEMENT_BASE + self.index as i32
    }

    /// The language key of the name (`achievement.<name>`; the description's is that plus `.desc`).
    pub fn key(&self) -> String {
        format!("achievement.{}", self.name)
    }

    pub fn description_key(&self) -> String {
        format!("achievement.{}.desc", self.name)
    }
}

/// The achievement a statistic id belongs to.
pub fn achievement_of(stat: i32) -> Option<&'static Achievement> {
    let i = stat.checked_sub(ACHIEVEMENT_BASE)?;
    usize::try_from(i).ok().and_then(|i| ACHIEVEMENTS.get(i))
}

// ---- the per-id tables (`Stats.BLOCKS_MINED`, `ITEMS_CRAFTED`, `ITEMS_USED`, `ITEMS_BROKEN`)

fn apply_merges<T: Copy>(t: &mut [Option<T>], mut removed: impl FnMut(T)) {
    for (a, b) in MERGES {
        // mergeBlockStats(stats, a, b)
        if t[a].is_some() && t[b].is_none() {
            t[b] = t[a];
        } else {
            if let Some(old) = t[a] {
                removed(old);
            }
            t[a] = t[b];
        }
    }
}

/// `Stats.BLOCKS_MINED[id].id` (none: the block has no stat), and `Stats.MINED`: the block ids of the entries that are left in the list.
fn mined_tables() -> &'static ([Option<i32>; 256], Vec<i32>) {
    static TABLE: OnceLock<([Option<i32>; 256], Vec<i32>)> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [None; 256];
        let mut list = Vec::new();
        for (i, e) in t.iter_mut().enumerate() {
            let b = i as i32;
            if crate::block::by_id(b).is_some() && !NO_STATS.contains(&b) {
                *e = Some(BLOCKS_MINED_BASE + b);
                list.push(BLOCKS_MINED_BASE + b);
            }
        }
        apply_merges(&mut t, |old| list.retain(|s| *s != old));
        (t, list.into_iter().map(|s| s - BLOCKS_MINED_BASE).collect())
    })
}

/// `Stats.BLOCKS_MINED[id].id` (none: the block has no stat).
pub fn mined_stat(id: i32) -> Option<i32> {
    usize::try_from(id).ok().and_then(|i| mined_tables().0.get(i).copied().flatten())
}

/// `Stats.MINED`: the block ids (`ItemStat.getItem()`) of the statistics in the list, in registration order.
pub fn mined_list() -> &'static [i32] {
    &mined_tables().1
}

/// `Stats.ITEMS_USED[id].id`: every registered item has one, then `mergeBlockStats` (none: no stat).
pub fn used_stat(id: i32) -> Option<i32> {
    static TABLE: OnceLock<Vec<Option<i32>>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t: Vec<Option<i32>> = (0..32000).map(|i| crate::item::by_id(i).map(|_| ITEMS_USED_BASE + i)).collect();
        apply_merges(&mut t, |_| {});
        t
    });
    usize::try_from(id).ok().and_then(|i| t.get(i).copied().flatten())
}

/// `Stats.USED`: the item ids (256 and up: the items that are not blocks) of the used statistics, in registration order.
pub fn used_list() -> &'static [i32] {
    static LIST: OnceLock<Vec<i32>> = OnceLock::new();
    LIST.get_or_init(|| (256..32000).filter(|i| crate::item::by_id(*i).is_some()).collect())
}

/// `Stats.ITEMS_BROKEN[id].id`: the damageable items (16973824 + id), after `mergeBlockStats`.
pub fn broken_stat(id: i32) -> Option<i32> {
    crate::item::by_id(id).filter(|p| p.max_damage > 0 && !p.has_custom_data).map(|_| ITEMS_BROKEN_BASE + id)
}

/// `Stats.ITEMS_CRAFTED[id].id`: the items that are a recipe's or a smelting result (16842752 + id), after `mergeBlockStats`
/// (none for the rest).
pub fn crafted_stat(id: i32) -> Option<i32> {
    static TABLE: OnceLock<Vec<Option<i32>>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t: Vec<Option<i32>> = vec![None; 32000];
        let results = crate::recipe_table::RECIPES.iter().filter(|r| r.result.1 > 0).map(|r| r.result.0);
        let smelted = (0..4096).filter_map(|i| crate::world::World::smelting_result_of(i).map(|s| s.id));
        for id in results.chain(smelted) {
            if crate::item::by_id(id).is_some() {
                t[id as usize] = Some(ITEMS_CRAFTED_BASE + id);
            }
        }
        apply_merges(&mut t, |_| {});
        t
    });
    usize::try_from(id).ok().and_then(|i| t.get(i).copied().flatten())
}

/// The ids of the statistics that were created before `mergeBlockStats` merged some away (`Stats.BY_ID` keeps them all): what
/// `Stats.byKey(id)` finds.
fn created(id: i32) -> bool {
    let item_of = |base: i32| id.checked_sub(base).filter(|i| (0..32000).contains(i));
    if let Some(b) = id.checked_sub(BLOCKS_MINED_BASE).filter(|b| (0..256).contains(b)) {
        return crate::block::by_id(b).is_some() && !NO_STATS.contains(&b);
    }
    if let Some(i) = item_of(ITEMS_CRAFTED_BASE) {
        // (the crafted statistics exist for the results of recipes and smeltings: before the merge they are all in the table)
        return crafted_created(i);
    }
    if let Some(i) = item_of(ITEMS_USED_BASE) {
        return crate::item::by_id(i).is_some();
    }
    if let Some(i) = item_of(ITEMS_BROKEN_BASE) {
        return crate::item::by_id(i).is_some_and(|p| p.max_damage > 0 && !p.has_custom_data);
    }
    false
}

fn crafted_created(item: i32) -> bool {
    static SET: OnceLock<HashSet<i32>> = OnceLock::new();
    SET.get_or_init(|| {
        let results = crate::recipe_table::RECIPES.iter().filter(|r| r.result.1 > 0).map(|r| r.result.0);
        let smelted = (0..4096).filter_map(|i| crate::world::World::smelting_result_of(i).map(|s| s.id));
        results.chain(smelted).filter(|id| crate::item::by_id(*id).is_some()).collect()
    })
    .contains(&item)
}

/// `new UnknownStat(id).register()` (`PlayerStats.deserialize`): a statistic id the tables do not have, kept by the process from then on.
fn unknown_ids() -> &'static Mutex<HashSet<i32>> {
    static SET: OnceLock<Mutex<HashSet<i32>>> = OnceLock::new();
    SET.get_or_init(Default::default)
}

/// `Stats.byKey(id) != null`.
pub fn is_known(id: i32) -> bool {
    GENERAL.iter().any(|g| g.id == id) || achievement_of(id).is_some() || created(id) || unknown_ids().lock().unwrap().contains(&id)
}

/// `Stat.local` of a known statistic (an unknown one is not).
pub fn is_local(id: i32) -> bool {
    GENERAL.iter().find(|g| g.id == id).map(|g| g.local).or_else(|| achievement_of(id).map(|a| a.local)).unwrap_or(false)
}

/// `Stat.isAchievement()`.
pub fn is_achievement(id: i32) -> bool {
    achievement_of(id).is_some()
}

// ---- the formatters

/// `new DecimalFormat("########0.00").format(value)` (HALF_EVEN; `format!` rounds by the exact binary value, which only differs on an
/// exact tie: multiples of 0.125).
pub fn decimal_format(value: f64) -> String {
    let eighths = value * 8.0;
    if eighths.fract() == 0.0 && eighths.abs() < 1.0e12 && (eighths as i64) % 2 != 0 {
        // x.125 -> x.12, x.375 -> x.38, x.625 -> x.62, x.875 -> x.88
        let n = eighths as i64;
        let hundredths = n.abs() * 100 / 8; // 12, 37, 62, 87 (truncated)
        let up = if hundredths % 2 == 0 { 0 } else { 1 };
        let h = hundredths + up;
        let s = format!("{}.{:02}", h / 100, h % 100);
        return if value < 0.0 { format!("-{s}") } else { s };
    }
    // (a negative value that rounds to zero prints "-0.00" in Java as well)
    format!("{value:.2}")
}

/// `Double.toString` for the values the time formatter prints (between 0.05 and 30: plain notation).
fn java_double(value: f64) -> String {
    let s = format!("{value}");
    if s.contains('.') {
        s
    } else {
        format!("{s}.0")
    }
}

/// `NumberFormat.getIntegerInstance(Locale.US).format(value)`: thousands separated by commas.
pub fn number_format(value: i32) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 {
        format!("-{out}")
    } else {
        out
    }
}

impl Formatter {
    /// `StatFormatter.format(value)`.
    pub fn format(self, value: i32) -> String {
        match self {
            Formatter::Number => number_format(value),
            Formatter::Time => {
                let seconds = value as f64 / 20.0;
                let minutes = seconds / 60.0;
                let hours = minutes / 60.0;
                let days = hours / 24.0;
                let years = days / 365.0;
                if years > 0.5 {
                    format!("{} y", decimal_format(years))
                } else if days > 0.5 {
                    format!("{} d", decimal_format(days))
                } else if hours > 0.5 {
                    format!("{} h", decimal_format(hours))
                } else if minutes > 0.5 {
                    format!("{} m", decimal_format(minutes))
                } else {
                    format!("{} s", java_double(seconds))
                }
            }
            Formatter::Distance => {
                let meters = value as f64 / 100.0;
                let km = meters / 1000.0;
                if km > 0.5 {
                    format!("{} km", decimal_format(km))
                } else if meters > 0.5 {
                    format!("{} m", decimal_format(meters))
                } else {
                    format!("{value} cm")
                }
            }
            Formatter::DivideByTen => decimal_format(value as f64 * 0.1),
        }
    }
}

// ---- MD5 (`MD5MessageDigest`)

/// MD5 of the bytes (RFC 1321).
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16,
        23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| (mc_jvm::strict_trig::sin(i as f64 + 1.0).abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = (0..16).map(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (mut f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// `new MD5MessageDigest(salt).digest(s)`: the MD5 of `salt + s` as `new BigInteger(1, digest).toString(16)` (lower case, no leading zeros).
pub fn md5_digest(salt: &str, s: &str) -> String {
    let d = md5(format!("{salt}{s}").as_bytes());
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    let t = hex.trim_start_matches('0');
    if t.is_empty() {
        "0".to_string()
    } else {
        t.to_string()
    }
}

// ---- the uuid map (`/achievement/map.txt`) and the file format (`PlayerStats.serialize / deserialize`)

/// `AchievementMap`: the statistic id -> uuid text of `achievement/map.txt` (the checksum uses it).
#[derive(Clone, Debug, Default)]
pub struct UuidMap(HashMap<i32, String>);

impl UuidMap {
    /// `new AchievementMap()` over the file's text: lines `id,uuid`; the first line that cannot be read ends the map (the original
    /// catches the exception outside its loop).
    pub fn parse(text: &str) -> Self {
        let mut m = HashMap::new();
        for line in text.lines() {
            let mut parts = line.split(',');
            let (Some(id), Some(uuid)) = (parts.next(), parts.next()) else { break };
            let Ok(id) = id.trim().parse::<i32>() else { break };
            m.insert(id, uuid.to_string());
        }
        UuidMap(m)
    }

    /// `AchievementMap.getUuid(id)`.
    pub fn get(&self, id: i32) -> Option<&str> {
        self.0.get(&id).map(|s| s.as_str())
    }

    fn text(&self, id: i32) -> &str {
        self.get(id).unwrap_or("null")
    }
}

/// `PlayerStats.serialize(playerName, sessionId, stats)`. The original iterates a `HashMap<Stat, Integer>` of objects without a hash
/// code, so its order is arbitrary; here it is by id.
pub fn serialize(player_name: Option<&str>, session_id: &str, stats: &HashMap<i32, i32>, uuids: &UuidMap) -> String {
    let mut ids: Vec<i32> = stats.keys().copied().collect();
    ids.sort_unstable();
    let mut out = String::from("{\r\n");
    let mut sums = String::new();
    if let Some(name) = player_name {
        out.push_str("  \"user\":{\r\n");
        out.push_str(&format!("    \"name\":\"{name}\",\r\n"));
        out.push_str(&format!("    \"sessionid\":\"{session_id}\"\r\n"));
        out.push_str("  },\r\n");
    }
    out.push_str("  \"stats-change\":[");
    let mut first = true;
    for id in &ids {
        if first {
            first = false;
        } else {
            out.push_str("},");
        }
        out.push_str(&format!("\r\n    {{\"{}\":{}", id, stats[id]));
        sums.push_str(&format!("{},{},", uuids.text(*id), stats[id]));
    }
    if !first {
        out.push('}');
    }
    out.push_str("\r\n  ],\r\n");
    out.push_str(&format!("  \"checksum\":\"{}\"\r\n", md5_digest(session_id, &sums)));
    out.push('}');
    out
}

/// What `PlayerStats.deserialize` found.
#[derive(Debug, PartialEq)]
pub enum Deserialized {
    /// The statistics of the file (the unknown ones are left out, but registered).
    Stats(HashMap<i32, i32>),
    /// `null`: the checksum differs, or something else was wrong with the file (an exception the caller catches).
    Null,
}

/// `PlayerStats.deserialize(data)`: `data` is the file's lines joined without line breaks.
pub fn deserialize(data: &str, uuids: &UuidMap) -> Deserialized {
    let mut p = Json { s: data.as_bytes(), i: 0 };
    let root = match p.parse_root() {
        Ok(v) => v,
        // InvalidSyntaxException: printStackTrace, then the (empty) map
        Err(JsonError::Syntax) => return Deserialized::Stats(HashMap::new()),
    };
    let JsonNode::Object(fields) = &root else { return Deserialized::Null };
    let Some(JsonNode::Array(changes)) = fields.iter().find(|(k, _)| k == "stats-change").map(|(_, v)| v) else { return Deserialized::Null };
    let mut out = HashMap::new();
    let mut sums = String::new();
    for node in changes {
        let JsonNode::Object(entry) = node else { return Deserialized::Null };
        let Some((key, value)) = entry.first() else { return Deserialized::Null };
        let Ok(id) = key.parse::<i32>() else { return Deserialized::Null };
        let text = match value {
            JsonNode::Number(t) | JsonNode::String(t) => t,
            _ => return Deserialized::Null,
        };
        let Ok(amount) = text.parse::<i32>() else { return Deserialized::Null };
        let known = is_known(id);
        if !known {
            unknown_ids().lock().unwrap().insert(id);
        }
        sums.push_str(&format!("{},{},", uuids.text(id), amount));
        if known {
            out.insert(id, amount);
        }
    }
    let Some(JsonNode::String(checksum)) = fields.iter().find(|(k, _)| k == "checksum").map(|(_, v)| v) else { return Deserialized::Null };
    if md5_digest("local", &sums) != *checksum {
        eprintln!("CHECKSUM MISMATCH");
        return Deserialized::Null;
    }
    Deserialized::Stats(out)
}

enum JsonError {
    /// `InvalidSyntaxException`.
    Syntax,
}

enum JsonNode {
    Object(Vec<(String, JsonNode)>),
    Array(Vec<JsonNode>),
    String(String),
    Number(String),
    Other,
}

/// A strict JSON reader for what `JdomParser` reads here (objects keep their order).
struct Json<'a> {
    s: &'a [u8],
    i: usize,
}

impl Json<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn parse_root(&mut self) -> Result<JsonNode, JsonError> {
        self.ws();
        let v = self.value()?;
        self.ws();
        if self.i != self.s.len() {
            return Err(JsonError::Syntax);
        }
        Ok(v)
    }

    fn value(&mut self) -> Result<JsonNode, JsonError> {
        self.ws();
        match self.s.get(self.i).copied() {
            Some(b'{') => {
                self.i += 1;
                let mut fields = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(JsonNode::Object(fields));
                }
                loop {
                    self.ws();
                    let JsonNode::String(k) = self.string()? else { return Err(JsonError::Syntax) };
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return Err(JsonError::Syntax);
                    }
                    self.i += 1;
                    let v = self.value()?;
                    fields.push((k, v));
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(JsonNode::Object(fields));
                        }
                        _ => return Err(JsonError::Syntax),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(JsonNode::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(JsonNode::Array(items));
                        }
                        _ => return Err(JsonError::Syntax),
                    }
                }
            }
            Some(b'"') => self.string(),
            Some(b'-' | b'0'..=b'9') => {
                let start = self.i;
                self.i += 1;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                Ok(JsonNode::Number(String::from_utf8_lossy(&self.s[start..self.i]).into_owned()))
            }
            Some(_) => {
                for word in ["true", "false", "null"] {
                    if self.s[self.i..].starts_with(word.as_bytes()) {
                        self.i += word.len();
                        return Ok(JsonNode::Other);
                    }
                }
                Err(JsonError::Syntax)
            }
            None => Err(JsonError::Syntax),
        }
    }

    fn string(&mut self) -> Result<JsonNode, JsonError> {
        if self.s.get(self.i) != Some(&b'"') {
            return Err(JsonError::Syntax);
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            match self.s.get(self.i).copied() {
                None => return Err(JsonError::Syntax),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(JsonNode::String(String::from_utf8_lossy(&out).into_owned()));
                }
                Some(b'\\') => {
                    let c = self.s.get(self.i + 1).copied().ok_or(JsonError::Syntax)?;
                    self.i += 2;
                    match c {
                        b'"' | b'\\' | b'/' => out.push(c),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self.s.get(self.i..self.i + 4).ok_or(JsonError::Syntax)?;
                            let code = u32::from_str_radix(std::str::from_utf8(hex).map_err(|_| JsonError::Syntax)?, 16).map_err(|_| JsonError::Syntax)?;
                            self.i += 4;
                            let ch = char::from_u32(code).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(JsonError::Syntax),
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }
}

// ---- `PlayerStats`

/// `PlayerStats`: the statistics of one record (`stats`), and what is not yet written (`unsentStats`).
#[derive(Clone, Debug, Default)]
pub struct PlayerStats {
    stats: HashMap<i32, i32>,
    unsent: HashMap<i32, i32>,
    /// `dirty`: set by an increment, never cleared (the syncer writes the file every 100 ticks from then on).
    pub dirty: bool,
}

impl PlayerStats {
    pub fn new() -> Self {
        Self::default()
    }

    fn do_increment(values: &mut HashMap<i32, i32>, stat: i32, amount: i32) {
        let old = values.get(&stat).copied().unwrap_or(0);
        values.insert(stat, old.wrapping_add(amount));
    }

    /// `increment(stat, amount)`.
    pub fn increment(&mut self, stat: i32, amount: i32) {
        Self::do_increment(&mut self.unsent, stat, amount);
        Self::do_increment(&mut self.stats, stat, amount);
        self.dirty = true;
    }

    /// `getUnsent()`.
    pub fn unsent(&self) -> HashMap<i32, i32> {
        self.unsent.clone()
    }

    /// `increment(Map)` (the unsent file at startup; `null` does nothing).
    pub fn increment_map(&mut self, amounts: Option<&HashMap<i32, i32>>) {
        if let Some(amounts) = amounts {
            self.dirty = true;
            for (stat, amount) in amounts {
                Self::do_increment(&mut self.unsent, *stat, *amount);
                Self::do_increment(&mut self.stats, *stat, *amount);
            }
        }
    }

    /// `tick(Map)` (the saved statistics arrived: they plus what is unsent).
    pub fn tick_stats(&mut self, stats: Option<&HashMap<i32, i32>>) {
        if let Some(stats) = stats {
            for (stat, value) in stats {
                let unsent = self.unsent.get(stat).copied().unwrap_or(0);
                self.stats.insert(*stat, value.wrapping_add(unsent));
            }
        }
    }

    /// `tickUnsent(Map)`.
    pub fn tick_unsent(&mut self, stats: Option<&HashMap<i32, i32>>) {
        if let Some(stats) = stats {
            self.dirty = true;
            for (stat, value) in stats {
                Self::do_increment(&mut self.unsent, *stat, *value);
            }
        }
    }

    /// `hasAchievement(achievement)`: any increment (even by 0) marks it.
    pub fn has_achievement(&self, stat: i32) -> bool {
        self.stats.contains_key(&stat)
    }

    /// `hasParentAchievement(achievement)`.
    pub fn has_parent_achievement(&self, achievement: &Achievement) -> bool {
        achievement.parent.is_none_or(|p| self.has_achievement(ACHIEVEMENTS[p].id()))
    }

    /// `get(stat)`.
    pub fn get(&self, stat: i32) -> i32 {
        self.stats.get(&stat).copied().unwrap_or(0)
    }

    /// Every statistic with a value (the aggregate view sums these).
    pub fn all(&self) -> &HashMap<i32, i32> {
        &self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_the_rfc_vectors() {
        let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(md5(b"message digest")), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(hex(md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn the_digest_drops_leading_zeros_like_a_big_integer() {
        // MD5 of "a" is 0cc175b9c0f1b6a831c399e269772661: BigInteger.toString(16) has no leading 0
        assert_eq!(md5_digest("", "a"), "cc175b9c0f1b6a831c399e269772661");
        assert_eq!(md5_digest("l", "ocal"), md5_digest("local", ""));
    }

    #[test]
    fn the_achievement_table_is_the_original() {
        assert_eq!(ACHIEVEMENTS.len(), 27);
        assert_eq!(achievement_bounds(), (-4, -5, 8, 13));
        for (i, a) in ACHIEVEMENTS.iter().enumerate() {
            assert_eq!(a.index, i);
            assert!(a.parent.is_none_or(|p| p < i), "{} has a parent that comes later", a.name);
        }
        let challenges: Vec<&str> = ACHIEVEMENTS.iter().filter(|a| a.challenge).map(|a| a.name).collect();
        assert_eq!(challenges, ["onARail", "flyPig", "snipeSkeleton", "ghast", "theEnd", "theEnd2", "overkill"]);
        assert_eq!(ACHIEVEMENTS.iter().filter(|a| a.local).count(), 1);
        assert!(is_local(ACHIEVEMENT_BASE) && !is_local(ACHIEVEMENT_BASE + 1));
        // every icon is a registered block or item
        for a in &ACHIEVEMENTS {
            assert!(crate::item::by_id(a.icon).is_some(), "{}: icon {}", a.name, a.icon);
        }
    }

    #[test]
    fn the_formatters_print_like_the_original() {
        assert_eq!(number_format(0), "0");
        assert_eq!(number_format(1234567), "1,234,567");
        assert_eq!(number_format(-1000), "-1,000");
        assert_eq!(Formatter::Distance.format(40), "40 cm");
        assert_eq!(Formatter::Distance.format(150), "1.50 m");
        assert_eq!(Formatter::Distance.format(60000), "0.60 km");
        assert_eq!(Formatter::Distance.format(50), "50 cm");
        assert_eq!(Formatter::DivideByTen.format(35), "3.50");
        assert_eq!(Formatter::DivideByTen.format(3), "0.30");
        assert_eq!(Formatter::Time.format(100), "5.0 s");
        assert_eq!(Formatter::Time.format(1), "0.05 s");
        assert_eq!(Formatter::Time.format(599), "29.95 s");
        assert_eq!(Formatter::Time.format(1200), "1.00 m");
        // the thresholds are "more than" half: 30 s is seconds, 30.05 s minutes; 0.5 m / 0.5 km likewise
        assert_eq!(Formatter::Time.format(600), "30.0 s");
        assert_eq!(Formatter::Time.format(601), "0.50 m");
        assert_eq!(Formatter::Distance.format(51), "0.51 m");
        assert_eq!(Formatter::Distance.format(50000), "500.00 m");
        assert_eq!(Formatter::Distance.format(50001), "0.50 km");
        assert_eq!(Formatter::Time.format(72000), "1.00 h");
        assert_eq!(Formatter::Time.format(1_728_000), "1.00 d");
        assert_eq!(decimal_format(0.125), "0.12");
        assert_eq!(decimal_format(0.375), "0.38");
        assert_eq!(decimal_format(2.5), "2.50");
    }

    #[test]
    fn the_tables_agree_with_the_server_ports() {
        // mined: a few facts of the original table (stone, grass merged into dirt, lava has none)
        assert_eq!(mined_stat(1), Some(BLOCKS_MINED_BASE + 1));
        assert_eq!(mined_stat(2), mined_stat(3));
        assert_eq!(mined_stat(11), None);
        assert!(!mined_list().contains(&2) && mined_list().contains(&3));
        assert_eq!(used_stat(276), Some(ITEMS_USED_BASE + 276));
        assert_eq!(broken_stat(276), Some(ITEMS_BROKEN_BASE + 276));
        assert_eq!(broken_stat(1), None);
        assert!(crafted_stat(58).is_some());
        assert_eq!(used_list()[0], 256);
        assert!(is_known(mined_stat(1).unwrap()) && is_known(ITEMS_USED_BASE + 276) && !is_known(7));
        // a merged-away statistic is still known (BY_ID keeps it)
        assert!(is_known(BLOCKS_MINED_BASE + 2));
        assert!(!is_known(BLOCKS_MINED_BASE + 7));
    }

    fn uuids() -> UuidMap {
        UuidMap::parse("1000,43ddd8b48469d9a8c011718aa846facb\r\n2000,c9ee0d494e0524c86a577cf684f5816d\r\n5242880,0123abcd\r\n")
    }

    #[test]
    fn a_file_round_trips_with_its_checksum() {
        let mut stats = HashMap::new();
        stats.insert(2000, 150);
        stats.insert(1000, 3);
        stats.insert(ACHIEVEMENT_BASE, 1);
        let text = serialize(Some("Steve"), "local", &stats, &uuids());
        assert!(text.starts_with("{\r\n  \"user\":{\r\n    \"name\":\"Steve\",\r\n    \"sessionid\":\"local\"\r\n  },\r\n  \"stats-change\":[\r\n    {\"1000\":3},\r\n    {\"2000\":150},\r\n    {\"5242880\":1}\r\n  ],\r\n  \"checksum\":\""), "{text}");
        assert!(text.ends_with("\"\r\n}"));
        let one_line = text.replace("\r\n", "");
        assert_eq!(deserialize(&one_line, &uuids()), Deserialized::Stats(stats.clone()));
        // the checksum is MD5("local" + "uuid,value," ...)
        let want = md5_digest("local", "43ddd8b48469d9a8c011718aa846facb,3,c9ee0d494e0524c86a577cf684f5816d,150,0123abcd,1,");
        assert!(text.contains(&format!("\"checksum\":\"{want}\"")), "{text}");
        // a changed value fails the checksum
        let bad = one_line.replace("\"1000\":3", "\"1000\":4");
        assert_eq!(deserialize(&bad, &uuids()), Deserialized::Null);
    }

    #[test]
    fn an_empty_record_and_a_broken_file() {
        let empty = serialize(Some("A"), "local", &HashMap::new(), &uuids());
        assert!(empty.contains("\"stats-change\":[\r\n  ],"), "{empty}");
        assert_eq!(deserialize(&empty.replace("\r\n", ""), &uuids()), Deserialized::Stats(HashMap::new()));
        // a syntax error: the (empty) map; another kind of fault: null
        assert_eq!(deserialize("{\"stats-change\":[", &uuids()), Deserialized::Stats(HashMap::new()));
        assert_eq!(deserialize("{\"checksum\":\"x\"}", &uuids()), Deserialized::Null);
    }

    #[test]
    fn an_unknown_statistic_is_registered_and_left_out() {
        let u = UuidMap::parse("");
        // id 31337 is not a statistic: its uuid is "null" in the checksum
        let sums = "null,5,";
        let text = format!("{{\"stats-change\":[{{\"31337\":5}}],\"checksum\":\"{}\"}}", md5_digest("local", sums));
        assert!(!is_known(31337));
        assert_eq!(deserialize(&text, &u), Deserialized::Stats(HashMap::new()));
        assert!(is_known(31337), "UnknownStat.register()");
        assert!(!is_local(31337));
    }

    #[test]
    fn player_stats_follow_the_original_sums() {
        let mut p = PlayerStats::new();
        assert!(!p.has_achievement(ACHIEVEMENT_BASE));
        p.increment(ACHIEVEMENT_BASE, 0);
        assert!(p.has_achievement(ACHIEVEMENT_BASE), "a zero increment still marks it");
        p.increment(JUMPS, 2);
        p.increment(JUMPS, 3);
        assert_eq!((p.get(JUMPS), p.unsent()[&JUMPS], p.dirty), (5, 5, true));
        // the saved file arrives: its value plus what is unsent
        let mut saved = HashMap::new();
        saved.insert(JUMPS, 100);
        p.tick_stats(Some(&saved));
        assert_eq!((p.get(JUMPS), p.unsent()[&JUMPS]), (105, 5));
        p.increment(JUMPS, i32::MAX);
        assert_eq!(p.get(JUMPS), 105i32.wrapping_add(i32::MAX));
        let child = &ACHIEVEMENTS[1];
        assert!(p.has_parent_achievement(child));
        assert!(!p.has_parent_achievement(&ACHIEVEMENTS[2]));
    }
}
