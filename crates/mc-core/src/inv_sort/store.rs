//! The `rust-sorting.txt` text format (design 13): the player layouts, which layout each scope uses, versioned.
//!
//! This is the pure part: text in, text out. The client's store (file IO: atomic write, mtime reload) wraps it.
//! Lines the format does not know are kept (`extra`, written back as they were); a line of a known kind that does not
//! parse is reported in [`Parsed::problems`] and kept as a comment (`# unparsed: ...`), so it is reported once.
//! A file written by a newer format ([`Parsed::newer`]) is read as far as it goes and must not be written back.

use super::presets::preset;
use super::rank::{Pick, Prefer, ToolType};
use super::rules::{
    group_index, parse_slot_name, slot_name, subgroup_index, Layout, Rule, SlotState, MAX_RULES, SLOTS,
};
use super::groups_table::{GROUPS, SUBGROUPS};

/// The format number this build writes and reads.
pub const FORMAT: u32 = 1;

const HEADER: &str = "# Rust inventory sorting (format 1). Written by the game: change it in game (Options > Extensions > Quality of Life > Inventory Sorting).";
const HEADER_PREFIX: &str = "# Rust inventory sorting (format ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedLayout {
    pub name: String,
    pub layout: Layout,
}

/// Everything stored for one player name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerEntry {
    pub name: String,
    /// The player's last chosen layout (new scopes start with it).
    pub current: Option<String>,
    pub layouts: Vec<NamedLayout>,
    /// `scope -> layout name`.
    pub uses: Vec<(String, String)>,
    /// Lines of this player the format does not know (remembered chests, comments, later formats), without indentation.
    pub extra: Vec<String>,
}

impl PlayerEntry {
    pub fn new(name: &str) -> PlayerEntry {
        PlayerEntry { name: name.to_string(), current: None, layouts: Vec::new(), uses: Vec::new(), extra: Vec::new() }
    }

    pub fn layout(&self, name: &str) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.name == name).map(|l| &l.layout)
    }

    /// Stores (or replaces) a layout under `name`.
    pub fn set_layout(&mut self, name: &str, layout: Layout) {
        match self.layouts.iter_mut().find(|l| l.name == name) {
            Some(l) => l.layout = layout,
            None => self.layouts.push(NamedLayout { name: name.to_string(), layout }),
        }
    }

    /// Deletes a layout; scopes that used it fall back to `current` / Standard.
    pub fn remove_layout(&mut self, name: &str) {
        self.layouts.retain(|l| l.name != name);
        self.uses.retain(|u| u.1 != name);
        if self.current.as_deref() == Some(name) {
            self.current = None;
        }
    }

    /// The editor's "Used Here": `scope` uses layout `name`, and `name` becomes the layout new scopes start with.
    pub fn select(&mut self, scope: &str, name: &str) {
        match self.uses.iter_mut().find(|u| u.0 == scope) {
            Some(u) => u.1 = name.to_string(),
            None => self.uses.push((scope.to_string(), name.to_string())),
        }
        self.current = Some(name.to_string());
    }

    /// The layout that applies in `scope` (design 5.4): the scope's own, else the last chosen, else Standard. A name
    /// without a stored layout resolves to the built-in preset of that name, or to the empty layout.
    pub fn active(&self, scope: &str) -> (String, Layout) {
        let name = self
            .uses
            .iter()
            .find(|u| u.0 == scope)
            .map(|u| u.1.clone())
            .or_else(|| self.current.clone())
            .unwrap_or_else(|| "Standard".to_string());
        let layout = self.layout(&name).cloned().or_else(|| preset(&name)).unwrap_or_default();
        (name, layout)
    }
}

/// The whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortingFile {
    /// The format number the text declared (`FORMAT` for a new file).
    pub format: u32,
    /// Comment and unknown lines before the first player.
    pub preamble: Vec<String>,
    pub players: Vec<PlayerEntry>,
}

/// A line that was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// 1-based line number.
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Parsed {
    pub file: SortingFile,
    pub problems: Vec<Problem>,
    /// The file declares a newer format than [`FORMAT`]: do not write it back.
    pub newer: bool,
}

impl Default for SortingFile {
    fn default() -> Self {
        SortingFile { format: FORMAT, preamble: Vec::new(), players: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Quoted(String),
    Semi,
    Eq,
}

fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    while let Some(&c) = it.peek() {
        match c {
            c if c.is_whitespace() => {
                it.next();
            }
            ';' => {
                it.next();
                out.push(Tok::Semi);
            }
            '=' => {
                it.next();
                out.push(Tok::Eq);
            }
            '"' => {
                it.next();
                let mut q = String::new();
                loop {
                    match it.next() {
                        None => return Err("unterminated quote".into()),
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(e @ ('"' | '\\')) => q.push(e),
                            _ => return Err("bad escape".into()),
                        },
                        Some(c) => q.push(c),
                    }
                }
                out.push(Tok::Quoted(q));
            }
            _ => {
                let mut w = String::new();
                while let Some(&c) = it.peek() {
                    if c.is_whitespace() || matches!(c, ';' | '=' | '"') {
                        break;
                    }
                    w.push(c);
                    it.next();
                }
                out.push(Tok::Word(w));
            }
        }
    }
    Ok(out)
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            '\n' | '\r' => o.push(' '),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn pick_word(p: Pick) -> &'static str {
    match p {
        Pick::Best => "best",
        Pick::MostWorn => "most_worn",
    }
}

fn rule_text(r: &Rule) -> String {
    match *r {
        Rule::Item { id, meta } => format!("item {id}:{meta}"),
        Rule::ItemType { id } => format!("type {id}"),
        Rule::Category { group, subgroup } => {
            let g = GROUPS[usize::from(group)].0;
            match subgroup {
                Some(s) => format!("category {}", quote(&format!("{g}/{}", SUBGROUPS[usize::from(s)].name))),
                None => format!("category {}", quote(g)),
            }
        }
        Rule::Tool { tool, pick, prefer } => {
            let mut s = format!("tool {} {}", tool.word(), pick_word(pick));
            if prefer != Prefer::Any {
                s.push_str(&format!(" prefer={}", prefer.word()));
            }
            s
        }
        Rule::Food => "food best".to_string(),
        Rule::BuildingBlock => "block most".to_string(),
    }
}

fn parse_rule(t: &[Tok]) -> Result<Rule, String> {
    let words: Vec<&str> = t.iter().map(|x| if let Tok::Word(w) = x { w.as_str() } else { "" }).collect();
    let int = |s: &str| s.parse::<i32>().map_err(|_| format!("`{s}` is not a number"));
    match (t.first(), t.len()) {
        (Some(Tok::Word(w)), 2) if w == "item" => {
            let (id, meta) = words[1].split_once(':').ok_or("item needs id:meta")?;
            Ok(Rule::Item { id: int(id)?, meta: int(meta)? })
        }
        (Some(Tok::Word(w)), 2) if w == "type" => Ok(Rule::ItemType { id: int(words[1])? }),
        (Some(Tok::Word(w)), 2) if w == "category" => {
            let Tok::Quoted(name) = &t[1] else { return Err("category needs a quoted name".into()) };
            match name.split_once('/') {
                None => Ok(Rule::Category { group: group_index(name).ok_or(format!("no group `{name}`"))?, subgroup: None }),
                Some((g, s)) => {
                    let group = group_index(g).ok_or(format!("no group `{g}`"))?;
                    let sub = subgroup_index(group, s).ok_or(format!("no subgroup `{s}` in `{g}`"))?;
                    Ok(Rule::Category { group, subgroup: Some(sub) })
                }
            }
        }
        (Some(Tok::Word(w)), 2) if w == "food" && words[1] == "best" => Ok(Rule::Food),
        (Some(Tok::Word(w)), 2) if w == "block" && words[1] == "most" => Ok(Rule::BuildingBlock),
        (Some(Tok::Word(w)), 3 | 6) if w == "tool" => {
            let tool = ToolType::from_word(words[1]).ok_or(format!("no tool type `{}`", words[1]))?;
            let pick = match words[2] {
                "best" => Pick::Best,
                "most_worn" => Pick::MostWorn,
                o => return Err(format!("pick must be best or most_worn, not `{o}`")),
            };
            let prefer = if t.len() == 6 {
                if words[3] != "prefer" || t[4] != Tok::Eq {
                    return Err("expected prefer=<enchantment>".into());
                }
                let p = Prefer::from_word(words[5]).ok_or(format!("no preference `{}`", words[5]))?;
                if !p.applies_to(tool) {
                    return Err(format!("`{}` does not apply to {}", p.word(), tool.word()));
                }
                p
            } else {
                Prefer::Any
            };
            Ok(Rule::Tool { tool, pick, prefer })
        }
        _ => Err("not a rule".into()),
    }
}

/// `h1`, `m27`, but also `m28` or `h0`: a word that is meant to be a slot.
fn looks_like_slot(w: &str) -> bool {
    w.len() > 1 && w.starts_with(['h', 'm']) && w[1..].bytes().all(|b| b.is_ascii_digit())
}

fn parse_slot_rhs(t: &[Tok]) -> Result<SlotState, String> {
    if let [Tok::Word(w)] = t {
        match w.as_str() {
            "keep_empty" => return Ok(SlotState::KeepEmpty),
            "locked" => return Ok(SlotState::Locked),
            _ => {}
        }
    }
    let mut rules = Vec::new();
    for seg in t.split(|x| *x == Tok::Semi) {
        rules.push(parse_rule(seg)?);
    }
    if rules.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} rules per slot"));
    }
    Ok(SlotState::Rules(rules))
}

fn slot_state_text(s: &SlotState) -> Option<String> {
    match s {
        SlotState::KeepEmpty => Some("keep_empty".into()),
        SlotState::Locked => Some("locked".into()),
        SlotState::Rules(r) if r.is_empty() => None,
        SlotState::Rules(r) => Some(r.iter().map(rule_text).collect::<Vec<_>>().join(" ; ")),
    }
}

impl SortingFile {
    pub fn player(&self, name: &str) -> Option<&PlayerEntry> {
        self.players.iter().find(|p| p.name == name)
    }

    /// The entry of `name`, created when missing.
    pub fn player_mut(&mut self, name: &str) -> &mut PlayerEntry {
        let i = match self.players.iter().position(|p| p.name == name) {
            Some(i) => i,
            None => {
                self.players.push(PlayerEntry::new(name));
                self.players.len() - 1
            }
        };
        &mut self.players[i]
    }

    /// Whether this build may write the file back (it is not from a newer format).
    pub fn can_write(&self) -> bool {
        self.format <= FORMAT
    }

    pub fn parse(text: &str) -> Parsed {
        let mut file = SortingFile::default();
        let mut problems = Vec::new();
        let mut newer = false;
        let mut cur_player: Option<usize> = None;
        let mut cur_layout: Option<usize> = None;
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix(HEADER_PREFIX) {
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(v) = digits.parse::<u32>() {
                    file.format = v;
                    newer = v > FORMAT;
                }
                continue;
            }
            let keep = |file: &mut SortingFile, cur: Option<usize>, s: String| match cur {
                Some(p) => file.players[p].extra.push(s),
                None => file.preamble.push(s),
            };
            if line.starts_with('#') {
                keep(&mut file, cur_player, line.to_string());
                continue;
            }
            let toks = match tokenize(line) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(Problem { line: n + 1, message: e });
                    keep(&mut file, cur_player, format!("# unparsed: {line}"));
                    continue;
                }
            };
            let first = match toks.first() {
                Some(Tok::Word(w)) => w.as_str(),
                _ => "",
            };
            // the result of one known line: Ok(()) or the reason it was skipped
            let result: Result<(), String> = (|| -> Result<(), String> {
                match first {
                    "player" => {
                        let name = line["player".len()..].trim();
                        if name.is_empty() {
                            return Err("player needs a name".into());
                        }
                        let i = match file.players.iter().position(|p| p.name == name) {
                            Some(i) => i,
                            None => {
                                file.players.push(PlayerEntry::new(name));
                                file.players.len() - 1
                            }
                        };
                        cur_player = Some(i);
                        cur_layout = None;
                        Ok(())
                    }
                    "current" | "layout" | "use" | "kept" if cur_player.is_none() => Err(format!("`{first}` outside a player")),
                    "current" => match &toks[..] {
                        [_, Tok::Quoted(name)] => {
                            file.players[cur_player.unwrap()].current = Some(name.clone());
                            Ok(())
                        }
                        _ => Err("current needs a quoted layout name".into()),
                    },
                    "layout" => match &toks[..] {
                        [_, Tok::Quoted(name)] => {
                            let p = &mut file.players[cur_player.unwrap()];
                            let i = match p.layouts.iter().position(|l| &l.name == name) {
                                Some(i) => {
                                    p.layouts[i].layout = Layout::empty();
                                    i
                                }
                                None => {
                                    p.layouts.push(NamedLayout { name: name.clone(), layout: Layout::empty() });
                                    p.layouts.len() - 1
                                }
                            };
                            cur_layout = Some(i);
                            Ok(())
                        }
                        _ => Err("layout needs a quoted name".into()),
                    },
                    "use" => match &toks[..] {
                        [_, Tok::Word(scope), Tok::Eq, Tok::Quoted(name)] => {
                            let p = &mut file.players[cur_player.unwrap()];
                            match p.uses.iter_mut().find(|u| &u.0 == scope) {
                                Some(u) => u.1 = name.clone(),
                                None => p.uses.push((scope.clone(), name.clone())),
                            }
                            Ok(())
                        }
                        _ => Err("use needs `<scope> = \"<layout>\"`".into()),
                    },
                    "kept" => {
                        let l = cur_layout.ok_or("kept outside a layout")?;
                        let [_, Tok::Eq, names @ ..] = &toks[..] else { return Err("kept needs `= <slots>`".into()) };
                        let mut slots = Vec::new();
                        for t in names {
                            let Tok::Word(w) = t else { return Err("kept lists slot names".into()) };
                            slots.push(parse_slot_name(w).ok_or(format!("no slot `{w}`"))?);
                        }
                        let lay = &mut file.players[cur_player.unwrap()].layouts[l].layout;
                        for s in slots {
                            lay.slots[s].kept = true;
                        }
                        Ok(())
                    }
                    w if looks_like_slot(w) && toks.get(1) == Some(&Tok::Eq) => {
                        let slot = parse_slot_name(w).ok_or(format!("no slot `{w}`"))?;
                        let layout = cur_layout.ok_or("a slot line outside a layout")?;
                        let [_, Tok::Eq, rhs @ ..] = &toks[..] else { return Err("a slot line is `<slot> = <rules>`".into()) };
                        let state = parse_slot_rhs(rhs)?;
                        let lay = &mut file.players[cur_player.ok_or("a slot line outside a player")?].layouts[layout].layout;
                        lay.slots[slot].state = state;
                        Ok(())
                    }
                    // a kind of line this format does not know: kept as it is
                    _ => {
                        keep(&mut file, cur_player, line.to_string());
                        Ok(())
                    }
                }
            })();
            if let Err(message) = result {
                problems.push(Problem { line: n + 1, message });
                keep(&mut file, cur_player, format!("# unparsed: {line}"));
            }
        }
        Parsed { file, problems, newer }
    }

    /// The text of the file (always in [`FORMAT`]; check [`can_write`](Self::can_write) first for a loaded file).
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        o.push_str(HEADER);
        o.push('\n');
        for l in &self.preamble {
            o.push_str(l);
            o.push('\n');
        }
        for p in &self.players {
            o.push_str(&format!("player {}\n", p.name));
            if let Some(c) = &p.current {
                o.push_str(&format!("  current {}\n", quote(c)));
            }
            for l in &p.layouts {
                o.push_str(&format!("  layout {}\n", quote(&l.name)));
                debug_assert_eq!(l.layout.slots.len(), SLOTS);
                for (i, s) in l.layout.slots.iter().enumerate() {
                    if let Some(t) = slot_state_text(&s.state) {
                        o.push_str(&format!("    {} = {t}\n", slot_name(i)));
                    }
                }
                let kept: Vec<String> =
                    l.layout.slots.iter().enumerate().filter(|(_, s)| s.kept).map(|(i, _)| slot_name(i)).collect();
                if !kept.is_empty() {
                    o.push_str(&format!("    kept = {}\n", kept.join(" ")));
                }
            }
            for (scope, name) in &p.uses {
                o.push_str(&format!("  use {scope} = {}\n", quote(name)));
            }
            for e in &p.extra {
                o.push_str(&format!("  {e}\n"));
            }
        }
        o
    }
}
