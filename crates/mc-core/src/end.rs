//! `net.minecraft.world.gen.chunk.TheEndChunkGenerator` (raw chunk generation), bug-for-bug.
//!
//! Block arrays are 32768 bytes indexed `x << 11 | z << 7 | y`. The terrain is end stone where the density is
//! positive; `buildSurfaces` looks for stone, which the End never has, so it changes nothing (kept literally).
//! Every biome is THE_END ("Sky", 9). Population is `populate::populate_end`.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

// The two-step clamps are kept as written (their order and NaN behaviour are vanilla's).
#![allow(clippy::manual_clamp)]

use crate::math_helper::sqrt_f;
use crate::noise::PerlinNoise;
use mc_jvm::JavaRandom;

const END_STONE: u8 = 121;
const STONE: u8 = 1;
/// `Biome.THE_END`.
pub const SKY: u8 = 9;

pub struct EndGenerator {
    /// The generator's `Random`: `getChunk` reseeds it (population uses `World.random`, not this).
    pub random: JavaRandom,
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    scale: PerlinNoise,
    depth: PerlinNoise,
}

impl EndGenerator {
    pub fn new(seed: i64) -> Self {
        let random = JavaRandom::new(seed);
        let min_limit = PerlinNoise::new(&random, 16);
        let max_limit = PerlinNoise::new(&random, 16);
        let main = PerlinNoise::new(&random, 8);
        let scale = PerlinNoise::new(&random, 10);
        let depth = PerlinNoise::new(&random, 16);
        Self { random, min_limit, max_limit, main, scale, depth }
    }

    /// `getChunk(chunkX, chunkZ)` up to the block array.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Vec<u8> {
        self.random.set_seed((chunk_x as i64).wrapping_mul(341873128712).wrapping_add((chunk_z as i64).wrapping_mul(132897987541)));
        let mut blocks = vec![0u8; 32768];
        self.build_terrain(chunk_x, chunk_z, &mut blocks);
        build_surfaces(&mut blocks);
        blocks
    }

    /// `generateHeightMap`: 3 x 33 x 3; the island shape `100 - sqrt(x^2 + z^2) * 8` (floats, clamped -100..80), the
    /// top faded to -3000 and the bottom to -30. Only the scale noise of the 2D noises is used (the depth is zeroed).
    #[allow(clippy::too_many_arguments)]
    fn height_map(&self, x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32) -> Vec<f64> {
        let mut h = 684.412f64;
        let v = 684.412f64;
        let scale = self.scale.get_region_2d(None, x, z, sx, sz, 1.121, 1.121, 0.5);
        let _depth = self.depth.get_region_2d(None, x, z, sx, sz, 200.0, 200.0, 0.5);
        h *= 2.0;
        let main = self.main.get_region(None, x, y, z, sx, sy, sz, h / 80.0, v / 160.0, h / 80.0);
        let min = self.min_limit.get_region(None, x, y, z, sx, sy, sz, h, v, h);
        let max = self.max_limit.get_region(None, x, y, z, sx, sy, sz, h, v, h);
        let mut out = vec![0f64; (sx * sy * sz) as usize];
        let (mut i3, mut i2) = (0usize, 0usize);
        for i in 0..sx {
            for j in 0..sz {
                let mut s = (scale[i2] + 256.0) / 512.0;
                if s > 1.0 {
                    s = 1.0;
                }
                let fx = (i + x) as f32 / 1.0f32;
                let fz = (j + z) as f32 / 1.0f32;
                let mut island = 100.0f32 - sqrt_f(fx * fx + fz * fz) * 8.0f32;
                if island > 80.0f32 {
                    island = 80.0f32;
                }
                if island < -100.0f32 {
                    island = -100.0f32;
                }
                if s < 0.0 {
                    s = 0.0;
                }
                let s = s + 0.5;
                i2 += 1;
                let half = sy as f64 / 2.0;
                for k in 0..sy {
                    let mut d = (k as f64 - half) * 8.0 / s;
                    if d < 0.0 {
                        d *= -1.0;
                    }
                    let _ = d; // computed and never used
                    let lo = min[i3] / 512.0;
                    let hi = max[i3] / 512.0;
                    let t = (main[i3] / 10.0 + 1.0) / 2.0;
                    let mut val = if t < 0.0 {
                        lo
                    } else if t > 1.0 {
                        hi
                    } else {
                        lo + (hi - lo) * t
                    };
                    val -= 8.0;
                    let mut dens = val + island as f64;
                    let top = 2;
                    if k > sy / 2 - top {
                        let mut f = ((k - (sy / 2 - top)) as f32 / 64.0f32) as f64;
                        f = f.clamp(0.0, 1.0);
                        dens = dens * (1.0 - f) + -3000.0 * f;
                    }
                    let bottom = 8;
                    if k < bottom {
                        let f = ((bottom - k) as f32 / (bottom as f32 - 1.0f32)) as f64;
                        dens = dens * (1.0 - f) + -30.0 * f;
                    }
                    out[i3] = dens;
                    i3 += 1;
                }
            }
        }
        out
    }

    /// `buildTerrain`: the 3x33x3 grid interpolated (8 x 4 x 8 cells) to end stone or air.
    pub fn build_terrain(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let cells = 2i32;
        let (sx, sy, sz) = (cells + 1, 33i32, cells + 1);
        let h = self.height_map(chunk_x.wrapping_mul(cells), 0, chunk_z.wrapping_mul(cells), sx, sy, sz);
        let at = |i: i32, j: i32, k: i32| h[((i * sz + j) * sy + k) as usize];
        for i in 0..cells {
            for j in 0..cells {
                for k in 0..32 {
                    let step_y = 0.25f64;
                    let mut d00 = at(i, j, k);
                    let mut d01 = at(i, j + 1, k);
                    let mut d10 = at(i + 1, j, k);
                    let mut d11 = at(i + 1, j + 1, k);
                    let s00 = (at(i, j, k + 1) - d00) * step_y;
                    let s01 = (at(i, j + 1, k + 1) - d01) * step_y;
                    let s10 = (at(i + 1, j, k + 1) - d10) * step_y;
                    let s11 = (at(i + 1, j + 1, k + 1) - d11) * step_y;
                    for y4 in 0..4 {
                        let step_x = 0.125f64;
                        let mut a = d00;
                        let mut b = d01;
                        let sa = (d10 - d00) * step_x;
                        let sb = (d11 - d01) * step_x;
                        for x8 in 0..8 {
                            let mut idx = (x8 + i * 8) << 11 | (j * 8) << 7 | (k * 4 + y4);
                            let step_z = 0.125f64;
                            let mut v = a;
                            let sv = (b - a) * step_z;
                            for _ in 0..8 {
                                blocks[idx as usize] = if v > 0.0 { END_STONE } else { 0 };
                                idx += 128;
                                v += sv;
                            }
                            a += sa;
                            b += sb;
                        }
                        d00 += s00;
                        d01 += s01;
                        d10 += s10;
                        d11 += s11;
                    }
                }
            }
        }
    }
}

/// `buildSurfaces`: replaces the top of stone columns - there is no stone in the End, so nothing happens.
fn build_surfaces(blocks: &mut [u8]) {
    for a in 0..16usize {
        for b in 0..16usize {
            let depth = 1;
            let mut run = -1;
            let top = END_STONE;
            let filler = END_STONE;
            for y in (0..=127usize).rev() {
                let idx = (b * 16 + a) * 128 + y;
                let cur = blocks[idx];
                if cur == 0 {
                    run = -1;
                } else if cur == STONE {
                    if run == -1 {
                        run = depth;
                        blocks[idx] = top;
                    } else if run > 0 {
                        run -= 1;
                        blocks[idx] = filler;
                    }
                }
            }
        }
    }
}
