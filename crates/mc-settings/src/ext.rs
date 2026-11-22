//! Extension parameter files (SET-6b): the schema of a commented `key=value` file, the line-preserving editor the Server Manager and the
//! server's file loader share, and the generic reader that gives any such file a schema from its own comments. **Data and text only, no
//! dependencies** (like the rest of `mc-settings`).
//!
//! The file format (the enchanting rework writes it, Dynamic Mob Difficulty follows it):
//!
//! ```text
//! # header lines (a blank line ends them)
//!
//! # ---- Section ----
//!
//! # One sentence: the tooltip. It ends with a full stop.
//! # More lines of explanation, then the type and range line ("Whole number, 0 to 1000.").
//! key=value
//! ```
//!
//! [`ExtKey`] is one key (its section, kind, default and comment); a file with a schema (the enchanting rework: [`crate::ext_ench`]) writes its
//! comments from it, so the explanation is written once and the loader, the written file and the Server Manager's tooltips all show it.
//! [`parse_commented`] reads the same shape back from any file: sections from the `# ---- Name ----` lines, the comment block above a key
//! as its tooltip, the kind from the value (and a `A to B` range or an `One of: a, b` list in the comment). [`ExtDoc`] edits the text in
//! place: comments, blank lines, unknown keys and the spelling of every untouched line stay byte for byte.

/// What a key holds.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtKind {
    Bool,
    /// A whole number within the (inclusive) range.
    Int { min: i64, max: i64 },
    /// A finite number within the range; `min_exclusive`: the minimum itself is refused ("above 0").
    Float { min: f64, max: f64, min_exclusive: bool },
    /// One of the words.
    Choice(Vec<String>),
    /// A comma-separated subset of the words.
    Set(Vec<String>),
    Text,
}

/// One key of a parameter file.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtKey {
    pub section: String,
    pub key: String,
    pub kind: ExtKind,
    /// The default in the file's words.
    pub default: String,
    /// The comment lines written above the key, without the `# `; the first is the one-sentence tooltip.
    pub comment: Vec<String>,
}

/// A number the way a person writes a range bound: `1000000`, `0.5`, `-1000`.
pub fn num(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1.0e15 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

impl ExtKind {
    /// The type-and-range sentence: `Whole number, 0 to 1000.`
    pub fn describe(&self) -> String {
        match self {
            ExtKind::Bool => "true or false.".to_string(),
            ExtKind::Int { min, max } => format!("Whole number, {min} to {max}."),
            ExtKind::Float { min, max, min_exclusive: false } => format!("Number, {} to {}.", num(*min), num(*max)),
            ExtKind::Float { min, max, min_exclusive: true } => format!("Number, above {} to {}.", num(*min), num(*max)),
            ExtKind::Choice(list) => format!("One of: {}.", list.join(", ")),
            ExtKind::Set(list) => format!("Comma-separated, any of: {}.", list.join(", ")),
            ExtKind::Text => "Text.".to_string(),
        }
    }

    /// Does `value` suit the kind? `Err` is a sentence that names what is wrong.
    pub fn check(&self, value: &str) -> Result<(), String> {
        match self {
            ExtKind::Bool => {
                if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
                    Ok(())
                } else {
                    Err(format!("'{value}' is not true or false"))
                }
            }
            ExtKind::Int { min, max } => {
                let n: i64 = value.parse().map_err(|_| format!("'{value}' is not a whole number"))?;
                if (*min..=*max).contains(&n) {
                    Ok(())
                } else {
                    Err(format!("{n} is outside {min}..={max}"))
                }
            }
            ExtKind::Float { min, max, min_exclusive } => {
                let x: f64 = value.parse().map_err(|_| format!("'{value}' is not a number"))?;
                if !x.is_finite() {
                    return Err(format!("'{value}' is not a finite number"));
                }
                let above = if *min_exclusive { x > *min } else { x >= *min };
                if above && x <= *max {
                    Ok(())
                } else if *min_exclusive {
                    Err(format!("{} is not above {} and up to {}", num(x), num(*min), num(*max)))
                } else {
                    Err(format!("{} is outside {}..={}", num(x), num(*min), num(*max)))
                }
            }
            ExtKind::Choice(list) => {
                if list.iter().any(|w| w == value) {
                    Ok(())
                } else {
                    Err(format!("'{value}' is not one of {}", list.join(", ")))
                }
            }
            ExtKind::Set(list) => {
                for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    if !list.iter().any(|w| w == part) {
                        return Err(format!("'{part}' is not one of {}", list.join(", ")));
                    }
                }
                Ok(())
            }
            ExtKind::Text => Ok(()),
        }
    }
}

impl ExtKey {
    /// A key whose comment is `help` (one string per line) followed by the type-and-range sentence of its kind.
    pub fn new(section: &str, key: &str, kind: ExtKind, default: &str, help: &[&str]) -> Self {
        let mut comment: Vec<String> = help.iter().map(|l| l.to_string()).collect();
        comment.push(kind.describe());
        Self { section: section.to_string(), key: key.to_string(), kind, default: default.to_string(), comment }
    }

    /// The hover text: the whole comment, one line per comment line. Never empty (a key without a comment says so and names its default).
    pub fn tooltip(&self) -> String {
        let lines: Vec<&str> = self.comment.iter().map(String::as_str).filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            format!("{}: no description in the file (default {}).", self.key, if self.default.is_empty() { "empty" } else { &self.default })
        } else {
            lines.join("\n")
        }
    }

    /// The file's text for the key: its comment lines, then `key=value`.
    pub fn render(&self, value: &str) -> String {
        let mut out = String::new();
        for l in &self.comment {
            out.push_str("# ");
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(&self.key);
        out.push('=');
        out.push_str(value);
        out.push('\n');
        out
    }
}

/// The text of a whole file for a first start: `header` (comment lines ending in `\n`), then the keys grouped by section (in the given
/// order), each preceded by its comment.
pub fn default_text(header: &str, keys: &[ExtKey]) -> String {
    let mut out = String::from(header);
    let mut section = "";
    for k in keys {
        if k.section != section {
            section = &k.section;
            out.push_str(&format!("\n{}\n", section_line(section)));
        }
        out.push('\n');
        out.push_str(&k.render(&k.default));
    }
    out
}

/// The comment line that records which defaults a parameter file was written (or migrated) with: `# defaults-version=N`. A file without it
/// predates the line and counts as version 1.
pub const DEFAULTS_VERSION_PREFIX: &str = "# defaults-version=";

/// `# defaults-version=N\n` (the line a new file carries right after its header).
pub fn defaults_version_line(version: u32) -> String {
    format!("{DEFAULTS_VERSION_PREFIX}{version}\n")
}

/// The defaults version a file records (1 when it has no such line).
pub fn defaults_version(text: &str) -> u32 {
    text.lines()
        .find_map(|l| l.trim_start_matches('\u{feff}').trim().strip_prefix(DEFAULTS_VERSION_PREFIX).and_then(|v| v.trim().parse().ok()))
        .unwrap_or(1)
}

fn same_value(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    a.eq_ignore_ascii_case(b) || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
}

/// Brings a parameter file's text to the defaults `current`: a value that still equals the OLD default of a key whose default changed after
/// the file's recorded version becomes the new default (`default_of`); a value the user changed stays. `old` lists `(key, old default, the
/// defaults version that introduced the new one)`. Returns the new text and one note per changed key, or `None` when the file is at `current`
/// already (nothing to write). The version line is replaced in place, or inserted after the leading comment block.
pub fn migrate_defaults(text: &str, current: u32, old: &[(&str, &str, u32)], default_of: &dyn Fn(&str) -> Option<String>) -> Option<(String, Vec<String>)> {
    let from = defaults_version(text);
    if from >= current {
        return None;
    }
    let mut doc = ExtDoc::parse(text);
    let mut notes = Vec::new();
    for (key, old_default, since) in old {
        if *since <= from || *since > current {
            continue;
        }
        let (Some(have), Some(new)) = (doc.get(key).map(str::to_string), default_of(key)) else { continue };
        if same_value(&have, old_default) && !same_value(&have, &new) {
            doc.set(key, &new);
            notes.push(format!("{key}: {have} was the old default, now {new}"));
        }
    }
    let text = doc.to_text();
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{DEFAULTS_VERSION_PREFIX}{current}");
    let mut pieces: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let at = pieces.iter().position(|p| p.trim_start_matches('\u{feff}').trim().starts_with(DEFAULTS_VERSION_PREFIX));
    match at {
        Some(i) => {
            let end = if pieces[i].ends_with("\r\n") {
                "\r\n"
            } else if pieces[i].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            pieces[i] = format!("{line}{end}");
        }
        None => {
            // after the leading comment block (the header), before the first blank line or key
            let i = pieces.iter().position(|p| !p.trim_start_matches('\u{feff}').trim_start().starts_with('#')).unwrap_or(pieces.len());
            if i > 0 && !pieces[i - 1].ends_with('\n') {
                pieces[i - 1].push_str(eol);
            }
            pieces.insert(i, format!("{line}{eol}"));
        }
    }
    Some((pieces.concat(), notes))
}

/// `# ---- Section ----`
pub fn section_line(name: &str) -> String {
    format!("# ---- {name} ----")
}

// ------------------------------------------------------------------------------------------------ the editor

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// A comment or blank line.
    Other(String),
    /// A key line as it stands in the file.
    Entry { key: String, value: String, raw: String },
}

/// A parameter file as lines: reads and writes values without touching anything else. Syntax as the server's loaders read it: `key=value`
/// (or `key:value`), `#` / `!` comments, surrounding blanks trimmed, no escapes; the last of a repeated key wins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtDoc {
    lines: Vec<Line>,
    eol: &'static str,
    final_eol: bool,
}

impl Default for ExtDoc {
    fn default() -> Self {
        Self { lines: Vec::new(), eol: "\n", final_eol: true }
    }
}

fn split_entry(raw: &str) -> Option<(String, String)> {
    let line = raw.trim_start_matches('\u{feff}').trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }
    Some(match line.find(['=', ':']) {
        Some(p) => (line[..p].trim().to_string(), line[p + 1..].trim().to_string()),
        None => (line.to_string(), String::new()),
    })
}

impl ExtDoc {
    pub fn parse(text: &str) -> Self {
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let final_eol = text.is_empty() || text.ends_with('\n');
        let mut physical: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        if final_eol {
            physical.pop(); // the empty piece after the last line end
        }
        let lines = physical
            .into_iter()
            .map(|raw| match split_entry(raw) {
                Some((key, value)) => Line::Entry { key, value, raw: raw.to_string() },
                None => Line::Other(raw.to_string()),
            })
            .collect();
        Self { lines, eol, final_eol }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let n = self.lines.len();
        for (i, l) in self.lines.iter().enumerate() {
            out.push_str(match l {
                Line::Other(s) => s,
                Line::Entry { raw, .. } => raw,
            });
            if i + 1 < n || self.final_eol {
                out.push_str(self.eol);
            }
        }
        out
    }

    /// The value of a key (the last one when it is repeated).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|l| match l {
            Line::Entry { key: k, value, .. } if k == key => Some(value.as_str()),
            _ => None,
        })
    }

    /// The `(key, value)` pairs in file order (a repeated key shows each time).
    pub fn entries(&self) -> Vec<(&str, &str)> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                Line::Entry { key, value, .. } => Some((key.as_str(), value.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Sets a key: the line of the last occurrence keeps its key spelling and separator and gets the new value (nothing changes when the value is
    /// the same); a key that is not there is appended as `key=value`.
    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(slot) = self.lines.iter_mut().rev().find(|l| matches!(l, Line::Entry { key: k, .. } if k == key)) {
            let Line::Entry { value: v, raw, .. } = slot else { return };
            if v == value {
                return;
            }
            // keep what is before the value (key, separator, blanks); a line without a separator gets `=`
            let new_raw = match raw.find(['=', ':']) {
                Some(p) => {
                    let after = &raw[p + 1..];
                    let blanks = after.len() - after.trim_start().len();
                    format!("{}{}", &raw[..p + 1 + blanks], value)
                }
                None => format!("{}={}", raw.trim_end(), value),
            };
            *v = value.to_string();
            *raw = new_raw;
        } else {
            self.push_line(Line::Entry { key: key.to_string(), value: value.to_string(), raw: format!("{key}={value}") });
        }
    }

    /// Removes every line of the key.
    pub fn remove(&mut self, key: &str) {
        self.lines.retain(|l| !matches!(l, Line::Entry { key: k, .. } if k == key));
    }

    fn push_line(&mut self, line: Line) {
        self.lines.push(line);
        self.final_eol = true;
    }

    /// The section names of the `# ---- Name ----` lines.
    pub fn sections(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                Line::Other(s) => section_name(s),
                _ => None,
            })
            .collect()
    }

    /// Appends a key that is not in the file: a blank line, the section header when the file has none for it, the key's comment, `key=value`.
    pub fn append_key(&mut self, k: &ExtKey, value: &str) {
        if !self.lines.is_empty() && !matches!(self.lines.last(), Some(Line::Other(s)) if s.trim().is_empty()) {
            self.push_line(Line::Other(String::new()));
        }
        if !k.section.is_empty() && !self.sections().contains(&k.section) {
            self.push_line(Line::Other(section_line(&k.section)));
            self.push_line(Line::Other(String::new()));
        }
        for l in &k.comment {
            self.push_line(Line::Other(format!("# {l}")));
        }
        self.push_line(Line::Entry { key: k.key.clone(), value: value.to_string(), raw: format!("{}={}", k.key, value) });
    }

    /// Sets a schema key: in place when the file has it, else appended with its comment.
    pub fn set_key(&mut self, k: &ExtKey, value: &str) {
        if self.get(&k.key).is_some() {
            self.set(&k.key, value);
        } else {
            self.append_key(k, value);
        }
    }
}

/// The section name of a `# ---- Name ----` (or `# ==== Name ====`) line.
pub fn section_name(line: &str) -> Option<String> {
    let t = line.trim().strip_prefix('#')?.trim();
    let fence = |c: char| c == '-' || c == '=';
    if !(t.starts_with("--") || t.starts_with("==")) || !(t.ends_with("--") || t.ends_with("==")) {
        return None;
    }
    let inner = t.trim_matches(|c: char| fence(c) || c == ' ');
    (!inner.is_empty()).then(|| inner.to_string())
}

// ------------------------------------------------------------------------------------------------ the generic reader

/// The last `A to B` (two numbers; `above A to B` leaves A out) in the comment lines: `(A, B, A excluded)`.
fn range_in(comment: &[String]) -> Option<(f64, f64, bool)> {
    let number = |w: &str| w.trim_matches(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).parse::<f64>().ok();
    let mut found = None;
    for line in comment {
        let words: Vec<&str> = line.split_whitespace().collect();
        for i in 1..words.len().saturating_sub(1) {
            if words[i] == "to" {
                if let (Some(a), Some(b)) = (number(words[i - 1]), number(words[i + 1])) {
                    if a <= b {
                        found = Some((a, b, i >= 2 && words[i - 2] == "above"));
                    }
                }
            }
        }
    }
    found
}

/// The words after `One of:` / `any of:` / `Comma-separated:` in the comment lines.
fn word_list(comment: &[String], marker: &str) -> Option<Vec<String>> {
    for line in comment {
        if let Some(p) = line.find(marker) {
            let rest = line[p + marker.len()..].trim().trim_end_matches('.');
            let words: Vec<String> = rest.split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty() && !w.contains(' ')).collect();
            if words.len() >= 2 {
                return Some(words);
            }
        }
    }
    None
}

/// The kind of a key with this value and comment (what a person would read off the file).
pub fn infer_kind(value: &str, comment: &[String]) -> ExtKind {
    if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
        return ExtKind::Bool;
    }
    if let Some(list) = word_list(comment, "One of:") {
        if list.iter().any(|w| w == value) {
            return ExtKind::Choice(list);
        }
    }
    if let Some(list) = word_list(comment, "any of:").or_else(|| word_list(comment, "Comma-separated:")) {
        if value.split(',').map(str::trim).filter(|p| !p.is_empty()).all(|p| list.iter().any(|w| w == p)) {
            return ExtKind::Set(list);
        }
    }
    let range = range_in(comment);
    if value.parse::<i64>().is_ok() {
        let (min, max) = range.map(|(a, b, _)| (a as i64, b as i64)).unwrap_or((i64::from(i32::MIN), i64::from(i32::MAX)));
        return ExtKind::Int { min, max };
    }
    if value.parse::<f64>().is_ok_and(f64::is_finite) {
        let (min, max, min_exclusive) = range.unwrap_or((-1.0e12, 1.0e12, false));
        return ExtKind::Float { min, max, min_exclusive };
    }
    ExtKind::Text
}

/// Every key of a commented file, in file order, as a schema: the section from the last `# ---- Name ----` line, the comment block directly
/// above the key (a blank line or a section line ends a block), the kind from [`infer_kind`], the default is the value in the file.
/// A repeated key is listed once (its last value).
pub fn parse_commented(text: &str) -> Vec<ExtKey> {
    let mut keys: Vec<ExtKey> = Vec::new();
    let mut section = String::new();
    let mut pending: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            pending.clear();
        } else if let Some(name) = section_name(line) {
            section = name;
            pending.clear();
        } else if let Some(c) = line.strip_prefix('#').or_else(|| line.strip_prefix('!')) {
            let c = c.trim();
            if !c.is_empty() {
                pending.push(c.to_string());
            }
        } else if let Some((key, value)) = split_entry(line) {
            let comment = std::mem::take(&mut pending);
            let kind = infer_kind(&value, &comment);
            let k = ExtKey { section: section.clone(), key: key.clone(), kind, default: value, comment };
            if let Some(slot) = keys.iter_mut().find(|e| e.key == key) {
                *slot = k;
            } else {
                keys.push(k);
            }
        }
    }
    keys
}

/// A file worth a generated page: at least one key and at least one comment line (a bare `key=value` file is left to the Files tab).
pub fn has_commented_keys(text: &str) -> bool {
    let has_comment = text.lines().any(|l| {
        let t = l.trim_start_matches('\u{feff}').trim();
        (t.starts_with('#') || t.starts_with('!')) && section_name(t).is_none() && t.len() > 1
    });
    has_comment && !parse_commented(text).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_text_round_trips_byte_for_byte() {
        for text in ["", "a=1", "a=1\n", "# c\r\n\r\na = 1\r\nb:2\r\n", "\u{feff}# x\nk=v\n\n\n", "! bang\nx\n"] {
            assert_eq!(ExtDoc::parse(text).to_text(), text, "{text:?}");
        }
    }

    #[test]
    fn set_keeps_the_key_spelling_the_separator_and_everything_else() {
        let mut d = ExtDoc::parse("# keep me\nkey.a = 1\nkey.b:2\n\n# tail\nkey.c=3");
        d.set("key.a", "10");
        d.set("key.b", "20");
        d.set("key.c", "30");
        d.set("key.c", "30");
        assert_eq!(d.to_text(), "# keep me\nkey.a = 10\nkey.b:20\n\n# tail\nkey.c=30");
        assert_eq!(d.get("key.a"), Some("10"));
        d.set("new", "x");
        assert_eq!(d.to_text(), "# keep me\nkey.a = 10\nkey.b:20\n\n# tail\nkey.c=30\nnew=x\n");
    }

    #[test]
    fn the_last_of_a_repeated_key_wins_and_is_the_one_set() {
        let mut d = ExtDoc::parse("a=1\na=2\n");
        assert_eq!(d.get("a"), Some("2"));
        d.set("a", "3");
        assert_eq!(d.to_text(), "a=1\na=3\n");
    }

    #[test]
    fn append_key_adds_the_section_and_the_comment_once() {
        let k1 = ExtKey::new("Alpha", "alpha.one", ExtKind::Int { min: 0, max: 9 }, "1", &["First key."]);
        let k2 = ExtKey::new("Alpha", "alpha.two", ExtKind::Bool, "true", &["Second key."]);
        let mut d = ExtDoc::parse("# header\nold=1");
        d.append_key(&k1, "1");
        d.append_key(&k2, "true");
        assert_eq!(
            d.to_text(),
            "# header\nold=1\n\n# ---- Alpha ----\n\n# First key.\n# Whole number, 0 to 9.\nalpha.one=1\n\n# Second key.\n# true or false.\nalpha.two=true\n"
        );
    }

    #[test]
    fn the_generic_reader_finds_sections_comments_kinds_and_ranges() {
        let text = "# header\n\n# ---- Speed ----\n\n# Mobs move faster.\n# true or false.\nspeed.enabled=true\n\n# Bonus.\n# Experience levels, 0 to 10000.\nlevel.cap=0\n\n# ---- Other ----\n\n# A share.\n# Number, 0 to 4.\nspeed.max=0.25\n\n# Who.\n# Comma-separated: zombie, skeleton, creeper.\nmobs=zombie,creeper\n\n# Mode.\n# One of: a, b, c.\nmode=b\nname=Bob\n";
        let keys = parse_commented(text);
        assert_eq!(keys.len(), 6);
        assert_eq!((keys[0].section.as_str(), keys[0].key.as_str(), &keys[0].kind), ("Speed", "speed.enabled", &ExtKind::Bool));
        assert_eq!(keys[0].comment, vec!["Mobs move faster.", "true or false."]);
        assert_eq!(keys[1].kind, ExtKind::Int { min: 0, max: 10000 });
        assert_eq!(keys[2].section, "Other");
        assert_eq!(keys[2].kind, ExtKind::Float { min: 0.0, max: 4.0, min_exclusive: false });
        assert_eq!(keys[3].kind, ExtKind::Set(vec!["zombie".into(), "skeleton".into(), "creeper".into()]));
        assert_eq!(keys[4].kind, ExtKind::Choice(vec!["a".into(), "b".into(), "c".into()]));
        assert!(keys[5].comment.is_empty() && matches!(keys[5].kind, ExtKind::Text));
        assert!(keys[5].tooltip().contains("no description"), "{}", keys[5].tooltip());
        assert!(keys.iter().all(|k| !k.tooltip().is_empty()));
        assert!(has_commented_keys(text));
        assert!(!has_commented_keys("a=1\nb=2\n") && !has_commented_keys("# only a comment\n"));
    }

    #[test]
    fn check_refuses_values_outside_the_kind() {
        let int = ExtKind::Int { min: 1, max: 16 };
        assert!(int.check("1").is_ok() && int.check("16").is_ok());
        assert!(int.check("0").is_err() && int.check("17").is_err() && int.check("x").is_err() && int.check("1.5").is_err());
        let f = ExtKind::Float { min: 0.0, max: 4.0, min_exclusive: false };
        assert!(f.check("0").is_ok() && f.check("4.0").is_ok() && f.check("-0.1").is_err() && f.check("4.01").is_err() && f.check("NaN").is_err());
        let above = ExtKind::Float { min: 1.0, max: 10.0, min_exclusive: true };
        assert!(above.check("1.0").is_err() && above.check("1.01").is_ok());
        assert!(ExtKind::Bool.check("True").is_ok() && ExtKind::Bool.check("yes").is_err());
        let set = ExtKind::Set(vec!["a".into(), "b".into()]);
        assert!(set.check("").is_ok() && set.check("a, b").is_ok() && set.check("a,c").is_err());
        assert!(ExtKind::Choice(vec!["a".into()]).check("b").is_err());
    }

    #[test]
    fn migrate_defaults_updates_old_defaults_only_and_records_the_version() {
        let new = |k: &str| match k {
            "a" => Some("0.25".to_string()),
            "b" => Some("54000".to_string()),
            "c" => Some("7".to_string()),
            _ => None,
        };
        let old: &[(&str, &str, u32)] = &[("a", "0.4", 2), ("b", "48000", 2), ("c", "5", 2), ("gone", "1", 2)];
        let text = "# head\n\n# note\na=0.40\nb = 50000\nc=5\n";
        let (out, notes) = migrate_defaults(text, 2, old, &new).unwrap();
        assert_eq!(out, "# head\n# defaults-version=2\n\n# note\na=0.25\nb = 50000\nc=7\n");
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert_eq!(defaults_version(&out), 2);
        // at the current version: nothing to do
        assert!(migrate_defaults(&out, 2, old, &new).is_none());
        // a version line is replaced in place (CRLF kept); only entries newer than the file's version apply
        let v1 = "# head\r\n# defaults-version=1\r\na=0.4\r\n";
        let (out, _) = migrate_defaults(v1, 3, &[("a", "0.4", 2)], &|_| Some("0.15".into())).unwrap();
        assert_eq!(out, "# head\r\n# defaults-version=3\r\na=0.15\r\n");
        let (out, notes) = migrate_defaults("# head\n# defaults-version=2\na=0.4\n", 3, &[("a", "0.4", 2)], &|_| Some("0.15".into())).unwrap();
        assert_eq!(out, "# head\n# defaults-version=3\na=0.4\n");
        assert!(notes.is_empty());
        // an empty file and a file without a header
        assert_eq!(migrate_defaults("", 2, old, &new).unwrap().0, "# defaults-version=2\n");
        assert_eq!(migrate_defaults("a=0.4", 2, old, &new).unwrap().0, "# defaults-version=2\na=0.25");
    }

    #[test]
    fn default_text_groups_sections_and_reads_back_with_the_same_kinds() {
        let keys = vec![
            ExtKey::new("One", "one.a", ExtKind::Int { min: 0, max: 5 }, "2", &["The a."]),
            ExtKey::new("One", "one.b", ExtKind::Float { min: 0.5, max: 8.0, min_exclusive: false }, "1.5", &["The b."]),
            ExtKey::new("Two", "two.c", ExtKind::Choice(vec!["x".into(), "y".into()]), "x", &["The c."]),
            ExtKey::new("Two", "two.d", ExtKind::Set(vec!["p".into(), "q".into()]), "p", &["The d."]),
        ];
        let text = default_text("# head\n", &keys);
        assert!(text.starts_with("# head\n\n# ---- One ----\n\n# The a.\n# Whole number, 0 to 5.\none.a=2\n"), "{text}");
        let back = parse_commented(&text);
        assert_eq!(back, keys);
    }
}
