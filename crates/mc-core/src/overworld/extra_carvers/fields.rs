//! The noise-field carvers (WG-CAVES2): cheese caverns, noodle tunnels, layered sheets, recipes and fluid zones. All of them are a stack of
//! [`NoiseLayer`]s (`ExtraCarver::compiled_layers`) combined into one field; a cell is hollow where the field is above zero. A function of the
//! block position alone: no starts, nothing depends on the neighbouring chunks.
//!
//! Each layer's smooth noise is evaluated at the points of a grid four blocks apart (the chunk's 5 x 5 columns of points and the rows of the
//! carver's range) and interpolated trilinearly in between; the ridge, the height ramps, the threshold, the gain and the combination are applied
//! per block to the interpolated noise (so a thin ridge stays thin). A 4 x 4 x 4 cell whose bounds say the combined field cannot rise above zero
//! is skipped whole.

use super::noise;
use super::{hash, Rule, Sink};
use crate::gen_config::{Combine, ExtraCarver, NoiseLayer, MAX_CAVE_LAYERS};

const SALT_FIELD: u64 = 0x4cf5_ad43_2745_937f;
/// The interpolation weights of the four blocks of a cell (block centres).
pub(super) const W: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
/// A cell is skipped when its field cannot get above this (a little below zero: the interpolation may round a bit past its corners).
pub(super) const SKIP_BELOW: f32 = -1.0e-4;

/// A layer with the seeds of its octaves and its warp.
pub(super) struct Prep<'a> {
    l: &'a NoiseLayer,
    oct: [u64; 4],
    warp: [u64; 3],
}

fn prepare<'a>(seed: u64, idx: usize, layers: &'a [NoiseLayer]) -> Vec<Prep<'a>> {
    prepare_nodes(seed, idx, layers.iter().take(MAX_CAVE_LAYERS).enumerate().map(|(li, l)| (l, li as i32)))
}

/// [`prepare`] for noise layers that name their own seed index (the noise nodes of a cave graph).
pub(super) fn prepare_nodes<'a>(seed: u64, idx: usize, layers: impl Iterator<Item = (&'a NoiseLayer, i32)>) -> Vec<Prep<'a>> {
    layers
        .map(|(l, li)| {
            let mut oct = [0u64; 4];
            for (o, s) in oct.iter_mut().enumerate() {
                *s = hash(seed, SALT_FIELD, idx as i32, li, o as i32);
            }
            let mut warp = [0u64; 3];
            for (a, s) in warp.iter_mut().enumerate() {
                *s = hash(seed, SALT_FIELD, idx as i32, li, 10 + a as i32);
            }
            Prep { l, oct, warp }
        })
        .collect()
}

/// One layer's smooth noise (0..1) at a position (`row` is the row of the carver's block array): octaves of value noise, the position pushed
/// around by the warp.
pub(super) fn raw_noise(p: &Prep, x: f64, row: f64, z: f64) -> f32 {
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
    n / norm
}

/// A layer's field from its noise: `(ridge(n) * fade - threshold) * gain`.
#[inline]
fn finish(l: &NoiseLayer, n: f32, fade: f32) -> f32 {
    let n = if l.ridge { 1.0 - (2.0 * n - 1.0).abs() } else { n };
    (n * fade - l.threshold as f32) * l.gain as f32
}

#[inline]
fn combine(acc: f32, f: f32, op: Combine) -> f32 {
    match op {
        Combine::Add => acc + f,
        Combine::Min => acc.min(f),
        Combine::Max => acc.max(f),
        Combine::Subtract => acc - f.max(0.0),
    }
}

/// The bounds of a layer's field over a cell: its noise lies in `nmin..=nmax` and its height ramp in `fmin..=fmax`.
fn layer_bounds(l: &NoiseLayer, nmin: f32, nmax: f32, fmin: f32, fmax: f32) -> (f32, f32) {
    let (rmin, rmax) = if l.ridge {
        let r = |n: f32| 1.0 - (2.0 * n - 1.0).abs();
        let (a, b) = (r(nmin), r(nmax));
        (a.min(b), if nmin <= 0.5 && 0.5 <= nmax { 1.0 } else { a.max(b) })
    } else {
        (nmin, nmax)
    };
    let (g, t) = (l.gain as f32, l.threshold as f32);
    ((rmin * fmin - t) * g, (rmax * fmax - t) * g)
}

/// The bounds of the combination: the stack so far `(alo, ahi)` joined with a layer's `(flo, fhi)`.
fn combine_bounds((alo, ahi): (f32, f32), (flo, fhi): (f32, f32), op: Combine) -> (f32, f32) {
    match op {
        Combine::Add => (alo + flo, ahi + fhi),
        Combine::Min => (alo.min(flo), ahi.min(fhi)),
        Combine::Max => (alo.max(flo), ahi.max(fhi)),
        Combine::Subtract => (alo - fhi.max(0.0), ahi - flo.max(0.0)),
    }
}

/// Trilinear interpolation of the eight corner values (index `dx + 2 * dz + 4 * dy`) at the weights, y first, then z, then x.
#[inline]
pub(super) fn lerp3(k: &[f32; 8], wx: f32, wz: f32, wy: f32) -> f32 {
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (a0, a1, b0, b1) = (l(k[0], k[4], wy), l(k[1], k[5], wy), l(k[2], k[6], wy), l(k[3], k[7], wy));
    l(l(a0, b0, wz), l(a1, b1, wz), wx)
}

/// The combined field of the carver's layers at one exact position (the World Studio's slice preview, tests).
pub fn field_at(seed: u64, idx: usize, layers: &[NoiseLayer], x: f64, row: f64, z: f64) -> f32 {
    let preps = prepare(seed, idx, layers);
    let mut acc = 0f32;
    for (i, p) in preps.iter().enumerate() {
        let f = finish(p.l, raw_noise(p, x, row, z), p.l.fade_at(row) as f32);
        acc = if i == 0 { f } else { combine(acc, f, p.l.op) };
    }
    acc
}

/// The combined field of a carver on a flat `w` x `h` slice (the World Studio's recipe preview): the value at (i, j) is the field at the position
/// `origin + i * du + j * dv` (x, row, z), row-major. These are the exact values at the points; the carve interpolates the noise between grid
/// points four blocks apart (a hollow cell is a value above zero). Empty for a kind without layers.
#[allow(clippy::too_many_arguments)]
pub fn slice(seed: u64, idx: usize, e: &ExtraCarver, origin: [f64; 3], du: [f64; 3], dv: [f64; 3], w: usize, h: usize) -> Vec<f32> {
    if let Some(g) = &e.graph {
        return super::graph::graph_slice(seed, idx, g, None, origin, du, dv, w, h, (e.min_y, e.max_y));
    }
    let layers = e.compiled_layers();
    if layers.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let (a, b) = (i as f64, j as f64);
            out.push(field_at(seed, idx, &layers, origin[0] + a * du[0] + b * dv[0], origin[1] + a * du[1] + b * dv[1], origin[2] + a * du[2] + b * dv[2]));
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
    if let Some(g) = &e.graph {
        // (WG-T2) a recipe made by a node graph
        if let Some(prog) = super::graph::CaveGraph::new(g, None) {
            super::graph::run_graph_grid(seed, idx, e, &prog, sink, cell, true);
        }
        return;
    }
    let layers = e.compiled_layers();
    let preps = prepare(seed, idx, &layers);
    if preps.is_empty() {
        return;
    }
    let nl = preps.len();
    let row0 = lo & !3;
    let ny = (((hi - row0) >> 2) + 2) as usize;
    // the noise of every layer at the grid points, and each layer's height ramp per row
    let mut grids: Vec<Vec<f32>> = Vec::with_capacity(nl);
    for p in &preps {
        let mut g = vec![0f32; 25 * ny];
        for gx in 0..5usize {
            for gz in 0..5usize {
                let x = sink.base_x.wrapping_add(4 * gx as i32) as f64;
                let z = sink.base_z.wrapping_add(4 * gz as i32) as f64;
                for gy in 0..ny {
                    g[(gx * 5 + gz) * ny + gy] = raw_noise(p, x, (row0 + 4 * gy as i32) as f64, z);
                }
            }
        }
        grids.push(g);
    }
    let fades: Vec<Vec<f32>> = preps.iter().map(|p| (lo..=hi).map(|r| p.l.fade_at(r as f64) as f32).collect()).collect();
    let mut corners = [[0f32; 8]; MAX_CAVE_LAYERS];
    for gx in 0..4usize {
        for gz in 0..4usize {
            for gy in 0..ny - 1 {
                let r_first = (row0 + 4 * gy as i32).max(lo);
                let r_last = (row0 + 4 * gy as i32 + 3).min(hi);
                if r_first > r_last {
                    continue;
                }
                // the bounds of the field over the cell
                let mut bounds = (0f32, 0f32);
                for (li, g) in grids.iter().enumerate() {
                    let c = |dx: usize, dz: usize, dy: usize| g[((gx + dx) * 5 + gz + dz) * ny + gy + dy];
                    corners[li] = [c(0, 0, 0), c(1, 0, 0), c(0, 1, 0), c(1, 1, 0), c(0, 0, 1), c(1, 0, 1), c(0, 1, 1), c(1, 1, 1)];
                    let (nmin, nmax) = corners[li].iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                    let (fmin, fmax) = (r_first..=r_last).fold((f32::MAX, f32::MIN), |(a, b), r| {
                        let f = fades[li][(r - lo) as usize];
                        (a.min(f), b.max(f))
                    });
                    let lb = layer_bounds(preps[li].l, nmin, nmax, fmin, fmax);
                    bounds = if li == 0 { lb } else { combine_bounds(bounds, lb, preps[li].l.op) };
                }
                if bounds.1 <= SKIP_BELOW {
                    continue;
                }
                for row in r_first..=r_last {
                    let wy = W[(row - row0 - 4 * gy as i32) as usize];
                    for (kk, &wz) in W.iter().enumerate() {
                        for (i, &wx) in W.iter().enumerate() {
                            let mut acc = 0f32;
                            for li in 0..nl {
                                let n = lerp3(&corners[li], wx, wz, wy);
                                let f = finish(preps[li].l, n, fades[li][(row - lo) as usize]);
                                acc = if li == 0 { f } else { combine(acc, f, preps[li].l.op) };
                            }
                            if acc > 0.0 {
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
    //! A slow reference of [`run_grid`](super::run_grid) for the tests: the same noise at the same grid points, interpolated block by block.
    use super::*;

    /// Whether the cell at the chunk-local (x, z) and the row is hollow by the grid-and-interpolation rule, computed straight from the layers.
    #[allow(clippy::too_many_arguments)]
    pub fn hollow(seed: u64, idx: usize, layers: &[NoiseLayer], base: (i32, i32), row0: i32, x: i32, z: i32, row: i32) -> bool {
        let preps = prepare(seed, idx, layers);
        let (gx, gz, gy) = (x / 4, z / 4, (row - row0) / 4);
        let (u, w, v) = (W[(x % 4) as usize], W[(z % 4) as usize], W[((row - row0) % 4) as usize]);
        let mut acc = 0f32;
        for (li, p) in preps.iter().enumerate() {
            let at = |dx: i32, dz: i32, dy: i32| raw_noise(p, base.0.wrapping_add(4 * (gx + dx)) as f64, (row0 + 4 * (gy + dy)) as f64, base.1.wrapping_add(4 * (gz + dz)) as f64);
            let k = [at(0, 0, 0), at(1, 0, 0), at(0, 1, 0), at(1, 1, 0), at(0, 0, 1), at(1, 0, 1), at(0, 1, 1), at(1, 1, 1)];
            let f = finish(p.l, lerp3(&k, u, w, v), p.l.fade_at(row as f64) as f32);
            acc = if li == 0 { f } else { combine(acc, f, p.l.op) };
        }
        acc > 0.0
    }
}
