//! Rock strata (mesa bands) in the Studio (Studio audit C, finding 13): the band list widget the rock formations' "Strata (bands)" material
//! and a surface biome's `strata` share, the presets (mesa, sandstone), and the biome editor's "Rock strata" section. Every edit of a biome's
//! strata is one whole-list `Op::Set` of `band_biomes[i].strata` built from the parsed list, so the document keeps what the editor does not
//! name (a wobble noise set in the JSON view); the pure builders are tested without a window.

use egui::{self, RichText, Ui};
use mc_worldgen_config::{Strata, StrataBand, MAX_BAND_THICKNESS, MAX_STRATA, MAX_STRATA_BANDS};
use serde_json::Value;

use crate::model::get;
use crate::ui_pages::{Cx, Op};

/// The presets: (id, label, tooltip).
pub const PRESETS: [(&str, &str, &str); 2] = [
    ("mesa", "Mesa", "Orange, red, white and yellow clay bands, as on a mesa butte"),
    ("sandstone", "Sandstone", "Sandstone with smooth and chiseled layers and a thin hardened clay line, for a desert"),
];

/// A preset's strata, `None` for an unknown id.
pub fn preset(id: &str) -> Option<Strata> {
    match id {
        "mesa" => Some(crate::formations_ui::mesa_bands()),
        "sandstone" => Some(Strata::new(vec![
            StrataBand::new(24, 0, 3),
            StrataBand::new(24, 2, 1),
            StrataBand::new(24, 0, 2),
            StrataBand::new(172, 0, 1),
            StrataBand::new(24, 0, 2),
            StrataBand::new(24, 1, 1),
        ])),
        _ => None,
    }
}

/// The preset whose bands these are (`None` = the user's own list).
pub fn matching_preset(s: &Strata) -> Option<&'static str> {
    PRESETS.iter().map(|p| p.0).find(|id| preset(id).is_some_and(|p| p.bands == s.bands))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the widget

/// The strata widget: the band list (block, metadata, thickness; move, remove, add), the presets, the lean and the shuffle; with `heights`
/// also the optional lowest and highest y (a biome's strata; a formation's body has its own heights). Edits `s` in place; the caller compares
/// it with the value it started from and writes it back.
pub fn strata_widget(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug + Copy, s: &mut Strata, enabled: bool, heights: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Preset");
            let shown = matching_preset(s).and_then(|id| PRESETS.iter().find(|p| p.0 == id)).map_or("Your own", |p| p.1);
            egui::ComboBox::from_id_salt(("strata-preset", salt)).width(120.0).selected_text(shown).show_ui(ui, |ui| {
                for (id, label, tip) in PRESETS {
                    if ui.selectable_label(Some(id) == matching_preset(s), label).on_hover_text(tip).clicked() {
                        if let Some(p) = preset(id) {
                            // (a preset replaces the bands; the heights, the lean and the shuffle stay)
                            s.bands = p.bands;
                        }
                    }
                }
            })
            .response
            .on_hover_text("Replace the bands with a ready-made list");
            ui.weak(format!("repeats every {} blocks", s.period()));
        });
        let mut remove = None;
        let mut swap = None;
        let n = s.bands.len();
        for (j, b) in s.bands.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}.", j + 1));
                ui.add(egui::DragValue::new(&mut b.block).range(1..=255).prefix("id ")).on_hover_text("The block of this band (for example 172 hardened clay, 159 stained clay, 24 sandstone, 1 stone).");
                let mut m = i32::from(b.meta);
                ui.add(egui::DragValue::new(&mut m).range(0..=15).prefix("meta ")).on_hover_text("The block's metadata: the colour of stained clay (1 orange, 4 yellow, 12 brown, 14 red, 0 white), the kind of sandstone (1 chiseled, 2 smooth).");
                b.meta = m.clamp(0, 15) as u8;
                ui.add(egui::DragValue::new(&mut b.thickness).range(1..=MAX_BAND_THICKNESS).suffix(" thick")).on_hover_text("How many blocks tall this band is.");
                ui.weak(crate::schema::block_name(i64::from(b.block)));
                if ui.add_enabled(j > 0, egui::Button::new("^").small()).on_hover_text("Move up").clicked() {
                    swap = Some((j - 1, j));
                }
                if ui.add_enabled(j + 1 < n, egui::Button::new("v").small()).on_hover_text("Move down").clicked() {
                    swap = Some((j, j + 1));
                }
                if ui.add_enabled(n > 1, egui::Button::new("x").small()).on_hover_text("Remove this band (a stratum keeps at least one)").clicked() {
                    remove = Some(j);
                }
            });
        }
        if let Some((a, b)) = swap {
            s.bands.swap(a, b);
        }
        if let Some(j) = remove {
            s.bands.remove(j);
        }
        if ui.add_enabled(s.bands.len() < MAX_STRATA_BANDS, egui::Button::new("Add band").small()).on_hover_text(format!("A new band at the end, a copy of the last one (at most {MAX_STRATA_BANDS})")).clicked() {
            let last = s.bands.last().copied().unwrap_or(StrataBand::new(1, 0, 2));
            s.bands.push(last);
        }
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut s.tilt).range(-200.0..=200.0).speed(0.5).prefix("tilt ").suffix(" per 100")).on_hover_text("How much the bands lean: blocks of shift per 100 blocks along x.");
            ui.add(egui::DragValue::new(&mut s.tilt_z).range(-200.0..=200.0).speed(0.5).prefix("tilt z ").suffix(" per 100")).on_hover_text("How much the bands lean along z.");
            ui.checkbox(&mut s.shuffle, "shuffle").on_hover_text("Each world gets its own band order.");
        });
        if heights {
            ui.horizontal(|ui| {
                for (label, tip, v, start) in [
                    ("from y", "The lowest y the bands replace stone at. Off = from the bottom.", &mut s.min_y, 40),
                    ("to y", "The highest y the bands replace stone at. Off = up to the top of the stone.", &mut s.max_y, 128),
                ] {
                    let mut on = v.is_some();
                    if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                        *v = on.then_some(v.unwrap_or(start));
                    }
                    if let Some(y) = v.as_mut() {
                        ui.add(egui::DragValue::new(y).range(0..=511));
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// a biome's strata

fn strata_path(sel: usize) -> String {
    format!("band_biomes[{sel}].strata")
}

/// The strata of biome `sel` as parsed (an absent key = none; a list that does not parse = none, so the editor never writes over it).
fn parsed(cur: &Value, sel: usize) -> Option<Vec<Strata>> {
    match get(cur, &strata_path(sel)) {
        None => Some(Vec::new()),
        Some(v) => serde_json::from_value(v.clone()).ok(),
    }
}

/// The edit that writes `list` as the strata of biome `sel` (an empty list takes the key away).
fn set_list(sel: usize, list: &[Strata]) -> Option<Op> {
    Some(Op::Set(strata_path(sel), serde_json::to_value(list).ok()?))
}

/// The edit that adds the preset `id` at the end of biome `sel`'s strata (`None` when it is full or the preset unknown).
pub fn add_strata(cur: &Value, sel: usize, id: &str) -> Option<Op> {
    get(cur, &format!("band_biomes[{sel}]"))?;
    let mut list = parsed(cur, sel)?;
    if list.len() >= MAX_STRATA {
        return None;
    }
    list.push(preset(id)?);
    set_list(sel, &list)
}

/// The edit that removes stratum `i` of biome `sel`.
pub fn remove_strata(cur: &Value, sel: usize, i: usize) -> Option<Op> {
    let mut list = parsed(cur, sel)?;
    if i >= list.len() {
        return None;
    }
    list.remove(i);
    set_list(sel, &list)
}

/// The edit that sets stratum `i` of biome `sel` after `change`.
pub fn edit_strata(cur: &Value, sel: usize, i: usize, change: impl FnOnce(&mut Strata)) -> Option<Op> {
    let mut list = parsed(cur, sel)?;
    change(list.get_mut(i)?);
    set_list(sel, &list)
}

/// The biome editor's "Rock strata" section of a surface biome (`sel` = its index in `band_biomes`).
pub fn biome_section(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let p = strata_path(sel);
    let list = parsed(cx.cur, sel);
    let n = list.as_ref().map_or(0, Vec::len);
    let title = if n == 0 { "Rock strata".to_string() } else { format!("Rock strata ({n})") };
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("band-strata", sel)).default_open(n > 0 || crate::decoration_ui::hook_open()).show(ui, |ui| {
        ui.weak("Bands of blocks that replace the stone under this biome, repeating up the column (the coloured clay of a mesa). None = plain stone.");
        let Some(list) = list else {
            ui.colored_label(ui.visuals().warn_fg_color, "These strata are edited in the JSON view (they do not read as a list here).");
            return;
        };
        for (i, s) in list.iter().enumerate() {
            let mut e = s.clone();
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Stratum {}", i + 1)).strong());
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).on_hover_text("Remove this stratum").clicked() {
                        ops.extend(remove_strata(cx.cur, sel, i));
                    }
                });
                strata_widget(ui, (sel, i), &mut e, !cx.read_only, true);
                for issue in cx.issues.iter().filter(|x| x.path.starts_with(&format!("{p}[{i}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, &issue.message);
                }
            });
            if e != *s {
                ops.extend(edit_strata(cx.cur, sel, i, |x| *x = e));
            }
        }
        ui.horizontal_wrapped(|ui| {
            let room = !cx.read_only && list.len() < MAX_STRATA;
            for (id, label, tip) in PRESETS {
                if ui.add_enabled(room, egui::Button::new(format!("Add {label} strata"))).on_hover_text(format!("{tip}. At most {MAX_STRATA} strata.")).clicked() {
                    ops.extend(add_strata(cx.cur, sel, id));
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::WorldgenConfig;
    use serde_json::json;

    fn editor() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        apply(&mut e, |_| Some(op), 0.0);
        e
    }

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Option<Op>, now: f64) {
        let doc = e.doc().clone();
        match op(&doc).expect("an edit") {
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
    fn the_presets_validate_and_are_recognised() {
        for (id, ..) in PRESETS {
            let s = preset(id).unwrap();
            assert_eq!(matching_preset(&s), Some(id));
            let mut g = mc_worldgen_config::GenConfig::default();
            let mut b = mc_worldgen_config::BandBiome::deep_caverns();
            b.base_height = Some(0.1);
            b.strata = vec![s];
            g.band_biomes.push(b);
            let problems: Vec<_> = mc_worldgen_config::validate(&g).into_iter().filter(|i| i.path.contains("strata")).collect();
            assert!(problems.is_empty(), "{id}: {problems:?}");
        }
        assert!(preset("nope").is_none());
        let mut own = preset("mesa").unwrap();
        own.bands[0].thickness += 1;
        assert_eq!(matching_preset(&own), None);
    }

    /// The strata editor round trip: add from a preset, edit a band, the heights and the lean, remove; the document validates at every step,
    /// the config reads what the editor wrote, and the key leaves the biome with the last stratum.
    #[test]
    fn the_strata_editor_round_trips() {
        let mut e = editor();
        assert!(e.doc()["band_biomes"][0].get("strata").is_none());
        apply(&mut e, |d| add_strata(d, 0, "mesa"), 1.0);
        apply(&mut e, |d| add_strata(d, 0, "sandstone"), 2.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let strata = |e: &Editor| e.cfg().gen.band_biomes[0].strata.clone();
        assert_eq!(strata(&e), vec![preset("mesa").unwrap(), preset("sandstone").unwrap()]);
        // an edit of one band, the heights and the lean of the second stratum
        apply(
            &mut e,
            |d| edit_strata(d, 0, 1, |s| {
                s.bands[0] = StrataBand::new(159, 4, 5);
                s.min_y = Some(50);
                s.max_y = Some(90);
                s.tilt = 12.5;
                s.shuffle = true;
            }),
            3.0,
        );
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let all = strata(&e);
        let s = &all[1];
        assert_eq!((s.bands[0], s.min_y, s.max_y, s.tilt, s.shuffle), (StrataBand::new(159, 4, 5), Some(50), Some(90), 12.5, true));
        assert_eq!(matching_preset(s), None, "an edited list is the user's own");
        assert_eq!(get(e.doc(), "band_biomes[0].strata[1].bands[0]"), Some(&json!({"block": 159, "meta": 4, "thickness": 5})));
        // the editor keeps what it does not name (a wobble set in the JSON view)
        e.set("band_biomes[0].strata[0].wobble", json!({"scale": 64.0, "amplitude": 4.0, "octaves": 2}), 4.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        apply(&mut e, |d| edit_strata(d, 0, 0, |s| s.tilt_z = 3.0), 5.0);
        assert!(strata(&e)[0].wobble.is_some() && strata(&e)[0].tilt_z == 3.0);
        // a bad band shows up as a problem on its path
        apply(&mut e, |d| edit_strata(d, 0, 0, |s| s.bands[1].thickness = MAX_BAND_THICKNESS + 1), 6.0);
        assert!(e.issues().iter().any(|i| i.path == "band_biomes[0].strata[0].bands[1].thickness"), "{:?}", e.issues());
        apply(&mut e, |d| edit_strata(d, 0, 0, |s| s.bands[1].thickness = 2), 7.0);
        assert!(e.issues().is_empty());
        // the limit
        apply(&mut e, |d| add_strata(d, 0, "mesa"), 8.0);
        apply(&mut e, |d| add_strata(d, 0, "mesa"), 9.0);
        assert_eq!(strata(&e).len(), MAX_STRATA);
        assert!(add_strata(e.doc(), 0, "mesa").is_none());
        // removal: the key leaves the biome with the last stratum; out of range edits nothing
        for k in 0..MAX_STRATA {
            // (seconds apart: each removal is an undo step of its own)
            apply(&mut e, |d| remove_strata(d, 0, 0), 10.0 + 10.0 * k as f64);
        }
        assert!(strata(&e).is_empty());
        assert!(e.doc()["band_biomes"][0].get("strata").is_none(), "no strata: the key leaves the document");
        assert!(remove_strata(e.doc(), 0, 0).is_none() && edit_strata(e.doc(), 0, 0, |_| {}).is_none() && add_strata(e.doc(), 5, "mesa").is_none());
        // and undo brings them back
        assert!(e.undo());
        assert_eq!(strata(&e).len(), 1);
    }
}
