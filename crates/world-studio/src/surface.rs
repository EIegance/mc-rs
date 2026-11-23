//! The Surface biomes page (WG-F1): custom biomes the land layer places (the same list as the vertical page's band biomes, edited with the same
//! editor plus their terrain shape) and the three placement lists of `layers`: weighted rows of the biome pick (per climate group), rare
//! variants like the mushroom island, and sub-biome rules like the hills. Every list is written back whole with one `Op::Set`, so an empty
//! (absent-looking) list needs no special path and every change is one undo step. The functions that build the edits are pure (the tests run
//! them through the real `Editor` and the validator); the drawing only calls them.

use egui::{self, RichText, Ui};
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::{biome_name, Kind, BIOME_NAMES};
use crate::ui_pages::{control, Cx, Op};
use crate::vertical::{arr, collapsing_open, collapsing_open_resp, issues_under, next_band_id, new_band_biome, show_issues, unique_name};

/// The odds of a chance row (1 in N, decimals allowed).
const CHANCE: Kind = Kind::Dec { lo: 1.0, hi: 1_000_000.0, step: 0.5 };
const WEIGHT: Kind = Kind::Dec { lo: 0.0, hi: 100_000.0, step: 0.05 };

const CLIMATES: &[(&str, &str)] = &[("temperate", "Temperate regions"), ("cold", "Snowy regions"), ("any", "Both")];

// ---------------------------------------------------------------------------------------------------------------------------------
// reading the document

/// The custom biomes of the document as (id, title).
pub fn custom_biomes(cur: &Value) -> Vec<(i64, String)> {
    arr(cur, "band_biomes")
        .iter()
        .filter_map(|b| Some((b.get("id")?.as_i64()?, b.get("title").and_then(Value::as_str).or_else(|| b.get("name").and_then(Value::as_str))?.to_string())))
        .collect()
}

/// A biome id by name: a custom biome's title, else the vanilla name.
pub fn label(cur: &Value, id: i64) -> String {
    custom_biomes(cur).into_iter().find(|(i, _)| *i == id).map_or_else(|| biome_name(id), |(_, t)| t)
}

/// Every biome that can be named as a parent, neighbour or shore: the vanilla 23, then the custom ones.
pub(crate) fn all_biomes(cur: &Value) -> Vec<(i64, String)> {
    BIOME_NAMES.iter().enumerate().map(|(i, n)| (i as i64, (*n).to_string())).chain(custom_biomes(cur)).collect()
}

/// The biomes a column of the world can have, which is what a feature's biome list is compared with: the vanilla 23, and the custom biomes that
/// a layer row places (a placement, a rare variant and its shore, a sub-biome rule, a shore variant). A vertical or cave band biome is never
/// one, so a feature limited to it would never generate.
pub(crate) fn column_biomes(cur: &Value) -> Vec<(i64, String)> {
    let mut placed = std::collections::BTreeSet::new();
    for (list, keys) in [("layers.placements", &["biome"][..]), ("layers.rare_variants", &["biome", "shore"][..]), ("layers.sub_biomes", &["biome"][..]), ("layers.shore_variants", &["biome"][..])] {
        for e in arr(cur, list) {
            placed.extend(keys.iter().filter_map(|k| e.get(*k).and_then(Value::as_i64)));
        }
    }
    all_biomes(cur).into_iter().filter(|(id, _)| (*id as usize) < BIOME_NAMES.len() || placed.contains(id)).collect()
}

/// How many placement entries (rows, variants, sub-biome rules) name the custom biome `id`.
#[cfg(test)]
pub fn entries_using(cur: &Value, id: i64) -> usize {
    let n = |list: &str, key: &str| arr(cur, list).iter().filter(|e| e.get(key).and_then(Value::as_i64) == Some(id)).count();
    n("layers.placements", "biome") + n("layers.rare_variants", "biome") + n("layers.sub_biomes", "biome")
}

/// How many entries the document has in the three lists (the page badge).
pub fn changed_count(cur: &Value) -> usize {
    arr(cur, "layers.placements").len() + arr(cur, "layers.rare_variants").len() + arr(cur, "layers.sub_biomes").len()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

fn with_item(cur: &Value, path: &str, item: Value) -> Value {
    let mut v = arr(cur, path).to_vec();
    v.push(item);
    Value::Array(v)
}

/// A new surface biome: a plains-like biome with its terrain numbers set (height 0.1, variation 0.3) and the next free id, plus one weighted row
/// (temperate regions, weight 1) that places it. One undo step.
pub fn add_surface_biome(cur: &Value, reg: &[(String, i32)]) -> Option<(Op, String)> {
    let name = unique_name(cur, "surface_biome", reg);
    let id = next_band_id(cur, reg)?;
    let mut biome = new_band_biome(id, &name);
    biome["base_height"] = json!(0.1);
    biome["height_variation"] = json!(0.3);
    // (a surface biome is a column biome: it starts with the plains' decoration, not the band's bare one)
    biome["decorator"] = crate::vertical::plains_decorator(id);
    let row = json!({"biome": id, "climate": "temperate", "weight": 1});
    Some((Op::Many(vec![("band_biomes".into(), with_item(cur, "band_biomes", biome)), ("layers.placements".into(), with_item(cur, "layers.placements", row))], format!("surface-new:{id}")), name))
}

/// The biome a new placement entry is made for: the one open in the biome editor (`selected`); without one, the first biome that `placed` (the ids
/// the list already has) does not hold yet, else the first biome.
pub fn biome_for_new_entry(custom: &[(i64, String)], selected: Option<i64>, placed: &[i64]) -> Option<i64> {
    selected.filter(|s| custom.iter().any(|(i, _)| i == s)).or_else(|| custom.iter().map(|(i, _)| *i).find(|i| !placed.contains(i))).or_else(|| custom.first().map(|c| c.0))
}

/// A weighted row for the custom biome `id`.
pub fn add_placement(cur: &Value, id: i64) -> Op {
    Op::Set("layers.placements".into(), with_item(cur, "layers.placements", json!({"biome": id, "climate": "temperate", "weight": 1})))
}

/// A rare variant of `id` in open ocean, one in a hundred cells, like the mushroom island.
pub fn add_variant(cur: &Value, id: i64) -> Op {
    Op::Set("layers.rare_variants".into(), with_item(cur, "layers.rare_variants", json!({"biome": id, "odds": 100, "parents": [0], "min_size": 1})))
}

/// A sub-biome rule: plains become `id` one time in three (hills inside a plains region).
pub fn add_sub(cur: &Value, id: i64) -> Op {
    Op::Set("layers.sub_biomes".into(), with_item(cur, "layers.sub_biomes", json!({"parent": 1, "biome": id, "odds": 3})))
}

/// Entry `i` of the list removed.
pub fn remove_entry(cur: &Value, list: &str, i: usize) -> Op {
    let mut v = arr(cur, list).to_vec();
    if i < v.len() {
        v.remove(i);
    }
    Op::Set(list.to_string(), Value::Array(v))
}

/// An id list of an entry with `id` added or taken out.
pub fn toggle_id(cur: &Value, path: &str, id: i64) -> Op {
    let mut v: Vec<Value> = get(cur, path).and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(p) = v.iter().position(|x| x.as_i64() == Some(id)) {
        v.remove(p);
    } else {
        v.push(json!(id));
    }
    Op::Set(path.to_string(), Value::Array(v))
}

/// The optional shore biome of a variant: set, or taken away (the key then leaves the entry).
pub fn set_shore(cur: &Value, i: usize, shore: Option<i64>) -> Option<Op> {
    let mut e = arr(cur, "layers.rare_variants").get(i)?.clone();
    let o = e.as_object_mut()?;
    match shore {
        Some(s) => o.insert("shore".into(), json!(s)),
        None => o.remove("shore"),
    };
    Some(Op::Set(format!("layers.rare_variants[{i}]"), e))
}

/// The keys of a band biome that shape the land (a surface biome's; a band biome has none).
pub const SHAPE_KEYS: [&str; 8] = ["base_height", "height_variation", "shaping", "surface_rules", "layers", "graph", "stamps", "strata"];

/// Switches the terrain shape of band biome `idx` on (the plains' numbers) or off (the keys leave the biome: it is flat plains-like again).
pub fn set_shape(cur: &Value, idx: usize, on: bool) -> Option<Op> {
    let mut b = arr(cur, "band_biomes").get(idx)?.clone();
    let o = b.as_object_mut()?;
    if on {
        o.entry("base_height").or_insert(json!(0.1));
        o.entry("height_variation").or_insert(json!(0.3));
    } else {
        // (everything that shapes the land only works on a surface biome: the toolkit, the surface rules, the layers, the graph, the stamps and the
        // strata leave with the shape, so the sections that hide with it cannot go on shaping the land; Undo brings them back)
        for k in SHAPE_KEYS {
            o.remove(k);
        }
    }
    Some(Op::Set(format!("band_biomes[{idx}]"), b))
}

/// The patch size factor of biome `id` (`layers.biome_sizes`, WG-BS): 1 without an entry.
pub fn size_of(cur: &Value, id: i64) -> f64 {
    arr(cur, "layers.biome_sizes").iter().find(|e| e.get("biome").and_then(Value::as_i64) == Some(id)).and_then(|e| e.get("size")?.as_f64()).unwrap_or(1.0)
}

/// The edit that gives biome `id` the patch size factor `size`: the entry is added or changed, and left out again at 1 (the list stays empty
/// for a vanilla document, like its hash).
pub fn set_size(cur: &Value, id: i64, size: f64) -> Op {
    let size = (size * 10_000.0).round() / 10_000.0;
    let mut list: Vec<Value> = arr(cur, "layers.biome_sizes").iter().filter(|e| e.get("biome").and_then(Value::as_i64) != Some(id)).cloned().collect();
    if (size - 1.0).abs() > 1e-9 {
        list.push(json!({"biome": id, "size": size, "share_draw": true}));
        list.sort_by_key(|e| e.get("biome").and_then(Value::as_i64).unwrap_or(0));
    }
    Op::Set("layers.biome_sizes".into(), Value::Array(list))
}

/// The size factor `v` as the validator accepts it (`BIOME_SIZE_MIN..=BIOME_SIZE_MAX`): a box dragged or typed past the range stops there.
pub fn clamp_size(v: f64) -> f64 {
    v.clamp(mc_worldgen_config::BIOME_SIZE_MIN, mc_worldgen_config::BIOME_SIZE_MAX)
}

/// The weight of biome `id` in the temperate pick: its row of the vanilla table plus its weighted placements that reach the temperate regions.
fn temperate_weight(cur: &Value, id: i64) -> f64 {
    let table: f64 = arr(cur, "layers.biome_table").iter().filter(|e| e.get(0).and_then(Value::as_i64) == Some(id)).filter_map(|e| e.get(1)?.as_f64()).filter(|w| *w > 0.0).sum();
    let placed: f64 = arr(cur, "layers.placements").iter().filter(|e| e.get("biome").and_then(Value::as_i64) == Some(id) && in_temperate(e)).filter_map(|e| e.get("weight")?.as_f64()).filter(|w| *w > 0.0).sum();
    table + placed
}

/// Whether a placement row reaches the temperate regions (`temperate` or `any`; no climate = temperate).
fn in_temperate(e: &Value) -> bool {
    matches!(e.get("climate").and_then(Value::as_str).unwrap_or("temperate"), "temperate" | "any")
}

/// The sum of the temperate pick's weights: the vanilla table and every placement row that reaches the temperate regions. A biome's share of the
/// temperate land is its weight over this (the Biomes page's % column and the placement rows show it).
pub fn temperate_total(cur: &Value) -> f64 {
    let table: f64 = arr(cur, "layers.biome_table").iter().filter_map(|e| e.get(1)?.as_f64()).filter(|w| *w > 0.0).sum();
    let placed: f64 = arr(cur, "layers.placements").iter().filter(|e| in_temperate(e)).filter_map(|e| e.get("weight")?.as_f64()).filter(|w| *w > 0.0).sum();
    table + placed
}

/// `weight` as a share of the temperate pick, as the rows show it (`16.7 %`).
pub fn share_text(cur: &Value, weight: f64) -> String {
    let total = temperate_total(cur);
    let share = if total > 0.0 { weight.max(0.0) * 100.0 / total } else { 0.0 };
    format!("{share:.1} %")
}

/// Why a Size would change nothing for biome `id` (the size layer works on the temperate pick only: a shrink needs a temperate share, a patch never
/// grows into the snowy regions' ice plains or the ocean, and the sub-biome rules run after the size layer); `None` when it does.
pub fn size_no_effect(cur: &Value, id: i64) -> Option<&'static str> {
    if temperate_weight(cur, id) > 0.0 {
        return None;
    }
    let rows: Vec<&Value> = arr(cur, "layers.placements").iter().filter(|e| e.get("biome").and_then(Value::as_i64) == Some(id)).collect();
    Some(if !rows.is_empty() && !rows.iter().any(|e| in_temperate(e)) {
        "No effect: placed in snowy regions only"
    } else if !rows.is_empty() {
        "No effect: the weight is 0"
    } else if arr(cur, "layers.rare_variants").iter().any(|e| e.get("biome").and_then(Value::as_i64) == Some(id)) {
        "No effect: rare variants are placed by odds"
    } else if arr(cur, "layers.sub_biomes").iter().any(|e| e.get("biome").and_then(Value::as_i64) == Some(id)) {
        "No effect: sub-biomes run after the size step"
    } else {
        "No effect: no weight in the temperate pick"
    })
}

/// The size control of one biome (a row of the biome pick, a placement row): patches `size` times as wide as the stack makes them. The box stops
/// at the validator's range, shows the problems of its own entry under it, and is disabled with the reason where a Size has no effect.
pub fn size_control(ui: &mut Ui, cx: &Cx, id: i64, ops: &mut Vec<Op>) {
    let now = size_of(cx.cur, id);
    let at = arr(cx.cur, "layers.biome_sizes").iter().position(|e| e.get("biome").and_then(Value::as_i64) == Some(id));
    let own = at.map(|i| issues_under(cx, &format!("layers.biome_sizes[{i}]"))).unwrap_or_default();
    let reason = size_no_effect(cx.cur, id);
    ui.vertical(|ui| {
        let tip = match reason {
            Some(r) => format!("{r}\n\n{SIZE_TIP}"),
            None => SIZE_TIP.to_string(),
        };
        ui.add_enabled_ui(!cx.read_only && reason.is_none(), |ui| {
            if let Some(v) = control(ui, &format!("biome-size-{id}"), SIZE, &json!(now), !own.is_empty()).and_then(|v| v.as_f64()) {
                ops.push(set_size(cx.cur, id, clamp_size(v)));
            }
        })
        .response
        .on_hover_text(&tip)
        .on_disabled_hover_text(&tip);
        if let Some(r) = reason {
            ui.label(RichText::new(r).small().weak()).on_hover_text(&tip);
        }
        show_issues(ui, &own);
    });
}

/// The flag ("Go to placement") that scrolls the Weighted pick section into view on the next frame it is drawn.
const SCROLL_TO_WEIGHTS: &str = "scroll-to-surface-weights";

/// The indices of the weighted-pick rows (`layers.placements`) of biome `id`.
fn placement_rows(cur: &Value, id: i64) -> Vec<usize> {
    arr(cur, "layers.placements").iter().enumerate().filter(|(_, e)| e.get("biome").and_then(Value::as_i64) == Some(id)).map(|(i, _)| i).collect()
}

/// The other ways biome `id` is placed (rare variant rules, sub-biome rules), one line each, for the biome editor's Placed by row.
pub fn other_placement_lines(cur: &Value, id: i64) -> Vec<String> {
    let mut out = Vec::new();
    for e in arr(cur, "layers.rare_variants").iter().filter(|e| e.get("biome").and_then(Value::as_i64) == Some(id)) {
        out.push(format!("Rare variant: 1 cell in {} of its parent biomes", e.get("odds").and_then(Value::as_f64).unwrap_or(0.0)));
    }
    for e in arr(cur, "layers.sub_biomes").iter().filter(|e| e.get("biome").and_then(Value::as_i64) == Some(id)) {
        let parent = e.get("parent").and_then(Value::as_i64).unwrap_or(-1);
        out.push(format!("Sub-biome of {}: 1 eligible cell in {}", label(cur, parent), e.get("odds").and_then(Value::as_f64).unwrap_or(0.0)));
    }
    out
}

/// The "Placed by" row of the biome editor (a surface biome): its weight and Size, where the land layers pick it, and a link to the placement rows.
/// Written in the editor's two-column grid.
pub fn placed_by_row(ui: &mut Ui, cx: &Cx, id: i64, ops: &mut Vec<Op>) {
    ui.label("Placed by").on_hover_text("How the land layers put this biome in the world: a row of the weighted pick (with its weight and Size, edited here too), a rare variant rule or a sub-biome rule. The rows themselves are on the Surface biomes page, Placement.");
    ui.vertical(|ui| {
        let rows = placement_rows(cx.cur, id);
        match rows.first() {
            Some(&i) => {
                let e = &arr(cx.cur, "layers.placements")[i];
                let climate = CLIMATES.iter().find(|c| c.0 == e.get("climate").and_then(Value::as_str).unwrap_or("temperate")).map_or("Temperate regions", |c| c.1);
                ui.weak(format!("Weighted pick: {climate}"));
                ui.horizontal(|ui| {
                    ui.label("Weight").on_hover_text(WEIGHT_TIP);
                    num(ui, cx, &format!("layers.placements[{i}].weight"), WEIGHT, WEIGHT_TIP, ops);
                    if in_temperate(e) {
                        ui.weak(format!("= {} of temperate land", share_text(cx.cur, e.get("weight").and_then(Value::as_f64).unwrap_or(0.0))));
                    }
                });
            }
            None => {
                ui.weak("Not in the weighted pick");
            }
        }
        ui.horizontal(|ui| {
            size_label(ui);
            size_control(ui, cx, id, ops);
        });
        if rows.len() > 1 {
            ui.weak(format!("{} more weighted rows of this biome (Placement)", rows.len() - 1));
        }
        for line in other_placement_lines(cx.cur, id) {
            ui.weak(line);
        }
        if ui.link("Go to placement").on_hover_text("The Surface biomes page, Placement: all the rows that place biomes").clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(SCROLL_TO_WEIGHTS), true));
            ops.push(Op::Focus("goto:surface".into()));
        }
    });
    ui.end_row();
}

/// The "Size" label of a row; hovering it shows the tip (the number box's own hover does not reach the tip through the drag box).
pub fn size_label(ui: &mut Ui) -> egui::Response {
    ui.label("Size").on_hover_text(SIZE_TIP)
}

/// The range of a size factor (`mc_worldgen_config::BIOME_SIZE_MIN` .. `BIOME_SIZE_MAX`).
const SIZE: Kind = Kind::Dec { lo: mc_worldgen_config::BIOME_SIZE_MIN, hi: mc_worldgen_config::BIOME_SIZE_MAX, step: 0.05 };
const SIZE_TIP: &str = "How wide this biome's patches are compared with the default, whatever the global biome size: 2 = twice as wide, 0.5 = half as wide (0.25 to 4). The biome keeps its share of the land, so a bigger Size means fewer, wider patches. The patches are placed afresh: the one on screen may vanish and larger ones appear elsewhere, so zoom the Seed map out or compare in its Rarity simulator rather than watching one patch. Below 1 the patches are cut into small pieces and the biome may cover somewhat less (raise its weight to make up for it). No effect in snowy regions, on islands in the ocean or on sub-biomes. 1 = default. Rare but large: a low weight and a high Size.";
/// The weight of a placement row.
const WEIGHT_TIP: &str = "Weight against the vanilla rows (1 each; their shares are on the Biomes page). 0 = never picked. Rare but large: a low weight (fewer, rarer patches) and a high Size (each patch Size times as wide, so 4 = 16 times the area).";

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

pub(crate) fn biome_combo(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, now: i64, options: &[(i64, String)], allow_none: bool) -> Option<Option<i64>> {
    let mut out = None;
    let shown = options.iter().find(|(i, _)| *i == now).map_or_else(|| if allow_none && now < 0 { "none".to_string() } else { biome_name(now) }, |(_, n)| n.clone());
    egui::ComboBox::from_id_salt(salt).width(150.0).selected_text(shown).show_ui(ui, |ui| {
        if allow_none && ui.selectable_label(now < 0, "none (the vanilla beach)").clicked() {
            out = Some(None);
        }
        for (i, n) in options {
            if ui.selectable_label(*i == now, n).clicked() && *i != now {
                out = Some(Some(*i));
            }
        }
    });
    out
}

/// A multi-select of biomes over a plain list of ids (not a path of the document): the Studio's region and shore variant rows.
pub(crate) fn id_list_of(ui: &mut Ui, options: &[(i64, String)], salt: impl std::hash::Hash + std::fmt::Debug, ids: &mut Vec<i32>) {
    let name = |i: i64| options.iter().find(|o| o.0 == i).map_or_else(|| biome_name(i), |o| o.1.clone());
    let shown = if ids.is_empty() { "none".to_string() } else { ids.iter().map(|&i| name(i as i64)).collect::<Vec<_>>().join(", ") };
    let shown = if shown.len() > 28 { format!("{}...", shown.chars().take(26).collect::<String>()) } else { shown };
    egui::ComboBox::from_id_salt(salt).width(190.0).selected_text(shown).show_ui(ui, |ui| {
        for (i, n) in options {
            let mut on = ids.contains(&(*i as i32));
            if ui.checkbox(&mut on, n).changed() {
                if on {
                    ids.push(*i as i32);
                } else {
                    ids.retain(|x| *x != *i as i32);
                }
            }
        }
    });
}

/// A multi-select of biomes as a drop-down of check boxes; the closed box lists the picks.
fn id_list(ui: &mut Ui, cx: &Cx, salt: impl std::hash::Hash + std::fmt::Debug, path: &str, ops: &mut Vec<Op>) {
    let ids: Vec<i64> = get(cx.cur, path).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let shown = if ids.is_empty() { "none".to_string() } else { ids.iter().map(|&i| label(cx.cur, i)).collect::<Vec<_>>().join(", ") };
    let shown = if shown.len() > 28 { format!("{}...", shown.chars().take(26).collect::<String>()) } else { shown };
    egui::ComboBox::from_id_salt(salt).width(190.0).selected_text(shown).show_ui(ui, |ui| {
        for (i, n) in all_biomes(cx.cur) {
            let mut on = ids.contains(&i);
            if ui.checkbox(&mut on, n).changed() {
                ops.push(toggle_id(cx.cur, path, i));
            }
        }
    });
}

fn num(ui: &mut Ui, cx: &Cx, path: &str, kind: Kind, tip: &str, ops: &mut Vec<Op>) {
    let Some(cur) = get(cx.cur, path) else { return };
    let bad = cx.issues.iter().any(|p| p.path == path);
    ui.add_enabled_ui(!cx.read_only, |ui| {
        if let Some(v) = control(ui, path, kind, cur, bad) {
            ops.push(Op::Set(path.to_string(), v));
        }
    })
    .response
    .on_hover_text(crate::schema::loose_tip("", tip, kind, None));
}

/// The three placement lists.
pub fn placements(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    let custom = custom_biomes(cx.cur);
    // (the biome the editor has open is the one a new row, variant or rule is made for)
    let selected = crate::vertical::selected_biome_id(ui.ctx(), cx.cur);
    let weights = collapsing_open_resp(ui, "Weighted pick (next to the vanilla biomes)", "sec-surface-weights", |ui| {
        ui.weak("One more row of the biome pick, with a weight against the vanilla rows (see their weights and shares on the Biomes page). Temperate regions are all land the island layers make; snowy regions keep a taiga pick and the biomes placed there, everything else becomes ice plains.");
        let list = arr(cx.cur, "layers.placements");
        egui::Grid::new("surface-weights").num_columns(6).spacing([10.0, 6.0]).show(ui, |ui| {
            for (i, e) in list.iter().enumerate() {
                let p = format!("layers.placements[{i}]");
                let id = e.get("biome").and_then(Value::as_i64).unwrap_or(-1);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(Some(n)) = biome_combo(ui, ("sw-biome", i), id, &custom, false) {
                        ops.push(Op::Set(format!("{p}.biome"), json!(n)));
                    }
                });
                let now = e.get("climate").and_then(Value::as_str).unwrap_or("temperate");
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(v) = control(ui, &format!("sw-climate-{i}"), Kind::Choice(CLIMATES), &json!(now), false) {
                        ops.push(Op::Set(format!("{p}.climate"), v));
                    }
                });
                ui.horizontal(|ui| {
                    num(ui, cx, &format!("{p}.weight"), WEIGHT, WEIGHT_TIP, ops);
                    // (the share of the temperate land the row's weight gives; a snowy-only row is not in that pick)
                    if in_temperate(e) {
                        ui.weak(share_text(cx.cur, e.get("weight").and_then(Value::as_f64).unwrap_or(0.0)));
                    }
                });
                size_label(ui);
                size_control(ui, cx, id, ops);
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                    ops.push(remove_entry(cx.cur, "layers.placements", i));
                }
                ui.end_row();
                show_issues(ui, &issues_under(cx, &p));
            }
        });
        if ui.add_enabled(!cx.read_only && !custom.is_empty(), egui::Button::new("Add a row")).on_hover_text("Needs a custom biome").clicked() {
            let placed: Vec<i64> = list.iter().filter_map(|e| e.get("biome").and_then(Value::as_i64)).collect();
            if let Some(id) = biome_for_new_entry(&custom, selected, &placed) {
                ops.push(add_placement(cx.cur, id));
            }
        }
    });
    // ("Go to placement" of the biome editor's Placed by row: the section comes into view once the page is open)
    if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new(SCROLL_TO_WEIGHTS))).unwrap_or(false) {
        weights.header_response.scroll_to_me(Some(egui::Align::TOP));
    }
    collapsing_open(ui, "Rare variants (like the mushroom island)", "sec-surface-variants", |ui| {
        ui.weak("In each 256-block cell of a parent biome, one in 'odds' becomes the variant, if the square of cells round it (needs room) is parent or an allowed neighbour. Ocean as the parent makes islands in open sea.");
        let list = arr(cx.cur, "layers.rare_variants");
        for (i, e) in list.iter().enumerate() {
            let p = format!("layers.rare_variants[{i}]");
            ui.group(|ui| {
                egui::Grid::new(("variant", i)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("Variant");
                    ui.horizontal(|ui| {
                        let id = e.get("biome").and_then(Value::as_i64).unwrap_or(-1);
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            if let Some(Some(n)) = biome_combo(ui, ("sv-biome", i), id, &custom, false) {
                                ops.push(Op::Set(format!("{p}.biome"), json!(n)));
                            }
                        });
                        if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                            ops.push(remove_entry(cx.cur, "layers.rare_variants", i));
                        }
                    });
                    ui.end_row();
                    ui.label("Odds (1 in)");
                    num(ui, cx, &format!("{p}.odds"), CHANCE, "One cell in this many becomes the variant (the mushroom island: 100). Decimals are allowed.", ops);
                    ui.end_row();
                    ui.label("Parent biomes");
                    id_list(ui, cx, ("sv-parents", i), &format!("{p}.parents"), ops);
                    ui.end_row();
                    ui.label("Also allowed round it");
                    id_list(ui, cx, ("sv-neigh", i), &format!("{p}.neighbours"), ops);
                    ui.end_row();
                    ui.label("Needs room (cells round it)");
                    num(ui, cx, &format!("{p}.min_size"), Kind::Int { lo: 0, hi: 4 }, "0 = no constraint; 1 = the 3x3 cells round the pick (768 blocks) must be parent or an allowed neighbour; 2 = 5x5 ... A higher number makes the variant rarer, not bigger.", ops);
                    ui.end_row();
                    ui.label("Shore");
                    let shore = e.get("shore").and_then(Value::as_i64).unwrap_or(-1);
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        if let Some(pick) = biome_combo(ui, ("sv-shore", i), shore, &all_biomes(cx.cur), true) {
                            ops.extend(set_shore(cx.cur, i, pick));
                        }
                    });
                    ui.end_row();
                });
                show_issues(ui, &issues_under(cx, &p));
            });
        }
        if ui.add_enabled(!cx.read_only && !custom.is_empty(), egui::Button::new("Add a rare variant")).on_hover_text("Needs a custom biome").clicked() {
            if let Some(id) = biome_for_new_entry(&custom, selected, &[]) {
                ops.push(add_variant(cx.cur, id));
            }
        }
    });
    collapsing_open(ui, "Sub-biomes (like the hills)", "sec-surface-subs", |ui| {
        ui.weak("A cell of the parent biome whose four neighbours are the parent too becomes the sub-biome, one time in 'odds' (64-block cells; the vanilla hills run first).");
        let list = arr(cx.cur, "layers.sub_biomes");
        egui::Grid::new("surface-subs").num_columns(5).spacing([10.0, 6.0]).show(ui, |ui| {
            for (i, e) in list.iter().enumerate() {
                let p = format!("layers.sub_biomes[{i}]");
                let parent = e.get("parent").and_then(Value::as_i64).unwrap_or(-1);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(Some(n)) = biome_combo(ui, ("ss-parent", i), parent, &all_biomes(cx.cur), false) {
                        ops.push(Op::Set(format!("{p}.parent"), json!(n)));
                    }
                });
                ui.label("becomes");
                let id = e.get("biome").and_then(Value::as_i64).unwrap_or(-1);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(Some(n)) = biome_combo(ui, ("ss-biome", i), id, &custom, false) {
                        ops.push(Op::Set(format!("{p}.biome"), json!(n)));
                    }
                });
                num(ui, cx, &format!("{p}.odds"), CHANCE, "One eligible cell in this many becomes the sub-biome (the vanilla hills: 3).", ops);
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                    ops.push(remove_entry(cx.cur, "layers.sub_biomes", i));
                }
                ui.end_row();
                show_issues(ui, &issues_under(cx, &p));
            }
        });
        if ui.add_enabled(!cx.read_only && !custom.is_empty(), egui::Button::new("Add a sub-biome rule")).on_hover_text("Needs a custom biome").clicked() {
            if let Some(id) = biome_for_new_entry(&custom, selected, &[]) {
                ops.push(add_sub(cx.cur, id));
            }
        }
    });
}

/// The "New surface biome" button above the biome editor.
pub fn new_biome_button(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!cx.read_only, egui::Button::new(RichText::new("New surface biome").strong()))
            .on_hover_text("A plains-like biome with the next free id from 40 up, its own terrain shape, and one weighted row that places it in the temperate regions")
            .clicked()
        {
            if let Some((op, name)) = add_surface_biome(cx.cur, cx.reg_names) {
                ops.push(op);
                // the editor just below selects it (now, and again when the edit has landed), opens, scrolls to it and focuses its name
                ui.data_mut(|d| d.insert_temp(egui::Id::new("band-biome-sel"), arr(cx.cur, "band_biomes").len()));
                crate::vertical::focus_new_biome(ui.ctx(), &name);
            }
        }
        ui.weak("A new biome opens in the Biome editor below, on its name; the placement rows are under it.");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;

    fn editor() -> Editor {
        Editor::new(WorldgenConfig::vanilla())
    }

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Op, now: f64) {
        match op(e.doc()) {
            Op::Set(p, v) => {
                e.set(&p, v, now).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, now).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    #[test]
    fn a_new_surface_biome_is_valid_placed_and_shaped() {
        let mut e = editor();
        let (op, name) = add_surface_biome(e.doc(), &[]).unwrap();
        assert_eq!(name, "surface_biome");
        apply(&mut e, |_| op, 0.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let c = &e.cfg().gen;
        assert_eq!((c.band_biomes[0].id, c.band_biomes[0].base_height, c.band_biomes[0].height_variation), (40, Some(0.1), Some(0.3)));
        assert_eq!(c.layers.placements.len(), 1);
        assert_eq!(c.layers.placements[0].biome, 40);
        assert_eq!(c.layers.placements[0].weight, 1.0);
        // the next one takes the next id (and the world's registry is respected)
        let (op, name) = add_surface_biome(e.doc(), &[("other".to_string(), 41)]).unwrap();
        assert_eq!(name, "surface_biome_2");
        apply(&mut e, |_| op, 5.0);
        assert_eq!(e.cfg().gen.band_biomes[1].id, 42);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // one undo step each
        assert!(e.undo() && e.cfg().gen.band_biomes.len() == 1 && e.cfg().gen.layers.placements.len() == 1);
    }

    #[test]
    fn a_biome_size_is_set_changed_and_cleared_through_the_list() {
        let mut e = editor();
        assert_eq!(size_of(e.doc(), 2), 1.0);
        apply(&mut e, |d| set_size(d, 4, 0.5), 0.0);
        apply(&mut e, |d| set_size(d, 2, 1.37), 10.0);
        let l = &e.cfg().gen.layers;
        assert_eq!(l.biome_sizes.iter().map(|s| (s.biome, s.size)).collect::<Vec<_>>(), [(2, 1.37), (4, 0.5)]);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // back to 1 takes the entry out: a vanilla document again
        apply(&mut e, |d| set_size(d, 4, 1.0), 20.0);
        apply(&mut e, |d| set_size(d, 2, 1.0), 30.0);
        assert!(e.cfg().gen.layers.biome_sizes.is_empty());
        assert_eq!(e.cfg().content_hash(), WorldgenConfig::vanilla().content_hash());
        // out of range is a problem at the entry
        apply(&mut e, |d| set_size(d, 2, 9.0), 40.0);
        assert!(e.issues().iter().any(|i| i.path == "layers.biome_sizes[0].size"));
    }

    /// wg-size-fix: an edit of a biome's Size reaches every preview at once: the content hash (the maps' feed token), the 3D view's keys and the
    /// map engine's inputs change, and the map then makes other biome ids.
    #[test]
    fn a_size_edit_remakes_the_map_and_the_3d_view() {
        use crate::gen3d::{Change3d, Keys};
        use crate::map::{Change, MapEngine};
        let mut e = editor();
        // a rare biome: desert at weight 0.2
        let table: Vec<Value> = e.doc()["layers"]["biome_table"].as_array().unwrap().iter().map(|r| if r[0] == json!(2) { json!([2, 0.2]) } else { r.clone() }).collect();
        apply(&mut e, |_| Op::Set("layers.biome_table".into(), Value::Array(table)), 0.0);
        let (hash0, cfg0) = (e.hash().to_string(), e.cfg().gen.clone());
        let keys0 = Keys::of(7, &cfg0);
        let mut engine = MapEngine::new(1);
        assert_eq!(engine.set_inputs(7, &cfg0), Change::All);
        assert_eq!(engine.set_inputs(7, &cfg0), Change::None);
        apply(&mut e, |d| set_size(d, 2, 4.0), 10.0);
        assert_ne!(e.hash(), hash0, "the content hash follows the size");
        assert_eq!(Keys::of(7, &e.cfg().gen).change_from(&keys0), Change3d::Everything);
        assert_eq!(engine.set_inputs(7, &e.cfg().gen), Change::All);
        // the generator makes other biomes with the size
        let ids = |g: &mc_worldgen_config::GenConfig| mc_core::biome_source::BiomeSource::with_gen_config(7, g).get_biomes(-1024, -1024, 2048, 2048);
        assert_ne!(ids(&cfg0), ids(&e.cfg().gen));
        // every other edit of the layer lists does the same
        for (path, value) in [
            ("layers.placements", json!([])),
            ("layers.rare_variants", json!([])),
            ("layers.sub_biomes", json!([])),
            ("layers.regions", json!([])),
            ("layers.biome_sizes", json!([{"biome": 2, "size": 3.0}, {"biome": 4, "size": 0.5}])),
            ("layers.biome_sizes", json!([])),
            ("layers.zoom_count", json!(5)),
        ] {
            let before = (e.hash().to_string(), Keys::of(7, &e.cfg().gen));
            apply(&mut e, |_| Op::Set(path.into(), value.clone()), 20.0);
            if e.hash() != before.0 {
                assert_eq!(Keys::of(7, &e.cfg().gen).change_from(&before.1), Change3d::Everything, "{path}");
                assert_eq!(engine.set_inputs(7, &e.cfg().gen), Change::All, "{path}");
            }
        }
    }

    #[test]
    fn the_three_lists_are_added_edited_and_removed() {
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        apply(&mut e, |d| add_variant(d, 40), 10.0);
        apply(&mut e, |d| add_sub(d, 40), 20.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(changed_count(e.doc()), 3);
        assert_eq!(entries_using(e.doc(), 40), 3);
        // edit a number, a climate, the parents and the shore through their paths
        e.set("layers.placements[0].weight", json!(2.5), 30.0).unwrap();
        e.set("layers.placements[0].climate", json!("any"), 40.0).unwrap();
        apply(&mut e, |d| toggle_id(d, "layers.rare_variants[0].parents", 3), 50.0);
        apply(&mut e, |d| set_shore(d, 0, Some(16)).unwrap(), 60.0);
        e.set("layers.sub_biomes[0].parent", json!(4), 70.0).unwrap();
        let l = &e.cfg().gen.layers;
        assert_eq!((l.placements[0].weight, l.placements[0].climate), (2.5, mc_worldgen_config::Climate::Any));
        assert_eq!((l.rare_variants[0].parents.clone(), l.rare_variants[0].shore), (vec![0, 3], Some(16)));
        assert_eq!(l.sub_biomes[0].parent, 4);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // taking the shore away removes the key; toggling a parent twice is a no-op
        apply(&mut e, |d| set_shore(d, 0, None).unwrap(), 80.0);
        assert_eq!(e.cfg().gen.layers.rare_variants[0].shore, None);
        apply(&mut e, |d| toggle_id(d, "layers.rare_variants[0].parents", 3), 90.0);
        assert_eq!(e.cfg().gen.layers.rare_variants[0].parents, [0]);
        // a problem is reported at the entry
        e.set("layers.rare_variants[0].odds", json!(0.2), 100.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "layers.rare_variants[0].odds"));
        // removing an entry
        apply(&mut e, |d| remove_entry(d, "layers.sub_biomes", 0), 110.0);
        assert!(e.cfg().gen.layers.sub_biomes.is_empty());
    }

    #[test]
    fn the_terrain_shape_switches_on_and_off() {
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        apply(&mut e, |d| set_shape(d, 0, false).unwrap(), 5.0);
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, None);
        assert!(!e.doc()["band_biomes"][0].as_object().unwrap().contains_key("base_height"));
        apply(&mut e, |d| set_shape(d, 0, true).unwrap(), 10.0);
        e.set("band_biomes[0].base_height", json!(1.5), 15.0).unwrap();
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, Some(1.5));
        // switching on again keeps the numbers that are there
        apply(&mut e, |d| set_shape(d, 0, true).unwrap(), 20.0);
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, Some(1.5));
    }

    /// The page draws, with nothing, with every kind of entry, and with broken ones, and draws changes nothing by itself.
    #[test]
    fn the_page_draws_empty_filled_and_broken() {
        let ctx = egui::Context::default();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        apply(&mut e, |d| add_variant(d, 40), 10.0);
        apply(&mut e, |d| add_sub(d, 40), 20.0);
        let filled = e.doc().clone();
        let mut broken = e.cfg().clone();
        broken.gen.layers.rare_variants[0].odds = 0.0;
        broken.gen.layers.placements[0].biome = 99;
        broken.gen.band_biomes[0].base_height = Some(-9.0);
        let broken_issues = broken.validate();
        assert!(broken_issues.len() >= 3, "{broken_issues:?}");
        let broken_doc = crate::model::gen_value(&broken.gen);
        let docs = [(vanilla.clone(), Vec::new(), false), (filled, Vec::new(), false), (broken_doc, broken_issues, false), (vanilla.clone(), Vec::new(), true)];
        for (n, (doc, issues, read_only)) in docs.iter().enumerate() {
            let cx = Cx { cur: doc, vanilla: &vanilla, issues, read_only: *read_only, focus_ore: None, reg_names: &[] };
            for _ in 0..2 {
                let mut ops = Vec::new();
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    crate::ui_pages::show_page(ui, crate::schema::Page::Surface, &cx, &mut ops);
                });
                out.textures_delta.clear();
                assert!(ops.is_empty(), "{n}: {ops:?}");
            }
        }
        // the page badge and the go-to of its problems
        let issues = mc_worldgen_config::validate(&mc_worldgen_config::GenConfig::default());
        let cx = Cx { cur: &vanilla, vanilla: &vanilla, issues: &issues, read_only: false, focus_ore: None, reg_names: &[] };
        assert_eq!(crate::ui_pages::page_stats(crate::schema::Page::Surface, &cx), (0, 0));
        assert_eq!(crate::ui_pages::page_of_issue("layers.rare_variants[0].odds"), Some(crate::schema::Page::Surface));
        assert_eq!(crate::ui_pages::page_of_issue("layers.sub_biomes"), Some(crate::schema::Page::Surface));
        assert_eq!(crate::ui_pages::page_of_issue("layers.hills_chance"), Some(crate::schema::Page::Biomes));
    }

    #[test]
    fn removing_a_biome_takes_its_entries_along() {
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        apply(&mut e, |d| add_variant(d, 40), 10.0);
        apply(&mut e, |d| add_sub(d, 40), 20.0);
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 30.0);
        // 41 is a sub-biome parent of nothing; 40's three entries go with it
        apply(&mut e, |d| crate::vertical::remove_biome(d, 0).unwrap(), 40.0);
        let c = &e.cfg().gen;
        assert_eq!(c.band_biomes.len(), 1);
        assert_eq!(c.layers.placements.iter().map(|p| p.biome).collect::<Vec<_>>(), [41]);
        assert!(c.layers.rare_variants.is_empty() && c.layers.sub_biomes.is_empty());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
    }

    #[test]
    fn switching_the_shape_off_removes_everything_that_shapes_the_land() {
        let doc = json!({"band_biomes": [{
            "name": "x", "id": 40, "title": "X", "base_height": 0.5, "height_variation": 0.9,
            "shaping": {}, "surface_rules": [], "layers": [{"kind": "noise"}], "graph": {}, "stamps": [{}], "strata": [{}], "decoration": {"trees": []}
        }]});
        let Some(Op::Set(path, off)) = set_shape(&doc, 0, false) else { panic!("an Op::Set") };
        assert_eq!(path, "band_biomes[0]");
        for k in SHAPE_KEYS {
            assert!(off.get(k).is_none(), "{k} stays");
        }
        // what is not shape stays
        assert!(off.get("decoration").is_some() && off.get("title").is_some());
        // on again gives the plains numbers back, and nothing else
        let doc2 = json!({"band_biomes": [off]});
        let Some(Op::Set(_, on)) = set_shape(&doc2, 0, true) else { panic!("an Op::Set") };
        assert_eq!((on["base_height"].as_f64(), on["height_variation"].as_f64()), (Some(0.1), Some(0.3)));
        assert!(on.get("layers").is_none() && on.get("stamps").is_none());
    }

    #[test]
    fn a_new_entry_is_made_for_the_biome_open_in_the_editor() {
        let custom = vec![(40, "a".to_string()), (41, "b".to_string()), (42, "c".to_string())];
        // the open biome, whatever is placed already
        assert_eq!(biome_for_new_entry(&custom, Some(42), &[40, 41, 42]), Some(42));
        assert_eq!(biome_for_new_entry(&custom, Some(41), &[]), Some(41));
        // no open biome (or one that is gone): the first one the list does not hold, else the first
        assert_eq!(biome_for_new_entry(&custom, None, &[40]), Some(41));
        assert_eq!(biome_for_new_entry(&custom, Some(99), &[40, 41]), Some(42));
        assert_eq!(biome_for_new_entry(&custom, None, &[40, 41, 42]), Some(40));
        assert_eq!(biome_for_new_entry(&[], Some(40), &[]), None);
    }

    /// Studio UX audit 2: the size box stops at the validator's range, and a draft that is out of it pauses the previews with a banner that names the
    /// entry and sends the user to the Surface page when the biome is the user's own.
    #[test]
    fn a_size_box_stops_at_the_range_and_a_bad_size_pauses_the_previews_with_a_banner() {
        assert_eq!(clamp_size(9.0), 4.0);
        assert_eq!(clamp_size(0.0), 0.25);
        assert_eq!(clamp_size(-3.0), 0.25);
        assert_eq!(clamp_size(1.5), 1.5);
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        let id = e.cfg().gen.band_biomes[0].id as i64;
        apply(&mut e, |d| set_size(d, id, clamp_size(9.0)), 10.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(crate::ui_pages::paused_banner(e.doc(), e.issues()).is_none(), "a valid draft shows no banner");
        // an unclamped edit (an imported pack) is a problem at the entry: the banner names it and its page
        apply(&mut e, |d| set_size(d, id, 9.0), 20.0);
        let (text, page) = crate::ui_pages::paused_banner(e.doc(), e.issues()).expect("a banner");
        assert!(text.starts_with("layers.biome_sizes[0].size"), "{text}");
        assert_eq!(page, Some(crate::schema::Page::Surface));
        // a vanilla biome's size lives on the Biomes page
        apply(&mut e, |d| set_size(d, id, 1.0), 30.0);
        apply(&mut e, |d| set_size(d, 2, 9.0), 40.0);
        let (_, page) = crate::ui_pages::paused_banner(e.doc(), e.issues()).expect("a banner");
        assert_eq!(page, Some(crate::schema::Page::Biomes));
    }

    /// Studio UX audit 5: where the size layer reaches nothing the Size row is disabled with a reason.
    #[test]
    fn size_has_no_effect_in_snowy_regions_as_a_sub_biome_or_an_island() {
        let mut e = editor();
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        let id = e.cfg().gen.band_biomes[0].id as i64;
        let mut cur = e.doc().clone();
        assert!(size_no_effect(&cur, 1).is_none(), "a vanilla table row");
        assert!(size_no_effect(&cur, id).is_none(), "the temperate placement of a new biome");
        crate::model::set(&mut cur, "layers.placements[0].climate", json!("cold")).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("snowy"));
        crate::model::set(&mut cur, "layers.placements[0].climate", json!("any")).unwrap();
        assert!(size_no_effect(&cur, id).is_none());
        crate::model::set(&mut cur, "layers.placements[0].climate", json!("temperate")).unwrap();
        crate::model::set(&mut cur, "layers.placements[0].weight", json!(0)).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("weight is 0"));
        // a biome only a rare variant rule or a sub-biome rule places
        crate::model::set(&mut cur, "layers.placements", json!([])).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("no weight"));
        let Op::Set(p, v) = add_variant(&cur, id) else { panic!("a Set") };
        crate::model::set(&mut cur, &p, v).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("rare variant"));
        let Op::Set(p, v) = add_sub(&cur, id) else { panic!("a Set") };
        crate::model::set(&mut cur, &p, v).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("rare variant"), "the variant row is named first");
        crate::model::set(&mut cur, "layers.rare_variants", json!([])).unwrap();
        assert!(size_no_effect(&cur, id).unwrap().contains("sub-biome"));
        // the lines the biome editor's Placed by row shows for the non-weighted ways
        assert_eq!(other_placement_lines(&cur, id).len(), 1);
    }

    /// Studio UX audit 6: the Biomes page's % counts the weights of the user's own placement rows (temperate ones) too.
    #[test]
    fn the_percent_column_counts_the_users_own_weighted_rows() {
        let mut e = editor();
        let base = temperate_total(e.doc());
        assert!(base > 0.0);
        assert_eq!(share_text(e.doc(), 1.0), format!("{:.1} %", 100.0 / base));
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| op, 0.0);
        let mut cur = e.doc().clone();
        crate::model::set(&mut cur, "layers.placements[0].weight", json!(5)).unwrap();
        assert_eq!(temperate_total(&cur), base + 5.0);
        // a vanilla row now has a smaller share than the vanilla document shows
        assert_eq!(share_text(&cur, 1.0), format!("{:.1} %", 100.0 / (base + 5.0)));
        assert_eq!(share_text(&cur, 5.0), format!("{:.1} %", 500.0 / (base + 5.0)));
        // a snowy-only row is not in the temperate pick; a "both" row is
        crate::model::set(&mut cur, "layers.placements[0].climate", json!("cold")).unwrap();
        assert_eq!(temperate_total(&cur), base);
        crate::model::set(&mut cur, "layers.placements[0].climate", json!("any")).unwrap();
        assert_eq!(temperate_total(&cur), base + 5.0);
        // no weights at all: no share, no division by zero
        crate::model::set(&mut cur, "layers.biome_table", json!([])).unwrap();
        crate::model::set(&mut cur, "layers.placements", json!([])).unwrap();
        assert_eq!(share_text(&cur, 1.0), "0.0 %");
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    #[test]
    fn only_biomes_a_layer_row_places_are_column_biomes() {
        let mut e = crate::model::Editor::new(mc_worldgen_config::WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        let Op::Many(m, k) = op else { panic!("a Many") };
        e.set_many(&m, &k, 0.0).unwrap();
        let id = e.cfg().gen.band_biomes[0].id as i64;
        // a vertical band biome that no row places
        let mut cur = e.doc().clone();
        let mut v = cur["band_biomes"].as_array().cloned().unwrap();
        let mut cave = v[0].clone();
        cave["id"] = json!(id + 1);
        cave["name"] = json!("cave_band");
        v.push(cave);
        crate::model::set(&mut cur, "band_biomes", Value::Array(v)).unwrap();
        let ids: Vec<i64> = column_biomes(&cur).into_iter().map(|(i, _)| i).collect();
        assert!(ids.contains(&1) && ids.contains(&id), "{ids:?}");
        assert!(!ids.contains(&(id + 1)), "a band biome no row places is never a column biome: {ids:?}");
        assert_eq!(all_biomes(&cur).len(), ids.len() + 1);
        // a placement row makes it one
        crate::model::set(&mut cur, "layers.placements", json!([{"biome": id + 1, "climate": "temperate", "weight": 1}])).unwrap();
        assert!(column_biomes(&cur).iter().any(|(i, _)| *i == id + 1));
    }
}
