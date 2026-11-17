//! The entity turntable of the Entities page (ST follow-up): the base mob's model (`mc-model`, the same boxes and UV layout the game client
//! draws, in its neutral pose) with the variant's texture and size on a slowly turning platform. Drag to turn, scroll to zoom, double-click to
//! reset. It is drawn by a small software rasteriser into an egui texture (ST-VK: the studio has no OpenGL; a mob is a few hundred triangles).
//!
//! A floor of one-block squares shows the size: a variant at scale 2 stands two squares tall for each square of a scale 1 mob.

use std::collections::HashMap;
use std::sync::Arc;


use crate::camera::{look_at, mul, perspective, Mat4};

/// Floats per vertex: position, texture coordinate, normal.
const STRIDE_F: usize = 8;
/// Half the side of the floor in blocks.
const FLOOR: f32 = 4.0;
/// Radians per second.
const SPIN: f32 = 0.5;
/// Seconds without input before the platform turns again.
const IDLE: f64 = 2.0;
const FOV: f32 = 38.0;

/// A picture to wrap on the model: RGBA8, any size (the UV layout is relative).
#[derive(Clone)]
pub struct Skin {
    /// Changes whenever the pixels do.
    #[allow(dead_code)]
    pub key: String,
    pub size: (u32, u32),
    pub rgba: Arc<Vec<u8>>,
}

/// The flattened model of a base mob at a size.
pub struct MeshData {
    /// Interleaved position, texture coordinate, normal.
    pub verts: Vec<f32>,
    /// The vertices drawn opaque first, then the translucent shell (the slime's outer body).
    pub opaque: usize,
    pub shell: usize,
    /// The tallest point in blocks.
    pub height: f32,
}

/// The triangles of the base mob `base` (a key of `mc_content::entities::BASES`) at `scale` times the renderer's own scale; `None` for a mob
/// that has no model here.
pub fn build_mesh(base: &str, scale: f32) -> Option<MeshData> {
    let m = mc_model::model_for_base(base)?;
    let k = m.scale * scale;
    let body = mc_model::mesh::flatten(&m.parts, k);
    let shell = mc_model::mesh::flatten(&m.shell, k);
    let (_, hi) = mc_model::mesh::bounds(&body);
    let mut verts = Vec::with_capacity((body.len() + shell.len()) * STRIDE_F);
    for v in body.iter().chain(&shell) {
        verts.extend_from_slice(&v.pos);
        verts.extend_from_slice(&v.uv);
        verts.extend_from_slice(&v.normal);
    }
    Some(MeshData { verts, opaque: body.len(), shell: shell.len(), height: hi[1] })
}

/// What the camera looks at and how far away it is, for a mob `height` blocks tall at the zoom `zoom` (1 = the default).
pub fn framing(height: f32, zoom: f32) -> ([f32; 3], f32) {
    let h = height.max(1.2);
    ([0.0, h * 0.5, 0.0], (h * 1.9 + 1.2) / zoom.clamp(0.25, 4.0))
}

/// The view-projection of the orbit camera (yaw 0 sees the mob from behind, its front is -z; the platform turns by moving the eye).
pub fn orbit_mvp(yaw: f32, pitch: f32, target: [f32; 3], dist: f32, aspect: f32) -> (Mat4, [f32; 3]) {
    let eye = [target[0] + dist * pitch.cos() * yaw.sin(), target[1] + dist * pitch.sin(), target[2] + dist * pitch.cos() * yaw.cos()];
    let view = look_at(eye, target, [0.0, 1.0, 0.0]);
    let proj = perspective(FOV.to_radians(), aspect.max(0.1), 0.05, 200.0);
    (mul(&proj, &view), eye)
}

// ------------------------------------------------------------------ the software rasteriser

/// The picture's background (the dark slate of the old turntable).
pub(crate) const BACKGROUND: [u8; 4] = [41, 46, 56, 255];

pub(crate) struct Target {
    w: usize,
    h: usize,
    pub(crate) rgba: Vec<u8>,
    depth: Vec<f32>,
}

/// A vertex after the projection: pixel position, depth, 1/w and the attributes (uv, normal, model position) divided by w.
#[derive(Clone, Copy)]
pub(crate) struct Pv {
    x: f32,
    y: f32,
    z: f32,
    rw: f32,
    a: [f32; 8],
}

pub(crate) fn project_vertex(mvp: &Mat4, v: &[f32], w: usize, h: usize) -> Option<Pv> {
    let c = crate::camera::project(mvp, [v[0], v[1], v[2]]);
    if c[3] <= 1e-4 {
        return None;
    }
    let rw = 1.0 / c[3];
    let mut a = [0.0; 8];
    for (o, s) in a.iter_mut().zip(v) {
        *o = s * rw;
    }
    // position (v[0..3]) is kept in a[0..3], uv in a[3..5], normal in a[5..8]: the same order as the vertex
    Some(Pv { x: (c[0] * rw * 0.5 + 0.5) * w as f32, y: (0.5 - c[1] * rw * 0.5) * h as f32, z: c[2] * rw, rw, a })
}

impl Target {
    pub(crate) fn new(w: usize, h: usize) -> Self {
        Target { w, h, rgba: BACKGROUND.iter().copied().cycle().take(w * h * 4).collect(), depth: vec![f32::INFINITY; w * h] }
    }

    /// Fills one triangle; `shade` gets the perspective-correct vertex attributes (position, uv, normal) and returns the colour or `None` to discard.
    pub(crate) fn triangle(&mut self, p: [Pv; 3], write_depth: bool, blend: bool, shade: &dyn Fn(&[f32; 8]) -> Option<[f32; 4]>) {
        let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
        if area.abs() < 1e-6 {
            return;
        }
        let min_x = p.iter().map(|v| v.x).fold(f32::INFINITY, f32::min).floor().max(0.0) as usize;
        let max_x = (p.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max).ceil().min(self.w as f32 - 1.0)).max(0.0) as usize;
        let min_y = p.iter().map(|v| v.y).fold(f32::INFINITY, f32::min).floor().max(0.0) as usize;
        let max_y = (p.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max).ceil().min(self.h as f32 - 1.0)).max(0.0) as usize;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((p[1].x - px) * (p[2].y - py) - (p[2].x - px) * (p[1].y - py)) / area;
                let w1 = ((p[2].x - px) * (p[0].y - py) - (p[0].x - px) * (p[2].y - py)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * p[0].z + w1 * p[1].z + w2 * p[2].z;
                let i = y * self.w + x;
                if z >= self.depth[i] || !(-1.0..=1.0).contains(&z) {
                    continue;
                }
                let rw = w0 * p[0].rw + w1 * p[1].rw + w2 * p[2].rw;
                let mut a = [0.0f32; 8];
                for (k, o) in a.iter_mut().enumerate() {
                    *o = (w0 * p[0].a[k] + w1 * p[1].a[k] + w2 * p[2].a[k]) / rw;
                }
                let Some(c) = shade(&a) else { continue };
                if write_depth {
                    self.depth[i] = z;
                }
                let px = &mut self.rgba[i * 4..i * 4 + 4];
                if blend {
                    for (k, o) in px.iter_mut().take(3).enumerate() {
                        *o = (c[k] * c[3] * 255.0 + *o as f32 * (1.0 - c[3])).clamp(0.0, 255.0) as u8;
                    }
                } else {
                    for (k, o) in px.iter_mut().take(3).enumerate() {
                        *o = (c[k] * 255.0).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// A texel of the skin at a texture coordinate (nearest, clamped), as 0..1 floats.
fn sample(skin: &Skin, uv: [f32; 2]) -> [f32; 4] {
    let (w, h) = (skin.size.0.max(1) as usize, skin.size.1.max(1) as usize);
    let x = ((uv[0] * w as f32).floor().max(0.0) as usize).min(w - 1);
    let y = ((uv[1] * h as f32).floor().max(0.0) as usize).min(h - 1);
    let i = (y * w + x) * 4;
    match skin.rgba.get(i..i + 4) {
        Some(p) => [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, p[3] as f32 / 255.0],
        None => [1.0, 0.0, 1.0, 1.0],
    }
}

/// The floor's squares and the dark rim of the old shader, from the model position.
fn floor_color(pos: [f32; 3]) -> [f32; 4] {
    let chk = (pos[0].floor() + pos[2].floor()).rem_euclid(2.0);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let col = [lerp(0.30, 0.37, chk), lerp(0.33, 0.40, chk), lerp(0.37, 0.45, chk)];
    let e = ((pos[0].abs().max(pos[2].abs()) - 3.2) / 0.8).clamp(0.0, 1.0);
    let edge = e * e * (3.0 - 2.0 * e);
    [lerp(col[0], 0.16, edge), lerp(col[1], 0.18, edge), lerp(col[2], 0.22, edge), 1.0]
}

/// The mob's lighting of the old fragment shader: a key light from above and a fill from the left.
fn mob_color(skin: Option<&Skin>, uv: [f32; 2], n: [f32; 3]) -> Option<[f32; 4]> {
    let base = skin.map_or([0.72, 0.74, 0.78, 1.0], |s| sample(s, uv));
    if base[3] < 0.1 {
        return None;
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let dir = |d: [f32; 3]| {
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        (n[0] * d[0] + n[1] * d[1] + n[2] * d[2]).max(0.0) / l
    };
    let l = 0.52 + 0.30 * dir([0.35, 0.85, 0.45]) + 0.18 * dir([-0.6, 0.2, 0.7]);
    Some([base[0] * l, base[1] * l, base[2] * l, base[3]])
}

/// The turntable's picture: the floor, the mob, then its translucent shell, `w x h` RGBA8 with row 0 at the top.
pub fn rasterize(mvp: &Mat4, mesh: &MeshData, skin: Option<&Skin>, w: usize, h: usize) -> Vec<u8> {
    let mut t = Target::new(w.max(1), h.max(1));
    let (w, h) = (t.w, t.h);
    let f = FLOOR;
    let quad: [[f32; 3]; 6] = [[-f, 0.0, -f], [f, 0.0, -f], [f, 0.0, f], [-f, 0.0, -f], [f, 0.0, f], [-f, 0.0, f]];
    let floor: Vec<f32> = quad.iter().flat_map(|p| [p[0], p[1], p[2], 0.0, 0.0, 0.0, 1.0, 0.0]).collect();
    let mut tris = |verts: &[f32], from: usize, count: usize, write_depth: bool, blend: bool, floor_mode: bool| {
        for tri in verts.as_chunks::<{ STRIDE_F * 3 }>().0.iter().skip(from / 3).take(count / 3) {
            let pv: Vec<Pv> = tri.as_slice().as_chunks::<STRIDE_F>().0.iter().filter_map(|v| project_vertex(mvp, v, w, h)).collect();
            let Ok(p) = <[Pv; 3]>::try_from(pv) else { continue };
            if floor_mode {
                t.triangle(p, write_depth, blend, &|a| Some(floor_color([a[0], a[1], a[2]])));
            } else {
                t.triangle(p, write_depth, blend, &|a| mob_color(skin, [a[3], a[4]], [a[5], a[6], a[7]]));
            }
        }
    };
    tris(&floor, 0, 6, true, false, true);
    tris(&mesh.verts, 0, mesh.opaque, true, false, false);
    tris(&mesh.verts, mesh.opaque, mesh.shell, false, true, false);
    t.rgba
}

// ------------------------------------------------------------------ the widget

/// The turntable: the camera, the input and the picture of the mob, drawn by the software rasteriser above into an egui texture.
pub struct Turntable {
    mesh: MeshData,
    texture: Option<egui::TextureHandle>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// The time of the last drag or scroll.
    touched: f64,
    /// What the mesh was made for: base, scale bits.
    mesh_for: Option<(String, u32)>,
    height: f32,
    skin: Option<Skin>,
    /// The vanilla textures read from the client jar, by path (`None`: the jar or the file is not there).
    vanilla: HashMap<String, Option<Skin>>,
}

impl Default for Turntable {
    fn default() -> Self {
        Self {
            mesh: MeshData { verts: Vec::new(), opaque: 0, shell: 0, height: 2.0 },
            texture: None,
            yaw: std::f32::consts::PI + 0.6,
            pitch: 0.28,
            zoom: 1.0,
            touched: -1000.0,
            mesh_for: None,
            height: 2.0,
            skin: None,
            vanilla: HashMap::new(),
        }
    }
}

impl Turntable {
    /// The vanilla texture of a base mob from the user's own jar, cached.
    fn vanilla_skin(&mut self, path: &str) -> Option<Skin> {
        self.vanilla
            .entry(path.to_string())
            .or_insert_with(|| {
                let jar = crate::atlas3d::find_jar()?;
                let (w, h, rgba) = crate::atlas3d::jar_png(&jar, path)?;
                Some(Skin { key: format!("vanilla:{path}"), size: (w as u32, h as u32), rgba: Arc::new(rgba) })
            })
            .clone()
    }

    /// Draws the turntable of `base` at `scale` with `skin` (or the base mob's own texture when there is none and the jar is found).
    /// Returns false, drawing nothing, for a mob without a model here.
    pub fn show(&mut self, ui: &mut egui::Ui, base: &mc_content::entities::Base, scale: f32, skin: Option<Skin>) -> bool {
        let want = (base.key.to_string(), scale.to_bits());
        if !mc_model::SUPPORTED.contains(&base.key) {
            return false;
        }
        let skin = skin.or_else(|| self.vanilla_skin(base.texture));
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let width = ui.available_width().clamp(200.0, 460.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, (width * 0.8).clamp(200.0, 340.0)), egui::Sense::click_and_drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.008).clamp(-0.2, 1.3);
            self.touched = now;
        }
        if resp.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom = (self.zoom * (scroll * 0.0015).exp()).clamp(0.25, 4.0);
                self.touched = now;
            }
        }
        if resp.double_clicked() {
            self.zoom = 1.0;
            self.pitch = 0.28;
            self.touched = -1000.0;
        }
        if now - self.touched > IDLE && !resp.dragged() {
            self.yaw = (self.yaw + dt * SPIN) % std::f32::consts::TAU;
        }
        ctx.request_repaint();
        if self.mesh_for.as_ref() != Some(&want) {
            if let Some(m) = build_mesh(base.key, scale) {
                self.height = m.height;
                self.mesh = m;
                self.mesh_for = Some(want);
            }
        }
        self.skin = skin;
        // the picture, at the screen's pixel density (at most 2x: the rasteriser is on the CPU)
        let ppp = ctx.pixels_per_point().clamp(1.0, 2.0);
        let (w, h) = ((rect.width() * ppp) as usize, (rect.height() * ppp) as usize);
        let (target, dist) = framing(self.height, self.zoom);
        let mvp = orbit_mvp(self.yaw, self.pitch, target, dist, rect.width() / rect.height()).0;
        let rgba = rasterize(&mvp, &self.mesh, self.skin.as_ref(), w, h);
        let image = egui::ColorImage::from_rgba_unmultiplied([w.max(1), h.max(1)], &rgba);
        match self.texture.as_mut() {
            Some(t) => t.set(image, egui::TextureOptions::LINEAR),
            None => self.texture = Some(ctx.load_texture("turntable", image, egui::TextureOptions::LINEAR)),
        }
        if let Some(t) = &self.texture {
            ui.painter_at(rect).image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        ui.painter_at(rect).rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(80)), egui::StrokeKind::Inside);
        ui.weak(format!("{:.2} blocks tall; the floor squares are one block. Drag to turn, scroll to zoom, double-click to reset.", self.height));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_bases_have_a_mesh_and_the_others_do_not() {
        for key in mc_model::SUPPORTED {
            let m = build_mesh(key, 1.0).unwrap_or_else(|| panic!("{key}"));
            assert_eq!(m.verts.len(), (m.opaque + m.shell) * STRIDE_F, "{key}");
            assert!(m.height > 0.3 && m.height < 4.0, "{key}: {}", m.height);
        }
        assert!(build_mesh("blaze", 1.0).is_none() && build_mesh("iron_golem", 1.0).is_none());
        // every key of the Studio's list that claims a model has one
        for b in mc_content::entities::BASES.iter() {
            assert_eq!(build_mesh(b.key, 1.0).is_some(), mc_model::SUPPORTED.contains(&b.key), "{}", b.key);
        }
    }

    #[test]
    fn the_variants_scale_scales_the_model_about_its_feet() {
        let a = build_mesh("zombie", 1.0).unwrap();
        let b = build_mesh("zombie", 2.0).unwrap();
        // the feet stay on the floor (the 0.0078 lift scales with it), the head is twice as high
        assert!((b.height / a.height - 2.0).abs() < 1e-4);
        assert_eq!(a.verts.len(), b.verts.len());
        // the slime has a translucent shell after its opaque inner body
        let s = build_mesh("slime", 1.0).unwrap();
        assert!(s.shell > 0 && s.opaque > s.shell);
    }

    #[test]
    fn the_camera_looks_at_the_middle_of_the_mob_and_the_default_view_sees_all_of_it() {
        let (target, dist) = framing(2.0, 1.0);
        assert_eq!(target, [0.0, 1.0, 0.0]);
        let (mvp, eye) = orbit_mvp(0.6, 0.28, target, dist, 1.25);
        // the eye is `dist` from the target
        let d = ((eye[0] - target[0]).powi(2) + (eye[1] - target[1]).powi(2) + (eye[2] - target[2]).powi(2)).sqrt();
        assert!((d - dist).abs() < 1e-3);
        // the head top and the feet are inside the picture
        for p in [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0]] {
            let c = crate::camera::project(&mvp, p);
            let (x, y) = (c[0] / c[3], c[1] / c[3]);
            assert!(c[3] > 0.0 && x.abs() < 1.0 && y.abs() < 1.0, "{p:?} -> {x} {y}");
        }
        // zooming in brings the eye closer, and a taller mob backs it off
        assert!(framing(2.0, 2.0).1 < dist && framing(4.0, 1.0).1 > dist);
    }

    #[test]
    fn the_widget_draws_headless_for_a_model_and_declines_a_mob_without_one() {
        let ctx = egui::Context::default();
        let mut t = Turntable::default();
        let zombie = mc_content::entities::base("zombie").unwrap();
        let blaze = mc_content::entities::base("blaze").unwrap();
        let mut drawn = (false, true);
        crate::ui_pages::test_frame(&ctx, |ui| {
            drawn.0 = t.show(ui, zombie, 1.0, Some(Skin { key: "t".into(), size: (2, 2), rgba: Arc::new(vec![255; 16]) }));
            drawn.1 = t.show(ui, blaze, 1.0, None);
        });
        assert_eq!(drawn, (true, false));
        assert!(t.mesh.opaque > 0);
    }

    #[test]
    fn the_rasteriser_draws_the_mob_over_a_floor_on_a_background() {
        let m = build_mesh("zombie", 1.0).unwrap();
        let (target, dist) = framing(m.height, 1.0);
        let (mvp, _) = orbit_mvp(0.6, 0.28, target, dist, 1.25);
        let (w, h) = (200, 160);
        let green = Skin { key: "g".into(), size: (1, 1), rgba: Arc::new(vec![0, 255, 0, 255]) };
        let px = rasterize(&mvp, &m, Some(&green), w, h);
        assert_eq!(px.len(), w * h * 4);
        let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
        // the top corner is the background, the middle is the (green, lit) mob, the lower part has the floor's squares
        assert_eq!(at(2, 2), [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]]);
        let mob = at(w / 2, h / 2 - 10);
        assert!(mob[1] > 80 && mob[1] > mob[0] && mob[1] > mob[2], "{mob:?}");
        let floor = at(w / 2, h - 6);
        assert!(floor != [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]] && floor[1] < 130, "{floor:?}");
        // no skin: the mob is grey
        let grey = rasterize(&mvp, &m, None, w, h);
        let g = [grey[((h / 2 - 10) * w + w / 2) * 4], grey[((h / 2 - 10) * w + w / 2) * 4 + 1]];
        assert!((g[0] as i32 - g[1] as i32).abs() < 30);
        // a camera behind the mob's plane draws nothing but the background
        let mut empty = MeshData { verts: Vec::new(), opaque: 0, shell: 0, height: 1.0 };
        empty.verts.clear();
        let none = rasterize(&[0.0; 16], &empty, None, 8, 8);
        assert!(none.chunks(4).all(|c| c == BACKGROUND));
    }
}
