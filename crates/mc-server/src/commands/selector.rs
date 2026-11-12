//! `TargetSelector`: `@p`, `@a`, `@r` (and `@f`, which matches the pattern but selects nothing) with their `[x,y,z,r,...]` /
//! `[key=value,...]` arguments, and `PlayerManager.getMatching`.

use super::{jv, CmdErr, Source, R};
use crate::Net;
use mc_core::world::World;
use mc_jvm::{JString, JavaHashMap};

/// The `Map<String, String>` of `TargetSelector.parseArgs` (a `HashMap`: the order of its keys decides, with the scores,
/// which `getScore` calls happen).
#[derive(Default)]
pub(crate) struct Args(JavaHashMap<String>);

impl Args {
    fn insert(&mut self, k: String, v: String) {
        self.0.insert(JString::from(k.as_str()), v);
    }

    pub(crate) fn get(&self, k: &str) -> Option<&String> {
        self.0.get(&JString::from(k))
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
impl std::ops::Index<&str> for Args {
    type Output = String;
    fn index(&self, k: &str) -> &String {
        self.get(k).expect("the key")
    }
}

/// `TARGET_SELECTOR_PATTERN` = `^@([parf])(?:\[([\w=,!-]*)\])?$`: the letter and the bracket contents.
fn pattern(s: &str) -> Option<(char, Option<&str>)> {
    let rest = s.strip_prefix('@')?;
    let mut it = rest.chars();
    let c = it.next()?;
    if !matches!(c, 'p' | 'a' | 'r' | 'f') {
        return None;
    }
    let after = &rest[1..];
    if after.is_empty() {
        return Some((c, None));
    }
    let inner = after.strip_prefix('[')?.strip_suffix(']')?;
    if inner.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '=' | ',' | '!' | '-')) {
        Some((c, Some(inner)))
    } else {
        None
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `TargetSelector.parseArgs`: the positional values (x, y, z, r) and then the `key=value` pairs. The two regular expressions
/// are anchored with `\G`, so each `find()` can only continue where the last match ended (and none can follow an empty one).
fn parse_args(s: Option<&str>) -> Args {
    let mut map = Args::default();
    let Some(s) = s else { return map };
    let b: Vec<char> = s.chars().collect();
    // VALUE_PATTERN = \G([-!]?[\w-]*)(?:$|,)
    let mut pos = 0usize;
    let mut idx = 0;
    let mut end: i64 = -1;
    loop {
        let mut q = pos;
        if q < b.len() && (b[q] == '-' || b[q] == '!') {
            q += 1;
        }
        while q < b.len() && (is_word(b[q]) || b[q] == '-') {
            q += 1;
        }
        if !(q == b.len() || b[q] == ',') {
            break;
        }
        let group: String = b[pos..q].iter().collect();
        let next = if q < b.len() { q + 1 } else { q };
        let key = match idx {
            0 => Some("x"),
            1 => Some("y"),
            2 => Some("z"),
            3 => Some("r"),
            _ => None,
        };
        idx += 1;
        if let Some(k) = key {
            if !group.is_empty() {
                map.insert(k.to_string(), group);
            }
        }
        let empty = next == pos;
        end = next as i64;
        pos = next;
        if empty {
            break;
        }
    }
    // ARG_PATTERN = \G(\w+)=([-!]?[\w-]*)(?:$|,) over the rest
    if end < b.len() as i64 {
        let start = if end == -1 { 0 } else { end as usize };
        let mut pos = start;
        loop {
            let mut q = pos;
            while q < b.len() && is_word(b[q]) {
                q += 1;
            }
            if q == pos || q >= b.len() || b[q] != '=' {
                break;
            }
            let key: String = b[pos..q].iter().collect();
            let mut v = q + 1;
            let vs = v;
            if v < b.len() && (b[v] == '-' || b[v] == '!') {
                v += 1;
            }
            while v < b.len() && (is_word(b[v]) || b[v] == '-') {
                v += 1;
            }
            let value: String = b[vs..v].iter().collect();
            if v == b.len() {
                map.insert(key, value);
                break;
            } else if b[v] == ',' {
                map.insert(key, value);
                pos = v + 1;
            } else {
                break;
            }
        }
    }
    map
}

/// `MathHelper.parseInt(s, default)`.
fn parse_int_or(s: Option<&String>, default: i32) -> i32 {
    s.and_then(|v| jv::parse_int(v)).unwrap_or(default)
}

fn target_count(c: char) -> i32 {
    if c == 'a' {
        0
    } else {
        1
    }
}

/// `TargetSelector.matchesMultiple(s)`.
pub fn matches_multiple(s: &str) -> bool {
    match pattern(s) {
        Some((c, inner)) => {
            let args = parse_args(inner);
            parse_int_or(args.get("c"), target_count(c)) != 1
        }
        None => false,
    }
}

/// `TargetSelector.isValid(s)`.
pub fn is_valid(s: &str) -> bool {
    pattern(s).is_some()
}

impl Net {
    /// `TargetSelector.select(source, s)`: the indices of the selected players (`Ok(None)`: `null`, the string is no selector or `@f`; `Err`:
    /// the exception `@r` throws, `Collections.shuffle(null)` with nobody online or `subList(0, c)` of a negative count).
    pub(crate) fn select(&mut self, world: &mut World, src: &Source, s: &str) -> R<Option<Vec<usize>>> {
        let Some((kind, inner)) = pattern(s) else { return Ok(None) };
        let args = parse_args(inner);
        let (mut min_r, mut max_r, mut min_xp, mut max_xp) = (0i32, 0i32, 0i32, i32::MAX);
        let mut count = target_count(kind);
        let mut mode = -1;
        let (mut x, mut y, mut z) = self.source_block_pos(world, src);
        let mut name: Option<String> = None;
        let mut team: Option<String> = None;
        let mut in_world = false;
        // (the scoreboard scores: `score_<objective>[_min]=value`)
        // (`parseScoreboardScores`: a `HashMap` made from the arguments' key order)
        let mut scores: JavaHashMap<i32> = JavaHashMap::new();
        for (k, v) in args.0.iter() {
            let k = k.to_string_lossy();
            if k.starts_with("score_") && k.len() > "score_".len() {
                scores.insert(JString::from(&k["score_".len()..]), parse_int_or(Some(v), 1));
            }
        }
        if let Some(v) = args.get("rm") {
            min_r = parse_int_or(Some(v), min_r);
            in_world = true;
        }
        if let Some(v) = args.get("r") {
            max_r = parse_int_or(Some(v), max_r);
            in_world = true;
        }
        if let Some(v) = args.get("lm") {
            min_xp = parse_int_or(Some(v), min_xp);
        }
        if let Some(v) = args.get("l") {
            max_xp = parse_int_or(Some(v), max_xp);
        }
        if let Some(v) = args.get("x") {
            x = parse_int_or(Some(v), x);
            in_world = true;
        }
        if let Some(v) = args.get("y") {
            y = parse_int_or(Some(v), y);
            in_world = true;
        }
        if let Some(v) = args.get("z") {
            z = parse_int_or(Some(v), z);
            in_world = true;
        }
        if let Some(v) = args.get("m") {
            mode = parse_int_or(Some(v), mode);
        }
        if let Some(v) = args.get("c") {
            count = parse_int_or(Some(v), count);
        }
        if let Some(v) = args.get("team") {
            team = Some(v.clone());
        }
        if let Some(v) = args.get("name") {
            name = Some(v.clone());
        }
        let dim = if in_world { Some(self.source_dimension(src)) } else { None };
        match kind {
            'p' | 'a' => Ok(Some(self.get_matching(world, (x, y, z), min_r, max_r, count, mode, min_xp, max_xp, &scores, name, team, dim).unwrap_or_default())),
            'r' => {
                let list = self.get_matching(world, (x, y, z), min_r, max_r, 0, mode, min_xp, max_xp, &scores, name, team, dim);
                // Collections.shuffle(null) is a NullPointerException; subList(0, negative) an IllegalArgumentException (both end as
                // `commands.generic.exception`)
                let Some(mut list) = list else { return Err(CmdErr::throwable("NullPointerException")) };
                let rnd = self.shuffle_random();
                jv::shuffle(&mut list, rnd);
                if count < 0 {
                    return Err(CmdErr::throwable("IllegalArgumentException"));
                }
                list.truncate((count as usize).min(list.len()));
                Ok(Some(list))
            }
            _ => Ok(None),
        }
    }

    /// `PlayerManager.getMatching(...)`: None when nobody is online.
    #[allow(clippy::too_many_arguments)]
    fn get_matching(
        &self,
        world: &mut World,
        pos: (i32, i32, i32),
        min_r: i32,
        max_r: i32,
        count: i32,
        mode: i32,
        min_levels: i32,
        max_levels: i32,
        scores: &JavaHashMap<i32>,
        mut name: Option<String>,
        mut team: Option<String>,
        dim: Option<i32>,
    ) -> Option<Vec<usize>> {
        if self.players.is_empty() {
            return None;
        }
        let reverse = count < 0;
        let name_neg = name.as_ref().is_some_and(|n| n.starts_with('!'));
        let team_neg = team.as_ref().is_some_and(|n| n.starts_with('!'));
        let r2_min = min_r.wrapping_mul(min_r);
        let r2_max = max_r.wrapping_mul(max_r);
        let n = count.wrapping_abs();
        if name_neg {
            name = name.map(|s| s[1..].to_string());
        }
        if team_neg {
            team = team.map(|s| s[1..].to_string());
        }
        let mut found: Vec<usize> = Vec::new();
        for i in 0..self.players.len() {
            let (p_game_mode, p_xp_level) = {
                let p = self.player_ref(world, i);
                (p.game_mode, p.xp_level)
            };
            if dim.is_some_and(|d| d != self.players[i].dim) {
                continue;
            }
            if let Some(nm) = &name {
                // (`var14 != playerName.equalsIgnoreCase(name)` must hold)
                if name_neg == nm.eq_ignore_ascii_case(&self.players[i].name) {
                    continue;
                }
            }
            if let Some(tm) = &team {
                // (a player on no team: the team name is "")
                let team_name = world.sb_team_of(&self.players[i].name).map(|t| world.scoreboard.team(t).name.to_string_lossy()).unwrap_or_default();
                if team_neg == tm.eq_ignore_ascii_case(&team_name) {
                    continue;
                }
            }
            if min_r > 0 || max_r > 0 {
                let (bx, by, bz) = self.player_block_pos(world, i);
                // Vec3i.squaredDistanceTo: float math
                // (int subtraction: it wraps)
                let dx = pos.0.wrapping_sub(bx) as f32;
                let dy = pos.1.wrapping_sub(by) as f32;
                let dz = pos.2.wrapping_sub(bz) as f32;
                let d = dx * dx + dy * dy + dz * dz;
                if (min_r > 0 && d < r2_min as f32) || (max_r > 0 && d > r2_max as f32) {
                    continue;
                }
            }
            // doesPlayerMatchScores
            if !Self::does_player_match_scores(world, &self.players[i].name, scores) {
                continue;
            }
            if (mode == -1 || mode == p_game_mode) && (min_levels <= 0 || p_xp_level >= min_levels) && p_xp_level <= max_levels {
                found.push(i);
            }
        }
        // Collections.sort(list, DistancePlayerSorter(pos)): stable
        let dist = |i: usize| -> f64 {
            let p = self.player_ref(world, i);
            let dx = p.base.x - pos.0 as f64;
            let dy = p.base.y - pos.1 as f64;
            let dz = p.base.z - pos.2 as f64;
            dx * dx + dy * dy + dz * dz
        };
        found.sort_by(|&a, &b| dist(a).partial_cmp(&dist(b)).unwrap_or(std::cmp::Ordering::Equal));
        if reverse {
            found.reverse();
        }
        if n > 0 {
            found.truncate((n as usize).min(found.len()));
        }
        Some(found)
    }

    /// `PlayerManager.doesPlayerMatchScores(player, scores)`: `score_<objective>=n` is a maximum, `score_<objective>_min=n` a
    /// minimum; a missing objective fails the player; `getScore` makes the score entry that is not there (and stops at the
    /// first condition that fails).
    fn does_player_match_scores(world: &mut World, player: &str, scores: &JavaHashMap<i32>) -> bool {
        if scores.is_empty() {
            return true;
        }
        for (key, &want) in scores.iter() {
            let mut name = key.to_string_lossy();
            let mut is_min = false;
            if name.ends_with("_min") && name.len() > 4 {
                is_min = true;
                name.truncate(name.len() - 4);
            }
            let Some(obj) = world.scoreboard.get_objective(&JString::from(name.as_str())) else { return false };
            let v = world.scoreboard.get_score(&JString::from(player), obj);
            if v < want && is_min {
                return false;
            }
            if v > want && !is_min {
                return false;
            }
        }
        true
    }

    /// `TargetSelector.getSelectionAsText(source, s)`: the display names, as `a, b and c`; None when nothing is selected.
    pub(crate) fn selection_as_text(&mut self, world: &mut World, src: &Source, s: &str) -> R<Option<String>> {
        let Some(sel) = self.select(world, src, s)? else { return Ok(None) };
        if sel.is_empty() {
            return Ok(None);
        }
        let names: Vec<String> = sel.iter().map(|&i| world.player_display_name(&self.players[i].name)).collect();
        Ok(Some(jv::list_args(&names)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert_eq!(pattern("@p"), Some(('p', None)));
        assert_eq!(pattern("@a[r=5,m=1]"), Some(('a', Some("r=5,m=1"))));
        assert_eq!(pattern("@e"), None);
        assert_eq!(pattern("@a[r=5"), None);
        assert_eq!(pattern("@a[r 5]"), None);
        assert!(matches_multiple("@a"));
        assert!(!matches_multiple("@p"));
        assert!(!matches_multiple("@r"));
        assert!(matches_multiple("@r[c=2]"));
        assert!(!matches_multiple("@a[c=1]"));
    }

    #[test]
    fn args() {
        let m = parse_args(Some("1,2,3,4"));
        assert_eq!((m["x"].as_str(), m["y"].as_str(), m["z"].as_str(), m["r"].as_str()), ("1", "2", "3", "4"));
        let m = parse_args(Some("r=5,m=1"));
        assert_eq!((m["r"].as_str(), m["m"].as_str()), ("5", "1"));
        let m = parse_args(Some("1,2,3,5,m=1,c=-1"));
        assert_eq!((m["x"].as_str(), m["r"].as_str(), m["m"].as_str(), m["c"].as_str()), ("1", "5", "1", "-1"));
        let m = parse_args(Some("name=!Steve"));
        assert_eq!(m["name"], "!Steve");
        assert!(parse_args(Some("")).is_empty());
    }
}
