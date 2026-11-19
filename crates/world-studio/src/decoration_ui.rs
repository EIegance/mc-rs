//! The decoration editors of a custom biome (WG-F4): the tree mix, the feature rules, the structure switches and the fog colour. Spawn lists, the other
//! colours and the plain decoration counts are the E3 rows of `vertical`.
//!
//! The edits are pure functions of the document (the tests run them through the real `Editor` and the validator); the drawing only calls them. The
//! `decoration` object is a key that is present or absent: an edit that leaves both lists empty takes it away, so a biome the user never decorated
//! keeps the F3 document (and its hash).

use egui::{self, Ui};
use mc_worldgen_config::{FeatureKind, TreeBase, TreeKind, MAX_CUSTOM_TREES, MAX_FEATURE_RULES, MAX_TREE_MIX};
use serde_json::{json, Map, Value};

use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{control, Cx, Op};
use crate::vertical::{arr, issues_under, show_issues};

/// (document name, label) of the trees and features, for the pickers.
pub const TREES: [(&str, &str); 9] = [
    ("oak", "Oak"),
    ("big_oak", "Big oak"),
    ("birch", "Birch"),
    ("spruce", "Spruce (bushy)"),
    ("pine", "Pine (tall)"),
    ("swamp", "Swamp tree"),
    ("jungle", "Jungle tree"),
    ("jungle_bush", "Jungle bush"),
    ("giant_jungle", "Giant jungle tree"),
];

pub const FEATURES: [(&str, &str); 22] = [
    ("tree", "Trees"),
    ("grass", "Tall grass"),
    ("fern", "Ferns"),
    ("flower", "Dandelions"),
    ("rose", "Roses"),
    ("brown_mushroom", "Brown mushrooms"),
    ("red_mushroom", "Red mushrooms"),
    ("huge_mushroom", "Huge mushrooms"),
    ("reeds", "Sugar cane"),
    ("cactus", "Cacti"),
    ("pumpkin", "Pumpkins"),
    ("lily_pad", "Lily pads"),
    ("dead_bush", "Dead bushes"),
    ("sand_patch", "Sand patches"),
    ("clay_patch", "Clay patches"),
    ("gravel_patch", "Gravel patches"),
    ("ore", "Ore veins"),
    ("water_lake", "Water lakes"),
    ("lava_lake", "Lava lakes"),
    ("water_spring", "Water springs"),
    ("lava_spring", "Lava springs"),
    ("melon", "Melons"),
];

const PLACES: [(&str, &str); 4] =
    [("anywhere", "Anywhere"), ("surface", "Dry ground only"), ("underwater", "Under water only"), ("cave_floor", "On cave floors")];

/// (document name, label) of the bases of a custom tree.
pub const TREE_BASES: [(&str, &str); 14] = [
    ("oak", "Oak"),
    ("big_oak", "Big oak"),
    ("birch", "Birch"),
    ("spruce", "Spruce (bushy)"),
    ("pine", "Pine (tall)"),
    ("swamp", "Swamp tree"),
    ("jungle", "Jungle tree"),
    ("jungle_bush", "Jungle bush / shrub"),
    ("giant_jungle", "Giant jungle tree"),
    ("huge_mushroom", "Huge mushroom"),
    ("mega_spruce", "Mega spruce (2 x 2)"),
    ("fallen_log", "Fallen log"),
    ("dead_tree", "Dead tree"),
    ("shape", "Custom shape"),
];

const VARIANTS: [(&str, &str); 2] = [("brown", "Brown"), ("red", "Red")];

/// The switches of `BiomeStructures`, as (key, label, tooltip).
pub const STRUCTURES: [(&str, &str, &str); 5] = [
    ("villages", "Villages", "A village may start in this biome (and be built over it). Villages in a desert-class biome use the sandstone look."),
    ("desert_temple", "Desert temples", "A desert pyramid may start here. With two temple switches on, each start takes one of them by its chunk."),
    ("jungle_temple", "Jungle temples", "A jungle temple may start here."),
    ("witch_hut", "Witch huts", "A witch hut may start here (its witch spawns as in a swamp)."),
    ("strongholds", "Strongholds", "The search for the three stronghold positions may move one into this biome (within 112 blocks of its ring position)."),
];

/// The screenshot hook: `MC_STUDIO_OPEN=1` opens the collapsed sections of the biome editor.
pub fn hook_open() -> bool {
    std::env::var_os("MC_STUDIO_OPEN").is_some()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// defaults and reading

/// A new rule of `feature`: a count that shows something, the vanilla ranges and sizes left to the generator.
pub fn rule_default(feature: &str) -> Value {
    match feature {
        "ore" => json!({"feature": "ore", "count": 8, "block": 15, "size": 8, "y": {"min": 0, "max": 64}}),
        "water_lake" | "lava_lake" => json!({"feature": feature, "count": 0.25}),
        "water_spring" | "lava_spring" => json!({"feature": feature, "count": 5}),
        "tree" => json!({"feature": "tree", "count": 3}),
        "huge_mushroom" | "pumpkin" | "cactus" | "dead_bush" | "reeds" => json!({"feature": feature, "count": 1}),
        _ => json!({"feature": feature, "count": 2}),
    }
}

fn kind_of(rule: &Value) -> Option<FeatureKind> {
    let name = rule.get("feature")?.as_str()?;
    FeatureKind::ALL.into_iter().find(|k| k.id() == name)
}

fn biome_path(idx: usize) -> String {
    format!("band_biomes[{idx}]")
}

fn object_at(cur: &Value, path: &str) -> Option<Map<String, Value>> {
    get(cur, path)?.as_object().cloned()
}

fn list<'a>(cur: &'a Value, idx: usize, name: &str) -> &'a [Value] {
    arr(cur, &format!("band_biomes[{idx}].decoration.{name}"))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

/// The biome `idx` rewritten by `edit` on its `decoration` object (made when absent); the key leaves the biome when both lists end up empty.
fn with_decoration(cur: &Value, idx: usize, edit: impl FnOnce(&mut Map<String, Value>) -> Option<()>) -> Option<Op> {
    let path = biome_path(idx);
    let mut b = object_at(cur, &path)?;
    let mut d = b.get("decoration").and_then(Value::as_object).cloned().unwrap_or_default();
    edit(&mut d)?;
    for k in ["trees", "features", "custom_trees"] {
        if d.get(k).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            d.remove(k);
        }
    }
    if d.is_empty() {
        b.remove("decoration");
    } else {
        b.insert("decoration".into(), Value::Object(d));
    }
    Some(Op::Set(path, Value::Object(b)))
}

fn items(d: &mut Map<String, Value>, key: &str) -> Vec<Value> {
    d.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// A tree appended to the mix: the first kind that is not in it yet, weight 1.
pub fn add_tree(cur: &Value, idx: usize) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut trees = items(d, "trees");
        if trees.len() >= MAX_TREE_MIX {
            return None;
        }
        let used: Vec<&str> = trees.iter().filter_map(|t| t.get("tree").and_then(Value::as_str)).collect();
        let next = TreeKind::ALL.into_iter().find(|k| !used.contains(&k.id()))?;
        trees.push(json!({"tree": next.id(), "weight": 1}));
        d.insert("trees".into(), Value::Array(trees));
        Some(())
    })
}

pub fn remove_tree(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut trees = items(d, "trees");
        if i >= trees.len() {
            return None;
        }
        trees.remove(i);
        d.insert("trees".into(), Value::Array(trees));
        Some(())
    })
}

/// A rule of `feature` appended.
pub fn add_rule(cur: &Value, idx: usize, feature: &str) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut rules = items(d, "features");
        if rules.len() >= MAX_FEATURE_RULES {
            return None;
        }
        rules.push(rule_default(feature));
        d.insert("features".into(), Value::Array(rules));
        Some(())
    })
}

pub fn remove_rule(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut rules = items(d, "features");
        if i >= rules.len() {
            return None;
        }
        rules.remove(i);
        d.insert("features".into(), Value::Array(rules));
        Some(())
    })
}

/// Rule `i` moved up (`-1`) or down (`1`): rules run in order.
pub fn move_rule(cur: &Value, idx: usize, i: usize, delta: i32) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut rules = items(d, "features");
        let j = i as i64 + i64::from(delta);
        if i >= rules.len() || j < 0 || j as usize >= rules.len() {
            return None;
        }
        rules.swap(i, j as usize);
        d.insert("features".into(), Value::Array(rules));
        Some(())
    })
}

/// Rule `i` changed to another feature: its count stays, the parts the new feature has no use for (block, size) leave, an ore gets its block.
pub fn set_rule_feature(cur: &Value, idx: usize, i: usize, feature: &str) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut rules = items(d, "features");
        let rule = rules.get_mut(i)?.as_object_mut()?;
        let kind = FeatureKind::ALL.into_iter().find(|k| k.id() == feature)?;
        rule.insert("feature".into(), json!(feature));
        if !kind.takes_block() {
            rule.remove("block");
        } else {
            rule.entry("block").or_insert(json!(15));
        }
        if !kind.takes_size() {
            rule.remove("size");
        }
        if kind != FeatureKind::Tree {
            rule.remove("tree");
        }
        if !kind.takes_cave_floor() && rule.get("place").and_then(Value::as_str) == Some("cave_floor") {
            rule.remove("place");
            rule.remove("lava_gap");
        }
        d.insert("features".into(), Value::Array(rules));
        Some(())
    })
}

/// Puts `value` at `key` of rule `i` (`None` takes the key away): the optional height range, block and size.
pub fn set_rule_key(cur: &Value, idx: usize, i: usize, key: &str, value: Option<Value>) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut rules = items(d, "features");
        let rule = rules.get_mut(i)?.as_object_mut()?;
        match value {
            Some(v) => rule.insert(key.to_string(), v),
            None => rule.remove(key),
        };
        d.insert("features".into(), Value::Array(rules));
        Some(())
    })
}

/// One structure switch of biome `idx`; the key leaves the biome when all five are off.
pub fn set_structure(cur: &Value, idx: usize, key: &str, on: bool) -> Option<Op> {
    let path = biome_path(idx);
    let mut b = object_at(cur, &path)?;
    let mut s = b.get("structures").and_then(Value::as_object).cloned().unwrap_or_default();
    if on {
        s.insert(key.to_string(), json!(true));
    } else {
        s.remove(key);
    }
    if s.is_empty() {
        b.remove("structures");
    } else {
        b.insert("structures".into(), Value::Object(s));
    }
    Some(Op::Set(path, Value::Object(b)))
}

/// The surface ruins switch of biome `idx` (Studio audit C): on = the built-in surface ruins may start in it; off takes the key away (a custom
/// biome has none by default).
pub fn set_ruins(cur: &Value, idx: usize, on: bool) -> Option<Op> {
    get(cur, &biome_path(idx))?;
    Some(Op::Set(format!("{}.decorator.surface_ruins", biome_path(idx)), if on { json!(true) } else { Value::Null }))
}

/// The fog colour of biome `idx`: its own (`Some`) or the sky's (`None`, the key leaves `colors`).
pub fn set_fog(cur: &Value, idx: usize, fog: Option<u32>) -> Option<Op> {
    let path = format!("band_biomes[{idx}].colors");
    let mut c = object_at(cur, &path)?;
    match fog {
        Some(v) => c.insert("fog".into(), json!(v)),
        None => c.remove("fog"),
    };
    Some(Op::Set(path, Value::Object(c)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

/// The fog colour row of the colour grid: a switch ("its own") and the picker; off = the sky colour.
pub fn fog_row(ui: &mut Ui, cx: &Cx, p: &str, idx: usize, ops: &mut Vec<Op>) {
    let own = get(cx.cur, &format!("{p}.colors.fog")).and_then(Value::as_u64);
    ui.label("Fog colour").on_hover_text("The base colour of the fog while the camera is in this biome. Off: the sky colour.");
    ui.horizontal(|ui| {
        let mut on = own.is_some();
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, "own")).on_hover_text("Off: the fog takes the sky colour").changed() {
            let sky = get(cx.cur, &format!("{p}.colors.sky")).and_then(Value::as_u64).unwrap_or(0xC0D8FF) as u32;
            ops.extend(set_fog(cx.cur, idx, on.then_some(sky)));
        }
        if let Some(v) = own {
            let mut c = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
            if ui.add_enabled(!cx.read_only, |ui: &mut Ui| ui.color_edit_button_srgb(&mut c)).changed() {
                ops.push(Op::Set(format!("{p}.colors.fog"), crate::vertical::rgb_json(c)));
            }
            ui.weak(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
        }
    });
    ui.end_row();
}

fn choice(ui: &mut Ui, cx: &Cx, path: &str, options: &'static [(&'static str, &'static str)], ops: &mut Vec<Op>) {
    if let Some(cur) = get(cx.cur, path) {
        let bad = cx.issues.iter().any(|p| p.path == path);
        if let Some(v) = control(ui, path, Kind::Choice(options), cur, bad) {
            ops.push(Op::Set(path.to_string(), v));
        }
    }
}

fn number(ui: &mut Ui, cx: &Cx, path: &str, kind: Kind, ops: &mut Vec<Op>) {
    if let Some(cur) = get(cx.cur, path) {
        let bad = cx.issues.iter().any(|p| p.path == path);
        if let Some(v) = control(ui, path, kind, cur, bad) {
            // (a whole-number box stops at its range: a patch Size dragged past 9 would pause the previews)
            let v = match (kind, v.as_i64()) {
                (Kind::Int { lo, hi }, Some(n)) => json!(n.clamp(i64::from(lo), i64::from(hi))),
                _ => v,
            };
            ops.push(Op::Set(path.to_string(), v));
        }
    }
}

/// The three editors under the decoration counts of a biome (`sel` is its index in `band_biomes`).
pub fn sections(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    trees(ui, cx, sel, ops);
    custom_trees(ui, cx, sel, ops);
    rules(ui, cx, sel, ops);
    structures(ui, cx, sel, ops);
}

fn trees(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let p = biome_path(sel);
    egui::CollapsingHeader::new(egui::RichText::new("Tree mix").strong()).id_salt(("deco-trees", sel)).default_open(hook_open()).show(ui, |ui| {
        ui.weak("Every tree attempt of the biome (the Trees count above, the extra tree and the tree rules) picks one of these by weight. Empty: the trees of the biome's class.");
        let trees = list(cx.cur, sel, "trees");
        let total: i64 = trees.iter().filter_map(|t| t.get("weight").and_then(Value::as_i64)).sum();
        for (j, t) in trees.iter().enumerate() {
            let tp = format!("{p}.decoration.trees[{j}]");
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    choice(ui, cx, &format!("{tp}.tree"), &TREES, ops);
                    ui.label("weight");
                    number(ui, cx, &format!("{tp}.weight"), Kind::Int { lo: 1, hi: 1000 }, ops);
                    let w = t.get("weight").and_then(Value::as_i64).unwrap_or(0);
                    if total > 0 {
                        ui.weak(format!("{:.0} %", 100.0 * w as f64 / total as f64));
                    }
                    if ui.small_button("x").on_hover_text("Remove this tree").clicked() {
                        ops.extend(remove_tree(cx.cur, sel, j));
                    }
                });
            });
            show_issues(ui, &issues_under(cx, &tp));
        }
        if trees.is_empty() {
            ui.weak("Empty: the biome's class picks (a forest grows oak, birch and big oak).");
        }
        if ui.add_enabled(!cx.read_only && trees.len() < MAX_TREE_MIX, egui::Button::new("Add a tree").small()).clicked() {
            ops.extend(add_tree(cx.cur, sel));
        }
        show_issues(ui, &cx.issues.iter().filter(|i| i.path == format!("{p}.decoration.trees")).collect::<Vec<_>>());
    });
}

fn rules(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let p = biome_path(sel);
    egui::CollapsingHeader::new(egui::RichText::new("Feature rules").strong()).id_salt(("deco-rules", sel)).default_open(hook_open()).show(ui, |ui| {
        ui.weak("Vanilla features tried after the biome's own decoration, in this order. A rule says how many attempts per chunk, between which heights and on what kind of ground. A decimal count is a chance (0.25 = every fourth chunk). In a vertical biome the rules run only inside its cells (4x4x4 blocks): an attempt that lands outside them is dropped, and a rule without a height range draws over the rows of the biome.");
        let rules = list(cx.cur, sel, "features");
        for (i, rule) in rules.iter().enumerate() {
            let rp = format!("{p}.decoration.features[{i}]");
            let kind = kind_of(rule);
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("{}.", i + 1));
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        let now = rule.get("feature").and_then(Value::as_str).unwrap_or("");
                        let shown = FEATURES.iter().find(|(id, _)| *id == now).map_or(now, |(_, l)| *l);
                        egui::ComboBox::from_id_salt(("rule-feature", sel, i)).width(150.0).selected_text(shown).show_ui(ui, |ui| {
                            for (id, label) in FEATURES {
                                if ui.selectable_label(id == now, label).clicked() && id != now {
                                    ops.extend(set_rule_feature(cx.cur, sel, i, id));
                                }
                            }
                        });
                        if ui.add_enabled(i > 0, egui::Button::new("Up").small()).on_hover_text("Runs earlier").clicked() {
                            ops.extend(move_rule(cx.cur, sel, i, -1));
                        }
                        if ui.add_enabled(i + 1 < rules.len(), egui::Button::new("Down").small()).on_hover_text("Runs later").clicked() {
                            ops.extend(move_rule(cx.cur, sel, i, 1));
                        }
                        if ui.small_button("Remove").clicked() {
                            ops.extend(remove_rule(cx.cur, sel, i));
                        }
                    });
                });
                egui::Grid::new(("rule-grid", sel, i)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label("Attempts per chunk").on_hover_text("A decimal is a chance: 0.5 = one chunk in two gets an attempt");
                    ui.add_enabled_ui(!cx.read_only, |ui| number(ui, cx, &format!("{rp}.count"), Kind::Dec { lo: 0.0, hi: 256.0, step: 0.05 }, ops));
                    ui.end_row();
                    y_row(ui, cx, &rp, sel, i, rule, kind, ops);
                    ui.label("Where").on_hover_text("Judged on the column of each attempt: dry ground only, or only where the top of the column is water");
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        let now = rule.get("place").and_then(Value::as_str).unwrap_or("anywhere");
                        let shown = PLACES.iter().find(|(id, _)| *id == now).map_or(now, |(_, l)| *l);
                        egui::ComboBox::from_id_salt(("rule-place", sel, i)).width(150.0).selected_text(shown).show_ui(ui, |ui| {
                            for (id, label) in PLACES {
                                if ui.selectable_label(id == now, label).clicked() && id != now {
                                    ops.extend(set_rule_key(cx.cur, sel, i, "place", (id != "anywhere").then(|| json!(id))));
                                }
                            }
                        });
                    });
                    ui.end_row();
                    rule_conditions(ui, cx, &rp, sel, i, rule, kind, ops);
                    if kind.is_some_and(FeatureKind::takes_block) {
                        ui.label("Block").on_hover_text("The block of the vein (it replaces stone)");
                        ui.add_enabled_ui(!cx.read_only, |ui| number(ui, cx, &format!("{rp}.block"), Kind::Block, ops));
                        ui.end_row();
                    }
                    if kind.is_some_and(FeatureKind::takes_size) {
                        let (default, range, tip) = patch_size_default(cx.cur, kind);
                        opt_number(ui, cx, &rp, sel, i, rule, set_rule_key, "size", "Size", tip, default, range, ops);
                    }
                });
                show_issues(ui, &issues_under(cx, &rp));
            });
        }
        if rules.is_empty() {
            ui.weak("No rules: the biome decorates as its counts say.");
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!cx.read_only && rules.len() < MAX_FEATURE_RULES, |ui| {
                egui::ComboBox::from_id_salt(("rule-add", sel)).width(150.0).selected_text("Add a rule...").show_ui(ui, |ui| {
                    for (id, label) in FEATURES {
                        if ui.selectable_label(false, label).clicked() {
                            ops.extend(add_rule(cx.cur, sel, id));
                        }
                    }
                });
            });
        });
        show_issues(ui, &cx.issues.iter().filter(|i| i.path == format!("{p}.decoration.features")).collect::<Vec<_>>());
    });
}

/// The optional height range of a rule: a switch and the two ends.
#[allow(clippy::too_many_arguments)]
fn y_row(ui: &mut Ui, cx: &Cx, rp: &str, sel: usize, i: usize, rule: &Value, kind: Option<FeatureKind>, ops: &mut Vec<Op>) {
    let draws = kind.is_none_or(FeatureKind::draws_y);
    let label = if draws { "Height range" } else { "Ground height" };
    let tip = if draws {
        "The attempt's height is drawn between these (world y, the top one excluded). Off: the vanilla range of the feature (in a vertical biome: the rows its cells span). Down to -128 and up to 512 for the tall and deep worlds."
    } else {
        "The feature only grows where the ground lies between these heights. Off: at any height."
    };
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let cur = rule.get("y");
            let mut on = cur.is_some();
            if ui.checkbox(&mut on, "").on_hover_text(tip).changed() {
                ops.extend(set_rule_key(cx.cur, sel, i, "y", on.then(|| json!({"min": 0, "max": 128}))));
            }
            if cur.is_some() {
                ui.weak("from");
                number(ui, cx, &format!("{rp}.y.min"), Kind::Int { lo: -128, hi: 511 }, ops);
                ui.weak("to");
                number(ui, cx, &format!("{rp}.y.max"), Kind::Int { lo: -127, hi: 512 }, ops);
            }
        });
    });
    ui.end_row();
}

/// A setter of one key of the rule (`set_rule_key`) or of the custom tree (`set_custom_key`) number `i` of biome `sel`.
type SetKey = fn(&Value, usize, usize, &str, Option<Value>) -> Option<Op>;

/// The checkbox of an optional number: on writes `default` at `key`, off removes the key.
fn toggle_key(set: SetKey, cur: &Value, sel: usize, i: usize, key: &str, on: bool, default: i64) -> Option<Op> {
    set(cur, sel, i, key, on.then(|| json!(default)))
}

/// The default and the range of a rule's Size for a feature kind (studio UX audit 9): an ore 1..64 (vanilla 8); a sand / clay / gravel patch 3..9
/// (the validator's range: a bigger patch can reach a chunk that is not loaded yet) starting at the size the generator uses without the tick, the
/// document's `decoration.sand_size` / `clay_size` / `gravel_size`.
fn patch_size_default(cur: &Value, kind: Option<FeatureKind>) -> (i64, Kind, &'static str) {
    let top = i64::from(mc_worldgen_config::validate::MAX_SAFE_PATCH);
    let doc = |k: &str, d: i64| crate::model::get(cur, &format!("decoration.{k}")).and_then(Value::as_i64).unwrap_or(d).clamp(3, top);
    let patch = Kind::Int { lo: 3, hi: top as i32 };
    match kind {
        Some(FeatureKind::Ore) => (8, Kind::Int { lo: 1, hi: 64 }, "Vein size; off = the vanilla size"),
        Some(FeatureKind::ClayPatch) => (doc("clay_size", 4), patch, "Patch size, 3 to 9 (a bigger patch can reach a chunk that is not loaded yet); off = the Decoration page's clay patch size"),
        Some(FeatureKind::GravelPatch) => (doc("gravel_size", 7), patch, "Patch size, 3 to 9 (a bigger patch can reach a chunk that is not loaded yet); off = the Decoration page's gravel patch size"),
        _ => (doc("sand_size", 7), patch, "Patch size, 3 to 9 (a bigger patch can reach a chunk that is not loaded yet); off = the Decoration page's sand patch size"),
    }
}

#[allow(clippy::too_many_arguments)]
fn opt_number(ui: &mut Ui, cx: &Cx, rp: &str, sel: usize, i: usize, rule: &Value, set: SetKey, key: &str, label: &str, tip: &str, default: i64, kind: Kind, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let mut on = rule.get(key).is_some();
            if ui.checkbox(&mut on, "").on_hover_text(tip).changed() {
                ops.extend(toggle_key(set, cx.cur, sel, i, key, on, default));
            }
            if on {
                number(ui, cx, &format!("{rp}.{key}"), kind, ops);
            }
        });
    });
    ui.end_row();
}

// ---------------------------------------------------------------------------------------------------------------------------------
// WG-TREES: custom trees and the conditions of a rule

/// A custom tree of `base` appended: the next free name `treeN`, every parameter left to the generator.
pub fn add_custom_tree(cur: &Value, idx: usize, base: &str) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut v = items(d, "custom_trees");
        if v.len() >= MAX_CUSTOM_TREES || !TREE_BASES.iter().any(|(id, _)| *id == base) {
            return None;
        }
        let mut n = v.len() + 1;
        let name = loop {
            let c = format!("tree{n}");
            if !v.iter().any(|t| t.get("name").and_then(Value::as_str) == Some(c.as_str())) {
                break c;
            }
            n += 1;
        };
        v.push(crate::tree_shape_ui::new_tree(&name, base));
        d.insert("custom_trees".into(), Value::Array(v));
        Some(())
    })
}

pub fn remove_custom_tree(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut v = items(d, "custom_trees");
        if i >= v.len() {
            return None;
        }
        v.remove(i);
        d.insert("custom_trees".into(), Value::Array(v));
        Some(())
    })
}

/// Puts `value` at `key` of custom tree `i` (`None` takes the key away).
pub fn set_custom_key(cur: &Value, idx: usize, i: usize, key: &str, value: Option<Value>) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut v = items(d, "custom_trees");
        let t = v.get_mut(i)?.as_object_mut()?;
        match value {
            Some(x) => t.insert(key.to_string(), x),
            None => t.remove(key),
        };
        d.insert("custom_trees".into(), Value::Array(v));
        Some(())
    })
}

/// Puts decoration group `group` (`vines`, `cocoa`, ...) of custom tree `i` to `value` (`None` switches it off); the `decor` key leaves the tree with
/// its last group.
pub fn set_custom_decor(cur: &Value, idx: usize, i: usize, group: &str, value: Option<Value>) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        let mut v = items(d, "custom_trees");
        let t = v.get_mut(i)?.as_object_mut()?;
        let mut decor = t.get("decor").and_then(Value::as_object).cloned().unwrap_or_default();
        match value {
            Some(x) => decor.insert(group.to_string(), x),
            None => decor.remove(group),
        };
        if decor.is_empty() {
            t.remove("decor");
        } else {
            t.insert("decor".into(), Value::Object(decor));
        }
        d.insert("custom_trees".into(), Value::Array(v));
        Some(())
    })
}

/// Custom tree `i` rebuilt on another base: its name and weight stay, the parameters go (they belong to the old generator).
pub fn set_custom_base(cur: &Value, idx: usize, i: usize, base: &str) -> Option<Op> {
    with_decoration(cur, idx, |d| {
        if !TREE_BASES.iter().any(|(id, _)| *id == base) {
            return None;
        }
        let mut v = items(d, "custom_trees");
        let old = v.get(i)?.as_object()?.clone();
        let mut t = Map::new();
        for k in ["name", "weight"] {
            if let Some(x) = old.get(k) {
                t.insert(k.to_string(), x.clone());
            }
        }
        t.insert("base".into(), json!(base));
        if base == "shape" {
            t.insert("shape".into(), crate::tree_shape_ui::default_shape_json());
            t.insert("height".into(), json!([5, 8]));
        }
        v[i] = Value::Object(t);
        d.insert("custom_trees".into(), Value::Array(v));
        Some(())
    })
}

/// A comma separated list of whole numbers ("2, 3"), or `None` when a part is not one.
pub fn parse_ids(text: &str) -> Option<Vec<i64>> {
    text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| t.parse::<i64>().ok()).collect()
}

fn ids_text(v: Option<&Value>) -> String {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).map(|n| n.to_string()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// A text box for a list of ids; `edit` turns the parsed list (`None` = empty = take the key away) into the document edit.
fn id_list(ui: &mut Ui, cx: &Cx, path: &str, label: &str, tip: &str, edit: impl FnOnce(Option<Value>) -> Option<Op>, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    let id = egui::Id::new(("deco-ids", path));
    let doc = ids_text(get(cx.cur, path));
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).filter(|t| parse_ids(t).is_none_or(|v| ids_text(Some(&json!(v))) == doc)).unwrap_or_else(|| doc.clone());
    let bad = parse_ids(&text).is_none();
    let changed = ui
        .add_enabled_ui(!cx.read_only, |ui| ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0).hint_text("e.g. 2, 3")).on_hover_text(tip).changed())
        .inner;
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    if bad {
        ui.colored_label(egui::Color32::LIGHT_RED, "numbers separated by commas");
    }
    if changed {
        if let Some(v) = parse_ids(&text) {
            ops.extend(edit((!v.is_empty()).then(|| json!(v))));
        }
    }
    ui.end_row();
}

/// A switch that adds the group `default` at `rp.key` and shows its numbers (`fields`: key, label, kind) beside it.
#[allow(clippy::too_many_arguments)]
fn opt_group(ui: &mut Ui, cx: &Cx, rp: &str, key: &str, label: &str, tip: &str, default: Value, fields: &[(&str, &str, Kind)], edit: impl FnOnce(Option<Value>) -> Option<Op>, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    let on = get(cx.cur, &format!("{rp}.{key}")).is_some();
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let mut now = on;
            if ui.checkbox(&mut now, "").on_hover_text(tip).changed() {
                ops.extend(edit(now.then_some(default)));
            }
            if on {
                for (k, l, kind) in fields {
                    ui.weak(*l);
                    number(ui, cx, &format!("{rp}.{key}.{k}"), *kind, ops);
                }
            }
        });
    });
    ui.end_row();
}

/// The WG-TREES rows of a feature rule: the named tree, the height limits with their blend, density, biomes, slope, ground blocks, lava gap.
#[allow(clippy::too_many_arguments)]
fn rule_conditions(ui: &mut Ui, cx: &Cx, rp: &str, sel: usize, i: usize, rule: &Value, kind: Option<FeatureKind>, ops: &mut Vec<Op>) {
    if kind == Some(FeatureKind::Tree) {
        let names: Vec<String> = list(cx.cur, sel, "custom_trees").iter().filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_string)).collect();
        if !names.is_empty() {
            ui.label("Tree").on_hover_text("Which tree this rule places: one of the biome's custom trees, or the biome's whole tree mix");
            ui.add_enabled_ui(!cx.read_only, |ui| {
                let now = rule.get("tree").and_then(Value::as_str).map(str::to_string);
                egui::ComboBox::from_id_salt(("rule-tree", sel, i)).width(150.0).selected_text(now.clone().unwrap_or_else(|| "The tree mix".into())).show_ui(ui, |ui| {
                    if ui.selectable_label(now.is_none(), "The tree mix").clicked() && now.is_some() {
                        ops.extend(set_rule_key(cx.cur, sel, i, "tree", None));
                    }
                    for n in &names {
                        if ui.selectable_label(now.as_deref() == Some(n.as_str()), n).clicked() && now.as_deref() != Some(n.as_str()) {
                            ops.extend(set_rule_key(cx.cur, sel, i, "tree", Some(json!(n))));
                        }
                    }
                });
            });
            ui.end_row();
        }
    }
    let y = Kind::Int { lo: -128, hi: 512 };
    opt_number(ui, cx, rp, sel, i, rule, set_rule_key, "min_y", "Lowest y", "Nothing is placed below this height (the ground a tree grows on, or the height of the attempt). The random numbers stay the same; attempts are only dropped", 0, y, ops);
    opt_number(ui, cx, rp, sel, i, rule, set_rule_key, "max_y", "Highest y", "Nothing is placed above this height: a tree line on mountains. With a blend below it thins out toward the limit", 128, y, ops);
    if rule.get("min_y").is_some() || rule.get("max_y").is_some() {
        opt_number(ui, cx, rp, sel, i, rule, set_rule_key, "y_blend", "Limit blend", "Blocks inside each limit over which the chance of a placement falls from 100 % to 0, so it thins out instead of ending in a wall", 16, Kind::Dec { lo: 0.0, hi: 64.0, step: 1.0 }, ops);
        opt_group(
            ui,
            cx,
            rp,
            "y_jitter",
            "Ragged limits",
            "A noise that shifts both limits up and down, so the line is not level",
            json!({"scale": 64, "amplitude": 6, "octaves": 2}),
            &[("scale", "size", Kind::Float { lo: 16.0, hi: 4096.0, open_lo: false }), ("amplitude", "blocks", Kind::Float { lo: 0.0, hi: 64.0, open_lo: false })],
            |v| set_rule_key(cx.cur, sel, i, "y_jitter", v),
            ops,
        );
    }
    opt_group(
        ui,
        cx,
        rp,
        "density",
        "Density noise",
        "A noise over the ground that thins the attempts out: groves and clearings. Attempts where the noise is below the cutoff are dropped; over the softness the chance rises from 0 to 100 %",
        json!({"scale": 128, "octaves": 2, "cutoff": 0.0, "soft": 0.3}),
        &[
            ("scale", "size", Kind::Float { lo: 16.0, hi: 2048.0, open_lo: false }),
            ("cutoff", "cutoff", Kind::Float { lo: -1.0, hi: 1.0, open_lo: false }),
            ("soft", "softness", Kind::Float { lo: 0.0, hi: 2.0, open_lo: false }),
        ],
        |v| set_rule_key(cx.cur, sel, i, "density", v),
        ops,
    );
    opt_number(ui, cx, rp, sel, i, rule, set_rule_key, "slope_max", "Steepest ground", "Only where the ground two blocks away on each side differs by at most this many blocks", 3, Kind::Int { lo: 0, hi: 64 }, ops);
    id_list(ui, cx, &format!("{rp}.biomes"), "Only in biomes", "Biome ids (comma separated) the attempt's column must be in; empty = any", |v| set_rule_key(cx.cur, sel, i, "biomes", v), ops);
    id_list(ui, cx, &format!("{rp}.on"), "Only on blocks", "Block ids (comma separated) the placement must stand on; empty = any", |v| set_rule_key(cx.cur, sel, i, "on", v), ops);
    if rule.get("place").and_then(Value::as_str) == Some("cave_floor") {
        opt_number(ui, cx, rp, sel, i, rule, set_rule_key, "lava_gap", "Lava gap", "No lava within this many blocks below the cave floor", 3, Kind::Int { lo: 0, hi: 16 }, ops);
    }
}

fn custom_trees(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let p = biome_path(sel);
    egui::CollapsingHeader::new(egui::RichText::new("Custom trees").strong()).id_salt(("deco-custom", sel)).default_open(hook_open()).show(ui, |ui| {
        ui.weak("The vanilla tree generators with their numbers changed: with nothing changed a custom tree is the vanilla tree, block for block. Each joins the tree mix with its weight (0 = only a tree rule that names it places it).");
        let trees = list(cx.cur, sel, "custom_trees");
        for (i, t) in trees.iter().enumerate() {
            let tp = format!("{p}.decoration.custom_trees[{i}]");
            let base_id = t.get("base").and_then(Value::as_str).unwrap_or("oak").to_string();
            let base = TreeBase::ALL.into_iter().find(|b| b.id() == base_id).unwrap_or(TreeBase::Oak);
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        let name_id = egui::Id::new(("deco-tree-name", &tp));
                        let doc = t.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        let mut name = ui.data_mut(|d| d.get_temp::<String>(name_id)).filter(|n| n.trim() == doc).unwrap_or_else(|| doc.clone());
                        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(110.0)).on_hover_text("The name tree rules refer to").changed() {
                            ops.extend(set_custom_key(cx.cur, sel, i, "name", Some(json!(name.trim()))));
                        }
                        ui.data_mut(|d| d.insert_temp(name_id, name));
                        let shown = TREE_BASES.iter().find(|(id, _)| *id == base_id).map_or(base_id.as_str(), |(_, l)| *l);
                        egui::ComboBox::from_id_salt(("custom-base", sel, i)).width(160.0).selected_text(shown).show_ui(ui, |ui| {
                            for (id, label) in TREE_BASES {
                                if ui.selectable_label(id == base_id, label).clicked() && id != base_id {
                                    ops.extend(set_custom_base(cx.cur, sel, i, id));
                                }
                            }
                        });
                        ui.label("weight");
                        let w = t.get("weight").is_some();
                        if !w {
                            if ui.small_button("1").on_hover_text("Weight in the tree mix (click to change)").clicked() {
                                ops.extend(set_custom_key(cx.cur, sel, i, "weight", Some(json!(2))));
                            }
                        } else {
                            number(ui, cx, &format!("{tp}.weight"), Kind::Int { lo: 0, hi: 1000 }, ops);
                        }
                        if ui.small_button("Remove").clicked() {
                            ops.extend(remove_custom_tree(cx.cur, sel, i));
                        }
                    });
                });
                egui::Grid::new(("custom-grid", sel, i)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    custom_params(ui, cx, &tp, sel, i, t, base, ops);
                });
                egui::CollapsingHeader::new("Preview").id_salt(("tree-preview", &tp)).default_open(true).show(ui, |ui| crate::tree_preview::panel(ui, egui::Id::new(("tree-preview-state", &tp)), t));
                show_issues(ui, &issues_under(cx, &tp));
            });
        }
        if trees.is_empty() {
            ui.weak("None: the biome grows the trees of its mix or its class.");
        }
        ui.add_enabled_ui(!cx.read_only && trees.len() < MAX_CUSTOM_TREES, |ui| {
            egui::ComboBox::from_id_salt(("custom-add", sel)).width(160.0).selected_text("Add a custom tree...").show_ui(ui, |ui| {
                for (id, label) in TREE_BASES {
                    if ui.selectable_label(false, label).clicked() {
                        ops.extend(add_custom_tree(cx.cur, sel, id));
                    }
                }
            });
        });
        show_issues(ui, &cx.issues.iter().filter(|i| i.path == format!("{p}.decoration.custom_trees")).collect::<Vec<_>>());
    });
}

/// The parameter rows of one custom tree: only the ones its base takes, each with a switch (off = the generator's own number).
#[allow(clippy::too_many_arguments)]
fn custom_params(ui: &mut Ui, cx: &Cx, tp: &str, sel: usize, i: usize, t: &Value, base: TreeBase, ops: &mut Vec<Op>) {
    use mc_worldgen_config::TreeParam as P;
    let dh = base.default_height();
    let dl = base.default_log();
    let dv = base.default_leaves();
    let height = Kind::Int { lo: 1, hi: 48 };
    let block = Kind::Block;
    let meta = Kind::Int { lo: 0, hi: 15 };
    if base.takes(P::Height) {
        let tip = if base == TreeBase::JungleBush {
            "How many logs the bush's trunk has (min, max); the leaves sit on top of the last one"
        } else if matches!(base, TreeBase::Jungle | TreeBase::GiantJungle) {
            "Height range (min, max). The generator picks a size from min up to max - 2 and adds 0 to 2"
        } else {
            "Height range (min, max), both included"
        };
        opt_group(ui, cx, tp, "height", "Height", tip, json!([dh[0], dh[1]]), &[], |v| set_custom_key(cx.cur, sel, i, "height", v), ops);
        if t.get("height").is_some() {
            ui.label("");
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    ui.weak("from");
                    number(ui, cx, &format!("{tp}.height[0]"), height, ops);
                    ui.weak("to");
                    number(ui, cx, &format!("{tp}.height[1]"), height, ops);
                });
            });
            ui.end_row();
        }
    }
    for (key, label, on, def) in [("log", "Log block", base.takes(P::Log), dl), ("leaves", "Leaf block", base.takes(P::Leaves), dv)] {
        if on {
            opt_group(
                ui,
                cx,
                tp,
                key,
                label,
                "The block (and its metadata) the tree is made of; off = the generator's own",
                json!({"id": def.id, "meta": def.meta}),
                &[("id", "block", block), ("meta", "meta", meta)],
                |v| set_custom_key(cx.cur, sel, i, key, v),
                ops,
            );
        }
    }
    if base.takes(P::LeafRadius) {
        let (lo, hi) = base.leaf_radius_range();
        let tip = match base {
            TreeBase::Pine => "How wide the crown gets at its widest (off: a random width up to the crown length)",
            TreeBase::GiantJungle => "How far the top canopy ring reaches from the trunk",
            TreeBase::BigOak => "How wide the middle layers of each leaf cluster are (the end layers are one less)",
            _ => "How far the widest layer of leaves reaches from the trunk",
        };
        opt_number(ui, cx, tp, sel, i, t, set_custom_key, "leaf_radius", "Leaf radius", tip, i64::from(base.default_leaf_radius()), Kind::Int { lo, hi }, ops);
    }
    if base.takes(P::LeafKeep) {
        opt_number(ui, cx, tp, sel, i, t, set_custom_key, "leaf_keep", "Leaf density", "The share of leaves that grow (0 to 1): the rest are left out at random. Off: all of them, as vanilla", 1, Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }, ops);
    }
    if base.takes(P::Vines) {
        ui.label("Vines").on_hover_text("Vines on the trunk and hanging from the leaves (on the jungle tree also cocoa pods)");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let cur = t.get("vines").and_then(Value::as_bool).unwrap_or(base.default_vines());
            let mut now = cur;
            if ui.checkbox(&mut now, "").changed() {
                ops.extend(set_custom_key(cx.cur, sel, i, "vines", (now != base.default_vines()).then(|| json!(now))));
            }
        });
        ui.end_row();
    }
    for (key, label, on, def) in [("bare", "Bare trunk", base.takes(P::Bare), base.default_bare()), ("crown", "Crown length", base.takes(P::Crown), base.default_crown()), ("radius", "Widest cone", base.takes(P::Radius), base.default_radius())] {
        if on {
            opt_group(ui, cx, tp, key, label, "A range (min, max) the generator draws from", json!([def[0], def[1]]), &[], |v| set_custom_key(cx.cur, sel, i, key, v), ops);
            if t.get(key).is_some() {
                ui.label("");
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        ui.weak("from");
                        number(ui, cx, &format!("{tp}.{key}[0]"), Kind::Int { lo: 0, hi: 8 }, ops);
                        ui.weak("to");
                        number(ui, cx, &format!("{tp}.{key}[1]"), Kind::Int { lo: 0, hi: 8 }, ops);
                    });
                });
                ui.end_row();
            }
        }
    }
    if base.takes(P::LeafDensity) {
        opt_number(ui, cx, tp, sel, i, t, set_custom_key, "leaf_density", "Foliage density", "How thick the leaf clusters are (vanilla 1)", 1, Kind::Float { lo: 0.3, hi: 1.6, open_lo: false }, ops);
    }
    if base.takes(P::BranchSlope) {
        ui.label("Branch slope").on_hover_text("How steeply the branches rise (vanilla 0.381)");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let on = t.get("branch_slope").is_some();
            let mut now = on;
            if ui.checkbox(&mut now, "").changed() {
                ops.extend(set_custom_key(cx.cur, sel, i, "branch_slope", now.then(|| json!(0.381))));
            }
            if on {
                number(ui, cx, &format!("{tp}.branch_slope"), Kind::Float { lo: 0.15, hi: 0.7, open_lo: false }, ops);
            }
        });
        ui.end_row();
    }
    if base.takes(P::Variant) {
        ui.label("Cap colour").on_hover_text("Off: brown or red by chance as in vanilla");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let on = t.get("variant").is_some();
            let mut now = on;
            if ui.checkbox(&mut now, "").changed() {
                ops.extend(set_custom_key(cx.cur, sel, i, "variant", now.then(|| json!("brown"))));
            }
            if on {
                choice(ui, cx, &format!("{tp}.variant"), &VARIANTS, ops);
            }
        });
        ui.end_row();
    }
    if base.takes(P::Soil) {
        id_list(ui, cx, &format!("{tp}.soil"), "Grows on", "Block ids (comma separated) the tree grows on, and leaves as they are; empty = grass and dirt, which the tree turns to dirt under its trunk", |v| set_custom_key(cx.cur, sel, i, "soil", v), ops);
    }
    if base == TreeBase::Shape {
        crate::tree_shape_ui::rows(ui, cx, tp, t, ops);
    }
    crate::tree_decor_ui::rows(ui, cx, tp, sel, i, t, base, ops);
}

fn structures(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let p = biome_path(sel);
    egui::CollapsingHeader::new(egui::RichText::new("Structures").strong()).id_salt(("deco-structs", sel)).default_open(hook_open()).show(ui, |ui| {
        ui.weak("Which structures may start in this biome when the world's structures are on. Off for every new biome; the vanilla biomes keep their own rules.");
        for (key, label, tip) in STRUCTURES {
            let on = get(cx.cur, &format!("{p}.structures.{key}")).and_then(Value::as_bool).unwrap_or(false);
            let mut now = on;
            if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, label)).on_hover_text(tip).changed() {
                ops.extend(set_structure(cx.cur, sel, key, now));
            }
        }
        // (Studio audit C) the built-in surface ruins: only where the biome is the ground
        if get(cx.cur, &format!("{p}.base_height")).is_some() {
            let on = get(cx.cur, &format!("{p}.decorator.surface_ruins")).and_then(Value::as_bool).unwrap_or(false);
            let mut now = on;
            if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, "Surface ruins")).on_hover_text("The rare small ruins (a sunken courtyard, a fallen watchtower, a well, a pillar ring) may start in this biome. The world's Surface ruins switch (Structures page) still has to be on.").changed() {
                ops.extend(set_ruins(cx.cur, sel, now));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::{Placement, WorldgenConfig};

    fn editor() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| Some(op), 0.0);
        e
    }

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Option<Op>, now: f64) {
        match op(e.doc()).expect("an edit") {
            Op::Set(p, v) => {
                e.set(&p, v, now).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, now).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    fn valid(e: &Editor) {
        assert!(e.issues().is_empty(), "{:?}", e.issues());
    }

    #[test]
    fn the_name_lists_match_the_config_types() {
        for (k, (id, label)) in TreeKind::ALL.into_iter().zip(TREES) {
            assert_eq!((k.id(), k.label()), (id, label.trim()));
        }
        for (k, (id, label)) in FeatureKind::ALL.into_iter().zip(FEATURES) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        for (b, (id, label)) in TreeBase::ALL.into_iter().zip(TREE_BASES) {
            assert_eq!((b.id(), b.label()), (id, label));
        }
        for (key, ..) in STRUCTURES {
            let s: mc_worldgen_config::BiomeStructures = serde_json::from_value(json!({ key: true })).unwrap();
            assert!(!s.is_default(), "{key}");
        }
        // every default rule is a valid one
        for (id, _) in FEATURES {
            let r: mc_worldgen_config::FeatureRule = serde_json::from_value(rule_default(id)).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(r.feature.id(), id);
        }
    }

    #[test]
    fn trees_and_rules_are_added_edited_ordered_and_removed_and_the_key_leaves_with_the_last() {
        let mut e = editor();
        assert!(e.doc()["band_biomes"][0].get("decoration").is_none());
        apply(&mut e, |d| add_tree(d, 0), 1.0);
        apply(&mut e, |d| add_tree(d, 0), 2.0);
        valid(&e);
        let mix = |e: &Editor| e.cfg().gen.band_biomes[0].decoration.as_ref().map(|d| d.trees.iter().map(|t| (t.tree.id(), t.weight)).collect::<Vec<_>>());
        assert_eq!(mix(&e), Some(vec![("oak", 1), ("big_oak", 1)]));
        e.set("band_biomes[0].decoration.trees[1].weight", json!(9), 3.0).unwrap();
        e.set("band_biomes[0].decoration.trees[0].tree", json!("birch"), 4.0).unwrap();
        assert_eq!(mix(&e), Some(vec![("birch", 1), ("big_oak", 9)]));
        // a duplicate is refused with a message on the entry
        e.set("band_biomes[0].decoration.trees[1].tree", json!("birch"), 5.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].decoration.trees[1].tree"));
        e.set("band_biomes[0].decoration.trees[1].tree", json!("pine"), 6.0).unwrap();
        valid(&e);
        // rules
        apply(&mut e, |d| add_rule(d, 0, "ore"), 7.0);
        apply(&mut e, |d| add_rule(d, 0, "cactus"), 8.0);
        apply(&mut e, |d| move_rule(d, 0, 1, -1), 9.0);
        valid(&e);
        let feats = |e: &Editor| e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().features.iter().map(|r| r.feature.id()).collect::<Vec<_>>();
        assert_eq!(feats(&e), ["cactus", "ore"]);
        // optional parts
        apply(&mut e, |d| set_rule_key(d, 0, 0, "y", Some(json!({"min": 63, "max": 100}))), 10.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "place", Some(json!("surface"))), 11.0);
        valid(&e);
        let r = e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().features[0].clone();
        assert_eq!((r.y, r.place), (Some(mc_worldgen_config::YRange::new(63, 100)), Placement::Surface));
        apply(&mut e, |d| set_rule_key(d, 0, 0, "place", None), 12.0);
        assert!(e.doc()["band_biomes"][0]["decoration"]["features"][0].get("place").is_none());
        // switching an ore rule to a feature without a block takes the block and size away; back to an ore gives the block again
        apply(&mut e, |d| set_rule_feature(d, 0, 1, "flower"), 13.0);
        valid(&e);
        assert!(e.doc()["band_biomes"][0]["decoration"]["features"][1].get("block").is_none());
        apply(&mut e, |d| set_rule_feature(d, 0, 1, "ore"), 14.0);
        valid(&e);
        // removal: the key leaves the biome with the last entry
        apply(&mut e, |d| remove_rule(d, 0, 1), 15.0);
        apply(&mut e, |d| remove_rule(d, 0, 0), 16.0);
        apply(&mut e, |d| remove_tree(d, 0, 1), 17.0);
        assert!(e.doc()["band_biomes"][0].get("decoration").is_some());
        apply(&mut e, |d| remove_tree(d, 0, 0), 18.0);
        assert!(e.doc()["band_biomes"][0].get("decoration").is_none(), "an undecorated biome keeps the F3 document");
        // the limits
        for k in 0..MAX_TREE_MIX + 2 {
            if let Some(op) = add_tree(e.doc(), 0) {
                apply(&mut e, |_| Some(op), 20.0 + k as f64);
            }
        }
        assert_eq!(mix(&e).map(|m| m.len()), Some(MAX_TREE_MIX));
        assert!(add_tree(e.doc(), 0).is_none());
        valid(&e);
        // an index past the list edits nothing
        assert!(remove_rule(e.doc(), 0, 5).is_none() && move_rule(e.doc(), 0, 0, -1).is_none() && add_tree(e.doc(), 9).is_none());
    }

    #[test]
    fn a_custom_trees_optional_numbers_are_written_to_the_tree_not_to_the_rule_of_the_same_index() {
        let mut e = editor();
        apply(&mut e, |d| add_custom_tree(d, 0, "oak"), 1.0);
        // no rule at all: the checkbox still switches the tree's leaf radius on
        apply(&mut e, |d| toggle_key(set_custom_key, d, 0, 0, "leaf_radius", true, 2), 2.0);
        assert_eq!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0]["leaf_radius"], json!(2));
        e.set("band_biomes[0].decoration.custom_trees[0].leaf_radius", json!(4), 3.0).unwrap();
        valid(&e);
        assert_eq!(e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[0].leaf_radius(), 4);
        // a rule of the same index keeps its own keys
        apply(&mut e, |d| add_rule(d, 0, "tree"), 4.0);
        apply(&mut e, |d| toggle_key(set_custom_key, d, 0, 0, "leaf_radius", false, 2), 5.0);
        apply(&mut e, |d| toggle_key(set_custom_key, d, 0, 0, "leaf_radius", true, 2), 6.0);
        valid(&e);
        assert!(e.doc()["band_biomes"][0]["decoration"]["features"][0].get("leaf_radius").is_none());
        assert_eq!(e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[0].leaf_radius, Some(2));
        apply(&mut e, |d| toggle_key(set_custom_key, d, 0, 0, "leaf_radius", false, 2), 7.0);
        assert!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0].get("leaf_radius").is_none());
        // a big oak's foliage density goes the same way
        apply(&mut e, |d| add_custom_tree(d, 0, "big_oak"), 8.0);
        apply(&mut e, |d| toggle_key(set_custom_key, d, 0, 1, "leaf_density", true, 1), 9.0);
        valid(&e);
        assert_eq!(e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[1].leaf_density, Some(1.0));
    }

    #[test]
    fn custom_trees_and_rule_conditions_are_added_edited_and_validated() {
        let mut e = editor();
        apply(&mut e, |d| add_custom_tree(d, 0, "birch"), 1.0);
        apply(&mut e, |d| add_custom_tree(d, 0, "spruce"), 2.0);
        valid(&e);
        let names = |e: &Editor| e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&e), ["tree1", "tree2"]);
        // a parameter the base takes
        apply(&mut e, |d| set_custom_key(d, 0, 0, "height", Some(json!([8, 12]))), 3.0);
        valid(&e);
        // a parameter it does not take is refused with a message on the field
        apply(&mut e, |d| set_custom_key(d, 0, 0, "bare", Some(json!([1, 2]))), 4.0);
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].decoration.custom_trees[0].bare"), "{:?}", e.issues());
        // another base drops the parameters
        apply(&mut e, |d| set_custom_base(d, 0, 0, "pine"), 5.0);
        valid(&e);
        assert!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0].get("height").is_none());
        // a rule names the tree, with a tree line
        apply(&mut e, |d| add_rule(d, 0, "tree"), 6.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "tree", Some(json!("tree2"))), 7.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "max_y", Some(json!(120))), 8.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "y_blend", Some(json!(24))), 9.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "y_jitter", Some(json!({"scale": 64, "amplitude": 6, "octaves": 2}))), 10.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "density", Some(json!({"scale": 128, "octaves": 2, "cutoff": 0.0, "soft": 0.3}))), 11.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "on", Some(json!([2, 3]))), 12.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "slope_max", Some(json!(3))), 13.0);
        valid(&e);
        let r = e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().features[0].clone();
        assert_eq!((r.tree.as_deref(), r.max_y, r.y_blend, r.on.clone(), r.slope_max), (Some("tree2"), Some(120), 24.0, vec![2, 3], Some(3)));
        // a tree that does not exist is refused
        apply(&mut e, |d| set_rule_key(d, 0, 0, "tree", Some(json!("nope"))), 14.0);
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].decoration.features[0].tree"));
        apply(&mut e, |d| set_rule_key(d, 0, 0, "tree", None), 15.0);
        valid(&e);
        // cave floors, and the lava gap that belongs to them
        apply(&mut e, |d| set_rule_key(d, 0, 0, "place", Some(json!("cave_floor"))), 16.0);
        apply(&mut e, |d| set_rule_key(d, 0, 0, "lava_gap", Some(json!(3))), 17.0);
        valid(&e);
        // the ids text
        assert_eq!(parse_ids("2, 3,4"), Some(vec![2, 3, 4]));
        assert_eq!(parse_ids(""), Some(vec![]));
        assert_eq!(parse_ids("2, x"), None);
        // removal: the key leaves the biome with the last entry
        apply(&mut e, |d| remove_rule(d, 0, 0), 18.0);
        apply(&mut e, |d| remove_custom_tree(d, 0, 1), 19.0);
        apply(&mut e, |d| remove_custom_tree(d, 0, 0), 20.0);
        assert!(e.doc()["band_biomes"][0].get("decoration").is_none());
        for k in 0..MAX_CUSTOM_TREES + 2 {
            if let Some(op) = add_custom_tree(e.doc(), 0, "oak") {
                apply(&mut e, |_| Some(op), 30.0 + k as f64);
            }
        }
        assert_eq!(names(&e).len(), MAX_CUSTOM_TREES);
        valid(&e);
    }

    #[test]
    fn structure_switches_and_the_fog_colour_edit_the_document_and_validate() {
        let mut e = editor();
        for (n, (key, ..)) in STRUCTURES.into_iter().enumerate() {
            apply(&mut e, |d| set_structure(d, 0, key, true), n as f64);
        }
        valid(&e);
        let s = e.cfg().gen.band_biomes[0].structures;
        assert!(s.villages && s.desert_temple && s.jungle_temple && s.witch_hut && s.strongholds);
        apply(&mut e, |d| set_structure(d, 0, "villages", false), 10.0);
        assert!(!e.cfg().gen.band_biomes[0].structures.villages && e.cfg().gen.band_biomes[0].structures.witch_hut);
        for (key, ..) in STRUCTURES {
            apply(&mut e, |d| set_structure(d, 0, key, false), 11.0);
        }
        assert!(e.doc()["band_biomes"][0].get("structures").is_none(), "all off: the key leaves the biome");
        apply(&mut e, |d| set_fog(d, 0, Some(0x445566)), 12.0);
        valid(&e);
        assert_eq!(e.cfg().gen.band_biomes[0].colors.fog_or_sky(), 0x445566);
        apply(&mut e, |d| set_fog(d, 0, None), 13.0);
        assert!(e.doc()["band_biomes"][0]["colors"].get("fog").is_none());
        // undo walks back through the edits
        assert!(e.undo());
        assert_eq!(e.cfg().gen.band_biomes[0].colors.fog, Some(0x445566));
    }

    /// Studio UX audit 9: a patch rule's Size is 3..9 and starts from the document's own patch size; an ore's is 1..64 and starts at 8.
    #[test]
    fn a_patch_size_starts_from_the_documents_size_and_stays_in_the_validators_range() {
        let mut doc = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let (d, k, _) = patch_size_default(&doc, Some(FeatureKind::GravelPatch));
        assert_eq!(d, doc["decoration"]["gravel_size"].as_i64().unwrap(), "the tick must not change the result");
        assert!(matches!(k, Kind::Int { lo: 3, hi: 9 }));
        assert_eq!(patch_size_default(&doc, Some(FeatureKind::ClayPatch)).0, 4);
        assert_eq!(patch_size_default(&doc, Some(FeatureKind::SandPatch)).0, 7);
        let (d, k, _) = patch_size_default(&doc, Some(FeatureKind::Ore));
        assert_eq!(d, 8);
        assert!(matches!(k, Kind::Int { lo: 1, hi: 64 }));
        // a document size beyond the safe one (the Decoration page allows 128) still gives a valid default
        crate::model::set(&mut doc, "decoration.sand_size", json!(60)).unwrap();
        assert_eq!(patch_size_default(&doc, Some(FeatureKind::SandPatch)).0, 9);
    }
}
