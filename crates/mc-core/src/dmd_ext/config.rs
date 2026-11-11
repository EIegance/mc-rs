//! `DmdConfig`: every number and switch of the Dynamic Mob Difficulty extension (design section 7), its defaults, the
//! commented `key=value` text form (`mob-difficulty.properties`) and the validation.
//!
//! [`KEYS`] is the single source of the file: one row per key in file order, with its section, default text, comment
//! lines (the first one is the tooltip the Server Manager shows: one sentence ending with a full stop) and nothing else.
//! `to_text` writes every key preceded by its comment lines, grouped by section headers; the parser skips comments, so
//! text -> struct -> text is the identity. Floats print in Rust's shortest round-trip form.

use super::curve::Curve;
use std::fmt;

/// The hostile mobs the system can scale, in file order (`mobs=`).
pub const MOBS: [&str; 11] =
    ["zombie", "skeleton", "wither_skeleton", "creeper", "witch", "spider", "cave_spider", "silverfish", "zombie_pigman", "blaze", "enderman"];

/// One row of the file: where it sits, its default and its comment.
#[derive(Clone, Copy, Debug)]
pub struct KeyDoc {
    /// The section header it is listed under.
    pub section: &'static str,
    pub key: &'static str,
    /// The default value as the file prints it.
    pub default: &'static str,
    /// One sentence ending with ".": the first comment line (the Server Manager's tooltip).
    pub tooltip: &'static str,
    /// Every comment line, `comment[0] == tooltip`; written above the key, each prefixed with `# `.
    pub comment: &'static [&'static str],
}

const fn kd(section: &'static str, key: &'static str, default: &'static str, comment: &'static [&'static str]) -> KeyDoc {
    KeyDoc { section, key, default, tooltip: comment[0], comment }
}

const G: &str = "General";
const S: &str = "Speed";
const D: &str = "Damage";
const DE: &str = "Detection";
const T: &str = "Tracking";
const P: &str = "Parkour";
const L: &str = "Creeper";
const A: &str = "Skeleton aim";
const AS: &str = "Skeleton arrow speed";
const B: &str = "Skeleton burst";
const AI: &str = "Pathing";
const X: &str = L;

/// Every key of the file in file order.
pub const KEYS: &[KeyDoc] = &[
    kd(
        G,
        "mobs",
        "zombie,skeleton,wither_skeleton,creeper,witch,spider,cave_spider,silverfish,zombie_pigman,blaze,enderman",
        &[
            "The hostile mobs this system scales; remove a name to leave that mob vanilla.",
            "Comma-separated: zombie, skeleton, wither_skeleton, creeper, witch, spider, cave_spider, silverfish, zombie_pigman, blaze, enderman.",
        ],
    ),
    kd(
        G,
        "level.cap",
        "0",
        &[
            "Levels above this count as this level (0 = no cap); the curves already flatten, so a cap is optional.",
            "Experience levels, 0 to 10000.",
        ],
    ),
    kd(
        G,
        "exempt.players",
        "",
        &[
            "Players (usernames, comma-separated) whose mobs always behave as vanilla; /mobdifficulty exempt edits this line.",
            "Names are not case sensitive. Empty = nobody is exempt.",
        ],
    ),
    kd(
        G,
        "hints",
        "false",
        &["Reserved: extra chat hints about the system; off keeps the game's vanilla text.", "true or false."],
    ),
    kd(
        S,
        "speed.enabled",
        "true",
        &["Mobs move faster against higher-level players.", "true or false."],
    ),
    kd(
        S,
        "speed.max",
        "0.25",
        &[
            "The speed bonus the curve approaches but never reaches, as a fraction (0.25 = +25 %).",
            "bonus = max * x / (x + half-level), with x = player level - start-level (0 when negative). 0 to 4.",
        ],
    ),
    kd(
        S,
        "speed.half-level",
        "30",
        &[
            "Levels above speed.start-level at which half of speed.max is reached; larger = slower growth.",
            "Experience levels, 1 to 10000.",
        ],
    ),
    kd(
        S,
        "speed.start-level",
        "0",
        &["The level at which the speed bonus starts growing from 0.", "Experience levels, 0 to 10000."],
    ),
    kd(
        D,
        "damage.enabled",
        "true",
        &["Melee mobs hit harder against higher-level players (health is never scaled).", "true or false."],
    ),
    kd(
        D,
        "damage.max",
        "0.5",
        &[
            "The damage bonus the curve approaches, as a fraction of the mob's attack damage.",
            "Same curve as the speed bonus. 0 to 4.",
        ],
    ),
    kd(
        D,
        "damage.half-level",
        "30",
        &["Levels above damage.start-level at which half of damage.max is reached.", "Experience levels, 1 to 10000."],
    ),
    kd(
        D,
        "damage.start-level",
        "0",
        &["The level at which the damage bonus starts growing from 0.", "Experience levels, 0 to 10000."],
    ),
    kd(
        D,
        "damage.arrows",
        "true",
        &["Skeleton arrows get the same damage bonus.", "true or false."],
    ),
    kd(
        DE,
        "detection.enabled",
        "true",
        &["Mobs notice and keep chasing higher-level players from farther away.", "true or false."],
    ),
    kd(
        DE,
        "detection.unlock-level",
        "20",
        &["The level from which the detection range starts to grow.", "Experience levels, 0 to 10000."],
    ),
    kd(
        DE,
        "detection.max-blocks",
        "16.0",
        &["The extra detection range, in blocks, the curve approaches (at most 32).", "Blocks, 0 to 32."],
    ),
    kd(
        DE,
        "detection.half-level",
        "20",
        &[
            "Levels above the unlock level at which half of detection.max-blocks is added.",
            "Experience levels, 1 to 10000.",
        ],
    ),
    kd(
        T,
        "tracking.enabled",
        "true",
        &[
            "Mobs keep chasing a player they lost sight of, following rough position updates through walls.",
            "true or false.",
        ],
    ),
    kd(
        T,
        "tracking.unlock-level",
        "25",
        &["The level from which mobs track players they cannot see.", "Experience levels, 0 to 10000."],
    ),
    kd(
        T,
        "tracking.memory-ticks",
        "200",
        &[
            "How long, in ticks (20 = 1 s), a mob keeps an unseen target; vanilla gives up after 60.",
            "Ticks, 60 to 1000000.",
        ],
    ),
    kd(
        T,
        "tracking.refresh-ticks",
        "40",
        &["How often, in ticks, an unseen target's position is updated for the mob.", "Ticks, 1 to 1000000."],
    ),
    kd(
        T,
        "tracking.inaccuracy",
        "3.0",
        &["How far off, in blocks, each position update may be.", "Blocks, 0 to 1000."],
    ),
    kd(
        T,
        "tracking.max-distance",
        "32.0",
        &[
            "Beyond this distance, in blocks, an unseen target is lost at once.",
            "Blocks, 0 to 1000.",
        ],
    ),
    kd(
        T,
        "tracking.hear-range",
        "0.0",
        &[
            "Players closer than this, in blocks, are noticed even without line of sight (0 = off).",
            "Blocks, 0 to 1000.",
        ],
    ),
    kd(
        P,
        "parkour.enabled",
        "true",
        &["Mobs that cannot reach a player try to jump gaps and onto blocks.", "true or false."],
    ),
    kd(
        P,
        "parkour.unlock-level",
        "30",
        &["The level from which mobs attempt parkour.", "Experience levels, 0 to 10000."],
    ),
    kd(
        P,
        "parkour.check-interval",
        "10",
        &[
            "How often, in ticks, a stuck mob looks for a jump; lower reacts faster and costs more.",
            "Ticks, 1 to 1000000.",
        ],
    ),
    kd(
        P,
        "parkour.max-speed-factor",
        "1.6",
        &[
            "The fastest leap allowed, as a multiple of the mob's movement speed; higher = longer jumps.",
            "Factor, 0 to 10.",
        ],
    ),
    kd(
        P,
        "parkour.max-attempt-ticks",
        "40",
        &[
            "How long, in ticks, a mob may walk to the edge before giving the jump up.",
            "Ticks, 1 to 1000000.",
        ],
    ),
    kd(
        P,
        "parkour.speed-noise",
        "0.1",
        &[
            "Random variation of the leap speed (0.1 = +-10 %), so not every jump is perfect.",
            "Fraction, 0 to 1.",
        ],
    ),
    kd(
        P,
        "parkour.max-drop",
        "16",
        &[
            "The farthest drop, in blocks, a mob jumps down; it takes no fall that costs more than half its health.",
            "Blocks, 0 to 30. Fall damage is the drop minus 3.",
        ],
    ),
    kd(
        L,
        "lunge.enabled",
        "true",
        &["A lit creeper may leap at its target.", "true or false."],
    ),
    kd(
        L,
        "lunge.unlock-level",
        "35",
        &["The level from which creepers lunge.", "Experience levels, 0 to 10000."],
    ),
    kd(
        L,
        "lunge.min-fuse-ticks",
        "10",
        &[
            "How far the fuse (30 ticks to explode) must have burned before a lunge.",
            "Ticks, 1 to 1000000.",
        ],
    ),
    kd(
        L,
        "lunge.min-distance",
        "2.0",
        &["No lunge when the target is closer than this, in blocks.", "Blocks, 0 to 1000; below lunge.max-distance."],
    ),
    kd(
        L,
        "lunge.max-distance",
        "6.0",
        &["No lunge when the target is farther than this, in blocks.", "Blocks, 0 to 1000; above lunge.min-distance."],
    ),
    kd(
        L,
        "lunge.horizontal",
        "0.5",
        &["Forward strength of the lunge (the spider's leap uses 0.5).", "Blocks per tick, 0 to 10."],
    ),
    kd(
        L,
        "lunge.vertical",
        "0.3",
        &["Upward speed of the lunge, in blocks per tick (the spider's leap uses 0.4).", "Blocks per tick, 0 to 10."],
    ),
    kd(
        L,
        "lunge.cooldown-ticks",
        "80",
        &["Ticks before the same creeper can lunge again.", "Ticks, 1 to 1000000."],
    ),
    kd(
        L,
        "lunge.chance",
        "1.0",
        &[
            "Chance per eligible tick to lunge (1.0 = as soon as allowed).",
            "Fraction, 0 to 1.",
        ],
    ),
    kd(
        X,
        "blast.enabled",
        "true",
        &["A creeper's explosion grows slightly with the level of its target.", "true or false."],
    ),
    kd(
        X,
        "blast.unlock-level",
        "30",
        &["The level above which creeper explosions start to grow (at this level they are vanilla).", "Experience levels, 0 to 10000."],
    ),
    kd(
        X,
        "blast.power-per-level",
        "0.02",
        &[
            "Explosion power added per level above blast.unlock-level (vanilla power is 3, charged 6).",
            "Power, 0 to 10.",
        ],
    ),
    kd(
        X,
        "blast.max-bonus",
        "1.0",
        &["The most explosion power the growth can add.", "Power, 0 to 20."],
    ),
    kd(
        A,
        "aim.enabled",
        "true",
        &[
            "Skeletons lead a moving target and shoot straighter against higher-level players.",
            "true or false.",
        ],
    ),
    kd(
        A,
        "aim.unlock-level",
        "30",
        &["The level from which skeletons use the improved aim.", "Experience levels, 0 to 10000."],
    ),
    kd(
        A,
        "aim.lead-strength",
        "1.0",
        &[
            "How much of the target's motion the skeleton aims ahead for (1.0 = the full predicted position, 0 = no lead).",
            "Factor, 0 to 2.",
        ],
    ),
    kd(
        A,
        "aim.max-lead",
        "4.0",
        &["The farthest, in blocks, a skeleton aims ahead of a moving target.", "Blocks, 0 to 1000."],
    ),
    kd(
        A,
        "aim.inaccuracy-reduction",
        "0.8",
        &[
            "The share of the arrow spread the curve approaches (0 = vanilla spread, 1 = none).",
            "reduction = max * level / (level + half-level), so the spread is already smaller at the unlock level. Fraction, 0 to 1.",
        ],
    ),
    kd(
        A,
        "aim.inaccuracy-half-level",
        "30",
        &["The player level at which half of aim.inaccuracy-reduction is reached.", "Experience levels, 1 to 10000."],
    ),
    kd(
        AS,
        "arrow-speed.enabled",
        "true",
        &["Skeletons shoot faster arrows against higher-level players, which also hit harder.", "true or false."],
    ),
    kd(
        AS,
        "arrow-speed.max",
        "0.5",
        &[
            "The arrow speed bonus the curve approaches but never reaches, as a fraction (0.5 = +50 %).",
            "A skeleton's arrow leaves at 1.6 * (1 + bonus), bonus = max * x / (x + half-level), x = player level - start-level (0 when negative). The hit damage is ceil(speed * damage). 0 to 4.",
        ],
    ),
    kd(
        AS,
        "arrow-speed.half-level",
        "40",
        &["Levels above arrow-speed.start-level at which half of arrow-speed.max is reached; larger = slower growth.", "Experience levels, 1 to 10000."],
    ),
    kd(
        AS,
        "arrow-speed.start-level",
        "10",
        &["The level below which skeleton arrows keep their vanilla speed.", "Experience levels, 0 to 10000."],
    ),
    kd(
        B,
        "burst.enabled",
        "true",
        &["Skeletons fire several arrows in quick succession.", "true or false."],
    ),
    kd(
        B,
        "burst.unlock-level",
        "45",
        &["The level from which skeletons fire bursts.", "Experience levels, 0 to 10000."],
    ),
    kd(B, "burst.shots", "3", &["Arrows per burst, the normal shot included.", "Count, 1 to 10."]),
    kd(
        B,
        "burst.interval-ticks",
        "6",
        &["Ticks between the arrows of a burst.", "Ticks, 1 to 1000000."],
    ),
    kd(
        B,
        "burst.extra-cooldown-ticks",
        "30",
        &[
            "Extra ticks added to the skeleton's reload after a burst.",
            "Ticks, 1 to 1000000.",
        ],
    ),
    kd(
        B,
        "burst.divergence-scale",
        "1.5",
        &[
            "Spread of the follow-up arrows as a multiple of a normal shot's (1.0 = as accurate).",
            "Factor, 0 to 10.",
        ],
    ),
    kd(
        B,
        "burst.damage-scale",
        "1.0",
        &["Damage of the follow-up arrows as a multiple of a normal shot's.", "Factor, 0 to 10."],
    ),
    kd(
        AI,
        "ai.enabled",
        "true",
        &[
            "Mobs that cannot reach a player walk to the closest spot beside them and wait there, facing them, instead of wandering off.",
            "true or false. Off = vanilla pursuit.",
        ],
    ),
    kd(
        AI,
        "ai.unlock-level",
        "0",
        &["The level from which the smarter pursuit applies (0 = every player).", "Experience levels, 0 to 10000."],
    ),
    kd(
        AI,
        "ai.node-budget-factor",
        "16",
        &[
            "How hard a mob searches for a way to a player: at most this many path nodes per block of follow range (vanilla searches the whole area).",
            "Nodes per block, 0 to 1000. 0 = no limit.",
        ],
    ),
    kd(
        AI,
        "ai.approach-sight-checks",
        "8",
        &[
            "When there is no way to the player, how many candidate spots are checked for a clear line to the player before the nearest one is taken.",
            "Spots, 0 to 64. 0 = always the nearest spot.",
        ],
    ),
    kd(
        AI,
        "ai.hold-repath-ticks",
        "20",
        &[
            "How often, in ticks, a mob waiting beside an unreachable player looks for a way again (only when it or the player moved).",
            "Ticks, 1 to 1000000.",
        ],
    ),
    kd(
        AI,
        "ai.memory-ticks",
        "100",
        &[
            "How long, in ticks, a mob keeps a player it lost sight of, walking to where it last saw them; vanilla gives up after 60.",
            "Ticks, 60 to 1000000.",
        ],
    ),
];

/// Every number and switch of the extension. `Default` is the table of design section 7.
#[derive(Clone, Debug, PartialEq)]
pub struct DmdConfig {
    /// Bit `i` set = [`MOBS`]`[i]` is scaled.
    pub mobs: u16,
    pub level_cap: i32,
    /// Lower-cased, sorted, without duplicates.
    pub exempt_players: Vec<String>,
    pub hints: bool,
    pub speed_enabled: bool,
    pub speed_max: f64,
    pub speed_half_level: i32,
    pub speed_start_level: i32,
    pub damage_enabled: bool,
    pub damage_max: f64,
    pub damage_half_level: i32,
    pub damage_start_level: i32,
    pub damage_arrows: bool,
    pub detection_enabled: bool,
    pub detection_unlock_level: i32,
    pub detection_max_blocks: f64,
    pub detection_half_level: i32,
    pub tracking_enabled: bool,
    pub tracking_unlock_level: i32,
    pub tracking_memory_ticks: i32,
    pub tracking_refresh_ticks: i32,
    pub tracking_inaccuracy: f64,
    pub tracking_max_distance: f64,
    pub tracking_hear_range: f64,
    pub parkour_enabled: bool,
    pub parkour_unlock_level: i32,
    pub parkour_check_interval: i32,
    pub parkour_max_speed_factor: f64,
    pub parkour_max_attempt_ticks: i32,
    pub parkour_speed_noise: f64,
    pub parkour_max_drop: i32,
    pub lunge_enabled: bool,
    pub lunge_unlock_level: i32,
    pub lunge_min_fuse_ticks: i32,
    pub lunge_min_distance: f64,
    pub lunge_max_distance: f64,
    pub lunge_horizontal: f64,
    pub lunge_vertical: f64,
    pub lunge_cooldown_ticks: i32,
    pub lunge_chance: f64,
    pub aim_enabled: bool,
    pub aim_unlock_level: i32,
    pub aim_lead_strength: f64,
    pub aim_max_lead: f64,
    pub aim_inaccuracy_reduction: f64,
    pub aim_inaccuracy_half_level: i32,
    pub arrow_speed_enabled: bool,
    pub arrow_speed_max: f64,
    pub arrow_speed_half_level: i32,
    pub arrow_speed_start_level: i32,
    pub burst_enabled: bool,
    pub burst_unlock_level: i32,
    pub burst_shots: i32,
    pub burst_interval_ticks: i32,
    pub burst_extra_cooldown_ticks: i32,
    pub burst_divergence_scale: f64,
    pub burst_damage_scale: f64,
    pub blast_enabled: bool,
    pub blast_unlock_level: i32,
    pub blast_power_per_level: f64,
    pub blast_max_bonus: f64,
    pub ai_enabled: bool,
    pub ai_unlock_level: i32,
    pub ai_node_budget_factor: i32,
    pub ai_approach_sight_checks: i32,
    pub ai_hold_repath_ticks: i32,
    pub ai_memory_ticks: i32,
}

impl Default for DmdConfig {
    fn default() -> Self {
        Self {
            mobs: (1 << MOBS.len()) - 1,
            level_cap: 0,
            exempt_players: Vec::new(),
            hints: false,
            speed_enabled: true,
            speed_max: 0.25,
            speed_half_level: 30,
            speed_start_level: 0,
            damage_enabled: true,
            damage_max: 0.50,
            damage_half_level: 30,
            damage_start_level: 0,
            damage_arrows: true,
            detection_enabled: true,
            detection_unlock_level: 20,
            detection_max_blocks: 16.0,
            detection_half_level: 20,
            tracking_enabled: true,
            tracking_unlock_level: 25,
            tracking_memory_ticks: 200,
            tracking_refresh_ticks: 40,
            tracking_inaccuracy: 3.0,
            tracking_max_distance: 32.0,
            tracking_hear_range: 0.0,
            parkour_enabled: true,
            parkour_unlock_level: 30,
            parkour_check_interval: 10,
            parkour_max_speed_factor: 1.6,
            parkour_max_attempt_ticks: 40,
            parkour_speed_noise: 0.1,
            parkour_max_drop: 16,
            lunge_enabled: true,
            lunge_unlock_level: 35,
            lunge_min_fuse_ticks: 10,
            lunge_min_distance: 2.0,
            lunge_max_distance: 6.0,
            lunge_horizontal: 0.5,
            lunge_vertical: 0.3,
            lunge_cooldown_ticks: 80,
            lunge_chance: 1.0,
            aim_enabled: true,
            aim_unlock_level: 30,
            aim_lead_strength: 1.0,
            aim_max_lead: 4.0,
            aim_inaccuracy_reduction: 0.8,
            aim_inaccuracy_half_level: 30,
            arrow_speed_enabled: true,
            arrow_speed_max: 0.5,
            arrow_speed_half_level: 40,
            arrow_speed_start_level: 10,
            burst_enabled: true,
            burst_unlock_level: 45,
            burst_shots: 3,
            burst_interval_ticks: 6,
            burst_extra_cooldown_ticks: 30,
            burst_divergence_scale: 1.5,
            burst_damage_scale: 1.0,
            blast_enabled: true,
            blast_unlock_level: 30,
            blast_power_per_level: 0.02,
            blast_max_bonus: 1.0,
            ai_enabled: true,
            ai_unlock_level: 0,
            ai_node_budget_factor: 16,
            ai_approach_sight_checks: 8,
            ai_hold_repath_ticks: 20,
            ai_memory_ticks: 100,
        }
    }
}

/// One problem of a config text. `line` is 1-based; 0 for a problem of the whole (a cross-field rule, a struct built in code).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub key: String,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}: {}", self.line, self.key, self.message)
        } else {
            write!(f, "{}: {}", self.key, self.message)
        }
    }
}

/// A successfully parsed text: the config, the keys ignored as unknown (line, key) and the keys the text did not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub config: DmdConfig,
    pub unknown: Vec<(usize, String)>,
    pub missing: Vec<String>,
}

// ---- value parsing -------------------------------------------------------------------------------------------------

const MAX_LEVEL: i32 = 10_000;
const MAX_TICKS: i32 = 1_000_000;

fn parse_int(v: &str, lo: i32, hi: i32) -> Result<i32, String> {
    let n: i32 = v.parse().map_err(|_| format!("'{v}' is not an integer"))?;
    if (lo..=hi).contains(&n) {
        Ok(n)
    } else {
        Err(format!("{n} is outside {lo}..={hi}"))
    }
}

fn parse_float(v: &str, lo: f64, hi: f64) -> Result<f64, String> {
    let x: f64 = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
    if !x.is_finite() {
        return Err(format!("'{v}' is not a finite number"));
    }
    if (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(format!("{x:?} is outside {lo:?}..={hi:?}"))
    }
}

fn parse_bool(v: &str) -> Result<bool, String> {
    if v.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if v.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err(format!("'{v}' is not true or false"))
    }
}

fn parse_mobs(v: &str) -> Result<u16, String> {
    let mut mask = 0u16;
    for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let i = MOBS.iter().position(|m| m.eq_ignore_ascii_case(part)).ok_or_else(|| format!("'{part}' is not one of {}", MOBS.join(", ")))?;
        mask |= 1 << i;
    }
    Ok(mask)
}

fn parse_players(v: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if part.chars().any(char::is_whitespace) {
            return Err(format!("'{part}' is not a username (no blanks inside a name)"));
        }
        out.push(part.to_lowercase());
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn fl(x: f64) -> String {
    format!("{x:?}")
}

fn flag(b: bool) -> String {
    b.to_string()
}

impl DmdConfig {
    /// Sets one key from its text. `Ok(false)`: not a key of this config (nothing changed).
    fn set(&mut self, key: &str, v: &str) -> Result<bool, String> {
        let lv = |v: &str| parse_int(v, 0, MAX_LEVEL);
        let half = |v: &str| parse_int(v, 1, MAX_LEVEL);
        let ticks = |v: &str| parse_int(v, 1, MAX_TICKS);
        let dist = |v: &str| parse_float(v, 0.0, 1000.0);
        let frac = |v: &str| parse_float(v, 0.0, 1.0);
        let scale = |v: &str| parse_float(v, 0.0, 10.0);
        match key {
            "mobs" => self.mobs = parse_mobs(v)?,
            "level.cap" => self.level_cap = lv(v)?,
            "exempt.players" => self.exempt_players = parse_players(v)?,
            "hints" => self.hints = parse_bool(v)?,
            "speed.enabled" => self.speed_enabled = parse_bool(v)?,
            "speed.max" => self.speed_max = parse_float(v, 0.0, 4.0)?,
            "speed.half-level" => self.speed_half_level = half(v)?,
            "speed.start-level" => self.speed_start_level = lv(v)?,
            "damage.enabled" => self.damage_enabled = parse_bool(v)?,
            "damage.max" => self.damage_max = parse_float(v, 0.0, 4.0)?,
            "damage.half-level" => self.damage_half_level = half(v)?,
            "damage.start-level" => self.damage_start_level = lv(v)?,
            "damage.arrows" => self.damage_arrows = parse_bool(v)?,
            "detection.enabled" => self.detection_enabled = parse_bool(v)?,
            "detection.unlock-level" => self.detection_unlock_level = lv(v)?,
            "detection.max-blocks" => self.detection_max_blocks = parse_float(v, 0.0, 32.0)?,
            "detection.half-level" => self.detection_half_level = half(v)?,
            "tracking.enabled" => self.tracking_enabled = parse_bool(v)?,
            "tracking.unlock-level" => self.tracking_unlock_level = lv(v)?,
            "tracking.memory-ticks" => self.tracking_memory_ticks = parse_int(v, 60, MAX_TICKS)?,
            "tracking.refresh-ticks" => self.tracking_refresh_ticks = ticks(v)?,
            "tracking.inaccuracy" => self.tracking_inaccuracy = dist(v)?,
            "tracking.max-distance" => self.tracking_max_distance = dist(v)?,
            "tracking.hear-range" => self.tracking_hear_range = dist(v)?,
            "parkour.enabled" => self.parkour_enabled = parse_bool(v)?,
            "parkour.unlock-level" => self.parkour_unlock_level = lv(v)?,
            "parkour.check-interval" => self.parkour_check_interval = ticks(v)?,
            "parkour.max-speed-factor" => self.parkour_max_speed_factor = scale(v)?,
            "parkour.max-attempt-ticks" => self.parkour_max_attempt_ticks = ticks(v)?,
            "parkour.speed-noise" => self.parkour_speed_noise = frac(v)?,
            "parkour.max-drop" => self.parkour_max_drop = parse_int(v, 0, 30)?,
            "lunge.enabled" => self.lunge_enabled = parse_bool(v)?,
            "lunge.unlock-level" => self.lunge_unlock_level = lv(v)?,
            "lunge.min-fuse-ticks" => self.lunge_min_fuse_ticks = ticks(v)?,
            "lunge.min-distance" => self.lunge_min_distance = dist(v)?,
            "lunge.max-distance" => self.lunge_max_distance = dist(v)?,
            "lunge.horizontal" => self.lunge_horizontal = scale(v)?,
            "lunge.vertical" => self.lunge_vertical = scale(v)?,
            "lunge.cooldown-ticks" => self.lunge_cooldown_ticks = ticks(v)?,
            "lunge.chance" => self.lunge_chance = frac(v)?,
            "aim.enabled" => self.aim_enabled = parse_bool(v)?,
            "aim.unlock-level" => self.aim_unlock_level = lv(v)?,
            "aim.lead-strength" => self.aim_lead_strength = parse_float(v, 0.0, 2.0)?,
            "aim.max-lead" => self.aim_max_lead = dist(v)?,
            "aim.inaccuracy-reduction" => self.aim_inaccuracy_reduction = frac(v)?,
            "aim.inaccuracy-half-level" => self.aim_inaccuracy_half_level = half(v)?,
            "arrow-speed.enabled" => self.arrow_speed_enabled = parse_bool(v)?,
            "arrow-speed.max" => self.arrow_speed_max = parse_float(v, 0.0, 4.0)?,
            "arrow-speed.half-level" => self.arrow_speed_half_level = half(v)?,
            "arrow-speed.start-level" => self.arrow_speed_start_level = lv(v)?,
            "burst.enabled" => self.burst_enabled = parse_bool(v)?,
            "burst.unlock-level" => self.burst_unlock_level = lv(v)?,
            "burst.shots" => self.burst_shots = parse_int(v, 1, 10)?,
            "burst.interval-ticks" => self.burst_interval_ticks = ticks(v)?,
            "burst.extra-cooldown-ticks" => self.burst_extra_cooldown_ticks = ticks(v)?,
            "burst.divergence-scale" => self.burst_divergence_scale = scale(v)?,
            "burst.damage-scale" => self.burst_damage_scale = scale(v)?,
            "blast.enabled" => self.blast_enabled = parse_bool(v)?,
            "blast.unlock-level" => self.blast_unlock_level = lv(v)?,
            "blast.power-per-level" => self.blast_power_per_level = scale(v)?,
            "blast.max-bonus" => self.blast_max_bonus = parse_float(v, 0.0, 20.0)?,
            "ai.enabled" => self.ai_enabled = parse_bool(v)?,
            "ai.unlock-level" => self.ai_unlock_level = lv(v)?,
            "ai.node-budget-factor" => self.ai_node_budget_factor = parse_int(v, 0, 1000)?,
            "ai.approach-sight-checks" => self.ai_approach_sight_checks = parse_int(v, 0, 64)?,
            "ai.hold-repath-ticks" => self.ai_hold_repath_ticks = ticks(v)?,
            "ai.memory-ticks" => self.ai_memory_ticks = parse_int(v, 60, MAX_TICKS)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Every key with its canonical value text, in [`KEYS`] order.
    pub fn entries(&self) -> Vec<(String, String)> {
        let mobs: Vec<&str> = MOBS.iter().enumerate().filter(|(i, _)| self.mobs & (1 << i) != 0).map(|(_, m)| *m).collect();
        let rows: Vec<(&str, String)> = vec![
            ("mobs", mobs.join(",")),
            ("level.cap", self.level_cap.to_string()),
            ("exempt.players", self.exempt_players.join(",")),
            ("hints", flag(self.hints)),
            ("speed.enabled", flag(self.speed_enabled)),
            ("speed.max", fl(self.speed_max)),
            ("speed.half-level", self.speed_half_level.to_string()),
            ("speed.start-level", self.speed_start_level.to_string()),
            ("damage.enabled", flag(self.damage_enabled)),
            ("damage.max", fl(self.damage_max)),
            ("damage.half-level", self.damage_half_level.to_string()),
            ("damage.start-level", self.damage_start_level.to_string()),
            ("damage.arrows", flag(self.damage_arrows)),
            ("detection.enabled", flag(self.detection_enabled)),
            ("detection.unlock-level", self.detection_unlock_level.to_string()),
            ("detection.max-blocks", fl(self.detection_max_blocks)),
            ("detection.half-level", self.detection_half_level.to_string()),
            ("tracking.enabled", flag(self.tracking_enabled)),
            ("tracking.unlock-level", self.tracking_unlock_level.to_string()),
            ("tracking.memory-ticks", self.tracking_memory_ticks.to_string()),
            ("tracking.refresh-ticks", self.tracking_refresh_ticks.to_string()),
            ("tracking.inaccuracy", fl(self.tracking_inaccuracy)),
            ("tracking.max-distance", fl(self.tracking_max_distance)),
            ("tracking.hear-range", fl(self.tracking_hear_range)),
            ("parkour.enabled", flag(self.parkour_enabled)),
            ("parkour.unlock-level", self.parkour_unlock_level.to_string()),
            ("parkour.check-interval", self.parkour_check_interval.to_string()),
            ("parkour.max-speed-factor", fl(self.parkour_max_speed_factor)),
            ("parkour.max-attempt-ticks", self.parkour_max_attempt_ticks.to_string()),
            ("parkour.speed-noise", fl(self.parkour_speed_noise)),
            ("parkour.max-drop", self.parkour_max_drop.to_string()),
            ("lunge.enabled", flag(self.lunge_enabled)),
            ("lunge.unlock-level", self.lunge_unlock_level.to_string()),
            ("lunge.min-fuse-ticks", self.lunge_min_fuse_ticks.to_string()),
            ("lunge.min-distance", fl(self.lunge_min_distance)),
            ("lunge.max-distance", fl(self.lunge_max_distance)),
            ("lunge.horizontal", fl(self.lunge_horizontal)),
            ("lunge.vertical", fl(self.lunge_vertical)),
            ("lunge.cooldown-ticks", self.lunge_cooldown_ticks.to_string()),
            ("lunge.chance", fl(self.lunge_chance)),
            ("blast.enabled", flag(self.blast_enabled)),
            ("blast.unlock-level", self.blast_unlock_level.to_string()),
            ("blast.power-per-level", fl(self.blast_power_per_level)),
            ("blast.max-bonus", fl(self.blast_max_bonus)),
            ("aim.enabled", flag(self.aim_enabled)),
            ("aim.unlock-level", self.aim_unlock_level.to_string()),
            ("aim.lead-strength", fl(self.aim_lead_strength)),
            ("aim.max-lead", fl(self.aim_max_lead)),
            ("aim.inaccuracy-reduction", fl(self.aim_inaccuracy_reduction)),
            ("aim.inaccuracy-half-level", self.aim_inaccuracy_half_level.to_string()),
            ("arrow-speed.enabled", flag(self.arrow_speed_enabled)),
            ("arrow-speed.max", fl(self.arrow_speed_max)),
            ("arrow-speed.half-level", self.arrow_speed_half_level.to_string()),
            ("arrow-speed.start-level", self.arrow_speed_start_level.to_string()),
            ("burst.enabled", flag(self.burst_enabled)),
            ("burst.unlock-level", self.burst_unlock_level.to_string()),
            ("burst.shots", self.burst_shots.to_string()),
            ("burst.interval-ticks", self.burst_interval_ticks.to_string()),
            ("burst.extra-cooldown-ticks", self.burst_extra_cooldown_ticks.to_string()),
            ("burst.divergence-scale", fl(self.burst_divergence_scale)),
            ("burst.damage-scale", fl(self.burst_damage_scale)),
            ("ai.enabled", flag(self.ai_enabled)),
            ("ai.unlock-level", self.ai_unlock_level.to_string()),
            ("ai.node-budget-factor", self.ai_node_budget_factor.to_string()),
            ("ai.approach-sight-checks", self.ai_approach_sight_checks.to_string()),
            ("ai.hold-repath-ticks", self.ai_hold_repath_ticks.to_string()),
            ("ai.memory-ticks", self.ai_memory_ticks.to_string()),
        ];
        rows.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    /// The file's text: sections, each key preceded by its comment lines, in [`KEYS`] order. Parsing it gives back an equal config.
    pub fn to_text(&self) -> String {
        let entries = self.entries();
        let mut out = String::with_capacity(8192);
        let mut section = "";
        for doc in KEYS {
            let value = &entries.iter().find(|(k, _)| k == doc.key).expect("every key has an entry").1;
            if doc.section != section {
                section = doc.section;
                out.push_str(&format!("\n# ---- {section} ----\n"));
            }
            out.push('\n');
            out.push_str(&render_key(doc, value));
        }
        out
    }

    /// The cross-field rules (design 7.9); also checks a struct built in code.
    pub fn validate(&self) -> Vec<ConfigError> {
        let mut errs = Vec::new();
        let mut bad = |key: &str, message: String| errs.push(ConfigError { line: 0, key: key.to_string(), message });
        if self.lunge_min_distance >= self.lunge_max_distance {
            bad("lunge.min-distance", format!("{:?} must be below lunge.max-distance ({:?})", self.lunge_min_distance, self.lunge_max_distance));
        }
        for (key, x, hi) in [("speed.max", self.speed_max, 4.0), ("damage.max", self.damage_max, 4.0), ("detection.max-blocks", self.detection_max_blocks, 32.0), ("arrow-speed.max", self.arrow_speed_max, 4.0)] {
            if !x.is_finite() || !(0.0..=hi).contains(&x) {
                bad(key, format!("{x:?} is outside 0.0..={hi:?}"));
            }
        }
        for (key, h) in [("speed.half-level", self.speed_half_level), ("damage.half-level", self.damage_half_level), ("detection.half-level", self.detection_half_level), ("arrow-speed.half-level", self.arrow_speed_half_level)] {
            if h < 1 {
                bad(key, format!("{h} must be at least 1 (the curve divides by it)"));
            }
        }
        if self.tracking_memory_ticks < 60 {
            bad("tracking.memory-ticks", format!("{} is below 60 (vanilla's own limit)", self.tracking_memory_ticks));
        }
        if !(1..=10).contains(&self.burst_shots) {
            bad("burst.shots", format!("{} is outside 1..=10", self.burst_shots));
        }
        errs
    }

    /// Parses the text and reports what it ignored and what it lacked. A value that does not parse or breaks a rule is an error
    /// (all of them are collected); an unknown key is not (listed in [`Parsed::unknown`]); a missing key keeps its default
    /// (listed in [`Parsed::missing`], so the caller can write it back). Syntax: Java-properties style lines `key=value`
    /// (or `key:value`), `#` / `!` comments, surrounding blanks trimmed; the last of a repeated key wins.
    pub fn parse_report(text: &str) -> Result<Parsed, Vec<ConfigError>> {
        let mut cfg = DmdConfig::default();
        let mut errors = Vec::new();
        let mut unknown = Vec::new();
        let mut present: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (n, raw) in text.lines().enumerate() {
            let line_no = n + 1;
            let line = raw.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let (key, value) = match line.find(['=', ':']) {
                Some(p) => (line[..p].trim(), line[p + 1..].trim()),
                None => (line, ""),
            };
            match cfg.set(key, value) {
                Ok(true) => {
                    present.insert(key.to_string());
                }
                Ok(false) => unknown.push((line_no, key.to_string())),
                Err(message) => errors.push(ConfigError { line: line_no, key: key.to_string(), message }),
            }
        }
        if errors.is_empty() {
            errors = cfg.validate();
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let missing = KEYS.iter().map(|d| d.key.to_string()).filter(|k| !present.contains(k)).collect();
        Ok(Parsed { config: cfg, unknown, missing })
    }

    /// [`parse_report`](Self::parse_report) without the report.
    pub fn parse(text: &str) -> Result<DmdConfig, Vec<ConfigError>> {
        Self::parse_report(text).map(|p| p.config)
    }

    /// The level a player counts as: `level.cap` applied (0 = no cap), never negative.
    pub fn effective_level(&self, level: i32) -> i32 {
        let l = level.max(0);
        if self.level_cap > 0 {
            l.min(self.level_cap)
        } else {
            l
        }
    }

    /// Is `mobs=` listing this name (one of [`MOBS`])?
    pub fn mob_enabled(&self, name: &str) -> bool {
        MOBS.iter().position(|m| *m == name).is_some_and(|i| self.mobs & (1 << i) != 0)
    }

    /// Is this username exempt (case-insensitive)?
    pub fn is_exempt(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        self.exempt_players.binary_search(&lower).is_ok()
    }

    pub fn speed_curve(&self) -> Curve {
        Curve { start: self.speed_start_level, half: self.speed_half_level, max: self.speed_max }
    }

    pub fn damage_curve(&self) -> Curve {
        Curve { start: self.damage_start_level, half: self.damage_half_level, max: self.damage_max }
    }

    /// The detection range grows from its unlock level.
    pub fn arrow_speed_curve(&self) -> Curve {
        Curve { start: self.arrow_speed_start_level, half: self.arrow_speed_half_level, max: self.arrow_speed_max }
    }

    /// The share of the arrow spread the improved aim removes.
    pub fn aim_inaccuracy_curve(&self) -> Curve {
        Curve { start: 0, half: self.aim_inaccuracy_half_level, max: self.aim_inaccuracy_reduction }
    }

    pub fn detection_curve(&self) -> Curve {
        Curve { start: self.detection_unlock_level, half: self.detection_half_level, max: self.detection_max_blocks }
    }
}

/// A key's comment lines (`# ...`) followed by `key=value` and a newline.
pub fn render_key(doc: &KeyDoc, value: &str) -> String {
    let mut out = String::new();
    for line in doc.comment {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(doc.key);
    out.push('=');
    out.push_str(value);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str = include_str!("../../tests/dmd_config_defaults.properties");

    #[test]
    fn defaults_text_is_the_golden() {
        assert_eq!(DmdConfig::default().to_text(), GOLDEN.replace("\r\n", "\n"));
    }

    #[test]
    fn text_struct_text_is_the_identity() {
        let text = DmdConfig::default().to_text();
        let cfg = DmdConfig::parse(&text).expect("the defaults parse");
        assert_eq!(cfg, DmdConfig::default());
        assert_eq!(cfg.to_text(), text);
        let p = DmdConfig::parse_report(&text).unwrap();
        assert!(p.unknown.is_empty() && p.missing.is_empty(), "{p:?}");
    }

    #[test]
    fn a_changed_config_round_trips() {
        let c = DmdConfig {
            mobs: 0b101,
            level_cap: 80,
            exempt_players: vec!["alice".into(), "bob".into()],
            hints: true,
            speed_max: 0.1 + 0.2, // 0.30000000000000004
            damage_arrows: false,
            detection_max_blocks: 12.5,
            tracking_inaccuracy: 1.5e-7,
            lunge_chance: 0.5,
            burst_shots: 5,
            ..DmdConfig::default()
        };
        let text = c.to_text();
        let back = DmdConfig::parse(&text).unwrap();
        assert_eq!(back, c);
        assert_eq!(back.to_text(), text);
        assert_eq!(back.speed_max.to_bits(), c.speed_max.to_bits());
    }

    #[test]
    fn keys_table_matches_the_entries_and_the_defaults() {
        let d = DmdConfig::default();
        let entries = d.entries();
        assert_eq!(KEYS.len(), 67);
        assert_eq!(entries.len(), KEYS.len());
        for (doc, (k, v)) in KEYS.iter().zip(&entries) {
            assert_eq!(doc.key, k);
            assert_eq!(doc.default, v, "default of {k}");
        }
        let mut keys: Vec<&str> = KEYS.iter().map(|d| d.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), KEYS.len(), "a key is listed twice");
    }

    #[test]
    fn every_key_has_a_comment_and_a_one_sentence_tooltip() {
        for doc in KEYS {
            assert!(!doc.comment.is_empty(), "{}", doc.key);
            assert_eq!(doc.tooltip, doc.comment[0], "{}", doc.key);
            assert!(doc.tooltip.ends_with('.'), "{}: {}", doc.key, doc.tooltip);
            // one sentence: no full stop followed by a blank before the end
            assert!(!doc.tooltip.trim_end_matches('.').contains(". "), "{}: {}", doc.key, doc.tooltip);
            assert!(doc.tooltip.len() <= 120, "{}: tooltip too long", doc.key);
            for line in doc.comment {
                assert!(!line.is_empty() && !line.contains('\n'), "{}", doc.key);
            }
        }
    }

    #[test]
    fn a_comment_line_sits_directly_above_every_key_line() {
        let text = DmdConfig::default().to_text();
        let lines: Vec<&str> = text.lines().collect();
        let mut keys = 0;
        for (i, l) in lines.iter().enumerate() {
            if l.starts_with('#') || l.is_empty() {
                continue;
            }
            keys += 1;
            assert!(i > 0 && lines[i - 1].starts_with("# "), "no comment above {l}");
            // the whole comment block follows the blank line after the previous key
            let doc = KEYS.iter().find(|d| l.starts_with(&format!("{}=", d.key))).expect("a key line");
            for (j, c) in doc.comment.iter().enumerate() {
                assert_eq!(lines[i - doc.comment.len() + j], format!("# {c}"));
            }
        }
        assert_eq!(keys, KEYS.len());
    }

    #[test]
    fn the_text_lists_the_keys_in_file_order_under_section_headers() {
        let text = DmdConfig::default().to_text();
        let keys: Vec<&str> = text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('=').next().unwrap()).collect();
        assert_eq!(keys, KEYS.iter().map(|d| d.key).collect::<Vec<_>>());
        for s in ["General", "Speed", "Damage", "Detection", "Tracking", "Parkour", "Creeper", "Skeleton aim", "Skeleton arrow speed", "Skeleton burst"] {
            assert!(text.contains(&format!("\n# ---- {s} ----\n")), "{s}");
        }
    }

    #[test]
    fn empty_text_is_the_defaults_with_everything_missing() {
        let p = DmdConfig::parse_report("").unwrap();
        assert_eq!(p.config, DmdConfig::default());
        assert_eq!(p.missing, KEYS.iter().map(|d| d.key.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn comments_blanks_and_alternative_separators_parse() {
        let p = DmdConfig::parse_report("# a comment\n! another\n\nspeed.max = 0.3\r\nlevel.cap:50\ndamage.arrows=FALSE\n   # indented comment\n").unwrap();
        assert_eq!(p.config.speed_max, 0.3);
        assert_eq!(p.config.level_cap, 50);
        assert!(!p.config.damage_arrows);
        assert_eq!(p.missing.len(), KEYS.len() - 3);
        // the last of a repeated key wins
        assert_eq!(DmdConfig::parse("level.cap=3\nlevel.cap=4\n").unwrap().level_cap, 4);
        // a key name inside a comment is not a setting
        assert_eq!(DmdConfig::parse("# level.cap=9\n").unwrap().level_cap, 0);
    }

    #[test]
    fn unknown_keys_are_reported_and_ignored() {
        let p = DmdConfig::parse_report("speed.max=0.2\nno.such.key=1\nspeed.huge=3\nbare\n").unwrap();
        assert_eq!(p.config.speed_max, 0.2);
        assert_eq!(p.unknown, vec![(2, "no.such.key".to_string()), (3, "speed.huge".to_string()), (4, "bare".to_string())]);
    }

    fn first_error(text: &str) -> ConfigError {
        DmdConfig::parse(text).expect_err(text).into_iter().next().unwrap()
    }

    #[test]
    fn invalid_values_name_the_line_and_the_key() {
        let e = first_error("\n\nspeed.max=abc\n");
        assert_eq!((e.line, e.key.as_str()), (3, "speed.max"));
        assert_eq!(e.to_string(), "line 3: speed.max: 'abc' is not a number");
        for (text, key) in [
            ("speed.max=-0.1", "speed.max"),
            ("speed.max=4.5", "speed.max"),
            ("speed.max=NaN", "speed.max"),
            ("speed.max=inf", "speed.max"),
            ("damage.max=5", "damage.max"),
            ("speed.half-level=0", "speed.half-level"),
            ("damage.half-level=-3", "damage.half-level"),
            ("detection.half-level=0", "detection.half-level"),
            ("level.cap=10001", "level.cap"),
            ("level.cap=-1", "level.cap"),
            ("level.cap=1.5", "level.cap"),
            ("detection.max-blocks=33", "detection.max-blocks"),
            ("tracking.memory-ticks=59", "tracking.memory-ticks"),
            ("tracking.refresh-ticks=0", "tracking.refresh-ticks"),
            ("tracking.max-distance=-1", "tracking.max-distance"),
            ("parkour.check-interval=0", "parkour.check-interval"),
            ("parkour.speed-noise=1.5", "parkour.speed-noise"),
            ("lunge.chance=2", "lunge.chance"),
            ("burst.shots=0", "burst.shots"),
            ("burst.shots=11", "burst.shots"),
            ("burst.damage-scale=11", "burst.damage-scale"),
            ("speed.enabled=maybe", "speed.enabled"),
            ("hints=1", "hints"),
            ("mobs=zombie,dragon", "mobs"),
            ("exempt.players=a b", "exempt.players"),
        ] {
            assert_eq!(first_error(text).key, key, "{text}");
        }
        assert!(first_error("mobs=zombie,dragon").message.contains("'dragon'"));
    }

    #[test]
    fn all_the_invalid_lines_are_collected() {
        let errs = DmdConfig::parse("speed.max=x\nlevel.cap=-9\nburst.shots=99\n").unwrap_err();
        assert_eq!(errs.iter().map(|e| e.line).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn cross_field_rules() {
        assert_eq!(first_error("lunge.min-distance=6").key, "lunge.min-distance");
        assert_eq!(first_error("lunge.max-distance=1.5").key, "lunge.min-distance");
        assert!(DmdConfig::parse("lunge.min-distance=1\nlunge.max-distance=1.5").is_ok());
    }

    #[test]
    fn validate_checks_a_struct_built_in_code() {
        assert!(DmdConfig::default().validate().is_empty());
        let c = DmdConfig { speed_half_level: 0, burst_shots: 0, tracking_memory_ticks: 10, ..DmdConfig::default() };
        assert_eq!(c.validate().len(), 3);
    }

    #[test]
    fn mobs_text_is_in_file_order_and_case_blanks_and_duplicates_are_normalised() {
        let c = DmdConfig::parse("mobs = Creeper , zombie,zombie\n").unwrap();
        assert!(c.mob_enabled("zombie") && c.mob_enabled("creeper") && !c.mob_enabled("skeleton"));
        assert_eq!(c.entries()[0], ("mobs".to_string(), "zombie,creeper".to_string()));
        let none = DmdConfig::parse("mobs=\n").unwrap();
        assert_eq!(none.mobs, 0);
        assert!(none.to_text().contains("\nmobs=\n"));
        assert!(!none.mob_enabled("zombie") && !none.mob_enabled("ghast"));
        assert!(DmdConfig::default().mob_enabled("enderman"));
    }

    #[test]
    fn exempt_players_are_lowercased_sorted_and_deduplicated() {
        let c = DmdConfig::parse("exempt.players = Bob, alice ,BOB,,Carol\n").unwrap();
        assert_eq!(c.exempt_players, ["alice", "bob", "carol"]);
        assert!(c.is_exempt("ALICE") && c.is_exempt("Carol") && !c.is_exempt("dave"));
        assert!(c.to_text().contains("\nexempt.players=alice,bob,carol\n"));
        assert!(DmdConfig::default().exempt_players.is_empty());
    }

    #[test]
    fn the_level_cap_applies_and_levels_never_go_negative() {
        let c = DmdConfig::default();
        assert_eq!((c.effective_level(-5), c.effective_level(0), c.effective_level(500)), (0, 0, 500));
        let c = DmdConfig { level_cap: 60, ..DmdConfig::default() };
        assert_eq!((c.effective_level(59), c.effective_level(60), c.effective_level(61), c.effective_level(5000)), (59, 60, 60, 60));
    }
}
