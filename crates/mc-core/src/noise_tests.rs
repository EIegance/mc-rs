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
