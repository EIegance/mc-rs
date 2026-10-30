//! Where the model parts of the entities go (N1, `docs/CLIENT_PERF_VULKAN.md` 6.1a; the entity counterpart of `TerrainSink` / `ParticleSink`).
//!
//! `entity_model::Part` compiles its boxes once per (geometry, scale) into something the renderer can draw again, and draws it wherever the
//! model code says (`ModelPart.render` -> `glCallList`). The sink is that "compile" and "draw": [`GlEntitySink`] is today's path (a GL display
//! list per part, `glCallList`; the GL call trace is what it was), the Vulkan renderer installs `vk_entity_sink::NativeEntitySink` (a mesh in a
//! device buffer, an instance per draw; `entity_path=native`). What the model code does around the draw - the matrices, the textures, the colour,
//! the lightmap coordinate, the layers, the hurt flash - stays GL calls in both.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use render_gl::gl;

use crate::entity_model::{Part, PartDraw};

/// Compiles and draws the boxes of model parts.
pub trait EntitySink: Send + Sync {
    /// Compiles the boxes of `part` at `scale` (the part has at least one box); the handle is given to [`EntitySink::draw`].
    fn compile(&self, part: &Part, scale: f32) -> u32;

    /// Draws what `handle` compiled, under the current GL state.
    fn draw(&self, handle: u32);
}

/// The matrix calls of the model code that sit around part draws (`ModelPart.render` and the models' own pushes and scales), so that the Vulkan
/// renderer can compute them natively (N1b). Inside a [`region`] with the native entity sink installed they are the native stack's
/// (`vk_entity_sink`); otherwise - always, in a build without the `vulkan` feature, with the GL renderer, with `entity_path=emulated` - they
/// are the GL calls, in the same order with the same arguments.
///
/// A region may only contain these calls, part draws and GL state that does not read the modelview (colour, texture, enable ...): any other
/// call that reads or changes the modelview (a draw, `glLoad*`, `glMatrixMode`, a light position, ...) would see the matrix the region started
/// from. Every region must leave the matrix stack as balanced as it found it.
pub mod mx {
    /// A matrix region; closed when dropped.
    #[must_use]
    pub struct Region(#[cfg_attr(not(feature = "vulkan"), allow(dead_code))] bool);

    /// Opens a matrix region (see the module comment). Regions nest.
    #[inline]
    pub fn region() -> Region {
        #[cfg(feature = "vulkan")]
        {
            Region(crate::vk_entity_sink::region_begin())
        }
        #[cfg(not(feature = "vulkan"))]
        {
            Region(false)
        }
    }

    impl Drop for Region {
        #[inline]
        fn drop(&mut self) {
            #[cfg(feature = "vulkan")]
            if self.0 {
                crate::vk_entity_sink::region_end();
            }
        }
    }

    /// `glPushMatrix`.
    #[inline]
    pub fn push() {
        #[cfg(feature = "vulkan")]
        if crate::vk_entity_sink::push() {
            return;
        }
        unsafe { render_gl::gl::PushMatrix() };
    }

    /// `glPopMatrix`.
    #[inline]
    pub fn pop() {
        #[cfg(feature = "vulkan")]
        if crate::vk_entity_sink::pop() {
            return;
        }
        unsafe { render_gl::gl::PopMatrix() };
    }

    /// `glTranslatef`.
    #[inline]
    pub fn translate(x: f32, y: f32, z: f32) {
        #[cfg(feature = "vulkan")]
        if crate::vk_entity_sink::translate(x, y, z) {
            return;
        }
        unsafe { render_gl::gl::Translatef(x, y, z) };
    }

    /// `glRotatef`.
    #[inline]
    pub fn rotate(angle: f32, x: f32, y: f32, z: f32) {
        #[cfg(feature = "vulkan")]
        if crate::vk_entity_sink::rotate(angle, x, y, z) {
            return;
        }
        unsafe { render_gl::gl::Rotatef(angle, x, y, z) };
    }

    /// `glScalef`.
    #[inline]
    pub fn scale(x: f32, y: f32, z: f32) {
        #[cfg(feature = "vulkan")]
        if crate::vk_entity_sink::scale(x, y, z) {
            return;
        }
        unsafe { render_gl::gl::Scalef(x, y, z) };
    }
}

/// Today's path: a display list per part (`ModelPart.compile`), called by `glCallList`.
pub struct GlEntitySink;

impl EntitySink for GlEntitySink {
    fn compile(&self, part: &Part, scale: f32) -> u32 {
        let id = unsafe { gl::GenLists(1) };
        unsafe { gl::NewList(id, gl::COMPILE) };
        part.draw_boxes(scale);
        unsafe { gl::EndList() };
        id
    }

    fn draw(&self, handle: u32) {
        unsafe { gl::CallList(handle) };
    }
}

/// One quad of a part as `draw_boxes` issues it: the four positions (already scaled, `x * scale` in `f32`), the texture coordinates and the
/// normal as the `glNormal3b` bytes (`(byte)(n * 127)`).
pub type PartQuad = ([[f32; 3]; 4], [[f32; 2]; 4], [i8; 3]);

/// The quads of `part`'s boxes at `scale`, in the order `draw_boxes` draws them (what a mesh for the Vulkan renderer is made of).
#[cfg_attr(not(any(test, feature = "vulkan")), allow(dead_code))]
pub fn part_quads(part: &Part, scale: f32) -> Vec<PartQuad> {
    let mut out = Vec::with_capacity(part.boxes.len() * 6);
    for b in &part.boxes {
        for q in &b.quads {
            let pos = q.pos.map(|p| [p[0] * scale, p[1] * scale, p[2] * scale]);
            let n = q.normal.map(|c| (c * 127.0f32) as i8);
            out.push((pos, q.uv, n));
        }
    }
    out
}

static GL_SINK: GlEntitySink = GlEntitySink;
static SINK: OnceLock<Box<dyn EntitySink>> = OnceLock::new();
/// The installed sink is the one in use (`entity_path=native`; LIVE-GFX: the in-game screen changes it between frames).
static NATIVE: AtomicBool = AtomicBool::new(false);

/// The sink the parts draw through: the one installed while it is in use, else the GL display lists.
pub fn sink() -> &'static dyn EntitySink {
    match SINK.get() {
        Some(s) if NATIVE.load(Ordering::Relaxed) => &**s,
        _ => &GL_SINK,
    }
}

/// Whether the installed sink (the Vulkan renderer's) is the one in use.
#[inline]
pub fn native() -> bool {
    NATIVE.load(Ordering::Relaxed) && SINK.get().is_some()
}

/// Which sink [`sink`] gives: 0 the GL display lists, 1 the installed one. The handles of the two are not the same kind of thing: whoever caches
/// one keeps it under this number.
#[inline]
pub fn kind() -> u32 {
    u32::from(native())
}

/// Installs the sink of the Vulkan renderer (once; false when one is installed already). It is used once [`set_native`] says so.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn install(s: Box<dyn EntitySink>) -> bool {
    SINK.set(s).is_ok()
}

/// Uses the installed sink (`entity_path=native`) or the GL display lists. Between frames: a part's handle is drawn by the sink it was
/// compiled by, but the matrix regions of a frame must not change half way.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_native(on: bool) {
    NATIVE.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_switch_does_nothing_without_an_installed_sink() {
        // (LIVE-GFX: the in-game screen can switch a sink that was never installed - the GL renderer, a build without Vulkan)
        assert_eq!(kind(), 0);
        set_native(true);
        assert!(!native() && kind() == 0);
        let a = sink() as *const dyn EntitySink as *const u8;
        assert_eq!(a, &GL_SINK as *const GlEntitySink as *const u8);
        set_native(false);
    }

    #[test]
    fn without_an_installed_sink_the_gl_one_is_used() {
        // (the test process installs none: the parts draw through display lists)
        assert!(SINK.get().is_none());
        let a = sink() as *const dyn EntitySink as *const u8;
        let b = &GL_SINK as *const GlEntitySink as *const u8;
        assert_eq!(a, b);
    }

    #[test]
    fn a_parts_quads_are_its_boxes_quads_scaled_with_byte_normals() {
        let mut part = Part::new((64, 32), 0, 0);
        part.add_box(-1.0, -2.0, -3.0, 2, 4, 6, 0.0);
        part.add_box(0.0, 0.0, 0.0, 1, 1, 1, 0.5);
        let quads = part_quads(&part, 0.0625);
        assert_eq!(quads.len(), 12);
        // the first box, its first face: positions scaled in f32, the uv as the box made it, the normal in bytes
        let first = &part.boxes[0].quads[0];
        let (pos, uv, n) = &quads[0];
        for k in 0..4 {
            assert_eq!(pos[k], [first.pos[k][0] * 0.0625, first.pos[k][1] * 0.0625, first.pos[k][2] * 0.0625]);
            assert_eq!(uv[k], first.uv[k]);
        }
        assert_eq!(*n, first.normal.map(|c| (c * 127.0f32) as i8));
        // every normal is a unit axis (the box faces) in bytes, or the two zero-length cases
        for (_, _, n) in &quads {
            let nonzero = n.iter().filter(|c| **c != 0).count();
            assert_eq!(nonzero, 1, "{n:?}");
            assert!(n.iter().all(|c| matches!(*c, 0 | 127 | -127)), "{n:?}");
        }
        // the second box comes after the first one's six faces
        let second = &part.boxes[1].quads[3];
        assert_eq!(quads[6 + 3].1, second.uv);
        // a part with no box has no quad
        assert!(part_quads(&Part::new((64, 32), 0, 0), 1.0).is_empty());
    }
}
