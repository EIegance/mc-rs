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

/// Whether `mv` is an affine transform (its fourth row is exactly `0 0 0 1`), the only kind an instance can hold. The matrix is
/// column-major: the fourth row is elements 3, 7, 11 and 15.
pub fn is_affine(mv: &Mat4) -> bool {
    mv.0[3] == 0.0 && mv.0[7] == 0.0 && mv.0[11] == 0.0 && mv.0[15] == 1.0
}

/// The rows of the normal matrix of an instance (see [`Instance::nrm`]) under `mv`: the emulator's `lighting::normal_matrix`.
fn nrm_rows(mv: &Mat4) -> [[f32; 4]; 3] {
    // (a singular modelview has no inverse: the emulator's block holds the identity then)
    let (n, scale) = normal_matrix(mv).unwrap_or(([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1.0));
    [[n[0][0], n[0][1], n[0][2], scale], [n[1][0], n[1][1], n[1][2], 0.0], [n[2][0], n[2][1], n[2][2], 0.0]]
}

/// The bits of the upper 3x3 of `mv` (column-major: elements 0-2, 4-6, 8-10), all the normal matrix depends on.
fn upper3x3_bits(mv: &Mat4) -> [u32; 9] {
    let m = &mv.0;
    [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]].map(f32::to_bits)
}

/// The last normal matrix made (EP1): the parts of one model that turn with it but not on their own (a body, legs at rest, a head looking
/// ahead) have the same 3x3 under their own translations, so most parts reuse it. Keyed by the bits of the 3x3: the function is pure, so a hit
/// gives the very bits a call would.
#[derive(Clone, Copy, Debug, Default)]
pub struct NrmCache {
    last: Option<([u32; 9], [[f32; 4]; 3])>,
    pub hits: u64,
}

impl NrmCache {
    pub fn rows(&mut self, mv: &Mat4) -> [[f32; 4]; 3] {
        let key = upper3x3_bits(mv);
        if let Some((k, rows)) = self.last {
            if k == key {
                self.hits += 1;
                return rows;
            }
        }
        let rows = nrm_rows(mv);
        self.last = Some((key, rows));
        rows
    }
}

impl Instance {
    /// The instance of a draw under `mv`. `lit`: lighting is on (the normal matrix is needed).
    pub fn new(mv: &Mat4, lit: bool, color: [f32; 4], uv1: [f32; 2]) -> Instance {
        Instance::with_nrm(mv, if lit { nrm_rows(mv) } else { [[0.0; 4]; 3] }, color, uv1)
    }

    /// [`Instance::new`] with the normal matrix from `cache` (the same bits).
    pub fn new_cached(mv: &Mat4, lit: bool, color: [f32; 4], uv1: [f32; 2], cache: &mut NrmCache) -> Instance {
        Instance::with_nrm(mv, if lit { cache.rows(mv) } else { [[0.0; 4]; 3] }, color, uv1)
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
        for v in w {
            out.extend_from_slice(&v.to_le_bytes());
        }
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
    fn the_normal_matrix_cache_gives_the_bits_of_a_call() {
        let mut cache = NrmCache::default();
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state % 2000) as f32 / 300.0 - 3.0
        };
        let mut base = Mat4::IDENTITY;
        for k in 0..2000 {
            if k % 5 == 0 {
                for i in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
                    base.0[i] = next();
                }
            }
            // a translation of its own (the cache must not look at it) and sometimes a zero or singular 3x3
            let mut mv = base;
            mv.0[12] = next();
            mv.0[13] = next();
            if k % 97 == 0 {
                mv.0[0] = 0.0;
                mv.0[4] = 0.0;
                mv.0[8] = 0.0;
            }
            for lit in [true, false] {
                let a = Instance::new(&mv, lit, [1.0; 4], [0.0; 2]);
                let b = Instance::new_cached(&mv, lit, [1.0; 4], [0.0; 2], &mut cache);
                assert_eq!(a.to_bytes(), b.to_bytes(), "{k} {lit}");
            }
        }
        assert!(cache.hits > 1000, "{}", cache.hits);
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
