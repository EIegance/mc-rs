//! The b1.7.3 noise classes (`ImprovedNoise`, `PerlinNoise`, `SimplexNoise`, `PerlinSimplexNoise`). They differ from the 1.6.4 ones in
//! `mc_core::noise`: the sample position is `(x + i) * scale + offset` (not `x + i * scale + offset`) and `PerlinNoise` does not wrap
//! its integer coordinates. See BETA173.md section 3.

use mc_jvm::JavaRandom;

/// `(int)d` then `-1` when `d < i` (the floor the noise uses).
#[inline]
fn floor(d: f64) -> i32 {
    let i = d as i32;
    if d < i as f64 {
        i.wrapping_sub(1)
    } else {
        i
    }
}

#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(delta: f64, min: f64, max: f64) -> f64 {
    min + delta * (max - min)
}

/// `gradientDot(hash, x, z)`
#[inline]
fn grad2(hash: i32, x: f64, z: f64) -> f64 {
    let h = hash & 15;
    let u = (1 - ((h & 8) >> 3)) as f64 * x;
    let v = if h < 4 {
        0.0
    } else if h != 12 && h != 14 {
        z
    } else {
        x
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

/// `gradientDot(hash, x, y, z)`
#[inline]
fn grad3(hash: i32, x: f64, y: f64, z: f64) -> f64 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h != 12 && h != 14 {
        z
    } else {
        x
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

pub struct ImprovedNoise {
    perm: [i32; 512],
    offset_x: f64,
    offset_y: f64,
    offset_z: f64,
}

impl ImprovedNoise {
    pub fn new(random: &JavaRandom) -> Self {
        let offset_x = random.next_double() * 256.0;
        let offset_y = random.next_double() * 256.0;
        let offset_z = random.next_double() * 256.0;
        let mut perm = [0i32; 512];
        for (i, v) in perm.iter_mut().take(256).enumerate() {
            *v = i as i32;
        }
        for i in 0..256usize {
            let j = (random.next_int_bounded(256 - i as i32) + i as i32) as usize;
            perm.swap(i, j);
            perm[i + 256] = perm[i];
        }
        Self { perm, offset_x, offset_y, offset_z }
    }

    #[inline]
    fn p(&self, i: i32) -> i32 {
        self.perm[i as usize]
    }

    /// `noise(x, y, z)`
    pub fn noise(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut x = x + self.offset_x;
        let mut y = y + self.offset_y;
        let mut z = z + self.offset_z;
        let fx = floor(x);
        let fy = floor(y);
        let fz = floor(z);
        let xi = fx & 0xFF;
        let yi = fy & 0xFF;
        let zi = fz & 0xFF;
        x -= fx as f64;
        y -= fy as f64;
        z -= fz as f64;
        let u = fade(x);
        let v = fade(y);
        let w = fade(z);
        let a = self.p(xi) + yi;
        let aa = self.p(a) + zi;
        let ab = self.p(a + 1) + zi;
        let b = self.p(xi + 1) + yi;
        let ba = self.p(b) + zi;
        let bb = self.p(b + 1) + zi;
        lerp(
            w,
            lerp(
                v,
                lerp(u, grad3(self.p(aa), x, y, z), grad3(self.p(ba), x - 1.0, y, z)),
                lerp(u, grad3(self.p(ab), x, y - 1.0, z), grad3(self.p(bb), x - 1.0, y - 1.0, z)),
            ),
            lerp(
                v,
                lerp(u, grad3(self.p(aa + 1), x, y, z - 1.0), grad3(self.p(ba + 1), x - 1.0, y, z - 1.0)),
                lerp(u, grad3(self.p(ab + 1), x, y - 1.0, z - 1.0), grad3(self.p(bb + 1), x - 1.0, y - 1.0, z - 1.0)),
            ),
        )
    }

    pub fn get_value(&self, x: f64, y: f64) -> f64 {
        self.noise(x, y, 0.0)
    }

    /// `add(values, x, y, z, sizeX, sizeY, sizeZ, scaleX, scaleY, scaleZ, noiseScale)`.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, values: &mut [f64], x: f64, y: f64, z: f64, size_x: i32, size_y: i32, size_z: i32, scale_x: f64, scale_y: f64, scale_z: f64, noise_scale: f64) {
        let amp = 1.0 / noise_scale;
        let mut idx = 0usize;
        if size_y == 1 {
            for xi in 0..size_x {
                let mut dx = (x + xi as f64) * scale_x + self.offset_x;
                let fx = floor(dx);
                let px = fx & 0xFF;
                dx -= fx as f64;
                let u = fade(dx);
                for zi in 0..size_z {
                    let mut dz = (z + zi as f64) * scale_z + self.offset_z;
                    let fz = floor(dz);
                    let pz = fz & 0xFF;
                    dz -= fz as f64;
                    let w = fade(dz);
                    let a = self.p(px);
                    let aa = self.p(a) + pz;
                    let b = self.p(px + 1);
                    let ba = self.p(b) + pz;
                    let l1 = lerp(u, grad2(self.p(aa), dx, dz), grad3(self.p(ba), dx - 1.0, 0.0, dz));
                    let l2 = lerp(u, grad3(self.p(aa + 1), dx, 0.0, dz - 1.0), grad3(self.p(ba + 1), dx - 1.0, 0.0, dz - 1.0));
                    values[idx] += lerp(w, l1, l2) * amp;
                    idx += 1;
                }
            }
            return;
        }
        let mut last_py = -1;
        let (mut l1, mut l2, mut l3, mut l4) = (0.0, 0.0, 0.0, 0.0);
        for xi in 0..size_x {
            let mut dx = (x + xi as f64) * scale_x + self.offset_x;
            let fx = floor(dx);
            let px = fx & 0xFF;
            dx -= fx as f64;
            let u = fade(dx);
            for zi in 0..size_z {
                let mut dz = (z + zi as f64) * scale_z + self.offset_z;
                let fz = floor(dz);
                let pz = fz & 0xFF;
                dz -= fz as f64;
                let w = fade(dz);
                for yi in 0..size_y {
                    let mut dy = (y + yi as f64) * scale_y + self.offset_y;
                    let fy = floor(dy);
                    let py = fy & 0xFF;
                    dy -= fy as f64;
                    let v = fade(dy);
                    if yi == 0 || py != last_py {
                        last_py = py;
                        let a = self.p(px) + py;
                        let aa = self.p(a) + pz;
                        let ab = self.p(a + 1) + pz;
                        let b = self.p(px + 1) + py;
                        let ba = self.p(b) + pz;
                        let bb = self.p(b + 1) + pz;
                        l1 = lerp(u, grad3(self.p(aa), dx, dy, dz), grad3(self.p(ba), dx - 1.0, dy, dz));
                        l2 = lerp(u, grad3(self.p(ab), dx, dy - 1.0, dz), grad3(self.p(bb), dx - 1.0, dy - 1.0, dz));
                        l3 = lerp(u, grad3(self.p(aa + 1), dx, dy, dz - 1.0), grad3(self.p(ba + 1), dx - 1.0, dy, dz - 1.0));
                        l4 = lerp(u, grad3(self.p(ab + 1), dx, dy - 1.0, dz - 1.0), grad3(self.p(bb + 1), dx - 1.0, dy - 1.0, dz - 1.0));
                    }
                    let m1 = lerp(v, l1, l2);
                    let m2 = lerp(v, l3, l4);
                    values[idx] += lerp(w, m1, m2) * amp;
                    idx += 1;
                }
            }
        }
    }
}

pub struct PerlinNoise {
    levels: Vec<ImprovedNoise>,
}

impl PerlinNoise {
    pub fn new(random: &JavaRandom, levels: usize) -> Self {
        Self { levels: (0..levels).map(|_| ImprovedNoise::new(random)).collect() }
    }

    pub fn get_value(&self, x: f64, y: f64) -> f64 {
        let mut sum = 0.0;
        let mut f = 1.0;
        for l in &self.levels {
            sum += l.get_value(x * f, y * f) / f;
            f /= 2.0;
        }
        sum
    }

    /// `getRegion(values, x, y, z, sizeX, sizeY, sizeZ, scaleX, scaleY, scaleZ)` into a fresh zeroed array.
    #[allow(clippy::too_many_arguments)]
    pub fn get_region(&self, x: f64, y: f64, z: f64, size_x: i32, size_y: i32, size_z: i32, scale_x: f64, scale_y: f64, scale_z: f64) -> Vec<f64> {
        let mut values = vec![0.0; (size_x * size_y * size_z) as usize];
        let mut f = 1.0;
        for l in &self.levels {
            l.add(&mut values, x, y, z, size_x, size_y, size_z, scale_x * f, scale_y * f, scale_z * f, f);
            f /= 2.0;
        }
        values
    }

    /// The 2-D overload: `getRegion(values, x, z, sizeX, sizeZ, scaleX, scaleZ, d)` = y 10.0, sizeY 1, scaleY 1.0.
    pub fn get_region_2d(&self, x: i32, z: i32, size_x: i32, size_z: i32, scale_x: f64, scale_z: f64) -> Vec<f64> {
        self.get_region(x as f64, 10.0, z as f64, size_x, 1, size_z, scale_x, 1.0, scale_z)
    }
}

const GRADIENTS: [[i32; 3]; 12] = [[1, 1, 0], [-1, 1, 0], [1, -1, 0], [-1, -1, 0], [1, 0, 1], [-1, 0, 1], [1, 0, -1], [-1, 0, -1], [0, 1, 1], [0, -1, 1], [0, 1, -1], [0, -1, -1]];

pub struct SimplexNoise {
    perm: [i32; 512],
    offset_x: f64,
    offset_y: f64,
}

#[inline]
fn fast_floor(x: f64) -> i32 {
    if x > 0.0 {
        x as i32
    } else {
        (x as i32).wrapping_sub(1)
    }
}

#[inline]
fn dot(g: &[i32; 3], x: f64, y: f64) -> f64 {
    g[0] as f64 * x + g[1] as f64 * y
}

impl SimplexNoise {
    pub fn new(random: &JavaRandom) -> Self {
        let offset_x = random.next_double() * 256.0;
        let offset_y = random.next_double() * 256.0;
        let _offset_z = random.next_double() * 256.0;
        let mut perm = [0i32; 512];
        for (i, v) in perm.iter_mut().take(256).enumerate() {
            *v = i as i32;
        }
        for i in 0..256usize {
            let j = (random.next_int_bounded(256 - i as i32) + i as i32) as usize;
            perm.swap(i, j);
            perm[i + 256] = perm[i];
        }
        Self { perm, offset_x, offset_y }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, values: &mut [f64], x: f64, y: f64, size_x: i32, size_y: i32, scale_x: f64, scale_y: f64, noise_scale: f64) {
        let f2 = 0.5 * (mc_jvm::java_math::sqrt(3.0) - 1.0);
        let g2 = (3.0 - mc_jvm::java_math::sqrt(3.0)) / 6.0;
        let mut idx = 0usize;
        for xi in 0..size_x {
            let sx = (x + xi as f64) * scale_x + self.offset_x;
            for yi in 0..size_y {
                let sy = (y + yi as f64) * scale_y + self.offset_y;
                let s = (sx + sy) * f2;
                let i = fast_floor(sx + s);
                let j = fast_floor(sy + s);
                let t = (i + j) as f64 * g2;
                let x0 = i as f64 - t;
                let y0 = j as f64 - t;
                let dx0 = sx - x0;
                let dy0 = sy - y0;
                let (i1, j1) = if dx0 > dy0 { (1, 0) } else { (0, 1) };
                let dx1 = dx0 - i1 as f64 + g2;
                let dy1 = dy0 - j1 as f64 + g2;
                let dx2 = dx0 - 1.0 + 2.0 * g2;
                let dy2 = dy0 - 1.0 + 2.0 * g2;
                let ii = i & 0xFF;
                let jj = j & 0xFF;
                let g0 = (self.perm[(ii + self.perm[jj as usize]) as usize] % 12) as usize;
                let gi1 = (self.perm[(ii + i1 + self.perm[(jj + j1) as usize]) as usize] % 12) as usize;
                let gi2 = (self.perm[(ii + 1 + self.perm[(jj + 1) as usize]) as usize] % 12) as usize;
                let mut t0 = 0.5 - dx0 * dx0 - dy0 * dy0;
                let n0 = if t0 < 0.0 {
                    0.0
                } else {
                    t0 *= t0;
                    t0 * t0 * dot(&GRADIENTS[g0], dx0, dy0)
                };
                let mut t1 = 0.5 - dx1 * dx1 - dy1 * dy1;
                let n1 = if t1 < 0.0 {
                    0.0
                } else {
                    t1 *= t1;
                    t1 * t1 * dot(&GRADIENTS[gi1], dx1, dy1)
                };
                let mut t2 = 0.5 - dx2 * dx2 - dy2 * dy2;
                let n2 = if t2 < 0.0 {
                    0.0
                } else {
                    t2 *= t2;
                    t2 * t2 * dot(&GRADIENTS[gi2], dx2, dy2)
                };
                values[idx] += 70.0 * (n0 + n1 + n2) * noise_scale;
                idx += 1;
            }
        }
    }
}

pub struct PerlinSimplexNoise {
    levels: Vec<SimplexNoise>,
}

impl PerlinSimplexNoise {
    pub fn new(random: &JavaRandom, levels: usize) -> Self {
        Self { levels: (0..levels).map(|_| SimplexNoise::new(random)).collect() }
    }

    /// `getRegion(values, x, y, sizeX, sizeY, scaleX, scaleY, scaleExponent)` (the y exponent 0.5) into a fresh array.
    #[allow(clippy::too_many_arguments)]
    pub fn get_region(&self, x: f64, y: f64, size_x: i32, size_y: i32, scale_x: f64, scale_y: f64, exponent_x: f64) -> Vec<f64> {
        let scale_x = scale_x / 1.5;
        let scale_y = scale_y / 1.5;
        let mut values = vec![0.0; (size_x * size_y) as usize];
        let mut fx = 1.0;
        let mut fy = 1.0;
        for l in &self.levels {
            l.add(&mut values, x, y, size_x, size_y, scale_x * fx, scale_y * fx, 0.55 / fy);
            fx *= exponent_x;
            fy *= 0.5;
        }
        values
    }
}
