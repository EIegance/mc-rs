//! The live block preview of the Studio's editors (the custom tree editor, the feature builder): a few samples of the thing being edited, written
//! by a grower closure into a small flat world (a [`Stage`] with a grass plate, a pool, a cave floor or a cave ceiling), then drawn by the
//! software rasteriser of the entity turntable (`model3d`; the studio's Vulkan scene belongs to the 3D page's window, a handful of blocks do not
//! need it).
//!
//! The panel ([`Preview::show`]) re-grows the samples 150 ms after the last change of a value ("debounce": dragging a number does not grow the
//! samples per frame); "Another sample" picks new seeds. Drag turns the view, the wheel zooms (and is taken from the page, which would scroll
//! under it), double click resets. The editors' modules (`tree_preview.rs`, `feature_preview.rs`) only say how a sample is grown.

use std::collections::HashMap;

use mc_core::world::{ChunkSource, World};

use crate::model3d::{orbit_mvp, project_vertex, Target};

/// Seconds a value must rest before the samples are grown again.
pub const DEBOUNCE: f64 = 0.15;
/// The z of the row the samples stand in (and the x of its middle).
pub const Z0: i32 = 8;
/// Layers of air between the stage's floor and the cave ceiling.
pub const CEILING_UP: i32 = 48;
/// The thickness of the cave ceiling's rock (only its lowest layer is drawn).
const SLAB: i32 = 8;
/// Layers above the floor the scene reads by default (a grower raises [`Stage::top`] for taller things).
const TOP: i32 = 64;
/// The opacity of the water's faces.
const WATER_ALPHA: f32 = 0.45;

/// What the samples stand on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ground {
    /// A grass plate (the tree preview, a surface feature).
    #[default]
    Grass,
    /// A sand floor under this many layers of water.
    Water(i32),
    /// A stone floor (a cave floor feature).
    CaveFloor,
    /// A stone ceiling `CEILING_UP` layers above the floor, the samples hang from it (seen from below).
    CaveCeiling,
}

impl Ground {
    /// The camera's pitch limits: from above for a floor, from below for a ceiling.
    pub fn pitch_range(self) -> (f32, f32) {
        if self == Ground::CaveCeiling {
            (-1.4, 0.1)
        } else {
            (-0.1, 1.4)
        }
    }

    pub fn default_pitch(self) -> f32 {
        if self == Ground::CaveCeiling {
            -0.3
        } else {
            0.3
        }
    }
}

/// One visible face, its four corners and its colour (lit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub p: [[f32; 3]; 4],
    pub rgb: [f32; 3],
}

/// The grown samples: faces to draw and what the camera needs.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The opaque faces.
    pub quads: Vec<Quad>,
    /// The water's faces (drawn after the opaque ones, see-through).
    pub glass: Vec<Quad>,
    /// How many samples were asked for and how many grew (a tree that finds no room does not, a feature that builds no block does not).
    pub samples: usize,
    pub grew: usize,
    /// The box of the blocks: min and max corner.
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Logs and leaves in the scene.
    pub logs: usize,
    pub leaves: usize,
    pub ground: Ground,
}

/// The small world a grower writes into: a flat world whose ground under the box `x` x `z` (blocks, inclusive) is laid as `ground` says.
pub struct Stage {
    pub world: World,
    pub ground: Ground,
    /// The first layer of air above the floor (the plate is the layer under it).
    pub floor: i32,
    /// The highest layer the scene reads (floor grounds).
    pub top: i32,
    pub x: [i32; 2],
    pub z: [i32; 2],
}

fn is_water(id: i32) -> bool {
    id == 8 || id == 9
}

impl Stage {
    /// A flat world with the chunks round the box loaded and the ground laid.
    pub fn new(ground: Ground, x: [i32; 2], z: [i32; 2]) -> Stage {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::new_flat(1, "", false)));
        w.seed_unpinned(1);
        for cx in (x[0] >> 4) - 1..=(x[1] >> 4) + 1 {
            for cz in (z[0] >> 4) - 1..=(z[1] >> 4) + 1 {
                w.load_chunk(cx, cz);
            }
        }
        let (mx, mz) = ((x[0] + x[1]) / 2, (z[0] + z[1]) / 2);
        let mut floor = 0;
        while w.get_block(mx, floor, mz) != 0 && floor < 100 {
            floor += 1;
        }
        let mut st = Stage { world: w, ground, floor, top: floor + TOP, x, z };
        match ground {
            Ground::Grass => {}
            Ground::Water(depth) => st.lay(|st, bx, bz| {
                st.swap(bx, floor - 1, bz, 2, 12);
                for y in floor..floor + depth.max(1) {
                    st.swap(bx, y, bz, 0, 9);
                }
            }),
            Ground::CaveFloor => st.lay(|st, bx, bz| st.swap(bx, floor - 1, bz, 2, 1)),
            Ground::CaveCeiling => {
                let c = st.ceiling();
                st.lay(|st, bx, bz| {
                    for y in c..c + SLAB {
                        st.set(bx, y, bz, 1, 0);
                    }
                })
            }
        }
        st
    }

    fn lay(&mut self, mut f: impl FnMut(&mut Stage, i32, i32)) {
        for bx in self.x[0]..=self.x[1] {
            for bz in self.z[0]..=self.z[1] {
                f(self, bx, bz);
            }
        }
    }

    /// Replaces the block `from` at a cell by `to`.
    fn swap(&mut self, x: i32, y: i32, z: i32, from: i32, to: i32) {
        if self.get(x, y, z).0 == from {
            self.set(x, y, z, to, 0);
        }
    }

    /// The lowest layer of the cave ceiling's rock (`CaveCeiling`; the samples hang from the layer under it).
    pub fn ceiling(&self) -> i32 {
        self.floor + CEILING_UP
    }

    /// The block and metadata at a cell.
    pub fn get(&mut self, x: i32, y: i32, z: i32) -> (i32, i32) {
        (self.world.get_block(x, y, z), self.world.get_block_metadata(x, y, z))
    }

    /// Writes a block raw (no light, no neighbours, no callbacks), in a loaded chunk inside 0..256; false when it could not.
    pub fn set(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        if !(0..256).contains(&y) {
            return false;
        }
        match self.world.chunk_mut(x >> 4, z >> 4) {
            Some(c) => {
                c.set_block(x & 15, y, z & 15, id, meta, true);
                true
            }
            None => false,
        }
    }

    /// The y range the scene reads: the plate and the layers above it, or (ceiling) the air under the ceiling and its lowest rock layer.
    pub fn y_range(&self) -> (i32, i32) {
        match self.ground {
            Ground::CaveCeiling => (self.floor, self.ceiling()),
            _ => (self.floor - 1, self.top),
        }
    }

    /// Reads the blocks of the box and meshes them.
    pub fn into_scene(mut self, samples: usize, grew: usize) -> Scene {
        let (y_lo, y_hi) = self.y_range();
        let mut blocks: Blocks = HashMap::new();
        for x in self.x[0]..=self.x[1] {
            for z in self.z[0]..=self.z[1] {
                for y in y_lo..=y_hi {
                    let id = self.world.get_block(x, y, z);
                    if id != 0 {
                        blocks.insert((x, y, z), (id, self.world.get_block_metadata(x, y, z)));
                    }
                }
            }
        }
        let mut sc = mesh(&blocks, y_lo, y_hi);
        sc.samples = samples;
        sc.grew = grew;
        sc.ground = self.ground;
        sc
    }
}

pub(crate) type Blocks = HashMap<(i32, i32, i32), (i32, i32)>;

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ (z as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// The colour of a face of a block: `face` 0..6 is -x +x -y +y -z +z.
pub(crate) fn base_color(id: i32, meta: i32, face: usize) -> [f32; 3] {
    let species = meta & 3;
    match id {
        1 => [0.50, 0.50, 0.50],
        2 => {
            if face == 3 {
                [0.36, 0.62, 0.22]
            } else {
                [0.46, 0.35, 0.23]
            }
        }
        3 => [0.46, 0.35, 0.23],
        4 => [0.44, 0.44, 0.44],
        7 => [0.20, 0.20, 0.20],
        8 | 9 => [0.18, 0.36, 0.78],
        12 => [0.86, 0.81, 0.60],
        13 => [0.53, 0.50, 0.48],
        17 | 162 => {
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
        20 => [0.72, 0.84, 0.88],
        24 => [0.84, 0.79, 0.58],
        35 => [0.86, 0.86, 0.86],
        39 => [0.55, 0.42, 0.30],
        40 => [0.78, 0.18, 0.15],
        41 => [0.95, 0.82, 0.25],
        42 => [0.82, 0.82, 0.82],
        43 => [0.64, 0.64, 0.64],
        45 => [0.58, 0.30, 0.24],
        48 => [0.36, 0.50, 0.34],
        49 => [0.10, 0.08, 0.15],
        57 => [0.42, 0.84, 0.82],
        78 | 80 => [0.96, 0.98, 1.0],
        79 => [0.58, 0.72, 0.95],
        82 => [0.62, 0.64, 0.70],
        87 => [0.44, 0.20, 0.19],
        89 => [0.90, 0.78, 0.48],
        98 => [0.47, 0.47, 0.47],
        99 => [0.58, 0.43, 0.29],
        100 => [0.75, 0.15, 0.12],
        106 => [0.25, 0.50, 0.18],
        110 => [0.42, 0.34, 0.40],
        112 => [0.20, 0.10, 0.12],
        121 => [0.86, 0.86, 0.64],
        127 => [0.50, 0.30, 0.12],
        159 => [0.60, 0.42, 0.36],
        172 => [0.59, 0.36, 0.26],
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

/// The faces of the blocks that touch air (or the edge). An opaque block's face is hidden by an opaque neighbour only (seen through water); a
/// water face by any neighbour. The underside of the lowest layer `y_lo` (the plate) and the top of the highest `y_hi` (the ceiling) are left out.
pub(crate) fn mesh(blocks: &Blocks, y_lo: i32, y_hi: i32) -> Scene {
    let mut keys: Vec<&(i32, i32, i32)> = blocks.keys().collect();
    keys.sort();
    let mut sc = Scene { lo: [f32::MAX; 3], hi: [f32::MIN; 3], ..Scene::default() };
    for &&(x, y, z) in &keys {
        let (id, meta) = blocks[&(x, y, z)];
        match id {
            17 | 162 => sc.logs += 1,
            18 => sc.leaves += 1,
            _ => {}
        }
        let water = is_water(id);
        let jitter = if water { 1.0 } else { 0.94 + 0.12 * hash3(x, y, z) };
        for (f, d) in DIRS.iter().enumerate() {
            let hidden = match blocks.get(&(x + d.0, y + d.1, z + d.2)) {
                None => false,
                Some(&(n, _)) => water || !is_water(n),
            };
            if hidden || (f == 2 && y <= y_lo) || (f == 3 && y >= y_hi) {
                continue;
            }
            let c = base_color(id, meta, f);
            let k = FACE_SHADE[f] * jitter;
            let q = Quad { p: face_corners(x, y, z, f), rgb: [c[0] * k, c[1] * k, c[2] * k] };
            if water {
                sc.glass.push(q);
            } else {
                sc.quads.push(q);
            }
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

/// The picture of the scene: the camera looks at its middle, `w x h` RGBA8 (row 0 on top). The opaque faces first, then the water over them.
pub fn rasterize(sc: &Scene, yaw: f32, pitch: f32, zoom: f32, w: usize, h: usize) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(1));
    let mut t = Target::new(w, h);
    let mid = [(sc.lo[0] + sc.hi[0]) * 0.5, sc.lo[1] + (sc.hi[1] - sc.lo[1]) * 0.42, (sc.lo[2] + sc.hi[2]) * 0.5];
    let aspect = w as f32 / h as f32;
    let (width, height) = (sc.hi[0] - sc.lo[0], sc.hi[1] - sc.lo[1]);
    let half_tan = 0.344; // tan(19 degrees): the orbit camera's field of view is 38
    let dist = ((width * 0.5 + 2.0) / (half_tan * aspect.min(1.6))).max((height * 0.5 + 2.0) / half_tan) * 0.95 / zoom.clamp(0.3, 5.0);
    let (mvp, _) = orbit_mvp(yaw, pitch, mid, dist, aspect);
    for (list, glass) in [(&sc.quads, false), (&sc.glass, true)] {
        for q in list.iter() {
            let col = q.rgb;
            let v: Vec<_> = q.p.iter().filter_map(|p| project_vertex(&mvp, &[p[0], p[1], p[2], col[0], col[1], col[2], 0.0, 0.0], w, h)).collect();
            if v.len() < 4 {
                continue;
            }
            let alpha = if glass { WATER_ALPHA } else { 1.0 };
            let shade = move |a: &[f32; 8]| Some([a[3], a[4], a[5], alpha]);
            t.triangle([v[0], v[1], v[2]], !glass, glass, &shade);
            t.triangle([v[0], v[2], v[3]], !glass, glass, &shade);
        }
    }
    debug_assert_eq!(t.rgba.len(), w * h * 4);
    t.rgba
}

/// The panel's state: the samples, the camera and the debounce. The editor owns what is previewed: it passes a key (the definition as JSON,
/// whatever changes when the samples must change) and a grower that makes the scene from a seed.
pub struct Preview {
    pub seed: i64,
    pub scene: Scene,
    /// How many times the samples were grown (the tests watch it).
    pub grown: u32,
    /// What the samples show: the key and the seed.
    shown: Option<(String, i64)>,
    /// "Another sample" was pressed: grow at the next `sync` without waiting.
    force: bool,
    /// A change waiting for its 150 ms: its key and when it was first seen.
    pending: Option<(String, f64)>,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// The ground the camera's pitch was set for (a new ground resets it: a ceiling is seen from below).
    cam_ground: Option<Ground>,
    pub(crate) texture: Option<egui::TextureHandle>,
    /// What the texture shows: the generation, the camera and the size.
    drawn: Option<(u32, [u32; 3], (usize, usize))>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            seed: 1,
            scene: Scene::default(),
            grown: 0,
            shown: None,
            force: false,
            pending: None,
            yaw: 0.35,
            pitch: 0.3,
            zoom: 1.0,
            cam_ground: None,
            texture: None,
            drawn: None,
        }
    }
}

impl Preview {
    /// Brings the samples up to date with `key` at time `now` (seconds). The first call grows at once; a later change waits until the key has
    /// rested for [`DEBOUNCE`]. Returns true while a change is still waiting (the caller repaints later).
    pub fn sync(&mut self, key: &str, now: f64, grow: &mut dyn FnMut(i64) -> Scene) -> bool {
        if self.shown.is_none() || self.force {
            self.force = false;
            self.pending = None;
            self.grow(key, grow);
            return false;
        }
        if self.shown.as_ref().is_some_and(|(k, s)| k == key && *s == self.seed) {
            self.pending = None;
            return false;
        }
        let since = match &self.pending {
            Some((k, t)) if k == key => *t,
            _ => now,
        };
        self.pending = Some((key.to_string(), since));
        if now - since >= DEBOUNCE {
            self.pending = None;
            self.grow(key, grow);
            false
        } else {
            true
        }
    }

    fn grow(&mut self, key: &str, grow: &mut dyn FnMut(i64) -> Scene) {
        self.scene = grow(self.seed);
        self.shown = Some((key.to_string(), self.seed));
        self.grown += 1;
        if self.cam_ground != Some(self.scene.ground) {
            self.cam_ground = Some(self.scene.ground);
            self.pitch = self.scene.ground.default_pitch();
        }
    }

    /// New seeds for the samples (grown at the next `sync`, without waiting).
    pub fn reseed(&mut self) {
        self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407) & 0x7fff_ffff;
        self.force = true;
    }

    /// Draws the panel. `key` is the definition's key, or `Err`: why it cannot be shown; `grow` makes the scene from a seed; `missing` ends the
    /// line under the picture when some samples did not grow ("found no room ..."); `label` names the texture.
    pub fn show(&mut self, ui: &mut egui::Ui, label: &str, key: Result<String, String>, missing: &str, grow: &mut dyn FnMut(i64) -> Scene) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        ui.horizontal(|ui| {
            if ui.button("Another sample").on_hover_text("Grow the samples again from new random numbers").clicked() {
                self.reseed();
            }
            ui.weak("drag to turn, scroll to zoom, double-click to reset");
        });
        let key = match key {
            Ok(k) => k,
            Err(e) => {
                ui.weak(format!("No preview: {e}"));
                return;
            }
        };
        if self.sync(&key, now, grow) {
            ctx.request_repaint_after(std::time::Duration::from_millis((DEBOUNCE * 1000.0) as u64 / 2 + 10));
        }
        let width = ui.available_width().clamp(220.0, 520.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, (width * 0.6).clamp(150.0, 320.0)), egui::Sense::click_and_drag());
        let (p_lo, p_hi) = self.scene.ground.pitch_range();
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.008).clamp(p_lo, p_hi);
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
            (self.yaw, self.pitch, self.zoom) = (0.35, self.scene.ground.default_pitch(), 1.0);
        }
        let ppp = ctx.pixels_per_point().clamp(1.0, 2.0);
        let size = ((rect.width() * ppp) as usize, (rect.height() * ppp) as usize);
        let cam = [self.yaw.to_bits(), self.pitch.to_bits(), self.zoom.to_bits()];
        if self.drawn != Some((self.grown, cam, size)) || self.texture.is_none() {
            let rgba = rasterize(&self.scene, self.yaw, self.pitch, self.zoom, size.0, size.1);
            let image = egui::ColorImage::from_rgba_unmultiplied([size.0.max(1), size.1.max(1)], &rgba);
            match self.texture.as_mut() {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture(label, image, egui::TextureOptions::LINEAR)),
            }
            self.drawn = Some((self.grown, cam, size));
        }
        if let Some(t) = &self.texture {
            ui.painter_at(rect).image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        ui.painter_at(rect).rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(80)), egui::StrokeKind::Inside);
        if self.scene.grew < self.scene.samples {
            ui.weak(format!("{} of {} samples {missing}.", self.scene.samples - self.scene.grew, self.scene.samples));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::BACKGROUND;

    fn blocks(list: &[((i32, i32, i32), i32)]) -> Blocks {
        list.iter().map(|&(p, id)| (p, (id, 0))).collect()
    }

    #[test]
    fn shared_faces_are_hidden_and_water_shows_what_is_in_it() {
        // two stones side by side: 12 faces less the 2 they share
        let sc = mesh(&blocks(&[((0, 5, 0), 1), ((1, 5, 0), 1)]), 0, 100);
        assert_eq!((sc.quads.len(), sc.glass.len()), (10, 0));
        assert_eq!((sc.lo, sc.hi), ([0.0, 5.0, 0.0], [2.0, 6.0, 1.0]));
        // a stone in water: all 6 of its faces are drawn (seen through), the water's face against it is not
        let sc = mesh(&blocks(&[((0, 5, 0), 1), ((1, 5, 0), 9)]), 0, 100);
        assert_eq!((sc.quads.len(), sc.glass.len()), (6, 5));
        // the plate's underside and the ceiling's top are left out
        let sc = mesh(&blocks(&[((0, 0, 0), 2), ((0, 9, 0), 1)]), 0, 9);
        assert_eq!(sc.quads.len(), 10);
        assert!(sc.quads.iter().all(|q| !(q.p.iter().all(|p| p[1] == 0.0) || q.p.iter().all(|p| p[1] == 10.0))));
    }

    #[test]
    fn the_stage_lays_each_ground() {
        let st = Stage::new(Ground::Grass, [0, 15], [0, 15]);
        assert!(st.floor > 0);
        let mut st = Stage::new(Ground::Water(3), [0, 15], [0, 15]);
        let f = st.floor;
        assert_eq!(st.get(4, f - 1, 4).0, 12, "a sand floor");
        assert_eq!((st.get(4, f, 4).0, st.get(4, f + 2, 4).0, st.get(4, f + 3, 4).0), (9, 9, 0));
        assert_eq!(st.get(20, f, 4).0, 0, "no water outside the box");
        let mut st = Stage::new(Ground::CaveFloor, [0, 15], [0, 15]);
        let f = st.floor;
        assert_eq!(st.get(4, f - 1, 4).0, 1);
        let mut st = Stage::new(Ground::CaveCeiling, [0, 15], [0, 15]);
        let c = st.ceiling();
        assert_eq!((st.get(4, c - 1, 4).0, st.get(4, c, 4).0), (0, 1));
        // the ceiling scene is the rock's lowest layer only: no floor, the top faces left out (from below it is a flat roof)
        let sc = st.into_scene(1, 1);
        assert_eq!(sc.ground, Ground::CaveCeiling);
        assert_eq!((sc.lo[1], sc.hi[1]), (c as f32, c as f32 + 1.0));
        assert_eq!(sc.quads.len(), 16 * 16 + 4 * 16);
    }

    #[test]
    fn water_is_drawn_see_through_over_the_floor() {
        let mut st = Stage::new(Ground::Water(2), [0, 7], [0, 7]);
        let f = st.floor;
        st.set(3, f, 3, 1, 0);
        let sc = st.into_scene(1, 1);
        assert!(!sc.glass.is_empty());
        let (w, h) = (120, 90);
        let px = rasterize(&sc, 0.35, 1.2, 1.0, w, h);
        let mid = |p: &[u8]| [p[(h / 2 * w + w / 2) * 4], p[(h / 2 * w + w / 2) * 4 + 1], p[(h / 2 * w + w / 2) * 4 + 2]];
        let wet = mid(&px);
        // the same scene without its water: the middle pixel is sand, and the water tints it blue
        let dry = Scene { glass: Vec::new(), ..sc.clone() };
        let sand = mid(&rasterize(&dry, 0.35, 1.2, 1.0, w, h));
        assert_ne!(wet, sand);
        assert!(wet[2] as i32 - wet[0] as i32 > sand[2] as i32 - sand[0] as i32, "{wet:?} against {sand:?}");
        assert_ne!(wet, [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]]);
    }

    #[test]
    fn the_debounce_waits_for_the_key_to_rest_and_another_sample_does_not() {
        let mut p = Preview::default();
        let mut seeds = Vec::new();
        let mut grow = |s: i64| {
            seeds.push(s);
            Scene { ground: Ground::CaveCeiling, ..Scene::default() }
        };
        assert!(!p.sync("a", 0.0, &mut grow));
        assert_eq!(p.grown, 1);
        assert_eq!(p.pitch, Ground::CaveCeiling.default_pitch(), "a ceiling is seen from below");
        assert!(!p.sync("a", 1.0, &mut grow));
        assert!(p.sync("b", 2.0, &mut grow));
        assert!(p.sync("c", 2.1, &mut grow));
        assert!(p.sync("c", 2.2, &mut grow), "the clock restarted with the new key");
        assert_eq!(p.grown, 1);
        assert!(!p.sync("c", 2.26, &mut grow));
        assert_eq!(p.grown, 2);
        p.reseed();
        assert!(!p.sync("c", 2.27, &mut grow));
        assert_eq!(p.grown, 3);
        assert_eq!(seeds.len(), 3);
        assert_ne!(seeds[1], seeds[2]);
    }

    #[test]
    fn the_panel_draws_headless_and_declines_what_does_not_parse() {
        let ctx = egui::Context::default();
        let mut p = Preview::default();
        let mut grow = |_s: i64| {
            let st = Stage::new(Ground::Grass, [0, 7], [0, 7]);
            st.into_scene(3, 2)
        };
        crate::ui_pages::test_frame(&ctx, |ui| p.show(ui, "t", Ok("k".into()), "did not grow", &mut grow));
        assert_eq!(p.grown, 1);
        assert!(p.texture.is_some());
        let mut q = Preview::default();
        crate::ui_pages::test_frame(&ctx, |ui| q.show(ui, "t", Err("bad".into()), "", &mut grow));
        assert_eq!(q.grown, 0);
    }
}
