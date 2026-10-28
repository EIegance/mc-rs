//! The extra carvers of the cave builder (WG-F6, `CarverConfig::extra`): large caverns, noise caves and vertical shafts, run after the
//! vanilla caves and ravines on the same block array. They exist only when the config lists them; an empty list never gets here.
//!
//! **Pure and chunk-order independent**, like the vanilla carvers: a start (caverns, shafts) draws its features from a `Random` seeded by
//! (world seed, carver index, start chunk) alone and is clipped to the chunk being made, so two chunks agree on a feature that crosses their
//! border; the noise caves are a function of the block position alone. None of them reads the neighbouring chunks.
//!
//! A carved cell is stone, dirt or grass (the vanilla rule: ores, bedrock, water, gravel, sand stay). It becomes air, or - below the carver's
//! fill level - water or lava. A cell with water right above it is left alone unless it is filled with water itself (no leaks into oceans and lakes).
//!
//! The blocks are laid out `(x * 16 + z) * column_height + row`; `row` is the world's y for the surface carvers and `y + 128` for the deep ones.

use super::SurfaceAt;
use crate::biome::block;
use crate::gen_config::{CarverConfig, ExtraCarver, ExtraKind, Fill};
use crate::math_helper::floor_d;
use mc_jvm::JavaRandom;

const SALT_CAVERN: u64 = 0x243f_6a88_85a3_08d3;
const SALT_SHAFT: u64 = 0x1319_8a2e_0370_7344;
const SALT_NOISE: u64 = 0xa409_3822_299f_31d0;
const SALT_SHAPE: u64 = 0x082e_fa98_ec4e_6c89;

/// splitmix64.
#[inline]
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A hash of the seed, a salt and three integers.
#[inline]
fn hash(seed: u64, salt: u64, a: i32, b: i32, c: i32) -> u64 {
    mix64(mix64(mix64(mix64(seed ^ salt).wrapping_add(a as u32 as u64)).wrapping_add((b as u32 as u64) << 1 | 1)).wrapping_add((c as u32 as u64) << 2 | 3))
}

/// 0..1 from a hash.
#[inline]
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

#[inline]
fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth 3D value noise in 0..1, features about `scale` blocks wide.
fn value3(seed: u64, x: f64, y: f64, z: f64, scale: f64) -> f64 {
    let (fx, fy, fz) = (x / scale, y / scale, z / scale);
    let (ix, iy, iz) = (floor_d(fx), floor_d(fy), floor_d(fz));
    let (sx, sy, sz) = (smooth(fx - ix as f64), smooth(fy - iy as f64), smooth(fz - iz as f64));
    let c = |dx: i32, dy: i32, dz: i32| unit(hash(seed, SALT_SHAPE, ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz)));
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x00 = l(c(0, 0, 0), c(1, 0, 0), sx);
    let x10 = l(c(0, 1, 0), c(1, 1, 0), sx);
    let x01 = l(c(0, 0, 1), c(1, 0, 1), sx);
    let x11 = l(c(0, 1, 1), c(1, 1, 1), sx);
    l(l(x00, x10, sy), l(x01, x11, sy), sz)
}

/// What an extra carver does to a cell, and the chunk it works in.
struct Sink<'a> {
    blocks: &'a mut [u8],
    col_h: i32,
    base_x: i32,
    base_z: i32,
    /// The biome ids of the chunk's columns (index `x | z << 4`); `None` for the deep band (no column biomes).
    biomes: Option<&'a [i32]>,
    surface_at: SurfaceAt<'a>,
}

/// One carver's cell rule.
struct Rule<'a> {
    new: u8,
    fill: u8,
    fill_level: i32,
    biomes: &'a [i32],
}

impl<'a> Rule<'a> {
    fn of(e: &'a ExtraCarver) -> Self {
        let fill = match e.fill {
            Fill::Air => block::AIR,
            Fill::Water => block::WATER,
            Fill::Lava => block::FLOWING_LAVA,
        };
        Rule { new: block::AIR, fill, fill_level: if e.fill == Fill::Air { i32::MIN } else { e.fill_level }, biomes: &e.biomes }
    }
}

impl Sink<'_> {
    /// Carves the cell (x, z in the chunk, row of the column) by the rule, if it is carvable.
    #[inline]
    fn carve(&mut self, rule: &Rule, x: i32, z: i32, row: i32) {
        if row < 1 || row >= self.col_h - 1 {
            return;
        }
        if !rule.biomes.is_empty() {
            if let Some(b) = self.biomes {
                if !rule.biomes.contains(&b[(x | z << 4) as usize]) {
                    return;
                }
            }
        }
        let idx = ((x * 16 + z) * self.col_h + row) as usize;
        let b = self.blocks[idx];
        if b != block::STONE && b != block::DIRT && b != block::GRASS {
            return;
        }
        let new = if row < rule.fill_level { rule.fill } else { rule.new };
        let above = self.blocks[idx + 1];
        if (above == block::WATER || above == block::FLOWING_WATER) && new != block::WATER {
            return;
        }
        self.blocks[idx] = new;
        if new == block::AIR {
            if above == block::SNOW_LAYER {
                self.blocks[idx + 1] = block::AIR;
            }
            // (as the vanilla carvers: the dirt under a removed grass block becomes the biome's surface block)
            if b == block::GRASS && self.blocks[idx - 1] == block::DIRT {
                self.blocks[idx - 1] = (self.surface_at)(x.wrapping_add(self.base_x), z.wrapping_add(self.base_z));
            }
        }
    }
}

/// The extra carvers of `k` for the chunk, after the vanilla carvers.
pub(super) fn carve_extras(seed: i64, k: &CarverConfig, chunk: (i32, i32), blocks: &mut [u8], biomes: Option<&[i32]>, surface_at: SurfaceAt) {
    carve_extras_owned(seed, k, chunk, blocks, biomes, surface_at, &|_, _| k, 0);
}

/// [`carve_extras`] where the starts may belong to other configs (chunk blending, WG-C3): `owner(sx, sz)` is the config whose carvers the start
/// (sx, sz) runs, `foreign_reach` the widest reach (chunks) of the configs it may answer. The noise caves, which have no starts, are `k`'s.
#[allow(clippy::too_many_arguments)]
pub(super) fn carve_extras_owned<'k>(
    seed: i64,
    k: &'k CarverConfig,
    chunk: (i32, i32),
    blocks: &mut [u8],
    biomes: Option<&[i32]>,
    surface_at: SurfaceAt,
    owner: &dyn Fn(i32, i32) -> &'k CarverConfig,
    foreign_reach: i32,
) {
    let col_h = (blocks.len() / 256) as i32;
    let mut sink = Sink { blocks, col_h, base_x: chunk.0.wrapping_mul(16), base_z: chunk.1.wrapping_mul(16), biomes, surface_at };
    let seed = seed as u64;
    for (idx, e) in k.extra.iter().enumerate() {
        if e.enabled && e.kind == ExtraKind::NoiseCaves {
            noise_caves(seed, idx, e, &mut sink);
        }
    }
    let widest = k.extra.iter().filter(|e| e.enabled).map(|e| e.reach_chunks()).max().unwrap_or(0).max(foreign_reach);
    if widest == 0 {
        return;
    }
    for sx in chunk.0.wrapping_sub(widest)..=chunk.0.wrapping_add(widest) {
        for sz in chunk.1.wrapping_sub(widest)..=chunk.1.wrapping_add(widest) {
            let cfg = owner(sx, sz);
            let (dx, dz) = (sx.wrapping_sub(chunk.0).abs(), sz.wrapping_sub(chunk.1).abs());
            for (idx, e) in cfg.extra.iter().enumerate() {
                if !e.enabled || dx.max(dz) > e.reach_chunks() {
                    continue;
                }
                match e.kind {
                    ExtraKind::Caverns => caverns(seed, idx, e, (sx, sz), &mut sink),
                    ExtraKind::Shafts => shafts(seed, idx, e, (sx, sz), &mut sink),
                    ExtraKind::NoiseCaves => {}
                }
            }
        }
    }
}

/// Large caverns started in chunk `start`, clipped to the sink's chunk.
fn caverns(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_CAVERN, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e);
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16));
        let y = e.min_y + r.next_int_bounded((e.max_y - e.min_y + 1).max(1));
        let rx = e.size * (0.75 + 0.5 * r.next_double());
        let rz = e.size * (0.75 + 0.5 * r.next_double());
        let ry = (rx + rz) * 0.5 * (0.3 + 0.25 * r.next_double());
        let shape = hash(r.next_long() as u64, SALT_SHAPE, idx as i32, 0, 0);
        carve_blob(&rule, sink, shape, (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5), (rx, ry, rz));
    }
}

/// One cavern: an ellipsoid with a flatter floor whose wall is pushed in and out by noise.
fn carve_blob(rule: &Rule, sink: &mut Sink, shape: u64, (cx, cy, cz): (f64, f64, f64), (rx, ry, rz): (f64, f64, f64)) {
    // (a cell is inside where d2 < 0.7 ..= 1.3, so no cell lies further than sqrt(1.3) radii from the centre)
    const EDGE: f64 = 1.15;
    let x0 = (floor_d(cx - rx * EDGE).wrapping_sub(sink.base_x)).max(0);
    let x1 = (floor_d(cx + rx * EDGE).wrapping_sub(sink.base_x)).min(15);
    let z0 = (floor_d(cz - rz * EDGE).wrapping_sub(sink.base_z)).max(0);
    let z1 = (floor_d(cz + rz * EDGE).wrapping_sub(sink.base_z)).min(15);
    let y0 = floor_d(cy - ry * EDGE).max(1);
    let y1 = floor_d(cy + ry * EDGE).min(sink.col_h - 2);
    if x0 > x1 || z0 > z1 || y0 > y1 {
        return;
    }
    // the wall noise: smooth value noise on a lattice of 6 blocks, its nodes hashed once for the box, interpolated per cell
    const SCALE: f64 = 6.0;
    let axis = |from: i32, to: i32, world: &dyn Fn(i32) -> i32| -> (i32, Vec<(usize, f64)>) {
        let first = floor_d(world(from) as f64 / SCALE);
        let v = (from..=to)
            .map(|c| {
                let f = world(c) as f64 / SCALE;
                let i = floor_d(f);
                ((i - first) as usize, smooth(f - i as f64))
            })
            .collect();
        (first, v)
    };
    let (bx, bz) = (sink.base_x, sink.base_z);
    let (fx, ax) = axis(x0, x1, &|x| x.wrapping_add(bx));
    let (fz, az) = axis(z0, z1, &|z| z.wrapping_add(bz));
    let (fy, ay) = axis(y0, y1, &|y| y);
    let (nx, nz, ny) = (ax.last().map_or(0, |p| p.0) + 2, az.last().map_or(0, |p| p.0) + 2, ay.last().map_or(0, |p| p.0) + 2);
    let mut nodes = vec![0f64; nx * ny * nz];
    for i in 0..nx {
        for j in 0..ny {
            for k in 0..nz {
                nodes[(i * nz + k) * ny + j] = unit(hash(shape, SALT_SHAPE, fx + i as i32, fy + j as i32, fz + k as i32));
            }
        }
    }
    let node = |i: usize, j: usize, k: usize| nodes[(i * nz + k) * ny + j];
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    for x in x0..=x1 {
        let dx = ((x.wrapping_add(bx)) as f64 + 0.5 - cx) / rx;
        if dx * dx >= 1.3 {
            continue;
        }
        let (ix, sx) = ax[(x - x0) as usize];
        for z in z0..=z1 {
            let dz = ((z.wrapping_add(bz)) as f64 + 0.5 - cz) / rz;
            let dxz = dx * dx + dz * dz;
            if dxz >= 1.3 {
                continue;
            }
            let (iz, sz) = az[(z - z0) as usize];
            for row in y0..=y1 {
                let mut dy = (row as f64 + 0.5 - cy) / ry;
                if dy < 0.0 {
                    dy *= 1.5;
                }
                let d2 = dxz + dy * dy;
                if d2 >= 1.3 {
                    continue;
                }
                // (the wall: noise moves the threshold between 0.7 and 1.3 of the ellipsoid)
                let (iy, sy) = ay[(row - y0) as usize];
                let c00 = l(node(ix, iy, iz), node(ix + 1, iy, iz), sx);
                let c10 = l(node(ix, iy + 1, iz), node(ix + 1, iy + 1, iz), sx);
                let c01 = l(node(ix, iy, iz + 1), node(ix + 1, iy, iz + 1), sx);
                let c11 = l(node(ix, iy + 1, iz + 1), node(ix + 1, iy + 1, iz + 1), sx);
                let n = l(l(c00, c10, sy), l(c01, c11, sy), sz);
                if d2 < 1.0 + 0.6 * (n - 0.5) {
                    sink.carve(rule, x, z, row);
                }
            }
        }
    }
}

/// Vertical shafts started in chunk `start`, clipped to the sink's chunk.
fn shafts(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_SHAFT, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e);
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let span = e.max_y - e.min_y + 1;
        let y_lo = e.min_y + r.next_int_bounded((span / 3).max(1));
        let y_hi = (y_lo + 24 + r.next_int_bounded(48)).min(e.max_y);
        let radius = e.size * (0.8 + 0.4 * r.next_double());
        let (tx, tz) = ((r.next_double() - 0.5) * 0.24, (r.next_double() - 0.5) * 0.24);
        let shape = hash(r.next_long() as u64, SALT_SHAPE, idx as i32, 1, 0);
        for row in y_lo.max(1)..=y_hi.min(sink.col_h - 2) {
            let t = (row - y_lo) as f64;
            // a wobble of up to one block, a width that breathes by a third, rounded ends
            let wob = |salt: i32| (value3(shape, salt as f64 * 31.0, row as f64, 0.0, 9.0) - 0.5) * 2.0;
            let (px, pz) = (x + tx * t + wob(1), z + tz * t + wob(2));
            let end = ((row - y_lo + 1).min(y_hi - row + 1) as f64 / radius.max(2.0)).min(1.0);
            let rad = radius * (1.0 + 0.66 * (value3(shape, 77.0, row as f64, 5.0, 7.0) - 0.5)) * end.sqrt();
            let x0 = (floor_d(px - rad).wrapping_sub(sink.base_x)).max(0);
            let x1 = (floor_d(px + rad).wrapping_sub(sink.base_x)).min(15);
            let z0 = (floor_d(pz - rad).wrapping_sub(sink.base_z)).max(0);
            let z1 = (floor_d(pz + rad).wrapping_sub(sink.base_z)).min(15);
            for bx in x0..=x1 {
                let dx = (bx.wrapping_add(sink.base_x)) as f64 + 0.5 - px;
                for bz in z0..=z1 {
                    let dz = (bz.wrapping_add(sink.base_z)) as f64 + 0.5 - pz;
                    if dx * dx + dz * dz < rad * rad {
                        sink.carve(&rule, bx, bz, row);
                    }
                }
            }
        }
    }
}

/// Noise caves: cells where two smooth 3D noise fields are both within `t` of zero (the crossing of two noise "sheets" is a winding tunnel).
/// The fields are sampled every second block (from a cache of lattice values) and interpolated; a 2x2x2 cell whose corners cannot reach the
/// threshold is skipped whole.
fn noise_caves(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let lo = e.min_y.max(1);
    let hi = e.max_y.min(sink.col_h - 2);
    if lo > hi {
        return;
    }
    let rule = Rule::of(e);
    let sp = (48.0 / e.frequency).clamp(12.0, 200.0);
    let spy = sp * 0.7;
    let t = (1.2 * e.size / sp).min(0.45);
    let y0 = lo & !1;
    let ny = ((hi - y0) / 2 + 2) as usize;
    let fa = Field::sample(hash(seed, SALT_NOISE, idx as i32, 0, 0), sink.base_x, sink.base_z, y0, ny, sp, spy);
    let fb = Field::sample(hash(seed, SALT_NOISE, idx as i32, 1, 0), sink.base_x, sink.base_z, y0, ny, sp, spy);
    let at = |gx: usize, gz: usize, gy: usize| (gx * 9 + gz) * ny + gy;
    const U: [f32; 2] = [0.25, 0.75];
    let t = t as f32;
    for gx in 0..8 {
        for gz in 0..8 {
            for gy in 0..ny - 1 {
                // the eight corners of the 2x2x2 cell
                let corner = |f: &Field, i: usize| f.v[at(gx + (i & 1), gz + ((i >> 1) & 1), gy + (i >> 2))];
                let (mut amin, mut amax, mut bmin, mut bmax) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                let (mut ac, mut bc) = ([0f32; 8], [0f32; 8]);
                for i in 0..8 {
                    ac[i] = corner(&fa, i);
                    bc[i] = corner(&fb, i);
                    amin = amin.min(ac[i]);
                    amax = amax.max(ac[i]);
                    bmin = bmin.min(bc[i]);
                    bmax = bmax.max(bc[i]);
                }
                if amin >= t || amax <= -t || bmin >= t || bmax <= -t {
                    continue;
                }
                for (k, &w) in U.iter().enumerate() {
                    for (m, &u) in U.iter().enumerate() {
                        for (j, &v) in U.iter().enumerate() {
                            // (x offset k, z offset m, y offset j)
                            let tri = |c: &[f32; 8]| {
                                let l = |a: f32, b: f32, s: f32| a + (b - a) * s;
                                let x00 = l(c[0], c[1], w);
                                let x10 = l(c[2], c[3], w);
                                let x01 = l(c[4], c[5], w);
                                let x11 = l(c[6], c[7], w);
                                // (corner bit 0 = x, bit 1 = z, bit 2 = y)
                                l(l(x00, x10, u), l(x01, x11, u), v)
                            };
                            if tri(&ac).abs() < t && tri(&bc).abs() < t {
                                let row = y0 + 2 * gy as i32 + j as i32;
                                if row >= lo && row <= hi {
                                    sink.carve(&rule, 2 * gx as i32 + k as i32, 2 * gz as i32 + m as i32, row);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A noise field sampled on a 9 x 9 x `ny` grid of points two blocks apart (index `(gx * 9 + gz) * ny + gy`), values in -1..1.
struct Field {
    v: Vec<f32>,
}

impl Field {
    fn sample(seed: u64, base_x: i32, base_z: i32, y0: i32, ny: usize, sp: f64, spy: f64) -> Field {
        // the lattice nodes the grid points lie between
        let axis = |origin: i32, n: usize, step: f64, spacing: f64| -> (i32, Vec<(usize, f32)>) {
            let first = floor_d(origin as f64 / spacing);
            let pts: Vec<(usize, f32)> = (0..n)
                .map(|g| {
                    let f = (origin as f64 + g as f64 * step) / spacing;
                    let i = floor_d(f);
                    ((i - first) as usize, smooth(f - i as f64) as f32)
                })
                .collect();
            (first, pts)
        };
        let (fx, ax) = axis(base_x, 9, 2.0, sp);
        let (fz, az) = axis(base_z, 9, 2.0, sp);
        let (fy, ay) = axis(y0, ny, 2.0, spy);
        let nx = ax.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let nz = az.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let nyl = ay.iter().map(|p| p.0).max().unwrap_or(0) + 2;
        let mut nodes = vec![0f32; nx * nz * nyl];
        for i in 0..nx {
            for k in 0..nz {
                for j in 0..nyl {
                    nodes[(i * nz + k) * nyl + j] = (unit(hash(seed, SALT_NOISE, fx + i as i32, fy + j as i32, fz + k as i32)) * 2.0 - 1.0) as f32;
                }
            }
        }
        let node = |i: usize, k: usize, j: usize| nodes[(i * nz + k) * nyl + j];
        let mut v = vec![0f32; 9 * 9 * ny];
        let l = |a: f32, b: f32, s: f32| a + (b - a) * s;
        for (gx, &(ix, sx)) in ax.iter().enumerate() {
            for (gz, &(iz, sz)) in az.iter().enumerate() {
                for (gy, &(iy, sy)) in ay.iter().enumerate() {
                    let x00 = l(node(ix, iz, iy), node(ix + 1, iz, iy), sx);
                    let x10 = l(node(ix, iz, iy + 1), node(ix + 1, iz, iy + 1), sx);
                    let x01 = l(node(ix, iz + 1, iy), node(ix + 1, iz + 1, iy), sx);
                    let x11 = l(node(ix, iz + 1, iy + 1), node(ix + 1, iz + 1, iy + 1), sx);
                    v[(gx * 9 + gz) * ny + gy] = l(l(x00, x10, sy), l(x01, x11, sy), sz);
                }
            }
        }
        Field { v }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stone_chunk(h: usize) -> Vec<u8> {
        vec![block::STONE; 256 * h]
    }

    fn run(k: &CarverConfig, chunk: (i32, i32), h: usize) -> Vec<u8> {
        let mut b = stone_chunk(h);
        carve_extras(12345, k, chunk, &mut b, None, &|_, _| block::GRASS);
        b
    }

    fn cfg(e: ExtraCarver) -> CarverConfig {
        CarverConfig { extra: vec![e], ..CarverConfig::default() }
    }

    #[test]
    fn a_noise_cave_carves_a_few_percent_and_is_deterministic() {
        let k = cfg(ExtraCarver::new(ExtraKind::NoiseCaves, false));
        let mut air = 0usize;
        for cx in -2..2 {
            for cz in -2..2 {
                let a = run(&k, (cx, cz), 128);
                assert_eq!(a, run(&k, (cx, cz), 128));
                air += a.iter().filter(|&&b| b == block::AIR).count();
            }
        }
        let share = air as f64 / (16.0 * 256.0 * 128.0);
        assert!((0.003..0.08).contains(&share), "noise caves carve {share}");
    }
}
