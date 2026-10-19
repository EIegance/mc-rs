//! The part meshes of the native entity path (N1): the vertices of a model part's boxes in the tesselator's 32-byte layout (so the emulator's
//! pipelines and vertex input read them), and where they live in the device arena.
//!
//! A mesh is what the emulator's display list of the part holds: per quad four vertices with the position (already scaled), the texture
//! coordinate, white colour (the colour is the instance's), the quad's normal and a zero lightmap coordinate. The normal goes through the same
//! two conversions as in the list (`glNormal3b`: `(2 b + 1) / 255`, then the list packs `(byte)(n * 127)`), so a native part is lit with the
//! normals the emulated one has (`list::Batch::vertex`; a test compares the bytes).

use crate::emu::ring::Bump;
use crate::emu::state::{OFF_COLOR, OFF_NORMAL, OFF_UV0, OFF_UV1, VERTEX_STRIDE};

/// `glNormal3b(b)` followed by the display list's packing of the normal into a byte.
pub fn list_normal_byte(b: i8) -> i8 {
    let f = ((2.0 * f32::from(b) + 1.0) / 255.0).clamp(-1.0, 1.0);
    (f.clamp(-1.0, 1.0) * 127.0) as i8
}

/// What drawing a part's display list leaves in the GL state besides the pixels: the current normal (the last quad's, as `glNormal3b` converts
/// the byte) and the current texture coordinate (the last vertex'). Whatever is drawn next without setting them (the GUI's text, in a scene whose
/// code left lighting on) is lit with them, so a native part leaves them too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaves {
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// `glNormal3b`: signed bytes map to `(2 b + 1) / 255`.
pub fn normal_float(b: i8) -> f32 {
    ((2.0 * f32::from(b) + 1.0) / 255.0).clamp(-1.0, 1.0)
}

/// A mesh being built: quads, four vertices each.
#[derive(Default)]
pub struct MeshBuilder {
    bytes: Vec<u8>,
    last: Option<Leaves>,
}

impl MeshBuilder {
    pub fn new() -> MeshBuilder {
        MeshBuilder { bytes: Vec::new(), last: None }
    }

    /// One quad: positions, texture coordinates (both in vertex order) and the normal as `glNormal3b` was given it.
    pub fn quad(&mut self, pos: [[f32; 3]; 4], uv: [[f32; 2]; 4], normal: [i8; 3]) {
        let n = normal.map(list_normal_byte);
        self.last = Some(Leaves { normal: normal.map(normal_float), uv: uv[3] });
        for k in 0..4 {
            let mut v = [0u8; VERTEX_STRIDE];
            for (i, c) in pos[k].iter().enumerate() {
                v[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
            }
            v[OFF_UV0..OFF_UV0 + 4].copy_from_slice(&uv[k][0].to_le_bytes());
            v[OFF_UV0 + 4..OFF_UV0 + 8].copy_from_slice(&uv[k][1].to_le_bytes());
            v[OFF_COLOR..OFF_COLOR + 4].copy_from_slice(&[255; 4]);
            for (i, c) in n.iter().enumerate() {
                v[OFF_NORMAL + i] = *c as u8;
            }
            // (the lightmap coordinate stays zero: the instance has it)
            debug_assert_eq!(v[OFF_UV1..OFF_UV1 + 4], [0; 4]);
            self.bytes.extend_from_slice(&v);
        }
    }

    pub fn vertices(&self) -> usize {
        self.bytes.len() / VERTEX_STRIDE
    }

    /// What a draw of the mesh leaves in the GL state (the zero normal-and-coordinate default for a mesh with no quad).
    pub fn leaves(&self) -> Leaves {
        self.last.unwrap_or(Leaves { normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0] })
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// Where a mesh was put.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub chunk: usize,
    /// Byte offset in the chunk (a multiple of the vertex stride).
    pub offset: u64,
    /// The chunk did not exist before: the caller makes its buffer.
    pub new_chunk: bool,
}

/// The bookkeeping of the mesh arena: chunks of `chunk_bytes` (a mesh larger than that gets a chunk of its own size), meshes bump-allocated
/// in them and never freed (a mesh is as big as a model part; the distinct parts of a run are few).
pub struct ArenaPlan {
    chunk_bytes: u64,
    bumps: Vec<Bump>,
}

impl ArenaPlan {
    pub fn new(chunk_bytes: u64) -> ArenaPlan {
        ArenaPlan { chunk_bytes, bumps: Vec::new() }
    }

    /// Room for `size` bytes: in the last chunk if it fits, else in a new one.
    pub fn place(&mut self, size: u64) -> Placement {
        let align = VERTEX_STRIDE as u64;
        if let Some(last) = self.bumps.last_mut() {
            if let Some(offset) = last.alloc(size, align) {
                return Placement { chunk: self.bumps.len() - 1, offset, new_chunk: false };
            }
        }
        let cap = size.max(self.chunk_bytes);
        let mut bump = Bump { cap, off: 0 };
        let offset = bump.alloc(size, align).expect("a new chunk holds the mesh it was made for");
        self.bumps.push(bump);
        Placement { chunk: self.bumps.len() - 1, offset, new_chunk: true }
    }

    /// The size of chunk `i`.
    pub fn chunk_size(&self, i: usize) -> u64 {
        self.bumps[i].cap
    }

    pub fn chunks(&self) -> usize {
        self.bumps.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::glenum as g;
    use crate::emu::profile::Profile;
    use crate::emu::Inner;
    use std::sync::Weak;

    fn f32_at(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }

    #[test]
    fn a_quad_is_four_tesselator_vertices() {
        let mut m = MeshBuilder::new();
        m.quad(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 2.0, 0.0], [0.0, 2.0, 0.5]],
            [[0.0, 0.0], [0.25, 0.0], [0.25, 0.5], [0.0, 0.5]],
            [0, 0, 127],
        );
        assert_eq!(m.vertices(), 4);
        let b = m.finish();
        assert_eq!(b.len(), 4 * VERTEX_STRIDE);
        assert_eq!((f32_at(&b, 32), f32_at(&b, 36), f32_at(&b, 40)), (1.0, 0.0, 0.0));
        assert_eq!((f32_at(&b, 96 + 4), f32_at(&b, 96 + 8)), (2.0, 0.5));
        assert_eq!((f32_at(&b, 64 + OFF_UV0), f32_at(&b, 64 + OFF_UV0 + 4)), (0.25, 0.5));
        assert_eq!(&b[OFF_COLOR..OFF_COLOR + 4], &[255; 4]);
        assert_eq!(&b[OFF_NORMAL..OFF_NORMAL + 4], &[0, 0, 127, 0]);
        assert_eq!(&b[OFF_UV1..OFF_UV1 + 4], &[0; 4]);
    }

    #[test]
    fn a_mesh_leaves_the_last_quads_normal_and_the_last_vertex_uv() {
        let mut m = MeshBuilder::new();
        assert_eq!(m.leaves(), Leaves { normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0] });
        m.quad([[0.0; 3]; 4], [[0.0, 0.0], [0.1, 0.0], [0.1, 0.2], [0.0, 0.2]], [127, 0, 0]);
        m.quad([[0.0; 3]; 4], [[0.5, 0.5], [0.6, 0.5], [0.6, 0.7], [0.5, 0.75]], [0, -127, 0]);
        let l = m.leaves();
        assert_eq!(l.uv, [0.5, 0.75]);
        assert_eq!(l.normal[0], 1.0 / 255.0);
        assert_eq!(l.normal[1], -253.0 / 255.0);
        assert_eq!(normal_float(127), 1.0);
        assert_eq!(normal_float(-128), -1.0);
    }

    #[test]
    fn the_normal_goes_through_the_lists_two_conversions() {
        // glNormal3b(127) is exactly 1.0, glNormal3b(0) is 1/255, (-127) is -253/255 = -0.9922, which the list packs as -126
        assert_eq!(list_normal_byte(127), 127);
        assert_eq!(list_normal_byte(0), 0);
        assert_eq!(list_normal_byte(-127), -126);
        assert_eq!(list_normal_byte(-128), -127);
        assert_eq!(list_normal_byte(64), 64);
    }

    /// The bytes a part's display list holds in the emulator (the path N1 replaces) are the bytes the mesh builder makes.
    #[test]
    fn the_mesh_is_the_emulated_lists_vertices() {
        type TestQuad = ([[f32; 3]; 4], [[f32; 2]; 4], [i8; 3]);
        let quads: [TestQuad; 3] = [
            ([[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.5, 0.25, 0.0], [0.0, 0.25, 0.0]], [[0.0, 0.0], [0.125, 0.0], [0.125, 0.25], [0.0, 0.25]], [0, 0, -127]),
            ([[1.0, 2.0, 3.0], [1.0, 2.0, 4.0], [1.0, 3.0, 4.0], [1.0, 3.0, 3.0]], [[0.5, 0.5], [0.625, 0.5], [0.625, 0.75], [0.5, 0.75]], [127, 0, 0]),
            ([[-1.0, 0.0, 0.0], [-1.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]], [[0.75, 0.0], [0.75, 0.25], [1.0, 0.25], [1.0, 0.0]], [0, -127, 53]),
        ];
        let mut inner = Inner::new(None, Weak::new(), Profile::new(None));
        let id = inner.c_gen_lists(1);
        inner.c_new_list(id, g::COMPILE);
        let mut mesh = MeshBuilder::new();
        for (pos, uv, n) in quads {
            inner.c_begin(g::QUADS);
            inner.c_normal3b(n[0], n[1], n[2]);
            for k in 0..4 {
                inner.c_tex_coord2f(uv[k][0], uv[k][1]);
                inner.c_vertex(pos[k][0], pos[k][1], pos[k][2]);
            }
            inner.c_end();
            mesh.quad(pos, uv, n);
        }
        inner.c_end_list();
        let list = inner.lists.get(&id).expect("the list was made");
        assert_eq!(list.vertices, 12);
        assert_eq!(list.data, mesh.finish());
    }

    #[test]
    fn meshes_are_stride_aligned_and_a_full_chunk_starts_another() {
        let mut a = ArenaPlan::new(1000);
        let p0 = a.place(96);
        assert_eq!(p0, Placement { chunk: 0, offset: 0, new_chunk: true });
        let p1 = a.place(128);
        assert_eq!(p1, Placement { chunk: 0, offset: 96, new_chunk: false });
        assert_eq!(p1.offset % VERTEX_STRIDE as u64, 0);
        // 96 + 128 = 224; 224 + 768 = 992 fits; the next does not
        assert_eq!(a.place(768), Placement { chunk: 0, offset: 224, new_chunk: false });
        assert_eq!(a.place(64), Placement { chunk: 1, offset: 0, new_chunk: true });
        assert_eq!((a.chunks(), a.chunk_size(0), a.chunk_size(1)), (2, 1000, 1000));
    }

    #[test]
    fn a_mesh_larger_than_a_chunk_gets_a_chunk_of_its_size() {
        let mut a = ArenaPlan::new(256);
        a.place(32);
        let big = a.place(4096);
        assert_eq!(big, Placement { chunk: 1, offset: 0, new_chunk: true });
        assert_eq!(a.chunk_size(1), 4096);
        // the small ones go on in the big chunk's rest (it is the last)
        assert_eq!(a.place(32), Placement { chunk: 2, offset: 0, new_chunk: true });
    }
}
