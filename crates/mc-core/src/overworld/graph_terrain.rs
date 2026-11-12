//! Terrain node graphs (WG-T2): a custom biome's `graph` compiled once into a flat register program that is run over the columns of a chunk's
//! density grid. The program holds one register (a vector over the columns) per node in evaluation order; no allocation per node, no dynamic
//! dispatch per column. The nodes that wrap a classic shaping term (`rise`, `peak`, `terrace` in classic mode, `cliff`, the noise shapes) call
//! the same arithmetic in the same order as `Shaping::apply_terms`, so `Graph::from_shaping` generates the same chunks bit for bit.
//!
//! The output is, per column, the biome's height offset in blocks (before the share weighting), the shortfall of a peak height, the noise
//! damping and the overhang; `Shaping::apply_terms` weights them by the biome's share exactly like the classic terms.

use super::regions::RegionCol;
use super::shaping::{salt, terrace, Octaves, PEAK_LIFT, PEAK_REACH};
use mc_worldgen_config::{CurveInput, Graph, HeightCurve, InteriorRise, NodeKind};

enum Op {
    Height,
    Roughness,
    Dist,
    /// WG-REGION: the ocean distance (the cap, used when the context carries no field: the Studio's thumbnails read half of it).
    Ocean(f64),
    /// WG-REGION: a region field (index into `RegionField::ALL`) of the region definition `.1` (0 = any).
    Region(usize, u32),
    /// WG-VOLC: the volcano cone of the region the column lies in (blocks above the ground, in the stretched world like a rise).
    Cone(Box<mc_worldgen_config::ConeSpec>),
    Pos(bool),
    Const(f64),
    /// A normalised noise (index into the noises), shape 0 plain / 1 ridged / 2 billow, amplitude.
    Noise(usize, u8, f64),
    Cells(u64, f64),
    Curve(usize, HeightCurve),
    Terrace(usize, f64, f64, bool),
    Cliff(usize, f64, f64, f64),
    Remap(usize, [f64; 4], bool),
    Abs(usize),
    Ridge(usize),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Min(usize, usize),
    Max(usize, usize),
    Mix(usize, usize, usize),
    HeightMask(usize, f64, f64, f64),
    SlopeMask(usize, f64, f64, f64),
    Threshold(usize, f64, f64),
    Rise { dist: usize, crags: Option<usize>, r: Box<InteriorRise>, crag_amp: f64, crag_ridged: bool },
    Peak(usize, f64, bool),
    /// WG-T3: the scatter set `.1` (index into `scatters`), gated by the optional mask register.
    Scatter(Option<usize>, usize),
}

/// A compiled terrain graph of one biome.
pub(super) struct TerrainGraph {
    ops: Vec<Op>,
    noises: Vec<Octaves>,
    scatters: Vec<mc_worldgen_config::stamps::ScatterSet>,
    height: usize,
    gap: Option<usize>,
    damp: Option<usize>,
    over: Option<usize>,
    absolute: bool,
    /// Some node is a slope mask: the program runs on a grid one column wider on every side (see [`TerrainGraph::run`]).
    has_slope: bool,
    /// The y warp (a classic y height curve) the output node holds.
    pub(super) y_curve: Option<HeightCurve>,
}

/// What a graph gives per column of the grid.
pub(super) struct GraphOut {
    /// The height offset in blocks.
    pub(super) offset: Vec<f64>,
    pub(super) gap: Vec<f64>,
    pub(super) damp: Vec<f64>,
    pub(super) over: Vec<f64>,
}

/// The columns a graph runs over (all slices have one entry per column, index `i * sz + j`).
pub(super) struct ColumnCtx<'a> {
    pub h0: &'a [f64],
    pub v: &'a [f64],
    pub stretch: &'a [f64],
    /// Interior distance per column (blocks) and the own noise biome id of each (empty without an interior field).
    pub dist: &'a [f32],
    pub own: &'a [i32],
    /// WG-REGION: the ocean distance per column (blocks) and the region fields per column; empty = not computed (the graph reads neutral numbers).
    pub ocean: &'a [f32],
    pub regions: &'a [RegionCol],
    pub biome: usize,
    /// The grid origin in noise cells and its size.
    pub x: i32,
    pub z: i32,
    pub sx: usize,
    pub sz: usize,
    pub sea: f64,
    /// Blocks between two columns (4 in the generator; the Studio's thumbnails use wider steps).
    pub spacing: f64,
}

#[inline]
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Voronoi distance (0 at a cell's feature point, about 1 at its border) at a world position, cell size `scale` blocks. A pure hash of the cell.
fn cells_at(seed: u64, x: f64, z: f64, scale: f64) -> f64 {
    let (fx, fz) = (x / scale, z / scale);
    let (ix, iz) = (fx.floor(), fz.floor());
    let mut best = f64::MAX;
    for dz in -1..=1 {
        for dx in -1..=1 {
            let (cx, cz) = (ix as i64 + dx, iz as i64 + dz);
            let h = mix64(mix64(seed ^ (cx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ (cz as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
            let (jx, jz) = ((h >> 11) as f64 / (1u64 << 53) as f64, (mix64(h) >> 11) as f64 / (1u64 << 53) as f64);
            let (px, pz) = (cx as f64 + jx, cz as f64 + jz);
            let d = (px - fx) * (px - fx) + (pz - fz) * (pz - fz);
            best = best.min(d);
        }
    }
    best.sqrt().min(1.0)
}

impl TerrainGraph {
    /// Compiles the graph of biome `biome` (`None` for a graph that does not compile; a validated graph always does).
    pub(super) fn new(g: &Graph, biome: i32, seed: i64) -> Option<Self> {
        let order = g.eval_order().ok()?;
        let mut reg_of = std::collections::BTreeMap::new();
        let mut ops: Vec<Op> = Vec::new();
        let mut noises: Vec<Octaves> = Vec::new();
        let mut scatters: Vec<mc_worldgen_config::stamps::ScatterSet> = Vec::new();
        let (mut height, mut gap, mut damp, mut over) = (None, None, None, None);
        let mut absolute = false;
        let mut y_curve = None;
        for &i in &order {
            let n = &g.nodes[i];
            let r = |name: &str| -> Option<usize> { n.inputs.get(name).and_then(|id| reg_of.get(id)).copied() };
            let p = |k: &str| n.param(k);
            // (f32-valued parameters go through f32 like the classic fields do)
            let pf = |k: &str| n.param(k) as f32 as f64;
            let id = n.id;
            let op = match n.kind {
                NodeKind::BiomeHeight => Op::Height,
                NodeKind::BiomeRoughness => Op::Roughness,
                NodeKind::InteriorDistance => Op::Dist,
                NodeKind::OceanDistance => Op::Ocean(p("cap")),
                NodeKind::RegionField => Op::Region((p("field") as usize).min(4), p("region") as u32),
                NodeKind::Cone => Op::Cone(Box::new(mc_worldgen_config::ConeSpec {
                    region: p("region") as u32,
                    radius: [p("radius_lo") as f32, p("radius_hi") as f32],
                    height: [p("height_lo") as f32, p("height_hi") as f32],
                    profile: p("profile") as f32,
                    crater_radius: p("crater_radius") as f32,
                    crater_depth: p("crater_depth") as f32,
                    gullies: p("gullies") as u32,
                    gully_depth: p("gully_depth") as f32,
                    roughness: p("roughness") as f32,
                })),
                NodeKind::Position => Op::Pos(p("axis") == 0.0),
                NodeKind::Constant => Op::Const(p("value")),
                NodeKind::Noise => {
                    let term = n.opt("seed").map_or(1000 + id as i64, |s| s as i64);
                    let o = Octaves::new(seed, salt(biome, term), p("scale") as f32, p("octaves") as i32);
                    // WG-PRESETS-C: an optional domain warp (absent on every node made before it: the same noise as ever)
                    let o = match n.opt("warp") {
                        Some(w) if w > 0.0 => o.warped(seed, salt(biome, term), p("scale") as f32, w),
                        _ => o,
                    };
                    noises.push(o);
                    Op::Noise(noises.len() - 1, p("shape") as u8, pf("amplitude"))
                }
                NodeKind::Cells => {
                    let term = n.opt("seed").map_or(1000 + id as i64, |s| s as i64);
                    Op::Cells(mix64(seed as u64 ^ (salt(biome, term) as u64).wrapping_mul(0x1F3D_5B79_A7C3_E1D5)), p("scale"))
                }
                NodeKind::Curve => Op::Curve(r("in")?, HeightCurve { input: CurveInput::Noise, scale: 0.0, octaves: 0, points: n.curve.clone(), smooth: p("smooth") == 1.0 }),
                NodeKind::Terrace => Op::Terrace(r("in")?, pf("step"), pf("smoothness"), p("world") == 1.0),
                NodeKind::Cliff => Op::Cliff(r("in")?, pf("threshold"), pf("height"), pf("sharpness")),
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
                NodeKind::SlopeMask => Op::SlopeMask(r("in")?, p("lo"), p("hi"), p("softness")),
                NodeKind::NoiseMask => Op::Threshold(r("in")?, p("threshold"), p("softness")),
                NodeKind::Rise => {
                    let easing = mc_worldgen_config::Easing::ALL.get(p("easing") as usize).copied().unwrap_or_default();
                    let mut ir = InteriorRise::new(p("start") as f32, p("full") as f32, p("height") as f32);
                    ir.easing = easing;
                    ir.curve = n.curve.clone();
                    let s = p("sharpness") as f32;
                    ir.sharpness = (s > 0.0).then_some(s);
                    Op::Rise { dist: r("dist")?, crags: r("crags"), r: Box::new(ir), crag_amp: pf("crag_amp"), crag_ridged: p("crag_ridged") == 1.0 }
                }
                NodeKind::Peak => Op::Peak(r("in")?, p("y"), p("out") == 1.0),
                NodeKind::Scatter => match mc_worldgen_config::stamps::ScatterSet::new(seed as u64, biome as u64, 1000 + id as u32 * 8, &n.stamps, mc_worldgen_config::stamps::Want::Height) {
                    Some(set) => {
                        scatters.push(set);
                        Op::Scatter(r("mask"), scatters.len() - 1)
                    }
                    // (no stamp of the node is in the library: it adds nothing)
                    None => Op::Const(0.0),
                },
                NodeKind::OutGround => {
                    height = Some(r("height")?);
                    gap = r("gap");
                    damp = r("damp");
                    over = r("overhang");
                    absolute = p("mode") == 1.0;
                    if !n.curve.is_empty() {
                        y_curve = Some(HeightCurve { input: CurveInput::Y, scale: 0.0, octaves: 0, points: n.curve.clone(), smooth: p("warp_smooth") == 1.0 });
                    }
                    continue;
                }
                // a cave node in a terrain graph: does not compile
                NodeKind::Noise3 | NodeKind::FadeY | NodeKind::OutAir => return None,
            };
            reg_of.insert(id, ops.len());
            ops.push(op);
        }
        let has_slope = ops.iter().any(|o| matches!(o, Op::SlopeMask(..)));
        Some(Self { ops, noises, scatters, height: height?, gap, damp, over, absolute, has_slope, y_curve })
    }

    /// Runs the program over the columns. A slope mask reads the columns next to a column, which at the border of the grid lie outside it (and
    /// are the next chunk's), so such a program runs on a grid one column wider on every side and the answer is cropped: a column's slope is
    /// then the same whichever chunk makes it. (A slope mask only reads position-based values, which the validator checks, so the context of the
    /// extra columns, a copy of their neighbours', is never used.)
    pub(super) fn run(&self, c: &ColumnCtx) -> GraphOut {
        if !self.has_slope {
            return self.run_grid(c);
        }
        let (ew, eh) = (c.sx + 2, c.sz + 2);
        let at = |k: usize| -> usize {
            let (i, j) = ((k / eh) as i32 - 1, (k % eh) as i32 - 1);
            (i.clamp(0, c.sx as i32 - 1) as usize) * c.sz + j.clamp(0, c.sz as i32 - 1) as usize
        };
        let pad = |src: &[f64]| -> Vec<f64> { (0..ew * eh).map(|k| src[at(k)]).collect() };
        let (h0, v, stretch) = (pad(c.h0), pad(c.v), pad(c.stretch));
        let dist: Vec<f32> = if c.dist.is_empty() { Vec::new() } else { (0..ew * eh).map(|k| c.dist[at(k)]).collect() };
        let own: Vec<i32> = if c.own.is_empty() { Vec::new() } else { (0..ew * eh).map(|k| c.own[at(k)]).collect() };
        let ocean: Vec<f32> = if c.ocean.is_empty() { Vec::new() } else { (0..ew * eh).map(|k| c.ocean[at(k)]).collect() };
        let regions: Vec<RegionCol> = if c.regions.is_empty() { Vec::new() } else { (0..ew * eh).map(|k| c.regions[at(k)]).collect() };
        let ext = ColumnCtx { h0: &h0, v: &v, stretch: &stretch, dist: &dist, own: &own, ocean: &ocean, regions: &regions, biome: c.biome, x: c.x - 1, z: c.z - 1, sx: ew, sz: eh, sea: c.sea, spacing: c.spacing };
        let out = self.run_grid(&ext);
        let crop = |src: &[f64]| -> Vec<f64> { (0..c.sx * c.sz).map(|k| src[((k / c.sz) + 1) * eh + (k % c.sz) + 1]).collect() };
        GraphOut { offset: crop(&out.offset), gap: crop(&out.gap), damp: crop(&out.damp), over: crop(&out.over) }
    }

    fn run_grid(&self, c: &ColumnCtx) -> GraphOut {
        let n = c.sx * c.sz;
        let grids: Vec<Vec<f64>> = self.noises.iter().map(|o| o.grid(c.x, c.z, c.sx as i32, c.sz as i32, c.spacing)).collect();
        let mut regs = vec![0f64; self.ops.len() * n];
        for (k, op) in self.ops.iter().enumerate() {
            let (done, rest) = regs.split_at_mut(k * n);
            let dst = &mut rest[..n];
            let a = |r: usize| &done[r * n..(r + 1) * n];
            match op {
                Op::Height => dst.copy_from_slice(c.h0),
                Op::Roughness => dst.copy_from_slice(c.v),
                Op::Dist => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        *d = if c.dist.is_empty() || c.own.get(i).is_none_or(|&b| b.clamp(0, 255) as usize != c.biome) { 0.0 } else { c.dist[i] as f64 };
                    }
                }
                Op::Ocean(cap) => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        *d = c.ocean.get(i).map_or(*cap * 0.5, |&v| v as f64);
                    }
                }
                Op::Region(field, def) => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        *d = c.regions.get(i).map_or(mc_worldgen_config::RegionField::ALL[*field].outside(), |r| r.field(*field, *def)) as f64;
                    }
                }
                Op::Cone(spec) => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        let rc = c.regions.get(i).filter(|r| r.def >= 0 && (spec.region == 0 || r.def + 1 == spec.region as i16));
                        *d = match rc {
                            None => 0.0,
                            Some(r) => {
                                let real = spec.geom(r.u, r.key).offset(f64::from(r.rel[0]), f64::from(r.rel[1]));
                                if real <= 0.0 {
                                    0.0
                                } else {
                                    // (the height is real blocks: through the stretched world and back, as the interior rise does)
                                    let (h0, s) = (c.h0[i], c.stretch[i]);
                                    let real_top = if h0 > c.sea { c.sea + (h0 - c.sea) * s } else { h0 } + real;
                                    let new_h = if real_top > c.sea { c.sea + (real_top - c.sea) / s } else { real_top };
                                    new_h - h0
                                }
                            }
                        };
                    }
                }
                Op::Pos(is_x) => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        let (ci, cj) = ((i / c.sz) as i32, (i % c.sz) as i32);
                        *d = if *is_x { (c.x + ci) as f64 * c.spacing } else { (c.z + cj) as f64 * c.spacing };
                    }
                }
                Op::Const(v) => dst.fill(*v),
                Op::Noise(idx, shape, amp) => {
                    let g = &grids[*idx];
                    for (d, &v) in dst.iter_mut().zip(g.iter()) {
                        *d = match shape {
                            1 => {
                                let r = 1.0 - v.abs();
                                *amp * r * r
                            }
                            2 => *amp * v.abs(),
                            _ => *amp * v,
                        };
                    }
                }
                Op::Cells(s, scale) => {
                    for (i, d) in dst.iter_mut().enumerate() {
                        let (ci, cj) = ((i / c.sz) as i32, (i % c.sz) as i32);
                        *d = cells_at(*s, (c.x + ci) as f64 * c.spacing, (c.z + cj) as f64 * c.spacing, *scale);
                    }
                }
                Op::Curve(x, hc) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        *d = hc.eval(v);
                    }
                }
                Op::Terrace(x, step, smoothness, world) => {
                    for (i, (d, &o)) in dst.iter_mut().zip(a(*x)).enumerate() {
                        *d = if *world {
                            let (h0, s) = (c.h0[i], c.stretch[i]);
                            let up = |h: f64| if h > c.sea { c.sea + (h - c.sea) * s } else { h };
                            let down = |p: f64| if p > c.sea { c.sea + (p - c.sea) / s } else { p };
                            down(terrace(up(h0 + o), *step, *smoothness)) - h0
                        } else {
                            terrace(o, *step, *smoothness)
                        };
                    }
                }
                Op::Cliff(x, threshold, height, sharpness) => {
                    let band = 0.5 - 0.49 * *sharpness;
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        let t = (((v + 1.0) * 0.5 - *threshold) / band + 0.5).clamp(0.0, 1.0);
                        *d = *height * t * t * (3.0 - 2.0 * t);
                    }
                }
                Op::Remap(x, [il, ih, ol, oh], clamp) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        let span = ih - il;
                        let mut t = if span.abs() < 1e-12 { 0.0 } else { (v - il) / span };
                        if *clamp {
                            t = t.clamp(0.0, 1.0);
                        }
                        *d = ol + (oh - ol) * t;
                    }
                }
                Op::Abs(x) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        *d = v.abs();
                    }
                }
                Op::Ridge(x) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        *d = 1.0 - (2.0 * v - 1.0).abs();
                    }
                }
                Op::Add(x, y) => bin(dst, a(*x), a(*y), |p, q| p + q),
                Op::Sub(x, y) => bin(dst, a(*x), a(*y), |p, q| p - q),
                Op::Mul(x, y) => bin(dst, a(*x), a(*y), |p, q| p * q),
                Op::Min(x, y) => bin(dst, a(*x), a(*y), f64::min),
                Op::Max(x, y) => bin(dst, a(*x), a(*y), f64::max),
                Op::Mix(x, y, m) => {
                    let (xa, ya, ma) = (a(*x), a(*y), a(*m));
                    for i in 0..n {
                        dst[i] = xa[i] + (ya[i] - xa[i]) * ma[i].clamp(0.0, 1.0);
                    }
                }
                Op::HeightMask(x, lo, hi, fall) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        *d = range_mask(v, *lo, *hi, *fall);
                    }
                }
                Op::SlopeMask(x, lo, hi, soft) => {
                    let src = a(*x);
                    let at = |i: i32, j: i32| src[(i.clamp(0, c.sx as i32 - 1) as usize) * c.sz + j.clamp(0, c.sz as i32 - 1) as usize];
                    for (idx, d) in dst.iter_mut().enumerate() {
                        let (i, j) = ((idx / c.sz) as i32, (idx % c.sz) as i32);
                        let (ia, ib) = ((i - 1).max(0), (i + 1).min(c.sx as i32 - 1));
                        let (ja, jb) = ((j - 1).max(0), (j + 1).min(c.sz as i32 - 1));
                        let dx = if ib > ia { (at(ib, j) - at(ia, j)).abs() / ((ib - ia) as f64 * c.spacing) } else { 0.0 };
                        let dz = if jb > ja { (at(i, jb) - at(i, ja)).abs() / ((jb - ja) as f64 * c.spacing) } else { 0.0 };
                        *d = range_mask(dx.max(dz), *lo, *hi, *soft);
                    }
                }
                Op::Threshold(x, thr, soft) => {
                    for (d, &v) in dst.iter_mut().zip(a(*x)) {
                        *d = smooth((v - thr) / soft + 0.5);
                    }
                }
                Op::Rise { dist, crags, r, crag_amp, crag_ridged } => {
                    let da = a(*dist);
                    for i in 0..n {
                        let f = r.factor(da[i]);
                        dst[i] = if f > 0.0 {
                            let mut real = r.height as f64 * f;
                            if let Some(cr) = crags {
                                let nn = a(*cr)[i];
                                real += *crag_amp * f * if *crag_ridged { (1.0 - nn.abs()) * (1.0 - nn.abs()) } else { nn.abs() };
                            }
                            let (h0, s) = (c.h0[i], c.stretch[i]);
                            let real_top = if h0 > c.sea { c.sea + (h0 - c.sea) * s } else { h0 } + real;
                            let new_h = if real_top > c.sea { c.sea + (real_top - c.sea) / s } else { real_top };
                            new_h - h0
                        } else {
                            0.0
                        };
                    }
                }
                Op::Scatter(mask, k) => {
                    self.scatters[*k].heights(c.x as f64 * c.spacing, c.z as f64 * c.spacing, c.sx, c.sz, c.spacing, mask.map(a), dst);
                }
                Op::Peak(x, y, gap) => {
                    for (i, (d, &o)) in dst.iter_mut().zip(a(*x)).enumerate() {
                        let need = *y - (c.h0[i] + o + PEAK_REACH * c.v[i]);
                        *d = if *gap {
                            need.max(0.0)
                        } else if need > 0.0 {
                            o + PEAK_LIFT * need
                        } else {
                            o
                        };
                    }
                }
            }
        }
        let reg = |r: usize| &regs[r * n..(r + 1) * n];
        let offset = if self.absolute { reg(self.height).iter().zip(c.h0).map(|(h, h0)| h - h0).collect() } else { reg(self.height).to_vec() };
        let opt = |r: Option<usize>| r.map_or_else(|| vec![0.0; n], |r| reg(r).to_vec());
        GraphOut { offset, gap: opt(self.gap), damp: opt(self.damp), over: opt(self.over) }
    }

    /// The values of node `target` over the columns (the Studio's thumbnails and eye): runs the program up to and including that node.
    pub(super) fn node_values(g: &Graph, target: u16, biome: i32, seed: i64, c: &ColumnCtx) -> Option<Vec<f64>> {
        // (compile a copy whose output reads the node)
        let mut copy = g.clone();
        let t = copy.node(target)?;
        if t.kind.is_output() {
            return None;
        }
        let out = copy.nodes.iter_mut().find(|n| n.kind.is_output())?;
        out.inputs.clear();
        out.inputs.insert("height".into(), target);
        out.p.insert("mode".into(), 0.0);
        out.curve.clear();
        let prog = Self::new(&copy, biome, seed)?;
        Some(prog.run(c).offset)
    }
}

#[inline]
fn bin(dst: &mut [f64], a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> f64) {
    for ((d, &x), &y) in dst.iter_mut().zip(a).zip(b) {
        *d = f(x, y);
    }
}

/// 1 inside `lo..=hi`, easing (smoothstep) to 0 over `fall` outside.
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

/// The values of a node of a biome's terrain graph over a `w * h` window of the ground plane (the World Studio's thumbnails and its eye):
/// `(i, j)` is the position `(x0 + i * spacing, z0 + j * spacing)` blocks, row-major by j. `target` `None` = the graph's output (the height
/// offset in blocks). The column context is synthetic: the biome's own height and roughness (as the blend gives a column deep inside it), an
/// interior distance of half the graph's cap, no stretch. `None` when the graph does not compile.
#[allow(clippy::too_many_arguments)]
pub fn terrain_graph_preview(cfg: &crate::gen_config::GenConfig, seed: i64, biome: i32, target: Option<u16>, x0: f64, z0: f64, w: usize, h: usize, spacing: f64) -> Option<Vec<f64>> {
    let b = cfg.band_biomes.iter().find(|b| b.id == biome)?;
    let g = b.terrain_graph()?;
    let g = &*g;
    let t = &cfg.terrain;
    let base = b.base_height.unwrap_or(0.1);
    let var = b.height_variation.unwrap_or(0.3);
    let height = (base * t.height_mul - t.height_sub) / t.height_div;
    let center_y = 17.0 / 2.0 + (height as f64 * 17.0 / 16.0) * 4.0;
    let v = (var * t.variation_mul + t.variation_add) as f64;
    let n = w * h;
    let (h0, rough, stretch) = (vec![center_y * 8.0; n], vec![v; n], vec![1.0; n]);
    let cap = g.interior_cap().unwrap_or(0.0);
    let dist = if cap > 0.0 { vec![cap * 0.5; n] } else { Vec::new() };
    let own = vec![biome; n];
    // (the grid origin is in columns of `spacing` blocks; fractional origins round)
    let ctx = ColumnCtx {
        h0: &h0,
        v: &rough,
        stretch: &stretch,
        dist: &dist,
        own: &own,
        ocean: &[],
        regions: &[],
        biome: biome.clamp(0, 255) as usize,
        x: (x0 / spacing).round() as i32,
        z: (z0 / spacing).round() as i32,
        // (the program indexes `i * sz + j`; the caller reads it back as row j, column i)
        sx: w,
        sz: h,
        sea: t.sea_level as f64,
        spacing,
    };
    let out = match target {
        Some(id) => TerrainGraph::node_values(g, id, biome, seed, &ctx)?,
        None => TerrainGraph::new(g, biome, seed)?.run(&ctx).offset,
    };
    // (transpose: the program's index is i * h + j; the window is read as j * w + i)
    Some((0..n).map(|k| out[(k % w) * h + k / w]).collect())
}
