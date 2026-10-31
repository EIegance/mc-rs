//! The lattice noise of the WG-CAVES2 carvers: smooth 3D value noise in 0..1 from one cheap hash per lattice corner. A pure function of the
//! seed and the (already scaled) position.

use crate::math_helper::floor_d;

/// The value at a lattice corner, 0..1.
#[inline]
pub(super) fn lat(seed: u64, ix: i32, iy: i32, iz: i32) -> f32 {
    let mut h = seed ^ (ix as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (iy as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (iz as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 32;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h ^= h >> 32;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h ^= h >> 32;
    (h >> 40) as f32 * (1.0 / 16_777_216.0)
}

/// Smooth value noise (0..1) at the position `(x, y, z)` in lattice units.
#[inline]
pub(super) fn value(seed: u64, x: f64, y: f64, z: f64) -> f32 {
    value_by(|a, b, c| lat(seed, a, b, c), x, y, z)
}

/// [`value`] with the lattice corner values from `c` (which must answer `lat(seed, ..)`: callers that cached corners get the same bits).
#[inline(always)]
pub(super) fn value_by(c: impl Fn(i32, i32, i32) -> f32, x: f64, y: f64, z: f64) -> f32 {
    let (ix, iy, iz) = (floor_d(x), floor_d(y), floor_d(z));
    let (fx, fy, fz) = ((x - ix as f64) as f32, (y - iy as f64) as f32, (z - iz as f64) as f32);
    let (sx, sy, sz) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy), fz * fz * (3.0 - 2.0 * fz));
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c = |dx: i32, dy: i32, dz: i32| c(ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz));
    let x00 = l(c(0, 0, 0), c(1, 0, 0), sx);
    let x10 = l(c(0, 1, 0), c(1, 1, 0), sx);
    let x01 = l(c(0, 0, 1), c(1, 0, 1), sx);
    let x11 = l(c(0, 1, 1), c(1, 1, 1), sx);
    l(l(x00, x10, sy), l(x01, x11, sy), sz)
}

/// [`value_by`] of three noises at the same position (the warp's x, y and z): the position's cell and weights are worked out once.
#[inline(always)]
pub(super) fn value3_by(c0: impl Fn(i32, i32, i32) -> f32, c1: impl Fn(i32, i32, i32) -> f32, c2: impl Fn(i32, i32, i32) -> f32, x: f64, y: f64, z: f64) -> [f32; 3] {
    let (ix, iy, iz) = (floor_d(x), floor_d(y), floor_d(z));
    let (fx, fy, fz) = ((x - ix as f64) as f32, (y - iy as f64) as f32, (z - iz as f64) as f32);
    let (sx, sy, sz) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy), fz * fz * (3.0 - 2.0 * fz));
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let one = |c: &dyn Fn(i32, i32, i32) -> f32| {
        let c = |dx: i32, dy: i32, dz: i32| c(ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz));
        let x00 = l(c(0, 0, 0), c(1, 0, 0), sx);
        let x10 = l(c(0, 1, 0), c(1, 1, 0), sx);
        let x01 = l(c(0, 0, 1), c(1, 0, 1), sx);
        let x11 = l(c(0, 1, 1), c(1, 1, 1), sx);
        l(l(x00, x10, sy), l(x01, x11, sy), sz)
    };
    [one(&c0), one(&c1), one(&c2)]
}
