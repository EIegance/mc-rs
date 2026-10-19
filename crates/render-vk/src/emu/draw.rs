//! Turning GL draws into bytes the shader reads: the tesselator-layout vertex (32 bytes) that immediate mode writes, the quad index
//! pattern (`GL_QUADS` -> two triangles), the uniform block (matrices and fog) and the push constants (current colour, current
//! texture coordinates, flag word). Pure: the layouts here are the ones `emu.wgsl` declares, and the tests pin them.

use super::glenum as g;
use super::pipeline::Prim;
use super::state::{GlState, VertexInputs, VERTEX_STRIDE};

/// The uniform block `Ub` of `emu.wgsl`: `proj`, `mv`, `tex0`, `tex1` (4 x 64 bytes), `fog_color` (vec4), `fog` (start, end, density, 1 / (end - start)).
pub const UB_SIZE: usize = 288;
pub const UB_OFF_PROJ: usize = 0;
pub const UB_OFF_MV: usize = 64;
pub const UB_OFF_TEX0: usize = 128;
pub const UB_OFF_TEX1: usize = 192;
pub const UB_OFF_FOG_COLOR: usize = 256;
pub const UB_OFF_FOG: usize = 272;

/// The push-constant block `Pc` of `emu.wgsl`: `color` vec4 @ 0, `uv0` vec2 @ 16, `uv1` vec2 @ 24, `flags` u32 @ 32, `alpha_ref` f32 @ 36.
pub const PUSH_SIZE: usize = 48;

fn put_f32s(out: &mut [u8], off: usize, vals: &[f32]) {
    for (i, v) in vals.iter().enumerate() {
        out[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// The uniform block for the current state (matrices as GL holds them, fog parameters).
pub fn build_uniform(st: &GlState) -> [u8; UB_SIZE] {
    let mut out = [0u8; UB_SIZE];
    let [proj, mv, t0, t1] = st.matrices();
    put_f32s(&mut out, UB_OFF_PROJ, &proj.0);
    put_f32s(&mut out, UB_OFF_MV, &mv.0);
    put_f32s(&mut out, UB_OFF_TEX0, &t0.0);
    put_f32s(&mut out, UB_OFF_TEX1, &t1.0);
    put_f32s(&mut out, UB_OFF_FOG_COLOR, &st.fog.color);
    put_f32s(&mut out, UB_OFF_FOG, &[st.fog.start, st.fog.end, st.fog.density, st.fog.inv_range()]);
    out
}

/// The push constants of one draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub color: [f32; 4],
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
    pub flags: u32,
    pub alpha_ref: f32,
}

impl Push {
    /// The draw's constants from the state: the current colour and coordinates (used for the attributes the vertices do not carry) and the flag word.
    pub fn of(st: &GlState, from_vertex: VertexInputs) -> Push {
        Push {
            color: st.color,
            uv0: st.texcoord[0],
            uv1: st.texcoord[1],
            flags: st.flags(from_vertex),
            alpha_ref: st.alpha_ref.clamp(0.0, 1.0),
        }
    }

    pub fn to_bytes(&self) -> [u8; PUSH_SIZE] {
        let mut out = [0u8; PUSH_SIZE];
        put_f32s(&mut out, 0, &self.color);
        put_f32s(&mut out, 16, &self.uv0);
        put_f32s(&mut out, 24, &self.uv1);
        out[32..36].copy_from_slice(&self.flags.to_le_bytes());
        put_f32s(&mut out, 36, &[self.alpha_ref]);
        out
    }
}

/// The vertices a draw can use of `n` given: `GL_QUADS` ignores an incomplete last quad, triangles an incomplete last triangle, a strip
/// or fan needs three.
pub fn usable_vertices(prim: Prim, n: i32) -> usize {
    let n = n.max(0) as usize;
    match prim {
        Prim::Quads => n / 4 * 4,
        Prim::Triangles => n / 3 * 3,
        Prim::Strip | Prim::Fan => {
            if n >= 3 {
                n
            } else {
                0
            }
        }
    }
}

/// The index pattern of `quads` quads: vertices `4q .. 4q+3` make the triangles `(0 1 2)` and `(0 2 3)` (GL splits a quad along the same diagonal
/// for flat quads; the texture and colour interpolate identically on both triangles of a planar parallelogram).
pub fn quad_indices(quads: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(quads * 6);
    for q in 0..quads as u32 {
        let b = q * 4;
        out.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    out
}

/// One quad's indices: how many an N-vertex `GL_QUADS` draw reads.
pub fn quad_index_count(vertices: usize) -> u32 {
    (vertices / 4 * 6) as u32
}

/// `v` (a colour component, 0..1) as an unsigned byte, rounded and clamped.
pub fn unorm8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The batch `glBegin` .. `glEnd` collected, ready to draw.
pub struct ImmediateBatch<'a> {
    pub mode: u32,
    pub vertices: &'a [u8],
    pub count: usize,
    pub inputs: VertexInputs,
    /// The colour of every vertex when it never changed inside the batch (else the vertices carry their own).
    pub color: [f32; 4],
    pub uv1: [f32; 2],
}

/// [`ImmediateBatch`] with the vertex bytes owned.
pub struct OwnedBatch {
    pub mode: u32,
    pub vertices: Vec<u8>,
    pub count: usize,
    pub inputs: VertexInputs,
    pub color: [f32; 4],
    pub uv1: [f32; 2],
}

/// Immediate mode: `glBegin` .. `glVertex*` .. `glEnd` writes the tesselator's vertex layout, taking each attribute from the current values.
#[derive(Default)]
pub struct Immediate {
    pub active: bool,
    mode: u32,
    bytes: Vec<u8>,
    count: usize,
    first_color: [f32; 4],
    color_varies: bool,
    first_uv1: [f32; 2],
    uv1_varies: bool,
}

impl Immediate {
    pub fn begin(&mut self, mode: u32) {
        self.active = true;
        self.mode = mode;
        self.bytes.clear();
        self.count = 0;
        self.color_varies = false;
        self.uv1_varies = false;
    }

    /// `glVertex3*`: the position and the current colour, texture coordinates (unit 0, and unit 1 as raw shorts) and normal.
    pub fn vertex(&mut self, pos: [f32; 3], st: &GlState) {
        if self.count == 0 {
            self.first_color = st.color;
            self.first_uv1 = st.texcoord[1];
        } else {
            if st.color != self.first_color {
                self.color_varies = true;
            }
            if st.texcoord[1] != self.first_uv1 {
                self.uv1_varies = true;
            }
        }
        let mut v = [0u8; VERTEX_STRIDE];
        put_f32s(&mut v, 0, &pos);
        put_f32s(&mut v, 12, &st.texcoord[0]);
        for (i, c) in st.color.iter().enumerate() {
            v[20 + i] = unorm8(*c);
        }
        for (i, n) in st.normal.iter().enumerate() {
            v[24 + i] = (n.clamp(-1.0, 1.0) * 127.0) as i8 as u8;
        }
        for (i, t) in st.texcoord[1].iter().enumerate() {
            let s = t.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            v[28 + i * 2..28 + i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
        self.bytes.extend_from_slice(&v);
        self.count += 1;
    }

    /// `glEnd` for the emulator: the batch with its vertex bytes moved out (give them back with [`Immediate::recycle`] to keep the allocation).
    pub fn finish(&mut self) -> OwnedBatch {
        self.active = false;
        OwnedBatch {
            mode: self.mode,
            vertices: std::mem::take(&mut self.bytes),
            count: self.count,
            inputs: VertexInputs { color: self.color_varies, uv0: true, uv1: self.uv1_varies },
            color: self.first_color,
            uv1: self.first_uv1,
        }
    }

    pub fn recycle(&mut self, mut bytes: Vec<u8>) {
        bytes.clear();
        self.bytes = bytes;
    }

    /// `glEnd`: the batch (empty when nothing was drawn).
    pub fn end(&mut self) -> ImmediateBatch<'_> {
        self.active = false;
        ImmediateBatch {
            mode: self.mode,
            vertices: &self.bytes,
            count: self.count,
            inputs: VertexInputs { color: self.color_varies, uv0: true, uv1: self.uv1_varies },
            color: self.first_color,
            uv1: self.first_uv1,
        }
    }
}

/// Whether `mode` can be a `glBegin` mode the emulator draws (the rest is counted unsupported at `glEnd`).
pub fn drawable_mode(mode: u32) -> bool {
    Prim::of(mode).is_some()
}

/// The default `GL_QUADS` mode, for tests.
pub const QUADS: u32 = g::QUADS;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::matrix::Mat4;

    fn f32_at(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }

    #[test]
    fn quads_become_two_triangles_each() {
        assert_eq!(quad_indices(0), Vec::<u32>::new());
        assert_eq!(quad_indices(1), vec![0, 1, 2, 0, 2, 3]);
        assert_eq!(quad_indices(2), vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        let many = quad_indices(1000);
        assert_eq!(many.len(), 6000);
        assert_eq!(&many[5994..], &[3996, 3997, 3998, 3996, 3998, 3999]);
        assert!(many.iter().all(|&i| i < 4000));
    }

    #[test]
    fn the_usable_vertex_counts() {
        assert_eq!(usable_vertices(Prim::Quads, 10), 8);
        assert_eq!(usable_vertices(Prim::Quads, 3), 0);
        assert_eq!(usable_vertices(Prim::Triangles, 8), 6);
        assert_eq!(usable_vertices(Prim::Strip, 2), 0);
        assert_eq!(usable_vertices(Prim::Strip, 5), 5);
        assert_eq!(usable_vertices(Prim::Fan, 3), 3);
        assert_eq!(usable_vertices(Prim::Fan, -4), 0);
        assert_eq!(quad_index_count(8), 12);
        assert_eq!(quad_index_count(7), 6);
    }

    #[test]
    fn the_uniform_block_layout_matches_the_shader() {
        let mut st = GlState::default();
        st.projection.mult(&Mat4::translate(1.0, 2.0, 3.0));
        st.modelview.mult(&Mat4::scale(4.0, 5.0, 6.0));
        st.texture[0].mult(&Mat4::translate(0.5, 0.0, 0.0));
        st.texture[1].mult(&Mat4::scale(0.25, 0.25, 0.25));
        st.fog.start = 10.0;
        st.fog.end = 30.0;
        st.fog.density = 0.5;
        st.fog.color = [0.1, 0.2, 0.3, 1.0];
        let b = build_uniform(&st);
        assert_eq!(b.len(), 288);
        // column-major: the translation is the fourth column
        assert_eq!(f32_at(&b, UB_OFF_PROJ + 12 * 4), 1.0);
        assert_eq!(f32_at(&b, UB_OFF_PROJ + 14 * 4), 3.0);
        assert_eq!(f32_at(&b, UB_OFF_MV), 4.0);
        assert_eq!(f32_at(&b, UB_OFF_MV + 5 * 4), 5.0);
        assert_eq!(f32_at(&b, UB_OFF_MV + 10 * 4), 6.0);
        assert_eq!(f32_at(&b, UB_OFF_TEX0 + 12 * 4), 0.5);
        assert_eq!(f32_at(&b, UB_OFF_TEX1), 0.25);
        assert_eq!(f32_at(&b, UB_OFF_FOG_COLOR), 0.1);
        assert_eq!(f32_at(&b, UB_OFF_FOG_COLOR + 8), 0.3);
        assert_eq!(f32_at(&b, UB_OFF_FOG), 10.0);
        assert_eq!(f32_at(&b, UB_OFF_FOG + 4), 30.0);
        assert_eq!(f32_at(&b, UB_OFF_FOG + 8), 0.5);
        assert_eq!(f32_at(&b, UB_OFF_FOG + 12), 0.05);
        assert_eq!(UB_OFF_FOG + 16, UB_SIZE);
    }

    #[test]
    fn the_push_constants_layout_matches_the_shader() {
        let p = Push { color: [1.0, 2.0, 3.0, 4.0], uv0: [5.0, 6.0], uv1: [7.0, 8.0], flags: 0xA5, alpha_ref: 0.5 };
        let b = p.to_bytes();
        assert_eq!(b.len(), PUSH_SIZE);
        assert_eq!(f32_at(&b, 0), 1.0);
        assert_eq!(f32_at(&b, 12), 4.0);
        assert_eq!(f32_at(&b, 16), 5.0);
        assert_eq!(f32_at(&b, 20), 6.0);
        assert_eq!(f32_at(&b, 24), 7.0);
        assert_eq!(f32_at(&b, 28), 8.0);
        assert_eq!(u32::from_le_bytes(b[32..36].try_into().unwrap()), 0xA5);
        assert_eq!(f32_at(&b, 36), 0.5);
        assert_eq!(&b[40..], &[0u8; 8]);
    }

    #[test]
    fn push_takes_the_current_values_and_clamps_the_alpha_reference() {
        let mut st = GlState::default();
        st.color = [0.25, 0.5, 0.75, 1.0];
        st.texcoord = [[0.5, 0.25], [240.0, 16.0]];
        st.alpha_ref = 1.5;
        let p = Push::of(&st, VertexInputs { color: true, uv0: false, uv1: false });
        assert_eq!(p.color, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(p.uv1, [240.0, 16.0]);
        assert_eq!(p.alpha_ref, 1.0);
        assert_ne!(p.flags & crate::emu::state::FLAG_VERTEX_COLOR, 0);
        st.alpha_ref = -1.0;
        assert_eq!(Push::of(&st, VertexInputs::default()).alpha_ref, 0.0);
    }

    #[test]
    fn an_immediate_vertex_is_the_tesselators_32_bytes() {
        let mut st = GlState::default();
        st.color = [1.0, 0.5, 0.0, 0.25];
        st.texcoord = [[0.125, 0.75], [240.0, 16.0]];
        st.normal = [0.0, 1.0, -1.0];
        let mut im = Immediate::default();
        im.begin(g::QUADS);
        im.vertex([1.0, 2.0, 3.0], &st);
        let b = im.end();
        assert_eq!(b.count, 1);
        assert_eq!(b.vertices.len(), 32);
        let v = b.vertices;
        assert_eq!((f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)), (1.0, 2.0, 3.0));
        assert_eq!((f32_at(v, 12), f32_at(v, 16)), (0.125, 0.75));
        assert_eq!(&v[20..24], &[255, 128, 0, 64]);
        assert_eq!(&v[24..27], &[0, 127, 129]);
        assert_eq!(i16::from_le_bytes([v[28], v[29]]), 240);
        assert_eq!(i16::from_le_bytes([v[30], v[31]]), 16);
        // a batch whose colour never changed takes it from the push constants
        assert!(!b.inputs.color && b.inputs.uv0 && !b.inputs.uv1);
        assert_eq!(b.color, [1.0, 0.5, 0.0, 0.25]);
        assert_eq!(b.uv1, [240.0, 16.0]);
    }

    #[test]
    fn a_colour_change_inside_the_batch_puts_the_colours_in_the_vertices() {
        let mut st = GlState::default();
        let mut im = Immediate::default();
        im.begin(g::TRIANGLES);
        st.color = [1.0, 0.0, 0.0, 1.0];
        im.vertex([0.0; 3], &st);
        im.vertex([1.0, 0.0, 0.0], &st);
        st.color = [0.0, 1.0, 0.0, 1.0];
        im.vertex([0.0, 1.0, 0.0], &st);
        let b = im.end();
        assert!(b.inputs.color);
        assert_eq!(b.count, 3);
        assert_eq!(&b.vertices[20..24], &[255, 0, 0, 255]);
        assert_eq!(&b.vertices[64 + 20..64 + 24], &[0, 255, 0, 255]);
        // the next batch starts clean
        im.begin(g::QUADS);
        im.vertex([0.0; 3], &st);
        assert!(!im.end().inputs.color);
        // two vertices of one colour: the colour is not per vertex
        im.begin(g::QUADS);
        im.vertex([0.0; 3], &st);
        im.vertex([1.0; 3], &st);
        assert!(!im.end().inputs.color);
    }

    #[test]
    fn a_lightmap_coordinate_change_inside_the_batch_is_noticed() {
        let mut st = GlState::default();
        let mut im = Immediate::default();
        im.begin(g::QUADS);
        st.texcoord[1] = [0.0, 0.0];
        im.vertex([0.0; 3], &st);
        st.texcoord[1] = [240.0, 240.0];
        im.vertex([0.0; 3], &st);
        assert!(im.end().inputs.uv1);
        im.begin(g::QUADS);
        im.vertex([0.0; 3], &st);
        im.vertex([0.0; 3], &st);
        assert!(!im.end().inputs.uv1);
    }

    #[test]
    fn colours_round_and_clamp() {
        assert_eq!(unorm8(0.0), 0);
        assert_eq!(unorm8(1.0), 255);
        assert_eq!(unorm8(0.5), 128);
        assert_eq!(unorm8(-3.0), 0);
        assert_eq!(unorm8(9.0), 255);
        assert_eq!(unorm8(0.2), 51);
    }

    #[test]
    fn only_the_triangle_family_is_drawable_for_now() {
        assert!(drawable_mode(g::QUADS) && drawable_mode(g::TRIANGLES) && drawable_mode(g::TRIANGLE_FAN));
        assert!(!drawable_mode(g::LINES) && !drawable_mode(g::LINE_STRIP) && !drawable_mode(g::POINTS));
    }
}
