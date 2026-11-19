//! The Vertical biomes page (WG-E3): the band rules (`bands`: add, remove, reorder, first match wins) and the band biome editor
//! (`band_biomes`: name, colours, climate, blocks, decoration counts, spawn lists). Both lists are edited as whole JSON values:
//! a rule or list is written back with one `Op::Set`, so an optional `below` / `above` that is absent from the document needs no
//! special path, and every change is one undo step. The functions that build the edits are pure (tests below run them through the
//! real `Editor` and the validator); the drawing only calls them.

use egui::{self, Color32, RichText, Ui};
use mc_worldgen_config::{BandBiome, BandRule, BiomeDecorator, Issue, SPAWNABLE};
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::{biome_name, Kind, BIOME_NAMES};
use crate::ui_pages::{control, Cx, Op};

/// First id of the custom biomes, and the last usable one.
const FIRST_ID: i64 = 40;
const LAST_ID: i64 = 254;
/// The y range the validator accepts for a rule.
const Y_LO: i32 = -128;
const Y_HI: i32 = 512;

/// The class a band biome picks its trees by (serde names of `BiomeKind`), with a label.
pub const KINDS: [(&str, &str); 14] = [
    ("beach", "Beach"),
    ("desert", "Desert"),
    ("extreme_hills", "Extreme hills"),
    ("forest", "Forest"),
    ("hell", "Nether"),
    ("ice", "Ice"),
    ("jungle", "Jungle"),
    ("mushroom", "Mushroom island"),
    ("ocean", "Ocean"),
    ("river", "River"),
    ("stone_beach", "Plains"),
    ("swamp", "Swamp"),
    ("taiga", "Taiga"),
    ("the_end", "The End"),
];

/// The decoration counts of a band biome, as (field, label, tooltip).
const COUNTS: [(&str, &str, &str); 12] = [
    ("tree_attempts", "Trees", "A tree attempt that lands in the band runs only if this is above 0"),
    ("flower_attempts", "Flowers", "Flower attempts in the band (above 0 = they grow)"),
    ("grass_attempts", "Grass", "Tall grass attempts in the band"),
    ("dead_bush_attempts", "Dead bushes", "Dead bush attempts in the band"),
    ("mushroom_attempts", "Mushrooms", "Mushroom attempts in the band"),
    ("huge_mushroom_attempts", "Huge mushrooms", "Huge mushroom attempts in the band"),
    ("sugarcane_attempts", "Sugar cane", "Sugar cane attempts in the band"),
    ("cactus_attempts", "Cacti", "Cactus attempts in the band"),
    ("lily_pad_attempts", "Lily pads", "Lily pad attempts in the band"),
    ("gravel_patch_attempts", "Gravel patches", "Gravel patch attempts in the band"),
    ("sand_patch_attempts", "Sand patches", "Sand patch attempts in the band"),
    ("clay_patch_attempts", "Clay patches", "Clay patch attempts in the band"),
];

/// The tree count that grows none: the extra tree (one chunk in ten) is added to it and stays below 0, as vanilla plains' -999.
pub const NO_TREES: f64 = -999.0;

/// The tooltip of a count row: a surface biome's counts are per chunk, a band's count is in the band.
fn count_tip(tip: &str, trees: bool, surface: bool) -> String {
    match (surface, trees) {
        (false, _) => tip.to_string(),
        (true, true) => "Trees per chunk. A negative number grows none (vanilla plains: -999); 0 still grows the extra tree in one chunk in ten (the Decoration page's Extra tree). Decimals are a chance.".to_string(),
        (true, false) => tip.replace(" in the band", " per chunk"),
    }
}

/// The four spawn lists, as (field, label).
const SPAWN_LISTS: [(&str, &str); 4] = [("monsters", "Monsters"), ("creatures", "Animals"), ("ambient", "Ambient (bats)"), ("water", "Water creatures")];

// ---------------------------------------------------------------------------------------------------------------------------------
// reading the document

pub(crate) fn arr<'a>(cur: &'a Value, path: &str) -> &'a [Value] {
    get(cur, path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The names of the band biomes, in list order.
pub fn biome_names(cur: &Value) -> Vec<String> {
    arr(cur, "band_biomes").iter().filter_map(|b| b.get("name").and_then(Value::as_str).map(str::to_string)).collect()
}

fn rule_biome(rule: &Value) -> &str {
    rule.get("biome").and_then(Value::as_str).unwrap_or("")
}

/// How many rules (band rules, and the placement entries of the layer stack, WG-F1) name the band biome `name`.
pub fn rules_using(cur: &Value, name: &str) -> usize {
    let rules = arr(cur, "bands").iter().filter(|r| rule_biome(r) == name).count();
    let id = arr(cur, "band_biomes").iter().find(|b| b.get("name").and_then(Value::as_str) == Some(name)).and_then(|b| b.get("id")).and_then(Value::as_i64);
    // (everything that places it: the weighted rows, rare variants, sub-biome rules, shore variants and regions)
    rules + id.map_or(0, |id| crate::biome_refs::placed_count(cur, id))
}

/// The lowest id from 40 up that neither a band biome of the document nor the world's registry (`reg`: its custom (name, id) entries) uses; `None`
/// when all are taken.
pub fn next_band_id(cur: &Value, reg: &[(String, i32)]) -> Option<i64> {
    let used: std::collections::BTreeSet<i64> = arr(cur, "band_biomes").iter().filter_map(|b| b.get("id").and_then(Value::as_i64)).chain(reg.iter().map(|(_, i)| i64::from(*i))).collect();
    (FIRST_ID..=LAST_ID).find(|i| !used.contains(i))
}

/// `base`, or `base_2`, `base_3` ... when the document already has a band biome of that name, or the world's registry (`reg`) already gave the name
/// to a biome (a deleted one: its id is the world's for ever, a new biome of the name would clash with it).
pub fn unique_name(cur: &Value, base: &str, reg: &[(String, i32)]) -> String {
    let taken = |n: &str| biome_names(cur).iter().any(|x| x == n) || reg.iter().any(|(x, _)| x == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|k| format!("{base}_{k}")).find(|n| !taken(n)).unwrap()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

/// A config value as JSON, through text so an f32 prints as 0.2 and not 0.20000000298023224.
macro_rules! to_json {
    ($v:expr) => {
        serde_json::from_str::<Value>(&serde_json::to_string(&$v).expect("serialises")).expect("parses")
    };
}

fn zero_decorator(id: i64, kind: &str) -> Value {
    let mut d = to_json!(BiomeDecorator {
        biome: id as i32,
        kind: mc_worldgen_config::BiomeKind::StoneBeach,
        lily_pad_attempts: 0.0,
        tree_attempts: 0.0,
        flower_attempts: 0.0,
        grass_attempts: 0.0,
        dead_bush_attempts: 0.0,
        mushroom_attempts: 0.0,
        sugarcane_attempts: 0.0,
        cactus_attempts: 0.0,
        gravel_patch_attempts: 0.0,
        sand_patch_attempts: 0.0,
        clay_patch_attempts: 0.0,
        huge_mushroom_attempts: 0.0,
        place_lakes: false,
        water_lake_chance: None,
        lava_lake_chance: None,
        cave_amount: None,
        ravine_amount: None,
        surface_ruins: None,
    });
    d["kind"] = json!(kind);
    d
}

/// The vanilla plains' decorator row (flowers, tall grass, clay, sand and gravel patches, no trees) with the id of a new surface biome.
pub(crate) fn plains_decorator(id: i64) -> Value {
    let mut d = mc_worldgen_config::GenConfig::default().decorators.into_iter().find(|d| d.biome == 1).expect("vanilla has plains");
    d.biome = id as i32;
    to_json!(d)
}

/// The default entry of a spawn list: Zombie / Pig / Bat / Squid for monsters / creatures / ambient / water.
fn default_spawn(list: &str) -> Value {
    let (n, w, lo, hi) = match list {
        "creatures" => ("Pig", 10, 4, 4),
        "ambient" => ("Bat", 10, 8, 8),
        "water" => ("Squid", 10, 4, 4),
        _ => ("Zombie", 10, 4, 4),
    };
    json!({"name": n, "weight": w, "min": lo, "max": hi})
}

/// A new band biome with plain-land defaults (grass over dirt, a plains look and the usual surface and cave mobs).
pub fn new_band_biome(id: i64, name: &str) -> Value {
    let (grass, foliage) = default_greens(id);
    let spawn = |n: &str, w: i64, lo: i64, hi: i64| json!({"name": n, "weight": w, "min": lo, "max": hi});
    json!({
        "name": name,
        "id": id,
        "title": title_of(name),
        "kind": "stone_beach",
        "temperature": 0.5,
        "rainfall": 0.5,
        "snowy": false,
        "rainy": true,
        "top_block": 2,
        "filler_block": 3,
        "colors": {"grass": grass, "foliage": foliage, "water": 0x3F76E4, "sky": 0x78A7FF},
        "decorator": zero_decorator(id, "stone_beach"),
        "spawns": {
            "monsters": [spawn("Spider", 10, 4, 4), spawn("Zombie", 10, 4, 4), spawn("Skeleton", 10, 4, 4), spawn("Creeper", 10, 4, 4), spawn("Enderman", 1, 1, 4)],
            "creatures": [spawn("Sheep", 12, 4, 4), spawn("Pig", 10, 4, 4), spawn("Chicken", 10, 4, 4), spawn("Cow", 8, 4, 4)],
            "ambient": [spawn("Bat", 10, 8, 8)],
            "water": [default_spawn("water")],
        }
    })
}

/// The default grass and foliage colours of a new biome: a green of its own, cycled by id (the map shows a biome by its grass colour, so two new
/// biomes must not look alike). Hues stay between yellow-green and blue-green; id 40 gets the plains' green.
pub fn default_greens(id: i64) -> (i64, i64) {
    const PALETTE: [(i64, i64); 10] = [
        (0x79C05A, 0x59AE30),
        (0x4FC08A, 0x35A56B),
        (0xA8C04F, 0x88A52F),
        (0x5AB8C0, 0x3A9AA6),
        (0x9BD05A, 0x76B52F),
        (0x3FA86B, 0x2A8A50),
        (0xC0C85A, 0xA3AA3A),
        (0x6FC0B0, 0x4FA595),
        (0x8AB84F, 0x6A9A32),
        (0x4FA8A0, 0x378B83),
    ];
    PALETTE[id.rem_euclid(PALETTE.len() as i64) as usize]
}

/// "my_peaks" -> "My Peaks".
fn title_of(name: &str) -> String {
    name.split(['_', '-', '.', ':']).filter(|w| !w.is_empty()).map(|w| w.chars().next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + &w[c.len_utf8()..])).collect::<Vec<_>>().join(" ")
}

/// The example band biome `which` ("deep_caverns" / "frozen_peaks") with the given id, and its rule.
pub fn example(which: &str, id: i64) -> Option<(Value, Value)> {
    let (mut b, r) = match which {
        "deep_caverns" => (BandBiome::deep_caverns(), BandRule::deep_caverns()),
        "frozen_peaks" => (BandBiome::frozen_peaks(), BandRule::frozen_peaks()),
        // (WG-G2) the default of a deep world
        "the_deep" => (BandBiome::the_deep(id as i32), BandRule::the_deep()),
        _ => return None,
    };
    b.id = id as i32;
    b.decorator.biome = id as i32;
    Some((to_json!(b), to_json!(r)))
}

fn with_item(cur: &Value, path: &str, item: Value) -> Value {
    let mut v = arr(cur, path).to_vec();
    v.push(item);
    Value::Array(v)
}

/// Adds the example biome (with its id) and its rule, unless the document already has a band biome of that name.
pub fn add_example(cur: &Value, which: &str, reg: &[(String, i32)]) -> Option<Op> {
    if biome_names(cur).iter().any(|n| n == which) {
        return None;
    }
    // (a name the world registered gets its own id back, when the document does not use it)
    let used = |i: i64| arr(cur, "band_biomes").iter().any(|b| b.get("id").and_then(Value::as_i64) == Some(i));
    let id = match reg.iter().find(|(n, _)| n == which) {
        Some((_, i)) => Some(i64::from(*i)).filter(|i| !used(*i))?,
        None => next_band_id(cur, reg)?,
    };
    let (b, r) = example(which, id)?;
    Some(Op::Many(vec![("band_biomes".into(), with_item(cur, "band_biomes", b)), ("bands".into(), with_item(cur, "bands", r))], format!("band-example:{which}")))
}

/// A new band biome called `name` (made unique) with the next free id.
pub fn add_biome(cur: &Value, reg: &[(String, i32)]) -> Option<(Op, String)> {
    let name = unique_name(cur, "band_biome", reg);
    let id = next_band_id(cur, reg)?;
    Some((Op::Set("band_biomes".into(), with_item(cur, "band_biomes", new_band_biome(id, &name))), name))
}

/// A new rule for `biome` ("under y 0" until the user sets heights: a rule needs `below` or `above`).
pub fn add_rule(cur: &Value, biome: &str) -> Op {
    Op::Set("bands".into(), with_item(cur, "bands", json!({"biome": biome, "below": 0})))
}

/// Moves rule `i` by `delta` places (-1 = earlier = higher priority). `None` at the ends.
pub fn move_rule(cur: &Value, i: usize, delta: isize) -> Option<Op> {
    let mut v = arr(cur, "bands").to_vec();
    let j = i.checked_add_signed(delta).filter(|&j| j < v.len() && i < v.len())?;
    v.swap(i, j);
    Some(Op::Set("bands".into(), Value::Array(v)))
}

pub fn remove_rule(cur: &Value, i: usize) -> Op {
    let mut v = arr(cur, "bands").to_vec();
    if i < v.len() {
        v.remove(i);
    }
    Op::Set("bands".into(), Value::Array(v))
}

/// Rule `i` with one height set (`Some`) or taken out (`None`). `field` is `below`, `above` or `where_surface_above`.
pub fn set_rule_height(cur: &Value, i: usize, field: &str, value: Option<i64>) -> Option<Op> {
    let mut rule = arr(cur, "bands").get(i)?.clone();
    let m = rule.as_object_mut()?;
    match value {
        Some(v) => m.insert(field.to_string(), json!(v)),
        None => m.remove(field),
    };
    Some(Op::Set(format!("bands[{i}]"), rule))
}

/// Rule `i` with these parent biome ids (empty = any column biome).
pub fn set_rule_parents(cur: &Value, i: usize, parents: &[i64]) -> Option<Op> {
    let mut rule = arr(cur, "bands").get(i)?.clone();
    let m = rule.as_object_mut()?;
    if parents.is_empty() {
        m.remove("parents");
    } else {
        m.insert("parents".into(), json!(parents));
    }
    Some(Op::Set(format!("bands[{i}]"), rule))
}

/// Rule `i` pointed at another band biome.
pub fn set_rule_biome(cur: &Value, i: usize, biome: &str) -> Option<Op> {
    let mut rule = arr(cur, "bands").get(i)?.clone();
    rule.as_object_mut()?.insert("biome".into(), json!(biome));
    Some(Op::Set(format!("bands[{i}]"), rule))
}

/// Renames band biome `idx`; the rules that name it follow (one undo step).
pub fn rename_biome(cur: &Value, idx: usize, new: &str) -> Option<Op> {
    let old = arr(cur, "band_biomes").get(idx)?.get("name")?.as_str()?.to_string();
    let mut edits = vec![(format!("band_biomes[{idx}].name"), json!(new))];
    for (i, r) in arr(cur, "bands").iter().enumerate() {
        if rule_biome(r) == old {
            edits.push((format!("bands[{i}].biome"), json!(new)));
        }
    }
    Some(Op::Many(edits, format!("band-name:{idx}")))
}

/// Removes band biome `idx` and repairs everything that names it: the rules, the placement rows, rare variants, sub-biome rules, sizes, river
/// handling, shore variants, regions, formations, carvers and the other biomes' feature rules (one undo step; see `biome_refs`).
pub fn remove_biome(cur: &Value, idx: usize) -> Option<Op> {
    let id = arr(cur, "band_biomes").get(idx)?.get("id").and_then(Value::as_i64)?;
    Some(Op::Many(crate::biome_refs::removal_edits(cur, idx, id), format!("band-remove:{idx}")))
}

/// The id of the biome the editor of the pages has selected (the biome list's selection, the first one when none was picked); `None` without biomes.
pub fn selected_biome_id(ctx: &egui::Context, cur: &Value) -> Option<i64> {
    let list = arr(cur, "band_biomes");
    let sel: usize = ctx.data(|d| d.get_temp(egui::Id::new("band-biome-sel"))).unwrap_or(0);
    list.get(sel.min(list.len().saturating_sub(1)))?.get("id").and_then(Value::as_i64)
}

/// A spawn list with an entry added / removed.
pub fn add_spawn(cur: &Value, idx: usize, list: &str) -> Op {
    let path = format!("band_biomes[{idx}].spawns.{list}");
    Op::Set(path.clone(), with_item(cur, &path, default_spawn(list)))
}

/// The edit of a spawn entry's `weight` / `min` / `max` to `nv`: a max never goes under the min (`lo` is the field's lowest value), and a min
/// raised over the max takes the max up with it, so the entry stays valid.
fn spawn_size_edit(entry: &Value, ep: &str, field: &str, nv: Value, lo: i32) -> Option<Op> {
    let n = nv.as_i64()?;
    match field {
        "max" => Some(Op::Set(format!("{ep}.max"), json!(n.max(i64::from(lo))))),
        "min" => {
            let max = entry.get("max").and_then(Value::as_i64).unwrap_or(n);
            if n > max {
                Some(Op::Many(vec![(format!("{ep}.min"), json!(n)), (format!("{ep}.max"), json!(n))], format!("spawn-size:{ep}")))
            } else {
                Some(Op::Set(format!("{ep}.min"), nv))
            }
        }
        _ => Some(Op::Set(format!("{ep}.{field}"), nv)),
    }
}

pub fn remove_spawn(cur: &Value, idx: usize, list: &str, j: usize) -> Op {
    let path = format!("band_biomes[{idx}].spawns.{list}");
    let mut v = arr(cur, &path).to_vec();
    if j < v.len() {
        v.remove(j);
    }
    Op::Set(path, Value::Array(v))
}

/// A colour (`0xRRGGBB` in the document) from / to the picker's bytes.
fn rgb_of(v: &Value) -> [u8; 3] {
    let n = v.as_u64().unwrap_or(0) as u32;
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

pub fn rgb_json(c: [u8; 3]) -> Value {
    json!((u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

pub(crate) fn issues_under<'a>(cx: &'a Cx, prefix: &str) -> Vec<&'a Issue> {
    cx.issues.iter().filter(|i| i.path == prefix || i.path.strip_prefix(prefix).is_some_and(|r| r.starts_with('.') || r.starts_with('['))).collect()
}

pub(crate) fn show_issues(ui: &mut Ui, list: &[&Issue]) {
    for p in list {
        ui.colored_label(ui.visuals().error_fg_color, &p.message);
    }
}

fn accent(ui: &Ui) -> Color32 {
    crate::theme::palette(ui.visuals().dark_mode).heading
}

pub(crate) fn collapsing_open(ui: &mut Ui, title: &str, id: &str, add: impl FnOnce(&mut Ui)) {
    collapsing_open_resp(ui, title, id, add);
}

/// [`collapsing_open`] with the header's response (a link scrolls to it).
pub(crate) fn collapsing_open_resp(ui: &mut Ui, title: &str, id: &str, add: impl FnOnce(&mut Ui)) -> egui::CollapsingResponse<()> {
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(id).default_open(true).show(ui, add)
}

/// An optional height of a rule: a checkbox (present or not) and the number.
#[allow(clippy::too_many_arguments)]
fn height_row(ui: &mut Ui, cx: &Cx, i: usize, rule: &Value, field: &str, label: &str, tip: &str, default: i64, ops: &mut Vec<Op>) {
    let cur = rule.get(field).and_then(Value::as_i64);
    let path = format!("bands[{i}].{field}");
    let bad = cx.issues.iter().any(|p| p.path == path);
    ui.horizontal(|ui| {
        let mut on = cur.is_some();
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, label)).on_hover_text(tip).changed() {
            if let Some(op) = set_rule_height(cx.cur, i, field, on.then_some(default)) {
                ops.push(op);
            }
        }
        if let Some(v) = cur {
            ui.add_enabled_ui(!cx.read_only, |ui| {
                if let Some(nv) = control(ui, &path, Kind::Int { lo: Y_LO, hi: Y_HI }, &json!(v), bad) {
                    if let Some(op) = set_rule_height(cx.cur, i, field, nv.as_i64()) {
                        ops.push(op);
                    }
                }
            });
        }
    });
}

fn parents_text(rule: &Value) -> String {
    let ids: Vec<i64> = rule.get("parents").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if ids.is_empty() {
        "any column biome".to_string()
    } else {
        ids.iter().map(|&i| biome_name(i)).collect::<Vec<_>>().join(", ")
    }
}

/// The rule list.
pub fn rules(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    collapsing_open(ui, "Rules (the first that matches wins)", "sec-vertical-rules", |ui| {
        ui.weak("A rule gives every 4x4x4-block cell that fits it a band biome instead of its column's biome. Put the narrow rules first.");
        let list = arr(cx.cur, "bands");
        let names = biome_names(cx.cur);
        let n = list.len();
        for (i, rule) in list.iter().enumerate() {
            let probs = issues_under(cx, &format!("bands[{i}]"));
            let frame = egui::Frame::group(ui.style()).stroke(egui::Stroke::new(1.0, if probs.is_empty() { ui.visuals().widgets.noninteractive.bg_stroke.color } else { ui.visuals().error_fg_color }));
            frame.show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).strong().color(accent(ui)));
                    let cur = rule_biome(rule).to_string();
                    let shown = if names.contains(&cur) { cur.clone() } else { format!("{cur} (not defined)") };
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        egui::ComboBox::from_id_salt(("rule-biome", i)).width(190.0).selected_text(shown).show_ui(ui, |ui| {
                            for name in &names {
                                if ui.selectable_label(*name == cur, name).clicked() && *name != cur {
                                    ops.extend(set_rule_biome(cx.cur, i, name));
                                }
                            }
                            ui.separator();
                            if ui.selectable_label(false, "New band biome...").clicked() {
                                if let Some((op, name)) = add_biome(cx.cur, cx.reg_names) {
                                    // (two independent paths: the biome is appended, the rule now names it)
                                    ops.push(op);
                                    ops.extend(set_rule_biome(cx.cur, i, &name));
                                    ui.data_mut(|d| d.insert_temp(egui::Id::new("band-biome-sel"), names.len()));
                                    focus_new_biome(ui.ctx(), &name);
                                }
                            }
                        });
                    });
                    if ui.add_enabled(!cx.read_only && i > 0, egui::Button::new("Up").small()).on_hover_text("Earlier = wins over the rules below").clicked() {
                        ops.extend(move_rule(cx.cur, i, -1));
                    }
                    if ui.add_enabled(!cx.read_only && i + 1 < n, egui::Button::new("Down").small()).clicked() {
                        ops.extend(move_rule(cx.cur, i, 1));
                    }
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                        ops.push(remove_rule(cx.cur, i));
                    }
                });
                height_row(ui, cx, i, rule, "below", "Under y", "The cell lies entirely under this height (its top block is below it)", 0, ops);
                height_row(ui, cx, i, rule, "above", "From y", "The cell lies entirely at or over this height (its bottom block is at or above it)", 200, ops);
                height_row(
                    ui,
                    cx,
                    i,
                    rule,
                    "where_surface_above",
                    "Only where the ground is at or over y",
                    "Judged by the terrain surface of the cell's column: a mountain top gets the band, the valley under the same height does not",
                    200,
                    ops,
                );
                ui.horizontal(|ui| {
                    ui.label("On");
                    egui::CollapsingHeader::new(parents_text(rule)).id_salt(("rule-parents", i)).show(ui, |ui| {
                        let mut sel: Vec<i64> = rule.get("parents").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
                        let before = sel.clone();
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            if ui.small_button("Any column biome").clicked() {
                                sel.clear();
                            }
                            egui::Grid::new(("rule-parent-grid", i)).num_columns(3).show(ui, |ui| {
                                for (b, name) in BIOME_NAMES.iter().enumerate() {
                                    let b = b as i64;
                                    let mut on = sel.contains(&b);
                                    if ui.checkbox(&mut on, *name).changed() {
                                        if on {
                                            sel.push(b);
                                        } else {
                                            sel.retain(|&s| s != b);
                                        }
                                    }
                                    if b % 3 == 2 {
                                        ui.end_row();
                                    }
                                }
                            });
                        });
                        if sel != before {
                            sel.sort_unstable();
                            ops.extend(set_rule_parents(cx.cur, i, &sel));
                        }
                    });
                });
                show_issues(ui, &probs);
            });
            ui.add_space(2.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!cx.read_only, |ui| {
                if ui.add_enabled(!names.is_empty(), egui::Button::new("Add rule")).on_disabled_hover_text("Define a band biome first").clicked() {
                    ops.push(add_rule(cx.cur, &names[0]));
                }
                for (which, label) in [("the_deep", "Add The Deep (under y 0)"), ("deep_caverns", "Add Deep Caverns (under y 0)"), ("frozen_peaks", "Add Frozen Peaks (y 200 and up)")] {
                    let have = names.iter().any(|n| n == which);
                    if ui.add_enabled(!have, egui::Button::new(label)).on_hover_text("The example band biome with its rule").on_disabled_hover_text("Already in the list").clicked() {
                        ops.extend(add_example(cx.cur, which, cx.reg_names));
                    }
                }
            });
        });
        if list.is_empty() {
            ui.weak("No rules: the world has no vertical biomes.");
        }
        let top = issues_under(cx, "bands").into_iter().filter(|p| p.path == "bands").collect::<Vec<_>>();
        show_issues(ui, &top);
    });
}

fn text_row(ui: &mut Ui, label: &str, tip: &str, value: &str, bad: bool, read_only: bool) -> Option<String> {
    text_row_focus(ui, label, tip, value, bad, read_only, false)
}

/// [`text_row`]; with `focus` the field takes the keyboard focus and scrolls into view (a biome just made starts at its name).
fn text_row_focus(ui: &mut Ui, label: &str, tip: &str, value: &str, bad: bool, read_only: bool, focus: bool) -> Option<String> {
    let mut out = None;
    ui.label(label).on_hover_text(tip);
    let mut s = value.to_string();
    ui.scope(|ui| {
        if bad {
            let stroke = egui::Stroke::new(1.5, ui.visuals().error_fg_color);
            ui.visuals_mut().widgets.inactive.bg_stroke = stroke;
        }
        let r = ui.add_enabled(!read_only, egui::TextEdit::singleline(&mut s).desired_width(190.0)).on_hover_text(tip);
        if focus {
            r.request_focus();
            r.scroll_to_me(Some(egui::Align::Center));
        }
        if r.changed() {
            out = Some(s.clone());
        }
    });
    ui.end_row();
    out
}

fn color_row(ui: &mut Ui, label: &str, tip: &str, path: &str, cur: &Value, read_only: bool, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    let mut c = rgb_of(cur);
    ui.horizontal(|ui| {
        let r = ui.add_enabled(!read_only, |ui: &mut Ui| ui.color_edit_button_srgb(&mut c));
        if r.changed() {
            ops.push(Op::Set(path.to_string(), rgb_json(c)));
        }
        ui.weak(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
    });
    ui.end_row();
}

/// WG-F1: the terrain shape of a surface biome. Absent = the plains' numbers; on, the biome shapes the land where the layer stack places it
/// (height around the sea level, how much the ground varies).
fn shape_rows(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, biome: &Value, ops: &mut Vec<Op>) {
    let on = biome.get("base_height").is_some();
    ui.label("Terrain shape").on_hover_text("Surface biomes: the height and roughness the land has where the layer stack places this biome. Off = the plains' numbers (0.1 / 0.3). A biome used only as a vertical band shapes nothing. Switching it off also removes the shaping terms, surface rules, layers, stamps and strata of the biome (Undo brings them back).");
    ui.vertical(|ui| {
        let mut now = on;
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, "Own shape (surface biome)")).changed() {
            ops.extend(crate::surface::set_shape(cx.cur, sel, now));
        }
    });
    ui.end_row();
    if on {
        field_row(ui, cx, "Base height", "Height of the ground relative to the sea level, in the units of the terrain blend: ocean -1.0, river -0.5, plains 0.1, hills 0.3, jungle hills 1.8. About 8 blocks per 0.1. Up to 3.0: with a variation of 4.0 the peaks reach about y 360 (needs a terrain height limit of 512).", &format!("{p}.base_height"), Kind::Float { lo: -1.9, hi: 3.0, open_lo: false }, ops);
        field_row(ui, cx, "Height variation", "How rough the ground is: desert 0.2, plains 0.3, extreme hills 1.5. Up to 4.0. Taller peaks need a terrain height limit above 128 (Terrain page); the Peak height term of the shaping toolkit sets a wanted height directly.", &format!("{p}.height_variation"), Kind::Float { lo: 0.0, hi: 4.0, open_lo: false }, ops);
        // (WG-F2) the shaping toolkit and the surface rules; (ST-LAYERS-UI) a biome with layers (or a node graph not yet converted) has the Layers section below instead of the terms
        let has_layers = biome.get("layers").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if biome.get("graph").is_some() || has_layers {
            ui.label("Shaping").on_hover_text("Layers shape this biome's ground (Layers section below), or a node graph that is still to be converted to layers.");
            ui.weak(if has_layers { "Shaped by layers (below)" } else { "Shaped by a node graph (below)" });
            ui.end_row();
            crate::shaping_ui::rule_rows(ui, cx, sel, p, biome, ops);
        } else {
            crate::shaping_ui::rows(ui, cx, sel, p, biome, ops);
        }
    }
}

/// WG-G2: switches the `mobs` block of band biome `idx` on (every multiplier 1: nothing changes until a number is) or off (the key leaves the
/// biome: vanilla mobs). `deep` puts the Deep's numbers in instead.
pub fn set_mobs(cur: &Value, idx: usize, on: bool, deep: bool) -> Option<Op> {
    let mut b = arr(cur, "band_biomes").get(idx)?.clone();
    let o = b.as_object_mut()?;
    if on {
        let m = if deep { mc_worldgen_config::BiomeMobs::the_deep() } else { mc_worldgen_config::BiomeMobs::default() };
        o.insert("mobs".into(), to_json!(m));
    } else {
        o.remove("mobs");
    }
    Some(Op::Set(format!("band_biomes[{idx}]"), b))
}

/// One row of the Mobs grid: the tooltip, the control, the unit and the reset button (to `default`, the value that changes nothing).
#[allow(clippy::too_many_arguments)]
fn mob_row(ui: &mut Ui, cx: &Cx, label: &str, tip: &str, path: &str, kind: Kind, default: f64, ops: &mut Vec<Op>) {
    let Some(cur) = get(cx.cur, path) else { return };
    let bad: Vec<&Issue> = cx.issues.iter().filter(|p| p.path == path).collect();
    let shown = if default == 0.0 { "0 (none)".to_string() } else { format!("{default} (unchanged)") };
    let full = crate::schema::loose_tip(label, tip, kind, Some(shown.clone()));
    ui.label(label).on_hover_text(&full);
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.horizontal(|ui| {
                if let Some(v) = control(ui, path, kind, cur, !bad.is_empty()) {
                    ops.push(Op::Set(path.to_string(), v));
                }
                crate::ui_pages::unit_text(ui, label, kind);
            });
        })
        .response
        .on_hover_text(&full);
        show_issues(ui, &bad);
    });
    let changed = cur.as_f64().is_some_and(|v| (v - default).abs() > 1e-9);
    if crate::ui_pages::reset_button(ui, changed && !cx.read_only, Some(shown)) {
        ops.push(Op::Set(path.to_string(), json!(default)));
    }
    ui.end_row();
}

/// WG-G2: the Mobs section of a biome editor (band and surface biome pages): multipliers for the mobs that spawn into the biome, and elites.
fn mobs_section(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, biome: &Value, ops: &mut Vec<Op>) {
    use mc_worldgen_config::mobs::{DAMAGE_RANGE, FOLLOW_RANGE, HEALTH_RANGE, SPAWN_WEIGHT_RANGE, SPEED_RANGE};
    egui::CollapsingHeader::new(RichText::new("Mobs").strong()).id_salt(("band-mobs", sel)).default_open(crate::decoration_ui::hook_open()).show(ui, |ui| {
        let on = biome.get("mobs").is_some_and(Value::is_object);
        ui.weak("Mobs that spawn into this biome (natural spawning and spawners) get these multipliers, stacked on top of everything else, Dynamic Mob Difficulty included. Off = vanilla mobs.");
        ui.horizontal(|ui| {
            let mut now = on;
            if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, "Own mob numbers")).changed() {
                ops.extend(set_mobs(cx.cur, sel, now, false));
            }
            if ui.add_enabled(!cx.read_only, egui::Button::new("Use the Deep's numbers").small()).on_hover_text("Health 1.5x, damage 1.3x, speed 1.1x, follow range 1.5x, one in ten an elite (2.5x / 1.8x / 1.2x)").clicked() {
                ops.extend(set_mobs(cx.cur, sel, true, true));
            }
        });
        if !on {
            return;
        }
        let dec = |(lo, hi): (f64, f64)| Kind::Dec { lo, hi, step: 0.05 };
        let mp = format!("{p}.mobs");
        egui::Grid::new(("band-mobs-grid", sel)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
            mob_row(ui, cx, "Health multiplier", "Times the maximum health of the mobs (they spawn at full health).", &format!("{mp}.health"), dec(HEALTH_RANGE), 1.0, ops);
            mob_row(ui, cx, "Damage multiplier", "Times the melee attack damage (mobs that only shoot or explode ignore it).", &format!("{mp}.damage"), dec(DAMAGE_RANGE), 1.0, ops);
            mob_row(ui, cx, "Speed multiplier", "Times the movement speed.", &format!("{mp}.speed"), dec(SPEED_RANGE), 1.0, ops);
            mob_row(ui, cx, "Follow range multiplier", "Times the distance at which the mobs notice and hunt a target.", &format!("{mp}.follow_range"), dec(FOLLOW_RANGE), 1.0, ops);
            mob_row(ui, cx, "Knockback resistance (added)", "Added to the mobs' knockback resistance: 0 adds none, 1 makes them immune to knockback. An amount, not a multiplier, because most mobs have none.", &format!("{mp}.knockback_resistance"), dec((0.0, 1.0)), 0.0, ops);
            mob_row(ui, cx, "Monster spawn weight", "Scales the monster spawn attempts in this biome: 1 as usual, 0.5 half of them, 2 twice as many, 0 none.", &format!("{mp}.spawn_weight"), dec(SPAWN_WEIGHT_RANGE), 1.0, ops);
            mob_row(ui, cx, "Elite chance", "The chance (0 to 1) that a mob that spawns here is an elite, which has the numbers below instead of the ones above. 0 = no elites.", &format!("{mp}.elite_chance"), dec((0.0, 1.0)), 0.0, ops);
        });
        ui.label(RichText::new("Elites").strong());
        egui::Grid::new(("band-mobs-elite-grid", sel)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
            let ep = format!("{mp}.elite");
            mob_row(ui, cx, "Elite health multiplier", "Times the maximum health of an elite (instead of the multiplier above).", &format!("{ep}.health"), dec(HEALTH_RANGE), 1.0, ops);
            mob_row(ui, cx, "Elite damage multiplier", "Times the melee attack damage of an elite.", &format!("{ep}.damage"), dec(DAMAGE_RANGE), 1.0, ops);
            mob_row(ui, cx, "Elite speed multiplier", "Times the movement speed of an elite.", &format!("{ep}.speed"), dec(SPEED_RANGE), 1.0, ops);
            mob_row(ui, cx, "Elite follow range multiplier", "Times the follow range of an elite.", &format!("{ep}.follow_range"), dec(FOLLOW_RANGE), 1.0, ops);
            mob_row(ui, cx, "Elite knockback resistance (added)", "Knockback resistance added to an elite, 0 to 1.", &format!("{ep}.knockback_resistance"), dec((0.0, 1.0)), 0.0, ops);
        });
    });
}

pub(crate) fn field_row(ui: &mut Ui, cx: &Cx, label: &str, tip: &str, path: &str, kind: Kind, ops: &mut Vec<Op>) {
    let Some(cur) = get(cx.cur, path) else { return };
    let bad: Vec<&Issue> = cx.issues.iter().filter(|p| p.path == path).collect();
    let full = crate::schema::loose_tip(label, tip, kind, None);
    ui.label(label).on_hover_text(&full);
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.horizontal(|ui| {
                if let Some(v) = control(ui, path, kind, cur, !bad.is_empty()) {
                    ops.push(Op::Set(path.to_string(), v));
                }
                crate::ui_pages::unit_text(ui, label, kind);
            });
        })
        .response
        .on_hover_text(&full);
        show_issues(ui, &bad);
    });
    ui.end_row();
}

/// The picker of "New from preset..." and "Import preset...": one sub-menu per group (this pack, each other pack file, the built-in presets).
fn source_menu(ui: &mut Ui, own: &[crate::biome_preset::Source]) -> Option<crate::biome_preset::Source> {
    let outside = crate::biome_preset::outside_sources(ui.ctx());
    let mut groups: Vec<(String, Vec<&crate::biome_preset::Source>)> = Vec::new();
    for s in own.iter().chain(outside.iter()) {
        match groups.iter_mut().find(|(g, _)| *g == s.group) {
            Some((_, v)) => v.push(s),
            None => groups.push((s.group.clone(), vec![s])),
        }
    }
    let mut pick = None;
    if groups.is_empty() {
        ui.weak("No biome to copy from yet.");
    }
    for (group, items) in &groups {
        ui.menu_button(format!("{group} ({})", items.len()), |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for s in items {
                    if ui.button(&s.label).clicked() {
                        pick = Some((*s).clone());
                    }
                }
            });
            if pick.is_some() {
                ui.close();
            }
        });
    }
    pick
}

/// A biome was just made: its editor opens (the section too, if it was folded), selects it, scrolls to it and focuses its name field as soon as the
/// edit is in the document (the next frame). Every "new biome" button calls this with the new biome's name.
pub fn focus_new_biome(ctx: &egui::Context, name: &str) {
    // (the pass number first: inside the data closure the context is locked)
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(NEW_BIOME_KEY), (name.to_string(), now)));
    ctx.request_repaint();
}

const NEW_BIOME_KEY: &str = "band-biome-new";
/// Passes a pending [`focus_new_biome`] waits for its edit (a refused edit, a read-only document, never shows the biome).
const NEW_BIOME_PASSES: u64 = 30;

/// The band biome editor (the Vertical page's section).
pub fn biomes(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    biomes_titled(ui, cx, ops, "Band biomes", "sec-vertical-biomes", false);
}

/// The same editor under another title and fold state (the Surface page calls it "Biome editor"; there, with `placed`, a biome made from a preset
/// also gets its weighted placement row, like "New surface biome").
pub fn biomes_titled(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, title: &str, id: &str, placed: bool) {
    let new_key = egui::Id::new(NEW_BIOME_KEY);
    let now = ui.ctx().cumulative_pass_nr();
    let mut pending: Option<(String, u64)> = ui.data(|d| d.get_temp(new_key));
    if pending.as_ref().is_some_and(|(_, at)| now.saturating_sub(*at) > NEW_BIOME_PASSES) {
        ui.data_mut(|d| d.remove_temp::<(String, u64)>(new_key));
        pending = None;
    }
    let force_open = pending.is_some().then_some(true);
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(id).default_open(true).open(force_open).show(ui, |ui| {
        let list = arr(cx.cur, "band_biomes");
        let sel_key = egui::Id::new("band-biome-sel");
        let mut sel: usize = ui.data_mut(|d| d.get_temp(sel_key)).unwrap_or(0).min(list.len().saturating_sub(1));
        let mut focus_name = false;
        let (mut new_pick, mut import_pick): (Option<Value>, Option<(String, Value)>) = (None, None);
        if let Some((name, _)) = &pending {
            if let Some(i) = list.iter().position(|b| b.get("name").and_then(Value::as_str) == Some(name)) {
                sel = i;
                focus_name = true;
                ui.data_mut(|d| d.remove_temp::<(String, u64)>(new_key));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if !list.is_empty() {
                let name_of = |i: usize| list[i].get("name").and_then(Value::as_str).unwrap_or("?").to_string();
                let tag = |i: usize| {
                    let used = rules_using(cx.cur, &name_of(i));
                    let bad = !issues_under(cx, &format!("band_biomes[{i}]")).is_empty();
                    format!("{}{}{}", list[i].get("title").and_then(Value::as_str).unwrap_or("?"), if used == 0 { " (no rule)" } else { "" }, if bad { " (problem)" } else { "" })
                };
                egui::ComboBox::from_id_salt("band-biome-pick").width(230.0).selected_text(tag(sel)).show_ui(ui, |ui| {
                    for i in 0..list.len() {
                        if ui.selectable_label(i == sel, tag(i)).clicked() {
                            sel = i;
                        }
                    }
                });
            }
            ui.add_enabled_ui(!cx.read_only, |ui| {
                if ui.button("New band biome").on_hover_text("A plain-land biome with the next free id from 40 up (ids are never reused)").clicked() {
                    if let Some((op, name)) = add_biome(cx.cur, cx.reg_names) {
                        ops.push(op);
                        sel = list.len();
                        focus_new_biome(ui.ctx(), &name);
                    }
                }
                let own = crate::biome_preset::this_pack(cx.cur);
                ui.menu_button("New from preset...", |ui| {
                    if let Some(s) = source_menu(ui, &own) {
                        new_pick = Some(s.biome);
                        ui.close();
                    }
                })
                .response
                .on_hover_text("A new biome with all the settings of another one: a biome of this pack, of your other saved packs or of a built-in preset");
                if !list.is_empty() {
                    ui.menu_button("Import preset...", |ui| {
                        if let Some(s) = source_menu(ui, &own) {
                            import_pick = Some((s.label, s.biome));
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text("Replace the settings of the selected biome with those of another biome; its id, name and placement rows stay");
                }
                if !list.is_empty() {
                    crate::parts_ui::export_button(ui, crate::parts::Kind::Biome, list[sel].get("name").and_then(Value::as_str).unwrap_or(""));
                    let refs = list[sel].get("id").and_then(Value::as_i64).map(|id| crate::biome_refs::references(cx.cur, id)).unwrap_or_default();
                    let tip = if refs.is_empty() { "Removes the biome".to_string() } else { format!("Removes the biome and repairs what names it ({}): rows, variants and rules of it go, lists lose it. Undo brings everything back.", crate::biome_refs::describe(&refs)) };
                    if ui.button("Remove this biome").on_hover_text(tip).clicked() {
                        ops.extend(remove_biome(cx.cur, sel));
                        sel = sel.saturating_sub(1);
                    }
                }
            });
        });
        if let Some(src) = new_pick {
            if let Some((op, name)) = crate::biome_preset::new_from(cx.cur, cx.reg_names, &src, placed) {
                ops.push(op);
                sel = list.len();
                focus_new_biome(ui.ctx(), &name);
            }
        }
        let import_key = egui::Id::new("band-biome-import");
        if let Some((label, src)) = import_pick {
            ui.data_mut(|d| d.insert_temp(import_key, (sel, label, src)));
        }
        ui.data_mut(|d| d.insert_temp(sel_key, sel));
        if list.is_empty() {
            ui.weak("No band biomes yet. Add one, or add an example above.");
            return;
        }
        // the confirm line of "Import preset..." (for the biome that was selected when it was picked)
        if let Some((at, label, src)) = ui.data(|d| d.get_temp::<(usize, String, Value)>(import_key)) {
            if at != sel {
                ui.data_mut(|d| d.remove_temp::<(usize, String, Value)>(import_key));
            } else {
                let title = list[sel].get("title").and_then(Value::as_str).unwrap_or("this biome");
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Replace all settings of {title} with those of {label}? Its id, name and placement rows stay; undo brings the old settings back."));
                    if ui.button("Import").clicked() {
                        ops.extend(crate::biome_preset::import_over(cx.cur, sel, &src));
                        ui.data_mut(|d| d.remove_temp::<(usize, String, Value)>(import_key));
                    }
                    if ui.button("Cancel").clicked() {
                        ui.data_mut(|d| d.remove_temp::<(usize, String, Value)>(import_key));
                    }
                });
            }
        }
        let p = format!("band_biomes[{sel}]");
        let own = issues_under(cx, &p).into_iter().filter(|i| i.path == p).collect::<Vec<_>>();
        show_issues(ui, &own);
        let name = list[sel].get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let surface = list[sel].get("base_height").is_some();
        egui::Grid::new(("band-grid", sel)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            let bad = |f: &str| cx.issues.iter().any(|i| i.path == format!("{p}.{f}"));
            if let Some(new) = text_row_focus(ui, "Name", "The registry name (a-z 0-9 _ . : -) the rules and the world's biome list use. Renaming updates the rules.", &name, bad("name"), cx.read_only, focus_name) {
                ops.extend(rename_biome(cx.cur, sel, &new));
            }
            for i in cx.issues.iter().filter(|i| i.path == format!("{p}.name")) {
                ui.label("");
                ui.colored_label(ui.visuals().error_fg_color, &i.message);
                ui.end_row();
            }
            let title = list[sel].get("title").and_then(Value::as_str).unwrap_or("");
            if let Some(new) = text_row(ui, "Title", "The name shown in F3 and the side view", title, bad("title"), cx.read_only) {
                ops.push(Op::Set(format!("{p}.title"), json!(new)));
            }
            for i in cx.issues.iter().filter(|i| i.path == format!("{p}.title")) {
                ui.label("");
                ui.colored_label(ui.visuals().error_fg_color, &i.message);
                ui.end_row();
            }
            ui.label("Id").on_hover_text("The number chunks store for this biome. From the world's biome list (40 and up); never changes once given.");
            ui.label(format!("{}", list[sel].get("id").and_then(Value::as_i64).unwrap_or(-1)));
            ui.end_row();
            if surface {
                // (studio UX audit 3) where the biome is placed, with its weight and Size, without hunting for the Placement section
                crate::surface::placed_by_row(ui, cx, list[sel].get("id").and_then(Value::as_i64).unwrap_or(-1), ops);
            }
            field_row(ui, cx, "Class", "Which tree the biome's decoration attempts pick (a forest picks birch, a taiga spruce ...)", &format!("{p}.kind"), Kind::Choice(&KINDS), ops);
            field_row(ui, cx, "Temperature", "0.15 and under snows and freezes; the surface and the sky read it. Vanilla plains 0.8, ice plains 0.0.", &format!("{p}.temperature"), Kind::Float { lo: -2.0, hi: 2.0, open_lo: false }, ops);
            field_row(ui, cx, "Rainfall", "0 to 1; with the temperature it gives the climate colours of the \"Colours from climate\" button below. The grass and foliage colours decide the tint in the world, not this.", &format!("{p}.rainfall"), Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }, ops);
            field_row(ui, cx, "Snows", "Snow falls here (where the temperature allows it) and it never rains", &format!("{p}.snowy"), Kind::Bool, ops);
            field_row(ui, cx, "Rains", "Rain falls here (off and not snowy: dry)", &format!("{p}.rainy"), Kind::Bool, ops);
            if surface {
                crate::shaping_ui::own_block_row(ui, cx, sel, &p, true, ops);
                crate::shaping_ui::own_block_row(ui, cx, sel, &p, false, ops);
            } else {
                field_row(ui, cx, "Top block", "The surface block where the terrain surface lies in the band", &format!("{p}.top_block"), Kind::Block, ops);
                field_row(ui, cx, "Filler block", "The blocks under the top block", &format!("{p}.filler_block"), Kind::Block, ops);
            }
            shape_rows(ui, cx, sel, &p, &list[sel], ops);
            for (f, label, tip) in [
                ("grass", "Grass colour", if surface { "Tint of grass blocks and tall grass in the biome" } else { "Tint of grass blocks and tall grass in the band (the client's grass colour at that height)" }),
                ("foliage", "Foliage colour", if surface { "Tint of leaves and vines in the biome" } else { "Tint of leaves and vines in the band" }),
                ("water", "Water colour", if surface { "Tint of water in the biome" } else { "Tint of water in the band" }),
                ("sky", "Sky colour", "The sky colour while the camera is in the biome (a band or a surface biome); it fades in over a second"),
            ] {
                if let Some(cur) = get(cx.cur, &format!("{p}.colors.{f}")) {
                    color_row(ui, label, tip, &format!("{p}.colors.{f}"), cur, cx.read_only, ops);
                }
            }
            ui.label("");
            if ui.add_enabled(!cx.read_only, egui::Button::new("Colours from climate")).on_hover_text("Fill the grass and foliage colours from the temperature and rainfall, as vanilla's colour maps give them (a snowy biome gets the pale cold green)").clicked() {
                let f = |k: &str| get(cx.cur, &format!("{p}.{k}")).and_then(Value::as_f64).unwrap_or(0.5) as f32;
                let (grass, foliage) = crate::atlas3d::climate_colors(f("temperature"), f("rainfall"));
                ops.push(Op::Many(vec![(format!("{p}.colors.grass"), rgb_json(grass)), (format!("{p}.colors.foliage"), rgb_json(foliage))], format!("band-climate:{sel}")));
            }
            ui.end_row();
            crate::decoration_ui::fog_row(ui, cx, &p, sel, ops);
        });
        ui.add_space(4.0);
        // (ST-LAYERS-UI) the layers of a surface biome
        if list[sel].get("base_height").is_some() {
            crate::layers_panel::terrain_section(ui, cx, ops, sel);
            ui.add_space(4.0);
            // (WG-T3) sculpted stamps scattered over the ground
            let n = crate::model::get(cx.cur, &format!("{p}.stamps")).and_then(Value::as_array).map_or(0, Vec::len);
            let owner = crate::model::get(cx.cur, &format!("{p}.id")).and_then(Value::as_i64).unwrap_or(0) as u64;
            egui::CollapsingHeader::new(RichText::new(if n == 0 { "Sculpted stamps".to_string() } else { format!("Sculpted stamps ({n})") }).strong()).id_salt(("band-stamps", sel)).default_open(n > 0).show(ui, |ui| {
                crate::stamps_ui::scatter_section(ui, ("band-stamps", sel), !cx.read_only, cx.cur, &format!("{p}.stamps"), true, owner, 0, ops);
            });
            ui.add_space(4.0);
            // (Studio audit C) the rock strata (mesa bands) of the biome's stone, and its caves
            crate::strata_ui::biome_section(ui, cx, sel, ops);
            ui.add_space(4.0);
            caves_section(ui, cx, sel, &p, &list[sel], ops);
            ui.add_space(4.0);
            lakes_section(ui, cx, sel, &p, ops);
            ui.add_space(4.0);
        }
        let surface = list[sel].get("base_height").is_some();
        let deco_title = if surface { "Decoration (attempts per chunk)" } else { "Decoration (attempts per chunk in the band)" };
        egui::CollapsingHeader::new(RichText::new(deco_title).strong()).id_salt(("band-deco", sel)).default_open(crate::decoration_ui::hook_open()).show(ui, |ui| {
            if surface {
                ui.weak("Attempts per chunk where the biome is the ground. Decimals are a chance (0.5 = every second chunk).");
            } else {
                ui.weak("A decoration attempt that lands in the band runs only if its count here is above 0. Decimals are a chance (0.5 = every second chunk).");
            }
            egui::Grid::new(("band-deco-grid", sel)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                for (f, label, tip) in COUNTS {
                    let path = format!("{p}.decorator.{f}");
                    let trees = f == "tree_attempts";
                    let tip = count_tip(tip, trees, surface);
                    // (a surface biome's trees may go negative: vanilla plains hold -999, so the extra tree never brings one)
                    let lo = if trees && surface { NO_TREES } else { 0.0 };
                    field_row(ui, cx, label, &tip, &path, Kind::Dec { lo, hi: 10_000.0, step: 0.05 }, ops);
                    if trees && surface {
                        let now = get(cx.cur, &path).and_then(Value::as_f64).unwrap_or(0.0);
                        ui.label("");
                        let mut none = now < 0.0;
                        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut none, "No trees")).on_hover_text("The biome grows no trees at all, not even the extra tree (writes -999, as vanilla plains)").changed() {
                            ops.push(Op::Set(path, json!(if none { NO_TREES } else { 0.0 })));
                        }
                        ui.end_row();
                    }
                }
            });
        });
        crate::decoration_ui::sections(ui, cx, sel, ops);
        mobs_section(ui, cx, sel, &p, &list[sel], ops);
        egui::CollapsingHeader::new(RichText::new("Spawns").strong()).id_salt(("band-spawns", sel)).default_open(crate::decoration_ui::hook_open()).show(ui, |ui| {
            ui.weak(if surface { "Mob, weight and group size, per list. An empty list spawns nothing of that kind in the biome." } else { "Mob, weight and group size, per list. An empty list spawns nothing of that kind in the band." });
            for (list_name, label) in SPAWN_LISTS {
                let lp = format!("{p}.spawns.{list_name}");
                let entries = arr(cx.cur, &lp);
                ui.label(RichText::new(label).strong());
                for (j, e) in entries.iter().enumerate() {
                    let ep = format!("{lp}[{j}]");
                    ui.horizontal(|ui| {
                        let now = e.get("name").and_then(Value::as_str).unwrap_or("");
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            egui::ComboBox::from_id_salt(("spawn-mob", sel, list_name, j)).width(120.0).selected_text(now).show_ui(ui, |ui| {
                                // (chunk population only places animals: the creatures list offers no monsters)
                                let names: &[&str] = if list_name == "creatures" { &mc_worldgen_config::POPULATION_ANIMALS } else { &SPAWNABLE };
                                for &m in names {
                                    if ui.selectable_label(m == now, m).clicked() && m != now {
                                        ops.push(Op::Set(format!("{ep}.name"), json!(m)));
                                    }
                                }
                            });
                            for (f, l, lo, hi) in [("weight", "weight", 1, 1000), ("min", "min", 1, 16), ("max", "max", 1, 16)] {
                                // (the group's largest size cannot be under its smallest)
                                let lo = if f == "max" { e.get("min").and_then(Value::as_i64).map_or(lo, |m| (m as i32).clamp(lo, hi)) } else { lo };
                                ui.label(l);
                                if let Some(v) = e.get(f) {
                                    let bad = cx.issues.iter().any(|i| i.path == format!("{ep}.{f}"));
                                    if let Some(nv) = control(ui, &format!("{ep}.{f}"), Kind::Int { lo, hi }, v, bad) {
                                        ops.extend(spawn_size_edit(e, &ep, f, nv, lo));
                                    }
                                }
                            }
                            if ui.small_button("x").on_hover_text("Remove this mob").clicked() {
                                ops.push(remove_spawn(cx.cur, sel, list_name, j));
                            }
                        });
                    });
                    show_issues(ui, &cx.issues.iter().filter(|i| i.path.starts_with(&ep)).collect::<Vec<_>>());
                }
                if ui.add_enabled(!cx.read_only, egui::Button::new("Add mob").small()).clicked() {
                    ops.push(add_spawn(cx.cur, sel, list_name));
                }
            }
        });
    });
}

/// The extra carvers (Caves and ravines page) whose biome list names biome `id`: (index in `carvers.extra`, a label).
pub fn carvers_naming(cur: &Value, id: i64) -> Vec<(usize, String)> {
    arr(cur, "carvers.extra")
        .iter()
        .enumerate()
        .filter(|(_, e)| e.get("biomes").and_then(Value::as_array).is_some_and(|b| b.iter().any(|v| v.as_i64() == Some(id))))
        .map(|(i, e)| {
            let kind: mc_worldgen_config::ExtraKind = serde_json::from_value(e.get("kind").cloned().unwrap_or(Value::Null)).unwrap_or_default();
            let on = e.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            (i, format!("{} {}{}", kind.title(), i + 1, if on { "" } else { " (off)" }))
        })
        .collect()
}

/// "Caves here" of a surface biome (Studio audit C): its cave and ravine amounts (a multiple of the world's, empty = the world's) and links
/// to the extra carvers whose biome list names it.
fn caves_section(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, biome: &Value, ops: &mut Vec<Op>) {
    let id = biome.get("id").and_then(Value::as_i64).unwrap_or(-1);
    let own = crate::schema::BIOME_CARVE_ROWS.iter().any(|s| get(cx.cur, &format!("{p}.decorator.{}", s.pat.rsplit('.').next().unwrap_or(""))).is_some_and(Value::is_number));
    let named = carvers_naming(cx.cur, id);
    egui::CollapsingHeader::new(RichText::new("Caves here").strong()).id_salt(("band-caves", sel)).default_open(own || !named.is_empty() || crate::decoration_ui::hook_open()).show(ui, |ui| {
        ui.weak("The world's caves and ravines in this biome's ground. Off = the world's (Caves and ravines page).");
        egui::Grid::new(("band-caves-grid", sel)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            for spec in &crate::schema::BIOME_CARVE_ROWS {
                let field = spec.pat.rsplit('.').next().unwrap_or(spec.pat);
                crate::ui_pages::opt_dec_row(ui, cx, &format!("{p}.decorator.{field}"), spec, 1.0, ops, false);
            }
        });
        ui.label(RichText::new("Extra carvers in this biome").strong()).on_hover_text("The extra carvers (caverns, noise caves, shafts ...) whose biome list names this biome. Carvers with no biome list carve in every biome and are not listed.");
        if named.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("None names this biome.");
                if ui.link("Caves and ravines page").on_hover_text("Add an extra carver there and tick this biome in its biome list").clicked() {
                    ops.push(Op::Focus("goto:caves".into()));
                }
            });
        }
        for (i, label) in named {
            if ui.link(label).on_hover_text("Open it on the Caves and ravines page").clicked() {
                ops.push(Op::Focus(format!("goto:carvers.extra[{i}]")));
            }
        }
    });
}

/// "Lakes here" of a surface biome: its own water and lava pool chances (the generator reads `decorator.water_lake_chance` of a custom
/// biome like a vanilla row's). Empty = the world's value (Lakes & dungeons page); 0 = none.
fn lakes_section(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, ops: &mut Vec<Op>) {
    let own = crate::schema::BIOME_LAKE_ROWS.iter().any(|s| get(cx.cur, &format!("{p}.decorator.{}", s.pat.rsplit('.').next().unwrap_or(""))).is_some_and(Value::is_number));
    egui::CollapsingHeader::new(RichText::new("Lakes here").strong()).id_salt(("band-lakes", sel)).default_open(own || crate::decoration_ui::hook_open()).show(ui, |ui| {
        ui.weak("Water and lava pools in this biome's chunks. Tick a row to give this biome its own number (0 = none); off = the world's (Lakes & dungeons page).");
        egui::Grid::new(("band-lakes-grid", sel)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            for spec in &crate::schema::BIOME_LAKE_ROWS {
                let field = spec.pat.rsplit('.').next().unwrap_or(spec.pat);
                // (the world value is the natural start)
                let start = get(cx.cur, &format!("features.{field}")).and_then(Value::as_f64).unwrap_or(4.0);
                crate::ui_pages::opt_dec_row(ui, cx, &format!("{p}.decorator.{field}"), spec, start, ops, false);
            }
        });
    });
}

/// Which page values changed against the vanilla document (the page badge): the number of rules and band biomes, as vanilla has none.
pub fn changed_count(cur: &Value) -> usize {
    arr(cur, "bands").len() + arr(cur, "band_biomes").len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::{preset, WorldgenConfig};

    fn editor(id: &str) -> Editor {
        Editor::new(preset(id).unwrap())
    }

    fn apply(e: &mut Editor, ops: impl FnOnce(&Value) -> Vec<Op>, now: f64) {
        let ops = ops(&e.doc().clone());
        for op in ops {
            match op {
                Op::Set(p, v) => {
                    e.set(&p, v, now).unwrap();
                }
                Op::Many(edits, key) => {
                    e.set_many(&edits, &key, now).unwrap();
                }
                Op::Focus(_) => {}
            }
        }
    }

    #[test]
    fn the_example_rules_round_trip_through_the_editor_and_validate() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let doc = e.doc().clone();
        assert!(biome_names(&doc).is_empty());
        apply(&mut e, |_| add_example(&doc, "deep_caverns", &[]).into_iter().collect(), 0.0);
        let doc = e.doc().clone();
        apply(&mut e, |_| add_example(&doc, "frozen_peaks", &[]).into_iter().collect(), 5.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let g = &e.cfg().gen;
        assert_eq!(g.band_biomes.iter().map(|b| (b.name.as_str(), b.id)).collect::<Vec<_>>(), [("deep_caverns", 40), ("frozen_peaks", 41)]);
        assert_eq!(g.bands, vec![BandRule::deep_caverns(), BandRule::frozen_peaks()]);
        assert_eq!(g.band_biomes[1].decorator.biome, 41);
        // an example already there is not added twice
        assert!(add_example(e.doc(), "deep_caverns", &[]).is_none());
        // two undo steps take them back
        assert!(e.undo() && e.undo());
        assert!(e.cfg().gen.bands.is_empty() && e.cfg().gen.band_biomes.is_empty());
        // the preset's own list is the same thing (the page edits what the preset ships)
        let p = editor("tall-mountains");
        assert_eq!(p.cfg().gen.bands.len(), 2);
    }

    #[test]
    fn ids_come_from_the_registry_and_are_never_reused() {
        let e = editor("tall-mountains");
        let doc = e.doc();
        assert_eq!(next_band_id(doc, &[]), Some(42));
        // ids the world's registry already gave away are skipped, also the ones of removed biomes
        let reg = |ids: &[i32]| ids.iter().map(|i| (format!("w{i}"), *i)).collect::<Vec<_>>();
        assert_eq!(next_band_id(doc, &reg(&[42, 43, 45])), Some(44));
        let empty = Editor::new(WorldgenConfig::vanilla());
        assert_eq!(next_band_id(empty.doc(), &[]), Some(40));
        assert_eq!(next_band_id(empty.doc(), &reg(&(40..=254).collect::<Vec<_>>())), None);
        assert_eq!(unique_name(doc, "frozen_peaks", &[]), "frozen_peaks_2");
        assert_eq!(unique_name(doc, "my_peaks", &[]), "my_peaks");
        // a name the world's registry gave out (a deleted biome's) is taken too
        assert_eq!(unique_name(doc, "my_peaks", &[("my_peaks".to_string(), 50)]), "my_peaks_2");
        assert_eq!(unique_name(doc, "my_peaks", &[("my_peaks".to_string(), 50), ("my_peaks_2".to_string(), 51)]), "my_peaks_3");
    }

    #[test]
    fn rules_are_added_moved_edited_and_removed() {
        let mut e = editor("tall-mountains");
        let names = |e: &Editor| e.cfg().gen.bands.iter().map(|r| r.biome.clone()).collect::<Vec<_>>();
        assert_eq!(names(&e), ["deep_caverns", "frozen_peaks"]);
        // reorder: first match wins, so the order is a real edit
        apply(&mut e, |d| move_rule(d, 1, -1).into_iter().collect(), 0.0);
        assert_eq!(names(&e), ["frozen_peaks", "deep_caverns"]);
        assert!(move_rule(e.doc(), 0, -1).is_none() && move_rule(e.doc(), 1, 1).is_none());
        // heights on and off
        apply(&mut e, |d| set_rule_height(d, 0, "above", Some(180)).into_iter().collect(), 5.0);
        apply(&mut e, |d| set_rule_height(d, 0, "where_surface_above", None).into_iter().collect(), 10.0);
        assert_eq!((e.cfg().gen.bands[0].above, e.cfg().gen.bands[0].where_surface_above), (Some(180), None));
        // parents: a multi-select, empty = any
        apply(&mut e, |d| set_rule_parents(d, 0, &[3, 13]).into_iter().collect(), 15.0);
        assert_eq!(e.cfg().gen.bands[0].parents, vec![3, 13]);
        apply(&mut e, |d| set_rule_parents(d, 0, &[]).into_iter().collect(), 20.0);
        assert!(e.cfg().gen.bands[0].parents.is_empty());
        // a new rule needs a biome and a height ("under y 0" by default), and validates
        apply(&mut e, |d| vec![add_rule(d, "deep_caverns")], 25.0);
        assert_eq!(e.cfg().gen.bands.len(), 3);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        apply(&mut e, |d| vec![remove_rule(d, 2)], 30.0);
        assert_eq!(names(&e), ["frozen_peaks", "deep_caverns"]);
        // the whole config still round-trips through the pack text
        let text = e.cfg().pretty_json();
        assert_eq!(WorldgenConfig::load(&text).unwrap().gen.bands, e.cfg().gen.bands);
    }

    /// WG-G2: the Deep is an example, and the Mobs section's block is switched on, edited and off through whole-biome edits.
    #[test]
    fn the_deep_is_an_example_and_the_mobs_block_switches_on_and_off() {
        use mc_worldgen_config::BiomeMobs;
        let mut e = Editor::new(WorldgenConfig::vanilla());
        apply(&mut e, |d| add_example(d, "the_deep", &[]).into_iter().collect(), 0.0);
        assert_eq!(e.cfg().gen.bands, vec![BandRule::the_deep()]);
        assert_eq!(e.cfg().gen.band_biomes[0].id, 40);
        assert_eq!(e.cfg().gen.band_biomes[0].mobs, Some(BiomeMobs::the_deep()));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(add_example(e.doc(), "the_deep", &[]).is_none(), "not twice");
        // off: the key leaves the document
        apply(&mut e, |d| set_mobs(d, 0, false, false).into_iter().collect(), 5.0);
        assert!(e.cfg().gen.band_biomes[0].mobs.is_none() && get(e.doc(), "band_biomes[0].mobs").is_none());
        // on: every multiplier 1 (nothing changes until one does), then a number
        apply(&mut e, |d| set_mobs(d, 0, true, false).into_iter().collect(), 10.0);
        assert_eq!(e.cfg().gen.band_biomes[0].mobs, Some(BiomeMobs::default()));
        e.set("band_biomes[0].mobs.health", json!(2.0), 15.0).unwrap();
        e.set("band_biomes[0].mobs.elite.speed", json!(1.5), 20.0).unwrap();
        let m = e.cfg().gen.band_biomes[0].mobs.unwrap();
        assert_eq!((m.health, m.elite.speed), (2.0, 1.5));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // a value outside its range shows up on its own path
        e.set("band_biomes[0].mobs.elite_chance", json!(3.0), 25.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].mobs.elite_chance"), "{:?}", e.issues());
        // the Deep's numbers on a biome that has none
        apply(&mut e, |d| set_mobs(d, 0, true, true).into_iter().collect(), 30.0);
        assert_eq!(e.cfg().gen.band_biomes[0].mobs, Some(BiomeMobs::the_deep()));
        assert!(e.issues().is_empty());
        // the units the rows print
        assert_eq!(crate::schema::unit_for("Health multiplier", Kind::Float { lo: 0.1, hi: 20.0, open_lo: false }), "x (times)");
        assert_eq!(crate::schema::unit_for("Knockback resistance (added)", Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }), "0 to 1");
        assert_eq!(crate::schema::unit_for("Monster spawn weight", Kind::Float { lo: 0.0, hi: 8.0, open_lo: false }), "x attempts");
        assert_eq!(crate::schema::unit_for("Elite chance", Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }), "0 to 1");
    }

    #[test]
    fn validation_shows_up_inline() {
        let mut e = editor("tall-mountains");
        // above and below that no cell can satisfy, a rule for a biome that does not exist
        apply(&mut e, |d| set_rule_height(d, 1, "below", Some(100)).into_iter().collect(), 0.0);
        apply(&mut e, |d| set_rule_biome(d, 0, "nope").into_iter().collect(), 5.0);
        let paths: Vec<_> = e.issues().iter().map(|i| i.path.clone()).collect();
        assert!(paths.contains(&"bands[0].biome".to_string()), "{paths:?}");
        assert!(paths.contains(&"bands[1]".to_string()), "{paths:?}");
        let doc = e.doc().clone();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let cx = Cx { cur: &doc, vanilla: &vanilla, issues: e.issues(), read_only: false, focus_ore: None, reg_names: &[] };
        assert_eq!(issues_under(&cx, "bands[0]").len(), 1);
        assert_eq!(issues_under(&cx, "bands[1]").len(), 1);
        assert!(issues_under(&cx, "band_biomes[0]").is_empty());
        // a band biome with a bad name / colour / mob
        apply(&mut e, |d| rename_biome(d, 0, "Bad Name").into_iter().collect(), 10.0);
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].name"));
    }

    /// One frame of the biome editor over the editor's document.
    fn biomes_frame(ctx: &egui::Context, e: &Editor) {
        let doc = e.doc().clone();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let cx = Cx { cur: &doc, vanilla: &vanilla, issues: e.issues(), read_only: false, focus_ore: None, reg_names: &[] };
        crate::ui_pages::test_frame(ctx, |ui| {
            let mut ops = Vec::new();
            biomes(ui, &cx, &mut ops);
        });
    }

    #[test]
    fn a_new_biome_is_selected_and_its_name_field_focused() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let ctx = egui::Context::default();
        // two biomes already there and the first one selected
        for t in [0.0, 1.0] {
            let (op, _) = add_biome(e.doc(), &[]).unwrap();
            apply(&mut e, |_| vec![op], t);
        }
        biomes_frame(&ctx, &e);
        let sel_key = egui::Id::new("band-biome-sel");
        assert_eq!(ctx.data(|d| d.get_temp::<usize>(sel_key)), Some(0));
        assert!(ctx.memory(|m| m.focused()).is_none());
        // the Surface page's "New surface biome": the edit, then the editor is told
        let (op, name) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
        focus_new_biome(&ctx, &name);
        apply(&mut e, |_| vec![op], 2.0);
        biomes_frame(&ctx, &e);
        let at = e.cfg().gen.band_biomes.iter().position(|b| b.name == name).unwrap();
        assert_eq!(at, 2);
        assert_eq!(ctx.data(|d| d.get_temp::<usize>(sel_key)), Some(at), "the new biome is the selected one");
        assert!(ctx.memory(|m| m.focused()).is_some(), "the name field has the keyboard focus");
        assert!(ctx.data(|d| d.get_temp::<(String, u64)>(egui::Id::new(NEW_BIOME_KEY))).is_none(), "the request is used up");
    }

    #[test]
    fn a_new_biome_request_that_never_arrives_expires() {
        let e = Editor::new(WorldgenConfig::vanilla());
        let ctx = egui::Context::default();
        focus_new_biome(&ctx, "never_made");
        for _ in 0..=NEW_BIOME_PASSES + 2 {
            biomes_frame(&ctx, &e);
        }
        assert!(ctx.data(|d| d.get_temp::<(String, u64)>(egui::Id::new(NEW_BIOME_KEY))).is_none());
    }

    #[test]
    fn band_biomes_are_created_edited_renamed_and_removed() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, name) = add_biome(e.doc(), &[]).unwrap();
        assert_eq!(name, "band_biome");
        apply(&mut e, |_| vec![op], 0.0);
        apply(&mut e, |d| vec![add_rule(d, &name)], 5.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let b = &e.cfg().gen.band_biomes[0];
        assert_eq!((b.id, b.decorator.biome, b.title.as_str()), (40, 40, "Band Biome"));
        // a second one gets 41 and another name
        let (op, name2) = add_biome(e.doc(), &[]).unwrap();
        assert_eq!(name2, "band_biome_2");
        apply(&mut e, |_| vec![op], 10.0);
        assert_eq!(e.cfg().gen.band_biomes[1].id, 41);
        // every kind of the editor's class list is one the config accepts
        for (k, _) in KINDS {
            e.set("band_biomes[0].kind", json!(k), 20.0).unwrap();
        }
        // colours, climate, blocks, decimal counts, a mob
        apply(&mut e, |_| vec![Op::Set("band_biomes[0].colors.sky".into(), rgb_json([1, 2, 3]))], 30.0);
        e.set("band_biomes[0].temperature", json!(0.05), 31.0).unwrap();
        e.set("band_biomes[0].decorator.tree_attempts", json!(0.5), 32.0).unwrap();
        e.set("band_biomes[0].top_block", json!(80), 33.0).unwrap();
        apply(&mut e, |d| vec![add_spawn(d, 0, "water")], 34.0);
        e.set("band_biomes[0].spawns.water[0].name", json!("Squid"), 35.0).unwrap();
        let b = &e.cfg().gen.band_biomes[0];
        assert_eq!((b.colors.sky, b.temperature, b.decorator.tree_attempts, b.top_block), (0x010203, 0.05, 0.5, 80));
        // (a new biome starts with a squid; the added mob is the second)
        assert_eq!(b.spawns.water.len(), 2);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        apply(&mut e, |d| vec![remove_spawn(d, 0, "water", 0)], 36.0);
        assert_eq!(e.cfg().gen.band_biomes[0].spawns.water.len(), 1);
        // rename: the rule follows, one undo step
        apply(&mut e, |d| rename_biome(d, 0, "my_peaks").into_iter().collect(), 40.0);
        assert_eq!(e.cfg().gen.bands[0].biome, "my_peaks");
        assert_eq!(e.cfg().gen.band_biomes[0].name, "my_peaks");
        assert!(e.issues().is_empty());
        assert!(e.undo());
        assert_eq!(e.cfg().gen.bands[0].biome, "band_biome");
        // remove: the biome and its rules go together
        assert_eq!(rules_using(e.doc(), "band_biome"), 1);
        apply(&mut e, |d| remove_biome(d, 0).into_iter().collect(), 50.0);
        assert!(e.cfg().gen.bands.is_empty());
        assert_eq!(e.cfg().gen.band_biomes.len(), 1);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo());
        assert_eq!(e.cfg().gen.bands.len(), 1);
    }

    #[test]
    fn the_page_draws_with_the_presets_lists_and_a_broken_one() {
        let ctx = egui::Context::default();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let mut broken = preset("tall-mountains").unwrap();
        broken.gen.band_biomes[0].spawns.monsters[0].name = "Dragon".into();
        broken.gen.bands[1].biome = "nope".into();
        let docs = [crate::model::gen_value(&preset("tall-mountains").unwrap().gen), crate::model::gen_value(&broken.gen), vanilla.clone()];
        for (n, doc) in docs.iter().enumerate() {
            let issues = if n == 1 { broken.validate() } else { Vec::new() };
            assert!(n != 1 || !issues.is_empty());
            let cx = Cx { cur: doc, vanilla: &vanilla, issues: &issues, read_only: n == 2, focus_ore: None, reg_names: &[] };
            for _ in 0..2 {
                let mut ops = Vec::new();
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    rules(ui, &cx, &mut ops);
                    biomes(ui, &cx, &mut ops);
                });
                out.textures_delta.clear();
                assert!(ops.is_empty(), "{n}: {ops:?}");
            }
        }
    }

    // ---- Studio audit, slice A ----

    #[test]
    fn the_class_row_drives_the_class_generation_reads() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let doc = e.doc().clone();
        apply(&mut e, |_| add_biome(&doc, &[]).map(|(op, _)| op).into_iter().collect(), 0.0);
        assert_eq!(e.cfg().gen.band_biomes[0].decorator.kind, mc_worldgen_config::BiomeKind::StoneBeach);
        for (k, _) in KINDS {
            e.set("band_biomes[0].kind", json!(k), 10.0).unwrap();
            let b = &e.cfg().gen.band_biomes[0];
            assert_eq!(b.decorator.kind, b.kind, "{k}");
            assert_eq!(get(e.doc(), "band_biomes[0].decorator.kind"), get(e.doc(), "band_biomes[0].kind"), "{k}");
        }
        // one undo step takes both keys back
        e.set("band_biomes[0].kind", json!("taiga"), 100.0).unwrap();
        assert!(e.undo());
        let b = &e.cfg().gen.band_biomes[0];
        assert_eq!(b.decorator.kind, b.kind);
        // a pack saved before the row wrote both keys loads with the shown class
        let mut old = WorldgenConfig::vanilla();
        let mut b = BandBiome::frozen_peaks();
        b.kind = mc_worldgen_config::BiomeKind::Jungle;
        old.gen.band_biomes.push(b);
        assert_ne!(old.gen.band_biomes[0].decorator.kind, mc_worldgen_config::BiomeKind::Jungle);
        let loaded = Editor::new(old);
        assert_eq!(loaded.cfg().gen.band_biomes[0].decorator.kind, mc_worldgen_config::BiomeKind::Jungle);
        assert!(!loaded.dirty());
    }

    #[test]
    fn an_unmodified_config_and_every_preset_load_unchanged() {
        // vanilla biomes have no class entry, and the presets' own band biomes already agree: nothing is rewritten
        for id in mc_worldgen_config::preset_ids() {
            let cfg = preset(id).unwrap();
            let e = Editor::new(cfg.clone());
            assert_eq!(e.cfg().gen, cfg.gen, "{id}");
            assert_eq!(e.cfg().content_hash(), cfg.content_hash(), "{id}");
        }
        let v = WorldgenConfig::vanilla();
        assert_eq!(Editor::new(v.clone()).cfg().gen, v.gen);
    }

    #[test]
    fn a_new_surface_biome_starts_with_the_plains_decoration_and_can_be_treeless() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let doc = e.doc().clone();
        let (op, _) = crate::surface::add_surface_biome(&doc, &[]).unwrap();
        apply(&mut e, |_| vec![op], 0.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let g = &e.cfg().gen;
        let mut plains = g.decorators.iter().find(|d| d.biome == 1).unwrap().clone();
        plains.biome = g.band_biomes[0].id;
        assert_eq!(g.band_biomes[0].decorator, plains);
        assert!(plains.flower_attempts > 0.0 && plains.grass_attempts > 0.0 && plains.clay_patch_attempts > 0.0);
        // the band biome stays bare (its counts only gate the attempts of the column biome)
        let (bop, _) = add_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| vec![bop], 5.0);
        assert_eq!(e.cfg().gen.band_biomes[1].decorator.grass_attempts, 0.0);
        // the tree count takes the no-trees value and is a valid document
        e.set("band_biomes[0].decorator.tree_attempts", json!(NO_TREES), 10.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.cfg().gen.band_biomes[0].decorator.tree_attempts < 0.0);
        // ... and with the extra tree (+1 in one chunk in ten) the count stays at or under 0: no tree is attempted
        let n = mc_worldgen_config::decimal::draw_count(e.cfg().gen.band_biomes[0].decorator.tree_attempts, |_| 0) + 1;
        assert!(n <= 0, "{n}");
        assert!(count_tip("A tree attempt that lands in the band", true, true).contains("-999"));
        assert_eq!(count_tip("Flower attempts in the band (above 0 = they grow)", false, true), "Flower attempts per chunk (above 0 = they grow)");
        assert_eq!(count_tip("Flower attempts in the band (above 0 = they grow)", false, false), "Flower attempts in the band (above 0 = they grow)");
    }

    #[test]
    fn add_mob_uses_a_default_per_list_and_a_new_biome_has_a_squid() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let doc = e.doc().clone();
        apply(&mut e, |_| add_biome(&doc, &[]).map(|(op, _)| op).into_iter().collect(), 0.0);
        assert_eq!(e.cfg().gen.band_biomes[0].spawns.water.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Squid"]);
        let mut t = 1.0;
        for (list, name) in [("monsters", "Zombie"), ("creatures", "Pig"), ("ambient", "Bat"), ("water", "Squid")] {
            t += 1.0;
            apply(&mut e, |d| vec![add_spawn(d, 0, list)], t);
            let b = &e.cfg().gen.band_biomes[0];
            let l = match list {
                "monsters" => &b.spawns.monsters,
                "creatures" => &b.spawns.creatures,
                "ambient" => &b.spawns.ambient,
                _ => &b.spawns.water,
            };
            assert_eq!(l.last().unwrap().name, name, "{list}");
            // the added mob is valid in its list: one error would freeze every preview
            assert!(e.issues().is_empty(), "{list}: {:?}", e.issues());
        }
        // the size edits: a max never goes under the min, a min over the max takes the max along
        let entry = json!({"name": "Pig", "weight": 10, "min": 4, "max": 6});
        assert!(matches!(spawn_size_edit(&entry, "e", "max", json!(2), 4), Some(Op::Set(_, v)) if v == json!(4)));
        assert!(matches!(spawn_size_edit(&entry, "e", "max", json!(9), 4), Some(Op::Set(_, v)) if v == json!(9)));
        assert!(matches!(spawn_size_edit(&entry, "e", "min", json!(8), 1), Some(Op::Many(edits, _)) if edits.len() == 2 && edits[1].1 == json!(8)));
        assert!(matches!(spawn_size_edit(&entry, "e", "min", json!(3), 1), Some(Op::Set(_, v)) if v == json!(3)));
    }

    #[test]
    fn colours_from_climate_follow_the_climate() {
        use crate::atlas3d::climate_colors;
        // (the corner-blend maps or the jar's: either way a snowy climate is not a plains one, and a call is deterministic)
        let plains = climate_colors(0.8, 0.4);
        let snowy = climate_colors(0.0, 0.5);
        assert_ne!(plains, snowy);
        assert_eq!(plains, climate_colors(0.8, 0.4));
        // the tooltip no longer claims the rainfall picks the tint
        let src = include_str!("vertical.rs");
        assert!(!src.contains(concat!("it picks the vanilla grass", " and foliage tint")));
    }

    #[test]
    fn the_page_draws_a_surface_biome() {
        let ctx = egui::Context::default();
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let doc = e.doc().clone();
        apply(&mut e, |_| crate::surface::add_surface_biome(&doc, &[]).map(|(op, _)| op).into_iter().collect(), 0.0);
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let cx = Cx { cur: e.doc(), vanilla: &vanilla, issues: e.issues(), read_only: false, focus_ore: None, reg_names: &[] };
        let mut ops = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| biomes(ui, &cx, &mut ops));
        out.textures_delta.clear();
        assert!(ops.is_empty(), "{ops:?}");
    }

    #[test]
    fn caves_here_lists_the_carvers_naming_the_biome_and_writes_its_amounts() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| vec![op], 0.0);
        let id = e.cfg().gen.band_biomes[0].id as i64;
        assert!(carvers_naming(e.doc(), id).is_empty());
        // three extra carvers: one names the biome, one names it but is off, one carves everywhere (not listed)
        for (n, kind) in [mc_worldgen_config::ExtraKind::Caverns, mc_worldgen_config::ExtraKind::NoiseCaves, mc_worldgen_config::ExtraKind::Caverns].into_iter().enumerate() {
            let op = crate::caves_ui::add_extra_edit(e.doc(), kind, false);
            apply(&mut e, |_| vec![op], 1.0 + n as f64);
        }
        e.set("carvers.extra[0].biomes", json!([1, id]), 5.0).unwrap();
        e.set("carvers.extra[1].biomes", json!([id]), 6.0).unwrap();
        e.set("carvers.extra[1].enabled", json!(false), 7.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let named = carvers_naming(e.doc(), id);
        assert_eq!(named.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1]);
        assert!(named[1].1.ends_with("(off)") && !named[0].1.ends_with("(off)"), "{named:?}");
        assert_eq!(carvers_naming(e.doc(), 1).len(), 1, "plains is named by the first only");
        // the amounts and the ruins switch of the custom biome
        e.set("band_biomes[0].decorator.cave_amount", json!(0), 8.0).unwrap();
        e.set("band_biomes[0].decorator.ravine_amount", json!(2.5), 9.0).unwrap();
        apply(&mut e, |d| crate::decoration_ui::set_ruins(d, 0, true).into_iter().collect(), 10.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let d = &e.cfg().gen.band_biomes[0].decorator;
        assert_eq!((d.cave_amount, d.ravine_amount, d.surface_ruins), (Some(0.0), Some(2.5), Some(true)));
        assert_eq!(e.cfg().format(), 3);
        apply(&mut e, |d| crate::decoration_ui::set_ruins(d, 0, false).into_iter().collect(), 11.0);
        e.set("band_biomes[0].decorator.cave_amount", Value::Null, 12.0).unwrap();
        e.set("band_biomes[0].decorator.ravine_amount", Value::Null, 13.0).unwrap();
        let d = &e.cfg().gen.band_biomes[0].decorator;
        assert_eq!((d.cave_amount, d.ravine_amount, d.surface_ruins), (None, None, None));
        assert!(get(e.doc(), "band_biomes[0].decorator.surface_ruins").is_none());
        // the game carves what the editor wrote: the 3D view's key changes with an amount
        let before = crate::gen3d::Keys::of(1, &e.cfg().gen).carve;
        e.set("band_biomes[0].decorator.cave_amount", json!(2), 14.0).unwrap();
        assert_ne!(crate::gen3d::Keys::of(1, &e.cfg().gen).carve, before);
    }

    #[test]
    fn a_custom_biome_takes_its_own_lake_chances_and_an_empty_one_is_absent() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| vec![op], 0.0);
        for s in &crate::schema::BIOME_LAKE_ROWS {
            let field = s.pat.rsplit('.').next().unwrap();
            let path = format!("band_biomes[0].decorator.{field}");
            assert!(get(e.doc(), &path).is_none(), "unset = no key");
            e.set(&path, json!(0), 1.0).unwrap();
            assert!(e.issues().is_empty(), "{:?}", e.issues());
            e.set(&path, json!(2.5), 2.0).unwrap();
            assert!(e.issues().is_empty(), "{:?}", e.issues());
            e.set(&path, json!(2_000_000), 3.0).unwrap();
            assert!(!e.issues().is_empty(), "out of range is refused: {field}");
            e.set(&path, Value::Null, 4.0).unwrap();
            assert!(e.issues().is_empty(), "{:?}", e.issues());
            assert!(get(e.doc(), &path).is_none());
        }
        e.set("band_biomes[0].decorator.water_lake_chance", json!(0), 5.0).unwrap();
        assert_eq!(e.cfg().gen.band_biomes[0].decorator.water_lake_chance, Some(0.0));
    }

    #[test]
    fn new_biomes_start_with_greens_of_their_own() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        for k in 0..4 {
            let (op, _) = add_biome(e.doc(), &[]).unwrap();
            apply(&mut e, |_| vec![op], k as f64);
        }
        let greens: Vec<u32> = e.cfg().gen.band_biomes.iter().map(|b| b.colors.grass).collect();
        let mut distinct = greens.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), 4, "{greens:?}");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // ids 40..=49 all differ, and the cycle is by id
        let all: std::collections::BTreeSet<i64> = (40..50).map(|i| default_greens(i).0).collect();
        assert_eq!(all.len(), 10);
        assert_eq!(default_greens(40), default_greens(50));
    }
}
