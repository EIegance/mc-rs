//! The preview pane's 2D seed map (WG-B2): seed and centre inputs, the map with pan / zoom / hover, the legend with the
//! share of every biome in view, and the rarity simulator. The engine (`map.rs`) does the work on a worker pool; this file
//! only feeds it the document's seed and config, paints its picture and shows its numbers.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use egui::{self, Color32, RichText};
use mc_worldgen_config::GenConfig;

use crate::map::{self, Change, ChunkRect, MapEngine, Rarity, Spec, View};

/// What the app hands the map every frame.
pub struct MapInput<'a> {
    pub gen: &'a GenConfig,
    /// The document's content hash: a cheap "did anything change" token.
    pub hash: &'a str,
    /// False while the config has problems (the map keeps its last picture rather than run an invalid config).
    pub valid: bool,
    /// The opened world's seed (the seed field takes it when a different world is opened).
    pub world_seed: Option<i64>,
}

const MAX_VISIBLE_CHUNKS: f64 = 192.0;
const CACHE_LIMIT: usize = 60_000;
const DEBOUNCE: f64 = 0.07;
const RARITY_SIDES: [i32; 4] = [2_000, 5_000, 10_000, 20_000];

struct RarityRun {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    total: usize,
    result: Arc<Mutex<Option<Option<Rarity>>>>,
    started: Instant,
    /// The layers generation it ran for.
    layers_gen: u64,
}

impl Drop for RarityRun {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct MapView {
    engine: MapEngine,
    seed_text: String,
    seed: i64,
    view: View,
    view_ready: bool,
    wide: bool,
    /// What was last handed to the engine (hash + seed) and what waits for the debounce.
    applied: String,
    pending: Option<(String, f64)>,
    last_valid_note: bool,
    world_seed_seen: Option<i64>,
    /// Bumped on every `Change::All`: a rarity run is about one value of it.
    layers_gen: u64,
    tex: Option<egui::TextureHandle>,
    tex_key: (u64, [u64; 3], usize, usize),
    /// The size (px) of the picture last drawn: the export of a pack (WG-F5) renders the same view for its preview.
    last_wh: (usize, usize),
    last_build: Instant,
    legend: Vec<(u8, f64)>,
    legend_key: (u64, ChunkRect),
    /// The chunks of the view that have their colours / their heights, for the status line (counted again only when the cache or the view changed).
    loaded_key: ((u64, ChunkRect), (usize, usize)),
    rarity_side: usize,
    rarity: Option<RarityRun>,
    rarity_done: Option<(u64, Rarity, f64)>,
    /// MC_STUDIO_RARITY=<size index>: run the simulator once at start and scroll to its table (for the screenshot).
    auto_rarity: Option<usize>,
    auto_scroll: bool,
    /// The block clicked on the map (the 3D tab looks at it).
    picked: Option<(i32, i32)>,
    /// Side of the 3D area in chunks, drawn as a square around the picked block (0 = none).
    pub area_chunks: i32,
    /// What the last edit remade, and the most chunks outstanding since the engine was idle (the progress line's total).
    last_change: Change,
    prog_peak: usize,
    /// The interior distance overlay and scan (WG-INTERIOR).
    interior: crate::interior_ui::Overlay,
    /// Where the limited deep carvers appear (deep-carver rarity).
    carvers: crate::rarity_ui::Overlay,
    /// ST-ONBOARD: the outlines of the regions, the markers of the tools, and a click that a tool (not the 3D pick) takes.
    outlines: crate::map_overlay::RegionOutlines,
    /// A tool other than Look is active: a click is the tool's (set by the app every frame).
    pub tool_active: bool,
    tool_click: Option<(i32, i32)>,
    pub marks: Vec<crate::tools::Mark>,
}

impl MapView {
    pub fn new() -> Self {
        Self {
            engine: MapEngine::new(MapEngine::default_threads()),
            seed_text: "12345".into(),
            seed: 12345,
            view: View { centre_x: 0.0, centre_z: 0.0, blocks_per_px: 2.0 },
            view_ready: false,
            wide: false,
            applied: String::new(),
            pending: None,
            last_valid_note: false,
            world_seed_seen: None,
            layers_gen: 0,
            tex: None,
            tex_key: (u64::MAX, [0; 3], 0, 0),
            last_wh: (0, 0),
            last_build: Instant::now(),
            legend: Vec::new(),
            legend_key: (u64::MAX, ChunkRect { x0: 0, z0: 0, x1: -1, z1: -1 }),
            loaded_key: ((u64::MAX, ChunkRect { x0: 0, z0: 0, x1: -1, z1: -1 }), (0, 0)),
            rarity_side: 2,
            rarity: None,
            rarity_done: None,
            auto_rarity: None,
            auto_scroll: false,
            picked: None,
            area_chunks: 0,
            last_change: Change::All,
            prog_peak: 0,
            interior: crate::interior_ui::Overlay::new(),
            carvers: crate::rarity_ui::Overlay::new(),
            outlines: crate::map_overlay::RegionOutlines::default(),
            tool_active: false,
            tool_click: None,
            marks: Vec::new(),
        }
    }

    /// The block a tool was clicked at since the last call.
    pub fn take_tool_click(&mut self) -> Option<(i32, i32)> {
        self.tool_click.take()
    }

    /// The map as it is on screen, as RGBA8 (width, height, pixels); `None` before the first picture. The preview of an exported pack (WG-F5).
    pub fn snapshot_rgba(&self) -> Option<(usize, usize, Vec<u8>)> {
        let (w, h) = self.last_wh;
        (w > 0 && h > 0 && self.tex.is_some()).then(|| (w, h, map::render(&self.engine, &self.view, w, h)))
    }

    /// What is being remade, for the "regenerating" line: (text, done, total). `None` when the map is up to date.
    pub fn progress(&mut self) -> Option<(String, usize, usize)> {
        let pending = self.engine.pending();
        if pending == 0 {
            self.prog_peak = 0;
            return None;
        }
        self.prog_peak = self.prog_peak.max(pending);
        let what = match self.last_change {
            Change::Heights => "the heights",
            _ => "the biomes and heights",
        };
        Some((format!("Remaking {what} of the map"), self.prog_peak - pending, self.prog_peak))
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    pub fn picked(&self) -> Option<(i32, i32)> {
        self.picked
    }

    /// The block under the middle of the map.
    pub fn centre_block(&self) -> (i32, i32) {
        (self.view.centre_x.round() as i32, self.view.centre_z.round() as i32)
    }

    pub fn wide(&self) -> bool {
        self.wide
    }

    /// For the screenshot hook: MC_STUDIO_SEED=<text>, MC_STUDIO_MAP="x,z,blocks_per_px", MC_STUDIO_WIDE=1, MC_STUDIO_PICK="x,z".
    pub fn start_from_env(&mut self) {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(t) = var("MC_STUDIO_SEED") {
            if let Some(s) = map::parse_seed(&t) {
                self.seed_text = t;
                self.seed = s;
            }
        }
        if let Some(v) = var("MC_STUDIO_MAP") {
            let p: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if p.len() == 3 {
                self.view = View { centre_x: p[0], centre_z: p[1], blocks_per_px: p[2] };
                self.view_ready = true;
            }
        }
        if let Some(v) = var("MC_STUDIO_PICK") {
            let p: Vec<i32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if p.len() == 2 {
                self.picked = Some((p[0], p[1]));
            }
        }
        self.wide = var("MC_STUDIO_WIDE").is_some();
        self.auto_rarity = var("MC_STUDIO_RARITY").and_then(|v| v.parse().ok());
    }

    /// Keeps the map's seed and engine following the document while another tab is showing.
    pub fn follow(&mut self, input: &MapInput, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.feed(input, now, ctx);
        self.interior.tick(ctx, (self.view.centre_x, self.view.centre_z));
    }

    fn feed(&mut self, input: &MapInput, now: f64, ctx: &egui::Context) {
        if let Some(ws) = input.world_seed {
            if self.world_seed_seen != Some(ws) {
                self.world_seed_seen = Some(ws);
                self.seed = ws;
                self.seed_text = ws.to_string();
            }
        } else {
            self.world_seed_seen = None;
        }
        self.last_valid_note = !input.valid;
        if input.valid {
            self.outlines.set_inputs(input.gen, input.hash);
        }
        if !input.valid && self.engine.has_spec() {
            return;
        }
        let token = format!("{}|{}", input.hash, self.seed);
        if token == self.applied {
            self.pending = None;
            return;
        }
        let first = !self.engine.has_spec();
        match &self.pending {
            Some((t, _)) if *t == token => {}
            _ => self.pending = Some((token.clone(), now)),
        }
        let since = self.pending.as_ref().map(|p| p.1).unwrap_or(now);
        if first || now - since >= DEBOUNCE {
            let change = self.engine.set_inputs(self.seed, input.gen);
            if change == Change::All {
                self.layers_gen += 1;
            }
            if change != Change::None {
                self.last_change = change;
                self.prog_peak = 0;
            }
            self.interior.set_inputs(input.gen, &token, self.seed);
            self.applied = token;
            self.pending = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
    }

    fn max_bpp(w: usize, h: usize) -> f64 {
        MAX_VISIBLE_CHUNKS * 16.0 / w.max(h).max(1) as f64
    }

    pub fn show(&mut self, ui: &mut egui::Ui, input: &MapInput) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.feed(input, now, &ctx);
        self.carvers.set_inputs(input.gen, self.seed);
        let p = crate::theme::palette(ui.visuals().dark_mode);

        // seed and centre
        ui.horizontal(|ui| {
            ui.label("Seed");
            let r = ui.add(egui::TextEdit::singleline(&mut self.seed_text).desired_width(120.0).hint_text("number or text"));
            if r.changed() {
                if let Some(s) = map::parse_seed(&self.seed_text) {
                    self.seed = s;
                }
            }
            r.on_hover_text("A number is the seed itself; any other text is turned into a number the way the game does.");
            if ui.button("Random seed").on_hover_text("A new random seed").clicked() {
                self.seed = map::random_seed();
                self.seed_text = self.seed.to_string();
            }
        });
        if self.seed_text == "0" {
            ui.weak("0 is a random seed in the game: this map keeps the last seed.");
        } else if self.seed_text.parse::<i64>().is_err() && !self.seed_text.is_empty() {
            ui.weak(format!("text seed = {}", self.seed));
        }
        ui.horizontal(|ui| {
            ui.label("X");
            let mut x = self.view.centre_x.round() as i32;
            if ui.add(egui::DragValue::new(&mut x).speed((self.view.blocks_per_px * 2.0).max(1.0))).changed() {
                self.view.centre_x = x as f64;
            }
            ui.label("Z");
            let mut z = self.view.centre_z.round() as i32;
            if ui.add(egui::DragValue::new(&mut z).speed((self.view.blocks_per_px * 2.0).max(1.0))).changed() {
                self.view.centre_z = z as f64;
            }
            if ui.small_button("Origin").on_hover_text("Centre the map on 0, 0").clicked() {
                self.view.centre_x = 0.0;
                self.view.centre_z = 0.0;
            }
            ui.checkbox(&mut self.wide, "Wide").on_hover_text("Give the map more room");
            if self.outlines.available() {
                ui.checkbox(&mut self.outlines.on, "Regions").on_hover_text("Outline every region (the rare multi-biome places) on the map, with its name. The Place tool (P) drops one anywhere.");
            }
            if self.carvers.available() {
                ui.checkbox(&mut self.carvers.on, "Deep carvers").on_hover_text("Paint, in one colour per carver, where each deep carver that is limited to regions (rarity or group) appears.");
            }
            if self.interior.available() {
                ui.checkbox(&mut self.interior.on, "Interior").on_hover_text("Paint the interior distance (blocks to the nearest other biome) over the map: dark blue at an edge, yellow at the cap. The interior rise of a biome reads it.");
            }
        });

        if self.carvers.on && self.carvers.available() {
            self.carvers.legend(ui);
        }
        // the map (with the legend beside it when wide, under it otherwise)
        let avail = ui.available_width();
        let (w, legend_w) = if self.wide { let mw = (avail * 0.66).floor(); (mw as usize, avail - mw - 12.0) } else { (avail.floor() as usize, avail) };
        let w = w.max(120);
        let h = ((w as f32 * if self.wide { 0.78 } else { 0.8 }).min(560.0)).floor() as usize;
        if !self.view_ready {
            self.view.blocks_per_px = (1024.0 / w as f64).max(0.25);
            self.view_ready = true;
        }
        let vrect = if self.wide {
            let mut r = None;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| r = Some(self.map_widget(ui, &ctx, w, h)));
                ui.vertical(|ui| {
                    ui.set_width(legend_w);
                    self.legend_ui(ui, p, r.unwrap(), 1);
                });
            });
            r.unwrap()
        } else {
            let v = self.map_widget(ui, &ctx, w, h);
            self.legend_ui(ui, p, v, if w > 380 { 2 } else { 1 });
            v
        };
        let _ = vrect;

        self.rarity_ui(ui, input, p);
    }

    /// The zoom row, the picture with pan / zoom / hover and the status line. Returns the chunks in view.
    fn map_widget(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, w: usize, h: usize) -> ChunkRect {
        ui.horizontal(|ui| {
            let mut zoom = None;
            if ui.small_button("+").on_hover_text("Zoom in (or scroll over the map)").clicked() {
                zoom = Some(0.5);
            }
            if ui.small_button("-").on_hover_text("Zoom out").clicked() {
                zoom = Some(2.0);
            }
            if ui.small_button("64 chunks").on_hover_text("Fit 64 x 64 chunks (1024 blocks) in the width").clicked() {
                self.view.blocks_per_px = 1024.0 / w as f64;
            }
            if ui.small_button("128 chunks").clicked() {
                self.view.blocks_per_px = 2048.0 / w as f64;
            }
            if let Some(f) = zoom {
                self.view.blocks_per_px *= f;
            }
            ui.weak(format!("{:.1} blocks per pixel", self.view.blocks_per_px));
        });
        self.view.blocks_per_px = self.view.blocks_per_px.clamp(0.25, Self::max_bpp(w, h));

        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w as f32, h as f32), egui::Sense::click_and_drag());
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let (bx, bz) = self.view.block_at((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64, w, h);
                if self.tool_active {
                    self.tool_click = Some((bx, bz));
                } else {
                    self.picked = Some((bx, bz));
                }
            }
        }
        if self.tool_active && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            self.view.centre_x -= d.x as f64 * self.view.blocks_per_px;
            self.view.centre_z -= d.y as f64 * self.view.blocks_per_px;
        }
        if resp.hovered() {
            let scroll = crate::wheel::take(ctx);
            if scroll != 0.0 {
                if let Some(pos) = resp.hover_pos() {
                    let (px, py) = ((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64);
                    let before = self.view.block_at(px, py, w, h);
                    let f = (-scroll as f64 * 0.0025).exp();
                    self.view.blocks_per_px = (self.view.blocks_per_px * f).clamp(0.25, Self::max_bpp(w, h));
                    // keep the block under the cursor where it was
                    let after = self.view.block_at(px, py, w, h);
                    self.view.centre_x += (before.0 - after.0) as f64;
                    self.view.centre_z += (before.1 - after.1) as f64;
                }
            }
        }

        let vrect = self.view.chunk_rect(w, h);
        self.engine.want(vrect);
        self.engine.evict(vrect, CACHE_LIMIT);
        let got = self.engine.poll();
        let busy = self.engine.pending() > 0;

        // the picture, rebuilt when the data or the view changed (at most every 60 ms while results stream in)
        let vk = [self.view.centre_x.to_bits(), self.view.centre_z.to_bits(), self.view.blocks_per_px.to_bits()];
        let key = (self.engine.revision, vk, w, h);
        if key != self.tex_key && (!busy || self.last_build.elapsed().as_millis() >= 60 || self.tex.is_none() || got == 0) {
            let rgba = map::render(&self.engine, &self.view, w, h);
            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture("seed-map", img, egui::TextureOptions::NEAREST)),
            }
            self.tex_key = key;
            self.last_wh = (w, h);
            self.last_build = Instant::now();
        }
        if busy || key != self.tex_key {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(18, 20, 24));
        if let Some(t) = &self.tex {
            painter.image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, Color32::from_gray(80)), egui::StrokeKind::Inside);
        // the world origin
        let to_screen = |bx: f64, bz: f64| {
            egui::pos2(rect.min.x + ((bx - self.view.centre_x) / self.view.blocks_per_px + w as f64 / 2.0) as f32, rect.min.y + ((bz - self.view.centre_z) / self.view.blocks_per_px + h as f64 / 2.0) as f32)
        };
        if let Some((px, pz)) = self.picked {
            if self.area_chunks > 0 {
                let half = self.area_chunks as f64 * 8.0;
                let (cx, cz) = ((px.div_euclid(16) * 16 + 8) as f64, (pz.div_euclid(16) * 16 + 8) as f64);
                let r = egui::Rect::from_min_max(to_screen(cx - half, cz - half), to_screen(cx + half, cz + half));
                painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5, Color32::from_rgb(255, 220, 90)), egui::StrokeKind::Middle);
            }
            let p = to_screen(px as f64 + 0.5, pz as f64 + 0.5);
            if rect.contains(p) {
                let s = egui::Stroke::new(2.0, Color32::from_rgb(255, 220, 90));
                painter.circle_stroke(p, 6.0, s);
                painter.line_segment([p - egui::vec2(10.0, 0.0), p + egui::vec2(10.0, 0.0)], s);
                painter.line_segment([p - egui::vec2(0.0, 10.0), p + egui::vec2(0.0, 10.0)], s);
            }
        }
        let (vx, vz, bpp) = (self.view.centre_x, self.view.centre_z, self.view.blocks_per_px);
        self.interior.tick(ctx, (vx, vz));
        self.interior.paint(ctx, &painter, &|bx, bz| egui::pos2(rect.min.x + ((bx - vx) / bpp + w as f64 / 2.0) as f32, rect.min.y + ((bz - vz) / bpp + h as f64 / 2.0) as f32));
        self.carvers.paint(ctx, &painter, rect, (vx, vz, bpp), (w, h));
        self.outlines.paint(ctx, &painter, rect, (vx, vz, bpp), (w, h), self.seed);
        crate::map_overlay::paint_marks(&painter, rect, &|bx, bz| egui::pos2(rect.min.x + ((bx - vx) / bpp + w as f64 / 2.0) as f32, rect.min.y + ((bz - vz) / bpp + h as f64 / 2.0) as f32), &self.marks);
        // (WG-T3) where a scatter list places its stamps ("Show on the map")
        if !crate::stamps_ui::markers().is_empty() {
            let (a, b) = (self.view.block_at(0.0, 0.0, w, h), self.view.block_at(w as f64, h as f64, w, h));
            for (cx, cz, r, mi) in crate::stamps_ui::marker_circles(self.seed, [a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64]) {
                let c = to_screen(cx, cz);
                if !rect.expand(40.0).contains(c) {
                    continue;
                }
                let col = crate::stamps_ui::marker_color(mi);
                painter.circle_stroke(c, ((r / bpp) as f32).clamp(2.0, 400.0), egui::Stroke::new(1.5, col));
                painter.circle_filled(c, 2.5, col);
            }
        }
        let o = to_screen(0.0, 0.0);
        if rect.contains(o) {
            let s = egui::Stroke::new(1.5, Color32::WHITE);
            painter.line_segment([o - egui::vec2(5.0, 0.0), o + egui::vec2(5.0, 0.0)], s);
            painter.line_segment([o - egui::vec2(0.0, 5.0), o + egui::vec2(0.0, 5.0)], s);
        }
        if self.last_valid_note {
            painter.text(rect.min + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, "Config has problems: showing the last valid map", egui::FontId::proportional(12.0), Color32::from_rgb(240, 190, 80));
        }
        if let Some(f) = &self.engine.failure {
            painter.text(rect.min + egui::vec2(8.0, 22.0), egui::Align2::LEFT_TOP, format!("The generator refused this config: {f}"), egui::FontId::proportional(12.0), Color32::from_rgb(240, 100, 90));
        }
        // hover: biome, x/z, height
        if let Some(pos) = resp.hover_pos() {
            let (bx, bz) = self.view.block_at((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64, w, h);
            let text = match self.engine.sample(bx, bz) {
                Some(s) => {
                    let mut t = format!("{}\nx {bx}  z {bz}", s.biome.map(|b| self.engine.name(b)).unwrap_or_else(|| "...".to_string()));
                    match (s.ground, s.surface) {
                        (Some(g), Some(sf)) if sf > g => t += &format!("\nterrain y {g}, water to y {sf}"),
                        (Some(g), _) => t += &format!("\nheight y {g}"),
                        _ => t += "\nheight ...",
                    }
                    t
                }
                None => format!("not made yet\nx {bx}  z {bz}"),
            };
            resp.on_hover_text_at_pointer(text);
        }

        // status
        if self.loaded_key.0 != (self.engine.revision, vrect) {
            self.loaded_key = ((self.engine.revision, vrect), self.engine.loaded(vrect));
        }
        let (lb, lh) = self.loaded_key.1;
        let n = vrect.count();
        let t = self.engine.timing;
        let mut status = format!("{lb}/{n} chunks coloured, {lh}/{n} shaded");
        if let (Some(b), Some(f)) = (t.biomes_done, t.heights_done) {
            status += &format!("   colours {} ms, full {} ms", b.as_millis(), f.as_millis());
        } else if let Some(b) = t.biomes_done {
            status += &format!("   colours {} ms", b.as_millis());
        }
        ui.weak(status);
        if self.interior.on {
            if let Some(c) = self.interior.caption() {
                ui.weak(c);
            }
        }

        vrect
    }

    /// The legend: every biome in view with its share of the visible chunks.
    fn legend_ui(&mut self, ui: &mut egui::Ui, p: crate::theme::Palette, vrect: ChunkRect, cols: usize) {
        // legend with the share of the visible chunks
        if self.legend_key != (self.engine.revision, vrect) {
            let (counts, total) = self.engine.biome_counts(vrect);
            self.legend = counts.iter().enumerate().filter(|(_, c)| **c > 0).map(|(i, c)| (i as u8, *c as f64 / total.max(1) as f64)).collect();
            self.legend.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            self.legend_key = (self.engine.revision, vrect);
        }
        crate::theme::section(ui, p, "Legend");
        if self.legend.is_empty() {
            ui.weak("Nothing made yet.");
        }
        egui::Grid::new("map-legend").num_columns(cols * 3).spacing([8.0, 2.0]).show(ui, |ui| {
            for (n, (id, share)) in self.legend.iter().enumerate() {
                let c = self.engine.color(*id);
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                ui.label(self.engine.name(*id));
                ui.label(RichText::new(format!("{:.1} %", share * 100.0)).monospace());
                if (n + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });

    }

    fn rarity_ui(&mut self, ui: &mut egui::Ui, input: &MapInput, p: crate::theme::Palette) {
        crate::theme::section(ui, p, "Rarity simulator");
        ui.weak("Samples the biome layers over a big square around the map centre and counts regions (4-block cells).");
        if let Some(i) = self.auto_rarity.take() {
            self.rarity_side = i.min(RARITY_SIDES.len() - 1);
            self.start_rarity(input.gen);
            self.auto_scroll = true;
        }
        let running = self.rarity.is_some();
        ui.horizontal(|ui| {
            ui.label("Area");
            egui::ComboBox::from_id_salt("rarity-side").selected_text(format!("{0} x {0} blocks", RARITY_SIDES[self.rarity_side])).show_ui(ui, |ui| {
                for (i, s) in RARITY_SIDES.iter().enumerate() {
                    ui.selectable_value(&mut self.rarity_side, i, format!("{s} x {s} blocks"));
                }
            });
            if running {
                if ui.button("Cancel").clicked() {
                    self.rarity = None;
                }
            } else if ui.add_enabled(input.valid, egui::Button::new("Run")).on_hover_text("Frequency, mean region size and distance between regions of every biome").on_disabled_hover_text("Fix the config's problems first (the problems badge at the top shows the first one)").clicked() {
                self.start_rarity(input.gen);
            }
        });
        // collect a finished run
        if let Some(run) = &self.rarity {
            let done = run.result.lock().unwrap().take();
            match done {
                Some(Some(r)) => {
                    let secs = run.started.elapsed().as_secs_f64();
                    self.rarity_done = Some((run.layers_gen, r, secs));
                    self.rarity = None;
                }
                Some(None) => self.rarity = None,
                None => {
                    let frac = run.progress.load(Ordering::Relaxed) as f32 / run.total.max(1) as f32;
                    ui.add(egui::ProgressBar::new(frac.min(1.0)).desired_width(220.0));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
        if let Some((gen, r, secs)) = &self.rarity_done {
            if *gen != self.layers_gen {
                ui.colored_label(ui.visuals().warn_fg_color, "Out of date: the seed or the biome settings changed. Run again.");
            }
            ui.weak(format!("{0} x {0} blocks in {1:.1} s", r.side_blocks, secs));
            egui::Grid::new("rarity-table").num_columns(5).spacing([10.0, 3.0]).striped(true).show(ui, |ui| {
                for h in ["Biome", "Share", "Regions", "Mean region", "Spacing"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for row in &r.rows {
                    let c = self.engine.color(row.biome);
                    ui.horizontal(|ui| {
                        let (rc, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(rc, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                        ui.label(self.engine.name(row.biome));
                    });
                    ui.label(format!("{:.2} %", row.share * 100.0));
                    ui.label(row.regions.to_string());
                    ui.label(format!("{:.0} chunks", row.mean_region_area / 256.0)).on_hover_text(format!("{:.0} blocks across on average", row.mean_region_area.sqrt()));
                    ui.label(format!("{:.0} blocks", row.spacing)).on_hover_text("sqrt(area / regions): the typical distance from one region of this biome to the next");
                    ui.end_row();
                }
            });
        }
        if self.auto_scroll && self.rarity_done.is_some() {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    }

    fn start_rarity(&mut self, gen: &GenConfig) {
        let side = RARITY_SIDES[self.rarity_side];
        let spec = Spec { id: 0, seed: self.seed, gen: Arc::new(gen.clone()) };
        let (cx, cz) = (self.view.centre_x.round() as i32, self.view.centre_z.round() as i32);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicUsize::new(0));
        let result = Arc::new(Mutex::new(None));
        let threads = MapEngine::default_threads();
        let (c2, p2, r2) = (cancel.clone(), progress.clone(), result.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| map::simulate_rarity(&spec, cx, cz, side, threads, &c2, &p2))).unwrap_or(None);
            *r2.lock().unwrap() = Some(r);
        });
        self.rarity = Some(RarityRun { cancel, progress, total: (side as usize / 4).div_ceil(64), result, started: Instant::now(), layers_gen: self.layers_gen });
    }

    /// Screenshot hook: whether the map has everything for the view (the shot waits for it).
    pub fn settled(&self) -> bool {
        self.engine.has_spec() && self.engine.pending() == 0 && self.engine.chunk_count() > 0 && self.auto_rarity.is_none() && (!self.auto_scroll || self.rarity_done.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(gen: &'a GenConfig, hash: &'a str, valid: bool, world_seed: Option<i64>) -> MapInput<'a> {
        MapInput { gen, hash, valid, world_seed }
    }

    /// The progress line counts the chunks outstanding and names what the last edit remade: both stages for a biome edit,
    /// the heights only for a terrain edit; idle once the engine has answered everything.
    #[test]
    fn the_progress_line_follows_the_engine() {
        let ctx = egui::Context::default();
        let rect = ChunkRect { x0: 0, z0: 0, x1: 5, z1: 5 };
        let drain = |m: &mut MapView| {
            let t = Instant::now();
            while m.engine.pending() > 0 {
                assert!(t.elapsed().as_secs() < 60, "the map did not finish");
                m.engine.poll();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let mut m = MapView::new();
        assert!(m.progress().is_none());
        let base = GenConfig::default();
        m.feed(&input(&base, "h1", true, None), 0.0, &ctx);
        m.engine.want(rect);
        let (text, done, total) = m.progress().expect("busy");
        assert!(text.contains("biomes and heights"), "{text}");
        assert!(total >= 36 && done < total);
        drain(&mut m);
        assert!(m.progress().is_none(), "idle once everything is answered");
        let mut t2 = base.clone();
        t2.terrain.sea_level = 70;
        m.feed(&input(&t2, "h2", true, None), 1.0, &ctx);
        m.feed(&input(&t2, "h2", true, None), 1.0 + DEBOUNCE + 0.01, &ctx);
        m.engine.want(rect);
        let (text, _, total) = m.progress().expect("busy again");
        assert!(text.contains("the heights") && !text.contains("biomes"), "{text}");
        assert_eq!(total, 36, "only the heights of the 36 chunks");
        drain(&mut m);
    }

    /// The first config goes in at once; a later change waits out the debounce; an invalid document never reaches the
    /// engine; an opened world's seed replaces the seed field once.
    #[test]
    fn the_map_follows_the_document_with_a_debounce() {
        let ctx = egui::Context::default();
        let mut m = MapView::new();
        let base = GenConfig::default();
        m.feed(&input(&base, "h1", true, None), 0.0, &ctx);
        assert_eq!(m.layers_gen, 1, "the first config is applied at once");
        // an edit of the biome layers: pending until the debounce has passed
        let mut zoomed = base.clone();
        zoomed.layers.zoom_count = 6;
        m.feed(&input(&zoomed, "h2", true, None), 1.0, &ctx);
        assert_eq!(m.layers_gen, 1);
        m.feed(&input(&zoomed, "h2", true, None), 1.0 + DEBOUNCE + 0.01, &ctx);
        assert_eq!(m.layers_gen, 2);
        // an edit of something the map does not show changes no epoch
        let mut ores = zoomed.clone();
        ores.ores[0].count += 1.0;
        m.feed(&input(&ores, "h3", true, None), 2.0, &ctx);
        m.feed(&input(&ores, "h3", true, None), 2.2, &ctx);
        assert_eq!(m.layers_gen, 2);
        // a config with problems is not run
        let mut bad = zoomed.clone();
        bad.layers.zoom_count = 99;
        m.feed(&input(&bad, "h4", false, None), 3.0, &ctx);
        m.feed(&input(&bad, "h4", false, None), 3.5, &ctx);
        assert_eq!(m.layers_gen, 2);
        assert!(m.last_valid_note);
        // opening a world takes its seed once; typing a seed afterwards is kept
        m.feed(&input(&ores, "h3", true, Some(-99)), 4.0, &ctx);
        assert_eq!((m.seed, m.seed_text.as_str()), (-99, "-99"));
        m.seed = 5;
        m.feed(&input(&ores, "h3", true, Some(-99)), 4.1, &ctx);
        assert_eq!(m.seed, 5);
    }
}
