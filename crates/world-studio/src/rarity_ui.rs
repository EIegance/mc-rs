//! Deep-carver rarity in the Studio: the "Where it appears" rows of an extra deep carver (rarity, region size, edge, rows, group) and the map overlay that
//! paints, in one colour per carver, where each limited carver appears. The edits are whole-carver `Op::Set`s built by a pure function (the tests run
//! them through the real `Editor` and validator); the overlay samples the generator's own placement field, so it shows what the world gets.

use eframe::egui::{self, Color32, RichText, Ui};
use mc_worldgen_config::{ExtraCarver, GenConfig, CarverPlacement, RARITY_PRESETS};
use serde_json::Value;

use crate::model::get;
use crate::ui_pages::{Cx, Op};

/// The edit that changes the placement of extra carver `i` of the list at `root` (`deep.carvers.extra`). A placement that changes nothing is
/// removed from the carver (the file and its hash stay what they were). `None` when the carver does not parse.
pub fn placement_edit(cur: &Value, root: &str, i: usize, change: impl FnOnce(&mut CarverPlacement)) -> Option<Op> {
    let path = format!("{root}[{i}]");
    let mut e: ExtraCarver = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    let mut p = e.placement.take().unwrap_or_default();
    change(&mut p);
    e.placement = (!p.is_inert()).then_some(p);
    Some(Op::Set(path, serde_json::from_str(&serde_json::to_string(&e).ok()?).ok()?))
}

/// The label of a rarity: a preset's, or "Custom (1 in N)".
pub fn rarity_label(one_in: f64) -> String {
    RARITY_PRESETS.iter().find(|p| (p.1 - one_in).abs() < 1e-9).map_or_else(|| format!("Custom (1 in {})", crate::caves_ui::num(one_in)), |p| p.0.to_string())
}

/// The colour of carver `i` on the map overlay.
pub fn carver_colour(i: usize) -> Color32 {
    const PALETTE: [[u8; 3]; 8] = [[230, 90, 80], [80, 170, 240], [240, 200, 60], [120, 210, 110], [200, 110, 230], [240, 150, 60], [80, 220, 210], [230, 120, 170]];
    let c = PALETTE[i % PALETTE.len()];
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The "Where it appears" section of one extra deep carver.
pub fn section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize, e: &Value) {
    let pl: CarverPlacement = e.get("placement").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let head = if pl.uses_regions() {
        let group = if pl.group.is_empty() { String::new() } else { format!(", group \"{}\"", pl.group) };
        format!("Where it appears: {}{}", rarity_label(pl.one_in), group)
    } else {
        "Where it appears: everywhere".to_string()
    };
    let mut push = |ops: &mut Vec<Op>, change: &dyn Fn(&mut CarverPlacement)| {
        if let Some(op) = placement_edit(cx.cur, root, i, change) {
            ops.push(op);
        }
    };
    egui::CollapsingHeader::new(RichText::new(head).strong()).id_salt((root, "place", i)).default_open(pl.uses_regions() || pl.y_range.is_some()).show(ui, |ui| {
        ui.weak("Make this a rare cave type: it appears only in some patches (regions) of the deep, so the deep is a mix of types. Carvers in the same group never share a region. The map preview can paint where each carver appears.");
        ui.add_enabled_ui(!cx.read_only, |ui| {
            egui::Grid::new((root, "place-grid", i)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Rarity").on_hover_text("Everywhere = as before. 1 in N = the carver is present in about one region in N (chosen by the seed).");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt((root, "rarity", i)).width(170.0).selected_text(rarity_label(pl.one_in)).show_ui(ui, |ui| {
                        for (label, n) in RARITY_PRESETS {
                            if ui.selectable_label((pl.one_in - n).abs() < 1e-9, label).clicked() {
                                push(ops, &|p| p.one_in = n);
                            }
                        }
                        let custom = !RARITY_PRESETS.iter().any(|p| (p.1 - pl.one_in).abs() < 1e-9);
                        if ui.selectable_label(custom, "Custom...").clicked() && !custom {
                            push(ops, &|p| p.one_in = 3.0);
                        }
                    });
                    if !RARITY_PRESETS.iter().any(|p| (p.1 - pl.one_in).abs() < 1e-9) {
                        let mut n = pl.one_in;
                        ui.label("1 in");
                        if ui.add(egui::DragValue::new(&mut n).range(1.0..=1000.0).speed(0.1)).changed() {
                            push(ops, &|p| p.one_in = n);
                        }
                    }
                });
                ui.end_row();

                ui.label("Region size").on_hover_text("How wide the patches are, in blocks (32 to 4096). Bigger = fewer, larger patches. A group uses the region size of its first member.");
                let mut size = pl.region_size;
                if ui.add(egui::DragValue::new(&mut size).range(32.0..=4096.0).speed(4.0).suffix(" blocks")).changed() {
                    push(ops, &|p| p.region_size = size);
                }
                ui.end_row();

                ui.label("Edge").on_hover_text("Over how many blocks the cave type thins out inside the border of its region, so it fades instead of ending at a wall. 0 = a hard wall.");
                let mut edge = pl.edge;
                if ui.add(egui::DragValue::new(&mut edge).range(0.0..=512.0).speed(1.0).suffix(" blocks")).changed() {
                    push(ops, &|p| p.edge = edge);
                }
                ui.end_row();

                ui.label("Rows").on_hover_text("Limit the carver to these rows (the same units as Lowest / Highest row above). Off = the whole deep.");
                ui.horizontal(|ui| {
                    let mut on = pl.y_range.is_some();
                    if ui.checkbox(&mut on, "Limit").changed() {
                        push(ops, &|p| p.y_range = on.then_some([6, 100]));
                    }
                    if let Some([lo, hi]) = pl.y_range {
                        let (mut a, mut b) = (lo, hi);
                        let ca = ui.add(egui::DragValue::new(&mut a).range(0..=127)).changed();
                        ui.label("to");
                        let cb = ui.add(egui::DragValue::new(&mut b).range(0..=127)).changed();
                        if ca || cb {
                            push(ops, &|p| p.y_range = Some([a, b]));
                        }
                    }
                });
                ui.end_row();

                ui.label("Group").on_hover_text("Carvers with the same group name never share a region: each region picks at most one of them. Members with a rarity get their 1 in N share, 'Everywhere' members split the rest by weight. Empty = no group.");
                ui.horizontal(|ui| {
                    let mut g = pl.group.clone();
                    if ui.add(egui::TextEdit::singleline(&mut g).desired_width(120.0).hint_text("none")).changed() {
                        push(ops, &|p| p.group = g.clone());
                    }
                    if !pl.group.is_empty() && pl.one_in <= 1.0 {
                        ui.label("weight");
                        let mut w = pl.weight;
                        if ui.add(egui::DragValue::new(&mut w).range(0.01..=100.0).speed(0.05)).changed() {
                            push(ops, &|p| p.weight = w);
                        }
                    }
                });
                ui.end_row();
            });
        });
        for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("{root}[{i}].placement"))) {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the map overlay

/// The carver overlay of the 2D map: one colour per carver that is limited to regions.
pub struct Overlay {
    pub on: bool,
    list: Vec<ExtraCarver>,
    seed: i64,
    tex: Option<egui::TextureHandle>,
    tex_key: (u64, [u64; 3], usize, usize),
    revision: u64,
}

impl Overlay {
    pub fn new() -> Self {
        Self { on: false, list: Vec::new(), seed: 0, tex: None, tex_key: (u64::MAX, [0; 3], 0, 0), revision: 0 }
    }

    /// Takes the deep carvers of the document and the map's seed.
    pub fn set_inputs(&mut self, gen: &GenConfig, seed: i64) {
        if self.seed != seed || self.list != gen.deep.carvers.extra {
            self.list = gen.deep.carvers.extra.clone();
            self.seed = seed;
            self.revision += 1;
        }
    }

    fn limited(&self) -> Vec<usize> {
        (0..self.list.len()).filter(|&i| self.list[i].enabled && self.list[i].placement.as_ref().is_some_and(CarverPlacement::uses_regions)).collect()
    }

    /// Whether any carver is limited to regions (the checkbox is shown).
    pub fn available(&self) -> bool {
        !self.limited().is_empty()
    }

    /// The legend: a coloured square, the carver and its rarity.
    pub fn legend(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for i in self.limited() {
                let e = &self.list[i];
                let p = e.placement.as_ref().expect("limited");
                let group = if p.group.is_empty() { String::new() } else { format!(" [{}]", p.group) };
                ui.label(RichText::new("\u{25A0}").color(carver_colour(i)));
                ui.label(format!("{} ({}){}", e.kind.title(), rarity_label(p.one_in), group));
            }
        });
    }

    /// The overlay pixels for a map view: `gw` x `gh` samples `step` blocks apart from block `(x0, z0)`, translucent where a carver is present.
    pub fn pixels(&self, (x0, z0): (i32, i32), (gw, gh): (usize, usize), step: i32) -> Vec<u8> {
        let mut acc = vec![[0.0f32; 4]; gw * gh];
        let seed = mc_core::deep_gen::carve_seed(self.seed) as u64;
        for i in self.limited() {
            let Some(w) = mc_core::overworld::placement_weights(seed, &self.list, i, (x0, z0), (gw, gh), step) else { continue };
            let c = carver_colour(i);
            for (px, &v) in acc.iter_mut().zip(&w) {
                if v > 0.0 {
                    px[0] += c.r() as f32 * v;
                    px[1] += c.g() as f32 * v;
                    px[2] += c.b() as f32 * v;
                    px[3] += v;
                }
            }
        }
        acc.iter()
            .flat_map(|p| {
                if p[3] <= 0.0 {
                    [0, 0, 0, 0]
                } else {
                    [(p[0] / p[3]) as u8, (p[1] / p[3]) as u8, (p[2] / p[3]) as u8, (150.0 * p[3].min(1.0)) as u8]
                }
            })
            .collect()
    }

    /// Paints the overlay on the map (`view` = centre x, centre z, blocks per pixel; `rect` = the map on screen).
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, view: (f64, f64, f64), (w, h): (usize, usize)) {
        if !self.on || !self.available() {
            return;
        }
        let (cxb, czb, bpp) = view;
        let step = ((bpp * 4.0).round() as i32).max(1);
        let x0 = ((cxb - w as f64 * bpp / 2.0) / step as f64).floor() as i32 * step;
        let z0 = ((czb - h as f64 * bpp / 2.0) / step as f64).floor() as i32 * step;
        let gw = ((cxb + w as f64 * bpp / 2.0 - x0 as f64) / step as f64).ceil() as usize + 1;
        let gh = ((czb + h as f64 * bpp / 2.0 - z0 as f64) / step as f64).ceil() as usize + 1;
        let key = (self.revision, [x0 as u64, z0 as u64, step as u64], gw, gh);
        if key != self.tex_key || self.tex.is_none() {
            let img = egui::ColorImage::from_rgba_unmultiplied([gw, gh], &self.pixels((x0, z0), (gw, gh), step));
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture("deep-carver-overlay", img, egui::TextureOptions::NEAREST)),
            }
            self.tex_key = key;
        }
        let to_screen = |bx: f64, bz: f64| egui::pos2(rect.min.x + ((bx - cxb) / bpp + w as f64 / 2.0) as f32, rect.min.y + ((bz - czb) / bpp + h as f64 / 2.0) as f32);
        if let Some(t) = &self.tex {
            let r = egui::Rect::from_min_max(to_screen(x0 as f64, z0 as f64), to_screen((x0 + gw as i32 * step) as f64, (z0 + gh as i32 * step) as f64));
            painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::ExtraKind;
    use serde_json::json;

    fn editor_with_carver() -> Editor {
        let mut e = Editor::new(mc_worldgen_config::WorldgenConfig::vanilla());
        e.set("deep.carvers.extra", json!([serde_json::to_value(ExtraCarver::new(ExtraKind::Cheese, true)).unwrap()]), 1.0).unwrap();
        e
    }

    #[test]
    fn the_rarity_edits_set_and_clear_the_placement() {
        let mut e = editor_with_carver();
        assert!(e.doc()["deep"]["carvers"]["extra"][0].get("placement").is_none());
        let Some(Op::Set(path, v)) = placement_edit(e.doc(), "deep.carvers.extra", 0, |p| p.one_in = 10.0) else { panic!() };
        e.set(&path, v, 2.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(e.cfg().gen.deep.carvers.extra[0].placement.as_ref().unwrap().one_in, 10.0);
        let Some(Op::Set(path, v)) = placement_edit(e.doc(), "deep.carvers.extra", 0, |p| p.group = "caves".into()) else { panic!() };
        e.set(&path, v, 3.0).unwrap();
        assert_eq!(e.cfg().gen.deep.carvers.extra[0].placement.as_ref().unwrap().group, "caves");
        // back to everywhere with no group: the placement goes away again
        let Some(Op::Set(path, v)) = placement_edit(e.doc(), "deep.carvers.extra", 0, |p| {
            p.one_in = 1.0;
            p.group.clear();
        }) else {
            panic!()
        };
        e.set(&path, v, 4.0).unwrap();
        assert!(e.cfg().gen.deep.carvers.extra[0].placement.is_none());
        assert!(e.doc()["deep"]["carvers"]["extra"][0].get("placement").is_none());
    }

    #[test]
    fn the_overlay_paints_the_limited_carvers_only() {
        let mut o = Overlay::new();
        let mut gen = GenConfig::default();
        let mut rare = ExtraCarver::new(ExtraKind::Cheese, true);
        rare.placement = Some(CarverPlacement { one_in: 4.0, ..CarverPlacement::default() });
        gen.deep.carvers.extra = vec![ExtraCarver::new(ExtraKind::Noodles, true), rare];
        o.set_inputs(&gen, 5);
        assert!(o.available());
        let px = o.pixels((-2048, -2048), (128, 128), 32);
        let shown = px.chunks(4).filter(|p| p[3] > 0).count();
        assert!(shown > 128 * 128 / 8 && shown < 128 * 128 / 2, "{shown}");
        assert_eq!(carver_colour(1), Color32::from_rgb(80, 170, 240));
        assert_eq!(rarity_label(4.0), "Uncommon (1 in 4)");
        assert_eq!(rarity_label(7.0), "Custom (1 in 7)");
    }
}
