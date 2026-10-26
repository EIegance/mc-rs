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
use std::sync::atomic::{AtomicBool, Ordering};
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
/// The installed sink is the one in use (`item_path=native`; LIVE-GFX: the in-game screen changes it between frames).
static NATIVE: AtomicBool = AtomicBool::new(false);

/// The sink in use, if any (none with the GL renderer, with `item_path=emulated` and in a build without the `vulkan` feature). The meshes it
/// made stay valid while it is not in use.
#[inline]
pub fn sink() -> Option<&'static dyn ItemSink> {
    if NATIVE.load(Ordering::Relaxed) {
        SINK.get().map(|s| &**s)
    } else {
        None
    }
}

/// Installs the sink of the Vulkan renderer (once; false when one is installed already). It is used once [`set_native`] says so.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn install(s: Box<dyn ItemSink>) -> bool {
    SINK.set(s).is_ok()
}

/// Uses the installed sink (`item_path=native`) or the tesselator batches.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_native(on: bool) {
    NATIVE.store(on, Ordering::Relaxed);
}

/// The parameters of `draw_extruded`: its texture rectangle `u0 v0 u1 v1`, the resolution and the depth, as the bits of the floats, and the
/// geometry of the Item Model Fix (`FixedItem::id` and the coordinate mode; 0 is vanilla's slab): the key of a mesh.
pub type ExtrudedKey = ([u32; 4], [i32; 2], u32, u64);

thread_local! {
    /// The meshes made so far, by the sprite they extrude (the render thread's).
    static EXTRUDED: RefCell<HashMap<ExtrudedKey, Option<u32>>> = RefCell::new(HashMap::new());
}

/// The mesh handle of the extruded sprite `key`, built by `build` (which returns the six batches in drawing order) the first time. None when a
/// batch cannot be part of a mesh (logged once per sprite): the caller draws the tesselator batches, as the GL renderer does.
pub fn extruded_mesh(sink: &dyn ItemSink, key: ExtrudedKey, build: impl FnOnce() -> Vec<TessBuffer>) -> Option<u32> {
    if let Some(h) = EXTRUDED.with(|m| m.borrow().get(&key).copied()) {
        return h;
    }
    let batches = build();
    let h = match mesh_bytes(&batches) {
        Some(bytes) => Some(sink.register(bytes)),
        None => {
            eprintln!("[item_sink] an item mesh is not made of quads with texture coordinates and normals only; drawn as tesselator batches ({key:?})");
            None
        }
    };
    EXTRUDED.with(|m| m.borrow_mut().insert(key, h));
    h
}

/// The vertices of `batches` (each a `GL_QUADS` batch of textured, normal-carrying vertices, or an empty one: the fixed slab of a blank sprite has
/// empty side batches) one after the other as mesh bytes: a white colour word (the colour is the instance's) and a zero lightmap word. None when a
/// batch is not [`eligible`].
pub fn mesh_bytes(batches: &[TessBuffer]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(batches.iter().map(|b| b.data.len() * 4).sum());
    for b in batches {
        if !eligible(b) {
            return None;
        }
        append_mesh_bytes(&mut out, b);
    }
    Some(out)
}

/// Whether `b` can be part of a mesh: no vertex at all, or whole quads of textured vertices with normals, and neither a colour nor a lightmap coordinate (the
/// colour and the lightmap coordinate of a draw are the instance's).
pub fn eligible(b: &TessBuffer) -> bool {
    // (a batch without a vertex has no format: nothing to hold)
    if b.vertex_count == 0 {
        return b.data.is_empty();
    }
    b.mode == render_gl::gl::QUADS && b.textured && b.has_normals && !b.colored && !b.has_brightness && b.vertex_count % 4 == 0 && b.data.len() == b.vertex_count as usize * 8
}

/// Appends the vertices of the [`eligible`] batch `b` to mesh bytes `out`.
pub fn append_mesh_bytes(out: &mut Vec<u8>, b: &TessBuffer) {
    out.reserve(b.data.len() * 4);
    for v in b.data.as_chunks::<8>().0 {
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

/// A hasher for the byte keys of [`content_mesh`] (a multiply-and-rotate over eight bytes at a time: the keys are a few hundred bytes of
/// floats and the default hasher spends more than the cache saves).
#[derive(Default)]
struct WordHasher(u64);

impl std::hash::Hasher for WordHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in rest {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
}

type ContentMap = HashMap<Vec<u8>, u32, std::hash::BuildHasherDefault<WordHasher>>;

thread_local! {
    /// The meshes made from collected quads, by their vertex bytes (the render thread's).
    static CONTENT: RefCell<ContentMap> = RefCell::new(ContentMap::default());
}

/// The mesh handle of the vertex bytes `bytes` (made by [`mesh_bytes`] / [`append_mesh_bytes`]), registered the first time they are seen.
pub fn content_mesh(sink: &dyn ItemSink, bytes: &[u8]) -> u32 {
    if let Some(h) = CONTENT.with(|m| m.borrow().get(bytes).copied()) {
        return h;
    }
    let h = sink.register(bytes.to_vec());
    CONTENT.with(|m| m.borrow_mut().insert(bytes.to_vec(), h));
    h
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
        let bytes = mesh_bytes(&[b.clone(), b.clone()]).unwrap();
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

    /// A sink that counts what it is given.
    #[derive(Default)]
    struct Counting {
        registered: std::sync::Mutex<Vec<Vec<u8>>>,
    }

    impl ItemSink for Counting {
        fn register(&self, vertices: Vec<u8>) -> u32 {
            let mut r = self.registered.lock().unwrap();
            r.push(vertices);
            r.len() as u32 - 1
        }

        fn draw(&self, _handle: u32) {}
    }

    fn slab(u0: f32, w: i32) -> Vec<TessBuffer> {
        let mut t = Tesselator::new();
        let mut out = Vec::new();
        crate::entity_render::extruded_batches(&mut t, u0, 0.5, u0 + 0.0625, 0.5625, w, w, 0.0625, &mut |t| out.push(t.take()));
        out
    }

    #[test]
    fn an_extruded_sprite_is_six_batches_and_one_mesh_made_once() {
        let sink = Counting::default();
        let key = ([0.25f32.to_bits(), 0.5f32.to_bits(), 0.3125f32.to_bits(), 0.5625f32.to_bits()], [16, 16], 0.0625f32.to_bits(), 0);
        let a = extruded_mesh(&sink, key, || slab(0.25, 16));
        let b = extruded_mesh(&sink, key, || panic!("the second draw of a sprite builds nothing"));
        assert_eq!(a, b);
        let c = extruded_mesh(&sink, ([0; 4], [16, 16], 0, 0), || slab(0.0, 16));
        assert_ne!(a, c);
        let r = sink.registered.lock().unwrap();
        assert_eq!(r.len(), 2);
        // the two faces and a quad for every pixel edge of the four sides
        assert_eq!(r[0].len(), (2 + 4 * 16) * 4 * 32);
        // the first quad is the front face (u0 at its first corner), the last vertex belongs to the bottom edges
        let word = |i: usize| u32::from_le_bytes(r[0][i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(f32::from_bits(word(3)), 0.25);
        assert_eq!(word(6), 127 << 16);
        let last = r[0].len() / 4 - 8;
        assert_eq!(word(last + 6) & 0xFF00, 0x8100, "the bottom side's normal is (0, -127, 0)");
    }

    #[test]
    fn the_same_vertices_are_one_mesh() {
        let sink = Counting::default();
        let bytes = mesh_bytes(&slab(0.125, 4)).unwrap();
        let a = content_mesh(&sink, &bytes);
        let b = content_mesh(&sink, &bytes.clone());
        let other = mesh_bytes(&slab(0.375, 4)).unwrap();
        let c = content_mesh(&sink, &other);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(sink.registered.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_batch_with_a_colour_or_a_lightmap_coordinate_is_not_eligible() {
        let mut t = Tesselator::new();
        t.begin();
        t.normal(0.0, 1.0, 0.0);
        t.vertex_uv(0.0, 0.0, 0.0, 0.0, 0.0);
        t.vertex_uv(1.0, 0.0, 0.0, 0.0, 0.0);
        t.vertex_uv(1.0, 1.0, 0.0, 0.0, 0.0);
        t.vertex_uv(0.0, 1.0, 0.0, 0.0, 0.0);
        let plain = t.take();
        assert!(eligible(&plain));
        let mut colored = plain.clone();
        colored.colored = true;
        assert!(!eligible(&colored));
        let mut lit = plain.clone();
        lit.has_brightness = true;
        assert!(!eligible(&lit));
        let mut tris = plain.clone();
        tris.mode = render_gl::gl::TRIANGLES;
        assert!(!eligible(&tris));
        let mut flat = plain.clone();
        flat.has_normals = false;
        assert!(!eligible(&flat));
    }

    /// The crash of v0.6.10: the fixed slab of a blank sprite has four empty side batches (no texture or normal flag), and the mesh asserted.
    #[test]
    fn empty_batches_are_part_of_a_mesh_and_a_bad_batch_is_a_fallback_not_a_panic() {
        let mut t = Tesselator::new();
        t.begin();
        let empty = t.take();
        assert!(eligible(&empty));
        let quad = slab(0.25, 1).remove(0);
        let bytes = mesh_bytes(&[quad.clone(), empty.clone(), empty]).unwrap();
        assert_eq!(bytes.len(), 4 * 32);
        let mut bad = quad.clone();
        bad.colored = true;
        assert!(mesh_bytes(&[quad, bad.clone()]).is_none());
        let sink = Counting::default();
        let key = ([1; 4], [16, 16], 0, 7);
        assert_eq!(extruded_mesh(&sink, key, || vec![bad]), None);
        assert_eq!(extruded_mesh(&sink, key, || panic!("a refused mesh is remembered")), None);
        assert!(sink.registered.lock().unwrap().is_empty());
    }
}
