//! More cave types in the Studio (WG-CAVES2): the options of the new carver kinds, the recipe editor (a stack of noise layers) with a live 2D slice
//! of what it makes, the surface rules and the band biome of a carver. Like the rest of the cave builder these are edits of whole JSON lists (one
//! `Op::Set` per edit, one undo step); the functions that build the edits are pure and the tests run them through the real `Editor` and validator.

use egui::{self, Color32, RichText, Sense, Ui};
use mc_worldgen_config::{CaveFace, CaveRule, Combine, ExtraCarver, ExtraKind, NoiseLayer, MAX_CAVE_LAYERS, MAX_CAVE_RULES};
use serde_json::{json, Value};

use crate::caves_ui::{field, float_kind, int_kind, num};
use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{Cx, Op};

/// The choices of a rift's shape, a layer's operation and a rule's face (JSON name, label).
pub const RIFT_SHAPES: &[(&str, &str)] = &[("wide", "Wide and shallow"), ("narrow", "Deep and narrow"), ("branching", "Branching")];
pub const COMBINES: &[(&str, &str)] = &[("add", "Add"), ("min", "Min (both)"), ("max", "Max (either)"), ("subtract", "Subtract")];
pub const FACES: &[(&str, &str)] = &[("floor", "Floor"), ("ceiling", "Ceiling"), ("wall", "Walls"), ("any", "Any surface")];

/// The seed of the slice preview (the shapes are the carver's own; where they lie in a world depends on its seed).
const PREVIEW_SEED: u64 = 20_261_029;

macro_rules! to_json {
    ($v:expr) => {
        serde_json::from_str::<Value>(&serde_json::to_string(&$v).expect("serialises")).expect("parses")
    };
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

fn list_of(cur: &Value, path: &str) -> Vec<Value> {
    get(cur, path).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// The edit that appends a layer to the recipe of extra carver `i` (a blobby layer to change).
pub fn add_layer_edit(cur: &Value, root: &str, i: usize) -> Op {
    let path = format!("{root}[{i}].recipe");
    let mut list = list_of(cur, &path);
    let mut layer = NoiseLayer::blobs(24.0, 0.6);
    layer.op = if list.is_empty() { Combine::Add } else { Combine::Min };
    list.push(to_json!(layer));
    Op::Set(path, Value::Array(list))
}

/// The edit that appends a surface rule to carver `i`: gravel on the floors, over the carver's own rows.
pub fn add_rule_edit(cur: &Value, root: &str, i: usize) -> Op {
    let path = format!("{root}[{i}].rules");
    let mut list = list_of(cur, &path);
    let f = |k: &str, d: i64| get(cur, &format!("{root}[{i}].{k}")).and_then(Value::as_i64).unwrap_or(d) as i32;
    list.push(to_json!(CaveRule::new(13, CaveFace::Floor, 0.3, f("min_y", 1).max(1), f("max_y", 100).max(f("min_y", 1)))));
    Op::Set(path, Value::Array(list))
}

/// The edit that moves entry `j` of a list by `by` places (-1 up, +1 down); nothing when it would leave the list.
pub fn move_edit(cur: &Value, path: &str, j: usize, by: i32) -> Option<Op> {
    let mut list = list_of(cur, path);
    let to = j as i32 + by;
    if to < 0 || to as usize >= list.len() || j >= list.len() {
        return None;
    }
    list.swap(j, to as usize);
    Some(Op::Set(path.to_string(), Value::Array(list)))
}

/// The edit that turns carver `i` (cheese, noodles or sheets) into a recipe with the layers it is made of, to edit by hand. The carver keeps its
/// numbers and rows, so it carves the same cells until a layer is changed.
pub fn to_recipe_edit(cur: &Value, root: &str, i: usize) -> Option<Op> {
    let path = format!("{root}[{i}]");
    let e: ExtraCarver = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    if !matches!(e.kind, ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Sheets) {
        return None;
    }
    let recipe = ExtraCarver { kind: ExtraKind::Recipe, recipe: e.compiled_layers(), ..e };
    Some(Op::Set(path, to_json!(recipe)))
}

/// The edit that sets the band biome of carver `i` (`None` = the cells keep their biome).
pub fn band_biome_edit(root: &str, i: usize, id: Option<i64>) -> Op {
    Op::Set(format!("{root}[{i}].band_biome"), id.map_or(Value::Null, |v| json!(v)))
}

/// The edit that switches a layer's height ramp on (with rows `from`..`to`) or off.
pub fn fade_edit(path: &str, on: Option<(i32, i32)>) -> Op {
    Op::Set(path.to_string(), on.map_or(Value::Null, |(from, to)| json!({"from": from, "to": to})))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

/// The rows of the options only some kinds have.
pub fn kind_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize, kind: ExtraKind) {
    let p = |k: &str| format!("{root}[{i}].{k}");
    match kind {
        ExtraKind::Cheese => field(ui, cx, ops, &p("pillars"), "Pillars", "How many pillars stand in the hollows: 0 = none, 1 = a forest of them.", float_kind(0.0, 1.0), "(0 to 1)".into()),
        ExtraKind::Sheets => {
            field(ui, cx, ops, &p("scale"), "Sheet width (blocks)", "How wide the patches of sheets are. 0 = the usual 56.", float_kind(0.0, 512.0), "(0 = 56; 8 to 512)".into());
            field(ui, cx, ops, &p("spacing"), "Sheet spacing (blocks)", "How far apart the sheets lie above each other. 0 = the usual 14.", float_kind(0.0, 64.0), "(0 = 14; 4 to 64)".into());
        }
        ExtraKind::FluidZone => field(ui, cx, ops, &p("scale"), "Zone width (blocks)", "How wide the flooded zones are. 0 = the usual 56.", float_kind(0.0, 512.0), "(0 = 56; 8 to 512)".into()),
        ExtraKind::Cavity => {
            // (WG-VOLC) the cone numbers repeat the Cone layer's (the hollow follows the slope it sits in); keep the two equal
            ui.label(RichText::new("Cone (copy the Volcano cone layer's numbers)").small().weak());
            ui.end_row();
            field(ui, cx, ops, &p("cavity.cone.region"), "Region", "Which region (1 = the first on the Regions page) the volcano stands in. 0 = every region.", int_kind(0, 12), "(0 = any)".into());
            field(ui, cx, ops, &p("cavity.cone.radius[0]"), "Smallest foot radius", "As on the Volcano cone layer.", float_kind(24.0, 2000.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.radius[1]"), "Largest foot radius", "As on the Volcano cone layer.", float_kind(24.0, 2000.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.height[0]"), "Lowest rim", "As on the Volcano cone layer.", float_kind(8.0, 480.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.height[1]"), "Highest rim", "As on the Volcano cone layer.", float_kind(8.0, 480.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.profile"), "Slope curve", "As on the Volcano cone layer.", float_kind(1.0, 3.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.crater_radius"), "Crater radius", "As on the Volcano cone layer.", float_kind(2.0, 400.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.crater_depth"), "Crater depth", "As on the Volcano cone layer.", float_kind(0.0, 300.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.gullies"), "Gullies", "As on the Volcano cone layer.", int_kind(0, 40), String::new());
            field(ui, cx, ops, &p("cavity.cone.gully_depth"), "Gully depth", "As on the Volcano cone layer.", float_kind(0.0, 40.0), String::new());
            field(ui, cx, ops, &p("cavity.cone.roughness"), "Roughness", "As on the Volcano cone layer.", float_kind(0.0, 0.4), String::new());
            ui.label(RichText::new("Hollow").small().weak());
            ui.end_row();
            field(ui, cx, ops, &p("cavity.ground_y"), "Ground level (y)", "The y of the ground the cone rises from (the volcano biome's usual ground).", int_kind(20, 504), String::new());
            field(ui, cx, ops, &p("cavity.radius_top"), "Opening radius", "The radius of the opening in the crater floor and of the shaft up to the sky (narrower than the crater).", float_kind(3.0, 60.0), String::new());
            field(ui, cx, ops, &p("cavity.radius_max"), "Widest radius", "The radius of the widest part of the hollow.", float_kind(6.0, 160.0), String::new());
            field(ui, cx, ops, &p("cavity.wall_min"), "Wall thickness", "The rock kept between the hollow and the outside of the cone.", float_kind(4.0, 80.0), String::new());
            field(ui, cx, ops, &p("cavity.ledges.count[0]"), "Fewest ledges", "Shelves left standing in the hollow.", int_kind(0, 8), String::new());
            field(ui, cx, ops, &p("cavity.ledges.count[1]"), "Most ledges", "Shelves left standing in the hollow.", int_kind(0, 8), String::new());
            field(ui, cx, ops, &p("cavity.ledges.depth[0]"), "Ledge depth, least", "How far a shelf reaches in from the wall.", float_kind(1.0, 24.0), String::new());
            field(ui, cx, ops, &p("cavity.ledges.depth[1]"), "Ledge depth, most", "How far a shelf reaches in from the wall.", float_kind(1.0, 24.0), String::new());
            field(ui, cx, ops, &p("cavity.ledges.thickness[0]"), "Ledge thickness, least", "How thick a shelf is.", float_kind(1.0, 6.0), String::new());
            field(ui, cx, ops, &p("cavity.ledges.thickness[1]"), "Ledge thickness, most", "How thick a shelf is.", float_kind(1.0, 6.0), String::new());
            field(ui, cx, ops, &p("cavity.ledges.gaps"), "Gaps", "The share of a shelf's circle that is missing.", float_kind(0.0, 0.8), String::new());
            field(ui, cx, ops, &p("cavity.ledges.soil"), "Grass on ledges", "Top the shelves with grass over dirt (life can grow there).", Kind::Bool, String::new());
            field(ui, cx, ops, &p("cavity.lava.level"), "Lava depth", "How many blocks of lava fill the bottom of the hollow (0 = none). Shelves stay 10 blocks above it.", int_kind(0, 40), String::new());
            field(ui, cx, ops, &p("cavity.lava.crust"), "Obsidian crust", "The share of the wall and floor cells that touch the lava and are obsidian.", float_kind(0.0, 1.0), String::new());
        }
        ExtraKind::Rifts => field(ui, cx, ops, &p("variant"), "Shape", "Wide and shallow troughs, deep narrow slots, or narrow slots with side branches.", Kind::Choice(RIFT_SHAPES), String::new()),
        ExtraKind::Geode => {
            field(ui, cx, ops, &p("shell_block"), "Shell block", "The block of the shell round the hollow (obsidian, glass, glowstone ...).", Kind::Block, String::new());
            field(ui, cx, ops, &p("shell_thickness"), "Shell thickness (blocks)", "How thick the shell is.", float_kind(1.0, 4.0), "(1 to 4)".into());
            field(ui, cx, ops, &p("crystal_block"), "Lining block", "A block that lines the inside of the shell here and there. 0 = none.", int_kind(0, 173), "(0 = none)".into());
            field(ui, cx, ops, &p("crystal_chance"), "Lining chance", "The chance that a cell inside the shell gets the lining block (0 to 1).", float_kind(0.0, 1.0), "(0 to 1)".into());
        }
        _ => {}
    }
}

/// The recipe editor of a recipe carver: its layers, each with its numbers.
pub fn recipe_editor(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) {
    let rp = format!("{root}[{i}].recipe");
    let layers = list_of(cx.cur, &rp);
    ui.label(RichText::new("Layers").strong());
    ui.weak("Each layer is a noise field; the first layer starts the stack and the others are combined into it. A cell is carved where the result is above zero. The slice below shows it live.");
    let mut removed = None;
    let mut moved = None;
    for (j, l) in layers.iter().enumerate() {
        let f = |k: &str| l.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let op = l.get("op").and_then(Value::as_str).and_then(|n| COMBINES.iter().find(|c| c.0 == n)).map_or("", |c| c.1);
        let head = format!(
            "Layer {}{}   {}{}, scale {}, above {}",
            j + 1,
            if j == 0 { String::new() } else { format!(" ({op})") },
            if l.get("ridge").and_then(Value::as_bool) == Some(true) { "ridge, " } else { "" },
            if f("warp") > 0.0 { format!("warp {}", num(f("warp"))) } else { "no warp".into() },
            l.get("scale").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).map(num).collect::<Vec<_>>().join("x")).unwrap_or_default(),
            num(f("threshold"))
        );
        egui::CollapsingHeader::new(RichText::new(head).strong()).id_salt((rp.as_str(), j)).default_open(true).show(ui, |ui| {
            let p = |k: &str| format!("{rp}[{j}].{k}");
            egui::Grid::new((rp.as_str(), "grid", j)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                if j > 0 {
                    field(ui, cx, ops, &p("op"), "Combine with the layers before", "Add: the fields are summed. Min: carved only where both are above zero. Max: where either is. Subtract: pillars and walls where this layer is above zero.", Kind::Choice(COMBINES), String::new());
                }
                for (a, axis) in ["x", "y", "z"].iter().enumerate() {
                    field(ui, cx, ops, &p(&format!("scale[{a}]")), &format!("Scale {axis} (blocks)"), "Blocks per noise feature along this axis. A tall y scale makes columns, a short one makes layers.", float_kind(4.0, 512.0), "(4 to 512)".into());
                }
                field(ui, cx, ops, &p("octaves"), "Octaves", "Layers of detail; each has half the scale and half the weight of the one before.", int_kind(1, 4), "(1 to 4)".into());
                field(ui, cx, ops, &p("threshold"), "Threshold", "The noise (0 to 1) must be above this to count; higher = fewer, smaller holes.", float_kind(-1.0, 2.0), "(-1 to 2)".into());
                field(ui, cx, ops, &p("gain"), "Gain", "Strength of this layer when it is combined (a big gain makes it win over the others).", float_kind(0.01, 64.0), "(0.01 to 64)".into());
                field(ui, cx, ops, &p("ridge"), "Ridge", "Use the thin surface where the noise is 0.5 instead of its high parts: sheets and winding tunnels instead of blobs.", Kind::Bool, String::new());
                field(ui, cx, ops, &p("warp"), "Warp (blocks)", "Domain warp: the noise is looked up this many blocks away, in a smooth random direction. Makes tunnels wind.", float_kind(0.0, 64.0), "(0 to 64)".into());
            });
            for (key, label) in [("fade_in", "Weak low down, full higher up"), ("fade_out", "Full low down, gone higher up")] {
                let cur = l.get(key).cloned().unwrap_or(Value::Null);
                let mut on = !cur.is_null();
                ui.horizontal(|ui| {
                    if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, label)).changed() {
                        let at = |k: &str, d: i64| get(cx.cur, &format!("{root}[{i}].{k}")).and_then(Value::as_i64).unwrap_or(d) as i32;
                        let (lo, hi) = (at("min_y", 8), at("max_y", 60));
                        let (a, b) = if key == "fade_in" { (lo, lo + (hi - lo) / 4) } else { (hi - (hi - lo) / 4, hi) };
                        ops.push(fade_edit(&p(key), on.then_some((a, b.max(a + 1)))));
                    }
                });
                if !cur.is_null() {
                    egui::Grid::new((rp.as_str(), key, j)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                        field(ui, cx, ops, &p(&format!("{key}.from")), "  from row", "The ramp starts here (strength 0).", int_kind(-64, 576), String::new());
                        field(ui, cx, ops, &p(&format!("{key}.to")), "  to row", "The ramp ends here (full strength for fade in, gone for fade out).", int_kind(-64, 576), String::new());
                    });
                }
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove layer").small()).clicked() {
                    removed = Some(j);
                }
                if ui.add_enabled(!cx.read_only && j > 0, egui::Button::new("Move up").small()).clicked() {
                    moved = Some((j, -1));
                }
                if ui.add_enabled(!cx.read_only && j + 1 < layers.len(), egui::Button::new("Move down").small()).clicked() {
                    moved = Some((j, 1));
                }
            });
        });
    }
    if let Some(j) = removed {
        ops.push(crate::caves_ui::remove_edit(cx.cur, &rp, j));
    }
    if let Some((j, by)) = moved {
        if let Some(op) = move_edit(cx.cur, &rp, j, by) {
            ops.push(op);
        }
    }
    if ui.add_enabled(!cx.read_only && layers.len() < MAX_CAVE_LAYERS, egui::Button::new("Add a layer")).on_hover_text("A new noise layer at the end of the stack").clicked() {
        ops.push(add_layer_edit(cx.cur, root, i));
    }
}

/// The surface rules of one carver.
pub fn rules_editor(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) {
    let rp = format!("{root}[{i}].rules");
    let rules = list_of(cx.cur, &rp);
    egui::CollapsingHeader::new(RichText::new(format!("Surface rules ({})", rules.len())).strong()).id_salt((rp.as_str(), "sec")).default_open(!rules.is_empty()).show(ui, |ui| {
        ui.weak("Blocks placed on the floors, ceilings and walls of what this carver made (1.6.4 blocks). Rules run in order; the first one that applies to a surface block places its block. \"Inside\" puts the block in the cave air next to the surface instead (cobwebs, mushrooms). Walls are not placed across chunk borders.");
        let mut removed = None;
        let mut moved = None;
        for (j, r) in rules.iter().enumerate() {
            let f = |k: &str| r.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let face = r.get("surface").and_then(Value::as_str).and_then(|n| FACES.iter().find(|c| c.0 == n)).map_or("", |c| c.1);
            let head = format!(
                "{}: {} on {}{}, {} %, rows {}..{}",
                j + 1,
                crate::schema::block_name(f("block") as i64),
                face.to_lowercase(),
                if r.get("inside").and_then(Value::as_bool) == Some(true) { " (inside)" } else { "" },
                num(f("chance") * 100.0),
                f("min_y") as i64,
                f("max_y") as i64
            );
            egui::CollapsingHeader::new(RichText::new(head).strong()).id_salt((rp.as_str(), j)).default_open(true).show(ui, |ui| {
                let p = |k: &str| format!("{rp}[{j}].{k}");
                egui::Grid::new((rp.as_str(), "grid", j)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    field(ui, cx, ops, &p("block"), "Block", "The block that is placed.", Kind::Block, String::new());
                    field(ui, cx, ops, &p("surface"), "Where", "Which face of the cave: the floor, the ceiling, the walls, or any.", Kind::Choice(FACES), String::new());
                    field(ui, cx, ops, &p("chance"), "Chance", "The chance per surface block (0 to 1).", float_kind(0.0, 1.0), "(0 to 1)".into());
                    field(ui, cx, ops, &p("min_y"), "Lowest row", "Only surface blocks in these rows (like the carver's rows).", int_kind(0, 511), String::new());
                    field(ui, cx, ops, &p("max_y"), "Highest row", "Only surface blocks in these rows.", int_kind(0, 511), String::new());
                    field(ui, cx, ops, &p("threshold"), "Patch threshold", "0 = everywhere. Higher keeps the rule to patches where a smooth noise is at least this.", float_kind(0.0, 1.0), "(0 to 1)".into());
                    field(ui, cx, ops, &p("scale"), "Patch width (blocks)", "How wide the patches are.", float_kind(2.0, 64.0), "(2 to 64)".into());
                    field(ui, cx, ops, &p("inside"), "Inside", "Place the block in the cave air next to the surface instead of replacing the surface block.", Kind::Bool, String::new());
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove rule").small()).clicked() {
                        removed = Some(j);
                    }
                    if ui.add_enabled(!cx.read_only && j > 0, egui::Button::new("Move up").small()).clicked() {
                        moved = Some((j, -1));
                    }
                    if ui.add_enabled(!cx.read_only && j + 1 < rules.len(), egui::Button::new("Move down").small()).clicked() {
                        moved = Some((j, 1));
                    }
                });
            });
        }
        if let Some(j) = removed {
            ops.push(crate::caves_ui::remove_edit(cx.cur, &rp, j));
        }
        if let Some((j, by)) = moved {
            if let Some(op) = move_edit(cx.cur, &rp, j, by) {
                ops.push(op);
            }
        }
        if ui.add_enabled(!cx.read_only && rules.len() < MAX_CAVE_RULES, egui::Button::new("Add a rule")).clicked() {
            ops.push(add_rule_edit(cx.cur, root, i));
        }
    });
}

/// The band biome picker of one carver: the cells it makes get that band biome (its fog, mobs and so on).
pub fn band_picker(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) {
    let cur = get(cx.cur, &format!("{root}[{i}].band_biome")).and_then(Value::as_i64);
    let choices: Vec<(i64, String)> = crate::vertical::arr(cx.cur, "band_biomes")
        .iter()
        .filter_map(|b| {
            let id = b.get("id").and_then(Value::as_i64)?;
            let name = b.get("title").and_then(Value::as_str).or_else(|| b.get("name").and_then(Value::as_str)).unwrap_or("custom");
            Some((id, format!("{name} ({id})")))
        })
        .collect();
    let shown = match cur {
        None => "None".to_string(),
        Some(id) => choices.iter().find(|c| c.0 == id).map_or(format!("unknown ({id})"), |c| c.1.clone()),
    };
    ui.horizontal(|ui| {
        ui.label("Band biome:").on_hover_text("The 4x4x4 cells this carver hollows get this band biome (see Vertical bands), so they get its fog, mobs and so on. None = the cells keep their own biome.");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            egui::ComboBox::from_id_salt((root, "band", i)).width(190.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_none(), "None").clicked() && cur.is_some() {
                    ops.push(band_biome_edit(root, i, None));
                }
                for (id, name) in &choices {
                    if ui.selectable_label(cur == Some(*id), name).clicked() && cur != Some(*id) {
                        ops.push(band_biome_edit(root, i, Some(*id)));
                    }
                }
            });
        });
        if choices.is_empty() {
            ui.weak("(define a band biome on the Vertical bands page first)");
        }
    });
}

/// The cached values of one slice: the carver's JSON text hash and the values.
#[derive(Clone)]
struct Slice {
    hash: u64,
    values: Vec<f32>,
}

fn text_hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The live 2D slices of a noise-field carver: a horizontal one (x and z at the middle row) and a vertical one (x and the rows), the hollow cells
/// bright. Exact values of the carver's layers at the points; the real carve interpolates between points four blocks apart.
pub fn slice_preview(ui: &mut Ui, e: &Value, id: (&str, usize), accent: Color32) {
    let Ok(carver) = serde_json::from_value::<ExtraCarver>(e.clone()) else { return };
    if carver.compiled_layers().is_empty() {
        return;
    }
    let key = text_hash(&e.to_string());
    egui::CollapsingHeader::new(RichText::new("Slice preview").strong()).id_salt((id.0, "slice", id.1)).default_open(true).show(ui, |ui| {
        ui.weak("Left: from above at the middle row. Right: from the side across the rows. Bright = hollow. 2 blocks per dot; where it lies in a world depends on the seed.");
        let (lo, hi) = (carver.min_y.min(carver.max_y), carver.max_y.max(carver.min_y));
        let mid = (lo + hi) as f64 / 2.0;
        let rows = (((hi - lo) / 2 + 1).clamp(8, 64)) as usize;
        type Plane = (&'static str, usize, usize, [f64; 3], [f64; 3], [f64; 3]);
        let planes: [Plane; 2] = [
            ("top", 64, 64, [0.0, mid, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]),
            ("side", 64, rows, [0.0, lo as f64, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]),
        ];
        ui.horizontal(|ui| {
            for (name, w, h, origin, du, dv) in planes {
                let sid = egui::Id::new((id.0, id.1, name));
                let cached: Option<Slice> = ui.data(|d| d.get_temp(sid));
                let values = match cached {
                    Some(s) if s.hash == key => s.values,
                    _ => {
                        let v = mc_core::overworld::field_slice(PREVIEW_SEED, id.1, &carver, origin, du, dv, w, h);
                        ui.data_mut(|d| d.insert_temp(sid, Slice { hash: key, values: v.clone() }));
                        v
                    }
                };
                if values.len() < w * h {
                    continue;
                }
                let px = 3.0;
                let (resp, painter) = ui.allocate_painter(egui::vec2(w as f32 * px, h as f32 * px), Sense::hover());
                painter.rect_filled(resp.rect, 0.0, Color32::from_gray(20));
                for j in 0..h {
                    for i in 0..w {
                        let v = values[j * w + i];
                        let colour = if v > 0.0 {
                            accent
                        } else {
                            let g = 24.0 + 50.0 * (1.0 + v.max(-0.5) * 2.0);
                            Color32::from_gray(g as u8)
                        };
                        // (the side view has the low rows at the bottom)
                        let y = if name == "side" { resp.rect.max.y - (j as f32 + 1.0) * px } else { resp.rect.min.y + j as f32 * px };
                        let r = egui::Rect::from_min_size(egui::pos2(resp.rect.min.x + i as f32 * px, y), egui::vec2(px, px));
                        painter.rect_filled(r, 0.0, colour);
                    }
                }
            }
        });
    });
}
