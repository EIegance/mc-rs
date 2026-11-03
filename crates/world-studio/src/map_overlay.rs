//! ST-ONBOARD: what the 2D seed map paints over its picture besides the biomes: the outlines (and names) of the regions, and the markers of the
//! tools (probe, ruler, dropped regions). The outline comes from the generator's own placement (`region_grid` / `region_footprints` of mc-core), on a
//! coarse grid so panning stays smooth; it is kept in block coordinates, so a stale outline still moves with the map until the new one is ready.

use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, Pos2, Rect, Stroke};
use mc_worldgen_config::{GenConfig, LayerConfig};

use crate::tools::{Mark, MarkKind};

/// About this many grid points cover the map (the grid cell is the least that keeps it under this, and never finer than `MIN_CELL_PX`).
const MAX_POINTS: f64 = 9000.0;
const MIN_CELL_PX: f64 = 4.0;
/// Seconds between two rebuilds while the view moves.
const REBUILD_EVERY: f64 = 0.15;

/// The colour of region definition `i`.
pub fn region_colour(i: usize) -> Color32 {
    [Color32::from_rgb(255, 150, 60), Color32::from_rgb(90, 220, 255), Color32::from_rgb(250, 235, 90), Color32::from_rgb(200, 130, 255), Color32::from_rgb(120, 240, 140), Color32::from_rgb(255, 110, 150)][i % 6]
}

/// The edges between cells of different regions of a `gw * gh` grid (`grid[j * gw + i]`: the definition or -1), as block-space segments
/// `[x0, z0, x1, z1]` with the definition of the region the edge belongs to (the one that is not -1; the lower index when both are regions). Cell
/// `(i, j)` covers `[x0 + i * step, x0 + (i + 1) * step)`. The border of the grid is not an outline.
pub fn outline_segments(grid: &[i16], gw: usize, gh: usize, x0: f64, z0: f64, step: f64) -> Vec<([f64; 4], usize)> {
    let mut out = Vec::new();
    let owner = |a: i16, b: i16| -> usize {
        match (a, b) {
            (-1, b) => b as usize,
            (a, -1) => a as usize,
            (a, b) => a.min(b) as usize,
        }
    };
    for j in 0..gh {
        for i in 0..gw {
            let c = grid[j * gw + i];
            if i + 1 < gw && grid[j * gw + i + 1] != c {
                let x = x0 + (i + 1) as f64 * step;
                out.push(([x, z0 + j as f64 * step, x, z0 + (j + 1) as f64 * step], owner(c, grid[j * gw + i + 1])));
            }
            if j + 1 < gh && grid[(j + 1) * gw + i] != c {
                let z = z0 + (j + 1) as f64 * step;
                out.push(([x0 + i as f64 * step, z, x0 + (i + 1) as f64 * step, z], owner(c, grid[(j + 1) * gw + i])));
            }
        }
    }
    out
}

struct Built {
    segs: Vec<([f64; 4], usize)>,
    /// (x, z, name, definition) of the regions whose centre lies near the view.
    labels: Vec<(f64, f64, String, usize)>,
}

type Key = (String, i64, [u64; 3], usize, usize);

/// The region outlines of the map.
pub struct RegionOutlines {
    /// Draw them (the map's "Regions" box).
    pub on: bool,
    layers: Option<Arc<LayerConfig>>,
    hash: String,
    built: Option<Built>,
    key: Option<Key>,
    at: Option<Instant>,
}

impl Default for RegionOutlines {
    fn default() -> Self {
        Self { on: true, layers: None, hash: String::new(), built: None, key: None, at: None }
    }
}

impl RegionOutlines {
    /// Follows the document (the hash is the change token; a config without regions has nothing to draw).
    pub fn set_inputs(&mut self, gen: &GenConfig, hash: &str) {
        if self.hash == hash && self.layers.is_some() == !gen.layers.regions.is_empty() {
            return;
        }
        self.hash = hash.to_string();
        self.layers = (!gen.layers.regions.is_empty()).then(|| Arc::new(gen.layers.clone()));
        self.key = None;
        if self.layers.is_none() {
            self.built = None;
        }
    }

    /// Whether the config has regions (the box is shown).
    pub fn available(&self) -> bool {
        self.layers.is_some()
    }

    #[cfg(test)]
    pub fn region_count(&self) -> usize {
        self.layers.as_ref().map_or(0, |l| l.regions.len())
    }

    /// Paints the outlines; `view` is `(centre x, centre z, blocks per pixel)`.
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: Rect, view: (f64, f64, f64), (w, h): (usize, usize), seed: i64) {
        let Some(layers) = self.layers.clone().filter(|_| self.on) else { return };
        let (cx, cz, bpp) = view;
        let key: Key = (self.hash.clone(), seed, [cx.to_bits(), cz.to_bits(), bpp.to_bits()], w, h);
        let stale = self.key.as_ref() != Some(&key);
        let due = self.at.is_none_or(|t| t.elapsed().as_secs_f64() >= REBUILD_EVERY);
        if stale && (due || self.built.is_none()) {
            let cell_px = (((w * h) as f64 / MAX_POINTS).sqrt()).max(MIN_CELL_PX);
            let (gw, gh) = (((w as f64 / cell_px).ceil() as usize).max(2), ((h as f64 / cell_px).ceil() as usize).max(2));
            let step = cell_px * bpp;
            let (x0, z0) = (cx - w as f64 / 2.0 * bpp, cz - h as f64 / 2.0 * bpp);
            let grid = mc_core::overworld::region_grid(&layers, seed, x0 + step / 2.0, z0 + step / 2.0, step, gw, gh);
            let segs = outline_segments(&grid, gw, gh, x0, z0, step);
            let labels = mc_core::overworld::region_footprints(&layers, seed, x0, z0, w as f64 * bpp)
                .into_iter()
                .filter(|f| f.0 < layers.regions.len())
                .map(|(d, x, z, _)| {
                    let n = layers.regions[d].name.trim();
                    (x, z, if n.is_empty() { format!("Region {}", d + 1) } else { n.to_string() }, d)
                })
                .collect();
            self.built = Some(Built { segs, labels });
            self.key = Some(key);
            self.at = Some(Instant::now());
        } else if stale {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let Some(b) = &self.built else { return };
        let to = |x: f64, z: f64| Pos2::new(rect.min.x + ((x - cx) / bpp + w as f64 / 2.0) as f32, rect.min.y + ((z - cz) / bpp + h as f64 / 2.0) as f32);
        let clip = painter.with_clip_rect(rect);
        for (s, _) in &b.segs {
            clip.line_segment([to(s[0], s[1]), to(s[2], s[3])], Stroke::new(3.0, Color32::from_black_alpha(150)));
        }
        for (s, d) in &b.segs {
            clip.line_segment([to(s[0], s[1]), to(s[2], s[3])], Stroke::new(1.5, region_colour(*d)));
        }
        for (x, z, name, d) in &b.labels {
            let p = to(*x, *z);
            if rect.contains(p) {
                let g = clip.layout_no_wrap(name.clone(), egui::FontId::proportional(12.0), region_colour(*d));
                let r = Rect::from_min_size(p + egui::vec2(6.0, -7.0), g.size()).expand(2.0);
                clip.rect_filled(r, 2.0, Color32::from_black_alpha(170));
                clip.galley(r.min + egui::vec2(2.0, 2.0), g, region_colour(*d));
                clip.circle_filled(p, 2.5, region_colour(*d));
            }
        }
    }
}

/// Paints the tools' markers on the map; `to` turns a block into a screen position.
pub fn paint_marks(painter: &egui::Painter, rect: Rect, to: &dyn Fn(f64, f64) -> Pos2, marks: &[Mark]) {
    let clip = painter.with_clip_rect(rect);
    // the ruler's line first, so the markers sit on it
    if let (Some(a), Some(b)) = (marks.iter().find(|m| m.kind == MarkKind::RulerA), marks.iter().find(|m| m.kind == MarkKind::RulerB)) {
        let (pa, pb) = (to(f64::from(a.x) + 0.5, f64::from(a.z) + 0.5), to(f64::from(b.x) + 0.5, f64::from(b.z) + 0.5));
        clip.line_segment([pa, pb], Stroke::new(3.0, Color32::from_black_alpha(160)));
        clip.line_segment([pa, pb], Stroke::new(1.5, MarkKind::RulerA.colour()));
    }
    for m in marks {
        let p = to(f64::from(m.x) + 0.5, f64::from(m.z) + 0.5);
        if !rect.expand(20.0).contains(p) {
            continue;
        }
        let c = m.kind.colour();
        let halo = Stroke::new(4.0, Color32::from_black_alpha(170));
        let s = Stroke::new(2.0, c);
        match m.kind {
            MarkKind::Region => {
                clip.circle_stroke(p, 7.0, halo);
                clip.circle_stroke(p, 7.0, s);
                clip.line_segment([p - egui::vec2(11.0, 0.0), p + egui::vec2(11.0, 0.0)], s);
                clip.line_segment([p - egui::vec2(0.0, 11.0), p + egui::vec2(0.0, 11.0)], s);
            }
            _ => {
                clip.circle_stroke(p, 6.0, halo);
                clip.circle_stroke(p, 6.0, s);
                clip.line_segment([p - egui::vec2(10.0, 0.0), p + egui::vec2(10.0, 0.0)], s);
                clip.line_segment([p - egui::vec2(0.0, 10.0), p + egui::vec2(0.0, 10.0)], s);
            }
        }
        if !m.label.is_empty() {
            let g = clip.layout_no_wrap(m.label.clone(), egui::FontId::proportional(12.0), c);
            let r = Rect::from_min_size(p + egui::vec2(9.0, -22.0), g.size()).expand(2.0);
            clip.rect_filled(r, 2.0, Color32::from_black_alpha(185));
            clip.galley(r.min + egui::vec2(2.0, 2.0), g, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_region_has_a_square_outline_and_the_grid_border_is_not_one() {
        // 5 x 4 cells, a 2 x 2 region in the middle
        let (gw, gh) = (5, 4);
        let mut g = vec![-1i16; gw * gh];
        for (i, j) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            g[j * gw + i] = 0;
        }
        let segs = outline_segments(&g, gw, gh, 100.0, 200.0, 10.0);
        assert_eq!(segs.len(), 8, "the perimeter of a 2 x 2 square is 8 cell edges");
        assert!(segs.iter().all(|s| s.1 == 0));
        let xs: Vec<f64> = segs.iter().flat_map(|s| [s.0[0], s.0[2]]).collect();
        assert!(xs.iter().all(|x| (110.0..=130.0).contains(x)), "{xs:?}");
        // a grid that is one region has no outline at all
        assert!(outline_segments(&[0i16; 12], 4, 3, 0.0, 0.0, 1.0).is_empty());
        // the border between two regions belongs to the lower index
        let two = [0i16, 1, 0, 1];
        let s = outline_segments(&two, 2, 2, 0.0, 0.0, 1.0);
        assert_eq!(s.len(), 2);
        assert!(s.iter().all(|s| s.1 == 0));
    }

    #[test]
    fn the_outlines_follow_the_document_and_a_config_without_regions_has_none() {
        let mut o = RegionOutlines::default();
        let plain = GenConfig::default();
        o.set_inputs(&plain, "a");
        assert!(!o.available() && o.region_count() == 0);
        let with = mc_worldgen_config::preset("volcanoes").unwrap().gen;
        o.set_inputs(&with, "b");
        assert!(o.available() && o.region_count() == with.layers.regions.len());
        o.set_inputs(&plain, "c");
        assert!(!o.available());
    }
}
