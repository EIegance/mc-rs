//! The shaping toolkit rows of a surface biome (WG-F2): extra density terms (ridged and billow noise, a height curve, terraces, cliffs,
//! overhang, peak height), the blend radius and the surface rules, as plain numeric fields plus list editors for the curve points and the
//! rules. WG-F3 adds the graph editor of the height curve (`curve_ui`) and a height profile chart under every term (`profile`); the numeric rows stay. The edits are pure functions of the document (the tests run them through the real `Editor`
//! and the validator); the drawing only calls them. An optional part of the config is a key that is present or absent in the document, so
//! switching a part on writes its default object, switching it off takes the key away (one undo step each).

use egui::{self, Ui};
use serde_json::{json, Map, Value};

use crate::model::get;
use crate::profile::Term;
use crate::schema::Kind;
use crate::ui_pages::{control, Cx, Op};
use crate::vertical::{arr, field_row, issues_under, show_issues};

const SCALE: Kind = Kind::Float { lo: 16.0, hi: 4096.0, open_lo: false };
const AMPLITUDE: Kind = Kind::Float { lo: -512.0, hi: 512.0, open_lo: false };
const OCTAVES: Kind = Kind::Int { lo: 1, hi: 6 };
const UNIT: Kind = Kind::Float { lo: 0.0, hi: 1.0, open_lo: false };

/// The most surface rules a biome may have (the validator's limit).
const MAX_RULES: usize = mc_worldgen_config::MAX_SURFACE_RULES;
const MAX_POINTS: usize = mc_worldgen_config::MAX_CURVE_POINTS;

// ---------------------------------------------------------------------------------------------------------------------------------
// defaults

/// What switching a term on writes: a visible but moderate effect.
pub fn term_default(key: &str, cur: &Value) -> Option<Value> {
    Some(match key {
        "ridged" => json!({"scale": 128.0, "amplitude": 30.0, "octaves": 3}),
        "billow" => json!({"scale": 96.0, "amplitude": 20.0, "octaves": 2}),
        "height_curve" => curve_default("noise"),
        "terraces" => json!({"step": 8.0, "smoothness": 0.25}),
        "cliffs" => json!({"scale": 160.0, "height": 20.0, "threshold": 0.5, "sharpness": 0.8}),
        "overhang" => json!(0.5),
        "peak_height" => {
            let max = get(cur, "terrain.max_height").and_then(Value::as_i64).unwrap_or(128).max(128);
            let sea = get(cur, "terrain.sea_level").and_then(Value::as_i64).unwrap_or(63);
            json!((max.min(120.max(sea + 8))).max(sea + 8).min(max))
        }
        "blend_radius" => json!(48),
        _ => return None,
    })
}

/// The default height curve of an input: a noise curve that lifts the high half, or a y curve that stretches the layer from 60 to 100.
pub fn curve_default(input: &str) -> Value {
    if input == "y" {
        json!({"input": "y", "scale": 300.0, "octaves": 2, "points": [{"at": 60.0, "offset": 0.0}, {"at": 100.0, "offset": 20.0}]})
    } else {
        json!({"input": "noise", "scale": 300.0, "octaves": 2, "points": [{"at": -1.0, "offset": -10.0}, {"at": 0.0, "offset": 0.0}, {"at": 1.0, "offset": 40.0}]})
    }
}

/// A new surface rule: stone from y 100 up (an example the user edits).
pub fn rule_default() -> Value {
    json!({"top": 1, "filler": 1, "min_y": 100})
}

/// The keys of a surface rule that are conditions (a rule with none of them holds in every column the rules before it leave).
const RULE_CONDITIONS: [&str; 9] = ["min_y", "max_y", "min_slope", "max_slope", "min_depth", "max_depth", "noise", "ocean_distance", "distance"];

/// Whether a surface rule names no condition.
fn is_plain_rule(rule: &Value) -> bool {
    !RULE_CONDITIONS.iter().any(|k| rule.get(k).is_some())
}

/// The first surface rule of biome `sel` without a condition: what the biome's own top and filler blocks are, in the document (the biome itself has
/// no block data; its metadata lives in such a rule, studio UX audit 8).
pub fn plain_rule(cur: &Value, sel: usize) -> Option<usize> {
    arr(cur, &format!("band_biomes[{sel}].surface_rules")).iter().position(is_plain_rule)
}

/// The block data of the biome's own top (`top`) or filler block: the `top_meta` / `filler_meta` of its [`plain_rule`] (0 without one).
pub fn base_meta(cur: &Value, sel: usize, top: bool) -> i64 {
    let key = if top { "top_meta" } else { "filler_meta" };
    plain_rule(cur, sel).and_then(|i| get(cur, &format!("band_biomes[{sel}].surface_rules[{i}].{key}"))?.as_i64()).unwrap_or(0)
}

/// The edit that gives the biome's own top (`top`) or filler block the data `meta` (0..=15): the key of its plain rule is set (0 removes it), or
/// such a rule is appended with the biome's two blocks (nothing for 0, nothing when the list is full).
pub fn set_base_meta(cur: &Value, sel: usize, top: bool, meta: i64) -> Option<Op> {
    let key = if top { "top_meta" } else { "filler_meta" };
    let meta = meta.clamp(0, 15);
    let b = format!("band_biomes[{sel}]");
    if let Some(i) = plain_rule(cur, sel) {
        return set_key(cur, &format!("{b}.surface_rules[{i}]"), key, (meta != 0).then(|| json!(meta)));
    }
    if meta == 0 {
        return None;
    }
    let mut rules = get(cur, &format!("{b}.surface_rules")).and_then(Value::as_array).cloned().unwrap_or_default();
    if rules.len() >= MAX_RULES {
        return None;
    }
    let block = |k: &str| get(cur, &format!("{b}.{k}")).and_then(Value::as_i64).unwrap_or(0);
    rules.push(json!({"top": block("top_block"), "filler": block("filler_block"), key: meta}));
    let mut o = object_at(cur, &b)?;
    o.insert("surface_rules".into(), Value::Array(rules));
    Some(Op::Set(b, Value::Object(o)))
}

/// The data box after a block box: `data [0-15]` and, for a block with a named variant (3 with 1 = Coarse Dirt), its name. `Some(new)` when edited.
fn meta_box(ui: &mut Ui, meta: i64, block: i64) -> Option<i64> {
    let mut m = meta.clamp(0, 15) as i32;
    ui.label("data");
    let r = ui.add(egui::DragValue::new(&mut m).range(0..=15)).on_hover_text("Block data 0 to 15: the block's variant (dirt 3 with data 1 is Coarse Dirt; stained clay's data is its colour). 0 = none.");
    let full = crate::schema::block_name_meta(block, i64::from(m));
    if m != 0 && full != crate::schema::block_name(block) {
        ui.weak(full);
    }
    r.changed().then_some(i64::from(m))
}

/// A surface rule's block field with its data box beside it (`top` + `top_meta`): no tick box to find first; 0 removes the key.
#[allow(clippy::too_many_arguments)]
fn rule_block_row(ui: &mut Ui, cx: &Cx, label: &str, tip: &str, rp: &str, key: &str, meta_key: &str, ops: &mut Vec<Op>) {
    let path = format!("{rp}.{key}");
    let meta_path = format!("{rp}.{meta_key}");
    let Some(cur) = get(cx.cur, &path) else { return };
    let bad: Vec<_> = cx.issues.iter().filter(|p| p.path == path || p.path == meta_path).collect();
    ui.label(label).on_hover_text(tip);
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.horizontal(|ui| {
                if let Some(v) = control(ui, &path, Kind::Block, cur, !bad.is_empty()) {
                    ops.push(Op::Set(path.clone(), v));
                }
                let meta = get(cx.cur, &meta_path).and_then(Value::as_i64).unwrap_or(0);
                if let Some(m) = meta_box(ui, meta, cur.as_i64().unwrap_or(0)) {
                    ops.extend(set_key(cx.cur, rp, meta_key, (m != 0).then(|| json!(m))));
                }
            });
        });
        show_issues(ui, &bad);
    });
    ui.end_row();
}

/// A surface biome's own top (`top`) or filler block with its data box beside it, so coarse dirt (3 with 1) can be picked right there. The data is
/// kept in a surface rule with no conditions (appended when there is none); the line under the row says so.
pub(crate) fn own_block_row(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, top: bool, ops: &mut Vec<Op>) {
    let (label, tip, field) = if top {
        ("Top block", "The surface block where the terrain surface lies in the biome, unless a surface rule picks other blocks. The data box next to it picks a variant (3 with data 1 = Coarse Dirt).", "top_block")
    } else {
        ("Filler block", "The blocks under the top block, unless a surface rule picks other blocks. The data box next to it picks a variant.", "filler_block")
    };
    let path = format!("{p}.{field}");
    let Some(cur) = get(cx.cur, &path) else { return };
    let bad: Vec<_> = cx.issues.iter().filter(|i| i.path == path).collect();
    let plain = plain_rule(cx.cur, sel);
    ui.label(label).on_hover_text(tip);
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.horizontal(|ui| {
                if let Some(v) = control(ui, &path, Kind::Block, cur, !bad.is_empty()) {
                    ops.push(Op::Set(path.clone(), v));
                }
                if let Some(m) = meta_box(ui, base_meta(cx.cur, sel, top), cur.as_i64().unwrap_or(0)) {
                    ops.extend(set_base_meta(cx.cur, sel, top, m));
                }
            });
        });
        if let Some(i) = plain {
            let rule_block = get(cx.cur, &format!("{p}.surface_rules[{i}].{}", if top { "top" } else { "filler" })).and_then(Value::as_i64);
            if rule_block != cur.as_i64() {
                ui.weak(format!("Surface rule {} (no conditions) sets these blocks and wins over this one.", i + 1));
            } else if base_meta(cx.cur, sel, top) != 0 {
                ui.weak(format!("The data is kept in surface rule {} (no conditions).", i + 1));
            }
        }
        show_issues(ui, &bad);
    });
    ui.end_row();
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

fn object_at(cur: &Value, path: &str) -> Option<Map<String, Value>> {
    get(cur, path)?.as_object().cloned()
}

/// Switches the shaping object of band biome `idx` on (empty: nothing shaped yet) or off (the key leaves the biome).
pub fn set_shaping(cur: &Value, idx: usize, on: bool) -> Option<Op> {
    let path = format!("band_biomes[{idx}]");
    let mut b = object_at(cur, &path)?;
    if on {
        b.entry("shaping").or_insert(json!({}));
    } else {
        b.remove("shaping");
    }
    Some(Op::Set(path, Value::Object(b)))
}

/// Puts `value` at `key` of the object at `parent` (`Some`), or takes the key away (`None`).
pub fn set_key(cur: &Value, parent: &str, key: &str, value: Option<Value>) -> Option<Op> {
    let mut o = object_at(cur, parent)?;
    match value {
        Some(v) => o.insert(key.to_string(), v),
        None => o.remove(key),
    };
    Some(Op::Set(parent.to_string(), Value::Object(o)))
}

/// A term of biome `idx`'s shaping switched on (its default) or off.
pub fn set_term(cur: &Value, idx: usize, key: &str, on: bool) -> Option<Op> {
    set_key(cur, &format!("band_biomes[{idx}].shaping"), key, if on { Some(term_default(key, cur)?) } else { None })
}

/// The height curve's input switched, with the default points of the new input.
pub fn set_curve_input(cur: &Value, idx: usize, input: &str) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.height_curve");
    let old = object_at(cur, &path)?;
    if old.get("input").and_then(Value::as_str) == Some(input) {
        return None;
    }
    let mut new = curve_default(input);
    // (the noise's scale and octaves stay as they were)
    for k in ["scale", "octaves"] {
        if let Some(v) = old.get(k) {
            new[k] = v.clone();
        }
    }
    Some(Op::Set(path, new))
}

/// A point appended to the curve of biome `idx`: further along the input, at the last point's offset.
pub fn add_point(cur: &Value, idx: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.height_curve");
    let mut c = object_at(cur, &path)?;
    let mut pts = c.get("points")?.as_array()?.clone();
    if pts.len() >= MAX_POINTS {
        return None;
    }
    let noise = c.get("input").and_then(Value::as_str) != Some("y");
    let last = pts.last().cloned().unwrap_or(json!({"at": if noise { -1.0 } else { 60.0 }, "offset": 0.0}));
    let at = last["at"].as_f64().unwrap_or(0.0);
    let next = if noise { (at + 0.25).min(1.0) } else { at + 20.0 };
    if pts.last().is_some() && next <= at {
        return None;
    }
    pts.push(json!({"at": next, "offset": last["offset"]}));
    c.insert("points".into(), Value::Array(pts));
    Some(Op::Set(path, Value::Object(c)))
}

/// Point `i` of the curve removed.
pub fn remove_point(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.height_curve");
    let mut c = object_at(cur, &path)?;
    let mut pts = c.get("points")?.as_array()?.clone();
    if i >= pts.len() {
        return None;
    }
    pts.remove(i);
    c.insert("points".into(), Value::Array(pts));
    Some(Op::Set(path, Value::Object(c)))
}

/// A rule appended to the surface rules of biome `idx`.
pub fn add_rule(cur: &Value, idx: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}].surface_rules");
    let mut rules = get(cur, &path).and_then(Value::as_array).cloned().unwrap_or_default();
    if rules.len() >= MAX_RULES {
        return None;
    }
    rules.push(rule_default());
    // (the key is absent while there are no rules: the biome is rewritten whole)
    let mut b = object_at(cur, &format!("band_biomes[{idx}]"))?;
    b.insert("surface_rules".into(), Value::Array(rules));
    Some(Op::Set(format!("band_biomes[{idx}]"), Value::Object(b)))
}

/// Rule `i` removed (the key leaves the biome with the last rule).
pub fn remove_rule(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    let mut b = object_at(cur, &format!("band_biomes[{idx}]"))?;
    let mut rules = b.get("surface_rules")?.as_array()?.clone();
    if i >= rules.len() {
        return None;
    }
    rules.remove(i);
    if rules.is_empty() {
        b.remove("surface_rules");
    } else {
        b.insert("surface_rules".into(), Value::Array(rules));
    }
    Some(Op::Set(format!("band_biomes[{idx}]"), Value::Object(b)))
}

/// Rule `i` moved up (`-1`) or down (`1`): the order decides which rule wins.
pub fn move_rule(cur: &Value, idx: usize, i: usize, delta: i32) -> Option<Op> {
    let path = format!("band_biomes[{idx}].surface_rules");
    let mut rules = get(cur, &path)?.as_array()?.clone();
    let j = i as i64 + delta as i64;
    if i >= rules.len() || j < 0 || j as usize >= rules.len() {
        return None;
    }
    rules.swap(i, j as usize);
    Some(Op::Set(path, Value::Array(rules)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing (rows of the biome editor's grid)

fn switch_row(ui: &mut Ui, cx: &Cx, label: &str, tip: &str, on: bool, then: impl FnOnce(bool) -> Option<Op>, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    ui.vertical(|ui| {
        let mut now = on;
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, if on { "on" } else { "off" })).on_hover_text(tip).changed() {
            ops.extend(then(now));
        }
    });
    ui.end_row();
}

/// An optional number of an object: a checkbox (present or not) and the number.
#[allow(clippy::too_many_arguments)]
fn opt_row(ui: &mut Ui, cx: &Cx, label: &str, tip: &str, parent: &str, key: &str, kind: Kind, default: Value, ops: &mut Vec<Op>) {
    let path = format!("{parent}.{key}");
    let cur = get(cx.cur, &path);
    let bad = cx.issues.iter().any(|p| p.path == path);
    let full = crate::schema::loose_tip(label, tip, kind, None);
    ui.label(label).on_hover_text(&full);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let mut on = cur.is_some();
            if ui.checkbox(&mut on, "").on_hover_text(&full).changed() {
                ops.extend(set_key(cx.cur, parent, key, on.then(|| default.clone())));
            }
            if let Some(v) = cur {
                if let Some(n) = control(ui, &path, kind, v, bad) {
                    ops.push(Op::Set(path.clone(), n));
                }
                crate::ui_pages::unit_text(ui, label, kind);
            }
        });
    });
    ui.end_row();
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the height limit a peak needs (WG-TALL-320)

/// `(peak, have, need)` of band biome `sel` when its peak height cannot stand under the config's `terrain.max_height` (the grid fades out over
/// its top `terrain.top_blend` cells), else `None`. `need` can be above 512 (no world is that tall).
pub fn peak_need(cur: &Value, sel: usize) -> Option<(i64, i64, i64)> {
    let peak = get(cur, &format!("band_biomes[{sel}].shaping.peak_height"))?.as_i64()?;
    let have = get(cur, "terrain.max_height").and_then(Value::as_i64).unwrap_or(128);
    let blend = get(cur, "terrain.top_blend").and_then(Value::as_i64).unwrap_or(4);
    let need = mc_worldgen_config::height::height_for_peak(peak.clamp(0, 4096) as i32, blend.clamp(0, 32) as i32) as i64;
    (need > have).then_some((peak, have, need))
}

/// The one-click fix: the height limit that lets the peak stand (`None` when no world is that tall).
pub fn raise_height_limit(cur: &Value, sel: usize) -> Option<Op> {
    let (_, _, need) = peak_need(cur, sel)?;
    (need <= mc_worldgen_config::height::MAX_TERRAIN_HEIGHT as i64).then(|| Op::Set("terrain.max_height".into(), json!(need)))
}

/// The warning under the peak field when the height limit is too low, with the button that raises the limit.
fn height_fix_row(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let Some((peak, have, need)) = peak_need(cx.cur, sel) else { return };
    ui.label("   Height limit").on_hover_text("The config's terrain height limit (Terrain page).");
    ui.vertical(|ui| {
        let warn = ui.visuals().warn_fg_color;
        match raise_height_limit(cx.cur, sel) {
            Some(op) => {
                ui.colored_label(warn, format!("Needs a terrain height limit of at least {need} for y {peak} (it is {have})."));
                if ui.add_enabled(!cx.read_only, egui::Button::new(format!("Raise the height limit to {need}"))).on_hover_text("Sets Terrain > Terrain height limit. A world above y 256 must be a tall world (the Upgrade button of an opened world).").clicked() {
                    ops.push(op);
                }
            }
            None => {
                let top = mc_worldgen_config::height::ground_limit(mc_worldgen_config::height::MAX_TERRAIN_HEIGHT, blend_cells(cx.cur));
                ui.colored_label(warn, format!("No world is tall enough for y {peak}: the highest peak that fits is y {top}."));
            }
        }
    });
    ui.end_row();
}

/// The config's `terrain.top_blend` (cells of 8 blocks the grid fades out over).
fn blend_cells(cur: &Value) -> i32 {
    get(cur, "terrain.top_blend").and_then(Value::as_i64).unwrap_or(4).clamp(0, 32) as i32
}

/// A chart row: the height profile of the biome with `term` (WG-F3), made by the real generator.
fn profile_row(ui: &mut Ui, label: &str, tip: &str, biome: &Value, term: Term) {
    let Some(id) = biome.get("id").and_then(Value::as_i64) else { return };
    ui.label(label).on_hover_text(tip);
    ui.vertical(|ui| crate::profile::chart(ui, id, term));
    ui.end_row();
}

const PEAK_TIP: &str = "The y the biome's crests reach (the biome is lifted and its relief grown until they do; the highest crest of a big area is up to a fifth above it, a small preview area stays below it). Needs a terrain height limit above it: the ground thins out over the top 32 blocks of the limit.";
const PEAK_Y_TIP: &str = "From the sea level + 8 up to the terrain height limit (Terrain page, 'Terrain height limit', up to 512). The ground thins out over the top 32 blocks of that limit: y 320 needs a limit of at least 352, y 480 is the highest that fits the tallest world (-128..512). The game needs a tall world for anything above y 256.";
const PROFILE_TIP: &str = "The ground this biome makes along a 512 block line, made by the world generator itself with the biome over the whole stretch (no neighbours). Grey: the biome without any term; green: with this term alone.";

/// The rows of the shaping toolkit of band biome `sel` (`p` = `band_biomes[sel]`, `biome` its object).
pub fn rows(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, biome: &Value, ops: &mut Vec<Op>) {
    let sp = format!("{p}.shaping");
    let shaping = biome.get("shaping");
    switch_row(
        ui,
        cx,
        "Shaping toolkit",
        "Extra terrain terms for this surface biome: ridged and billow noise, a height curve, terraces, cliffs, overhang, a peak height and a wide blend radius. Off = the terrain WG-F1 makes.",
        shaping.is_some(),
        |on| set_shaping(cx.cur, sel, on),
        ops,
    );
    if shaping.is_some() {
        let has = |k: &str| shaping.and_then(|s| s.get(k)).is_some();
        profile_row(ui, "Profile (all terms)", "The ground this biome makes along a 512 block line with every term on, made by the world generator itself with the biome over the whole stretch. Grey: the biome without any term.", biome, Term::All);
        for (key, label, tip) in [
            ("ridged", "Ridged noise", "Sharp crests: (1 - |noise|) squared, 0 to 1, times the amplitude, added to the ground height. Scale = wavelength of the largest feature."),
            ("billow", "Billow noise", "Rounded humps: |noise|, 0 to 1, times the amplitude, added to the ground height."),
        ] {
            switch_row(ui, cx, label, tip, has(key), |on| set_term(cx.cur, sel, key, on), ops);
            if has(key) {
                field_row(ui, cx, "   Scale (blocks)", "Wavelength of the largest feature (16 to 4096); each further octave halves it.", &format!("{sp}.{key}.scale"), SCALE, ops);
                field_row(ui, cx, "   Amplitude (blocks)", "How far the term moves the ground at full strength (negative digs).", &format!("{sp}.{key}.amplitude"), AMPLITUDE, ops);
                field_row(ui, cx, "   Octaves", "1 to 6 layers of noise.", &format!("{sp}.{key}.octaves"), OCTAVES, ops);
                profile_row(ui, "   Profile", PROFILE_TIP, biome, Term::Only(if key == "ridged" { "ridged" } else { "billow" }));
            }
        }
        switch_row(
            ui,
            cx,
            "Height curve",
            "Maps an input to a height offset with a piecewise-linear curve. Input noise: noise (-1 to 1) -> blocks the ground moves. Input y: y -> blocks the world is shifted up at that height (a steep part stretches the layer; slopes must stay under 1).",
            has("height_curve"),
            |on| set_term(cx.cur, sel, "height_curve", on),
            ops,
        );
        if has("height_curve") {
            curve_rows(ui, cx, sel, &format!("{sp}.height_curve"), ops);
            profile_row(ui, "   Profile", PROFILE_TIP, biome, Term::Only("height_curve"));
        }
        switch_row(ui, cx, "Terraces", "The ground height is snapped to steps; the terrain's own noise is damped on the treads.", has("terraces"), |on| set_term(cx.cur, sel, "terraces", on), ops);
        if has("terraces") {
            field_row(ui, cx, "   Step height", "Blocks per step (2 to 64).", &format!("{sp}.terraces.step"), Kind::Float { lo: 2.0, hi: 64.0, open_lo: false }, ops);
            field_row(ui, cx, "   Smoothness", "0 = flat treads and sheer risers, 1 = no terracing left; also how much terrain noise survives on the treads.", &format!("{sp}.terraces.smoothness"), UNIT, ops);
            profile_row(ui, "   Profile", PROFILE_TIP, biome, Term::Only("terraces"));
        }
        switch_row(ui, cx, "Cliffs", "Along the contours of a noise the ground steps by a height; the sharper, the steeper the face.", has("cliffs"), |on| set_term(cx.cur, sel, "cliffs", on), ops);
        if has("cliffs") {
            field_row(ui, cx, "   Scale (blocks)", "Wavelength of the cliff noise (16 to 4096).", &format!("{sp}.cliffs.scale"), SCALE, ops);
            field_row(ui, cx, "   Step height", "How high the cliff is (blocks, negative = a drop).", &format!("{sp}.cliffs.height"), Kind::Float { lo: -256.0, hi: 256.0, open_lo: false }, ops);
            field_row(ui, cx, "   Threshold", "The noise level (0 to 1) where the cliff lies; 0.5 puts half the land on each level.", &format!("{sp}.cliffs.threshold"), UNIT, ops);
            field_row(ui, cx, "   Sharpness", "0 = a gentle slope, 1 = a sheer face.", &format!("{sp}.cliffs.sharpness"), UNIT, ops);
            profile_row(ui, "   Profile", PROFILE_TIP, biome, Term::Only("cliffs"));
        }
        switch_row(ui, cx, "Overhang", "Strengthens the positive part of the 3D terrain noise: ledges, arches and floating bits grow.", has("overhang"), |on| set_term(cx.cur, sel, "overhang", on), ops);
        if has("overhang") {
            field_row(ui, cx, "   Amount", "0 = vanilla, 2 = very strong (0 to 2).", &format!("{sp}.overhang"), Kind::Float { lo: 0.0, hi: 2.0, open_lo: false }, ops);
        }
        switch_row(ui, cx, "Peak height", PEAK_TIP, has("peak_height"), |on| set_term(cx.cur, sel, "peak_height", on), ops);
        if has("peak_height") {
            field_row(ui, cx, "   Peak y", PEAK_Y_TIP, &format!("{sp}.peak_height"), Kind::Int { lo: 0, hi: 2048 }, ops);
            height_fix_row(ui, cx, sel, ops);
            profile_row(ui, "   Profile", PROFILE_TIP, biome, Term::Only("peak_height"));
        }
        switch_row(
            ui,
            cx,
            "Wide blend",
            "The ground blends with the neighbouring biomes over this many blocks (vanilla +-8) instead of ending in a wall. Both sides of an edge see each other over the wider radius.",
            has("blend_radius"),
            |on| set_term(cx.cur, sel, "blend_radius", on),
            ops,
        );
        if has("blend_radius") {
            field_row(ui, cx, "   Radius (blocks)", "9 to 64 (8 or less is the vanilla kernel).", &format!("{sp}.blend_radius"), Kind::Int { lo: 0, hi: 64 }, ops);
        }
    }
    crate::interior_ui::rows(ui, cx, sel, biome, ops);
    rule_rows(ui, cx, sel, p, biome, ops);
}

fn curve_rows(ui: &mut Ui, cx: &Cx, sel: usize, cp: &str, ops: &mut Vec<Op>) {
    let input = get(cx.cur, &format!("{cp}.input")).and_then(Value::as_str).unwrap_or("noise").to_string();
    ui.label("   Input");
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            if let Some(v) = control(ui, &format!("{cp}.input"), Kind::Choice(&[("noise", "Noise (-1 to 1)"), ("y", "Height (y)")]), &json!(input), false) {
                if let Some(op) = v.as_str().and_then(|s| set_curve_input(cx.cur, sel, s)) {
                    ops.push(op);
                }
            }
        });
    });
    ui.end_row();
    if input == "noise" {
        field_row(ui, cx, "   Noise scale", "Wavelength of the largest feature of the curve's noise (16 to 4096).", &format!("{cp}.scale"), SCALE, ops);
        field_row(ui, cx, "   Noise octaves", "1 to 6.", &format!("{cp}.octaves"), OCTAVES, ops);
    }
    ui.label("   Graph").on_hover_text("Drag the points; double-click empty space to add one, double-click a point to remove it. The numbers below are the same values.");
    ui.vertical(|ui| crate::curve_ui::graph(ui, cx, sel, ops));
    ui.end_row();
    ui.label("   Points").on_hover_text("In increasing order of the input; flat beyond the first and last point.");
    ui.vertical(|ui| {
        let n = arr(cx.cur, &format!("{cp}.points")).len();
        let (in_kind, in_name) = if input == "noise" { (Kind::Float { lo: -1.0, hi: 1.0, open_lo: false }, "noise") } else { (Kind::Float { lo: -2048.0, hi: 2048.0, open_lo: false }, "y") };
        for i in 0..n {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    for (name, key, kind) in [(in_name, "at", in_kind), ("offset", "offset", AMPLITUDE)] {
                        let path = format!("{cp}.points[{i}].{key}");
                        ui.weak(name);
                        let bad = cx.issues.iter().any(|p| p.path == path);
                        if let Some(cur) = get(cx.cur, &path) {
                            if let Some(v) = control(ui, &path, kind, cur, bad) {
                                ops.push(Op::Set(path, v));
                            }
                        }
                    }
                    if ui.small_button("x").on_hover_text("Remove this point").clicked() {
                        ops.extend(remove_point(cx.cur, sel, i));
                    }
                });
            });
            show_issues(ui, &issues_under(cx, &format!("{cp}.points[{i}]")));
        }
        if ui.add_enabled(!cx.read_only && n < MAX_POINTS, egui::Button::new("Add a point")).clicked() {
            ops.extend(add_point(cx.cur, sel));
        }
        show_issues(ui, &cx.issues.iter().filter(|p| p.path == format!("{cp}.points")).collect::<Vec<_>>());
    });
    ui.end_row();
}

pub(crate) fn rule_rows(ui: &mut Ui, cx: &Cx, sel: usize, p: &str, biome: &Value, ops: &mut Vec<Op>) {
    let rules = biome.get("surface_rules").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    ui.label("Surface rules").on_hover_text("Ordered rules for the top and filler blocks of this biome's ground. The first rule whose conditions all hold wins; none = the biome's own blocks.");
    ui.vertical(|ui| {
        if rules.is_empty() {
            ui.weak("None: the biome's own top and filler blocks.");
        }
        crate::gradient::rules_bar(ui, cx, sel, ops);
        for (i, rule) in rules.iter().enumerate() {
            let rp = format!("{p}.surface_rules[{i}]");
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("Rule {}", i + 1));
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("Up").small()).on_hover_text("Tried earlier").clicked() {
                            ops.extend(move_rule(cx.cur, sel, i, -1));
                        }
                        if ui.add_enabled(i + 1 < rules.len(), egui::Button::new("Down").small()).on_hover_text("Tried later").clicked() {
                            ops.extend(move_rule(cx.cur, sel, i, 1));
                        }
                        if ui.small_button("Remove").clicked() {
                            ops.extend(remove_rule(cx.cur, sel, i));
                        }
                    });
                });
                egui::Grid::new(("rule-grid", sel, i)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    rule_block_row(ui, cx, "Top block", "The surface block where the rule holds. The data box next to it picks a variant (3 with data 1 = Coarse Dirt).", &rp, "top", "top_meta", ops);
                    rule_block_row(ui, cx, "Filler block", "The blocks under it. The data box next to it picks a variant.", &rp, "filler", "filler_meta", ops);
                    opt_row(ui, cx, "From y", "The surface block is at or above this altitude.", &rp, "min_y", Kind::Int { lo: -2048, hi: 4096 }, json!(100), ops);
                    opt_row(ui, cx, "Up to y", "The surface block is at or below this altitude.", &rp, "max_y", Kind::Int { lo: -2048, hi: 4096 }, json!(120), ops);
                    opt_row(ui, cx, "Slope from", "Blocks of height per block of distance (the larger difference to the neighbouring columns); at least.", &rp, "min_slope", Kind::Float { lo: 0.0, hi: 16.0, open_lo: false }, json!(1.0), ops);
                    opt_row(ui, cx, "Slope up to", "At most.", &rp, "max_slope", Kind::Float { lo: 0.0, hi: 16.0, open_lo: false }, json!(1.0), ops);
                    opt_row(ui, cx, "Depth from", "Blocks the surface lies under the sea level (0 on land); at least.", &rp, "min_depth", Kind::Int { lo: 0, hi: 512 }, json!(1), ops);
                    opt_row(ui, cx, "Depth up to", "At most.", &rp, "max_depth", Kind::Int { lo: 0, hi: 512 }, json!(8), ops);
                    opt_row(ui, cx, "Blend width", "Instead of a hard line at 'From y' / 'Up to y', the rule holds in a growing share of the columns across a band this many blocks wide (centred on the line), so this block and the next one mix. Deterministic per world.", &rp, "y_blend", Kind::Float { lo: 1.0, hi: 64.0, open_lo: false }, json!(8.0), ops);
                    ui.label("Altitude jitter").on_hover_text("A noise that raises and lowers the altitude lines of this rule by up to the amplitude, so a snow line is ragged instead of level.");
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            let mut on = rule.get("y_jitter").is_some();
                            if ui.checkbox(&mut on, "").changed() {
                                ops.extend(set_key(cx.cur, &rp, "y_jitter", on.then(|| json!({"scale": 64.0, "amplitude": 8.0, "octaves": 2}))));
                            }
                        });
                    });
                    ui.end_row();
                    if rule.get("y_jitter").is_some() {
                        field_row(ui, cx, "   Scale (blocks)", "Wavelength of the largest wobble (4 to 4096).", &format!("{rp}.y_jitter.scale"), Kind::Float { lo: 4.0, hi: 4096.0, open_lo: false }, ops);
                        field_row(ui, cx, "   Amplitude (blocks)", "How far the lines move, up or down.", &format!("{rp}.y_jitter.amplitude"), Kind::Float { lo: -512.0, hi: 512.0, open_lo: false }, ops);
                        field_row(ui, cx, "   Octaves", "1 to 6.", &format!("{rp}.y_jitter.octaves"), OCTAVES, ops);
                    }
                    {
                        // (the names of the pair, with the metadata: top block 3 with metadata 1 is coarse dirt)
                        let n = |k: &str| rule.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
                        ui.label("Blocks");
                        ui.weak(format!("{} over {}", crate::schema::block_name_meta(n("top"), n("top_meta")), crate::schema::block_name_meta(n("filler"), n("filler_meta"))));
                        ui.end_row();
                    }
                    opt_row(ui, cx, "Filler thickness", "How many filler blocks lie under the top (1 to 32), instead of the column's natural depth.", &rp, "depth", Kind::Int { lo: 1, hi: 32 }, json!(3), ops);
                    opt_row(ui, cx, "Snow layer", "Put a layer of snow on the surface block.", &rp, "snow_layer", Kind::Bool, json!(true), ops);
                    ui.label("Noise").on_hover_text("A noise threshold: holds where the noise (-1 to 1) is above (or below) the threshold, in patches of the given size.");
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            let mut on = rule.get("noise").is_some();
                            if ui.checkbox(&mut on, "").changed() {
                                ops.extend(set_key(cx.cur, &rp, "noise", on.then(|| json!({"scale": 48.0, "octaves": 2, "threshold": 0.0, "above": true}))));
                            }
                        });
                    });
                    ui.end_row();
                    if rule.get("noise").is_some() {
                        field_row(ui, cx, "   Scale (blocks)", "Wavelength of the largest patch (4 to 4096).", &format!("{rp}.noise.scale"), Kind::Float { lo: 4.0, hi: 4096.0, open_lo: false }, ops);
                        field_row(ui, cx, "   Octaves", "1 to 6.", &format!("{rp}.noise.octaves"), OCTAVES, ops);
                        field_row(ui, cx, "   Threshold", "-1 to 1.", &format!("{rp}.noise.threshold"), Kind::Float { lo: -1.0, hi: 1.0, open_lo: false }, ops);
                        field_row(ui, cx, "   Holds above", "On: where the noise is at or above the threshold; off: below it.", &format!("{rp}.noise.above"), Kind::Bool, ops);
                    }
                });
                show_issues(ui, &issues_under(cx, &rp));
            });
        }
        if ui.add_enabled(!cx.read_only && rules.len() < MAX_RULES, egui::Button::new("Add a rule")).clicked() {
            ops.extend(add_rule(cx.cur, sel));
        }
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::WorldgenConfig;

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

    const TERMS: [&str; 8] = ["ridged", "billow", "height_curve", "terraces", "cliffs", "overhang", "peak_height", "blend_radius"];

    #[test]
    fn every_term_switches_on_with_a_valid_default_and_off_again() {
        let mut e = editor();
        apply(&mut e, |d| set_shaping(d, 0, true), 1.0);
        assert!(e.cfg().gen.band_biomes[0].shaping.as_ref().is_some_and(|s| !s.has_terms()));
        valid(&e);
        let mut t = 2.0;
        for key in TERMS {
            apply(&mut e, |d| set_term(d, 0, key, true), t);
            t += 10.0;
            valid(&e);
            assert!(e.doc()["band_biomes"][0]["shaping"].get(key).is_some(), "{key}");
        }
        let s = e.cfg().gen.band_biomes[0].shaping.clone().unwrap();
        assert!(s.has_terms() && s.ridged.is_some() && s.height_curve.is_some() && s.blend_radius == Some(48) && s.peak_height == Some(120));
        // each one comes out again
        for key in TERMS {
            apply(&mut e, |d| set_term(d, 0, key, false), t);
            t += 10.0;
            assert!(e.doc()["band_biomes"][0]["shaping"].get(key).is_none(), "{key}");
        }
        apply(&mut e, |d| set_shaping(d, 0, false), t);
        assert!(e.cfg().gen.band_biomes[0].shaping.is_none());
        assert!(e.doc()["band_biomes"][0].get("shaping").is_none());
        valid(&e);
        assert!(term_default("nonsense", e.doc()).is_none());
    }

    #[test]
    fn the_peak_default_follows_the_config_and_numbers_are_edited_through_their_paths() {
        let mut e = editor();
        e.set("terrain.max_height", json!(256), 1.0).unwrap();
        apply(&mut e, |d| set_shaping(d, 0, true), 2.0);
        apply(&mut e, |d| set_term(d, 0, "peak_height", true), 3.0);
        valid(&e);
        e.set("band_biomes[0].shaping.peak_height", json!(250), 4.0).unwrap();
        valid(&e);
        e.set("band_biomes[0].shaping.peak_height", json!(300), 5.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].shaping.peak_height"));
        apply(&mut e, |d| set_term(d, 0, "ridged", true), 6.0);
        e.set("band_biomes[0].shaping.peak_height", json!(120), 7.0).unwrap();
        e.set("band_biomes[0].shaping.ridged.amplitude", json!(-80.5), 8.0).unwrap();
        e.set("band_biomes[0].shaping.ridged.octaves", json!(5), 9.0).unwrap();
        let r = e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().ridged.unwrap();
        assert_eq!((r.amplitude, r.octaves), (-80.5, 5));
        valid(&e);
    }

    /// WG-TALL-320: a peak at y 320 in a default-height config asks for a limit of 352, and the one-click fix makes the config valid.
    #[test]
    fn a_peak_above_the_height_limit_offers_the_fix() {
        let mut e = editor();
        apply(&mut e, |d| set_shaping(d, 0, true), 1.0);
        apply(&mut e, |d| set_term(d, 0, "peak_height", true), 2.0);
        // (the default peak 120 stands in the top 32 blocks of a vanilla column: the grid fades it out)
        assert_eq!(peak_need(e.doc(), 0), Some((120, 128, 160)));
        e.set("band_biomes[0].shaping.peak_height", json!(320), 3.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].shaping.peak_height" && i.message.contains("352")), "{:?}", e.issues());
        assert_eq!(peak_need(e.doc(), 0), Some((320, 128, 352)));
        apply(&mut e, |d| raise_height_limit(d, 0), 4.0);
        valid(&e);
        assert_eq!(e.cfg().gen.terrain.max_height, 352);
        assert_eq!(peak_need(e.doc(), 0), None);
        // a peak no world holds has no fix
        e.set("terrain.max_height", json!(512), 5.0).unwrap();
        e.set("band_biomes[0].shaping.peak_height", json!(500), 6.0).unwrap();
        assert_eq!(peak_need(e.doc(), 0).map(|n| n.2), Some(544));
        assert!(raise_height_limit(e.doc(), 0).is_none());
        // 480 is the highest that fits the tallest world
        e.set("band_biomes[0].shaping.peak_height", json!(480), 7.0).unwrap();
        assert_eq!(peak_need(e.doc(), 0), None);
        valid(&e);
    }

    #[test]
    fn curve_points_are_added_removed_and_the_input_switched() {
        let mut e = editor();
        apply(&mut e, |d| set_shaping(d, 0, true), 1.0);
        apply(&mut e, |d| set_term(d, 0, "height_curve", true), 2.0);
        let pts = |e: &Editor| e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().height_curve.as_ref().unwrap().points.len();
        assert_eq!(pts(&e), 3);
        // the noise range ends at 1: a point there leaves no room for another
        assert!(add_point(e.doc(), 0).is_none());
        apply(&mut e, |d| remove_point(d, 0, 2), 3.0);
        apply(&mut e, |d| add_point(d, 0), 4.0);
        assert_eq!(pts(&e), 3);
        valid(&e);
        // switching to a y curve gives its default points and keeps the noise settings
        e.set("band_biomes[0].shaping.height_curve.scale", json!(500.0), 5.0).unwrap();
        apply(&mut e, |d| set_curve_input(d, 0, "y"), 6.0);
        let hc = e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().height_curve.clone().unwrap();
        assert_eq!((hc.input, hc.points.len(), hc.scale), (mc_worldgen_config::CurveInput::Y, 2, 500.0));
        valid(&e);
        apply(&mut e, |d| add_point(d, 0), 7.0);
        assert_eq!(pts(&e), 3);
        valid(&e);
        // a steep y curve is reported at the segment
        e.set("band_biomes[0].shaping.height_curve.points[1].offset", json!(90.0), 8.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].shaping.height_curve.points[1].offset"));
        assert!(set_curve_input(e.doc(), 0, "y").is_none(), "no change, no edit");
        // out of range indexes do nothing
        assert!(remove_point(e.doc(), 0, 9).is_none());
        for _ in 0..20 {
            if let Some(op) = add_point(e.doc(), 0) {
                apply(&mut e, |_| Some(op), 9.0);
            }
        }
        assert_eq!(pts(&e), mc_worldgen_config::MAX_CURVE_POINTS);
    }

    #[test]
    fn surface_rules_are_added_ordered_edited_and_removed() {
        let mut e = editor();
        apply(&mut e, |d| add_rule(d, 0), 1.0);
        apply(&mut e, |d| add_rule(d, 0), 2.0);
        valid(&e);
        e.set("band_biomes[0].surface_rules[1].top", json!(13), 3.0).unwrap();
        e.set("band_biomes[0].surface_rules[1].min_y", json!(60), 4.0).unwrap();
        let tops = |e: &Editor| e.cfg().gen.band_biomes[0].surface_rules.iter().map(|r| r.top).collect::<Vec<_>>();
        assert_eq!(tops(&e), [1, 13]);
        apply(&mut e, |d| move_rule(d, 0, 1, -1), 5.0);
        assert_eq!(tops(&e), [13, 1]);
        assert!(move_rule(e.doc(), 0, 0, -1).is_none() && move_rule(e.doc(), 0, 1, 1).is_none());
        // an optional condition: on with its default, off again
        let rp = "band_biomes[0].surface_rules[0]";
        apply(&mut e, |d| set_key(d, rp, "max_slope", Some(json!(1.0))), 6.0);
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].max_slope, Some(1.0));
        apply(&mut e, |d| set_key(d, rp, "noise", Some(json!({"scale": 48.0, "octaves": 2, "threshold": 0.0, "above": true}))), 7.0);
        e.set(&format!("{rp}.noise.threshold"), json!(0.25), 8.0).unwrap();
        e.set(&format!("{rp}.noise.above"), json!(false), 9.0).unwrap();
        let n = e.cfg().gen.band_biomes[0].surface_rules[0].noise.unwrap();
        assert_eq!((n.threshold, n.above), (0.25, false));
        valid(&e);
        apply(&mut e, |d| set_key(d, rp, "max_slope", None), 10.0);
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].max_slope, None);
        // a bad block is reported at the field
        e.set(&format!("{rp}.top"), json!(0), 11.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == format!("{rp}.top")));
        e.set(&format!("{rp}.top"), json!(12), 12.0).unwrap();
        // removing: the key leaves the biome with the last rule
        apply(&mut e, |d| remove_rule(d, 0, 0), 13.0);
        assert_eq!(tops(&e), [1]);
        apply(&mut e, |d| remove_rule(d, 0, 0), 14.0);
        assert!(e.doc()["band_biomes"][0].get("surface_rules").is_none());
        assert!(remove_rule(e.doc(), 0, 0).is_none());
        valid(&e);
        // the limit
        for i in 0..20 {
            if let Some(op) = add_rule(e.doc(), 0) {
                apply(&mut e, |_| Some(op), 20.0 + i as f64);
            }
        }
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules.len(), MAX_RULES);
        valid(&e);
    }

    #[test]
    fn switching_the_terrain_shape_off_takes_the_toolkit_along() {
        let mut e = editor();
        apply(&mut e, |d| set_shaping(d, 0, true), 1.0);
        apply(&mut e, |d| add_rule(d, 0), 2.0);
        apply(&mut e, |d| crate::surface::set_shape(d, 0, false), 3.0);
        let b = &e.doc()["band_biomes"][0];
        for k in ["base_height", "height_variation", "shaping", "surface_rules"] {
            assert!(b.get(k).is_none(), "{k}");
        }
        valid(&e);
    }

    /// The rows draw with nothing, with every part and with problems, in a read-only page too, and drawing changes nothing by itself.
    #[test]
    fn the_rows_draw_empty_filled_and_broken() {
        let ctx = egui::Context::default();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let mut e = editor();
        let plain = e.doc().clone();
        apply(&mut e, |d| set_shaping(d, 0, true), 1.0);
        let mut t = 2.0;
        for key in TERMS {
            apply(&mut e, |d| set_term(d, 0, key, true), t);
            t += 1.0;
        }
        apply(&mut e, |d| add_rule(d, 0), t);
        apply(&mut e, |d| set_key(d, "band_biomes[0].surface_rules[0]", "noise", Some(json!({"scale": 48.0, "octaves": 2, "threshold": 0.0, "above": true}))), t + 1.0);
        let filled = e.doc().clone();
        let mut broken = e.cfg().clone();
        {
            let b = &mut broken.gen.band_biomes[0];
            b.shaping.as_mut().unwrap().overhang = Some(9.0);
            b.shaping.as_mut().unwrap().height_curve.as_mut().unwrap().points.reverse();
            b.surface_rules[0].top = 0;
        }
        let issues = broken.validate();
        assert!(issues.len() >= 3, "{issues:?}");
        let broken_doc = crate::model::gen_value(&broken.gen);
        let docs = [(plain, Vec::new(), false), (filled.clone(), Vec::new(), false), (broken_doc, issues, false), (filled, Vec::new(), true)];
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
    }

    /// Studio UX audit 8: a biome's own top / filler block has block data (coarse dirt 3:1), kept in a surface rule without conditions.
    #[test]
    fn the_biomes_own_block_data_lives_in_a_rule_without_conditions() {
        let mut e = editor();
        assert_eq!(base_meta(e.doc(), 0, true), 0);
        assert!(set_base_meta(e.doc(), 0, true, 0).is_none(), "nothing to remove, nothing to add");
        apply(&mut e, |d| set_base_meta(d, 0, true, 1), 1.0);
        valid(&e);
        let b = e.doc()["band_biomes"][0].clone();
        assert_eq!(b["surface_rules"].as_array().unwrap().len(), 1);
        assert_eq!(b["surface_rules"][0]["top_meta"], json!(1));
        assert!(b["surface_rules"][0].get("filler_meta").is_none());
        assert_eq!((&b["surface_rules"][0]["top"], &b["surface_rules"][0]["filler"]), (&b["top_block"], &b["filler_block"]));
        assert_eq!(base_meta(e.doc(), 0, true), 1);
        // the filler goes into the same rule; 99 stops at 15; 0 takes the key out again
        apply(&mut e, |d| set_base_meta(d, 0, false, 99), 20.0);
        assert_eq!(e.doc()["band_biomes"][0]["surface_rules"].as_array().unwrap().len(), 1);
        assert_eq!(base_meta(e.doc(), 0, false), 15);
        apply(&mut e, |d| set_base_meta(d, 0, true, 0), 40.0);
        assert!(e.doc()["band_biomes"][0]["surface_rules"][0].get("top_meta").is_none());
        // the generator reads it
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].filler_meta, Some(15));
    }

    #[test]
    fn a_rule_with_a_condition_does_not_hold_the_biomes_block_data() {
        let mut e = editor();
        apply(&mut e, |d| add_rule(d, 0), 1.0);
        assert!(plain_rule(e.doc(), 0).is_none(), "the default rule has a min_y");
        apply(&mut e, |d| set_base_meta(d, 0, true, 3), 10.0);
        let rules = e.doc()["band_biomes"][0]["surface_rules"].as_array().unwrap().clone();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[1]["top_meta"], json!(3));
        assert!(rules[0].get("top_meta").is_none());
        assert_eq!(plain_rule(e.doc(), 0), Some(1));
        valid(&e);
        // a full list takes no further rule
        let mut doc = e.doc().clone();
        let full: Vec<Value> = (0..MAX_RULES).map(|_| rule_default()).collect();
        crate::model::set(&mut doc, "band_biomes[0].surface_rules", Value::Array(full)).unwrap();
        assert!(set_base_meta(&doc, 0, true, 2).is_none());
    }
}
