//! SOD-12 (docs/research/SODIUM_PLAN.md): what a section costs to mesh, guessed from its block ids before it is meshed. A measurement tool and a
//! recorded negative result, not part of the game: the cost estimator was built, fitted and tried as the scheduler of `mesh_ahead` and did not pay
//! (the one pass over a section's ids costs the main thread more than the choices it informs save; section 5.3 of the plan), so only the tests
//! build it. The model is kept so the claim can be checked again.
//!
//! A section's compile time is the sum over its blocks: an air cell costs a table lookup, a buried solid cell its six face tests, a cell on a
//! surface the face, light and ambient-occlusion work, and fluids, plants and leaves, and the shaped blocks (stairs, fences, ...) each their own
//! more expensive path. One pass over the 4096 ids counts the cells of five classes (air, solid cube, fluid, foliage, other) and the cells beside
//! an air cell along x and along y (the exposed-surface proxy); [`estimate`] is a linear model of those counts, fitted to the bench's timings
//! (`cost_model_fit` in the tests below prints the fit and its error against a per-kind mean).

#![allow(dead_code)]

use crate::block_render_table as table;
use mc_core::chunk::Section;
use std::sync::OnceLock;

/// The kind a section is guessed to be (by the class that costs most in it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// No block: the compile only scans it (15-30 us), cheaper than copying the world for a worker.
    Empty,
    /// Mostly solid cubes (terrain, buildings).
    Solid,
    /// Water or lava is the main cost.
    Fluid,
    /// Leaves, plants, vines, crops, and the shaped blocks.
    Foliage,
}

/// The guess for one section.
#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub kind: Kind,
    /// Microseconds of one worker's compile (a ranking, not a promise).
    pub micros: u32,
}

const AIR: u8 = 0;
const SOLID: u8 = 1;
const FLUID: u8 = 2;
const FOLIAGE: u8 = 3;
const OTHER: u8 = 4;

/// The class of each block id below 256 (ids above, which only an unregistered block can have, count as `OTHER`).
fn classes() -> &'static [u8; 256] {
    static T: OnceLock<[u8; 256]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [OTHER; 256];
        t[0] = AIR;
        for (id, c) in t.iter_mut().enumerate().skip(1) {
            if let Some(b) = table::by_id(id as i32) {
                *c = match b.render_type {
                    4 => FLUID,
                    // cross plants, crops, stems, vines; leaves (cubes that do not cull)
                    1 | 6 | 19 | 20 => FOLIAGE,
                    0 if id == 18 || id == 161 => FOLIAGE,
                    0 if b.is_cube && b.solid_render => SOLID,
                    _ => OTHER,
                };
            }
        }
        t
    })
}

/// The features the model reads: cells per class, and the exposed-surface proxies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Features {
    pub count: [u32; 5],
    /// Cells whose neighbour along x (inside the section) differs in being air.
    pub edges_x: u32,
    /// Cells whose neighbour above (inside the section) differs in being air.
    pub edges_y: u32,
}

/// The counts of a section's block ids (the high id nibbles, which no registered block uses, are not read).
pub fn features(sec: &Section) -> Option<Features> {
    if sec.blocks.len() != 4096 {
        return None;
    }
    let cls = classes();
    let blocks: &[u8; 4096] = sec.blocks[..].try_into().ok()?;
    let mut f = Features::default();
    // a histogram of the ids in four lanes (one lane would wait on its own stores), then the classes
    let mut hist = [[0u32; 256]; 4];
    for quad in blocks.as_chunks::<4>().0 {
        for (lane, &b) in quad.iter().enumerate() {
            hist[lane][b as usize] += 1;
        }
    }
    for (id, &c) in cls.iter().enumerate() {
        f.count[c as usize] += hist[0][id] + hist[1][id] + hist[2][id] + hist[3][id];
    }
    // the neighbours differing in being air (air is the id 0), across the rows' ends too: a proxy, and both loops vectorise
    f.edges_x = blocks[1..].iter().zip(&blocks[..4095]).map(|(&a, &b)| ((a == 0) != (b == 0)) as u32).sum();
    f.edges_y = blocks[256..].iter().zip(&blocks[..4096 - 256]).map(|(&a, &b)| ((a == 0) != (b == 0)) as u32).sum();
    Some(f)
}

/// The fitted model: microseconds = the sum of the weights times the features (`cost_model_fit`, 8 877 sections of the bench worlds: R2 0.946, mean
/// relative error 12.5 %; the mean of each dominant class gets R2 0.197, 58 %). Per cell of a class, and per cell beside an air cell along x and y.
const W_COUNT: [f64; 5] = [-0.01244, 0.12742, 0.22503, 0.47356, 0.89176];
const W_EDGE_X: f64 = 0.87097;
const W_EDGE_Y: f64 = 0.23608;

/// The guess for the section `sec` (the section is there; a section that is not there draws nothing and is not asked about).
pub fn estimate(sec: &Section) -> Estimate {
    let Some(f) = features(sec) else {
        // (arrays the mesher would panic on: the inline compile raises it, as without the layer)
        return Estimate { kind: Kind::Solid, micros: 700 };
    };
    estimate_of(&f)
}

pub fn estimate_of(f: &Features) -> Estimate {
    if f.count[AIR as usize] == 4096 {
        return Estimate { kind: Kind::Empty, micros: 20 };
    }
    let cost: [f64; 5] = std::array::from_fn(|c| W_COUNT[c] * f.count[c] as f64);
    let surface = W_EDGE_X * f.edges_x as f64 + W_EDGE_Y * f.edges_y as f64;
    let us = cost.iter().sum::<f64>() + surface;
    // the kind is the part that costs most: the solid cells and the surface, the fluids, or the plants and shaped blocks
    let (solid, fluid, foliage) = (cost[SOLID as usize] + surface, cost[FLUID as usize], cost[FOLIAGE as usize] + cost[OTHER as usize]);
    let kind = if fluid > solid && fluid > foliage {
        Kind::Fluid
    } else if foliage > solid {
        Kind::Foliage
    } else {
        Kind::Solid
    };
    Estimate { kind, micros: us.max(20.0).round() as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solves `a x = b` (Gaussian elimination with partial pivoting; `a` is n x n).
    #[allow(clippy::needless_range_loop)]
    fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
        let n = b.len();
        for i in 0..n {
            let p = (i..n).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs())).unwrap();
            a.swap(i, p);
            b.swap(i, p);
            for r in i + 1..n {
                let f = a[r][i] / a[i][i];
                for c in i..n {
                    a[r][c] -= f * a[i][c];
                }
                b[r] -= f * b[i];
            }
        }
        let mut x = vec![0.0; n];
        for i in (0..n).rev() {
            let s: f64 = (i + 1..n).map(|c| a[i][c] * x[c]).sum();
            x[i] = (b[i] - s) / a[i][i];
        }
        x
    }

    /// `MC_MESH_BENCH=1 cargo test --release -p client --features client/perf-layer cost_model_fit -- --nocapture`: compiles every section of the bench worlds
    /// (the fastest of three runs), fits the model of [`estimate`] by least squares, and prints the weights to bake in and the error of the
    /// model against the mean of each kind.
    #[test]
    fn cost_model_fit() {
        if std::env::var("MC_MESH_BENCH").is_err() {
            return;
        }
        let Some((atlas, colors)) = crate::mesh_bench::resources() else {
            eprintln!("no client jar: skipped");
            return;
        };
        // (features, microseconds)
        let mut rows: Vec<(Features, f64)> = Vec::new();
        let (mut feat_secs, mut feat_n) = (0.0f64, 0usize);
        for w in crate::mesh_bench::bench_worlds(8, 8) {
            for &key in &w.keys {
                let Some(sec) = w.chunks.get(&(key.0, key.2)).and_then(|c| c.sections[key.1 as usize].as_ref()) else { continue };
                let Some(f) = features(sec) else { continue };
                if f.count[AIR as usize] == 4096 {
                    continue;
                }
                let t = std::time::Instant::now();
                for _ in 0..8 {
                    std::hint::black_box(features(sec));
                }
                feat_secs += t.elapsed().as_secs_f64();
                feat_n += 8;
                let mut best = f64::MAX;
                for _ in 0..3 {
                    let t = std::time::Instant::now();
                    std::hint::black_box(crate::render_world::compile_chunk(&w.chunks, &atlas, &colors, true, 2, true, key));
                    best = best.min(t.elapsed().as_secs_f64() * 1e6);
                }
                rows.push((f, best));
            }
            eprintln!("[cost_model_fit] {}: {} rows so far", w.name, rows.len());
        }
        eprintln!("[cost_model_fit] features() takes {:.2} us a section", feat_secs * 1e6 / feat_n as f64);
        let vec_of = |f: &Features| -> Vec<f64> { f.count.iter().map(|&c| c as f64).chain([f.edges_x as f64, f.edges_y as f64]).collect() };
        let n = 7;
        let mut ata = vec![vec![0.0; n]; n];
        let mut atb = vec![0.0; n];
        for (f, t) in &rows {
            let v = vec_of(f);
            for i in 0..n {
                for j in 0..n {
                    ata[i][j] += v[i] * v[j];
                }
                atb[i] += v[i] * t;
            }
        }
        for (i, row) in ata.iter_mut().enumerate() {
            row[i] += 1e-3;
        }
        let w = solve(ata, atb);
        eprintln!("[cost_model_fit] weights (us per cell): air {:.5} solid {:.5} fluid {:.5} foliage {:.5} other {:.5} edge_x {:.5} edge_y {:.5}", w[0], w[1], w[2], w[3], w[4], w[5], w[6]);
        let predict = |f: &Features| vec_of(f).iter().zip(&w).map(|(a, b)| a * b).sum::<f64>().max(15.0);
        let mean_t = rows.iter().map(|r| r.1).sum::<f64>() / rows.len() as f64;
        let (mut ss_res, mut ss_tot, mut rel) = (0.0, 0.0, 0.0);
        for (f, t) in &rows {
            let p = predict(f);
            ss_res += (p - t) * (p - t);
            ss_tot += (t - mean_t) * (t - mean_t);
            rel += (p - t).abs() / t;
        }
        eprintln!("[cost_model_fit] {} sections: R2 {:.3}, mean relative error {:.1} %", rows.len(), 1.0 - ss_res / ss_tot, 100.0 * rel / rows.len() as f64);
        // against the mean of each dominant class
        let dom = |f: &Features| (1..5).max_by_key(|&c| f.count[c]).unwrap();
        let mut sums = [(0.0, 0usize); 5];
        for (f, t) in &rows {
            let d = dom(f);
            sums[d].0 += t;
            sums[d].1 += 1;
        }
        let (mut ss_k, mut rel_k) = (0.0, 0.0);
        for (f, t) in &rows {
            let d = dom(f);
            let p = sums[d].0 / sums[d].1 as f64;
            ss_k += (p - t) * (p - t);
            rel_k += (p - t).abs() / t;
        }
        eprintln!("[cost_model_fit] per-dominant-class mean: R2 {:.3}, mean relative error {:.1} % (means {:?})", 1.0 - ss_k / ss_tot, 100.0 * rel_k / rows.len() as f64, sums.map(|s| if s.1 > 0 { (s.0 / s.1 as f64).round() } else { 0.0 }));
        let mut sorted: Vec<f64> = rows.iter().map(|r| r.1).collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        eprintln!("[cost_model_fit] time quantiles us: p10 {:.0} p50 {:.0} p90 {:.0} max {:.0}", sorted[sorted.len() / 10], sorted[sorted.len() / 2], sorted[sorted.len() * 9 / 10], sorted[sorted.len() - 1]);
    }
}
