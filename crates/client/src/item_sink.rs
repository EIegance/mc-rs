//! Where the extruded item sprites go (N3, `docs/CLIENT_PERF_VULKAN.md` 6.1a; the item counterpart of `EntitySink`).
//!
//! A dropped item, an item in a hand or in an item frame, and the enchantment glint over them are one sprite extruded into a slab
//! (`entity_render::draw_extruded`: six tesselator batches of 66 quads, every time the item is drawn). The geometry depends only on the
//! sprite's texture rectangle, its resolution and the depth, so with the Vulkan renderer's `item_path=native` it is built once per sprite into
//! a mesh of the entity path (`vk_item_sink::NativeItemSink`: the vertices of the six batches, in order, one device mesh) and a draw is an
//! instance of it, under the GL state the item code has set (matrix, colour, texture, lighting, the glint's texture matrix). With the GL
//! renderer and with `item_path=emulated` no sink is installed and the tesselator batches are drawn as they were.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use render_gl::TessBuffer;

/// Makes meshes of tesselator vertices and draws them.
pub trait ItemSink: Send + Sync {
    /// Registers a mesh: `vertices` are 32-byte tesselator vertices (the layout of `render_gl::Tesselator`), four to a quad, with a white
    /// colour word and a zero lightmap word. The handle is given to [`ItemSink::draw`].
    fn register(&self, vertices: Vec<u8>) -> u32;

    /// Draws a mesh under the current GL state, as `glDrawArrays` of its vertices would (the current normal and coordinates stay).
    fn draw(&self, handle: u32);
}

static SINK: OnceLock<Box<dyn ItemSink>> = OnceLock::new();

/// The sink installed, if any (none with the GL renderer, with `item_path=emulated` and in a build without the `vulkan` feature).
#[inline]
pub fn sink() -> Option<&'static dyn ItemSink> {
    SINK.get().map(|s| &**s)
}

/// Installs the sink of the Vulkan renderer (once, before the first item is drawn; false when one is installed already).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn install(s: Box<dyn ItemSink>) -> bool {
    SINK.set(s).is_ok()
}

/// The parameters of `draw_extruded`: its texture rectangle `u0 v0 u1 v1`, the resolution and the depth, as the bits of the floats (the key
/// of a mesh).
pub type ExtrudedKey = ([u32; 4], [i32; 2], u32);

thread_local! {
    /// The meshes made so far, by the sprite they extrude (the render thread's).
    static EXTRUDED: RefCell<HashMap<ExtrudedKey, u32>> = RefCell::new(HashMap::new());
}

/// The mesh handle of the extruded sprite `key`, built by `build` (which returns the six batches in drawing order) the first time.
pub fn extruded_mesh(sink: &dyn ItemSink, key: ExtrudedKey, build: impl FnOnce() -> Vec<TessBuffer>) -> u32 {
    if let Some(h) = EXTRUDED.with(|m| m.borrow().get(&key).copied()) {
        return h;
    }
    let h = sink.register(mesh_bytes(&build()));
    EXTRUDED.with(|m| m.borrow_mut().insert(key, h));
    h
}

/// The vertices of `batches` (each a `GL_QUADS` batch of textured, normal-carrying vertices) one after the other as mesh bytes: a white
/// colour word (the colour is the instance's) and a zero lightmap word.
pub fn mesh_bytes(batches: &[TessBuffer]) -> Vec<u8> {
    let mut out = Vec::with_capacity(batches.iter().map(|b| b.data.len() * 4).sum());
    for b in batches {
        assert_eq!(b.mode, render_gl::gl::QUADS, "an item mesh is made of quads");
        assert!(b.textured && b.has_normals && !b.colored && !b.has_brightness, "an item mesh has texture coordinates and normals only");
        assert_eq!(b.data.len(), b.vertex_count as usize * 8);
        for v in b.data.chunks_exact(8) {
            for (i, w) in v.iter().enumerate() {
                let w = match i {
                    5 => 0xFFFF_FFFF,
                    7 => 0,
                    _ => *w,
                };
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_gl::Tesselator;

    #[test]
    fn a_meshs_bytes_are_the_tesselators_with_white_and_no_lightmap() {
        let mut t = Tesselator::new();
        t.begin();
        t.normal(0.0, 0.0, 1.0);
        t.vertex_uv(0.0, 0.0, 0.0, 0.25, 0.5);
        t.vertex_uv(1.0, 0.0, 0.0, 0.5, 0.5);
        t.vertex_uv(1.0, 1.0, 0.0, 0.5, 0.25);
        t.vertex_uv(0.0, 1.0, 0.0, 0.25, 0.25);
        let b = t.take();
        let bytes = mesh_bytes(&[b.clone(), b.clone()]);
        assert_eq!(bytes.len(), 8 * 32);
        let word = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        // position and texture coordinate as the tesselator wrote them; normal bytes (0, 0, 127)
        assert_eq!(word(0), 0.0f32.to_bits());
        assert_eq!(word(8), 1.0f32.to_bits());
        assert_eq!(word(3), 0.25f32.to_bits());
        assert_eq!(word(4), 0.5f32.to_bits());
        assert_eq!(word(5), 0xFFFF_FFFF);
        assert_eq!(word(6), b.data[6]);
        assert_eq!(word(6), 127 << 16);
        assert_eq!(word(7), 0);
        // the second batch follows the first
        assert_eq!(word(32), word(0));
    }
}
