//! Cave node graphs (WG-T2): a recipe carver's `graph` compiled into a flat program over f32 registers. It runs on the CAVES2 grid exactly like
//! the recipe layers: the noise nodes are evaluated at the grid points (four blocks apart) and interpolated trilinearly, everything after
//! the noise is computed per block (here for the 16 blocks of one 4 x 4 cell row at a time, so the instruction dispatch is paid once per 16
//! blocks and the loops vectorise). Every instruction has an interval rule, so a cell whose field cannot rise above zero is skipped whole.
//!
//! `Graph::from_layers` builds a graph whose instructions are the very operations of `fields::finish` / `combine` in the same f32 order, so
//! a converted recipe carves the same cells bit for bit.

use super::fields::{lerp3, prepare_nodes, raw_noise as raw_noise_node, Prep, SKIP_BELOW, W};
use super::Sink;
use crate::gen_config::{ExtraCarver, Graph, NoiseLayer, NodeKind};
use mc_worldgen_config::stamps::{CavePlacement, ScatterSet, StampScatter, Want};
use mc_worldgen_config::{CurveInput, HeightCurve, YFade};

/// How deep inside (+) or far outside (-) a stamp the `scatter` node reports, in blocks.
const SCATTER_CAP: f32 = 16.0;

/// Blocks per batch: the 4 x 4 columns of one cell at one row.
const LANES: usize = 16;

type Reg = [f32; LANES];

enum Op {
    /// A coordinate: 0 x, 1 row, 2 z.
    Pos(u8),
    Const(f32),
    /// The interpolated noise of noise slot `i`.
    Noise(usize),
    /// The height ramp of fade slot `i` at the row.
    Fade(usize),
    Curve(usize, HeightCurve),
    Remap(usize, [f64; 4], bool),
    Abs(usize),
    Ridge(usize),
    Add(usize, usize),
    /// `a - max(b, 0)`
    Sub(usize, usize),
    Mul(usize, usize),
    Min(usize, usize),
    Max(usize, usize),
    Mix(usize, usize, usize),
    HeightMask(usize, f64, f64, f64),
    Threshold(usize, f64, f64),
    /// The depth inside the stamps of scatter slot `i` (WG-T3).
    Scatter(usize),
}

/// A compiled cave graph.
pub(super) struct CaveGraph {
    ops: Vec<Op>,
    /// The noise layers (scale, octaves, warp) and the seed index of each noise node.
    noises: Vec<(NoiseLayer, i32)>,
    fades: Vec<(Option<YFade>, Option<YFade>)>,
    /// The scatter nodes: node id and entries.
    scatters: Vec<(u16, Vec<StampScatter>)>,
    out: usize,
}

/// The inputs of one batch.
pub(super) struct Lanes<'a> {
    pub x: &'a Reg,
    pub z: &'a Reg,
    pub row: f32,
    /// The interpolated noise of each noise slot.
    pub noise: &'a [Reg],
    /// The ramp value of each fade slot at this row.
    pub fade: &'a [f32],
    /// The depth inside the stamps of each scatter slot.
    pub scatter: &'a [Reg],
}

/// The bounds of every input over one cell.
pub(super) struct CellBounds<'a> {
    pub x: (f32, f32),
    pub row: (f32, f32),
    pub z: (f32, f32),
    pub noise: &'a [(f32, f32)],
    pub fade: &'a [(f32, f32)],
    pub scatter: &'a [(f32, f32)],
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn range_mask(v: f64, lo: f64, hi: f64, fall: f64) -> f64 {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if v >= lo && v <= hi {
        1.0
    } else if fall <= 0.0 {
        0.0
    } else if v < lo {
        smooth(1.0 - (lo - v) / fall)
    } else {
        smooth(1.0 - (v - hi) / fall)
    }
}

#[inline]
fn un(dst: &mut Reg, a: &Reg, f: impl Fn(f32) -> f32) {
    for (d, &x) in dst.iter_mut().zip(a) {
        *d = f(x);
    }
}

#[inline]
fn bin(dst: &mut Reg, a: &Reg, b: &Reg, f: impl Fn(f32, f32) -> f32) {
    for ((d, &x), &y) in dst.iter_mut().zip(a).zip(b) {
        *d = f(x, y);
    }
}

impl CaveGraph {
    /// Compiles the graph; `target` reads the value of that node instead of the output (thumbnails). `None` if it does not compile.
    pub(super) fn new(g: &Graph, target: Option<u16>) -> Option<Self> {
        let mut copy;
        let g = match target {
            Some(t) => {
                copy = g.clone();
                copy.node(t).filter(|n| !n.kind.is_output())?;
                let out = copy.nodes.iter_mut().find(|n| n.kind.is_output())?;
                out.inputs.insert("field".into(), t);
                &copy
            }
            None => g,
        };
        let order = g.eval_order().ok()?;
        let mut reg_of = std::collections::BTreeMap::new();
        let mut ops = Vec::new();
        let mut noises = Vec::new();
        let mut fades = Vec::new();
        let mut scatters: Vec<(u16, Vec<StampScatter>)> = Vec::new();
        let mut out = None;
        for &i in &order {
            let n = &g.nodes[i];
            let r = |name: &str| -> Option<usize> { n.inputs.get(name).and_then(|id| reg_of.get(id)).copied() };
            let p = |k: &str| n.param(k);
            let op = match n.kind {
                NodeKind::Position => Op::Pos(p("axis") as u8),
                NodeKind::Constant => Op::Const(p("value") as f32),
                NodeKind::Noise3 => {
                    let li = n.opt("seed").map_or(100 + n.id as i32, |s| s as i32);
                    noises.push((NoiseLayer { scale: [p("scale_x"), p("scale_y"), p("scale_z")], octaves: p("octaves") as i32, warp: p("warp"), ..NoiseLayer::blobs(8.0, 0.0) }, li));
                    Op::Noise(noises.len() - 1)
                }
                NodeKind::FadeY => {
                    let ramp = |a: &str, b: &str| Some(YFade { from: n.opt(a)? as i32, to: n.opt(b)? as i32 });
                    fades.push((ramp("in_from", "in_to"), ramp("out_from", "out_to")));
                    Op::Fade(fades.len() - 1)
                }
                NodeKind::Curve => Op::Curve(r("in")?, HeightCurve { input: CurveInput::Noise, scale: 0.0, octaves: 0, points: n.curve.clone(), smooth: p("smooth") == 1.0 }),
                NodeKind::Remap => Op::Remap(r("in")?, [p("in_lo"), p("in_hi"), p("out_lo"), p("out_hi")], p("clamp") == 1.0),
                NodeKind::Abs => Op::Abs(r("in")?),
                NodeKind::Ridge => Op::Ridge(r("in")?),
                NodeKind::Add => Op::Add(r("a")?, r("b")?),
                NodeKind::Subtract => Op::Sub(r("a")?, r("b")?),
                NodeKind::Multiply => Op::Mul(r("a")?, r("b")?),
                NodeKind::Min => Op::Min(r("a")?, r("b")?),
                NodeKind::Max => Op::Max(r("a")?, r("b")?),
                NodeKind::Mix => Op::Mix(r("a")?, r("b")?, r("mask")?),
                NodeKind::HeightMask => Op::HeightMask(r("in")?, p("lo"), p("hi"), p("falloff")),
                NodeKind::NoiseMask => Op::Threshold(r("in")?, p("threshold"), p("softness")),
                NodeKind::Scatter => {
                    scatters.push((n.id, n.stamps.clone()));
                    Op::Scatter(scatters.len() - 1)
                }
                NodeKind::OutAir => {
                    out = Some(r("field")?);
                    continue;
                }
                _ => return None,
            };
            reg_of.insert(n.id, ops.len());
            ops.push(op);
        }
        Some(Self { ops, noises, fades, scatters, out: out? })
    }

    pub(super) fn noise_count(&self) -> usize {
        self.noises.len()
    }

    pub(super) fn fade_count(&self) -> usize {
        self.fades.len()
    }

    /// The compiled scatter lists of the graph's stamp nodes (`None` where no stamp of the node is in the library).
    pub(super) fn scatter_sets(&self, seed: u64, idx: usize) -> Vec<Option<ScatterSet>> {
        self.scatters.iter().map(|(id, list)| ScatterSet::new(seed, super::stamps::owner(idx) + 0x1_0000, 1000 + *id as u32 * 8, list, Want::Cave)).collect()
    }

    /// The grid noise preparation of every noise node (one `Prep` per node).
    pub(super) fn preps(&self, seed: u64, idx: usize) -> Vec<Prep<'_>> {
        prepare_nodes(seed, idx, self.noises.iter().map(|(l, li)| (l, *li)))
    }

    /// The ramp of fade slot `i` at a row (as the recipe layers' `fade_at`, in f32).
    pub(super) fn fade_at(&self, i: usize, row: f64) -> f32 {
        let (a, b) = self.fades[i];
        let a = a.map_or(1.0, |f| f.at(row));
        let b = b.map_or(1.0, |f| 1.0 - f.at(row));
        (a * b) as f32
    }

    /// Runs the program on a batch (all 16 lanes; lanes the caller does not use hold stale values and are ignored); the field is written to `out`.
    pub(super) fn run(&self, regs: &mut [Reg], l: &Lanes, out: &mut Reg) {
        for (k, op) in self.ops.iter().enumerate() {
            let (done, rest) = regs.split_at_mut(k);
            let dst = &mut rest[0];
            match op {
                Op::Pos(0) => *dst = *l.x,
                Op::Pos(1) => *dst = [l.row; LANES],
                Op::Pos(_) => *dst = *l.z,
                Op::Const(c) => *dst = [*c; LANES],
                Op::Noise(i) => *dst = l.noise[*i],
                Op::Fade(i) => *dst = [l.fade[*i]; LANES],
                Op::Curve(a, hc) => un(dst, &done[*a], |x| hc.eval(x as f64) as f32),
                Op::Remap(a, [il, ih, ol, oh], clamp) => un(dst, &done[*a], |x| {
                    let span = ih - il;
                    let mut t = if span.abs() < 1e-12 { 0.0 } else { (x as f64 - il) / span };
                    if *clamp {
                        t = t.clamp(0.0, 1.0);
                    }
                    (ol + (oh - ol) * t) as f32
                }),
                Op::Abs(a) => un(dst, &done[*a], f32::abs),
                Op::Ridge(a) => un(dst, &done[*a], |x| 1.0 - (2.0 * x - 1.0).abs()),
                Op::Add(a, b) => bin(dst, &done[*a], &done[*b], |x, y| x + y),
                Op::Sub(a, b) => bin(dst, &done[*a], &done[*b], |x, y| x - y.max(0.0)),
                Op::Mul(a, b) => bin(dst, &done[*a], &done[*b], |x, y| x * y),
                Op::Min(a, b) => bin(dst, &done[*a], &done[*b], f32::min),
                Op::Max(a, b) => bin(dst, &done[*a], &done[*b], f32::max),
                Op::Mix(a, b, m) => {
                    for (((d, &x), &y), &t) in dst.iter_mut().zip(&done[*a]).zip(&done[*b]).zip(&done[*m]) {
                        *d = x + (y - x) * t.clamp(0.0, 1.0);
                    }
                }
                Op::HeightMask(a, lo, hi, fall) => un(dst, &done[*a], |x| range_mask(x as f64, *lo, *hi, *fall) as f32),
                Op::Threshold(a, thr, soft) => un(dst, &done[*a], |x| smooth((x as f64 - thr) / soft + 0.5) as f32),
                Op::Scatter(i) => *dst = l.scatter[*i],
            }
        }
        *out = regs[self.out];
    }

    /// Bounds of the field over a cell (interval arithmetic over the program).
    pub(super) fn bounds(&self, b: &CellBounds, scratch: &mut Vec<(f32, f32)>) -> (f32, f32) {
        scratch.clear();
        for op in &self.ops {
            let g = |r: usize| scratch[r];
            let iv = match op {
                Op::Pos(0) => b.x,
                Op::Pos(1) => b.row,
                Op::Pos(_) => b.z,
                Op::Const(c) => (*c, *c),
                Op::Noise(i) => b.noise[*i],
                Op::Fade(i) => b.fade[*i],
                Op::Scatter(i) => b.scatter[*i],
                Op::Curve(a, hc) => {
                    let (lo, hi) = g(*a);
                    let mut best = (f64::MAX, f64::MIN);
                    let mut see = |x: f64| {
                        let v = hc.eval(x);
                        best = (best.0.min(v), best.1.max(v));
                    };
                    see(lo as f64);
                    see(hi as f64);
                    for p in &hc.points {
                        if p.at > lo && p.at < hi {
                            see(p.at as f64);
                        }
                    }
                    (best.0 as f32 - 1e-4, best.1 as f32 + 1e-4)
                }
                Op::Remap(a, [il, ih, ol, oh], clamp) => {
                    let (lo, hi) = g(*a);
                    let f = |x: f32| {
                        let span = ih - il;
                        let mut t = if span.abs() < 1e-12 { 0.0 } else { (x as f64 - il) / span };
                        if *clamp {
                            t = t.clamp(0.0, 1.0);
                        }
                        (ol + (oh - ol) * t) as f32
                    };
                    let (p, q) = (f(lo), f(hi));
                    (p.min(q) - 1e-4, p.max(q) + 1e-4)
                }
                Op::Abs(a) => {
                    let (lo, hi) = g(*a);
                    if lo >= 0.0 {
                        (lo, hi)
                    } else if hi <= 0.0 {
                        (-hi, -lo)
                    } else {
                        (0.0, (-lo).max(hi))
                    }
                }
                Op::Ridge(a) => {
                    // 1 - |2x - 1|: the same bound as a recipe layer's ridge
                    let r = |n: f32| 1.0 - (2.0 * n - 1.0).abs();
                    let (lo, hi) = g(*a);
                    let (p, q) = (r(lo), r(hi));
                    (p.min(q), if lo <= 0.5 && 0.5 <= hi { 1.0 } else { p.max(q) })
                }
                Op::Add(a, c) => {
                    let ((alo, ahi), (blo, bhi)) = (g(*a), g(*c));
                    (alo + blo, ahi + bhi)
                }
                Op::Sub(a, c) => {
                    let ((alo, ahi), (blo, bhi)) = (g(*a), g(*c));
                    (alo - bhi.max(0.0), ahi - blo.max(0.0))
                }
                Op::Mul(a, c) => {
                    let ((alo, ahi), (blo, bhi)) = (g(*a), g(*c));
                    let p = [alo * blo, alo * bhi, ahi * blo, ahi * bhi];
                    (p.iter().copied().fold(f32::MAX, f32::min), p.iter().copied().fold(f32::MIN, f32::max))
                }
                Op::Min(a, c) => {
                    let ((alo, ahi), (blo, bhi)) = (g(*a), g(*c));
                    (alo.min(blo), ahi.min(bhi))
                }
                Op::Max(a, c) => {
                    let ((alo, ahi), (blo, bhi)) = (g(*a), g(*c));
                    (alo.max(blo), ahi.max(bhi))
                }
                Op::Mix(a, c, m) => {
                    let ((alo, ahi), (blo, bhi), (mlo, mhi)) = (g(*a), g(*c), g(*m));
                    let (mlo, mhi) = (mlo.clamp(0.0, 1.0), mhi.clamp(0.0, 1.0));
                    let mut best = (f32::MAX, f32::MIN);
                    for x in [alo, ahi] {
                        for y in [blo, bhi] {
                            for t in [mlo, mhi] {
                                let v = x + (y - x) * t;
                                best = (best.0.min(v), best.1.max(v));
                            }
                        }
                    }
                    (best.0 - 1e-4, best.1 + 1e-4)
                }
                Op::HeightMask(a, lo, hi, fall) => {
                    let (vlo, vhi) = g(*a);
                    let (l, h) = if lo <= hi { (*lo, *hi) } else { (*hi, *lo) };
                    if vlo as f64 >= l && vhi as f64 <= h {
                        (1.0, 1.0)
                    } else if *fall <= 0.0 && (vhi as f64) < l || *fall <= 0.0 && vlo as f64 > h {
                        (0.0, 0.0)
                    } else {
                        (0.0, 1.0)
                    }
                }
                Op::Threshold(a, thr, soft) => {
                    let (lo, hi) = g(*a);
                    let f = |x: f32| smooth((x as f64 - thr) / soft + 0.5) as f32;
                    (f(lo), f(hi))
                }
            };
            scratch.push(iv);
        }
        scratch.get(self.out).copied().unwrap_or((f32::MIN, f32::MAX))
    }
}

/// Carves (calls `cell`) every cell of the chunk in the carver's rows where the graph's field is above zero.
pub(super) fn run_graph_grid(seed: u64, idx: usize, e: &ExtraCarver, g: &CaveGraph, sink: &mut Sink, cell: &mut dyn FnMut(&mut Sink, i32, i32, i32), skip: bool) {
    let lo = e.min_y.max(1);
    let hi = e.max_y.min(sink.col_h - 2);
    if lo > hi {
        return;
    }
    let preps = g.preps(seed, idx);
    let (nn, nf) = (g.noise_count(), g.fade_count());
    let row0 = lo & !3;
    let ny = (((hi - row0) >> 2) + 2) as usize;
    let grids: Vec<Vec<f32>> = preps
        .iter()
        .map(|p| {
            let mut grid = vec![0f32; 25 * ny];
            for gx in 0..5usize {
                for gz in 0..5usize {
                    let x = sink.base_x.wrapping_add(4 * gx as i32) as f64;
                    let z = sink.base_z.wrapping_add(4 * gz as i32) as f64;
                    for gy in 0..ny {
                        grid[(gx * 5 + gz) * ny + gy] = raw_noise_node(p, x, (row0 + 4 * gy as i32) as f64, z);
                    }
                }
            }
            grid
        })
        .collect();
    // (WG-T3) the stamps of the scatter nodes that reach the chunk
    let sets = g.scatter_sets(seed, idx);
    let (cbx, cbz) = (sink.base_x as f64, sink.base_z as f64);
    let placed: Vec<Vec<CavePlacement<'_>>> = sets.iter().map(|s| s.as_ref().map(|s| s.cave_placements(e.min_y, e.max_y, [cbx - 16.0, cbz - 16.0, cbx + 31.0, cbz + 31.0])).unwrap_or_default()).collect();
    let ns = placed.len();
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); ns];
    let mut scatter_iv = vec![(-SCATTER_CAP, -SCATTER_CAP); ns];
    let mut scatter_lanes: Vec<Reg> = vec![[-SCATTER_CAP; LANES]; ns];
    let fade_tab: Vec<Vec<f32>> = (0..nf).map(|i| (lo..=hi).map(|r| g.fade_at(i, r as f64)).collect()).collect();
    let mut regs: Vec<Reg> = vec![[0.0; LANES]; g.ops.len().max(1)];
    let mut corners: Vec<[f32; 8]> = vec![[0.0; 8]; nn];
    let mut noise_iv = vec![(0f32, 0f32); nn];
    let mut fade_iv = vec![(0f32, 0f32); nf];
    let mut noise_lanes: Vec<Reg> = vec![[0.0; LANES]; nn];
    let mut fade_now = vec![0f32; nf];
    let mut scratch = Vec::with_capacity(g.ops.len());
    let (mut px, mut pz) = ([0f32; LANES], [0f32; LANES]);
    let mut field: Reg = [0.0; LANES];
    for gx in 0..4usize {
        for gz in 0..4usize {
            for gy in 0..ny - 1 {
                let r_first = (row0 + 4 * gy as i32).max(lo);
                let r_last = (row0 + 4 * gy as i32 + 3).min(hi);
                if r_first > r_last {
                    continue;
                }
                for (li, grid) in grids.iter().enumerate() {
                    let c = |dx: usize, dz: usize, dy: usize| grid[((gx + dx) * 5 + gz + dz) * ny + gy + dy];
                    corners[li] = [c(0, 0, 0), c(1, 0, 0), c(0, 1, 0), c(1, 1, 0), c(0, 0, 1), c(1, 0, 1), c(0, 1, 1), c(1, 1, 1)];
                    noise_iv[li] = corners[li].iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
                }
                for (fi, tab) in fade_tab.iter().enumerate() {
                    fade_iv[fi] = (r_first..=r_last).fold((f32::MAX, f32::MIN), |(a, b), r| {
                        let f = tab[(r - lo) as usize];
                        (a.min(f), b.max(f))
                    });
                }
                let x0 = sink.base_x.wrapping_add(4 * gx as i32) as f32;
                let z0 = sink.base_z.wrapping_add(4 * gz as i32) as f32;
                for (si, list) in placed.iter().enumerate() {
                    near[si].clear();
                    let m = SCATTER_CAP as f64;
                    for (pi, cp) in list.iter().enumerate() {
                        if cp.reaches(x0 as f64 - m, z0 as f64 - m, x0 as f64 + 4.0 + m, z0 as f64 + 4.0 + m, r_first as f64 - m, r_last as f64 + 1.0 + m) {
                            near[si].push(pi);
                        }
                    }
                    scatter_iv[si] = if near[si].is_empty() { (-SCATTER_CAP, -SCATTER_CAP) } else { (-SCATTER_CAP, SCATTER_CAP) };
                }
                let cb = CellBounds { x: (x0, x0 + 3.0), row: (r_first as f32, r_last as f32), z: (z0, z0 + 3.0), noise: &noise_iv, fade: &fade_iv, scatter: &scatter_iv };
                if skip && g.bounds(&cb, &mut scratch).1 <= SKIP_BELOW {
                    continue;
                }
                for kk in 0..4 {
                    for i in 0..4 {
                        px[kk * 4 + i] = x0 + i as f32;
                        pz[kk * 4 + i] = z0 + kk as f32;
                    }
                }
                for row in r_first..=r_last {
                    let wy = W[(row - row0 - 4 * gy as i32) as usize];
                    for (li, k) in corners.iter().enumerate() {
                        for (kk, &wz) in W.iter().enumerate() {
                            for (i, &wx) in W.iter().enumerate() {
                                noise_lanes[li][kk * 4 + i] = lerp3(k, wx, wz, wy);
                            }
                        }
                    }
                    for (fi, tab) in fade_tab.iter().enumerate() {
                        fade_now[fi] = tab[(row - lo) as usize];
                    }
                    for (si, list) in placed.iter().enumerate() {
                        for l in 0..LANES {
                            scatter_lanes[si][l] = scatter_depth(list, &near[si], px[l] as f64 + 0.5, row as f64 + 0.5, pz[l] as f64 + 0.5);
                        }
                    }
                    g.run(&mut regs, &Lanes { x: &px, z: &pz, row: row as f32, noise: &noise_lanes, fade: &fade_now, scatter: &scatter_lanes }, &mut field);
                    for kk in 0..4 {
                        for i in 0..4 {
                            if field[kk * 4 + i] > 0.0 {
                                cell(sink, 4 * gx as i32 + i as i32, 4 * gz as i32 + kk as i32, row);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The field of a cave graph (or of one of its nodes, `target`) at exact positions: the World Studio's thumbnails. `(x, row, z)` of the point
/// `(i, j)` is `origin + i * du + j * dv`, row-major.
#[allow(clippy::too_many_arguments)]
pub fn graph_slice(seed: u64, idx: usize, g: &Graph, target: Option<u16>, origin: [f64; 3], du: [f64; 3], dv: [f64; 3], w: usize, h: usize, rows: (i32, i32)) -> Vec<f32> {
    let Some(prog) = CaveGraph::new(g, target) else { return Vec::new() };
    let preps = prog.preps(seed, idx);
    // (the stamps near the slice)
    let sets = prog.scatter_sets(seed, idx);
    let corner = |a: f64, b: f64| [0, 1, 2].map(|k| origin[k] + a * du[k] + b * dv[k]);
    let cs = [corner(0.0, 0.0), corner(w as f64, 0.0), corner(0.0, h as f64), corner(w as f64, h as f64)];
    let fold = |k: usize| cs.iter().fold((f64::MAX, f64::MIN), |(a, b), c| (a.min(c[k]), b.max(c[k])));
    let (bx, bz) = (fold(0), fold(2));
    let placed: Vec<Vec<CavePlacement<'_>>> = sets.iter().map(|s| s.as_ref().map(|s| s.cave_placements(rows.0, rows.1, [bx.0 - 16.0, bz.0 - 16.0, bx.1 + 16.0, bz.1 + 16.0])).unwrap_or_default()).collect();
    let all: Vec<Vec<usize>> = placed.iter().map(|l| (0..l.len()).collect()).collect();
    let mut regs: Vec<Reg> = vec![[0.0; LANES]; prog.ops.len().max(1)];
    let mut out = Vec::with_capacity(w * h);
    let total = w * h;
    let mut at = 0;
    while at < total {
        let n = (total - at).min(LANES);
        let (mut px, mut pz, mut py) = ([0f32; LANES], [0f32; LANES], [0f64; LANES]);
        let mut noise: Vec<Reg> = vec![[0.0; LANES]; preps.len()];
        let mut fade: Vec<Reg> = vec![[0.0; LANES]; prog.fade_count()];
        let mut scat: Vec<Reg> = vec![[-SCATTER_CAP; LANES]; placed.len()];
        for l in 0..n {
            let (i, j) = ((at + l) % w, (at + l) / w);
            let (a, b) = (i as f64, j as f64);
            let (x, y, z) = (origin[0] + a * du[0] + b * dv[0], origin[1] + a * du[1] + b * dv[1], origin[2] + a * du[2] + b * dv[2]);
            px[l] = x as f32;
            pz[l] = z as f32;
            py[l] = y;
            for (ni, p) in preps.iter().enumerate() {
                noise[ni][l] = raw_noise_node(p, x, y, z);
            }
            for (fi, f) in fade.iter_mut().enumerate() {
                f[l] = prog.fade_at(fi, y);
            }
            for (si, list) in placed.iter().enumerate() {
                scat[si][l] = scatter_depth(list, &all[si], x, y, z);
            }
        }
        // (the row is per lane here: run one lane at a time when the slice is not flat in y)
        let flat = py[..n].iter().all(|&y| y == py[0]);
        if flat {
            let fnow: Vec<f32> = fade.iter().map(|f| f[0]).collect();
            let mut field = [0f32; LANES];
            prog.run(&mut regs, &Lanes { x: &px, z: &pz, row: py[0] as f32, noise: &noise, fade: &fnow, scatter: &scat }, &mut field);
            out.extend_from_slice(&field[..n]);
        } else {
            for l in 0..n {
                let one: Vec<Reg> = noise.iter().map(|r| [r[l]; LANES]).collect();
                let fnow: Vec<f32> = fade.iter().map(|f| f[l]).collect();
                let sone: Vec<Reg> = scat.iter().map(|r| [r[l]; LANES]).collect();
                let mut field = [0f32; LANES];
                prog.run(&mut regs, &Lanes { x: &[px[l]; LANES], z: &[pz[l]; LANES], row: py[l] as f32, noise: &one, fade: &fnow, scatter: &sone }, &mut field);
                out.push(field[0]);
            }
        }
        at += n;
    }
    out
}

/// How deep the point lies inside the nearest stamp of `list` (only the placements `which`), in blocks, clamped to `+-SCATTER_CAP`
/// (negative = outside every stamp).
fn scatter_depth(list: &[CavePlacement<'_>], which: &[usize], x: f64, y: f64, z: f64) -> f32 {
    let mut best = -SCATTER_CAP;
    for &i in which {
        let d = (-list[i].sd(x, y, z) as f32).min(SCATTER_CAP);
        if d > best {
            best = d;
        }
    }
    best
}
