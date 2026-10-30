//! Interior rise in the Studio (WG-INTERIOR): the map overlay of the interior distance, the "deepest point of this biome in the map" check, and
//! the rows of the Interior rise section of a biome (switch, numbers, easing, custom curve, summit crags, sharpness).
//!
//! The numbers come from the generator itself (`OverworldGenerator::interior_distances`), the very field the terrain reads, so the overlay and
//! the check show what the test bed, the iso slice and the 3D view generate. A scan covers a window of 384 x 384 noise-biome cells (1536 blocks)
//! round the map centre and runs on a worker thread; its result is cached until the document, the seed or the (snapped) window changes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Ui};
use mc_worldgen_config::{BiomeShaping, Easing, GenConfig, InteriorRise};
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{Cx, Op};
use crate::vertical::field_row;

/// Cells (4 blocks) per side of a scan window.
pub const SIDE: i32 = 384;
/// The window origin snaps to this many cells, so a small pan keeps the cached scan.
const SNAP: i32 = 64;

/// One finished scan.
pub struct Scan {
    /// The window's first cell.
    pub cx0: i32,
    pub cz0: i32,
    /// `SIDE * SIDE` RGBA pixels, one per cell.
    pub rgba: Vec<u8>,
    /// The cap of the distance field (blocks).
    pub cap: f32,
    /// `(biome id, deepest interior distance in the window in blocks)` of every custom biome with a rise (`-1` = the biome is not in the window).
    pub deepest: Vec<(i32, f32)>,
}

/// The ids of the custom biomes that have a rise.
pub fn rise_ids(gen: &GenConfig) -> Vec<i32> {
    gen.band_biomes.iter().filter(|b| b.shaping.as_ref().is_some_and(|s| s.interior_rise.is_some())).map(|b| b.id).collect()
}

/// Overlay colour of a distance: dark blue at an edge through green to yellow at the cap, translucent.
pub fn colour(d: f32, cap: f32) -> [u8; 4] {
    let t = (d / cap.max(1.0)).clamp(0.0, 1.0);
    let mix = |a: [f32; 4], b: [f32; 4], u: f32| [0, 1, 2, 3].map(|i| (a[i] + (b[i] - a[i]) * u) as u8);
    if t < 0.5 {
        mix([20.0, 20.0, 90.0, 150.0], [30.0, 190.0, 120.0, 150.0], t * 2.0)
    } else {
        mix([30.0, 190.0, 120.0, 150.0], [255.0, 235.0, 60.0, 180.0], (t - 0.5) * 2.0)
    }
}

/// The scan of a config: the generator's interior distance over the window from cell `(cx0, cz0)`. `None` when no biome has a rise.
pub fn scan(gen: &Arc<GenConfig>, seed: i64, cx0: i32, cz0: i32) -> Option<Scan> {
    let mut g = mc_core::overworld::OverworldGenerator::with_config(seed, gen.clone());
    g.set_top(crate::gen3d::preview_top(gen));
    let (d, cap) = g.interior_distances(cx0, cz0, SIDE, SIDE)?;
    let ids = g.biome_source.get_noise_biomes(cx0, cz0, SIDE, SIDE);
    let mut rgba = Vec::with_capacity(d.len() * 4);
    for &e in &d {
        rgba.extend_from_slice(&colour(e, cap));
    }
    let deepest = rise_ids(gen)
        .into_iter()
        .map(|id| (id, d.iter().zip(ids.iter()).filter(|(_, &i)| i == id).map(|(&e, _)| e).fold(-1.0f32, f32::max)))
        .collect();
    Some(Scan { cx0, cz0, rgba, cap, deepest })
}

/// What the last finished scan found, for the biome page (`(document token, deepest per biome)`).
static LAST: Mutex<Option<(String, Vec<(i32, f32)>)>> = Mutex::new(None);

/// The deepest interior distance (blocks) the last scan found of biome `id` (`Some(-1.0)` = not in the map window, `None` = no scan yet).
pub fn deepest(id: i32) -> Option<f32> {
    LAST.lock().ok()?.as_ref()?.1.iter().find(|(i, _)| *i == id).map(|(_, d)| *d)
}

type Slot = Arc<Mutex<Option<(String, i32, i32, Scan)>>>;

/// The overlay's state in the map view.
pub struct Overlay {
    pub on: bool,
    gen: Option<Arc<GenConfig>>,
    token: String,
    seed: i64,
    slot: Slot,
    running: Arc<AtomicBool>,
    scan: Option<Scan>,
    tex: Option<egui::TextureHandle>,
    tex_for: (i32, i32),
}

impl Overlay {
    pub fn new() -> Self {
        Self { on: false, gen: None, token: String::new(), seed: 0, slot: Arc::new(Mutex::new(None)), running: Arc::new(AtomicBool::new(false)), scan: None, tex: None, tex_for: (i32::MAX, 0) }
    }

    /// The document the map follows changed (or its seed).
    pub fn set_inputs(&mut self, gen: &GenConfig, token: &str, seed: i64) {
        if self.token == token && self.seed == seed {
            return;
        }
        self.token = token.to_string();
        self.seed = seed;
        self.gen = (!rise_ids(gen).is_empty()).then(|| Arc::new(gen.clone()));
        if self.gen.is_none() {
            self.scan = None;
            self.tex = None;
            if let Ok(mut l) = LAST.lock() {
                *l = None;
            }
        }
    }

    pub fn available(&self) -> bool {
        self.gen.is_some()
    }

    /// Starts a scan round the view centre when the cached one is for something else; takes a finished one.
    pub fn tick(&mut self, ctx: &egui::Context, centre: (f64, f64)) {
        let Some(gen) = self.gen.clone() else { return };
        let snap = |b: f64| ((b / 4.0).floor() as i32 - SIDE / 2).div_euclid(SNAP) * SNAP;
        let (cx0, cz0) = (snap(centre.0), snap(centre.1));
        if let Ok(mut s) = self.slot.lock() {
            if let Some((tok, _, _, _)) = s.as_ref() {
                if *tok == self.token {
                    let (_, _, _, sc) = s.take().expect("checked");
                    if let Ok(mut l) = LAST.lock() {
                        *l = Some((self.token.clone(), sc.deepest.clone()));
                    }
                    self.scan = Some(sc);
                } else {
                    *s = None;
                }
            }
        }
        let fresh = self.scan.as_ref().is_some_and(|s| (s.cx0, s.cz0) == (cx0, cz0)) && LAST.lock().ok().is_some_and(|l| l.as_ref().is_some_and(|l| l.0 == self.token));
        if !fresh && !self.running.swap(true, Ordering::SeqCst) {
            let (slot, running, token, seed) = (self.slot.clone(), self.running.clone(), self.token.clone(), self.seed);
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new().name("interior-scan".into()).stack_size(256 << 20).spawn(move || {
                if let Some(sc) = scan(&gen, seed, cx0, cz0) {
                    if let Ok(mut s) = slot.lock() {
                        *s = Some((token, cx0, cz0, sc));
                    }
                }
                running.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            });
            if spawned.is_err() {
                self.running.store(false, Ordering::SeqCst);
            }
        }
        if !fresh {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Paints the overlay over the map; `to_screen` maps block coordinates to the screen.
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, to_screen: &dyn Fn(f64, f64) -> egui::Pos2) {
        if !self.on {
            return;
        }
        let Some(sc) = &self.scan else { return };
        if self.tex.is_none() || self.tex_for != (sc.cx0, sc.cz0) {
            let img = egui::ColorImage::from_rgba_unmultiplied([SIDE as usize, SIDE as usize], &sc.rgba);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture("interior-overlay", img, egui::TextureOptions::NEAREST)),
            }
            self.tex_for = (sc.cx0, sc.cz0);
        }
        if let Some(t) = &self.tex {
            let r = egui::Rect::from_min_max(to_screen(sc.cx0 as f64 * 4.0, sc.cz0 as f64 * 4.0), to_screen((sc.cx0 + SIDE) as f64 * 4.0, (sc.cz0 + SIDE) as f64 * 4.0));
            painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
    }

    /// A caption for the legend: the scale of the colours.
    pub fn caption(&self) -> Option<String> {
        let sc = self.scan.as_ref()?;
        Some(format!("Interior distance: dark blue = at a biome edge, green = {} blocks in, yellow = {} or more", (sc.cap / 2.0).round(), sc.cap.round()))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the biome page

const TIP: &str = "The deeper a column lies inside this biome (blocks to the nearest column of another biome), the more the ground rises: nothing up to 'Start', the full height from 'Full' on, eased in between. A small patch stays a valley; a big one grows a mountain.";

/// What switching the rise on writes: a mountain of 80 blocks from 48 to 256 blocks inside.
pub fn rise_default() -> Value {
    serde_json::to_value(InteriorRise::new(48.0, 256.0, 80.0)).unwrap_or_else(|_| json!({}))
}

/// The rise switched on (its default; the shaping object is created when the biome has none) or off.
pub fn set_rise(cur: &Value, idx: usize, on: bool) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping");
    let mut sh = get(cur, &path).and_then(Value::as_object).cloned().unwrap_or_default();
    if on {
        sh.insert("interior_rise".into(), rise_default());
    } else {
        sh.remove("interior_rise");
    }
    Some(Op::Set(path, Value::Object(sh)))
}

/// A part of the rise switched on (`default`) or off (`None`): `summit`, `sharpness`, or the custom curve.
pub fn set_part(cur: &Value, idx: usize, key: &str, value: Option<Value>) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.interior_rise");
    let mut o = get(cur, &path)?.as_object()?.clone();
    match value {
        Some(v) => o.insert(key.into(), v),
        None => o.remove(key),
    };
    Some(Op::Set(path, Value::Object(o)))
}

/// The easing set; a custom one gets a default curve (the points it needs), any other drops the curve.
pub fn set_easing(cur: &Value, idx: usize, easing: Easing) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.interior_rise");
    let mut o = get(cur, &path)?.as_object()?.clone();
    let name = serde_json::to_value(easing).ok()?;
    if o.get("easing") == Some(&name) {
        return None;
    }
    o.insert("easing".into(), name);
    if easing == Easing::Custom {
        o.insert("curve".into(), json!([{"at": 0.0, "offset": 0.0}, {"at": 0.5, "offset": 0.15}, {"at": 1.0, "offset": 1.0}]));
    } else {
        o.remove("curve");
    }
    Some(Op::Set(path, Value::Object(o)))
}

/// A point added to the custom curve: halfway between its last two points (the curve keeps its end), or in the middle of an empty / one-point curve.
pub fn add_curve_point(cur: &Value, idx: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.interior_rise.curve");
    let mut pts = get(cur, &path)?.as_array()?.clone();
    if pts.len() >= mc_worldgen_config::MAX_CURVE_POINTS {
        return None;
    }
    let num = |p: &Value, k: &str| p[k].as_f64().unwrap_or(0.0);
    let n = pts.len();
    let (at, offset, place) = match n {
        0 => (0.5, 0.5, 0),
        1 => ((num(&pts[0], "at") + 1.0) / 2.0, (num(&pts[0], "offset") + 1.0) / 2.0, 1),
        _ => ((num(&pts[n - 2], "at") + num(&pts[n - 1], "at")) / 2.0, (num(&pts[n - 2], "offset") + num(&pts[n - 1], "offset")) / 2.0, n - 1),
    };
    if place > 0 && at <= num(&pts[place - 1], "at") {
        return None;
    }
    pts.insert(place, json!({"at": at, "offset": offset}));
    Some(Op::Set(path, Value::Array(pts)))
}

pub fn remove_curve_point(cur: &Value, idx: usize, i: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}].shaping.interior_rise.curve");
    let mut pts = get(cur, &path)?.as_array()?.clone();
    if i >= pts.len() || pts.len() <= 1 {
        return None;
    }
    pts.remove(i);
    Some(Op::Set(path, Value::Array(pts)))
}

fn easing_label(e: Easing) -> &'static str {
    match e {
        Easing::Linear => "Linear",
        Easing::Smoothstep => "Smoothstep",
        Easing::EaseIn => "Ease in",
        Easing::EaseOut => "Ease out",
        Easing::EaseInOut => "Ease in-out",
        Easing::Exponential => "Exponential",
        Easing::Custom => "Custom curve",
    }
}

/// The text of the quick check for biome `id` (the scan found `deepest`; the rise reaches its full height at `full`).
pub fn check_text(deepest: Option<f32>, start: f64, full: f64) -> (String, bool) {
    match deepest {
        None => ("Scanning the map...".into(), true),
        Some(d) if d < 0.0 => ("This biome is not in the scanned part of the map (move the map to where it is).".into(), false),
        Some(d) if (d as f64) < start => (format!("Deepest point in the map: {d:.0} blocks. That is under the start ({start:.0}): this biome stays a valley here."), false),
        Some(d) if (d as f64) < full => (format!("Deepest point in the map: {d:.0} blocks. The rise starts, but the biome is too small to reach its full height ({full:.0} blocks needed)."), false),
        Some(d) => (format!("Deepest point in the map: {d:.0} blocks. The mountain reaches its full height."), true),
    }
}

/// A plot of the easing: the rise factor from the start to the full distance, with a custom curve's points.
fn plot(ui: &mut Ui, rise: &InteriorRise) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(180.0, 80.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    p.rect_stroke(rect, 2.0, ui.visuals().widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
    let span = (rise.full - rise.start).max(1.0) as f64;
    let pts: Vec<egui::Pos2> = (0..=60)
        .map(|i| {
            let t = i as f64 / 60.0;
            let f = rise.factor(rise.start as f64 + t * span);
            egui::pos2(rect.min.x + (t as f32) * rect.width(), rect.max.y - 3.0 - (f as f32) * (rect.height() - 6.0))
        })
        .collect();
    p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, egui::Color32::from_rgb(110, 200, 120))));
}

/// The rows of the Interior rise section of band biome `sel` (`p` = `band_biomes[sel]`, `biome` its object).
pub fn rows(ui: &mut Ui, cx: &Cx, sel: usize, biome: &Value, ops: &mut Vec<Op>) {
    let sp = format!("band_biomes[{sel}].shaping.interior_rise");
    let rise = biome.get("shaping").and_then(|s| s.get("interior_rise"));
    ui.label("Interior rise").on_hover_text(TIP);
    ui.vertical(|ui| {
        let mut now = rise.is_some();
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut now, if rise.is_some() { "on" } else { "off" })).on_hover_text(TIP).changed() {
            ops.extend(set_rise(cx.cur, sel, now));
        }
    });
    ui.end_row();
    let Some(rise) = rise else { return };
    let has = |k: &str| rise.get(k).is_some();
    let dist = Kind::Float { lo: 0.0, hi: mc_worldgen_config::MAX_INTERIOR as f64, open_lo: false };
    field_row(ui, cx, "   Start (blocks)", "The interior distance where the rise begins: columns closer to an edge than this stay at the biome's own height (0 to 512).", &format!("{sp}.start"), dist, ops);
    field_row(ui, cx, "   Full (blocks)", "The interior distance of the full rise: from here on the ground is Height blocks higher. At least 4 above Start, at most 512. The distance field is capped at the largest Full of the world.", &format!("{sp}.full"), Kind::Float { lo: 4.0, hi: mc_worldgen_config::MAX_INTERIOR as f64, open_lo: false }, ops);
    field_row(ui, cx, "   Height (blocks)", "How far the ground is lifted at the full rise, above the biome's own height (negative digs a basin). A tall world and a terrain height limit above the summit are needed (Terrain page).", &format!("{sp}.height"), Kind::Float { lo: -512.0, hi: 512.0, open_lo: false }, ops);
    // the easing
    let cur_easing: Easing = rise.get("easing").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    ui.label("   Easing").on_hover_text("How the rise grows between Start and Full.");
    ui.horizontal(|ui| {
        let mut e = cur_easing;
        ui.add_enabled_ui(!cx.read_only, |ui| {
            egui::ComboBox::from_id_salt(("interior-easing", sel)).selected_text(easing_label(e)).show_ui(ui, |ui| {
                for c in Easing::ALL {
                    ui.selectable_value(&mut e, c, easing_label(c));
                }
            });
        });
        if e != cur_easing {
            ops.extend(set_easing(cx.cur, sel, e));
        }
        if let Ok(r) = serde_json::from_value::<InteriorRise>(rise.clone()) {
            plot(ui, &r);
        }
    });
    ui.end_row();
    if cur_easing == Easing::Custom {
        let n = rise.get("curve").and_then(Value::as_array).map_or(0, Vec::len);
        for i in 0..n {
            field_row(ui, cx, &format!("   Point {} at", i + 1), "How far from Start to Full (0 to 1); the points must be in increasing order.", &format!("{sp}.curve[{i}].at"), Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }, ops);
            field_row(ui, cx, "      rises to", "The part of the Height reached there (0 to 1).", &format!("{sp}.curve[{i}].offset"), Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }, ops);
        }
        ui.label("   Points");
        ui.horizontal(|ui| {
            if ui.add_enabled(!cx.read_only && n < mc_worldgen_config::MAX_CURVE_POINTS, egui::Button::new("Add a point")).clicked() {
                ops.extend(add_curve_point(cx.cur, sel));
            }
            if ui.add_enabled(!cx.read_only && n > 1, egui::Button::new("Remove the last")).clicked() {
                ops.extend(remove_curve_point(cx.cur, sel, n - 1));
            }
        });
        ui.end_row();
    }
    // the summit
    ui.label("   Summit crags").on_hover_text("A ridged or billow noise whose amplitude grows with the rise: the flanks stay smooth and the top gets crags.");
    ui.vertical(|ui| {
        let mut on = has("summit");
        let label = if on { "on" } else { "off" };
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, label)).changed() {
            ops.extend(set_part(cx.cur, sel, "summit", on.then(|| json!({"ridged": true, "scale": 64.0, "amplitude": 25.0, "octaves": 3}))));
        }
    });
    ui.end_row();
    if has("summit") {
        let ridged = rise.get("summit").and_then(|s| s.get("ridged")).and_then(Value::as_bool).unwrap_or(true);
        ui.label("      Shape");
        ui.horizontal(|ui| {
            let mut r = ridged;
            ui.add_enabled_ui(!cx.read_only, |ui| {
                ui.selectable_value(&mut r, true, "Ridged crests");
                ui.selectable_value(&mut r, false, "Billow humps");
            });
            if r != ridged {
                ops.push(Op::Set(format!("{sp}.summit.ridged"), json!(r)));
            }
        });
        ui.end_row();
        field_row(ui, cx, "      Scale (blocks)", "Wavelength of the largest crag (16 to 4096).", &format!("{sp}.summit.scale"), Kind::Float { lo: 16.0, hi: 4096.0, open_lo: false }, ops);
        field_row(ui, cx, "      Amplitude (blocks)", "Crag height at the full rise (it is scaled down with the rise).", &format!("{sp}.summit.amplitude"), Kind::Float { lo: -512.0, hi: 512.0, open_lo: false }, ops);
        field_row(ui, cx, "      Octaves", "1 to 6 layers of noise.", &format!("{sp}.summit.octaves"), Kind::Int { lo: 1, hi: 6 }, ops);
    }
    ui.label("   Sharpness").on_hover_text("Keeps the flanks lower and the last stretch steeper (the rise to a higher power): a peak instead of a dome.");
    ui.vertical(|ui| {
        let mut on = has("sharpness");
        let label = if on { "on" } else { "off" };
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, label)).changed() {
            ops.extend(set_part(cx.cur, sel, "sharpness", on.then(|| json!(0.5))));
        }
    });
    ui.end_row();
    if has("sharpness") {
        field_row(ui, cx, "      Amount", "0 = none, 1 = the rise to the 4th power (0 to 1).", &format!("{sp}.sharpness"), Kind::Float { lo: 0.0, hi: 1.0, open_lo: false }, ops);
    }
    // the quick check
    if let Some(id) = biome.get("id").and_then(Value::as_i64) {
        let start = get(cx.cur, &format!("{sp}.start")).and_then(Value::as_f64).unwrap_or(0.0);
        let full = get(cx.cur, &format!("{sp}.full")).and_then(Value::as_f64).unwrap_or(0.0);
        ui.label("   Check").on_hover_text("Reads the interior distance the generator makes in a 1536 block window round the centre of the seed map (Preview tab).");
        let (text, ok) = check_text(deepest(id as i32), start, full);
        ui.vertical(|ui| {
            let c = if ok { ui.visuals().text_color() } else { ui.visuals().warn_fg_color };
            ui.colored_label(c, text);
        });
        ui.end_row();
    }
}

#[allow(dead_code)]
fn _uses(_: &BiomeShaping) {}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::*;

    fn gen_with_rise() -> GenConfig {
        let mut c = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.name = "valley".into();
        b.id = 40;
        b.decorator.biome = 40;
        b.kind = BiomeKind::Forest;
        b.snowy = false;
        b.top_block = 2;
        b.filler_block = 3;
        b.base_height = Some(0.15);
        b.height_variation = Some(0.25);
        b.shaping = Some(BiomeShaping { interior_rise: Some(InteriorRise::new(20.0, 120.0, 40.0)), ..Default::default() });
        c.band_biomes.push(b);
        c.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 2.5 });
        c.terrain.max_height = 256;
        c
    }

    #[test]
    fn the_scan_reads_the_generators_field() {
        let cfg = Arc::new(gen_with_rise());
        let seed = 77;
        let s = std::thread::Builder::new().stack_size(256 << 20).spawn(move || scan(&cfg, seed, -192, -192)).unwrap().join().unwrap().expect("a rise is configured");
        assert_eq!(s.rgba.len(), (SIDE * SIDE * 4) as usize);
        assert_eq!(s.cap, 120.0);
        let (id, d) = s.deepest[0];
        assert_eq!(id, 40);
        // the valley biome exists in a 1536 block window, and no distance is above the cap
        assert!(d > 0.0 && d <= 120.0, "{d}");
        // no rise, no scan
        let plain = Arc::new(GenConfig::default());
        assert!(std::thread::Builder::new().stack_size(256 << 20).spawn(move || scan(&plain, 1, 0, 0)).unwrap().join().unwrap().is_none());
    }

    #[test]
    fn the_overlay_colours_run_from_the_edge_to_the_cap() {
        assert_eq!(colour(0.0, 200.0), [20, 20, 90, 150]);
        assert_eq!(colour(200.0, 200.0), [255, 235, 60, 180]);
        assert_eq!(colour(900.0, 200.0), colour(200.0, 200.0));
    }

    #[test]
    fn the_check_names_the_three_cases() {
        assert!(check_text(Some(10.0), 40.0, 200.0).0.contains("valley"));
        assert!(check_text(Some(100.0), 40.0, 200.0).0.contains("too small"));
        let (t, ok) = check_text(Some(300.0), 40.0, 200.0);
        assert!(ok && t.contains("full height"));
        assert!(check_text(Some(-1.0), 40.0, 200.0).0.contains("not in the scanned"));
        assert!(check_text(None, 40.0, 200.0).1);
    }

    #[test]
    fn the_edits_switch_the_parts_on_and_off() {
        let doc = crate::model::gen_value(&gen_with_rise());
        let apply = |doc: &Value, op: Option<Op>| -> Value {
            let Some(Op::Set(path, v)) = op else { panic!("no op") };
            let mut d = doc.clone();
            crate::model::set(&mut d, &path, v).expect("path");
            d
        };
        let off = apply(&doc, set_rise(&doc, 0, false));
        assert!(get(&off, "band_biomes[0].shaping.interior_rise").is_none());
        let on = apply(&off, set_rise(&off, 0, true));
        let r: InteriorRise = serde_json::from_value(get(&on, "band_biomes[0].shaping.interior_rise").unwrap().clone()).unwrap();
        assert_eq!((r.start, r.full, r.height), (48.0, 256.0, 80.0));
        let custom = apply(&on, set_easing(&on, 0, Easing::Custom));
        let g: GenConfig = serde_json::from_value(custom.clone()).unwrap();
        assert!(validate(&g).is_empty(), "{:?}", validate(&g));
        let more = apply(&custom, add_curve_point(&custom, 0));
        assert_eq!(get(&more, "band_biomes[0].shaping.interior_rise.curve").unwrap().as_array().unwrap().len(), 4);
        let g: GenConfig = serde_json::from_value(more.clone()).unwrap();
        assert!(validate(&g).is_empty(), "{:?}", validate(&g));
        let back = apply(&more, set_easing(&more, 0, Easing::Linear));
        assert!(get(&back, "band_biomes[0].shaping.interior_rise.curve").is_none());
        let crags = apply(&back, set_part(&back, 0, "summit", Some(json!({"ridged": false, "scale": 80.0, "amplitude": 10.0, "octaves": 2}))));
        let g: GenConfig = serde_json::from_value(crags).unwrap();
        assert!(validate(&g).is_empty());
    }
}
