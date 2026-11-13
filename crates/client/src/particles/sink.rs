//! The particle sink (slice VK12): where the particles of a frame go to be drawn. `ParticleManager::render` / `render_lit` decide *what* is
//! drawn (the culling of VK1, the amounts of VK-P, the sizes, the colours, the lights, the order) and hand each layer to the sink as a
//! list of [`ParticleInstance`]s; the sink decides *how*. [`GlParticleSink`] is the vanilla renderer: the layer's state, one `Tesselator`
//! batch of quads (`Particle.render`'s vertices) and its vertex-array draw, exactly the GL calls of the code before the sink existed
//! (`GLTRACE OK`). The Vulkan sink (`vk_sink`, feature `vulkan`) turns the same instances into `render-vk`'s 44-byte records and one
//! instanced draw per layer; the vertex shader builds the corners again.
//!
//! The instance holds what `Particle.render` computes before it emits vertices: the interpolated position relative to the camera, the
//! half size, the uv rectangle, the vertex colour and the lightmap coordinate. The corner formulas of both sinks are
//! [`billboard_corners`] / [`ground_corners`].

use super::fx::ViewVectors;
use crate::atlas::Atlas;
use crate::Ctx;
use render_gl::{gl, Tesselator};

/// How an instance is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A camera-facing quad of half size `half`: `Particle.render`'s corners.
    Billboard,
    /// A flat quad on the ground, `pos.x +- half`, `pos.z +- half` (`FootstepParticle.render`).
    Ground,
}

/// One particle, as `Particle.render` has it before the vertices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleInstance {
    /// The interpolated position relative to the camera (`prev + (pos - prev) * tickDelta - camera`, narrowed to `float`).
    pub pos: [f32; 3],
    pub half: f32,
    /// `[uA, uB, vA, vB]`: a billboard's corners are `(uA, vB) (uA, vA) (uB, vA) (uB, vB)`, the ground quad's `(uA, vB) (uB, vB) (uB, vA) (uA, vA)`.
    pub uv: [f32; 4],
    /// The vertex colour bytes (`Tesselator.color`).
    pub color: [u8; 4],
    /// The lightmap coordinate (`Tesselator.brightness`); None: the batch sets none (the unit's current coordinate applies).
    pub light: Option<i32>,
    pub shape: Shape,
    /// The batch sets the normal (0, 1, 0) (the large explosion does; lighting is off, so only the GL calls show it).
    pub normal_up: bool,
}

/// `Tesselator.color(float, float, float, float)`: `(int)(v * 255.0F)` clamped to a byte.
pub fn rgba_bytes(r: f32, g: f32, b: f32, a: f32) -> [u8; 4] {
    let c = |v: f32| ((v * 255.0) as i32).clamp(0, 255) as u8;
    [c(r), c(g), c(b), c(a)]
}

/// One layer of billboards (layers 0 to 2): all its instances, in vanilla's order.
pub struct LayerBatch<'a> {
    pub layer: usize,
    pub view: ViewVectors,
    pub instances: &'a [ParticleInstance],
}

/// The four corners `Particle.render` builds, relative to the camera, in vertex order: the interpolated position `+- (dx, dy, dz) * h`
/// along the view vectors, in `float` arithmetic and widened to `double` for the vertex call.
pub fn billboard_corners(pos: [f32; 3], h: f32, view: ViewVectors) -> [[f64; 3]; 4] {
    let [var13, var14, var15] = pos;
    let ViewVectors { dx, dy, dz, forwards, sideways } = view;
    [
        [(var13 - dx * h - forwards * h) as f64, (var14 - dy * h) as f64, (var15 - dz * h - sideways * h) as f64],
        [(var13 - dx * h + forwards * h) as f64, (var14 + dy * h) as f64, (var15 - dz * h + sideways * h) as f64],
        [(var13 + dx * h + forwards * h) as f64, (var14 + dy * h) as f64, (var15 + dz * h + sideways * h) as f64],
        [(var13 + dx * h - forwards * h) as f64, (var14 - dy * h) as f64, (var15 + dz * h - sideways * h) as f64],
    ]
}

/// The four corners `FootstepParticle.render` builds, in vertex order.
pub fn ground_corners(pos: [f32; 3], h: f32) -> [[f64; 3]; 4] {
    let [x, y, z] = pos;
    [
        [(x - h) as f64, y as f64, (z + h) as f64],
        [(x + h) as f64, y as f64, (z + h) as f64],
        [(x + h) as f64, y as f64, (z - h) as f64],
        [(x - h) as f64, y as f64, (z - h) as f64],
    ]
}

/// The corners of an instance and the uv of each, in vertex order.
pub fn quad(inst: &ParticleInstance, view: ViewVectors) -> ([[f64; 3]; 4], [[f32; 2]; 4]) {
    let [ua, ub, va, vb] = inst.uv;
    match inst.shape {
        Shape::Billboard => (billboard_corners(inst.pos, inst.half, view), [[ua, vb], [ua, va], [ub, va], [ub, vb]]),
        Shape::Ground => (ground_corners(inst.pos, inst.half), [[ua, vb], [ub, vb], [ub, va], [ua, va]]),
    }
}

/// An instance's vertices into the open batch of `t`: the batch-wide state first (brightness, colour, normal), then the four vertices.
fn emit(t: &mut Tesselator, inst: &ParticleInstance, view: ViewVectors) {
    if let Some(b) = inst.light {
        t.brightness(b);
    }
    let [r, g, b, a] = inst.color;
    t.color_i(i32::from(r), i32::from(g), i32::from(b), i32::from(a));
    if inst.normal_up {
        t.normal(0.0, 1.0, 0.0);
    }
    let (c, uv) = quad(inst, view);
    for i in 0..4 {
        t.vertex_uv(c[i][0], c[i][1], c[i][2], f64::from(uv[i][0]), f64::from(uv[i][1]));
    }
}

/// Where the particles of a frame are drawn. The calls come in vanilla's order: the lit particles one by one (`render_lit`), then layers
/// 0 to 2 (`render`), each as `begin_layer`, `draw_layer`, `end_layer`.
pub trait ParticleSink: Send {
    /// Whether the manager may reuse a particle's cell light within a tick (the Vulkan path's cache; the GL path looks it up every frame).
    fn caches_light(&self) -> bool {
        false
    }

    /// Layer `layer`'s texture and GL state (`ParticleManager.render`'s per-layer setup). `atlas_tex` is the blocks atlas' GL name, `atlas`
    /// its stitched sprites.
    fn begin_layer(&mut self, ctx: &mut Ctx, layer: usize, atlas_tex: u32, atlas: &Atlas);

    /// The layer's particles after the culling, one batch. Called even when none is left (the GL path draws an empty batch: no call).
    fn draw_layer(&mut self, ctx: &mut Ctx, batch: &LayerBatch);

    /// Restores the GL state `begin_layer` changed.
    fn end_layer(&mut self, ctx: &mut Ctx, layer: usize);

    /// One lit particle (layer 3): binds its own texture when it has one, then draws `inst` (None: the particle draws nothing, as an
    /// emitter, or a large explosion past its last frame) as a batch of its own.
    fn draw_lit(&mut self, ctx: &mut Ctx, texture: Option<&'static str>, view: ViewVectors, inst: Option<&ParticleInstance>);

    /// The end of the frame's particles (`render` ran, whether it drew anything or not): a sink that collects a frame hands it on here.
    fn flush(&mut self, _ctx: &mut Ctx) {}

    /// Whether the sink draws without reading the GL state (the native Vulkan pass): it then gets the camera, fog and lightmap with
    /// [`set_view`](Self::set_view) before the frame's particles.
    fn wants_view(&self) -> bool {
        false
    }

    /// The world camera's matrices, the fog and the lightmap of the frame's particle pass (a sink that [`wants_view`](Self::wants_view)).
    fn set_view(&mut self, _view: &crate::terrain_sink::ViewState) {}

    /// ATM-2 (not vanilla): the biome atmosphere's particles of the frame, after layers 0 to 2 and before [`flush`](Self::flush). Only the native
    /// Vulkan pass draws them; the default draws nothing (the GL path is vanilla's).
    fn draw_content(&mut self, _ctx: &mut Ctx, _batch: &crate::atmos_client::ContentBatch) {}
}

/// The sink a new manager starts with: the vanilla GL path, or with `MC_PART_DUMP=<dir>` (a `vulkan` build) the GL path that also writes the
/// frame's particles and pictures for `render-vk`'s `part_replay`.
pub fn default_sink() -> Box<dyn ParticleSink> {
    #[cfg(feature = "vulkan")]
    {
        if let Some(dir) = std::env::var_os("MC_PART_DUMP") {
            return Box::new(super::dump::DumpSink::new(dir.into()));
        }
        // `MC_PART_SINK=export` (the bench): the Vulkan sink's export work with nothing drawn, to time it
        if std::env::var_os("MC_PART_SINK").is_some_and(|v| v == "export") {
            return Box::new(super::vk_sink::VkParticleSink::new().0);
        }
        // `renderer=vulkan` with `particle_path=native`: the instanced pass of `render-vk`, recorded in the emulator's frame
        if let Some(sink) = crate::vk_backend::particle_sink() {
            return sink;
        }
    }
    Box::<GlParticleSink>::default()
}

/// The vanilla path: `Tesselator` batches drawn with vertex arrays.
#[derive(Default)]
pub struct GlParticleSink;

impl ParticleSink for GlParticleSink {
    fn begin_layer(&mut self, ctx: &mut Ctx, layer: usize, atlas_tex: u32, _atlas: &Atlas) {
        match layer {
            0 => ctx.bind("textures/particle/particles.png"),
            1 => unsafe { gl::BindTexture(gl::TEXTURE_2D, atlas_tex) },
            _ => {}
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::DepthMask(gl::FALSE);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::AlphaFunc(gl::GREATER, 0.003_921_569);
        }
    }

    fn draw_layer(&mut self, ctx: &mut Ctx, batch: &LayerBatch) {
        debug_assert!(batch.layer < 3, "the GL sink draws layers 0 to 2 here; the lit layer comes through draw_lit");
        let t: &mut Tesselator = &mut ctx.tess;
        t.begin();
        for inst in batch.instances {
            emit(t, inst, batch.view);
        }
        t.end();
    }

    fn end_layer(&mut self, _ctx: &mut Ctx, _layer: usize) {
        unsafe {
            gl::Disable(gl::BLEND);
            gl::DepthMask(gl::TRUE);
            gl::AlphaFunc(gl::GREATER, 0.1);
        }
    }

    fn draw_lit(&mut self, ctx: &mut Ctx, texture: Option<&'static str>, view: ViewVectors, inst: Option<&ParticleInstance>) {
        if let Some(path) = texture {
            ctx.bind(path);
        }
        if let Some(inst) = inst {
            let t = &mut ctx.tess;
            t.begin();
            emit(t, inst, view);
            t.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> ViewVectors {
        ViewVectors { dx: 0.6, dy: 0.8, dz: -0.3, forwards: 0.2, sideways: -0.1 }
    }

    fn billboard() -> ParticleInstance {
        ParticleInstance { pos: [1.5, -0.25, 3.0], half: 0.2, uv: [0.75, 0.5, 0.125, 0.25], color: [255, 128, 7, 200], light: Some(0x00F0_0050), shape: Shape::Billboard, normal_up: false }
    }

    /// The words of a finished batch: 8 per vertex (position 3, uv 2, colour, normal, lightmap).
    fn words(f: impl FnOnce(&mut Tesselator)) -> Vec<u32> {
        let mut t = Tesselator::new();
        t.begin();
        f(&mut t);
        t.take().data
    }

    fn pos(w: &[u32], v: usize) -> [f32; 3] {
        [f32::from_bits(w[v * 8]), f32::from_bits(w[v * 8 + 1]), f32::from_bits(w[v * 8 + 2])]
    }

    fn uv(w: &[u32], v: usize) -> [f32; 2] {
        [f32::from_bits(w[v * 8 + 3]), f32::from_bits(w[v * 8 + 4])]
    }

    #[test]
    fn a_billboard_emits_vanillas_four_vertices() {
        let w = words(|t| emit(t, &billboard(), view()));
        assert_eq!(w.len(), 4 * 8);
        // Particle.render, written out: var12 = 0.1 * size (here the half size), corners round (var13, var14, var15)
        let (v13, v14, v15, h) = (1.5f32, -0.25f32, 3.0f32, 0.2f32);
        let (dx, dy, dz, fw, sw) = (0.6f32, 0.8f32, -0.3f32, 0.2f32, -0.1f32);
        let want = [
            [v13 - dx * h - fw * h, v14 - dy * h, v15 - dz * h - sw * h],
            [v13 - dx * h + fw * h, v14 + dy * h, v15 - dz * h + sw * h],
            [v13 + dx * h + fw * h, v14 + dy * h, v15 + dz * h + sw * h],
            [v13 + dx * h - fw * h, v14 - dy * h, v15 + dz * h - sw * h],
        ];
        for (i, c) in want.iter().enumerate() {
            assert_eq!(pos(&w, i), *c, "corner {i}");
        }
        // (u1, v1) (u1, v0) (u0, v0) (u0, v1) with uA = u1, uB = u0, vA = v0, vB = v1
        assert_eq!([0, 1, 2, 3].map(|i| uv(&w, i)), [[0.75, 0.25], [0.75, 0.125], [0.5, 0.125], [0.5, 0.25]]);
        for v in 0..4 {
            assert_eq!(w[v * 8 + 5], u32::from_le_bytes([255, 128, 7, 200]), "colour of vertex {v}");
            assert_eq!(w[v * 8 + 7], 0x00F0_0050, "lightmap of vertex {v}");
        }
    }

    #[test]
    fn the_footprint_emits_a_flat_quad_without_a_lightmap_coordinate() {
        let g = ParticleInstance { pos: [10.0, 5.0, -3.0], half: 0.125, uv: [0.0, 1.0, 0.0, 1.0], color: [30, 30, 30, 51], light: None, shape: Shape::Ground, normal_up: false };
        let w = words(|t| emit(t, &g, view()));
        assert_eq!([0, 1, 2, 3].map(|i| pos(&w, i)), [[9.875, 5.0, -2.875], [10.125, 5.0, -2.875], [10.125, 5.0, -3.125], [9.875, 5.0, -3.125]]);
        assert_eq!([0, 1, 2, 3].map(|i| uv(&w, i)), [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        assert!((0..4).all(|v| w[v * 8 + 7] == 0 && w[v * 8 + 5] == u32::from_le_bytes([30, 30, 30, 51])));
    }

    #[test]
    fn the_large_explosion_sets_the_up_normal_and_its_own_light() {
        let mut e = billboard();
        e.normal_up = true;
        e.light = Some(240);
        let w = words(|t| emit(t, &e, view()));
        let expected = (0.0f32 * 127.0) as i8 as u32 & 255 | ((1.0f32 * 127.0) as i8 as u32 & 255) << 8;
        assert!((0..4).all(|v| w[v * 8 + 6] == expected && w[v * 8 + 7] == 240), "{w:x?}");
    }

    #[test]
    fn the_color_bytes_narrow_like_the_tesselator() {
        assert_eq!(rgba_bytes(1.0, 0.5, 0.0, 0.2), [255, 127, 0, 51]);
        // out of range values clamp (Tesselator.color(int ...))
        assert_eq!(rgba_bytes(2.0, -1.0, 0.999, 1.5), [255, 0, 254, 255]);
    }

    #[test]
    fn corners_and_quad_agree() {
        let b = billboard();
        let (c, u) = quad(&b, view());
        assert_eq!(c, billboard_corners(b.pos, b.half, view()));
        assert_eq!(u[0], [0.75, 0.25]);
        let g = ParticleInstance { shape: Shape::Ground, ..b };
        assert_eq!(quad(&g, view()).0, ground_corners(g.pos, g.half));
    }
}
