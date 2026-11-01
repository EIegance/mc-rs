//! The compact terrain vertex (`docs/CLIENT_PERF_VULKAN.md` D4) and the conversion from the mesher's batch (`TessBuffer`: 32 bytes a
//! vertex, vanilla's interleaved layout), run on the meshing workers.
//!
//! 28 bytes, section-relative:
//!
//! | bytes | content |
//! |---|---|
//! | 0..12 | x, y, z as `f32`, the mesher's own values relative to the section (VKDIFF: plants and fences have positions that are no multiple of 1/1024) |
//! | 12, 13 | block light, sky light as `u8` (the lightmap coordinate: `16 * level`, 0..240) |
//! | 14, 15 | zero |
//! | 16..24 | u, v as `f32`, the mesher's own values (VKDIFF: the sprites' coordinates are not dyadic, 1/65536 steps moved texel edges) |
//! | 24..28 | r, g, b, a as `u8` |
//!
//! The bounds and the facing planes the culling reads stay `i16` in 1/1024 block (they only have to enclose the geometry).
//!
//! **The palette vertex (SOD-5, `vk_vertex_palette`).** 16 bytes instead of 28, with the exact same values: the section layer keeps one
//! palette of the distinct `f32` bit patterns of its x, y, z, u and v, and a vertex stores five `u16` indices into it:
//!
//! | bytes | content |
//! |---|---|
//! | 0..10 | palette indices of x, y, z, u, v (`u16` each) |
//! | 10, 11 | block light, sky light as `u8` |
//! | 12..16 | r, g, b, a as `u8` |
//!
//! The shader fetches the `f32` from the palette (a storage buffer), so a value is the mesher's own bits and the matrix chain is the same
//! as with the 28-byte vertex. [`encode_palette`] decodes nothing and rounds nothing: it dedups bit patterns. A layer with more than 65536 distinct
//! values gets the *raw* form instead (the five values of every vertex, in the palette buffer, unshared; the vertex holds its number): bit-exact
//! too, only bigger than the 28-byte vertex. That cannot happen with 1.6.4's meshes (a few hundred distinct values a layer), the form is there
//! so that the encoder never has to refuse a layer.
//!
//! Quads stay in the mesher's order (a layer's quads are drawn in the order vanilla's display list draws them: translucent blending and
//! equal-depth ties depend on it); each quad is classified by its facing, and the layer keeps the mask of facings it has.
//!
//! **Facing buckets (VK10).** The opaque / cut-out layer (0) is stored sorted by facing, stable inside a facing, in the order of [`BUCKET_FACING`] (HZ-5: `+X +Z`, the
//! quads that are not axis-aligned, `+Y -Z -X -Y`). A bucket is one contiguous range, so a section's back-facing buckets are skipped by not drawing their
//! range (GL culls those quads anyway: exact). The translucent layer keeps the mesher's order (blending depends on it) and lives whole in
//! [`UNDEFINED_BUCKET`]. Each layer also keeps its vertices' bounds (the frustum test) and, per axis-aligned facing, the nearest plane of its
//! quads (the back-face test).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Bytes per vertex.
pub const VERTEX_SIZE: usize = 28;
/// Bytes per palette vertex (SOD-5).
pub const PALETTE_VERTEX_SIZE: usize = 16;
/// The most distinct values a layer's palette holds (`u16` indices).
pub const PALETTE_MAX: usize = 1 << 16;
/// Set in the palette base of a section's table entry when the layer is in the raw form (see the module doc).
pub const PALETTE_RAW: u32 = 1 << 31;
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
    /// Quads per bucket, in memory order: [`Facing`] `PosX .. NegZ`, then `Undefined`, then the solid quads by facing (see [`BUCKETS`]). A layer that is
    /// not bucketed (the translucent one, or one made by [`compact`]) holds all its quads in [`UNDEFINED_BUCKET`].
    pub bucket_quads: [u32; BUCKETS],
    /// Per axis-aligned facing the plane bound of its quads along the facing's axis, in 1/1024 block: the smallest plane for a positive
    /// facing, the largest for a negative one (0 for a bucket with no quad). A positive bucket is back-facing for an eye below its
    /// plane bound, a negative one for an eye above it.
    pub planes: [i16; 6],
    /// The smallest and the largest position of the layer's vertices, per axis, in 1/1024 block (0 for an empty layer).
    pub bounds_min: [i16; 3],
    pub bounds_max: [i16; 3],
    /// The same vertices as the palette form (SOD-5), made on the meshing worker while [`palette_encoding`] is on.
    pub palette: Option<Arc<PaletteForm>>,
}

/// A layer's vertices as 16-byte palette vertices plus their palette (SOD-5, see the module doc).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteForm {
    /// `4 * quads` vertices of [`PALETTE_VERTEX_SIZE`] bytes, in the order of [`CompactLayer::bytes`].
    pub vertices: Vec<u8>,
    /// The `f32` bit patterns the indices point at (or, with `raw`, five per vertex).
    pub values: Vec<u32>,
    /// More than [`PALETTE_MAX`] distinct values: the vertex holds its number (a `u32` in the first four bytes), the values are x, y, z, u, v of every vertex.
    pub raw: bool,
}

impl PaletteForm {
    /// The palette base word of the section table entry for a palette placed at `first` (a word offset in the palette buffer).
    pub fn base_word(&self, first: u32) -> u32 {
        first | if self.raw { PALETTE_RAW } else { 0 }
    }

    /// Bytes the form takes on the GPU: the vertices and the palette.
    pub fn gpu_bytes(&self) -> usize {
        self.vertices.len() + self.values.len() * 4
    }
}

static ENCODE_PALETTE: AtomicBool = AtomicBool::new(false);

/// Whether [`compact_layer`] also makes the palette form (SOD-5; set by `Terrain::set_vertex_palette`, read on the meshing workers).
pub fn palette_encoding() -> bool {
    ENCODE_PALETTE.load(Ordering::Relaxed)
}

pub fn set_palette_encoding(on: bool) {
    ENCODE_PALETTE.store(on, Ordering::Relaxed);
}

/// Buckets of a bucketed layer. 0..7: the cut-out quads (alpha tested), one bucket per facing and one for the quads that are not axis-aligned
/// ([`UNDEFINED_BUCKET`]), in the order of [`BUCKET_FACING`]; 7..13 ([`SOLID_FIRST`] + position in [`SOLID_FACING`]): the solid quads of the six axis-aligned
/// facings (SOD-10, see `solid`), drawn without the alpha test, in the same order. Without the split (`vk_solid_split` off, or a section the order guard keeps
/// whole) the last six are empty.
pub const BUCKETS: usize = Facing::COUNT + 6;

/// The facing ([`Facing`] as a number) stored at each position of the seven cut-out buckets: `+X +Z other +Y -Z -X -Y` (HZ-5). A section draws the buckets that
/// face the eye, which are one of `+X / -X`, one of `+Y / -Y`, one of `+Z / -Z` and the quads that are not axis-aligned; in this order those are mostly 1 or 2
/// runs of touching buckets (one draw command each) where the old `+X +Y +Z -X -Y -Z other` made 2 to 4. Averaged over the eight octants and a camera that sees
/// the tops more often than the undersides (so about 70 % `+Y`) it is 1.8 commands a section against 2.25, and no order does better. Buckets of different
/// facings are never coplanar, so a different order between them is the same picture (`solid` takes the order into account for the pairs that could tie).
pub const BUCKET_FACING: [u8; Facing::COUNT] = [0, 2, 6, 1, 5, 3, 4];
/// The facings of the six solid buckets: the same order without the not axis-aligned quads (which are never solid).
pub const SOLID_FACING: [u8; 6] = [0, 2, 1, 5, 3, 4];

const fn pack(t: &[u8]) -> u32 {
    let mut w = 0u32;
    let mut i = 0;
    while i < t.len() {
        w |= (t[i] as u32) << (4 * i);
        i += 1;
    }
    w
}

/// [`BUCKET_FACING`] and [`SOLID_FACING`] packed four bits a position, which is how the culling shader reads them (`BUCKET_FACINGS`, `SOLID_FACINGS` there).
pub const BUCKET_FACING_PACKED: u32 = pack(&BUCKET_FACING);
pub const SOLID_FACING_PACKED: u32 = pack(&SOLID_FACING);

/// The position among the seven cut-out buckets of the quads that face `facing` ([`Facing`] as a number), which is also their place in the draw order.
pub const fn bucket_pos(facing: usize) -> usize {
    let mut i = 0;
    while i < Facing::COUNT {
        if BUCKET_FACING[i] as usize == facing {
            return i;
        }
        i += 1;
    }
    panic!("not a facing")
}

/// The bucket of the quads that are not axis-aligned, and of the whole translucent layer.
pub const UNDEFINED_BUCKET: usize = bucket_pos(Facing::Undefined as usize);
/// The first solid bucket.
pub const SOLID_FIRST: usize = Facing::COUNT;

/// The bucket of the cut-out (`solid` false) or the solid quads that face `facing` (an axis-aligned one for the solid ones).
pub const fn bucket_of(facing: usize, solid: bool) -> usize {
    if !solid {
        return bucket_pos(facing);
    }
    let mut i = 0;
    while i < SOLID_FACING.len() {
        if SOLID_FACING[i] as usize == facing {
            return SOLID_FIRST + i;
        }
        i += 1;
    }
    panic!("no solid bucket")
}

/// The facing (0..7, [`Facing`]) the quads of bucket `b` have.
pub const fn bucket_facing(b: usize) -> usize {
    if b >= SOLID_FIRST {
        SOLID_FACING[b - SOLID_FIRST] as usize
    } else {
        BUCKET_FACING[b] as usize
    }
}

/// The buckets of a layer with only cut-out quads: `cut` are the quads per facing (in [`Facing`] order, the last the not axis-aligned ones).
pub const fn cutout_buckets(cut: [u32; Facing::COUNT]) -> [u32; BUCKETS] {
    let mut b = [0; BUCKETS];
    let mut i = 0;
    while i < Facing::COUNT {
        b[bucket_pos(i)] = cut[i];
        i += 1;
    }
    b
}

impl CompactLayer {
    pub fn vertex_count(&self) -> u32 {
        self.quads * 4
    }

    pub fn is_empty(&self) -> bool {
        self.quads == 0
    }
}

/// Open-addressing set of `u32` keys with their index, for [`encode_palette`].
struct ValueIndex {
    /// (key, index + 1); 0 = empty slot
    slots: Vec<(u32, u32)>,
    shift: u32,
    len: usize,
}

impl ValueIndex {
    fn new() -> ValueIndex {
        ValueIndex { slots: vec![(0, 0); 1 << 11], shift: 32 - 11, len: 0 }
    }

    fn grow(&mut self) {
        let old = std::mem::take(&mut self.slots);
        self.shift -= 1;
        self.slots = vec![(0, 0); old.len() * 2];
        let mask = self.slots.len() - 1;
        for (key, id) in old.into_iter().filter(|s| s.1 != 0) {
            let mut at = (key.wrapping_mul(0x9E37_79B1) >> self.shift) as usize;
            while self.slots[at].1 != 0 {
                at = (at + 1) & mask;
            }
            self.slots[at] = (key, id);
        }
    }

    /// The index of `key`, adding it to `values` when it is new.
    #[inline]
    fn index(&mut self, key: u32, values: &mut Vec<u32>) -> u32 {
        let mask = self.slots.len() - 1;
        let mut at = (key.wrapping_mul(0x9E37_79B1) >> self.shift) as usize;
        loop {
            let (k, id) = self.slots[at];
            if id == 0 {
                values.push(key);
                self.slots[at] = (key, values.len() as u32);
                self.len += 1;
                if self.len * 2 > self.slots.len() {
                    self.grow();
                }
                return values.len() as u32 - 1;
            }
            if k == key {
                return id - 1;
            }
            at = (at + 1) & mask;
        }
    }
}

/// The palette form of 28-byte vertices (`wide`, [`CompactLayer::bytes`]): every x, y, z, u, v is looked up by its bits, so
/// the palette holds exactly the values the vertices had and decoding gives them back bit for bit. More than [`PALETTE_MAX`] distinct values: the raw form.
pub fn encode_palette(wide: &[u8]) -> PaletteForm {
    let n = wide.len() / VERTEX_SIZE;
    let mut index = ValueIndex::new();
    let mut values: Vec<u32> = Vec::with_capacity(1024);
    let mut vertices = Vec::with_capacity(n * PALETTE_VERTEX_SIZE);
    for v in wide.as_chunks::<VERTEX_SIZE>().0 {
        let word = |o: usize| u32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
        for o in [0usize, 4, 8, 16, 20] {
            let i = index.index(word(o), &mut values);
            vertices.extend_from_slice(&(i as u16).to_le_bytes());
        }
        if values.len() > PALETTE_MAX {
            return encode_raw(wide);
        }
        vertices.extend_from_slice(&[v[12], v[13]]);
        vertices.extend_from_slice(&v[24..28]);
    }
    PaletteForm { vertices, values, raw: false }
}

/// The raw form: no sharing, five values per vertex.
fn encode_raw(wide: &[u8]) -> PaletteForm {
    let n = wide.len() / VERTEX_SIZE;
    let mut vertices = Vec::with_capacity(n * PALETTE_VERTEX_SIZE);
    let mut values = Vec::with_capacity(n * 5);
    for (k, v) in wide.as_chunks::<VERTEX_SIZE>().0.iter().enumerate() {
        let word = |o: usize| u32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
        for o in [0usize, 4, 8, 16, 20] {
            values.push(word(o));
        }
        vertices.extend_from_slice(&(k as u32).to_le_bytes());
        vertices.extend_from_slice(&[0; 6]);
        vertices.extend_from_slice(&[v[12], v[13]]);
        vertices.extend_from_slice(&v[24..28]);
    }
    PaletteForm { vertices, values, raw: true }
}

/// The vertices of a palette form, decoded as the shader does.
pub fn decode_palette(form: &PaletteForm) -> Vec<Vertex> {
    form.vertices
        .as_chunks::<PALETTE_VERTEX_SIZE>()
        .0
        .iter()
        .map(|v| {
            let idx = |o: usize| u16::from_le_bytes([v[o], v[o + 1]]) as usize;
            let val = |i: usize| f32::from_bits(form.values[i]);
            let (p, uv) = if form.raw {
                let b = u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize * 5;
                ([val(b), val(b + 1), val(b + 2)], [val(b + 3), val(b + 4)])
            } else {
                ([val(idx(0)), val(idx(2)), val(idx(4))], [val(idx(6)), val(idx(8))])
            };
            Vertex { pos: p, light: [v[10], v[11]], uv, rgba: [v[12], v[13], v[14], v[15]] }
        })
        .collect()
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
            // (and both triangles the pipeline draws, (0 1 2) and (2 3 0), must face the same way: a bow-tie or a quad with a collapsed
            // second triangle is not classified, so that skipping its bucket never drops a triangle GL would draw)
            let c = [p[3][0] - p[2][0], p[3][1] - p[2][1], p[3][2] - p[2][2]];
            let d = [p[0][0] - p[2][0], p[0][1] - p[2][1], p[0][2] - p[2][2]];
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let second = i64::from(c[u]) * i64::from(d[v]) - i64::from(c[v]) * i64::from(d[u]);
            if second == 0 || (second > 0) != (n[axis] > 0) {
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

/// Converts a terrain batch, quads in the mesher's order (the translucent layer; see [`compact_with`]).
pub fn compact(data: &[u32], vertex_count: i32, mode: u32, textured: bool, colored: bool, has_brightness: bool) -> CompactLayer {
    compact_with(data, vertex_count, mode, textured, colored, has_brightness, false)
}

/// Converts the batch of terrain layer `layer` (0 opaque and cut-out: bucketed by facing; 1 translucent: the mesher's order).
pub fn compact_layer(layer: usize, data: &[u32], vertex_count: i32, mode: u32, textured: bool, colored: bool, has_brightness: bool) -> CompactLayer {
    let mut c = compact_with(data, vertex_count, mode, textured, colored, has_brightness, layer == 0);
    if palette_encoding() && !c.is_empty() {
        c.palette = Some(Arc::new(encode_palette(&c.bytes)));
    }
    c
}

/// Converts a terrain batch. `data` is vanilla's interleaved layout, 8 words a vertex: position (3 floats), u, v (floats), colour
/// (r, g, b, a bytes), normal (3 signed bytes), the lightmap coordinate (two shorts: block, sky). A flag that is false means the batch
/// never set that attribute, and GL then uses its current value: texture coordinate (0, 0), colour white, lightmap coordinate (0, 0).
///
/// With `bucket` the quads are stored by facing (stable inside a facing, see the module doc), else in the mesher's order.
///
/// Panics on a mode other than `GL_QUADS` (a terrain batch has no other; nothing else is ported).
pub fn compact_with(data: &[u32], vertex_count: i32, mode: u32, textured: bool, colored: bool, has_brightness: bool, bucket: bool) -> CompactLayer {
    let map = if bucket { super::solid::active_map() } else { None };
    compact_with_map(data, vertex_count, mode, textured, colored, has_brightness, bucket, map.as_deref())
}

/// [`compact_with`] with the atlas' opaque sprites to classify the bucketed layer's solid quads with (SOD-10; None: none is solid).
#[allow(clippy::too_many_arguments)]
pub fn compact_with_map(data: &[u32], vertex_count: i32, mode: u32, textured: bool, colored: bool, has_brightness: bool, bucket: bool, solid: Option<&super::solid::SolidMap>) -> CompactLayer {
    assert!(mode == GL_QUADS, "a terrain batch of GL mode {mode} is not ported (only GL_QUADS)");
    let n = vertex_count.max(0) as usize;
    assert!(n.is_multiple_of(4), "a quad batch of {n} vertices is not whole quads");
    assert!(data.len() >= n * 8, "a batch of {n} vertices has {} words", data.len());
    let quads = n / 4;
    let mut out = CompactLayer { bytes: Vec::with_capacity(n * VERTEX_SIZE), quads: quads as u32, ..CompactLayer::default() };
    let mut facings: Vec<u8> = Vec::with_capacity(if bucket { quads } else { 0 });
    // SOD-10: with a map of the atlas' opaque sprites the axis-aligned quads of the layer that cannot be discarded go to their own buckets
    let solid_map = if bucket { solid } else { None };
    let mut boxes: Vec<super::solid::QuadBox> = Vec::with_capacity(if solid_map.is_some() { quads } else { 0 });
    let mut corners = [[0i32; 3]; 4];
    let (mut lo, mut hi) = ([i16::MAX; 3], [i16::MIN; 3]);
    // the nearest plane per axis-aligned facing (smallest for a positive facing, largest for a negative one)
    let mut planes = [0i32; 6];
    let mut seen = [false; 6];
    for quad in data[..n * 8].as_chunks::<32>().0 {
        let (mut uv_lo, mut uv_hi, mut alpha, mut exact) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2], 255u8, true);
        for (i, v) in quad.as_chunks::<8>().0.iter().enumerate() {
            let pos = [f32::from_bits(v[0]), f32::from_bits(v[1]), f32::from_bits(v[2])];
            let qp = pos.map(|c| quantise_pos(c, &mut out.clamped));
            corners[i] = qp.map(i32::from);
            for a in 0..3 {
                lo[a] = lo[a].min(qp[a]);
                hi[a] = hi[a].max(qp[a]);
            }
            let (u, w) = if textured { (f32::from_bits(v[3]), f32::from_bits(v[4])) } else { (0.0, 0.0) };
            let rgba = if colored { v[5].to_le_bytes() } else { [255; 4] };
            if solid_map.is_some() {
                exact &= (0..3).all(|k| pos[k] * POS_SCALE == f32::from(qp[k]));
                uv_lo = [uv_lo[0].min(u), uv_lo[1].min(w)];
                uv_hi = [uv_hi[0].max(u), uv_hi[1].max(w)];
                alpha = alpha.min(rgba[3]);
            }
            let (bl, sky) = if has_brightness { ((v[7] & 0xFFFF).min(255) as u8, (v[7] >> 16).min(255) as u8) } else { (0, 0) };
            for c in pos {
                out.bytes.extend_from_slice(&c.to_le_bytes());
            }
            out.bytes.push(bl);
            out.bytes.push(sky);
            out.bytes.extend_from_slice(&[0, 0]);
            out.bytes.extend_from_slice(&u.to_le_bytes());
            out.bytes.extend_from_slice(&w.to_le_bytes());
            out.bytes.extend_from_slice(&rgba);
        }
        let facing = facing_of(&corners);
        out.facing_mask |= facing.bit();
        if let Some(map) = solid_map {
            // (a quad that is not axis-aligned, a vertex with alpha, a texture rectangle that is not wholly opaque: cut-out)
            let candidate = facing != Facing::Undefined && alpha == 255 && textured && map.rect_opaque(uv_lo[0], uv_hi[0], uv_lo[1], uv_hi[1]);
            let ext = |k: usize| (corners.iter().map(|p| p[k]).min().unwrap_or(0), corners.iter().map(|p| p[k]).max().unwrap_or(0));
            let (x, y, z) = (ext(0), ext(1), ext(2));
            boxes.push(super::solid::QuadBox { bucket: bucket_pos(facing as usize) as u8, lo: [x.0, y.0, z.0], hi: [x.1, y.1, z.1], candidate, exact });
        }
        if bucket {
            facings.push(bucket_pos(facing as usize) as u8);
            let f = facing as usize;
            if f < 6 {
                let plane = corners[0][f % 3];
                planes[f] = match (seen[f], f < 3) {
                    (false, _) => plane,
                    (true, true) => planes[f].min(plane),
                    (true, false) => planes[f].max(plane),
                };
                seen[f] = true;
            }
        }
    }
    if quads > 0 {
        out.bounds_min = lo;
        out.bounds_max = hi;
    }
    if !bucket {
        out.bucket_quads[UNDEFINED_BUCKET] = quads as u32;
        return out;
    }
    out.planes = planes.map(|p| p as i16);
    // the solid quads' own buckets: the candidates that keep every depth tie they could have had with a cut-out quad (see `solid`)
    if !boxes.is_empty() {
        for (f, solid) in facings.iter_mut().zip(super::solid::solid_flags(&boxes)) {
            if solid {
                *f = bucket_of(bucket_facing(*f as usize), true) as u8;
            }
        }
    }
    for &f in &facings {
        out.bucket_quads[f as usize] += 1;
    }
    // a stable counting sort of the quads (4 vertices of VERTEX_SIZE bytes) by bucket
    let mut next = [0usize; BUCKETS];
    let mut at = 0;
    for (b, c) in out.bucket_quads.iter().enumerate() {
        next[b] = at;
        at += *c as usize;
    }
    let mut sorted = vec![0u8; out.bytes.len()];
    const QUAD_BYTES: usize = 4 * VERTEX_SIZE;
    for (q, &f) in facings.iter().enumerate() {
        let dst = next[f as usize];
        next[f as usize] += 1;
        sorted[dst * QUAD_BYTES..(dst + 1) * QUAD_BYTES].copy_from_slice(&out.bytes[q * QUAD_BYTES..(q + 1) * QUAD_BYTES]);
    }
    out.bytes = sorted;
    out
}

/// The vertices of compact bytes, decoded as the shader does.
pub fn decode(bytes: &[u8]) -> Vec<Vertex> {
    bytes
        .as_chunks::<VERTEX_SIZE>()
        .0
        .iter()
        .map(|v| {
            let f32_at = |o: usize| f32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
            Vertex { pos: [f32_at(0), f32_at(4), f32_at(8)], light: [v[12], v[13]], uv: [f32_at(16), f32_at(20)], rgba: [v[24], v[25], v[26], v[27]] }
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
        assert_eq!((c.quads, c.bytes.len(), c.clamped), (1, 4 * VERTEX_SIZE, 0));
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
    fn an_inexact_position_and_uv_are_kept_to_the_bit() {
        let mut p = top();
        p[0][0] = 1.0 / 9.0;
        p[1][1] = 8.0 / 9.0 + 2.0;
        let uv = [[0.125_019_53, 0.093_769_53]; 4];
        let data = quad(p, uv, [255; 4], (0, 0));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        let v = decode(&c.bytes);
        assert_eq!(v[0].pos[0], 1.0 / 9.0);
        assert_eq!(v[1].pos[1], 8.0 / 9.0 + 2.0);
        assert_eq!(v[0].uv, uv[0], "(sprite coordinates are not multiples of 1/65536)");
        // (only the bounds the culling reads are in 1/1024 block)
        assert_eq!(c.bounds_min[0], (1.0f32 / 9.0 * POS_SCALE).round() as i16);
    }

    #[test]
    fn the_layout_is_the_documented_one_byte_for_byte() {
        let data = quad(top(), [[0.25, 0.75]; 4], [1, 2, 3, 4], (16, 224));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        let v0 = &c.bytes[..VERTEX_SIZE];
        let f = |o: usize| f32::from_le_bytes([v0[o], v0[o + 1], v0[o + 2], v0[o + 3]]);
        assert_eq!([f(0), f(4), f(8)], [1.0, 3.0, 4.0]);
        assert_eq!((v0[12], v0[13]), (16, 224), "block light first, then sky light");
        assert_eq!((v0[14], v0[15]), (0, 0));
        assert_eq!([f(16), f(20)], [0.25, 0.75]);
        assert_eq!(&v0[24..], &[1, 2, 3, 4]);
    }

    #[test]
    fn negative_positions_and_the_ends_of_the_uv_range_clamp_the_way_gl_would_read_them() {
        let mut p = top();
        p[0] = [-0.0625, 16.0, 40.0];
        let data = quad(p, [[1.0, 0.0], [0.0, 1.0], [0.5, 0.5], [2.0, -1.0]], [0; 4], (0, 0));
        let c = compact(&data, 4, GL_QUADS, true, true, true);
        let v = decode(&c.bytes);
        assert_eq!(v[0].pos, [-0.0625, 16.0, 40.0], "z = 40 is outside the i16 range of the bounds: counted, but drawn where the mesher put it");
        assert_eq!(c.clamped, 1);
        assert_eq!(v[0].uv, [1.0, 0.0]);
        assert_eq!(v[3].uv, [2.0, -1.0], "the uv are the mesher's own: the sampler's repeat mode wraps them as GL does");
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
        assert_eq!((c.bucket_quads, c.bounds_min, c.bounds_max), ([0; BUCKETS], [0; 3], [0; 3]));
        let c = compact_with(&[], 0, GL_QUADS, true, true, true, true);
        assert!(c.is_empty() && c.bucket_quads == [0; BUCKETS]);
    }

    /// A quad whose first vertex has the colour `tag`, so that the order after the sort can be read back.
    fn tagged(p: [[f32; 3]; 4], tag: u8) -> Vec<u32> {
        quad(p, [[0.0; 2]; 4], [tag, 0, 0, 255], (0, 0))
    }

    fn tags(c: &CompactLayer) -> Vec<u8> {
        decode(&c.bytes).chunks(4).map(|q| q[0].rgba[0]).collect()
    }

    fn up(x: f32, y: f32) -> [[f32; 3]; 4] {
        [[x + 1.0, y, 1.0], [x + 1.0, y, 0.0], [x, y, 0.0], [x, y, 1.0]]
    }

    fn down(x: f32, y: f32) -> [[f32; 3]; 4] {
        [[x, y, 1.0], [x, y, 0.0], [x + 1.0, y, 0.0], [x + 1.0, y, 1.0]]
    }

    fn plant() -> [[f32; 3]; 4] {
        [[0., 0., 0.], [1., 0., 1.], [1., 1., 1.], [0., 1., 0.]]
    }

    /// A 32 x 32 atlas whose top-left 16 x 16 tile is opaque (u, v in 0..0.5).
    fn solid_map() -> super::super::solid::SolidMap {
        super::super::solid::SolidMap::new(32, 32, &[[0, 0, 16, 16]])
    }

    const OPAQUE_UV: [[f32; 2]; 4] = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];
    const CLEAR_UV: [[f32; 2]; 4] = [[0.5, 0.5], [1.0, 0.5], [1.0, 1.0], [0.5, 1.0]];

    fn solid_layer(data: &[u32], map: Option<&super::super::solid::SolidMap>) -> CompactLayer {
        compact_with_map(data, (data.len() / 8) as i32, GL_QUADS, true, true, true, true, map)
    }

    /// A +Y quad at height `y` over the block (x, z) with the texture rectangle `uv`, colour `rgba` (its red channel is the tag).
    fn up_at(x: f32, y: f32, z: f32, uv: [[f32; 2]; 4], rgba: [u8; 4]) -> Vec<u32> {
        quad([[x + 1.0, y, z + 1.0], [x + 1.0, y, z], [x, y, z], [x, y, z + 1.0]], uv, rgba, (0, 0))
    }

    /// A -Y quad.
    fn down_at(x: f32, y: f32, z: f32, uv: [[f32; 2]; 4], rgba: [u8; 4]) -> Vec<u32> {
        quad([[x, y, z + 1.0], [x, y, z], [x + 1.0, y, z], [x + 1.0, y, z + 1.0]], uv, rgba, (0, 0))
    }

    #[test]
    fn the_bucket_order_is_one_place_per_facing_and_the_shader_has_the_same() {
        let mut seen = [false; Facing::COUNT];
        for (pos, &f) in BUCKET_FACING.iter().enumerate() {
            assert!(!std::mem::replace(&mut seen[f as usize], true), "facing {f} twice");
            assert_eq!(bucket_pos(f as usize), pos);
            assert_eq!(bucket_facing(pos), f as usize);
            assert_eq!(bucket_of(f as usize, false), pos);
        }
        assert_eq!(bucket_facing(UNDEFINED_BUCKET), Facing::Undefined as usize);
        // the solid buckets: the same order, the not axis-aligned quads left out
        let solid: Vec<u8> = BUCKET_FACING.iter().copied().filter(|&f| f != Facing::Undefined as u8).collect();
        assert_eq!(solid, SOLID_FACING.to_vec());
        for (i, &f) in SOLID_FACING.iter().enumerate() {
            assert_eq!((bucket_of(f as usize, true), bucket_facing(SOLID_FIRST + i)), (SOLID_FIRST + i, f as usize));
        }
        let wgsl = include_str!("../../shaders/terrain_cull.wgsl");
        assert!(wgsl.contains(&format!("const BUCKET_FACINGS: u32 = {BUCKET_FACING_PACKED:#x}u;")), "the shader's table is {BUCKET_FACING_PACKED:#x}");
        assert!(wgsl.contains(&format!("const SOLID_FACINGS: u32 = {SOLID_FACING_PACKED:#x}u;")), "the shader's solid table is {SOLID_FACING_PACKED:#x}");
    }

    #[test]
    fn quads_of_all_facings_are_stored_in_the_bucket_order() {
        // one quad per facing, in the old order +X +Y +Z -X -Y -Z and a plant last; the tag (red) is the facing's number
        let tagged = |f: u8, p: [[f32; 3]; 4]| quad(p, [[0.0; 2]; 4], [f, 0, 0, 255], (0, 0));
        let data: Vec<u32> = [
            tagged(0, [[3., 1., 1.], [3., 0., 1.], [3., 0., 0.], [3., 1., 0.]]),
            tagged(1, up(2., 3.)),
            tagged(2, [[1., 1., 3.], [0., 1., 3.], [0., 0., 3.], [1., 0., 3.]]),
            tagged(3, [[2., 1., 0.], [2., 0., 0.], [2., 0., 1.], [2., 1., 1.]]),
            tagged(4, [[0., 2., 1.], [0., 2., 0.], [1., 2., 0.], [1., 2., 1.]]),
            tagged(5, [[1., 0., 2.], [0., 0., 2.], [0., 1., 2.], [1., 1., 2.]]),
            tagged(6, plant()),
        ]
        .concat();
        let c = compact_with(&data, 28, GL_QUADS, true, true, true, true);
        assert_eq!(c.bucket_quads, [1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(tags(&c), BUCKET_FACING.to_vec(), "+X +Z other +Y -Z -X -Y");
        assert_eq!(tags(&c), vec![0, 2, 6, 1, 5, 3, 4]);
    }

    #[test]
    fn quads_inside_opaque_sprites_go_to_the_solid_buckets_in_the_mesher_order() {
        let map = solid_map();
        // mesher order: cut-out +Y (1, transparent tile), solid +Y (2), solid -Y (3), a plant (4, opaque tile but not axis-aligned), solid +Y (5),
        // +Y with a vertex alpha of 200 (6), +Y over the edge of the opaque tile (7)
        let data: Vec<u32> = [
            up_at(2., 5., 4., CLEAR_UV, [1, 0, 0, 255]),
            up_at(4., 3., 4., OPAQUE_UV, [2, 0, 0, 255]),
            down_at(10., 2., 4., OPAQUE_UV, [3, 0, 0, 255]),
            quad(plant(), OPAQUE_UV, [4, 0, 0, 255], (0, 0)),
            up_at(8., 7., 4., OPAQUE_UV, [5, 0, 0, 255]),
            up_at(2., 9., 8., OPAQUE_UV, [6, 0, 0, 200]),
            up_at(6., 11., 8., [[0.0, 0.0], [0.6, 0.0], [0.6, 0.5], [0.0, 0.5]], [7, 0, 0, 255]),
        ]
        .concat();
        let c = solid_layer(&data, Some(&map));
        assert_eq!(c.quads, 7);
        // cut-out: +Y (1, 6, 7) and the plant (4); solid: +Y (2, 5) and -Y (3)
        let mut want = [0u32; BUCKETS];
        want[bucket_of(Facing::PosY as usize, false)] = 3;
        want[UNDEFINED_BUCKET] = 1;
        want[bucket_of(Facing::PosY as usize, true)] = 2;
        want[bucket_of(Facing::NegY as usize, true)] = 1;
        assert_eq!(c.bucket_quads, want);
        assert_eq!(tags(&c), vec![4, 1, 6, 7, 2, 5, 3]);
        // the planes and the facing mask cover the solid quads too (the back-face test is per facing)
        assert_eq!(c.planes[Facing::PosY as usize], 3 * 1024);
        assert_eq!(c.planes[Facing::NegY as usize], 2 * 1024);
        assert_eq!(c.facing_mask, Facing::PosY.bit() | Facing::NegY.bit() | Facing::Undefined.bit());
        // the same quads without a map: all cut-out, the order the layer always had
        let plain = solid_layer(&data, None);
        assert_eq!(plain.bucket_quads, cutout_buckets([0, 5, 0, 0, 1, 0, 1]));
        assert_eq!(tags(&plain), vec![4, 1, 2, 5, 6, 7, 3]);
        assert_eq!((plain.planes, plain.bounds_min, plain.bounds_max, plain.facing_mask), (c.planes, c.bounds_min, c.bounds_max, c.facing_mask));
        // the bytes are the same quads: sorted they are equal
        let sorted = |l: &CompactLayer| {
            let mut q: Vec<Vec<u8>> = l.bytes.chunks(4 * VERTEX_SIZE).map(<[u8]>::to_vec).collect();
            q.sort();
            q
        };
        assert_eq!(sorted(&c), sorted(&plain));
        // the translucent layer (not bucketed) never has solid quads
        let m = compact_with_map(&data, 28, GL_QUADS, true, true, true, false, Some(&map));
        assert_eq!(m.bucket_quads, cutout_buckets([0, 0, 0, 0, 0, 0, 7]));
    }

    #[test]
    fn a_solid_quad_behind_a_cutout_quad_it_touches_stays_behind_it() {
        let map = solid_map();
        // the cut-out overlay (alpha 128) first, then the solid quad on the same plane, then a solid quad elsewhere: the pair stays in its order
        let data: Vec<u32> = [up_at(4., 5., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(4., 5., 4., OPAQUE_UV, [2, 0, 0, 255]), up_at(8., 7., 4., OPAQUE_UV, [3, 0, 0, 255])].concat();
        let c = solid_layer(&data, Some(&map));
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, false)], 2);
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, true)], 1);
        assert_eq!(tags(&c), vec![1, 2, 3]);
        // the solid quad first and the overlay after it: both keep their order, the solid one is solid
        let data: Vec<u32> = [up_at(4., 5., 4., OPAQUE_UV, [2, 0, 0, 255]), up_at(4., 5., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(8., 7., 4., OPAQUE_UV, [3, 0, 0, 255])].concat();
        let c = solid_layer(&data, Some(&map));
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, false)], 1);
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, true)], 2);
        assert_eq!(tags(&c), vec![1, 2, 3]);
        // the overlay a block above: they do not touch
        let data: Vec<u32> = [up_at(4., 6., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(4., 5., 4., OPAQUE_UV, [2, 0, 0, 255])].concat();
        assert_eq!(solid_layer(&data, Some(&map)).bucket_quads[bucket_of(Facing::PosY as usize, true)], 1);
        // a neighbour in the same plane meets the cut-out quad in a whole edge: they cannot tie, it is solid
        let data: Vec<u32> = [up_at(4., 5., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(5., 5., 4., OPAQUE_UV, [2, 0, 0, 255])].concat();
        assert_eq!(solid_layer(&data, Some(&map)).bucket_quads[bucket_of(Facing::PosY as usize, true)], 1);
        // half a block over it they can: it stays behind
        let data: Vec<u32> = [up_at(4., 5., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(5.5, 5., 4., OPAQUE_UV, [2, 0, 0, 255]), up_at(4.5, 5., 4., OPAQUE_UV, [3, 0, 0, 255])].concat();
        assert_eq!(solid_layer(&data, Some(&map)).bucket_quads[bucket_of(Facing::PosY as usize, true)], 1, "4.5..5.5 overlaps the cut-out quad and stays behind it, 5.5..6.5 does not touch it");
        // a corner that is not on the 1/1024 grid cannot be trusted to be the neighbour's: it stays behind too
        let data: Vec<u32> = [up_at(4., 5., 4., OPAQUE_UV, [1, 0, 0, 128]), up_at(5.0003, 5., 4., OPAQUE_UV, [2, 0, 0, 255])].concat();
        assert_eq!(solid_layer(&data, Some(&map)).bucket_quads[bucket_of(Facing::PosY as usize, true)], 0);
    }

    #[test]
    fn a_quad_on_the_section_seam_stays_cutout() {
        let map = solid_map();
        // blocks at the edges of the section (x 0..1, x 15..16, z 0..1) and the roof (y 16), and one inside
        let data: Vec<u32> = [
            up_at(0., 5., 4., OPAQUE_UV, [1, 0, 0, 255]),
            up_at(15., 5., 8., OPAQUE_UV, [2, 0, 0, 255]),
            up_at(8., 5., 0., OPAQUE_UV, [3, 0, 0, 255]),
            up_at(8., 16., 8., OPAQUE_UV, [4, 0, 0, 255]),
            up_at(8., 5., 8., OPAQUE_UV, [5, 0, 0, 255]),
        ]
        .concat();
        let c = solid_layer(&data, Some(&map));
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, false)], 4);
        assert_eq!(c.bucket_quads[bucket_of(Facing::PosY as usize, true)], 1);
        assert_eq!(tags(&c), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_bucketed_layer_is_sorted_by_facing_and_keeps_the_mesher_order_inside_a_facing() {
        // mesher order: up(1), up(2), down(3), plant(4), up(5), down(6)
        let data: Vec<u32> =
            [tagged(up(0., 5.), 1), tagged(up(4., 3.), 2), tagged(down(0., 0.), 3), tagged(plant(), 4), tagged(up(8., 7.), 5), tagged(down(2., 1.), 6)].concat();
        let c = compact_with(&data, 24, GL_QUADS, true, true, true, true);
        assert_eq!(c.quads, 6);
        // the unaligned plant first, then +Y (1, 2, 5), then -Y (3, 6)
        assert_eq!(tags(&c), vec![4, 1, 2, 5, 3, 6]);
        assert_eq!(c.bucket_quads, cutout_buckets([0, 3, 0, 0, 2, 0, 1]));
        assert_eq!(c.bucket_quads.iter().sum::<u32>(), c.quads);
        // the planes: the smallest y of the +Y quads (3), the largest y of the -Y ones (1)
        assert_eq!(c.planes[Facing::PosY as usize], 3 * 1024);
        assert_eq!(c.planes[Facing::NegY as usize], 1024);
        assert_eq!(c.planes[Facing::PosX as usize], 0, "no +X quad");
        // the bounds cover every vertex
        assert_eq!((c.bounds_min, c.bounds_max), ([0, 0, 0], [9 * 1024, 7 * 1024, 1024]));
        // the same quads unbucketed: the mesher's order, everything in the last bucket
        let m = compact(&data, 24, GL_QUADS, true, true, true);
        assert_eq!(tags(&m), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(m.bucket_quads, cutout_buckets([0, 0, 0, 0, 0, 0, 6]));
        assert_eq!((m.facing_mask, m.bounds_min, m.bounds_max), (c.facing_mask, c.bounds_min, c.bounds_max));
        // and compact_layer picks by the layer
        assert_eq!(compact_layer(0, &data, 24, GL_QUADS, true, true, true), c);
        assert_eq!(compact_layer(1, &data, 24, GL_QUADS, true, true, true), m);
    }

    #[test]
    fn the_sorted_vertices_are_the_same_vertices() {
        let data: Vec<u32> = [tagged(up(0., 5.), 1), tagged(down(0., 0.), 2), tagged(up(4., 3.), 3)].concat();
        let a = compact_with(&data, 12, GL_QUADS, true, true, true, true);
        let b = compact_with(&data, 12, GL_QUADS, true, true, true, false);
        let mut qa: Vec<&[u8]> = a.bytes.chunks(4 * VERTEX_SIZE).collect();
        let mut qb: Vec<&[u8]> = b.bytes.chunks(4 * VERTEX_SIZE).collect();
        qa.sort();
        qb.sort();
        assert_eq!(qa, qb);
        assert_eq!(a.bytes.len(), b.bytes.len());
    }

    /// Quads of random vertices: values of `distinct` kinds (positions and uv share the pool), random light and colour.
    fn random_layer(n_quads: usize, pool: &[f32], seed: u64) -> CompactLayer {
        let mut s = seed;
        let mut next = move || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            s.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let mut data = Vec::new();
        for _ in 0..n_quads * 4 {
            let rgba = (next() as u32).to_le_bytes();
            let light = ((next() % 256) as u16, (next() % 256) as u16);
            let mut f = || pool[(next() >> 20) as usize % pool.len()];
            data.extend_from_slice(&vert([f(), f(), f()], [f(), f()], rgba, light));
        }
        compact_with(&data, (n_quads * 4) as i32, GL_QUADS, true, true, true, true)
    }

    #[test]
    fn the_palette_form_decodes_to_the_same_bits_as_the_wide_vertices() {
        // odd values on purpose: 1/9, the sprite coordinate that quantising moved, a NaN payload, -0.0, subnormals, infinities
        let pool = [0.0, -0.0, 1.0, 1.0 / 9.0, 8.0 / 9.0 + 2.0, 0.125_019_53, 6.133_333, f32::from_bits(0x7fc0_1234), f32::from_bits(1), f32::INFINITY, -17.5, 255.9375];
        let c = random_layer(200, &pool, 7);
        let form = encode_palette(&c.bytes);
        assert!(!form.raw);
        assert_eq!(form.vertices.len(), c.bytes.len() / VERTEX_SIZE * PALETTE_VERTEX_SIZE);
        assert!(form.values.len() <= pool.len(), "{} values for a pool of {}", form.values.len(), pool.len());
        let (wide, pal) = (decode(&c.bytes), decode_palette(&form));
        assert_eq!(wide.len(), pal.len());
        for (i, (a, b)) in wide.iter().zip(&pal).enumerate() {
            let bits = |v: &Vertex| [v.pos[0].to_bits(), v.pos[1].to_bits(), v.pos[2].to_bits(), v.uv[0].to_bits(), v.uv[1].to_bits()];
            assert_eq!(bits(a), bits(b), "vertex {i}");
            assert_eq!((a.light, a.rgba), (b.light, b.rgba), "vertex {i}");
        }
    }

    #[test]
    fn the_palette_holds_each_distinct_bit_pattern_once_in_first_use_order() {
        let c = compact_with(&quad(top(), [[0.25, 0.75]; 4], [1, 2, 3, 4], (16, 224)), 4, GL_QUADS, true, true, true, false);
        let form = encode_palette(&c.bytes);
        // x: 1, 2 (then repeats); y: 3; z: 4, 3; u .25; v .75
        let values: Vec<f32> = form.values.iter().map(|&b| f32::from_bits(b)).collect();
        assert_eq!(values, vec![1.0, 3.0, 4.0, 0.25, 0.75, 2.0]);
        let v0 = &form.vertices[..PALETTE_VERTEX_SIZE];
        assert_eq!(&v0[..10], &[0, 0, 1, 0, 2, 0, 3, 0, 4, 0], "indices of x y z u v of the first vertex");
        assert_eq!((v0[10], v0[11]), (16, 224));
        assert_eq!(&v0[12..], &[1, 2, 3, 4]);
        assert_eq!(form.gpu_bytes(), 4 * 16 + 6 * 4);
        // -0.0 and 0.0 are different bit patterns: both stay
        let z = compact_with(&quad([[0.0, -0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, -0.0, 0.0]], [[0.0; 2]; 4], [0; 4], (0, 0)), 4, GL_QUADS, true, true, true, false);
        let zf = encode_palette(&z.bytes);
        assert!(zf.values.contains(&(-0.0f32).to_bits()) && zf.values.contains(&0.0f32.to_bits()));
        assert_eq!(decode_palette(&zf)[0].pos[1].to_bits(), (-0.0f32).to_bits());
    }

    #[test]
    fn a_layer_with_more_than_65536_distinct_values_gets_the_raw_form_and_still_decodes_exactly() {
        // 15000 quads of random floats: 5 distinct values a vertex
        let mut s = 99u64;
        let mut next = move || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            f32::from_bits(0x3f80_0000 | ((s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 41) as u32))
        };
        let n = 15_000;
        let mut data = Vec::new();
        for _ in 0..n * 4 {
            data.extend_from_slice(&vert([next(), next(), next()], [next(), next()], [9, 8, 7, 6], (5, 4)));
        }
        let c = compact_with(&data, (n * 4) as i32, GL_QUADS, true, true, true, false);
        let form = encode_palette(&c.bytes);
        assert!(form.raw);
        assert_eq!(form.values.len(), n * 4 * 5);
        assert_eq!(form.vertices.len(), n * 4 * PALETTE_VERTEX_SIZE);
        assert_eq!(form.base_word(10), 10 | PALETTE_RAW);
        let (wide, pal) = (decode(&c.bytes), decode_palette(&form));
        assert!(wide.iter().zip(&pal).all(|(a, b)| a.pos.map(f32::to_bits) == b.pos.map(f32::to_bits) && a.uv.map(f32::to_bits) == b.uv.map(f32::to_bits) && a.rgba == b.rgba && a.light == b.light));
        // exactly 65536 distinct values still fit the 16-bit form
        let pool: Vec<f32> = (0..PALETTE_MAX).map(|i| f32::from_bits(0x3f80_0000 + i as u32)).collect();
        let mut data = Vec::new();
        for q in 0..PALETTE_MAX / 5 + 1 {
            for k in 0..4 {
                let at = (q * 4 + k) * 5;
                let g = |i: usize| pool[(at + i) % PALETTE_MAX];
                data.extend_from_slice(&vert([g(0), g(1), g(2)], [g(3), g(4)], [0; 4], (0, 0)));
            }
        }
        let c = compact_with(&data, (data.len() / 8) as i32, GL_QUADS, true, true, true, false);
        let form = encode_palette(&c.bytes);
        assert!(!form.raw && form.values.len() == PALETTE_MAX, "{} values, raw {}", form.values.len(), form.raw);
        assert_eq!(decode_palette(&form)[3].pos.map(f32::to_bits), decode(&c.bytes)[3].pos.map(f32::to_bits));
        assert_eq!(form.base_word(10), 10);
    }

    #[test]
    fn compact_layer_makes_no_form_unless_the_encoding_is_switched_on() {
        // (the switch is process-wide and only `tests/terrain_palette.rs` turns it on, in a process of its own)
        let data = quad(top(), [[0.25, 0.75]; 4], [1, 2, 3, 4], (16, 224));
        assert!(!palette_encoding());
        assert!(compact_layer(0, &data, 4, GL_QUADS, true, true, true).palette.is_none());
    }

    #[test]
    fn a_bow_tie_or_collapsed_second_triangle_is_not_axis_aligned() {
        // a plain rectangle, then a bow-tie: the first triangle faces -y, the second (2 3 0) faces +y
        assert_eq!(facing_of(&corners([[0., 0., 1.], [1., 0., 1.], [1., 0., 0.], [0., 0., 0.]])), Facing::PosY);
        assert_eq!(facing_of(&corners([[0., 0., 0.], [1., 0., 0.], [0., 0., 1.], [1., 0., 1.]])), Facing::Undefined);
        // the second triangle has no area (the fourth corner is on the first and third)
        assert_eq!(facing_of(&corners([[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [1., 0., 1.]])), Facing::Undefined);
    }
}
