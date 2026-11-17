//! The decoration rows of a custom tree (TREES-T1): vines, cocoa pods, mushrooms, a snow cap, fallen leaves, fallen logs and a block at the foot.
//! Each is a switch; switching one on writes **every** number of the group (a later change to the defaults never reaches a tree already in a
//! config) and shows them beside it. They edit `custom_trees[i].decor.*` of the document; the live preview regrows with them.

use egui::Ui;
use mc_worldgen_config::{BaseBlock, CocoaDecor, FallenLeaves, FallenLogs, MushroomDecor, SnowDecor, TreeBase, VineDecor};
use serde_json::Value;

use crate::decoration_ui::set_custom_decor;
use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{control, Cx, Op};

pub const MUSHROOM_KINDS: [(&str, &str); 3] = [("brown", "Brown"), ("red", "Red"), ("both", "Brown and red")];
pub const MUSHROOM_SPOTS: [(&str, &str); 3] = [("base", "At the base"), ("trunk", "On the trunk"), ("both", "Base and trunk")];
pub const SNOW_MODES: [(&str, &str); 2] = [("cold", "In cold biomes"), ("always", "Always")];

const CHANCE: Kind = Kind::Float { lo: 0.0, hi: 1.0, open_lo: false };

/// A field of a decoration group: its key (path inside the group), label and control.
type Field = (&'static str, &'static str, Kind);

fn one(ui: &mut Ui, cx: &Cx, path: &str, kind: Kind, ops: &mut Vec<Op>) {
    if let Some(cur) = get(cx.cur, path) {
        let bad = cx.issues.iter().any(|i| i.path == path);
        if let Some(v) = control(ui, path, kind, cur, bad) {
            ops.push(Op::Set(path.to_string(), v));
        }
    }
}

/// One decoration: a switch that writes `default` (every number) and the fields beside it once on.
#[allow(clippy::too_many_arguments)]
fn group(ui: &mut Ui, cx: &Cx, tp: &str, sel: usize, i: usize, key: &str, label: &str, tip: &str, default: Value, fields: &[Field], ops: &mut Vec<Op>) {
    ui.label(label).on_hover_text(tip);
    let path = format!("{tp}.decor.{key}");
    let on = get(cx.cur, &path).is_some();
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let mut now = on;
            if ui.checkbox(&mut now, "").on_hover_text(tip).changed() {
                ops.extend(set_custom_decor(cx.cur, sel, i, key, now.then_some(default)));
            }
            if on {
                for (k, l, kind) in fields {
                    ui.weak(*l);
                    one(ui, cx, &format!("{path}.{k}"), *kind, ops);
                }
            }
        });
    });
    ui.end_row();
}

/// A group's default numbers as a document value.
macro_rules! default_json {
    ($e:expr) => {
        serde_json::to_value($e).unwrap_or(Value::Null)
    };
}

/// The decoration rows of custom tree `i` (`t` is its document value), in the editor's two column grid.
#[allow(clippy::too_many_arguments)]
pub fn rows(ui: &mut Ui, cx: &Cx, tp: &str, sel: usize, i: usize, _t: &Value, base: TreeBase, ops: &mut Vec<Op>) {
    ui.label(egui::RichText::new("Decorations").strong()).on_hover_text("Added after the tree grew, each with a chance and a random of its own; with none on the tree is unchanged");
    ui.end_row();
    let natural = if base == TreeBase::HugeMushroom { " (a huge mushroom has no logs or leaves: only the ground ones apply)" } else { "" };
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "vines",
        "Vines",
        &format!("Vines on the free sides of the trunk and hanging from the leaves{natural}"),
        default_json!(VineDecor::default()),
        &[("trunk", "trunk", CHANCE), ("leaves", "leaves", CHANCE), ("length", "longest", Kind::Int { lo: 1, hi: 10 })],
        ops,
    );
    group(ui, cx, tp, sel, i, "cocoa", "Cocoa pods", "Cocoa pods on the trunk: only on jungle logs (log 17, metadata 3), at most 6 a tree", default_json!(CocoaDecor::default()), &[("chance", "chance", CHANCE)], ops);
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "mushrooms",
        "Mushrooms",
        "Small mushrooms on the ground by the trunk, and/or shelf-like mushroom blocks on the lower trunk. Small ones may pop off in bright light",
        default_json!(MushroomDecor::default()),
        &[("chance", "chance", CHANCE), ("kind", "kind", Kind::Choice(&MUSHROOM_KINDS)), ("at", "where", Kind::Choice(&MUSHROOM_SPOTS))],
        ops,
    );
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "snow",
        "Snow cap",
        "A snow layer on the top leaves, in cold biomes or always. The preview shows it as if cold",
        default_json!(SnowDecor::default()),
        &[("mode", "when", Kind::Choice(&SNOW_MODES)), ("chance", "chance", CHANCE)],
        ops,
    );
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "fallen_leaves",
        "Fallen leaves",
        "Leaf blocks (that do not decay) lying on the ground around the tree",
        default_json!(FallenLeaves::default()),
        &[("chance", "chance", CHANCE), ("radius", "radius", Kind::Int { lo: 1, hi: 6 })],
        ops,
    );
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "fallen_logs",
        "Fallen logs",
        "Logs of the tree's own block, 2 or 3 long, lying on the ground 2 to 4 blocks from the trunk",
        default_json!(FallenLogs::default()),
        &[("count", "up to", Kind::Int { lo: 1, hi: 4 }), ("chance", "chance each", CHANCE)],
        ops,
    );
    group(
        ui,
        cx,
        tp,
        sel,
        i,
        "base_block",
        "Foot block",
        "Mossy cobblestone, or another block, in the ground under the trunk and (with a chance) around it",
        default_json!(BaseBlock::default()),
        &[("block.id", "block", Kind::Block), ("block.meta", "meta", Kind::Int { lo: 0, hi: 15 }), ("radius", "radius", Kind::Int { lo: 0, hi: 3 }), ("chance", "chance", CHANCE)],
        ops,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoration_ui::add_custom_tree;
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::{MushroomKind, MushroomSpot, SnowMode, WorldgenConfig};
    use serde_json::json;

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
        for (k, (id, label)) in MushroomKind::ALL.into_iter().zip(MUSHROOM_KINDS) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        for (k, (id, label)) in MushroomSpot::ALL.into_iter().zip(MUSHROOM_SPOTS) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
        for (k, (id, label)) in SnowMode::ALL.into_iter().zip(SNOW_MODES) {
            assert_eq!((k.id(), k.label()), (id, label));
        }
    }

    #[test]
    fn every_decoration_switches_on_with_all_its_numbers_edits_validates_and_switches_off() {
        let mut e = editor();
        run(&mut e, |d| add_custom_tree(d, 0, "jungle"), 1.0);
        let tp = "band_biomes[0].decoration.custom_trees[0]";
        let groups = ["vines", "cocoa", "mushrooms", "snow", "fallen_leaves", "fallen_logs", "base_block"];
        let defaults = [
            default_json!(VineDecor::default()),
            default_json!(CocoaDecor::default()),
            default_json!(MushroomDecor::default()),
            default_json!(SnowDecor::default()),
            default_json!(FallenLeaves::default()),
            default_json!(FallenLogs::default()),
            default_json!(BaseBlock::default()),
        ];
        for (n, (g, d)) in groups.iter().zip(defaults).enumerate() {
            run(&mut e, |doc| set_custom_decor(doc, 0, 0, g, Some(d.clone())), 2.0 + n as f64);
            assert!(e.issues().is_empty(), "{g}: {:?}", e.issues());
            // every number of the group is written out
            let written = &e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0]["decor"][g];
            assert_eq!(written, &d, "{g}");
        }
        let t = &e.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees[0];
        assert!(t.decor.is_some_and(|d| d.vines.is_some() && d.base_block.is_some()));
        // an edit of one number and an out of range one
        run(&mut e, |_| Some(Op::Set(format!("{tp}.decor.vines.length"), json!(6))), 20.0);
        assert!(e.issues().is_empty());
        run(&mut e, |_| Some(Op::Set(format!("{tp}.decor.snow.chance"), json!(1.5))), 21.0);
        assert!(e.issues().iter().any(|i| i.path == format!("{tp}.decor.snow.chance")), "{:?}", e.issues());
        run(&mut e, |_| Some(Op::Set(format!("{tp}.decor.snow.chance"), json!(0.5))), 22.0);
        run(&mut e, |_| Some(Op::Set(format!("{tp}.decor.base_block.block.id"), json!(9999))), 23.0);
        assert!(e.issues().iter().any(|i| i.path.contains("base_block.block.id")), "{:?}", e.issues());
        run(&mut e, |_| Some(Op::Set(format!("{tp}.decor.base_block.block.id"), json!(4))), 24.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // switching them off leaves the `decor` key with the last one
        for (n, g) in groups.iter().enumerate() {
            run(&mut e, |doc| set_custom_decor(doc, 0, 0, g, None), 30.0 + n as f64);
            assert!(e.issues().is_empty());
        }
        assert!(e.doc()["band_biomes"][0]["decoration"]["custom_trees"][0].get("decor").is_none());
    }

    #[test]
    fn the_rows_draw_headless_for_every_base_and_change_nothing() {
        let ctx = egui::Context::default();
        let mut e = editor();
        run(&mut e, |d| add_custom_tree(d, 0, "oak"), 1.0);
        run(&mut e, |d| set_custom_decor(d, 0, 0, "mushrooms", Some(default_json!(MushroomDecor::default()))), 2.0);
        let tp = "band_biomes[0].decoration.custom_trees[0]";
        let doc = e.doc().clone();
        let issues = e.issues().to_vec();
        let vanilla = doc.clone();
        let cx = Cx { cur: &doc, vanilla: &vanilla, issues: &issues, read_only: false, focus_ore: None, reg_names: &[] };
        let t = doc["band_biomes"][0]["decoration"]["custom_trees"][0].clone();
        let mut ops = Vec::new();
        for base in TreeBase::ALL {
            crate::ui_pages::test_frame(&ctx, |ui| rows(ui, &cx, tp, 0, 0, &t, base, &mut ops));
        }
        assert!(ops.is_empty(), "drawing changes nothing");
    }
}
