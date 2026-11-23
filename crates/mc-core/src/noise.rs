//! `net.minecraft.world.gen.noise.{ImprovedNoise, PerlinNoise}`, bug-for-bug.
//!
//! Kept vanilla quirks: in the `size_y == 1` path the first corner uses the 2D gradient and the others the 3D
//! gradient with y = 0; `PerlinNoise` wraps integer coordinates modulo 2^24 per octave.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use crate::math_helper;
use mc_jvm::JavaRandom;

/// `1 - ((h & 8) >> 3)` as a double, by `hash & 15`.
const GRAD2_U: [f64; 16] = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
/// `grad2`'s `v` as an index into `[0.0, z, x]`: 0.0 below 4, x for 12 and 14, else z.
const GRAD_V2: [u8; 16] = [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 2, 1];
/// `grad3`'s `v` as an index into `[x, y, z]`: y below 4, x for 12 and 14, else z.
const GRAD_V3: [u8; 16] = [1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 0, 2, 0, 2];

/// Which implementation of `ImprovedNoise::add` runs: all give identical bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoiseSimd {
    /// One column at a time (the original code).
    Scalar,
    /// Two columns per step (SSE2, part of the x86-64 baseline).
    Sse2,
    /// Four columns per step (AVX2, runtime-detected; no FMA).
    Avx2,
}

/// The arguments of `ImprovedNoise::add` after the values.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub sx: i32,
    pub sy: i32,
    pub sz: i32,
    pub scx: f64,
    pub scy: f64,
    pub scz: f64,
    pub noise_scale: f64,
}

/// The implementation `add` uses: `MC_NOISE_SIMD=scalar|sse2|avx2` forces one (A/B runs, a safety valve), else the
/// best the CPU has.
pub fn simd_mode() -> NoiseSimd {
    use std::sync::atomic::Ordering;
    match SIMD_MODE.load(Ordering::Relaxed) {
        1 => return NoiseSimd::Scalar,
        2 => return NoiseSimd::Sse2,
        3 => return NoiseSimd::Avx2,
        _ => {}
    }
    let best = detect_best();
    let mode = match std::env::var("MC_NOISE_SIMD").as_deref() {
        Ok("scalar") => NoiseSimd::Scalar,
        Ok("sse2") if cfg!(target_arch = "x86_64") => NoiseSimd::Sse2,
        Ok("avx2") if best == NoiseSimd::Avx2 => NoiseSimd::Avx2,
        _ => best,
    };
    let code = match mode {
        NoiseSimd::Scalar => 1,
        NoiseSimd::Sse2 => 2,
        NoiseSimd::Avx2 => 3,
    };
    SIMD_MODE.store(code, Ordering::Relaxed);
    mode
}

/// 0 = not decided yet, else 1 scalar / 2 sse2 / 3 avx2.
static SIMD_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Forces the implementation `add` uses (A/B benches; `Avx2` needs the CPU feature).
#[doc(hidden)]
pub fn set_simd_mode(mode: NoiseSimd) {
    let code = match mode {
        NoiseSimd::Scalar => 1,
        NoiseSimd::Sse2 => 2,
        NoiseSimd::Avx2 => 3,
    };
    SIMD_MODE.store(code, std::sync::atomic::Ordering::Relaxed);
}

/// The implementation to use by default: AVX2 where the CPU has it (1.4x to 1.8x faster than scalar on the VM), else
/// scalar. The 2-wide SSE2 kernel is selectable but measured SLOWER than scalar (no blend / 64-bit compare in SSE2: 1.2x
/// to 1.5x slower), so it is never the default.
pub fn detect_best() -> NoiseSimd {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        return NoiseSimd::Avx2;
    }
    NoiseSimd::Scalar
}

pub struct ImprovedNoise {
    permutations: [i32; 512],
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
}

impl ImprovedNoise {
    pub fn new(random: &JavaRandom) -> Self {
        let offset_x = random.next_double() * 256.0;
        let offset_y = random.next_double() * 256.0;
        let offset_z = random.next_double() * 256.0;
        let mut p = [0i32; 512];
        for (i, v) in p.iter_mut().take(256).enumerate() {
            *v = i as i32;
        }
        for i in 0..256usize {
            let j = (random.next_int_bounded(256 - i as i32) + i as i32) as usize;
            p.swap(i, j);
            p[i + 256] = p[i];
        }
        Self { permutations: p, offset_x, offset_y, offset_z }
    }

    #[inline]
    fn perm(&self, i: i32) -> i32 {
        self.permutations[i as usize]
    }

    #[inline]
    fn lerp(delta: f64, min: f64, max: f64) -> f64 {
        min + delta * (max - min)
    }

    /// The gradient functions are branch-free: the hash is random, so the `if` chains of the Java code mispredicted
    /// about half the time (PERF.md, round 3). The operands, the operation order and the sign handling are the
    /// same: `-u` flips the sign bit, which is the xor below, also for zeros and NaN. `reference` (tests) keeps the
    /// branchy original; `matches_reference` compares the bits.
    #[inline(always)]
    fn grad2(hash: i32, x: f64, z: f64) -> f64 {
        let h = (hash & 15) as usize;
        // (1 - ((h & 8) >> 3)) as f64 * x : 1.0 * x or 0.0 * x (the multiplication is kept: 0.0 * x has x's sign)
        let u = GRAD2_U[h] * x;
        // v: 0.0 (h < 4), z (h != 12, 14) or x
        let v = [0.0, z, x][GRAD_V2[h] as usize];
        f64::from_bits(u.to_bits() ^ ((h as u64 & 1) << 63)) + f64::from_bits(v.to_bits() ^ ((h as u64 & 2) << 62))
    }

    #[inline(always)]
    fn grad3(hash: i32, x: f64, y: f64, z: f64) -> f64 {
        let h = (hash & 15) as usize;
        let c = [x, y, z, 0.0];
        // u: x (h < 8) or y; v: y (h < 4), z (h != 12, 14) or x
        let u = c[h >> 3];
        let v = c[GRAD_V3[h] as usize];
        f64::from_bits(u.to_bits() ^ ((h as u64 & 1) << 63)) + f64::from_bits(v.to_bits() ^ ((h as u64 & 2) << 62))
    }

    #[inline]
    fn fade(t: f64) -> f64 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    /// Java's `(int)d` followed by `if (d < i) i--`.
    #[inline]
    fn floor(d: f64) -> i32 {
        let i = d as i32;
        if d < i as f64 { i.wrapping_sub(1) } else { i }
    }

    /// Adds this octave's noise over the region to `values`. Dispatches on [`simd_mode`]: every mode gives the same
    /// bits (same operations per element in the same order, no FMA, no reassociation; `simd_matches_scalar_bits`).
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &self,
        values: &mut [f64],
        x: f64,
        y: f64,
        z: f64,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        scale_x: f64,
        scale_y: f64,
        scale_z: f64,
        noise_scale: f64,
    ) {
        let r = Region { x, y, z, sx: size_x, sy: size_y, sz: size_z, scx: scale_x, scy: scale_y, scz: scale_z, noise_scale };
        self.add_with(simd_mode(), values, &r);
    }

    /// `add` with an explicit implementation (tests, benches). `Avx2` needs the CPU feature.
    #[doc(hidden)]
    pub fn add_with(&self, mode: NoiseSimd, values: &mut [f64], r: &Region) {
        match mode {
            NoiseSimd::Scalar => self.add_scalar(values, r),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Sse2 => self.add_lanes::<2>(values, r),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Avx2 => {
                assert!(std::arch::is_x86_feature_detected!("avx2"), "AVX2 not available");
                // SAFETY: the feature was checked just above.
                unsafe { self.add_avx2(values, r) }
            }
            #[cfg(not(target_arch = "x86_64"))]
            _ => self.add_scalar(values, r),
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn add_avx2(&self, values: &mut [f64], r: &Region) {
        self.add_lanes::<4>(values, r)
    }

    /// The scalar implementation, the reference of the lane kernels.
    fn add_scalar(&self, values: &mut [f64], r: &Region) {
        let Region { x, y, z, sx: size_x, sy: size_y, sz: size_z, scx: scale_x, scy: scale_y, scz: scale_z, noise_scale } = *r;
        let mut idx = 0usize;
        if size_y == 1 {
            let amp = 1.0 / noise_scale;
            for ix in 0..size_x {
                let mut dx = x + ix as f64 * scale_x + self.offset_x;
                let fx = Self::floor(dx);
                let px = fx & 0xFF;
                dx -= fx as f64;
                let u = Self::fade(dx);
                for iz in 0..size_z {
                    let mut dz = z + iz as f64 * scale_z + self.offset_z;
                    let fz = Self::floor(dz);
                    let pz = fz & 0xFF;
                    dz -= fz as f64;
                    let w = Self::fade(dz);
                    let a = self.perm(px);
                    let aa = self.perm(a) + pz;
                    let b = self.perm(px + 1);
                    let ba = self.perm(b) + pz;
                    let l1 = Self::lerp(
                        u,
                        Self::grad2(self.perm(aa), dx, dz),
                        Self::grad3(self.perm(ba), dx - 1.0, 0.0, dz),
                    );
                    let l2 = Self::lerp(
                        u,
                        Self::grad3(self.perm(aa + 1), dx, 0.0, dz - 1.0),
                        Self::grad3(self.perm(ba + 1), dx - 1.0, 0.0, dz - 1.0),
                    );
                    values[idx] += Self::lerp(w, l1, l2) * amp;
                    idx += 1;
                }
            }
        } else {
            let amp = 1.0 / noise_scale;
            let mut last_py = -1;
            let (mut l1, mut l2, mut l3, mut l4) = (0.0, 0.0, 0.0, 0.0);
            for ix in 0..size_x {
                let mut dx = x + ix as f64 * scale_x + self.offset_x;
                let fx = Self::floor(dx);
                let px = fx & 0xFF;
                dx -= fx as f64;
                let u = Self::fade(dx);
                for iz in 0..size_z {
                    let mut dz = z + iz as f64 * scale_z + self.offset_z;
                    let fz = Self::floor(dz);
                    let pz = fz & 0xFF;
                    dz -= fz as f64;
                    let w = Self::fade(dz);
                    for iy in 0..size_y {
                        let mut dy = y + iy as f64 * scale_y + self.offset_y;
                        let fy = Self::floor(dy);
                        let py = fy & 0xFF;
                        dy -= fy as f64;
                        let v = Self::fade(dy);
                        // Vanilla only recomputes the corner gradients when the y lattice cell changes.
                        if iy == 0 || py != last_py {
                            last_py = py;
                            let a = self.perm(px) + py;
                            let aa = self.perm(a) + pz;
                            let ab = self.perm(a + 1) + pz;
                            let b = self.perm(px + 1) + py;
                            let ba = self.perm(b) + pz;
                            let bb = self.perm(b + 1) + pz;
                            l1 = Self::lerp(
                                u,
                                Self::grad3(self.perm(aa), dx, dy, dz),
                                Self::grad3(self.perm(ba), dx - 1.0, dy, dz),
                            );
                            l2 = Self::lerp(
                                u,
                                Self::grad3(self.perm(ab), dx, dy - 1.0, dz),
                                Self::grad3(self.perm(bb), dx - 1.0, dy - 1.0, dz),
                            );
                            l3 = Self::lerp(
                                u,
                                Self::grad3(self.perm(aa + 1), dx, dy, dz - 1.0),
                                Self::grad3(self.perm(ba + 1), dx - 1.0, dy, dz - 1.0),
                            );
                            l4 = Self::lerp(
                                u,
                                Self::grad3(self.perm(ab + 1), dx, dy - 1.0, dz - 1.0),
                                Self::grad3(self.perm(bb + 1), dx - 1.0, dy - 1.0, dz - 1.0),
                            );
                        }
                        let m1 = Self::lerp(v, l1, l2);
                        let m2 = Self::lerp(v, l3, l4);
                        values[idx] += Self::lerp(w, m1, m2) * amp;
                        idx += 1;
                    }
                }
            }
        }
    }

    /// `add` over `N` columns (x, z positions) at a time. The y sequence (`dy`, the lattice cell, the fade) does not
    /// depend on the column, so every lane follows the same `iy` loop and the same recompute decisions as the scalar
    /// code; per lane every float operation is the scalar one in the scalar order (no FMA, no reassociation), and
    /// the table lookups stay scalar. Lanes past the last column recompute the last column and are not stored.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    #[allow(clippy::needless_range_loop)]
    fn add_lanes<const N: usize>(&self, values: &mut [f64], r: &Region) {
        if r.sx <= 0 || r.sz <= 0 || r.sy <= 0 {
            return;
        }
        let (sz, sy) = (r.sz as usize, r.sy as usize);
        let ncols = r.sx as usize * sz;
        let amp = 1.0 / r.noise_scale;
        let mut c0 = 0usize;
        while c0 < ncols {
            let mut col = [0usize; N];
            let (mut dx, mut dz) = ([0.0f64; N], [0.0f64; N]);
            let (mut px, mut pz) = ([0i32; N], [0i32; N]);
            for l in 0..N {
                let c = (c0 + l).min(ncols - 1);
                col[l] = c;
                let (ix, iz) = ((c / sz) as i32, (c % sz) as i32);
                let mut ddx = r.x + ix as f64 * r.scx + self.offset_x;
                let fx = Self::floor(ddx);
                px[l] = fx & 0xFF;
                ddx -= fx as f64;
                dx[l] = ddx;
                let mut ddz = r.z + iz as f64 * r.scz + self.offset_z;
                let fz = Self::floor(ddz);
                pz[l] = fz & 0xFF;
                ddz -= fz as f64;
                dz[l] = ddz;
            }
            let u = fade_l(dx);
            let w = fade_l(dz);
            let dx1 = sub_l(dx, 1.0);
            let dz1 = sub_l(dz, 1.0);
            let live = N.min(ncols - c0);
            if r.sy == 1 {
                let zero = [0.0f64; N];
                let mut h = [[0u64; N]; 4];
                for l in 0..N {
                    let a = self.perm(px[l]);
                    let aa = self.perm(a) + pz[l];
                    let b = self.perm(px[l] + 1);
                    let ba = self.perm(b) + pz[l];
                    h[0][l] = self.perm(aa) as u64;
                    h[1][l] = self.perm(ba) as u64;
                    h[2][l] = self.perm(aa + 1) as u64;
                    h[3][l] = self.perm(ba + 1) as u64;
                }
                let l1 = lerp_l(u, grad2_l(h[0], dx, dz), grad3_l(h[1], dx1, zero, dz));
                let l2 = lerp_l(u, grad3_l(h[2], dx, zero, dz1), grad3_l(h[3], dx1, zero, dz1));
                let res = lerp_l(w, l1, l2);
                for l in 0..live {
                    values[col[l]] += res[l] * amp;
                }
            } else {
                let mut last_py = -1;
                let (mut l1, mut l2, mut l3, mut l4) = ([0.0f64; N], [0.0f64; N], [0.0f64; N], [0.0f64; N]);
                for iy in 0..r.sy {
                    let mut dy = r.y + iy as f64 * r.scy + self.offset_y;
                    let fy = Self::floor(dy);
                    let py = fy & 0xFF;
                    dy -= fy as f64;
                    let v = Self::fade(dy);
                    // Vanilla only recomputes the corner gradients when the y lattice cell changes.
                    if iy == 0 || py != last_py {
                        last_py = py;
                        let mut h = [[0u64; N]; 8];
                        for l in 0..N {
                            let a = self.perm(px[l]) + py;
                            let aa = self.perm(a) + pz[l];
                            let ab = self.perm(a + 1) + pz[l];
                            let b = self.perm(px[l] + 1) + py;
                            let ba = self.perm(b) + pz[l];
                            let bb = self.perm(b + 1) + pz[l];
                            h[0][l] = self.perm(aa) as u64;
                            h[1][l] = self.perm(ba) as u64;
                            h[2][l] = self.perm(ab) as u64;
                            h[3][l] = self.perm(bb) as u64;
                            h[4][l] = self.perm(aa + 1) as u64;
                            h[5][l] = self.perm(ba + 1) as u64;
                            h[6][l] = self.perm(ab + 1) as u64;
                            h[7][l] = self.perm(bb + 1) as u64;
                        }
                        let (vy, vy1) = ([dy; N], [dy - 1.0; N]);
                        l1 = lerp_l(u, grad3_l(h[0], dx, vy, dz), grad3_l(h[1], dx1, vy, dz));
                        l2 = lerp_l(u, grad3_l(h[2], dx, vy1, dz), grad3_l(h[3], dx1, vy1, dz));
                        l3 = lerp_l(u, grad3_l(h[4], dx, vy, dz1), grad3_l(h[5], dx1, vy, dz1));
                        l4 = lerp_l(u, grad3_l(h[6], dx, vy1, dz1), grad3_l(h[7], dx1, vy1, dz1));
                    }
                    let vv = [v; N];
                    let m1 = lerp_l(vv, l1, l2);
                    let m2 = lerp_l(vv, l3, l4);
                    let res = lerp_l(w, m1, m2);
                    for l in 0..live {
                        values[col[l] * sy + iy as usize] += res[l] * amp;
                    }
                }
            }
            c0 += N;
        }
    }

    /// `add` over single columns: column `c` is the `1 x size_y x 1` region at `(xs[c], y, zs[c])` (the octave's own coordinates, as
    /// [`PerlinNoise::get_region`] hands them to `add`; rows `scale_y` apart), its rows at `values[c * size_y ..]`. The bits are those of one `add` call per
    /// column; the SIMD kernels fill every lane with a different column (a one-column `add` leaves all but one lane idle).
    #[allow(clippy::too_many_arguments)]
    pub fn add_cols(&self, values: &mut [f64], xs: &[f64], zs: &[f64], y: f64, size_y: i32, scale_y: f64, noise_scale: f64) {
        self.add_cols_with(simd_mode(), values, xs, zs, y, size_y, scale_y, noise_scale);
    }

    /// [`add_cols`](Self::add_cols) with an explicit implementation (tests, benches). `Avx2` needs the CPU feature.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_cols_with(&self, mode: NoiseSimd, values: &mut [f64], xs: &[f64], zs: &[f64], y: f64, size_y: i32, scale_y: f64, noise_scale: f64) {
        match mode {
            NoiseSimd::Scalar => self.add_cols_scalar(values, xs, zs, y, size_y, scale_y, noise_scale),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Sse2 => self.add_cols_lanes::<2>(values, xs, zs, y, size_y, scale_y, noise_scale),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Avx2 => {
                assert!(std::arch::is_x86_feature_detected!("avx2"), "AVX2 not available");
                // SAFETY: the feature was checked just above.
                unsafe { self.add_cols_avx2(values, xs, zs, y, size_y, scale_y, noise_scale) }
            }
            #[cfg(not(target_arch = "x86_64"))]
            _ => self.add_cols_scalar(values, xs, zs, y, size_y, scale_y, noise_scale),
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    #[allow(clippy::too_many_arguments)]
    unsafe fn add_cols_avx2(&self, values: &mut [f64], xs: &[f64], zs: &[f64], y: f64, size_y: i32, scale_y: f64, noise_scale: f64) {
        self.add_cols_lanes::<4>(values, xs, zs, y, size_y, scale_y, noise_scale)
    }

    /// One `add` per column (the reference of the column kernels).
    #[allow(clippy::too_many_arguments)]
    fn add_cols_scalar(&self, values: &mut [f64], xs: &[f64], zs: &[f64], y: f64, size_y: i32, scale_y: f64, noise_scale: f64) {
        if size_y <= 0 {
            return;
        }
        let sy = size_y as usize;
        for (c, (&x, &z)) in xs.iter().zip(zs.iter()).enumerate() {
            let r = Region { x, y, z, sx: 1, sy: size_y, sz: 1, scx: 1.0, scy: scale_y, scz: 1.0, noise_scale };
            self.add_scalar(&mut values[c * sy..(c + 1) * sy], &r);
        }
    }

    /// [`add_lanes`](Self::add_lanes) for a list of 1 x 1 columns: lane `l` of a step is column `c0 + l`, so the lanes stay busy. Per lane every float
    /// operation is the scalar one in the scalar order; lanes past the last column recompute the last one and are not stored.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    #[allow(clippy::needless_range_loop, clippy::too_many_arguments)]
    fn add_cols_lanes<const N: usize>(&self, values: &mut [f64], xs: &[f64], zs: &[f64], y: f64, size_y: i32, scale_y: f64, noise_scale: f64) {
        if size_y <= 0 {
            return;
        }
        let sy = size_y as usize;
        let ncols = xs.len().min(zs.len());
        let amp = 1.0 / noise_scale;
        let mut c0 = 0usize;
        while c0 < ncols {
            let mut col = [0usize; N];
            let (mut dx, mut dz) = ([0.0f64; N], [0.0f64; N]);
            let (mut px, mut pz) = ([0i32; N], [0i32; N]);
            for l in 0..N {
                let c = (c0 + l).min(ncols - 1);
                col[l] = c;
                let mut ddx = xs[c] + self.offset_x;
                let fx = Self::floor(ddx);
                px[l] = fx & 0xFF;
                ddx -= fx as f64;
                dx[l] = ddx;
                let mut ddz = zs[c] + self.offset_z;
                let fz = Self::floor(ddz);
                pz[l] = fz & 0xFF;
                ddz -= fz as f64;
                dz[l] = ddz;
            }
            let u = fade_l(dx);
            let w = fade_l(dz);
            let dx1 = sub_l(dx, 1.0);
            let dz1 = sub_l(dz, 1.0);
            let live = N.min(ncols - c0);
            if sy == 1 {
                let zero = [0.0f64; N];
                let mut h = [[0u64; N]; 4];
                for l in 0..N {
                    let a = self.perm(px[l]);
                    let aa = self.perm(a) + pz[l];
                    let b = self.perm(px[l] + 1);
                    let ba = self.perm(b) + pz[l];
                    h[0][l] = self.perm(aa) as u64;
                    h[1][l] = self.perm(ba) as u64;
                    h[2][l] = self.perm(aa + 1) as u64;
                    h[3][l] = self.perm(ba + 1) as u64;
                }
                let l1 = lerp_l(u, grad2_l(h[0], dx, dz), grad3_l(h[1], dx1, zero, dz));
                let l2 = lerp_l(u, grad3_l(h[2], dx, zero, dz1), grad3_l(h[3], dx1, zero, dz1));
                let res = lerp_l(w, l1, l2);
                for l in 0..live {
                    values[col[l]] += res[l] * amp;
                }
            } else {
                let mut last_py = -1;
                let (mut l1, mut l2, mut l3, mut l4) = ([0.0f64; N], [0.0f64; N], [0.0f64; N], [0.0f64; N]);
                for iy in 0..size_y {
                    let mut dy = y + iy as f64 * scale_y + self.offset_y;
                    let fy = Self::floor(dy);
                    let py = fy & 0xFF;
                    dy -= fy as f64;
                    let v = Self::fade(dy);
                    // Vanilla only recomputes the corner gradients when the y lattice cell changes.
                    if iy == 0 || py != last_py {
                        last_py = py;
                        let mut h = [[0u64; N]; 8];
                        for l in 0..N {
                            let a = self.perm(px[l]) + py;
                            let aa = self.perm(a) + pz[l];
                            let ab = self.perm(a + 1) + pz[l];
                            let b = self.perm(px[l] + 1) + py;
                            let ba = self.perm(b) + pz[l];
                            let bb = self.perm(b + 1) + pz[l];
                            h[0][l] = self.perm(aa) as u64;
                            h[1][l] = self.perm(ba) as u64;
                            h[2][l] = self.perm(ab) as u64;
                            h[3][l] = self.perm(bb) as u64;
                            h[4][l] = self.perm(aa + 1) as u64;
                            h[5][l] = self.perm(ba + 1) as u64;
                            h[6][l] = self.perm(ab + 1) as u64;
                            h[7][l] = self.perm(bb + 1) as u64;
                        }
                        let (vy, vy1) = ([dy; N], [dy - 1.0; N]);
                        l1 = lerp_l(u, grad3_l(h[0], dx, vy, dz), grad3_l(h[1], dx1, vy, dz));
                        l2 = lerp_l(u, grad3_l(h[2], dx, vy1, dz), grad3_l(h[3], dx1, vy1, dz));
                        l3 = lerp_l(u, grad3_l(h[4], dx, vy, dz1), grad3_l(h[5], dx1, vy, dz1));
                        l4 = lerp_l(u, grad3_l(h[6], dx, vy1, dz1), grad3_l(h[7], dx1, vy1, dz1));
                    }
                    let vv = [v; N];
                    let m1 = lerp_l(vv, l1, l2);
                    let m2 = lerp_l(vv, l3, l4);
                    let res = lerp_l(w, m1, m2);
                    for l in 0..live {
                        values[col[l] * sy + iy as usize] += res[l] * amp;
                    }
                }
            }
            c0 += N;
        }
    }

    /// `add` that only has to produce the points with `need[i]` set (`i` indexes `values`: `(ix * size_z + iz) * size_y + iy`).
    /// The needed points get the bits `add` gives; the other points hold unspecified values (possibly partial sums), so the
    /// caller must not read them. Rows nobody needs are skipped. Vanilla's y cache is kept: the corner gradients of a run of
    /// rows in one y lattice cell are computed with the `dy` of the run's FIRST row (also when that row itself is not needed),
    /// so a needed row that finds the cache of another run recomputes it with its run's first-row `dy`.
    /// `size_y == 1` (no y loop, nothing to skip) runs the plain `add`.
    #[doc(hidden)]
    pub fn add_masked_with(&self, mode: NoiseSimd, values: &mut [f64], r: &Region, need: &[bool]) {
        if r.sy <= 1 {
            return self.add_with(mode, values, r);
        }
        match mode {
            NoiseSimd::Scalar => self.add_scalar_masked(values, r, need),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Sse2 => self.add_lanes_masked::<2>(values, r, need),
            #[cfg(target_arch = "x86_64")]
            NoiseSimd::Avx2 => {
                assert!(std::arch::is_x86_feature_detected!("avx2"), "AVX2 not available");
                // SAFETY: the feature was checked just above.
                unsafe { self.add_avx2_masked(values, r, need) }
            }
            #[cfg(not(target_arch = "x86_64"))]
            _ => self.add_scalar_masked(values, r, need),
        }
    }

    /// [`Self::add_masked_with`] with the implementation [`simd_mode`] picks.
    pub fn add_masked(&self, values: &mut [f64], r: &Region, need: &[bool]) {
        self.add_masked_with(simd_mode(), values, r, need)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn add_avx2_masked(&self, values: &mut [f64], r: &Region, need: &[bool]) {
        self.add_lanes_masked::<4>(values, r, need)
    }

    /// The scalar masked kernel (`size_y > 1`), the reference of the lane kernel.
    fn add_scalar_masked(&self, values: &mut [f64], r: &Region, need: &[bool]) {
        let Region { x, y, z, sx: size_x, sy: size_y, sz: size_z, scx: scale_x, scy: scale_y, scz: scale_z, noise_scale } = *r;
        if size_x <= 0 || size_z <= 0 || size_y <= 0 {
            return;
        }
        let amp = 1.0 / noise_scale;
        let sy = size_y as usize;
        let (mut l1, mut l2, mut l3, mut l4) = (0.0, 0.0, 0.0, 0.0);
        for ix in 0..size_x {
            let mut dx = x + ix as f64 * scale_x + self.offset_x;
            let fx = Self::floor(dx);
            let px = fx & 0xFF;
            dx -= fx as f64;
            let u = Self::fade(dx);
            for iz in 0..size_z {
                let base = (ix * size_z + iz) as usize * sy;
                if !need[base..base + sy].iter().any(|&n| n) {
                    continue; // no state crosses columns (iy == 0 always recomputes in the original)
                }
                let mut dz = z + iz as f64 * scale_z + self.offset_z;
                let fz = Self::floor(dz);
                let pz = fz & 0xFF;
                dz -= fz as f64;
                let w = Self::fade(dz);
                // `last_py` follows every row (as the original's does); a run is the rows since the last change of `py`.
                let mut last_py = -1;
                let (mut run_start, mut run_dy, mut run_py) = (-1i32, 0.0f64, 0i32);
                let mut cached_start = -1i32;
                for iy in 0..size_y {
                    let mut dy = y + iy as f64 * scale_y + self.offset_y;
                    let fy = Self::floor(dy);
                    let py = fy & 0xFF;
                    dy -= fy as f64;
                    if iy == 0 || py != last_py {
                        last_py = py;
                        run_start = iy;
                        run_dy = dy;
                        run_py = py;
                    }
                    if !need[base + iy as usize] {
                        continue;
                    }
                    let v = Self::fade(dy);
                    if cached_start != run_start {
                        cached_start = run_start;
                        let (dy0, py0) = (run_dy, run_py);
                        let a = self.perm(px) + py0;
                        let aa = self.perm(a) + pz;
                        let ab = self.perm(a + 1) + pz;
                        let b = self.perm(px + 1) + py0;
                        let ba = self.perm(b) + pz;
                        let bb = self.perm(b + 1) + pz;
                        l1 = Self::lerp(u, Self::grad3(self.perm(aa), dx, dy0, dz), Self::grad3(self.perm(ba), dx - 1.0, dy0, dz));
                        l2 = Self::lerp(
                            u,
                            Self::grad3(self.perm(ab), dx, dy0 - 1.0, dz),
                            Self::grad3(self.perm(bb), dx - 1.0, dy0 - 1.0, dz),
                        );
                        l3 = Self::lerp(
                            u,
                            Self::grad3(self.perm(aa + 1), dx, dy0, dz - 1.0),
                            Self::grad3(self.perm(ba + 1), dx - 1.0, dy0, dz - 1.0),
                        );
                        l4 = Self::lerp(
                            u,
                            Self::grad3(self.perm(ab + 1), dx, dy0 - 1.0, dz - 1.0),
                            Self::grad3(self.perm(bb + 1), dx - 1.0, dy0 - 1.0, dz - 1.0),
                        );
                    }
                    let m1 = Self::lerp(v, l1, l2);
                    let m2 = Self::lerp(v, l3, l4);
                    values[base + iy as usize] += Self::lerp(w, m1, m2) * amp;
                }
            }
        }
    }

    /// The lane version of [`Self::add_scalar_masked`] (`size_y > 1`): a row is skipped when no live lane of the group needs it;
    /// a row that runs computes all lanes and stores the live ones (stores of lanes that do not need the point are harmless).
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    #[allow(clippy::needless_range_loop)]
    fn add_lanes_masked<const N: usize>(&self, values: &mut [f64], r: &Region, need: &[bool]) {
        if r.sx <= 0 || r.sz <= 0 || r.sy <= 0 {
            return;
        }
        let (sz, sy) = (r.sz as usize, r.sy as usize);
        let ncols = r.sx as usize * sz;
        let amp = 1.0 / r.noise_scale;
        let mut c0 = 0usize;
        while c0 < ncols {
            let live = N.min(ncols - c0);
            let mut col = [0usize; N];
            for l in 0..N {
                col[l] = (c0 + l).min(ncols - 1);
            }
            if !(0..live).any(|l| need[col[l] * sy..col[l] * sy + sy].iter().any(|&n| n)) {
                c0 += N;
                continue;
            }
            let (mut dx, mut dz) = ([0.0f64; N], [0.0f64; N]);
            let (mut px, mut pz) = ([0i32; N], [0i32; N]);
            for l in 0..N {
                let c = col[l];
                let (ix, iz) = ((c / sz) as i32, (c % sz) as i32);
                let mut ddx = r.x + ix as f64 * r.scx + self.offset_x;
                let fx = Self::floor(ddx);
                px[l] = fx & 0xFF;
                ddx -= fx as f64;
                dx[l] = ddx;
                let mut ddz = r.z + iz as f64 * r.scz + self.offset_z;
                let fz = Self::floor(ddz);
                pz[l] = fz & 0xFF;
                ddz -= fz as f64;
                dz[l] = ddz;
            }
            let u = fade_l(dx);
            let w = fade_l(dz);
            let dx1 = sub_l(dx, 1.0);
            let dz1 = sub_l(dz, 1.0);
            let mut last_py = -1;
            let (mut run_start, mut run_dy, mut run_py) = (-1i32, 0.0f64, 0i32);
            let mut cached_start = -1i32;
            let (mut l1, mut l2, mut l3, mut l4) = ([0.0f64; N], [0.0f64; N], [0.0f64; N], [0.0f64; N]);
            for iy in 0..r.sy {
                let mut dy = r.y + iy as f64 * r.scy + self.offset_y;
                let fy = Self::floor(dy);
                let py = fy & 0xFF;
                dy -= fy as f64;
                if iy == 0 || py != last_py {
                    last_py = py;
                    run_start = iy;
                    run_dy = dy;
                    run_py = py;
                }
                if !(0..live).any(|l| need[col[l] * sy + iy as usize]) {
                    continue;
                }
                let v = Self::fade(dy);
                if cached_start != run_start {
                    cached_start = run_start;
                    let py0 = run_py;
                    let mut h = [[0u64; N]; 8];
                    for l in 0..N {
                        let a = self.perm(px[l]) + py0;
                        let aa = self.perm(a) + pz[l];
                        let ab = self.perm(a + 1) + pz[l];
                        let b = self.perm(px[l] + 1) + py0;
                        let ba = self.perm(b) + pz[l];
                        let bb = self.perm(b + 1) + pz[l];
                        h[0][l] = self.perm(aa) as u64;
                        h[1][l] = self.perm(ba) as u64;
                        h[2][l] = self.perm(ab) as u64;
                        h[3][l] = self.perm(bb) as u64;
                        h[4][l] = self.perm(aa + 1) as u64;
                        h[5][l] = self.perm(ba + 1) as u64;
                        h[6][l] = self.perm(ab + 1) as u64;
                        h[7][l] = self.perm(bb + 1) as u64;
                    }
                    let (vy, vy1) = ([run_dy; N], [run_dy - 1.0; N]);
                    l1 = lerp_l(u, grad3_l(h[0], dx, vy, dz), grad3_l(h[1], dx1, vy, dz));
                    l2 = lerp_l(u, grad3_l(h[2], dx, vy1, dz), grad3_l(h[3], dx1, vy1, dz));
                    l3 = lerp_l(u, grad3_l(h[4], dx, vy, dz1), grad3_l(h[5], dx1, vy, dz1));
                    l4 = lerp_l(u, grad3_l(h[6], dx, vy1, dz1), grad3_l(h[7], dx1, vy1, dz1));
                }
                let vv = [v; N];
                let m1 = lerp_l(vv, l1, l2);
                let m2 = lerp_l(vv, l3, l4);
                let res = lerp_l(w, m1, m2);
                for l in 0..live {
                    values[col[l] * sy + iy as usize] += res[l] * amp;
                }
            }
            c0 += N;
        }
    }
}

// Lane helpers: per lane exactly the scalar expression of `ImprovedNoise::{fade, lerp, grad2, grad3}`.

#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[allow(clippy::needless_range_loop)]
fn fade_l<const N: usize>(t: [f64; N]) -> [f64; N] {
    let mut o = [0.0; N];
    for l in 0..N {
        o[l] = t[l] * t[l] * t[l] * (t[l] * (t[l] * 6.0 - 15.0) + 10.0);
    }
    o
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[allow(clippy::needless_range_loop)]
fn sub_l<const N: usize>(t: [f64; N], d: f64) -> [f64; N] {
    let mut o = [0.0; N];
    for l in 0..N {
        o[l] = t[l] - d;
    }
    o
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[allow(clippy::needless_range_loop)]
fn lerp_l<const N: usize>(delta: [f64; N], min: [f64; N], max: [f64; N]) -> [f64; N] {
    let mut o = [0.0; N];
    for l in 0..N {
        o[l] = min[l] + delta[l] * (max[l] - min[l]);
    }
    o
}

/// All ones when `b`.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn mask(b: bool) -> u64 {
    0u64.wrapping_sub(b as u64)
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[allow(clippy::needless_range_loop)]
fn grad2_l<const N: usize>(hash: [u64; N], x: [f64; N], z: [f64; N]) -> [f64; N] {
    let mut o = [0.0; N];
    for l in 0..N {
        let h = hash[l] & 15;
        let u = (if h < 8 { 1.0 } else { 0.0 }) * x[l];
        let mx = mask(h >= 12 && h & 1 == 0);
        let mz = !(mask(h < 4) | mx);
        let vb = (x[l].to_bits() & mx) | (z[l].to_bits() & mz);
        o[l] = f64::from_bits(u.to_bits() ^ ((h & 1) << 63)) + f64::from_bits(vb ^ ((h & 2) << 62));
    }
    o
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[allow(clippy::needless_range_loop)]
fn grad3_l<const N: usize>(hash: [u64; N], x: [f64; N], y: [f64; N], z: [f64; N]) -> [f64; N] {
    let mut o = [0.0; N];
    for l in 0..N {
        let h = hash[l] & 15;
        let mu = mask(h >= 8);
        let ub = (x[l].to_bits() & !mu) | (y[l].to_bits() & mu);
        let my = mask(h < 4);
        let mx = mask(h >= 12 && h & 1 == 0);
        let mz = !(my | mx);
        let vb = (y[l].to_bits() & my) | (x[l].to_bits() & mx) | (z[l].to_bits() & mz);
        o[l] = f64::from_bits(ub ^ ((h & 1) << 63)) + f64::from_bits(vb ^ ((h & 2) << 62));
    }
    o
}

#[cfg(test)]
#[path = "noise_tests.rs"]
mod tests;

pub struct PerlinNoise {
    levels: Vec<ImprovedNoise>,
}

impl PerlinNoise {
    pub fn new(random: &JavaRandom, levels: usize) -> Self {
        Self { levels: (0..levels).map(|_| ImprovedNoise::new(random)).collect() }
    }

    /// `getRegion(values, x, y, z, ...)`: reuses `values` (zeroed) when given, like Java.
    #[allow(clippy::too_many_arguments)]
    pub fn get_region(
        &self,
        values: Option<Vec<f64>>,
        x: i32,
        y: i32,
        z: i32,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        scale_x: f64,
        scale_y: f64,
        scale_z: f64,
    ) -> Vec<f64> {
        self.region_impl(values, x, y, z, size_x, size_y, size_z, scale_x, scale_y, scale_z, None)
    }

    /// [`Self::get_region`] (`None` values) that only has to be right at the points with `need[i]` (same index layout as the
    /// result); the other points are unspecified. The 3D terrain noise uses it to skip the limit noise a point does not read.
    #[allow(clippy::too_many_arguments)]
    pub fn get_region_masked(
        &self,
        x: i32,
        y: i32,
        z: i32,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        scale_x: f64,
        scale_y: f64,
        scale_z: f64,
        need: &[bool],
    ) -> Vec<f64> {
        self.region_impl(None, x, y, z, size_x, size_y, size_z, scale_x, scale_y, scale_z, Some(need))
    }

    #[allow(clippy::too_many_arguments)]
    fn region_impl(
        &self,
        values: Option<Vec<f64>>,
        x: i32,
        y: i32,
        z: i32,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        scale_x: f64,
        scale_y: f64,
        scale_z: f64,
        need: Option<&[bool]>,
    ) -> Vec<f64> {
        let mut values = match values {
            Some(mut v) => {
                v.iter_mut().for_each(|e| *e = 0.0);
                v
            }
            None => {
                // Java: `new double[sizeX * sizeY * sizeZ]` (int product wraps; negative size throws).
                let n = size_x.wrapping_mul(size_y).wrapping_mul(size_z);
                assert!(n >= 0, "NegativeArraySizeException: {n}");
                vec![0.0; n as usize]
            }
        };
        let mut frequency = 1.0f64;
        for level in &self.levels {
            let mut dx = x as f64 * frequency * scale_x;
            let dy = y as f64 * frequency * scale_y;
            let mut dz = z as f64 * frequency * scale_z;
            let mut ix = math_helper::lfloor(dx);
            let mut iz = math_helper::lfloor(dz);
            dx -= ix as f64;
            dz -= iz as f64;
            ix = ix.wrapping_rem(16_777_216);
            iz = iz.wrapping_rem(16_777_216);
            dx += ix as f64;
            dz += iz as f64;
            if let Some(need) = need {
                assert_eq!(need.len(), values.len(), "mask length");
                let r = Region {
                    x: dx,
                    y: dy,
                    z: dz,
                    sx: size_x,
                    sy: size_y,
                    sz: size_z,
                    scx: scale_x * frequency,
                    scy: scale_y * frequency,
                    scz: scale_z * frequency,
                    noise_scale: frequency,
                };
                level.add_masked(&mut values, &r, need);
            } else {
                level.add(
                    &mut values,
                    dx,
                    dy,
                    dz,
                    size_x,
                    size_y,
                    size_z,
                    scale_x * frequency,
                    scale_y * frequency,
                    scale_z * frequency,
                    frequency,
                );
            }
            frequency /= 2.0;
        }
        values
    }

    /// The 2D overload: `getRegion(values, x, 10, z, sizeX, 1, sizeZ, scaleX, 1.0, scaleZ)`.
    #[allow(clippy::too_many_arguments)]
    pub fn get_region_2d(
        &self,
        values: Option<Vec<f64>>,
        x: i32,
        z: i32,
        size_x: i32,
        size_z: i32,
        scale_x: f64,
        scale_z: f64,
        _scale_exponent: f64,
    ) -> Vec<f64> {
        self.get_region(values, x, 10, z, size_x, 1, size_z, scale_x, 1.0, scale_z)
    }

    /// [`get_region`](Self::get_region) for a list of single columns: `cells[c] = (x, z)` is the region `(x, y, z)` of size `1 x size_y x 1`; column `c`'s rows are
    /// at `c * size_y ..` of the result. Every value has the bits of `get_region(None, x, y, z, 1, size_y, 1, ..)`, but the SIMD lanes hold different columns (the
    /// far-terrain sampler reads thousands of lone columns). `size_y == 1` with `y = 10` is [`get_region_2d`](Self::get_region_2d).
    #[allow(clippy::too_many_arguments)]
    pub fn get_columns(&self, cells: &[(i32, i32)], y: i32, size_y: i32, scale_x: f64, scale_y: f64, scale_z: f64) -> Vec<f64> {
        let mut values = vec![0.0; cells.len() * size_y.max(0) as usize];
        let (mut xs, mut zs) = (vec![0.0f64; cells.len()], vec![0.0f64; cells.len()]);
        let mut frequency = 1.0f64;
        for level in &self.levels {
            let dy = y as f64 * frequency * scale_y;
            for (c, &(x, z)) in cells.iter().enumerate() {
                let mut dx = x as f64 * frequency * scale_x;
                let mut dz = z as f64 * frequency * scale_z;
                let mut ix = math_helper::lfloor(dx);
                let mut iz = math_helper::lfloor(dz);
                dx -= ix as f64;
                dz -= iz as f64;
                ix = ix.wrapping_rem(16_777_216);
                iz = iz.wrapping_rem(16_777_216);
                dx += ix as f64;
                dz += iz as f64;
                xs[c] = dx;
                zs[c] = dz;
            }
            level.add_cols(&mut values, &xs, &zs, dy, size_y, scale_y * frequency, frequency);
            frequency /= 2.0;
        }
        values
    }

    /// One sample of the 2D noise at a fractional lattice position: what `get_region_2d(None, x, z, 1, 1, scale, scale, _)` would give at the
    /// non-integer `(x, z)` (the same per-level wrap of the integer part; WG-PRESETS-C's domain warp reads the noise off the lattice).
    pub fn sample_2d(&self, x: f64, z: f64, scale: f64) -> f64 {
        let mut values = [0.0f64];
        let mut frequency = 1.0f64;
        for level in &self.levels {
            let mut dx = x * frequency * scale;
            let dy = 10.0 * frequency;
            let mut dz = z * frequency * scale;
            let mut ix = math_helper::lfloor(dx);
            let mut iz = math_helper::lfloor(dz);
            dx -= ix as f64;
            dz -= iz as f64;
            ix = ix.wrapping_rem(16_777_216);
            iz = iz.wrapping_rem(16_777_216);
            dx += ix as f64;
            dz += iz as f64;
            level.add(&mut values, dx, dy, dz, 1, 1, 1, scale * frequency, frequency, scale * frequency, frequency);
            frequency /= 2.0;
        }
        values[0]
    }
}
