//! b1.7.3 `CaveWorldCarver` over `Generator.place` (BETA173.md section 7). Float / double mixing is kept as in the source.

use crate::math_helper::{cos, floor_d, sin};
use mc_jvm::JavaRandom;

const FLOWING_WATER: u8 = 8;
const WATER: u8 = 9;
const FLOWING_LAVA: u8 = 10;
const STONE: u8 = 1;
const DIRT: u8 = 3;
const GRASS: u8 = 2;
const RANGE: i32 = 8;

const PI_F: f32 = std::f32::consts::PI;

pub struct Caves {
    seed: i64,
    random: JavaRandom,
}

impl Caves {
    pub fn new(seed: i64) -> Self {
        Caves { seed, random: JavaRandom::new(0) }
    }

    /// `Generator.place(source, world, chunkX, chunkZ, blocks)`
    pub fn place(&self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let r = &self.random;
        r.set_seed(self.seed);
        let l1 = (r.next_long() / 2).wrapping_mul(2).wrapping_add(1);
        let l2 = (r.next_long() / 2).wrapping_mul(2).wrapping_add(1);
        for sx in chunk_x - RANGE..=chunk_x + RANGE {
            for sz in chunk_z - RANGE..=chunk_z + RANGE {
                r.set_seed((sx as i64).wrapping_mul(l1).wrapping_add((sz as i64).wrapping_mul(l2)) ^ self.seed);
                self.place_start(sx, sz, chunk_x, chunk_z, blocks);
            }
        }
    }

    fn place_start(&self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let r = &self.random;
        let a = r.next_int_bounded(40) + 1;
        let b = r.next_int_bounded(a) + 1;
        let mut n = r.next_int_bounded(b);
        if r.next_int_bounded(15) != 0 {
            n = 0;
        }
        for _ in 0..n {
            let x = (start_x * 16 + r.next_int_bounded(16)) as f64;
            let inner = r.next_int_bounded(120) + 8;
            let y = r.next_int_bounded(inner) as f64;
            let z = (start_z * 16 + r.next_int_bounded(16)) as f64;
            let mut tunnels = 1;
            if r.next_int_bounded(4) == 0 {
                let width = 1.0f32 + r.next_float() * 6.0f32;
                self.carve(chunk_x, chunk_z, blocks, x, y, z, width, 0.0, 0.0, -1, -1, 0.5);
                tunnels += r.next_int_bounded(4);
            }
            for _ in 0..tunnels {
                let yaw = r.next_float() * PI_F * 2.0f32;
                let pitch = (r.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
                let w1 = r.next_float() * 2.0f32;
                let w2 = r.next_float();
                let width = w1 + w2;
                self.carve(chunk_x, chunk_z, blocks, x, y, z, width, yaw, pitch, 0, 0, 1.0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn carve(&self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], mut x: f64, mut y: f64, mut z: f64, base_width: f32, mut yaw: f32, mut pitch: f32, mut tunnel: i32, mut count: i32, ratio: f64) {
        let cx_mid = (chunk_x * 16 + 8) as f64;
        let cz_mid = (chunk_z * 16 + 8) as f64;
        let mut yaw_delta = 0.0f32;
        let mut pitch_delta = 0.0f32;
        let rnd = JavaRandom::new(self.random.next_long());
        if count <= 0 {
            let m = RANGE * 16 - 16;
            count = m - rnd.next_int_bounded(m / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = count / 2;
            room = true;
        }
        let split_at = rnd.next_int_bounded(count / 2) + count / 4;
        let steep = rnd.next_int_bounded(6) == 0;
        while tunnel < count {
            let radius = 1.5 + (sin(tunnel as f32 * PI_F / count as f32) * base_width * 1.0f32) as f64;
            let radius_y = radius * ratio;
            let cp = cos(pitch);
            let sp = sin(pitch);
            x += (cos(yaw) * cp) as f64;
            y += sp as f64;
            z += (sin(yaw) * cp) as f64;
            if steep {
                pitch *= 0.92f32;
            } else {
                pitch *= 0.7f32;
            }
            pitch += pitch_delta * 0.1f32;
            yaw += yaw_delta * 0.1f32;
            pitch_delta *= 0.9f32;
            yaw_delta *= 0.75f32;
            let t1 = rnd.next_float() - rnd.next_float();
            pitch_delta += t1 * rnd.next_float() * 2.0f32;
            let t2 = rnd.next_float() - rnd.next_float();
            yaw_delta += t2 * rnd.next_float() * 4.0f32;
            if !room && tunnel == split_at && base_width > 1.0f32 {
                let w1 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve(chunk_x, chunk_z, blocks, x, y, z, w1, yaw - PI_F / 2.0f32, pitch / 3.0f32, tunnel, count, 1.0);
                let w2 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve(chunk_x, chunk_z, blocks, x, y, z, w2, yaw + PI_F / 2.0f32, pitch / 3.0f32, tunnel, count, 1.0);
                return;
            }
            if room || rnd.next_int_bounded(4) != 0 {
                let dx = x - cx_mid;
                let dz = z - cz_mid;
                let left = (count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - left * left > reach * reach {
                    return;
                }
                if !(x < cx_mid - 16.0 - radius * 2.0) && !(z < cz_mid - 16.0 - radius * 2.0) && !(x > cx_mid + 16.0 + radius * 2.0) && !(z > cz_mid + 16.0 + radius * 2.0) {
                    let mut x0 = floor_d(x - radius) - chunk_x * 16 - 1;
                    let mut x1 = floor_d(x + radius) - chunk_x * 16 + 1;
                    let mut y0 = floor_d(y - radius_y) - 1;
                    let mut y1 = floor_d(y + radius_y) + 1;
                    let mut z0 = floor_d(z - radius) - chunk_z * 16 - 1;
                    let mut z1 = floor_d(z + radius) - chunk_z * 16 + 1;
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
                    let mut water = false;
                    let mut ix = x0;
                    while !water && ix < x1 {
                        let mut iz = z0;
                        while !water && iz < z1 {
                            let mut iy = y1 + 1;
                            while !water && iy >= y0 - 1 {
                                let at = ((ix * 16 + iz) * 128 + iy) as isize;
                                if (0..128).contains(&iy) {
                                    let b = blocks[at as usize];
                                    if b == FLOWING_WATER || b == WATER {
                                        water = true;
                                    }
                                    if iy != y0 - 1 && ix != x0 && ix != x1 - 1 && iz != z0 && iz != z1 - 1 {
                                        iy = y0;
                                    }
                                }
                                iy -= 1;
                            }
                            iz += 1;
                        }
                        ix += 1;
                    }
                    if !water {
                        for ix in x0..x1 {
                            let ddx = (ix + chunk_x * 16) as f64 + 0.5 - x;
                            let ddx = ddx / radius;
                            for iz in z0..z1 {
                                let ddz = ((iz + chunk_z * 16) as f64 + 0.5 - z) / radius;
                                let mut at = (ix * 16 + iz) * 128 + y1;
                                let mut grass = false;
                                if ddx * ddx + ddz * ddz < 1.0 {
                                    let mut iy = y1 - 1;
                                    while iy >= y0 {
                                        let ddy = (iy as f64 + 0.5 - y) / radius_y;
                                        if ddy > -0.7 && ddx * ddx + ddy * ddy + ddz * ddz < 1.0 {
                                            let b = blocks[at as usize];
                                            if b == GRASS {
                                                grass = true;
                                            }
                                            if b == STONE || b == DIRT || b == GRASS {
                                                if iy < 10 {
                                                    blocks[at as usize] = FLOWING_LAVA;
                                                } else {
                                                    blocks[at as usize] = 0;
                                                    if grass && blocks[at as usize - 1] == DIRT {
                                                        blocks[at as usize - 1] = GRASS;
                                                    }
                                                }
                                            }
                                        }
                                        at -= 1;
                                        iy -= 1;
                                    }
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
