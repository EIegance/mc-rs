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
