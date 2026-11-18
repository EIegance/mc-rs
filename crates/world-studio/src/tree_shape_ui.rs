//! The rows of the "Custom shape" tree base in the custom tree editor: trunk, branches, canopy, roots. They edit `custom_trees[i].shape.*` of the
//! document through the same `Op`s as every other row; the height, the log and leaf blocks and the ground come from the editor's ordinary rows.

use egui::Ui;
use mc_worldgen_config::TreeShape;
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{control, Cx, Op};

pub const TRUNK_STYLES: [(&str, &str); 3] = [("straight", "Straight"), ("bent", "Bent"), ("forked", "Forked")];
pub const CANOPY_SHAPES: [(&str, &str); 6] = [
    ("sphere", "Sphere"),
    ("blob", "Blob (ragged sphere)"),
    ("cone", "Cone"),
    ("umbrella", "Flat umbrella"),
    ("droopy", "Droopy (willow)"),
    ("layered", "Layered rings (spruce)"),
];
pub const ROOT_STYLES: [(&str, &str); 3] = [("none", "None"), ("flare", "Flare at the base"), ("exposed", "Exposed roots")];

/// The default shape as a document value (a new Custom shape tree starts from it, so every row has a value to edit).
pub fn default_shape_json() -> Value {
    serde_json::to_value(TreeShape::default()).unwrap_or(Value::Null)
}

/// A new custom tree document of `base`.
pub fn new_tree(name: &str, base: &str) -> Value {
    let mut t = json!({"name": name, "base": base});
    if base == "shape" {
        // every number is written out: a later change to the defaults never reaches a tree that already exists
        t["shape"] = default_shape_json();
        t["height"] = json!([5, 8]);
    }
    t
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).strong());
    ui.end_row();
}

#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, cx: &Cx, tp: &str, rel: &str, label: &str, tip: &str, kind: Kind, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    one(ui, cx, &format!("{tp}.shape.{rel}"), kind, ops);
    ui.end_row();
}

fn one(ui: &mut Ui, cx: &Cx, path: &str, kind: Kind, ops: &mut Vec<Op>) {
    if let Some(cur) = get(cx.cur, path) {
        let bad = cx.issues.iter().any(|i| i.path == path || path.starts_with(&format!("{}[", i.path)));
        if let Some(v) = control(ui, path, kind, cur, bad) {
            ops.push(Op::Set(path.to_string(), v));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn range_row(ui: &mut Ui, cx: &Cx, tp: &str, rel: &str, label: &str, tip: &str, kind: Kind, ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    ui.horizontal(|ui| {
        ui.weak("from");
        one(ui, cx, &format!("{tp}.shape.{rel}[0]"), kind, ops);
        ui.weak("to");
        one(ui, cx, &format!("{tp}.shape.{rel}[1]"), kind, ops);
    });
    ui.end_row();
}

const FRAC: Kind = Kind::Float { lo: 0.0, hi: 1.0, open_lo: false };

/// The shape rows of custom tree `tp` (`t` is its document value), inside the editor's two column grid.
pub fn rows(ui: &mut Ui, cx: &Cx, tp: &str, t: &Value, ops: &mut Vec<Op>) {
    let sp = format!("{tp}.shape");
    if t.get("shape").is_none() {
        // a tree written by hand without a shape: one click puts the defaults in, to edit
        ui.label("Shape").on_hover_text("This tree has no shape settings yet: the world does not grow it until it has them (Edit the shape puts the defaults in)");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            if ui.button("Edit the shape").clicked() {
                ops.push(Op::Set(sp.clone(), default_shape_json()));
            }
        });
        ui.end_row();
        return;
    }
    let style = get(cx.cur, &format!("{sp}.trunk.style")).and_then(Value::as_str).unwrap_or("straight").to_string();
    ui.add_enabled_ui(!cx.read_only, |ui| {
        heading(ui, "Trunk");
        row(ui, cx, tp, "trunk.thickness", "Thickness", "1 = a single log, 2 = 2 x 2", Kind::Int { lo: 1, hi: 2 }, ops);
        row(ui, cx, tp, "trunk.style", "Style", "Straight up, bent over at one height, or forked into 2 or 3 tops", Kind::Choice(&TRUNK_STYLES), ops);
        if style != "straight" {
            let (lean, at) = if style == "bent" { ("Lean angle", "Bend height") } else { ("Fork lean angle", "Fork height") };
            row(ui, cx, tp, "trunk.lean_angle", lean, "Degrees from vertical (0 to 60)", Kind::Int { lo: 0, hi: 60 }, ops);
            row(ui, cx, tp, "trunk.bend_height", at, "Where the trunk bends or forks, as a fraction of its height (0.1 to 0.9)", Kind::Float { lo: 0.1, hi: 0.9, open_lo: false }, ops);
        }
        if style == "forked" {
            row(ui, cx, tp, "trunk.tops", "Tops", "How many tops the fork has (2 or 3)", Kind::Int { lo: 2, hi: 3 }, ops);
        }
        row(ui, cx, tp, "trunk.random_lean", "Random lean", "The whole trunk leans a random 0 to this many degrees toward a random side (0 = never)", Kind::Int { lo: 0, hi: 30 }, ops);
        heading(ui, "Branches");
        range_row(ui, cx, tp, "branches.count", "Count", "How many branches (0 = none)", Kind::Int { lo: 0, hi: 12 }, ops);
        range_row(ui, cx, tp, "branches.length", "Length", "Blocks along a branch", Kind::Int { lo: 1, hi: 10 }, ops);
        row(ui, cx, tp, "branches.angle", "Angle up", "Degrees up from horizontal (0 to 80); the logs lie along the branch", Kind::Int { lo: 0, hi: 80 }, ops);
        row(ui, cx, tp, "branches.start", "Start height", "Where the lowest branch may start, as a fraction of the trunk (0 to 0.9)", Kind::Float { lo: 0.0, hi: 0.9, open_lo: false }, ops);
        heading(ui, "Canopy");
        row(ui, cx, tp, "canopy.shape", "Shape", "Sphere, ragged blob, cone, flat umbrella, droopy willow or layered rings", Kind::Choice(&CANOPY_SHAPES), ops);
        range_row(ui, cx, tp, "canopy.radius", "Radius", "Blocks from the trunk to the edge of the widest layer (1 to 8)", Kind::Int { lo: 1, hi: 8 }, ops);
        row(ui, cx, tp, "canopy.height", "Height", "How many rows of leaves (an umbrella has 1 to 3)", Kind::Int { lo: 1, hi: 16 }, ops);
        row(ui, cx, tp, "canopy.density", "Density", "The share of leaves that grow (0 to 1); the core around the top of the trunk always does", FRAC, ops);
        row(ui, cx, tp, "canopy.at_branch_ends", "On branch ends", "A smaller canopy of the same shape on the end of every branch", Kind::Bool, ops);
        heading(ui, "Roots");
        row(ui, cx, tp, "roots", "Roots", "Logs flaring out at the foot of the trunk, or a few roots running over and into the ground", Kind::Choice(&ROOT_STYLES), ops);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoration_ui::{add_custom_tree, set_custom_base};
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::{CanopyShape, RootStyle, TrunkStyle, WorldgenConfig};

    fn editor() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        run(&mut e, |_| Some(op), 0.0);
        e
    }

    fn run(e: &mut Editor, op: impl FnOnce(&Value) -> Option<Op>, now: f64) {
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

    #[test]
    fn the_name_lists_match_the_config_enums() {
        for (k, (id, label)) in TrunkStyle::ALL.into_iter().zip(TRUNK_STYLES) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        for (k, (id, label)) in CanopyShape::ALL.into_iter().zip(CANOPY_SHAPES) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        for (k, (id, label)) in RootStyle::ALL.into_iter().zip(ROOT_STYLES) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        assert!(default_shape_json().get("canopy").is_some());
    }

    #[test]
    fn a_shape_tree_is_added_edited_validated_and_survives_a_base_change() {
        let mut e = editor();
        run(&mut e, |d| add_custom_tree(d, 0, "shape"), 1.0);
        let tp = "band_biomes[0].decoration.custom_trees[0]";
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0].get("shape").is_some());
        // the rows' edits are plain sets under shape.*
        run(&mut e, |_| Some(Op::Set(format!("{tp}.shape.canopy.shape"), json!("cone"))), 2.0);
        run(&mut e, |_| Some(Op::Set(format!("{tp}.shape.canopy.radius[1]"), json!(5))), 3.0);
        run(&mut e, |_| Some(Op::Set(format!("{tp}.shape.trunk.style"), json!("forked"))), 4.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let t = &e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[0];
        let s = t.shape.as_ref().unwrap();
        assert_eq!((s.canopy.shape, s.canopy.radius, s.trunk.style), (CanopyShape::Cone, [2, 5], TrunkStyle::Forked));
        // a number out of range is refused on its field
        run(&mut e, |_| Some(Op::Set(format!("{tp}.shape.canopy.density"), json!(3.0))), 5.0);
        assert!(e.issues().iter().any(|i| i.path == format!("{tp}.shape.canopy.density")), "{:?}", e.issues());
        run(&mut e, |_| Some(Op::Set(format!("{tp}.shape.canopy.density"), json!(0.7))), 6.0);
        // another base takes the shape away; going back to the shape base brings the defaults
        run(&mut e, |d| set_custom_base(d, 0, 0, "oak"), 7.0);
        assert!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0].get("shape").is_none());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        run(&mut e, |d| set_custom_base(d, 0, 0, "shape"), 8.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let t = &e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[0];
        assert_eq!(t.shape, Some(TreeShape::default()));
    }

    #[test]
    fn the_rows_draw_headless_with_and_without_a_shape() {
        let ctx = egui::Context::default();
        let mut e = editor();
        run(&mut e, |d| add_custom_tree(d, 0, "shape"), 1.0);
        let tp = "band_biomes[0].decoration.custom_trees[0]";
        let doc = e.doc().clone();
        let issues = e.issues().to_vec();
        let vanilla = doc.clone();
        let cx = Cx { cur: &doc, vanilla: &vanilla, issues: &issues, read_only: false, focus_ore: None, reg_names: &[] };
        let t = doc["band_biomes"][0]["decoration"]["custom_trees"][0].clone();
        let mut ops = Vec::new();
        crate::ui_pages::test_frame(&ctx, |ui| rows(ui, &cx, tp, &t, &mut ops));
        assert!(ops.is_empty(), "drawing changes nothing");
        // without a shape: one button that writes the defaults
        let bare = json!({"name": "x", "base": "shape"});
        crate::ui_pages::test_frame(&ctx, |ui| rows(ui, &cx, tp, &bare, &mut ops));
        assert!(ops.is_empty());
    }
}
