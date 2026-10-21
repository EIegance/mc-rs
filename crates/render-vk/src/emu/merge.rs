//! Merged draws (N2 / N5, `docs/CLIENT_PERF_VULKAN.md` 6.1a): consecutive draws that bind exactly the same state become one draw.
//!
//! The GUI, the text and the per-frame sky geometry are many small draws (a glyph is a `glBegin(GL_TRIANGLE_STRIP)` of four vertices, a slot
//! or a cloud cell a tesselator batch of a few quads) under one state. Each was a draw of its own: a uniform block built and compared, the
//! dynamic state, the push constants, a ring slice and a `vkCmdDraw`. Here a draw whose state equals the batch in progress only appends its
//! triangles; the batch is recorded as one non-indexed triangle list when anything else is recorded (another draw, a clear, an upload, a
//! native pass, the entity batches, the end of the frame).
//!
//! **Why the picture is the same:** a batch only takes draws with the same pipeline, dynamic state, uniform block (byte for byte),
//! textures, viewport and push constants (byte for byte, leaving out the fields the shader does not read because the vertices carry them:
//! [`canonical_push`]). Its triangles are the ones Vulkan assembles from each draw, with their vertices in the same order (a quad's two
//! triangles as the quad index pattern makes them, a strip's as Vulkan's strip rule), and Vulkan rasterises the primitives of one draw in
//! order, so every fragment sees the same inputs and the same framebuffer it saw before.
//!
//! Draws that are not merged: lines (already in clip space), the logic-op passes, display-list meshes (their draws are merged when the list is
//! compiled instead: [`super::list::DisplayList::push_draw`]), fans, and draws bigger than [`MAX_JOIN`] vertices (recorded as they come).

use super::draw::{Push, PUSH_SIZE, UB_SIZE};
use super::matrix::Mat4;
use super::pipeline::{DynState, PipelineKey, Prim};
use super::state::{VertexInputs, VERTEX_STRIDE};

/// The most vertices a draw may have to join a batch (a bigger one is recorded on its own: copying it gains nothing).
pub const MAX_JOIN: usize = 1024;
/// A batch is recorded once it holds this many vertices.
pub const MAX_BATCH: usize = 48 * 1024;

/// The flags of the push constants that say an attribute comes from the vertices (`emu.wgsl`).
const FLAG_VERTEX_COLOR: u32 = 64;
const FLAG_VERTEX_UV0: u32 = 128;
const FLAG_VERTEX_UV1: u32 = 256;
const FLAG_VERTEX_NORMAL: u32 = 512;
const FLAG_LIGHTING: u32 = 1024;

/// The inputs of an immediate-mode glyph (`glBegin` .. `glEnd` with texture coordinates per vertex and the colour set before).
pub const GLYPH_INPUTS: VertexInputs = VertexInputs { color: false, uv0: true, uv1: false, normal: true };

/// The push constants as the shader reads them: the current colour, texture coordinates and normal are left out (zero) where the vertices
/// carry them (or, for the normal, where lighting is off).
pub fn canonical_push(p: &Push) -> [u8; PUSH_SIZE] {
    let mut c = *p;
    if p.flags & FLAG_VERTEX_COLOR != 0 {
        c.color = [0.0; 4];
    }
    if p.flags & FLAG_VERTEX_UV0 != 0 {
        c.uv0 = [0.0; 2];
    }
    if p.flags & FLAG_VERTEX_UV1 != 0 {
        c.uv1 = [0.0; 2];
    }
    if p.flags & FLAG_VERTEX_NORMAL != 0 || p.flags & FLAG_LIGHTING == 0 {
        c.normal = [0.0; 3];
    }
    c.to_bytes()
}

/// Everything a recorded draw binds.
#[derive(Clone, Copy)]
pub struct Bound {
    pub key: PipelineKey,
    /// With the triangle-list topology.
    pub dynst: DynState,
    pub ub: [u8; UB_SIZE],
    pub push: Push,
    pub push_bytes: [u8; PUSH_SIZE],
    pub tex: [u32; 2],
    pub viewport: Option<[i32; 4]>,
}

impl Bound {
    pub fn same(&self, o: &Bound) -> bool {
        self.key == o.key && self.dynst == o.dynst && self.tex == o.tex && self.viewport == o.viewport && self.push_bytes == o.push_bytes && self.ub == o.ub
    }
}

/// The batch in progress.
pub struct Cur {
    pub bound: Bound,
    /// The profile tag of its first draw.
    pub tag: usize,
    /// For the glyph path ([`super::Inner::gui_glyph`]): the emulator's epoch, modelview, colour, unit-1 coordinate and the inputs of the last
    /// draw that joined. While the epoch is the same only pure commands came since, so a glyph under the same matrix, colour and coordinate
    /// would make the same [`Bound`] and joins without building it.
    pub epoch: u64,
    pub mv: Mat4,
    pub color: [f32; 4],
    pub uv1: [f32; 2],
    pub inputs: VertexInputs,
}

/// What the emulator keeps for merging.
#[derive(Default)]
pub struct MergeState {
    /// Merge consecutive draws (`gui_path=native`).
    pub draws: bool,
    /// Merge consecutive draws inside display lists when they are compiled (`sky_path=native`).
    pub lists: bool,
    pub cur: Option<Cur>,
    /// The batch's vertices (a triangle list, 32 bytes each).
    pub verts: Vec<u8>,
}

impl MergeState {
    /// Vertices in the batch in progress.
    pub fn pending_vertices(&self) -> usize {
        self.verts.len() / VERTEX_STRIDE
    }
}

/// Whether a draw of `n` vertices of `prim` can join a batch.
pub fn joinable(prim: Prim, n: usize) -> bool {
    n <= MAX_JOIN && matches!(prim, Prim::Quads | Prim::Triangles | Prim::Strip)
}

/// The vertex order of triangle `i` of a strip (Vulkan: `i, i + 1 + i % 2, i + 2 - i % 2`).
pub fn strip_triangle(i: usize) -> [usize; 3] {
    [i, i + 1 + i % 2, i + 2 - i % 2]
}

/// Appends the triangles of the `n` vertices `src` of `prim` to `out` as a triangle list, each with its vertices in the order Vulkan assembles
/// them. `n` is a usable count (`usable_vertices`).
pub fn expand_into(prim: Prim, src: &[u8], n: usize, out: &mut Vec<u8>) {
    let v = |i: usize| &src[i * VERTEX_STRIDE..(i + 1) * VERTEX_STRIDE];
    match prim {
        Prim::Triangles => out.extend_from_slice(&src[..n * VERTEX_STRIDE]),
        Prim::Quads => {
            out.reserve(n / 4 * 6 * VERTEX_STRIDE);
            // (the order of `quad_indices`, without its vector)
            for q in 0..n / 4 {
                let b = q * 4;
                for i in [b, b + 1, b + 2, b, b + 2, b + 3] {
                    out.extend_from_slice(v(i));
                }
            }
        }
        Prim::Strip => {
            out.reserve((n - 2) * 3 * VERTEX_STRIDE);
            for t in 0..n.saturating_sub(2) {
                for i in strip_triangle(t) {
                    out.extend_from_slice(v(i));
                }
            }
        }
        Prim::Fan => unreachable!("a fan is not joined"),
    }
}

/// The bits of a matrix are the same.
pub fn same_bits_mat(a: &Mat4, b: &Mat4) -> bool {
    a.0.iter().zip(b.0.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The bits of two float arrays are the same.
pub fn same_bits<const N: usize>(a: &[f32; N], b: &[f32; N]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verts(n: usize) -> Vec<u8> {
        (0..n).flat_map(|i| [i as u8; VERTEX_STRIDE]).collect()
    }

    fn order(out: &[u8]) -> Vec<u8> {
        out.chunks(VERTEX_STRIDE).map(|c| c[0]).collect()
    }

    #[test]
    fn quads_expand_as_the_quad_index_pattern() {
        let mut out = Vec::new();
        expand_into(Prim::Quads, &verts(8), 8, &mut out);
        assert_eq!(order(&out), vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        // the index buffer's pattern, for many quads
        let mut out = Vec::new();
        expand_into(Prim::Quads, &verts(200), 200, &mut out);
        let want: Vec<u8> = super::super::draw::quad_indices(50).into_iter().map(|i| i as u8).collect();
        assert_eq!(order(&out), want);
    }

    #[test]
    fn strips_expand_as_vulkan_assembles_them() {
        let mut out = Vec::new();
        expand_into(Prim::Strip, &verts(4), 4, &mut out);
        assert_eq!(order(&out), vec![0, 1, 2, 1, 3, 2]);
        out.clear();
        expand_into(Prim::Strip, &verts(6), 6, &mut out);
        assert_eq!(order(&out), vec![0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4]);
    }

    #[test]
    fn triangles_are_copied() {
        let mut out = vec![9u8; VERTEX_STRIDE];
        expand_into(Prim::Triangles, &verts(6), 6, &mut out);
        assert_eq!(order(&out), vec![9, 0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn only_small_lists_quads_and_strips_join() {
        assert!(joinable(Prim::Quads, 4));
        assert!(joinable(Prim::Strip, MAX_JOIN));
        assert!(joinable(Prim::Triangles, 3));
        assert!(!joinable(Prim::Fan, 4));
        assert!(!joinable(Prim::Quads, MAX_JOIN + 4));
    }

    #[test]
    fn the_canonical_push_leaves_out_what_the_vertices_carry() {
        let p = Push { color: [0.5; 4], uv0: [0.25; 2], uv1: [16.0; 2], normal: [0.0, 1.0, 0.0], flags: 0, alpha_ref: 0.1 };
        let all = canonical_push(&Push { flags: FLAG_VERTEX_COLOR | FLAG_VERTEX_UV0 | FLAG_VERTEX_UV1 | FLAG_LIGHTING | FLAG_VERTEX_NORMAL, ..p });
        let other = Push { color: [0.1; 4], uv0: [0.9; 2], uv1: [3.0; 2], normal: [1.0, 0.0, 0.0], ..p };
        assert_eq!(all, canonical_push(&Push { flags: FLAG_VERTEX_COLOR | FLAG_VERTEX_UV0 | FLAG_VERTEX_UV1 | FLAG_LIGHTING | FLAG_VERTEX_NORMAL, ..other }));
        // from the push constants: each one counts
        assert_ne!(canonical_push(&p), canonical_push(&Push { color: [0.1; 4], ..p }));
        assert_ne!(canonical_push(&p), canonical_push(&Push { uv0: [0.9; 2], ..p }));
        assert_ne!(canonical_push(&p), canonical_push(&Push { uv1: [3.0; 2], ..p }));
        assert_ne!(canonical_push(&p), canonical_push(&Push { alpha_ref: 0.2, ..p }));
        // the normal only with lighting on and no vertex normal
        assert_eq!(canonical_push(&p), canonical_push(&Push { normal: [1.0, 0.0, 0.0], ..p }));
        let lit = Push { flags: FLAG_LIGHTING, ..p };
        assert_ne!(canonical_push(&lit), canonical_push(&Push { normal: [1.0, 0.0, 0.0], ..lit }));
        // -0.0 and 0.0 are different bits
        assert_ne!(canonical_push(&Push { color: [0.0; 4], ..p }), canonical_push(&Push { color: [-0.0, 0.0, 0.0, 0.0], ..p }));
    }

    #[test]
    fn matrices_and_arrays_compare_by_bits() {
        let a = Mat4::IDENTITY;
        let mut b = Mat4::IDENTITY;
        assert!(same_bits_mat(&a, &b));
        b.0[1] = -0.0;
        assert!(!same_bits_mat(&a, &b));
        assert!(same_bits(&[1.0f32, 2.0], &[1.0, 2.0]));
        assert!(!same_bits(&[0.0f32], &[-0.0]));
        assert!(same_bits(&[f32::NAN], &[f32::NAN]));
    }
}
