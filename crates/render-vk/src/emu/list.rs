//! Display lists (`glNewList` .. `glEndList`): the commands between are recorded, not executed, and `glCallList` / `glCallLists` replays them
//! through the same command functions as live calls (so a list changes the state exactly as GL's does).
//!
//! The vertices of the draws in a list (immediate mode `glBegin` .. `glEnd` batches and `glDrawArrays` of the tesselator's arrays - GL reads the
//! client arrays when the list is compiled) are copied into the list. At the first replay with a frame in progress they become a static device
//! mesh (one device-local buffer per list, filled through the frame's upload command buffer) and the CPU copy is dropped; later replays draw from
//! the buffer without copying a vertex (terrain sections, the sky, the model parts of entities).
//!
//! What a vertex takes from the list and what from the state at replay time follows GL: an attribute (colour, normal, texture coordinates) that a
//! command *inside the list* set before the vertex is baked into it; one that no command in the list set is the *current value when the list is
//! called* (the model parts set no colour: the caller's tint applies). A batch whose vertices all got one colour keeps it as a constant.

use super::flat;
use super::glenum as g;
use super::pipeline::Prim;
use super::ring::Buffer;
use super::state::{VertexInputs, OFF_COLOR, OFF_NORMAL, OFF_UV0, OFF_UV1, VERTEX_STRIDE};

/// A command that is recorded in a list. Arguments are the ones the `c_*` function takes (the converted ones: `glColor4ub` is a `Color`).
#[derive(Clone, Debug)]
pub enum Op {
    Enable(u32, bool),
    ActiveTexture(u32),
    BlendFunc(u32, u32),
    DepthFunc(u32),
    DepthMask(bool),
    ColorMask([bool; 4]),
    ClearColor([f32; 4]),
    ClearDepth(f64),
    Clear(u32),
    CullFace(u32),
    AlphaFunc(u32, f32),
    ShadeModel(u32),
    Color([f32; 4]),
    Normal([f32; 3]),
    TexCoord([f32; 2]),
    MultiTexCoord(u32, [f32; 2]),
    Viewport([i32; 4]),
    MatrixMode(u32),
    LoadIdentity,
    PushMatrix,
    PopMatrix,
    Translate([f32; 3]),
    Scale([f32; 3]),
    Rotate([f32; 4]),
    Ortho([f64; 6]),
    MultMatrix(Box<[f32; 16]>),
    FogF(u32, f32),
    FogI(u32, i32),
    FogFv(u32, [f32; 4]),
    BindTexture(u32, u32),
    TexParameter(u32, u32, i64),
    Light(u32, u32, [f32; 4]),
    LightModel(u32, [f32; 4]),
    ColorMaterial(u32, u32),
    TexGeni(u32, u32, i32),
    TexGenfv(u32, u32, [f32; 4]),
    PolygonOffset(f32, f32),
    LineWidth(f32),
    LogicOp(u32),
    CallList(u32),
    CallLists(Vec<u32>),
    Draw(DrawOp),
}

/// One draw in a list: the vertices are `count` vertices at `first` of the list's vertex data (and, once uploaded, of its mesh).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawOp {
    pub mode: u32,
    pub first: u32,
    pub count: u32,
    /// Which attributes the vertices carry; the others are the current values at replay (the colour and unit-1 coordinates may instead be
    /// the constants below).
    pub inputs: VertexInputs,
    pub color: Option<[f32; 4]>,
    pub uv1: Option<[f32; 2]>,
    /// The baked colours or normals differ inside a primitive: `GL_FLAT` at replay would need the copy of `flat.rs`.
    pub varies: bool,
}

/// A compiled list.
#[derive(Default)]
pub struct DisplayList {
    pub ops: Vec<Op>,
    /// The vertices of all its draws until they are uploaded.
    pub data: Vec<u8>,
    pub vertices: usize,
    /// The device copy of `data` (made at the first replay in a frame).
    pub mesh: Option<Buffer>,
    /// Merge a draw into the draw just before it when nothing lies between them and they take the same attributes (`sky_path=native`, N5:
    /// see [`DrawOp::takes`]).
    pub merge: bool,
}

impl DisplayList {
    /// Appends a draw whose `count` vertices are `bytes`.
    pub fn push_draw(&mut self, mode: u32, bytes: &[u8], count: usize, inputs: VertexInputs, color: Option<[f32; 4]>, uv1: Option<[f32; 2]>) {
        let first = self.vertices as u32;
        let varies = flat::varies(mode, bytes, count, inputs.color, inputs.normal);
        self.data.extend_from_slice(&bytes[..count * VERTEX_STRIDE]);
        self.vertices += count;
        let d = DrawOp { mode, first, count: count as u32, inputs, color, uv1, varies };
        if self.merge {
            if let Some(Op::Draw(prev)) = self.ops.last_mut() {
                if prev.takes(&d) {
                    prev.count += d.count;
                    prev.varies |= d.varies;
                    return;
                }
            }
        }
        self.ops.push(Op::Draw(d));
    }
}

impl DrawOp {
    /// `next`, recorded right after this draw with nothing between, can be drawn by this one: the same independent quads or triangles
    /// (whole ones in both), the next vertices of the list's data, the same attributes from the vertices and the same constants (bit for
    /// bit). At replay both would be one state, so one draw of both draws the same triangles in the same order.
    pub fn takes(&self, next: &DrawOp) -> bool {
        let group = match self.mode {
            g::QUADS => 4,
            g::TRIANGLES => 3,
            _ => return false,
        };
        let bits4 = |c: Option<[f32; 4]>| c.map(|c| c.map(f32::to_bits));
        let bits2 = |c: Option<[f32; 2]>| c.map(|c| c.map(f32::to_bits));
        next.mode == self.mode
            && self.count.is_multiple_of(group)
            && next.count.is_multiple_of(group)
            && next.first == self.first + self.count
            && next.inputs == self.inputs
            && bits4(self.color) == bits4(next.color)
            && bits2(self.uv1) == bits2(next.uv1)
    }
}

/// The attributes a command inside the list has set so far (`None`: not set by the list, so the replay-time value applies).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attrs {
    pub color: Option<[f32; 4]>,
    pub normal: Option<[f32; 3]>,
    pub uv0: Option<[f32; 2]>,
    pub uv1: Option<[f32; 2]>,
}

/// A `glBegin` .. `glEnd` batch being collected inside a list.
pub struct Batch {
    pub mode: u32,
    bytes: Vec<u8>,
    count: usize,
    /// How many vertices had each attribute set by the list (colour, normal, uv0, uv1).
    set: [usize; 4],
    first_color: Option<[u8; 4]>,
    first_color_f: Option<[f32; 4]>,
    color_varies: bool,
    first_uv1: Option<[i16; 2]>,
    uv1_varies: bool,
}

/// A finished batch, ready to be a [`DrawOp`] (`mixed`: some vertices set an attribute and some did not, which GL would resolve at replay
/// time per vertex; here the unset ones keep the compile-time default).
pub struct Finished {
    pub mode: u32,
    pub bytes: Vec<u8>,
    pub count: usize,
    pub inputs: VertexInputs,
    pub color: Option<[f32; 4]>,
    pub uv1: Option<[f32; 2]>,
    pub mixed: bool,
}

fn unorm8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Batch {
    pub fn new(mode: u32) -> Batch {
        Batch { mode, bytes: Vec::new(), count: 0, set: [0; 4], first_color: None, first_color_f: None, color_varies: false, first_uv1: None, uv1_varies: false }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// `glVertex3f` inside the list: the position with the attributes the list has set (and GL's defaults for the others).
    pub fn vertex(&mut self, pos: [f32; 3], cur: &Attrs) {
        let mut v = [0u8; VERTEX_STRIDE];
        for (i, c) in pos.iter().enumerate() {
            v[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
        let uv0 = cur.uv0.unwrap_or([0.0; 2]);
        v[OFF_UV0..OFF_UV0 + 4].copy_from_slice(&uv0[0].to_le_bytes());
        v[OFF_UV0 + 4..OFF_UV0 + 8].copy_from_slice(&uv0[1].to_le_bytes());
        let col = cur.color.map_or([255u8; 4], |c| c.map(unorm8));
        v[OFF_COLOR..OFF_COLOR + 4].copy_from_slice(&col);
        let n = cur.normal.unwrap_or([0.0, 0.0, 1.0]);
        for (i, c) in n.iter().enumerate() {
            v[OFF_NORMAL + i] = (c.clamp(-1.0, 1.0) * 127.0) as i8 as u8;
        }
        let l = cur.uv1.unwrap_or([0.0; 2]).map(|t| t.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16);
        v[OFF_UV1..OFF_UV1 + 2].copy_from_slice(&l[0].to_le_bytes());
        v[OFF_UV1 + 2..OFF_UV1 + 4].copy_from_slice(&l[1].to_le_bytes());
        if cur.color.is_some() {
            self.set[0] += 1;
            match self.first_color {
                None => {
                    self.first_color = Some(col);
                    self.first_color_f = cur.color;
                }
                Some(f) if f != col => self.color_varies = true,
                _ => {}
            }
        }
        self.set[1] += usize::from(cur.normal.is_some());
        self.set[2] += usize::from(cur.uv0.is_some());
        if cur.uv1.is_some() {
            self.set[3] += 1;
            match self.first_uv1 {
                None => self.first_uv1 = Some(l),
                Some(f) if f != l => self.uv1_varies = true,
                _ => {}
            }
        }
        self.bytes.extend_from_slice(&v);
        self.count += 1;
    }

    /// `glEnd` inside the list.
    pub fn finish(self) -> Finished {
        let n = self.count;
        let all = |k: usize| n > 0 && self.set[k] == n;
        let mixed = (0..4).any(|k| self.set[k] != 0 && self.set[k] != n);
        // colour: all set and equal -> a constant; all set and different (or some set) -> per vertex; none set -> the replay-time colour
        let color_baked = self.set[0] > 0;
        let (color, color_vertex) = if color_baked && !self.color_varies && all(0) {
            (self.first_color_f, false)
        } else {
            (None, color_baked)
        };
        let uv1_baked = self.set[3] > 0;
        let (uv1, uv1_vertex) = if uv1_baked && !self.uv1_varies && all(3) { (self.first_uv1.map(|l| [f32::from(l[0]), f32::from(l[1])]), false) } else { (None, uv1_baked) };
        Finished {
            mode: self.mode,
            bytes: self.bytes,
            count: n,
            inputs: VertexInputs { color: color_vertex, uv0: self.set[2] > 0, uv1: uv1_vertex, normal: self.set[1] > 0 },
            color,
            uv1,
            mixed,
        }
    }
}

/// A list being compiled.
pub struct Compiling {
    pub id: u32,
    /// `GL_COMPILE_AND_EXECUTE`: the list is replayed when it ends.
    pub execute: bool,
    pub list: DisplayList,
    pub cur: Attrs,
    pub batch: Option<Batch>,
}

impl Compiling {
    pub fn new(id: u32, mode: u32) -> Compiling {
        Compiling { id, execute: mode == g::COMPILE_AND_EXECUTE, list: DisplayList::default(), cur: Attrs::default(), batch: None }
    }

    pub fn push(&mut self, op: Op) {
        self.list.ops.push(op);
    }
}

/// Whether the mode is one a list can hold as a static mesh (the triangle family; lines depend on the matrices at replay).
pub fn meshable(mode: u32) -> bool {
    Prim::of(mode).is_some()
}

/// The ids of a `glCallLists(n, type, lists)` array (the list base is 0). `None` for a type that holds no ids.
///
/// # Safety
/// `lists` must point to `n` values of `ty`.
pub unsafe fn read_list_ids(n: i32, ty: u32, lists: *const std::ffi::c_void) -> Option<Vec<u32>> {
    if n <= 0 || lists.is_null() {
        return Some(Vec::new());
    }
    let n = n as usize;
    macro_rules! ids {
        ($t:ty) => {{
            // SAFETY: the caller's contract
            let s = unsafe { std::slice::from_raw_parts(lists as *const $t, n) };
            s.iter().map(|v| *v as u32).collect()
        }};
    }
    Some(match ty {
        g::BYTE => ids!(i8),
        g::UNSIGNED_BYTE => ids!(u8),
        g::SHORT => ids!(i16),
        g::UNSIGNED_SHORT => ids!(u16),
        g::INT => ids!(i32),
        g::UNSIGNED_INT => ids!(u32),
        g::FLOAT => ids!(f32),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_at(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }

    #[test]
    fn a_vertex_takes_the_attributes_the_list_set_and_defaults_for_the_rest() {
        let mut b = Batch::new(g::QUADS);
        let cur = Attrs { normal: Some([0.0, 1.0, 0.0]), uv0: Some([0.25, 0.5]), ..Attrs::default() };
        b.vertex([1.0, 2.0, 3.0], &cur);
        let f = b.finish();
        assert_eq!(f.count, 1);
        let v = &f.bytes;
        assert_eq!((f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)), (1.0, 2.0, 3.0));
        assert_eq!((f32_at(v, OFF_UV0), f32_at(v, OFF_UV0 + 4)), (0.25, 0.5));
        assert_eq!(&v[OFF_NORMAL..OFF_NORMAL + 3], &[0, 127, 0]);
        // the list set a normal and texture coordinates, but no colour and no lightmap coordinates: those are the caller's
        assert_eq!(f.inputs, VertexInputs { color: false, uv0: true, uv1: false, normal: true });
        assert_eq!((f.color, f.uv1, f.mixed), (None, None, false));
    }

    #[test]
    fn a_colour_set_once_for_the_whole_batch_is_a_constant() {
        let mut b = Batch::new(g::TRIANGLES);
        let cur = Attrs { color: Some([1.0, 0.0, 0.5, 1.0]), ..Attrs::default() };
        for i in 0..3 {
            b.vertex([i as f32, 0.0, 0.0], &cur);
        }
        let f = b.finish();
        assert!(!f.inputs.color, "a constant needs no per-vertex colour");
        let c = f.color.expect("constant colour");
        assert!((c[0] - 1.0).abs() < 1e-6 && (c[2] - 0.5).abs() < 1e-6);
        assert!(!f.mixed);
    }

    #[test]
    fn colours_that_change_inside_the_batch_are_per_vertex() {
        let mut b = Batch::new(g::QUADS);
        let mut cur = Attrs { color: Some([1.0, 0.0, 0.0, 1.0]), ..Attrs::default() };
        b.vertex([0.0; 3], &cur);
        cur.color = Some([0.0, 1.0, 0.0, 1.0]);
        b.vertex([1.0, 0.0, 0.0], &cur);
        let f = b.finish();
        assert!(f.inputs.color && f.color.is_none());
        assert_eq!(&f.bytes[OFF_COLOR..OFF_COLOR + 4], &[255, 0, 0, 255]);
        assert_eq!(&f.bytes[32 + OFF_COLOR..32 + OFF_COLOR + 4], &[0, 255, 0, 255]);
    }

    #[test]
    fn a_colour_set_for_some_vertices_only_is_reported_as_mixed() {
        let mut b = Batch::new(g::QUADS);
        b.vertex([0.0; 3], &Attrs::default());
        b.vertex([1.0, 0.0, 0.0], &Attrs { color: Some([1.0, 0.0, 0.0, 1.0]), ..Attrs::default() });
        let f = b.finish();
        assert!(f.mixed);
        assert!(f.inputs.color, "the set colour is baked, the unset vertex keeps white");
        assert_eq!(&f.bytes[OFF_COLOR..OFF_COLOR + 4], &[255; 4]);
    }

    #[test]
    fn lightmap_coordinates_follow_the_same_rules_as_colours() {
        let mut b = Batch::new(g::QUADS);
        let cur = Attrs { uv1: Some([240.0, 16.0]), ..Attrs::default() };
        b.vertex([0.0; 3], &cur);
        b.vertex([1.0; 3], &cur);
        let f = b.finish();
        assert_eq!(f.uv1, Some([240.0, 16.0]));
        assert!(!f.inputs.uv1);
        let mut b = Batch::new(g::QUADS);
        b.vertex([0.0; 3], &cur);
        b.vertex([1.0; 3], &Attrs { uv1: Some([0.0, 0.0]), ..cur });
        let f = b.finish();
        assert!(f.inputs.uv1 && f.uv1.is_none());
    }

    #[test]
    fn a_draw_is_appended_after_the_vertices_before_it() {
        let mut l = DisplayList::default();
        let four = vec![0u8; 4 * VERTEX_STRIDE];
        l.push_draw(g::QUADS, &four, 4, VertexInputs::default(), None, None);
        l.push_draw(g::QUADS, &four, 4, VertexInputs { color: true, ..VertexInputs::default() }, None, None);
        assert_eq!(l.vertices, 8);
        assert_eq!(l.data.len(), 8 * VERTEX_STRIDE);
        let draws: Vec<(u32, u32)> = l.ops.iter().filter_map(|o| if let Op::Draw(d) = o { Some((d.first, d.count)) } else { None }).collect();
        assert_eq!(draws, vec![(0, 4), (4, 4)]);
    }

    fn draws(l: &DisplayList) -> Vec<(u32, u32)> {
        l.ops.iter().filter_map(|o| if let Op::Draw(d) = o { Some((d.first, d.count)) } else { None }).collect()
    }

    #[test]
    fn with_merging_a_draw_joins_the_draw_right_before_it_when_it_takes_the_same() {
        let four = vec![0u8; 4 * VERTEX_STRIDE];
        let six = vec![0u8; 6 * VERTEX_STRIDE];
        let none = VertexInputs::default();
        let color = VertexInputs { color: true, ..none };
        // off: every draw stays
        let mut l = DisplayList::default();
        l.push_draw(g::QUADS, &four, 4, none, None, None);
        l.push_draw(g::QUADS, &four, 4, none, None, None);
        assert_eq!(draws(&l), vec![(0, 4), (4, 4)]);
        // on: the same quads join; another input, constant colour, mode or an op between does not
        let mut l = DisplayList { merge: true, ..DisplayList::default() };
        l.push_draw(g::QUADS, &four, 4, none, None, None);
        l.push_draw(g::QUADS, &four, 4, none, None, None);
        l.push_draw(g::QUADS, &four, 4, color, None, None);
        l.push_draw(g::QUADS, &four, 4, color, Some([1.0, 0.0, 0.0, 1.0]), None);
        l.push_draw(g::QUADS, &four, 4, color, Some([1.0, -0.0, 0.0, 1.0]), None);
        l.push_draw(g::QUADS, &four, 4, color, Some([1.0, -0.0, 0.0, 1.0]), None);
        l.push_draw(g::QUADS, &four, 4, color, Some([1.0, -0.0, 0.0, 1.0]), Some([16.0, 0.0]));
        l.push_draw(g::TRIANGLES, &six, 6, none, None, None);
        l.push_draw(g::TRIANGLES, &six, 6, none, None, None);
        l.ops.push(Op::Color([1.0; 4]));
        l.push_draw(g::TRIANGLES, &six, 6, none, None, None);
        l.push_draw(g::TRIANGLE_STRIP, &four, 4, none, None, None);
        l.push_draw(g::TRIANGLE_STRIP, &four, 4, none, None, None);
        assert_eq!(draws(&l), vec![(0, 8), (8, 4), (12, 4), (16, 8), (24, 4), (28, 12), (40, 6), (46, 4), (50, 4)]);
        assert_eq!(l.vertices, 54);
        // an incomplete quad never joins nor is joined
        let mut l = DisplayList { merge: true, ..DisplayList::default() };
        l.push_draw(g::QUADS, &six, 6, none, None, None);
        l.push_draw(g::QUADS, &four, 4, none, None, None);
        l.push_draw(g::QUADS, &six, 6, none, None, None);
        assert_eq!(draws(&l), vec![(0, 6), (6, 4), (10, 6)]);
    }

    #[test]
    fn a_joined_draw_keeps_the_flat_shading_flag_of_either() {
        let mut v = vec![0u8; 8 * VERTEX_STRIDE];
        // the second quad's colours differ inside it
        v[4 * VERTEX_STRIDE + OFF_COLOR] = 255;
        let color = VertexInputs { color: true, ..VertexInputs::default() };
        let mut l = DisplayList { merge: true, ..DisplayList::default() };
        l.push_draw(g::QUADS, &v[..4 * VERTEX_STRIDE], 4, color, None, None);
        l.push_draw(g::QUADS, &v[4 * VERTEX_STRIDE..], 4, color, None, None);
        let Some(Op::Draw(d)) = l.ops.first() else { panic!("a draw") };
        assert_eq!((d.count, d.varies), (8, true));
    }

    #[test]
    fn varying_colours_inside_a_quad_are_flagged_for_flat_shading() {
        let mut l = DisplayList::default();
        let mut v = vec![0u8; 4 * VERTEX_STRIDE];
        v[3 * VERTEX_STRIDE + OFF_COLOR] = 9;
        l.push_draw(g::QUADS, &v, 4, VertexInputs { color: true, ..VertexInputs::default() }, None, None);
        l.push_draw(g::QUADS, &v, 4, VertexInputs::default(), None, None);
        let flags: Vec<bool> = l.ops.iter().filter_map(|o| if let Op::Draw(d) = o { Some(d.varies) } else { None }).collect();
        assert_eq!(flags, vec![true, false]);
    }

    #[test]
    fn call_lists_ids_are_read_by_type() {
        unsafe {
            let a: [u32; 3] = [5, 6, 7];
            assert_eq!(read_list_ids(3, g::UNSIGNED_INT, a.as_ptr() as *const _), Some(vec![5, 6, 7]));
            let b: [u8; 2] = [1, 200];
            assert_eq!(read_list_ids(2, g::UNSIGNED_BYTE, b.as_ptr() as *const _), Some(vec![1, 200]));
            let c: [i16; 2] = [3, 4];
            assert_eq!(read_list_ids(2, g::SHORT, c.as_ptr() as *const _), Some(vec![3, 4]));
            let d: [f32; 1] = [9.0];
            assert_eq!(read_list_ids(1, g::FLOAT, d.as_ptr() as *const _), Some(vec![9]));
            assert_eq!(read_list_ids(0, g::UNSIGNED_INT, a.as_ptr() as *const _), Some(vec![]));
            assert_eq!(read_list_ids(3, g::UNSIGNED_INT, std::ptr::null()), Some(vec![]));
            assert_eq!(read_list_ids(3, g::TWO_BYTES, a.as_ptr() as *const _), None);
        }
    }

    #[test]
    fn only_the_triangle_family_is_meshable() {
        assert!(meshable(g::QUADS) && meshable(g::TRIANGLES) && meshable(g::TRIANGLE_FAN));
        assert!(!meshable(g::LINES) && !meshable(g::POINTS));
    }
}
