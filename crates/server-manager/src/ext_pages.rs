//! The Extensions area's pages (SET-6b): one page per extension parameter file in the server folder. The page model is plain data and text
//! (the UI in `ui_ext.rs` only draws it), so everything here is tested without a window.
//!
//! A page has the keys of its file (`keys`): from the schema in `mc-settings` when the extension is known (`enchanting-rework.properties`:
//! kinds, ranges, tooltips and defaults come from there, pinned to the server's loader by a test in `mc-server`), else read from the file's own
//! comments (`mc_settings::ext::parse_commented`: any commented `key=value` file gets a page; Dynamic Mob Difficulty plugs in this way).
//! The values live in an [`ExtDoc`], which edits the file's text in place: comments, blank lines, unknown keys and the spelling of every
//! line that is not changed stay as they are, and a key that is not in the file yet is appended with its comment.

use mc_settings::ext::{self, ExtDoc, ExtKey, ExtKind};
use mc_settings::ext_files::{self, ExtSpec};
use std::path::{Path, PathBuf};

/// Which widget edits a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Check,
    /// A drag/type box for a whole number.
    Whole,
    /// A drag/type box for a decimal number.
    Decimal,
    /// A drop-down of the allowed words.
    Choose,
    /// A set of check boxes.
    Pick,
    Text,
}

pub fn control_of(key: &ExtKey) -> Control {
    match key.kind {
        ExtKind::Bool => Control::Check,
        ExtKind::Int { .. } => Control::Whole,
        ExtKind::Float { .. } => Control::Decimal,
        ExtKind::Choice(_) => Control::Choose,
        ExtKind::Set(_) => Control::Pick,
        ExtKind::Text => Control::Text,
    }
}

/// What hovering a key shows: the file's comment for it, then its default.
pub fn hover_text(key: &ExtKey) -> String {
    format!("{}\n\nDefault: {}", key.tooltip(), if key.default.is_empty() { "(empty)" } else { &key.default })
}

/// One extension parameter file as a page.
pub struct ExtPage {
    /// The page's title and the file's name.
    pub title: String,
    pub file: String,
    /// One line about the extension (known files only).
    pub blurb: String,
    /// The `server.properties` key that turns the extension on (known files only).
    pub enable_key: Option<&'static str>,
    /// Does the page know the defaults? (A schema file does; a file read from its comments only knows the values it has.)
    pub has_defaults: bool,
    pub keys: Vec<ExtKey>,
    pub doc: ExtDoc,
    /// What the search box asks for.
    pub filter: String,
    /// The last save or load problem.
    pub error: Option<String>,
    path: PathBuf,
    /// The text as last read from or written to the disk (for a file that does not exist yet: the text of its defaults).
    base: String,
    exists: bool,
    cross: Option<mc_settings::ext_files::CrossCheck>,
}

fn read_utf8(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: cannot read: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", path.display()))
}

/// `custom-rules.properties` -> `Custom rules`
fn title_of(file: &str) -> String {
    let stem = file.strip_suffix(".properties").unwrap_or(file).replace(['-', '_'], " ");
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl ExtPage {
    /// The page of a known file. A schema file always has a page (a file that is not there yet shows the defaults); a known file without a
    /// schema has one when it exists and has commented keys.
    pub fn for_spec(dir: &Path, spec: &ExtSpec) -> Option<ExtPage> {
        let path = dir.join(spec.file);
        let exists = path.is_file();
        let (keys, text, error) = match spec.schema {
            Some(schema) => {
                let keys = schema();
                if exists {
                    match read_utf8(&path) {
                        Ok(t) => (keys, t, None),
                        Err(e) => {
                            let t = ext::default_text(spec.header, &keys);
                            (keys, t, Some(e))
                        }
                    }
                } else {
                    let t = ext::default_text(spec.header, &keys);
                    (keys, t, None)
                }
            }
            None => {
                if !exists {
                    return None;
                }
                let text = read_utf8(&path).ok()?;
                if !ext::has_commented_keys(&text) {
                    return None;
                }
                (ext::parse_commented(&text), text, None)
            }
        };
        Some(ExtPage {
            title: spec.title.to_string(),
            file: spec.file.to_string(),
            blurb: spec.blurb.to_string(),
            enable_key: Some(spec.enable_key),
            has_defaults: spec.schema.is_some(),
            keys,
            doc: ExtDoc::parse(&text),
            filter: String::new(),
            error,
            path,
            base: text,
            exists,
            cross: spec.cross,
        })
    }

    /// The page of any other commented `*.properties` file.
    pub fn for_file(dir: &Path, file: &str) -> Option<ExtPage> {
        let path = dir.join(file);
        let text = read_utf8(&path).ok()?;
        if !ext::has_commented_keys(&text) {
            return None;
        }
        Some(ExtPage {
            title: title_of(file),
            file: file.to_string(),
            blurb: String::new(),
            enable_key: None,
            has_defaults: false,
            keys: ext::parse_commented(&text),
            doc: ExtDoc::parse(&text),
            filter: String::new(),
            error: None,
            path,
            base: text,
            exists: true,
            cross: None,
        })
    }

    /// Every page of a server folder: the known files first (in the order of `mc_settings::ext_files::SPECS`), then every other commented
    /// `*.properties` file by name (`server.properties` and files without comments are left to the Properties and Files tabs).
    pub fn discover(dir: &Path) -> Vec<ExtPage> {
        let mut pages: Vec<ExtPage> = ext_files::SPECS.iter().filter_map(|s| ExtPage::for_spec(dir, s)).collect();
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|d| d.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
            .unwrap_or_default();
        names.sort_by_key(|n| n.to_lowercase());
        for name in names {
            let lower = name.to_lowercase();
            if !lower.ends_with(".properties") || lower == "server.properties" || ext_files::spec_for_file(&name).is_some() {
                continue;
            }
            if let Some(p) = ExtPage::for_file(dir, &name) {
                pages.push(p);
            }
        }
        pages
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Does the file exist on the disk?
    pub fn exists(&self) -> bool {
        self.exists
    }

    pub fn key(&self, name: &str) -> Option<&ExtKey> {
        self.keys.iter().find(|k| k.key == name)
    }

    /// The value shown for a key: the file's, else the default.
    pub fn value(&self, key: &ExtKey) -> String {
        self.doc.get(&key.key).map(str::to_string).unwrap_or_else(|| key.default.clone())
    }

    pub fn is_default(&self, key: &ExtKey) -> bool {
        self.value(key) == key.default
    }

    /// Sets a value (in place when the file has the key, else appended with its comment). The value is kept even when it is invalid, so the
    /// page can show what is wrong; [`problems`](Self::problems) lists it and [`save`](Self::save) refuses.
    pub fn set(&mut self, name: &str, value: &str) {
        if let Some(k) = self.keys.iter().find(|k| k.key == name).cloned() {
            self.doc.set_key(&k, value);
        } else {
            self.doc.set(name, value);
        }
    }

    /// Puts one key back to its default.
    pub fn reset_key(&mut self, name: &str) {
        if let Some(k) = self.key(name).cloned() {
            if self.doc.get(name).is_some() {
                self.doc.set(name, &k.default);
            }
        }
    }

    /// Puts every key of the page back to its default (comments and unknown keys stay). Only a page that knows its defaults does anything.
    pub fn reset_all(&mut self) {
        if !self.has_defaults {
            return;
        }
        for k in self.keys.clone() {
            if self.doc.get(&k.key).is_some_and(|v| v != k.default) {
                self.doc.set(&k.key, &k.default);
            }
        }
    }

    /// Every value that breaks its key's range or type, then every broken cross-field rule: `(key, message)`.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for k in &self.keys {
            if let Some(v) = self.doc.get(&k.key) {
                if let Err(e) = k.kind.check(v) {
                    out.push((k.key.clone(), e));
                }
            }
        }
        if out.is_empty() {
            if let Some(cross) = self.cross {
                let get = |name: &str| self.key(name).map(|k| self.value(k)).unwrap_or_default();
                out.extend(cross(&get));
            }
        }
        out
    }

    /// The keys of the file the page does not know (a newer version, your own notes): `(key, value)`.
    pub fn other_keys(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = Vec::new();
        for (k, val) in self.doc.entries() {
            if self.key(k).is_none() && !v.iter().any(|(x, _)| x == k) {
                v.push((k.to_string(), val.to_string()));
            }
        }
        v
    }

    pub fn dirty(&self) -> bool {
        self.doc.to_text() != self.base
    }

    /// The keys that match the search, grouped by section in file order. The search looks at the key, the section and the comment, ignoring case.
    pub fn visible(&self, query: &str) -> Vec<(String, Vec<ExtKey>)> {
        let q = query.trim().to_lowercase();
        let mut out: Vec<(String, Vec<ExtKey>)> = Vec::new();
        for k in &self.keys {
            if !q.is_empty() && !(k.key.to_lowercase().contains(&q) || k.section.to_lowercase().contains(&q) || k.comment.iter().any(|c| c.to_lowercase().contains(&q))) {
                continue;
            }
            match out.iter_mut().find(|(s, _)| *s == k.section) {
                Some((_, v)) => v.push(k.clone()),
                None => out.push((k.section.clone(), vec![k.clone()])),
            }
        }
        out
    }

    /// Writes the file (the comments and everything else as they are, the changed values in place). Refuses while a value is out of range
    /// (the server would refuse to start with it).
    pub fn save(&mut self) -> Result<(), String> {
        let problems = self.problems();
        if !problems.is_empty() {
            let shown: Vec<String> = problems.iter().take(3).map(|(k, m)| format!("{k}: {m}")).collect();
            let more = if problems.len() > 3 { format!(" (and {} more)", problems.len() - 3) } else { String::new() };
            let e = format!("{} not saved: {}{more}", self.file, shown.join("; "));
            self.error = Some(e.clone());
            return Err(e);
        }
        let text = self.doc.to_text();
        match mc_settings::file::write_atomic_bytes(&self.path, text.as_bytes()) {
            Ok(()) => {
                self.base = text;
                self.exists = true;
                self.error = None;
                Ok(())
            }
            Err(e) => {
                let m = format!("{}: cannot write: {e}", self.file);
                self.error = Some(m.clone());
                Err(m)
            }
        }
    }

    /// Throws the unsaved edits away: reads the file again (or the defaults of a file that is not there).
    pub fn revert(&mut self) {
        self.doc = ExtDoc::parse(&self.base);
        self.error = None;
        self.sync_from_disk();
    }

    /// The file changed on the disk (the server added the missing keys at its start): take its text unless the page has unsaved edits.
    pub fn sync_from_disk(&mut self) {
        if self.dirty() {
            return;
        }
        match read_utf8(&self.path) {
            Ok(t) => {
                if t != self.base || !self.exists {
                    self.doc = ExtDoc::parse(&t);
                    if !self.has_defaults {
                        // a page read from the file's comments follows the comments too
                        self.keys = ext::parse_commented(&t);
                    }
                    self.base = t;
                    self.exists = true;
                }
            }
            Err(_) if !self.path.exists() && self.exists => {
                // deleted: back to the defaults of a schema file
                self.exists = false;
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(_name: &str) -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn ench_page(d: &Path) -> ExtPage {
        ExtPage::for_spec(d, ext_files::spec_for_file("enchanting-rework.properties").unwrap()).unwrap()
    }

    /// The comment lines and blank lines of a text, in order (what a save must not change).
    fn non_entries(text: &str) -> Vec<String> {
        text.lines().filter(|l| l.trim().is_empty() || l.trim_start().starts_with('#')).map(str::to_string).collect()
    }

    #[test]
    fn every_enchanting_key_has_a_control_and_a_tooltip() {
        let d = dir("controls");
        let p = ench_page(d.path());
        assert_eq!(p.keys.len(), 113);
        for k in &p.keys {
            let tip = hover_text(k);
            assert!(tip.lines().next().is_some_and(|l| !l.trim().is_empty()) && tip.contains("Default:"), "{}", k.key);
            assert!(k.comment.len() >= 2 && !k.tooltip().trim().is_empty(), "{}", k.key);
            // a control for every kind, and the number boxes only for numbers
            let c = control_of(k);
            assert_eq!(matches!(c, Control::Whole | Control::Decimal), matches!(k.kind, ExtKind::Int { .. } | ExtKind::Float { .. }), "{}", k.key);
        }
        assert_eq!(p.keys.iter().filter(|k| control_of(k) == Control::Check).count(), 10);
        assert_eq!(p.keys.iter().filter(|k| control_of(k) == Control::Choose).count(), 1);
        assert_eq!(p.keys.iter().filter(|k| control_of(k) == Control::Pick).count(), 1);
        assert!(p.keys.iter().all(|k| control_of(k) != Control::Text));
        // the sections of the page, in order
        let sections: Vec<String> = p.visible("").into_iter().map(|(s, _)| s).collect();
        assert_eq!(sections.len(), 10, "{sections:?}");
        assert_eq!(sections[0], "Table cost and lapis");
    }

    #[test]
    fn a_file_that_is_not_there_shows_the_defaults_and_save_creates_it() {
        let d = dir("create");
        let mut p = ench_page(d.path());
        assert!(!p.exists() && !p.dirty() && p.problems().is_empty());
        assert_eq!(p.value(p.key("bias.candidates").unwrap()), "3");
        p.set("bias.candidates", "5");
        assert!(p.dirty());
        p.save().unwrap();
        let text = std::fs::read_to_string(d.path().join("enchanting-rework.properties")).unwrap();
        assert!(text.contains("\nbias.candidates=5\n") && text.contains("# ---- Quality bias ----"), "{text}");
        assert!(p.exists() && !p.dirty());
    }

    #[test]
    fn load_edit_save_load_keeps_the_comments_and_the_values() {
        let d = dir("roundtrip");
        // a file as the server writes it, plus a hand-made line of the user's and an unknown key
        let mut text = mc_settings::ext::default_text(mc_settings::ext_ench::HEADER, &mc_settings::ext_ench::keys());
        text.push_str("\n# my own note\nmy.unknown.key = 7\n");
        let file = d.path().join("enchanting-rework.properties");
        std::fs::write(&file, &text).unwrap();

        let mut p = ench_page(d.path());
        assert!(p.exists() && !p.dirty());
        assert_eq!(p.other_keys(), vec![("my.unknown.key".to_string(), "7".to_string())]);
        p.set("table.cost.max", "12");
        p.set("table.books", "true");
        p.set("quality.extra-bonus", "0.5");
        p.set("bonus.eligible", "sharpness,efficiency");
        p.set("table.vanilla-clients", "refuse");
        p.save().unwrap();

        let saved = std::fs::read_to_string(&file).unwrap();
        assert_eq!(non_entries(&saved), non_entries(&text), "comments and blank lines are untouched");
        assert!(saved.contains("my.unknown.key = 7"));
        let q = ench_page(d.path());
        let get = |k: &str| q.value(q.key(k).unwrap());
        assert_eq!(get("table.cost.max"), "12");
        assert_eq!(get("table.books"), "true");
        assert_eq!(get("quality.extra-bonus"), "0.5");
        assert_eq!(get("bonus.eligible"), "sharpness,efficiency");
        assert_eq!(get("table.vanilla-clients"), "refuse");
        assert_eq!(get("bias.candidates"), "3");
        // only the edited lines differ
        let before: Vec<&str> = text.lines().collect();
        let after: Vec<&str> = saved.lines().collect();
        assert_eq!(before.len(), after.len());
        assert_eq!(before.iter().zip(&after).filter(|(a, b)| a != b).count(), 5);
        assert!(!q.dirty());
    }

    #[test]
    fn out_of_range_values_are_flagged_and_save_refuses() {
        let d = dir("range");
        let mut p = ench_page(d.path());
        p.set("bias.candidates", "40");
        p.set("bias.beta-max", "-1");
        p.set("table.books", "maybe");
        p.set("table.vanilla-clients", "bogus");
        p.set("bonus.eligible", "sharpness,nothing");
        p.set("repair.x0", "0");
        p.set("table.lapis.1", "1.5");
        let keys: Vec<String> = p.problems().into_iter().map(|(k, _)| k).collect();
        for k in ["bias.candidates", "bias.beta-max", "table.books", "table.vanilla-clients", "bonus.eligible", "repair.x0", "table.lapis.1"] {
            assert!(keys.iter().any(|x| x == k), "{k} is flagged: {keys:?}");
        }
        assert!(p.problems().iter().any(|(k, m)| k == "bias.candidates" && m.contains("outside 1..=16")));
        assert!(p.save().unwrap_err().contains("not saved"));
        assert!(!d.path().join("enchanting-rework.properties").exists());
        // fixed: saves
        for (k, v) in [("bias.candidates", "16"), ("bias.beta-max", "0"), ("table.books", "false"), ("table.vanilla-clients", "vanilla"), ("bonus.eligible", ""), ("repair.x0", "0.5"), ("table.lapis.1", "64")] {
            p.set(k, v);
        }
        assert!(p.problems().is_empty(), "{:?}", p.problems());
        p.save().unwrap();
    }

    #[test]
    fn cross_field_rules_block_the_save_too() {
        let d = dir("cross");
        let mut p = ench_page(d.path());
        p.set("table.cost.min", "50");
        let probs = p.problems();
        assert_eq!(probs.len(), 1);
        assert_eq!(probs[0].0, "table.cost.min");
        assert!(p.save().is_err());
        p.set("table.cost.max", "60");
        assert!(p.problems().is_empty());
    }

    #[test]
    fn defaults_reset_every_value_and_keep_the_comments() {
        let d = dir("defaults");
        let mut p = ench_page(d.path());
        p.save().unwrap();
        let fresh = std::fs::read_to_string(d.path().join("enchanting-rework.properties")).unwrap();
        p.set("table.cost.max", "12");
        p.set("policy.book-to-book", "false");
        p.set("weight.protection", "3");
        assert!(p.dirty() && !p.is_default(p.key("weight.protection").unwrap()));
        p.reset_key("weight.protection");
        assert!(p.is_default(p.key("weight.protection").unwrap()));
        p.reset_all();
        assert_eq!(p.doc.to_text(), fresh);
        assert!(!p.dirty());
        // revert drops edits
        p.set("table.cost.max", "12");
        p.revert();
        assert_eq!(p.doc.to_text(), fresh);
    }

    #[test]
    fn the_search_matches_keys_sections_and_comments() {
        let d = dir("search");
        let p = ench_page(d.path());
        let keys = |q: &str| -> Vec<String> { p.visible(q).into_iter().flat_map(|(_, v)| v.into_iter().map(|k| k.key.clone())).collect() };
        assert_eq!(keys("").len(), 113);
        assert_eq!(keys("lapis").iter().filter(|k| k.starts_with("table.lapis")).count(), 3);
        assert!(keys("LAPIS").contains(&"table.vanilla-clients".to_string()), "a comment mentions lapis");
        assert_eq!(keys("merge debt").iter().filter(|k| k.starts_with("merge.")).count(), 5);
        assert_eq!(keys("fortune").iter().filter(|k| k.ends_with(".fortune")).count(), 3);
        assert!(keys("zzz-nothing").is_empty());
    }

    const DMD_LIKE: &str = "# Dynamic Mob Difficulty parameters (an extension). Flat key=value, one per line.\n\n# ---- General ----\n\n# The hostile mobs this system scales; remove a name to leave that mob vanilla.\n# Comma-separated: zombie, skeleton, creeper.\nmobs=zombie,skeleton,creeper\n\n# Levels above this count as this level (0 = no cap).\n# Experience levels, 0 to 10000.\nlevel.cap=0\n\n# ---- Speed ----\n\n# Mobs move faster against higher-level players.\n# true or false.\nspeed.enabled=true\n\n# The speed bonus the curve approaches but never reaches, as a fraction (0.25 = +25 %).\n# bonus = max * x / (x + half-level). 0 to 4.\nspeed.max=0.25\n";

    #[test]
    fn a_known_file_without_a_schema_gets_its_page_from_its_comments() {
        let d = dir("dmd");
        // only the enchanting page (a schema file is always listed) until the file is there
        assert_eq!(ExtPage::discover(d.path()).iter().map(|p| p.file.as_str()).collect::<Vec<_>>(), ["enchanting-rework.properties", "villagers.properties"]);
        std::fs::write(d.path().join("mob-difficulty.properties"), DMD_LIKE).unwrap();
        let mut pages = ExtPage::discover(d.path());
        assert_eq!(pages.len(), 3);
        let p = &mut pages[1];
        assert_eq!((p.title.as_str(), p.enable_key, p.has_defaults), ("Dynamic Mob Difficulty", Some("mob-difficulty"), false));
        assert_eq!(p.keys.len(), 4);
        assert_eq!(p.keys[0].kind, ExtKind::Set(vec!["zombie".into(), "skeleton".into(), "creeper".into()]));
        assert_eq!(p.keys[1].kind, ExtKind::Int { min: 0, max: 10000 });
        assert_eq!(p.keys[3].kind, ExtKind::Float { min: 0.0, max: 4.0, min_exclusive: false });
        assert!(p.keys.iter().all(|k| !hover_text(k).trim().is_empty() && k.tooltip().contains('.')));
        assert_eq!(p.visible("").iter().map(|(s, v)| (s.as_str(), v.len())).collect::<Vec<_>>(), [("General", 2), ("Speed", 2)]);
        p.set("level.cap", "99999");
        assert!(p.save().is_err());
        p.set("level.cap", "50");
        p.set("speed.enabled", "false");
        p.save().unwrap();
        let saved = std::fs::read_to_string(d.path().join("mob-difficulty.properties")).unwrap();
        assert_eq!(non_entries(&saved), non_entries(DMD_LIKE));
        assert!(saved.contains("\nlevel.cap=50\n") && saved.contains("\nspeed.enabled=false\n"));
        // no schema: no defaults to go back to
        p.reset_all();
        assert_eq!(p.doc.to_text(), saved);
    }

    #[test]
    fn any_commented_properties_file_gets_a_page_and_plain_ones_do_not() {
        let d = dir("generic");
        std::fs::write(d.path().join("server.properties"), "# Minecraft server properties\nmotd=hi\n").unwrap();
        std::fs::write(d.path().join("plain.properties"), "a=1\nb=2\n").unwrap();
        std::fs::write(d.path().join("notes.txt"), "# x\nk=v\n").unwrap();
        std::fs::write(
            d.path().join("my-plugin.properties"),
            "# Plugin settings.\n\n# ---- Limits ----\n\n# How many things at once.\n# Whole number, 1 to 20.\nthings=5\n\n# Turns the thing on.\nenabled=true\n\n# Greeting shown at join\ngreeting=Hello there\n",
        )
        .unwrap();
        let pages = ExtPage::discover(d.path());
        assert_eq!(pages.iter().map(|p| p.file.as_str()).collect::<Vec<_>>(), ["enchanting-rework.properties", "villagers.properties", "my-plugin.properties"]);
        let p = &pages[2];
        assert_eq!((p.title.as_str(), p.file.as_str(), p.enable_key), ("My plugin", "my-plugin.properties", None));
        assert_eq!(p.keys.iter().map(|k| (k.key.as_str(), control_of(k))).collect::<Vec<_>>(), [("things", Control::Whole), ("enabled", Control::Check), ("greeting", Control::Text)]);
        assert_eq!(p.keys[0].section, "Limits");
        assert_eq!(p.keys[0].kind, ExtKind::Int { min: 1, max: 20 });
        assert!(p.keys[2].tooltip().contains("Greeting shown at join"));
    }

    #[test]
    fn the_page_follows_the_file_when_the_server_rewrites_it_but_not_over_unsaved_edits() {
        let d = dir("sync");
        let mut p = ench_page(d.path());
        p.save().unwrap();
        let file = d.path().join("enchanting-rework.properties");
        let mut text = std::fs::read_to_string(&file).unwrap();
        text = text.replace("table.cost.max=10", "table.cost.max=9");
        std::fs::write(&file, &text).unwrap();
        p.sync_from_disk();
        assert_eq!(p.value(p.key("table.cost.max").unwrap()), "9");
        p.set("table.cost.max", "11");
        std::fs::write(&file, text.replace("table.cost.max=9", "table.cost.max=8")).unwrap();
        p.sync_from_disk();
        assert_eq!(p.value(p.key("table.cost.max").unwrap()), "11", "unsaved edits stay");
    }
}
