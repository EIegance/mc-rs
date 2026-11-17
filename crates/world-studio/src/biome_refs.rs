//! Everything in a document that names a custom biome (WG audit B, #7): placement rows, rare variants, sub-biome rules, sizes, river handling,
//! shore variants, regions, formations, cave carvers, band rules' parents, other biomes' feature rules and masks. One walker over the document
//! serves the "used in N places" tags, the remove button's tooltip and the removal itself (which repairs every place: an entry that names the
//! biome goes, an id list loses the id, and an entry whose id list becomes empty goes too, because an empty list would mean "everywhere").
//! The walker is pure (a `serde_json::Value` in, edits out); the tests run it through the real `Editor` and the validator.

use mc_worldgen_config::Issue;
use serde_json::Value;

/// One place that names the biome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BiomeRef {
    /// The path of the value that names it (`layers.regions[0].interior.biomes[1].biome`).
    pub path: String,
    /// What the place is, singular (`region`, `formation` ...).
    pub what: &'static str,
}

/// The keys that hold one biome id: the entry that has the key goes with the biome.
const ENTRY_KEYS: [&str; 2] = ["biome", "parent"];
/// The optional keys that hold one biome id: only the key goes.
const OPTIONAL_KEYS: [&str; 2] = ["shore", "band_biome"];
/// The keys that hold a list of biome ids. An entry whose list is emptied by the removal goes too (`neighbours` empty means the same as without
/// the id, so it stays).
const LIST_KEYS: [&str; 5] = ["biomes", "parents", "replaces", "neighbours", "ids"];

fn label_of(path: &str) -> &'static str {
    let first = |p: &str| path.starts_with(p);
    if first("layers.placements") {
        "weighted pick row"
    } else if first("layers.rare_variants") {
        "rare variant"
    } else if first("layers.sub_biomes") {
        "sub-biome rule"
    } else if first("layers.biome_sizes") {
        "size setting"
    } else if first("layers.biome_rivers") {
        "river setting"
    } else if first("layers.shore_variants") {
        "shore variant"
    } else if first("layers.regions") {
        "region"
    } else if first("formations") {
        "formation"
    } else if path.contains("carvers") {
        "cave carver"
    } else if first("bands") {
        "band rule"
    } else if first("band_biomes") {
        "setting of another biome"
    } else {
        "other setting"
    }
}

/// The entry a path belongs to (`layers.regions[0].interior...` -> `layers.regions[0]`): one place counts once however many of its values name the biome.
fn entry_of(path: &str) -> &str {
    path.find(']').map_or(path, |i| &path[..=i])
}

struct Walk {
    id: i64,
    hits: Vec<BiomeRef>,
}

impl Walk {
    fn hit(&mut self, path: &str) {
        self.hits.push(BiomeRef { path: path.to_string(), what: label_of(path) });
    }

    /// `true`: the value asks its nearest enclosing list entry to go (an array removes such an element; an object passes the request up).
    fn walk(&mut self, v: &mut Value, path: &str) -> bool {
        match v {
            Value::Object(m) => {
                let mut drop = false;
                for key in ENTRY_KEYS {
                    if m.get(key).and_then(Value::as_i64) == Some(self.id) {
                        self.hit(&join(path, key));
                        drop = true;
                    }
                }
                for key in OPTIONAL_KEYS {
                    if m.get(key).and_then(Value::as_i64) == Some(self.id) {
                        m.remove(key);
                        self.hit(&join(path, key));
                    }
                }
                for key in LIST_KEYS {
                    if let Some(Value::Array(a)) = m.get_mut(key) {
                        if a.iter().any(|x| x.as_i64() == Some(self.id)) {
                            a.retain(|x| x.as_i64() != Some(self.id));
                            let empty = a.is_empty();
                            self.hit(&join(path, key));
                            if empty && key != "neighbours" {
                                drop = true;
                            }
                        }
                    }
                }
                let keys: Vec<String> = m.keys().cloned().collect();
                for k in keys {
                    let child_path = join(path, &k);
                    // (the regions have their own rules, and the walker never goes into the biome list: the removed biome's entry is gone from it)
                    if child_path == "layers.regions" {
                        continue;
                    }
                    if let Some(child) = m.get_mut(&k) {
                        if self.walk(child, &child_path) {
                            drop = true;
                        }
                    }
                }
                drop
            }
            Value::Array(a) => {
                let old = std::mem::take(a);
                for (i, mut e) in old.into_iter().enumerate() {
                    if !self.walk(&mut e, &format!("{path}[{i}]")) {
                        a.push(e);
                    }
                }
                false
            }
            _ => false,
        }
    }

    /// The regions: a region whose interior cannot keep its shape without the biome goes (and so does the region name from the formations'
    /// filters, done by the caller); a ring, a ridge band or a table row of the biome goes with the whole region. Returns the removed names.
    fn regions(&mut self, root: &mut Value) -> Vec<String> {
        let mut removed = Vec::new();
        let Some(Value::Array(list)) = root.get_mut("layers").and_then(|l| l.get_mut("regions")) else { return removed };
        let old = std::mem::take(list);
        for (i, mut region) in old.into_iter().enumerate() {
            let p = format!("layers.regions[{i}]");
            if self.region(&mut region, &p) {
                removed.push(region.get("name").and_then(Value::as_str).unwrap_or("").to_string());
            } else {
                list.push(region);
            }
        }
        removed
    }

    /// `true`: the whole region goes.
    fn region(&mut self, region: &mut Value, p: &str) -> bool {
        let id = self.id;
        let names = |e: &Value, k: &str| e.get(k).and_then(Value::as_i64) == Some(id);
        let mut goes = false;
        if let Some(edge) = region.get("edge_biome") {
            if names(edge, "biome") {
                self.hit(&format!("{p}.edge_biome"));
                if let Some(o) = region.as_object_mut() {
                    o.remove("edge_biome");
                }
            }
        }
        let Some(interior) = region.get_mut("interior") else { return false };
        let kind = interior.get("type").and_then(Value::as_str).unwrap_or("").to_string();
        // (a row of a Voronoi or stack table goes alone; a ring or a ridge band is part of a layout, so the region goes)
        let rows = |key: &'static str| -> Option<&'static str> {
            match (kind.as_str(), key) {
                ("voronoi", "biomes") | ("stack", "table") => Some("drop the row"),
                ("rings", "rings") | ("ridge", "bands") => Some("drop the region"),
                _ => None,
            }
        };
        for key in ["biomes", "table", "rings", "bands"] {
            let Some(mode) = rows(key) else { continue };
            let Some(Value::Array(a)) = interior.get_mut(key) else { continue };
            if !a.iter().any(|e| names(e, "biome")) {
                continue;
            }
            self.hit(&format!("{p}.interior.{key}"));
            if mode == "drop the region" {
                goes = true;
            } else {
                a.retain(|e| !names(e, "biome"));
                goes |= a.is_empty();
            }
        }
        if kind == "stack" {
            if let Some(Value::Array(h)) = interior.get_mut("hills") {
                if h.iter().any(|e| names(e, "biome") || names(e, "parent")) {
                    self.hit(&format!("{p}.interior.hills"));
                    h.retain(|e| !names(e, "biome") && !names(e, "parent"));
                }
            }
        }
        goes
    }
}

/// `doc` with the band biome `id` (named `name`) scrubbed out of everything else, and every place that named it. The biome's own entry in
/// `band_biomes` must be gone already (its decorator row carries its own id, which the walker would take for a reference).
fn scrub(doc: &mut Value, id: i64, name: &str) -> Vec<BiomeRef> {
    let mut w = Walk { id, hits: Vec::new() };
    // the band rules name a band biome by its name
    if let Some(Value::Array(rules)) = doc.get_mut("bands") {
        let old = std::mem::take(rules);
        for (i, r) in old.into_iter().enumerate() {
            if !name.is_empty() && r.get("biome").and_then(Value::as_str) == Some(name) {
                w.hit(&format!("bands[{i}].biome"));
            } else {
                rules.push(r);
            }
        }
    }
    let removed_regions = w.regions(doc);
    w.walk(doc, "");
    // a removed region leaves the formations' filters (a filter left with no region at all would stand everywhere: the formation goes)
    for name in removed_regions.iter().filter(|n| !n.is_empty()) {
        if let Some(Value::Array(list)) = doc.get_mut("formations") {
            let old = std::mem::take(list);
            for (i, mut f) in old.into_iter().enumerate() {
                let mut gone = false;
                if let Some(Value::Array(rs)) = f.get_mut("filter").and_then(|x| x.get_mut("regions")) {
                    if rs.iter().any(|r| r.as_str() == Some(name)) {
                        rs.retain(|r| r.as_str() != Some(name));
                        w.hit(&format!("formations[{i}].filter.regions"));
                        gone = rs.is_empty();
                    }
                }
                if !gone {
                    list.push(f);
                }
            }
        }
    }
    w.hits
}

/// Repairs everything in `doc` that still names the band biome `id` (named `name`), whose own entry is gone from `band_biomes` already, and returns
/// the edits that did it (`doc` is changed too, so a second biome can be repaired on top).
pub fn repair_after_removal(doc: &mut Value, id: i64, name: &str) -> Vec<(String, Value)> {
    let before = doc.clone();
    scrub(doc, id, name);
    diff(&before, doc)
}

/// The places (other than the biome's own entry) that name the band biome `id`.
pub fn references(cur: &Value, id: i64) -> Vec<BiomeRef> {
    let name = name_of(cur, id);
    let mut doc = cur.clone();
    if let Some(l) = doc.get_mut("band_biomes").and_then(Value::as_array_mut) {
        l.retain(|b| b.get("id").and_then(Value::as_i64) != Some(id));
    }
    let mut hits = scrub(&mut doc, id, &name);
    // one entry counts once
    let mut seen = std::collections::BTreeSet::new();
    hits.retain(|h| seen.insert(entry_of(&h.path).to_string()));
    hits
}

fn name_of(cur: &Value, id: i64) -> String {
    crate::vertical::arr(cur, "band_biomes").iter().find(|b| b.get("id").and_then(Value::as_i64) == Some(id)).and_then(|b| b.get("name")?.as_str()).unwrap_or("").to_string()
}

/// "2 regions, 1 formation": the places in words (empty for none).
pub fn describe(refs: &[BiomeRef]) -> String {
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for r in refs {
        match counts.iter_mut().find(|(w, _)| *w == r.what) {
            Some((_, n)) => *n += 1,
            None => counts.push((r.what, 1)),
        }
    }
    counts.iter().map(|(w, n)| format!("{n} {w}{}", if *n == 1 { "" } else { "s" })).collect::<Vec<_>>().join(", ")
}

/// How many things place the biome in the world: placement rows, rare variants, sub-biome rules, shore variants and regions (what the "(no rule)"
/// tag asks; the band rules, which name it by name, are counted by the caller).
pub fn placed_count(cur: &Value, id: i64) -> usize {
    let named = |list: &str, key: &str| crate::vertical::arr(cur, list).iter().filter(|e| e.get(key).and_then(Value::as_i64) == Some(id)).count();
    let regions = crate::vertical::arr(cur, "layers.regions")
        .iter()
        .filter(|r| {
            let mut probe = Walk { id, hits: Vec::new() };
            probe.region(&mut Value::clone(r), "r");
            !probe.hits.is_empty()
        })
        .count();
    regions + named("layers.placements", "biome") + named("layers.rare_variants", "biome") + named("layers.sub_biomes", "biome") + named("layers.shore_variants", "biome")
}

/// The edits that remove the band biome at `idx` (its id is `id`) and repair every place that named it: whole-value replacements, in the order to apply them, each at
/// the shortest path that holds a change (a list is replaced whole). The biome's own entry and the rules that name it by name are among them.
pub fn removal_edits(cur: &Value, idx: usize, id: i64) -> Vec<(String, Value)> {
    let name = crate::vertical::arr(cur, "band_biomes").get(idx).and_then(|b| b.get("name")?.as_str()).unwrap_or("").to_string();
    let mut doc = cur.clone();
    if let Some(l) = doc.get_mut("band_biomes").and_then(Value::as_array_mut) {
        if idx < l.len() {
            l.remove(idx);
        }
    }
    scrub(&mut doc, id, &name);
    diff(cur, &doc)
}

/// The edits that turn `from` into `to`: objects are walked, everything else that differs is replaced whole at its path (a key that left an
/// object replaces the object).
pub fn diff(from: &Value, to: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    diff_at(from, to, "", &mut out);
    out
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn diff_at(from: &Value, to: &Value, path: &str, out: &mut Vec<(String, Value)>) {
    if from == to {
        return;
    }
    match (from, to) {
        (Value::Object(a), Value::Object(b)) if !path.is_empty() && a.keys().any(|k| !b.contains_key(k)) => out.push((path.to_string(), to.clone())),
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                match a.get(k) {
                    Some(old) => diff_at(old, v, &join(path, k), out),
                    None => out.push((join(path, k), v.clone())),
                }
            }
            for k in a.keys().filter(|k| !b.contains_key(*k)) {
                // (only at the root: a root key that left)
                out.push((join(path, k), Value::Null));
            }
        }
        _ => out.push((path.to_string(), to.clone())),
    }
}

/// The problems the world's biome registry (name -> id, as `worldgen/biome_ids.json` has it) makes for the document's biomes: a name that the
/// world gave another id, or an id the world gave another name. Both would make "Apply to this world" fail. `reg` lists the custom entries.
pub fn registry_issues(cur: &Value, reg: &[(String, i32)]) -> Vec<Issue> {
    let mut out = Vec::new();
    for (i, b) in crate::vertical::arr(cur, "band_biomes").iter().enumerate() {
        let (Some(name), Some(id)) = (b.get("name").and_then(Value::as_str), b.get("id").and_then(Value::as_i64)) else { continue };
        let path = format!("band_biomes[{i}].name");
        if let Some((_, rid)) = reg.iter().find(|(n, _)| n == name) {
            if i64::from(*rid) != id {
                out.push(Issue { path, message: format!("this world already gave the name \"{name}\" the id {rid}, not {id}: undo the change, or name this biome something else") });
            }
        } else if let Some((rname, _)) = reg.iter().find(|(_, r)| i64::from(*r) == id) {
            out.push(Issue { path, message: format!("this world already gave the id {id} to the biome \"{rname}\": a biome keeps its name once the world has used it (name it \"{rname}\" again, or remove it and make a new one)") });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;
    use serde_json::json;

    fn two_biomes() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        for _ in 0..2 {
            let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
            match op {
                crate::ui_pages::Op::Many(m, k) => e.set_many(&m, &k, 0.0).unwrap(),
                _ => unreachable!(),
            };
        }
        e
    }

    /// Fills every kind of place with biome 40 (and 41 where a second biome is needed).
    fn everywhere(e: &mut Editor) {
        let mut edits: Vec<(&str, Value)> = vec![
            ("layers.rare_variants", json!([{"biome": 41, "odds": 100, "parents": [0], "min_size": 1, "shore": 40}, {"biome": 41, "odds": 50, "parents": [40], "min_size": 0}, {"biome": 41, "odds": 20, "parents": [40, 1], "neighbours": [40], "min_size": 0}])),
            ("layers.sub_biomes", json!([{"parent": 40, "biome": 41, "odds": 3}, {"parent": 1, "biome": 40, "odds": 3}])),
            ("layers.biome_sizes", json!([{"biome": 40, "size": 2.0}, {"biome": 41, "size": 2.0}])),
            ("layers.biome_rivers", json!([{"biome": 40, "rivers": "avoid"}, {"biome": 41, "rivers": "avoid"}])),
            ("layers.shore_variants", json!([{"biome": 40, "width": [4.0, 8.0]}, {"biome": 41, "width": [4.0, 8.0], "replaces": [16], "parents": [40, 1]}, {"biome": 41, "width": [4.0, 8.0], "replaces": [40]}])),
        ];
        let mut doc = e.doc().clone();
        for (p, v) in edits.drain(..) {
            crate::model::set(&mut doc, p, v).unwrap();
        }
        e.set_many(&edits_of(&doc, e.doc()), "fill", 1.0).unwrap();
    }

    fn edits_of(to: &Value, from: &Value) -> Vec<(String, Value)> {
        diff(from, to)
    }

    #[test]
    fn the_walker_finds_and_repairs_every_kind_of_place() {
        let mut e = two_biomes();
        everywhere(&mut e);
        // the formations, the carvers and the bands too (through whole-list edits of values the config accepts)
        let before = e.doc().clone();
        let refs = references(&before, 40);
        assert!(refs.len() >= 8, "{refs:?}");
        let text = describe(&refs);
        for w in ["weighted pick row", "rare variant", "sub-biome rule", "size setting", "river setting", "shore variant"] {
            assert!(text.contains(w), "{w} in {text}");
        }
        let edits = removal_edits(&before, 0, 40);
        e.set_many(&edits, "remove", 2.0).unwrap();
        // nothing names 40 any more, and the other biome (41) keeps what it had
        assert!(references(e.doc(), 40).is_empty(), "{:?}", references(e.doc(), 40));
        assert!(!e.doc().to_string().contains("\"biome\":40") && !e.doc().to_string().contains("\"parent\":40"));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let g = &e.cfg().gen.layers;
        assert_eq!(g.biome_sizes.len(), 1);
        assert_eq!(g.biome_rivers.len(), 1);
        // the variant that had 40 as its only parent went, the one with parents [40, 1] kept [1], and its neighbours lost 40
        assert_eq!(g.rare_variants.len(), 2);
        assert_eq!(g.rare_variants[0].shore, None);
        assert_eq!(g.rare_variants[1].parents, [1]);
        assert!(g.rare_variants[1].neighbours.is_empty());
        // (the variant of 40 went; the one that replaced only 40 went with it, an emptied list would mean the beach; the other lost 40 from its parents)
        assert_eq!(g.shore_variants.len(), 1);
        assert_eq!(g.shore_variants[0].biome, 41);
        assert!(g.shore_variants[0].replaces == [16] && g.shore_variants[0].parents == [1]);
        assert_eq!(e.cfg().gen.band_biomes.len(), 1);
        assert_eq!(e.cfg().gen.band_biomes[0].id, 41);
    }

    #[test]
    fn a_region_formation_carver_and_feature_rule_that_name_the_biome_are_repaired() {
        let mut e = two_biomes();
        let mut doc = e.doc().clone();
        let region = |name: &str, biome: i64| json!({"name": name, "interior": {"type": "voronoi", "cells": 4, "biomes": [{"biome": biome, "weight": 1.0}, {"biome": 1, "weight": 1.0}]}, "edge_biome": {"biome": 41, "width": 32.0}});
        let only = json!({"name": "only40", "interior": {"type": "voronoi", "cells": 4, "biomes": [{"biome": 40, "weight": 1.0}]}});
        crate::model::set(&mut doc, "layers.regions", json!([region("mixed", 40), only, region("other", 41)])).unwrap();
        let formation = |name: &str, biomes: Value, regions: Value| json!({"name": name, "kind": "boulder", "filter": {"biomes": biomes, "regions": regions}});
        crate::model::set(&mut doc, "formations", json!([formation("f_both", json!([40, 41]), json!([])), formation("f_only", json!([40]), json!([])), formation("f_region", json!([]), json!(["only40"])), formation("f_free", json!([]), json!([]))])).unwrap();
        crate::model::set(&mut doc, "carvers.extra", json!([])).unwrap();
        // a feature rule of the other biome that is limited to biome 40
        let rules = json!([{"feature": "tree", "count": 1.0, "biomes": [40]}, {"feature": "tree", "count": 1.0, "biomes": [40, 1]}]);
        crate::model::set(&mut doc, "band_biomes[1].decoration", json!({"features": rules})).unwrap_or_else(|e| panic!("{e}"));
        e.set_many(&diff(e.doc(), &doc), "fill", 1.0).unwrap_or_else(|er| panic!("{er}"));
        let refs = references(e.doc(), 40);
        let text = describe(&refs);
        assert!(text.contains("2 regions") && text.contains("formation") && text.contains("setting of another biome"), "{text}");
        e.set_many(&removal_edits(e.doc(), 0, 40), "remove", 2.0).unwrap();
        assert!(references(e.doc(), 40).is_empty());
        let g = &e.cfg().gen;
        // "mixed" keeps its other row, "only40" went with the formation that stood in it, "other" is untouched
        assert_eq!(g.layers.regions.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["mixed", "other"]);
        let names: Vec<&str> = g.formations.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["f_both", "f_free"], "the formation that only stood in 40 or in the removed region goes");
        assert_eq!(g.formations[0].filter.biomes, [41]);
        let rules = &g.band_biomes[0].decoration.as_ref().unwrap().features;
        assert_eq!(rules.len(), 1, "the rule limited to 40 alone goes, the other keeps biome 1");
        assert_eq!(rules[0].biomes, [1]);
    }

    #[test]
    fn a_biome_placed_only_by_a_region_counts_as_placed() {
        let mut e = two_biomes();
        let mut doc = e.doc().clone();
        // 41 has its weighted row from `add_surface_biome`; take it out and place it in a region instead
        crate::model::set(&mut doc, "layers.placements", json!([])).unwrap();
        crate::model::set(&mut doc, "layers.regions", json!([{"name": "r", "interior": {"type": "voronoi", "cells": 4, "biomes": [{"biome": 41, "weight": 1.0}, {"biome": 1, "weight": 1.0}]}}])).unwrap();
        e.set_many(&diff(e.doc(), &doc), "fill", 1.0).unwrap();
        assert_eq!(placed_count(e.doc(), 40), 0);
        assert_eq!(placed_count(e.doc(), 41), 1);
        // ... and the same through the old tag helper
        assert_eq!(crate::vertical::rules_using(e.doc(), "surface_biome_2"), 1);
        assert_eq!(crate::vertical::rules_using(e.doc(), "surface_biome"), 0);
    }

    #[test]
    fn a_band_rule_that_names_the_biome_goes_with_it() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let op = crate::vertical::add_example(e.doc(), "frozen_peaks", &[]).unwrap();
        if let crate::ui_pages::Op::Many(m, k) = op {
            e.set_many(&m, &k, 0.0).unwrap();
        }
        let id = e.cfg().gen.band_biomes[0].id as i64;
        assert!(describe(&references(e.doc(), id)).contains("band rule"));
        e.set_many(&removal_edits(e.doc(), 0, id), "remove", 1.0).unwrap();
        assert!(e.cfg().gen.bands.is_empty() && e.cfg().gen.band_biomes.is_empty());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
    }

    #[test]
    fn the_registry_clashes_are_problems_on_the_name() {
        let doc = json!({"band_biomes": [{"name": "a", "id": 40}, {"name": "b", "id": 41}, {"name": "c", "id": 42}]});
        assert!(registry_issues(&doc, &[]).is_empty());
        let reg = vec![("a".to_string(), 40), ("b".to_string(), 45), ("old".to_string(), 42)];
        let issues = registry_issues(&doc, &reg);
        let paths: Vec<&str> = issues.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, ["band_biomes[1].name", "band_biomes[2].name"]);
        assert!(issues[0].message.contains("id 45") && issues[1].message.contains("\"old\""), "{issues:?}");
    }
}
