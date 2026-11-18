//! Deep-carver rarity in the Studio: the "Where it appears" rows of an extra deep carver (rarity, region size, edge, rows, group) and the map overlay that
//! paints, in one colour per carver, where each limited carver appears. The edits are whole-carver `Op::Set`s built by a pure function (the tests run
//! them through the real `Editor` and validator); the overlay samples the generator's own placement field, so it shows what the world gets.

use egui::{self, Color32, RichText, Ui};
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
    let push = |ops: &mut Vec<Op>, change: &dyn Fn(&mut CarverPlacement)| {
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

// ---------------------------------------------------------------------------------------------------------------------------------
// WG-REGION: regions, shore variants and river handling (`layers.regions`, `layers.shore_variants`, `layers.biome_rivers`)

use mc_worldgen_config::{BiomeRivers, LayerConfig, RegionDef, RegionInterior, RegionShape, RingBand, RiverMode, ShoreVariant, WeightedBiome, REGION_RARITY_PRESETS};

/// One row of the rarity simulator: what a region definition promises (spacing and chance) and what the generator's own placement makes in a
/// 10 km x 10 km square round the origin for the Studio's seed.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionRow {
    pub name: String,
    /// Square kilometres per region the numbers promise (before the land and climate tests).
    pub km2_per_region: f64,
    pub expected_per_100km2: f64,
    /// Regions in the square, per 100 km^2.
    pub simulated_per_100km2: f64,
    /// Kilometres from a region to the nearest other of its kind (`None` below two regions in the square).
    pub mean_nearest_km: Option<f64>,
    /// The centre of the region nearest to the origin (the "jump to nearest" target).
    pub nearest_to_origin: Option<(i64, i64)>,
}

/// The rarity simulator: one row per region definition (empty without regions).
pub fn region_rows(layers: &LayerConfig, seed: i64) -> Vec<RegionRow> {
    mc_core::overworld::survey_regions(layers, seed, -5000.0, -5000.0, 10_000.0)
        .into_iter()
        .zip(layers.regions.iter())
        .map(|(s, d)| RegionRow {
            name: if d.name.is_empty() { s.name } else { d.name.clone() },
            km2_per_region: d.km2_per_region(),
            expected_per_100km2: d.expected_per_100km2(),
            simulated_per_100km2: s.per_100km2,
            mean_nearest_km: s.mean_nearest.map(|m| m / 1000.0),
            nearest_to_origin: s.nearest_to_origin,
        })
        .collect()
}

/// The edit that changes region definition `i` (the whole definition is set; one that does not parse gives `None`).
#[cfg(test)]
pub fn region_edit(cur: &Value, i: usize, change: impl FnOnce(&mut RegionDef)) -> Option<Op> {
    let path = format!("layers.regions[{i}]");
    let mut d: RegionDef = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    change(&mut d);
    Some(Op::Set(path, serde_json::to_value(&d).ok()?))
}

/// A new region at the end of the list: a ring of extreme hills inside a ring of forest hills, at the plan's default rarity (one per about 65 km^2).
pub fn add_region_op(cur: &Value) -> Op {
    let n = get(cur, "layers.regions").and_then(Value::as_array).map_or(0, Vec::len);
    let mut d = RegionDef::new(
        &format!("Region {}", n + 1),
        RegionInterior::Rings { rings: vec![RingBand { biome: 3, from: 0.0, to: 0.55 }, RingBand { biome: 18, from: 0.55, to: 1.0 }], wobble: 0.1 },
    );
    d.set_km2_per_region(65.0);
    let mut v = get(cur, "layers.regions").and_then(Value::as_array).cloned().unwrap_or_default();
    v.push(serde_json::to_value(&d).unwrap_or(Value::Null));
    Op::Set("layers.regions".into(), Value::Array(v))
}

/// WG-BETA-2: a new "Beta Lands" region (the Beta 1.7.3 generator inside a rare region, [`RegionDef::beta_lands`]) at the end of the list, and the 11 `beta_*`
/// band biomes (ids 40..=50) it needs if the config does not have them yet.
pub fn add_beta_region_op(cur: &Value) -> Op {
    let n = get(cur, "layers.regions").and_then(Value::as_array).map_or(0, Vec::len);
    let mut d = RegionDef::beta_lands();
    if n > 0 {
        d.name = format!("Beta Lands {}", n + 1);
    }
    let mut regions = get(cur, "layers.regions").and_then(Value::as_array).cloned().unwrap_or_default();
    regions.push(serde_json::to_value(&d).unwrap_or(Value::Null));
    let mut ops = vec![("layers.regions".to_string(), Value::Array(regions))];
    let mut biomes = get(cur, "band_biomes").and_then(Value::as_array).cloned().unwrap_or_default();
    let have = |biomes: &[Value], id: i64| biomes.iter().any(|b| b.get("id").and_then(Value::as_i64) == Some(id));
    let before = biomes.len();
    for b in mc_worldgen_config::BandBiome::beta_set() {
        if !have(&biomes, i64::from(b.id)) {
            if let Ok(v) = serde_json::to_value(&b) {
                biomes.push(v);
            }
        }
    }
    if biomes.len() != before {
        ops.push(("band_biomes".to_string(), Value::Array(biomes)));
    }
    Op::Many(ops, "add-beta-region".into())
}

/// The river entry of `biome` (`normal`, no numbers, when it has none).
pub fn biome_rivers_of(cur: &Value, biome: i64) -> BiomeRivers {
    get(cur, "layers.biome_rivers")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|e| e.get("biome").and_then(Value::as_i64) == Some(biome)))
        .and_then(|e| serde_json::from_value(e.clone()).ok())
        .unwrap_or(BiomeRivers { biome: biome as i32, rivers: RiverMode::Normal, width: None, depth: None })
}

/// The edit that sets the river handling of one biome; `normal` takes the entry out (the file and its hash stay what they were).
pub fn set_biome_rivers(cur: &Value, e: &BiomeRivers) -> Op {
    let mut v: Vec<Value> = get(cur, "layers.biome_rivers").and_then(Value::as_array).cloned().unwrap_or_default();
    v.retain(|x| x.get("biome").and_then(Value::as_i64) != Some(e.biome as i64));
    if e.rivers != RiverMode::Normal {
        v.push(serde_json::to_value(e).unwrap_or(Value::Null));
    }
    Op::Set("layers.biome_rivers".into(), Value::Array(v))
}

fn river_mode_label(m: RiverMode) -> &'static str {
    match m {
        RiverMode::Normal => "Normal (vanilla)",
        RiverMode::Avoid => "Avoid (rivers end at the edge)",
        RiverMode::Valley => "Valley (wide, gradual banks)",
        RiverMode::Canyon => "Canyon (deep narrow gorge)",
    }
}

const RIVER_TIP: &str = "What the river layer and the terrain do here. Normal = vanilla. Avoid = rivers do not enter (they end at the edge, so big mountains are not sliced). Valley = rivers are allowed and the ground lowers gradually towards them into a wide valley with banks. Canyon = rivers are allowed and the ground drops steeply into a deep narrow gorge (for mesas).";

/// The river mode drop-down with its numbers; returns whether anything changed.
fn river_controls(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, mode: &mut RiverMode, width: &mut Option<f32>, depth: &mut Option<f32>, enabled: bool) -> bool {
    let before = (*mode, *width, *depth);
    ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt(id).width(230.0).selected_text(river_mode_label(*mode)).show_ui(ui, |ui| {
            for m in RiverMode::ALL {
                ui.selectable_value(mode, m, river_mode_label(m));
            }
        })
        .response
        .on_hover_text(RIVER_TIP);
        if mode.shapes_terrain() {
            let mut w = width.unwrap_or(mode.default_width());
            if ui.add(egui::DragValue::new(&mut w).range(4.0..=512.0).speed(2.0).prefix("width ").suffix(" blocks")).on_hover_text("Valley: how far from the river the ground lowers. Canyon: the width of the walls.").changed() {
                *width = Some(w);
            }
            let mut d = depth.unwrap_or(mode.default_depth());
            if ui.add(egui::DragValue::new(&mut d).range(-64.0..=64.0).speed(0.5).prefix("floor ").suffix(" above sea")).on_hover_text("Height of the valley / gorge floor relative to the sea level (a canyon floor lies below the water).").changed() {
                *depth = Some(d);
            }
        } else {
            *width = None;
            *depth = None;
        }
    });
    before != (*mode, *width, *depth)
}

#[derive(Clone)]
struct SimCache {
    key: String,
    rows: Vec<RegionRow>,
}

/// The "Regions", "Shore variants" and "River handling" blocks of the placement page.
pub fn regions_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    let layers: LayerConfig = get(cx.cur, "layers").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_else(|| LayerConfig::vanilla(mc_worldgen_config::BaseKind::VanillaDefault));
    let biomes = crate::surface::all_biomes(cx.cur);
    crate::vertical::collapsing_open(ui, "Regions (rare multi-biome areas)", "sec-regions", |ui| {
        ui.weak("A region is a rare area with its own layout of biomes (patchwork, rings, a ridge, or a private biome stack). One candidate per lattice cell, accepted with the chance; the rarity rows below simulate a 10 x 10 km square round the origin for seed 0 (another seed moves the regions, not how many there are).");
        let key = serde_json::to_string(&get(cx.cur, "layers.regions")).unwrap_or_default();
        let id = egui::Id::new("region-sim");
        let rows = match ui.data(|d| d.get_temp::<SimCache>(id)).filter(|c| c.key == key) {
            Some(c) => c.rows,
            None => {
                let rows = region_rows(&layers, 0);
                ui.data_mut(|d| d.insert_temp(id, SimCache { key, rows: rows.clone() }));
                rows
            }
        };
        for (i, r) in layers.regions.iter().enumerate() {
            let mut e = r.clone();
            let title = format!("{} - 1 per {:.0} km2", if r.name.is_empty() { format!("Region {}", i + 1) } else { r.name.clone() }, r.km2_per_region());
            egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("region", i)).default_open(false).show(ui, |ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    egui::Grid::new(("region-grid", i)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        ui.label("Name");
                        ui.text_edit_singleline(&mut e.name);
                        ui.end_row();
                        ui.label("Rarity").on_hover_text("About one region per this much land (before the land and climate tests). The plan's rates: Grand Range / Volcano / Beta Lands 1 per 50-80 km2, Frontier 1 per about 30 km2.");
                        ui.horizontal(|ui| {
                            let mut km2 = e.km2_per_region();
                            egui::ComboBox::from_id_salt(("region-rarity", i)).width(170.0).selected_text(REGION_RARITY_PRESETS.iter().find(|p| (p.1 - km2).abs() < 0.5).map_or_else(|| "Custom".to_string(), |p| p.0.to_string())).show_ui(ui, |ui| {
                                for (label, v) in REGION_RARITY_PRESETS {
                                    if ui.selectable_label((v - km2).abs() < 0.5, label).clicked() {
                                        e.set_km2_per_region(v);
                                    }
                                }
                            });
                            if ui.add(egui::DragValue::new(&mut km2).range(1.0..=100_000.0).speed(1.0).suffix(" km2 per region")).changed() {
                                e.set_km2_per_region(km2);
                            }
                        });
                        ui.end_row();
                        ui.label("Lattice cell").on_hover_text("One candidate per cell of this size (blocks, 1024 to 16384). It must be at least twice the largest footprint.");
                        ui.add(egui::DragValue::new(&mut e.spacing).range(1024..=16384).speed(64.0).suffix(" blocks"));
                        ui.end_row();
                        ui.label("Radius").on_hover_text("The radius range (blocks); each region draws its own.");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut e.radius[0]).range(64.0..=8192.0).speed(8.0).prefix("from "));
                            ui.add(egui::DragValue::new(&mut e.radius[1]).range(64.0..=8192.0).speed(8.0).prefix("to "));
                        });
                        ui.end_row();
                        ui.label("Shape");
                        ui.horizontal(|ui| {
                            let name = match e.shape {
                                RegionShape::Round => "Round",
                                RegionShape::Ellipse { .. } => "Ellipse",
                                RegionShape::Blob => "Blob",
                            };
                            egui::ComboBox::from_id_salt(("region-shape", i)).width(110.0).selected_text(name).show_ui(ui, |ui| {
                                ui.selectable_value(&mut e.shape, RegionShape::Round, "Round");
                                if ui.selectable_label(matches!(e.shape, RegionShape::Ellipse { .. }), "Ellipse").clicked() && !matches!(e.shape, RegionShape::Ellipse { .. }) {
                                    e.shape = RegionShape::Ellipse { ratio: 1.8 };
                                }
                                ui.selectable_value(&mut e.shape, RegionShape::Blob, "Blob");
                            });
                            if let RegionShape::Ellipse { ratio } = &mut e.shape {
                                ui.add(egui::DragValue::new(ratio).range(1.0..=4.0).speed(0.05).prefix("long axis x "));
                            }
                        });
                        ui.end_row();
                        ui.label("Ragged edge").on_hover_text("How much a smooth noise grows or shrinks the footprint (a fraction of the radius), and its wavelength.");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut e.wobble.amount).range(0.0..=0.6).speed(0.01));
                            ui.add(egui::DragValue::new(&mut e.wobble.scale).range(64.0..=4096.0).speed(8.0).suffix(" blocks"));
                        });
                        ui.end_row();
                        ui.label("Edge blend").on_hover_text("The inside field (a layer mask) eases from 0 at the edge to 1 this far in.");
                        ui.add(egui::DragValue::new(&mut e.edge).range(4..=512).speed(2.0).suffix(" blocks"));
                        ui.end_row();
                        ui.label("Needs land").on_hover_text("The share of the 9 probe points (the centre and 8 points at 0.7 of the radius) that must be land. 0 = anywhere.");
                        ui.add(egui::DragValue::new(&mut e.allow.land_fraction_min).range(0.0..=1.0).speed(0.01));
                        ui.end_row();
                        ui.label("Keep away from earlier").on_hover_text("No region of this kind within this many blocks of an earlier region definition.");
                        ui.add(egui::DragValue::new(&mut e.allow.not_within).range(0..=65_536).speed(16.0).suffix(" blocks"));
                        ui.end_row();
                        ui.label("Rivers").on_hover_text(RIVER_TIP);
                        ui.horizontal(|ui| {
                            let (mut w, mut d) = (e.river_width, e.river_depth);
                            river_controls(ui, ("region-rivers", i), &mut e.rivers, &mut w, &mut d, true);
                            e.river_width = w;
                            e.river_depth = d;
                        });
                        ui.end_row();
                    });
                    interior_controls(ui, i, &mut e.interior, &biomes);
                });
                if let Some(row) = rows.get(i) {
                    let near = row.mean_nearest_km.map_or_else(|| "-".to_string(), |k| format!("{k:.1} km"));
                    let at = row.nearest_to_origin.map_or_else(|| "none in the square".to_string(), |(x, z)| format!("{x}, {z}"));
                    ui.weak(format!(
                        "Rarity simulator ({}): promised {:.2} per 100 km2, simulated {:.2}; mean distance to the nearest {}; nearest to the origin: {}",
                        row.name, row.expected_per_100km2, row.simulated_per_100km2, near, at
                    ));
                }
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this region").small()).clicked() {
                    ops.push(crate::surface::remove_entry(cx.cur, "layers.regions", i));
                }
                crate::parts_ui::export_button(ui, crate::parts::Kind::Region, &crate::parts::named(crate::parts::Kind::Region, &e.name, i));
                for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("layers.regions[{i}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{}: {}", p.path, p.message));
                }
            });
            if e != *r {
                if let Ok(v) = serde_json::to_value(&e) {
                    ops.push(Op::Set(format!("layers.regions[{i}]"), v));
                }
            }
        }
        ui.horizontal(|ui| {
            let room = !cx.read_only && layers.regions.len() < mc_worldgen_config::MAX_REGIONS;
            if ui.add_enabled(room, egui::Button::new("Add a region")).clicked() {
                ops.push(add_region_op(cx.cur));
            }
            if ui.add_enabled(room, egui::Button::new("Add a Beta 1.7.3 region")).on_hover_text("A rare region made by the Beta 1.7.3 generator (one block lower so its sea meets ours), blended into the 1.6.4 terrain over its edge band.").clicked() {
                ops.push(add_beta_region_op(cx.cur));
            }
        });
    });
    crate::vertical::collapsing_open(ui, "Shore variants (cliff coasts)", "sec-shore-variants", |ui| {
        ui.weak("Along stretches of coast picked by a slow noise, the land within the width of the ocean becomes this biome instead of the one-cell beach. Where a stretch ends the strip narrows to nothing, so a cliff ends in a beach.");
        for (i, v) in layers.shore_variants.iter().enumerate() {
            let mut e = v.clone();
            ui.group(|ui| {
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(Some(n)) = crate::surface::biome_combo(ui, ("shore-biome", i), e.biome as i64, &biomes, false) {
                            e.biome = n as i32;
                        }
                        ui.add(egui::DragValue::new(&mut e.width[0]).range(4.0..=256.0).speed(1.0).prefix("width "));
                        ui.add(egui::DragValue::new(&mut e.width[1]).range(4.0..=256.0).speed(1.0).prefix("to ").suffix(" blocks"));
                        ui.checkbox(&mut e.deep_only, "deep ocean only");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Stretches");
                        ui.add(egui::DragValue::new(&mut e.segment.scale).range(64.0..=8192.0).speed(16.0).prefix("length ").suffix(" blocks"));
                        ui.add(egui::DragValue::new(&mut e.segment.threshold).range(0.0..=1.0).speed(0.01).prefix("threshold "));
                        ui.add(egui::DragValue::new(&mut e.segment.taper).range(0.0..=0.5).speed(0.01).prefix("taper "));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Also takes the land biomes");
                        crate::surface::id_list_of(ui, &biomes, ("shore-parents", i), &mut e.parents);
                    });
                });
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                    ops.push(crate::surface::remove_entry(cx.cur, "layers.shore_variants", i));
                }
                for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("layers.shore_variants[{i}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{}: {}", p.path, p.message));
                }
            });
            if e != *v {
                if let Ok(j) = serde_json::to_value(&e) {
                    ops.push(Op::Set(format!("layers.shore_variants[{i}]"), j));
                }
            }
        }
        let custom = crate::surface::custom_biomes(cx.cur);
        if ui.add_enabled(!cx.read_only && !custom.is_empty() && layers.shore_variants.len() < mc_worldgen_config::MAX_SHORE_VARIANTS, egui::Button::new("Add a shore variant")).on_hover_text("Needs a custom biome for the cliff coast").clicked() {
            let mut v = get(cx.cur, "layers.shore_variants").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut s = ShoreVariant::new(custom[0].0 as i32, [24.0, 64.0]);
            s.parents = vec![1];
            v.push(serde_json::to_value(&s).unwrap_or(Value::Null));
            ops.push(Op::Set("layers.shore_variants".into(), Value::Array(v)));
        }
    });
    crate::vertical::collapsing_open(ui, "River handling per biome", "sec-biome-rivers", |ui| {
        ui.weak(RIVER_TIP);
        let mut shown: Vec<i64> = layers.biome_rivers.iter().map(|e| e.biome as i64).collect();
        shown.sort_unstable();
        for id in shown {
            let mut e = biome_rivers_of(cx.cur, id);
            let before = e.clone();
            ui.horizontal(|ui| {
                ui.label(crate::surface::label(cx.cur, id));
                river_controls(ui, ("biome-rivers", id), &mut e.rivers, &mut e.width, &mut e.depth, !cx.read_only);
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                    e.rivers = RiverMode::Normal;
                }
            });
            if e != before {
                ops.push(set_biome_rivers(cx.cur, &e));
            }
            for (j, entry) in layers.biome_rivers.iter().enumerate().filter(|(_, x)| x.biome as i64 == id) {
                for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("layers.biome_rivers[{j}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{}: {} ({:?})", p.path, p.message, entry.rivers));
                }
            }
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!cx.read_only, |ui| {
                egui::ComboBox::from_id_salt("biome-rivers-add").width(190.0).selected_text("Add a biome ...").show_ui(ui, |ui| {
                    for (id, name) in &biomes {
                        if matches!(*id, 0 | 7 | 10 | 11 | 24) || layers.biome_rivers.iter().any(|e| e.biome as i64 == *id) {
                            continue;
                        }
                        if ui.selectable_label(false, name).clicked() {
                            ops.push(set_biome_rivers(cx.cur, &BiomeRivers { biome: *id as i32, rivers: RiverMode::Avoid, width: None, depth: None }));
                        }
                    }
                });
            });
        });
    });
}

/// The editor of a region's interior layout.
fn interior_controls(ui: &mut Ui, i: usize, interior: &mut RegionInterior, biomes: &[(i64, String)]) {
    let kind = match interior {
        RegionInterior::Voronoi { .. } => 0,
        RegionInterior::Rings { .. } => 1,
        RegionInterior::Ridge { .. } => 2,
        RegionInterior::Stack { .. } => 3,
        RegionInterior::Beta { .. } => 4,
    };
    ui.horizontal(|ui| {
        ui.label("Layout");
        let mut now = kind;
        egui::ComboBox::from_id_salt(("region-interior", i)).width(190.0).selected_text(interior.title()).show_ui(ui, |ui| {
            for (k, t) in ["Patchwork (Voronoi)", "Rings", "Ridge", "Layer stack", "Beta 1.7.3"].into_iter().enumerate() {
                ui.selectable_value(&mut now, k, t);
            }
        });
        if now != kind {
            let first = |b: &[(i64, String)]| b.get(3).map_or(3, |x| x.0) as i32;
            let b = first(biomes);
            *interior = match now {
                0 => RegionInterior::Voronoi { cells: 8, biomes: vec![WeightedBiome { biome: b, weight: 1.0 }, WeightedBiome { biome: 2, weight: 1.0 }] },
                1 => RegionInterior::Rings { rings: vec![RingBand { biome: b, from: 0.0, to: 0.5 }, RingBand { biome: 18, from: 0.5, to: 1.0 }], wobble: 0.1 },
                2 => RegionInterior::Ridge { length: [2400.0, 3600.0], bands: vec![mc_worldgen_config::AxisBand { biome: b, from: -250.0, to: 250.0 }], taper: 0.5 },
                3 => RegionInterior::Stack { table: vec![WeightedBiome { biome: b, weight: 1.0 }, WeightedBiome { biome: 4, weight: 1.0 }], zooms: 3, hills: Vec::new() },
                _ => RegionInterior::Beta { y_shift: -1, structures: false },
            };
        }
    });
    let biome_cell = |ui: &mut Ui, salt: (usize, usize, u8), id: &mut i32| {
        if let Some(Some(n)) = crate::surface::biome_combo(ui, salt, *id as i64, biomes, false) {
            *id = n as i32;
        }
    };
    match interior {
        RegionInterior::Beta { y_shift, structures } => {
            ui.weak("The Beta 1.7.3 generator makes the terrain, biomes (11, per block), caves, ores, dungeons and trees inside the region; the \"Edge blend\" band above blends it into the 1.6.4 terrain. Needs the 11 beta_* biomes (the \"Add a Beta 1.7.3 region\" button adds them).");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(y_shift).range(-8..=8).prefix("shift ").suffix(" blocks")).on_hover_text("Moves the Beta ground up (+) or down (-). -1 lowers it so Beta's sea (water top y 63) meets ours (water top y 62).");
                ui.checkbox(structures, "1.6.4 structures").on_hover_text("Also place villages, mineshafts and strongholds in the region's core (Beta had none).");
            });
        }
        RegionInterior::Voronoi { cells, biomes: list } => {
            ui.add(egui::DragValue::new(cells).range(2..=64).prefix("cells "));
            weighted_rows(ui, i, list, &biome_cell);
        }
        RegionInterior::Stack { table, zooms, hills } => {
            ui.add(egui::DragValue::new(zooms).range(0..=6).prefix("zooms ")).on_hover_text("Each zoom doubles the width of a patch (4 blocks x 2^zooms).");
            weighted_rows(ui, i, table, &biome_cell);
            ui.weak(format!("{} hill rule(s): edit them in the file or the JSON view", hills.len()));
        }
        RegionInterior::Rings { rings, wobble } => {
            ui.add(egui::DragValue::new(wobble).range(0.0..=0.5).speed(0.01).prefix("ring wobble "));
            for (j, r) in rings.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    biome_cell(ui, (i, j, 1), &mut r.biome);
                    ui.add(egui::DragValue::new(&mut r.from).range(0.0..=1.0).speed(0.01).prefix("from "));
                    ui.add(egui::DragValue::new(&mut r.to).range(0.0..=1.0).speed(0.01).prefix("to "));
                });
            }
            ui.horizontal(|ui| {
                if ui.small_button("Add ring").clicked() && rings.len() < 16 {
                    rings.push(RingBand { biome: 1, from: 0.9, to: 1.0 });
                }
                if ui.small_button("Remove last").clicked() && rings.len() > 1 {
                    rings.pop();
                }
            });
        }
        RegionInterior::Ridge { length, bands, taper } => {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut length[0]).range(128.0..=16384.0).speed(16.0).prefix("length "));
                ui.add(egui::DragValue::new(&mut length[1]).range(128.0..=16384.0).speed(16.0).prefix("to "));
                ui.add(egui::DragValue::new(taper).range(0.0..=1.0).speed(0.01).prefix("taper "));
            });
            for (j, b) in bands.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    biome_cell(ui, (i, j, 2), &mut b.biome);
                    ui.add(egui::DragValue::new(&mut b.from).range(-16384.0..=16384.0).speed(8.0).prefix("from "));
                    ui.add(egui::DragValue::new(&mut b.to).range(-16384.0..=16384.0).speed(8.0).prefix("to "));
                });
            }
            ui.horizontal(|ui| {
                if ui.small_button("Add band").clicked() && bands.len() < 16 {
                    let last = bands.last().map_or(0.0, |b| b.to);
                    bands.push(mc_worldgen_config::AxisBand { biome: 1, from: last, to: last + 250.0 });
                }
                if ui.small_button("Remove last").clicked() && bands.len() > 1 {
                    bands.pop();
                }
            });
        }
    }
}

/// Draws a biome drop-down for `(region, row, list)` that writes the picked id.
type BiomeCell<'a> = &'a dyn Fn(&mut Ui, (usize, usize, u8), &mut i32);

fn weighted_rows(ui: &mut Ui, i: usize, list: &mut Vec<WeightedBiome>, biome_cell: BiomeCell) {
    for (j, b) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            biome_cell(ui, (i, j, 0), &mut b.biome);
            ui.add(egui::DragValue::new(&mut b.weight).range(0.0..=1000.0).speed(0.1).prefix("weight "));
        });
    }
    ui.horizontal(|ui| {
        if ui.small_button("Add biome").clicked() && list.len() < 16 {
            list.push(WeightedBiome { biome: 1, weight: 1.0 });
        }
        if ui.small_button("Remove last").clicked() && list.len() > 1 {
            list.pop();
        }
    });
}

#[cfg(test)]
mod region_tests {
    use super::*;
    use crate::model::Editor;
    use serde_json::json;

    fn editor() -> Editor {
        Editor::new(mc_worldgen_config::WorldgenConfig::vanilla())
    }

    #[test]
    fn regions_are_added_edited_and_removed_through_the_editor_and_the_validator() {
        let mut e = editor();
        assert!(e.doc()["layers"].get("regions").is_none(), "vanilla has no regions key");
        let Op::Set(path, v) = add_region_op(e.doc()) else { panic!() };
        e.set(&path, v, 1.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(e.cfg().gen.layers.regions.len(), 1);
        // the plan's default rate: one per 65 km2
        assert!((e.cfg().gen.layers.regions[0].km2_per_region() - 65.0).abs() < 1.0);
        let Some(Op::Set(path, v)) = region_edit(e.doc(), 0, |d| {
            d.set_km2_per_region(30.0);
            d.rivers = RiverMode::Avoid;
        }) else {
            panic!()
        };
        e.set(&path, v, 2.0).unwrap();
        assert!((e.cfg().gen.layers.regions[0].km2_per_region() - 30.0).abs() < 1.0);
        assert_eq!(e.cfg().gen.layers.regions[0].rivers, RiverMode::Avoid);
        // the simulator row follows the numbers
        let rows = region_rows(&e.cfg().gen.layers, 0);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].expected_per_100km2 > 3.0 && rows[0].expected_per_100km2 < 3.6);
        assert!(rows[0].simulated_per_100km2 > 0.5, "{rows:?}");
        // removing it brings the vanilla document (and its hash) back
        let vanilla_hash = editor().hash().to_string();
        let op = crate::surface::remove_entry(e.doc(), "layers.regions", 0);
        let Op::Set(path, v) = op else { panic!() };
        e.set(&path, v, 3.0).unwrap();
        assert!(e.cfg().gen.layers.regions.is_empty());
        assert_eq!(e.hash(), vanilla_hash);
    }

    #[test]
    fn a_beta_region_comes_with_the_eleven_beta_biomes_and_validates() {
        let mut e = editor();
        let Op::Many(ops, _) = add_beta_region_op(e.doc()) else { panic!() };
        assert_eq!(ops.len(), 2, "the region and the biomes");
        for (i, (path, v)) in ops.into_iter().enumerate() {
            e.set(&path, v, 1.0 + i as f64).unwrap();
        }
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let c = e.cfg();
        assert_eq!(c.gen.layers.regions.len(), 1);
        assert_eq!(c.gen.layers.regions[0].interior.beta(), Some((-1, false)));
        assert_eq!(c.gen.band_biomes.iter().map(|b| b.id).collect::<Vec<_>>(), (40..=50).collect::<Vec<_>>());
        // a second one adds the region but not the biomes again
        let Op::Many(ops, _) = add_beta_region_op(e.doc()) else { panic!() };
        assert_eq!(ops.len(), 1);
        // the layout drop-down lists it
        assert_eq!(c.gen.layers.regions[0].interior.title(), "Beta 1.7.3");
    }

    #[test]
    fn biome_rivers_entries_come_and_go_and_normal_means_no_entry() {
        let mut e = editor();
        let entry = BiomeRivers { biome: 3, rivers: RiverMode::Valley, width: Some(220.0), depth: None };
        let Op::Set(path, v) = set_biome_rivers(e.doc(), &entry) else { panic!() };
        e.set(&path, v, 1.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(biome_rivers_of(e.doc(), 3), entry);
        assert_eq!(biome_rivers_of(e.doc(), 4).rivers, RiverMode::Normal);
        let Op::Set(path, v) = set_biome_rivers(e.doc(), &BiomeRivers { rivers: RiverMode::Normal, width: None, ..entry }) else { panic!() };
        e.set(&path, v, 2.0).unwrap();
        assert!(e.cfg().gen.layers.biome_rivers.is_empty());
        assert_eq!(json!(e.cfg().gen.layers.biome_rivers), json!([]));
    }
}
