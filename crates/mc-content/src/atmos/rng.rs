//! The simulation's own random numbers: a SplitMix64 stream per client (nothing of vanilla's `Random` or `wrnd` is ever drawn from) and a 3D value
//! noise vector field built on the same mixer. Pure integer / single-precision arithmetic, so a seed gives the same stream on every machine.

#[derive(Clone, Debug)]
pub struct SplitMix64 {
    state: u64,
}

/// The SplitMix64 output mixer: a good hash of one `u64`.
pub fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix64(self.state)
    }

    /// 0 (included) to 1 (excluded), 24 bits.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    /// `0..n` (n >= 1).
    pub fn below(&mut self, n: u32) -> u32 {
        (((self.next_u64() >> 32) * u64::from(n.max(1))) >> 32) as u32
    }

    /// `lo..=hi`.
    pub fn range_u32(&mut self, lo: u32, hi: u32) -> u32 {
        if hi <= lo {
            lo
        } else {
            lo + self.below(hi - lo + 1)
        }
    }

    /// `-r..=r` (r >= 0).
    pub fn offset(&mut self, r: i32) -> i32 {
        self.below(2 * r.max(0) as u32 + 1) as i32 - r.max(0)
    }
}

fn lattice(seed: u64, x: i32, y: i32, z: i32) -> [f32; 3] {
    let h = mix64(seed ^ (x as u32 as u64).wrapping_mul(0x9E37_79B1_85EB_CA87) ^ (y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9));
    let c = |shift: u32| ((h >> shift) & 0x1F_FFFF) as f32 / 0x1F_FFFF as f32 * 2.0 - 1.0;
    [c(0), c(21), c(42)]
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A smooth vector field, each component in -1 to 1: trilinear value noise over a hashed lattice.
pub fn vec_noise(seed: u64, p: [f32; 3]) -> [f32; 3] {
    let f = [p[0].floor(), p[1].floor(), p[2].floor()];
    let i = [f[0] as i32, f[1] as i32, f[2] as i32];
    let t = [smooth(p[0] - f[0]), smooth(p[1] - f[1]), smooth(p[2] - f[2])];
    let mut out = [0.0f32; 3];
    for dz in 0..2 {
        for dy in 0..2 {
            for dx in 0..2 {
                let w = (if dx == 1 { t[0] } else { 1.0 - t[0] }) * (if dy == 1 { t[1] } else { 1.0 - t[1] }) * (if dz == 1 { t[2] } else { 1.0 - t[2] });
                let v = lattice(seed, i[0] + dx, i[1] + dy, i[2] + dz);
                for (o, c) in out.iter_mut().zip(v) {
                    *o += c * w;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_is_fixed_by_the_seed() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        let xs: Vec<u64> = (0..8).map(|_| a.next_u64()).collect();
        assert_eq!(xs, (0..8).map(|_| b.next_u64()).collect::<Vec<_>>());
        // the reference value of SplitMix64 from seed 0
        assert_eq!(SplitMix64::new(0).next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_ne!(SplitMix64::new(1).next_u64(), SplitMix64::new(2).next_u64());
    }

    #[test]
    fn ranges_hold() {
        let mut r = SplitMix64::new(7);
        for _ in 0..5000 {
            let f = r.next_f32();
            assert!((0.0..1.0).contains(&f));
            assert!(r.below(5) < 5);
            let o = r.offset(3);
            assert!((-3..=3).contains(&o));
            assert!((2..=4).contains(&r.range_u32(2, 4)));
        }
        assert_eq!(r.range_u32(5, 5), 5);
        assert_eq!(r.offset(0), 0);
    }

    #[test]
    fn noise_is_smooth_and_bounded() {
        for k in 0..200 {
            let p = [k as f32 * 0.37 - 20.0, k as f32 * 0.11, 5.0 - k as f32 * 0.23];
            let n = vec_noise(9, p);
            assert!(n.iter().all(|c| (-1.0..=1.0).contains(c)));
            let q = vec_noise(9, [p[0] + 0.01, p[1], p[2]]);
            assert!((0..3).all(|i| (n[i] - q[i]).abs() < 0.1));
            assert_eq!(n, vec_noise(9, p));
        }
    }
}
