//! The noise-field carvers (WG-CAVES2): cheese caverns, noodle tunnels, layered sheets, recipes and fluid zones. All of them are a stack of
//! [`NoiseLayer`]s (`ExtraCarver::compiled_layers`) combined into one field; a cell is hollow where the field is above zero. A function of the
//! block position alone: no starts, nothing depends on the neighbouring chunks.
//!
//! The field is evaluated at the points of a grid four blocks apart (the chunk's 5 x 5 columns of points and the rows of the carver's range) and
//! interpolated trilinearly in between; a 4 x 4 x 4 cell whose eight corners are all at or below zero is skipped whole (the interpolation cannot
//! reach above its corners).

use super::noise;
use super::{hash, Rule, Sink};
use crate::gen_config::{Combine, ExtraCarver, NoiseLayer};

const SALT_FIELD: u64 = 0x4cf5_ad43_2745_937f;
/// The interpolation weights of the four blocks of a cell (block centres).
const W: [f32; 4] = [0.125, 0.375, 0.625, 0.875];

/// A layer with the seeds of its octaves and its warp.
struct Prep<'a> {
    l: &'a NoiseLayer,
    oct: [u64; 4],
    warp: [u64; 3],
}

fn prepare<'a>(seed: u64, idx: usize, layers: &'a [NoiseLayer]) -> Vec<Prep<'a>> {
    layers
        .iter()
        .enumerate()
        .map(|(li, l)| {
            let mut oct = [0u64; 4];
            for (o, s) in oct.iter_mut().enumerate() {
                *s = hash(seed, SALT_FIELD, idx as i32, li as i32, o as i32);
            }
            let mut warp = [0u64; 3];
            for (a, s) in warp.iter_mut().enumerate() {
                *s = hash(seed, SALT_FIELD, idx as i32, li as i32, 10 + a as i32);
            }
            Prep { l, oct, warp }
        })
        .collect()
}

/// One layer's field at a position (`row` is the row of the carver's block array): `(noise * fade - threshold) * gain`.
fn layer_value(p: &Prep, x: f64, row: f64, z: f64) -> f32 {
    let l = p.l;
    let (mut px, mut py, mut pz) = (x, row, z);
    if l.warp > 0.0 {
        // (the warp noise has features 0.8 of the layer's scale)
        let k = [1.0 / (l.scale[0] * 0.8), 1.0 / (l.scale[1] * 0.8), 1.0 / (l.scale[2] * 0.8)];
        let (wx, wy, wz) = (x * k[0], row * k[1], z * k[2]);
        px += (noise::value(p.warp[0], wx, wy, wz) as f64 - 0.5) * 2.0 * l.warp;
        py += (noise::value(p.warp[1], wx, wy, wz) as f64 - 0.5) * 2.0 * l.warp;
        pz += (noise::value(p.warp[2], wx, wy, wz) as f64 - 0.5) * 2.0 * l.warp;
    }
    let (kx, ky, kz) = (1.0 / l.scale[0], 1.0 / l.scale[1], 1.0 / l.scale[2]);
    let (mut n, mut amp, mut norm, mut f) = (0f32, 1f32, 0f32, 1.0f64);
    for o in 0..(l.octaves.clamp(1, 4) as usize) {
        n += amp * noise::value(p.oct[o], px * kx * f, py * ky * f, pz * kz * f);
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    n /= norm;
    if l.ridge {
        n = 1.0 - (2.0 * n - 1.0).abs();
    }
    (n * l.fade_at(row) as f32 - l.threshold as f32) * l.gain as f32
}

#[inline]
fn combine(acc: f32, f: f32, op: Combine) -> f32 {
    match op {
        Combine::Add => acc + f,
        Combine::Min => acc.min(f),
        Combine::Max => acc.max(f),
        Combine::Subtract => acc - f,
    }
}

/// The combined field of the stack at a position.
fn stack(preps: &[Prep], x: f64, row: f64, z: f64) -> f32 {
    let mut acc = 0f32;
    for (i, p) in preps.iter().enumerate() {
        let f = layer_value(p, x, row, z);
        acc = if i == 0 { f } else { combine(acc, f, p.l.op) };
    }
    acc
}

/// The combined field of the carver's layers at one position (tests, and the Studio's slice preview).
pub fn field_at(seed: u64, idx: usize, layers: &[NoiseLayer], x: f64, row: f64, z: f64) -> f32 {
    stack(&prepare(seed, idx, layers), x, row, z)
}

/// The combined field of a carver on a flat `w` x `h` slice (the World Studio's recipe preview): the value at (i, j) is the field at the position
/// `origin + i * du + j * dv` (x, row, z), row-major. The grid-and-interpolation of the real carve is not used: these are the exact values at the
/// points, which the carve interpolates between (a hollow cell is a value above zero). Empty for a kind without layers.
#[allow(clippy::too_many_arguments)]
pub fn slice(seed: u64, idx: usize, e: &ExtraCarver, origin: [f64; 3], du: [f64; 3], dv: [f64; 3], w: usize, h: usize) -> Vec<f32> {
    let layers = e.compiled_layers();
    if layers.is_empty() {
        return Vec::new();
    }
    let preps = prepare(seed, idx, &layers);
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let (a, b) = (i as f64, j as f64);
            out.push(stack(&preps, origin[0] + a * du[0] + b * dv[0], origin[1] + a * du[1] + b * dv[1], origin[2] + a * du[2] + b * dv[2]));
        }
    }
    out
}

/// Carves the cells of a field carver (cheese, noodles, sheets, recipe).
pub(super) fn carve_field(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let rule = Rule::of(e, idx);
    run_grid(seed, idx, e, sink, &mut |sink, x, z, row| sink.carve(&rule, x, z, row));
}

/// A fluid zone: the air cells below the fill level inside the field's regions become the fill.
pub(super) fn flood_zone(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let rule = Rule::of(e, idx);
    run_grid(seed, idx, e, sink, &mut |sink, x, z, row| sink.flood(&rule, x, z, row));
}

/// Calls `cell` for every cell of the chunk in the carver's rows where the field is above zero.
fn run_grid(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink, cell: &mut dyn FnMut(&mut Sink, i32, i32, i32)) {
    let lo = e.min_y.max(1);
    let hi = e.max_y.min(sink.col_h - 2);
    if lo > hi {
        return;
    }
    let layers = e.compiled_layers();
    if layers.is_empty() {
        return;
    }
    let preps = prepare(seed, idx, &layers);
    let row0 = lo & !3;
    let ny = (((hi - row0) >> 2) + 2) as usize;
    let mut grid = vec![0f32; 25 * ny];
    for gx in 0..5usize {
        for gz in 0..5usize {
            let x = sink.base_x.wrapping_add(4 * gx as i32) as f64;
            let z = sink.base_z.wrapping_add(4 * gz as i32) as f64;
            for gy in 0..ny {
                grid[(gx * 5 + gz) * ny + gy] = stack(&preps, x, (row0 + 4 * gy as i32) as f64, z);
            }
        }
    }
    for gx in 0..4usize {
        for gz in 0..4usize {
            for gy in 0..ny - 1 {
                let c = |dx: usize, dz: usize, dy: usize| grid[((gx + dx) * 5 + gz + dz) * ny + gy + dy];
                // (index = dx + 2 * dz + 4 * dy)
                let k = [c(0, 0, 0), c(1, 0, 0), c(0, 1, 0), c(1, 1, 0), c(0, 0, 1), c(1, 0, 1), c(0, 1, 1), c(1, 1, 1)];
                if k.iter().all(|&v| v <= 0.0) {
                    continue;
                }
                for (j, &wy) in W.iter().enumerate() {
                    let row = row0 + 4 * gy as i32 + j as i32;
                    if row < lo || row > hi {
                        continue;
                    }
                    for (kk, &wz) in W.iter().enumerate() {
                        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
                        // (the corner values at this height and z, along x)
                        let a0 = l(k[0], k[4], wy);
                        let a1 = l(k[1], k[5], wy);
                        let b0 = l(k[2], k[6], wy);
                        let b1 = l(k[3], k[7], wy);
                        let p0 = l(a0, b0, wz);
                        let p1 = l(a1, b1, wz);
                        for (i, &wx) in W.iter().enumerate() {
                            if l(p0, p1, wx) > 0.0 {
                                cell(sink, 4 * gx as i32 + i as i32, 4 * gz as i32 + kk as i32, row);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod reference {
    //! A slow reference of [`run_grid`](super::run_grid) for the tests: the same field at the same grid points, interpolated cell by cell.
    use super::*;

    /// Whether the cell at the chunk-local (x, z) and the row is hollow by the grid-and-interpolation rule, computed straight from the layers.
    pub fn hollow(seed: u64, idx: usize, layers: &[NoiseLayer], base: (i32, i32), row0: i32, x: i32, z: i32, row: i32) -> bool {
        let preps = prepare(seed, idx, layers);
        let (gx, gz, gy) = (x / 4, z / 4, (row - row0) / 4);
        let at = |dx: i32, dz: i32, dy: i32| stack(&preps, base.0.wrapping_add(4 * (gx + dx)) as f64, (row0 + 4 * (gy + dy)) as f64, base.1.wrapping_add(4 * (gz + dz)) as f64);
        let (u, w, v) = (((x % 4) as f32 + 0.5) / 4.0, ((z % 4) as f32 + 0.5) / 4.0, (((row - row0) % 4) as f32 + 0.5) / 4.0);
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let c = |dx: i32, dz: i32, dy: i32| at(dx, dz, dy);
        let (a0, a1, b0, b1) = (l(c(0, 0, 0), c(0, 0, 1), v), l(c(1, 0, 0), c(1, 0, 1), v), l(c(0, 1, 0), c(0, 1, 1), v), l(c(1, 1, 0), c(1, 1, 1), v));
        let (p0, p1) = (l(a0, b0, w), l(a1, b1, w));
        l(p0, p1, u) > 0.0
    }
}
