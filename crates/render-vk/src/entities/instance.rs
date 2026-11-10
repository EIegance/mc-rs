//! The per-instance record of the native entity path (N1): what changes from one model part to the next under the same GL state. It is the
//! `Inst` struct of `emu.wgsl` (std430: eight `vec4`, 128 bytes).
//!
//! - `rows`: the modelview's upper three rows (eye = rows . object; the fourth row is `0 0 0 1` for every modelview the game builds, and a part
//!   whose modelview is not affine is drawn by the emulator's own path instead);
//! - `nrm`: the rows of the inverse of the modelview's 3x3 (the normal matrix) with the `GL_RESCALE_NORMAL` factor in `nrm[0][3]`, as the
//!   emulator's uniform block holds them (`lighting::normal_matrix`); zero while lighting is off (the shader does not read them then);
//! - `color`: the current colour at the draw (`glColor`), `uv1`: the current unit-1 texture coordinate (the lightmap);
//! - `tex` (N1c, bindless batches): the part's texture as an image index and a sampler index into the frame's bindless tables, in the last two
//!   floats of the record (`uv1.zw` in the shader; the bits of two `u32`). Zero in the batches of the baseline tier.

use crate::emu::lighting::normal_matrix;
use crate::emu::matrix::Mat4;

/// Bytes of one instance in the storage buffer.
pub const INSTANCE_SIZE: usize = 128;

/// One instance (see the module comment).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub rows: [[f32; 4]; 3],
    pub nrm: [[f32; 4]; 3],
    pub color: [f32; 4],
    pub uv1: [f32; 2],
    pub tex: [u32; 2],
}

/// Appends a record whose matrices the GPU makes (E2, `entities::pose`): word 0 is the tape index of the part's matrix, word 1 the flags (bit 0: lighting
/// on, the normal matrix is needed), words 2-22 are zero and word 23 the tag (`tape::TAG`, a NaN pattern; the shader overwrites it with the 0.0 that
/// `n2.w` always is). Words 24-31 (colour, `uv1`, texture indices) are as [`Instance::write_to`] writes them.
pub fn write_tagged(out: &mut Vec<u8>, node: u32, lit: bool, color: [f32; 4], uv1: [f32; 2], tex: [u32; 2]) {
    let mut w = [0u32; INSTANCE_SIZE / 4];
    w[0] = node;
    w[1] = u32::from(lit);
    w[23] = super::tape::TAG;
    for c in 0..4 {
        w[24 + c] = color[c].to_bits();
    }
    w[28] = uv1[0].to_bits();
    w[29] = uv1[1].to_bits();
    w[30] = tex[0];
    w[31] = tex[1];
    let mut b = [0u8; INSTANCE_SIZE];
    for (o, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(w) {
        *o = v.to_le_bytes();
    }
    out.extend_from_slice(&b);
}

/// Whether `mv` is an affine transform (its fourth row is exactly `0 0 0 1`), the only kind an instance can hold. The matrix is
/// column-major: the fourth row is elements 3, 7, 11 and 15.
pub fn is_affine(mv: &Mat4) -> bool {
    mv.0[3] == 0.0 && mv.0[7] == 0.0 && mv.0[11] == 0.0 && mv.0[15] == 1.0
}

/// The rows of the normal matrix of an instance (see [`Instance::nrm`]) under `mv`: the emulator's `lighting::normal_matrix`.
fn nrm_rows(mv: &Mat4) -> [[f32; 4]; 3] {
    // PERF-GEN-3: the normal matrix is a function of the upper 3x3 alone (an inverse, a division and a square root in `f64`), and the parts of a model
    // that are only moved (no rotation of their own) share the 3x3 of the part drawn just before: the last answer is kept, keyed by the nine floats' bits
    // (the same bits, the same answer: nothing about the result changes).
    type Kept = Option<([u32; 9], [[f32; 4]; 3])>;
    thread_local! {
        static LAST: std::cell::Cell<Kept> = const { std::cell::Cell::new(None) };
    }
    let m = &mv.0;
    let key = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]].map(f32::to_bits);
    if let Some((k, rows)) = LAST.with(std::cell::Cell::get) {
        // (the nine words xor-folded: an array `==` of this size calls `memcmp`)
        if k.iter().zip(&key).fold(0u32, |d, (a, b)| d | (a ^ b)) == 0 {
            return rows;
        }
    }
    let rows = nrm_rows_of(mv);
    LAST.with(|l| l.set(Some((key, rows))));
    rows
}

fn nrm_rows_of(mv: &Mat4) -> [[f32; 4]; 3] {
    // (E2-0: the time of the computed ones, while the emulator profile is on)
    let t0 = NRM_PROFILE.load(std::sync::atomic::Ordering::Relaxed).then(crate::emu::profile::tick);
    // (a singular modelview has no inverse: the emulator's block holds the identity then)
    let (n, scale) = normal_matrix(mv).unwrap_or(([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1.0));
    let rows = [[n[0][0], n[0][1], n[0][2], scale], [n[1][0], n[1][1], n[1][2], 0.0], [n[2][0], n[2][1], n[2][2], 0.0]];
    if let Some(t0) = t0 {
        NRM_TICKS.fetch_add(crate::emu::profile::tick().wrapping_sub(t0), std::sync::atomic::Ordering::Relaxed);
        NRM_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    rows
}

/// E2-0: the emulator profile is on (set by `Profile::new`), the ticks spent computing normal matrices (cache misses of [`nrm_rows`]) and how often.
pub static NRM_PROFILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NRM_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static NRM_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (ticks, calls) of the normal matrices computed since the last call.
pub fn take_nrm_stats() -> (u64, u64) {
    (NRM_TICKS.swap(0, std::sync::atomic::Ordering::Relaxed), NRM_CALLS.swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// The rows of the normal matrix of a part under `mv` (`lit`: lighting on), as an instance record holds them: what the GPU's expansion (E2) checks against.
pub fn normal_rows(mv: &Mat4) -> [[f32; 4]; 3] {
    nrm_rows_of(mv)
}

impl Instance {
    /// The instance of a draw under `mv`. `lit`: lighting is on (the normal matrix is needed).
    pub fn new(mv: &Mat4, lit: bool, color: [f32; 4], uv1: [f32; 2]) -> Instance {
        Instance::with_nrm(mv, if lit { nrm_rows(mv) } else { [[0.0; 4]; 3] }, color, uv1)
    }

    fn with_nrm(mv: &Mat4, nrm: [[f32; 4]; 3], color: [f32; 4], uv1: [f32; 2]) -> Instance {
        let m = &mv.0;
        let row = |r: usize| [m[r], m[4 + r], m[8 + r], m[12 + r]];
        Instance { rows: [row(0), row(1), row(2)], nrm, color, uv1, tex: [0; 2] }
    }

    /// Appends the record's 128 bytes (as [`Instance::to_bytes`]) to `out`.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        let mut w = [0u32; INSTANCE_SIZE / 4];
        for r in 0..3 {
            for c in 0..4 {
                w[r * 4 + c] = self.rows[r][c].to_bits();
                w[12 + r * 4 + c] = self.nrm[r][c].to_bits();
            }
        }
        for c in 0..4 {
            w[24 + c] = self.color[c].to_bits();
        }
        w[28] = self.uv1[0].to_bits();
        w[29] = self.uv1[1].to_bits();
        w[30] = self.tex[0];
        w[31] = self.tex[1];
        let mut b = [0u8; INSTANCE_SIZE];
        for (o, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(w) {
            *o = v.to_le_bytes();
        }
        out.extend_from_slice(&b);
    }

    /// The record's 128 bytes (little endian, the shader's layout).
    pub fn to_bytes(&self) -> [u8; INSTANCE_SIZE] {
        let mut out = [0u8; INSTANCE_SIZE];
        let mut put = |at: usize, vals: &[f32]| {
            for (i, v) in vals.iter().enumerate() {
                out[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        for r in 0..3 {
            put(r * 16, &self.rows[r]);
            put(48 + r * 16, &self.nrm[r]);
        }
        put(96, &self.color);
        put(112, &self.uv1);
        out[120..124].copy_from_slice(&self.tex[0].to_le_bytes());
        out[124..128].copy_from_slice(&self.tex[1].to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_at(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }

    /// PERF-GEN-3: the kept answer is the computed one, for repeated, changed and singular matrices alike (a matrix that differs only in a
    /// translation, a sign of zero or a NaN is judged by the 3x3's bits).
    #[test]
    fn the_kept_normal_matrix_is_the_computed_one() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 40) as f32 / 16_777_216.0 - 0.5) * 4.0
        };
        let mut mv = Mat4::IDENTITY;
        for round in 0..400 {
            if round % 3 == 0 {
                for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
                    mv.0[i] = next();
                }
            }
            // (the translation moves on; the 3x3 may stay)
            mv.0[12] = next();
            mv.0[13] = next();
            match round {
                50 => mv.0[0] = 0.0,
                51 => mv.0[0] = -0.0,
                52 => mv.0[5] = f32::NAN,
                53 => mv.0 = [0.0; 16],
                _ => {}
            }
            let got = nrm_rows(&mv);
            let want = nrm_rows_of(&mv);
            assert_eq!(got.map(|r| r.map(f32::to_bits)), want.map(|r| r.map(f32::to_bits)), "round {round}");
        }
    }

    #[test]
    fn a_tagged_record_is_128_bytes_with_the_tape_index_the_flags_and_the_tag_where_the_matrices_go() {
        let mut out = Vec::new();
        write_tagged(&mut out, 4242, true, [0.1, 0.2, 0.3, 0.4], [240.0, 16.0], [5, 6]);
        write_tagged(&mut out, 7, false, [1.0; 4], [0.0; 2], [0; 2]);
        assert_eq!(out.len(), 2 * INSTANCE_SIZE);
        let w = |rec: usize, i: usize| u32::from_le_bytes(out[rec * INSTANCE_SIZE + i * 4..rec * INSTANCE_SIZE + i * 4 + 4].try_into().unwrap());
        assert_eq!([w(0, 0), w(0, 1), w(1, 0), w(1, 1)], [4242, 1, 7, 0]);
        assert!((2..23).all(|i| w(0, i) == 0), "words 2-22 are the GPU's to fill");
        assert_eq!((w(0, 23), w(1, 23)), (crate::entities::tape::TAG, crate::entities::tape::TAG));
        assert!(f32::from_bits(w(0, 23)).is_nan(), "no real record's n2.w looks like the tag");
        // the CPU's words are those of a whole record
        let whole = Instance { rows: [[0.0; 4]; 3], nrm: [[0.0; 4]; 3], color: [0.1, 0.2, 0.3, 0.4], uv1: [240.0, 16.0], tex: [5, 6] }.to_bytes();
        assert_eq!(out[96..128], whole[96..128]);
    }

    #[test]
    fn write_to_appends_the_bytes_of_to_bytes() {
        let mut mv = Mat4::IDENTITY;
        for (i, v) in mv.0.iter_mut().enumerate() {
            *v = i as f32 * 0.37 - 2.0;
        }
        mv.0[3] = 0.0;
        mv.0[7] = 0.0;
        mv.0[11] = 0.0;
        mv.0[15] = 1.0;
        let mut inst = Instance::new(&mv, true, [0.1, 0.2, 0.3, 0.4], [7.0, 9.0]);
        inst.tex = [5, 0x8000_0001];
        let mut out = vec![1u8, 2];
        inst.write_to(&mut out);
        assert_eq!(out.len(), 2 + INSTANCE_SIZE);
        assert_eq!(&out[2..], &inst.to_bytes()[..]);
    }

    #[test]
    fn the_record_is_128_bytes_in_the_shaders_order() {
        let mv = Mat4::translate(1.0, 2.0, 3.0).mul(&Mat4::scale(2.0, 4.0, 8.0));
        let b = Instance::new(&mv, true, [0.25, 0.5, 0.75, 1.0], [240.0, 16.0]).to_bytes();
        assert_eq!(b.len(), INSTANCE_SIZE);
        // rows: eye.x = 2 x + 1, eye.y = 4 y + 2, eye.z = 8 z + 3
        assert_eq!([f32_at(&b, 0), f32_at(&b, 4), f32_at(&b, 8), f32_at(&b, 12)], [2.0, 0.0, 0.0, 1.0]);
        assert_eq!([f32_at(&b, 16), f32_at(&b, 20), f32_at(&b, 24), f32_at(&b, 28)], [0.0, 4.0, 0.0, 2.0]);
        assert_eq!([f32_at(&b, 32), f32_at(&b, 36), f32_at(&b, 40), f32_at(&b, 44)], [0.0, 0.0, 8.0, 3.0]);
        // the normal matrix is the inverse of the 3x3: 1/2, 1/4, 1/8; the rescale factor is 1 / |third row of the inverse| = 8
        assert_eq!([f32_at(&b, 48), f32_at(&b, 52), f32_at(&b, 56)], [0.5, 0.0, 0.0]);
        assert_eq!(f32_at(&b, 60), 8.0);
        assert_eq!([f32_at(&b, 64), f32_at(&b, 68), f32_at(&b, 72), f32_at(&b, 76)], [0.0, 0.25, 0.0, 0.0]);
        assert_eq!([f32_at(&b, 80), f32_at(&b, 84), f32_at(&b, 88), f32_at(&b, 92)], [0.0, 0.0, 0.125, 0.0]);
        assert_eq!([f32_at(&b, 96), f32_at(&b, 100), f32_at(&b, 104), f32_at(&b, 108)], [0.25, 0.5, 0.75, 1.0]);
        assert_eq!([f32_at(&b, 112), f32_at(&b, 116)], [240.0, 16.0]);
        assert_eq!([f32_at(&b, 120), f32_at(&b, 124)], [0.0, 0.0]);
    }

    #[test]
    fn the_texture_indices_are_the_last_two_words_as_integers() {
        let mut i = Instance::new(&Mat4::IDENTITY, false, [1.0; 4], [240.0, 16.0]);
        // (not set: the baseline tier's batches read nothing there)
        assert_eq!(&i.to_bytes()[120..128], &[0u8; 8]);
        i.tex = [7, 0x0102_0304];
        let b = i.to_bytes();
        assert_eq!(u32::from_le_bytes(b[120..124].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(b[124..128].try_into().unwrap()), 0x0102_0304);
        // nothing else moved
        assert_eq!([f32_at(&b, 112), f32_at(&b, 116)], [240.0, 16.0]);
        assert_eq!(f32_at(&b, 96), 1.0);
    }

    #[test]
    fn the_normal_matrix_is_the_emulators() {
        // a rotation and a non-uniform scale: the instance holds exactly what the uniform block would
        let mv = Mat4::rotate(37.0, 0.3, 1.0, -0.2).mul(&Mat4::scale(1.5, -1.0, 0.75));
        let i = Instance::new(&mv, true, [1.0; 4], [0.0; 2]);
        let (n, s) = normal_matrix(&mv).expect("invertible");
        for (r, row) in n.iter().enumerate() {
            assert_eq!(&i.nrm[r][..3], &row[..]);
        }
        assert_eq!(i.nrm[0][3], s);
        assert_eq!((i.nrm[1][3], i.nrm[2][3]), (0.0, 0.0));
    }

    #[test]
    fn without_lighting_the_normal_matrix_is_left_zero() {
        let i = Instance::new(&Mat4::scale(2.0, 2.0, 2.0), false, [1.0; 4], [0.0; 2]);
        assert_eq!(i.nrm, [[0.0; 4]; 3]);
        assert_eq!(i.rows[0][0], 2.0);
    }

    #[test]
    fn a_singular_modelview_has_the_identity_normal_matrix() {
        let i = Instance::new(&Mat4::scale(0.0, 1.0, 1.0), true, [1.0; 4], [0.0; 2]);
        assert_eq!(i.nrm, [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
    }

    #[test]
    fn only_a_matrix_with_the_last_row_0_0_0_1_is_affine() {
        assert!(is_affine(&Mat4::IDENTITY));
        assert!(is_affine(&Mat4::translate(1.0, 2.0, 3.0).mul(&Mat4::rotate(30.0, 1.0, 0.0, 0.0))));
        for k in [3usize, 7, 11] {
            let mut m = Mat4::IDENTITY;
            m.0[k] = 0.5;
            assert!(!is_affine(&m), "element {k}");
        }
        let mut m = Mat4::IDENTITY;
        m.0[15] = 2.0;
        assert!(!is_affine(&m));
        // a perspective projection is not
        assert!(!is_affine(&Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, -1.0, 0.0, 0.0, 0.0, 0.0])));
    }
}
