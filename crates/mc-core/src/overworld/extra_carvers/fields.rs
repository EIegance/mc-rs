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
use crate::math_helper::floor_d;

const SALT_FIELD: u64 = 0x4cf5_ad43_2745_937f;
/// The interpolation weights of the four blocks of a cell (block centres).
pub(super) const W: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
/// A cell is skipped when its field cannot get above this (a little below zero: the interpolation may round a bit past its corners).
pub(super) const SKIP_BELOW: f32 = -1.0e-4;
/// A cell is hollow whole (no block of it is worked out) when its field is above this everywhere (the same margin on the other side).
const INSIDE_ABOVE: f32 = 1.0e-3;

/// A layer with the seeds of its octaves and its warp.
pub(super) struct Prep<'a> {
    l: &'a NoiseLayer,
    oct: [u64; 4],
    warp: [u64; 3],
    /// `1 / (scale * 0.8)` per axis (the warp noise has features 0.8 of the layer's scale) and `1 / scale`.
    kw: [f64; 3],
    k: [f64; 3],
}

impl Prep<'_> {
    /// The seed of lattice `w`: 0..4 the octaves, 4..7 the warp axes.
    #[inline(always)]
    fn seed(&self, w: usize) -> u64 {
        if w < 4 {
            self.oct[w]
        } else {
            self.warp[w - 4]
        }
    }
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
            let kw = [1.0 / (l.scale[0] * 0.8), 1.0 / (l.scale[1] * 0.8), 1.0 / (l.scale[2] * 0.8)];
            let k = [1.0 / l.scale[0], 1.0 / l.scale[1], 1.0 / l.scale[2]];
            Prep { l, oct, warp, kw, k }
        })
        .collect()
}

/// One layer's smooth noise (0..1) at a position (`row` is the row of the carver's block array): octaves of value noise, the position pushed
/// around by the warp.
pub(super) fn raw_noise(p: &Prep, x: f64, row: f64, z: f64) -> f32 {
    raw_noise_by(p, &|w, a, b, c| noise::lat(p.seed(w), a, b, c), x, row, z)
}

/// [`raw_noise`] with the lattice corner values from `node(w, ix, iy, iz)` (`w` as in [`Prep::seed`]; it must answer `lat(p.seed(w), ..)`).
#[inline(always)]
fn raw_noise_by(p: &Prep, node: &impl Fn(usize, i32, i32, i32) -> f32, x: f64, row: f64, z: f64) -> f32 {
    let l = p.l;
    let (mut px, mut py, mut pz) = (x, row, z);
    if l.warp > 0.0 {
        let k = p.kw;
        let (wx, wy, wz) = (x * k[0], row * k[1], z * k[2]);
        let w = noise::value3_by(|a, b, c| node(4, a, b, c), |a, b, c| node(5, a, b, c), |a, b, c| node(6, a, b, c), wx, wy, wz);
        px += (w[0] as f64 - 0.5) * 2.0 * l.warp;
        py += (w[1] as f64 - 0.5) * 2.0 * l.warp;
        pz += (w[2] as f64 - 0.5) * 2.0 * l.warp;
    }
    let (kx, ky, kz) = (p.k[0], p.k[1], p.k[2]);
    let (mut n, mut amp, mut norm, mut f) = (0f32, 1f32, 0f32, 1.0f64);
    for o in 0..(l.octaves.clamp(1, 4) as usize) {
        n += amp * noise::value_by(|a, b, c| node(o, a, b, c), px * kx * f, py * ky * f, pz * kz * f);
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    n / norm
}

/// The lattice corner values of one noise over a box of nodes (inclusive ranges), hashed once. A lookup outside the box hashes as usual, so the
/// box only ever has to be a good guess.
struct LatBox {
    seed: u64,
    o: [i32; 3],
    n: [usize; 3],
    v: Vec<f32>,
}

impl LatBox {
    /// The nodes `lo..=hi`; `None` when they are more than `budget` (hashing the corners of each use is cheaper then).
    fn new(seed: u64, lo: [i32; 3], hi: [i32; 3], budget: usize) -> Option<LatBox> {
        let mut n = [0usize; 3];
        let mut total = 1usize;
        for a in 0..3 {
            let len = (hi[a] as i64 - lo[a] as i64 + 1).max(1) as usize;
            total = total.saturating_mul(len);
            if total > budget {
                return None;
            }
            n[a] = len;
        }
        let mut v = Vec::with_capacity(total);
        for dx in 0..n[0] {
            for dy in 0..n[1] {
                for dz in 0..n[2] {
                    v.push(noise::lat(seed, lo[0].wrapping_add(dx as i32), lo[1].wrapping_add(dy as i32), lo[2].wrapping_add(dz as i32)));
                }
            }
        }
        Some(LatBox { seed, o: lo, n, v })
    }

    #[inline(always)]
    fn get(&self, ix: i32, iy: i32, iz: i32) -> f32 {
        let (dx, dy, dz) = (ix.wrapping_sub(self.o[0]) as u32 as usize, iy.wrapping_sub(self.o[1]) as u32 as usize, iz.wrapping_sub(self.o[2]) as u32 as usize);
        if dx < self.n[0] && dy < self.n[1] && dz < self.n[2] {
            self.v[(dx * self.n[1] + dy) * self.n[2] + dz]
        } else {
            noise::lat(self.seed, ix, iy, iz)
        }
    }
}

/// A layer's noise at the chunk's grid points (index `(gx * 5 + gz) * ny + gy`, the position `base + 4 * g` in x and z, `row0 + 4 * gy` in rows):
/// the same values as [`raw_noise`] at each point, with the lattice corners that neighbouring points share hashed once.
pub(super) fn grid_noise(p: &Prep, base_x: i32, base_z: i32, row0: i32, ny: usize) -> Vec<f32> {
    let l = p.l;
    let npoints = 25 * ny;
    let budget = 3 * npoints;
    // the extent of the grid in x, row and z
    let ext = [(base_x as f64, base_x.wrapping_add(16) as f64), (row0 as f64, (row0 + 4 * (ny as i32 - 1)) as f64), (base_z as f64, base_z.wrapping_add(16) as f64)];
    let range = |axis: usize, k: f64, pad: f64| {
        let (a, b) = ((ext[axis].0 - pad) * k, (ext[axis].1 + pad) * k);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        (floor_d(lo), floor_d(hi).saturating_add(1))
    };
    let mut boxes: [Option<LatBox>; 7] = Default::default();
    let mut build = |w: usize, ks: [f64; 3], f: f64, pad: f64| {
        let r = [range(0, ks[0] * f, pad), range(1, ks[1] * f, pad), range(2, ks[2] * f, pad)];
        boxes[w] = LatBox::new(p.seed(w), [r[0].0, r[1].0, r[2].0], [r[0].1, r[1].1, r[2].1], budget);
    };
    if l.warp > 0.0 {
        for w in 4..7 {
            build(w, p.kw, 1.0, 0.0);
        }
    }
    for o in 0..(l.octaves.clamp(1, 4) as usize) {
        build(o, p.k, (1u32 << o) as f64, if l.warp > 0.0 { l.warp } else { 0.0 });
    }
    let node = |w: usize, a: i32, b: i32, c: i32| match &boxes[w] {
        Some(bx) => bx.get(a, b, c),
        None => noise::lat(p.seed(w), a, b, c),
    };
    let mut g = vec![0f32; npoints];
    for gx in 0..5usize {
        for gz in 0..5usize {
            let x = base_x.wrapping_add(4 * gx as i32) as f64;
            let z = base_z.wrapping_add(4 * gz as i32) as f64;
            for gy in 0..ny {
                g[(gx * 5 + gz) * ny + gy] = raw_noise_by(p, &node, x, (row0 + 4 * gy as i32) as f64, z);
            }
        }
    }
    g
}

/// A layer's numbers for the per-block loop (the same as `finish` reads from the layer).
struct LayerK {
    ridge: bool,
    t: f32,
    g: f32,
    op: Combine,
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

#[inline(always)]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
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
    if let Some(g) = e.field_graph() {
        return super::graph::graph_slice(seed, idx, &g, None, origin, du, dv, w, h, (e.min_y, e.max_y));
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
fn run_grid<F: FnMut(&mut Sink, i32, i32, i32)>(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink, cell: &mut F) {
    let lo = e.min_y.max(1);
    let hi = e.max_y.min(sink.col_h - 2);
    if lo > hi {
        return;
    }
    if let Some(g) = e.field_graph() {
        // (WG-T2) a recipe made by a node graph (or WG-LAYERS cave layers)
        if let Some(prog) = super::graph::CaveGraph::new(&g, None) {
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
    let grids: Vec<Vec<f32>> = preps.iter().map(|p| grid_noise(p, sink.base_x, sink.base_z, row0, ny)).collect();
    let fades: Vec<Vec<f32>> = preps.iter().map(|p| (lo..=hi).map(|r| p.l.fade_at(r as f64) as f32).collect()).collect();
    let mut corners = [[0f32; 8]; MAX_CAVE_LAYERS];
    let ks: Vec<LayerK> = preps.iter().map(|p| LayerK { ridge: p.l.ridge, t: p.l.threshold as f32, g: p.l.gain as f32, op: p.l.op }).collect();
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
                if bounds.0 > INSIDE_ABOVE {
                    // (the field is above zero at every block of the cell: the same blocks, in the same order, without working them out)
                    for row in r_first..=r_last {
                        for kk in 0..4 {
                            for i in 0..4 {
                                cell(sink, 4 * gx as i32 + i, 4 * gz as i32 + kk, row);
                            }
                        }
                    }
                    continue;
                }
                for row in r_first..=r_last {
                    let wy = W[(row - row0 - 4 * gy as i32) as usize];
                    // (`lerp3` of every block, with the y and z steps shared by the blocks that have them in common: the same operations on the same values)
                    let mut ys = [[0f32; 4]; MAX_CAVE_LAYERS];
                    let mut fade = [0f32; MAX_CAVE_LAYERS];
                    for li in 0..nl {
                        let k = &corners[li];
                        ys[li] = [lerp(k[0], k[4], wy), lerp(k[1], k[5], wy), lerp(k[2], k[6], wy), lerp(k[3], k[7], wy)];
                        fade[li] = fades[li][(row - lo) as usize];
                    }
                    // the bounds of the field over the row's blocks (they lie between the four corners worked out above)
                    let mut rb = (0f32, 0f32);
                    for li in 0..nl {
                        let (nmin, nmax) = ys[li].iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                        let lb = layer_bounds(preps[li].l, nmin, nmax, fade[li], fade[li]);
                        rb = if li == 0 { lb } else { combine_bounds(rb, lb, preps[li].l.op) };
                    }
                    if rb.1 <= SKIP_BELOW {
                        continue;
                    }
                    if rb.0 > INSIDE_ABOVE {
                        for kk in 0..4 {
                            for i in 0..4 {
                                cell(sink, 4 * gx as i32 + i, 4 * gz as i32 + kk, row);
                            }
                        }
                        continue;
                    }
                    for (kk, &wz) in W.iter().enumerate() {
                        let mut zs = [[0f32; 2]; MAX_CAVE_LAYERS];
                        for li in 0..nl {
                            let y = &ys[li];
                            zs[li] = [lerp(y[0], y[2], wz), lerp(y[1], y[3], wz)];
                        }
                        for (i, &wx) in W.iter().enumerate() {
                            let mut acc = 0f32;
                            for li in 0..nl {
                                let n = lerp(zs[li][0], zs[li][1], wx);
                                let k = &ks[li];
                                let f = ((if k.ridge { 1.0 - (2.0 * n - 1.0).abs() } else { n }) * fade[li] - k.t) * k.g;
                                acc = if li == 0 { f } else { combine(acc, f, k.op) };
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
