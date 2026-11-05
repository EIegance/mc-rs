//! BEDROCK-TNT (an extension, not vanilla; default off): bedrock can be broken with a lot of TNT. Design: docs/decisions/pending/bedrock-tnt.md.
//!
//! Pure data and arithmetic here (the config, the damage formula, the per-block damage map and its text form); `world/bedrock_tnt.rs` applies
//! it to a world. With the extension off `World.bedrock_tnt` is `None` and nothing in here is reached.

use std::collections::BTreeMap;
use std::sync::Arc;

/// The block id of bedrock.
pub const BEDROCK: i32 = 7;

/// The documented key of the parameter file `bedrock-tnt.properties`.
pub struct KeyDoc {
    pub key: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
}

pub const KEYS: &[KeyDoc] = &[
    KeyDoc { key: "base.damage", default: "0.10", doc: "Damage (0..1, 1 breaks the block) one TNT blast (power 4) does to a bedrock block next to it. 0.10 means 10 separate blasts." },
    KeyDoc {
        key: "power.exponent",
        default: "1.48",
        doc: "Blasts that go off together (see group.ticks) add their powers, and the damage grows with (total power / 4) to this exponent. 1.48 makes 10 TNT at once do about 3 times the damage of 10 TNT one after another; 1 makes them equal.",
    },
    KeyDoc { key: "group.ticks", default: "2", doc: "Blasts within this many ticks of the first one (and within group.radius of one of its members) count as one blast." },
    KeyDoc { key: "group.radius", default: "4.0", doc: "Largest distance in blocks between the centres of blasts that count as one." },
    KeyDoc { key: "full.distance", default: "1.5", doc: "Distance in blocks from the blast centre to a bedrock block centre up to which the block takes the full damage." },
    KeyDoc { key: "reach.factor", default: "1.5", doc: "The damage falls to 0 at a distance of reach.factor * sqrt(total power) blocks (4.5 at power 9 and 3.0 at power 4)." },
    KeyDoc { key: "decay.after.ticks", default: "6000", doc: "Ticks without new damage (6000 = 5 minutes) after which a damaged block starts to heal." },
    KeyDoc { key: "decay.ticks", default: "600", doc: "Ticks a block takes to heal from full damage to none once it started." },
    KeyDoc {
        key: "shield.one",
        default: "0.3",
        doc: "A bedrock block with ONE other bedrock block between it and the blast centre (along the straight line) takes this fraction of the damage a bare block would. Blocks of other kinds do not shield.",
    },
    KeyDoc { key: "shield.two", default: "0.1", doc: "The same with TWO bedrock blocks in between. With three or more in between a block takes nothing." },
    KeyDoc { key: "refresh.ticks", default: "200", doc: "How often (ticks) the crack of every damaged block is sent again to the players near it (the client forgets a crack after 400 ticks)." },
];

/// The parameters, with the file's keys.
#[derive(Clone, Debug, PartialEq)]
pub struct BedrockConfig {
    pub base_damage: f32,
    pub power_exponent: f32,
    pub group_ticks: i64,
    pub group_radius: f64,
    pub full_distance: f64,
    pub reach_factor: f64,
    pub decay_after_ticks: i64,
    pub decay_ticks: i64,
    pub refresh_ticks: i64,
    pub shield_one: f32,
    pub shield_two: f32,
}

impl Default for BedrockConfig {
    fn default() -> Self {
        BedrockConfig {
            base_damage: 0.10,
            power_exponent: 1.48,
            group_ticks: 2,
            group_radius: 4.0,
            full_distance: 1.5,
            reach_factor: 1.5,
            decay_after_ticks: 6000,
            decay_ticks: 600,
            refresh_ticks: 200,
            shield_one: 0.3,
            shield_two: 0.1,
        }
    }
}

/// What parsing a file found.
#[derive(Debug)]
pub struct Parsed {
    pub config: BedrockConfig,
    /// (line, key) of the keys that are not parameters.
    pub unknown: Vec<(usize, String)>,
    /// The documented keys the file lacks.
    pub missing: Vec<String>,
}

impl BedrockConfig {
    /// The file text: every key with its comment and its value.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for d in KEYS {
            out.push('\n');
            out.push_str(&render_key(d, &self.value_of(d.key)));
        }
        out
    }

    fn value_of(&self, key: &str) -> String {
        match key {
            "base.damage" => self.base_damage.to_string(),
            "power.exponent" => self.power_exponent.to_string(),
            "group.ticks" => self.group_ticks.to_string(),
            "group.radius" => format!("{:?}", self.group_radius),
            "full.distance" => format!("{:?}", self.full_distance),
            "reach.factor" => format!("{:?}", self.reach_factor),
            "decay.after.ticks" => self.decay_after_ticks.to_string(),
            "decay.ticks" => self.decay_ticks.to_string(),
            "refresh.ticks" => self.refresh_ticks.to_string(),
            "shield.one" => self.shield_one.to_string(),
            "shield.two" => self.shield_two.to_string(),
            _ => String::new(),
        }
    }

    /// Parses a file (`key=value` lines, `#` comments); one message per bad line.
    pub fn parse_report(text: &str) -> Result<Parsed, Vec<String>> {
        let mut c = BedrockConfig::default();
        let mut seen = Vec::new();
        let mut unknown = Vec::new();
        let mut errs = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let Some(p) = line.find(['=', ':']) else {
                errs.push(format!("line {}: '{}' is not key=value", i + 1, line));
                continue;
            };
            let (key, value) = (line[..p].trim(), line[p + 1..].trim());
            let bad = |why: &str| format!("line {}: {}: {} (got '{}')", i + 1, key, why, value);
            let res: Result<(), String> = match key {
                "base.damage" => value.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).map(|v| c.base_damage = v).ok_or_else(|| bad("a number from 0 to 1")),
                "power.exponent" => value.parse::<f32>().ok().filter(|v| (0.5..=4.0).contains(v)).map(|v| c.power_exponent = v).ok_or_else(|| bad("a number from 0.5 to 4")),
                "group.ticks" => value.parse::<i64>().ok().filter(|v| (0..=100).contains(v)).map(|v| c.group_ticks = v).ok_or_else(|| bad("a whole number from 0 to 100")),
                "group.radius" => value.parse::<f64>().ok().filter(|v| (0.0..=64.0).contains(v)).map(|v| c.group_radius = v).ok_or_else(|| bad("a number from 0 to 64")),
                "full.distance" => value.parse::<f64>().ok().filter(|v| (0.5..=16.0).contains(v)).map(|v| c.full_distance = v).ok_or_else(|| bad("a number from 0.5 to 16")),
                "reach.factor" => value.parse::<f64>().ok().filter(|v| (0.1..=16.0).contains(v)).map(|v| c.reach_factor = v).ok_or_else(|| bad("a number from 0.1 to 16")),
                "decay.after.ticks" => value.parse::<i64>().ok().filter(|v| (0..=100_000_000).contains(v)).map(|v| c.decay_after_ticks = v).ok_or_else(|| bad("a whole number of ticks")),
                "decay.ticks" => value.parse::<i64>().ok().filter(|v| (1..=100_000_000).contains(v)).map(|v| c.decay_ticks = v).ok_or_else(|| bad("a whole number of ticks, at least 1")),
                "refresh.ticks" => value.parse::<i64>().ok().filter(|v| (20..=380).contains(v)).map(|v| c.refresh_ticks = v).ok_or_else(|| bad("a whole number of ticks from 20 to 380")),
                "shield.one" => value.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).map(|v| c.shield_one = v).ok_or_else(|| bad("a number from 0 to 1")),
                "shield.two" => value.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).map(|v| c.shield_two = v).ok_or_else(|| bad("a number from 0 to 1")),
                _ => {
                    unknown.push((i + 1, key.to_string()));
                    Ok(())
                }
            };
            if let Err(e) = res {
                errs.push(e);
            } else if KEYS.iter().any(|d| d.key == key) {
                seen.push(key.to_string());
            }
        }
        if !errs.is_empty() {
            return Err(errs);
        }
        let missing = KEYS.iter().filter(|d| !seen.iter().any(|s| s == d.key)).map(|d| d.key.to_string()).collect();
        Ok(Parsed { config: c, unknown, missing })
    }

    /// The radius (blocks) past which a blast of total `power` does nothing.
    pub fn reach(&self, power: f32) -> f64 {
        (self.reach_factor * (power.max(0.0) as f64).sqrt()).max(self.full_distance).min(24.0)
    }

    /// The damage a combined blast of total `power` does to a bedrock block whose centre is `d` blocks from its centre
    /// (before the cap of 1): `base * (power / 4) ^ exponent * falloff(d)`, the falloff 1 up to `full.distance` and then
    /// `(1 - t)^2` of the way `t` to the reach.
    pub fn damage_at(&self, power: f32, d: f64) -> f32 {
        let reach = self.reach(power);
        let falloff = if d <= self.full_distance {
            1.0
        } else if d >= reach {
            0.0
        } else {
            let t = (d - self.full_distance) / (reach - self.full_distance);
            (1.0 - t) * (1.0 - t)
        };
        self.base_damage * (power / 4.0).max(0.0).powf(self.power_exponent) * falloff as f32
    }
}

impl BedrockConfig {
    /// The share of the damage a bedrock block keeps with `between` other bedrock blocks between it and the blast centre:
    /// 1 for none, `shield.one`, `shield.two`, and 0 for three or more (the geometric falloff is cut off there).
    pub fn shield_factor(&self, between: u32) -> f32 {
        match between {
            0 => 1.0,
            1 => self.shield_one,
            2 => self.shield_two,
            _ => 0.0,
        }
    }
}

/// How many bedrock blocks shield the `target` cell from `from`: the fewest on the straight lines to the cell's centre and to the centres of
/// its six faces (a block is exposed when any of them is open, so a flat floor is not shielded by its own near cells at a grazing angle).
/// Stops counting at `cap`.
pub fn bedrock_between(from: (f64, f64, f64), target: (i32, i32, i32), cap: u32, mut is_bedrock: impl FnMut(i32, i32, i32) -> bool) -> u32 {
    let c = (target.0 as f64 + 0.5, target.1 as f64 + 0.5, target.2 as f64 + 0.5);
    let mut best = bedrock_on_line(from, target, c, cap, &mut is_bedrock);
    for (dx, dy, dz) in [(-0.5, 0.0, 0.0), (0.5, 0.0, 0.0), (0.0, -0.5, 0.0), (0.0, 0.5, 0.0), (0.0, 0.0, -0.5), (0.0, 0.0, 0.5)] {
        if best == 0 {
            break;
        }
        best = best.min(bedrock_on_line(from, target, (c.0 + dx, c.1 + dy, c.2 + dz), cap, &mut is_bedrock));
    }
    best
}

/// The bedrock cells strictly between the cell containing `from` and the `target` cell on the line from `from` to `end` (a point of the
/// target cell; cells the line only touches at an edge or corner do not count). Stops counting at `cap`.
fn bedrock_on_line(from: (f64, f64, f64), target: (i32, i32, i32), end: (f64, f64, f64), cap: u32, is_bedrock: &mut impl FnMut(i32, i32, i32) -> bool) -> u32 {
    let dir = [end.0 - from.0, end.1 - from.1, end.2 - from.2];
    let mut cell = [from.0.floor() as i32, from.1.floor() as i32, from.2.floor() as i32];
    let goal = [target.0, target.1, target.2];
    let org = [from.0, from.1, from.2];
    let mut step = [0i32; 3];
    let mut t_max = [f64::INFINITY; 3];
    let mut t_delta = [f64::INFINITY; 3];
    for a in 0..3 {
        if dir[a] > 0.0 {
            step[a] = 1;
            t_delta[a] = 1.0 / dir[a];
            t_max[a] = ((cell[a] + 1) as f64 - org[a]) / dir[a];
        } else if dir[a] < 0.0 {
            step[a] = -1;
            t_delta[a] = -1.0 / dir[a];
            t_max[a] = (org[a] - cell[a] as f64) / -dir[a];
        }
    }
    let mut count = 0;
    // Each step crosses one boundary (or several at once at an exact edge/corner); the walk ends in the target cell.
    for _ in 0..4096 {
        if cell == goal {
            break;
        }
        let t = t_max[0].min(t_max[1]).min(t_max[2]);
        if t > 1.0 + 1e-9 {
            break;
        }
        for a in 0..3 {
            if step[a] != 0 && (t_max[a] - t).abs() <= 1e-9 {
                cell[a] += step[a];
                t_max[a] += t_delta[a];
            }
        }
        if cell != goal && is_bedrock(cell[0], cell[1], cell[2]) {
            count += 1;
            if count >= cap {
                break;
            }
        }
    }
    count
}

/// One key with its comment lines.
pub fn render_key(d: &KeyDoc, value: &str) -> String {
    let mut out = String::new();
    for l in d.doc.split('\n') {
        out.push_str("# ");
        out.push_str(l);
        out.push('\n');
    }
    out.push_str(&format!("# default: {}\n{}={}\n", d.default, d.key, value));
    out
}

/// A block takes this much damage short of 1 and still breaks (the sum of ten 0.1s in f32 is not exactly 1).
pub const BREAK_AT: f32 = 0.9999;

/// The crack stage (0..=9) of a damage in (0, 1).
pub fn stage_of(damage: f32) -> i32 {
    ((damage * 10.0).floor() as i32).clamp(0, 9)
}

/// The id a crack overlay has in a `BlockMiningProgress` packet: the "breaker" of one bedrock block (a number no entity has, one per block;
/// two blocks that share one only share a crack).
pub fn crack_id(x: i32, y: i32, z: i32) -> i32 {
    let h = (x.wrapping_mul(73_856_093)) ^ (y.wrapping_mul(19_349_663)) ^ (z.wrapping_mul(83_492_791));
    0x4000_0000 | (h & 0x3FFF_FFFF)
}

/// One blast of TNT or a TNT minecart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub power: f32,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub first_tick: i64,
    pub blasts: Vec<Blast>,
}

impl Group {
    pub fn total_power(&self) -> f32 {
        self.blasts.iter().map(|b| b.power).sum()
    }

    /// The power-weighted middle of the blasts.
    pub fn centre(&self) -> (f64, f64, f64) {
        let total: f64 = self.blasts.iter().map(|b| b.power as f64).sum::<f64>().max(1e-9);
        let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
        for b in &self.blasts {
            x += b.x * b.power as f64;
            y += b.y * b.power as f64;
            z += b.z * b.power as f64;
        }
        (x / total, y / total, z / total)
    }
}

/// The damage of one bedrock block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub damage: f32,
    /// The tick of the last damage (negative after a load: the age the file recorded).
    pub last_tick: i64,
}

/// The runtime of one world (one dimension).
#[derive(Debug)]
pub struct BedrockTnt {
    pub cfg: Arc<BedrockConfig>,
    /// Ticks this runtime has run.
    pub tick: i64,
    /// The damaged blocks, in position order.
    pub damage: BTreeMap<(i32, i32, i32), Entry>,
    pub groups: Vec<Group>,
    /// Where the damage is saved; written whenever it changes and once a minute while there is any.
    pub file: Option<std::path::PathBuf>,
    pub dirty: bool,
    pub last_save: i64,
    pub last_refresh: i64,
}

/// The file's first line.
const FILE_HEADER: &str = "# bedrock-tnt damage v1: x y z damage age-in-ticks";

impl BedrockTnt {
    pub fn new(cfg: Arc<BedrockConfig>) -> BedrockTnt {
        BedrockTnt { cfg, tick: 0, damage: BTreeMap::new(), groups: Vec::new(), file: None, dirty: false, last_save: 0, last_refresh: 0 }
    }

    /// A blast of TNT or a TNT minecart: joins the open group it belongs to, else opens one.
    pub fn add_blast(&mut self, b: Blast) {
        let (window, radius) = (self.cfg.group_ticks, self.cfg.group_radius);
        let tick = self.tick;
        for g in self.groups.iter_mut() {
            if tick - g.first_tick <= window && g.blasts.iter().any(|o| ((o.x - b.x).powi(2) + (o.y - b.y).powi(2) + (o.z - b.z).powi(2)).sqrt() <= radius) {
                g.blasts.push(b);
                return;
            }
        }
        self.groups.push(Group { first_tick: tick, blasts: vec![b] });
    }

    /// The groups whose window has passed.
    pub fn take_ready(&mut self) -> Vec<Group> {
        let (tick, window) = (self.tick, self.cfg.group_ticks);
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.groups.len() {
            if tick - self.groups[i].first_tick > window {
                ready.push(self.groups.remove(i));
            } else {
                i += 1;
            }
        }
        ready
    }

    /// The file text.
    pub fn to_text(&self) -> String {
        let mut out = format!("{FILE_HEADER}\n");
        for (&(x, y, z), e) in &self.damage {
            out.push_str(&format!("{x} {y} {z} {} {}\n", e.damage, (self.tick - e.last_tick).max(0)));
        }
        out
    }

    /// Loads the file text (bad lines are skipped); the ages become `last_tick`s before the runtime's tick 0.
    pub fn load_text(&mut self, text: &str) {
        self.damage.clear();
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if line.starts_with('#') || f.len() != 5 {
                continue;
            }
            let (Ok(x), Ok(y), Ok(z), Ok(d), Ok(age)) = (f[0].parse(), f[1].parse(), f[2].parse(), f[3].parse::<f32>(), f[4].parse::<i64>()) else { continue };
            if d > 0.0 && d < 1.0 {
                self.damage.insert((x, y, z), Entry { damage: d, last_tick: self.tick - age.max(0) });
            }
        }
    }

    /// Writes the file now (atomically); an error is ignored (the damage is a convenience, not world data worth a crash).
    pub fn save(&mut self) {
        self.dirty = false;
        self.last_save = self.tick;
        let Some(path) = &self.file else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        if std::fs::write(&tmp, self.to_text()).is_ok() && std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Reads the file (if any) into the map.
    pub fn load(&mut self) {
        if let Some(path) = &self.file {
            if let Ok(text) = std::fs::read_to_string(path) {
                self.load_text(&text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_do_what_the_design_says() {
        let c = BedrockConfig::default();
        assert!((c.damage_at(4.0, 1.0) - 0.10).abs() < 1e-6, "one TNT next to the block");
        assert!((c.damage_at(4.0, 1.5) - 0.10).abs() < 1e-6);
        let ten_at_once = c.damage_at(40.0, 1.0);
        assert!((ten_at_once / 1.0 - 0.10 * 10f32.powf(1.48)).abs() < 1e-4);
        assert!((ten_at_once / 1.0 - 3.0).abs() < 0.1, "10 at once do about 3 times the damage of 10 in a row (1.0): {ten_at_once}");
        assert!(c.damage_at(4.0, 2.2) < 0.10 && c.damage_at(4.0, 2.2) > 0.0);
        assert_eq!(c.damage_at(4.0, 3.0), 0.0);
        assert!(c.damage_at(4.0, 2.0) > c.damage_at(4.0, 2.5), "smoothly less with the distance");
    }

    #[test]
    fn bedrock_between_counts_the_blocks_on_the_line_and_not_the_corners() {
        let wall = |x: i32, _y: i32, _z: i32| (1..=3).contains(&x);
        // centre in x 0, target in x 3 (the third block of the wall): 2 in between; target x 2: 1; x 1: 0
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (3, 0, 0), 9, wall), 2);
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (2, 0, 0), 9, wall), 1);
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (1, 0, 0), 9, wall), 0);
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (-3, 0, 0), 9, wall), 0, "away from the wall");
        // an exact diagonal passes the corner of the cells at (1,0,0) and (0,1,0) without counting them
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (1, 1, 0), 9, |x, y, _| (x, y) == (1, 0) || (x, y) == (0, 1)), 0);
        assert_eq!(bedrock_between((0.5, 0.5, 0.5), (3, 0, 0), 1, wall), 1, "stops at the cap");
        let c = BedrockConfig::default();
        assert_eq!((c.shield_factor(0), c.shield_factor(1), c.shield_factor(2), c.shield_factor(3)), (1.0, 0.3, 0.1, 0.0));
    }

    #[test]
    fn the_default_file_text_parses_to_the_defaults() {
        let text = BedrockConfig::default().to_text();
        let p = BedrockConfig::parse_report(&text).unwrap();
        assert_eq!(p.config, BedrockConfig::default());
        assert!(p.missing.is_empty() && p.unknown.is_empty());
        let p = BedrockConfig::parse_report("base.damage=0.2\nwhat=1\n").unwrap();
        assert_eq!(p.config.base_damage, 0.2);
        assert_eq!(p.unknown, vec![(2, "what".to_string())]);
        assert_eq!(p.missing.len(), KEYS.len() - 1);
        assert!(BedrockConfig::parse_report("base.damage=2\n").is_err());
        assert!(BedrockConfig::parse_report("shield.one=1.5\n").is_err());
        assert!(BedrockConfig::parse_report("refresh.ticks=400\n").is_err(), "the client forgets a crack after 400 ticks");
    }

    #[test]
    fn blasts_group_by_time_and_place_and_the_file_round_trips() {
        let mut b = BedrockTnt::new(Arc::new(BedrockConfig::default()));
        b.add_blast(Blast { x: 0.0, y: 0.0, z: 0.0, power: 4.0 });
        b.add_blast(Blast { x: 3.0, y: 0.0, z: 0.0, power: 4.0 });
        b.add_blast(Blast { x: 20.0, y: 0.0, z: 0.0, power: 4.0 });
        assert_eq!(b.groups.len(), 2, "the far one is its own");
        b.tick = 3;
        b.add_blast(Blast { x: 0.0, y: 0.0, z: 0.0, power: 4.0 });
        assert_eq!(b.groups.len(), 3, "too late for the first group");
        b.tick = 5;
        let ready = b.take_ready();
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].total_power(), 8.0);
        b.damage.insert((1, 0, 2), Entry { damage: 0.5, last_tick: 0 });
        b.tick = 100;
        let text = b.to_text();
        let mut c = BedrockTnt::new(Arc::new(BedrockConfig::default()));
        c.load_text(&text);
        assert_eq!(c.damage.get(&(1, 0, 2)), Some(&Entry { damage: 0.5, last_tick: -100 }), "the age is kept");
    }
}
