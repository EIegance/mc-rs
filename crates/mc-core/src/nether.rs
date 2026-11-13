//! `net.minecraft.world.gen.chunk.NetherChunkGenerator` (raw chunk generation) and `NetherCaveCarver`, bug-for-bug.
//!
//! Block arrays are 32768 bytes indexed `x << 11 | z << 7 | y`, as in the overworld. The fortress records structure
//! starts during `getChunk` but adds no blocks, so the raw blocks are terrain, surfaces and caves. Population
//! (`populateChunk`) is a separate slice.
//!
//! `Math.cos` (the height map's y curve) is computed with fdlibm (`StrictMath`), as everywhere (D29).
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

// `!(x < a)` is kept as written: unlike `x >= a` it is true for NaN, as in the original.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math_helper::{cos, floor_d, sin};
use crate::noise::PerlinNoise;
use mc_jvm::JavaRandom;

const LAVA: u8 = 11;
const FLOWING_LAVA: u8 = 10;
const NETHERRACK: u8 = 87;
const GRAVEL: u8 = 13;
const SOUL_SAND: u8 = 88;
const BEDROCK: u8 = 7;
const DIRT: u8 = 3;
const GRASS: u8 = 2;
/// `Biome.HELL`.
pub const HELL: u8 = 8;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;
/// `(float) (Math.PI / 2)`.
const HALF_PI_F: f32 = (std::f64::consts::PI / 2.0) as f32;

pub struct NetherGenerator {
    seed: i64,
    /// The generator's one `Random`, shared with population: `getChunk` reseeds it.
    pub random: std::rc::Rc<JavaRandom>,
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    surface: PerlinNoise,
    depth_surface: PerlinNoise,
    scale: PerlinNoise,
    depth: PerlinNoise,
}

impl NetherGenerator {
    pub fn new(seed: i64) -> Self {
        let random = std::rc::Rc::new(JavaRandom::new(seed));
        let min_limit = PerlinNoise::new(&random, 16);
        let max_limit = PerlinNoise::new(&random, 16);
        let main = PerlinNoise::new(&random, 8);
        let surface = PerlinNoise::new(&random, 4);
        let depth_surface = PerlinNoise::new(&random, 4);
        let scale = PerlinNoise::new(&random, 10);
        let depth = PerlinNoise::new(&random, 16);
        Self { seed, random, min_limit, max_limit, main, surface, depth_surface, scale, depth }
    }

    /// `getChunk(chunkX, chunkZ)` up to the block array (every biome is `HELL`).
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Vec<u8> {
        let mut blocks = vec![0u8; 32768];
        self.random.set_seed((chunk_x as i64).wrapping_mul(341873128712).wrapping_add((chunk_z as i64).wrapping_mul(132897987541)));
        self.build_terrain(chunk_x, chunk_z, &mut blocks);
        self.build_surfaces(chunk_x, chunk_z, &mut blocks);
        let mut caves = NetherCarver { world_seed: self.seed, range: 8, random: JavaRandom::new(0) };
        caves.place(chunk_x, chunk_z, &mut blocks);
        blocks
    }

    /// `generateHeightMap(.., x, y, z, sizeX, sizeY, sizeZ)`.
    #[allow(clippy::too_many_arguments)]
    fn height_map(&self, x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32) -> Vec<f64> {
        let h = 684.412f64;
        let v = 2053.236f64;
        let scale = self.scale.get_region(None, x, y, z, sx, 1, sz, 1.0, 0.0, 1.0);
        let depth = self.depth.get_region(None, x, y, z, sx, 1, sz, 100.0, 0.0, 100.0);
        let main = self.main.get_region(None, x, y, z, sx, sy, sz, h / 80.0, v / 60.0, h / 80.0);
        let min = self.min_limit.get_region(None, x, y, z, sx, sy, sz, h, v, h);
        let max = self.max_limit.get_region(None, x, y, z, sx, sy, sz, h, v, h);
        let mut curve = vec![0f64; sy as usize];
        for (k, c) in curve.iter_mut().enumerate() {
            let k = k as i32;
            *c = mc_jvm::java_math::cos(k as f64 * std::f64::consts::PI * 6.0 / sy as f64) * 2.0;
            let mut d = k as f64;
            if k > sy / 2 {
                d = (sy - 1 - k) as f64;
            }
            if d < 4.0 {
                d = 4.0 - d;
                *c -= d * d * d * 10.0;
            }
        }
        let mut out = vec![0f64; (sx * sy * sz) as usize];
        let (mut i3, mut i2) = (0usize, 0usize);
        for _ in 0..sx {
            for _ in 0..sz {
                let mut s = (scale[i2] + 256.0) / 512.0;
                if s > 1.0 {
                    s = 1.0;
                }
                let floor_y = 0.0f64;
                let mut d = depth[i2] / 8000.0;
                if d < 0.0 {
                    d = -d;
                }
                let mut d3 = d * 3.0 - 3.0;
                if d3 < 0.0 {
                    let mut d2 = d3 / 2.0;
                    if d2 < -1.0 {
                        d2 = -1.0;
                    }
                    d = d2 / 1.4;
                    d /= 2.0;
                    s = 0.0;
                } else {
                    if d3 > 1.0 {
                        d3 = 1.0;
                    }
                    d = d3 / 6.0;
                }
                let _ = s + 0.5; // the scale is computed and never used
                let _ = d * sy as f64 / 16.0; // so is the depth
                i2 += 1;
                for k in 0..sy {
                    let c = curve[k as usize];
                    let lo = min[i3] / 512.0;
                    let hi = max[i3] / 512.0;
                    let t = (main[i3] / 10.0 + 1.0) / 2.0;
                    let val = if t < 0.0 {
                        lo
                    } else if t > 1.0 {
                        hi
                    } else {
                        lo + (hi - lo) * t
                    };
                    let mut dens = val - c;
                    if k > sy - 4 {
                        let f = ((k - (sy - 4)) as f32 / 3.0f32) as f64;
                        dens = dens * (1.0 - f) + -10.0 * f;
                    }
                    if (k as f64) < floor_y {
                        let mut f = (floor_y - k as f64) / 4.0;
                        f = f.clamp(0.0, 1.0);
                        dens = dens * (1.0 - f) + -10.0 * f;
                    }
                    out[i3] = dens;
                    i3 += 1;
                }
            }
        }
        out
    }

    /// `buildTerrain`: the 5x17x5 density grid interpolated to netherrack, lava below y 32, or air.
    pub fn build_terrain(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let (cells, lava_level) = (4i32, 32i32);
        let (sx, sy, sz) = (cells + 1, 17i32, cells + 1);
        let h = self.height_map(chunk_x.wrapping_mul(cells), 0, chunk_z.wrapping_mul(cells), sx, sy, sz);
        let at = |i: i32, j: i32, k: i32| h[((i * sz + j) * sy + k) as usize];
        for i in 0..cells {
            for j in 0..cells {
                for k in 0..16 {
                    let step_y = 0.125f64;
                    let mut d00 = at(i, j, k);
                    let mut d01 = at(i, j + 1, k);
                    let mut d10 = at(i + 1, j, k);
                    let mut d11 = at(i + 1, j + 1, k);
                    let s00 = (at(i, j, k + 1) - d00) * step_y;
                    let s01 = (at(i, j + 1, k + 1) - d01) * step_y;
                    let s10 = (at(i + 1, j, k + 1) - d10) * step_y;
                    let s11 = (at(i + 1, j + 1, k + 1) - d11) * step_y;
                    for y8 in 0..8 {
                        let step_x = 0.25f64;
                        let mut a = d00;
                        let mut b = d01;
                        let sa = (d10 - d00) * step_x;
                        let sb = (d11 - d01) * step_x;
                        for x4 in 0..4 {
                            let mut idx = (x4 + i * 4) << 11 | (j * 4) << 7 | (k * 8 + y8);
                            let step_z = 0.25f64;
                            let mut v = a;
                            let sv = (b - a) * step_z;
                            for _ in 0..4 {
                                let mut id = 0u8;
                                if k * 8 + y8 < lava_level {
                                    id = LAVA;
                                }
                                if v > 0.0 {
                                    id = NETHERRACK;
                                }
                                blocks[idx as usize] = id;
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

    /// `buildSurfaces`: soul sand / gravel bands around y 60..65, bedrock floor and roof (random depths).
    pub fn build_surfaces(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let level = 64i32;
        let s = 0.03125f64;
        let sand = self.surface.get_region(None, chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 0, 16, 16, 1, s, s, 1.0);
        let gravel = self.surface.get_region(None, chunk_x.wrapping_mul(16), 109, chunk_z.wrapping_mul(16), 16, 1, 16, s, 1.0, s);
        let depth = self.depth_surface.get_region(None, chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 0, 16, 16, 1, s * 2.0, s * 2.0, s * 2.0);
        let r = self.random.clone();
        for a in 0..16i32 {
            for b in 0..16i32 {
                let is_sand = sand[(a + b * 16) as usize] + r.next_double() * 0.2 > 0.0;
                let is_gravel = gravel[(a + b * 16) as usize] + r.next_double() * 0.2 > 0.0;
                let d = (depth[(a + b * 16) as usize] / 3.0 + 3.0 + r.next_double() * 0.25) as i32;
                let mut run = -1i32;
                let mut top = NETHERRACK;
                let mut filler = NETHERRACK;
                for y in (0..=127i32).rev() {
                    let idx = ((b * 16 + a) * 128 + y) as usize;
                    if y < 127 - r.next_int_bounded(5) && y > r.next_int_bounded(5) {
                        let cur = blocks[idx];
                        if cur == 0 {
                            run = -1;
                        } else if cur == NETHERRACK {
                            if run == -1 {
                                if d <= 0 {
                                    top = 0;
                                    filler = NETHERRACK;
                                } else if y >= level - 4 && y <= level + 1 {
                                    top = NETHERRACK;
                                    filler = NETHERRACK;
                                    if is_gravel {
                                        top = GRAVEL;
                                    }
                                    if is_gravel {
                                        filler = NETHERRACK;
                                    }
                                    if is_sand {
                                        top = SOUL_SAND;
                                    }
                                    if is_sand {
                                        filler = SOUL_SAND;
                                    }
                                }
                                if y < level && top == 0 {
                                    top = LAVA;
                                }
                                run = d;
                                blocks[idx] = if y >= level - 1 { top } else { filler };
                            } else if run > 0 {
                                run -= 1;
                                blocks[idx] = filler;
                            }
                        }
                    } else {
                        blocks[idx] = BEDROCK;
                    }
                }
            }
        }
    }
}

/// `NetherCaveCarver` with `Generator.place`'s seeding (range 8).
struct NetherCarver {
    world_seed: i64,
    range: i32,
    random: JavaRandom,
}

impl NetherCarver {
    /// `Generator.place(source, world, chunkX, chunkZ, blocks)`.
    fn place(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let r = self.range;
        self.random.set_seed(self.world_seed);
        let mx = self.random.next_long();
        let mz = self.random.next_long();
        for sx in chunk_x.wrapping_sub(r)..=chunk_x.wrapping_add(r) {
            for sz in chunk_z.wrapping_sub(r)..=chunk_z.wrapping_add(r) {
                let a = (sx as i64).wrapping_mul(mx);
                let b = (sz as i64).wrapping_mul(mz);
                self.random.set_seed(a ^ b ^ self.world_seed);
                self.start(sx, sz, chunk_x, chunk_z, blocks);
            }
        }
    }

    /// `NetherCaveCarver.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn start(&mut self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let a = self.random.next_int_bounded(10) + 1;
        let b = self.random.next_int_bounded(a) + 1;
        let mut count = self.random.next_int_bounded(b);
        if self.random.next_int_bounded(5) != 0 {
            count = 0;
        }
        for _ in 0..count {
            let x = start_x.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let y = self.random.next_int_bounded(128) as f64;
            let z = start_z.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let mut tunnels = 1;
            if self.random.next_int_bounded(4) == 0 {
                // carveRoom(random.nextLong(), ...): the seed is drawn before the room's width
                let seed = self.random.next_long();
                let width = 1.0f32 + self.random.next_float() * 6.0f32;
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, x, y, z, width, 0.0, 0.0, -1, -1, 0.5);
                tunnels += self.random.next_int_bounded(4);
            }
            for _ in 0..tunnels {
                let yaw = self.random.next_float() * PI_F * 2.0f32;
                let pitch = (self.random.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
                let width = self.random.next_float() * 2.0f32 + self.random.next_float();
                let seed = self.random.next_long();
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, x, y, z, width * 2.0f32, yaw, pitch, 0, 0, 0.5);
            }
        }
    }

    /// `NetherCaveCarver.carveTunnel`: as the overworld's, but netherrack (and dirt / grass) is carved, lava stops a
    /// tunnel, y stays below 120, and the carved column starts one block above the loop's y (vanilla's index).
    #[allow(clippy::too_many_arguments)]
    fn carve_tunnel(
        &mut self,
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        mut x: f64,
        mut y: f64,
        mut z: f64,
        base_width: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut tunnel: i32,
        mut tunnel_count: i32,
        ratio: f64,
    ) {
        let cx = (chunk_x.wrapping_mul(16) + 8) as f64;
        let cz = (chunk_z.wrapping_mul(16) + 8) as f64;
        let mut yaw_change = 0.0f32;
        let mut pitch_change = 0.0f32;
        let r = JavaRandom::new(seed);
        if tunnel_count <= 0 {
            let max = self.range * 16 - 16;
            tunnel_count = max - r.next_int_bounded(max / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = tunnel_count / 2;
            room = true;
        }
        let split = r.next_int_bounded(tunnel_count / 2) + tunnel_count / 4;
        let steep = r.next_int_bounded(6) == 0;
        while tunnel < tunnel_count {
            let w = 1.5 + (sin(tunnel as f32 * PI_F / tunnel_count as f32) * base_width * 1.0f32) as f64;
            let hgt = w * ratio;
            let pc = cos(pitch);
            let ps = sin(pitch);
            x += (cos(yaw) * pc) as f64;
            y += ps as f64;
            z += (sin(yaw) * pc) as f64;
            if steep {
                pitch *= 0.92f32;
            } else {
                pitch *= 0.7f32;
            }
            pitch += pitch_change * 0.1f32;
            yaw += yaw_change * 0.1f32;
            pitch_change *= 0.9f32;
            yaw_change *= 0.75f32;
            pitch_change += (r.next_float() - r.next_float()) * r.next_float() * 2.0f32;
            yaw_change += (r.next_float() - r.next_float()) * r.next_float() * 4.0f32;
            if !room && tunnel == split && base_width > 1.0f32 {
                let s1 = r.next_long();
                let w1 = r.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(s1, chunk_x, chunk_z, blocks, x, y, z, w1, yaw - HALF_PI_F, pitch / 3.0f32, tunnel, tunnel_count, 1.0);
                let s2 = r.next_long();
                let w2 = r.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(s2, chunk_x, chunk_z, blocks, x, y, z, w2, yaw + HALF_PI_F, pitch / 3.0f32, tunnel, tunnel_count, 1.0);
                return;
            }
            if room || r.next_int_bounded(4) != 0 {
                let dx = x - cx;
                let dz = z - cz;
                let left = (tunnel_count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - left * left > reach * reach {
                    return;
                }
                if !(x < cx - 16.0 - w * 2.0) && !(z < cz - 16.0 - w * 2.0) && !(x > cx + 16.0 + w * 2.0) && !(z > cz + 16.0 + w * 2.0) {
                    let mut x0 = floor_d(x - w) - chunk_x.wrapping_mul(16) - 1;
                    let mut x1 = floor_d(x + w) - chunk_x.wrapping_mul(16) + 1;
                    let mut y0 = floor_d(y - hgt) - 1;
                    let mut y1 = floor_d(y + hgt) + 1;
                    let mut z0 = floor_d(z - w) - chunk_z.wrapping_mul(16) - 1;
                    let mut z1 = floor_d(z + w) - chunk_z.wrapping_mul(16) + 1;
                    if x0 < 0 {
                        x0 = 0;
                    }
                    if x1 > 16 {
                        x1 = 16;
                    }
                    if y0 < 1 {
                        y0 = 1;
                    }
                    if y1 > 120 {
                        y1 = 120;
                    }
                    if z0 < 0 {
                        z0 = 0;
                    }
                    if z1 > 16 {
                        z1 = 16;
                    }
                    let mut lava = false;
                    let mut bx = x0;
                    while !lava && bx < x1 {
                        let mut bz = z0;
                        while !lava && bz < z1 {
                            let mut by = y1 + 1;
                            while !lava && by >= y0 - 1 {
                                let idx = (bx * 16 + bz) * 128 + by;
                                if (0..128).contains(&by) {
                                    let b = blocks[idx as usize];
                                    if b == FLOWING_LAVA || b == LAVA {
                                        lava = true;
                                    }
                                    if by != y0 - 1 && bx != x0 && bx != x1 - 1 && bz != z0 && bz != z1 - 1 {
                                        by = y0;
                                    }
                                }
                                by -= 1;
                            }
                            bz += 1;
                        }
                        bx += 1;
                    }
                    if !lava {
                        for bx in x0..x1 {
                            let fx = ((bx + chunk_x.wrapping_mul(16)) as f64 + 0.5 - x) / w;
                            for bz in z0..z1 {
                                let fz = ((bz + chunk_z.wrapping_mul(16)) as f64 + 0.5 - z) / w;
                                let mut idx = (bx * 16 + bz) * 128 + y1;
                                let mut by = y1 - 1;
                                while by >= y0 {
                                    let fy = (by as f64 + 0.5 - y) / hgt;
                                    if fy > -0.7 && fx * fx + fy * fy + fz * fz < 1.0 {
                                        let b = blocks[idx as usize];
                                        if b == NETHERRACK || b == DIRT || b == GRASS {
                                            blocks[idx as usize] = 0;
                                        }
                                    }
                                    idx -= 1;
                                    by -= 1;
                                }
                            }
                        }
                        if room {
                            break;
                        }
                    }
                }
            }
            tunnel += 1;
        }
    }
}
