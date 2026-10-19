//! The compact terrain vertex (`docs/CLIENT_PERF_VULKAN.md` D4) and the conversion from the mesher's batch (`TessBuffer`: 32 bytes a
//! vertex, vanilla's interleaved layout), run on the meshing workers.
//!
//! 16 bytes, section-relative:
//!
//! | bytes | content |
//! |---|---|
//! | 0..6 | x, y, z as `i16`, in 1/1024 blocks (the batch is made relative to the section; range +-32) |
//! | 6, 7 | block light, sky light as `u8` (the lightmap coordinate: `16 * level`, 0..240) |
//! | 8..12 | u, v as `u16`, in 1/65536 of the atlas (exact for the sprite corners of a power-of-two atlas) |
//! | 12..16 | r, g, b, a as `u8` |
//!
//! Quads stay in the mesher's order (a layer's quads are drawn in the order vanilla's display list draws them: translucent blending and
//! equal-depth ties depend on it); each quad is classified by its facing, and the layer keeps the mask of facings it has (VK10 buckets
//! by it).

/// Bytes per vertex.
pub const VERTEX_SIZE: usize = 16;
/// Position units per block.
pub const POS_SCALE: f32 = 1024.0;
/// `GL_QUADS`: the only mode a terrain batch has.
pub const GL_QUADS: u32 = 7;

/// The side a quad faces (`QuadFacing` of VulkanMod, in its order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Facing {
    PosX = 0,
    PosY = 1,
    PosZ = 2,
    NegX = 3,
    NegY = 4,
    NegZ = 5,
    /// Not axis-aligned (crossed plants, slabs' slanted parts, fire, ...).
    Undefined = 6,
}

impl Facing {
    pub const COUNT: usize = 7;

    pub fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// One layer's compact vertices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompactLayer {
    /// `4 * quads` vertices of [`VERTEX_SIZE`] bytes.
    pub bytes: Vec<u8>,
    pub quads: u32,
    /// Bit `Facing as u8` is set for every facing a quad has.
    pub facing_mask: u8,
    /// Vertices whose position left the `i16` range and were clamped (should stay 0).
    pub clamped: u32,
}

impl CompactLayer {
    pub fn vertex_count(&self) -> u32 {
        self.quads * 4
    }

    pub fn is_empty(&self) -> bool {
        self.quads == 0
    }
}

/// A vertex as the shader reads it (for the round-trip test and tools).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    /// Block light, sky light (the lightmap coordinate, 0..240).
    pub light: [u8; 2],
    pub uv: [f32; 2],
    pub rgba: [u8; 4],
}

fn quantise_pos(v: f32, clamped: &mut u32) -> i16 {
    let q = (v * POS_SCALE).round();
    if q > i16::MAX as f32 || q < i16::MIN as f32 {
        *clamped += 1;
    }
    // (`as` saturates, and a NaN is 0)
    q as i16
}

fn quantise_uv(v: f32) -> u16 {
    (v * 65536.0).round().clamp(0.0, 65535.0) as u16
}

/// The facing of the quad with the (quantised) corners `p`: axis-aligned when the normal `(p1 - p0) x (p2 - p0)` has one non-zero
/// component, else [`Facing::Undefined`] (also for a degenerate quad).
pub fn facing_of(p: &[[i32; 3]; 4]) -> Facing {
    let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    // (i64: two 16-bit differences multiplied)
    let n = [
        i64::from(a[1]) * i64::from(b[2]) - i64::from(a[2]) * i64::from(b[1]),
        i64::from(a[2]) * i64::from(b[0]) - i64::from(a[0]) * i64::from(b[2]),
        i64::from(a[0]) * i64::from(b[1]) - i64::from(a[1]) * i64::from(b[0]),
    ];
    let nonzero = n.iter().filter(|&&c| c != 0).count();
    if nonzero != 1 {
        return Facing::Undefined;
    }
    // (the quad must be flat: the fourth corner is on the same plane)
    for axis in 0..3 {
        if n[axis] != 0 {
            if p[3][axis] != p[0][axis] {
                return Facing::Undefined;
            }
            return match (axis, n[axis] > 0) {
                (0, true) => Facing::PosX,
                (0, false) => Facing::NegX,
                (1, true) => Facing::PosY,
                (1, false) => Facing::NegY,
                (2, true) => Facing::PosZ,
                _ => Facing::NegZ,
            };
        }
    }
    Facing::Undefined
}

/// Converts a terrain batch. `data` is vanilla's interleaved layout, 8 words a vertex: position (3 floats), u, v (floats), colour
/// (r, g, b, a bytes), normal (3 signed bytes), the lightmap coordinate (two shorts: block, sky). A flag that is false means the batch
/// never set that attribute, and GL then uses its current value: texture coordinate (0, 0), colour white, lightmap coordinate (0, 0).
///
/// Panics on a mode other than `GL_QUADS` (a terrain batch has no other; nothing else is ported).
pub fn compact(data: &[u32], vertex_count: i32, mode: u32, textured: bool, colored: bool, has_brightness: bool) -> CompactLayer {
    assert!(mode == GL_QUADS, "a terrain batch of GL mode {mode} is not ported (only GL_QUADS)");
    let n = vertex_count.max(0) as usize;
    assert!(n.is_multiple_of(4), "a quad batch of {n} vertices is not whole quads");
    assert!(data.len() >= n * 8, "a batch of {n} vertices has {} words", data.len());
    let mut out = CompactLayer { bytes: Vec::with_capacity(n * VERTEX_SIZE), quads: (n / 4) as u32, facing_mask: 0, clamped: 0 };
    let mut corners = [[0i32; 3]; 4];
    for quad in data[..n * 8].as_chunks::<32>().0 {
        for (i, v) in quad.as_chunks::<8>().0.iter().enumerate() {
            let pos = [f32::from_bits(v[0]), f32::from_bits(v[1]), f32::from_bits(v[2])];
            let qp = pos.map(|c| quantise_pos(c, &mut out.clamped));
            corners[i] = qp.map(i32::from);
            let (u, w) = if textured { (f32::from_bits(v[3]), f32::from_bits(v[4])) } else { (0.0, 0.0) };
            let rgba = if colored { v[5].to_le_bytes() } else { [255; 4] };
            let (bl, sky) = if has_brightness { ((v[7] & 0xFFFF).min(255) as u8, (v[7] >> 16).min(255) as u8) } else { (0, 0) };
            for c in qp {
                out.bytes.extend_from_slice(&c.to_le_bytes());
            }
            out.bytes.push(bl);
            out.bytes.push(sky);
            out.bytes.extend_from_slice(&quantise_uv(u).to_le_bytes());
            out.bytes.extend_from_slice(&quantise_uv(w).to_le_bytes());
            out.bytes.extend_from_slice(&rgba);
        }
        out.facing_mask |= facing_of(&corners).bit();
    }
    out
}

/// The vertices of compact bytes, decoded as the shader does.
pub fn decode(bytes: &[u8]) -> Vec<Vertex> {
    bytes
        .as_chunks::<VERTEX_SIZE>()
        .0
        .iter()
        .map(|v| {
            let i16_at = |o: usize| f32::from(i16::from_le_bytes([v[o], v[o + 1]])) / POS_SCALE;
            let u16_at = |o: usize| f32::from(u16::from_le_bytes([v[o], v[o + 1]])) / 65536.0;
            Vertex { pos: [i16_at(0), i16_at(2), i16_at(4)], light: [v[6], v[7]], uv: [u16_at(8), u16_at(10)], rgba: [v[12], v[13], v[14], v[15]] }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vanilla-layout vertex.
    fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4], light: (u16, u16)) -> [u32; 8] {
        [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, u32::from(light.0) | u32::from(light.1) << 16]
    }

    fn quad(p: [[f32; 3]; 4], uv: [[f32; 2]; 4], rgba: [u8; 4], light: (u16, u16)) -> Vec<u32> {
        (0..4).flat_map(|i| vert(p[i], uv[i], rgba, light)).collect()
    }

    /// The +Y face of a cube at (1, 2, 3), counter-clockwise seen from above, as `renderFaceYPos` emits it.
    fn top() -> [[f32; 3]; 4] {
        [[1.0, 3.0, 4.0], [2.0, 3.0, 4.0], [2.0, 3.0, 3.0], [1.0, 3.0, 3.0]]
    }

    #[test]
    fn a_vertex_round_trips_within_the_quantisation() {
        let uv = [[0.0625, 0.5], [0.09375, 0.5], [0.09375, 0.53125], [0.0625, 0.53125]];
        let data = quad(top(), uv, [10, 200, 30, 255], (240, 112));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        assert_eq!((c.quads, c.bytes.len(), c.clamped), (1, 64, 0));
        assert_eq!(c.vertex_count(), 4, "four vertices a quad");
        let v = decode(&c.bytes);
        let p = top();
        for i in 0..4 {
            // multiples of 1/16 and 1/32 are exact
            assert_eq!(v[i].pos, p[i], "corner {i}");
            assert_eq!(v[i].uv, uv[i], "uv {i}");
            assert_eq!(v[i].rgba, [10, 200, 30, 255]);
            assert_eq!(v[i].light, [240, 112]);
        }
    }

    #[test]
    fn an_inexact_position_is_off_by_at_most_half_a_unit() {
        let mut p = top();
        p[0][0] = 1.0 / 9.0;
        p[1][1] = 8.0 / 9.0 + 2.0;
        let data = quad(p, [[0.0; 2]; 4], [255; 4], (0, 0));
        let v = decode(&compact(&data, 4, GL_QUADS, true, true, true).bytes);
        assert!((v[0].pos[0] - 1.0 / 9.0).abs() <= 0.5 / POS_SCALE + 1e-7);
        assert!((v[1].pos[1] - (8.0 / 9.0 + 2.0)).abs() <= 0.5 / POS_SCALE + 1e-7);
    }

    #[test]
    fn the_layout_is_the_documented_one_byte_for_byte() {
        let data = quad(top(), [[0.25, 0.75]; 4], [1, 2, 3, 4], (16, 224));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        let v0 = &c.bytes[..16];
        assert_eq!(i16::from_le_bytes([v0[0], v0[1]]), 1024);
        assert_eq!(i16::from_le_bytes([v0[2], v0[3]]), 3 * 1024);
        assert_eq!(i16::from_le_bytes([v0[4], v0[5]]), 4 * 1024);
        assert_eq!((v0[6], v0[7]), (16, 224), "block light first, then sky light");
        assert_eq!(u16::from_le_bytes([v0[8], v0[9]]), 16384);
        assert_eq!(u16::from_le_bytes([v0[10], v0[11]]), 49152);
        assert_eq!(&v0[12..], &[1, 2, 3, 4]);
    }

    #[test]
    fn negative_positions_and_the_ends_of_the_uv_range_clamp_the_way_gl_would_read_them() {
        let mut p = top();
        p[0] = [-0.0625, 16.0, 40.0];
        let data = quad(p, [[1.0, 0.0], [0.0, 1.0], [0.5, 0.5], [2.0, -1.0]], [0; 4], (0, 0));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        let v = decode(&c.bytes);
        assert_eq!(v[0].pos, [-0.0625, 16.0, 32767.0 / POS_SCALE], "z = 40 is out of range: clamped, and counted");
        assert_eq!(c.clamped, 1);
        assert_eq!(v[0].uv, [65535.0 / 65536.0, 0.0], "u = 1.0 is the last texel");
        assert_eq!(v[3].uv, [65535.0 / 65536.0, 0.0]);
    }

    #[test]
    fn an_attribute_the_batch_never_set_takes_the_value_gl_would_have() {
        // no texture, no colour, no brightness: the words are zero, the vertices read texcoord (0, 0), white, lightmap (0, 0)
        let mut data = quad(top(), [[0.5; 2]; 4], [9, 9, 9, 9], (99, 99));
        for v in data.as_chunks_mut::<8>().0 {
            v[3] = 0;
            v[4] = 0;
            v[5] = 0;
            v[7] = 0;
        }
        let v = decode(&compact(&data, 4, GL_QUADS, false, false, false).bytes);
        assert!(v.iter().all(|v| v.uv == [0.0, 0.0] && v.rgba == [255; 4] && v.light == [0, 0]));
    }

    fn corners(p: [[f32; 3]; 4]) -> [[i32; 3]; 4] {
        p.map(|c| c.map(|x| (x * POS_SCALE).round() as i32))
    }

    #[test]
    fn the_six_faces_of_a_cube_are_classified_by_their_counter_clockwise_normal() {
        // the faces `renderFaceXNeg` .. `renderFaceZPos` emit for the unit cube at the origin (counter-clockwise seen from outside)
        let cases = [
            (Facing::NegY, [[0., 0., 1.], [0., 0., 0.], [1., 0., 0.], [1., 0., 1.]]),
            (Facing::PosY, [[1., 1., 1.], [1., 1., 0.], [0., 1., 0.], [0., 1., 1.]]),
            (Facing::NegZ, [[0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]]),
            (Facing::PosZ, [[0., 1., 1.], [0., 0., 1.], [1., 0., 1.], [1., 1., 1.]]),
            (Facing::NegX, [[0., 1., 1.], [0., 1., 0.], [0., 0., 0.], [0., 0., 1.]]),
            (Facing::PosX, [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]]),
        ];
        for (want, p) in cases {
            assert_eq!(facing_of(&corners(p)), want, "{p:?}");
        }
    }

    #[test]
    fn slanted_twisted_and_degenerate_quads_are_undefined() {
        // a crossed plant: vertical but diagonal in x and z
        assert_eq!(facing_of(&corners([[0., 0., 0.], [1., 0., 1.], [1., 1., 1.], [0., 1., 0.]])), Facing::Undefined);
        // a torch's slanted face
        assert_eq!(facing_of(&corners([[0., 0., 0.], [1., 0., 0.], [1., 1., 0.5], [0., 1., 0.5]])), Facing::Undefined);
        // the fourth corner off the plane
        assert_eq!(facing_of(&corners([[0., 1., 0.], [1., 1., 0.], [1., 1., 1.], [0., 1.5, 1.]])), Facing::Undefined);
        // a point
        assert_eq!(facing_of(&[[5, 5, 5]; 4]), Facing::Undefined);
    }

    #[test]
    fn the_mask_collects_the_facings_and_quads_keep_their_order() {
        let up = quad(top(), [[0.0; 2]; 4], [255; 4], (0, 0));
        let plant = quad([[0., 0., 0.], [1., 0., 1.], [1., 1., 1.], [0., 1., 0.]], [[0.0; 2]; 4], [255; 4], (0, 0));
        let down = quad([[0., 0., 1.], [0., 0., 0.], [1., 0., 0.], [1., 0., 1.]], [[0.0; 2]; 4], [255; 4], (0, 0));
        let data: Vec<u32> = [up.clone(), plant.clone(), down.clone(), up.clone()].concat();
        let c = compact(&data, 16, GL_QUADS, true, true, true);
        assert_eq!(c.quads, 4);
        assert_eq!(c.facing_mask, Facing::PosY.bit() | Facing::Undefined.bit() | Facing::NegY.bit());
        let v = decode(&c.bytes);
        // the second quad is the plant (its corners, not the first quad's)
        assert_eq!(v[4].pos, [0.0, 0.0, 0.0]);
        assert_eq!(v[5].pos, [1.0, 0.0, 1.0]);
        assert_eq!(v[12].pos, top()[0]);
    }

    #[test]
    #[should_panic(expected = "not ported")]
    fn a_batch_that_is_not_quads_is_not_ported() {
        compact(&[0; 24], 3, 4, true, true, true);
    }

    #[test]
    fn an_empty_batch_is_an_empty_layer() {
        let c = compact(&[], 0, GL_QUADS, true, true, true);
        assert!(c.is_empty() && c.bytes.is_empty() && c.facing_mask == 0);
    }
}
