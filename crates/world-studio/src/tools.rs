//! ST-ONBOARD: the Probe, Region-place and Measure tools of the tools strip.
//!
//! * **Probe** (I): click the seed map or a surface in the 3D view; the card tells the biome, the region, the height and which layers of the biome's
//!   stack raise or lower the ground at that spot. Everything comes from the real generator ([`probe`] builds one the way the map does), nothing is
//!   approximated except the per-layer numbers, which are the layer stack evaluated for a column deep inside its biome (the same context as the
//!   small pictures of the Layers panel).
//! * **Place** (P): click to drop a region of the chosen kind at that spot, in the preview only (`LayerConfig::test_regions`; the document is not
//!   touched, a saved pack never holds it). The region keeps its own radius, shape and interior, so it shows exactly what a real one would.
//! * **Ruler** (L): two clicks give the distance and the height difference.
//!
//! The pure parts (the answers, the ruler's arithmetic, the preview config) are here and tested; the cards are drawn by [`Tools::bar`].

use std::sync::Arc;

use egui::{self, Color32, RichText};
use mc_worldgen_config::GenConfig;

use crate::knob_preview as kp;
use crate::map::{self, Spec};
use crate::theme::Palette;

/// The most regions the Region tool keeps on the map at once (the oldest goes first).
pub const MAX_PLACED: usize = 8;
/// A layer that moves the ground less than this many blocks at a spot does not count as shaping it.
const NO_EFFECT: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    /// The normal behaviour of the views (orbit, pick the spot the 3D view looks at).
    #[default]
    Look,
    Probe,
    Place,
    Measure,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Look, Tool::Probe, Tool::Place, Tool::Measure];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Look => "Look",
            Tool::Probe => "Probe",
            Tool::Place => "Place",
            Tool::Measure => "Ruler",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Tool::Look => "Look around: drag to pan or orbit, click the map to pick the spot the 3D view shows (Esc)",
            Tool::Probe => "Probe (I): click the map or the 3D view to see the biome, region, height and which layers shape that spot",
            Tool::Place => "Place (P): click to drop a region of a kind you choose at that spot, in the preview only",
            Tool::Measure => "Ruler (L): click two spots for the distance and the height difference",
        }
    }

    pub fn key(self) -> Option<egui::Key> {
        match self {
            Tool::Look => None,
            Tool::Probe => Some(egui::Key::I),
            Tool::Place => Some(egui::Key::P),
            Tool::Measure => Some(egui::Key::L),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the probe

/// What one layer of the biome's stack does at the probed spot.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Blocks it adds (positive) or takes away.
    Moves(f64),
    /// Nothing, and why (hidden, or masked out / flat here).
    Nothing(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerNote {
    pub name: String,
    pub effect: Effect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionNote {
    /// The definition's index in `layers.regions`.
    pub index: usize,
    pub name: String,
    /// How far in: 0 at the edge, 1 at the middle.
    pub depth: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProbeAnswer {
    pub x: i32,
    pub z: i32,
    /// The block y that was clicked (the 3D view); the map has none.
    pub y: Option<i32>,
    pub biome_id: u8,
    pub biome: String,
    /// The highest stone block of the column and the highest block that is not air (the water surface over a sea) in the terrain stage.
    pub ground: u16,
    pub surface: u16,
    pub region: Option<RegionNote>,
    /// The visible and hidden layers of the biome's stack, bottom first; empty when the biome has none.
    pub layers: Vec<LayerNote>,
    /// The biome is shaped by the classic terms or a graph, not by layers.
    pub classic: bool,
}

/// The biome and the terrain heights of one column, from the generator the map uses.
pub fn column(gen: &GenConfig, seed: i64, x: i32, z: i32) -> (u8, u16, u16) {
    let spec = Spec { id: 0, seed, gen: Arc::new(gen.clone()) };
    let mut g = map::new_generator(&spec);
    let (cx, cz) = (x >> 4, z >> 4);
    let i = ((x & 15) | (z & 15) << 4) as usize;
    let biome = map::sample_biomes(&mut g, cx, cz)[i];
    let mut scratch = Vec::new();
    let cols = map::sample_heights(&mut g, cx, cz, &mut scratch);
    (biome, cols.ground[i], cols.surface[i])
}

/// The value of the first `n` layers of a biome's stack at a block (blocks of height above the biome's own), `None` when they make nothing or do not compile.
fn stack_at(gen: &GenConfig, seed: i64, biome: i32, layers: &[mc_worldgen_config::TerrainLayer], n: usize, x: i32, z: i32) -> Option<f64> {
    if !layers[..n].iter().any(|l| l.visible) {
        return None;
    }
    let c = kp::with_layers(gen, biome, layers[..n].to_vec())?;
    mc_core::overworld::terrain_graph_preview(&c, seed, biome, None, f64::from(x), f64::from(z), 1, 1, 1.0).and_then(|v| v.first().copied())
}

/// What the layers of the biome do at a block.
pub fn layer_notes(gen: &GenConfig, seed: i64, biome: i32, x: i32, z: i32) -> Vec<LayerNote> {
    let Some(b) = gen.band_biomes.iter().find(|b| b.id == biome) else { return Vec::new() };
    let mut out = Vec::new();
    let mut before = 0.0;
    for (j, l) in b.layers.iter().enumerate() {
        let name = if l.name.trim().is_empty() { l.kind.title().to_string() } else { l.name.clone() };
        if !l.visible {
            out.push(LayerNote { name, effect: Effect::Nothing("hidden") });
            continue;
        }
        match stack_at(gen, seed, biome, &b.layers, j + 1, x, z) {
            Some(now) => {
                let d = now - before;
                before = now;
                out.push(LayerNote { name, effect: if d.abs() < NO_EFFECT { Effect::Nothing("masked out or flat here") } else { Effect::Moves(d) } });
            }
            None => out.push(LayerNote { name, effect: Effect::Nothing("could not be evaluated") }),
        }
    }
    out
}

/// Everything the Probe tool says about a block.
pub fn probe(gen: &GenConfig, seed: i64, x: i32, z: i32, y: Option<i32>) -> ProbeAnswer {
    let (biome_id, ground, surface) = column(gen, seed, x, z);
    let pal = map::palette_of(gen);
    let region = mc_core::overworld::region_at(&gen.layers, seed, f64::from(x), f64::from(z)).map(|(index, rho)| RegionNote {
        index,
        name: gen.layers.regions.get(index).map(|d| d.name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Region {}", index + 1)),
        depth: (1.0 - rho).clamp(0.0, 1.0),
    });
    let band = gen.band_biomes.iter().find(|b| b.id == i32::from(biome_id));
    let classic = band.is_some_and(|b| b.layers.is_empty() && (b.shaping.is_some() || b.graph.is_some()));
    ProbeAnswer { x, z, y, biome_id, biome: map::palette_name(&pal, biome_id), ground, surface, region, layers: layer_notes(gen, seed, i32::from(biome_id), x, z), classic }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the ruler

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: i32,
    pub z: i32,
    /// The height used: the clicked block's y in the 3D view, else the top of the ground there.
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub dx: i32,
    pub dz: i32,
    pub dy: i32,
    /// Sideways distance (blocks).
    pub flat: f64,
    /// Straight-line distance (blocks).
    pub direct: f64,
    /// Rise over run in percent (`None` for two spots right above each other).
    pub slope_pct: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Ruler {
    pub a: Option<Point>,
    pub b: Option<Point>,
}

impl Ruler {
    /// The first click sets A, the second B, a third starts again at A.
    pub fn click(&mut self, p: Point) {
        match (self.a, self.b) {
            (Some(_), None) => self.b = Some(p),
            _ => {
                self.a = Some(p);
                self.b = None;
            }
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn reading(&self) -> Option<Reading> {
        let (a, b) = (self.a?, self.b?);
        let (dx, dz, dy) = (b.x - a.x, b.z - a.z, b.y - a.y);
        let flat = f64::from(dx).hypot(f64::from(dz));
        let direct = (flat * flat + f64::from(dy) * f64::from(dy)).sqrt();
        Some(Reading { dx, dz, dy, flat, direct, slope_pct: (flat > 0.0).then(|| f64::from(dy) / flat * 100.0) })
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// what the views draw

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Probe,
    RulerA,
    RulerB,
    Region,
}

impl MarkKind {
    pub fn colour(self) -> Color32 {
        match self {
            MarkKind::Probe => Color32::from_rgb(255, 220, 90),
            MarkKind::RulerA | MarkKind::RulerB => Color32::from_rgb(90, 220, 240),
            MarkKind::Region => Color32::from_rgb(235, 110, 230),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub x: i32,
    pub z: i32,
    pub y: Option<i32>,
    pub label: String,
    pub kind: MarkKind,
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the state

#[derive(Default)]
pub struct Tools {
    pub active: Tool,
    pub probe: Option<ProbeAnswer>,
    pub ruler: Ruler,
    /// The definition the Region tool drops.
    pub place_def: usize,
    /// The regions dropped so far: `(definition, x, z)`.
    pub placed: Vec<(usize, i32, i32)>,
    /// A line for the card: why a click did nothing.
    pub note: Option<String>,
}

impl Tools {
    /// A click of the active tool at block `(x, z)` (`y`: the clicked block of the 3D view). `Look` does nothing here.
    pub fn click(&mut self, gen: &GenConfig, seed: i64, x: i32, z: i32, y: Option<i32>) {
        self.note = None;
        match self.active {
            Tool::Look => {}
            Tool::Probe => self.probe = Some(probe(gen, seed, x, z, y)),
            Tool::Measure => {
                let height = y.unwrap_or_else(|| i32::from(column(gen, seed, x, z).2));
                self.ruler.click(Point { x, z, y: height });
            }
            Tool::Place => {
                if gen.layers.regions.is_empty() {
                    self.note = Some("This config has no regions yet. Add one on the Surface biomes page (Regions), then drop it here.".into());
                    return;
                }
                let def = self.place_def.min(gen.layers.regions.len() - 1);
                self.placed.push((def, x, z));
                if self.placed.len() > MAX_PLACED {
                    self.placed.remove(0);
                }
            }
        }
    }

    /// Esc, or a new document: nothing stays on the map.
    pub fn reset(&mut self) {
        *self = Self { active: Tool::Look, ..Self::default() };
    }

    /// The config the views preview when the Region tool has dropped regions: `gen` with them forced in. `None` = preview the document as it is.
    pub fn preview_gen(&self, gen: &GenConfig) -> Option<GenConfig> {
        let forced: Vec<(usize, i32, i32)> = self.placed.iter().copied().filter(|p| p.0 < gen.layers.regions.len()).collect();
        if forced.is_empty() {
            return None;
        }
        let mut g = gen.clone();
        g.layers.test_regions = forced;
        Some(g)
    }

    /// A token that changes with the dropped regions (the views' change detection adds it to the document hash).
    pub fn preview_tag(&self) -> String {
        if self.placed.is_empty() {
            String::new()
        } else {
            format!("|regions:{:?}", self.placed)
        }
    }

    /// The markers the views draw.
    pub fn marks(&self) -> Vec<Mark> {
        let mut out = Vec::new();
        if let Some(p) = &self.probe {
            out.push(Mark { x: p.x, z: p.z, y: p.y.or(Some(i32::from(p.ground))), label: p.biome.clone(), kind: MarkKind::Probe });
        }
        if let Some(a) = self.ruler.a {
            out.push(Mark { x: a.x, z: a.z, y: Some(a.y), label: "A".into(), kind: MarkKind::RulerA });
        }
        if let Some(b) = self.ruler.b {
            out.push(Mark { x: b.x, z: b.z, y: Some(b.y), label: "B".into(), kind: MarkKind::RulerB });
        }
        for (_, x, z) in &self.placed {
            out.push(Mark { x: *x, z: *z, y: None, label: String::new(), kind: MarkKind::Region });
        }
        out
    }

    /// The options bar and the answer card of the active tool, drawn above the viewport.
    pub fn bar(&mut self, ui: &mut egui::Ui, p: Palette, gen: &GenConfig) {
        if self.active == Tool::Look {
            return;
        }
        egui::Frame::NONE.fill(p.raised).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.active.label()).strong().color(p.accent));
                ui.label(RichText::new(self.active.tip().split_once(':').map_or(self.active.tip(), |(_, r)| r.trim())).color(p.weak));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close tool").on_hover_text("Back to looking around (Esc)").clicked() {
                        self.active = Tool::Look;
                    }
                });
            });
            if let Some(n) = &self.note {
                ui.colored_label(p.warn, n);
            }
            match self.active {
                Tool::Look => {}
                Tool::Probe => self.probe_card(ui, p),
                Tool::Measure => self.ruler_card(ui, p),
                Tool::Place => self.place_card(ui, p, gen),
            }
        });
        ui.add_space(4.0);
    }

    fn probe_card(&mut self, ui: &mut egui::Ui, p: Palette) {
        let Some(a) = &self.probe else {
            ui.label("Nothing probed yet: click the map or a surface in the 3D view.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&a.biome).strong().size(15.0));
            ui.label(RichText::new(format!("(id {})", a.biome_id)).small().color(p.weak));
            ui.label(format!("x {}  z {}", a.x, a.z));
            match a.y {
                Some(y) => ui.label(format!("clicked y {y}, ground y {}", a.ground)),
                None if a.surface > a.ground => ui.label(format!("ground y {}, water to y {}", a.ground, a.surface)),
                None => ui.label(format!("ground y {}", a.ground)),
            };
        });
        match &a.region {
            Some(r) => ui.label(format!("Region: {} ({:.0}% of the way to its middle)", r.name, r.depth * 100.0)),
            None => ui.label(RichText::new("Region: none (ordinary land)").color(p.weak)),
        };
        if a.classic {
            ui.label(RichText::new("This biome's ground comes from its classic terrain terms, not from layers.").color(p.weak));
        } else if a.layers.is_empty() {
            ui.label(RichText::new("This biome has no layers: its ground is the generator's own.").color(p.weak));
        } else {
            ui.label(RichText::new("Layers of this biome here (bottom first):").strong());
            for l in &a.layers {
                match &l.effect {
                    Effect::Moves(d) => ui.colored_label(if *d > 0.0 { p.ok } else { p.warn }, format!("  {}  {:+.1} blocks", l.name, d)),
                    Effect::Nothing(why) => ui.label(RichText::new(format!("  {}  no effect ({why})", l.name)).color(p.weak)),
                };
            }
            ui.label(RichText::new("The layer numbers are for a spot deep inside the biome; the real ground also blends with its neighbours.").small().color(p.weak));
        }
    }

    fn ruler_card(&mut self, ui: &mut egui::Ui, p: Palette) {
        match (self.ruler.a, self.ruler.reading()) {
            (None, _) => {
                ui.label("Click the first spot (A).");
            }
            (Some(a), None) => {
                ui.label(format!("A: x {} z {} y {}.  Click the second spot (B).", a.x, a.z, a.y));
            }
            (Some(a), Some(r)) => {
                let b = self.ruler.b.unwrap_or(a);
                ui.label(format!("A: x {} z {} y {}      B: x {} z {} y {}", a.x, a.z, a.y, b.x, b.z, b.y));
                ui.label(RichText::new(format!("{:.0} blocks apart ({} east, {} south), {:+} in height", r.flat, r.dx, r.dz, r.dy)).strong());
                ui.label(RichText::new(format!("straight line {:.0} blocks{}", r.direct, r.slope_pct.map_or(String::new(), |s| format!(", slope {s:+.1}%")))).color(p.weak));
            }
        }
        if self.ruler.a.is_some() && ui.small_button("Clear").clicked() {
            self.ruler.clear();
        }
    }

    fn place_card(&mut self, ui: &mut egui::Ui, p: Palette, gen: &GenConfig) {
        if gen.layers.regions.is_empty() {
            ui.label(RichText::new("This config has no regions. Add one on the Surface biomes page (Regions), then come back.").color(p.weak));
            return;
        }
        self.place_def = self.place_def.min(gen.layers.regions.len() - 1);
        let name_of = |i: usize| gen.layers.regions.get(i).map(|d| d.name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Region {}", i + 1));
        ui.horizontal(|ui| {
            ui.label("Kind");
            egui::ComboBox::from_id_salt("place-def").selected_text(name_of(self.place_def)).show_ui(ui, |ui| {
                for i in 0..gen.layers.regions.len() {
                    ui.selectable_value(&mut self.place_def, i, name_of(i));
                }
            });
            if ui.add_enabled(!self.placed.is_empty(), egui::Button::new("Remove all").small()).clicked() {
                self.placed.clear();
            }
        });
        if self.placed.is_empty() {
            ui.label(RichText::new("Click the map or the 3D view to put one there. Preview only: the document is not changed.").color(p.weak));
        } else {
            ui.label(RichText::new(format!("{} placed (the last {MAX_PLACED} are kept). Preview only: the document is not changed.", self.placed.len())).color(p.weak));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{preset, BandBiome, ForceBiome, LayerKind, LayerMask, NoiseShape, TerrainLayer};

    const SEED: i64 = 12345;

    fn noise(amp: f32) -> TerrainLayer {
        TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 2, amplitude: amp, warp: 0.0 })
    }

    /// A config whose whole world is one band biome (id 41) with these layers.
    fn forced_biome(layers: Vec<TerrainLayer>) -> GenConfig {
        let mut g = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.name = "tools".into();
        b.id = 41;
        b.decorator.biome = 41;
        b.base_height = Some(0.4);
        b.height_variation = Some(0.5);
        b.layers = layers;
        g.band_biomes.push(b);
        g.layers.test_bed = Some(ForceBiome { biome: 41, cx: 0, cz: 0, radius: 1 << 24 });
        g
    }

    #[test]
    fn the_probe_of_a_vanilla_world_is_what_the_generator_says() {
        let g = GenConfig::default();
        let spec = Spec { id: 0, seed: SEED, gen: Arc::new(g.clone()) };
        let mut gen = map::new_generator(&spec);
        for (x, z) in [(0, 0), (100, -200), (-37, 1500), (4096, 4096), (-1, -1)] {
            let a = probe(&g, SEED, x, z, None);
            let (cx, cz) = (x >> 4, z >> 4);
            let i = ((x & 15) | (z & 15) << 4) as usize;
            assert_eq!(a.biome_id, map::sample_biomes(&mut gen, cx, cz)[i], "biome at {x},{z}");
            let cols = map::sample_heights(&mut gen, cx, cz, &mut Vec::new());
            assert_eq!((a.ground, a.surface), (cols.ground[i], cols.surface[i]), "heights at {x},{z}");
            assert!(a.region.is_none() && a.layers.is_empty() && !a.classic);
            assert!(!a.biome.is_empty());
        }
    }

    #[test]
    fn the_probe_names_the_region_the_generator_puts_there() {
        let mut g = preset("grand-range").expect("a preset with a region").gen;
        let (cx, cz) = (2000, -1500);
        g.layers.test_regions = vec![(0, cx, cz)];
        let a = probe(&g, SEED, cx, cz, Some(90));
        let r = a.region.expect("inside the forced region");
        assert_eq!(r.index, 0);
        assert_eq!(r.name, g.layers.regions[0].name);
        assert!(r.depth > 0.5, "the middle of a region is deep inside it: {}", r.depth);
        assert_eq!(a.y, Some(90));
        let (ri, rho) = mc_core::overworld::region_at(&g.layers, SEED, f64::from(cx), f64::from(cz)).unwrap();
        assert_eq!((ri, (1.0 - rho).clamp(0.0, 1.0)), (r.index, r.depth));
        // the same column from the plain generator route
        let (b, ground, _) = column(&g, SEED, cx, cz);
        assert_eq!((b, ground), (a.biome_id, a.ground));
        // far from the forced one the answer is the generator's again (a real region of the preset may or may not lie there)
        let far = probe(&g, SEED, 200_000, 200_000, None);
        assert_eq!(far.region.is_some(), mc_core::overworld::region_at(&g.layers, SEED, 200_000.0, 200_000.0).is_some());
    }

    #[test]
    fn the_probe_lists_the_layers_with_their_effect_and_the_reason_for_none() {
        let mut hidden = noise(10.0);
        hidden.visible = false;
        let mut masked = noise(20.0);
        masked.masks = vec![LayerMask::Height { min: 5000.0, max: 6000.0, fade: 0.0 }];
        let g = forced_biome(vec![noise(30.0), hidden, masked, noise(-8.0)]);
        // the layers' pictures use the same seed for the same column (the tool and the panel agree)
        let a = probe(&g, kp::PREVIEW_SEED, 0, 0, None);
        assert_eq!(a.biome_id, 41);
        assert_eq!(a.layers.len(), 4);
        let layers = g.band_biomes[0].layers.clone();
        let prefix = kp::prefix_values(&g, 41, &layers);
        let Effect::Moves(d0) = a.layers[0].effect else { panic!("{:?}", a.layers[0]) };
        assert!((d0 - kp::contribution(&prefix, 0).unwrap()[0]).abs() < 1e-9, "{d0}");
        assert_eq!(a.layers[1].effect, Effect::Nothing("hidden"));
        assert_eq!(a.layers[2].effect, Effect::Nothing("masked out or flat here"));
        let Effect::Moves(d3) = a.layers[3].effect else { panic!("{:?}", a.layers[3]) };
        assert!((d3 - kp::contribution(&prefix, 3).unwrap()[0]).abs() < 1e-9);
        // the total is the stack's value at the spot
        let whole = prefix[3].as_ref().unwrap()[0];
        assert!((d0 + d3 - whole).abs() < 1e-6);
    }

    #[test]
    fn the_ruler_measures_and_a_third_click_starts_again() {
        let mut r = Ruler::default();
        assert!(r.reading().is_none());
        r.click(Point { x: 0, z: 0, y: 64 });
        assert!(r.reading().is_none());
        r.click(Point { x: 300, z: 400, y: 100 });
        let m = r.reading().unwrap();
        assert_eq!((m.dx, m.dz, m.dy), (300, 400, 36));
        assert!((m.flat - 500.0).abs() < 1e-9);
        assert!((m.direct - (500.0f64 * 500.0 + 36.0 * 36.0).sqrt()).abs() < 1e-9);
        assert!((m.slope_pct.unwrap() - 7.2).abs() < 1e-9);
        r.click(Point { x: 5, z: 5, y: 70 });
        assert_eq!((r.a.map(|p| p.x), r.b), (Some(5), None), "the third click is a new A");
        r.click(Point { x: 5, z: 5, y: 90 });
        let up = r.reading().unwrap();
        assert_eq!((up.flat, up.dy, up.slope_pct), (0.0, 20, None), "straight up has no slope");
        r.clear();
        assert_eq!(r, Ruler::default());
    }

    #[test]
    fn the_ruler_tool_takes_the_ground_height_of_a_map_click_and_the_y_of_a_3d_click() {
        let g = GenConfig::default();
        let mut t = Tools { active: Tool::Measure, ..Default::default() };
        t.click(&g, SEED, 10, 10, None);
        t.click(&g, SEED, 50, 90, Some(123));
        let (_, _, surface) = column(&g, SEED, 10, 10);
        assert_eq!(t.ruler.a.map(|p| p.y), Some(i32::from(surface)));
        assert_eq!(t.ruler.b.map(|p| p.y), Some(123));
        assert_eq!(t.marks().len(), 2);
    }

    #[test]
    fn dropped_regions_are_a_preview_only_config_and_a_config_without_regions_refuses() {
        let g = GenConfig::default();
        let mut t = Tools { active: Tool::Place, ..Default::default() };
        t.click(&g, SEED, 100, 100, None);
        assert!(t.placed.is_empty() && t.note.is_some(), "no regions: nothing is placed");
        assert!(t.preview_gen(&g).is_none() && t.preview_tag().is_empty());

        let with = preset("volcanoes").expect("a preset with a region").gen;
        t.place_def = 99;
        t.click(&with, SEED, 100, 100, None);
        assert_eq!(t.placed, vec![(with.layers.regions.len() - 1, 100, 100)], "an out-of-range kind is clamped");
        t.place_def = 0;
        for k in 0..12 {
            t.click(&with, SEED, k * 10, 0, None);
        }
        assert_eq!(t.placed.len(), MAX_PLACED);
        assert_eq!(t.placed.last(), Some(&(0, 110, 0)));
        let preview = t.preview_gen(&with).expect("regions are forced");
        assert_eq!(preview.layers.test_regions, t.placed);
        assert!(with.layers.test_regions.is_empty(), "the document's config is untouched");
        assert!(!t.preview_tag().is_empty());
        // the forced region is really in the preview
        assert!(mc_core::overworld::region_at(&preview.layers, SEED, 110.0, 0.0).is_some());
        // a definition that left the config is skipped
        let mut none = with.clone();
        none.layers.regions.clear();
        assert!(t.preview_gen(&none).is_none());
        t.reset();
        assert_eq!(t.active, Tool::Look);
        assert!(t.placed.is_empty());
    }

    #[test]
    fn the_tools_have_distinct_keys_and_a_look_click_does_nothing() {
        let keys: Vec<_> = Tool::ALL.iter().filter_map(|t| t.key()).collect();
        let mut sorted = keys.clone();
        sorted.sort_by_key(|k| format!("{k:?}"));
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len());
        let g = GenConfig::default();
        let mut t = Tools::default();
        t.click(&g, SEED, 1, 1, None);
        assert!(t.probe.is_none() && t.placed.is_empty() && t.ruler.a.is_none() && t.marks().is_empty());
    }
}
