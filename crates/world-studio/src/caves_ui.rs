//! The cave builder's page parts (WG-F6): the preset dropdown, the list of extra carvers (large caverns, noise caves, vertical shafts) and the
//! deep band's stone mix. Like the vertical page, the lists are edited as whole JSON values (one `Op::Set` per edit, one undo step), and the
//! functions that build the edits are pure: the tests run them through the real `Editor` and the validator.
//!
//! The same editor serves the surface carvers (`carvers`, rows are the world's y) and the deep ones (`deep.carvers`, rows count up from y -128).

use egui::{self, RichText, Ui};
use mc_worldgen_config::{apply_cave_preset, matching_cave_preset, presets_for, CarverConfig, ExtraCarver, ExtraKind, Issue, StoneMix, CAVE_PRESETS};
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::{block_name, Kind, BIOME_NAMES, FILLS};
use crate::theme;
use crate::ui_pages::{control, Cx, Op};

/// The rows of the surface carvers' block array (the top of the tallest world) and of the deep ones.
const SURFACE_ROWS: i32 = 512;
const DEEP_ROWS: i32 = 128;

macro_rules! to_json {
    ($v:expr) => {
        serde_json::from_str::<Value>(&serde_json::to_string(&$v).expect("serialises")).expect("parses")
    };
}

/// The length of a list of the document.
pub fn list_len(cur: &Value, path: &str) -> usize {
    get(cur, path).and_then(Value::as_array).map_or(0, Vec::len)
}

/// How many problems sit on or under one of the paths.
pub fn problems_under(issues: &[Issue], prefixes: &[&str]) -> usize {
    issues.iter().filter(|i| prefixes.iter().any(|p| i.path.starts_with(p))).count()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// building edits

/// The path of the carver config a section edits.
pub fn carver_root(deep: bool) -> &'static str {
    if deep {
        "deep.carvers"
    } else {
        "carvers"
    }
}

/// The carver config of the document (`None` when it does not parse).
fn carvers_of(cur: &Value, deep: bool) -> Option<CarverConfig> {
    serde_json::from_value(get(cur, carver_root(deep))?.clone()).ok()
}

/// The preset the carver config is exactly (the dropdown's selection), if any.
pub fn current_preset(cur: &Value, deep: bool) -> Option<&'static str> {
    matching_cave_preset(&carvers_of(cur, deep)?, deep)
}

/// The edit that applies a preset: the whole carver config is replaced (the reach stays).
pub fn preset_edit(cur: &Value, id: &str, deep: bool) -> Option<Op> {
    let k = apply_cave_preset(&carvers_of(cur, deep)?, id, deep)?;
    Some(Op::Set(carver_root(deep).to_string(), to_json!(k)))
}

/// The edit that appends a new extra carver of a kind with its usual numbers.
pub fn add_extra_edit(cur: &Value, kind: ExtraKind, deep: bool) -> Op {
    let path = format!("{}.extra", carver_root(deep));
    let mut list = get(cur, &path).and_then(Value::as_array).cloned().unwrap_or_default();
    list.push(to_json!(ExtraCarver::new(kind, deep)));
    Op::Set(path, Value::Array(list))
}

/// The edit that removes entry `i` of a list (`carvers.extra`, `deep.carvers.extra`, `deep.stone_mix`).
pub fn remove_edit(cur: &Value, path: &str, i: usize) -> Op {
    let mut list = get(cur, path).and_then(Value::as_array).cloned().unwrap_or_default();
    if i < list.len() {
        list.remove(i);
    }
    Op::Set(path.to_string(), Value::Array(list))
}

/// The edit that puts a biome into or out of the list of extra carver `i` (an empty list = every biome).
pub fn toggle_biome_edit(cur: &Value, deep: bool, i: usize, biome: i64) -> Op {
    let path = format!("{}.extra[{i}].biomes", carver_root(deep));
    let mut ids: Vec<i64> = get(cur, &path).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    match ids.iter().position(|&b| b == biome) {
        Some(p) => {
            ids.remove(p);
        }
        None => {
            ids.push(biome);
            ids.sort_unstable();
        }
    }
    Op::Set(path, json!(ids))
}

/// The edit that appends a stone mix entry (gravel blotches).
pub fn add_mix_edit(cur: &Value) -> Op {
    let mut list = get(cur, "deep.stone_mix").and_then(Value::as_array).cloned().unwrap_or_default();
    list.push(to_json!(StoneMix::new(13, 0.15, 32.0, -120, -20)));
    Op::Set("deep.stone_mix".into(), Value::Array(list))
}

/// The biomes an extra carver can be limited to: the 23 vanilla ones and the document's own (band / surface) biomes.
fn biome_choices(cur: &Value) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = BIOME_NAMES.iter().enumerate().map(|(i, n)| (i as i64, n.to_string())).collect();
    for b in crate::vertical::arr(cur, "band_biomes") {
        if let Some(id) = b.get("id").and_then(Value::as_i64) {
            let name = b.get("title").and_then(Value::as_str).or_else(|| b.get("name").and_then(Value::as_str)).unwrap_or("custom");
            out.push((id, format!("{name} ({id})")));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

fn accent(ui: &Ui) -> egui::Color32 {
    theme::palette(ui.visuals().dark_mode).heading
}

pub(crate) fn num(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r}")
    }
}

/// The preset dropdown of a page.
pub fn preset_bar(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, deep: bool) {
    egui::CollapsingHeader::new(RichText::new("Preset").strong()).id_salt(("cave-preset-sec", deep)).default_open(true).show(ui, |ui| {
        let current = current_preset(cx.cur, deep);
        let shown = current.and_then(|id| CAVE_PRESETS.iter().find(|p| p.id == id)).map_or("Custom", |p| p.title);
        ui.horizontal(|ui| {
            ui.label("Cave preset:");
            ui.add_enabled_ui(!cx.read_only, |ui| {
                egui::ComboBox::from_id_salt(("cave-preset", deep)).width(180.0).selected_text(shown).show_ui(ui, |ui| {
                    for p in presets_for(deep) {
                        if ui.selectable_label(current == Some(p.id), p.title).on_hover_text(p.description).clicked() && current != Some(p.id) {
                            if let Some(op) = preset_edit(cx.cur, p.id, deep) {
                                ops.push(op);
                            }
                        }
                    }
                });
            });
        });
        let about = current.and_then(|id| CAVE_PRESETS.iter().find(|p| p.id == id)).map_or("The numbers below are your own.", |p| p.description);
        ui.weak(about);
        ui.weak("Picking a preset replaces the caves, ravines, fill and extra carvers of this page (the reach stays); change the numbers afterwards.");
    });
}

/// One row of the entry grid: label, control, a hint or the problems of the value.
#[allow(clippy::too_many_arguments)]
pub(crate) fn field(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, label: &str, tip: &str, kind: Kind, hint: String) {
    let Some(cur) = get(cx.cur, path) else { return };
    let problems: Vec<&Issue> = cx.issues.iter().filter(|i| i.path == path).collect();
    let full = crate::schema::loose_tip(label, tip, kind, None);
    ui.label(label).on_hover_text(&full);
    ui.add_enabled_ui(!cx.read_only, |ui| {
        ui.horizontal(|ui| {
            if let Some(v) = control(ui, path, kind, cur, !problems.is_empty()) {
                ops.push(Op::Set(path.to_string(), v));
            }
            crate::ui_pages::unit_text(ui, label, kind);
        });
    })
    .response
    .on_hover_text(&full);
    ui.vertical(|ui| {
        ui.set_max_width(300.0);
        if !hint.is_empty() {
            ui.weak(hint);
        }
        for p in problems {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
    });
    ui.end_row();
}

pub(crate) fn int_kind(lo: i32, hi: i32) -> Kind {
    Kind::Int { lo, hi }
}

pub(crate) fn float_kind(lo: f64, hi: f64) -> Kind {
    Kind::Float { lo, hi, open_lo: false }
}

/// The labels of a kind's frequency and size rows and the unit of its frequency: (frequency label, tip, size label, tip, unit).
fn kind_text(kind: ExtraKind) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    match kind {
        ExtraKind::Caverns => ("Caverns per chunk", "How many caverns start in every chunk (0.1 = one chunk in ten; a cavern reaches into the chunks around it).", "Mean radius (blocks)", "How wide a cavern is; they are flatter than wide and their walls are noisy.", "per chunk"),
        ExtraKind::NoiseCaves => ("Tunnels per 48 blocks", "How many noise tunnels cross 48 blocks: higher = closer together and more of them.", "Tunnel radius (blocks)", "How wide a noise tunnel is.", "per 48 blocks"),
        ExtraKind::Shafts => ("Shafts per chunk", "How many vertical shafts start in every chunk (0.05 = one chunk in twenty).", "Radius (blocks)", "How wide a shaft is.", "per chunk"),
        ExtraKind::Cheese => ("Hollow share", "The share of the volume in its rows that is hollow (0.16 = about a sixth).", "Blob radius (blocks)", "How big the hollows are: the features of the noise are twice this wide.", "of the volume"),
        ExtraKind::Noodles => ("Tunnels per 30 blocks", "How many noodle tunnels cross 30 blocks: higher = closer together and more winding.", "Tunnel radius (blocks)", "How wide a noodle tunnel is.", "per 30 blocks"),
        ExtraKind::Sheets => ("Area share", "The share of the area that holds sheets (the rest of the area has none).", "Half height (blocks)", "Half the height of one sheet: a sheet is twice this high and many times wider.", "of the area"),
        ExtraKind::Tubes => ("Junctions per 40 blocks", "How dense the network is: the junctions of the tubes lie about 40 blocks divided by this apart.", "Tube radius (blocks)", "How wide a tube is; the rooms at some junctions are twice as wide.", "per 40 blocks"),
        ExtraKind::Rifts => ("Rifts per chunk", "How many rifts start in every chunk (0.04 = one chunk in twenty-five; a rift runs up to 120 blocks).", "Half width (blocks)", "Half the width of the slot; wide and shallow rifts are two and a half times as wide.", "per chunk"),
        ExtraKind::Geode => ("Rooms per chunk", "How many crystal rooms start in every chunk (0.03 = one chunk in thirty).", "Outer radius (blocks)", "The radius of the room with its shell.", "per chunk"),
        ExtraKind::Recipe => ("Not used", "A recipe's cells come from its layers.", "Not used", "A recipe's cells come from its layers.", ""),
        ExtraKind::FluidZone => ("Area share", "The share of the area that lies in a flooded zone.", "Not used", "A fluid zone has no size of its own; see the zone width.", "of the area"),
        ExtraKind::Stamps => ("Not used", "How often the stamps appear is set per stamp entry below.", "Not used", "The size comes from the stamp and the entry's size range.", ""),
        ExtraKind::Cavity => ("Not used", "A volcano hollow stands in every volcano of its region.", "Not used", "The size is set by the hollow's own numbers below.", ""),
    }
}

/// The list of extra carvers of a page.
pub fn extra_carvers(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, deep: bool) {
    let root = format!("{}.extra", carver_root(deep));
    let rows = if deep { DEEP_ROWS } else { SURFACE_ROWS };
    let title = if deep { "Extra deep carvers" } else { "Extra carvers" };
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("extra-sec", deep)).default_open(true).show(ui, |ui| {
        ui.weak(if deep {
            "Carvers in addition to the deep caves and ravines: caverns, noise caves, shafts, cheese caverns, noodle tunnels, layered sheets, tube networks, rifts, crystal rooms, fluid zones and recipes of your own. Rows count up from the bottom (y -128): row 20 is y -108. The biome list is ignored (the deep layer has no column biome)."
        } else {
            "Carvers in addition to vanilla's caves and ravines: caverns, noise caves, shafts, cheese caverns, noodle tunnels, layered sheets, tube networks, rifts, crystal rooms, fluid zones and recipes of your own. None is vanilla. Each has a how-many, a size, a height range, a fill and an optional list of biomes."
        });
        let Some(list) = get(cx.cur, &root).and_then(Value::as_array) else { return };
        let mut removed = None;
        for (i, e) in list.iter().enumerate() {
            let kind: ExtraKind = serde_json::from_value(e.get("kind").cloned().unwrap_or(Value::Null)).unwrap_or_default();
            let f = |k: &str| e.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let on = e.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let (fq_label, fq_tip, sz_label, sz_tip, unit) = kind_text(kind);
            let numbers = match kind {
                ExtraKind::Recipe if e.get("graph").is_some() => "old node graph".to_string(),
                ExtraKind::Recipe if e.get("cave_layers").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) => format!("{} cave layers", e.get("cave_layers").and_then(Value::as_array).map_or(0, Vec::len)),
                ExtraKind::Recipe => format!("{} layers", e.get("recipe").and_then(Value::as_array).map_or(0, Vec::len)),
                ExtraKind::FluidZone => format!("{} {unit}", num(f("frequency"))),
                ExtraKind::Stamps => format!("{} stamp entries", e.get("stamps").and_then(Value::as_array).map_or(0, Vec::len)),
                ExtraKind::Cavity => "open at the crater".to_string(),
                _ => format!("{} {unit}, size {}", num(f("frequency")), num(f("size"))),
            };
            let mut head = RichText::new(format!("{}{}   {}, {}{}..{}", kind.title(), if on { "" } else { " (off)" }, numbers, if deep { "rows " } else { "y " }, f("min_y") as i64, f("max_y") as i64));
            if on {
                head = head.strong().color(accent(ui));
            }
            egui::CollapsingHeader::new(head).id_salt((root.as_str(), i)).default_open(true).show(ui, |ui| {
                let (fl, fh) = kind.frequency_range();
                let (sl, sh) = kind.size_range();
                let y_name = if deep { "row" } else { "y" };
                let y_hint = |v: f64| if deep { format!("= y {}", v as i64 - 128) } else { String::new() };
                egui::Grid::new((root.as_str(), "grid", i)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    let p = |k: &str| format!("{root}[{i}].{k}");
                    field(ui, cx, ops, &p("enabled"), "On", "Off = this carver does nothing (kept in the list).", Kind::Bool, String::new());
                    if !matches!(kind, ExtraKind::Recipe | ExtraKind::Stamps | ExtraKind::Cavity) {
                        field(ui, cx, ops, &p("frequency"), fq_label, fq_tip, float_kind(fl, fh), format!("({} to {})", num(fl), num(fh)));
                    }
                    if !matches!(kind, ExtraKind::Recipe | ExtraKind::FluidZone | ExtraKind::Stamps | ExtraKind::Cavity) {
                        field(ui, cx, ops, &p("size"), sz_label, sz_tip, float_kind(sl, sh), format!("({} to {})", num(sl), num(sh)));
                    }
                    crate::caves2_ui::kind_rows(ui, cx, ops, &root, i, kind);
                    field(ui, cx, ops, &p("min_y"), &format!("Lowest {y_name}"), "The lowest height it carves.", int_kind(1, rows - 2), y_hint(f("min_y")));
                    field(ui, cx, ops, &p("max_y"), &format!("Highest {y_name}"), "The highest height it carves.", int_kind(1, rows - 2), y_hint(f("max_y")));
                    let (fill_label, fill_tip) = match kind {
                        ExtraKind::FluidZone => ("Floods with", "What the air below the fill level inside the zones becomes."),
                        _ => ("Fills with", "What the carved cells below the fill level become; above it they are air."),
                    };
                    field(ui, cx, ops, &p("fill"), fill_label, fill_tip, Kind::Choice(FILLS), String::new());
                    field(ui, cx, ops, &p("fill_level"), &format!("Fill below {y_name}"), "Carved cells below this height get the fill (lava, water) instead of air.", int_kind(0, rows - 1), y_hint(f("fill_level")));
                    field(ui, cx, ops, &p("dry_sides"), "Rock rim at water", "Leave a cell of rock where the carver would open a wall of cave air against water at its side (a lake, a tarn, the sea): such a wall floods at the first update. On for new carvers; off keeps the old look.", Kind::Bool, String::new());
                });
                if kind == ExtraKind::Recipe {
                    // (ST-LAYERS-UI) a recipe is a stack of cave layers (a plain recipe is offered the conversion; an old graph is kept)
                    if !crate::layers_panel::cave_section(ui, cx, ops, &root, i) {
                        crate::caves2_ui::recipe_editor(ui, cx, ops, &root, i);
                    }
                }
                if kind == ExtraKind::Stamps {
                    // (WG-T3) cave rooms and tunnels from the stamp library
                    ui.label(RichText::new("Stamps to scatter").strong());
                    crate::stamps_ui::scatter_section(ui, (root.as_str(), "stamps", i), !cx.read_only, cx.cur, &format!("{root}[{i}].stamps"), false, crate::stamps_ui::carver_owner(i), 0, ops);
                }
                if kind.is_field() {
                    crate::caves2_ui::slice_preview(ui, e, (root.as_str(), i), accent(ui));
                }
                if deep {
                    // (deep-carver rarity) where in the deep this carver appears
                    crate::rarity_ui::section(ui, cx, ops, &root, i, e);
                }
                crate::caves2_ui::rules_editor(ui, cx, ops, &root, i);
                crate::caves2_ui::band_picker(ui, cx, ops, &root, i);
                if !deep {
                    biome_menu(ui, cx, ops, i, e);
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this carver").small()).clicked() {
                        removed = Some(i);
                    }
                    if ui.small_button("Show handles in 3D").on_hover_text("Open the caves x-ray with this carver's handles: drag the two planes (lowest and highest height) and the arrow (size). They edit the numbers above.").clicked() {
                        ops.push(Op::Focus(format!("{root}[{i}]")));
                    }
                    if matches!(kind, ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Sheets)
                        && ui.add_enabled(!cx.read_only, egui::Button::new("Turn into a recipe").small()).on_hover_text("Replace this carver by a recipe with the layers it is made of, to edit by hand. It carves the same cells until you change a layer.").clicked()
                    {
                        if let Some(op) = crate::caves2_ui::to_recipe_edit(cx.cur, &root, i) {
                            ops.push(op);
                        }
                    }
                });
            });
        }
        if let Some(i) = removed {
            ops.push(remove_edit(cx.cur, &root, i));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Add:");
            for kind in ExtraKind::ALL.into_iter().filter(|k| !(deep && *k == ExtraKind::Cavity)) {
                if ui.add_enabled(!cx.read_only && list.len() < mc_worldgen_config::MAX_EXTRA_CARVERS, egui::Button::new(kind.title())).on_hover_text("A new carver with its usual numbers at the end of the list").clicked() {
                    ops.push(add_extra_edit(cx.cur, kind, deep));
                }
            }
        });
    });
}

/// The biome list of one extra carver: a menu with a checkbox per biome.
fn biome_menu(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, i: usize, e: &Value) {
    let sel: Vec<i64> = e.get("biomes").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let text = if sel.is_empty() { "In every biome".to_string() } else { format!("Only in {} biomes", sel.len()) };
    ui.horizontal(|ui| {
        ui.label("Biomes:").on_hover_text("Limit this carver to columns of the ticked biomes. None ticked = every biome.");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.menu_button(text, |ui| {
                if ui.add_enabled(!sel.is_empty(), egui::Button::new("Every biome")).clicked() {
                    ops.push(Op::Set(format!("carvers.extra[{i}].biomes"), json!([])));
                }
                for (id, name) in biome_choices(cx.cur) {
                    let mut on = sel.contains(&id);
                    if ui.checkbox(&mut on, name).changed() {
                        ops.push(toggle_biome_edit(cx.cur, false, i, id));
                    }
                }
            });
        });
    });
}

/// The deep band's stone mix.
pub fn stone_mix(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    egui::CollapsingHeader::new(RichText::new("Stone mix").strong()).id_salt("stone-mix-sec").default_open(true).show(ui, |ui| {
        ui.weak("Soft blotches of other blocks in the deep stone (gravel, dirt, obsidian ...). Each entry turns about the share you set of the stone between its heights into its block; ores and lava lakes come after it.");
        let Some(list) = get(cx.cur, "deep.stone_mix").and_then(Value::as_array) else { return };
        let mut removed = None;
        for (i, m) in list.iter().enumerate() {
            let f = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let head = RichText::new(format!("{}   {} % of y {}..{}", block_name(f("block") as i64), num(f("fraction") * 100.0), f("min_y") as i64, f("max_y") as i64)).strong().color(accent(ui));
            egui::CollapsingHeader::new(head).id_salt(("stone-mix", i)).default_open(true).show(ui, |ui| {
                egui::Grid::new(("stone-mix-grid", i)).num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    let p = |k: &str| format!("deep.stone_mix[{i}].{k}");
                    field(ui, cx, ops, &p("block"), "Block", "The block that replaces stone in the blotches (any block the generator can place).", Kind::Block, String::new());
                    field(ui, cx, ops, &p("fraction"), "Share of the stone", "About this share (0 to 1) of the stone in the height range becomes the block.", float_kind(0.0, 1.0), "(0 to 1)".into());
                    field(ui, cx, ops, &p("scale"), "Blotch width (blocks)", "How wide the blotches are.", float_kind(8.0, 128.0), "(8 to 128)".into());
                    field(ui, cx, ops, &p("min_y"), "Lowest y", "The lowest layer of the blotches (y -128 to -1).", int_kind(-DEEP_ROWS, -1), String::new());
                    field(ui, cx, ops, &p("max_y"), "Highest y", "The highest layer of the blotches.", int_kind(-DEEP_ROWS, -1), String::new());
                });
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this entry").small()).clicked() {
                    removed = Some(i);
                }
            });
        }
        if let Some(i) = removed {
            ops.push(remove_edit(cx.cur, "deep.stone_mix", i));
        }
        if ui.add_enabled(!cx.read_only && list.len() < mc_worldgen_config::MAX_STONE_MIX, egui::Button::new("Add a blotch type")).on_hover_text("A new gravel entry; change its block and numbers").clicked() {
            ops.push(add_mix_edit(cx.cur));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::{preset, WorldgenConfig};

    fn editor() -> Editor {
        Editor::new(preset("vanilla").unwrap())
    }

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Op) {
        let op = op(&e.doc().clone());
        match op {
            Op::Set(p, v) => {
                e.set(&p, v, 1.0).unwrap();
            }
            Op::Many(edits, key) => {
                e.set_many(&edits, &key, 1.0).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    #[test]
    fn every_preset_applies_validates_and_is_recognised_on_both_pages() {
        for deep in [false, true] {
            let mut e = editor();
            assert_eq!(current_preset(e.doc(), deep), Some("vanilla"));
            for p in presets_for(deep) {
                let op = preset_edit(e.doc(), p.id, deep).unwrap();
                apply(&mut e, |_| op);
                assert!(e.issues().is_empty(), "{} (deep {deep}): {:?}", p.id, e.issues());
                assert_eq!(current_preset(e.doc(), deep), Some(p.id));
            }
        }
        assert!(preset_edit(editor().doc(), "nope", false).is_none());
    }

    #[test]
    fn presets_change_the_hash_only_when_they_change_something_and_vanilla_is_the_pinned_one() {
        let mut e = editor();
        let vanilla = e.hash().to_string();
        apply(&mut e, |d| preset_edit(d, "big-caverns", false).unwrap());
        assert_ne!(e.hash(), vanilla);
        apply(&mut e, |d| preset_edit(d, "vanilla", false).unwrap());
        assert_eq!(e.hash(), vanilla, "back to vanilla = the vanilla hash");
        assert_eq!(e.hash(), WorldgenConfig::vanilla().content_hash());
    }

    #[test]
    fn extras_are_added_edited_filtered_by_biome_and_removed() {
        for deep in [false, true] {
            let mut e = editor();
            // (a volcano hollow needs a tall world and a region: it has its own tests)
            let kinds: Vec<ExtraKind> = ExtraKind::ALL.into_iter().filter(|k| *k != ExtraKind::Cavity).collect();
            for &kind in &kinds {
                apply(&mut e, |d| add_extra_edit(d, kind, deep));
            }
            assert!(e.issues().is_empty(), "{:?}", e.issues());
            let root = carver_root(deep);
            assert_eq!(list_len(e.doc(), &format!("{root}.extra")), kinds.len());
            // a value edit
            e.set(&format!("{root}.extra[1].size"), json!(5.0), 2.0).unwrap();
            assert!(e.issues().is_empty());
            // out of range = a problem on the row's path
            e.set(&format!("{root}.extra[1].size"), json!(50.0), 3.0).unwrap();
            assert!(e.issues().iter().any(|i| i.path == format!("{root}.extra[1].size")), "{:?}", e.issues());
            e.set(&format!("{root}.extra[1].size"), json!(5.0), 4.0).unwrap();
            // biomes
            apply(&mut e, |d| toggle_biome_edit(d, deep, 0, 4));
            apply(&mut e, |d| toggle_biome_edit(d, deep, 0, 1));
            assert_eq!(get(e.doc(), &format!("{root}.extra[0].biomes")), Some(&json!([1, 4])));
            apply(&mut e, |d| toggle_biome_edit(d, deep, 0, 4));
            assert_eq!(get(e.doc(), &format!("{root}.extra[0].biomes")), Some(&json!([1])));
            assert!(e.issues().is_empty());
            // removal
            apply(&mut e, |d| remove_edit(d, &format!("{root}.extra"), 0));
            assert_eq!(list_len(e.doc(), &format!("{root}.extra")), kinds.len() - 1);
            // the page badge counts the entries
            let cx = Cx { cur: e.doc(), vanilla: &editor().doc().clone(), issues: e.issues(), read_only: false, focus_ore: None, reg_names: &[] };
            let (changed, _) = crate::ui_pages::page_stats(if deep { crate::schema::Page::Deep } else { crate::schema::Page::Caves }, &cx);
            assert!(changed >= 2);
        }
    }

    #[test]
    fn the_stone_mix_is_added_edited_and_removed() {
        let mut e = editor();
        apply(&mut e, add_mix_edit);
        apply(&mut e, add_mix_edit);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        e.set("deep.stone_mix[1].block", json!(3), 1.0).unwrap();
        e.set("deep.stone_mix[1].fraction", json!(0.4), 2.0).unwrap();
        assert!(e.issues().is_empty());
        e.set("deep.stone_mix[1].block", json!(0), 3.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "deep.stone_mix[1].block"));
        e.set("deep.stone_mix[1].block", json!(3), 4.0).unwrap();
        apply(&mut e, |d| remove_edit(d, "deep.stone_mix", 0));
        assert_eq!(list_len(e.doc(), "deep.stone_mix"), 1);
        assert_eq!(get(e.doc(), "deep.stone_mix[0].block"), Some(&json!(3)));
    }

    #[test]
    fn the_controls_agree_with_the_validator_ranges() {
        // each extra carver field at the edge of its control range validates; one step outside does not
        for kind in ExtraKind::ALL.into_iter().filter(|k| *k != ExtraKind::Cavity) {
            for deep in [false, true] {
                let rows = if deep { DEEP_ROWS } else { SURFACE_ROWS };
                let root = carver_root(deep);
                let mut e = editor();
                apply(&mut e, |d| add_extra_edit(d, kind, deep));
                let (fl, fh) = kind.frequency_range();
                let (sl, sh) = kind.size_range();
                let path = |k: &str| format!("{root}.extra[0].{k}");
                let ok = |e: &mut Editor, k: &str, v: Value| {
                    e.set(&path(k), v, 1.0).unwrap();
                    e.issues().iter().all(|i| i.path != path(k))
                };
                for (k, lo, hi) in [("frequency", fl, fh), ("size", sl, sh)] {
                    assert!(ok(&mut e, k, json!(lo)) && ok(&mut e, k, json!(hi)), "{k} edges");
                    assert!(!ok(&mut e, k, json!(lo - 0.01)) && !ok(&mut e, k, json!(hi + 0.01)), "{k} outside");
                    e.set(&path(k), if k == "size" { json!(sl) } else { json!(fl.max(0.5).min(fh)) }, 1.0).unwrap();
                }
                e.set(&path("min_y"), json!(1), 1.0).unwrap();
                e.set(&path("max_y"), json!(rows - 2), 1.0).unwrap();
                assert!(ok(&mut e, "min_y", json!(1)) && ok(&mut e, "max_y", json!(rows - 2)));
                assert!(!ok(&mut e, "max_y", json!(rows - 1)) && !ok(&mut e, "min_y", json!(0)));
                e.set(&path("max_y"), json!(rows - 2), 1.0).unwrap();
                e.set(&path("min_y"), json!(1), 1.0).unwrap();
                assert!(ok(&mut e, "fill_level", json!(0)) && ok(&mut e, "fill_level", json!(rows - 1)) && !ok(&mut e, "fill_level", json!(rows)));
            }
        }
    }
}
