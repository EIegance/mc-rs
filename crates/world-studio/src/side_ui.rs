//! The side (X-Y) view tab (WG-E3): the cut of `side.rs` drawn as one picture, band biomes visible as layers, with the legend,
//! a hover read-out and the controls (the cut's z, the window's x and width). It follows the document like the other previews.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use mc_worldgen_config::GenConfig;

use crate::side::{Msg, Request, SideEngine, Slice, AIR, MAX_N, MIN_N, SOLID, WATER};
use crate::voxel::{band_colors, BandColors};

/// The seconds an edit waits before the cut is remade (a drag sends many).
const DEBOUNCE: f64 = 0.12;
const WIDTHS: [i32; 5] = [8, 16, 24, 32, 48];

/// What the tab reads of the app.
pub struct Input<'a> {
    pub gen: &'a GenConfig,
    pub hash: &'a str,
    pub valid: bool,
    pub seed: i64,
    pub pick: Option<(i32, i32)>,
    pub map_centre: (i32, i32),
}

pub struct SideView {
    engine: SideEngine,
    slice: Option<Arc<Slice>>,
    slice_no: u64,
    tex: Option<egui::TextureHandle>,
    /// (slice number, band colours key, air shows bands, dark) the texture was made for.
    tex_key: Option<(u64, u64, bool, bool)>,
    present: Vec<Present>,
    z: i32,
    x_centre: i32,
    n: i32,
    air_bands: bool,
    started: bool,
    last_pick: Option<(i32, i32)>,
    applied: String,
    pending: Option<(String, f64)>,
    error: Option<String>,
    seed: i64,
}

/// A biome in the cut, for the legend.
struct Present {
    id: u8,
    band: bool,
    blocks: usize,
}

impl SideView {
    pub fn new() -> Self {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6);
        Self {
            engine: SideEngine::new(threads),
            slice: None,
            slice_no: 0,
            tex: None,
            tex_key: None,
            present: Vec::new(),
            z: 0,
            x_centre: 0,
            n: 16,
            air_bands: true,
            started: false,
            last_pick: None,
            applied: String::new(),
            pending: None,
            error: None,
            seed: 0,
        }
    }

    /// MC_STUDIO_SIDE="n=24;z=0;x=-100;air=0" (for screenshots).
    pub fn start_from_env(&mut self) {
        let Ok(spec) = std::env::var("MC_STUDIO_SIDE") else { return };
        for kv in spec.split(';').filter(|s| !s.is_empty()) {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k.trim() {
                "n" => self.n = v.trim().parse().unwrap_or(self.n).clamp(MIN_N, MAX_N),
                "z" => self.z = v.trim().parse().unwrap_or(self.z),
                "x" => self.x_centre = v.trim().parse().unwrap_or(self.x_centre),
                "air" => self.air_bands = v.trim() != "0",
                _ => {}
            }
        }
        self.started = true;
    }

    /// The screenshot hook waits for this: a cut was made for the document as it is.
    pub fn settled(&self) -> bool {
        self.started && self.slice.is_some() && !self.engine.busy && self.pending.is_none() && self.tex_key.is_some()
    }

    /// (what, done, total) while the cut is being made.
    pub fn progress(&self) -> Option<(String, usize, usize)> {
        let (done, total) = self.engine.progress()?;
        Some(("Remaking the side view".to_string(), done, total))
    }

    fn request_for(&self, input: &Input) -> Request {
        let x0 = (self.x_centre - self.n * 8).div_euclid(16) * 16;
        Request { seed: input.seed, gen: Arc::new(input.gen.clone()), z: self.z, x0, n: self.n }
    }

    fn feed(&mut self, input: &Input, now: f64, ctx: &egui::Context) {
        if !input.valid {
            return;
        }
        let x0 = (self.x_centre - self.n * 8).div_euclid(16) * 16;
        let token = format!("{}|{}|{}|{}|{}", input.hash, input.seed, self.z, x0, self.n);
        if token == self.applied {
            self.pending = None;
            return;
        }
        match &self.pending {
            Some((t, _)) if *t == token => {}
            _ => self.pending = Some((token.clone(), now)),
        }
        let since = self.pending.as_ref().map_or(now, |p| p.1);
        if self.applied.is_empty() || now - since >= DEBOUNCE {
            let req = self.request_for(input);
            self.engine.update(&req);
            self.applied = token;
            self.pending = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }

    fn drain(&mut self, ctx: &egui::Context) {
        for m in self.engine.poll() {
            match m {
                Msg::Slice { slice, .. } => {
                    self.present = present_of(&slice);
                    self.slice = Some(slice);
                    self.slice_no += 1;
                    self.error = None;
                }
                Msg::Failed { text, .. } => self.error = Some(format!("The generator refused this config: {text}")),
            }
        }
        if self.engine.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, input: &Input) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.seed = input.seed;
        if !self.started {
            self.started = true;
            self.x_centre = input.pick.unwrap_or(input.map_centre).0;
            self.z = input.pick.unwrap_or(input.map_centre).1;
            self.last_pick = input.pick;
        }
        if input.pick != self.last_pick {
            self.last_pick = input.pick;
            if let Some((x, z)) = input.pick {
                self.x_centre = x;
                self.z = z;
            }
        }
        self.feed(input, now, &ctx);
        self.drain(&ctx);

        ui.horizontal_wrapped(|ui| {
            ui.label("Cut at Z");
            ui.add(egui::DragValue::new(&mut self.z).speed(1.0)).on_hover_text("The block row the cut follows (the X-Y plane at this z)");
            ui.label("around X");
            ui.add(egui::DragValue::new(&mut self.x_centre).speed(2.0)).on_hover_text("The middle of the window, in blocks");
            ui.label("Width");
            egui::ComboBox::from_id_salt("side-width").selected_text(format!("{} chunks", self.n)).show_ui(ui, |ui| {
                for w in WIDTHS {
                    ui.selectable_value(&mut self.n, w, format!("{w} chunks ({} blocks)", w * 16));
                }
            });
            if ui.small_button("Map centre").on_hover_text("Cut through the middle of the seed map").clicked() {
                self.x_centre = input.map_centre.0;
                self.z = input.map_centre.1;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.air_bands, "Show bands in the air").on_hover_text("Tint the empty cells of a band too, so a band reads as a layer above the ground");
            ui.weak(format!("Seed {} (the seed map's)", input.seed));
        });
        if !input.valid {
            ui.colored_label(ui.visuals().error_fg_color, "The config has problems: the cut shows the last valid one.");
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        let Some(slice) = self.slice.clone() else {
            ui.add_space(8.0);
            ui.weak("Making the cut ...");
            return;
        };

        // the picture
        let (pal, pal_key) = band_colors(input.gen);
        let dark = ui.visuals().dark_mode;
        let key = (self.slice_no, pal_key, self.air_bands, dark);
        if self.tex_key != Some(key) {
            let img = paint(&slice, &pal, self.air_bands, dark);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture("side-view", img, egui::TextureOptions::NEAREST)),
            }
            self.tex_key = Some(key);
        }
        let Some(tex) = self.tex.clone() else { return };
        let w = ui.available_width().max(160.0);
        let sx = w / slice.width as f32;
        let sy = sx.min(440.0 / slice.height as f32);
        let (resp, painter) = ui.allocate_painter(Vec2::new(w, slice.height as f32 * sy), Sense::hover());
        let rect = resp.rect;
        painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let y_to_px = |y: i32| rect.max.y - (y - slice.y_min) as f32 * sy;
        let line = Color32::from_white_alpha(70);
        let sea = input.gen.terrain.sea_level;
        for (y, label, solid) in [(0, "y 0", true), (sea, "sea level", false)] {
            let py = y_to_px(y);
            painter.line_segment([Pos2::new(rect.min.x, py), Pos2::new(rect.max.x, py)], Stroke::new(1.0, if solid { Color32::from_rgb(230, 190, 80) } else { line }));
            painter.text(Pos2::new(rect.min.x + 3.0, py - 2.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(10.0), Color32::from_rgb(235, 235, 235));
        }
        for y in (64..slice.y_max()).step_by(64) {
            if y != sea {
                let py = y_to_px(y);
                painter.line_segment([Pos2::new(rect.min.x, py), Pos2::new(rect.min.x + 8.0, py)], Stroke::new(1.0, line));
                painter.text(Pos2::new(rect.min.x + 10.0, py), egui::Align2::LEFT_CENTER, format!("{y}"), egui::FontId::proportional(10.0), Color32::from_rgb(235, 235, 235));
            }
        }
        painter.text(Pos2::new(rect.min.x + 3.0, rect.max.y - 2.0), egui::Align2::LEFT_BOTTOM, format!("x {}", slice.x0), egui::FontId::proportional(10.0), Color32::from_rgb(235, 235, 235));
        painter.text(Pos2::new(rect.max.x - 3.0, rect.max.y - 2.0), egui::Align2::RIGHT_BOTTOM, format!("x {}", slice.x0 + slice.width as i32), egui::FontId::proportional(10.0), Color32::from_rgb(235, 235, 235));
        let mut hover = String::new();
        if let Some(p) = resp.hover_pos() {
            let x = slice.x0 + ((p.x - rect.min.x) / sx).floor() as i32;
            let y = slice.y_min + ((rect.max.y - p.y) / sy).floor() as i32;
            if let Some(id) = slice.biome_at(x, y) {
                let band = slice.band[slice.idx((x - slice.x0) as usize, y)] != mc_core::band_cells::NO_CELL;
                let mat = match slice.mat[slice.idx((x - slice.x0) as usize, y)] {
                    SOLID => "solid",
                    WATER => "water",
                    _ => "air",
                };
                hover = format!("x {x}  y {y}  z {}: {} ({}), {mat}", slice.z, biome_label(input.gen, id), if band { "vertical band" } else { "column biome" });
            }
            painter.line_segment([Pos2::new(p.x, rect.min.y), Pos2::new(p.x, rect.max.y)], Stroke::new(1.0, Color32::from_white_alpha(50)));
            painter.line_segment([Pos2::new(rect.min.x, p.y), Pos2::new(rect.max.x, p.y)], Stroke::new(1.0, Color32::from_white_alpha(50)));
        }
        ui.weak(if hover.is_empty() { "Hover the picture to read a block's biome.".to_string() } else { hover });
        ui.weak(format!("Heights from y {} to {}; the deep layer is drawn as it would be in a world that reaches down to y -128.", slice.y_min, slice.y_max()));

        // the legend
        ui.add_space(4.0);
        crate::theme::heading(ui, "Biomes in the cut");
        egui::Grid::new("side-legend").num_columns(3).spacing([10.0, 3.0]).show(ui, |ui| {
            for p in &self.present {
                let c = color_of(&pal, p.id);
                let (r, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                ui.label(biome_label(input.gen, p.id));
                ui.weak(format!("{}{}", if p.band { "band, " } else { "" }, share(p.blocks, slice.width * slice.height)));
                ui.end_row();
            }
        });
    }
}

fn share(n: usize, total: usize) -> String {
    format!("{:.1} % of the cut", n as f64 * 100.0 / total.max(1) as f64)
}

fn biome_label(gen: &GenConfig, id: u8) -> String {
    match gen.band_biomes.iter().find(|b| b.id == i32::from(id)) {
        Some(b) => b.title.clone(),
        None => crate::schema::biome_name(i64::from(id)),
    }
}

fn color_of(pal: &BandColors, id: u8) -> [u8; 3] {
    pal[id as usize].unwrap_or_else(|| crate::map::biome_color(id))
}

/// The biomes in the cut, most blocks first.
fn present_of(s: &Slice) -> Vec<Present> {
    let mut m: BTreeMap<(u8, bool), usize> = BTreeMap::new();
    for i in 0..s.band.len() {
        let band = s.band[i] != mc_core::band_cells::NO_CELL;
        *m.entry((if band { s.band[i] } else { s.column[i] }, band)).or_insert(0) += 1;
    }
    let mut v: Vec<Present> = m.into_iter().map(|((id, band), blocks)| Present { id, band, blocks }).collect();
    v.sort_by(|a, b| b.blocks.cmp(&a.blocks));
    v
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let f = |i: usize| (a[i] as f32 * (1.0 - t) + b[i] as f32 * t).round() as u8;
    [f(0), f(1), f(2)]
}

/// The picture: one pixel per block, the top row is the highest y. Solid blocks take their biome's colour, water is bluer, air shows
/// the background (and, with `air_bands`, a faint tint of the band cell it lies in); the edge of a band cell group is outlined.
pub fn paint(s: &Slice, pal: &BandColors, air_bands: bool, dark: bool) -> egui::ColorImage {
    let bg: [u8; 3] = if dark { [24, 28, 38] } else { [214, 226, 240] };
    let (w, h) = (s.width, s.height);
    let mut rgba = vec![0u8; w * h * 4];
    for xi in 0..w {
        for row in 0..h {
            let y = s.y_min + (h - 1 - row) as i32;
            let i = s.idx(xi, y);
            let band = s.band[i];
            let in_band = band != mc_core::band_cells::NO_CELL;
            let id = if in_band { band } else { s.column[i] };
            let base = color_of(pal, id);
            let mut c = match s.mat[i] {
                SOLID => base,
                WATER => mix(base, [50, 90, 200], 0.65),
                _ => {
                    if in_band && air_bands {
                        mix(bg, base, 0.4)
                    } else {
                        bg
                    }
                }
            };
            // the outline of a band: a neighbouring block (left, right, above, below) in another cell group
            let nb = |dx: i32, dy: i32| -> Option<u8> {
                let (nx, ny) = (xi as i32 + dx, y + dy);
                if nx < 0 || nx >= w as i32 || ny < s.y_min || ny >= s.y_max() {
                    return None;
                }
                Some(s.band[s.idx(nx as usize, ny)])
            };
            let edge = [(-1, 0), (1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dy)| nb(dx, dy).is_some_and(|n| n != band && (in_band || n != mc_core::band_cells::NO_CELL)));
            if edge && (s.mat[i] != AIR || air_bands) {
                c = mix(c, [0, 0, 0], 0.45);
            }
            let o = (row * w + xi) * 4;
            rgba[o..o + 3].copy_from_slice(&c);
            rgba[o + 3] = 255;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::band_cells::NO_CELL;

    fn tiny() -> Slice {
        // 5 columns, y -128..-124 (4 rows): column 2 is a band cell in rows 0-2 (row 2 is air), column 4 has an air block at row 3
        let (w, h) = (5usize, 4usize);
        let mut s = Slice { x0: 0, z: 0, width: w, y_min: -128, height: h, mat: vec![SOLID; w * h], column: vec![1; w * h], band: vec![NO_CELL; w * h] };
        for y in -128..-125 {
            let i = s.idx(2, y);
            s.band[i] = 40;
        }
        let i = s.idx(2, -126);
        s.mat[i] = AIR;
        let i = s.idx(4, -125);
        s.mat[i] = AIR;
        s
    }

    #[test]
    fn solid_takes_the_band_colour_and_air_is_the_background() {
        let s = tiny();
        let mut pal: BandColors = [None; 256];
        pal[40] = Some([200, 10, 10]);
        let img = paint(&s, &pal, true, true);
        let px = |xi: usize, y: i32| img.pixels[(s.height - 1 - (y - s.y_min) as usize) * s.width + xi];
        // a plains block (map colour of biome 1)
        let plains = crate::map::biome_color(1);
        assert_eq!(px(0, -128), Color32::from_rgb(plains[0], plains[1], plains[2]));
        // the band cell group is outlined (it borders column biomes); its solid inside-ish block is darker than the band colour at the edge
        assert_ne!(px(2, -128), Color32::from_rgb(200, 10, 10));
        // air outside a band = background, air in a band = tinted
        assert_eq!(px(4, -125), Color32::from_rgb(24, 28, 38));
        assert_ne!(px(2, -126), Color32::from_rgb(24, 28, 38));
        // without "bands in the air" it is the background too
        let off = paint(&s, &pal, false, true);
        assert_eq!(off.pixels[(s.height - 1 - 2) * s.width + 2], Color32::from_rgb(24, 28, 38));
    }

    #[test]
    fn the_legend_counts_column_and_band_blocks() {
        let s = tiny();
        let p = present_of(&s);
        assert_eq!(p.iter().map(|p| p.blocks).sum::<usize>(), 20);
        let band = p.iter().find(|p| p.band).unwrap();
        assert_eq!((band.id, band.blocks), (40, 3));
        assert_eq!(p[0].id, 1, "most blocks first");
    }

    #[test]
    fn the_tab_follows_the_document_and_makes_a_picture() {
        let ctx = egui::Context::default();
        let mut gen = GenConfig::default();
        gen.band_biomes = vec![mc_worldgen_config::BandBiome::deep_caverns()];
        gen.bands = vec![mc_worldgen_config::BandRule::deep_caverns()];
        let mut v = SideView::new();
        v.n = 4;
        fn input<'a>(g: &'a GenConfig, hash: &'a str) -> Input<'a> {
            Input { gen: g, hash, valid: true, seed: 11, pick: Some((0, 5)), map_centre: (0, 0) }
        }
        let t0 = std::time::Instant::now();
        while v.slice.is_none() {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                v.show(ui, &input(&gen, "h1"));
            });
            out.textures_delta.clear();
            assert!(t0.elapsed().as_secs() < 300);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let s = v.slice.clone().unwrap();
        assert_eq!((s.x0, s.z), (-32, 5));
        assert!(v.present.iter().any(|p| p.band && p.id == 40));
        // an invalid document keeps the last picture and starts nothing
        let no = Input { valid: false, ..input(&gen, "h2") };
        let before = v.slice_no;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| v.show(ui, &no));
        out.textures_delta.clear();
        assert_eq!(v.slice_no, before);
    }
}
