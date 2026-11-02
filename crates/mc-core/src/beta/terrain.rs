//! `OverworldChunkGenerator.getChunk` of b1.7.3: the 5 x 17 x 5 density grid, the trilinear fill, the surface pass (BETA173.md section 5).

use super::climate::{BetaBiome, BiomeSource, Climate};
use super::noise::PerlinNoise;
use mc_jvm::JavaRandom;

pub const STONE: u8 = 1;
pub const GRASS: u8 = 2;
pub const DIRT: u8 = 3;
pub const BEDROCK: u8 = 7;
pub const WATER: u8 = 9;
pub const SAND: u8 = 12;
pub const GRAVEL: u8 = 13;
pub const ICE: u8 = 79;
pub const SANDSTONE: u8 = 24;

/// Block index in a 128-high chunk array.
#[inline]
pub fn idx(x: usize, z: usize, y: usize) -> usize {
    (x << 11) | (z << 7) | y
}

pub struct Terrain {
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    sand_gravel: PerlinNoise,
    stone_depth: PerlinNoise,
    scale: PerlinNoise,
    depth: PerlinNoise,
    pub forest: PerlinNoise,
}

impl Terrain {
    pub fn new(seed: i64) -> Self {
        let r = JavaRandom::new(seed);
        let min_limit = PerlinNoise::new(&r, 16);
        let max_limit = PerlinNoise::new(&r, 16);
        let main = PerlinNoise::new(&r, 8);
        let sand_gravel = PerlinNoise::new(&r, 4);
        let stone_depth = PerlinNoise::new(&r, 4);
        let scale = PerlinNoise::new(&r, 10);
        let depth = PerlinNoise::new(&r, 16);
        let forest = PerlinNoise::new(&r, 8);
        Terrain { min_limit, max_limit, main, sand_gravel, stone_depth, scale, depth, forest }
    }

    /// The raw blocks (terrain, surface; caves are added by the caller) of a chunk.
    pub fn build(&self, cx: i32, cz: i32, climate: &Climate) -> Vec<u8> {
        let r = JavaRandom::new(0);
        r.set_seed((cx as i64).wrapping_mul(341873128712).wrapping_add((cz as i64).wrapping_mul(132897987541)));
        let mut blocks = vec![0u8; 32768];
        let grid = self.density(cx, cz, climate);
        build_terrain(&grid, &mut blocks, &climate.temperatures);
        self.build_surfaces(&r, cx, cz, &mut blocks, &climate.biomes);
        blocks
    }

    /// `generateHeightMap(x = cx * 4, 0, z = cz * 4, 5, 17, 5)`
    pub fn density(&self, cx: i32, cz: i32, climate: &Climate) -> Vec<f64> {
        let (x, z) = (cx * 4, cz * 4);
        let (sx, sy, sz) = (5i32, 17i32, 5i32);
        let sc = 684.412;
        let scale_buf = self.scale.get_region_2d(x, z, sx, sz, 1.121, 1.121);
        let depth_buf = self.depth.get_region_2d(x, z, sx, sz, 200.0, 200.0);
        let main_buf = self.main.get_region(x as f64, 0.0, z as f64, sx, sy, sz, sc / 80.0, sc / 160.0, sc / 80.0);
        let min_buf = self.min_limit.get_region(x as f64, 0.0, z as f64, sx, sy, sz, sc, sc, sc);
        let max_buf = self.max_limit.get_region(x as f64, 0.0, z as f64, sx, sy, sz, sc, sc, sc);
        let mut grid = vec![0.0f64; (sx * sy * sz) as usize];
        let mut i = 0usize;
        let mut n = 0usize;
        let step = 16 / sx;
        for xi in 0..sx {
            let c3 = xi * step + step / 2;
            for zi in 0..sz {
                let c3z = zi * step + step / 2;
                let t = climate.temperatures[(c3 * 16 + c3z) as usize];
                let d = climate.downfalls[(c3 * 16 + c3z) as usize] * t;
                let mut w = 1.0 - d;
                w *= w;
                w *= w;
                w = 1.0 - w;
                let mut s = (scale_buf[n] + 256.0) / 512.0;
                s *= w;
                if s > 1.0 {
                    s = 1.0;
                }
                let mut dp = depth_buf[n] / 8000.0;
                if dp < 0.0 {
                    dp = -dp * 0.3;
                }
                dp = dp * 3.0 - 2.0;
                if dp < 0.0 {
                    dp /= 2.0;
                    if dp < -1.0 {
                        dp = -1.0;
                    }
                    dp /= 1.4;
                    dp /= 2.0;
                    s = 0.0;
                } else {
                    if dp > 1.0 {
                        dp = 1.0;
                    }
                    dp /= 8.0;
                }
                if s < 0.0 {
                    s = 0.0;
                }
                s += 0.5;
                dp = dp * sy as f64 / 16.0;
                let mid = sy as f64 / 2.0 + dp * 4.0;
                n += 1;
                for yi in 0..sy {
                    let mut off = (yi as f64 - mid) * 12.0 / s;
                    if off < 0.0 {
                        off *= 4.0;
                    }
                    let lo = min_buf[i] / 512.0;
                    let hi = max_buf[i] / 512.0;
                    let m = (main_buf[i] / 10.0 + 1.0) / 2.0;
                    let mut v = if m < 0.0 {
                        lo
                    } else if m > 1.0 {
                        hi
                    } else {
                        lo + (hi - lo) * m
                    };
                    v -= off;
                    if yi > sy - 4 {
                        let f = ((yi - (sy - 4)) as f32 / 3.0f32) as f64;
                        v = v * (1.0 - f) + -10.0 * f;
                    }
                    grid[i] = v;
                    i += 1;
                }
            }
        }
        grid
    }

    /// `buildSurfaces`: bedrock, grass / dirt / sand / gravel / sandstone by the biome.
    pub fn build_surfaces(&self, r: &JavaRandom, cx: i32, cz: i32, blocks: &mut [u8], biomes: &[BetaBiome]) {
        let sea = 64;
        let s = 0.03125;
        let sand = self.sand_gravel.get_region((cx * 16) as f64, (cz * 16) as f64, 0.0, 16, 16, 1, s, s, 1.0);
        let gravel = self.sand_gravel.get_region((cx * 16) as f64, 109.0134, (cz * 16) as f64, 16, 1, 16, s, 1.0, s);
        let stone = self.stone_depth.get_region((cx * 16) as f64, (cz * 16) as f64, 0.0, 16, 16, 1, s * 2.0, s * 2.0, s * 2.0);
        for z in 0..16usize {
            for x in 0..16usize {
                let biome = biomes[z + x * 16];
                let is_sand = sand[z + x * 16] + r.next_double() * 0.2 > 0.0;
                let is_gravel = gravel[z + x * 16] + r.next_double() * 0.2 > 3.0;
                let depth = (stone[z + x * 16] / 3.0 + 3.0 + r.next_double() * 0.25) as i32;
                let mut run = -1i32;
                let (mut top, mut fill) = biome.surface();
                for y in (0..=127i32).rev() {
                    let at = idx(x, z, y as usize);
                    if y <= r.next_int_bounded(5) {
                        blocks[at] = BEDROCK;
                    } else {
                        let b = blocks[at];
                        if b == 0 {
                            run = -1;
                        } else if b == STONE {
                            if run == -1 {
                                if depth <= 0 {
                                    top = 0;
                                    fill = STONE;
                                } else if y >= sea - 4 && y <= sea + 1 {
                                    (top, fill) = biome.surface();
                                    if is_gravel {
                                        top = 0;
                                    }
                                    if is_gravel {
                                        fill = GRAVEL;
                                    }
                                    if is_sand {
                                        top = SAND;
                                    }
                                    if is_sand {
                                        fill = SAND;
                                    }
                                }
                                if y < sea && top == 0 {
                                    top = WATER;
                                }
                                run = depth;
                                blocks[at] = if y >= sea - 1 { top } else { fill };
                            } else if run > 0 {
                                run -= 1;
                                blocks[at] = fill;
                                if run == 0 && fill == SAND {
                                    run = r.next_int_bounded(4);
                                    fill = SANDSTONE;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `buildTerrain`: the trilinear fill of the density grid (accumulated floating point, as the source).
fn build_terrain(grid: &[f64], blocks: &mut [u8], temps: &[f64]) {
    trilinear(grid, &mut |at, column, y, v| {
        let t = temps[column];
        let mut id = 0u8;
        if y < 64 {
            if t < 0.5 && y >= 63 {
                id = ICE;
            } else {
                id = WATER;
            }
        }
        if v > 0.0 {
            id = STONE;
        }
        blocks[at] = id;
    });
}

/// The interpolated density of every block of the chunk (the number `buildTerrain` tests against 0), index `idx(x, z, y)`. WG-BETA-2 blends it with
/// the 1.6.4 density across a region's edge band.
pub fn block_density(grid: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0f64; 32768];
    trilinear(grid, &mut |at, _, _, v| out[at] = v);
    out
}

/// The accumulation of `buildTerrain`: calls `visit(block index, column x * 16 + z, y, density)` for every block.
fn trilinear(grid: &[f64], visit: &mut dyn FnMut(usize, usize, usize, f64)) {
    let (cells, sy_n, sz_n) = (4usize, 17usize, 5usize);
    let g = |x: usize, z: usize, y: usize| grid[(x * sz_n + z) * sy_n + y];
    for cx in 0..cells {
        for cz in 0..cells {
            for cy in 0..16usize {
                let k = 0.125;
                let mut v000 = g(cx, cz, cy);
                let mut v001 = g(cx, cz + 1, cy);
                let mut v100 = g(cx + 1, cz, cy);
                let mut v101 = g(cx + 1, cz + 1, cy);
                let d000 = (g(cx, cz, cy + 1) - v000) * k;
                let d001 = (g(cx, cz + 1, cy + 1) - v001) * k;
                let d100 = (g(cx + 1, cz, cy + 1) - v100) * k;
                let d101 = (g(cx + 1, cz + 1, cy + 1) - v101) * k;
                for ys in 0..8usize {
                    let k2 = 0.25;
                    let mut a = v000;
                    let mut b = v001;
                    let da = (v100 - v000) * k2;
                    let db = (v101 - v001) * k2;
                    for xs in 0..4usize {
                        let mut at = ((xs + cx * 4) << 11) | ((cz * 4) << 7) | (cy * 8 + ys);
                        let k3 = 0.25;
                        let mut v = a;
                        let dv = (b - a) * k3;
                        for zs in 0..4usize {
                            visit(at, (cx * 4 + xs) * 16 + cz * 4 + zs, cy * 8 + ys, v);
                            at += 128;
                            v += dv;
                        }
                        a += da;
                        b += db;
                    }
                    v000 += d000;
                    v001 += d001;
                    v100 += d100;
                    v101 += d101;
                }
            }
        }
    }
}

/// The two public entry points the generator needs from the climate.
pub fn climate_of(bs: &BiomeSource, cx: i32, cz: i32) -> Climate {
    bs.get_biomes(cx * 16, cz * 16, 16, 16)
}
