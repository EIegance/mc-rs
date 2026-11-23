//! `noise.rs`'s tests: the branch-free gradients and `add` against the branchy original (PERF.md, round 3).

use super::*;

/// The original branchy implementation (the code before round 3), kept as the oracle for the branch-free one.
mod reference {
    use super::super::ImprovedNoise;

    pub fn grad2(hash: i32, x: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = (1 - ((h & 8) >> 3)) as f64 * x;
        let v = if h < 4 {
            0.0
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    }

    pub fn grad3(hash: i32, x: f64, y: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    }

    fn lerp(delta: f64, min: f64, max: f64) -> f64 {
        min + delta * (max - min)
    }

    fn fade(t: f64) -> f64 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    fn floor(d: f64) -> i32 {
        let i = d as i32;
        if d < i as f64 { i.wrapping_sub(1) } else { i }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        n: &ImprovedNoise,
        values: &mut [f64],
        x: f64,
        y: f64,
        z: f64,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        scale_x: f64,
        scale_y: f64,
        scale_z: f64,
        noise_scale: f64,
    ) {
        let perm = |i: i32| n.permutations[i as usize];
        let mut idx = 0usize;
        if size_y == 1 {
            let amp = 1.0 / noise_scale;
            for ix in 0..size_x {
                let mut dx = x + ix as f64 * scale_x + n.offset_x;
                let fx = floor(dx);
                let px = fx & 0xFF;
                dx -= fx as f64;
                let u = fade(dx);
                for iz in 0..size_z {
                    let mut dz = z + iz as f64 * scale_z + n.offset_z;
                    let fz = floor(dz);
                    let pz = fz & 0xFF;
                    dz -= fz as f64;
                    let w = fade(dz);
                    let a = perm(px);
                    let aa = perm(a) + pz;
                    let b = perm(px + 1);
                    let ba = perm(b) + pz;
                    let l1 = lerp(u, grad2(perm(aa), dx, dz), grad3(perm(ba), dx - 1.0, 0.0, dz));
                    let l2 = lerp(u, grad3(perm(aa + 1), dx, 0.0, dz - 1.0), grad3(perm(ba + 1), dx - 1.0, 0.0, dz - 1.0));
                    values[idx] += lerp(w, l1, l2) * amp;
                    idx += 1;
                }
            }
        } else {
            let amp = 1.0 / noise_scale;
            let mut last_py = -1;
            let (mut l1, mut l2, mut l3, mut l4) = (0.0, 0.0, 0.0, 0.0);
            for ix in 0..size_x {
                let mut dx = x + ix as f64 * scale_x + n.offset_x;
                let fx = floor(dx);
                let px = fx & 0xFF;
                dx -= fx as f64;
                let u = fade(dx);
                for iz in 0..size_z {
                    let mut dz = z + iz as f64 * scale_z + n.offset_z;
                    let fz = floor(dz);
                    let pz = fz & 0xFF;
                    dz -= fz as f64;
                    let w = fade(dz);
                    for iy in 0..size_y {
                        let mut dy = y + iy as f64 * scale_y + n.offset_y;
                        let fy = floor(dy);
                        let py = fy & 0xFF;
                        dy -= fy as f64;
                        let v = fade(dy);
                        if iy == 0 || py != last_py {
                            last_py = py;
                            let a = perm(px) + py;
                            let aa = perm(a) + pz;
                            let ab = perm(a + 1) + pz;
                            let b = perm(px + 1) + py;
                            let ba = perm(b) + pz;
                            let bb = perm(b + 1) + pz;
                            l1 = lerp(u, grad3(perm(aa), dx, dy, dz), grad3(perm(ba), dx - 1.0, dy, dz));
                            l2 = lerp(u, grad3(perm(ab), dx, dy - 1.0, dz), grad3(perm(bb), dx - 1.0, dy - 1.0, dz));
                            l3 = lerp(u, grad3(perm(aa + 1), dx, dy, dz - 1.0), grad3(perm(ba + 1), dx - 1.0, dy, dz - 1.0));
                            l4 = lerp(
                                u,
                                grad3(perm(ab + 1), dx, dy - 1.0, dz - 1.0),
                                grad3(perm(bb + 1), dx - 1.0, dy - 1.0, dz - 1.0),
                            );
                        }
                        let m1 = lerp(v, l1, l2);
                        let m2 = lerp(v, l3, l4);
                        values[idx] += lerp(w, m1, m2) * amp;
                        idx += 1;
                    }
                }
            }
        }
    }
}

/// Every gradient hash against the branchy functions, with signed zeros, infinities and NaN among the operands.
#[test]
fn gradients_match_reference_bits() {
    let specials = [0.0, -0.0, 1.0, -1.0, 0.5, -0.25, 1e-310, -1e-310, 3.7e200, f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
    for hash in -40..40 {
        for &x in &specials {
            for &y in &specials {
                for &z in &specials {
                    let (a, b) = (ImprovedNoise::grad3(hash, x, y, z), reference::grad3(hash, x, y, z));
                    assert_eq!(a.to_bits(), b.to_bits(), "grad3 {hash} {x} {y} {z}");
                    let (a, b) = (ImprovedNoise::grad2(hash, x, z), reference::grad2(hash, x, z));
                    assert_eq!(a.to_bits(), b.to_bits(), "grad2 {hash} {x} {z}");
                }
            }
        }
    }
}

fn rnd(r: &JavaRandom, lo: f64, hi: f64) -> f64 {
    lo + r.next_double() * (hi - lo)
}

/// `add` against the branchy original: bit-identical sums over many seeds, positions, sizes and scales (the 2D and
/// the 3D paths, the real call shapes of the terrain generator and random ones).
#[test]
fn add_matches_reference_bits() {
    let r = JavaRandom::new(0xC0FFEE);
    let mut samples = 0u64;
    for case in 0..6000u32 {
        let n = ImprovedNoise::new(&JavaRandom::new(case as i64 * 7919 + 3));
        let (sx, sy, sz) = match case % 4 {
            0 => (5, 33, 5),
            1 => (16, 1, 16),
            2 => (1 + r.next_int_bounded(9), 1 + r.next_int_bounded(40), 1 + r.next_int_bounded(9)),
            _ => (2 + r.next_int_bounded(4), 1, 2 + r.next_int_bounded(20)),
        };
        let (x, y, z) = (rnd(&r, -3e6, 3e6), rnd(&r, -300.0, 300.0), rnd(&r, -3e6, 3e6));
        let (scx, scy, scz) = match case % 3 {
            0 => (684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412),
            1 => (rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0)),
            _ => (8.55, 4.275, 8.55),
        };
        let scale = 2f64.powi(r.next_int_bounded(16) - 15);
        let len = (sx * sy * sz) as usize;
        let init: Vec<f64> = (0..len).map(|_| rnd(&r, -2.0, 2.0)).collect();
        let (mut a, mut b) = (init.clone(), init);
        n.add(&mut a, x, y, z, sx, sy, sz, scx, scy, scz, scale);
        reference::add(&n, &mut b, x, y, z, sx, sy, sz, scx, scy, scz, scale);
        for (i, (p, q)) in a.iter().zip(&b).enumerate() {
            assert_eq!(p.to_bits(), q.to_bits(), "case {case} sample {i}");
        }
        samples += len as u64;
    }
    assert!(samples > 1_000_000, "{samples}");
}

/// Timing of the two on the terrain generator's call shape (run with `--ignored --nocapture`).
#[test]
#[ignore]
fn bench_add() {
    let n = ImprovedNoise::new(&JavaRandom::new(5));
    let mut v = vec![0.0; 5 * 33 * 5];
    for round in 0..3 {
        let t = std::time::Instant::now();
        for i in 0..20000 {
            for o in 0..16 {
                let f = 2f64.powi(-o);
                n.add(&mut v, i as f64 * 1.37 * f, 0.0, 5.0 * f, 5, 33, 5, 684.412 * f, 684.412 * f, 684.412 * f, f);
            }
        }
        let new = t.elapsed();
        let t = std::time::Instant::now();
        for i in 0..20000 {
            for o in 0..16 {
                let f = 2f64.powi(-o);
                reference::add(&n, &mut v, i as f64 * 1.37 * f, 0.0, 5.0 * f, 5, 33, 5, 684.412 * f, 684.412 * f, 684.412 * f, f);
            }
        }
        println!("round {round}: new {new:?} reference {:?} ({})", t.elapsed(), v[7]);
    }
}

/// The implementations the CPU can run, besides the scalar one.
#[cfg(target_arch = "x86_64")]
fn simd_modes() -> Vec<NoiseSimd> {
    let mut v = vec![NoiseSimd::Sse2];
    if std::arch::is_x86_feature_detected!("avx2") {
        v.push(NoiseSimd::Avx2);
    }
    v
}

#[cfg(not(target_arch = "x86_64"))]
fn simd_modes() -> Vec<NoiseSimd> {
    Vec::new()
}

fn compare_modes(n: &ImprovedNoise, r: &Region, init: &[f64], what: &str) -> usize {
    let mut want = init.to_vec();
    n.add_scalar(&mut want, r);
    let modes = simd_modes();
    for &m in &modes {
        let mut got = init.to_vec();
        n.add_with(m, &mut got, r);
        for (i, (p, q)) in got.iter().zip(&want).enumerate() {
            // A NaN's sign / payload depends on which operand of a commutative op the compiler puts first (x86 keeps
            // the first one), so two NaNs count as equal: worldgen never sees one (`(int)NaN` is 0 for both).
            if p.is_nan() && q.is_nan() {
                continue;
            }
            assert_eq!(p.to_bits(), q.to_bits(), "{what} {m:?} sample {i} of {r:?}");
        }
    }
    want.len() * modes.len()
}

/// SSE2 (2 columns) and AVX2 (4 columns) against the scalar code: bit-identical sums over many seeds, positions,
/// sizes (column counts that do and do not fill the lanes, one-wide, empty) and scales; the 2D and the 3D path.
#[test]
fn simd_matches_scalar_bits() {
    let r = JavaRandom::new(0xFEED5);
    let mut samples = 0usize;
    for case in 0..4000u32 {
        let n = ImprovedNoise::new(&JavaRandom::new(case as i64 * 104729 + 11));
        let (sx, sy, sz) = match case % 6 {
            0 => (5, 33, 5),
            1 => (16, 1, 16),
            2 => (5, 17, 5),
            3 => (2 + r.next_int_bounded(4), 1, 2 + r.next_int_bounded(20)),
            4 => (r.next_int_bounded(4), r.next_int_bounded(5), r.next_int_bounded(4)), // includes empty regions
            _ => (1 + r.next_int_bounded(9), 1 + r.next_int_bounded(40), 1 + r.next_int_bounded(9)),
        };
        let (x, y, z) = (rnd(&r, -3e6, 3e6), rnd(&r, -300.0, 300.0), rnd(&r, -3e6, 3e6));
        let (scx, scy, scz) = match case % 3 {
            0 => (684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412),
            1 => (rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0)),
            _ => (8.55, 4.275, 8.55),
        };
        let noise_scale = 2f64.powi(r.next_int_bounded(16) - 15);
        let len = (sx.max(0) * sy.max(0) * sz.max(0)) as usize;
        let init: Vec<f64> = (0..len).map(|_| rnd(&r, -2.0, 2.0)).collect();
        let region = Region { x, y, z, sx, sy, sz, scx, scy, scz, noise_scale };
        samples += compare_modes(&n, &region, &init, &format!("case {case}"));
    }
    assert!(samples > 1_000_000, "{samples}");
}

/// Extreme operands (non-finite, huge, negative zero) go through the same operations in every implementation.
#[test]
fn simd_matches_scalar_bits_on_extreme_inputs() {
    let n = ImprovedNoise::new(&JavaRandom::new(77));
    let specials = [0.0, -0.0, 1.0, -1.0, 1e18, -1e18, 3e9, -3e9, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1e-310];
    for &x in &specials {
        for &z in &specials {
            for &sc in &[0.0, 1.0, -684.412, f64::NAN] {
                for (sx, sy, sz) in [(3, 1, 3), (3, 4, 3), (5, 2, 1)] {
                    let region = Region { x, y: x, z, sx, sy, sz, scx: sc, scy: sc, scz: sc, noise_scale: 0.5 };
                    let init = vec![0.25; (sx * sy * sz) as usize];
                    compare_modes(&n, &region, &init, "extreme");
                }
            }
        }
    }
}

/// A whole octave stack (`PerlinNoise`) gives the same bits whichever mode `add` picked: the scalar code against the
/// dispatching `get_region`, on the real call shape.
#[test]
fn perlin_get_region_matches_scalar_octaves() {
    let p = PerlinNoise::new(&JavaRandom::new(12345), 16);
    let got = p.get_region(None, -320, 0, 64, 5, 33, 5, 684.412, 684.412, 684.412);
    let mut want = vec![0.0; 5 * 33 * 5];
    let mut frequency = 1.0f64;
    for level in &p.levels {
        let mut dx = -320.0 * frequency * 684.412;
        let dy = 0.0 * frequency * 684.412;
        let mut dz = 64.0 * frequency * 684.412;
        let mut ix = math_helper::lfloor(dx);
        let mut iz = math_helper::lfloor(dz);
        dx -= ix as f64;
        dz -= iz as f64;
        ix = ix.wrapping_rem(16_777_216);
        iz = iz.wrapping_rem(16_777_216);
        dx += ix as f64;
        dz += iz as f64;
        let region = Region {
            x: dx,
            y: dy,
            z: dz,
            sx: 5,
            sy: 33,
            sz: 5,
            scx: 684.412 * frequency,
            scy: 684.412 * frequency,
            scz: 684.412 * frequency,
            noise_scale: frequency,
        };
        level.add_scalar(&mut want, &region);
        frequency /= 2.0;
    }
    for (i, (a, b)) in got.iter().zip(&want).enumerate() {
        assert_eq!(a.to_bits(), b.to_bits(), "sample {i}");
    }
}

/// Timing of the implementations on the terrain generator's call shapes: `--env NOISE_BENCH=1 -k noise_modes_bench`.
#[test]
fn noise_modes_bench() {
    if std::env::var_os("NOISE_BENCH").is_none() {
        return;
    }
    let n = ImprovedNoise::new(&JavaRandom::new(5));
    let shapes: [(&str, i32, i32, i32); 3] = [("5x33x5", 5, 33, 5), ("5x17x5", 5, 17, 5), ("16x1x16", 16, 1, 16)];
    let mut modes = vec![NoiseSimd::Scalar];
    modes.extend(simd_modes());
    for (name, sx, sy, sz) in shapes {
        let mut v = vec![0.0; (sx * sy * sz) as usize];
        for round in 0..3 {
            let mut line = format!("{name} round {round}:");
            for &m in &modes {
                let t = std::time::Instant::now();
                for i in 0..20000 {
                    for o in 0..16 {
                        let f = 2f64.powi(-o);
                        let r = Region {
                            x: i as f64 * 1.37 * f,
                            y: 0.0,
                            z: 5.0 * f,
                            sx,
                            sy,
                            sz,
                            scx: 684.412 * f,
                            scy: 684.412 * f,
                            scz: 684.412 * f,
                            noise_scale: f,
                        };
                        n.add_with(m, &mut v, &r);
                    }
                }
                line += &format!(" {m:?} {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
            println!("{line} ({})", v[7]);
        }
    }
}

/// A list of single columns (`add_cols`) gives the bits of one one-column `add` per column, in every implementation, for column counts that do and do not
/// fill the lanes and the 2D (one row) and 3D shapes.
#[test]
fn column_lists_match_one_column_regions_bits() {
    let r = JavaRandom::new(0xC0DE);
    for case in 0..600u32 {
        let n = ImprovedNoise::new(&JavaRandom::new(case as i64 * 7919 + 5));
        let ncols = [0usize, 1, 2, 3, 4, 5, 7, 8, 9, 33][case as usize % 10];
        let size_y = [1i32, 2, 17, 33, 65][(case / 10) as usize % 5];
        let sy = size_y as usize;
        let xs: Vec<f64> = (0..ncols).map(|_| rnd(&r, -3e6, 3e6)).collect();
        let zs: Vec<f64> = (0..ncols).map(|_| rnd(&r, -3e6, 3e6)).collect();
        let (y, scy, noise_scale) = (rnd(&r, -300.0, 300.0), rnd(&r, 0.0001, 3.0), 2f64.powi(r.next_int_bounded(16) - 15));
        let init: Vec<f64> = (0..ncols * sy).map(|_| rnd(&r, -2.0, 2.0)).collect();
        let mut want = init.clone();
        for c in 0..ncols {
            let region = Region { x: xs[c], y, z: zs[c], sx: 1, sy: size_y, sz: 1, scx: 1.0, scy, scz: 1.0, noise_scale };
            n.add_with(NoiseSimd::Scalar, &mut want[c * sy..(c + 1) * sy], &region);
        }
        for mode in simd_modes() {
            let mut got = init.clone();
            n.add_cols_with(mode, &mut got, &xs, &zs, y, size_y, scy, noise_scale);
            for (i, (a, b)) in got.iter().zip(&want).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "case {case} {mode:?} value {i}");
            }
        }
    }
}

/// `PerlinNoise::get_columns` is `get_region` of 1 x rows x 1 per column (the shapes the terrain reads: the 3D limit and main noises, the 2D depth).
#[test]
fn perlin_columns_match_get_region() {
    let p = PerlinNoise::new(&JavaRandom::new(4242), 16);
    let cells: Vec<(i32, i32)> = (0..37).map(|k| (k * 13 - 200 + (k % 3) * 100_000, k * 7 - 90 - (k % 5) * 60_000)).collect();
    for (y, sy, sc) in [(0, 33, (8.55, 4.275, 8.55)), (0, 17, (684.412, 684.412, 684.412)), (10, 1, (0.0125, 1.0, 0.0125))] {
        let got = p.get_columns(&cells, y, sy, sc.0, sc.1, sc.2);
        assert_eq!(got.len(), cells.len() * sy as usize);
        for (c, &(x, z)) in cells.iter().enumerate() {
            let want = p.get_region(None, x, y, z, 1, sy, 1, sc.0, sc.1, sc.2);
            for (k, w) in want.iter().enumerate() {
                assert_eq!(got[c * sy as usize + k].to_bits(), w.to_bits(), "column {c} row {k} (y {y}, {sy} rows)");
            }
        }
    }
}

/// A mask with `density` of the points needed; `rows` makes whole runs of rows drop out (the shape that exercises the y cache).
fn random_mask(r: &JavaRandom, sx: i32, sy: i32, sz: i32, density: f64, rows: bool) -> Vec<bool> {
    let mut m = Vec::with_capacity((sx * sy * sz) as usize);
    for _ in 0..sx * sz {
        let mut run_on = r.next_double() < density;
        for _ in 0..sy {
            if rows {
                if r.next_double() < 0.3 {
                    run_on = r.next_double() < density;
                }
                m.push(run_on);
            } else {
                m.push(r.next_double() < density);
            }
        }
    }
    m
}

/// The masked add (scalar, SSE2, AVX2) gives the bits of the plain `add` at every needed point, whatever the mask, so the
/// skipped rows keep vanilla's y cache (corner gradients of a lattice run computed with the first row's `dy`).
#[test]
#[allow(clippy::needless_range_loop)]
fn masked_add_matches_full_at_needed_points() {
    let r = JavaRandom::new(0xA5C0DE);
    let mut modes = vec![NoiseSimd::Scalar];
    modes.extend(simd_modes());
    let (mut checked, mut skipped) = (0usize, 0usize);
    for case in 0..3000u32 {
        let n = ImprovedNoise::new(&JavaRandom::new(case as i64 * 6007 + 5));
        let (sx, sy, sz) = match case % 5 {
            0 => (5, 33, 5),
            1 => (5, 17, 5),
            2 => (1, 1 + r.next_int_bounded(40), 1 + r.next_int_bounded(6)),
            3 => (r.next_int_bounded(4), r.next_int_bounded(5), r.next_int_bounded(4)), // includes empty regions
            _ => (1 + r.next_int_bounded(9), 2 + r.next_int_bounded(40), 1 + r.next_int_bounded(9)),
        };
        let (x, y, z) = (rnd(&r, -3e6, 3e6), rnd(&r, -300.0, 300.0), rnd(&r, -3e6, 3e6));
        let (scx, scy, scz) = match case % 3 {
            // (the first shape: many rows per y lattice cell)
            0 => (684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412 / 2f64.powi(r.next_int_bounded(16)), 684.412),
            1 => (rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0), rnd(&r, 0.0001, 3.0)),
            _ => (8.55, 4.275, 8.55),
        };
        let noise_scale = 2f64.powi(r.next_int_bounded(16) - 15);
        let (sxp, syp, szp) = (sx.max(0), sy.max(0), sz.max(0));
        let len = (sxp * syp * szp) as usize;
        let region = Region { x, y, z, sx, sy, sz, scx, scy, scz, noise_scale };
        let density = [0.1, 0.5, 0.9, 1.0, 0.0][(case / 5 % 5) as usize];
        let need = random_mask(&r, sxp, syp, szp, density, case % 2 == 0);
        let init: Vec<f64> = (0..len).map(|_| rnd(&r, -2.0, 2.0)).collect();
        let mut want = init.clone();
        n.add_scalar(&mut want, &region);
        for &m in &modes {
            let mut got = init.clone();
            n.add_masked_with(m, &mut got, &region, &need);
            for i in 0..len {
                if !need[i] {
                    skipped += 1;
                    continue;
                }
                if got[i].is_nan() && want[i].is_nan() {
                    continue;
                }
                assert_eq!(got[i].to_bits(), want[i].to_bits(), "case {case} {m:?} sample {i} of {region:?}");
                checked += 1;
            }
        }
    }
    assert!(checked > 500_000 && skipped > 100_000, "{checked} {skipped}");
}

/// A whole 16-octave stack with a mask: the needed points equal `get_region`'s bits (the terrain's call shape, random masks).
#[test]
#[allow(clippy::needless_range_loop)]
fn masked_get_region_matches_full_at_needed_points() {
    let r = JavaRandom::new(777);
    for seed in 0..40i64 {
        let p = PerlinNoise::new(&JavaRandom::new(seed * 31 + 1), 16);
        for case in 0..6usize {
            let (x, z) = (r.next_int_bounded(2_000_000) - 1_000_000, r.next_int_bounded(2_000_000) - 1_000_000);
            let (sx, sy, sz) = (5, if case % 2 == 0 { 33 } else { 2 + r.next_int_bounded(31) }, 5);
            let (h, v) = (684.412 * 0.5, 684.412 * [0.5, 1.0, 2.0][case % 3]);
            let need = random_mask(&r, sx, sy, sz, [0.1, 0.5, 0.9][case % 3], case % 2 == 1);
            let want = p.get_region(None, x, 0, z, sx, sy, sz, h, v, h);
            let got = p.get_region_masked(x, 0, z, sx, sy, sz, h, v, h, &need);
            for i in 0..want.len() {
                if need[i] {
                    assert_eq!(got[i].to_bits(), want[i].to_bits(), "seed {seed} case {case} sample {i}");
                }
            }
        }
    }
}
