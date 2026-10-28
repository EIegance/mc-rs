//! The height profile of a biome (WG-F3): a 1D cut through the terrain the real generator makes, shown under the shaping terms of a surface
//! biome so a term can be judged as it is edited.
//!
//! The biome is forced over a whole stretch of land (the test-bed hook with a radius nothing leaves), 32 chunks along x and one column wide
//! at z 8, and the highest solid block of every column is the profile: 512 numbers made by `generate_base` (terrain and surface, no caves, no
//! decoration), so it is what the server makes there. A chart shows the biome without any of its terms (grey) and with the term being edited
//! on its own (coloured); the chart on top shows all terms together. One worker thread answers the requests; a request for a key that is
//! still waiting replaces the old one, so dragging a number only ever costs the latest job (the old picture stays until the new one is there).

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::{BiomeShaping, ForceBiome, GenConfig};

/// Chunks along the line, and the column (local z) of the cut.
pub const CHUNKS: i32 = 32;
pub const LINE_Z: usize = 8;
/// A disc nothing leaves.
const EVERYWHERE: i32 = 1 << 24;

/// Which terms of the biome's shaping the profile keeps.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Term {
    /// No term: the biome's base height and variation alone.
    Base,
    /// Every term (not the blend radius, which has no neighbour to blend with here).
    All,
    /// One term on its own: `ridged`, `billow`, `height_curve`, `terraces`, `cliffs`, `overhang` or `peak_height`.
    Only(&'static str),
}

impl Term {
    fn name(&self) -> String {
        match self {
            Term::Base => "base".into(),
            Term::All => "all".into(),
            Term::Only(k) => (*k).into(),
        }
    }
}

/// `shaping` cut down to the terms of `term`.
pub fn keep_terms(shaping: Option<&BiomeShaping>, term: &Term) -> Option<BiomeShaping> {
    let s = shaping?;
    match term {
        Term::Base => None,
        Term::All => Some(BiomeShaping { blend_radius: None, ..s.clone() }),
        Term::Only(k) => {
            let mut o = BiomeShaping::default();
            match *k {
                "ridged" => o.ridged = s.ridged,
                "billow" => o.billow = s.billow,
                "height_curve" => o.height_curve = s.height_curve.clone(),
                "terraces" => o.terraces = s.terraces,
                "cliffs" => o.cliffs = s.cliffs,
                "overhang" => o.overhang = s.overhang,
                "peak_height" => o.peak_height = s.peak_height,
                _ => {}
            }
            Some(o)
        }
    }
}

/// The config the profile of `biome` with `term` is made under: the biome forced everywhere, the other terms cut away.
pub fn profile_config(gen: &GenConfig, biome: i32, term: &Term) -> GenConfig {
    let mut cfg = gen.clone();
    for b in cfg.band_biomes.iter_mut().filter(|b| b.id == biome) {
        b.shaping = keep_terms(b.shaping.as_ref(), term);
    }
    cfg.layers.test_bed = Some(ForceBiome { biome, cx: 0, cz: 0, radius: EVERYWHERE });
    cfg
}

/// The surface height of every column along the line (x from `-CHUNKS * 8` on): the highest block that is not air, liquid or ice.
pub fn compute(gen: &GenConfig, seed: i64, biome: i32, term: &Term) -> Vec<i16> {
    let cfg = Arc::new(profile_config(gen, biome, term));
    let mut g = OverworldGenerator::with_config(seed, cfg.clone());
    g.set_top(crate::gen3d::preview_top(&cfg));
    let h = g.column_height();
    let mut out = Vec::with_capacity(CHUNKS as usize * 16);
    for cx in -CHUNKS / 2..CHUNKS / 2 {
        let raw = crate::gen3d::far_chunk(&mut g, cx, 0);
        for lx in 0..16usize {
            let col = ((lx << 4) | LINE_Z) * h;
            let top = (0..h).rev().find(|&y| !matches!(raw.blocks[col + y], 0 | 8 | 9 | 10 | 11 | 79)).unwrap_or(0);
            out.push(top as i16);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the worker

type Key = (i32, String);

struct Job {
    token: String,
    gen: Arc<GenConfig>,
    seed: i64,
    biome: i32,
    term: Term,
    ctx: egui::Context,
}

#[derive(Clone)]
struct Done {
    token: String,
    heights: Arc<Vec<i16>>,
}

#[derive(Default)]
struct Inner {
    results: HashMap<Key, Done>,
    pending: HashMap<Key, Job>,
    order: Vec<Key>,
    /// The token of the job being made, so the same request is not queued twice.
    running: HashMap<Key, String>,
}

struct Service {
    inner: Mutex<Inner>,
    wake: Condvar,
}

fn service() -> &'static Service {
    static S: OnceLock<&'static Service> = OnceLock::new();
    S.get_or_init(|| {
        let s: &'static Service = Box::leak(Box::new(Service { inner: Mutex::new(Inner::default()), wake: Condvar::new() }));
        let _ = std::thread::Builder::new().name("profile-worker".into()).stack_size(64 << 20).spawn(move || worker(s));
        s
    })
}

fn worker(s: &'static Service) {
    loop {
        let (key, job) = {
            let mut g = s.inner.lock().unwrap();
            loop {
                // (oldest waiting key first)
                if let Some(pos) = g.order.iter().position(|k| g.pending.contains_key(k)) {
                    let key = g.order.remove(pos);
                    let job = g.pending.remove(&key).expect("pending");
                    g.running.insert(key.clone(), job.token.clone());
                    break (key, job);
                }
                g.order.clear();
                g = s.wake.wait(g).unwrap();
            }
        };
        let heights = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compute(&job.gen, job.seed, job.biome, &job.term))).unwrap_or_default();
        {
            let mut g = s.inner.lock().unwrap();
            g.running.remove(&key);
            if !heights.is_empty() {
                g.results.insert(key, Done { token: job.token.clone(), heights: Arc::new(heights) });
            }
        }
        job.ctx.request_repaint();
    }
}

/// What the profile of `(biome, term)` is for this token: the finished numbers (possibly of an older token while the new ones are made),
/// and whether they are up to date. Asks for the numbers when they are not there.
fn request(ctx: &egui::Context, p: &Published, biome: i32, term: &Term) -> (Option<Arc<Vec<i16>>>, bool) {
    let s = service();
    let key: Key = (biome, term.name());
    let token = format!("{}|{}|{biome}|{}", p.hash, p.seed, term.name());
    let mut g = s.inner.lock().unwrap();
    let have = g.results.get(&key).cloned();
    if have.as_ref().is_some_and(|d| d.token == token) {
        return (have.map(|d| d.heights), true);
    }
    let queued = g.pending.get(&key).is_some_and(|j| j.token == token) || g.running.get(&key) == Some(&token);
    if !queued {
        g.pending.insert(key.clone(), Job { token, gen: p.gen.clone(), seed: p.seed, biome, term: term.clone(), ctx: ctx.clone() });
        if !g.order.contains(&key) {
            g.order.push(key);
        }
        s.wake.notify_one();
    }
    (have.map(|d| d.heights), false)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// what the app publishes, and the chart

/// The document the charts are made from: the valid config of the frame, its hash and the preview seed. Published by the app every frame.
#[derive(Clone, Default)]
pub struct Published {
    pub gen: Arc<GenConfig>,
    pub hash: String,
    pub seed: i64,
    /// The document has problems: the charts keep their last picture.
    pub paused: bool,
}

fn data_id() -> egui::Id {
    egui::Id::new("profile-published")
}

/// The document of the frame as the app published it (`None` before the first frame, or in a test without an app).
pub fn published(ctx: &egui::Context) -> Option<Published> {
    ctx.data(|d| d.get_temp::<Published>(data_id()))
}

pub fn publish(ctx: &egui::Context, p: Option<Published>) {
    ctx.data_mut(|d| {
        match p {
            Some(p) => {
                d.insert_temp(data_id(), p);
            }
            None => {
                let _ = d.remove_temp::<Published>(data_id());
            }
        }
    });
}

/// Min and max of the lines drawn together, with room round them and at least a 24-block window.
pub fn y_range(lines: &[&[i16]], sea: i32) -> (i32, i32) {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for l in lines {
        for &v in l.iter() {
            lo = lo.min(v as i32);
            hi = hi.max(v as i32);
        }
    }
    if lo > hi {
        return (sea - 12, sea + 12);
    }
    let pad = ((hi - lo) / 8).max(4);
    let (mut a, mut b) = (lo - pad, hi + pad);
    if b - a < 24 {
        let mid = (a + b) / 2;
        (a, b) = (mid - 12, mid + 12);
    }
    (a, b)
}

/// One chart: the biome `biome` of the document at `sel` with `term` (`Base` and `All` give the whole picture). `None` published = nothing to draw.
pub fn chart(ui: &mut Ui, biome: i64, term: Term) {
    let Some(p) = ui.ctx().data(|d| d.get_temp::<Published>(data_id())) else {
        ui.weak("(no preview here)");
        return;
    };
    let biome = biome as i32;
    let (base, _) = request(ui.ctx(), &p, biome, &Term::Base);
    let (line, fresh) = if term == Term::Base { (None, true) } else { request(ui.ctx(), &p, biome, &term) };
    let base_fresh = request_fresh(&p, biome);
    let sea = p.gen.terrain.sea_level;
    let width = ui.available_width().clamp(200.0, 300.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, 96.0), Sense::hover());
    let dark = ui.visuals().dark_mode;
    let (bg, grid, grey, col, text) = if dark {
        (Color32::from_gray(26), Color32::from_gray(58), Color32::from_gray(110), Color32::from_rgb(120, 200, 140), Color32::from_gray(170))
    } else {
        (Color32::from_gray(246), Color32::from_gray(205), Color32::from_gray(150), Color32::from_rgb(40, 130, 70), Color32::from_gray(90))
    };
    painter.rect_filled(resp.rect, 3.0, bg);
    painter.rect_stroke(resp.rect, 3.0, Stroke::new(1.0, grid), egui::StrokeKind::Inside);
    let plot = Rect::from_min_max(resp.rect.min + Vec2::new(30.0, 6.0), resp.rect.max - Vec2::new(6.0, 14.0));
    let lines: Vec<&[i16]> = [base.as_deref().map(|v| v.as_slice()), line.as_deref().map(|v| v.as_slice())].into_iter().flatten().collect();
    let (lo, hi) = y_range(&lines, sea);
    let to_y = |v: f32| plot.bottom() - (v - lo as f32) / (hi - lo) as f32 * plot.height();
    let font = egui::FontId::proportional(10.0);
    painter.text(Pos2::new(plot.left() - 3.0, plot.top()), egui::Align2::RIGHT_TOP, hi.to_string(), font.clone(), text);
    painter.text(Pos2::new(plot.left() - 3.0, plot.bottom()), egui::Align2::RIGHT_BOTTOM, lo.to_string(), font.clone(), text);
    painter.text(Pos2::new(plot.left(), resp.rect.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, format!("{} blocks along x, seed {}", CHUNKS * 16, p.seed), font.clone(), text);
    if (lo..=hi).contains(&sea) {
        let y = to_y(sea as f32);
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, Color32::from_rgb(70, 120, 210)));
        painter.text(Pos2::new(plot.right() - 2.0, y - 1.0), egui::Align2::RIGHT_BOTTOM, "sea", font.clone(), Color32::from_rgb(70, 120, 210));
    }
    let draw = |v: &[i16], stroke: Stroke| {
        let n = v.len().max(2) - 1;
        let pts: Vec<Pos2> = v.iter().enumerate().map(|(i, &h)| Pos2::new(plot.left() + i as f32 / n as f32 * plot.width(), to_y(h as f32))).collect();
        painter.add(egui::Shape::line(pts, stroke));
    };
    if let Some(b) = &base {
        draw(b, Stroke::new(1.0, grey));
    }
    if let Some(l) = &line {
        draw(l, Stroke::new(1.8, col));
    } else if term == Term::Base {
        if let Some(b) = &base {
            draw(b, Stroke::new(1.8, col));
        }
    }
    let stale = !(fresh && base_fresh);
    if stale || p.paused {
        let msg = if p.paused { "paused: fix the problems" } else if lines.is_empty() { "generating..." } else { "updating..." };
        painter.text(Pos2::new(plot.right() - 2.0, plot.top() + 1.0), egui::Align2::RIGHT_TOP, msg, font, Color32::from_rgb(240, 190, 80));
        if !p.paused {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
    if let (Some(pos), Some(l)) = (resp.hover_pos().filter(|p| plot.contains(*p)), line.as_ref().or(base.as_ref())) {
        let i = (((pos.x - plot.left()) / plot.width()) * (l.len() - 1) as f32).round() as usize;
        let i = i.min(l.len() - 1);
        let mut tip = format!("x {} : y {}", i as i32 - CHUNKS * 8, l[i]);
        if let (Some(b), true) = (&base, line.is_some()) {
            tip += &format!(" (without the term {})", b[i.min(b.len() - 1)]);
        }
        resp.on_hover_text(tip);
    }
}

/// Whether the base profile of `biome` is up to date for the published document (the chart waits for both lines).
fn request_fresh(p: &Published, biome: i32) -> bool {
    let g = service().inner.lock().unwrap();
    let token = format!("{}|{}|{biome}|base", p.hash, p.seed);
    g.results.get(&(biome, "base".to_string())).is_some_and(|d| d.token == token)
}

#[cfg(test)]
pub fn wait_for(p: &Published, biome: i32, term: &Term) -> Arc<Vec<i16>> {
    let ctx = egui::Context::default();
    let t = std::time::Instant::now();
    loop {
        let (v, fresh) = request(&ctx, p, biome, term);
        if let (Some(v), true) = (v, fresh) {
            return v;
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(60), "the profile worker did not answer");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::*;

    fn config(shaping: Option<BiomeShaping>) -> GenConfig {
        let mut c = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.name = "mesa".into();
        b.title = "Mesa".into();
        b.id = 40;
        b.decorator.biome = 40;
        b.kind = BiomeKind::ExtremeHills;
        b.snowy = false;
        b.temperature = 0.4;
        b.top_block = 2;
        b.filler_block = 3;
        b.base_height = Some(0.6);
        b.height_variation = Some(0.5);
        b.shaping = shaping;
        c.band_biomes = vec![b];
        c.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 });
        c
    }

    fn distinct(v: &[i16]) -> usize {
        let mut s: Vec<i16> = v.to_vec();
        s.sort_unstable();
        s.dedup();
        s.len()
    }

    #[test]
    fn terms_are_cut_down_to_the_one_being_shown() {
        let s = BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 30.0, 3)), terraces: Some(Terraces { step: 8.0, smoothness: 0.2 }), blend_radius: Some(40), ..Default::default() };
        assert!(keep_terms(Some(&s), &Term::Base).is_none() && keep_terms(None, &Term::All).is_none());
        let all = keep_terms(Some(&s), &Term::All).unwrap();
        assert!(all.ridged.is_some() && all.terraces.is_some() && all.blend_radius.is_none());
        let only = keep_terms(Some(&s), &Term::Only("terraces")).unwrap();
        assert!(only.terraces.is_some() && only.ridged.is_none() && only.blend_radius.is_none());
        assert!(!keep_terms(Some(&s), &Term::Only("cliffs")).unwrap().has_terms());
        let cfg = profile_config(&config(Some(s.clone())), 40, &Term::Only("ridged"));
        assert_eq!(cfg.layers.test_bed, Some(ForceBiome { biome: 40, cx: 0, cz: 0, radius: 1 << 24 }));
        assert!(cfg.band_biomes[0].shaping.as_ref().unwrap().terraces.is_none());
    }

    /// The profile is the generator's own terrain with the biome forced: terraces flatten it into steps, a ridged term raises crests.
    #[test]
    fn the_profile_shows_what_each_term_does() {
        let shaping = BiomeShaping { terraces: Some(Terraces { step: 12.0, smoothness: 0.0 }), ridged: Some(NoiseTerm::new(160.0, 40.0, 3)), ..Default::default() };
        let gen = config(Some(shaping));
        let base = compute(&gen, 99, 40, &Term::Base);
        assert_eq!(base.len(), 512);
        assert!(base.iter().all(|&h| h > 0 && h < 255));
        assert_eq!(base, compute(&gen, 99, 40, &Term::Base), "deterministic");
        let terraced = compute(&gen, 99, 40, &Term::Only("terraces"));
        assert!(distinct(&terraced) * 2 < distinct(&base), "terraces make steps: {} levels against {}", distinct(&terraced), distinct(&base));
        let ridged = compute(&gen, 99, 40, &Term::Only("ridged"));
        let mean = |v: &[i16]| v.iter().map(|&h| h as f64).sum::<f64>() / v.len() as f64;
        assert!(mean(&ridged) > mean(&base) + 3.0, "a ridged term raises the ground: {} against {}", mean(&ridged), mean(&base));
        assert_ne!(compute(&gen, 99, 40, &Term::All), base);
        // another seed, another ground
        assert_ne!(compute(&gen, 100, 40, &Term::Base), base);
        // it is the generator's terrain: the same line made directly
        let mut cfg = profile_config(&gen, 40, &Term::Base);
        cfg.layers.test_bed = Some(ForceBiome { biome: 40, cx: 0, cz: 0, radius: 1 << 24 });
        let mut g = OverworldGenerator::with_config(99, Arc::new(cfg));
        let raw = g.generate(-16, 0);
        let h = g.column_height();
        let top = (0..h).rev().find(|&y| !matches!(raw.blocks[(8usize) * h + y], 0 | 8 | 9 | 10 | 11 | 79)).unwrap();
        assert_eq!(base[0] as usize, top, "column x -256, z 8 of the full generate (caves do not reach the top)");
    }

    #[test]
    fn the_worker_answers_and_replaces_stale_requests() {
        let gen = Arc::new(config(Some(BiomeShaping { billow: Some(NoiseTerm::new(96.0, 20.0, 2)), ..Default::default() })));
        let p = Published { gen: gen.clone(), hash: "h1".into(), seed: 5, paused: false };
        let a = wait_for(&p, 40, &Term::Only("billow"));
        assert_eq!(a.len(), 512);
        // a new document: the old picture is handed out while the new one is made, then the new one
        let mut gen2 = (*gen).clone();
        gen2.band_biomes[0].shaping.as_mut().unwrap().billow.as_mut().unwrap().amplitude = 80.0;
        let p2 = Published { gen: Arc::new(gen2), hash: "h2".into(), seed: 5, paused: false };
        let ctx = egui::Context::default();
        let (old, fresh) = request(&ctx, &p2, 40, &Term::Only("billow"));
        assert!(!fresh && old.as_deref() == Some(&*a), "the old numbers stay until the new ones are in");
        let b = wait_for(&p2, 40, &Term::Only("billow"));
        assert_ne!(*a, *b);
    }

    #[test]
    fn the_range_has_room_round_the_lines() {
        let a: Vec<i16> = vec![70, 80, 90];
        let (lo, hi) = y_range(&[&a], 63);
        assert!(lo < 70 && hi > 90);
        let flat: Vec<i16> = vec![64, 64];
        let (lo, hi) = y_range(&[&flat], 63);
        assert!(hi - lo >= 24 && lo < 64 && hi > 64, "a flat line still gets a window");
        assert_eq!(y_range(&[], 63), (51, 75));
    }

    #[test]
    fn a_chart_draws_published_or_not_and_paused() {
        let ctx = egui::Context::default();
        let gen = Arc::new(config(Some(BiomeShaping { terraces: Some(Terraces { step: 8.0, smoothness: 0.2 }), ..Default::default() })));
        for p in [None, Some(Published { gen: gen.clone(), hash: "c1".into(), seed: 3, paused: false }), Some(Published { gen, hash: "c1".into(), seed: 3, paused: true })] {
            publish(&ctx, p);
            for term in [Term::Base, Term::All, Term::Only("terraces")] {
                crate::ui_pages::test_frame(&ctx, |ui| chart(ui, 40, term.clone()));
            }
        }
    }
}
