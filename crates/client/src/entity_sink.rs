//! Where the model parts of the entities go (N1, `docs/CLIENT_PERF_VULKAN.md` 6.1a; the entity counterpart of `TerrainSink` / `ParticleSink`).
//!
//! `entity_model::Part` compiles its boxes once per (geometry, scale) into something the renderer can draw again, and draws it wherever the
//! model code says (`ModelPart.render` -> `glCallList`). The sink is that "compile" and "draw": [`GlEntitySink`] is today's path (a GL display
//! list per part, `glCallList`; the GL call trace is what it was), the Vulkan renderer installs `vk_entity_sink::NativeEntitySink` (a mesh in a
//! device buffer, an instance per draw; `entity_path=native`). What the model code does around the draw - the matrices, the textures, the colour,
//! the lightmap coordinate, the layers, the hurt flash - stays GL calls in both.

use std::sync::OnceLock;

use render_gl::gl;

use crate::entity_model::Part;

/// Compiles and draws the boxes of model parts.
pub trait EntitySink: Send + Sync {
    /// Compiles the boxes of `part` at `scale` (the part has at least one box); the handle is given to [`EntitySink::draw`].
    fn compile(&self, part: &Part, scale: f32) -> u32;

    /// Draws what `handle` compiled, under the current GL state.
    fn draw(&self, handle: u32);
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

/// The sink the parts draw through: the one installed, else the GL display lists.
pub fn sink() -> &'static dyn EntitySink {
    match SINK.get() {
        Some(s) => &**s,
        None => &GL_SINK,
    }
}

/// Installs the sink of the Vulkan renderer (once, before the first part is compiled; false when one is installed already).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn install(s: Box<dyn EntitySink>) -> bool {
    SINK.set(s).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
