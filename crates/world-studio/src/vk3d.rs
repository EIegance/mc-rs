//! The 3D preview's renderer glue (ST-VK, replaces the OpenGL viewer `gl3d`): the meshes of `mesh.rs` are queued to a Vulkan scene (`render_vk::studio`), which
//! the window's host draws when it meets this view's paint callback in egui's output.
//!
//! The UI thread owns a [`Renderer`]: it queues what the mesher made (a chunk's meshes, a keep-only-this-area order, the atlas, the far field's levels, the x-ray
//! volume's bricks) in the scene's inbox ([`render_vk::studio::SceneQueue`]); the host takes it on the next frame. Every look feature is a field of [`ViewLook`].
//! The frame's camera and look travel in [`FrameParams`], converted to the host's plain [`SceneParams`] by [`FrameParams::scene`].

use std::collections::HashMap;
use std::sync::Arc;

use render_vk::studio::{self, AtlasUpload, FarParams, FarUpload, QueueItem, SceneParams, SceneQueue, SceneStats, VolumeChunk, VolumeSetup, XrayParams};

use crate::camera::{Camera, Mat4};
use crate::mesh::Vertex;

// ------------------------------------------------------------------ the look

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aa {
    Off,
    /// One fullscreen pass over the finished picture (the default).
    Fxaa,
    /// Kept as a setting of the old viewer; the Vulkan viewer draws it as FXAA.
    Taa,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outline {
    Off,
    /// Only in the isometric view (the diorama look; the builder's slice reads clearly).
    Iso,
    Always,
}

/// What the 3D view looks like. The UI wires these to checkboxes; the defaults are the finished look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewLook {
    pub aa: Aa,
    /// Mip chains on the block textures (off = the old nearest filter, a blocky shimmer at a distance).
    pub mips: bool,
    /// Anisotropic filtering level (1 = off; clamped to what the GPU offers).
    pub aniso: f32,
    /// Haze toward the sky colour with distance.
    pub fog: bool,
    /// A gradient sky instead of a flat colour.
    pub sky: bool,
    /// Warm / cool tint by the face's direction to a soft sun.
    pub sun: bool,
    /// Mild contrast, saturation and vignette.
    pub grade: bool,
    pub outline: Outline,
    /// The ore view as one fresnel ghost layer with the ores on top (off = the old stack of see-through faces).
    pub ore_ghost: bool,
    /// The cave x-ray: the terrain as a ghost with the cave volumes (air, fluids, ores) ray-marched through it.
    pub xray: bool,
    /// The far field beyond the preview area: 0 off, 1 about 1 km, 2 about 2 km, 3 about 4 km of heightfield.
    pub far: u8,
    /// The far terrain switch (LOD): off = no far field at all (no work, no meshes, no draw), whatever `far` says. Off by default (Studio 2026-11-16).
    pub far_lod: bool,
}

impl Default for ViewLook {
    fn default() -> Self {
        Self { aa: Aa::Fxaa, mips: true, aniso: 8.0, fog: true, sky: true, sun: true, grade: true, outline: Outline::Iso, ore_ghost: true, xray: false, far: 2, far_lod: false }
    }
}

impl ViewLook {
    /// Everything off: the plainest picture (for A/B pictures and timings).
    pub fn off() -> Self {
        Self { aa: Aa::Off, mips: false, aniso: 1.0, fog: false, sky: false, sun: false, grade: false, outline: Outline::Off, ore_ghost: false, xray: false, far: 0, far_lod: false }
    }

    /// The far field's levels the view asks for: 0 while the far terrain switch is off.
    pub fn far_levels(&self) -> u8 {
        if self.far_lod { self.far } else { 0 }
    }

    /// Applies one `key=value` of the screenshot hook's spec (`aa=off|fxaa|taa`, `fog=0`, `outline=always`, `look=off`, `xray=1`, `far=2` ...).
    pub fn apply_kv(&mut self, k: &str, v: &str) {
        let on = v != "0" && v != "off";
        match k {
            "look" => {
                if v == "off" {
                    *self = Self::off();
                } else if v == "on" {
                    *self = Self::default();
                }
            }
            "aa" => {
                self.aa = match v {
                    "off" | "0" => Aa::Off,
                    "taa" => Aa::Taa,
                    _ => Aa::Fxaa,
                }
            }
            "mips" => self.mips = on,
            "aniso" => self.aniso = v.parse().unwrap_or(8.0),
            "fog" => self.fog = on,
            "sky" => self.sky = on,
            "sun" => self.sun = on,
            "grade" => self.grade = on,
            "outline" => {
                self.outline = match v {
                    "off" | "0" => Outline::Off,
                    "always" | "all" => Outline::Always,
                    _ => Outline::Iso,
                }
            }
            "ghost" => self.ore_ghost = on,
            "xray" => self.xray = on,
            "far" => self.far = v.parse::<u8>().unwrap_or(if on { 2 } else { 0 }).min(3),
            "lod" => self.far_lod = on,
            _ => {}
        }
    }

    /// The flags the Vulkan host needs; the outline is resolved against the projection.
    pub fn flags(&self, ortho: bool) -> studio::Look {
        studio::Look {
            fxaa: self.aa != Aa::Off,
            mips: self.mips,
            aniso: self.aniso,
            fog: self.fog,
            sky: self.sky,
            sun: self.sun,
            grade: self.grade,
            outline: match self.outline {
                Outline::Off => false,
                Outline::Iso => ortho,
                Outline::Always => true,
            },
            ore_ghost: self.ore_ghost,
        }
    }
}

// ------------------------------------------------------------------ the queue

/// The lowest and highest vertex row in blocks of the vertices of a chunk (what the mesher reports as `y_range`).
pub type YRange = (f32, f32);

pub enum Upload {
    /// A chunk's new meshes (empty vectors remove its buffers) and their row range.
    Chunk { cx: i32, cz: i32, opaque: Vec<Vertex>, trans: Vec<Vertex>, y_range: YRange },
    /// Keep only the chunks of this rectangle `(x0, z0, x1, z1)`.
    Keep(i32, i32, i32, i32),
}

/// The meshes' bytes: `Vertex` is `repr(C)`, 16 bytes, no padding bytes (all fields are initialised).
pub fn bytes_of(v: &[Vertex]) -> Vec<u8> {
    // SAFETY: a plain-data slice viewed as bytes
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }.to_vec()
}

/// What an egui paint callback carries to the Vulkan host: the view's scene inbox and the frame's camera.
pub struct ViewCallback {
    /// Unique per renderer (the host names the view's image with it).
    pub id: u64,
    pub queue: Arc<SceneQueue>,
    pub params: SceneParams,
}

/// The renderer's state on the UI thread.
pub struct Renderer {
    queue: Arc<SceneQueue>,
    /// The row range of every resident chunk (for the camera framing, E6).
    bounds: HashMap<(i32, i32), YRange>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

/// What a frame needs besides the queue.
#[derive(Clone, Copy, PartialEq)]
pub struct FrameParams {
    /// The view-projection of the camera (OpenGL convention).
    pub mvp: Mat4,
    /// Block coordinates of the region's corner (render space origin).
    pub anchor: (i32, i32),
    /// The eye in render space.
    pub eye: [f32; 3],
    pub look: ViewLook,
    pub ortho: bool,
    /// The perspective clip planes (the orthographic view's too, for the outline).
    pub near_far: (f32, f32),
    /// Fog `(start, end)` in blocks from the eye.
    pub fog: Option<(f32, f32)>,
    /// The ore view: its see-through faces are the ghost layer.
    pub ore_view: bool,
    /// The x-ray views have a dark sky.
    pub dark: bool,
    /// The far field of the frame (the view fills it in when `look.far` asks for it).
    pub far: Option<FarParams>,
    /// ATM-5: the previewed biome atmosphere's haze (the Atmosphere page's view fills it in).
    pub atmos_fog: Option<render_vk::studio::AtmosFog>,
    /// ATM-5: how dark the picture is (0 = day, the Studio's own look).
    pub darkness: f32,
}

impl FrameParams {
    /// The frame of `cam`; the perspective far plane is at least `far_min` blocks away (the far field reaches that far).
    pub fn with_far(cam: &Camera, aspect: f32, anchor: (i32, i32), look: ViewLook, ore_view: bool, dark: bool, far_min: f32) -> Self {
        let ortho = cam.mode == crate::camera::CamMode::Iso;
        let near_far = if ortho {
            (200.0, 4000.0)
        } else {
            let (n, f) = cam.clip_planes();
            (n, f.max(far_min))
        };
        let (eye, _, _) = cam.view();
        Self { mvp: cam.mvp_far(aspect, far_min), anchor, eye, look, ortho, near_far, fog: cam.fog_range(), ore_view, dark, far: None, atmos_fog: None, darkness: 0.0 }
    }

    /// The host's plain parameters.
    pub fn scene(&self) -> SceneParams {
        let flat_sky = if self.dark { [22.0 / 255.0, 26.0 / 255.0, 34.0 / 255.0] } else { [138.0 / 255.0, 178.0 / 255.0, 226.0 / 255.0] };
        SceneParams {
            mvp: self.mvp,
            anchor: self.anchor,
            eye: self.eye,
            ortho: self.ortho,
            near_far: self.near_far,
            fog: self.fog,
            look: self.look.flags(self.ortho),
            ore_view: self.ore_view,
            dark: self.dark,
            flat_sky,
            far: self.far,
            xray: self.look.xray.then(XrayParams::default),
            atmos_fog: self.atmos_fog,
            darkness: self.darkness,
            particles: None,
        }
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self { queue: SceneQueue::new(), bounds: HashMap::new() }
    }

    pub fn queue(&mut self, u: Upload) {
        match u {
            Upload::Chunk { cx, cz, opaque, trans, y_range } => {
                if opaque.is_empty() && trans.is_empty() {
                    self.bounds.remove(&(cx, cz));
                } else {
                    self.bounds.insert((cx, cz), y_range);
                }
                self.queue.push(QueueItem::Chunk { cx, cz, opaque: bytes_of(&opaque), trans: bytes_of(&trans), y_range });
            }
            Upload::Keep(x0, z0, x1, z1) => {
                self.bounds.retain(|k, _| k.0 >= x0 && k.0 <= x1 && k.1 >= z0 && k.1 <= z1);
                self.queue.push(QueueItem::Keep(x0, z0, x1, z1));
            }
        }
    }

    /// Builds the mip chains of the atlas (RGBA8, `ATLAS` square) and queues them for the next draw.
    pub fn set_atlas(&self, rgba: Arc<Vec<u8>>) {
        let levels = crate::atlas3d::build_mips(&rgba);
        self.queue.set_atlas(AtlasUpload { tile: crate::atlas3d::TILE as u32, layers: (crate::atlas3d::GRID * crate::atlas3d::GRID) as u32, levels: Arc::new(levels) });
    }

    /// The x-ray volume covers `n x n` chunks from `(cx0, cz0)`, `y_bricks` brick rows tall.
    pub fn setup_volume(&self, cx0: i32, cz0: i32, n: i32, y_bricks: u32) {
        self.queue.push(QueueItem::Volume(VolumeSetup { cx0, cz0, n: n.max(1) as u32, y_bricks: y_bricks.max(1) }));
    }

    pub fn volume_chunk(&self, cx: i32, cz: i32, bricks: Vec<(u32, Vec<u8>)>) {
        self.queue.push(QueueItem::VolumeChunk(VolumeChunk { cx, cz, bricks }));
    }

    pub fn push_far(&self, f: FarUpload) {
        self.queue.push_far(f);
    }

    pub fn clear_far(&self) {
        self.queue.clear_far();
    }

    pub fn pending(&self) -> usize {
        self.queue.pending()
    }

    /// The lowest and highest row of everything queued so far (E6), or `None` while the view is empty.
    pub fn y_range(&self) -> Option<YRange> {
        self.bounds.values().copied().reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// The scene wants more frames (uploads are still pending).
    pub fn wants_repaint(&self) -> bool {
        self.queue.wants_repaint()
    }

    /// What the host reported of the last frame (chunks drawn and resident, triangles, an error).
    pub fn stats(&self) -> SceneStats {
        self.queue.stats()
    }

    /// The egui paint callback for `rect`: the host draws the view there (a plain view, no particles).
    #[cfg(test)]
    pub fn callback(&self, rect: egui::Rect, params: FrameParams) -> egui::PaintCallback {
        self.callback_with(rect, params, None)
    }

    /// [`Renderer::callback`] with the previewed biome atmosphere's particles (ATM-5), drawn over the scene by the game's particle pass.
    pub fn callback_with(&self, rect: egui::Rect, params: FrameParams, particles: Option<Arc<render_vk::studio::StudioParticles>>) -> egui::PaintCallback {
        let mut scene = params.scene();
        scene.particles = particles;
        egui::PaintCallback { rect, callback: Arc::new(ViewCallback { id: self.queue.id(), queue: self.queue.clone(), params: scene }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_spec_keys_set_the_look() {
        let mut l = ViewLook::default();
        assert!(!l.far_lod, "the far terrain is off by default");
        assert_eq!(l.aa, Aa::Fxaa);
        l.apply_kv("aa", "taa");
        l.apply_kv("fog", "0");
        l.apply_kv("outline", "always");
        l.apply_kv("xray", "1");
        l.apply_kv("far", "3");
        assert_eq!((l.aa, l.fog, l.outline, l.xray, l.far), (Aa::Taa, false, Outline::Always, true, 3));
        l.apply_kv("far", "9");
        assert_eq!(l.far, 3, "the far field has three settings");
        l.apply_kv("look", "off");
        assert_eq!(l, ViewLook::off());
        l.apply_kv("lod", "1");
        assert!(l.far_lod);
        l.apply_kv("lod", "0");
        assert!(!l.far_lod && l.far_levels() == 0, "the switch wins over the distance");
    }

    #[test]
    fn the_look_resolves_to_the_hosts_flags() {
        let l = ViewLook::default();
        // the outline of the default look is for the isometric view only
        assert!(!l.flags(false).outline && l.flags(true).outline);
        let always = ViewLook { outline: Outline::Always, ..l };
        assert!(always.flags(false).outline);
        // TAA is drawn as FXAA, off is off
        assert!(ViewLook { aa: Aa::Taa, ..l }.flags(false).fxaa);
        assert!(!ViewLook { aa: Aa::Off, ..l }.flags(false).fxaa);
        let f = l.flags(false);
        assert_eq!((f.mips, f.aniso, f.fog, f.sky, f.sun, f.grade, f.ore_ghost), (true, 8.0, true, true, true, true, true));
    }

    #[test]
    fn the_x_ray_look_asks_the_host_for_the_volume_and_the_dark_views_get_a_dark_sky() {
        let cam = Camera::framing(crate::camera::CamMode::Orbit, 256.0);
        let mut p = FrameParams::with_far(&cam, 1.5, (32, -16), ViewLook::default(), false, false, 0.0);
        assert!(p.scene().xray.is_none());
        assert_eq!(p.scene().anchor, (32, -16));
        p.look.xray = true;
        assert!(p.scene().xray.is_some());
        let day = p.scene().flat_sky;
        p.dark = true;
        let night = p.scene().flat_sky;
        assert!(night[0] < day[0] && night[2] < day[2]);
    }

    #[test]
    fn queued_chunks_track_their_row_range_for_the_camera() {
        let mut r = Renderer::new();
        assert_eq!(r.y_range(), None);
        let v = Vertex::default();
        r.queue(Upload::Chunk { cx: 0, cz: 0, opaque: vec![v; 6], trans: Vec::new(), y_range: (10.0, 40.0) });
        r.queue(Upload::Chunk { cx: 5, cz: 5, opaque: vec![v; 6], trans: Vec::new(), y_range: (4.0, 90.0) });
        assert_eq!(r.y_range(), Some((4.0, 90.0)));
        assert_eq!(r.pending(), 2);
        // an empty chunk forgets its range; keeping a rectangle drops the rest
        r.queue(Upload::Chunk { cx: 5, cz: 5, opaque: Vec::new(), trans: Vec::new(), y_range: (0.0, 0.0) });
        assert_eq!(r.y_range(), Some((10.0, 40.0)));
        r.queue(Upload::Keep(1, 1, 3, 3));
        assert_eq!(r.y_range(), None);
        // 16 bytes a vertex
        assert_eq!(bytes_of(&[v; 6]).len(), 96);
    }
}
