//! Rock formations in the Studio (WG-FORM, `formations` in the config): one row per formation definition with the shape, the size ranges, the
//! material, the dressing of the top and the placement masks. Every edit is a whole-formation `Op::Set` built from the parsed definition, so the
//! document keeps what it does not name. The pure builders (`add_formation_op`, `edit`) are tested without a window.

use egui::{self, Ui};
use mc_worldgen_config::{DistRange, DistanceCond, DistanceTarget, Formation, FormationKind, FormationMaterial, FormationNoise, FormationTop, HeightFrom, MAX_FORMATIONS};
use serde_json::Value;

use crate::model::get;
use crate::ui_pages::{Cx, Op};

const TIP_SPACING: &str = "Size of the lattice cell (blocks): at most one candidate per cell, so this sets how far apart formations of this kind can be.";
const TIP_CHANCE: &str = "The chance (0 to 1) that a cell has a candidate, before the placement tests below remove some.";
const TIP_RADIUS: &str = "Radius in blocks (a leg for an arch, the cap for a hoodoo). Each formation draws its own from this range.";
const TIP_HEIGHT: &str = "Height in blocks, measured as the 'from' box says. Each formation draws its own from this range.";
const TIP_FOOT: &str = "How far (blocks) the body reaches below the ground at its centre, so it meets uneven ground and the sea floor.";
const TIP_FILTER: &str = "Placement masks. Every test that is empty or off passes. The tests read the column at the formation's centre.";

/// The edit that sets formation `i` after `change` (one that does not parse gives `None`).
#[cfg(test)]
pub fn edit(cur: &Value, i: usize, change: impl FnOnce(&mut Formation)) -> Option<Op> {
    let path = format!("formations[{i}]");
    let mut f: Formation = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    change(&mut f);
    Some(Op::Set(path, serde_json::to_value(&f).ok()?))
}

/// A new formation of `kind` at the end of the list.
pub fn add_formation_op(cur: &Value, kind: FormationKind) -> Op {
    let mut v = get(cur, "formations").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut f = Formation::new(kind);
    f.name = format!("{} {}", kind.title(), v.len() + 1);
    v.push(serde_json::to_value(&f).unwrap_or(Value::Null));
    Op::Set("formations".into(), Value::Array(v))
}

/// A ready-made sea stack: pillars of stone in shallow water near land.
pub fn sea_stacks() -> Formation {
    let mut f = Formation::new(FormationKind::Pillar);
    f.name = "Sea stacks".into();
    f.spacing = 40;
    f.chance = 0.5;
    f.radius = [2.0, 5.0];
    f.height = [4.0, 16.0];
    f.height_from = HeightFrom::Sea;
    f.filter.biomes = vec![0, 10];
    f.filter.depth = Some(DistRange { min: Some(2.0), max: Some(14.0) });
    f.filter.distance = vec![DistanceCond { to: DistanceTarget::Land, min: None, max: Some(48.0) }];
    f
}

fn material_label(m: &FormationMaterial) -> &'static str {
    match m {
        FormationMaterial::Stone => "Stone",
        FormationMaterial::Strata(_) => "Strata (bands)",
        FormationMaterial::Block { .. } => "One block",
    }
}

fn kind_combo(ui: &mut Ui, salt: usize, kind: &mut FormationKind) {
    egui::ComboBox::from_id_salt(("form-kind", salt)).width(170.0).selected_text(kind.title()).show_ui(ui, |ui| {
        for k in FormationKind::ALL {
            ui.selectable_value(kind, k, k.title());
        }
    });
}

fn range_f32(ui: &mut Ui, r: &mut [f32; 2], lo: f32, hi: f32, speed: f64, tip: &str, suffix: &str) {
    ui.add(egui::DragValue::new(&mut r[0]).range(lo..=hi).speed(speed).prefix("from ").suffix(suffix)).on_hover_text(tip);
    ui.add(egui::DragValue::new(&mut r[1]).range(lo..=hi).speed(speed).prefix("to ").suffix(suffix)).on_hover_text(tip);
    if r[1] < r[0] {
        r[1] = r[0];
    }
}

fn opt_range(ui: &mut Ui, label: &str, r: &mut Option<DistRange>, tip: &str) {
    ui.horizontal(|ui| {
        let mut on = r.is_some();
        if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
            *r = on.then(DistRange::default);
        }
        if let Some(v) = r {
            let (mut lo, mut hi) = (v.min.unwrap_or(-64.0), v.max.unwrap_or(512.0));
            let (mut has_lo, mut has_hi) = (v.min.is_some(), v.max.is_some());
            ui.checkbox(&mut has_lo, "min");
            ui.add_enabled(has_lo, egui::DragValue::new(&mut lo).range(-4096.0..=4096.0).speed(1.0).suffix(" blocks"));
            ui.checkbox(&mut has_hi, "max");
            ui.add_enabled(has_hi, egui::DragValue::new(&mut hi).range(-4096.0..=4096.0).speed(1.0).suffix(" blocks"));
            v.min = has_lo.then_some(lo);
            v.max = has_hi.then_some(hi);
        }
    });
}

/// The "Formations" block of the placement page.
pub fn formations_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    let list: Vec<Formation> = get(cx.cur, "formations").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()).unwrap_or_default();
    let biomes = crate::surface::all_biomes(cx.cur);
    crate::vertical::collapsing_open(ui, "Rock formations (sea stacks, buttes, spires, arches, boulders)", "sec-formations", |ui| {
        ui.weak("Shapes of rock written into the terrain on a lattice: pure functions of the seed, so a formation crossing a chunk border is whole. They stand on the finished surface and only fill air and water.");
        for (i, f) in list.iter().enumerate() {
            let mut e = f.clone();
            ui.group(|ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(150.0).hint_text("name"));
                        kind_combo(ui, i, &mut e.kind);
                        ui.checkbox(&mut e.hidden, "hidden").on_hover_text("A hidden formation stays in the document but is not generated.");
                    });
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut e.spacing).range(16..=2048).speed(2.0).prefix("spacing ").suffix(" blocks")).on_hover_text(TIP_SPACING);
                        ui.add(egui::DragValue::new(&mut e.chance).range(0.0..=1.0).speed(0.01).prefix("chance ")).on_hover_text(TIP_CHANCE);
                        ui.add(egui::DragValue::new(&mut e.foot).range(0..=32).speed(0.5).prefix("foot ").suffix(" blocks")).on_hover_text(TIP_FOOT);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Radius");
                        range_f32(ui, &mut e.radius, 1.0, 48.0, 0.25, TIP_RADIUS, " blocks");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Height");
                        range_f32(ui, &mut e.height, 1.0, if e.height_from == HeightFrom::Absolute { 511.0 } else { 192.0 }, 0.5, TIP_HEIGHT, " blocks");
                        egui::ComboBox::from_id_salt(("form-from", i)).selected_text(match e.height_from {
                            HeightFrom::Ground => "above the ground",
                            HeightFrom::Sea => "above the sea",
                            HeightFrom::Absolute => "top at y",
                        }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut e.height_from, HeightFrom::Ground, "above the ground");
                            ui.selectable_value(&mut e.height_from, HeightFrom::Sea, "above the sea");
                            ui.selectable_value(&mut e.height_from, HeightFrom::Absolute, "top at y");
                        }).response.on_hover_text("What the height is measured from: the ground at the centre (the sea floor for a sea stack), the water surface, or an absolute y.");
                    });
                    ui.horizontal(|ui| {
                        let mut taper = e.taper_or_default();
                        if ui.add(egui::DragValue::new(&mut taper).range(0.0..=1.0).speed(0.01).prefix("taper ")).on_hover_text("How much the radius shrinks towards the top (spire: the curvature of the needle; butte: the depth of the ledges).").changed() {
                            e.taper = Some(taper);
                        }
                        let mut n = e.noise.unwrap_or(FormationNoise { scale: 6.0, amount: 0.0 });
                        ui.add(egui::DragValue::new(&mut n.scale).range(1.0..=128.0).speed(0.5).prefix("wobble size ").suffix(" blocks")).on_hover_text("Size of the bumps in the walls and the eroded top.");
                        ui.add(egui::DragValue::new(&mut n.amount).range(0.0..=1.0).speed(0.01).prefix("wobble ")).on_hover_text("How strongly the walls bump (0 = smooth) and how ragged the top is.");
                        e.noise = (n.amount > 0.0).then_some(n);
                    });
                    match e.kind {
                        FormationKind::Arch => {
                            ui.horizontal(|ui| {
                                ui.label("Span");
                                range_f32(ui, &mut e.span, 4.0, 64.0, 0.5, "The distance between the two legs of an arch.", " blocks");
                            });
                        }
                        FormationKind::Butte => {
                            ui.add(egui::DragValue::new(&mut e.steps).range(1..=8).prefix("ledges ")).on_hover_text("The number of steps in the walls of a butte.");
                        }
                        FormationKind::Hoodoo => {
                            ui.add(egui::DragValue::new(&mut e.neck).range(0.2..=0.9).speed(0.01).prefix("neck ")).on_hover_text("The radius of the neck as a share of the cap's.");
                        }
                        FormationKind::Yardang => {
                            ui.horizontal(|ui| {
                                ui.label("Length");
                                range_f32(ui, &mut e.span, 4.0, 64.0, 0.5, "The length of a yardang, nose to tail. All yardangs of one formation point the same way.", " blocks");
                            });
                        }
                        FormationKind::Crater | FormationKind::Sinkhole => {
                            ui.horizontal(|ui| {
                                if e.kind == FormationKind::Crater {
                                    ui.add(egui::DragValue::new(&mut e.neck).range(0.2..=0.9).speed(0.01).prefix("bowl ")).on_hover_text("The radius of the bowl as a share of the radius.");
                                }
                                ui.add(egui::DragValue::new(&mut e.pool).range(0..=mc_worldgen_config::MAX_FORMATION_POOL).prefix("pool ").suffix(" blocks"))
                                    .on_hover_text("Blocks of fluid in the hollow (0 = dry). A crater's pool stays one block under its rim; a sinkhole's fills its lowest rows.");
                                let mut lava = e.fluid == mc_worldgen_config::FormationFluid::Lava;
                                if ui.checkbox(&mut lava, "lava").on_hover_text("The pool holds lava instead of water.").changed() {
                                    e.fluid = if lava { mc_worldgen_config::FormationFluid::Lava } else { mc_worldgen_config::FormationFluid::Water };
                                }
                            });
                        }
                        _ => {}
                    }
                    ui.horizontal(|ui| {
                        ui.label("Material");
                        egui::ComboBox::from_id_salt(("form-mat", i)).selected_text(material_label(&e.material)).show_ui(ui, |ui| {
                            if ui.selectable_label(matches!(e.material, FormationMaterial::Stone), "Stone").clicked() {
                                e.material = FormationMaterial::Stone;
                            }
                            if ui.selectable_label(matches!(e.material, FormationMaterial::Block { .. }), "One block").clicked() && !matches!(e.material, FormationMaterial::Block { .. }) {
                                e.material = FormationMaterial::Block { block: 48, meta: 0 };
                            }
                            if ui.selectable_label(matches!(e.material, FormationMaterial::Strata(_)), "Strata (bands)").clicked() && !matches!(e.material, FormationMaterial::Strata(_)) {
                                e.material = FormationMaterial::Strata(mesa_bands());
                            }
                        });
                        if let FormationMaterial::Block { block, meta } = &mut e.material {
                            ui.add(egui::DragValue::new(block).range(1..=255).prefix("id ")).on_hover_text("Block id (for example 48 mossy cobblestone, 1 stone, 24 sandstone).");
                            let mut m = *meta as i32;
                            ui.add(egui::DragValue::new(&mut m).range(0..=15).prefix("meta "));
                            *meta = m as u8;
                            ui.weak(crate::schema::block_name_meta(i64::from(*block), i64::from(*meta)));
                        }
                    });
                    // (Studio audit C) the band list, shared with a surface biome's rock strata
                    if let FormationMaterial::Strata(s) = &mut e.material {
                        ui.indent(("form-strata", i), |ui| {
                            crate::strata_ui::strata_widget(ui, ("form", i), s, !cx.read_only, false);
                        });
                    }
                    ui.horizontal(|ui| {
                        let mut on = e.top.is_some();
                        if ui.checkbox(&mut on, "Dress the top").on_hover_text("Put a block on the highest exposed block of the body (grass on a mesa top, sand on a dune stack) and a filler under it.").changed() {
                            e.top = on.then_some(FormationTop { block: 2, meta: 0, filler_block: Some(3), filler_meta: 0, depth: 3 });
                        }
                        if let Some(t) = &mut e.top {
                            ui.add(egui::DragValue::new(&mut t.block).range(1..=255).prefix("top id "));
                            let mut tm = i32::from(t.meta);
                            ui.add(egui::DragValue::new(&mut tm).range(0..=15).prefix("meta "));
                            t.meta = tm as u8;
                            let mut fb = t.filler_block.unwrap_or(t.block);
                            ui.add(egui::DragValue::new(&mut fb).range(1..=255).prefix("filler id "));
                            t.filler_block = Some(fb);
                            let mut fm = i32::from(t.filler_meta);
                            ui.add(egui::DragValue::new(&mut fm).range(0..=15).prefix("meta "));
                            t.filler_meta = fm as u8;
                            ui.weak(format!("{} over {}", crate::schema::block_name_meta(i64::from(t.block), i64::from(t.meta)), crate::schema::block_name_meta(i64::from(fb), i64::from(t.filler_meta))));
                            ui.add(egui::DragValue::new(&mut t.depth).range(1..=8).prefix("depth ").suffix(" blocks"));
                        }
                    });
                    ui.collapsing("Where it stands", |ui| {
                        ui.weak(TIP_FILTER);
                        ui.horizontal(|ui| {
                            ui.label("Biomes").on_hover_text("The biome of the centre column (none = any).");
                            crate::surface::id_list_of(ui, &biomes, ("form-biomes", i), &mut e.filter.biomes);
                        });
                        opt_range(ui, "Water depth", &mut e.filter.depth, "The depth of the water over the ground at the centre; 0 on land.");
                        opt_range(ui, "Ground height", &mut e.filter.ground_y, "The y of the ground at the centre.");
                        opt_range(ui, "Distance to the ocean", &mut e.filter.ocean_distance, "Blocks from the centre to the nearest ocean column.");
                        let mut near_land = e.filter.distance.iter().find(|d| d.to == DistanceTarget::Land).and_then(|d| d.max);
                        let mut on = near_land.is_some();
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut on, "Near land").on_hover_text("Keep the formation within this many blocks of land (sea stacks stay near the coast).");
                            let mut v = near_land.unwrap_or(48.0);
                            ui.add_enabled(on, egui::DragValue::new(&mut v).range(4.0..=500.0).speed(1.0).suffix(" blocks"));
                            near_land = on.then_some(v);
                        });
                        e.filter.distance.retain(|d| d.to != DistanceTarget::Land);
                        if let Some(m) = near_land {
                            e.filter.distance.push(DistanceCond { to: DistanceTarget::Land, min: None, max: Some(m) });
                        }
                        let mut slope_on = e.filter.slope_max.is_some();
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut slope_on, "Slope limit").on_hover_text("The biggest height step to a neighbouring grid column (4 blocks away).");
                            let mut s = e.filter.slope_max.unwrap_or(4.0);
                            ui.add_enabled(slope_on, egui::DragValue::new(&mut s).range(0.0..=256.0).speed(0.25).suffix(" blocks"));
                            e.filter.slope_max = slope_on.then_some(s);
                        });
                    });
                });
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this formation").small()).clicked() {
                    ops.push(crate::surface::remove_entry(cx.cur, "formations", i));
                }
                crate::parts_ui::export_button(ui, crate::parts::Kind::Formation, &crate::parts::named(crate::parts::Kind::Formation, &f.name, i));
                for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("formations[{i}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{}: {}", p.path, p.message));
                }
            });
            if e != *f {
                if let Ok(v) = serde_json::to_value(&e) {
                    ops.push(Op::Set(format!("formations[{i}]"), v));
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            let room = !cx.read_only && list.len() < MAX_FORMATIONS;
            for k in FormationKind::ALL {
                if ui.add_enabled(room, egui::Button::new(format!("Add {}", k.title()))).clicked() {
                    ops.push(add_formation_op(cx.cur, k));
                }
            }
            if ui.add_enabled(room, egui::Button::new("Add sea stacks")).on_hover_text("Stone pillars in shallow water near the coast (the rock formations of a cliff coast).").clicked() {
                let mut v = get(cx.cur, "formations").and_then(Value::as_array).cloned().unwrap_or_default();
                v.push(serde_json::to_value(sea_stacks()).unwrap_or(Value::Null));
                ops.push(Op::Set("formations".into(), Value::Array(v)));
            }
        });
    });
}

/// The orange / red / white clay bands of a mesa butte.
pub fn mesa_bands() -> mc_worldgen_config::Strata {
    use mc_worldgen_config::StrataBand;
    mc_worldgen_config::Strata::new(vec![
        StrataBand::new(172, 0, 3),
        StrataBand::new(159, 1, 2),
        StrataBand::new(159, 14, 1),
        StrataBand::new(159, 0, 1),
        StrataBand::new(159, 1, 3),
        StrataBand::new(159, 12, 2),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn add_and_edit_keep_the_document_valid() {
        let cur = json!({ "formations": [] });
        let Op::Set(path, v) = add_formation_op(&cur, FormationKind::Butte) else { panic!() };
        assert_eq!(path, "formations");
        let cur = json!({ "formations": v });
        let op = edit(&cur, 0, |f| f.chance = 0.25).unwrap();
        let Op::Set(p, v) = op else { panic!() };
        assert_eq!(p, "formations[0]");
        let f: Formation = serde_json::from_value(v).unwrap();
        assert_eq!(f.chance, 0.25);
        assert_eq!(f.kind, FormationKind::Butte);
        assert!(edit(&cur, 3, |_| {}).is_none());
        let g = mc_worldgen_config::GenConfig { formations: vec![sea_stacks(), f], ..Default::default() };
        assert!(mc_worldgen_config::validate(&g).is_empty());
    }

    /// The user's case: "Add Boulder" on a vanilla document (the key is left out while the list is empty), then the biome filter round-trips.
    #[test]
    fn add_from_vanilla_and_the_biome_filter_round_trips() {
        use crate::model::Editor;
        let mut ed = Editor::new(mc_worldgen_config::WorldgenConfig::vanilla());
        for (n, k) in FormationKind::ALL.into_iter().enumerate() {
            let Op::Set(p, v) = add_formation_op(ed.doc(), k) else { panic!() };
            assert_eq!(ed.set(&p, v, n as f64 * 5.0), Ok(true), "Add {}", k.title());
        }
        let all = FormationKind::ALL.len();
        assert_eq!(ed.cfg().gen.formations.len(), all);
        let Op::Set(p, v) = edit(ed.doc(), 2, |f| f.filter.biomes = vec![4, 18]).unwrap() else { panic!() };
        assert_eq!(ed.set(&p, v, 99.0), Ok(true));
        assert_eq!(ed.cfg().gen.formations[2].filter.biomes, vec![4, 18]);
        assert_eq!(crate::model::get(ed.doc(), "formations[2].filter.biomes"), Some(&json!([4, 18])));
        assert!(ed.cfg().gen.formations[0].filter.biomes.is_empty());
        let Op::Set(p, v) = crate::surface::remove_entry(ed.doc(), "formations", 0) else { panic!() };
        assert_eq!(ed.set(&p, v, 120.0), Ok(true));
        assert_eq!(ed.cfg().gen.formations.len(), all - 1);
    }
}
