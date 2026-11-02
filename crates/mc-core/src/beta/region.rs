//! WG-BETA-2 (PRESETS-2.md 3.1 / 3.8, decision 4): the Beta 1.7.3 generator as the interior of a region of the 1.6.4 generator.
//!
//! * The Beta ground sits `shift` blocks away from where Beta put it (`shift` = -1: the Beta sea, water top y 63, meets ours at y 62):
//!   a region block `(x, z, y)` is the Beta block `(x, z, y - shift)`. Region row 0 is always bedrock; rows that map outside Beta's 128 are air
//!   above and bedrock below.
//! * **Core** (the region's `inside` field is 1 on every column of a chunk): the chunk is Beta's own (terrain, surface, caves) shifted, biomes are the
//!   `beta_*` band biomes (ids 40..=50) per block ([`BetaRegion::core_chunk`]).
//! * **Edge band** (some column has `0 < inside < 1`): the chunk is the 1.6.4 chunk whose density is blended per block with Beta's (shifted) by `inside`
//!   ([`BetaBlend::mix`]); the columns that are at least half Beta then take Beta's surface pass and Beta biome ([`BetaRegion::overlay_surface`]).
//! * The blend weights are a pure function of the column's world position, and Beta's chunk is a pure function of its chunk position, so any
//!   generation order gives the same chunk.

use super::climate::Climate;
use super::terrain::{self, BEDROCK};
use super::BetaGenerator;
use mc_jvm::JavaRandom;
use std::sync::Arc;

/// Beta's generator height: the rows a region block can come from.
pub const BETA_HEIGHT: usize = 128;

/// The Beta generator of the regions of a world.
#[derive(Clone)]
pub struct BetaRegion {
    pub gen: Arc<BetaGenerator>,
}

/// What an edge-band chunk needs from Beta: its interpolated density per block, its climate and the blend weights per column.
pub struct BetaBlend {
    pub shift: i32,
    /// Blend weight per column, index `x | z << 4`: 0 = 1.6.4 only, 1 = Beta only.
    pub w: [f32; 256],
    /// Beta's density per block in Beta coordinates, index `(x * 16 + z) * 128 + y`.
    density: Vec<f64>,
    climate: Climate,
}

impl BetaBlend {
    /// The density of the region block `(x, z, y)` given the 1.6.4 density `v` there.
    #[inline]
    pub fn mix(&self, x: usize, z: usize, y: i32, v: f64) -> f64 {
        let w = f64::from(self.w[x | z << 4]);
        if w <= 0.0 {
            return v;
        }
        let s = y - self.shift;
        // (below Beta's floor the ground is solid, above its ceiling it is air: its own density ramps to -10 there)
        let b = if s < 0 {
            10.0
        } else if s >= BETA_HEIGHT as i32 {
            -10.0
        } else {
            self.density[(x * 16 + z) * BETA_HEIGHT + s as usize]
        };
        if w >= 1.0 {
            return b;
        }
        let v = if v.is_finite() { v } else { -10.0 };
        v + (b - v) * w
    }

    /// The Beta biome index of the column `(x, z)`.
    pub fn biome(&self, x: usize, z: usize) -> u8 {
        self.climate.biomes[x * 16 + z] as u8
    }
}

/// The region column `dst` (any height) made from the Beta column `src` (128 high): `dst[y] = src[y - shift]`, bedrock below, air above, bedrock at 0.
pub fn shift_column(src: &[u8], dst: &mut [u8], shift: i32) {
    for (y, d) in dst.iter_mut().enumerate() {
        let s = y as i32 - shift;
        *d = if s < 0 {
            BEDROCK
        } else if (s as usize) < BETA_HEIGHT {
            src[s as usize]
        } else {
            0
        };
    }
    if let Some(d) = dst.first_mut() {
        *d = BEDROCK;
    }
}

impl BetaRegion {
    pub fn new(seed: i64) -> Self {
        Self { gen: Arc::new(BetaGenerator::new(seed)) }
    }

    /// A chunk whose every column is Beta's: `(blocks of `height` rows per column, biome ids 40..=50 at `x | z << 4`)`.
    pub fn core_chunk(&self, cx: i32, cz: i32, height: usize, shift: i32) -> (Vec<u8>, [u8; 256]) {
        let raw = self.gen.generate(cx, cz);
        let mut blocks = vec![0u8; 256 * height];
        for col in 0..256 {
            shift_column(&raw.blocks[col * BETA_HEIGHT..][..BETA_HEIGHT], &mut blocks[col * height..][..height], shift);
        }
        let mut ids = [0u8; 256];
        for x in 0..16 {
            for z in 0..16 {
                ids[x | z << 4] = 40 + raw.biomes[x * 16 + z] as u8;
            }
        }
        (blocks, ids)
    }

    /// The Beta side of an edge-band chunk.
    pub fn blend(&self, cx: i32, cz: i32, shift: i32, w: [f32; 256]) -> BetaBlend {
        let climate = self.gen.climate.get_biomes(cx * 16, cz * 16, 16, 16);
        let grid = self.gen.terrain.density(cx, cz, &climate);
        BetaBlend { shift, w, density: terrain::block_density(&grid), climate }
    }

    /// Beta's surface pass over the columns that are at least half Beta (`w >= 0.5`): `pre` is the chunk's blocks before any surface pass, `blocks`
    /// the chunk after the 1.6.4 surface pass (those columns are replaced). `biomes` (`x | z << 4`) gets the Beta biome id of those columns.
    pub fn overlay_surface(&self, cx: i32, cz: i32, bl: &BetaBlend, pre: &[u8], blocks: &mut [u8], biomes: &mut [i32]) {
        let height = blocks.len() / 256;
        // the pre-surface chunk in Beta's coordinates (region y = Beta y + shift)
        let mut beta = vec![0u8; 256 * BETA_HEIGHT];
        for col in 0..256 {
            for yb in 0..BETA_HEIGHT {
                let y = yb as i32 + bl.shift;
                beta[col * BETA_HEIGHT + yb] = if y < 0 {
                    BEDROCK
                } else if (y as usize) < height {
                    pre[col * height + y as usize]
                } else {
                    0
                };
            }
        }
        let r = JavaRandom::new(0);
        r.set_seed((cx as i64).wrapping_mul(341873128712).wrapping_add((cz as i64).wrapping_mul(132897987541)));
        self.gen.terrain.build_surfaces(&r, cx, cz, &mut beta, &bl.climate.biomes);
        for x in 0..16usize {
            for z in 0..16usize {
                if bl.w[x | z << 4] < 0.5 {
                    continue;
                }
                let col = x * 16 + z;
                let src = &beta[col * BETA_HEIGHT..][..BETA_HEIGHT];
                let dst = &mut blocks[col * height..][..height];
                // (the rows Beta cannot reach keep what the blend made)
                for (y, d) in dst.iter_mut().enumerate() {
                    let s = y as i32 - bl.shift;
                    if s < 0 {
                        *d = BEDROCK;
                    } else if (s as usize) < BETA_HEIGHT {
                        *d = src[s as usize];
                    }
                }
                dst[0] = BEDROCK;
                biomes[x | z << 4] = 40 + i32::from(bl.biome(x, z));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beta::BetaBiome;

    #[test]
    fn a_shifted_column_moves_the_ground_down_and_keeps_bedrock_at_the_floor() {
        let mut src = [0u8; 128];
        src[0] = BEDROCK;
        src[1] = BEDROCK;
        src[2] = 1;
        src[64] = 2;
        src[127] = 3;
        let mut dst = [9u8; 128];
        shift_column(&src, &mut dst, -1);
        assert_eq!(dst[0], BEDROCK);
        assert_eq!((dst[1], dst[63], dst[126], dst[127]), (1, 2, 3, 0));
        // a taller column: air above, and a positive shift fills the new bottom rows with bedrock
        let mut tall = [9u8; 256];
        shift_column(&src, &mut tall, 2);
        assert_eq!((tall[0], tall[1], tall[2], tall[3], tall[4], tall[66]), (BEDROCK, BEDROCK, BEDROCK, BEDROCK, 1, 2));
        assert!(tall[130..].iter().all(|&b| b == 0));
        // no shift: Beta's own column
        shift_column(&src, &mut dst, 0);
        assert_eq!(&dst[1..], &src[1..]);
    }

    #[test]
    fn the_density_mix_is_beta_at_weight_one_the_old_density_at_zero_and_between_in_between() {
        let mut density = vec![0.0f64; 32768];
        // column x 0 z 5 (density index x * 16 + z = 5), Beta row 41 = region row 40
        density[5 * 128 + 41] = 0.8;
        let mut w = [0.0f32; 256];
        // (the weights are indexed x | z << 4)
        w[5 << 4] = 1.0;
        let bl = BetaBlend { shift: -1, w, density, climate: Climate { biomes: vec![BetaBiome::Plains; 256], temperatures: vec![0.5; 256], downfalls: vec![0.5; 256] } };
        assert_eq!(bl.mix(0, 5, 40, -3.0), 0.8, "weight 1 = Beta, even over a non-finite 1.6.4 value");
        assert_eq!(bl.mix(0, 5, 40, f64::NEG_INFINITY), 0.8);
        assert_eq!(bl.mix(0, 5, 200, 5.0), -10.0, "above Beta's ceiling it is air");
        assert_eq!(bl.mix(0, 5, -2, 5.0), 10.0, "below its floor it is solid");
        assert_eq!(bl.mix(1, 5, 40, -3.0), -3.0, "weight 0 = the 1.6.4 density");
        let mut half = bl;
        half.w[5 << 4] = 0.5;
        assert!((half.mix(0, 5, 40, -3.0) - (-1.1)).abs() < 1e-12);
    }
}
