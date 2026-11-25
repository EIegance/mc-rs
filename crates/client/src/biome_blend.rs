//! Biome Blend radius (slice GFXFIX-2; **not vanilla** unless 1; option `biome_blend`, Video page, both renderers, applies live).
//!
//! 1.6.4 already blends: `GrassBlock`, `LeavesBlock` and `LiquidBlock.getColorTint` sum the biome colours of the 3 x 3 columns round the block and
//! divide each channel by 9 (integer division). The radius `r` generalises that to the (2r+1) x (2r+1) columns, as better-biome-blend does:
//!
//! - `1` ("3x3", the default) is vanilla, byte for byte: the mesher takes its own path for it, untouched;
//! - `0` ("Off") is the column's own colour (no blend);
//! - `2` to `7` ("5x5" to "15x15") average the larger square. Tall grass, ferns and vines, which take their own column in vanilla, take the same
//!   radius when `r != 1`, so they do not stand out against the grass they stand in.
//!
//! The mesher reads [`radius`] when it makes its renderer, the block-break chips when they are tinted. A change bumps [`generation`], which the
//! game sees and meshes every section again. The largest radius is 7: the mesher's view holds the 3 x 3 chunks round the section, so a read
//! at most 7 columns out of the section stays inside it.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// The largest radius (a 15 x 15 square).
pub const MAX_RADIUS: u8 = 7;
/// Vanilla's radius (the 3 x 3 square of `getColorTint`).
pub const VANILLA: u8 = 1;

static RADIUS: AtomicU8 = AtomicU8::new(VANILLA);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The radius now.
pub fn radius() -> u8 {
    RADIUS.load(Ordering::Relaxed)
}

/// Sets the radius (limited to [`MAX_RADIUS`]); a change counts for [`generation`].
pub fn set_radius(radius: u8) {
    let radius = radius.min(MAX_RADIUS);
    if RADIUS.swap(radius, Ordering::Relaxed) != radius {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many times the radius changed since the start (the game meshes the sections again when its copy is old).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// `0` to `7`; anything else is `None`.
pub fn parse_radius(text: &str) -> Option<u8> {
    text.trim().parse::<u8>().ok().filter(|r| *r <= MAX_RADIUS)
}

/// The channels of a 24-bit colour.
#[inline(always)]
fn split(c: i32) -> (i32, i32, i32) {
    ((c & 0xFF0000) >> 16, (c & 0xFF00) >> 8, c & 0xFF)
}

/// The colour of per-channel sums over `n` columns, each channel divided by `n` (integer division) as `getColorTint` divides by 9.
#[inline(always)]
pub fn join(r: i32, g: i32, b: i32, n: i32) -> i32 {
    ((r / n) & 0xFF) << 16 | ((g / n) & 0xFF) << 8 | ((b / n) & 0xFF)
}

/// The integer average of `colour_at(x', z')` over the (2r+1) x (2r+1) columns round `(x, z)`: the form of `getColorTint` for any radius, and
/// the reference the mesher's summed-area table must equal.
pub fn average(r: u8, x: i32, z: i32, mut colour_at: impl FnMut(i32, i32) -> i32) -> i32 {
    let r = i32::from(r);
    let (mut sr, mut sg, mut sb) = (0i32, 0i32, 0i32);
    for dz in -r..=r {
        for dx in -r..=r {
            let (cr, cg, cb) = split(colour_at(x + dx, z + dz));
            sr += cr;
            sg += cg;
            sb += cb;
        }
    }
    join(sr, sg, sb, (2 * r + 1) * (2 * r + 1))
}

/// The summed-area table of a window of colours, per channel: `cell(i, j)` for `i, j` in `0..n`, then
/// [`Sat::average`] answers the average over any square of the window in O(1).
#[derive(Default)]
pub struct Sat {
    n: usize,
    /// `[channel][(z + 1) * (n + 1) + x + 1]` = the sum of the channel over the cells `0..=x` x `0..=z`; row 0 and column 0 are 0.
    sums: [Vec<i32>; 3],
}

impl Sat {
    /// A table of an `n` x `n` window; `colour(x, z)` is the colour of the window's cell `(x, z)`.
    #[cfg(test)]
    pub fn build(n: usize, colour: impl FnMut(usize, usize) -> i32) -> Self {
        let mut sat = Self::default();
        sat.rebuild(n, colour);
        sat
    }

    /// [`Self::build`] into the storage this table already has (the mesher keeps its tables between compiles).
    pub fn rebuild(&mut self, n: usize, mut colour: impl FnMut(usize, usize) -> i32) {
        let s = n + 1;
        self.n = n;
        for sum in &mut self.sums {
            sum.clear();
            sum.resize(s * s, 0);
        }
        for z in 0..n {
            for x in 0..n {
                let (r, g, b) = split(colour(x, z));
                for (sum, v) in self.sums.iter_mut().zip([r, g, b]) {
                    sum[(z + 1) * s + x + 1] = v + sum[z * s + x + 1] + sum[(z + 1) * s + x] - sum[z * s + x];
                }
            }
        }
    }

    /// The average over the `side` x `side` cells whose lowest corner is `(x, z)`.
    pub fn average(&self, x: usize, z: usize, side: usize) -> i32 {
        let s = self.n + 1;
        let (x1, z1) = (x + side, z + side);
        let sum = |c: &Vec<i32>| c[z1 * s + x1] - c[z * s + x1] - c[z1 * s + x] + c[z * s + x];
        join(sum(&self.sums[0]), sum(&self.sums[1]), sum(&self.sums[2]), (side * side) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_radius_is_0_to_7() {
        for r in 0..=MAX_RADIUS {
            assert_eq!(parse_radius(&r.to_string()), Some(r));
        }
        assert_eq!(parse_radius(" 3 "), Some(3));
        for bad in ["8", "-1", "off", "", "1.5", "3x3"] {
            assert_eq!(parse_radius(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_change_of_the_radius_counts_and_a_repeat_does_not() {
        let old = radius();
        let g = generation();
        set_radius(old);
        assert_eq!(generation(), g);
        set_radius(if old == 3 { 4 } else { 3 });
        assert_eq!(generation(), g + 1);
        set_radius(200);
        assert_eq!(radius(), MAX_RADIUS);
        set_radius(old);
    }

    /// A pseudo-random colour of a column.
    fn colour(x: i32, z: i32) -> i32 {
        let h = (x.wrapping_mul(73856093) ^ z.wrapping_mul(19349663)) as u32;
        (h.wrapping_mul(2654435761) >> 8) as i32 & 0xFFFFFF
    }

    #[test]
    fn radius_1_is_the_vanilla_sum_over_nine() {
        for (x, z) in [(0, 0), (5, -9), (-100, 77)] {
            let (mut r, mut g, mut b) = (0, 0, 0);
            for var8 in -1..=1 {
                for var9 in -1..=1 {
                    let c = colour(x + var9, z + var8);
                    r += (c & 0xFF0000) >> 16;
                    g += (c & 0xFF00) >> 8;
                    b += c & 0xFF;
                }
            }
            assert_eq!(average(1, x, z, colour), ((r / 9) & 0xFF) << 16 | ((g / 9) & 0xFF) << 8 | ((b / 9) & 0xFF));
        }
    }

    #[test]
    fn radius_0_is_the_columns_own_colour() {
        assert_eq!(average(0, 3, 4, colour), colour(3, 4));
    }

    #[test]
    fn the_summed_area_average_equals_the_brute_force_one() {
        for r in 0..=MAX_RADIUS {
            let n = 16 + 2 * usize::from(r);
            let (ox, oz) = (-37 - i32::from(r), 1000 + i32::from(r));
            let sat = Sat::build(n, |x, z| colour(ox + x as i32, oz + z as i32));
            for dz in 0..16usize {
                for dx in 0..16usize {
                    let (x, z) = (ox + i32::from(r) + dx as i32, oz + i32::from(r) + dz as i32);
                    assert_eq!(sat.average(dx, dz, 2 * usize::from(r) + 1), average(r, x, z, colour), "r {r} column {dx} {dz}");
                }
            }
        }
    }
}

/// RIG ONLY (reverted before landing): a water tint per biome id.
pub fn rig_water(biome: i32) -> u32 {
    [0x4040FF, 0xFFFFFF, 0x40FFA0, 0xFF9090][(biome & 3) as usize]
}
