//! The World Studio's Vulkan host (ST-VK, `docs/extensions/worldgen/PRESETS-2.md` 6.3): the pieces that let the studio draw its whole window on Vulkan.
//!
//! * [`ui`]: an egui painter (meshes, textures, scissor) that records into the frame's colour target.
//! * [`scene`]: the 3D preview's terrain. Chunk meshes of 16-byte vertices live in big storage-buffer arenas ([`arena`]); a compute shader culls the chunks against
//!   the view frustum and appends the indirect draws of the visible ones; the see-through layer is drawn back to front; the sky, fog, ghost layer of the ore
//!   view and the finishing pass (FXAA, outline, grade) follow the GL viewer this replaces.
//! * [`far`]: the far field, a clipmap heightfield of up to four levels fed with heights and top colours (nothing is meshed).
//! * [`xray`]: the cave x-ray, a sparse brick volume of 8-bit classes ray-marched in a fragment shader.
//! * [`host::StudioGpu`]: the `FrameClient` the studio registers with the renderer. Per frame the UI thread hands it a [`FrameWork`] (egui's output converted to
//!   plain data and the 3D views to draw); the host renders every view into its own image, then the egui pass, which shows the views as textured quads.
//!
//! Generation stays on the CPU and exact; the GPU only draws. The data crosses over in the plain types below, so this crate needs no egui.

pub mod arena;
pub mod far;
pub mod host;
pub mod pipes;
pub mod proj;
pub mod scene;
pub mod ui;
pub mod util;
pub mod xray;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub use host::StudioGpu;

// ------------------------------------------------------------------ the UI

/// One vertex of egui's meshes (epaint's layout: position and texture coordinate in points, premultiplied sRGBA bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// A draw of the frame's index buffer with one texture and clip rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiDraw {
    /// `[x0, y0, x1, y1]` in points.
    pub clip: [f32; 4],
    pub texture: u64,
    pub index_start: u32,
    pub index_count: u32,
}

/// A texture set or patched by egui (RGBA8, premultiplied).
#[derive(Clone, Debug)]
pub struct TexSet {
    pub id: u64,
    /// The top-left of a patch; `None`: the whole texture is replaced.
    pub pos: Option<[u32; 2]>,
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    pub linear: bool,
}

/// What the UI paints in one frame: every mesh's vertices and indices in two flat arrays (indices already offset), the draws over them, and the texture changes.
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub vertices: Vec<UiVertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<UiDraw>,
    pub tex_sets: Vec<TexSet>,
    pub tex_frees: Vec<u64>,
    pub pixels_per_point: f32,
    pub size_points: [f32; 2],
}

// ------------------------------------------------------------------ the 3D views

/// The block atlas as mip chains of a texture array: `levels[k]` holds every layer's `(tile >> k)^2` RGBA texels, layer after layer.
#[derive(Clone, Debug)]
pub struct AtlasUpload {
    pub tile: u32,
    pub layers: u32,
    pub levels: Arc<Vec<Vec<u8>>>,
}

/// A change of the far field's level data: `heights` (blocks, row-major, `size` per side; below -999 means "no data") and `colors` (0xAABBGGRR).
#[derive(Clone, Debug)]
pub struct FarUpload {
    pub level: u32,
    pub spacing: u32,
    pub size: u32,
    /// World block of texel (0, 0).
    pub origin: [i32; 2],
    pub heights: Vec<f32>,
    pub colors: Vec<u32>,
}

/// The frame of the cave x-ray's volume: a region of `n x n` chunks from `(cx0, cz0)`, `y_bricks` bricks (16 rows each) tall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeSetup {
    pub cx0: i32,
    pub cz0: i32,
    pub n: u32,
    pub y_bricks: u32,
}

/// One chunk's non-trivial bricks: `(brick row, 4096 classes)` with classes 0 solid (skipped), 1 cave air, 2 water, 3 lava, 4.. ores. No bricks clears the chunk.
#[derive(Clone, Debug)]
pub struct VolumeChunk {
    pub cx: i32,
    pub cz: i32,
    pub bricks: Vec<(u32, Vec<u8>)>,
}

/// Something the studio's mesher produced for the GPU, applied in order.
#[derive(Clone, Debug)]
pub enum QueueItem {
    /// A chunk's new meshes (empty vectors remove its buffers): 16-byte vertices, 6 per quad, and their row range.
    Chunk { cx: i32, cz: i32, opaque: Vec<u8>, trans: Vec<u8>, y_range: (f32, f32) },
    /// Keep only the chunks of this rectangle `(x0, z0, x1, z1)`.
    Keep(i32, i32, i32, i32),
    Volume(VolumeSetup),
    VolumeChunk(VolumeChunk),
}

/// What the renderer reports back about the last frame of a scene.
#[derive(Clone, Debug, Default)]
pub struct SceneStats {
    /// Chunks drawn (the opaque ones the GPU kept are counted from the frustum test of the CPU mirror), chunks resident and triangles of the resident meshes.
    pub drawn: usize,
    pub resident: usize,
    pub triangles: usize,
    pub uploaded_bytes: usize,
    pub volume_bricks: usize,
    pub volume_dropped: usize,
    pub error: Option<String>,
}

static NEXT_QUEUE: AtomicU64 = AtomicU64::new(1);

/// The thread-safe inbox of one 3D view's GPU scene: the UI thread queues what the mesher made, the host takes it when it draws. The host keeps a scene per
/// queue and frees it when the last other reference to the queue is gone.
pub struct SceneQueue {
    id: u64,
    inner: Mutex<QueueInner>,
}

#[derive(Default)]
struct QueueInner {
    items: VecDeque<QueueItem>,
    atlas: Option<AtlasUpload>,
    far: Vec<FarUpload>,
    far_clear: bool,
    stats: SceneStats,
    /// The view wants another frame (the host reports pending uploads).
    wants_repaint: bool,
}

impl SceneQueue {
    pub fn new() -> Arc<SceneQueue> {
        Arc::new(SceneQueue { id: NEXT_QUEUE.fetch_add(1, Ordering::Relaxed), inner: Mutex::new(QueueInner::default()) })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn push(&self, item: QueueItem) {
        self.inner.lock().unwrap().items.push_back(item);
    }

    pub fn set_atlas(&self, a: AtlasUpload) {
        self.inner.lock().unwrap().atlas = Some(a);
    }

    pub fn push_far(&self, f: FarUpload) {
        let mut q = self.inner.lock().unwrap();
        q.far.retain(|x| x.level != f.level);
        q.far.push(f);
    }

    /// Drops the far field's levels (the next frame draws none until new ones arrive).
    pub fn clear_far(&self) {
        let mut q = self.inner.lock().unwrap();
        q.far.clear();
        q.far_clear = true;
    }

    /// Queued items not yet taken by the host.
    pub fn pending(&self) -> usize {
        self.inner.lock().unwrap().items.len()
    }

    pub fn stats(&self) -> SceneStats {
        self.inner.lock().unwrap().stats.clone()
    }

    pub fn wants_repaint(&self) -> bool {
        self.inner.lock().unwrap().wants_repaint
    }

    // -- the host's side

    pub(crate) fn take_atlas(&self) -> Option<AtlasUpload> {
        self.inner.lock().unwrap().atlas.take()
    }

    pub(crate) fn take_far(&self) -> (bool, Vec<FarUpload>) {
        let mut q = self.inner.lock().unwrap();
        (std::mem::take(&mut q.far_clear), std::mem::take(&mut q.far))
    }

    /// Takes queued items while `keep_going(bytes so far)` says so (always at least one when there is one).
    pub(crate) fn take_items(&self, mut keep_going: impl FnMut(usize) -> bool) -> Vec<QueueItem> {
        let mut q = self.inner.lock().unwrap();
        let mut out = Vec::new();
        let mut bytes = 0usize;
        while let Some(front) = q.items.front() {
            if !out.is_empty() && !keep_going(bytes) {
                break;
            }
            bytes += match front {
                QueueItem::Chunk { opaque, trans, .. } => opaque.len() + trans.len(),
                QueueItem::VolumeChunk(v) => v.bricks.len() * 4096,
                _ => 0,
            };
            out.push(q.items.pop_front().unwrap());
        }
        out
    }

    /// Puts items the host could not stage this frame back at the front, in their order.
    pub(crate) fn requeue_front(&self, items: Vec<QueueItem>) {
        let mut q = self.inner.lock().unwrap();
        for it in items.into_iter().rev() {
            q.items.push_front(it);
        }
    }

    pub(crate) fn report(&self, f: impl FnOnce(&mut SceneStats)) {
        f(&mut self.inner.lock().unwrap().stats);
    }

    pub(crate) fn set_wants_repaint(&self, on: bool) {
        self.inner.lock().unwrap().wants_repaint = on;
    }
}

/// The look flags the finishing pass and the shaders need (the studio's `ViewLook` resolved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fxaa: bool,
    pub mips: bool,
    pub aniso: f32,
    pub fog: bool,
    pub sky: bool,
    pub sun: bool,
    pub grade: bool,
    pub outline: bool,
    pub ore_ghost: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { fxaa: true, mips: true, aniso: 8.0, fog: true, sky: true, sun: true, grade: true, outline: false, ore_ghost: true }
    }
}

/// ATM-5: the biome atmosphere's Simple haze as the preview shows it. While it is set it replaces the Studio's smoothstep haze and tints the sky's
/// horizon (`sky_tint` of the way to `color`), as the game's Simple tier tints its fog and sky dome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosFog {
    pub color: [f32; 3],
    /// Distances from the eye in blocks.
    pub start: f32,
    pub end: f32,
    /// How much of the colour the haze reaches at `end` (0 to 1).
    pub strength: f32,
    pub sky_tint: f32,
}

/// ATM-5: the biome atmosphere's particle textures (shipped with the frame while they are new; the scene uploads them when `rev` changes).
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleTextures {
    pub rev: u64,
    /// The game's `particles.png` (or a stand-in), RGBA: width, height, pixels. Slot `Sheet`.
    pub sheet: Option<(u32, u32, Vec<u8>)>,
    /// The pack strips shelf-packed into one picture. Slot `Content`.
    pub content: Option<(u32, u32, Vec<u8>)>,
}

/// ATM-5: the previewed biome atmosphere's particles of one frame, drawn by the game's particle pass (`ParticlePass::new_forward`) over the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct StudioParticles {
    /// The instances in draw order (positions in the scene's render space) and their runs.
    pub batch: crate::particles::Batch,
    /// The camera's view and projection in the OpenGL convention (column major): the particle shader's modelview and projection.
    pub view: [f32; 16],
    pub proj: [f32; 16],
    /// The camera's billboard vectors (`ActiveRenderInfo`'s: left and up of the screen).
    pub billboard: crate::particles::View,
    pub textures: Option<std::sync::Arc<ParticleTextures>>,
}

/// The far field of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarParams {
    /// Haze `(start, end)` from the eye in blocks.
    pub fog: (f32, f32),
    /// The world rectangle the near terrain covers `[x0, z0, x1, z1]` (blocks): the finest level leaves it out.
    pub near: [i32; 4],
}

/// The cave x-ray of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XrayParams {
    /// Per-block fade with distance.
    pub fade: f32,
    /// Density of the cave haze and of fluids; strength of the ores.
    pub cave: f32,
    pub fluid: f32,
    pub ore: f32,
}

impl Default for XrayParams {
    fn default() -> Self {
        XrayParams { fade: 0.0012, cave: 0.16, fluid: 0.25, ore: 0.7 }
    }
}

/// Everything a view's frame needs besides the queue.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneParams {
    /// The camera's view-projection in render space, OpenGL clip convention (the host converts it).
    pub mvp: [f32; 16],
    /// World block of the render space's origin (x, z).
    pub anchor: (i32, i32),
    pub eye: [f32; 3],
    pub ortho: bool,
    pub near_far: (f32, f32),
    pub fog: Option<(f32, f32)>,
    pub look: Look,
    /// The ore view: the world is a ghost layer with the ores on top.
    pub ore_view: bool,
    /// The x-ray views have a dark sky.
    pub dark: bool,
    pub flat_sky: [f32; 3],
    pub far: Option<FarParams>,
    pub xray: Option<XrayParams>,
    /// ATM-5: the previewed biome atmosphere's haze (none = the Studio's own).
    pub atmos_fog: Option<AtmosFog>,
    /// ATM-5: how dark the picture is, 0 (day, exactly the old picture) to 1 (night): the terrain, far field, sky and haze take the game's night colour.
    pub darkness: f32,
    /// ATM-5: the previewed particles.
    pub particles: Option<std::sync::Arc<StudioParticles>>,
}

/// One 3D view to draw this frame: `key` is the UI texture the egui pass shows its image as.
#[derive(Clone)]
pub struct ViewportReq {
    pub key: u64,
    pub size: [u32; 2],
    pub queue: Arc<SceneQueue>,
    pub params: SceneParams,
}

/// The texture keys at and above this value are the 3D views' images (the UI's own are egui's ids).
pub const VIEW_KEY_BASE: u64 = 1 << 62;

/// One frame's work for the host.
#[derive(Clone, Default)]
pub struct FrameWork {
    pub ui: UiFrame,
    pub views: Vec<ViewportReq>,
    /// The window's clear colour.
    pub clear: [f32; 4],
}

/// What the host measured of the frames since the last call.
#[derive(Clone, Debug, Default)]
pub struct HostStats {
    pub frames: u64,
    /// CPU time the host spent recording, microseconds, summed over `frames`.
    pub record_us: u64,
}
