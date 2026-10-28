//! The ore stats tool (WG-G1, `docs/extensions/worldgen/PLAN.md` section 13): over N chunks of the preview's seed, how many blocks of an ore there are at
//! every layer, how many of them touch air ("exposed") and how many sit inside solid rock ("hidden"), and the two numbers the user balances by:
//!
//! * **per 1000 blocks strip-mined**: ore blocks per 1000 solid blocks of the layer (what a tunnel through the rock finds);
//! * **per 1000 cave-wall blocks**: exposed ore blocks per 1000 solid blocks that touch air (what the walls of caves and ravines show).
//!
//! The sample is made by the game's own generators: the populated overworld through the server's load path (`World` + `ChunkSource`) and the deep band
//! by `DeepGenerator`, so it counts what the world will hold. It runs on a worker thread (the panel polls it); a changed document does not disturb a
//! run, the result is marked as made for an older config instead. Solid = neither air nor a liquid; air = block 0 only (a flooded cave exposes nothing,
//! as in `OreExposure::liquids_count` off). In the deep band a neighbour in another chunk is not looked at, as in its generator.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::deep_gen::{DeepGenerator, BOTTOM, ROWS};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::GenConfig;

use crate::schema::block_name;
use crate::ui_pages::Cx;

/// The layers of one y.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// Solid blocks (not air, not liquid).
    pub solid: u64,
    /// Solid blocks with air on any of their 6 sides.
    pub wall: u64,
    /// Per ore block id: (exposed, hidden) blocks.
    pub ores: BTreeMap<i32, (u64, u64)>,
}

/// What a sample counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OreStats {
    pub chunks: usize,
    pub deep: bool,
    pub layers: BTreeMap<i32, Layer>,
}

/// What to sample.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The area is `side x side` chunks around the origin.
    pub side: i32,
    pub surface: bool,
    pub deep: bool,
}

/// Every block id of the ore lists (surface and deep).
pub fn ore_ids(gen: &GenConfig) -> BTreeSet<i32> {
    gen.ores.iter().chain(gen.deep.ores.iter()).map(|o| o.block).collect()
}

const NEIGHBOURS: [(i32, i32, i32); 6] = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)];

fn is_liquid(id: i32) -> bool {
    (8..=11).contains(&id)
}

/// Counts the ores of `gen` in `side x side` chunks of `seed`: the populated overworld up to the highest ore layer and, when the deep band is on, the
/// deep band. `done` counts the chunks finished (surface and deep each); `cancel` stops the run early (the partial counts are returned).
pub fn sample(seed: i64, gen: &GenConfig, opts: Options, cancel: &AtomicBool, done: &AtomicUsize) -> OreStats {
    let ids = ore_ids(gen);
    let mut out = OreStats { chunks: (opts.side * opts.side) as usize, deep: false, layers: BTreeMap::new() };
    let first = -opts.side / 2;
    let inner: Vec<(i32, i32)> = (first..first + opts.side).flat_map(|cx| (first..first + opts.side).map(move |cz| (cx, cz))).collect();
    if opts.surface {
        let top = gen.ores.iter().map(|o| o.height_span().1).max().unwrap_or(0).saturating_add(3).clamp(8, 255);
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(gen.clone()))));
        world.seed_unpinned(seed);
        // (the inner square plus a ring, so every inner chunk is populated and its neighbours exist)
        for cx in first - 1..=first + opts.side {
            for cz in first - 1..=first + opts.side {
                if cancel.load(Ordering::Relaxed) {
                    return out;
                }
                world.load_chunk(cx, cz);
            }
        }
        for &(cx, cz) in &inner {
            if cancel.load(Ordering::Relaxed) {
                return out;
            }
            for lx in 0..16 {
                for lz in 0..16 {
                    let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                    for y in 0..=top {
                        let id = world.get_block(x, y, z);
                        if id == 0 || is_liquid(id) {
                            continue;
                        }
                        let layer = out.layers.entry(y).or_default();
                        layer.solid += 1;
                        let air = NEIGHBOURS.iter().any(|&(dx, dy, dz)| y + dy >= 0 && world.get_block(x + dx, y + dy, z + dz) == 0);
                        layer.wall += u64::from(air);
                        if ids.contains(&id) {
                            let e = layer.ores.entry(id).or_default();
                            if air {
                                e.0 += 1;
                            } else {
                                e.1 += 1;
                            }
                        }
                    }
                }
            }
            done.fetch_add(1, Ordering::Relaxed);
        }
    }
    if opts.deep && gen.deep.enabled {
        out.deep = true;
        let g = DeepGenerator::new(seed, &gen.deep, BOTTOM);
        let at = |x: usize, z: usize, row: usize| (x * 16 + z) * ROWS + row;
        for &(cx, cz) in &inner {
            if cancel.load(Ordering::Relaxed) {
                return out;
            }
            let col = g.column(cx, cz);
            for x in 0..16usize {
                for z in 0..16usize {
                    for row in 0..ROWS {
                        let id = i32::from(col[at(x, z, row)]);
                        if id == 0 || is_liquid(id) {
                            continue;
                        }
                        let layer = out.layers.entry(row as i32 + BOTTOM).or_default();
                        layer.solid += 1;
                        let air = NEIGHBOURS.iter().any(|&(dx, dy, dz)| {
                            let (nx, nz, nr) = (x as i32 + dx, z as i32 + dz, row as i32 + dy);
                            (0..16).contains(&nx) && (0..16).contains(&nz) && (0..ROWS as i32).contains(&nr) && col[at(nx as usize, nz as usize, nr as usize)] == 0
                        });
                        layer.wall += u64::from(air);
                        if ids.contains(&id) {
                            let e = layer.ores.entry(id).or_default();
                            if air {
                                e.0 += 1;
                            } else {
                                e.1 += 1;
                            }
                        }
                    }
                }
            }
            done.fetch_add(1, Ordering::Relaxed);
        }
    }
    out
}

/// The sums over a range of layers for one ore.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub lo: i32,
    pub hi: i32,
    pub solid: u64,
    pub wall: u64,
    pub exposed: u64,
    pub hidden: u64,
}

impl Row {
    /// Ore blocks per 1000 solid blocks: what strip mining through the layers finds.
    pub fn per_1000_mined(&self) -> f64 {
        if self.solid == 0 {
            0.0
        } else {
            1000.0 * (self.exposed + self.hidden) as f64 / self.solid as f64
        }
    }

    /// Exposed ore blocks per 1000 solid blocks that touch air: what the walls of caves show.
    pub fn per_1000_wall(&self) -> f64 {
        if self.wall == 0 {
            0.0
        } else {
            1000.0 * self.exposed as f64 / self.wall as f64
        }
    }
}

/// The sums of ore `block` over the layers `lo ..= hi`.
pub fn range_row(stats: &OreStats, block: i32, lo: i32, hi: i32) -> Row {
    let mut r = Row { lo, hi, ..Row::default() };
    for (_, l) in stats.layers.range(lo..=hi) {
        r.solid += l.solid;
        r.wall += l.wall;
        let (e, h) = l.ores.get(&block).copied().unwrap_or((0, 0));
        r.exposed += e;
        r.hidden += h;
    }
    r
}

/// Rows of `size` layers each (aligned to multiples of `size`), the ones that have solid blocks, lowest first.
pub fn bands(stats: &OreStats, block: i32, size: i32) -> Vec<Row> {
    let mut seen = BTreeSet::new();
    for y in stats.layers.keys() {
        seen.insert(y.div_euclid(size));
    }
    seen.into_iter().map(|b| range_row(stats, block, b * size, b * size + size - 1)).filter(|r| r.solid > 0).collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the panel

struct Run {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicUsize>,
    total: usize,
    rx: mpsc::Receiver<OreStats>,
    hash: String,
    seed: i64,
    started: Instant,
}

struct Result {
    stats: OreStats,
    hash: String,
    seed: i64,
    secs: f64,
}

struct Panel {
    ore: Option<i32>,
    side: i32,
    run: Option<Run>,
    result: Option<Result>,
}

type Shared = Arc<Mutex<Panel>>;

fn shared(ui: &Ui) -> Shared {
    let id = egui::Id::new("ore-stats-panel");
    if let Some(s) = ui.data(|d| d.get_temp::<Shared>(id)) {
        return s;
    }
    let s: Shared = Arc::new(Mutex::new(Panel { ore: None, side: 12, run: None, result: None }));
    ui.data_mut(|d| d.insert_temp(id, s.clone()));
    s
}

/// The ore stats section of the ore pages.
pub fn panel(ui: &mut Ui, cx: &Cx) {
    let _ = cx;
    let Some(p) = crate::profile::published(ui.ctx()) else { return };
    let sh = shared(ui);
    let mut st = sh.lock().unwrap();
    // pick up a finished run
    if let Some(run) = &st.run {
        match run.rx.try_recv() {
            Ok(stats) => {
                let (hash, seed, secs) = (run.hash.clone(), run.seed, run.started.elapsed().as_secs_f64());
                st.result = Some(Result { stats, hash, seed, secs });
                st.run = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => st.run = None,
            Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(150)),
        }
    }
    let ids: Vec<i32> = ore_ids(&p.gen).into_iter().collect();
    if st.ore.is_none_or(|o| !ids.contains(&o)) {
        st.ore = ids.iter().copied().find(|&b| b == 56).or_else(|| ids.first().copied());
    }
    egui::CollapsingHeader::new(RichText::new("Ore stats").strong()).id_salt("ore-stats-sec").default_open(false).show(ui, |ui| {
        ui.weak("Counts one ore over chunks of the preview's seed, made by the real generators: blocks per layer, how many touch air and how many sit inside rock, and the two numbers to balance by. The deep layer is counted when it is on.");
        ui.horizontal(|ui| {
            ui.label("Ore");
            let shown = st.ore.map_or("-".to_string(), |b| block_name(b as i64));
            egui::ComboBox::from_id_salt("ore-stats-ore").width(150.0).selected_text(shown).show_ui(ui, |ui| {
                for &b in &ids {
                    if ui.selectable_label(st.ore == Some(b), block_name(b as i64)).clicked() {
                        st.ore = Some(b);
                    }
                }
            });
            ui.label("Area");
            egui::ComboBox::from_id_salt("ore-stats-side").width(110.0).selected_text(format!("{0} x {0} chunks", st.side)).show_ui(ui, |ui| {
                for s in [8, 12, 16, 24] {
                    if ui.selectable_label(st.side == s, format!("{s} x {s} chunks")).clicked() {
                        st.side = s;
                    }
                }
            });
        });
        let running = st.run.is_some();
        ui.horizontal(|ui| {
            if ui.add_enabled(!running && !p.paused, egui::Button::new("Run")).on_hover_text("Generate the area with the current numbers and count (a few seconds; the page stays usable)").clicked() {
                let (cancel, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
                let (tx, rx) = mpsc::channel();
                let side = st.side;
                let (gen, seed, ctx) = (p.gen.clone(), p.seed, ui.ctx().clone());
                let (c2, d2) = (cancel.clone(), done.clone());
                let total = (side * side) as usize * (1 + usize::from(gen.deep.enabled));
                let spawned = std::thread::Builder::new().name("ore-stats".into()).stack_size(256 << 20).spawn(move || {
                    let r = sample(seed, &gen, Options { side, surface: true, deep: true }, &c2, &d2);
                    let _ = tx.send(r);
                    ctx.request_repaint();
                });
                if spawned.is_ok() {
                    st.run = Some(Run { cancel, done, total, rx, hash: p.hash.clone(), seed: p.seed, started: Instant::now() });
                }
            }
            if let Some(run) = &st.run {
                if ui.button("Cancel").clicked() {
                    run.cancel.store(true, Ordering::Relaxed);
                }
                let n = run.done.load(Ordering::Relaxed).min(run.total);
                ui.add(egui::ProgressBar::new(n as f32 / run.total.max(1) as f32).desired_width(140.0).text(format!("{n} / {} chunks", run.total)));
            }
            if p.paused {
                ui.weak("(the document has problems: fix them first)");
            }
        });
        if let (Some(r), Some(block)) = (&st.result, st.ore) {
            if r.hash != p.hash || r.seed != p.seed {
                ui.colored_label(ui.visuals().warn_fg_color, "The numbers changed (or the seed) since this run: run again.");
            }
            results(ui, r, block);
        }
    });
}

fn results(ui: &mut Ui, r: &Result, block: i32) {
    let name = block_name(block as i64);
    let s = &r.stats;
    ui.weak(format!("{} x {} chunks of seed {}, made in {:.1} s", (s.chunks as f64).sqrt().round(), (s.chunks as f64).sqrt().round(), r.seed, r.secs));
    let mut rows: Vec<(String, Row)> = Vec::new();
    if s.layers.range(0..).next().is_some() {
        rows.push(("Strip-mining layers y 5..16".into(), range_row(s, block, 5, 16)));
        rows.push(("Overworld y 0..255".into(), range_row(s, block, 0, 255)));
    }
    if s.deep {
        rows.push(("Deep y -128..-1".into(), range_row(s, block, -128, -1)));
    }
    egui::Grid::new("ore-stats-summary").num_columns(4).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
        ui.label(RichText::new("Layers").strong());
        ui.label(RichText::new(format!("{name} per 1000 mined")).strong()).on_hover_text("Ore blocks per 1000 solid blocks of the layers: what a tunnel through the rock finds.");
        ui.label(RichText::new("per 1000 cave-wall").strong()).on_hover_text("Exposed ore blocks per 1000 solid blocks that touch air: what the walls of caves and ravines show.");
        ui.label(RichText::new("blocks (exposed / hidden)").strong());
        ui.end_row();
        for (label, row) in &rows {
            ui.label(label);
            ui.label(format!("{:.2}", row.per_1000_mined()));
            ui.label(format!("{:.2}", row.per_1000_wall()));
            ui.label(format!("{} / {}", row.exposed, row.hidden));
            ui.end_row();
        }
    });
    chart(ui, s, block);
    egui::CollapsingHeader::new("Per 16 layers").id_salt("ore-stats-bands").default_open(false).show(ui, |ui| {
        egui::Grid::new("ore-stats-table").num_columns(4).spacing([14.0, 2.0]).striped(true).show(ui, |ui| {
            for b in bands(s, block, 16).iter().rev() {
                ui.label(format!("y {}..{}", b.lo, b.hi));
                ui.label(format!("{:.2}", b.per_1000_mined()));
                ui.label(format!("{:.2}", b.per_1000_wall()));
                ui.label(format!("{} / {}", b.exposed, b.hidden));
                ui.end_row();
            }
        });
    });
}

/// Ore blocks per layer, hidden (blue) with the exposed ones (orange) on top.
fn chart(ui: &mut Ui, s: &OreStats, block: i32) {
    let counts: Vec<(i32, u64, u64)> = s.layers.iter().filter_map(|(y, l)| l.ores.get(&block).map(|&(e, h)| (*y, e, h))).collect();
    let width = ui.available_width().clamp(220.0, 340.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, 120.0), Sense::hover());
    let dark = ui.visuals().dark_mode;
    let (bg, grid, hidden, exposed, text) = if dark {
        (Color32::from_gray(26), Color32::from_gray(58), Color32::from_rgb(90, 140, 210), Color32::from_rgb(235, 150, 60), Color32::from_gray(170))
    } else {
        (Color32::from_gray(246), Color32::from_gray(205), Color32::from_rgb(60, 110, 190), Color32::from_rgb(220, 120, 30), Color32::from_gray(90))
    };
    painter.rect_filled(resp.rect, 3.0, bg);
    painter.rect_stroke(resp.rect, 3.0, Stroke::new(1.0, grid), egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(10.0);
    let (Some(first), Some(last)) = (counts.first(), counts.last()) else {
        painter.text(resp.rect.center(), egui::Align2::CENTER_CENTER, "none of this ore in the sample", font, text);
        return;
    };
    let (y0, y1) = (first.0, last.0 + 1);
    let plot = Rect::from_min_max(resp.rect.min + Vec2::new(34.0, 6.0), resp.rect.max - Vec2::new(6.0, 16.0));
    let max = counts.iter().map(|c| c.1 + c.2).max().unwrap_or(1).max(1);
    let x_of = |y: f64| plot.left() + ((y - y0 as f64) / (y1 - y0).max(1) as f64) as f32 * plot.width();
    for (y, e, h) in &counts {
        let (a, b) = (x_of(*y as f64), x_of(*y as f64 + 1.0).max(x_of(*y as f64) + 1.0));
        let hh = *h as f32 / max as f32 * plot.height();
        let eh = *e as f32 / max as f32 * plot.height();
        painter.rect_filled(Rect::from_min_max(Pos2::new(a, plot.bottom() - hh), Pos2::new(b, plot.bottom())), 0.0, hidden);
        painter.rect_filled(Rect::from_min_max(Pos2::new(a, plot.bottom() - hh - eh), Pos2::new(b, plot.bottom() - hh)), 0.0, exposed);
    }
    painter.line_segment([Pos2::new(plot.left(), plot.bottom()), Pos2::new(plot.right(), plot.bottom())], Stroke::new(1.0, grid));
    painter.text(Pos2::new(plot.left() - 3.0, plot.top()), egui::Align2::RIGHT_TOP, format!("{max}"), font.clone(), text);
    painter.text(Pos2::new(plot.left(), plot.bottom() + 2.0), egui::Align2::LEFT_TOP, format!("y {y0}"), font.clone(), text);
    painter.text(Pos2::new(plot.right(), plot.bottom() + 2.0), egui::Align2::RIGHT_TOP, format!("y {}", y1 - 1), font.clone(), text);
    painter.text(Pos2::new(plot.right(), plot.top()), egui::Align2::RIGHT_TOP, "blocks per layer: hidden (blue), exposed (orange)", font, text);
    if let Some(p) = resp.hover_pos().filter(|p| plot.contains(*p)) {
        let y = ((p.x - plot.left()) / plot.width() * (y1 - y0) as f32).floor() as i32 + y0;
        if let Some((_, e, h)) = counts.iter().find(|c| c.0 == y) {
            resp.on_hover_text(format!("y {y}: {e} exposed, {h} hidden"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{DeepConfig, OreSpec};

    fn run(seed: i64, gen: &GenConfig, side: i32, surface: bool) -> OreStats {
        sample(seed, gen, Options { side, surface, deep: true }, &AtomicBool::new(false), &AtomicUsize::new(0))
    }

    /// The deep band alone is a pure function: the numbers are cheap and deterministic.
    #[test]
    fn deep_exposure_shows_in_the_two_numbers() {
        let mut plain = GenConfig::default();
        plain.deep.ores = vec![OreSpec::plain(56, 7, 4.0, -124, -60, mc_worldgen_config::OreDist::Linear)];
        let mut balanced = plain.clone();
        balanced.deep.ores = DeepConfig::balanced_ores().into_iter().filter(|o| o.block == 56).collect();
        let (a, b) = (run(11, &plain, 10, false), run(11, &balanced, 10, false));
        assert!(a.deep && b.deep && a.chunks == 100);
        let (ra, rb) = (range_row(&a, 56, -128, -1), range_row(&b, 56, -128, -1));
        eprintln!("deep diamonds, plain: {:.3} mined {:.3} wall ({}/{}); balanced: {:.3} mined {:.3} wall ({}/{})", ra.per_1000_mined(), ra.per_1000_wall(), ra.exposed, ra.hidden, rb.per_1000_mined(), rb.per_1000_wall(), rb.exposed, rb.hidden);
        assert!(ra.exposed + ra.hidden > 100 && rb.exposed + rb.hidden > 100);
        // without exposure the rock and the walls hold about the same share; with it the walls hold far more than the rock
        let (ratio_a, ratio_b) = (ra.per_1000_wall() / ra.per_1000_mined(), rb.per_1000_wall() / rb.per_1000_mined());
        assert!((0.5..2.0).contains(&ratio_a), "plain wall / mined {ratio_a}");
        assert!(ratio_b > 3.0 * ratio_a, "balanced wall / mined {ratio_b} vs plain {ratio_a}");
        // strip mining pays less than before, the walls pay more
        assert!(rb.per_1000_mined() < ra.per_1000_mined() * 0.6, "{} vs {}", rb.per_1000_mined(), ra.per_1000_mined());
        assert!(rb.per_1000_wall() > ra.per_1000_wall(), "{} vs {}", rb.per_1000_wall(), ra.per_1000_wall());
        // same numbers again
        assert_eq!(run(11, &balanced, 10, false), b);
    }

    #[test]
    fn the_surface_is_counted_through_the_server_path_and_can_be_cancelled() {
        let mut gen = GenConfig::default();
        gen.deep.enabled = false;
        let s = std::thread::Builder::new().stack_size(256 << 20).spawn(move || run(5, &gen, 4, true)).unwrap().join().unwrap();
        let coal = range_row(&s, 16, 0, 255);
        assert!(coal.exposed + coal.hidden > 50 && coal.solid > 100_000, "{coal:?}");
        let diamonds = range_row(&s, 56, 17, 255);
        assert_eq!(diamonds.exposed + diamonds.hidden, 0, "no diamonds above y 16");
        assert!(s.layers.get(&-1).is_none(), "no deep layers when the deep band is off");
        // a cancelled run returns at once with what it has
        let cancel = AtomicBool::new(true);
        let t = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || sample(5, &GenConfig::default(), Options { side: 24, surface: true, deep: true }, &cancel, &AtomicUsize::new(0)))
            .unwrap()
            .join()
            .unwrap();
        assert!(t.layers.is_empty());
        // bands cover the layers with blocks
        assert!(bands(&s, 16, 16).iter().all(|r| r.hi - r.lo == 15));
    }

    /// The user's goal (PLAN section 13): y 11 of the overworld stays the strip-mining layer; the deep band of a new deep world pays more on cave walls and
    /// less in the rock. The numbers go to the decision file.
    #[test]
    fn the_balanced_deep_diamonds_do_not_pay_for_strip_mining() {
        let mut gen = GenConfig::default();
        gen.deep.ores = DeepConfig::balanced_ores();
        let s = std::thread::Builder::new().stack_size(256 << 20).spawn(move || run(2026, &gen, 12, true)).unwrap().join().unwrap();
        let (surface, deep) = (range_row(&s, 56, 5, 16), range_row(&s, 56, -128, -1));
        eprintln!(
            "diamonds, 12 x 12 chunks: surface y 5..16: {:.3} per 1000 mined, {:.3} per 1000 wall ({} exposed / {} hidden); deep: {:.3} per 1000 mined, {:.3} per 1000 wall ({} / {})",
            surface.per_1000_mined(), surface.per_1000_wall(), surface.exposed, surface.hidden, deep.per_1000_mined(), deep.per_1000_wall(), deep.exposed, deep.hidden
        );
        assert!(surface.exposed + surface.hidden > 50 && deep.exposed + deep.hidden > 100);
        assert!(deep.per_1000_mined() < surface.per_1000_mined(), "strip mining below must pay less than at y 11");
        assert!(deep.per_1000_wall() > surface.per_1000_wall(), "the cave walls below must pay more than at y 11");
    }

    #[test]
    fn rows_divide_by_the_right_totals() {
        let mut s = OreStats::default();
        s.layers.insert(10, Layer { solid: 1000, wall: 100, ores: BTreeMap::from([(56, (3, 7))]) });
        s.layers.insert(11, Layer { solid: 1000, wall: 300, ores: BTreeMap::from([(56, (9, 1))]) });
        let r = range_row(&s, 56, 10, 11);
        assert_eq!((r.exposed, r.hidden, r.solid, r.wall), (12, 8, 2000, 400));
        assert!((r.per_1000_mined() - 10.0).abs() < 1e-9 && (r.per_1000_wall() - 30.0).abs() < 1e-9);
        assert_eq!(range_row(&s, 56, 50, 60).per_1000_mined(), 0.0);
        assert_eq!(bands(&s, 56, 16).len(), 1);
    }
}
