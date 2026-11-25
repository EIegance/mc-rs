//! The document being edited: a [`WorldgenConfig`] with undo / redo, a dirty marker, the content hash and the issues of
//! the validator. Edits address a value by its JSON path (`terrain.sea_level`, `ores[2].size`, `layers.biome_table[0][1]`),
//! so the parameter pages are generated from the config's own JSON shape and never need a hand-written setter.

use std::path::Path;

use mc_worldgen_config::{ConfigError, GenConfig, Issue, WorldgenConfig};
use serde_json::Value;

/// Edits of the same value closer together than this (seconds) are one undo step (a drag, typing in a box).
pub const COALESCE_SECS: f64 = 1.0;
/// The undo history keeps this many steps.
const HISTORY_LIMIT: usize = 500;

/// A `GenConfig` as JSON. Goes through text so an `f32` prints as `0.2`, not `0.20000000298023224` (as the document does).
pub fn gen_value(gen: &GenConfig) -> Value {
    let text = serde_json::to_string(gen).expect("a GenConfig serialises");
    serde_json::from_str(&text).expect("serde_json output parses")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Idx(usize),
}

/// `a.b[3].c[0]` as segments.
pub fn parse_path(path: &str) -> Result<Vec<Seg>, String> {
    let mut segs = Vec::new();
    for part in path.split('.') {
        let (name, mut rest) = match part.find('[') {
            Some(i) => (&part[..i], &part[i..]),
            None => (part, ""),
        };
        if name.is_empty() {
            return Err(format!("{path}: empty name"));
        }
        segs.push(Seg::Key(name.to_string()));
        while !rest.is_empty() {
            let inner = rest.strip_prefix('[').ok_or_else(|| format!("{path}: expected '['"))?;
            let end = inner.find(']').ok_or_else(|| format!("{path}: missing ']'"))?;
            let n = inner[..end].parse::<usize>().map_err(|_| format!("{path}: bad index '{}'", &inner[..end]))?;
            segs.push(Seg::Idx(n));
            rest = &inner[end + 1..];
        }
    }
    Ok(segs)
}

pub fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for seg in parse_path(path).ok()? {
        cur = match seg {
            Seg::Key(k) => cur.get(&k)?,
            Seg::Idx(i) => cur.get(i)?,
        };
    }
    Some(cur)
}

/// Replaces the value at `path`. The last key may be missing (the document leaves a key out while it holds its default: `formations`, `layers.regions`,
/// a band biome's `decoration`); the first edit creates it. A key the config does not have is refused later, when the document is read back
/// (every config struct is `deny_unknown_fields`), so a typo never sticks. A missing key in the middle of the path is an error.
pub fn set(v: &mut Value, path: &str, new: Value) -> Result<(), String> {
    let mut cur = v;
    let segs = parse_path(path)?;
    let last = segs.len().saturating_sub(1);
    for (n, seg) in segs.into_iter().enumerate() {
        // a key the document leaves out while it is empty (`layers.regions`, the top-level `formations`) is created by the first edit
        if n == last {
            if let (Seg::Key(k), Some(o)) = (&seg, cur.as_object_mut()) {
                if !o.contains_key(k) {
                    o.insert(k.clone(), new);
                    return Ok(());
                }
            }
        }
        cur = match seg {
            Seg::Key(k) => cur.get_mut(&k),
            Seg::Idx(i) => cur.get_mut(i),
        }
        .ok_or_else(|| format!("{path}: no such value"))?;
    }
    *cur = new;
    Ok(())
}

/// One step of the undo history, for the history panel: what the edit touched (a value path, a marker for the name or a pack, `page:Title` ...)
/// and, for a single value, what it was and became.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: String,
    pub change: Option<(Value, Value)>,
}

pub struct Editor {
    cfg: WorldgenConfig,
    /// The document as last saved / loaded (what "dirty" compares with).
    saved: WorldgenConfig,
    undo: Vec<WorldgenConfig>,
    redo: Vec<WorldgenConfig>,
    /// What each entry of `undo` / `redo` was (parallel lists).
    undo_steps: Vec<Step>,
    redo_steps: Vec<Step>,
    /// The path and time of the last edit, to merge a run of edits of one value into one undo step.
    last: Option<(String, f64)>,
    doc: Value,
    issues: Vec<Issue>,
    hash: String,
}

impl Editor {
    pub fn new(mut cfg: WorldgenConfig) -> Self {
        // (a pack made before the Class row wrote both keys: the class shown is the class that generates)
        cfg.gen.sync_biome_classes();
        let mut e = Self { saved: cfg.clone(), cfg, undo: Vec::new(), redo: Vec::new(), undo_steps: Vec::new(), redo_steps: Vec::new(), last: None, doc: Value::Null, issues: Vec::new(), hash: String::new() };
        e.refresh();
        e
    }

    fn refresh(&mut self) {
        self.doc = gen_value(&self.cfg.gen);
        self.issues = self.cfg.validate();
        self.hash = self.cfg.content_hash();
    }

    pub fn cfg(&self) -> &WorldgenConfig {
        &self.cfg
    }
    /// The generation keys as JSON (what the pages read).
    pub fn doc(&self) -> &Value {
        &self.doc
    }
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }
    /// The 16-digit content hash (the version stamp).
    pub fn hash(&self) -> &str {
        &self.hash
    }
    pub fn dirty(&self) -> bool {
        self.cfg != self.saved
    }
    /// The document was restored from the recovery draft: no file has it, so it counts as modified (unless it is the vanilla config).
    pub fn mark_unsaved(&mut self) {
        self.saved = WorldgenConfig::vanilla();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Sets one value. `Ok(true)` when the document changed; `Err` (nothing changed) when the value does not fit the key's type.
    pub fn set(&mut self, path: &str, value: Value, now: f64) -> Result<bool, String> {
        self.set_many(&[(path.to_string(), value)], path, now)
    }

    /// Sets several values as one undo step. `key` names the step for merging with a directly following edit of the same key.
    pub fn set_many(&mut self, edits: &[(String, Value)], key: &str, now: f64) -> Result<bool, String> {
        let mut doc = self.doc.clone();
        for (path, value) in edits {
            set(&mut doc, path, value.clone())?;
        }
        if doc == self.doc {
            return Ok(false);
        }
        let change = match edits {
            [(path, value)] => get(&self.doc, path).map(|old| (old.clone(), value.clone())),
            _ => None,
        };
        let gen: GenConfig = serde_json::from_value(doc).map_err(|e| e.to_string())?;
        let next = WorldgenConfig { name: self.cfg.name.clone(), base: self.cfg.base, gen };
        self.commit(next, key, change, now);
        Ok(true)
    }

    pub fn set_name(&mut self, name: &str, now: f64) -> bool {
        if name == self.cfg.name {
            return false;
        }
        let mut next = self.cfg.clone();
        next.name = name.to_string();
        self.commit(next, "\u{0}name", None, now);
        true
    }

    /// Replaces the whole document (an imported pack) as one undo step of its own, so Undo brings the draft back. `false` when it is the same.
    pub fn replace_config(&mut self, next: WorldgenConfig, now: f64) -> bool {
        if next == self.cfg {
            return false;
        }
        self.commit(next, "\u{0}pack", None, now);
        // (never merged with a following edit)
        self.last = None;
        true
    }

    fn commit(&mut self, mut next: WorldgenConfig, key: &str, change: Option<(Value, Value)>, now: f64) {
        next.gen.sync_biome_classes();
        let merge = matches!(&self.last, Some((k, t)) if k == key && (now - t).abs() < COALESCE_SECS) && !self.undo.is_empty();
        if merge {
            // (a run of edits of one value is one step: it keeps the first old value and shows the last new one)
            if let (Some(step), Some((_, new))) = (self.undo_steps.last_mut(), change) {
                if let Some((_, to)) = step.change.as_mut() {
                    *to = new;
                }
            }
        } else {
            self.undo.push(self.cfg.clone());
            self.undo_steps.push(Step { key: key.to_string(), change });
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
                self.undo_steps.remove(0);
            }
        }
        self.redo.clear();
        self.redo_steps.clear();
        self.last = Some((key.to_string(), now));
        self.cfg = next;
        self.refresh();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        if let Some(step) = self.undo_steps.pop() {
            self.redo_steps.push(step);
        }
        self.redo.push(std::mem::replace(&mut self.cfg, prev));
        self.last = None;
        self.refresh();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        if let Some(step) = self.redo_steps.pop() {
            self.undo_steps.push(step);
        }
        self.undo.push(std::mem::replace(&mut self.cfg, next));
        self.last = None;
        self.refresh();
        true
    }

    /// The steps that can be undone, oldest first (the last one is what Undo takes back).
    pub fn undo_steps(&self) -> &[Step] {
        &self.undo_steps
    }

    /// The steps that can be redone, in the order Redo takes them (the first one is next).
    pub fn redo_steps(&self) -> impl Iterator<Item = &Step> {
        self.redo_steps.iter().rev()
    }

    /// Goes back `n` steps (the history panel: a click returns to the document before that step).
    pub fn undo_n(&mut self, n: usize) {
        for _ in 0..n {
            if !self.undo() {
                break;
            }
        }
    }

    /// Goes forward `n` steps.
    pub fn redo_n(&mut self, n: usize) {
        for _ in 0..n {
            if !self.redo() {
                break;
            }
        }
    }

    /// The document is on disk as it is now.
    pub fn mark_saved(&mut self) {
        self.saved = self.cfg.clone();
    }
}

/// Writes the pack (the canonical document, indented) next to its final name and renames it into place. A config with
/// problems is not written: the canonical text of a NaN is `null` and a pack that does not load helps nobody.
pub fn save_pack(path: &Path, cfg: &WorldgenConfig) -> Result<(), String> {
    let issues = cfg.validate();
    if !issues.is_empty() {
        return Err(format!("{} problem{} to fix first, e.g. {}", issues.len(), if issues.len() == 1 { "" } else { "s" }, issues[0]));
    }
    let tmp = path.with_extension("json.tmp");
    mc_worldgen_config::pack::write_synced(&tmp, cfg.pretty_json().as_bytes()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Reads a pack. Out-of-range values are accepted here (the pages show them as problems to fix); a file that is not JSON,
/// has an unknown key or a newer format is an error.
pub fn load_pack(path: &Path) -> Result<WorldgenConfig, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    WorldgenConfig::from_json_str(&text).map_err(|e: ConfigError| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::preset;
    use serde_json::json;

    fn vanilla() -> Editor {
        Editor::new(WorldgenConfig::vanilla())
    }

    /// S1: a document restored from the recovery draft is modified (no file has it); the vanilla config is not.
    #[test]
    fn a_restored_document_counts_as_modified() {
        let mut cfg = WorldgenConfig::vanilla();
        cfg.gen.terrain.sea_level = 70;
        let mut e = Editor::new(cfg);
        assert!(!e.dirty());
        e.mark_unsaved();
        assert!(e.dirty());
        e.mark_saved();
        assert!(!e.dirty());
        let mut v = vanilla();
        v.mark_unsaved();
        assert!(!v.dirty());
    }

    #[test]
    fn paths_parse_and_address_values() {
        assert_eq!(parse_path("ores[2].size").unwrap(), vec![Seg::Key("ores".into()), Seg::Idx(2), Seg::Key("size".into())]);
        assert_eq!(parse_path("a.b[0][1]").unwrap().len(), 4);
        assert!(parse_path("a..b").is_err());
        assert!(parse_path("a[x]").is_err());
        let e = vanilla();
        assert_eq!(get(e.doc(), "terrain.sea_level"), Some(&json!(63)));
        assert_eq!(get(e.doc(), "layers.biome_table[1][1]"), Some(&json!(1)));
        assert_eq!(get(e.doc(), "ores[99].size"), None);
        let mut doc = e.doc().clone();
        assert!(set(&mut doc, "ores[99].size", json!(1)).is_err());
        assert!(set(&mut doc, "nope.x", json!(1)).is_err(), "a missing key in the middle of a path");
        assert!(vanilla().set("nope", json!(1), 0.0).is_err(), "a key the config does not have is refused on read-back");
        assert!(vanilla().set("terrain.sea_levle", json!(1), 0.0).is_err());
        assert!(vanilla().set("layers.regoins", json!([]), 0.0).is_err());
    }

    /// Every list the document leaves out while it is empty: its first add from vanilla must work and validate.
    #[test]
    fn the_first_add_of_every_left_out_list_works_from_vanilla() {
        use mc_worldgen_config::regions::{RegionDef, RegionInterior, ShoreVariant, WeightedBiome};
        let region = serde_json::to_value(RegionDef::new("R", RegionInterior::Voronoi { cells: 3, biomes: vec![WeightedBiome { biome: 3, weight: 1.0 }] })).unwrap();
        let form = serde_json::to_value(mc_worldgen_config::formations::Formation::new(mc_worldgen_config::formations::FormationKind::Boulder)).unwrap();
        let rivers: Value = json!({"biome": 3, "rivers": "valley"});
        let shore = serde_json::to_value(ShoreVariant::new(3, [4.0, 8.0])).unwrap();
        let adds: Vec<(&str, Value)> = vec![
            ("formations", json!([form])),
            ("layers.regions", json!([region])),
            ("layers.biome_rivers", json!([rivers])),
            ("layers.shore_variants", json!([shore])),
        ];
        for (path, v) in adds {
            let mut e = vanilla();
            assert!(get(e.doc(), path).is_none(), "{path} is left out of vanilla");
            assert_eq!(e.set(path, v, 0.0), Ok(true), "{path}");
            assert!(get(e.doc(), path).is_some(), "{path} is in the document now");
            assert!(e.issues().iter().all(|i| !i.path.starts_with(path)), "{path}: {:?}", e.issues());
            // the list can be emptied again (the key leaves the document) and added to once more
            assert_eq!(e.set(path, json!([]), 1.0), Ok(true), "{path} emptied");
            assert!(get(e.doc(), path).is_none());
            assert!(e.undo());
            assert!(get(e.doc(), path).is_some());
        }
    }

    #[test]
    fn an_edit_changes_the_hash_dirty_and_undo_restores_it() {
        let mut e = vanilla();
        let h0 = e.hash().to_string();
        assert!(!e.dirty() && !e.can_undo());
        assert_eq!(e.set("terrain.sea_level", json!(70), 0.0), Ok(true));
        assert_eq!(e.cfg().gen.terrain.sea_level, 70);
        assert!(e.dirty() && e.can_undo() && !e.can_redo());
        assert_ne!(e.hash(), h0);
        assert!(e.undo());
        assert_eq!(e.cfg().gen.terrain.sea_level, 63);
        assert_eq!(e.hash(), h0);
        assert!(!e.dirty(), "undoing back to the saved state is clean again");
        assert!(e.can_redo());
        assert!(e.redo());
        assert_eq!(e.cfg().gen.terrain.sea_level, 70);
        assert!(!e.redo() && !vanilla().undo());
    }

    #[test]
    fn an_imported_pack_replaces_the_document_as_one_undoable_step() {
        let mut e = vanilla();
        e.set("terrain.sea_level", json!(70), 0.0).unwrap();
        let before = e.cfg().clone();
        let tall = preset("tall-mountains").unwrap();
        assert!(e.replace_config(tall.clone(), 0.1), "merged with nothing even within the coalescing time");
        assert_eq!(e.cfg(), &tall);
        assert_eq!(e.hash(), tall.content_hash());
        assert!(e.dirty() && e.issues().is_empty());
        assert!(!e.replace_config(tall.clone(), 0.2), "the same config is no step");
        // an edit right after is its own step: Undo brings back the pack, a second one the draft
        e.set("terrain.sea_level", json!(66), 0.3).unwrap();
        assert!(e.undo());
        assert_eq!(e.cfg(), &tall);
        assert!(e.undo());
        assert_eq!(e.cfg(), &before);
        assert!(e.redo());
        assert_eq!(e.cfg(), &tall);
    }

    #[test]
    fn a_new_edit_clears_redo_and_same_value_is_not_an_edit() {
        let mut e = vanilla();
        e.set("terrain.sea_level", json!(70), 0.0).unwrap();
        e.undo();
        assert!(e.can_redo());
        assert_eq!(e.set("terrain.sea_level", json!(63), 5.0), Ok(false), "same value: nothing recorded");
        assert!(e.can_redo() && !e.can_undo());
        e.set("carvers.range", json!(4), 6.0).unwrap();
        assert!(!e.can_redo());
    }

    #[test]
    fn a_run_of_edits_of_one_value_is_one_undo_step() {
        let mut e = vanilla();
        for (i, v) in [64, 65, 66, 67].into_iter().enumerate() {
            e.set("terrain.sea_level", json!(v), i as f64 * 0.1).unwrap();
        }
        assert_eq!(e.cfg().gen.terrain.sea_level, 67);
        e.set("carvers.range", json!(4), 0.5).unwrap(); // another value: a new step
        e.set("terrain.sea_level", json!(80), 0.6).unwrap(); // and back to the first one: a new step again
        assert!(e.undo());
        assert_eq!(e.cfg().gen.terrain.sea_level, 67);
        assert!(e.undo());
        assert_eq!(e.cfg().gen.carvers.range, 8);
        assert!(e.undo());
        assert_eq!(e.cfg().gen.terrain.sea_level, 63, "the whole drag is one step");
        assert!(!e.undo());
        // far apart in time: separate steps
        e.set("terrain.sea_level", json!(64), 10.0).unwrap();
        e.set("terrain.sea_level", json!(65), 20.0).unwrap();
        e.undo();
        assert_eq!(e.cfg().gen.terrain.sea_level, 64);
    }

    #[test]
    fn set_many_is_one_step_and_names_undo_too() {
        let mut e = vanilla();
        let edits = [("terrain.sea_level".to_string(), json!(50)), ("carvers.lava_level".to_string(), json!(5))];
        assert_eq!(e.set_many(&edits, "page", 0.0), Ok(true));
        assert!(e.set_name("my pack", 5.0));
        assert!(!e.set_name("my pack", 6.0));
        assert_eq!(e.cfg().name, "my pack");
        e.undo();
        assert_eq!(e.cfg().name, "vanilla");
        e.undo();
        assert_eq!((e.cfg().gen.terrain.sea_level, e.cfg().gen.carvers.lava_level), (63, 10));
    }

    #[test]
    fn type_errors_change_nothing_and_range_errors_are_issues() {
        let mut e = vanilla();
        let h = e.hash().to_string();
        assert!(e.set("terrain.sea_level", json!("high"), 0.0).is_err());
        assert!(e.set("structures.stronghold_count", json!(-1), 0.0).is_err());
        assert!(e.set("no.such.key", json!(1), 0.0).is_err());
        assert_eq!((e.hash(), e.dirty(), e.can_undo()), (h.as_str(), false, false));
        // a value of the right type outside the range is accepted and reported
        e.set("terrain.sea_level", json!(1000), 0.0).unwrap();
        assert_eq!(e.issues().len(), 1);
        assert_eq!(e.issues()[0].path, "terrain.sea_level");
        e.undo();
        assert!(e.issues().is_empty());
    }

    #[test]
    fn floats_of_f32_fields_keep_their_short_form() {
        let mut e = vanilla();
        e.set("terrain.kernel_eps", json!(0.3), 0.0).unwrap();
        assert_eq!(e.cfg().gen.terrain.kernel_eps, 0.3f32);
        assert_eq!(get(e.doc(), "terrain.kernel_eps"), Some(&json!(0.3)));
    }

    #[test]
    fn save_and_load_round_trip_keeps_the_hash() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(preset("more-mountains").unwrap());
        e.set("terrain.sea_level", json!(70), 0.0).unwrap();
        e.set("terrain.kernel_eps", json!(0.35), 1.0).unwrap();
        e.set("ores[3].dist", json!("triangular"), 2.0).unwrap();
        e.set_name("round trip", 3.0);
        let path = dir.path().join("pack.json");
        save_pack(&path, e.cfg()).unwrap();
        e.mark_saved();
        assert!(!e.dirty());
        let loaded = load_pack(&path).unwrap();
        assert_eq!(&loaded, e.cfg());
        assert_eq!(loaded.content_hash(), e.hash());
        assert_eq!(loaded.canonical_json(), e.cfg().canonical_json());
        // saving the loaded document again writes the same bytes
        let again = dir.path().join("again.json");
        save_pack(&again, &loaded).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(&again).unwrap());
        assert!(!dir.path().join("pack.json.tmp").exists());
    }

    #[test]
    fn an_invalid_pack_is_not_saved_but_loads_for_fixing() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = vanilla();
        e.set("carvers.caves.rarity", json!(0), 0.0).unwrap();
        let path = dir.path().join("bad.json");
        assert!(save_pack(&path, e.cfg()).unwrap_err().contains("carvers.caves.rarity"));
        assert!(!path.exists());
        // a hand-written file with the same problem opens, with the problem listed
        std::fs::write(&path, r#"{"format":1,"name":"x","carvers":{"caves":{"rarity":0}}}"#).unwrap();
        let loaded = load_pack(&path).unwrap();
        assert_eq!(loaded.validate().len(), 1);
        std::fs::write(&path, r#"{"format":1,"terain":{}}"#).unwrap();
        assert!(load_pack(&path).unwrap_err().contains("terain"));
        std::fs::write(&path, "not json").unwrap();
        assert!(load_pack(&path).is_err());
        assert!(load_pack(&dir.path().join("missing.json")).is_err());
    }
}
