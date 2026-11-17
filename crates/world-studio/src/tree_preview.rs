//! The live tree preview of the custom tree editor: a few sample trees of the tree being edited, grown by the real generator on a small flat world
//! and drawn on a grass plate by the software rasteriser of the entity turntable (`model3d`; the studio's Vulkan scene belongs to the 3D page's
//! window, a handful of tree blocks do not need it).
//!
//! The panel re-grows the samples 150 ms after the last change of a value ("debounce": dragging a number does not grow a tree per frame);
//! "Another sample" picks new seeds. Drag turns the view, the wheel zooms (and is taken from the page, which would scroll under it), double click
//! resets. Every base works, the vanilla ones included: the samples go through `place_custom` like the decorator's trees (decorations included).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mc_core::tree_custom::place_custom_in;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::CustomTree;

use crate::model3d::{orbit_mvp, project_vertex, Target};

/// Sample trees in a row (3 to 5).
pub const SAMPLES: usize = 4;
/// Blocks between two sample trunks.
pub const SPACING: i32 = 20;
/// Seconds a value must rest before the samples are grown again.
pub const DEBOUNCE: f64 = 0.15;
const Z0: i32 = 8;
/// Half the side of a sample's grass plate.
const PLATE: i32 = SPACING / 2 + 3;

/// One visible face, its four corners and its colour (lit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub p: [[f32; 3]; 4],
    pub rgb: [f32; 3],
}

/// The grown samples: faces to draw and what the camera needs.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub quads: Vec<Quad>,
    /// How many of the samples grew (a tree that finds no room does not).
    pub grew: usize,
    /// The box of the blocks: min and max corner.
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Logs and leaves in the scene.
    pub logs: usize,
    pub leaves: usize,
}

type Blocks = HashMap<(i32, i32, i32), (i32, i32)>;

fn flat_world() -> (World, i32) {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new_flat(1, "", false)));
    w.seed_unpinned(1);
    let half = (SAMPLES as i32 * SPACING) / 32 + 2;
    for cx in -half..=half {
        for cz in -1..=1 {
            w.load_chunk(cx, cz);
        }
    }
    let mut ty = 0;
    while w.get_block(Z0, ty, Z0) != 0 && ty < 100 {
        ty += 1;
    }
    (w, ty)
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ (z as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// The colour of a face of a block: `face` 0..6 is -x +x -y +y -z +z.
fn base_color(id: i32, meta: i32, face: usize) -> [f32; 3] {
    let species = meta & 3;
    match id {
        2 => {
            if face == 3 {
                [0.36, 0.62, 0.22]
            } else {
                [0.46, 0.35, 0.23]
            }
        }
        3 => [0.46, 0.35, 0.23],
        17 => {
            let (bark, ring) = match species {
                1 => ([0.26, 0.19, 0.11], [0.45, 0.35, 0.20]),
                2 => ([0.82, 0.82, 0.76], [0.70, 0.64, 0.46]),
                3 => ([0.36, 0.28, 0.16], [0.56, 0.44, 0.24]),
                _ => ([0.42, 0.32, 0.19], [0.64, 0.52, 0.31]),
            };
            // the faces at the ends of the log show its rings (meta 12: bark on every side)
            let end = match meta & 12 {
                0 => face == 2 || face == 3,
                4 => face < 2,
                8 => face >= 4,
                _ => false,
            };
            if end {
                ring
            } else {
                bark
            }
        }
        18 => match species {
            1 => [0.21, 0.37, 0.22],
            2 => [0.42, 0.62, 0.30],
            3 => [0.20, 0.62, 0.13],
            _ => [0.28, 0.56, 0.17],
        },
        5 => [0.62, 0.50, 0.31],
        39 => [0.55, 0.42, 0.30],
        40 => [0.78, 0.18, 0.15],
        48 => [0.36, 0.50, 0.34],
        78 => [0.96, 0.98, 1.0],
        99 => [0.58, 0.43, 0.29],
        100 => [0.75, 0.15, 0.12],
        106 => [0.25, 0.50, 0.18],
        110 => [0.42, 0.34, 0.40],
        127 => [0.50, 0.30, 0.12],
        _ => [0.62, 0.62, 0.62],
    }
}

const FACE_SHADE: [f32; 6] = [0.78, 0.78, 0.5, 1.0, 0.64, 0.64];
const DIRS: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];

/// The four corners of the face of the block at (x, y, z), counter-clockwise seen from outside.
fn face_corners(x: i32, y: i32, z: i32, face: usize) -> [[f32; 3]; 4] {
    let (x0, y0, z0) = (x as f32, y as f32, z as f32);
    let (x1, y1, z1) = (x0 + 1.0, y0 + 1.0, z0 + 1.0);
    match face {
        0 => [[x0, y0, z1], [x0, y1, z1], [x0, y1, z0], [x0, y0, z0]],
        1 => [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
        2 => [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        3 => [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        4 => [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        _ => [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
    }
}

/// The faces of the blocks that touch air (or the edge); the plate's underside is left out.
fn mesh(blocks: &Blocks, floor_y: i32) -> Scene {
    let mut keys: Vec<&(i32, i32, i32)> = blocks.keys().collect();
    keys.sort();
    let mut sc = Scene { lo: [f32::MAX; 3], hi: [f32::MIN; 3], ..Scene::default() };
    for &&(x, y, z) in &keys {
        let (id, meta) = blocks[&(x, y, z)];
        match id {
            17 => sc.logs += 1,
            18 => sc.leaves += 1,
            _ => {}
        }
        let jitter = 0.94 + 0.12 * hash3(x, y, z);
        for (f, d) in DIRS.iter().enumerate() {
            if blocks.contains_key(&(x + d.0, y + d.1, z + d.2)) || (f == 2 && y <= floor_y) {
                continue;
            }
            let c = base_color(id, meta, f);
            let k = FACE_SHADE[f] * jitter;
            sc.quads.push(Quad { p: face_corners(x, y, z, f), rgb: [c[0] * k, c[1] * k, c[2] * k] });
        }
        for (i, v) in [x, y, z].into_iter().enumerate() {
            sc.lo[i] = sc.lo[i].min(v as f32);
            sc.hi[i] = sc.hi[i].max(v as f32 + 1.0);
        }
    }
    if keys.is_empty() {
        sc.lo = [0.0; 3];
        sc.hi = [1.0; 3];
    }
    sc
}

/// Grows `samples` trees of `tree` in a row on a grass plate, each from its own seed of `seed`, and meshes them.
pub fn grow_scene(tree: &CustomTree, seed: i64, samples: usize) -> Scene {
    let (mut w, ty) = flat_world();
    let n = samples.clamp(1, 5) as i32;
    let xs: Vec<i32> = (0..n).map(|i| 8 + SPACING * i - SPACING * (n - 1) / 2).collect();
    let mut grew = 0;
    for (i, &x) in xs.iter().enumerate() {
        let rnd = JavaRandom::new(seed.wrapping_mul(7919).wrapping_add(i as i64 * 104_729 + 13));
        // (the preview has no biome: a snow cap that waits for a cold one is shown)
        if place_custom_in(&mut w, &rnd, tree, x, ty, Z0, true) {
            grew += 1;
        }
    }
    let mut blocks: Blocks = HashMap::new();
    let (x_lo, x_hi) = (xs[0] - PLATE, xs[xs.len() - 1] + PLATE);
    for x in x_lo..=x_hi {
        for z in Z0 - PLATE..=Z0 + PLATE {
            for y in ty - 1..ty + 64 {
                let id = w.get_block(x, y, z);
                if id != 0 {
                    blocks.insert((x, y, z), (id, w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    let mut sc = mesh(&blocks, ty - 1);
    sc.grew = grew;
    sc
}

/// The picture of the scene: the camera looks at its middle from `dist` blocks, `w x h` RGBA8 (row 0 on top).
pub fn rasterize(sc: &Scene, yaw: f32, pitch: f32, zoom: f32, w: usize, h: usize) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(1));
    let mut t = Target::new(w, h);
    let mid = [(sc.lo[0] + sc.hi[0]) * 0.5, sc.lo[1] + (sc.hi[1] - sc.lo[1]) * 0.42, (sc.lo[2] + sc.hi[2]) * 0.5];
    let aspect = w as f32 / h as f32;
    let (width, height) = (sc.hi[0] - sc.lo[0], sc.hi[1] - sc.lo[1]);
    let half_tan = 0.344; // tan(19 degrees): the orbit camera's field of view is 38
    let dist = ((width * 0.5 + 2.0) / (half_tan * aspect.min(1.6))).max((height * 0.5 + 2.0) / half_tan) * 0.95 / zoom.clamp(0.3, 5.0);
    let (mvp, _) = orbit_mvp(yaw, pitch, mid, dist, aspect);
    for q in &sc.quads {
        let col = q.rgb;
        let v: Vec<_> = q.p.iter().filter_map(|p| project_vertex(&mvp, &[p[0], p[1], p[2], col[0], col[1], col[2], 0.0, 0.0], w, h)).collect();
        if v.len() < 4 {
            continue;
        }
        let shade = |a: &[f32; 8]| Some([a[3], a[4], a[5], 1.0]);
        t.triangle([v[0], v[1], v[2]], true, false, &shade);
        t.triangle([v[0], v[2], v[3]], true, false, &shade);
    }
    debug_assert_eq!(t.rgba.len(), w * h * 4);
    t.rgba
}

/// The panel's state: the samples, the camera and the debounce.
pub struct TreePreview {
    pub seed: i64,
    pub scene: Scene,
    /// How many times the samples were grown (the tests watch it).
    pub grown: u32,
    /// What the samples show: the tree as JSON and the seed.
    shown: Option<(String, i64)>,
    /// "Another sample" was pressed: grow at the next `sync` without waiting.
    force: bool,
    /// A change waiting for its 150 ms: the tree, its JSON and when it was first seen.
    pending: Option<(CustomTree, String, f64)>,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    texture: Option<egui::TextureHandle>,
    /// What the texture shows: the generation, the camera and the size.
    drawn: Option<(u32, [u32; 3], (usize, usize))>,
}

impl Default for TreePreview {
    fn default() -> Self {
        Self { seed: 1, scene: Scene::default(), grown: 0, shown: None, force: false, pending: None, yaw: 0.35, pitch: 0.3, zoom: 1.0, texture: None, drawn: None }
    }
}

impl TreePreview {
    /// Brings the samples up to date with `tree` at time `now` (seconds). The first call grows at once; a later change waits until the value has
    /// rested for [`DEBOUNCE`]. Returns true while a change is still waiting (the caller repaints later).
    pub fn sync(&mut self, tree: &CustomTree, now: f64) -> bool {
        let key = serde_json::to_string(tree).unwrap_or_default();
        let want = (key.clone(), self.seed);
        if self.shown.is_none() || self.force {
            self.force = false;
            self.pending = None;
            self.grow(tree, key);
            return false;
        }
        if self.shown.as_ref() == Some(&want) {
            self.pending = None;
            return false;
        }
        let since = match &self.pending {
            Some((_, k, t)) if *k == key => *t,
            _ => now,
        };
        self.pending = Some((tree.clone(), key.clone(), since));
        if now - since >= DEBOUNCE {
            self.pending = None;
            self.grow(tree, key);
            false
        } else {
            true
        }
    }

    fn grow(&mut self, tree: &CustomTree, key: String) {
        self.scene = grow_scene(tree, self.seed, SAMPLES);
        self.shown = Some((key, self.seed));
        self.grown += 1;
    }

    /// New seeds for the samples (grown at the next `sync`, without waiting).
    pub fn reseed(&mut self) {
        self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407) & 0x7fff_ffff;
        self.force = true;
    }

    /// Draws the panel for `tree` (`Err`: why it cannot be shown).
    pub fn show(&mut self, ui: &mut egui::Ui, tree: Result<&CustomTree, String>) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        ui.horizontal(|ui| {
            if ui.button("Another sample").on_hover_text("Grow the sample trees again from new random numbers").clicked() {
                self.reseed();
            }
            ui.weak("drag to turn, scroll to zoom, double-click to reset");
        });
        let tree = match tree {
            Ok(t) => t,
            Err(e) => {
                ui.weak(format!("No preview: {e}"));
                return;
            }
        };
        if self.sync(tree, now) {
            ctx.request_repaint_after(std::time::Duration::from_millis((DEBOUNCE * 1000.0) as u64 / 2 + 10));
        }
        let width = ui.available_width().clamp(220.0, 520.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, (width * 0.6).clamp(150.0, 320.0)), egui::Sense::click_and_drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.008).clamp(-0.1, 1.4);
        }
        if resp.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom = (self.zoom * (scroll * 0.0015).exp()).clamp(0.3, 5.0);
            }
            // the wheel belongs to the preview while the pointer is on it: the page must not scroll under it
            ctx.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
        if resp.double_clicked() {
            (self.yaw, self.pitch, self.zoom) = (0.35, 0.3, 1.0);
        }
        let ppp = ctx.pixels_per_point().clamp(1.0, 2.0);
        let size = ((rect.width() * ppp) as usize, (rect.height() * ppp) as usize);
        let cam = [self.yaw.to_bits(), self.pitch.to_bits(), self.zoom.to_bits()];
        if self.drawn != Some((self.grown, cam, size)) || self.texture.is_none() {
            let rgba = rasterize(&self.scene, self.yaw, self.pitch, self.zoom, size.0, size.1);
            let image = egui::ColorImage::from_rgba_unmultiplied([size.0.max(1), size.1.max(1)], &rgba);
            match self.texture.as_mut() {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture("tree-preview", image, egui::TextureOptions::LINEAR)),
            }
            self.drawn = Some((self.grown, cam, size));
        }
        if let Some(t) = &self.texture {
            ui.painter_at(rect).image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        ui.painter_at(rect).rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(80)), egui::StrokeKind::Inside);
        if self.scene.grew < SAMPLES {
            ui.weak(format!("{} of {SAMPLES} samples found no room or ground to grow on.", SAMPLES - self.scene.grew));
        }
    }
}

/// The panel of the tree with this id, kept in egui's memory between frames.
pub fn panel(ui: &mut egui::Ui, id: egui::Id, tree: &serde_json::Value) {
    let state: Arc<Mutex<TreePreview>> = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(TreePreview::default()))).clone());
    // a tree the world refuses gets no preview (the world would not grow it): the first problem says why
    let parsed: Result<CustomTree, String> = serde_json::from_value::<CustomTree>(tree.clone()).map_err(|e| e.to_string()).and_then(|t| match t.problems().first() {
        Some((f, m)) => Err(format!("{f}: {m}")),
        None => Ok(t),
    });
    let guard = state.lock();
    if let Ok(mut p) = guard {
        p.show(ui, parsed.as_ref().map_err(String::clone));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::BACKGROUND;
    use mc_worldgen_config::TreeBase;

    #[test]
    fn every_base_grows_samples_with_logs_and_leaves() {
        for b in mc_worldgen_config::TreeBase::ALL {
            let sc = grow_scene(&CustomTree::new("t", b), 5, 3);
            assert!(sc.grew >= 1, "{b:?}: nothing grew");
            assert!(sc.logs + sc.leaves > 0 || b == TreeBase::HugeMushroom, "{b:?}");
            assert!(!sc.quads.is_empty(), "{b:?}");
        }
    }

    #[test]
    fn the_decorations_show_in_the_preview() {
        use mc_worldgen_config::{FallenLeaves, SnowDecor, SnowMode, TreeDecor, VineDecor};
        let plain = CustomTree::new("t", TreeBase::Spruce);
        let mut dec = plain.clone();
        dec.decor = Some(TreeDecor {
            snow: Some(SnowDecor { mode: SnowMode::Cold, chance: 1.0 }),
            fallen_leaves: Some(FallenLeaves::default()),
            vines: Some(VineDecor::default()),
            ..TreeDecor::default()
        });
        let (a, b) = (grow_scene(&plain, 5, 3), grow_scene(&dec, 5, 3));
        assert!(b.quads.len() > a.quads.len(), "{} against {}", b.quads.len(), a.quads.len());
        let white = |s: &Scene| s.quads.iter().filter(|q| q.rgb.iter().all(|c| *c > 0.85)).count();
        assert_eq!(white(&a), 0);
        assert!(white(&b) > 20, "the snow cap shows (a cold-only cap is drawn as if cold)");
    }

    #[test]
    fn the_same_seed_is_the_same_scene_and_another_seed_is_not() {
        let t = CustomTree::new("t", TreeBase::Shape);
        let (a, b, c) = (grow_scene(&t, 3, 3), grow_scene(&t, 3, 3), grow_scene(&t, 4, 3));
        assert_eq!(a.quads, b.quads);
        assert_ne!(a.quads, c.quads);
    }

    #[test]
    fn the_preview_regrows_after_the_debounce_and_not_before() {
        let mut p = TreePreview::default();
        let mut t = CustomTree::new("t", TreeBase::Shape);
        assert!(!p.sync(&t, 0.0));
        assert_eq!(p.grown, 1, "the first call grows at once");
        // unchanged: nothing
        assert!(!p.sync(&t, 1.0));
        assert_eq!(p.grown, 1);
        // a change waits for the debounce, and a further change restarts it
        t.height = Some([10, 12]);
        assert!(p.sync(&t, 2.0));
        assert!(p.sync(&t, 2.10));
        assert_eq!(p.grown, 1);
        t.height = Some([11, 13]);
        assert!(p.sync(&t, 2.20));
        assert!(p.sync(&t, 2.30), "the clock restarted with the new value");
        assert_eq!(p.grown, 1);
        assert!(!p.sync(&t, 2.40));
        assert_eq!(p.grown, 2);
        let tall = p.scene.hi[1];
        assert!(tall > 14.0, "{tall}");
        // another sample: the same tree, new seeds, grown without waiting
        let before = p.scene.quads.clone();
        p.reseed();
        assert!(!p.sync(&t, 3.0));
        assert_eq!(p.grown, 3);
        assert_ne!(p.scene.quads, before);
    }

    #[test]
    fn the_rasteriser_draws_the_trees_over_the_background() {
        let t = CustomTree::new("t", TreeBase::Shape);
        let sc = grow_scene(&t, 1, SAMPLES);
        let (w, h) = (160, 100);
        let px = rasterize(&sc, 0.35, 0.3, 1.0, w, h);
        assert_eq!(px.len(), w * h * 4);
        let bg = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]];
        let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
        assert_eq!(at(1, 1), bg, "the sky corner");
        let painted = (0..w * h).filter(|i| [px[i * 4], px[i * 4 + 1], px[i * 4 + 2]] != bg).count();
        assert!(painted > w * h / 6, "{painted} pixels of {}", w * h);
        // a green leaf pixel exists
        assert!((0..w * h).any(|i| px[i * 4 + 1] > px[i * 4] + 30 && px[i * 4 + 1] > px[i * 4 + 2] + 30));
    }

    #[test]
    fn the_panel_draws_headless_takes_the_wheel_and_declines_a_broken_tree() {
        let ctx = egui::Context::default();
        let mut p = TreePreview::default();
        let t = CustomTree::new("t", TreeBase::Oak);
        crate::ui_pages::test_frame(&ctx, |ui| p.show(ui, Ok(&t)));
        assert_eq!(p.grown, 1);
        assert!(p.texture.is_some() && p.scene.grew >= 1);
        let mut q = TreePreview::default();
        crate::ui_pages::test_frame(&ctx, |ui| q.show(ui, Err("bad".into())));
        assert_eq!(q.grown, 0);
        // a tree document that does not parse is declined by `panel` without growing anything
        let bad = serde_json::json!({"name": "x", "base": "nope"});
        crate::ui_pages::test_frame(&ctx, |ui| panel(ui, egui::Id::new("t"), &bad));
    }
}
